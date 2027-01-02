//! Plays audio returned by an external music source through Windows Media Foundation ([`crate::tube::media`]).
//! The next track in the queue and hovered tracks are fetched ahead of time.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::kit::Backend;
use super::{Fail, Heard, Sound, Why};
use crate::link::Input;
use crate::tube::deck::Track;
use crate::tube::media::{Machine, Media};
use crate::tube::tape::Tape;

/// How often playback position is reported.
const TICK: Duration = Duration::from_millis(500);
/// How many fetched tracks are kept ready in memory.
const READY: usize = 4;

pub trait Voice: Send {
    fn start(&mut self, run: u64, track: &Track, from: f64);
    fn ahead(&mut self, _: Option<&Track>) {}
    fn soon(&mut self, _: &Track) {}
    fn pause(&mut self, on: bool);
    fn seek(&mut self, to: f64);
    fn volume(&mut self, part: f64, muted: bool);
}

enum Say {
    Start { run: u64, track: Track, from: f64 },
    Ahead(Option<Track>),
    Soon(Track),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    End,
    Came(String, Result<Arc<Vec<u8>>, Fail>),
    Event(u64, i32),
}

pub struct ExtVoice(Sender<Say>);

impl ExtVoice {
    pub fn new(backend: Arc<dyn Backend>, back: Sender<Input>) -> ExtVoice {
        let (say, said) = channel();
        let own = say.clone();
        thread::spawn(move || {
            // SAFETY: COM is initialized for this thread and uninitialized before it exits.
            let here = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            Work::new(backend, back, own, Media::start()).work(&said);
            if here {
                // SAFETY: matches CoInitializeEx above on the same thread.
                unsafe { CoUninitialize() };
            }
        });
        ExtVoice(say)
    }

    fn say(&self, say: Say) {
        let _ = self.0.send(say);
    }
}

impl Voice for ExtVoice {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        self.say(Say::Start {
            run,
            track: track.clone(),
            from,
        });
    }

    fn ahead(&mut self, track: Option<&Track>) {
        self.say(Say::Ahead(track.cloned()));
    }

    fn soon(&mut self, track: &Track) {
        self.say(Say::Soon(track.clone()));
    }

    fn pause(&mut self, on: bool) {
        self.say(Say::Pause(on));
    }

    fn seek(&mut self, to: f64) {
        self.say(Say::Seek(to));
    }

    fn volume(&mut self, part: f64, muted: bool) {
        self.say(Say::Volume(part, muted));
    }
}

impl Drop for ExtVoice {
    fn drop(&mut self) {
        self.say(Say::End);
    }
}

type Loaded = (String, Arc<Vec<u8>>);

struct Current {
    number: u64,
    from: f64,
    machine: Machine,
}

struct Work {
    media: Option<Media>,
    backend: Arc<dyn Backend>,
    back: Sender<Input>,
    say: Sender<Say>,
    run: u64,
    current_id: Option<String>,
    current: Option<Current>,
    plays: bool,
    from: f64,
    volume: (f64, bool),
    loading: HashSet<String>,
    ready: Vec<Loaded>,
    events: u64,
    last: Instant,
}

impl Work {
    fn new(
        backend: Arc<dyn Backend>,
        back: Sender<Input>,
        say: Sender<Say>,
        media: Option<Media>,
    ) -> Work {
        Work {
            media,
            backend,
            back,
            say,
            run: 0,
            current_id: None,
            current: None,
            plays: true,
            from: 0.0,
            volume: (0.125, false),
            loading: HashSet::new(),
            ready: Vec::new(),
            events: 0,
            last: Instant::now(),
        }
    }

    fn tell(&self, sound: Sound) {
        let _ = self.back.send(Input::Ext(Heard::Sound(self.run, sound)));
    }

    fn work(mut self, said: &Receiver<Say>) {
        loop {
            let next = match self.current {
                Some(_) => said.recv_timeout(TICK),
                None => said.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Say::End) => return,
                Ok(Say::Start { run, track, from }) => {
                    self.current = None;
                    self.run = run;
                    self.plays = true;
                    (self.current_id, self.from) = (Some(track.id.clone()), from);
                    if let Some(at) = self.ready.iter().position(|(id, _)| *id == track.id) {
                        let (_, bytes) = self.ready.remove(at);
                        self.came(track.id, Ok(bytes), true);
                    } else if !self.loading.contains(&track.id) {
                        self.fetch(&track.id);
                    }
                }
                Ok(Say::Ahead(track)) => {
                    if let Some(track) = track {
                        self.soon(&track.id);
                    }
                }
                Ok(Say::Soon(track)) => self.soon(&track.id),
                Ok(Say::Pause(on)) => {
                    self.plays = !on;
                    if let Some(current) = &self.current {
                        current.machine.pause(on);
                    }
                }
                Ok(Say::Seek(to)) => {
                    self.from = to;
                    if let Some(current) = &mut self.current {
                        current.machine.seek(to);
                        current.from = to;
                    }
                }
                Ok(Say::Volume(part, muted)) => {
                    self.volume = (part, muted);
                    if let Some(current) = &self.current {
                        current.machine.volume(part, muted);
                    }
                }
                Ok(Say::Came(id, result)) => {
                    self.loading.remove(&id);
                    let current =
                        self.current_id.as_deref() == Some(id.as_str()) && self.current.is_none();
                    self.came(id, result, current);
                }
                Ok(Say::Event(number, event)) => self.event(number, event),
                Err(RecvTimeoutError::Timeout) => self.tell_place(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn soon(&mut self, id: &str) {
        if self.current_id.as_deref() == Some(id)
            || self.loading.contains(id)
            || self.loading.len() >= 2
            || self.ready.iter().any(|(ready, _)| ready == id)
        {
            return;
        }
        self.fetch(id);
    }

    fn fetch(&mut self, id: &str) {
        if !self.loading.insert(id.to_string()) {
            return;
        }
        let (backend, say, id) = (self.backend.clone(), self.say.clone(), id.to_string());
        thread::spawn(move || {
            let result = backend.bytes(&id).map(Arc::new);
            let _ = say.send(Say::Came(id, result));
        });
    }

    fn remember(&mut self, id: String, bytes: Arc<Vec<u8>>) {
        self.ready.retain(|(ready, _)| *ready != id);
        self.ready.push((id, bytes));
        if self.ready.len() > READY {
            let _ = self.ready.remove(0);
        }
    }

    fn came(&mut self, id: String, result: Result<Arc<Vec<u8>>, Fail>, current: bool) {
        if !current {
            if let Ok(bytes) = result {
                self.remember(id, bytes);
            }
            return;
        }
        match result {
            Ok(bytes) => self.play(bytes),
            Err(fail) => {
                self.current_id = None;
                self.tell(Sound::Wrong(fail));
            }
        }
    }

    fn play(&mut self, bytes: Arc<Vec<u8>>) {
        let Some(media) = &self.media else {
            self.current_id = None;
            return self.tell(Sound::Wrong(Fail::plain(Why::Unplayable)));
        };
        self.events += 1;
        let number = self.events;
        let say = self.say.clone();
        let hears = Box::new(move |event| drop(say.send(Say::Event(number, event))));
        let tape = Tape::whole(bytes.as_ref().clone());
        let machine = match Machine::new(media, &tape, hears) {
            Ok(machine) => machine,
            Err(_) => {
                self.current_id = None;
                return self.tell(Sound::Wrong(Fail::plain(Why::Unplayable)));
            }
        };
        machine.volume(self.volume.0, self.volume.1);
        if self.plays {
            machine.pause(false);
        }
        self.current = Some(Current {
            number,
            from: self.from,
            machine,
        });
        self.tell_place();
    }

    fn event(&mut self, number: u64, event: i32) {
        let Some(current) = self.current.as_mut().filter(|c| c.number == number) else {
            return;
        };
        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 {
            if current.from > 0.0 {
                current.machine.seek(current.from);
            }
        } else if event == MF_MEDIA_ENGINE_EVENT_ENDED.0 {
            self.current = None;
            self.current_id = None;
            self.tell(Sound::Over);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.current = None;
            self.current_id = None;
            self.tell(Sound::Wrong(Fail::plain(Why::Unplayable)));
        } else if event == MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0
            || event == MF_MEDIA_ENGINE_EVENT_PLAYING.0
            || event == MF_MEDIA_ENGINE_EVENT_PAUSE.0
            || event == MF_MEDIA_ENGINE_EVENT_SEEKED.0
        {
            self.tell_place();
        }
    }

    fn tell_place(&mut self) {
        let Some(current) = &self.current else {
            return;
        };
        if let Some((at, of, plays)) = current.machine.place() {
            self.last = Instant::now();
            self.tell(Sound::At { at, of, plays });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::{Found, Kind, Listed, Resolved};

    struct DummyBackend;

    impl Backend for DummyBackend {
        fn source_name(&self) -> String {
            "Local".into()
        }
        fn search(&self, _: &str, _: Option<Kind>, _: usize) -> Result<Found, Fail> {
            Ok(Found::default())
        }
        fn resolve(&self, _: &str) -> Result<Option<Resolved>, Fail> {
            Ok(None)
        }
        fn list(&self, _: Kind, _: &str) -> Result<Listed, Fail> {
            Ok(Listed::default())
        }
        fn bytes(&self, _: &str) -> Result<Vec<u8>, Fail> {
            Ok(Vec::new())
        }
        fn picture(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn failed_prefetch_is_discarded_while_ok_prefetch_is_cached() {
        let (back, _back_rx) = channel();
        let (say, _say_rx) = channel();
        let mut work = Work::new(Arc::new(DummyBackend), back, say, None);
        work.came("t1".into(), Err(Fail::plain(Why::Offline)), false);
        assert!(work.ready.is_empty());
        work.came("t2".into(), Ok(Arc::new(vec![1, 2, 3])), false);
        assert_eq!(work.ready.len(), 1);
        assert_eq!(work.ready[0].0, "t2");
    }
}
