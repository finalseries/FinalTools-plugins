//! `ft-store`: the store's build tool. Three commands, no options file:
//!
//!     ft-store pack  --plugin <folder with plugin.json> --wasm <built .wasm> [--icon <png>] [--extra <file>]... --out <dir>
//!     ft-store verify <zip>...
//!     ft-store index --out <index.json> <zip>...
//!
//! `pack` writes `<id>-<version>.zip` into `--out` with every file at the zip's root (`plugin.json`, the `.wasm`
//! under the manifest's `entry` name, the icon, the extras), stored or deflated, nothing else; `verify` reads a zip
//! with the very reader FinalTools installs with ([`zipread`], a port) and then checks what the installer checks;
//! `index` reads each zip's `plugin.json`, hashes the zip and writes `index.json` with the download address each
//! package will have on this repository's Releases, refusing an index whose written bytes are over the limit.
//! Signing (`index.json.sig`) is the release script's with the release key, which this tool never touches.
//!
//! The formats are `docs/store.md`'s.

#![forbid(unsafe_code)]

mod zipread;

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ft_plugin_core::manifest::{self, Manifest, Plugin};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The repository whose Releases hold the packages and the index.
pub const RELEASES: &str = "https://github.com/finalseries/FinalTools-plugins/releases/download";
pub const INDEX_VERSION: u32 = 1;
pub const MAX_ENTRIES: usize = 32;
pub const MAX_ENTRY_BYTES: u64 = 64 << 20;
pub const MAX_TOTAL_BYTES: u64 = 96 << 20;
pub const MAX_PACKAGE_BYTES: u64 = 64 << 20;
pub const MAX_ICON_BYTES: u64 = 1 << 20;
pub const MAX_PLUGINS: usize = 500;
/// The index file as written, bytes, not a compact rendering of it.
pub const MAX_INDEX_BYTES: usize = 1 << 20;
/// The installer's limits on a package's archive (`ft-plugin-store`'s `package::LIMITS`).
pub const LIMITS: zipread::Limits = zipread::Limits { entries: MAX_ENTRIES, entry: MAX_ENTRY_BYTES, total: MAX_TOTAL_BYTES, ratio: 100 };

/// `index.json`.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Index {
    pub v: u32,
    /// Unix seconds.
    pub generated: u64,
    pub plugins: Vec<Entry>,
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
    #[serde(default, skip_serializing_if = "permissions_empty")]
    pub permissions: manifest::Permissions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub package: Package,
}

fn permissions_empty(p: &manifest::Permissions) -> bool {
    p.files.is_empty() && p.net.is_empty()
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
            let mut wasm = None;
            let mut icon = None;
            let mut extras = Vec::new();
            let mut out = None;
            let mut i = 1;
            while i < args.len() {
                let value = args.get(i + 1).ok_or_else(|| format!("{} needs a value", args[i]))?;
                match args[i].as_str() {
                    "--plugin" => plugin = Some(PathBuf::from(value)),
                    "--wasm" => wasm = Some(PathBuf::from(value)),
                    "--icon" => icon = Some(PathBuf::from(value)),
                    "--extra" => extras.push(PathBuf::from(value)),
                    "--out" => out = Some(PathBuf::from(value)),
                    other => return Err(format!("unknown option {other}")),
                }
                i += 2;
            }
            let path = pack(&plugin.ok_or("--plugin is required")?, &wasm.ok_or("--wasm is required")?, icon.as_deref(), &extras, &out.ok_or("--out is required")?)?;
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
            let mut out = None;
            let mut zips = Vec::new();
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--out" {
                    out = Some(PathBuf::from(args.get(i + 1).ok_or("--out needs a value")?));
                    i += 2;
                } else {
                    zips.push(PathBuf::from(&args[i]));
                    i += 1;
                }
            }
            let out = out.ok_or("--out is required")?;
            let index = index(&zips, now())?;
            let text = render(&index)?;
            std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("{}: {} plug-in(s)", out.display(), index.plugins.len());
            Ok(())
        }
        _ => Err("usage: ft-store pack --plugin <dir> --wasm <file> [--icon <png>] [--extra <file>]... --out <dir> | ft-store verify <zip>... | ft-store index --out <index.json> <zip>...".into()),
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A zip entry's name: 1 to 128 bytes of ASCII letters, digits, `.`, `_`, `-`, not starting with `.`, no folder.
pub fn is_entry_name(s: &str) -> bool {
    zipread::is_plain_name(s)
}

/// Pack a plug-in: `plugin.json` from `folder`, the module as the manifest's `entry`, the icon as the manifest's
/// `icon`, extras under their file names. Returns the zip's path, `<out>/<id>-<version>.zip`.
pub fn pack(folder: &Path, wasm: &Path, icon: Option<&Path>, extras: &[PathBuf], out: &Path) -> Result<PathBuf, String> {
    let manifest_path = folder.join(manifest::FILE);
    let text = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let plugin = manifest::decode(&text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let module = std::fs::read(wasm).map_err(|e| format!("{}: {e}", wasm.display()))?;
    if !module.starts_with(b"\0asm") {
        return Err(format!("{} is not a WebAssembly module", wasm.display()));
    }
    let mut files: Vec<(String, Vec<u8>)> = vec![(manifest::FILE.to_string(), text.into_bytes()), (plugin.entry.clone(), module)];
    match (&plugin.icon, icon) {
        (Some(name), Some(path)) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if bytes.len() as u64 > MAX_ICON_BYTES || !bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                return Err(format!("{} is not a PNG under 1 MiB", path.display()));
            }
            files.push((name.clone(), bytes));
        }
        (Some(name), None) => return Err(format!("plugin.json names the icon {name}; pass it with --icon")),
        (None, Some(_)) => return Err("--icon given but plugin.json names no icon".into()),
        (None, None) => {}
    }
    for extra in extras {
        let name = extra.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("{}: no file name", extra.display()))?;
        let bytes = std::fs::read(extra).map_err(|e| format!("{}: {e}", extra.display()))?;
        files.push((name.to_string(), bytes));
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let path = out.join(package_file(&plugin));
    let mut writer = ZipWriter::new(File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?);
    for (name, bytes) in &files {
        if !is_entry_name(name) {
            return Err(format!("{name:?} is not a name a package entry may have"));
        }
        // Already-compressed bytes (the icon) are stored; everything else is deflated.
        let method = if name.ends_with(".png") { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        let options = SimpleFileOptions::default().compression_method(method).large_file(false);
        writer.start_file(name.as_str(), options).map_err(|e| e.to_string())?;
        writer.write_all(bytes).map_err(|e| e.to_string())?;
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

/// The checks FinalTools makes before it installs a package, so a bad one is caught here first: the archive through
/// the installer's own reader (zip64, repeated names in any case, methods, the ratio, sizes, CRC), then the
/// manifest and the files it names. Returns the checked manifest.
pub fn verify(path: &Path) -> Result<Plugin, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (plugin, _) = verify_bytes(&bytes, path.file_name().and_then(|n| n.to_str())).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(plugin)
}

/// [`verify`] on bytes already read; `file_name` is checked against `<id>-<version>.zip` when given. Returns the
/// checked manifest and the archive's entries.
pub fn verify_bytes(bytes: &[u8], file_name: Option<&str>) -> Result<(Plugin, Vec<zipread::Entry>), String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(format!("{} bytes; a package is 1 byte to 64 MiB", bytes.len()));
    }
    let entries = zipread::read(bytes, &LIMITS).map_err(|r| r.to_string())?;
    if entries.is_empty() {
        return Err("no entries".into());
    }
    let find = |n: &str| entries.iter().find(|e| e.name == n);
    let text = find(manifest::FILE).ok_or_else(|| format!("no {}", manifest::FILE))?;
    let text = std::str::from_utf8(&text.data).map_err(|_| "plugin.json is not UTF-8".to_string())?;
    let plugin = manifest::decode(text).map_err(|e| format!("plugin.json: {e}"))?;
    match find(&plugin.entry) {
        Some(e) if e.data.starts_with(b"\0asm") => {}
        Some(_) => return Err(format!("{} is not a WebAssembly module", plugin.entry)),
        None => return Err(format!("the entry {} is not in the package", plugin.entry)),
    }
    if let Some(icon) = &plugin.icon {
        match find(icon) {
            Some(e) if e.data.starts_with(&[0x89, b'P', b'N', b'G']) && e.data.len() as u64 <= MAX_ICON_BYTES => {}
            Some(_) => return Err(format!("{icon} is not a PNG under 1 MiB")),
            None => return Err(format!("the icon {icon} is not in the package")),
        }
    }
    let expected = package_file(&plugin);
    if let Some(name) = file_name {
        if name != expected {
            return Err(format!("a package of {} {} is named {expected}", plugin.id, plugin.version));
        }
    }
    Ok((plugin, entries))
}

/// The manifest inside a package, as text, so the index copies its fields byte for byte.
fn manifest_in(entries: &[zipread::Entry]) -> Result<Manifest, String> {
    let text = entries.iter().find(|e| e.name == manifest::FILE).ok_or("no plugin.json")?;
    let text = std::str::from_utf8(&text.data).map_err(|_| "plugin.json is not UTF-8".to_string())?;
    serde_json::from_str(text).map_err(|e| format!("plugin.json: {e}"))
}

/// The index of `zips`, each verified, with the download address each will have once released under its tag.
pub fn index(zips: &[PathBuf], generated: u64) -> Result<Index, String> {
    if zips.is_empty() || zips.len() > MAX_PLUGINS {
        return Err(format!("1 to {MAX_PLUGINS} packages make an index; {} given", zips.len()));
    }
    let mut plugins = Vec::new();
    let mut ids = BTreeSet::new();
    for zip in zips {
        let bytes = std::fs::read(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
        let (plugin, entries) = verify_bytes(&bytes, zip.file_name().and_then(|n| n.to_str())).map_err(|e| format!("{}: {e}", zip.display()))?;
        if !ids.insert(plugin.id.clone()) {
            return Err(format!("{}: a second package of {}", zip.display(), plugin.id));
        }
        // The index copies the manifest's own fields, not the checked form, so they match byte for byte.
        let m = manifest_in(&entries).map_err(|e| format!("{}: {e}", zip.display()))?;
        let sha256 = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
        let tag = package_tag(&plugin);
        let file = package_file(&plugin);
        plugins.push(Entry {
            id: m.id,
            name: m.name,
            version: m.version,
            author: m.author,
            description: m.description,
            api: m.api,
            keywords: m.keywords,
            permissions: m.permissions,
            icon: m.icon.map(|icon| format!("{RELEASES}/{tag}/{icon}")),
            package: Package { url: format!("{RELEASES}/{tag}/{file}"), size: bytes.len() as u64, sha256 },
        });
    }
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let index = Index { v: INDEX_VERSION, generated, plugins };
    render(&index)?;
    Ok(index)
}

/// `index.json` as it is written: indented, a newline at the end. FinalTools reads at most [`MAX_INDEX_BYTES`] of
/// the file, so the limit is measured on these bytes and not on a compact rendering.
pub fn render(index: &Index) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    text.push('\n');
    if text.len() > MAX_INDEX_BYTES {
        return Err(format!("the index is {} bytes as written; FinalTools reads at most {MAX_INDEX_BYTES}", text.len()));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::ZipArchive;

    /// A folder of this test's own under the system's temporary folder, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("ft-store-test-{name}-{}", std::process::id()));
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

    const MANIFEST: &str = r#"{
  "api": 1,
  "id": "echo",
  "name": "Echo",
  "version": "0.2.0",
  "author": "FinalTools",
  "description": "测试用。",
  "keywords": ["echo", "回声"],
  "entry": "echo.wasm",
  "permissions": { "files": ["read"], "net": ["api.example.com"] },
  "icon": "icon.png"
}
"#;

    /// Bytes that do not compress a hundredfold, unlike a run of zeros, standing in for a module's.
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
        std::fs::write(s.path("echo.wasm"), [b"\0asm\x01\0\0\0".to_vec(), noise(4000)].concat()).unwrap();
        std::fs::write(s.path("icon.png"), [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3]).unwrap();
        std::fs::write(s.path("LICENSE"), "MIT").unwrap();
        dir
    }

    #[test]
    fn pack_verify_and_index_round_trip() {
        let s = Scratch::new("round-trip");
        let folder = plugin_folder(&s);
        let zip = pack(&folder, &s.path("echo.wasm"), Some(&s.path("icon.png")), &[s.path("LICENSE")], &s.path("dist")).unwrap();
        assert_eq!(zip.file_name().unwrap(), "echo-0.2.0.zip");
        let plugin = verify(&zip).unwrap();
        assert_eq!(plugin.id, "echo");
        let (_, entries) = verify_bytes(&std::fs::read(&zip).unwrap(), None).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["plugin.json", "echo.wasm", "icon.png", "LICENSE"]);
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        assert_eq!(archive.by_name("icon.png").unwrap().compression(), CompressionMethod::Stored);
        assert_eq!(archive.by_name("echo.wasm").unwrap().compression(), CompressionMethod::Deflated);
        let index = index(std::slice::from_ref(&zip), 1_766_102_400).unwrap();
        assert_eq!(index.v, 1);
        assert_eq!(index.generated, 1_766_102_400);
        let e = &index.plugins[0];
        assert_eq!((e.id.as_str(), e.name.as_str(), e.version.as_str(), e.author.as_str(), e.api), ("echo", "Echo", "0.2.0", "FinalTools", 1));
        assert_eq!(e.description, "测试用。");
        assert_eq!(e.keywords, ["echo", "回声"]);
        assert_eq!(e.permissions.net, ["api.example.com"]);
        assert_eq!(e.icon.as_deref(), Some("https://github.com/finalseries/FinalTools-plugins/releases/download/echo-v0.2.0/icon.png"));
        assert_eq!(e.package.url, "https://github.com/finalseries/FinalTools-plugins/releases/download/echo-v0.2.0/echo-0.2.0.zip");
        assert_eq!(e.package.size, std::fs::metadata(&zip).unwrap().len());
        let expected = Sha256::digest(std::fs::read(&zip).unwrap()).iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(e.package.sha256, expected);
        let text = render(&index).unwrap();
        assert!(text.ends_with("}\n"));
        let back: Index = serde_json::from_str(&text).unwrap();
        assert_eq!(back, index);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["plugins"][0]["permissions"]["files"], serde_json::json!(["read"]));
        assert!(value["plugins"][0].get("icon").is_some());
    }

    #[test]
    fn the_manifest_in_the_index_is_the_package_s_byte_for_byte() {
        let s = Scratch::new("verbatim");
        let folder = plugin_folder(&s);
        let zip = pack(&folder, &s.path("echo.wasm"), Some(&s.path("icon.png")), &[], &s.path("dist")).unwrap();
        let (_, entries) = verify_bytes(&std::fs::read(&zip).unwrap(), None).unwrap();
        let m = manifest_in(&entries).unwrap();
        assert_eq!(manifest::encode(&m), manifest::encode(&serde_json::from_str::<Manifest>(MANIFEST).unwrap()));
    }

    /// Regression: the installer's reader is the one that decides. A zip64 entry (the writer's `large_file`), a
    /// name repeated in another case, an entry that inflates 100.5 times, all pass the zip crate and are refused.
    #[test]
    fn verify_refuses_zip64_repeated_names_and_bombs_as_the_installer_does() {
        let s = Scratch::new("installer-rules");
        let good = MANIFEST.replace("  \"icon\": \"icon.png\"\n", "").replace("\"api.example.com\"] },\n", "\"api.example.com\"] }\n");
        let wasm: &[u8] = b"\0asm\x01\0\0\0";
        let zip64 = s.path("echo-0.2.0.zip");
        let mut w = ZipWriter::new(File::create(&zip64).unwrap());
        w.start_file("plugin.json", SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
        w.write_all(good.as_bytes()).unwrap();
        w.start_file("echo.wasm", SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true)).unwrap();
        w.write_all(wasm).unwrap();
        w.finish().unwrap();
        assert!(ZipArchive::new(File::open(&zip64).unwrap()).is_ok(), "the zip crate reads it");
        let err = verify(&zip64).unwrap_err();
        assert!(err.contains("zip64"), "{err}");
        let by_hand = |entries: &[(&str, &[u8])]| zipread::write_with(entries, |n| if n.ends_with(".wasm") { zipread::STORED } else { zipread::DEFLATE }, 0, &[]);
        let twice = by_hand(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), ("ECHO.WASM", wasm)]);
        let err = verify_bytes(&twice, Some("echo-0.2.0.zip")).unwrap_err();
        assert!(err.contains("repeats a name"), "{err}");
        let same = by_hand(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), ("echo.wasm", wasm)]);
        let err = verify_bytes(&same, Some("echo-0.2.0.zip")).unwrap_err();
        assert!(err.contains("repeats a name"), "{err}");
        let zeros = vec![0u8; 200_000];
        let bomb = by_hand(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), ("zeros.bin", &zeros)]);
        let err = verify_bytes(&bomb, Some("echo-0.2.0.zip")).unwrap_err();
        assert!(err.contains("inflates too much"), "{err}");
        assert!(zipread::inflates_too_much(1_005, 10, 100) && !zipread::inflates_too_much(1_000, 10, 100));
        let fine = by_hand(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), ("LICENSE", b"MIT")]);
        assert!(verify_bytes(&fine, Some("echo-0.2.0.zip")).is_ok());
        // Regression: the zip64 extra field in the local headers alone (Python's `zipfile`, `force_zip64=True`)
        // passed both verify and index.
        let zip64_extra = [0x01, 0x00, 16, 0, 3, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0];
        let local_only = zipread::write_split(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), ("LICENSE", b"MIT")], |n| if n == "LICENSE" { zipread::STORED } else { zipread::DEFLATE }, 0, &zip64_extra, &[]);
        let path = s.path("local-zip64/echo-0.2.0.zip");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &local_only).unwrap();
        assert!(verify(&path).unwrap_err().contains("zip64"));
        assert!(index(std::slice::from_ref(&path), 1).unwrap_err().contains("zip64"));
    }

    /// Regression: a `LICENSE.` or `NUL.txt` entry, a first local header whose name is `Plugin.json` while the
    /// directory says `plugin.json`, and a zip64 end record with its locator all passed verify and index, and the
    /// installer refuses each of them.
    #[test]
    fn verify_and_index_refuse_what_the_installer_refuses_since_its_9d56250() {
        let s = Scratch::new("installer-9d56250");
        let good = MANIFEST.replace("  \"icon\": \"icon.png\"\n", "").replace("\"api.example.com\"] },\n", "\"api.example.com\"] }\n");
        let wasm: &[u8] = b"\0asm\x01\0\0\0";
        let by_hand = |extra: &str| {
            zipread::write_with(&[("plugin.json", good.as_bytes()), ("echo.wasm", wasm), (extra, b"MIT")], |n| if n.ends_with(".wasm") { zipread::STORED } else { zipread::DEFLATE }, 0, &[])
        };
        let both = |label: &str, bytes: &[u8], says: &str| {
            let path = s.path(&format!("{label}/echo-0.2.0.zip"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            let err = verify(&path).unwrap_err();
            assert!(err.contains(says), "{label}: {err}");
            let err = index(std::slice::from_ref(&path), 1).unwrap_err();
            assert!(err.contains(says), "{label}: {err}");
        };
        let fine = by_hand("LICENSE");
        assert!(verify_bytes(&fine, Some("echo-0.2.0.zip")).is_ok());
        both("trailing-dot", &by_hand("LICENSE."), "not a plain file name");
        both("device", &by_hand("NUL.txt"), "not a plain file name");
        both("device-lower", &by_hand("com1"), "not a plain file name");
        assert!(!is_entry_name("LICENSE.") && !is_entry_name("NUL.txt") && !is_entry_name("aux") && is_entry_name("LICENSE"));
        let mut upper = fine.clone();
        assert_eq!(&upper[..4], b"PK\x03\x04");
        assert_eq!(&upper[30..41], b"plugin.json");
        upper[30] = b'P';
        both("local-name", &upper, "local header differs");
        // The zip64 end record and its locator between the directory and the classic record, as Python's
        // `zipfile` writes them past its file-count limit.
        let eocd = fine.len() - 22;
        let dir_size = u32::from_le_bytes(fine[eocd + 12..eocd + 16].try_into().unwrap());
        let dir_at = u32::from_le_bytes(fine[eocd + 16..eocd + 20].try_into().unwrap());
        let mut zip64 = fine[..eocd].to_vec();
        zip64.extend_from_slice(b"PK\x06\x06");
        zip64.extend_from_slice(&44u64.to_le_bytes());
        zip64.extend_from_slice(&[45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        zip64.extend_from_slice(&3u64.to_le_bytes());
        zip64.extend_from_slice(&3u64.to_le_bytes());
        zip64.extend_from_slice(&u64::from(dir_size).to_le_bytes());
        zip64.extend_from_slice(&u64::from(dir_at).to_le_bytes());
        zip64.extend_from_slice(b"PK\x06\x07\0\0\0\0");
        zip64.extend_from_slice(&(eocd as u64).to_le_bytes());
        zip64.extend_from_slice(&1u32.to_le_bytes());
        zip64.extend_from_slice(&fine[eocd..]);
        both("zip64-end", &zip64, "zip64");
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
            api: 1,
            keywords: (0..8).map(|k| format!("keyword-number-{k}-of-plugin-{i:03}")).collect(),
            permissions: manifest::Permissions { files: vec![manifest::FileAccess::Read, manifest::FileAccess::Write], net: vec!["a.example.com".into(), "b.example.com".into()] },
            icon: Some(format!("{RELEASES}/plugin-{i:03}-v1.0.0/icon.png")),
            package: Package { url: format!("{RELEASES}/plugin-{i:03}-v1.0.0/plugin-{i:03}-1.0.0.zip"), size: 1_234_567, sha256: "ab".repeat(32) },
        };
        let small = Index { v: 1, generated: 1, plugins: (0..3).map(|i| entry(i, "x".into())).collect() };
        assert_eq!(render(&small).unwrap().len(), serde_json::to_string_pretty(&small).unwrap().len() + 1);
        // Grow the descriptions until the written form is over the limit; the compact form is still under it.
        let mut n = 100;
        loop {
            let index = Index { v: 1, generated: 1, plugins: (0..MAX_PLUGINS).map(|i| entry(i, "字".repeat(n))).collect() };
            let pretty = serde_json::to_string_pretty(&index).unwrap().len() + 1;
            let compact = serde_json::to_string(&index).unwrap().len();
            if pretty > MAX_INDEX_BYTES {
                assert!(compact <= MAX_INDEX_BYTES, "compact {compact} is under, written {pretty} is over");
                let err = render(&index).unwrap_err();
                assert!(err.contains(&pretty.to_string()), "{err}");
                break;
            }
            assert!(render(&index).is_ok());
            n += 20;
            assert!(n <= 512, "the limit is reachable within a manifest's description");
        }
    }

    #[test]
    fn pack_refuses_what_the_installer_would() {
        let s = Scratch::new("refusals");
        let folder = plugin_folder(&s);
        let err = pack(&folder, &s.path("echo.wasm"), None, &[], &s.path("dist")).unwrap_err();
        assert!(err.contains("--icon"), "{err}");
        std::fs::write(s.path("not.wasm"), b"hello").unwrap();
        let err = pack(&folder, &s.path("not.wasm"), Some(&s.path("icon.png")), &[], &s.path("dist")).unwrap_err();
        assert!(err.contains("not a WebAssembly module"), "{err}");
        std::fs::write(s.path("bad name!.txt"), b"x").unwrap();
        let err = pack(&folder, &s.path("echo.wasm"), Some(&s.path("icon.png")), &[s.path("bad name!.txt")], &s.path("dist")).unwrap_err();
        assert!(err.contains("not a name"), "{err}");
        std::fs::write(folder.join("plugin.json"), MANIFEST.replace("\"echo\"", "\"Echo\"")).unwrap();
        let err = pack(&folder, &s.path("echo.wasm"), Some(&s.path("icon.png")), &[], &s.path("dist")).unwrap_err();
        assert!(err.contains("id"), "{err}");
    }

    #[test]
    fn verify_refuses_folders_other_methods_and_wrong_names() {
        let s = Scratch::new("verify");
        let write = |name: &str, entries: &[(&str, &[u8], CompressionMethod)]| {
            let path = s.path(name);
            let mut w = ZipWriter::new(File::create(&path).unwrap());
            for (n, bytes, method) in entries {
                w.start_file(*n, SimpleFileOptions::default().compression_method(*method)).unwrap();
                w.write_all(bytes).unwrap();
            }
            w.finish().unwrap();
            path
        };
        let wasm: &[u8] = b"\0asm\x01\0\0\0";
        let good = MANIFEST.replace("  \"icon\": \"icon.png\"\n", "").replace("\"api.example.com\"] },\n", "\"api.example.com\"] }\n");
        let ok = write("echo-0.2.0.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", wasm, CompressionMethod::Stored)]);
        assert!(verify(&ok).is_ok(), "{:?}", verify(&ok));
        let folder = write("echo-0.2.0-folder.zip", &[("sub/plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", wasm, CompressionMethod::Stored)]);
        assert!(verify(&folder).unwrap_err().contains("root"));
        let wrong_name = write("echo.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", wasm, CompressionMethod::Stored)]);
        assert!(verify(&wrong_name).unwrap_err().contains("echo-0.2.0.zip"));
        let no_entry = write("echo-0.2.0-noentry.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated)]);
        assert!(verify(&no_entry).unwrap_err().contains("echo.wasm"));
        let twice = write("echo-0.2.0-twice.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", wasm, CompressionMethod::Stored), ("ECHO.WASM", wasm, CompressionMethod::Stored)]);
        assert!(verify(&twice).unwrap_err().contains("repeats"));
        let not_wasm = write("echo-0.2.0-notwasm.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", b"nope", CompressionMethod::Stored)]);
        assert!(verify(&not_wasm).unwrap_err().contains("WebAssembly"));
        assert!(is_entry_name("tinyimg.wasm") && is_entry_name("LICENSE-MIT") && is_entry_name("a.b_c-d"));
        for bad in ["", ".hidden", "a/b", "a\\b", "回声.wasm", "a b", &"x".repeat(129)] {
            assert!(!is_entry_name(bad), "{bad:?}");
        }
    }
}
