# Source

Copied unchanged from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-guest`,
commit `662586e02551080b01c4a787273680181f3148bc` (branch `yohaneowob/plugin-core`, 2026-12-19).

`deny.toml` refuses git dependencies, so the crate lives here as a copy and the plug-ins depend on it by path. When the
host's plug-in ABI or model changes, copy the crate again from the new commit and update this file; do not edit the
copy.
