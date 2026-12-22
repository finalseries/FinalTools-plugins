# FinalTools 插件開發

`finalseries/FinalTools-plugins` 是公開的 Rust + WebAssembly 倉庫。CI 只用 GitHub 託管的 `ubuntu-latest`，禁止接入 MSI 或其他自架 Runner。

## 本機開發（MSI / yohan）

- 使用穩定版 Rust 1.100 以上。超過 3 步的任務，在工作樹根目錄維護已忽略的 `TASKS.md`，記錄進度與下一步。不要把 `/target/` 加入 `.worktreeinclude`。
- 開發中與開 PR 前只檢查改動的 Rust 檔與受影響的 crate。將下列佔位符換成實際路徑與套件名稱。保留 `vendor/` 的上游格式。

```sh
rustfmt --edition 2021 --check --config skip_children=true -- <改動的.rs檔>
cargo clippy -p <crate> --all-targets -- -D warnings
cargo test -p <crate>
```

- TinyImg 的 `tests/host.rs` 會觸發 release WASM 建置，本機改跑 `cargo test -p tinyimg --lib`。全 workspace 測試、`cargo deny check` 與啟用 LTO 的 release WASM 建置交給雲端 CI。排查 WASM 建置時才安裝 `wasm32-unknown-unknown` 並依 README 重現。
- 重現宿主測試時沿用 `.github/workflows/ci.yml` 的 `cargo test --workspace` 與四個 `--config` 參數。CI 只最佳化第三方 `wasmi`、`wasmi_core`、`wasmi_ir`，只關閉 `wasmi` 的除錯斷言以啟用尾呼叫，保留專案與 `vendor/` 的斷言及宿主 120 秒時限。
- 每次 commit、rebase、cherry-pick 均用 `git -c user.name=yohaneowo -c user.email=74855079+yohaneowo@users.noreply.github.com <子命令> ...`。推送前核對 `git log --format='%h %ae %ce %s' origin/main..HEAD` 的作者和提交者信箱。不得自行合併至 `main`。

## 公開庫審查（babysit-pr）

開 PR 後只貼一個審查標籤，從 `review:neon`、`review:astra`、`review:opus`、`review:hydrogen` 選與撰寫者不同廠商的模型家族。貼標籤後與每次重推後，在本機 PowerShell 執行一次。

```powershell
bun run "$env:USERPROFILE\Documents\ai-pr-reviewer\src\cli.ts" --repo finalseries/FinalTools-plugins --pr <編號>
```

核對最新 HEAD 的審查留言和 `AI PR Review` 狀態。修正有效問題、窄測、重推並重審，直到 0 blocker 且綠燈，不設總輪數上限。同一問題連續兩次退回且無進展、涉及產品抉擇或審查流程報錯時，立即停手回報。

只剩雲端 CI 時，確認已觸發，回報 PR 連結與狀態後退場。交給協調者用 `watch-pr` 接手，禁止在大上下文中輪詢。
