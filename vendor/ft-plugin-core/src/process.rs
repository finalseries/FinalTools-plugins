//! What a plug-in that is a process of its own needs beside [`crate::protocol`] (`docs/08-plugins/native.md`,
//! section 3): how frames follow each other on its standard input and output, and the few messages about the process
//! itself. Those are a pair of their own, so the SDK can answer them and a plug-in's logic never meets them.
//!
//! **The stream.** A 4-byte little-endian length, then a frame of [`crate::wire`] of that length.
//!
//! **The order.** The host speaks first ([`ToProcess::Hello`]) and the plug-in answers [`FromProcess::Ready`]. From then
//! on the host sends one message at a time and waits for [`FromProcess::Done`] before the next; [`ToProcess::Quit`]
//! alone does not wait. The plug-in sends whatever else it likes at any time. What it sends before
//! [`FromProcess::Taken`], it sent without the message that is on its way: a tree from then is none of a panel that opens.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::strip::Act;
use crate::wire::{HEADER, MAX_JSON, MAX_PAYLOAD};
#[cfg(test)]
use crate::API;

/// The longest frame either side takes.
pub const MAX_FRAME: usize = HEADER + MAX_JSON + MAX_PAYLOAD;

/// The last line of the error text a plug-in leaves in its folder, where process `pid` ended with it. By this the host knows which end the
/// text is about; one about an error the plug-in went on after has no such line.
pub fn last_word(pid: u32) -> String {
    format!("(process {pid} ended with this)\n")
}

/// `text` as a person is to read it, without its [`last_word`].
pub fn without_last_word(text: &str) -> &str {
    let at = text.trim_end().rfind('\n').map_or(0, |i| i + 1);
    let line = text[at..].trim_end();
    let pid = line.strip_prefix("(process ").and_then(|rest| rest.split(' ').next()?.parse().ok());
    if pid.is_some_and(|pid| last_word(pid).trim_end() == line) { &text[..at] } else { text }
}

/// Host to plug-in, about the process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToProcess {
    /// The first message. `data_dir` is the plug-in's own folder, there already. `gauges`: this host takes
    /// [`crate::protocol::FromPlugin::Gauges`]; one from before it says nothing, and would end the plug-in for sending it. `strip`: so
    /// with [`crate::protocol::FromPlugin::Strip`]. `blocks`: the layout form of that message. `hosted`: so with [`crate::ui::Kind::Window`] and
    /// [`crate::protocol::FromPlugin::Front`]. `host`: the number of the host's process, which alone is then let come to the front. `stacks`: it shows
    /// what stands over a gauge ([`crate::protocol::Gauge::others`]) and the small cards of dials ([`crate::ui::Kind::Dials`]). `six`: it takes
    /// that many gauges and three rings around an icon; one from before it takes five and two, and would end the plug-in for sending more.
    /// `settings`: it shows the plug-in's settings in 我的扩展 ([`crate::protocol::ToPlugin::SettingsOpen`]); where it does not, they belong
    /// in the panel. `moving`: it plays a picture around a gauge ([`crate::protocol::Gauge::moving`]), in a layout
    /// ([`crate::blocks::Kind::Moving`]) and in the settings ([`crate::settings::Look::Moving`]); one from before it would end the plug-in for
    /// the first, and leaves the other two out. `previews`: it has a place for a window beside the results
    /// ([`ToProcess::Preview`]), and takes [`crate::protocol::FromPlugin::Preview`]. `rings`: it draws [`crate::ui::Kind::Rings`]. `stays`: whether the plug-in, whose manifest has
    /// `may_stay`, is kept running now. Without it, this host keeps no such plug-in, and would end one for asking. `answers`: it asks
    /// the plug-in ([`ToProcess::Ask`]) and shows what it says. `pastes`: it takes [`crate::protocol::FromPlugin::Paste`] and draws
    /// [`crate::ui::TextStyle::Display`]; one from before them would end the plug-in for either. `switches`: it draws [`crate::ui::Kind::Switches`]. `bar`: it
    /// puts the `action` of a [`crate::ui::Kind::Window`] on its bar. `language`: what the interface is in,
    /// as a tag: `zh-CN` or `en` now, and others may come. Empty from a host from before it.
    Hello {
        api: u32,
        data_dir: String,
        dark: bool,
        #[serde(default)]
        language: String,
        #[serde(default)]
        gauges: bool,
        #[serde(default)]
        strip: bool,
        #[serde(default)]
        blocks: bool,
        #[serde(default)]
        hosted: bool,
        #[serde(default)]
        stacks: bool,
        #[serde(default)]
        six: bool,
        #[serde(default)]
        settings: bool,
        #[serde(default)]
        moving: bool,
        #[serde(default)]
        previews: bool,
        #[serde(default)]
        rings: bool,
        #[serde(default)]
        answers: bool,
        #[serde(default)]
        pastes: bool,
        #[serde(default)]
        switches: bool,
        #[serde(default)]
        bar: bool,
        #[serde(default)]
        host: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stays: Option<bool>,
    },
    /// The person changed the theme.
    Theme { dark: bool },
    /// The person changed the language of the interface to this one, a tag as in [`ToProcess::Hello`]. A panel or settings that are
    /// open are sent again in it. An SDK from before it passes it over.
    Language { language: String },
    /// The input window came up, with the plug-in's gauges in it or its strip over it: the time to see whether they are still right. The SDK
    /// from before it passes it over.
    Shown,
    /// The person did this on the plug-in's strip, which offered it.
    Strip(Act),
    /// What the plug-in, whose manifest has `answers`, has to say to `text`, with no panel open for it: the answer is
    /// [`crate::protocol::FromPlugin::Answer`] with the same number, which is a higher one each time. `text` has no white space at
    /// either end and is of at most [`MAX_ASK`] characters. The newest is the one that counts: the text of one before it is no longer
    /// there. An SDK from before it passes it over, and says nothing.
    Ask { ask: u32, text: String, from: AskFrom },
    /// The person is about to remove the plug-in, whose manifest has a `removal`, and no panel opens: it says what stays behind
    /// and asks what it has to in a window of its own, and answers with [`crate::protocol::FromPlugin::Removal`] once that is done.
    /// However long the person takes over it, this message is handled when the window is up.
    Removing,
    /// Show this file, or this folder, beside the results of the input window: it is selected there, and stayed so for a moment. The
    /// payload is its full path as Windows has it ([`crate::preview::path`]). `number` is another one each time, and
    /// [`crate::protocol::FromPlugin::Preview`] names it once there is something of the file to be seen. The one before is of no use
    /// any more. The person types on in the input window meanwhile, so nothing of the preview takes the keyboard or
    /// makes a sound by itself.
    Preview { number: u32, folder: bool },
    /// There is nothing to show there any more, and the window is hidden: what was shown is stopped and let go of. The window
    /// itself may be kept for the next [`ToProcess::Preview`].
    PreviewOver,
    /// Whether the plug-in is kept running, from now on: the person said so in 我的扩展, or this answers a
    /// [`crate::protocol::FromPlugin::Stay`]. Then it is how it is, which is as before where that could not be written down.
    Stays { on: bool },
    /// End now. Sent whether or not the plug-in is at work; soon after it the host ends the process itself.
    Quit,
}

/// Characters of what a plug-in is asked about.
pub const MAX_ASK: usize = crate::manifest::MAX_ATTACHED as usize;

/// Where the text of an [`ToProcess::Ask`] is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskFrom {
    /// The person brought it along: selected or copied before the input window came up.
    Attached,
    /// Typed, without a keyword.
    Typed,
    /// Typed after the plug-in's keyword.
    Keyword,
}

/// Plug-in to host, about the process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromProcess {
    /// The answer to `Hello`, with the [`crate::API`] the plug-in was built against.
    Ready { api: u32 },
    /// The plug-in begins with the last message of the host's. Before anything it does about it.
    Taken,
    /// That message is handled; the host may send the next.
    Done,
}

/// Writes one frame, whole.
pub fn write_frame(to: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    to.write_all(&prefix(frame)?)?;
    to.write_all(frame)?;
    to.flush()
}

/// What goes before a frame: its length, unless that is over [`MAX_FRAME`].
pub fn prefix(frame: &[u8]) -> io::Result<[u8; HEADER]> {
    prefix_for_len(frame.len())
}

/// As [`prefix`], for a frame held in separate buffers.
pub fn prefix_for_len(len: usize) -> io::Result<[u8; HEADER]> {
    if len > MAX_FRAME {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    u32::try_from(len).map(u32::to_le_bytes).map_err(io::Error::other)
}

/// The next frame, or none when the stream ended between two. One that ends inside a frame is `UnexpectedEof`, a
/// length over [`MAX_FRAME`] `InvalidData`. The buffer grows with what arrives, never to what the length announces.
pub fn read_frame(from: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut head = Vec::with_capacity(HEADER);
    from.by_ref().take(HEADER as u64).read_to_end(&mut head)?;
    let Ok(head) = <[u8; HEADER]>::try_from(head.as_slice()) else {
        return if head.is_empty() { Ok(None) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
    };
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // A large payload plus its wire header can just cross a doubling boundary. Work back from
    // the frame size with room for read_to_end's last read, so Vec's usual doubling lands nearby.
    // The prefix alone can cost at most 4 KiB. Small frames keep the default growth.
    const MAX_INITIAL: usize = 4 * 1024;
    let mut initial = if len >= 64 * 1024 { len + MAX_INITIAL } else { 0 };
    while initial > MAX_INITIAL {
        initial = initial.div_ceil(2);
    }
    let mut frame = Vec::with_capacity(initial);
    from.by_ref().take(len as u64).read_to_end(&mut frame)?;
    if frame.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FromPlugin, ToPlugin};
    use crate::wire;

    /// Gives one byte a read, as a pipe may.
    struct Drip<'a>(&'a [u8]);

    impl Read for Drip<'_> {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            let n = to.len().min(1).min(self.0.len());
            to[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn frames_follow_each_other_however_they_arrive() {
        let mut stream = Vec::new();
        for frame in [&b"one"[..], b"", b"three"] {
            write_frame(&mut stream, frame).unwrap();
        }
        assert_eq!(stream, b"\x03\0\0\0one\0\0\0\0\x05\0\0\0three");
        let mut from = Drip(&stream);
        for frame in [&b"one"[..], b"", b"three"] {
            assert_eq!(read_frame(&mut from).unwrap().as_deref(), Some(frame));
        }
        assert_eq!(read_frame(&mut from).unwrap(), None);
    }

    #[test]
    fn a_stream_cut_inside_a_frame_or_with_a_length_over_the_limit_is_an_error() {
        assert_eq!(prefix_for_len(MAX_FRAME).unwrap(), (MAX_FRAME as u32).to_le_bytes());
        for len in [MAX_FRAME + 1, usize::MAX] {
            assert_eq!(prefix_for_len(len).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
        let whole = b"\x03\0\0\0abc";
        for end in 1..whole.len() {
            assert_eq!(read_frame(&mut Drip(&whole[..end])).unwrap_err().kind(), io::ErrorKind::UnexpectedEof, "{end}");
        }
        for len in [MAX_FRAME as u32 + 1, u32::MAX] {
            assert_eq!(read_frame(&mut Drip(&len.to_le_bytes())).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        // Announced and not sent: refused for being short, with nothing of that size made first.
        assert_eq!(read_frame(&mut Drip(&(MAX_FRAME as u32).to_le_bytes())).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn the_last_word_of_an_error_text_is_for_the_host_alone() {
        for text in ["", "once\n", "a\nb\n", "(process 7) failed\n", "a\n(process cleanup ended with this)\n", "(process 007 ended with this)\n", "(process 7 ended with this) ended with this)\n"] {
            assert_eq!(without_last_word(text), text);
            assert_eq!(without_last_word(&format!("{text}{}", last_word(7))), text);
        }
    }

    #[test]
    fn an_older_hello_offers_only_the_original_fields() {
        let hello: ToProcess = serde_json::from_str(r#"{"type":"hello","api":2,"data_dir":"test","dark":false,"strip":true}"#).unwrap();
        assert!(matches!(&hello,ToProcess::Hello{strip:true,blocks:false,previews:false,answers:false,pastes:false,stays:None,language,..} if language.is_empty()));
    }

    #[test]
    fn a_process_message_is_never_read_as_a_plug_ins_nor_the_other_way() {
        let to = [ToProcess::Hello { api: API, data_dir: r"C:\数据\echo".into(), dark: true, language: "en".into(), gauges: true, strip: true, blocks: true, hosted: true, stacks: true, six: true, settings: true, moving: true, previews: true, rings: true, answers: true, pastes: true, switches: true, bar: true, host: 7, stays: Some(true) }, ToProcess::Ask { ask: 3, text: "love".into(), from: AskFrom::Keyword }, ToProcess::Stays { on: false }, ToProcess::Theme { dark: false }, ToProcess::Language { language: "zh-CN".into() }, ToProcess::Shown, ToProcess::Preview { number: 7, folder: true }, ToProcess::PreviewOver, ToProcess::Strip(Act::Sought { at: 7 }), ToProcess::Removing, ToProcess::Quit];
        for m in to {
            let frame = wire::encode(&m, &[]);
            assert_eq!(wire::decode::<ToProcess>(&frame).unwrap().0, m);
            assert_eq!(wire::decode::<ToPlugin>(&frame).err(), Some(wire::Error::Json));
        }
        for m in [FromProcess::Ready { api: API }, FromProcess::Taken, FromProcess::Done] {
            let frame = wire::encode(&m, &[]);
            assert_eq!(wire::decode::<FromProcess>(&frame).unwrap().0, m);
            assert_eq!(wire::decode::<FromPlugin>(&frame).err(), Some(wire::Error::Json));
        }
        assert_eq!(wire::decode::<ToProcess>(&wire::encode(&ToPlugin::Close, &[])).err(), Some(wire::Error::Json));
        assert_eq!(wire::decode::<FromProcess>(&wire::encode(&FromPlugin::Close, &[])).err(), Some(wire::Error::Json));
    }
}
