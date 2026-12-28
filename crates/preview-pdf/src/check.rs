//! What is known of a page before it is drawn. Windows draws a white page where it could not read one, and says that all is
//! well; and it takes any memory for a picture. So both are looked at first.

use std::collections::HashSet;

use memchr::memmem;
use safe_read::source::Fault;

use crate::file::{Bytes, File, Thing};
use crate::filter::Came;
use crate::object::{is_regular, is_space, Dict, Object, Reader};
use crate::pages::{own, page, Leaf};
use crate::part::{Drawn, Lost};

/// The most of what a page draws that is looked at.
const CONTENT: usize = 32 << 20;
/// The most a picture may take in memory while it is drawn. More than that ends the process that does it.
const PICTURE: u64 = 230 << 20;
/// How many things on a page are looked at, and how deep one may be in another.
const THINGS: usize = 2_000;
const DEEP: usize = 8;

struct Checking<'a> {
    file: &'a mut File,
    from: &'a mut dyn Bytes,
    seen: HashSet<u32>,
    drawn: Drawn,
    is_large: bool,
}

/// How it can be drawn, or why not.
pub fn check(
    file: &mut File,
    from: &mut dyn Bytes,
    leaf: &Leaf,
) -> Result<Result<Drawn, Lost>, Fault> {
    let Some(thing) = page(file, from, leaf)? else {
        return Ok(Err(Lost::Damaged));
    };
    let Some(dict) = thing.object.dict() else {
        return Ok(Err(Lost::Damaged));
    };
    let mut checking = Checking {
        file,
        from,
        seen: HashSet::new(),
        drawn: Drawn::default(),
        is_large: false,
    };
    let Some(content) = checking.content(dict.get(b"Contents"))? else {
        return Ok(Err(Lost::Damaged));
    };
    let resources = own(dict, &leaf.above, b"Resources").clone();
    checking.things(&resources, &content, 0)?;
    checking.notes(dict.get(b"Annots"))?;
    let (drawn, is_large) = (checking.drawn, checking.is_large);
    Ok(if is_large {
        Err(Lost::Memory)
    } else {
        Ok(drawn)
    })
}

impl Checking<'_> {
    /// What the page draws, or what of it there is. None if nothing of it can be read, though there should be something.
    fn content(&mut self, all: &Object) -> Result<Option<Vec<u8>>, Fault> {
        // A page that draws nothing is a white one.
        if *all == Object::Null {
            return Ok(Some(Vec::new()));
        }
        let several = match all {
            Object::Ref(..) => self.file.follow(self.from, all)?.array().map(<[_]>::to_vec),
            other => other.array().map(<[_]>::to_vec),
        };
        let all = several.unwrap_or_else(|| vec![all.clone()]);
        let (mut content, mut is_there) = (Vec::new(), all.is_empty());
        for one in &all {
            let Object::Ref(number, _) = one else {
                self.drawn.is_unsure = true;
                continue;
            };
            let thing = self.file.thing(self.from, *number)?;
            let Some(thing) = thing.filter(|t| t.stream.is_some()) else {
                self.drawn.is_unsure = true;
                continue;
            };
            let most = CONTENT.saturating_sub(content.len()).max(1);
            match self.file.unpacked(self.from, &thing, most, true)? {
                Some((bytes, came)) => {
                    let is_part = came == Came::Part;
                    self.drawn.is_unsure |= is_part;
                    is_there |= !is_part || !bytes.is_empty();
                    content.extend(bytes);
                    content.push(b'\n');
                }
                // Windows may know more of it.
                None => is_there = true,
            }
        }
        Ok(is_there.then_some(content))
    }

    /// Pictures, and what is drawn like one, as far as `content` has them.
    fn things(&mut self, resources: &Object, content: &[u8], depth: usize) -> Result<(), Fault> {
        let resources = self.file.follow(self.from, resources)?;
        let Some(resources) = resources.dict() else {
            return Ok(());
        };
        let things = self.file.follow(self.from, resources.get(b"XObject"))?;
        let drawn = drawn(content);
        for (name, value) in things.dict().map_or(&[][..], |d| &d.0) {
            let Object::Ref(number, _) = value else {
                continue;
            };
            if !drawn.contains(name) || self.seen.len() >= THINGS || !self.seen.insert(*number) {
                continue;
            }
            let thing = self.file.thing(self.from, *number)?;
            let Some(thing) = thing.filter(|t| t.stream.is_some()) else {
                self.drawn.is_unsure = true;
                continue;
            };
            let Some(dict) = thing.object.dict() else {
                continue;
            };
            // What is in another file is not looked for.
            self.drawn.is_unsure |= dict.has(b"F");
            if dict.get(b"Subtype").is(b"Image") {
                self.picture(dict)?;
            } else if dict.get(b"Subtype").is(b"Form") && depth < DEEP {
                self.form(&thing, dict, depth)?;
            }
        }
        Ok(())
    }

    fn form(&mut self, thing: &Thing, dict: &Dict, depth: usize) -> Result<(), Fault> {
        let most = CONTENT / 4;
        if let Some((content, came)) = self.file.unpacked(self.from, thing, most, true)? {
            self.drawn.is_unsure |= came == Came::Part;
            self.things(&dict.get(b"Resources").clone(), &content, depth + 1)?;
        }
        Ok(())
    }

    /// How much memory it takes.
    fn picture(&mut self, dict: &Dict) -> Result<(), Fault> {
        let mut of = |name: &[u8]| -> Result<u64, Fault> {
            let is = self.file.follow(self.from, dict.get(name))?.int();
            Ok(is.and_then(|n| u64::try_from(n).ok()).unwrap_or(0))
        };
        let (w, h, bits) = (of(b"Width")?, of(b"Height")?, of(b"BitsPerComponent")?);
        let is_mask = *dict.get(b"ImageMask") == Object::Bool(true);
        let bits = if is_mask { 1 } else { bits.clamp(1, 16) };
        let colors = self.colors(dict.get(b"ColorSpace"))?;
        let row = w.saturating_mul(bits * colors).div_ceil(8);
        let raw = row.saturating_mul(h);
        let filter = self.file.follow(self.from, dict.get(b"Filter"))?;
        let last = filter.array().and_then(|a| a.last()).unwrap_or(&filter);
        // Those are read as they are drawn, and the others are there twice.
        let is_read_so = [&b"DCTDecode"[..], b"CCITTFaxDecode", b"JBIG2Decode"];
        let is_read_so = last.name().is_some_and(|n| is_read_so.contains(&n));
        let memory = raw.saturating_mul(if is_read_so { 1 } else { 2 });
        self.is_large |= memory > PICTURE;
        Ok(())
    }

    /// How many numbers there are for each dot, as far as it is easily told.
    fn colors(&mut self, space: &Object) -> Result<u64, Fault> {
        let space = self.file.follow(self.from, space)?;
        let first = space.array().and_then(|a| a.first()).unwrap_or(&space);
        Ok(match first.name().unwrap_or_default() {
            b"DeviceRGB" | b"CalRGB" | b"Lab" => 3,
            b"DeviceCMYK" => 4,
            b"DeviceN" => {
                let names = space.array().and_then(|a| a.get(1)).cloned();
                let names = self
                    .file
                    .follow(self.from, &names.unwrap_or(Object::Null))?;
                names.array().map_or(1, |all| all.len().max(1) as u64)
            }
            b"ICCBased" => {
                let profile = space.array().and_then(|a| a.get(1)).cloned();
                let profile = self
                    .file
                    .follow(self.from, &profile.unwrap_or(Object::Null))?;
                let colors = profile.dict().and_then(|d| d.get(b"N").int());
                colors.map_or(3, |n| n.clamp(1, 4) as u64)
            }
            _ => 1,
        })
    }

    fn notes(&mut self, all: &Object) -> Result<(), Fault> {
        let all = self.file.follow(self.from, all)?;
        for note in all.array().unwrap_or_default().iter().take(THINGS) {
            let note = self.file.follow(self.from, note)?;
            let kind = note.dict().map(|d| d.get(b"Subtype"));
            self.drawn.has_files |= kind.is_some_and(|k| k.is(b"FileAttachment"));
        }
        Ok(())
    }
}

/// The names before a `Do`, which are what is drawn. What only looks like one, in a text or in the dots of a picture, is none.
fn drawn(content: &[u8]) -> HashSet<Vec<u8>> {
    let mut reader = Reader::new(content, 0, true);
    let (mut all, mut name, mut length) = (HashSet::new(), None, None);
    loop {
        reader.skip();
        let Some(next) = content.get(reader.at) else {
            return all;
        };
        let last = name.take();
        match next {
            b'/' => match reader.object() {
                Ok(Object::Name(is)) => name = Some(is),
                _ => return all,
            },
            // One that does not end takes all the rest with it.
            b'(' if reader.object().is_err() => return all,
            b'(' => {}
            b if !is_regular(*b) => reader.at += 1,
            _ => match (reader.word(), last) {
                (Ok(b"Do"), Some(name)) => {
                    all.insert(name);
                }
                (Ok(b"BI"), _) => length = plain(&inline(&mut reader)),
                (Ok(b"ID"), _) => match dots(&content[reader.at..], length.take()) {
                    Some(length) => reader.at += length,
                    None => return all,
                },
                (Ok(_), _) => {}
                (Err(_), _) => return all,
            },
        }
    }
}

/// What is said of a picture that is in the content itself, up to its `ID`.
fn inline(reader: &mut Reader) -> Dict {
    let mut dict = Dict::default();
    loop {
        reader.skip();
        if reader.bytes.get(reader.at) != Some(&b'/') {
            return dict;
        }
        let (Ok(Object::Name(name)), Ok(value)) = (reader.object(), reader.object()) else {
            return dict;
        };
        dict.set(&name, value);
    }
}

/// How long its dots are, if they are there as they are.
fn plain(dict: &Dict) -> Option<usize> {
    let of = |long: &[u8], short: &[u8]| match dict.get(long) {
        Object::Null => dict.get(short).clone(),
        is => is.clone(),
    };
    let int = |long: &[u8], short: &[u8]| usize::try_from(of(long, short).int()?).ok();
    if of(b"Filter", b"F") != Object::Null {
        return None;
    }
    let bits = if of(b"ImageMask", b"IM") == Object::Bool(true) {
        1
    } else {
        let space = of(b"ColorSpace", b"CS");
        let first = space.array().and_then(<[_]>::first).unwrap_or(&space);
        let colors = match first.name()? {
            b"DeviceGray" | b"G" | b"Indexed" | b"I" => 1,
            b"DeviceRGB" | b"RGB" => 3,
            b"DeviceCMYK" | b"CMYK" => 4,
            _ => return None,
        };
        int(b"BitsPerComponent", b"BPC")?.checked_mul(colors)?
    };
    let row = int(b"Width", b"W")?.checked_mul(bits)?.div_ceil(8);
    row.checked_mul(int(b"Height", b"H")?)
}

/// How long the dots are that come after `ID`, with the `EI` behind them. Where `length` does not say so, only what is around
/// it does.
fn dots(rest: &[u8], length: Option<usize>) -> Option<usize> {
    let is_free = |b: Option<&u8>| b.is_none_or(|b| !is_regular(*b));
    // One byte is between `ID` and them.
    let known = length.and_then(|length| {
        let mut end = length.checked_add(1)?;
        while rest.get(end).is_some_and(|b| is_space(*b)) {
            end += 1;
        }
        let is_it = rest.get(end..)?.starts_with(b"EI") && is_free(rest.get(end + 2));
        is_it.then_some(end + 2)
    });
    let is_one = |at: usize| {
        if at == 0 || !is_space(rest[at - 1]) || !is_free(rest.get(at + 2)) {
            return false;
        }
        let mut reader = Reader::new(rest, at + 2, true);
        reader.skip();
        // Anything may be in a remark or a text.
        let after = rest[reader.at..].iter().take(10);
        let mut after = after.take_while(|b| !b"%(".contains(b));
        after.all(|b| is_space(*b) || (b' '..=b'~').contains(b))
    };
    let looks = || memmem::find_iter(rest, b"EI").find(|at| is_one(*at));
    known.or_else(|| looks().map(|at| at + 2))
}

/// Files that are attached to this one, and whether it is a form that needs a program of its own.
pub fn whole(
    file: &mut File,
    from: &mut dyn Bytes,
    catalog: Option<&Dict>,
) -> Result<(bool, bool), Fault> {
    let Some(catalog) = catalog else {
        return Ok((false, false));
    };
    let names = file.follow(from, catalog.get(b"Names"))?;
    let files = names.dict().map(|n| n.get(b"EmbeddedFiles").clone());
    let files = file.follow(from, &files.unwrap_or(Object::Null))?;
    let has_any = |files: &Dict| {
        [&b"Names"[..], b"Kids"]
            .iter()
            .any(|name| match files.get(name) {
                Object::Array(all) => !all.is_empty(),
                other => *other != Object::Null,
            })
    };
    let has_files = files.dict().is_some_and(has_any) || catalog.has(b"AF");
    let form = file.follow(from, catalog.get(b"AcroForm"))?;
    // One that has fields of its own as well shows them, and works without that.
    let has_other = form.dict().is_some_and(|f| f.has(b"XFA"));
    let needs = file.follow(from, catalog.get(b"NeedsRendering"))? == Object::Bool(true);
    let fields = form.dict().map(|f| f.get(b"Fields").clone());
    let fields = file.follow(from, &fields.unwrap_or(Object::Null))?;
    let is_empty = fields.array().is_none_or(<[_]>::is_empty);
    Ok((has_files, has_other && (needs || is_empty)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_drawn_counts() {
        let is = |content: &[u8]| {
            let mut all: Vec<_> = drawn(content)
                .into_iter()
                .map(|n| String::from_utf8(n).unwrap())
                .collect();
            all.sort();
            all.join(" ")
        };
        assert_eq!(is(b"q /Im1 Do Q/Im2\nDo"), "Im1 Im2");
        assert_eq!(is(b"/I#6d1 Do"), "Im1", "written in another way");
        assert_eq!(is(b"% /Im1 Do\n(a \\( /Im2 Do) Tj [(/Im3 Do)] TJ"), "");
        assert_eq!(is(b"/Im1 gs /Im2 1 Do [/Im3] Do /Im4 Done"), "");
        let picture = b"BI /W 9 ID \x00 /Im1 Do ( EI\x90 \xff EI Q /Im2 Do";
        assert_eq!(is(picture), "Im2");
        for (dots, name) in [
            (
                &b"/W 5 /H 1 /BPC 8 /CS /G ID xEI ( EI"[..],
                "it is not alone",
            ),
            (b"/W 5 /H 1 /BPC 8 /CS /G ID  EI ( EI", "it is not the end"),
            (b"/W 9 /H 9 /IM true ID  EI (5678901234567\nEI", "bits"),
            (b"/W 1 /H 1 /BPC 8 /CS /Its ID  (EI \x90 EI", "not known"),
            (b"/W 5 /H 1 /BPC 8 /CS /G /F /Fl ID \x90( EI", "packed"),
            (b"/W 70 /H 1 /BPC 8 /CS /G ID ( EI", "it is not so long"),
        ] {
            for after in [
                &b" /Im1 Do"[..],
                b" %\x80\n/Im1 Do",
                b" Q (\x80) Tj /Im1 Do",
            ] {
                let all = [b"BI ", dots, after].concat();
                assert_eq!(is(&all), "Im1", "{name}");
            }
        }
        assert_eq!(is(b"/Im1 Do (never ends /Im2 Do"), "Im1");
        assert_eq!(is(b"/Im1 Do BI ID /Im2 Do"), "Im1");
        assert_eq!(is(b"<< /A /B >> BDC <4f> > ) } /Im1 Do"), "Im1");
    }
}
