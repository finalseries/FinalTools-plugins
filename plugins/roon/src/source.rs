//! Where the music comes from: a Roon Server or YouTube. Each has a way of its own to work, on the one thread, and the person
//! goes from one to the other.

use std::sync::mpsc::{Receiver, Sender};

use crate::kept::Source;
use crate::link::{Desk, Input, Link, News, Patience, Way};
use crate::tube::{self, Tools, Tube};

/// Until it is told to stop. `back` leads to `inputs`.
pub fn work<W: Way>(
    mut desk: Desk<W>,
    back: &Sender<Input>,
    mut inputs: Receiver<Input>,
    tools: impl Fn() -> Tools,
) {
    desk.keys(None);
    loop {
        let source = desk.kept.source;
        let output = match source {
            Source::Roon => desk.kept.output.clone(),
            Source::YouTube => Some(tube::OUTPUT.into()),
        };
        desk.way.tell(News::Source { source, output });
        let next = match source {
            Source::Roon => {
                let mut link = Link::new(desk, Patience::default(), back.clone(), inputs);
                link.stays = true;
                link.work()
            }
            Source::YouTube => Tube::new(desk, tools(), back.clone(), inputs).work(),
        };
        match next {
            Some(next) => (desk, inputs) = next,
            None => return,
        }
    }
}
