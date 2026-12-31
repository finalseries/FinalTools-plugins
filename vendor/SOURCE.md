# Source

Copied unchanged by `tools/vendor.sh` from FinalTools (<https://github.com/finalseries/FinalTools>), commit
`8163fe173aacbd634db3959891dcea3074ac3555` (2026-12-31):

- `crates/ft-common`: `Cargo.toml` and `src/`.
- `crates/ft-plugin-core`: `Cargo.toml` and `src/`.
- `crates/ft-plugin-guest`: `Cargo.toml` and `src/`.
- `crates/ft-plugin-host`: `Cargo.toml` and `src/`.
- `crates/ft-win-common`: `Cargo.toml` and `src/`.
- `crates/ft-plugin-store/src/zip.rs` and `page.rs`, for `ft-store`.

A plug-in depends on `ft-plugin-guest`, and through it on `ft-plugin-core`. `ft-plugin-host`, `ft-common` and `ft-win-common` run the
plug-ins in tests; nothing that ships has them in it.

When FinalTools changes one of them, run the script again. Do not edit the copies.
