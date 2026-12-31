# mGBA

`upstream/` holds files of mGBA 0.11.0 (<https://github.com/mgba-emu/mgba>), commit
`d93e4449b8b2ed334e70bd1eb629d3a4484851cb`, Copyright (c) 2013-2026 Jeffrey Pfau, under the Mozilla Public License 2.0
(`upstream/LICENSE`). They are the sources that `build.rs` names and the headers these reach, byte for byte as they are there.
`upstream/src/third-party/inih` is under the BSD license beside it.

Do not edit them, and do not copy from them into files of ours: the MPL holds for each file that has something of theirs in
it. What we need of mGBA is in `src/shim.c`, which only calls it. `gen/` stands in for what mGBA's CMake would write.

`sh crates/mgba-core/upstream.sh <checkout of mGBA>` says whether the files are still those of the checkout, and with
`--copy` takes them again, for a newer version. A file that a newer version adds is added by hand.

Whoever gets a program with this in it is told where the source is: the plug-in's `LICENSE-mGBA` says so, and is in its package.
