# Source

Copied from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-host`,
commit `f0421b4e143f97e806970fc2a2189371ddd1bc4e` (2026-12-22, a commit of FinalTools #100, a pull request not merged
yet: once it is, copy the crate again from `main` and name that commit here). `src/` is unchanged.
`Cargo.toml` has one change, the only one in this copy: its last three lines, a blank line and the `[[example]]`
section naming `measure`, are left out, so the file ends with the `wasmi` line. The example (`examples/`) and the
host's own tests (`tests/`) are not copied.

It is here for tests only, `plugins/*/tests/host.rs`, which run the release modules through the host's own engine and
limits; nothing a plug-in ships depends on it. `deny.toml` refuses git dependencies, so it lives here as a
copy, as `ft-plugin-core` does. When the host changes, copy the crate again from the new commit and update this file;
do not edit the copy.
