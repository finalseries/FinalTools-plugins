# Source

Copied from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-host`,
commit `0ce35d8f694bae4b982a5e0d3eee1991ae21ad83` on `main` (2026-12-19, FinalTools #59 squash-merged; the crate's tree there is the
same as at `33bed25`, the pull request's last commit). `src/` is unchanged.
`Cargo.toml` has one change, the only one in this copy: its last three lines, a blank line and the `[[example]]`
section naming `measure`, are left out, so the file ends with the `wasmi` line. The example (`examples/`) and the
host's own tests (`tests/`) are not copied.

It is here for one test only, `plugins/tinyimg/tests/host.rs`, which runs the release module through the host's own
engine and limits; nothing a plug-in ships depends on it. `deny.toml` refuses git dependencies, so it lives here as a
copy, as `ft-plugin-core` does. When the host changes, copy the crate again from the new commit and update this file;
do not edit the copy.
