//! Builds mGBA with the C compiler alone, without its CMake.

use std::path::Path;

/// The sources, by folder under `upstream/src`.
const SOURCES: &[(&str, &str)] = &[
    ("arm", "arm decoder-arm decoder-thumb decoder isa-arm isa-thumb"),
    ("core", "bitmap-cache cache-set cheats config core directories input interface lockstep log map-cache mem-search rewind serialize sync thread tile-cache timing"),
    ("gb", "audio cheats core gb input io mbc memory overrides serialize sio timer video"),
    ("gb/mbc", "huc-3 licensed mbc pocket-cam tama5 unlicensed"),
    ("gb/renderers", "cache-set software"),
    ("gb/sio", "lockstep printer"),
    ("gba", "audio bios cheats core dma gba hle-bios input io memory overrides savedata serialize sharkport sio timer video"),
    // `gpio` is in `src/clock.c`.
    ("gba/cart", "ereader matrix unlicensed vfame"),
    ("gba/cheats", "codebreaker gameshark parv3"),
    ("gba/renderers", "cache-set common gl software-bg software-mode0 software-obj video-software"),
    ("gba/sio", "dolphin gbp lockstep"),
    ("platform/windows", "memory"),
    ("sm83", "decoder isa-sm83 sm83"),
    ("third-party/inih", "ini"),
    ("util", "audio-buffer audio-resampler circle-buffer configuration convolve crc32 elf-read formatting gbk-table geometry hash image interpolator md5 patch-fast patch-ips patch-ups patch ring-fifo sfo sha1 string table text-codec vector vfs"),
    ("util/image", "export font png-io"),
    ("util/vfs", "vfs-fd vfs-fifo vfs-mem"),
];
/// Only what a game needs: no debugger, no scripts, no threads, no files.
const DEFINES: &[&str] = &[
    "M_CORE_GBA",
    "M_CORE_GB",
    "ENABLE_VFS",
    "ENABLE_VFS_FD",
    "DISABLE_THREADING",
    "BUILD_STATIC",
    "MGBA_STANDALONE",
    "NOMINMAX",
    "WIN32_LEAN_AND_MEAN",
    "_UNICODE",
    "UNICODE",
    "HAVE_STRDUP",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for part in ["src/shim.c", "src/clock.c", "gen", "upstream"] {
        println!("cargo:rerun-if-changed={part}");
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut build = cc::Build::new();
    let from = Path::new("upstream/src");
    for (folder, names) in SOURCES {
        for name in names.split(' ') {
            build.file(from.join(folder).join(name).with_extension("c"));
        }
    }
    build
        .file("gen/version.c")
        .file("src/shim.c")
        .file("src/clock.c");
    for name in DEFINES {
        build.define(name, None);
    }
    build
        .define("MINIMAL_CORE", "2")
        .std("c11")
        .flag("-utf-8")
        .include("gen")
        .include("upstream/include")
        .include(from)
        // It is not ours to mend, and too slow to play without.
        .warnings(false)
        .opt_level(2)
        .compile("mgba");
    for library in ["shlwapi", "shell32", "ole32", "ws2_32"] {
        println!("cargo:rustc-link-lib={library}");
    }
}
