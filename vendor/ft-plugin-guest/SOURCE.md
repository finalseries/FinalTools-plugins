# Source

Copied unchanged from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-guest`,
commit `f0421b4e143f97e806970fc2a2189371ddd1bc4e` (2026-12-22, a commit of FinalTools #100, a pull request not merged
yet: once it is, copy the crate again from `main` and name that commit here).

`deny.toml` refuses git dependencies, so the crate lives here as a copy and the plug-ins depend on it by path. When the
host's plug-in ABI or model changes, copy the crate again from the new commit and update this file; do not edit the
copy.
