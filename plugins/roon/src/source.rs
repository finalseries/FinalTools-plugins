//! Where the music comes from: a Roon Server, YouTube, or a local external music source. Each works on this thread, and
//! the person switches between them.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};

use crate::ext::{self, Ext};
use crate::kept::Source;
use crate::link::{Desk, Input, Link, News, Patience, Way};
use crate::tube::{self, Tools, Tube};

/// Until it is told to stop. `back` leads to `inputs`.
pub fn work<W: Way>(
    mut desk: Desk<W>,
    folder: &Path,
    back: &Sender<Input>,
    mut inputs: Receiver<Input>,
    tools: impl Fn() -> Tools,
) {
    desk.keys(None);
    loop {
        let discovered = ext::discover(folder);
        let summaries: Vec<_> = discovered.iter().map(ext::SourceSpec::summary).collect();
        let active_spec = if let Some(wanted) = desk.kept.ext.id.as_deref() {
            discovered
                .iter()
                .find(|s| s.id == wanted)
                .or_else(|| discovered.first())
                .cloned()
        } else {
            discovered.first().cloned()
        };
        let active_id = active_spec.as_ref().map(|s| s.id.clone());
        desk.way.tell(News::External {
            all: summaries,
            active: active_id.clone(),
        });

        let mut source = desk.kept.source;
        if source == Source::External && active_spec.is_none() {
            source = Source::Roon;
            desk.kept.source = Source::Roon;
        }
        let output = match source {
            Source::Roon => desk.kept.output.clone(),
            Source::YouTube => Some(tube::OUTPUT.into()),
            Source::External => Some(ext::OUTPUT.into()),
        };
        desk.way.tell(News::Source { source, output });
        let next = match source {
            Source::Roon => {
                let mut link = Link::new(desk, Patience::default(), back.clone(), inputs);
                link.stays = true;
                link.work()
            }
            Source::YouTube => Tube::new(desk, tools(), back.clone(), inputs).work(),
            Source::External => {
                let spec = active_spec.expect("checked above");
                if desk.kept.ext.id.as_deref() != Some(spec.id.as_str()) {
                    desk.kept.ext.id = Some(spec.id.clone());
                }
                Ext::new(desk, ext::Tools::from_spec(spec), back.clone(), inputs).work()
            }
        };
        match next {
            Some(next) => (desk, inputs) = next,
            None => return,
        }
    }
}
