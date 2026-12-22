# Source

Copied from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-host`,
commit `41b085262d6884a9b2335791dd03e3dff06dbe19` (2026-12-22, `main` with FinalTools #100). `src/` is unchanged.
`Cargo.toml` has one change, the only one in this copy: its last three lines, a blank line and the `[[example]]`
section naming `measure`, are left out, so the file ends with the `wasmi` line. The example (`examples/`) and the
host's own tests (`tests/`) are not copied.

It is here for tests only, `plugins/*/tests/host.rs`, which run the release modules through the host's own engine and
limits; nothing a plug-in ships depends on it. `deny.toml` refuses git dependencies, so it lives here as a
copy, as `ft-plugin-core` does. When the host changes, copy the crate again from the new commit and update this file;
do not edit the copy.
