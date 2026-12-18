//! `ft-store`: the store's build tool. Three commands, no options file:
//!
//!     ft-store pack  --plugin <folder with plugin.json> --wasm <built .wasm> [--icon <png>] [--extra <file>]... --out <dir>
//!     ft-store verify <zip>...
//!     ft-store index --out <index.json> <zip>...
//!
//! `pack` writes `<id>-<version>.zip` into `--out` with every file at the zip's root (`plugin.json`, the `.wasm`
//! under the manifest's `entry` name, the icon, the extras), stored or deflated, nothing else; `verify` checks a zip
//! against the rules FinalTools installs by; `index` reads each zip's `plugin.json`, hashes the zip and writes
//! `index.json` with the download address each package will have on this repository's Releases. Signing
//! (`index.json.sig`) is the release script's with the release key, which this tool never touches.
//!
//! The formats are `docs/store.md`'s.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ft_plugin_core::manifest::{self, Manifest, Plugin};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The repository whose Releases hold the packages and the index.
pub const RELEASES: &str = "https://github.com/finalseries/FinalTools-plugins/releases/download";
pub const INDEX_VERSION: u32 = 1;
pub const MAX_ENTRIES: usize = 32;
pub const MAX_ENTRY_BYTES: u64 = 64 << 20;
pub const MAX_TOTAL_BYTES: u64 = 96 << 20;
pub const MAX_PACKAGE_BYTES: u64 = 64 << 20;
pub const MAX_ICON_BYTES: u64 = 1 << 20;
pub const MAX_PLUGINS: usize = 500;
pub const MAX_INDEX_BYTES: usize = 1 << 20;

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
            let text = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
            std::fs::write(&out, format!("{text}\n")).map_err(|e| format!("{}: {e}", out.display()))?;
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
    !s.is_empty() && s.len() <= 128 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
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

/// The checks FinalTools makes before it installs a package, so a bad one is caught here first. Returns the
/// checked manifest.
pub fn verify(path: &Path) -> Result<Plugin, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size == 0 || size > MAX_PACKAGE_BYTES {
        return Err(format!("{}: {size} bytes; a package is 1 byte to 64 MiB", path.display()));
    }
    let mut archive = ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
    if archive.is_empty() || archive.len() > MAX_ENTRIES {
        return Err(format!("{}: {} entries; 1 to {MAX_ENTRIES} allowed", path.display(), archive.len()));
    }
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    let mut manifest_text = None;
    let mut heads: Vec<(String, Vec<u8>, u64)> = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        // `name()` is an error for a name the zip stores in a form it cannot read as text; such a name is refused.
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            return Err(format!("{}: entry {i} has no readable name", path.display()));
        };
        if entry.is_dir() || !is_entry_name(&name) {
            return Err(format!("{}: entry {name:?} is not a plain file name at the root", path.display()));
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(format!("{}: entry {name:?} appears twice (names are compared without case)", path.display()));
        }
        if entry.encrypted() {
            return Err(format!("{}: entry {name:?} is encrypted", path.display()));
        }
        if !matches!(entry.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
            return Err(format!("{}: entry {name:?} uses {:?}; only stored and deflate are read", path.display(), entry.compression()));
        }
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(format!("{}: entry {name:?} is over 64 MiB", path.display()));
        }
        total += entry.size();
        if entry.compressed_size() > 0 && entry.size() / entry.compressed_size().max(1) > 100 {
            return Err(format!("{}: entry {name:?} expands more than 100 times", path.display()));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| format!("{}: entry {name:?}: {e}", path.display()))?;
        if bytes.len() as u64 != entry.size() {
            return Err(format!("{}: entry {name:?} is not the size the directory says", path.display()));
        }
        if name == manifest::FILE {
            manifest_text = Some(String::from_utf8(bytes.clone()).map_err(|_| format!("{}: plugin.json is not UTF-8", path.display()))?);
        }
        heads.push((name, bytes.iter().take(8).copied().collect(), bytes.len() as u64));
    }
    if total > MAX_TOTAL_BYTES {
        return Err(format!("{}: expands to over 96 MiB", path.display()));
    }
    let text = manifest_text.ok_or_else(|| format!("{}: no plugin.json", path.display()))?;
    let plugin = manifest::decode(&text).map_err(|e| format!("{}: plugin.json: {e}", path.display()))?;
    let find = |n: &str| heads.iter().find(|(name, _, _)| name == n);
    match find(&plugin.entry) {
        Some((_, head, _)) if head.starts_with(b"\0asm") => {}
        Some(_) => return Err(format!("{}: {} is not a WebAssembly module", path.display(), plugin.entry)),
        None => return Err(format!("{}: the entry {} is not in the package", path.display(), plugin.entry)),
    }
    if let Some(icon) = &plugin.icon {
        match find(icon) {
            Some((_, head, len)) if head.starts_with(&[0x89, b'P', b'N', b'G']) && *len <= MAX_ICON_BYTES => {}
            Some(_) => return Err(format!("{}: {icon} is not a PNG under 1 MiB", path.display())),
            None => return Err(format!("{}: the icon {icon} is not in the package", path.display())),
        }
    }
    let expected = package_file(&plugin);
    if path.file_name().and_then(|n| n.to_str()) != Some(expected.as_str()) {
        return Err(format!("{}: a package of {} {} is named {expected}", path.display(), plugin.id, plugin.version));
    }
    Ok(plugin)
}

/// The manifest inside a package, as text.
fn manifest_in(path: &Path) -> Result<Manifest, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut entry = archive.by_name(manifest::FILE).map_err(|e| format!("{}: plugin.json: {e}", path.display()))?;
    let mut text = String::new();
    entry.read_to_string(&mut text).map_err(|e| format!("{}: plugin.json: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: plugin.json: {e}", path.display()))
}

/// The index of `zips`, each verified, with the download address each will have once released under its tag.
pub fn index(zips: &[PathBuf], generated: u64) -> Result<Index, String> {
    if zips.is_empty() || zips.len() > MAX_PLUGINS {
        return Err(format!("1 to {MAX_PLUGINS} packages make an index; {} given", zips.len()));
    }
    let mut plugins = Vec::new();
    let mut ids = BTreeSet::new();
    for zip in zips {
        let plugin = verify(zip)?;
        if !ids.insert(plugin.id.clone()) {
            return Err(format!("{}: a second package of {}", zip.display(), plugin.id));
        }
        // The index copies the manifest's own fields, not the checked form, so they match byte for byte.
        let m = manifest_in(zip)?;
        let bytes = std::fs::read(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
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
    let text = serde_json::to_string(&index).map_err(|e| e.to_string())?;
    if text.len() > MAX_INDEX_BYTES {
        return Err(format!("the index is {} bytes; FinalTools reads at most {MAX_INDEX_BYTES}", text.len()));
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        let names: Vec<String> = (0..archive.len()).map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned()).collect();
        assert_eq!(names, ["plugin.json", "echo.wasm", "icon.png", "LICENSE"]);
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
        let text = serde_json::to_string_pretty(&index).unwrap();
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
        let m = manifest_in(&zip).unwrap();
        assert_eq!(manifest::encode(&m), manifest::encode(&serde_json::from_str::<Manifest>(MANIFEST).unwrap()));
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
        assert!(verify(&twice).unwrap_err().contains("twice"));
        let not_wasm = write("echo-0.2.0-notwasm.zip", &[("plugin.json", good.as_bytes(), CompressionMethod::Deflated), ("echo.wasm", b"nope", CompressionMethod::Stored)]);
        assert!(verify(&not_wasm).unwrap_err().contains("WebAssembly"));
        assert!(is_entry_name("tinyimg.wasm") && is_entry_name("LICENSE-MIT") && is_entry_name("a.b_c-d"));
        for bad in ["", ".hidden", "a/b", "a\\b", "回声.wasm", "a b", &"x".repeat(129)] {
            assert!(!is_entry_name(bad), "{bad:?}");
        }
    }
}
