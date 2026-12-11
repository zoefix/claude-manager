# MCP 伺服器統一管理

這台電腦（Mac 或 Windows）與各帳號 VM 裡新增的 Claude Code MCP 都會出現在同一個管理頁面。主機來源可以提供給多個帳號；VM 來源只供原帳號使用，仍由原 VM 執行或連線，沒有跨帳號分享或改在主機執行。

主機來源刻意新增了信任邊界：不可信的 Linux 可以讓主機執行使用者在主機設定的 MCP 伺服器，並經由主機連到本機或區網上的伺服器。VM 來源的設定只用於清單與來源帳號的管理，不會成為主機的執行計畫；安全分析見 `docs/security.md`。

## 使用者決定的範圍

- 自動提供 Claude Code 在主機上設定的所有 MCP 伺服器（user 與每個專案），加上在 Claude Manager 手動加入的；之後新設定的會自動出現。
- 主機來源可以對個別帳號關閉；VM 來源只能替來源帳號開關或移除。
- 依伺服器的種類決定怎麼連（`McpRoute`）：

| route | 何時 | Linux 裡的設定 | 實際連線 |
|---|---|---|---|
| `thisComputer` | stdio 伺服器 | `{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","<id>"]}` | 每條連線在主機上啟動一個伺服器程式 |
| `forwarded` | http／sse，網址在主機或區網上 | `http(s)://127.0.0.1:<Linux 裡的 port><原本的路徑>`（原本是 `localhost` 時保留 `localhost`），標頭照抄 | Linux 的 loopback port → hub → 主機以 TCP 連到網址的 host:port |
| `direct` | http／sse，網址在網際網路上 | 展開後的設定（網址與標頭） | Linux 自己經帳號的代理連線，主機不經手 |
| `inVm` | VM 終端新增的原生設定 | 沿用來源 VM 的 Claude Code 設定 | 只在來源 VM 執行或連線，沿用該帳號的網路隔離 |

`forwarded` 的判斷（`mcp/route.rs`）：`localhost`、`*.localhost`、沒有點的名稱、`*.local`、`*.lan`、`*.home.arpa`、`*.internal`；loopback、私有、link-local、CGNAT（100.64/10，例如 Tailscale）、未指定位址，以及 IPv6 的 loopback、ULA、link-local 與它們的 IPv4 對應形式。其他都是 `direct`。只看網址的寫法，不在主機上查 DNS。

## 主機來源從哪裡讀（`mcp/discovery.rs`）

每次需要時重新讀，以檔案大小與修改時間快取。只接受一般檔案；開啟後重新檢查類型與大小，Unix 以非阻塞方式開啟，避免 FIFO 或讀取期間替換檔案卡住服務。

| 來源 | 位置 | id | 提供給 |
|---|---|---|---|
| user scope | `~/.claude.json` 最上層的 `mcpServers`（Windows：`%USERPROFILE%\.claude.json`；登入環境有 `CLAUDE_CONFIG_DIR` 時改讀那裡） | `user:<名稱>` | 所有工作階段 |
| local scope | 同一個檔案的 `projects.<資料夾>.mcpServers` | `local:<資料夾>:<名稱>` | 專案資料夾等於該資料夾的工作階段：與 Claude Code 相同，專案資料夾是 cwd 往上第一個有 `.git` 的資料夾，沒有就是 cwd 本身 |
| project scope | `projects` 列出的資料夾，以及共用資料夾與其 git 根目錄裡的 `.mcp.json` | `project:<資料夾>:<名稱>` | cwd 在該資料夾裡（含本身）的工作階段 |
| 手動加入 | Claude Manager 的資料庫與鑰匙圈 | `manual:<名稱>` | 所有工作階段 |
| 內建 | daemon 旁邊的 `cm-hostctl`（存在時才有） | `builtin:hostctl`（名稱 `host`） | **每個帳號都有**（2026-11-19 起），不能逐帳號開關；控制這台電腦，見 `docs/host-control.md` |
| 內建帳號瀏覽器 | App 隨附的固定版 Node 與 Chrome DevTools MCP | `builtin:chrome-devtools`（名稱 `cm-chrome-devtools`，介面顯示 Chrome DevTools） | **預設關閉**，逐帳號啟用；僅控制該帳號的 CM 瀏覽器，沿用其代理與 profile |
| 內建回報 | daemon 自己回答 | `builtin:feedback`（名稱 `cm-feedback`，介面顯示「Claude Manager 回報」） | **預設開啟**，可逐帳號關閉（`mcp_disabled`）；讓 Claude 直接送出 Claude Manager 的回報，見下方〈內建的 `cm-feedback`〉 |
| 內建分享頁 | daemon 自己回答 | `builtin:pages`（名稱 `cm-pages`） | **預設開啟**，可逐帳號關閉（`mcp_disabled`）；讓 Claude 把靜態網頁發布成公開連結並管理，見下方〈內建的 `cm-pages`〉 |

內建 `host` 的權限檢查與控制需要 daemon 和目前登入同一個畫面工作階段；WindowServer 重新啟動後留下的舊 daemon 由 `host.status` 的 `isGuiSessionLost` 告知，App 提供「重新啟動背景服務」，沒有帳號在執行時連線當下就自動重新啟動（見 `docs/host-control.md`〈權限與系統限制〉）。

團隊瀏覽器開著時（帳號瀏覽器是 Linux 裡的 Google Chrome，`docs/browser.md`），不提供內建帳號瀏覽器 MCP；以下相關內容適用於沒有團隊瀏覽器的人，macOS 與 Windows 都一樣。

內建帳號瀏覽器的條目固定可見；缺少執行元件時顯示問題並拒絕啟動，不要求使用者自行安裝 Node 或 npm 套件，也不改用一般 Chrome。
清單的 `problem: null` 是設定與元件存在檢查，不代表實際 MCP 工作階段已完成握手；執行時另會核對完整 inventory、簽章、帳號權限與目錄身分。驗收必須保留實際初始化及工具呼叫結果。
初始化和列出工具不開瀏覽器，第一次工具操作才重用既有帳號瀏覽器，或傳入空白頁啟動；原 profile 仍可能依既有設定恢復舊分頁，不改寫個人啟動偏好。連線結束只移除該次控制連線，瀏覽器持續執行。和核心之間的連線中斷時只讓當次工具呼叫失敗，MCP 伺服器保持連線，下一次工具呼叫重新連上帳號瀏覽器；daemon 以 warn 記錄原因（核心的 detach 理由，或 daemon 這端落後的訊息數與位元組）。bridge 本身失敗時，warn 另記 Node 的結束狀態與遮罩過的 stderr 結尾（最多 2 KiB）。Claude 連上一個頁面時會清掉該頁已存的 console 紀錄：daemon 在轉送 `Runtime.enable` 前先送 `Runtime.discardConsoleEntries`、`Log.enable` 前先送 `Log.clear`（只針對這條連線附加的該頁 session），等到回覆再送出，失敗或 5 秒沒回覆時照樣送出並記 warn。否則頁面會一次重播最多 1,000 則訊息，超過核心 DevTools 佇列的 128 則上限而被核心中斷；官方伺服器本來就不保留重播的訊息，代價是之後打開的 DevTools 看不到更早的紀錄。頁面載入時就一次印出上百則訊息時，當次工具呼叫仍可能失敗，下一次會重新連上；根本解法是下次重建核心時放寬 `kDevToolsOutputPackets`（見[帳號瀏覽器](browser.md)〈下次重建核心〉）。
停用 MCP、撤銷某個已授權共用資料夾或其身分改變時，結束受影響帳號的既有控制連線並拒絕舊連線憑證；不授予 `host` 的整機操作權限。包含 Claude Manager 自己資料夾的共用資料夾（例如家目錄）不給這個 MCP 讀取：Node 的權限無法排除其中的子資料夾。
私有 CDP 使用原有控制 IPC，沒有 TCP 或 WebSocket 偵錯連接埠。螢幕錄影（`screencast_start`／`screencast_stop`）不提供：Chromium 內建錄影把每一格畫面無上限地排給軟體編碼器，編碼程序也不在帳號瀏覽器允許啟動的 helper 之內，放行會讓記憶體暴漲或整個瀏覽器被關閉。daemon 的代理把這兩個工具從 `tools/list` 移除，呼叫時回傳 `isError` 並建議改用 `take_screenshot`；MCP 伺服器送出的 `Page.startScreenRecording` 也直接回 CDP 錯誤，不會轉給瀏覽器。檔案上傳及需要 Node 直接連外的功能目前不提供；完整套件版本、檔案與網路限制及驗證方式見 [內建 Chrome DevTools MCP](../scripts/mcp/README.md)。
Windows 已用真正核心、官方 MCP 與全新 profile 完成 DOM、快照、PNG、雙連線及跨帳號分頁控制拒絕驗證；EOF／取消只結束自己的 Node，瀏覽器再由原有關閉流程正常結束。證據在 `target/mcp-native-fixtures/native-acceptance-8555fd5cf212473c82e1d659ddb38e2c/summary.json`，原始 74 份檔案的 SHA 與四張實際 PNG 均已核對。
Mac 已完成 production core 的七組原生測試共 174 項，以及最終簽章 App 內真實 core／launcher／Node 的同 profile、跨 profile 兩項 MCP 功能驗證；四張 PNG 的各自 nonce、EOF、正常關閉與測後簽章／MCP inventory 均通過。證據在 `target/mcp-native-fixtures/macos-final-app-31e9757c271d43759285293555108e9c.noindex/summary.json` 與 `visual-review.json`；這份證據取得時尚未替換原 Mac App，不代表隨後安裝後的 daemon／VM 流程已通過。2026-11-02 本機替換後，Zyi 的真實 MCP 初始化出現 EOF；已定位 Node 對兩個同字首授權目錄的裸目錄檢查誤擋，修正與新的本機驗收另行記錄，不回寫這份歷史測試結果。
Windows 測試機已經本次另外授權，更新到含內建 MCP 的 0.1.14 私有測試包；完整備份、正式服務驗證、App 前後六條 current-AppID WFP 規則，以及真 demo Linux VM 經正式 daemon 操作瀏覽器、停用拒絕與使用中撤權均通過。完整 ETW 涵蓋 browser 17 個與 Node 1 個程序生命週期，記錄遺失為 0、DNS 正向控制成立，本次未觀察到兩者直接傳送網路資料、DNS 或 mDNS；這不是線上封包擷取，也沒有新增 Node WFP 規則。demo 原本的 MCP 關閉值、VM running 狀態均已復原，沒有殘留本次 share 或 browser；證據在 `target/mcp-native-fixtures/native-acceptance-8555fd5cf212473c82e1d659ddb38e2c/installed-product-preparation-53ccb17fa48c496f8ae5a9a539066b65/execution-0105abac3b064ec59f9a15e2cf4d68ae/`。已發布版本尚未包含這項內建功能。

2026-11-02 的同字首目錄修正已重新打包並替換本機 Mac App，沿用原簽章與帳號資料，內建 Node 為官方 22.23.4；兩個既有帳號與八張設定資料表於安裝後核對一致。Zyi 的已安裝產品路徑已直接實測：真 Linux VM → daemon → bundled Node → 帳號瀏覽器的 initialize、32 個工具清單與 list_pages 均成功，cm-mcp／shell EOF 皆為 0、stderr 為 0；未呼叫模型、未導航或修改原分頁，頁面標題與網址未保存。證據：`target/browser-engine/devtools-macos-roots-fix-20261102.noindex/real-account-mcp-verification.json`，完整安裝證據與舊 App／資料位於本機私有備份 `/Applications/Claude Manager Update-20261102-e12b6c5a25.noindex`。同包另有兩個全新 profile 的 DOM／四張 PNG／跨 profile 拒絕／正常關閉驗證，見 `target/mcp-native-fixtures/macos-final-app-b3439577717b4af2a454b66f3d8b361e.noindex/final-verification.json`；本次沒有新增 Mac OS 網路隔離驗收，也未把新版 Node／目錄驗證套用到 Windows。

- 同一個工作階段裡同名時：local > project（越接近 cwd 越優先）> user > 手動。被關閉或有問題的伺服器讓給下一個。
- 共用資料夾在 Linux 裡路徑與主機相同（Windows 是 `/mnt/cm-host/<磁碟>/…`，雙向對應在 `cm_instance::{guest_path, host_path}`），所以 cwd 可以直接和這些資料夾比對。
- `.mcp.json` 只讀和某個共用資料夾有關（互相包含）的專案資料夾，避免碰到從沒共用過的資料夾（例如觸發 macOS 的隱私權提示）。
- 條目格式：`{type?: "stdio", command, args?, env?}`（沒有 type 但有 command 就是 stdio）、`{type: "http" | "sse", url, headers?}`。其他（`ws`、`sdk` 等）、缺欄位、格式不對的條目照樣列出，附上 `problem`（英文，給 log 與介面），不會提供。
- `${VAR}` 與 `${VAR:-預設值}` 依 Claude Code 的規則，以主機的登入環境展開（command、args、env、url、headers）。用到沒設定、又沒有預設值的變數時列為 `problem`。手動加入的值照字面使用，不展開。
- 上限：`~/.claude.json` 64 MiB、`.mcp.json` 1 MiB、每份清單 256 個伺服器、args 256 個、env 256 個、headers 64 個、每個字串 64 KiB；不允許 NUL，標頭值不允許換行。變數展開後再檢查一次。

### Linux 能改的 `.mcp.json` 一律不用

`.mcp.json` 在專案資料夾裡；只要原始路徑或解開 symlink 後的路徑位於任何帳號可寫的共用資料夾內，Linux 就能改寫它，等於能讓主機執行任意指令、連到任意區網位址，或把主機的環境變數（`${…}`）塞進標頭送出去。所以這種伺服器列出來但附上 `problem`，任何 route 都不提供。要在 Linux 使用它，請在 Claude Manager 手動加入，或用 Claude Code 的 local／user scope 設定（這兩個存在 `~/.claude.json`，家目錄沒有被可寫地共用時 Linux 碰不到）。Linux 裡的 Claude Code 本來就會自己讀共用資料夾裡的 `.mcp.json`（在 Linux 裡執行，與主機無關）。自訂 `CLAUDE_CONFIG_DIR` 內的 `.claude.json` 也套用相同的可寫檢查。

這些共用 `.mcp.json` 仍可列入 VM 原生來源管理；它們不會因此取得主機執行或轉接權限。

## 每個帳號的開關與手動加入（`mcp.*`）

- `mcp.list`：主機來源與每個 VM 的最後同步清單，含 `source`、`route`、`disabledFor`、`problem`。機密只給名稱（`envNames`、`headerNames`）；VM 的引數遮蔽、網址只保留 origin。
- `mcp.setEnabled {server, instance, enabled}`：主機來源更新個別帳號的選擇，之後的新連線重新檢查；內建 `host`（`builtin:hostctl`）每個帳號都有，對它一律回 `invalid_request`；VM 來源直接更新原帳號的原生設定，`instance` 必須等於來源帳號。VM 的既有 Claude 工作階段不保證立即斷線，變更在 Claude Code 下次讀取設定時生效。
- `mcp.add {name, transport}`：新增主機共用來源；名稱 `[A-Za-z0-9_-]{1,64}`，和任何主機來源同名時回 `invalid_request`，VM 的同名項目不阻止新增。env 與 header 的值存在鑰匙圈（`mcp:<uuid>`，Windows 認證管理員每筆上限 2560 bytes，所以拆成多筆），資料庫只存名稱；所有值合計上限 64 KiB。
- `mcp.remove {server}`：可移除手動加入或 VM 來源，主機自動發現的只能關閉。VM user／local 移除原條目；VM project 只在來源帳號隱藏並停用，保留共用 `.mcp.json`。新增、移除與重設的資料庫／鑰匙圈變更會依序處理；鑰匙圈寫入失敗時回復資料庫並清除可能已寫入的值。
- VM 來源離線時只顯示快取，開關與移除回 `instance_not_running`，不會自動啟動 VM；其他帳號試圖開關它時回 `invalid_request`。提交前檢查發現設定已被終端改動時拒絕覆寫，更新清單並回 `busy`；最後檢查與替換之間的競態限制見下方。
- 資料庫：`mcp_servers`、`mcp_disabled`、`mcp_enabled`、`vm_mcp_catalog`（見 `docs/data-model.md`）。Chrome DevTools 以 `mcp_enabled` 逐帳號啟用，缺少紀錄時關閉（`mcp_enabled` 只給它用；內建 `host` 不存選擇，舊版留下的列由 `0047_host_control_for_everyone.sql` 刪除）；內建 `cm-feedback`、`cm-pages` 和一般來源一樣以 `mcp_disabled` 逐帳號關閉；刪除帳號時它的選擇與 VM 清單快取一併刪除。`system.reset` 清除選擇與手動項目（含鑰匙圈的值），內建條目仍可見：Chrome DevTools 恢復關閉、`cm-feedback`、`cm-pages` 恢復開啟，`host` 照舊每個帳號都有。
- CLI：`cm mcp list [--json]`、`cm mcp enable|disable <伺服器> --account <帳號>`、`cm mcp add <名稱> [--env NAME[=值]]… -- <指令> [參數…]`、`cm mcp add <名稱> --url <網址> [--sse] [--header "Name: 值"]…`、`cm mcp remove <伺服器>`。只寫名稱時會以不顯示的方式詢問值，避免留在 shell 歷史裡。

## Linux 裡的 `cm-mcp`

VM 內輔助腳本隨 assets 版本安裝（`cm_guest::assets::ASSETS_VERSION`，v19 起登記與掃描回報 `files`，另有只印出它的 `cm-mcp-files`；以下 v6、v7 的驗收是當時的版本），包含 `/usr/local/libexec/cm/cm-mcp`、`cm-mcp-sync`、`cm-mcp-account`（`cm_instance::MCP_ACCOUNT`）與 `cm-mcp-files`（`cm_instance::MCP_FILES`），Python 3（`#!/usr/bin/python3 -I`；`cm-mcp-files` 是 `-IS`，不載入 site。Linux 把 `#!` 後面整串當成一個參數，所以選項要寫在一起）。v7 修正 SSH EOF 傳遞，已在下方 Windows v3 實測；本輪 Mac 已安裝 App 的驗收仍是 v6。Debian 雲端映像都有 python3（cloud-init 需要它）；2026-10-20 在 Test1 確認是 3.13.5。

| 角色 | 誰執行 | 做什麼 |
|---|---|---|
| `hub` | daemon，Linux 就緒後以 exec 工作階段啟動 | 在 `~/.cache/cm-mcp/hub.sock`（資料夾 0700、socket 0600，啟動時取代舊的）等本機連線；為每個 forwarded 伺服器在 Linux 的 `127.0.0.1` 與 `::1` 聽一個 port（優先用網址的 port，被占用或小於 1024 時改用空的 port）。每條連線以 stdout 問 daemon；stdin 讀到 EOF 就清掉 socket 結束 |
| `connect <id>` | Linux 裡的 Claude Code | 連上 hub（hub 剛啟動時最多等 20 秒），送出 `{connect, cwd, caller}`（`caller`：父程序 pid 與 `CLAUDE_CODE_SESSION_ID`，是每段對話連線上限的依據），等到 `{"ok":true}` 才開始在 stdin／stdout 與 socket 之間搬資料；被拒絕時把原因寫到 stderr，以 1 結束 |
| `attach <conn> <nonce>` | daemon，每條連線開一個新的 exec 工作階段 | 向 hub 認領連線：nonce（16 bytes 隨機）以固定時間比較，hub 用 `SCM_RIGHTS` 把連線的 fd 交給它，它回一個 byte 確認後 hub 才關掉自己那份（macOS 上傳送中的 socket 被關掉會斷線）。之後 hub 不在資料路徑上 |
| `write-config <名稱>` | daemon，每個 `claude` 工作階段開始前 | 把 stdin 的 JSON 寫成 `~/.cache/cm-mcp/configs/<名稱>.json`（0600，`O_EXCL|O_NOFOLLOW` 寫暫存檔再改名），印出路徑；順便刪掉超過 2 天的舊檔 |

hub 與 daemon 之間是一行一個 JSON（`mcp/protocol.rs`）：

| 方向 | 訊息 |
|---|---|
| hub → daemon | `{"ready":1}`、`{"open":n,"nonce":"<32 hex>","server":"<id>","cwd":"<路徑>" 或 null,"caller":{"pid":n,"session":"<uuid>"}}`（`caller` 自 assets v18；格式不對時當成沒有，不拒絕連線）、`{"listening":{"<id>":port}}` |
| daemon → hub | `{"listen":[{"server":"<id>","port":p}]}`（整份取代）、`{"reject":n,"reason":"…"}` |

- 每條 MCP 連線是一個獨立的 SSH channel，流量控制由 SSH window 負責。guest 主動開 channel 仍然一律拒絕（`docs/security.md` #8）。
- hub 的上限：等待中的連線 64 條、沒人認領的連線 30 秒後關閉、本機連線的第一行 8 KiB 與 10 秒、控制行 64 KiB、forwarded 伺服器 64 個。

## 主機端（`crates/cm-daemon/src/mcp/`）

| 檔案 | 責任 |
|---|---|
| `discovery.rs`、`spec.rs`、`expand.rs` | 讀檔、解析條目、展開變數 |
| `route.rs` | route 判斷與 forwarded 的連線目標 |
| `catalog.rs` | 每個伺服器的檢查結果、計畫（展開後的設定）、對某帳號某 cwd 提供哪些 |
| `config.rs` | 產生 `--mcp-config` 的內容 |
| `manual.rs` | 手動加入的伺服器：檢查、資料庫與鑰匙圈 |
| `vm.rs`、`vm_protocol.rs` | VM 原生清單快取、來源帳號管理、有限大小的 metadata 與設定變更協定 |
| `hub.rs`、`protocol.rs`、`limits.rs` | 每個帳號的 hub 對話、訊息檢查、連線上限 |
| `connection.rs`、`pipe.rs` | 一條連線兩個方向的搬運 |
| `host_process.rs`、`command.rs`、`login_env.rs` | 在主機上啟動伺服器程式 |
| `runtime/real/mcp.rs` | 跟著 Linux 的狀態啟動、重啟 hub；`claude` 工作階段加上 `--mcp-config` |
| `crates/cm-daemon/src/crew/tools/` | 內建的 `crew`（駕駛員）與 `task`（成員）伺服器，由 daemon 自己回答，見下方〈內建的 `crew` 與 `task`〉 |

### hub 的生命週期

- Linux 進入 `Ready` 就以 `InstanceRuntime::open_service` 啟動 hub。這種工作階段不經過 daemon 的工作階段清單、不算活動（不會讓閒置的帳號一直開著）、不會開機、不等佈建。
- hub 在 Linux 執行中結束時，2 秒後重啟，連續失敗時間隔加倍到最多 5 分鐘；跑超過 2 分鐘就算正常，間隔回到 2 秒。
- Linux 離開 `Ready`（停止、當機）或帳號被丟掉時，這段期間所有連線一起結束，主機上的程式一併停止。

### 檢查每一個請求

`open` 送來的東西全部不可信：

1. 上限（2026-11-23 使用者決定，`mcp/limits.rs`）：每段對話同時最多 16 條（`MAX_CONVERSATION_CONNECTIONS`），整個帳號同時最多 128 條（`MAX_CONNECTIONS`）；新連線一次最多 128 條，之後每 250 ms 1 條。「一段對話」是 hub 說的 Claude Code 工作階段（`caller.session`，沒有時依 `caller.pid`）。依序檢查對話、帳號、速度；被兩種上限擋下的不花速度的額度，所以一段到頂的對話一直重試，也不會害別的對話被當成太快。
   - 沒有 `caller` 的連線只算帳號的上限：forwarded port 的 TCP 連線（hub 分不出是哪段對話，一段對話對同一個 HTTP 伺服器也可能開好幾條）、比 assets v18 舊的 hub、格式不對的 `caller`。全部算成同一段會擋到正常使用；帳號上限與速度照樣管著它們。
   - 拒絕的原因（英文，Claude Code 的 MCP log 看得到）：對話到頂 `this conversation has too many MCP connections open`、帳號到頂 `this account has too many MCP connections open`、太快 `this account opens MCP connections too quickly; try again`。daemon 的 log（`refused an MCP connection`）記下是哪個上限（`limit`：`conversation`／`account`／`rate`）、當時帳號開著幾條（`open`）、由幾個 Claude Code 工作階段佔著（`callers`），以及這段對話已開幾條（`conversation_open`；沒有 `caller` 時不記）。
   - 每個 `claude` 對每個經 hub 的伺服器各開一條（內建的 `host`、`cm-feedback`、`cm-pages`，加上這台電腦 Claude Code 設定裡的 stdio／本機 HTTP 伺服器）。以 6 個伺服器算，一個帳號同時可以開 21 段對話；一段對話要有超過 16 個伺服器才會碰到它自己的上限。分頁關掉、`claude` 結束、連線中斷或 Linux 停止時，兩層的名額都歸還（`mcp/hub_limits_tests.rs`）。背景保管的對話（手機開的、交還給背景服務的、沒人看但還沒閒置結束的）與做協作任務的 Claude Code 工作階段一樣佔著。
   - 突發 128 條是為了同時開始的對話（例如 20 段 × 6 個伺服器）都連得上：被拒的伺服器在那段對話裡就是連線失敗。之後每秒 4 條，限制反覆開關造成的程式啟動；全部用完後約 30 秒恢復。
   - 協作排程在開始任務前看帳號開著幾條：再開一段工作階段（以 16 條計）就會超過 128 條時，任務等到有連線關閉（`docs/delegation.md`〈帳號暫不接單〉）。
   - `caller` 是 Linux 說的，可以造假：對話上限只是讓出錯的對話佔不滿帳號，不是安全邊界。保護這台電腦的是帳號上限、速度與下面的整台電腦上限。
   - 整台電腦（所有帳號合計）同時最多 256 個 MCP 程式（`MAX_PROGRAMS`，2026-11-23 使用者決定）：只算在這台電腦上啟動程式的連線（stdio 伺服器，包括內建的 `host`，以及內建瀏覽器的 Node）；forwarded 的 TCP 與 daemon 自己回答的內建伺服器（`crew`、`task`、`ssh`、`cm-feedback`、`cm-pages`）不算（`Target::starts_program`）。計數放在所有帳號共用的 `McpHost`。要等連線準備好、知道會啟動程式時才能檢查（下面第 2 步之後、啟動程式之前），所以排在對話、帳號、速度之後，已經花掉的速度額度也不退：準備本身有成本，退回去會讓 Linux 在電腦滿載時不停觸發準備。超過時以 `this computer has too many MCP programs running` 拒絕，log 的 `limit` 是 `computer`，另帶整台電腦目前的程式數（`programs`）與帳號的 `open`、`callers`。名額在程式結束後才歸還，連線不論怎麼結束都一樣：Claude Code 關閉、Linux 那端斷線、Linux 停止、帳號被刪除（`mcp/hub_limits_tests.rs`）。
2. 重新讀設定，伺服器 id 必須存在、沒有問題、對這個帳號開著。
3. 有 `cwd`（stdio）：必須是乾淨的絕對 Linux 路徑（沒有 `.`、`..`、空的段落、控制字元）。user／手動伺服器可以從 VM 的家目錄等位置使用；local／project 伺服器另須對應回主機路徑、位於該帳號的共用資料夾，且符合該專案範圍。route 必須是 `thisComputer`。
4. 沒有 `cwd`（forwarded port）：伺服器必須適用於這個帳號的某個共用資料夾，route 是 `forwarded`。連線目標只來自主機的設定，Linux 選不了。
5. 通過後才啟動主機上的程式或連 TCP（10 秒逾時），再開 `attach`；失敗時以 `reject` 回原因（例如 `npx is not installed on the host`），原因會出現在 Linux 裡 Claude Code 的 MCP log。

一次卡住的讀取不能拖住整個帳號的 MCP：

- 第 2 步的檢查與準備（讀設定、鑰匙圈、內建瀏覽器元件）最多 15 秒，逾時就以 `reject` 拒絕並放回連線名額；Linux 會在 30 秒後放棄沒人認領的連線。
- 手動伺服器的鑰匙圈值同時讀取，每次最多等 8 秒；逾時的只有那一個伺服器不可用（「its values cannot be read from the keychain」），其他伺服器照常。讀取本身仍在背景進行，期間同一個伺服器的後續請求等待同一次讀取，不另開執行緒；讀完後下一次請求重新讀。
- 主機設定檔（`~/.claude.json`、`.mcp.json`）一次只讀一份，每次決定最多等 8 秒，逾時回 `busy`；等待不占用 blocking 執行緒。
- 內建瀏覽器伺服器的準備不再全程持有 MCP 設定鎖；準備完後才在鎖內（最多等 10 秒）重新確認仍為該帳號開啟、共用資料夾仍在，並取得撤權 epoch。關閉該伺服器時在同一把鎖內先改 epoch 再寫資料庫；取消分享先寫資料庫，再在鎖內依已記錄的授權改 epoch。準備時先記錄授權、最後才在鎖內讀資料庫，所以準備期間開始的兩種撤權都不會被漏掉。
- 內建瀏覽器元件的完整驗證（manifest 逐檔 SHA-256、App 與 Node 的 `codesign --verify --deep --strict`）通過後，在 macOS 記住 5 分鐘：期間只要元件資料夾、App 的 `Contents/MacOS`、`_CodeSignature` 與 `Info.plist` 裡任何項目的 inode、大小、修改時間或變更時間（使用者無法改回）不同，就重新完整驗證；驗證途中有變動的結果不記住。Windows 照舊每次讀取安裝清單驗證。
- 寫入 Linux 的持久登記先讀設定再拿帳號的登記鎖；比已寫入那次更早開始的讀取直接放棄，避免舊內容最後寫入。VM 原生設定的更新與開關不會再排在鑰匙圈讀取後面。

### 在主機上啟動伺服器

- 工作資料夾：local／project scope 用該專案資料夾，其他用家目錄。
- 環境：主機的登入環境，再加上伺服器自己的 env；Linux 的環境變數一個都不帶過來。
  - macOS：從 App 啟動的 daemon 只有最基本的環境，所以以使用者資料庫裡的登入 shell 跑一次 `-l -i`（和新開終端機相同），印出 `/usr/bin/env -0`，15 秒上限，結果快取 5 分鐘（過期後在背景重讀）。讀不到時用 daemon 自己的環境並在 `PATH` 前面加上 `/opt/homebrew/bin:/usr/local/bin`。真正的 VM 執行環境啟動時就先讀一次。
  - Windows：daemon 本身的使用者環境；啟動 daemon 的環境白名單以不分大小寫方式比對，保留 `Path`／`PATH` 與 `PATHEXT`，不因此放行其他 token 或秘密。
- 指令：有路徑分隔的照路徑（相對於工作資料夾），否則在那個環境的 `PATH` 裡找；不會在工作資料夾裡找。Windows 依 `PATHEXT` 補副檔名（`npx` → `npx.cmd`）；`.cmd`／`.bat` 經系統的 `cmd.exe /e:on /v:off /d /s /c` 執行並跳脫參數（無法安全跳脫時拒絕執行），不從 `PATH` 或環境變數尋找 `cmd.exe`。
- 子程序一律經 `cm_platform::spawn_child`（3 以上的 fd 不會被繼承；Windows 是 `CREATE_NO_WINDOW` 與 kill-on-close 的 job）。macOS 上自己是一個 process group，記錄在 `run/pids/`（daemon 當掉後下一個 daemon 會清掉）。
- 結束：Linux 客戶端送出 EOF 時，`attach` 關閉 stdout 與 stderr，讓 OpenSSH 送出 channel EOF；daemon 收到獨立的 `SessionEvent::Eof` 後關閉主機程式的 stdin，仍保留回傳方向，讓最後回應送完。主機程式最多有 5 秒自行結束，再對整個 group 送 SIGTERM，2 秒後 SIGKILL（Windows 由 job 結束整棵樹）；另一方向最多再等 30 秒，不必等整條 SSH channel 結束才通知 stdin。
- stderr 持續讀取以免堵住程序；debug log 只記錄有上限的位元組數及是否超出上限，不記錄內容，避免洩漏 token 或環境變數。

### `claude` 工作階段的設定

daemon 開 `claude` 工作階段前（`runtime/real/session.rs` → `RealAccount::with_mcp`）：

1. 等 Linux 就緒並裝好輔助腳本，再依帳號與工作階段的 cwd 算出要給的伺服器（每個名稱一個）；從停止狀態首次啟動也會登記。
2. 有 forwarded 的伺服器時，請 hub 為這個帳號所有可能用到的 forwarded 伺服器開好 port（hub 還沒就緒時最多等 5 秒，等不到就不給 forwarded 的）。
3. 以 `cm-mcp write-config session-<工作階段 id>` 寫進 Linux，在 Claude Code 的參數最前面加上 `--mcp-config=<路徑>`。必須用 `=` 的寫法：`--mcp-config` 接受任意多個值，分開寫會把使用者接著給的提示詞也當成設定檔。
4. 整件事最多 15 秒；沒有要給的、或失敗、逾時，工作階段照常開始，只是沒有這些伺服器（log 有 warning）。

Claude Code 對 `--mcp-config` 的處理（2.1.303 的程式碼與 2.1.300 實測）：可以是檔案或 JSON 字串；以 Linux 的環境再展開一次 `${…}`；這些伺服器屬於 `dynamic` scope，不需要像 `.mcp.json` 那樣先核准；Linux 自己的 user／project 設定仍然有效。

## 內建的 `crew` 與 `task`（協作）

設計與工具見 `docs/crew.md`，安全取捨見 `docs/security.md`〈協作（crew）〉。

- **只給 daemon 自己開的對話**：駕駛員對話拿到 `crew`（`builtin:crew/lead/<目標>/<token>`，工具為 `mcp__crew__*`），帳號成員的任務拿到 `task`（`builtin:task/<任務>/<token>`，`mcp__task__*`）。`SessionRequest.lead_tools`／`task_tools` 帶著 id 時 `--mcp-config` 才加上，`--allowedTools` 加 `mcp__crew` 或 `mcp__task`。使用者自己開的對話、桌面版、一般 shell 都沒有；不寫進 Linux 的持久設定（`.claude.json`）。
- 不在目錄裡：不出現在 `mcp.list`，`mcp.add` 不接受 `crew` 這個名稱；主機上同名（`crew`、`task`）的伺服器在這些工作階段裡被取代。
- **每個請求都檢查**：hub 要求它們時，token 必須仍有效、連線的帳號（hub 所屬的，Linux 無法冒充）必須就是那次執行的帳號；執行結束 token 即失效，任務的回答是 `this task is over, so its tools are closed`。通過後不啟動任何程式，`cm-mcp attach` 的連線由 daemon 以換行分隔的 JSON-RPC 回答（`mcp/builtin_rpc.rs`）。
- 這台電腦上的 agent 以 `cm team-task <任務> <token>`（`team.taskTools` 串流）連同一個 `task`。
- **進度**（`mcp/builtin_progress.rs`，daemon 自己回答的伺服器共用：`crew`、`task`、`ssh`、`cm-feedback`、`cm-pages`）：`tools/call` 帶了 `params._meta.progressToken`（字串或數字）時，工具可以回報進度（`merge` 每合完一個任務說一次）；呼叫超過 60 秒沒送任何東西時，daemon 自己送一則 `notifications/progress` 表示還活著，最多送 2 小時（跑更久的比較可能是卡住，交給客戶端自己的時限）。進度一律用請求的 token，`progress` 每則加一；回覆送出後、或呼叫被取消後不再送。被取消的呼叫不回覆（照 MCP 規範）；工具可以得知自己的回覆有沒有送出去（`merge` 靠這個補發消息）。Claude Code 等一個沒動靜的工具 30 分鐘就放棄；它的呼叫帶不帶 token 沒有實際查證，debug 記錄每次呼叫記下 `has_progress_token`（JAG18CWA）。
- 記錄裡的 id 一律遮掉 token（`mcp/hub.rs` 的 `shown`）。

## 內建的 `ssh`（SSH 伺服器）

設計見 `docs/ssh-servers.md`，安全取捨見 `docs/security.md`〈2026-11-16 SSH 伺服器統一管理〉。

- id 是 `builtin:ssh`，Claude Code 裡的名稱是 `ssh`（工具為 `mcp__ssh__*`）。和 `crew` 一樣不在目錄裡：不出現在 `mcp.list`，不寫進 Linux 的持久設定，`mcp.add` 不接受 `ssh` 這個名稱。
- 帳號在工作階段開始時至少被授權一台伺服器，`--mcp-config` 才加上 `"ssh": {"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:ssh"]}`，`--allowedTools` 加上 `mcp__ssh`；協作任務的工作階段照常有。主機上同名的伺服器在這些工作階段裡被它取代。
- hub 的 `open` 要求 `builtin:ssh` 時不啟動任何程式，`cm-mcp attach` 的連線由 daemon 以換行分隔的 JSON-RPC 回答（和 `crew` 共用同一份實作）。每次工具呼叫重新檢查授權。
- 轉發（`forward_open`）以 `ssh-forward:<n>` 為 id 加進 hub 的 `listen` 清單，和 forwarded 伺服器共用 64 個上限；hub 對它送 `open` 時，daemon 開伺服器上的 `direct-tcpip` 承載這條連線。

## 內建的 `cm-feedback`（Claude 自己送出回報）

流程、次數與 App 的檢視見 `docs/feedback.md`〈Claude 自己送出的回報〉，安全取捨見 `docs/security.md`〈2026-11-17 Claude 自己送出回報〉。

- id 是 `builtin:feedback`，Claude Code 裡的名稱是 `cm-feedback`（工具 `mcp__cm-feedback__submit_feedback`）。和 `host`、Chrome DevTools 一樣列在 `mcp.list`（`source: builtIn`），但**預設開啟**：開關存在 `mcp_disabled`，`mcp.setEnabled` 照常使用；`mcp.add` 不接受 `cm-feedback` 這個名稱。
- 它是目錄裡的一個條目（`mcp/builtin_feedback.rs`），所以和其他使用者範圍的伺服器一樣進入每個工作階段的 `--mcp-config`（`{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:feedback"]}`）與 Linux 的持久設定；開著時 `--allowedTools` 加上 `mcp__cm-feedback`，Claude Code 不另外詢問（使用者決定直接送出）。一般 shell 裡的 `claude` 會照 Claude Code 的規則詢問。
- hub 的 `open` 要求 `builtin:feedback` 時，呼叫者是 hub 所屬的帳號，cwd 必須是合格的 Linux 絕對路徑，帳號沒有關閉它；通過後不啟動任何程式，`cm-mcp attach` 的連線由 daemon 以換行分隔的 JSON-RPC 回答（`mcp/builtin_rpc.rs`，每列 256 KiB、同時 2 個呼叫）。每次工具呼叫再檢查一次開關與登入。
- 讀截圖用 `Launcher::spawn` 在帳號的 Linux 裡執行（和 `ssh` 工具搬移非共用資料夾的檔案相同的 exec 工作階段）。

## 內建的 `cm-pages`（Claude 發布分享頁）

流程、規則與 App 的管理見 [share-pages.md](share-pages.md)，安全取捨見 `docs/security.md`〈2026-11-20 分享頁〉。

- id 是 `builtin:pages`，Claude Code 裡的名稱是 `cm-pages`（工具 `mcp__cm-pages__publish_page`、`update_page`、`list_pages`、`set_page_enabled`、`delete_page`）。和 `cm-feedback` 一樣列在 `mcp.list`（`source: builtIn`）、**預設開啟**，開關存在 `mcp_disabled`；`mcp.add` 不接受 `cm-pages` 這個名稱。
- 它是目錄裡的一個條目（`mcp/builtin_pages.rs`），進入每個工作階段的 `--mcp-config`（`{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:pages"]}`）與 Linux 的持久設定；開著時 `--allowedTools` 加上 `mcp__cm-pages`，Claude Code 不另外詢問（使用者決定直接發布）。一般 shell 裡的 `claude` 會照 Claude Code 的規則詢問。
- hub 的 `open` 要求 `builtin:pages` 時的檢查與 `cm-feedback` 相同（呼叫者是 hub 所屬的帳號、cwd 是合格的 Linux 絕對路徑、帳號沒有關閉它，`McpHost::daemon_answered`）；通過後由 daemon 以換行分隔的 JSON-RPC 回答（`mcp/builtin_rpc.rs`，每列 1 MiB（512 KiB 的 inline HTML 加上 JSON 的跳脫）、同時 2 個呼叫）。每次工具呼叫再檢查一次開關與登入；發布與換內容另外輪流（每個帳號 1 個、全部 2 個，最多等 20 秒），拿到輪次後與送出前再檢查一次，而且必須仍是同一位使用者。
- 讀頁面的檔案用 `Launcher::spawn` 在帳號的 Linux 裡執行，和讀截圖相同的 exec 工作階段。

## 持久設定同步

Linux 就緒後，daemon 會透過獨立的 `cm-mcp-sync` 輔助程式，把主機 MCP 登記到 Linux 自己的 `.claude.json`；一般 shell 裡的 `claude mcp list` 也能列出。user／手動設定放在 `mcpServers`，local／project 設定依 Linux 的路徑放在 `projects.<路徑>.mcpServers`，不會寫入共用資料夾的 `.mcp.json`。

- 每個帳號各自同步，沿用它的開關與轉接 port；即使清單變成空的，也會移除先前管理的條目。
- 新增、移除與切換開關會喚醒同步；主機外部設定每 20 秒重新檢查。VM 或 hub 重新啟動後也會重做，同步本身不算帳號活動。
- 每一輪先問 Linux 登記用的檔案現在如何，再決定要不要寫：`cm-mcp-sync`、`cm-mcp-account` 的回覆與 `cm-mcp-files` 都給同一個 `files`，是 `.claude.json`（`cm-mcp-sync` 用它最後驗證過的那一份）、`registration.json`、`account.json` 與兩份 journal 的檔案身分（裝置、inode、大小、修改與變更時間、權限、擁有者、連結數）的 SHA-256；讀不到身分時不給。有人在讀 MCP 清單時由下方的 VM 原生掃描回報，沒人讀時只執行 `cm-mcp-files`：它不載入 site 與雜湊函式庫，只印出這五份檔案的身分（每份一行，沒有的是 `-`），daemon 檢查格式後自己算 SHA-256。這一輪的主機快照（SHA-256）和上次寫入的相同，而且 `files` 等於上次寫入後回報的，就不再寫（2026-11-19 量測：每 20 秒省下一次約 13～35 ms 的 Python）。hub 每次重新就緒、Claude 工作階段開始前，以及寫入失敗後，都照常寫入。
- hub 已經全部聽好的 forwarded 清單不再重送（`listen`）；hub 重新啟動、清單改變，或上次回覆少了某個伺服器時才送。
- Claude Manager 開工作階段前會先同步，並保留 `--mcp-config`，讓該 cwd 的精確範圍仍然適用。
- Linux 原有的其他欄位、自己加入的 MCP，以及自行修改過的條目都會保留；同名但非 Claude Manager 管理的條目不覆寫。
- 設定與管理紀錄只用一般檔案，0600、原子替換，提交前檢查讀取後有無其他程序修改；管理紀錄以 digest 判斷條目是否仍屬於 Claude Manager。這不是跨 Claude CLI 的原子比較並替換，最後檢查與 rename 之間仍有極短競態。
- `cm-mcp-sync` 與 VM 原生管理共用 `~/.cache/cm-mcp/registration.lock`；同步讀取 `account.json` 的停用名稱保留紀錄，不會趁 VM 原生條目停用時填入同名主機條目。主機管理且 digest 未變的條目不再當成 VM 新增的條目回送。

## VM 原生 MCP 同步與管理

`cm-mcp-account` 讀取來源帳號的 `.claude.json` user／local 設定，以及已知專案、共用資料夾與 VM 家目錄下找到的 `.mcp.json`。掃描有檔案大小、目錄數、深度與時間上限；不完整的掃描保留上限內的舊項目並標示上次資料，完整掃描才依缺席移除快取項目。

- 上次資料：這次沒掃到的舊項目在清單裡是 `isStale: true`，`problem` 是英文的「沒能更新、顯示上次的設定」。這只表示資料舊了，不是設定錯誤：介面不放進「有問題」的排序，列上是中性的「上次的結果」與「掃描逾時，稍後自動重試」，sheet 說明這是上次讀到的設定、之後會自動更新，不建議去改 Claude Code 設定。只有 daemon 會標上次資料；Linux 回報的項目若自稱是上次資料，改當成無法安全讀取的設定。

- 有人讀 MCP 清單（`mcp.list` 60 秒內被讀過：MCP 頁面可見時每 5 秒讀一次，帳號設定的 MCP 區塊打開時也會讀）時，VM 執行中約每 20 秒掃描一次；清單開始被讀時每個執行中的帳號立刻掃一次，所以頁面打開時先顯示上次的結果，下一次讀取（約 5 秒內）就是新的；`cm mcp list` 只讀一次，看到的也是上次掃描的結果。沒人讀時不掃描：掃描要經 virtio-fs 走遍共用資料夾，2026-11-19 實測共用約 2000 個子資料夾的專案時每次 1.2～3 秒，閒置帳號的 QEMU 多用一顆核心的 7%、helper 再 3.8%（`docs/instance.md`〈閒置時的 CPU〉）。開始 Claude 工作階段前、開關或移除 VM 條目時照常重新掃描。頁面背景時暫停輪詢。VM 關機後只顯示資料庫快取，不啟動 VM 或 hub，也不延長帳號的閒置時間。
- 每筆識別碼為 `vm:<來源帳號 UUID>:<scope、path、name 的 SHA-256>`，`source` 為 `{vm: {instance, scope, path}}`，`scope` 是 `user`、`local` 或 `project`，user 的 `path` 為 `null`。不同帳號或不同範圍的同名項目分開列出；只有來源帳號能使用與切換。
- 主機只收 metadata：名稱、範圍、VM 路徑、狀態、指令名稱、env／header 名稱、設定指紋；引數以 `<stored in VM>` 遮蔽，HTTP／SSE 網址只保留 origin，去掉帳密、path、query 與 fragment。完整設定與機密值不複製到主機或其他帳號，也不加入主機執行／轉接清單。
- user／local 停用時把原條目留在 VM 私有 `~/.cache/cm-mcp/account.json`（0600），再從原生設定撤下；啟用時以原值恢復。移除會刪除原生條目與管理程式留存的復原資料，不移除套件。
- project 的 `.mcp.json` 可能由多個帳號共用，因此開關只改來源帳號私有 `.claude.json` 的 `projects[path].disabledMcpServers`。移除只從該帳號的管理清單隱藏並停用，不寫入或刪改共用 `.mcp.json`，也不自動核准專案伺服器。
- 更新前比對條目的設定指紋，提交前再確認原檔身分與內容未變；Manager 流程共用 `registration.lock`，並以 `account-journal.json` 與原子替換恢復中斷提交。檢查發現衝突時拒絕覆寫，重新同步後才可重試；Claude CLI 沒有共用這把鎖，最後檢查與 rename 之間仍有極短窗口，不能保證偵測該窗口內的外部寫入。
- 同一範圍內 VM 原生名稱保留優先權；工作階段的 `--mcp-config` 不再注入適用範圍內的同名主機來源，停用時也不會悄悄改用主機的同名伺服器。

project 的私有停用方式依據 [Claude Code 官方文件](https://code.claude.com/docs/en/mcp#disable-a-server-without-removing-it)，`disabledMcpServers` 與 `.mcp.json` 的核准設定不同。隔離 Claude Code 2.1.303 與 Test1 VM 裡的 2.1.300 都已驗證原生語意：啟用時會啟動 project MCP 程序，加入私有停用名單後不啟動，共用設定檔保持不變（`target/vm-mcp-acceptance-20261020/native-project-override.json`，`passed: true`）。本輪 Mac 已安裝 App 的 VM 回同步、實體共享檔案隔離與最後清理皆已實測完成，證據見下方測試紀錄。

## 限制與尚未做的事

- 避免同時在 Claude Manager 與 Claude CLI／其他編輯器寫入 MCP 設定：提交前檢查和原子替換之間若剛好有外部寫入，仍可能覆蓋該變更而未回報衝突。`target/vm-mcp-acceptance-20261020/atomic-write-race.py` 與同名 JSON 保存此狹小窗口的暫存檔案復現；這是合成證據，不是 VM 實機驗收，也未修改真實設定。
- 只適用 legacy 寫入路徑的 `NativeLock` 修正已撤回。Test1 已確認 Claude Code 為 2.1.300（`native-lock-version.json`），已初始化的 CLI 寫入未被預先建立的 `<config>.lock` 擋住（`native-lock-guest-proof-warm.json`，`passed: false`），因此不能靠該鎖消除上述窗口。`native-lock-events.json` 保留 VM 端 inotify 事件，不據此推測未確認的儲存後端；這些證據均在同一驗收資料夾。
- VM 原生掃描不保證即時或完整列出任意位置的專案；未列入已知根目錄的專案，需要出現在 Claude Code 的專案紀錄或納入共用範圍；超過掃描上限的項目可能不會列出。
- 寫進設定的值若含 `${`，Linux 裡的 Claude Code 會再展開一次（Claude Code 沒有跳脫方法）。
- forwarded 的 https：TLS 是端對端的，憑證必須對 Linux 裡用的名稱（`localhost` 或 `127.0.0.1`）有效；區網名稱的 https 伺服器通常會因憑證不符而失敗。改用其他 port 時，檢查 `Host` 標頭的伺服器可能拒絕。
- 解析成私有位址、但名稱看起來是公開網域的伺服器（例如公司 VPN 內的 `mcp.example.com`）被當成 `direct`，Linux 經代理連不到。
- 主機的登入環境最多每 5 分鐘更新一次；剛安裝的工具可能要等一下才找得到。
- `.mcp.json` 若在共用資料夾改成全部唯讀之前就被 Linux 改過，之後仍會被當成可信（只看目前有沒有帳號可寫）。
- daemon 被強制結束（SIGKILL）時來不及停掉主機上的伺服器程式；下一個 daemon 啟動時會依 `run/pids/` 清掉。
- 這台電腦的負擔（2026-11-23 依程式碼估算，沒有實測）：每條連線在 daemon 佔 0～3 個檔案描述元（主機程式的 stdin／stdout／stderr 3 個，forwarded 的 TCP 1 個，daemon 自己回答的內建伺服器 0 個；`attach` 是帳號既有 SSH 連線上的 channel，不另佔），主機程式每條 1 個（`npx`、`uvx` 這類會再帶 1～2 個子程序）。整台電腦最多 256 個 MCP 程式，所以程式這部分最多約 770 個檔案描述元、256 個程式（各自帶的子程序另計）；forwarded 的 TCP 不受這個上限，7 個帳號都到 128 條時最多另有約 900 個。daemon 啟動時把開檔上限調到 10,240（`cm_platform::raise_open_file_limit`），和網路層、工作階段共用。App 的聊天分頁全機最多 32 個（`MAX_CHAT_HOSTS`），一般用量遠低於這些數字。
- Linux 這一側：sshd 的 `MaxSessions 256` 由 128 條 `attach` 與分頁自己的工作階段共用；hub 同時等待認領的連線最多 64 條（`MAX_PENDING`），一瞬間湧進更多時，多的由 hub 以 `too many connections are waiting` 拒絕，不經過 daemon 的上限。

## 測試

| 種類 | 位置 | 內容 |
|---|---|---|
| 單元測試 | `crates/cm-daemon/src/mcp/*` | 解析每種寫法與錯誤、`${…}` 展開、route 判斷、Windows 與 Unix 的指令搜尋、hub 訊息與行長上限、連線上限、每個工作階段的伺服器（優先順序、關閉後讓給下一個、和共用資料夾的關係）、產生的設定、手動加入的檢查、程式的環境與整個 group 的結束、連線兩個方向的搬運與逾時 |
| 整合（daemon 內） | `crates/cm-daemon/src/mcp/tests.rs`、`crates/cm-daemon/src/mcp/hub_limits_tests.rs` | 暫存家目錄＋記憶體資料庫＋假的 Linux：每種不合格的請求都被拒絕（id、帳號、cwd、route、關閉的）；hub 的 port、stdio（主機上的 `cat`）與 forwarded（主機上的 TCP echo）連線真的通；工作階段的設定內容；手動加入的值留在鑰匙圈；經 hub 連開連關超過 128 條，兩層的名額每次都歸還，對話與帳號到頂時給 Claude Code 的原因與 log 的 `limit` 分得出來；三個帳號共用整台電腦 256 個程式的名額，forwarded 與 daemon 自己回答的不算，程式在 Claude Code 關閉、斷線、Linux 停止與帳號被刪除時都歸還 |
| 內建回報（`cm-feedback`） | `crates/cm-daemon/src/mcp/feedback_tests.rs`、`crates/cm-daemon/src/feedback/claude/*`、`crates/cm-daemon/tests/feedback_claude.rs` | 預設開啟與逐帳號關閉、列在清單、名稱保留、工作階段設定與 `--allowedTools`；經 hub 的 `initialize`／`tools/list`／`tools/call`，截圖由真的讀檔程式讀取（連結、資料夾、管線、太大、不是圖片都被拒絕）、文字遮蔽、重複與次數、關閉後既有連線與新連線都被拒絕；對假伺服器的整個流程見 `docs/feedback.md` |
| 內建分享頁（`cm-pages`） | `crates/cm-daemon/src/mcp/pages_tests.rs`、`crates/cm-daemon/src/share_pages/*`、`crates/cm-daemon/tests/share_pages.rs` | 預設開啟與逐帳號關閉、列在清單、名稱保留、工作階段設定與 `--allowedTools`；經 hub 的 `initialize`／`tools/list`／`tools/call`，頁面由真的讀檔程式讀取（連結、不允許的類型、不存在都在上傳前被拒絕）、發布、更新、停用、列出、刪除，登出與關閉後既有連線與新連線都被拒絕；對假伺服器的整個流程見 `docs/share-pages.md` |
| 協作（`crew`、`task`） | `crates/cm-daemon/src/mcp/crew_tests.rs`、`crates/cm-daemon/src/crew/`、`crates/cm-daemon/tests/crew*.rs` | 每個 token 與帳號的檢查、結束後關閉、只有駕駛員與成員自己的工作階段拿到、名稱保留；其餘見 `docs/crew.md` |
| 整合（協定） | `crates/cm-daemon/tests/mcp.rs` | 模擬執行環境：`mcp.list`／`setEnabled`／`add`／`remove`、刪除帳號與 `system.reset` 的清除 |
| 腳本 | `crates/cm-guest/tests/mcp_bridge.rs` | 用這台電腦的 python3 跑 `cm-mcp`：stdio 雙向（含 300 KB）、拒絕與錯的 nonce、forwarded port 不會漏掉認領前送出的位元組、設定檔權限 |
| 持久登記 | `crates/cm-guest/tests/mcp_registration.rs` | 用真的 Python 子程序驗證更新與撤銷、保留 VM 設定、同名與手動修改、權限、拒絕特殊檔案、原子提交中斷恢復、並行修改與鎖定逾時；相同設定不重寫檔案 |
| VM 原生清單與管理 | `crates/cm-daemon/src/mcp/vm_tests.rs`、`crates/cm-store/src/vm_mcp_tests.rs`、`crates/cm-guest/tests/mcp_account.rs` | metadata 遮蔽、來源帳號隔離、離線拒絕、快取重建與完整／不完整掃描、設定指紋衝突、帳號刪除清理、Python 原生設定讀寫與復原；屬自動測試，不能取代已安裝 App 的實機驗證 |
| VM 原生 project 停用語意 | 2026-10-20，Test1，Claude Code 2.1.300；`target/vm-mcp-acceptance-20261020/native-project-override.json` | `passed: true`：私有 `disabledMcpServers` 阻止 project MCP 程序啟動，共用 `.mcp.json` 未改。這是原生設定語意驗證，與下方 App 回同步、共享檔案驗收分開記錄 |
| 實機 | 手動（2026-10-20，Test1） | 把腳本複製進 VM，以 Python 扮演 daemon：上面的情境全部通過，含 2 MiB、`::1`、hub 結束時清掉 socket；並確認 Linux 裡真正的 Claude Code 2.1.300 讀了 `--mcp-config=<檔案>`、以正確的 cwd 經 `connect` 連到 hub |
| 已安裝的 App | 2026-10-20，Test1，assets v5 | 冷啟動與普通 VM 家目錄的 `claude mcp list` 均列出並成功連線；Chrome DevTools 初始化與 `tools/list` 回傳 32 個工具，本機 HTTP 轉接通過。App 停用後撤銷持久條目且拒絕新連線、重新啟用恢復、移除手動伺服器後同步撤銷、hub 當機後重啟與 VM 重新開機皆通過；VM 原有 MCP 與其他欄位保留，測試條目已清除 |
| 已安裝的 App：VM 回同步功能 | 2026-10-20，Mac，assets v6；Test1 Claude Code 2.1.300、Test2 2.1.302；`target/vm-mcp-acceptance-20261020/installation.json`、`reverse-sync.json` | 安裝與簽章、兩個 Linux/aarch64 VM 的 assets／helper 雜湊吻合原始碼。兩帳號各自的 user／local／project／HTTP 來源均列為 `inVm`，同名分離、跨 owner 開關拒絕、機密／引數／私有網址遮蔽、終端修改與刪除同步、UI 開關及可見頁面自動更新均通過；離線保留清單且不能開關、不為此開 VM |
| 原生 stdio 連線 | 同上 `reverse-sync.json` 的 `nativeBefore`、`disabledNative`、`nativeRestored` | 真正的 VM `claude mcp list` 啟用時回報 Connected 並建立 VM 程序標記，停用後不連線且不啟動程序，重新啟用恢復 Connected；與僅讀取設定或 metadata 的檢查分開 |
| 同一實體共享專案檔 | 同上 `shared-project.json`，`passed: true`、`cleaned: true` | 兩 VM 讀到同一個主機專用共享檔與新 challenge；Test1 停用／啟用／移除只改自身私有 override，Test2 私有設定與主機 `.mcp.json` SHA 均不變，主機橋接拒絕此可寫專案。無須重新開機；專用 mapping 已撤回，原有 4 筆共用設定未改。此案例使用 `/bin/true`，未測 MCP 協定連線，stdio 連線另見上一列 |
| 本輪最後清理 | 同上 `cleanup.log`、`reverse-sync.json`，`cleaned: true`、`passed: true` | Test1／Test2 的本輪 fixture 檔案及其 user／HTTP／local 條目、project override、管理紀錄已清除，兩個測試 VM 皆停止、sessions 為 0；Test 全程保持停止且未操作。共享 fixture 與新 mapping 也已撤回，原有 4 筆共用設定保留 |
| Windows 已安裝的 App | 2026-10-20，`cm-windows-20261020-mcp-phone-v3`，assets v7；`target/windows-mcp-phone-acceptance-20261020/deployment-verified-v3.json`、`mcp-report.json`、`ui-*.json` | 兩個允許帳號的普通 `claude mcp list`（未加 `--mcp-config`）均 Connected；主機 Windows cmd／PowerShell 完成 initialize 與 `tools/list`。VM user／local／project／HTTP 回同步、來源帳號隔離、機密遮蔽、終端修改／刪除、UI 停用／恢復、離線快取與拒絕開機、重啟後原生連線均通過；project 私有 override 不改原檔。Windows 未重做 Mac 的同一實體共享檔案例 |
| Windows EOF 與清理 | 同上 `mcp-report.json` 的 `HostVerify`／`HostDiagnostic`／`Cleanup`、`host-marker-liveness-v3-after-client-close.json`、`host-marker-liveness-v3-after-cleanup.json` | 客戶端 stdin EOF 後自然以 0 結束，最後回應完整、不需強制終止；8 個主機 MCP 標記程序在 VM 停止前均已退出，最終 fixture 與持久條目已清除、主機程序檢查為 0。v1／v2 失敗證據保留，不以 v3 結果覆寫 |
| Windows 安裝核對與本輪狀態 | 同上 `verification-retest-v3.json`、`final-admin-v3-after-retest-cleanup.json`、`fresh-retest-*.json` | 本輪 MCP 同步的檢查通過，最終報告 `allPassed: true`、`executionCompleted: true`（當時的 38 項檢查也含 Android 手機的啟動邏輯；該功能後來已移除）。1480 個安裝檔案大小／SHA／穩定性吻合、安裝控制通過、VM 程序為 0；暫存帳號無殘留，既有兩帳號設定與代理保留且停止，開機基準及 BFE／runtime service 狀態未變。最初磁碟不足失敗與 `verification-partial-v3.json` 原樣保留；未測 Windows 主機重新開機或最終安裝程式 |
