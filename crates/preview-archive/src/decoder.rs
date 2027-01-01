//! The part of this that is in the process that reads the file.

use safe_read::kind::Format as Is;
use safe_read::source::Fault;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
use safe_read::Reason;

use crate::feed::{Feed, File, Part};
use crate::list::{Format, Head, Mark};
use crate::tell::{Limits, Say, Stop, Tell, INDEX, LIMITS};
use crate::{gz, seven, tar, zip};

/// Lists what is in ZIP, 7z, TAR, and what is packed with gzip.
pub struct Archives;

impl Decoder for Archives {
    fn formats(&self) -> &'static [Is] {
        &[Is::Zip, Is::SevenZ, Is::Tar, Is::Gzip]
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        // Nothing of another one is to be among what is listed.
        input.keep_to_one();
        let name = input.name().to_owned();
        let mut to = |part: &[u8], shown, total| out.part(part, shown, total);
        list(input, &name, LIMITS, &mut to)
    }
}

/// `name` is that of the file. A 7z is told by what it begins with, and TAR and gzip are not. Any other is a ZIP.
pub(crate) fn list<'a>(
    file: &mut impl File,
    name: &str,
    limits: Limits,
    to: &'a mut Say<'a>,
) -> Result<Extent, Problem> {
    let low = name.to_ascii_lowercase();
    let is_tar = [".tgz", ".tar.gz"].iter().any(|end| low.ends_with(end));
    let mut begin = [0; seven::BEGIN.len()];
    let read = file.read_at(0, &mut begin)?;
    let format = if &begin[..read] == seven::BEGIN || low.ends_with(".7z") {
        Format::SevenZ
    } else if is_tar {
        Format::TarGz
    } else if low.ends_with(".gz") {
        Format::Gz
    } else if low.ends_with(".tar") {
        Format::Tar
    } else {
        Format::Zip
    };
    let size = file.size();
    let mut tell = Tell::new(to, limits, Head { format, size });
    let tell = &mut tell;
    let found = match format {
        Format::Zip => zip::list(file, tell),
        Format::SevenZ => seven::list(file, tell),
        Format::Tar => {
            let all = Part {
                file,
                at: 0,
                end: size,
            };
            tar::list(&mut Feed::new(all), tell)
        }
        Format::TarGz | Format::Gz => {
            let inner = name.get(..name.len().saturating_sub(3)).unwrap_or(name);
            gz::list(file, is_tar, inner, tell)
        }
    };
    let found = match found {
        Ok(()) => Ok(Extent::Whole),
        // Not one, though there may be some.
        Err(Stop::Limit(Mark::Index)) if tell.count == 0 => {
            return Err(Problem::TooMuchMemory(INDEX))
        }
        Err(Stop::Limit(_)) if tell.count == 0 => {
            return Err(Problem::Reading(Fault::Failed(Reason::Unreadable)))
        }
        Err(Stop::Limit(mark)) => {
            tell.mark(mark);
            Ok(Extent::Part)
        }
        Err(Stop::Problem(problem)) if tell.count == 0 => return Err(problem),
        Err(Stop::Problem(problem)) => Err(problem),
    };
    tell.end();
    found
}
