//! `ft-store`: the store's build tool. Four commands, no options file:
//!
//!     ft-store pack  --plugin <folder with plugin.json> --exe <built .exe> [--icon <png>] [--extra <file>]... --out <dir>
//!     ft-store verify <zip>...
//!     ft-store index --out <index.json> [--store <plugins folder> --images <folder> [--front <folder>]] <zip>...
//!     ft-store check [<plug-in's id>]...
//!
//! `pack` writes `<id>-<version>.zip` into `--out` with every file at the zip's root (`plugin.json`, the `.exe`
//! under the manifest's `entry` name, the icon, the extras), stored or deflated, nothing else; `verify` reads a zip
//! with the very reader FinalTools installs with ([`zip`]) and then checks what the installer checks;
//! `index` reads each zip's `plugin.json`, hashes the zip and writes `index.json` with the download address each
//! package will have on this repository's Releases, refusing an index whose written bytes are over the limit. With
//! `--store`, what `<plugins folder>/<id>/store/store.json` says becomes the entry's `page`, and its screenshots are
//! written into `--images` under the names the index gives them ([`Told`]). `--front` is the folder of `front.json`, with
//! the news of FinalTools itself and the collections ([`cards`]); it is for an index of every plug-in, which the
//! collections may name any of. `check` looks at what the store would show of those in `plugins`, without packages;
//! without an id, at all of them and at `store/front.json`. It is run in the repository's folder.
//! Signing (`index.json.sig`) is the release script's with the release key, which this tool never touches.
//!
//! The formats are `docs/store.md`'s.

#![forbid(unsafe_code)]

mod cards;
/// The very rules FinalTools holds a card and a collection to; `page` names this one, and this one it.
#[allow(dead_code)]
#[path = "../../../vendor/ft-plugin-store/news.rs"]
mod news;
/// The very rules FinalTools holds a page to.
#[allow(dead_code)]
#[path = "../../../vendor/ft-plugin-store/page.rs"]
mod page;
/// The very file FinalTools reads packages with, tests and writer included.
#[allow(dead_code)]
#[path = "../../../vendor/ft-plugin-store/zip.rs"]
mod zip;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub use self::zip::is_plain_name as is_entry_name;
use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, ZipWriter};
use cards::{Exact, Pictures};
use ft_plugin_core::manifest::{self, English, Plugin};
use news::{Collection, News};
use page::{Category, Image, Page, Shot};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The repository whose Releases hold the packages and the index.
pub const RELEASES: &str = "https://github.com/finalseries/FinalTools-plugins/releases/download";
pub const INDEX_VERSION: u32 = 1;
pub const MAX_ENTRIES: usize = 32;
pub const MAX_ENTRY_BYTES: u64 = 64 << 20;
pub const MAX_TOTAL_BYTES: u64 = 96 << 20;
pub const MAX_PACKAGE_BYTES: u64 = 64 << 20;
/// How the names of the Visual C++ runtime's DLLs begin.
const RUNTIME: &str = "vcruntime140";
pub const MAX_ICON_BYTES: u64 = 1 << 20;
pub const MAX_PLUGINS: usize = 500;
/// The index file as written, bytes, not a compact rendering of it.
pub const MAX_INDEX_BYTES: usize = 1 << 20;
/// The installer's limits on a package's archive (`ft-plugin-store`'s `package::LIMITS`).
pub const LIMITS: zip::Limits = zip::Limits {
    entries: MAX_ENTRIES,
    entry: MAX_ENTRY_BYTES,
    total: MAX_TOTAL_BYTES,
    ratio: 100,
};

/// `index.json`.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Index {
    pub v: u32,
    /// Unix seconds.
    pub generated: u64,
    pub plugins: Vec<Entry>,
    /// What is new in FinalTools itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub news: Vec<News>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<Collection>,
}

/// One plug-in in the index. Every field but `api`, `icon` and `package` is the package's `plugin.json` field,
/// byte for byte: FinalTools refuses a package whose manifest differs from its index entry.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub api: u32,
    pub keywords: Vec<String>,
    /// Whether it has a panel; left out when it has.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub panel: bool,
    /// Whether it is kept running with FinalTools; left out when it is not.
    #[serde(default, skip_serializing_if = "is_no")]
    pub background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(
        default,
        deserialize_with = "manifest::object",
        skip_serializing_if = "Option::is_none"
    )]
    pub en: Option<English>,
    /// What the store's page of it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
    pub package: Package,
}

/// `plugins/<id>/store/store.json`: what the store shows of a plug-in besides its manifest. It is not in the package, so
/// words and screenshots change without a new version.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    /// The version `changes` and `released` are of; the package's, or it is out of date.
    version: String,
    released: String,
    summary: String,
    #[serde(default, deserialize_with = "cards::said_word")]
    category: Option<Category>,
    /// Whether it connects to anything, the local network too. Left out while that is not known.
    #[serde(default, deserialize_with = "cards::said")]
    online: Option<bool>,
    features: Vec<String>,
    changes: Vec<String>,
    /// Its card on the store's first page, with file names where the index has pictures ([`cards::card`]).
    #[serde(default, deserialize_with = "cards::said")]
    news: Option<Exact>,
    #[serde(default)]
    needs: String,
    #[serde(default)]
    network: String,
    #[serde(default)]
    running: String,
    #[serde(default)]
    cost: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    shots: Vec<ToldShot>,
    /// The same in English. Its screenshots are those of the English interface; without any, the ones above are shown.
    #[serde(default, deserialize_with = "manifest::object")]
    en: Option<ToldInEnglish>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToldInEnglish {
    summary: String,
    features: Vec<String>,
    changes: Vec<String>,
    #[serde(default)]
    needs: String,
    #[serde(default)]
    network: String,
    #[serde(default)]
    running: String,
    #[serde(default)]
    cost: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    shots: Vec<ToldShot>,
}

impl ToldInEnglish {
    /// Whether it says each thing the Chinese says, and nothing else: a line that was added to one alone is told.
    fn is_all_of(&self, told: &Told) -> bool {
        let lines = [
            (&self.needs, &told.needs),
            (&self.network, &told.network),
            (&self.running, &told.running),
            (&self.cost, &told.cost),
            (&self.note, &told.note),
        ];
        self.features.len() == told.features.len()
            && self.changes.len() == told.changes.len()
            && (self.shots.is_empty() || self.shots.len() == told.shots.len())
            && lines.iter().all(|(en, zh)| en.is_empty() == zh.is_empty())
    }
}

/// A `.png` beside `store.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToldShot {
    file: String,
    title: String,
}

/// The Release that holds the index, and the screenshots with it.
const INDEX_TAG: &str = "store-index";
const STORE_FILE: &str = "store.json";
/// The file that keeps a plug-in from people, in its folder.
const UNRELEASED: &str = "UNRELEASED";
/// The longest side of a picture FinalTools decodes for the store (`ft-ui`, `SENT_SIDE`).
const MAX_SHOT_SIDE: u32 = 4096;

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_no(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Package {
    pub url: String,
    pub size: u64,
    /// Lower-case hex of the zip's SHA-256.
    pub sha256: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ft-store: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("pack") => {
            let mut plugin = None;
            let mut exe = None;
            let mut icon = None;
            let mut extras = Vec::new();
            let mut out = None;
            let mut i = 1;
            while i < args.len() {
                let value = args.get(i + 1).ok_or_else(|| format!("{} needs a value", args[i]))?;
                match args[i].as_str() {
                    "--plugin" => plugin = Some(PathBuf::from(value)),
                    "--exe" => exe = Some(PathBuf::from(value)),
                    "--icon" => icon = Some(PathBuf::from(value)),
                    "--extra" => extras.push(PathBuf::from(value)),
                    "--out" => out = Some(PathBuf::from(value)),
                    other => return Err(format!("unknown option {other}")),
                }
                i += 2;
            }
            let path = pack(&plugin.ok_or("--plugin is required")?, &exe.ok_or("--exe is required")?, icon.as_deref(), &extras, &out.ok_or("--out is required")?)?;
            println!("{}", path.display());
            Ok(())
        }
        Some("verify") => {
            if args.len() < 2 {
                return Err("verify needs at least one zip".into());
            }
            for zip in &args[1..] {
                let p = verify(Path::new(zip))?;
                println!("{zip}: {} {} ok", p.id, p.version);
            }
            Ok(())
        }
        Some("index") => {
            let (mut out, mut store, mut images, mut front) = (None, None, None, None);
            let mut zips = Vec::new();
            let mut i = 1;
            while i < args.len() {
                let of = match args[i].as_str() {
                    "--out" => &mut out,
                    "--store" => &mut store,
                    "--images" => &mut images,
                    "--front" => &mut front,
                    _ => {
                        zips.push(PathBuf::from(&args[i]));
                        i += 1;
                        continue;
                    }
                };
                *of = Some(PathBuf::from(
                    args.get(i + 1)
                        .ok_or_else(|| format!("{} needs a value", args[i]))?,
                ));
                i += 2;
            }
            let out = out.ok_or("--out is required")?;
            let pages = match (store.as_deref(), images.as_deref()) {
                (Some(store), Some(images)) => Some((store, images)),
                (None, None) => None,
                _ => return Err("--store and --images go together".into()),
            };
            let mut index = index(&zips, now(), pages)?;
            if let Some(front) = front {
                let images = images.ok_or("--front needs --store and --images")?;
                add_front(&mut index, &front, &images)?;
            }
            let text = render(&index)?;
            std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("{}: {} plug-in(s)", out.display(), index.plugins.len());
            Ok(())
        }
        Some("check") => {
            let all = check(Path::new("plugins"), Path::new("store"), &args[1..])?;
            let off = all.iter().filter(|one| one.is_err()).count();
            for one in all {
                match one {
                    Ok(good) => println!("{good}"),
                    Err(e) => eprintln!("OFF {e}"),
                }
            }
            if off > 0 {
                return Err(format!("{off} off"));
            }
            Ok(())
        }
        _ => Err("usage: ft-store pack --plugin <dir> --exe <file> [--icon <png>] [--extra <file>]... --out <dir> | ft-store verify <zip>... | ft-store index --out <index.json> [--store <dir> --images <dir> [--front <dir>]] <zip>... | ft-store check [<id>]...".into()),
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Pack a plug-in: `plugin.json` from `folder`, the program as the manifest's `entry`, the icon as the manifest's
/// `icon`, extras under their file names. Returns the zip's path, `<out>/<id>-<version>.zip`.
pub fn pack(
    folder: &Path,
    exe: &Path,
    icon: Option<&Path>,
    extras: &[PathBuf],
    out: &Path,
) -> Result<PathBuf, String> {
    let manifest_path = folder.join(manifest::FILE);
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let plugin =
        manifest::decode(&text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let program = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    if !is_program(&program) {
        return Err(format!(
            "{} is not a program for 64-bit Windows",
            exe.display()
        ));
    }
    let dlls =
        dlls(&program).ok_or_else(|| format!("{}: its imports cannot be read", exe.display()))?;
    if let Some(dll) = dlls.iter().find(|d| d.starts_with(RUNTIME)) {
        return Err(format!("{} needs {dll}, which is not on every computer; build it in this repository, whose .cargo/config.toml links the C runtime in", exe.display()));
    }
    if !is_called(&program, &plugin) {
        let en = plugin
            .en
            .as_ref()
            .map(|en| format!(", {} in English", en.name));
        return Err(format!(
            "{} does not tell Windows that it is {}{}: call program_about::embed in the plug-in's build.rs",
            exe.display(),
            plugin.name,
            en.unwrap_or_default()
        ));
    }
    let mut files: Vec<(String, Vec<u8>)> = vec![
        (manifest::FILE.to_string(), text.into_bytes()),
        (plugin.entry.clone(), program),
    ];
    match (&plugin.icon, icon) {
        (Some(name), Some(path)) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if bytes.len() as u64 > MAX_ICON_BYTES || !bytes.starts_with(&[0x89, b'P', b'N', b'G'])
            {
                return Err(format!("{} is not a PNG under 1 MiB", path.display()));
            }
            files.push((name.clone(), bytes));
        }
        (Some(name), None) => {
            return Err(format!(
                "plugin.json names the icon {name}; pass it with --icon"
            ))
        }
        (None, Some(_)) => return Err("--icon given but plugin.json names no icon".into()),
        (None, None) => {}
    }
    for extra in extras {
        let name = extra
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: no file name", extra.display()))?;
        let bytes = std::fs::read(extra).map_err(|e| format!("{}: {e}", extra.display()))?;
        files.push((name.to_string(), bytes));
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let path = out.join(package_file(&plugin));
    let mut writer =
        ZipWriter::new(File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?);
    // Release each input before verification inflates the package again.
    for (name, bytes) in files {
        if !is_entry_name(&name) {
            return Err(format!("{name:?} is not a name a package entry may have"));
        }
        // Already-compressed bytes (the icon) are stored; everything else is deflated.
        let method = if name.ends_with(".png") {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(false);
        writer
            .start_file(name.as_str(), options)
            .map_err(|e| e.to_string())?;
        writer.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    writer.finish().map_err(|e| e.to_string())?;
    verify(&path)?;
    Ok(path)
}

/// `<id>-<version>.zip`.
pub fn package_file(plugin: &Plugin) -> String {
    format!("{}-{}.zip", plugin.id, plugin.version)
}

/// `<id>-v<version>`, the Release the package is attached to.
pub fn package_tag(plugin: &Plugin) -> String {
    format!("{}-v{}", plugin.id, plugin.version)
}

/// As FinalTools has it (`crates/ft-plugin-store/src/package.rs`).
///
/// Whether these are the bytes of a program Windows starts on x64: `MZ`, then at the place offset 0x3C names `PE\0\0`, a
/// COFF header for x64 of an executable image that is not a DLL, a PE32+ optional header for the Windows desktop or
/// console (not a driver's or a firmware's) with room for the directories it counts, and one to 96 sections whose table
/// and data are all there. A mistake in packing, a file cut short among them, is
/// told at install, not at the first use; it says nothing of what the program does.
/// <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>
pub fn is_program(bytes: &[u8]) -> bool {
    const X64: u16 = 0x8664;
    const EXECUTABLE: u16 = 0x0002;
    const DLL: u16 = 0x2000;
    const PE32_PLUS: u16 = 0x20b;
    /// Up to its directories, of 8 bytes each.
    const OPTIONAL: usize = 112;
    /// `IMAGE_SUBSYSTEM_WINDOWS_GUI` and `IMAGE_SUBSYSTEM_WINDOWS_CUI`.
    const SUBSYSTEMS: [u16; 2] = [2, 3];
    const MAX_SECTIONS: usize = 96;
    const SECTION: usize = 40;
    let part = |offset: usize, len: usize| bytes.get(offset..offset.checked_add(len)?);
    let word = |offset: usize| Some(u16::from_le_bytes(part(offset, 2)?.try_into().ok()?));
    let long =
        |offset: usize| usize::try_from(u32::from_le_bytes(part(offset, 4)?.try_into().ok()?)).ok();
    let whole = || {
        let pe = long(0x3c)?;
        let coff = part(pe, 24)?;
        let kind = word(pe + 22)?;
        if !coff.starts_with(b"PE\0\0")
            || word(pe + 4)? != X64
            || kind & (EXECUTABLE | DLL) != EXECUTABLE
        {
            return None;
        }
        let (sections, optional, size) = (
            usize::from(word(pe + 6)?),
            pe + 24,
            usize::from(word(pe + 20)?),
        );
        part(optional, size)?;
        if size < OPTIONAL
            || word(optional)? != PE32_PLUS
            || !SUBSYSTEMS.contains(&word(optional + 68)?)
            || long(optional + OPTIONAL - 4)? > (size - OPTIONAL) / 8
        {
            return None;
        }
        // `SectionAlignment`, `FileAlignment`, `SizeOfImage`: how it is laid out in memory, and how much of that it needs.
        let (section, file, image) = (
            long(optional + 32)?,
            long(optional + 36)?,
            long(optional + 56)?,
        );
        if !section.is_power_of_two() || !file.is_power_of_two() || section < file || image == 0 {
            return None;
        }
        let table = part(optional + size, sections * SECTION)?;
        let there = |section: &[u8]| {
            let at = |offset: usize| {
                Some(u32::from_le_bytes(section.get(offset..offset + 4)?.try_into().ok()?) as usize)
            };
            let (size, from) = (at(16)?, at(20)?);
            (size == 0 || part(from, size).is_some()).then_some(())
        };
        ((1..=MAX_SECTIONS).contains(&sections)
            && table
                .as_chunks::<SECTION>()
                .0
                .iter()
                .all(|s| there(s).is_some()))
        .then_some(())
    };
    bytes.starts_with(b"MZ") && whole().is_some()
}

/// Where things are in the file of a program ([`is_program`]).
/// <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>
struct Layout<'a> {
    program: &'a [u8],
    optional: usize,
    /// Its table of sections, and how many there are.
    table: usize,
    sections: usize,
}

impl<'a> Layout<'a> {
    fn of(program: &'a [u8]) -> Option<Layout<'a>> {
        let pe = long(program, 0x3c)?;
        let optional = pe + 24;
        Some(Layout {
            program,
            optional,
            table: optional + word(program, pe + 20)?,
            sections: word(program, pe + 6)?,
        })
    }

    /// What is at `rva` in memory, up to the end of what the file has of its section.
    fn at(&self, rva: usize) -> Option<&'a [u8]> {
        const SECTION: usize = 40;
        (0..self.sections).find_map(|n| {
            let section = self.table + n * SECTION;
            let within = rva.checked_sub(long(self.program, section + 12)?)?;
            let size = long(self.program, section + 16)?;
            let from = long(self.program, section + 20)?;
            (within < size).then(|| self.program.get(from + within..from + size))?
        })
    }

    /// Where one of its directories is in memory. 0 when it has none.
    fn directory(&self, number: usize) -> Option<usize> {
        /// Up to its directories, of 8 bytes each.
        const OPTIONAL: usize = 112;
        if number >= long(self.program, self.optional + OPTIONAL - 4)? {
            return Some(0);
        }
        long(self.program, self.optional + OPTIONAL + number * 8)
    }
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    let two = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_le_bytes(two.try_into().ok()?)))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(four.try_into().ok()?)).ok()
}

/// Whether Windows shows this program under the plug-in's name: its one name, or where it has another in English, each in a
/// Windows of that language.
fn is_called(program: &[u8], plugin: &Plugin) -> bool {
    let Some(told) = described(program) else {
        return false;
    };
    let name = plugin.name.as_str();
    let Some(en) = plugin
        .en
        .as_ref()
        .map(|en| &en.name)
        .filter(|en| *en != name)
    else {
        return matches!(&told[..], [(_, only)] if only == name);
    };
    // The language without the country.
    let in_language = |wanted: u16| told.iter().filter(move |(l, _)| l & 0x3ff == wanted);
    // The ones of the two that people have most: with that of another country alone Windows may show either.
    let has = |language: u16| told.iter().any(|(l, _)| *l == language);
    has(0x804)
        && has(0x409)
        && in_language(4).count() + in_language(9).count() == told.len()
        && in_language(4).all(|(_, n)| n == name)
        && in_language(9).all(|(_, n)| n == en)
}

/// The `FileDescription` in a program's version information for each language of Windows it has one for: what the volume
/// plug-in, Windows' own mixer and the task manager show for it. None when one of those says it is in several.
/// <https://learn.microsoft.com/en-us/windows/win32/menurc/vs-versioninfo>
fn described(program: &[u8]) -> Option<Vec<(u16, String)>> {
    let layout = Layout::of(program)?;
    let resources = layout.at(Some(layout.directory(2)?).filter(|rva| *rva != 0)?)?;
    const DEEPER: usize = 1 << 31;
    // What a directory has by number, and where each leads. What it has by name comes before those.
    let listed = |at: usize| -> Option<Vec<(usize, usize)>> {
        let named = word(resources, at + 12)?;
        let entries = named..named + word(resources, at + 14)?;
        let entry = |n| {
            let e = at + 16 + n * 8;
            Some((long(resources, e)?, long(resources, e + 4)?))
        };
        let all: Vec<_> = entries.map(entry).collect::<Option<_>>()?;
        // Windows looks one up as in a sorted list, and would miss one that is out of place.
        all.is_sorted_by(|(a, _), (b, _)| a < b).then_some(all)
    };
    let within = |at: usize, wanted: usize| {
        let (_, next) = listed(at)?.into_iter().find(|(n, _)| *n == wanted)?;
        (next & DEEPER != 0).then_some(next & !DEEPER)
    };
    // `RT_VERSION`, and `VS_VERSION_INFO`.
    let of_languages = within(within(0, 16)?, 1)?;
    // A language has no name.
    let of_languages =
        listed(of_languages).filter(|_| word(resources, of_languages + 12) == Some(0))?;
    let one = |(language, at): (usize, usize)| {
        let at = Some(at).filter(|at| at & DEEPER == 0)?;
        let version = layout.at(long(resources, at)?)?;
        let version = version.get(..long(resources, at + 4)?)?;
        // A larger one is of no language.
        Some((u16::try_from(language).ok()?, description(version)?))
    };
    of_languages.into_iter().map(one).collect()
}

/// The `FileDescription` of one version information, in the one language it says it has.
fn description(version: &[u8]) -> Option<String> {
    let parts = &blocks(version).into_iter().next()?.within;
    let part = |name: &str| blocks(parts).into_iter().find(|b| b.key == name);
    let languages = part("VarFileInfo")?;
    let languages = blocks(languages.within)
        .into_iter()
        .find(|b| b.key == "Translation")?;
    let tables = blocks(part("StringFileInfo")?.within);
    let [language] = languages.value.as_chunks::<4>().0 else {
        return None;
    };
    let language = format!("{:04x}{:04x}", word(language, 0)?, word(language, 2)?);
    let table = tables
        .iter()
        .find(|t| t.key.eq_ignore_ascii_case(&language))?;
    let told = blocks(table.within)
        .into_iter()
        .find(|b| b.key == "FileDescription")?;
    Some(text(told.value))
}

/// One part of a program's version information.
struct Block<'a> {
    key: String,
    value: &'a [u8],
    within: &'a [u8],
}

/// Those that follow one another in `bytes`, up to one that is not whole. Each begins at a multiple of four bytes, as do its
/// value and what is within.
fn blocks(bytes: &[u8]) -> Vec<Block<'_>> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some((block, length)) = block(bytes.get(at..).unwrap_or_default()) {
        all.push(block);
        at += length.next_multiple_of(4);
    }
    all
}

/// The first, and its length.
fn block(bytes: &[u8]) -> Option<(Block<'_>, usize)> {
    const HEAD: usize = 6;
    let length = word(bytes, 0)?;
    let whole = bytes.get(..length)?;
    let named = whole.get(HEAD..)?.as_chunks::<2>().0;
    let end = named.iter().position(|unit| *unit == [0, 0])?;
    // Counted in characters for a text.
    let unit = if word(whole, 4)? == 1 { 2 } else { 1 };
    let value = (HEAD + end * 2 + 2).next_multiple_of(4);
    let after = value + word(whole, 2)? * unit;
    let block = Block {
        key: text(&whole[HEAD..]),
        value: whole.get(value..after).unwrap_or_default(),
        within: whole.get(after.next_multiple_of(4)..).unwrap_or_default(),
    };
    Some((block, length))
}

/// A text in UTF-16, up to its zero.
fn text(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units
        .map(|u| u16::from_le_bytes(*u))
        .take_while(|u| *u != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The DLLs a program ([`is_program`]) names in its import table and its delay-load import table, in lower case. None when
/// a table is not where the program says it is.
/// <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#the-idata-section>
fn dlls(program: &[u8]) -> Option<Vec<String>> {
    /// The number of each directory, the size of one of its records, and where in that the DLL's name is told.
    const TABLES: [(usize, usize, usize); 2] = [(1, 20, 12), (13, 32, 4)];
    let layout = Layout::of(program)?;
    let mut names = Vec::new();
    for (directory, record, name) in TABLES {
        let rva = layout.directory(directory)?;
        if rva == 0 {
            continue;
        }
        let table = layout.at(rva)?;
        let mut at = 0;
        // A record without a name ends the table.
        while let Some(name) = Some(long(table, at + name)?).filter(|name| *name != 0) {
            let text = layout.at(name)?;
            let text = &text[..text.iter().position(|b| *b == 0)?];
            names.push(String::from_utf8_lossy(text).to_ascii_lowercase());
            at += record;
        }
    }
    Some(names)
}

/// The checks FinalTools makes before it installs a package, so a bad one is caught here first: the archive through
/// the installer's own reader (zip64, repeated names in any case, methods, the ratio, sizes, CRC), then the
/// manifest and the files it names. Returns the checked manifest.
pub fn verify(path: &Path) -> Result<Plugin, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (plugin, _) = verify_bytes(&bytes, path.file_name().and_then(|n| n.to_str()))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(plugin)
}

/// [`verify`] on bytes already read; `file_name` is checked against `<id>-<version>.zip` when given. Returns the
/// checked manifest and the archive's entries.
pub fn verify_bytes(
    bytes: &[u8],
    file_name: Option<&str>,
) -> Result<(Plugin, Vec<zip::Entry>), String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(format!(
            "{} bytes; a package is 1 byte to 64 MiB",
            bytes.len()
        ));
    }
    let entries = zip::read(bytes, &LIMITS).map_err(|r| r.to_string())?;
    if entries.is_empty() {
        return Err("no entries".into());
    }
    let find = |n: &str| entries.iter().find(|e| e.name == n);
    let text = find(manifest::FILE).ok_or_else(|| format!("no {}", manifest::FILE))?;
    let text =
        std::str::from_utf8(&text.data).map_err(|_| "plugin.json is not UTF-8".to_string())?;
    let plugin = manifest::decode(text).map_err(|e| format!("plugin.json: {e}"))?;
    match find(&plugin.entry) {
        Some(e) if is_program(&e.data) => {}
        Some(_) => {
            return Err(format!(
                "{} is not a program for 64-bit Windows",
                plugin.entry
            ))
        }
        None => return Err(format!("the entry {} is not in the package", plugin.entry)),
    }
    if let Some(icon) = &plugin.icon {
        match find(icon) {
            Some(e)
                if e.data.starts_with(&[0x89, b'P', b'N', b'G'])
                    && e.data.len() as u64 <= MAX_ICON_BYTES => {}
            Some(_) => return Err(format!("{icon} is not a PNG under 1 MiB")),
            None => return Err(format!("the icon {icon} is not in the package")),
        }
    }
    let expected = package_file(&plugin);
    if let Some(name) = file_name {
        if name != expected {
            return Err(format!(
                "a package of {} {} is named {expected}",
                plugin.id, plugin.version
            ));
        }
    }
    Ok((plugin, entries))
}

/// The index of `zips`, each verified, with the download address each will have once released under its tag.
pub fn index(
    zips: &[PathBuf],
    generated: u64,
    pages: Option<(&Path, &Path)>,
) -> Result<Index, String> {
    if zips.is_empty() || zips.len() > MAX_PLUGINS {
        return Err(format!(
            "1 to {MAX_PLUGINS} packages make an index; {} given",
            zips.len()
        ));
    }
    let mut plugins = Vec::new();
    let mut ids = BTreeSet::new();
    let mut icons = BTreeMap::new();
    for zip in zips {
        let bytes = std::fs::read(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
        let (plugin, entries) = verify_bytes(&bytes, zip.file_name().and_then(|n| n.to_str()))
            .map_err(|e| format!("{}: {e}", zip.display()))?;
        if !ids.insert(plugin.id.clone()) {
            return Err(format!(
                "{}: a second package of {}",
                zip.display(),
                plugin.id
            ));
        }
        // Keep only the icon's metadata for the page. Reading the zip again would also
        // inflate the entire program a second time and could observe a different package.
        let tag = package_tag(&plugin);
        let file = package_file(&plugin);
        let icon = if let Some(name) = plugin.icon {
            let url = format!("{RELEASES}/{tag}/{name}");
            if pages.is_some() {
                let icon = entries
                    .iter()
                    .find(|e| e.name == name)
                    .ok_or_else(|| format!("{}: no icon", zip.display()))?;
                icons.insert(
                    plugin.id.clone(),
                    Image {
                        url: url.clone(),
                        size: icon.data.len() as u64,
                        sha256: sha256(&icon.data),
                    },
                );
            }
            Some(url)
        } else {
            None
        };
        drop(entries);
        plugins.push(Entry {
            id: plugin.id,
            name: plugin.name,
            version: plugin.version.to_string(),
            author: plugin.author,
            description: plugin.description,
            api: plugin.api,
            keywords: plugin.keywords,
            panel: plugin.panel,
            background: plugin.background,
            icon,
            en: plugin.en,
            page: None,
            package: Package {
                url: format!("{RELEASES}/{tag}/{file}"),
                size: bytes.len() as u64,
                sha256: sha256(&bytes),
            },
        });
    }
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let mut index = Index {
        v: INDEX_VERSION,
        generated,
        plugins,
        news: Vec::new(),
        collections: Vec::new(),
    };
    render(&index)?;
    if let Some((store, images)) = pages {
        add_pages(&mut index, icons, store, images)?;
    }
    Ok(index)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Gives each plug-in of `index` that has a `store.json` under `store` its page, and writes the pictures into `images`
/// under the names their addresses end with.
fn add_pages(
    index: &mut Index,
    mut icons: BTreeMap<String, Image>,
    store: &Path,
    images: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(images).map_err(|e| format!("{}: {e}", images.display()))?;
    for entry in &mut index.plugins {
        let folder = store.join(&entry.id).join("store");
        let icon = icons.remove(&entry.id);
        entry.page = page_of(&folder, &entry.id, &entry.version, icon, Some(images))?;
    }
    Ok(())
}

/// Gives `index` what `front` has for the store's first page.
fn add_front(index: &mut Index, front: &Path, images: &Path) -> Result<(), String> {
    let listed = |id: &str| index.plugins.iter().any(|p| p.id == id);
    (index.news, index.collections) = cards::front(front, Some(images), &listed)?;
    Ok(())
}

/// What `folder` tells of plug-in `id` at `version`, with the `icon` its package has. None when it has no `store.json`. The pictures are written into `images`, when there is one.
fn page_of(
    folder: &Path,
    id: &str,
    version: &str,
    icon: Option<Image>,
    images: Option<&Path>,
) -> Result<Option<Page>, String> {
    let file = folder.join(STORE_FILE);
    let off = |e: String| format!("{}: {e}", file.display());
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(off(e.to_string())),
    };
    let told: Told = cards::parse(&text).map_err(off)?;
    if told.version != version {
        return Err(off(format!(
            "it is about {}, and the package is {version}: say what is new",
            told.version
        )));
    }
    if told.en.as_ref().is_some_and(|en| !en.is_all_of(&told)) {
        return Err(off("the English says more or less than the Chinese".into()));
    }
    let pictures = Pictures {
        folder,
        of: id,
        out: images,
    };
    let take = |shots: Vec<ToldShot>| -> Result<Vec<Shot>, String> {
        let one = |shot: ToldShot| {
            let (image, _) = pictures.take(&shot.file).map_err(off)?;
            let title = shot.title;
            Ok(Shot { title, image })
        };
        shots.into_iter().map(one).collect()
    };
    let shots = take(told.shots)?;
    let en = told.en.map(|en| {
        Ok::<_, String>(page::English {
            shots: take(en.shots)?,
            summary: en.summary,
            features: en.features,
            changes: en.changes,
            needs: en.needs,
            network: en.network,
            running: en.running,
            cost: en.cost,
            note: en.note,
        })
    });
    let news = told
        .news
        .map(|written| cards::card(written, &pictures, Some(version)))
        .transpose()
        .map_err(|e| off(format!("news.{e}")))?;
    let page = Page {
        summary: told.summary,
        features: told.features,
        changes: told.changes,
        released: told.released,
        needs: told.needs,
        network: told.network,
        running: told.running,
        cost: told.cost,
        note: told.note,
        icon,
        shots,
        news,
        category: told.category,
        online: told.online,
        en: en.transpose()?,
    };
    page.check(&is_asset).map_err(|e| off(e.to_string()))?;
    Ok(Some(page))
}

/// Whether `url` is a file on this repository's Releases.
fn is_asset(url: &str) -> bool {
    url.strip_prefix(RELEASES)
        .and_then(|rest| rest.strip_prefix('/')?.split_once('/'))
        .is_some_and(|(tag, name)| is_entry_name(tag) && is_entry_name(name))
}

/// What the store would show of the plug-ins `ids` in `plugins`, a line for each: the card it has, or what is off. Without
/// ids, of all that are for people, and of the first page in `front`.
fn check(
    plugins: &Path,
    front: &Path,
    ids: &[String],
) -> Result<Vec<Result<String, String>>, String> {
    let version = |id: &str| -> Result<String, String> {
        let file = plugins.join(id).join(manifest::FILE);
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let plugin = manifest::decode(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if plugin.id != id {
            return Err(format!(
                "{}: its id is {}, not {id}",
                file.display(),
                plugin.id
            ));
        }
        Ok(plugin.version.to_string())
    };
    let page = |id: &String| {
        let page = page_of(
            &plugins.join(id).join("store"),
            id,
            &version(id)?,
            None,
            None,
        )?;
        let page = page.ok_or_else(|| format!("{id} has no {STORE_FILE}"))?;
        if page.category.is_none() {
            return Err(format!("{id} has no category"));
        }
        Ok(match page.news {
            Some(news) => format!("OK {id}: {:?} of {}, {}", news.kind, news.since, news.title),
            None => format!("OK {id}: no news"),
        })
    };
    if !ids.is_empty() {
        return Ok(ids.iter().map(page).collect());
    }
    let mut all = Vec::new();
    for folder in std::fs::read_dir(plugins).map_err(|e| format!("{}: {e}", plugins.display()))? {
        let folder = folder.map_err(|e| e.to_string())?;
        let for_people =
            folder.path().join(manifest::FILE).exists() && !folder.path().join(UNRELEASED).exists();
        all.extend(folder.file_name().into_string().ok().filter(|_| for_people));
    }
    all.sort();
    let mut told: Vec<_> = all.iter().map(page).collect();
    let listed = |id: &str| all.iter().any(|one| one == id);
    told.push(cards::front(front, None, &listed).map(|(news, together)| {
        let titles = news.iter().map(|n| &n.title);
        let titles: Vec<&str> = titles
            .chain(together.iter().map(|c| &c.title))
            .map(String::as_str)
            .collect();
        format!(
            "OK {}: {} of FinalTools itself, {} collections: {}",
            front.display(),
            news.len(),
            together.len(),
            titles.join(" / ")
        )
    }));
    Ok(told)
}

/// That FinalTools can show this picture: all of a PNG, no side longer than [`MAX_SHOT_SIDE`]. Its width and its height.
fn whole_png(bytes: &[u8]) -> Result<(u32, u32), String> {
    let off = |e: png::DecodingError| format!("not a whole PNG: {e}");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .map_err(off)?;
    let (width, height) = reader.info().size();
    if width.max(height) > MAX_SHOT_SIDE {
        return Err(format!(
            "{width} by {height}; FinalTools shows up to {MAX_SHOT_SIDE} on a side"
        ));
    }
    // Validate every scanline, including interlaced passes, without retaining the pixels.
    while reader.next_row().map_err(off)?.is_some() {}
    reader.finish().map_err(off)?;
    Ok((width, height))
}

/// `index.json` as it is written: indented, a newline at the end. FinalTools reads at most [`MAX_INDEX_BYTES`] of
/// the file, so the limit is measured on these bytes and not on a compact rendering.
pub fn render(index: &Index) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    text.push('\n');
    if text.len() > MAX_INDEX_BYTES {
        return Err(format!(
            "the index is {} bytes as written; FinalTools reads at most {MAX_INDEX_BYTES}",
            text.len()
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::zip::ZipArchive;

    const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

    /// A folder of this test's own under the system's temporary folder, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("ft-store-test-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ICON_FIELD: &str = ",\n  \"icon\": \"icon.png\"";
    const MANIFEST: &str = r#"{
  "api": 2,
  "id": "echo",
  "name": "Echo",
  "version": "0.2.0",
  "author": "FinalTools",
  "description": "测试用。",
  "keywords": ["echo", "回声"],
  "entry": "echo.exe",
  "background": true,
  "icon": "icon.png"
}
"#;

    /// As much of a program as is looked at.
    const PROGRAM: &[u8] = &{
        let mut b = [0u8; 0x100];
        (b[0], b[1], b[0x3c]) = (b'M', b'Z', 0x40);
        (b[0x40], b[0x41]) = (b'P', b'E');
        (b[0x44], b[0x45]) = (0x64, 0x86);
        // One section, after an optional header without directories; its 16 bytes are the last of the file.
        (b[0x46], b[0x54], b[0x56]) = (1, 112, 0x22);
        (b[0x58], b[0x59], b[0x58 + 68]) = (0x0b, 0x02, 3);
        // Aligned to 4096 and 512 bytes, two pages in memory.
        (b[0x58 + 33], b[0x58 + 37], b[0x58 + 57]) = (0x10, 0x02, 0x20);
        (b[0xc8 + 16], b[0xc8 + 20]) = (0x10, 0xf0);
        b
    };

    /// A program with these tables of DLLs, at 0x1000 in memory and 0x200 in the file.
    fn program_with(imported: &[&str], delayed: &[&str]) -> Vec<u8> {
        let mut b = PROGRAM[..0x58 + 112].to_vec();
        // Sixteen directories, then the section.
        (b[0x54], b[0x58 + 108]) = (240, 16);
        b.resize(0x200, 0);
        let mut put = |at: usize, value: usize| {
            b[at..at + 4].copy_from_slice(&u32::try_from(value).unwrap().to_le_bytes());
        };
        let section = 0x58 + 240;
        put(section + 12, 0x1000);
        put(section + 16, 0x1000);
        put(section + 20, 0x200);
        put(0x58 + 112 + 8, 0x1000);
        put(0x58 + 112 + 13 * 8, 0x1400);
        b.resize(0x1200, 0);
        let mut text = 0x800;
        for (names, table, record, name) in [(imported, 0, 20, 12), (delayed, 0x400, 32, 4)] {
            for (n, dll) in names.iter().enumerate() {
                let at = 0x200 + table + n * record + name;
                b[at..at + 4].copy_from_slice(&(0x1000 + text as u32).to_le_bytes());
                b[0x200 + text..][..dll.len()].copy_from_slice(dll.as_bytes());
                text += dll.len() + 1;
            }
        }
        b
    }

    /// One part of version information. A value of `kind` 1 is a text.
    fn part(key: &str, kind: u16, value: &[u8], within: &[Vec<u8>]) -> Vec<u8> {
        let line_up = |b: &mut Vec<u8>| b.resize(b.len().next_multiple_of(4), 0);
        let mut b = vec![0; 6];
        b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        line_up(&mut b);
        b.extend(value);
        for part in within {
            line_up(&mut b);
            b.extend(part);
        }
        let units = value.len() / if kind == 1 { 2 } else { 1 };
        for (at, n) in [(0, b.len()), (2, units), (4, usize::from(kind))] {
            b[at..at + 2].copy_from_slice(&u16::try_from(n).unwrap().to_le_bytes());
        }
        b
    }

    /// A program that says it speaks `language` and is `name` in 080404b0, as Windows' resource compiler writes it.
    fn program_named(name: &str, language: &[u8]) -> Vec<u8> {
        program_for(&[(0x409, name)], language)
    }

    /// The same with several names, each for a Windows in that language.
    fn program_for(names: &[(u32, &str)], language: &[u8]) -> Vec<u8> {
        let utf16 = |t: &str| -> Vec<u8> {
            t.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let version = |name: &str| {
            let strings = [
                part("CompanyName", 1, &utf16("x"), &[]),
                part("FileDescription", 1, &utf16(name), &[]),
            ];
            let table = part("080404b0", 1, &[], &strings);
            let translation = part("Translation", 0, language, &[]);
            let parts = [
                part("StringFileInfo", 1, &[], &[table]),
                part("VarFileInfo", 1, &[], &[translation]),
            ];
            part("VS_VERSION_INFO", 0, &[7; 52], &parts)
        };
        let mut b = program_with(&["KERNEL32.dll"], &[]);
        let rva = 0x1c00u32;
        b[0x58 + 112 + 16..][..4].copy_from_slice(&rva.to_le_bytes());
        // An icon first, and then the version: each level is a directory of 16 bytes, and entries of 8.
        let mut tree = vec![0u8; 0x100];
        let mut put = |at: usize, value: u32| {
            tree[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        let deeper = 1 << 31;
        for (at, value) in [
            (12, 2 << 16),
            (16, 3),
            (20, deeper | 0xf0),
            (24, 16),
            (28, deeper | 0x30),
            (0x30 + 12, 1 << 16),
            (0x30 + 16, 1),
            (0x30 + 20, deeper | 0x50),
            (0x50 + 12, (names.len() as u32) << 16),
        ] {
            put(at, value);
        }
        let mut versions = Vec::new();
        for (n, (language, name)) in names.iter().enumerate() {
            let (entry, data) = (0x50 + 16 + n * 8, 0x90 + n * 16);
            let version = version(name);
            put(entry, *language);
            put(entry + 4, data as u32);
            put(data, rva + 0x100 + versions.len() as u32);
            put(data + 4, version.len() as u32);
            versions.extend(version);
            versions.resize(versions.len().next_multiple_of(4), 0);
        }
        b.resize(b.len().max(0xf00 + versions.len()), 0);
        // The section is as long as it has to be.
        let length = (b.len() - 0x200) as u32;
        b[0x58 + 240 + 16..][..4].copy_from_slice(&length.to_le_bytes());
        b[0xe00..0xf00].copy_from_slice(&tree);
        b[0xf00..][..versions.len()].copy_from_slice(&versions);
        b
    }

    const CHINESE: &[u8] = &[0x04, 0x08, 0xb0, 0x04];

    #[test]
    fn a_program_is_called_what_its_version_information_says() {
        let program = program_named("音乐", CHINESE);
        assert!(is_program(&program));
        let described = |program: &[u8]| match &described(program)?[..] {
            [(_, only)] => Some(only.clone()),
            _ => None,
        };
        assert_eq!(described(&program).as_deref(), Some("音乐"));
        assert_eq!(dlls(&program).unwrap(), ["kernel32.dll"]);
        // Windows looks in the language it says it has.
        assert_eq!(described(&program_named("音乐", &[9, 4, 0xb0, 4])), None);
        // In several it may say several things.
        let both = [CHINESE, &[9, 4, 0xb0, 4]].concat();
        assert_eq!(described(&program_named("音乐", &both)), None);
        // An entry too many leads nowhere.
        let mut two = program.clone();
        two[0xe00 + 0x50 + 14] = 2;
        assert_eq!(super::described(&two), None);
        // By a name that is a number too, which Windows does not look at.
        let mut named = program_for(&[(0x409, "Music"), (0x804, "音乐")], CHINESE);
        assert_eq!(super::described(&named).unwrap().len(), 2);
        (named[0xe00 + 0x50 + 12], named[0xe00 + 0x50 + 14]) = (1, 1);
        assert_eq!(super::described(&named), None);
        // Its section ends in the middle of it, and the file goes on.
        let mut short = program.clone();
        short[0x58 + 240 + 16..][..4].copy_from_slice(&0xd80u32.to_le_bytes());
        assert!(is_program(&short));
        assert_eq!(described(&short), None);
        assert_eq!(described(PROGRAM), None);
        assert_eq!(described(&program_with(&[], &[])), None);
        // Cut anywhere, or with any byte of it another, it is read without a panic.
        for at in 0xe00..0x1100 {
            let _ = described(&program[..at]);
            for value in [0, 1, 0x7f, 0xff] {
                let mut broken = program.clone();
                broken[at] = value;
                let _ = described(&broken);
            }
        }
        // A real one, of Windows' own.
        let system = std::env::var("SystemRoot").unwrap();
        let real = std::fs::read(format!(r"{system}\explorer.exe")).unwrap();
        assert!(described(&real).is_some_and(|name| !name.is_empty()));
    }

    #[test]
    fn a_program_with_an_english_name_has_both_each_for_its_windows() {
        let named = |en: Option<&str>| {
            let mut m: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
            m["name"] = "音乐".into();
            if let Some(en) = en {
                m["en"] = serde_json::json!({ "name": en, "description": "For tests." });
            }
            manifest::decode(&m.to_string()).unwrap()
        };
        let (alone, same, both) = (named(None), named(Some("音乐")), named(Some("Music")));
        let (cn, tw, us, uk) = (0x804, 0x404, 0x409, 0x809);
        let one = program_for(&[(us, "音乐")], CHINESE);
        assert!(is_called(&one, &alone) && is_called(&one, &same));
        assert!(!is_called(&one, &both), "no English");
        for good in [
            &[(us, "Music"), (cn, "音乐")][..],
            &[(tw, "音乐"), (us, "Music"), (cn, "音乐"), (uk, "Music")],
        ] {
            let program = program_for(good, CHINESE);
            assert!(is_called(&program, &both), "{good:?}");
            assert!(!is_called(&program, &alone), "{good:?}");
        }
        for bad in [
            &[(us, "Music")][..],
            &[(us, "音乐"), (cn, "Music")],
            &[(us, "Song"), (cn, "音乐")],
            &[(tw, "roon"), (us, "Music"), (cn, "音乐")],
            &[(us, "Music"), (0x411, "Music"), (cn, "音乐")],
            &[(cn, "音乐"), (uk, "Music")],
            &[(tw, "音乐"), (us, "Music")],
            // By a name instead of a number, and by one that is too large.
            &[(us, "Music"), (0x8000_0000 | cn, "音乐")],
            &[(cn, "音乐"), (0x1_0000 | us, "Music")],
            // Out of order, where Windows does not find them, and one twice.
            &[(cn, "音乐"), (us, "Music")],
            &[(us, "Music"), (us, "Music"), (cn, "音乐")],
        ] {
            assert!(!is_called(&program_for(bad, CHINESE), &both), "{bad:?}");
        }
    }

    #[test]
    fn the_dlls_of_a_program_are_the_ones_in_its_tables() {
        let program = program_with(&["KERNEL32.dll", "ntdll.dll"], &["Shell32.dll"]);
        assert!(is_program(&program));
        assert_eq!(
            dlls(&program).unwrap(),
            ["kernel32.dll", "ntdll.dll", "shell32.dll"]
        );
        assert_eq!(dlls(PROGRAM).unwrap(), [""; 0]);
        // Its tables are said to be past its end.
        let mut broken = program;
        broken[0x58 + 112 + 8 + 1] = 0x90;
        assert_eq!(dlls(&broken), None);
        // A real one: this test.
        let this = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let this = dlls(&this).unwrap();
        assert!(
            this.iter().any(|d| d == "kernel32.dll")
                && !this.iter().any(|d| d.starts_with(RUNTIME)),
            "{this:?}"
        );
    }

    /// Bytes that do not compress a hundredfold, unlike a run of zeros, standing in for a program's.
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    fn plugin_folder(s: &Scratch) -> PathBuf {
        let dir = s.path("echo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), MANIFEST).unwrap();
        std::fs::write(
            s.path("echo.exe"),
            [program_named("Echo", CHINESE), noise(4000)].concat(),
        )
        .unwrap();
        std::fs::write(
            s.path("icon.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3],
        )
        .unwrap();
        std::fs::write(s.path("LICENSE"), "MIT").unwrap();
        dir
    }

    #[test]
    fn pack_verify_and_index_round_trip() {
        let s = Scratch::new("round-trip");
        let folder = plugin_folder(&s);
        let zip = pack(
            &folder,
            &s.path("echo.exe"),
            Some(&s.path("icon.png")),
            &[s.path("LICENSE")],
            &s.path("dist"),
        )
        .unwrap();
        assert_eq!(zip.file_name().unwrap(), "echo-0.2.0.zip");
        let plugin = verify(&zip).unwrap();
        assert_eq!(plugin.id, "echo");
        let (_, entries) = verify_bytes(&std::fs::read(&zip).unwrap(), None).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["plugin.json", "echo.exe", "icon.png", "LICENSE"]);
        assert_eq!(entries[0].data, MANIFEST.as_bytes());
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        assert_eq!(
            archive.by_name("icon.png").unwrap().compression(),
            CompressionMethod::Stored
        );
        assert_eq!(
            archive.by_name("echo.exe").unwrap().compression(),
            CompressionMethod::Deflated
        );
        let index = index(std::slice::from_ref(&zip), 1_766_102_400, None).unwrap();
        assert_eq!(index.v, 1);
        assert_eq!(index.generated, 1_766_102_400);
        let e = &index.plugins[0];
        assert_eq!(
            (
                e.id.as_str(),
                e.name.as_str(),
                e.version.as_str(),
                e.author.as_str(),
                e.api
            ),
            ("echo", "Echo", "0.2.0", "FinalTools", 2)
        );
        assert_eq!(e.description, "测试用。");
        assert_eq!(e.keywords, ["echo", "回声"]);
        assert!(e.panel && e.background);
        assert_eq!(e.icon.as_deref(), Some("https://github.com/finalseries/FinalTools-plugins/releases/download/echo-v0.2.0/icon.png"));
        assert_eq!(e.package.url, "https://github.com/finalseries/FinalTools-plugins/releases/download/echo-v0.2.0/echo-0.2.0.zip");
        assert_eq!(e.package.size, std::fs::metadata(&zip).unwrap().len());
        let expected = Sha256::digest(std::fs::read(&zip).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(e.package.sha256, expected);
        let text = render(&index).unwrap();
        assert!(text.ends_with("}\n"));
        let back: Index = serde_json::from_str(&text).unwrap();
        assert_eq!(back, index);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["plugins"][0]["background"], true);
        assert!(
            value["plugins"][0].get("panel").is_none()
                && value["plugins"][0].get("permissions").is_none()
        );
        assert!(value["plugins"][0].get("icon").is_some());
    }

    /// A plug-in's `store.json` becomes its page, held to FinalTools' own rules; the icon is the package's, and the
    /// screenshots are written out under the names the index gives them.
    #[test]
    fn the_page_comes_from_store_json_and_the_package() {
        let s = Scratch::new("page");
        let folder = plugin_folder(&s);
        let icon = s.path("icon.png");
        let zip = pack(
            &folder,
            &s.path("echo.exe"),
            Some(&icon),
            &[],
            &s.path("dist"),
        )
        .unwrap();
        let zips = [zip];
        let (store, images) = (s.path("plugins"), s.path("images"));
        let made = || index(&zips, 1, Some((&store, &images)));
        assert_eq!(
            made().unwrap().plugins[0].page,
            None,
            "nothing told: no page"
        );
        let told = store.join("echo/store");
        std::fs::create_dir_all(&told).unwrap();
        let drawn = |width: u32| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, width, 2);
            encoder.set_color(png::ColorType::Grayscale);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![7; width as usize * 2])
                .unwrap();
            writer.finish().unwrap();
            out
        };
        let shot = drawn(3);
        let begun = [&PNG[..], b"a picture"].concat();
        for (name, bytes) in [
            ("main.png", &shot[..]),
            ("text.png", b"text"),
            ("begun.png", &begun),
            ("cut.png", &shot[..shot.len() - 20]),
            ("no-end.png", &shot[..shot.len() - 12]),
            ("wide.png", &drawn(MAX_SHOT_SIDE + 1)),
        ] {
            std::fs::write(told.join(name), bytes).unwrap();
        }
        let good = r#"{ "version": "0.2.0", "released": "2026-12-24", "summary": "说一遍", "features": ["听"], "changes": ["新"], "cost": "免费", "shots": [{ "file": "main.png", "title": "主画面" }] }"#;
        let say = |text: &str| std::fs::write(told.join(STORE_FILE), text).unwrap();
        say(good);
        let index = made().unwrap();
        let page = index.plugins[0].page.as_ref().unwrap();
        let icon = std::fs::read(&icon).unwrap();
        assert_eq!(
            page.icon.as_ref().unwrap(),
            &Image {
                url: format!("{RELEASES}/echo-v0.2.0/icon.png"),
                size: icon.len() as u64,
                sha256: sha256(&icon)
            }
        );
        let name = format!("echo-main-{}.png", &sha256(&shot)[..12]);
        assert_eq!(
            page.shots[0].image.url,
            format!("{RELEASES}/store-index/{name}")
        );
        assert_eq!(std::fs::read(images.join(name)).unwrap(), shot);
        let back: Index = serde_json::from_str(&render(&index).unwrap()).unwrap();
        assert_eq!(back, index);
        let mut list: serde_json::Value = serde_json::from_str(&render(&index).unwrap()).unwrap();
        list["plugins"][0]["en"] = serde_json::json!(["Echo", "Says it again."]);
        assert!(serde_json::from_value::<Index>(list).is_err());
        assert_eq!(page.en, None);
        let said = |en: &str| {
            good.replace(
                r#""cost": "免费""#,
                &format!(r#""cost": "免费", "en": {en}"#),
            )
        };
        let english = r#"{ "summary": "Say it once", "features": ["Listens"], "changes": ["New"], "cost": "Free", "shots": [{ "file": "main.png", "title": "Main screen" }] }"#;
        say(&said(english));
        let both = made().unwrap().plugins.remove(0).page.unwrap();
        let en = both.en.unwrap();
        assert_eq!(
            (en.summary.as_str(), en.cost.as_str()),
            ("Say it once", "Free")
        );
        assert_eq!(
            (en.shots[0].title.as_str(), &en.shots[0].image),
            ("Main screen", &page.shots[0].image)
        );
        for (from, to, why) in [
            (r#", "cost": "Free""#, "", "more or less"),
            (r#"["Listens"]"#, r#"["Listens", "Talks"]"#, "more or less"),
            (r#"["New"]"#, "[]", "more or less"),
            (
                r#""title": "Main screen" }"#,
                r#""title": "Main screen" }, { "file": "main.png", "title": "Again" }"#,
                "more or less",
            ),
            ("Say it once", "", "English"),
            ("main.png", "gone.png", "gone.png"),
            ("cost", "price", "unknown field"),
        ] {
            say(&said(&english.replacen(from, to, 1)));
            let e = made().unwrap_err();
            assert!(e.contains(why), "{to}: {e}");
        }
        // By the order of its fields alone.
        say(&said(
            r#"["Say it once", ["Listens"], ["New"], "", "", "", "Free"]"#,
        ));
        assert!(made().unwrap_err().contains("not an object"));
        for (from, to, why) in [
            ("0.2.0", "0.1.0", "say what is new"),
            ("说一遍", "", "summary"),
            ("main.png", "../main.png", "is not the name"),
            ("main.png", "gone.png", "gone.png"),
            ("main.png", "text.png", "not a whole PNG"),
            ("main.png", "begun.png", "not a whole PNG"),
            ("main.png", "cut.png", "not a whole PNG"),
            ("main.png", "no-end.png", "not a whole PNG"),
            ("main.png", "wide.png", "on a side"),
            ("cost", "price", "unknown field"),
            (
                r#""cost""#,
                r#""category": "games", "cost""#,
                "category: unknown variant",
            ),
            (
                r#""cost""#,
                r#""category": null, "cost""#,
                "category: invalid type",
            ),
            (
                r#""cost""#,
                r#""online": "no", "cost""#,
                "online: invalid type",
            ),
            (
                r#""cost""#,
                r#""online": null, "cost""#,
                "online: invalid type",
            ),
            (r#""cost""#, r#""news": null, "cost""#, "news"),
            (r#""cost""#, r#""news": { "kind": "new" }, "cost""#, "news."),
        ] {
            say(&good.replacen(from, to, 1));
            let e = made().unwrap_err();
            assert!(e.contains(why), "{to}: {e}");
        }
        say(&good.replacen(
            r#""cost""#,
            r#""category": "ask", "online": false, "cost""#,
            1,
        ));
        let page = made().unwrap().plugins.remove(0).page.unwrap();
        assert_eq!(
            (page.category, page.online),
            (Some(Category::Ask), Some(false))
        );
    }

    #[test]
    fn check_tells_of_each_plug_in_and_of_the_first_page() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (plugins, front) = (root.join("plugins"), root.join("store"));
        let all = check(&plugins, &front, &[]).unwrap();
        assert!(all.iter().all(Result::is_ok), "{all:?}");
        let some = check(&plugins, &front, &["roon".into(), "nothing".into()]).unwrap();
        assert!(some[0].is_ok() && some[1].is_err() && some.len() == 2);
    }

    #[test]
    fn check_wants_a_category_but_no_pictures() {
        let s = Scratch::new("category");
        std::fs::create_dir_all(s.path("echo/store")).unwrap();
        std::fs::write(s.path("echo/plugin.json"), MANIFEST).unwrap();
        let checked = |category: &str| {
            let told = format!(
                r#"{{ "version": "0.2.0", "released": "2027-01-01", "summary": "一句话", {category}
                "features": ["能做什么"], "changes": ["第一版"], "shots": [] }}"#
            );
            std::fs::write(s.path("echo/store/store.json"), told).unwrap();
            check(&s.0, &s.0, &["echo".into()]).unwrap().remove(0)
        };
        checked(r#""category": "ask","#).unwrap();
        assert_eq!(checked("").unwrap_err(), "echo has no category");
    }

    #[test]
    fn check_refuses_a_folder_that_is_not_named_after_its_plug_in() {
        let s = Scratch::new("other-id");
        std::fs::create_dir_all(s.path("other/store")).unwrap();
        std::fs::write(s.path("other/plugin.json"), MANIFEST).unwrap();
        let off = check(&s.0, &s.0, &["other".into()]).unwrap().remove(0);
        let off = off.unwrap_err();
        assert!(off.ends_with("its id is echo, not other"), "{off}");
    }

    /// The store data of this repository's own plug-ins is whole, in both languages, and about the versions they are at.
    /// One that is not for people yet (`UNRELEASED`, as in tools/pack.sh) has none.
    #[test]
    fn every_plug_in_here_has_a_page() {
        let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
        let s = Scratch::new("pages");
        let (mut zips, mut in_english) = (Vec::new(), BTreeSet::new());
        for folder in std::fs::read_dir(&plugins).unwrap() {
            let folder = folder.unwrap().path();
            if folder.join(UNRELEASED).exists() {
                continue;
            }
            let text = std::fs::read_to_string(folder.join(manifest::FILE)).unwrap();
            let plugin = manifest::decode(&text).unwrap();
            // Those that are in Chinese alone get their English one by one; one that has it, has all of it.
            let en = plugin.en.as_ref().map_or(&plugin.name, |en| &en.name);
            in_english.extend(plugin.en.as_ref().map(|_| plugin.id.clone()));
            let names = [(0x409, en.as_str()), (0x804, plugin.name.as_str())];
            let names = &names[..if *en == plugin.name { 1 } else { 2 }];
            std::fs::write(s.path("p.exe"), program_for(names, CHINESE)).unwrap();
            let zip = pack(
                &folder,
                &s.path("p.exe"),
                Some(&folder.join("icon.png")),
                &[],
                &s.path("dist"),
            )
            .unwrap();
            zips.push(zip);
        }
        zips.sort_by(|a, b| b.cmp(a));
        let mut index = index(&zips, 1, Some((&plugins, &s.path("images")))).unwrap();
        add_front(&mut index, &plugins.join("../store"), &s.path("images")).unwrap();
        render(&index).unwrap();
        assert!(!index.plugins.is_empty());
        assert!(index.plugins.is_sorted_by(|a, b| a.id < b.id));
        for entry in index.plugins {
            let page = entry
                .page
                .unwrap_or_else(|| panic!("{} has no store.json", entry.id));
            let bytes = std::fs::read(plugins.join(&entry.id).join("icon.png")).unwrap();
            assert_eq!(page.icon.unwrap().sha256, sha256(&bytes), "{}", entry.id);
            let told = page.en.as_ref().map(|en| en.shots.len());
            let wanted = in_english.contains(&entry.id).then_some(page.shots.len());
            assert_eq!(
                told, wanted,
                "the English in the store.json of {}",
                entry.id
            );
            assert!(page.category.is_some(), "{} has no category", entry.id);
        }
    }

    /// The installer's reader is the one that decides: what it refuses, though the zip crate reads it, neither command
    /// takes.
    #[test]
    fn verify_and_index_read_with_the_installers_reader() {
        let s = Scratch::new("installer-rules");
        let good = MANIFEST.replace(ICON_FIELD, "");
        let path = s.path("echo-0.2.0.zip");
        let check = |more: &[(&str, &[u8])], zip64: bool| {
            let mut w = ZipWriter::new(File::create(&path).unwrap());
            for (name, bytes) in [("plugin.json", good.as_bytes()), ("echo.exe", PROGRAM)]
                .iter()
                .chain(more)
            {
                w.start_file(*name, SimpleFileOptions::default().large_file(zip64))
                    .unwrap();
                w.write_all(bytes).unwrap();
            }
            w.finish().unwrap();
            assert!(
                ZipArchive::new(File::open(&path).unwrap()).is_ok(),
                "the zip crate reads it"
            );
            let verified = verify(&path).map(|_| ());
            assert_eq!(
                index(std::slice::from_ref(&path), 1, None).map(|_| ()),
                verified
            );
            verified
        };
        assert_eq!(check(&[("LICENSE", b"MIT")], false), Ok(()));
        let single = index(std::slice::from_ref(&path), 1, None).unwrap();
        assert!(single.plugins[0].icon.is_none());
        assert!(index(&[path.clone(), path.clone()], 1, None)
            .unwrap_err()
            .contains("a second package of echo"));
        assert!(check(&[], true).unwrap_err().contains("zip64"));
        assert!(check(&[("ECHO.EXE", PROGRAM)], false)
            .unwrap_err()
            .contains("repeats a name"));
        assert!(check(&[("zeros.bin", &[0; 200_000])], false)
            .unwrap_err()
            .contains("inflates too much"));
        for name in ["LICENSE.", "NUL.txt", "com1"] {
            assert!(
                check(&[(name, b"MIT")], false)
                    .unwrap_err()
                    .contains("not a plain file name"),
                "{name}"
            );
        }
    }

    /// Regression: the size limit was measured on a compact rendering while the file was written indented.
    #[test]
    fn the_index_limit_is_on_the_bytes_written() {
        let entry = |i: usize, description: String| Entry {
            id: format!("plugin-{i:03}"),
            name: format!("Plugin {i}"),
            version: "1.0.0".into(),
            author: "FinalTools".into(),
            description,
            api: 2,
            keywords: (0..8)
                .map(|k| format!("keyword-number-{k}-of-plugin-{i:03}"))
                .collect(),
            panel: false,
            background: true,
            icon: Some(format!("{RELEASES}/plugin-{i:03}-v1.0.0/icon.png")),
            en: None,
            page: None,
            package: Package {
                url: format!("{RELEASES}/plugin-{i:03}-v1.0.0/plugin-{i:03}-1.0.0.zip"),
                size: 1_234_567,
                sha256: "ab".repeat(32),
            },
        };
        let small = Index {
            v: 1,
            generated: 1,
            plugins: (0..3).map(|i| entry(i, "x".into())).collect(),
            news: vec![],
            collections: vec![],
        };
        assert_eq!(
            render(&small).unwrap().len(),
            serde_json::to_string_pretty(&small).unwrap().len() + 1
        );
        // Grow the descriptions until the written form is over the limit; the compact form is still under it.
        let mut n = 100;
        loop {
            let index = Index {
                v: 1,
                generated: 1,
                plugins: (0..MAX_PLUGINS).map(|i| entry(i, "字".repeat(n))).collect(),
                news: vec![],
                collections: vec![],
            };
            let pretty = serde_json::to_string_pretty(&index).unwrap().len() + 1;
            let compact = serde_json::to_string(&index).unwrap().len();
            if pretty > MAX_INDEX_BYTES {
                assert!(
                    compact <= MAX_INDEX_BYTES,
                    "compact {compact} is under, written {pretty} is over"
                );
                let err = render(&index).unwrap_err();
                assert!(err.contains(&pretty.to_string()), "{err}");
                break;
            }
            assert!(render(&index).is_ok());
            n += 20;
            assert!(
                n <= 512,
                "the limit is reachable within a manifest's description"
            );
        }
    }

    #[test]
    fn pack_refuses_what_the_installer_would() {
        let s = Scratch::new("refusals");
        let folder = plugin_folder(&s);
        let err = pack(&folder, &s.path("echo.exe"), None, &[], &s.path("dist")).unwrap_err();
        assert!(err.contains("--icon"), "{err}");
        std::fs::write(s.path("not.exe"), b"hello").unwrap();
        let err = pack(
            &folder,
            &s.path("not.exe"),
            Some(&s.path("icon.png")),
            &[],
            &s.path("dist"),
        )
        .unwrap_err();
        assert!(err.contains("not a program for 64-bit Windows"), "{err}");
        std::fs::write(
            s.path("needs.exe"),
            program_with(&["KERNEL32.dll", "VCRUNTIME140.dll"], &[]),
        )
        .unwrap();
        let err = pack(
            &folder,
            &s.path("needs.exe"),
            Some(&s.path("icon.png")),
            &[],
            &s.path("dist"),
        )
        .unwrap_err();
        assert!(err.contains("vcruntime140.dll"), "{err}");
        // One that only speaks of it.
        std::fs::write(
            s.path("speaks.exe"),
            [
                &program_named("Echo", CHINESE)[..],
                b"\0VCRUNTIME140.dll\0",
                &noise(4000),
            ]
            .concat(),
        )
        .unwrap();
        pack(
            &folder,
            &s.path("speaks.exe"),
            Some(&s.path("icon.png")),
            &[],
            &s.path("dist"),
        )
        .unwrap();
        // One that Windows would show by its file's name, or by another's. That the name is somewhere in it is not enough.
        let utf16 = "FileDescription\0\0Echo\0".encode_utf16();
        let somewhere: Vec<u8> = utf16.flat_map(u16::to_le_bytes).collect();
        for program in [
            PROGRAM.to_vec(),
            [PROGRAM, &somewhere].concat(),
            program_named("Echo 2", CHINESE),
        ] {
            std::fs::write(s.path("nameless.exe"), program).unwrap();
            let err = pack(
                &folder,
                &s.path("nameless.exe"),
                Some(&s.path("icon.png")),
                &[],
                &s.path("dist"),
            )
            .unwrap_err();
            assert!(err.contains("does not tell Windows"), "{err}");
        }
        std::fs::write(s.path("bad name!.txt"), b"x").unwrap();
        let err = pack(
            &folder,
            &s.path("echo.exe"),
            Some(&s.path("icon.png")),
            &[s.path("bad name!.txt")],
            &s.path("dist"),
        )
        .unwrap_err();
        assert!(err.contains("not a name"), "{err}");
        std::fs::write(
            folder.join("plugin.json"),
            MANIFEST.replace("\"echo\"", "\"Echo\""),
        )
        .unwrap();
        let err = pack(
            &folder,
            &s.path("echo.exe"),
            Some(&s.path("icon.png")),
            &[],
            &s.path("dist"),
        )
        .unwrap_err();
        assert!(err.contains("id"), "{err}");
    }

    #[test]
    fn verify_refuses_folders_other_methods_and_wrong_names() {
        let s = Scratch::new("verify");
        let write = |name: &str, entries: &[(&str, &[u8], CompressionMethod)]| {
            let path = s.path(name);
            let mut w = ZipWriter::new(File::create(&path).unwrap());
            for (n, bytes, method) in entries {
                w.start_file(*n, SimpleFileOptions::default().compression_method(*method))
                    .unwrap();
                w.write_all(bytes).unwrap();
            }
            w.finish().unwrap();
            path
        };
        let exe = PROGRAM;
        let good = MANIFEST.replace(ICON_FIELD, "");
        let ok = write(
            "echo-0.2.0.zip",
            &[
                ("plugin.json", good.as_bytes(), CompressionMethod::Deflated),
                ("echo.exe", exe, CompressionMethod::Stored),
            ],
        );
        assert!(verify(&ok).is_ok(), "{:?}", verify(&ok));
        let folder = write(
            "echo-0.2.0-folder.zip",
            &[
                (
                    "sub/plugin.json",
                    good.as_bytes(),
                    CompressionMethod::Deflated,
                ),
                ("echo.exe", exe, CompressionMethod::Stored),
            ],
        );
        assert!(verify(&folder).unwrap_err().contains("root"));
        let wrong_name = write(
            "echo.zip",
            &[
                ("plugin.json", good.as_bytes(), CompressionMethod::Deflated),
                ("echo.exe", exe, CompressionMethod::Stored),
            ],
        );
        assert!(verify(&wrong_name).unwrap_err().contains("echo-0.2.0.zip"));
        let no_entry = write(
            "echo-0.2.0-noentry.zip",
            &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated)],
        );
        assert!(verify(&no_entry).unwrap_err().contains("echo.exe"));
        let twice = write(
            "echo-0.2.0-twice.zip",
            &[
                ("plugin.json", good.as_bytes(), CompressionMethod::Deflated),
                ("echo.exe", exe, CompressionMethod::Stored),
                ("ECHO.EXE", exe, CompressionMethod::Stored),
            ],
        );
        assert!(verify(&twice).unwrap_err().contains("repeats"));
        let no_program = write(
            "echo-0.2.0-noprogram.zip",
            &[
                ("plugin.json", good.as_bytes(), CompressionMethod::Deflated),
                ("echo.exe", b"nope", CompressionMethod::Stored),
            ],
        );
        assert!(verify(&no_program).unwrap_err().contains("64-bit Windows"));
        assert!(
            is_entry_name("tinyimg.exe")
                && is_entry_name("LICENSE-MIT")
                && is_entry_name("a.b_c-d")
        );
        for bad in [
            "",
            ".hidden",
            "a/b",
            "a\\b",
            "回声.exe",
            "a b",
            &"x".repeat(129),
        ] {
            assert!(!is_entry_name(bad), "{bad:?}");
        }
    }
}
