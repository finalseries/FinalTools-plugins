# FinalTools 插件開發

`finalseries/FinalTools-plugins` 是公開倉庫，插件是用 Rust 寫的原生 Windows 程式。同倉庫 PR 的 lint、測試和獨立快取預熱可用 Blacksmith 的 4 vCPU Windows 2025。其餘工作只用 GitHub 託管的 `windows-latest`，禁止接入 MSI 或其他自架 Runner。只發布 CI 從 `main` 編出的插件包，不發布本機編的（`docs/store.md`）。

Blacksmith 的 GitHub Actions 花費上限保持 $0，選「Block new work」。工作在第一步前被拒時，該項 PR 檢查自動改在 GitHub 執行。已開始的檢查失敗仍會擋住 PR。若服務中斷，將倉庫 Actions 變數 `BLACKSMITH_DISABLED` 設成 `true`，重新執行 CI。解除後若需重建快取，可在 `main` 手動執行「Warm Blacksmith cache」。

## 本機開發（MSI / yohan）

- Windows PowerShell 不展開 Bash 的 `{a,b}` 路徑。用 `rg` 時列出檔名或傳 `-g '*.rs'`。直接呼叫 Cargo，避免 PowerShell 函式吞掉 `--`。若執行原則擋下 npm 安裝的 `.ps1`，改用同名 `.cmd`，保留原有執行原則。
- 在其他工作樹開 PR 前，用 `git worktree list` 核對分支。從沒有遠端設定的目錄監看 PR 時傳入完整網址。查本機審查器的參數時讀取 CLI 原始碼，它不支援 `--help`。
- 使用穩定版 Rust 1.100 以上。超過 3 步的任務，在工作樹根目錄維護已忽略的 `TASKS.md`，記錄進度與下一步。不要把 `/target/` 加入 `.worktreeinclude`。
- 開發中與開 PR 前只檢查改動的 Rust 檔與受影響的 crate。將下列佔位符換成實際路徑與套件名稱。不要改 `vendor/`；要更新時改 FinalTools，再跑 `tools/vendor.sh`。
- 同一工作樹的 Clippy 和測試依序跑。若有多個工作樹同時編譯，按可用核心和記憶體分配各自的 Cargo 工作數，替桌面留餘裕。例如在 20 個邏輯處理器上同時跑 3 組，可在各自的 PowerShell 命令工作階段設 `$env:CARGO_BUILD_JOBS = '4'`，已有更低上限就沿用。這樣宿主測試叫起的 Cargo 也會繼承上限。它不限制測試執行緒或單次連結的記憶體。做視窗回應時間量測時，讓大型編譯先結束，刻意測高負載時除外。

```sh
rustfmt --edition 2021 --check --config skip_children=true -- <改動的.rs檔>
cargo clippy -p <crate> --all-targets -- -D warnings
cargo test -p <crate> --lib
```

- 上例適用於只需單元測試的函式庫。改到訊息、請求、宿主或整合測試，或套件沒有函式庫（如 `ft-store`）時，直接跑一次 `cargo test -p <crate>`，它已包含單元測試。插件的 `tests/host.rs` 會編譯發行版程式（LTO，約一分鐘），再用 `vendor/` 裡 FinalTools 自己的宿主執行。全部測試與 `cargo deny check` 交給雲端 CI。
- 發插件新版、上架新插件，或改 `store/store.json`、`store/front.json` 時，照 `.agents/skills/store-news/SKILL.md` 寫商店內容。
- 每次 commit、rebase、cherry-pick 均用 `git -c user.name=yohaneowo -c user.email=74855079+yohaneowo@users.noreply.github.com <子命令> ...`。推送前核對 `git log --format='%h %ae %ce %s' origin/main..HEAD` 的作者和提交者信箱。不得自行合併至 `main`。

## 公開庫審查（babysit-pr）

開 PR 後只貼一個審查標籤，從 `review:neon`、`review:astra`、`review:opus`、`review:hydrogen` 選與撰寫者不同廠商的模型家族。貼標籤後與每次重推後，在本機 PowerShell 執行一次。

```powershell
bun run "$env:USERPROFILE\Documents\ai-pr-reviewer\src\cli.ts" --repo finalseries/FinalTools-plugins --pr <編號>
```

核對最新 HEAD 的審查留言和 `AI PR Review` 狀態。修正有效問題、窄測、重推並重審，直到 0 blocker 且綠燈，不設總輪數上限。同一問題連續兩次退回且無進展、涉及產品抉擇或審查流程報錯時，立即停手回報。

只剩雲端 CI 時，確認已觸發，回報 PR 連結與狀態後退場。交給協調者用 `watch-pr` 接手，禁止在大上下文中輪詢。
