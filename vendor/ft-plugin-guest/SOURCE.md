# Source

Copied unchanged from the FinalTools repository (<https://github.com/finalseries/FinalTools>), path `crates/ft-plugin-guest`,
commit `0ce35d8f694bae4b982a5e0d3eee1991ae21ad83` on `main` (2026-12-19, FinalTools #59 squash-merged; the crate's tree there is the
same as at `33bed25`, the pull request's last commit).

`deny.toml` refuses git dependencies, so the crate lives here as a copy and the plug-ins depend on it by path. When the
host's plug-in ABI or model changes, copy the crate again from the new commit and update this file; do not edit the
copy.
