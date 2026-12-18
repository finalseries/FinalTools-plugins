# Source

Copied from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-host`,
commit `8f476f77582faea428d024be519a7ca07c0b5104` (branch `yohaneowob/plugin-core`, 2026-12-19): `Cargo.toml` and `src/` unchanged, except that the
`[[example]]` section is left out with the example and the tests it names, which are the host's own.

It is here for one test only, `plugins/tinyimg/tests/host.rs`, which runs the release module through the host's own
engine and limits; nothing a plug-in ships depends on it. `deny.toml` refuses git dependencies, so it lives here as a
copy, as `ft-plugin-core` does. When the host changes, copy the crate again from the new commit and update this file;
do not edit the copy.
