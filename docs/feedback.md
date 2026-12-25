# 回饋問題或建議

設定 › 關於與診斷 › 診斷 的「回饋問題或建議」：一份表單，兩種類型（Bug 回饋、功能建議），送到 Claude Manager 伺服器，給團隊（和 Claude）查看與修正。伺服器端的介面與管理後台見後台 repo 的 `docs/api.md` §1.7、§4.11 與 `docs/design.md` §12；這份文件說明 App 與 daemon（`crates/cm-daemon/src/feedback/`）。

## 流程

1. 表單打開時，App 呼叫 `feedback.prepare`：daemon 收集下表的檔案、清理（見「遮蔽」）、複製到草稿資料夾 `<快取>/feedback/<draft>/files/`，回傳清單（每個檔案的報告路徑、大小、日期、遮蔽了幾處、是否只留了一部分）。這時什麼都還沒離開這台電腦；「在 Finder 中顯示」打開的就是會送出的副本。
2. 使用者填摘要（1–120 字）、說明（最多 20000 字）、相關帳號（選用）、截圖（選擇、拖進視窗或貼上，最多 6 張），勾選要附上的檔案。預設：Bug 回饋附上全部（選了帳號時只附那個帳號的帳號記錄），功能建議什麼都不附；原始當機傾印要另外勾選「也附上原始當機傾印」才會出現、才會送出（daemon 也檢查 `includeCrashDumps`）。
3. `feedback.submit`：daemon 只把勾選的副本與截圖打包成 zip（加上 `manifest.json`：每個檔案的類型、大小、日期、遮蔽次數），以登入的帳號經帳號伺服器 client 上傳（和其他伺服器請求一樣：只連這個伺服器、內建根憑證、不走代理、不跟隨轉址），途中送 `feedback.progress`。成功回傳回報編號（8 碼，例如 `K7M2Q9XD`），草稿刪除。
4. 失敗時草稿與伺服器已收到的部分都保留；同一份草稿再送一次，從中斷的地方接著傳（內容改了就重新打包，舊的未完成回報通知伺服器取消）。關閉表單、捨棄，或 daemon 重新啟動時刪除草稿。

## 收集的檔案

| 報告路徑 | 來源 | 保留 |
|---|---|---|
| `diagnostics.txt` | App 的「診斷資訊」（版本與狀態，不含系統檢查） | 全部 |
| `system.json` | 版本、系統、執行環境、登入狀態（不含 email）、每個帳號的狀態（Claude 與 Codex 登入的帳號都只記有沒有；正在進行的 Codex 登入整段不收，Codex 服務的錯誤不帶它的原話），以及它的 Linux 磁碟（`disk`：`place` 是 `dataFolder` 或 `elsewhere`，`missing` 是現在讀不到，`external`、`fileSystem` 是那個磁碟的種類；不含路徑）；Windows 另有 `windowsSetup`：安裝程式最後一次更新的 `update-status.txt`（結果、停下的階段、是否已換檔案，路徑只留檔名） | 全部 |
| `system-files.json` | macOS：整台 Mac 開啟的檔案（`docs/delegation.md`〈這台 Mac 開啟的檔案〉）：門檻（70／85／80 %）、現在是否暫停 agent、收集當下的讀數與前 5 名、daemon 啟動以來最滿的一次（到 70 % 才記前 5 名）、最近 3 小時每分鐘的讀數（時間、已開、上限）。程式只有名稱、pid 與數量，沒有路徑；Windows 沒有這個檔案 | 全部 |
| `doctor.json` | 系統檢查 `system.doctor` 的結果 | 全部 |
| `logs/daemon/daemon.<日期>.log` | 背景服務記錄，最近 3 天 | 每個最後 8 MB |
| `logs/app/gui*.log` | App 記錄（目前的與最近一份輪替的） | 每個最後 4 MB |
| `accounts/claudeN/linux/console(.1).log`（只有 Codex 的帳號是 `accounts/codexN/`，下同） | macOS：Linux 主控台（開機與核心訊息），從帳號磁碟真正的位置讀；位置不在時沒有 | 每個最後 2 MB |
| `accounts/claudeN/linux/helper(.1).log` | macOS：VM helper 記錄，來源同上 | 每個最後 2 MB |
| `crash/reports/*` | 系統寫的、本 App 程式的當機報告：macOS `~/Library/Logs/DiagnosticReports`（含 `Retired`）的 `.ips`／`.crash`；Windows `%LOCALAPPDATA%\Microsoft\Windows\WER\ReportArchive`、`ReportQueue` 的 `Report.wer`（UTF-16）。檔名要是本 App 的程式，內容要提到本 App 的安裝或資料位置，避免撿到別的 App（例如使用者自己的 Chromium） | 最多 10 份，每份前 2 MB |
| `crash/dumps/*` | 原始傾印：Windows 開了本機傾印時 `%LOCALAPPDATA%\CrashDumps` 裡本 App 程式的 `.dmp` | 最多 3 份，每份 ≤ 16 MB（太大就不收，截斷的傾印讀不了） |
| `images/NN.png` | 使用者的截圖：只收 PNG／JPEG（WebView 讀得懂的其他格式由 App 先轉成 PNG），在限制內解碼、套用方向、長邊超過 3840 縮小，重新編碼成不含任何中繼資料（位置、相機、編輯紀錄）的 PNG | 每張原檔 ≤ 12 MB |

- 只收 7 天內有更動的檔案；不跟隨符號連結（macOS 以 `O_NOFOLLOW` 開檔），不是一般檔案就略過。
- 從不收：Claude 執行過的指令紀錄（`calls.log`）、對話、共用資料夾、設定資料庫、鑰匙圈、任何其他檔案。
- Windows 的 Linux 主控台只在 runtime service 的記憶體裡（ringbuf），沒有檔案；開機錯誤會出現在背景服務記錄。

## 遮蔽

所有文字（記錄、報告、JSON、摘要）逐行經過 `cm_model::redact`；App 啟動失敗畫面的「複製診斷資訊」用同一套規則。

| 遮蔽 | 換成 |
|---|---|
| 隱藏（公司管理）的代理伺服器：位址、帳號、密碼、節點設定裡有辨識度的字串（UUID、金鑰、SNI 等），不分大小寫 | `<hidden-proxy>` |
| 代理分享連結（`vless://`、`vmess://`、`trojan://`、`ss://`、`hysteria2://`、`socks5://`…） | `<proxy-link>` |
| 網址：帳密、查詢字串、片段；路徑裡像金鑰的長字串（分享連結的 token；UUID 與雜湊保留） | `<redacted>` |
| `Bearer`／`Basic` 後的值；`sk-ant-`、GitHub、Slack、AWS、Google 金鑰；JWT | `<token>` |
| `password`、`secret`、`token`、`api_key`、`cookie`、`private_key`、`card_key` 等欄位的值（`code=` 保留，那是錯誤碼） | `<redacted>` |
| 私鑰區塊 | `<private-key>` |
| email（登入的人自己的 email 保留，方便回覆） | `<email>` |
| 網際網路上的 IP 位址（區網、loopback、VM 內部、文件用範圍保留） | `<ip>` |
| 禮品卡序號 | `<card-key>` |
| 家目錄：不分大小寫，`/`、`\` 和 JSON 裡成雙的 `\\` 都算，Windows 的家目錄在 Linux 裡的寫法（`/mnt/cm-host/c/Users/…`）也算 | `~`；其他使用者的家目錄名稱換成 `<user>` |
| 放帳號磁碟的其他位置：使用者選的那個資料夾，以及 macOS 上磁碟的名稱（`/Volumes/<名稱>`）；已刪除的帳號還留著東西的位置也算。專用資料夾本身的名稱與單獨的磁碟機代號保留 | `~` |

- 單行超過 2000 字（當機報告 64 KB）只留開頭：長的一行通常是內容不是事件。
- 每個檔案記下遮蔽次數，清單與 `manifest.json` 都看得到。
- 原始傾印是二進位，無法遮蔽，所以預設不附、要另外同意。

## 限制

| 項目 | 上限 |
|---|---|
| 整份 zip | 25 MB（超過時回 `feedback_too_large`，請使用者少附一些） |
| 上傳分段 | 每段 1 MB（伺服器允許 4 MB），連不上時每段重試 3 次（1、2、4 秒） |
| 草稿 | 同時 3 份，24 小時後丟棄 |
| 伺服器 | 每人每 24 小時 10 份（`rate_limited`，`retryAfter` 秒，App 顯示可以再送的時間） |

## Claude 自己送出的回報

帳號 Linux 裡的 Claude Code 與 Codex 都可以用內建的 MCP 伺服器 `cm-feedback`（`builtin:feedback`，工具 `mcp__cm-feedback__submit_feedback`）直接送出回報，不經使用者確認；伺服器端與上面的流程相同。daemon 的程式在 `crates/cm-daemon/src/feedback/claude/`，MCP 的部分見 [mcp.md](mcp.md)〈內建的 `cm-feedback`〉，安全取捨見 [security.md](security.md)〈2026-11-17 Claude 自己送出回報〉。

### 工具

`submit_feedback {kind: "bug"|"suggestion", summary, details, steps?, expected?, screenshots?, include_logs?}`

| 欄位 | 規則 |
|---|---|
| `summary` | 1–120 字、一行 |
| `details` | 必填，最多 8000 字（可換行、tab） |
| `steps`、`expected` | 選用，最多 4000、2000 字 |
| `screenshots` | 最多 6 個 Linux 路徑（絕對，或相對於工作階段的資料夾；不展開 `~`）；副檔名 `.png`、`.jpg`、`.jpeg`、`.webp`、`.gif` |
| `include_logs` | 預設 Bug 為 `true`、建議為 `false` |

工具說明要 Claude 只用在 Claude Manager 本身（App、帳號的 Linux、內建工具、代理、登入、更新）的問題或建議，不用在使用者專案的 Bug；使用者要求回報、或遇到明確的 Claude Manager 故障時使用；用使用者的語言寫，附上具體的重現步驟、錯誤文字、版本與試過的方法；送出後告訴使用者。回應是 `{sent, reference, attached: {files, screenshots}, left: {thisAccount, allAccounts}, message}`，`left` 各有 `reports`（現在還能送幾份，取每小時與每天較少的一個）與 `oneMoreAfter`（何時多一份，`null` 表示沒有用掉任何一份），`message` 也寫出來；拒絕時 `isError`，`error` 說明原因與何時可以再送。

### 送出的內容

1. 檢查欄位 → 帳號沒有關閉這個工具、有人登入 Claude Manager → 次數與重複（見下）。
2. 讀截圖：在帳號的 Linux 裡以 `/usr/bin/python3 -I -c` 執行一小段程式（daemon 自己的 exec 工作階段，不算活動），`O_NOFOLLOW|O_NONBLOCK` 開檔、只收一般檔案、≤ 12 MB、30 秒上限；連結、資料夾、管線、不存在、太大各有明確的拒絕訊息。之後和表單一樣解碼、重新編碼成不含中繼資料的 PNG（WebP、GIF 取第一格）。截圖錯誤不算一次嘗試。
3. 標題與說明：Claude 寫的文字逐行經 `cm_model::redact`（和記錄相同的規則，含隱藏代理），說明後面依 App 的語言加上「重現步驟／預期結果」標題，最後一行註明是哪個帳號的程式助手透過 cm-feedback 送出（不分是哪一家）。
4. `include_logs` 時收集方式與表單相同（`diagnostics.txt` 改由 daemon 寫：送出的帳號、版本），附上表單對「這個帳號的 Bug」的預設勾選：全部，但不含原始當機傾印與其他帳號的檔案。`manifest.json` 多一個 `sentBy: {tool: "cm-feedback", account}`。相關帳號一律是呼叫的帳號。
5. 每次在快取的 `feedback/claude-<uuid>/` 收集與打包，送完就刪除；不碰表單的草稿，也不算在草稿的上限裡。上傳失敗時取消伺服器上沒完成的回報，不續傳。
6. 開始送出後，即使 Claude 取消這次呼叫也會送完、記錄並通知。

### 次數

| 範圍 | 上限 |
|---|---|
| 每個帳號 | 每小時 3 份（送失敗也算）、每 24 小時 6 份 |
| 所有帳號合計 | 每小時 6 份、每 24 小時 8 份（伺服器每人每天 10 份，留給使用者自己） |
| 同樣的摘要 | 24 小時內一次（忽略大小寫與空白，跨帳號；只存它的 SHA-256） |

被上限或重複擋下的嘗試不算次數（不論送幾次），訊息也這樣說；只有開始送出後失敗的（包括伺服器拒絕）算進那個帳號的每小時次數，避免一直重試。工具說明寫出每個帳號與所有帳號合計的上限。已送出的次數取自下面的紀錄，所以重新啟動後照樣有效。伺服器的 `rate_limited` 也轉成「何時可以再送」的訊息。

### 通知與紀錄

- 送出後 daemon 發 `feedback.claudeSent`；App 顯示「已自動送出一份回報」（帳號與摘要），按「查看內容」開啟唯讀的檢視：類型、帳號、回報編號、摘要、說明全文、截圖（預覽與「在 Finder 中顯示」送出的 PNG）、附上的檔案清單（大小、遮蔽次數）。
- 設定 › 關於與診斷 列出「自動送出的回報」（時間、帳號、摘要），有紀錄時才出現。
- 紀錄存在資料夾 `<資料>/feedback/claude/<id>/`（`report.json`、`NN.png` 送出的截圖、`NN.jpg` 預覽），最多 50 份、90 天；`system.reset` 一併刪除。Linux 看不到這個資料夾。
- 可以在 MCP 伺服器頁面逐帳號關閉（預設開啟），之後的連線與呼叫都會被拒絕。

## 測試

| 指令 | 內容 |
|---|---|
| `cargo test -p cm-model --lib redact` | 每一種遮蔽、保留的東西（錯誤碼、UUID、區網位址、自己的 email）、換行與長行 |
| `cargo test -p cm-daemon --features fake --lib feedback` | 收集（只收已知記錄、不跟隨連結、7 天）、當機報告的辨識、傾印大小、截取與解碼（UTF-16）、截圖重新編碼、打包 |
| `cargo test -p cm-daemon --lib open_files` | `system-files.json` 的內容：保留 3 小時、最滿的一次與前 5 名、沒有路徑 |
| `cargo test -p cm-daemon --features fake --test open_files` | 讀數升到 90 % 後的草稿有 `system-files.json`，內容是高峰、前 5 名與暫停狀態 |
| `cargo test -p cm-daemon --features fake --test feedback` | 對假伺服器的整個流程（帳號經郵箱監控的席位成為公司管理，公司再設定它的 SOCKS5 代理）：在記錄、App 記錄、Linux 主控台與當機報告裡埋入公司代理的位址與帳密、權杖、分享連結、別人的 email、公開 IP、卡號，伺服器收到的 zip 解開後一個都不能出現；傾印要同意；第二段失敗後再送從中斷處接著傳；功能建議可以不附任何檔案；未登入不能送；捨棄刪除草稿 |
| `vitest run src/features/feedback`（apps/desktop） | 分組與預設勾選、送出的參數、傾印要同意、失敗後重試、捨棄前詢問、貼上截圖 |
| `cargo test -p cm-daemon --features fake --lib feedback` | Claude 的回報：欄位檢查、組成的標題與說明（遮蔽、各語言標題）、次數與重複、紀錄的保存與連結、截圖讀取（真的讀檔程式在這台電腦上跑：連結、資料夾、管線、不存在、太大、不是圖片）、經 hub 的 `initialize`／`tools/list`／`tools/call`、關閉後拒絕、工作階段設定與 `--allowedTools` |
| `cargo test -p cm-daemon --features fake --test feedback_claude` | 對假伺服器的整個流程（公司管理的帳號，經 `cm_daemon::testing` 呼叫工具）：隱藏代理在文字與記錄裡都被遮蔽、附的檔案和表單相同、不含別的帳號與傾印、截圖進 zip、`feedback.claudeSent` 與 `feedback.claudeList`／`claudeGet`、建議不附檔案、重複與每小時上限、表單的草稿不受影響、`system.reset` 清除、未登入拒絕 |
| `vitest run src/features/feedback/ClaudeReports.test.tsx` | 通知與「查看內容」、唯讀檢視、診斷頁的清單與新回報、找不到副本 |
