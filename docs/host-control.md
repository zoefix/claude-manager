# 這台電腦的控制（`cm-hostctl`）

狀態：實作完成，待端對端驗證（2026-10-30）。共用核心、daemon 整合、CLI、App、打包與兩個平台都已完成；Mac 與 Windows 的畫面操作已用測試 App 在實機驗證（Mac：截圖約 220 ms、點擊約 38 ms、`ui_tree` 約 23 ms）。尚未驗證：從 VM 經橋接呼叫（需安裝新版 App）、Claude Code 的 `--allowedTools` 寫法、已登入帳號的端對端流程。

讓帳號 Linux 裡的 Claude Code 像在本機一樣操作這台電腦（Mac 或 Windows）：執行指令、截圖、讀介面結構、點擊與輸入。用途是開發 Mac／Windows 軟體時，由 Claude 自己建置、啟動並實際操作受測的 App。

## 使用者決定的範圍（2026-10-30）

| 項目 | 決定 |
|---|---|
| 做法 | 做進 Claude Manager，不用第三方工具 |
| 能力 | 指令執行（Mac 的 shell、Windows 的 PowerShell）、截圖、介面結構、點擊與輸入，全部要有，體驗要接近本機 |
| 範圍 | 不設限制：任何 App、任何視窗、任何指令 |
| 平台 | Mac 與 Windows 同時做 |
| 工具確認 | 自動允許，Claude 操作前不再逐次詢問 |
| 緊急停止 | 要有全域快速鍵，加上 App 裡的「全部停止」 |
| 背景工作 | `job_start` 預設跟著工作階段結束；`app_launch` 或 `detached: true` 才留下 |
| 開放對象（2026-11-19 改） | 每個帳號都有，包括之後新增的；不再逐帳號選擇，也沒有總開關。原本的「每個帳號預設關閉、由使用者挑選」取消 |

這等於讓每個帳號的 Linux 都取得這台電腦使用者的全部權限，見〈安全〉。

## 架構

```
Linux：Claude Code ─ cm-mcp connect builtin:hostctl ─ hub ─┐
                                                          SSH exec channel（cm-mcp attach）
主機：cm-daemon ─ 啟動 cm-hostctl（stdio MCP 伺服器，每條連線一個）─ 系統 API
```

- 新的執行檔 `cm-hostctl`（新 crate `crates/cm-hostctl`），跟著 App 安裝：Mac 在 `Claude Manager.app/Contents/MacOS/`，Windows 在安裝資料夾。
- 沿用既有的主機 MCP 橋接（`docs/mcp.md`），以新的內建來源 `builtin:hostctl` 提供；Claude Code 裡的伺服器名稱是 `host`，工具名稱是 `mcp__host__<工具>`。
- 每條連線（通常是一個 Claude Code 工作階段）一個 `cm-hostctl` 程序，保存那條連線的狀態：截圖座標、介面元素編號、背景工作。
- MCP 協定自己實作（JSON-RPC over stdio：`initialize`、`tools/list`、`tools/call`、`ping`、`notifications/cancelled`），不加 SDK 相依。

## 工具

所有工具兩個平台相同；平台差異只在實作與錯誤訊息。

### 指令

| 工具 | 作用 |
|---|---|
| `run` | 執行一段指令並等它結束。Mac 用使用者的登入 shell（`-l -c`），Windows 用 `pwsh`（沒有時用 `powershell.exe -NoProfile`）。參數：`command`、`cwd`、`timeout_ms`（預設 2 分鐘、最多 10 分鐘，不含等建置名額的時間）、`env`、`stdin`。回傳 stdout、stderr（各最多 30,000 字元，超過保留頭尾並註明）、結束碼、耗時。 |
| `job_start` | 在背景執行（開發伺服器、受測 App、長時間測試），立即回傳工作編號。參數同 `run`，另有 `detached`（見〈程序的生命週期〉）。 |
| `job_read` | 讀背景工作的輸出（從上次讀到的位置，或指定位置），附狀態與結束碼；可等待新輸出最多 `wait_ms`。每個工作保留最後 8 MiB。 |
| `job_write` | 寫入背景工作的 stdin，可選擇關閉 stdin。 |
| `job_signal` | 中斷或結束背景工作（Mac：INT／TERM／KILL 給整個程序群組；Windows：Ctrl+C／結束整個程序樹）。 |
| `job_list` | 列出這條連線的背景工作。 |
| `build_queue` | 唯讀（2026-12-05）：列出這台電腦上正在建置與排隊中的指令，排隊的照順序。自己帳號的顯示是誰、工作資料夾、指令開頭與多久；別的帳號只顯示是別的帳號、排在第幾與多久。本機 agent 或使用者自己在終端機跑的指令不排隊，也不會列出。 |

### 畫面

| 工具 | 作用 |
|---|---|
| `screenshot` | 截整個螢幕、某個視窗、某個 App 的前景視窗，或指定範圍。參數：`target`、`max_size`（長邊，預設 1568 px）、`format`（預設 JPEG，畫質 80；可選 PNG）、`cursor`。回傳圖片與 `shot`（截圖編號、像素到螢幕座標的比例與原點）。 |
| `displays` | 列出螢幕：編號、範圍、縮放比例、是否為主螢幕。 |
| `windows` | 列出視窗：編號、App、標題、範圍、所在螢幕、是否在前景、是否最小化。 |

### 介面結構

| 工具 | 作用 |
|---|---|
| `ui_tree` | 讀某個 App 或視窗的介面元素樹（Mac：Accessibility；Windows：UI Automation）。每個元素有編號（如 `e42`）、角色、名稱、值、範圍、是否可用、可做的動作。參數：`target`、`depth`、`max_nodes`（預設 400）。 |
| `ui_find` | 依文字、角色、名稱找元素，回傳同樣格式。 |
| `ui_act` | 對元素做動作：按下、設值、聚焦、選取、展開、收合、捲動到可見。優先用系統的無障礙動作（Mac 的 `AXPress`、Windows 的 Invoke／Value pattern），不移動滑鼠、不搶前景。 |
| `wait_for` | 等到某個元素、文字或視窗出現或消失（最多 `timeout_ms`），省去反覆截圖。 |

元素編號在下一次 `ui_tree`／`ui_find` 之前有效；元素已消失時回清楚的錯誤，請 Claude 重新讀取。

### 輸入

| 工具 | 作用 |
|---|---|
| `click` | 左、右、中鍵，單擊或雙擊，可加修飾鍵。位置用截圖座標（加上 `shot`）、螢幕座標或元素編號。對準某個 App 的元素或視窗截圖時，先確認那一點最上層是同一個 App；被別的視窗蓋住就拒絕（螢幕座標不檢查）。`drag`、`scroll` 同樣檢查。 |
| `drag` | 從一點拖到另一點，可給中間路徑與速度。 |
| `scroll` | 在某點捲動水平／垂直距離。 |
| `type` | 輸入一段文字（Unicode，含中文；不經輸入法）。回傳收到輸入的 App。 |
| `key` | 按鍵或組合鍵（`cmd+s`、`ctrl+shift+t`、`enter`），可重複。回傳收到按鍵的 App。 |
| `clipboard` | 讀或寫剪貼簿文字。 |

截圖座標由 `cm-hostctl` 換算成螢幕座標，Claude 直接用看到的像素位置即可，不必處理 Retina／DPI 縮放與多螢幕原點。

**一次一條連線（2026-11-13）**
- `click`、`hover`、`drag`、`scroll`、`type`、`key`、`clipboard`、`app_launch`、`app_activate` 先取得所有帳號共用的輸入租約：daemon 以 `--input-lease <資料夾>/run/host-input.lease` 交給每條連線。
- 租約屬於一條連線（帳號名稱加程序編號）：同一帳號的兩個工作階段也輪流使用。
- 動作進行中每 5 秒續期，結束時再續一次，之後保留 20 秒。期間其他連線的動作最多等 30 秒，逾時收到「帳號 X 正在使用滑鼠鍵盤」的錯誤。
- 截圖、介面結構、`ui_act`、`app_quit` 與指令不受影響。
- 檔案損毀或讀不到內容時視為沒有租約；daemon 每次啟動清空 `run/`（只留建置名額的資料夾，見下）。
- 目的：協作（`docs/crew.md`）時，多個帳號同時測試也不會點進彼此的操作中途。

**建置排隊與較低優先順序（2026-11-19）**
- 編譯、測試、安裝套件預設在這台電腦上跑（`docs/host-builds.md`）。哪些指令算「重」由 `cm_model::heavy_command::is_heavy` 判斷（Mac 用 POSIX 語法、Windows 用 PowerShell 語法），規則與 Linux 裡的建置攔截共用 `table.json`。
- 重的指令以較低優先順序執行（`run` 與 `job_start`，含 `detached`）：Mac 以 `/usr/bin/nice -n 10` 啟動 shell（`nice` 直接 exec，程序編號、程序群組與結束方式不變）；Windows 一般指令啟動後立即設成 `BELOW_NORMAL_PRIORITY_CLASS`（`cm_platform::spawn_child` 會覆蓋建立旗標），脫離的指令直接放在建立旗標。之後啟動的子程序都繼承。輕的指令維持一般優先順序。
- 所有帳號共用 2 個建置名額：daemon 以 `--build-slots <資料夾>/run/host-builds` 交給每條連線。名額是 `slot-1.lock`、`slot-2.lock` 的獨佔檔案鎖（`try_lock`），持有的程式結束或當掉時由作業系統釋放；持有者記在 `slot-N.json`（Windows 的鎖會擋住讀取，所以不放在鎖檔裡），讀不到時當成「不明的帳號」。資料夾無法使用時，重的指令回錯誤，不會不排隊就執行。daemon 重新啟動時留下這個資料夾，因為脫離的建置可能還拿著名額；裡面只留上述的檔名，別的東西與連結照舊清掉。
- **先到先得（2026-12-05）**：拿不到名額就在同一個資料夾取號（`ticket-N.lock`＋`ticket-N.json`，`next-ticket` 發號；看或改隊伍時短暫持有 `queue.lock`），只有排在最前面的能拿空出來的名額，新來的不能插隊。排隊中的每 500 ms 回來看一次，超過 15 秒沒回來的（程式卡住）不再擋住後面；取消呼叫或程式結束時離開隊伍。紀錄有帳號、持有者、連線編號、工作資料夾、指令開頭（第一個重的步驟，最多 80 字，像密碼的參數與網址帳密遮掉）與開始時間。daemon 讀同一組檔案（`mcp/host_jobs/queue.rs`）給協作的「機器與作業」。
- 等名額另有上限，`run` 與 `job_start` 都最多 10 分鐘（`build_slots::WAIT`），Claude 取消呼叫時停止等待；還是沒有名額就回錯誤，列出正在建置的帳號（前面還有人排隊時另說明依先後順序、仍排在幾個建置後面），說明指令沒有開始。
- `run`：`timeout_ms` 從拿到名額、開始執行時才算（2026-12-02 起；之前等名額的時間也算在裡面，排很久的建置還沒開始就逾時）；等過時結果第一行註明等了多久、不算在時限裡。名額保留到指令結束（逾時則等整個程序群組結束）。
- `job_start`：重的工作的名額保留到工作結束、被 `job_signal` 結束或連線結束；`detached: true` 的同樣先排隊、同樣占名額，只是不隨連線結束（見下一點）。`app_launch`，以及會一直跑的開發伺服器與監看程式（`heavy_command::keeps_running`：`npm run dev`、`cargo watch`、沒有 `build` 的 `vite` 等）不占名額，仍以較低優先順序執行。
- **脫離的建置自己拿著名額（2026-12-24）**：排隊的是這條連線，所以連線在排到之前結束，就離開隊伍、指令不會開始。排到之後，名額交給執行指令的那層外殼（〈程序的生命週期〉），連線結束、daemon 重新啟動都不影響；外殼一結束（正常、失敗、被結束）作業系統就放掉名額。它不會自己逾時，卡住時以 `job_signal` 結束。
  - Mac：`flock` 屬於開啟的檔案，鎖住的檔案直接當成外殼的標準輸入交過去，中間沒有空檔。外殼不把它傳給指令，所以指令留下的背景程序不占名額。
  - Windows：`LockFileEx` 屬於上鎖的程序，交不過去，由外殼自己鎖。它準備好時在 log 旁放一個 `.slot` 檔並反覆嘗試上鎖；`cm-hostctl` 拿著 `queue.lock`（這時別人排不進來），在那個檔寫下名額給它、放開名額，看到那個檔不在了才放開隊伍。外殼鎖到以後先把那個檔改名，改成了才執行指令。外殼 60 秒內沒有準備好，或 5 秒內沒有接到，`cm-hostctl` 就刪掉那個檔、結束外殼，並回報指令沒有開始，附上 log 的結尾（log 隨後刪掉）。改名與刪除只有一邊會成功；只有那個檔被別的程式（例如防毒軟體）占著、5 秒內刪不掉時，外殼還可能在被結束之前接到名額，指令會跑一下就被結束。`cm-hostctl` 在交出去以前消失時，外殼鎖得到也讀不到那句話，就不執行指令。
- 工作的外殼結束就算建置結束：留下的背景程序（例如 Gradle daemon）不占名額；一般工作的照舊跟著連線結束，脫離的照舊留著。
- 工具說明與 MCP `instructions` 告訴 Claude：建置在這台電腦以較低優先順序執行、所有帳號同時最多兩個、可能要等；長的建置用 `job_start` 加 `job_read`，工作階段結束後還要繼續的加 `detached: true`；`cwd` 可以用共用資料夾的 Linux 路徑。
- 尚未在 Windows 實機執行，只有編譯與 clippy。

### App

| 工具 | 作用 |
|---|---|
| `app_launch` | 以路徑、bundle id（Mac）或執行檔／AUMID（Windows）啟動，可帶參數，等到第一個視窗出現。啟動的 App 一律脫離這條連線（見下節）。 |
| `app_activate` | 把 App 或視窗帶到前景，並確認它真的在前景（最多等 1.5 秒），否則回報錯誤和目前在前景的 App。 |
| `app_quit` | 正常結束，逾時後可強制結束。 |
| `status` | 作業系統、螢幕、權限狀態（Mac 的「螢幕錄製」「輔助使用」）、這條連線的背景工作數。 |

## 路徑與工作資料夾

- 連線時 `cm-mcp connect` 會送出 Claude Code 的工作資料夾；daemon 以 `cm_instance::host_path` 換成主機路徑（Windows：`/mnt/cm-host/<磁碟>/…` → `D:\…`），交給 `cm-hostctl` 作為預設的 `cwd`。不在共用資料夾裡（例如 VM 的家目錄）時，預設是主機的家目錄。
- `run` 等工具的 `cwd` 與指令裡的路徑：接受主機路徑；也接受共用資料夾的 Linux 路徑並自動換算（只換算 `cwd` 參數，不改寫指令文字）。
- 工具說明裡寫明主機的作業系統、預設 shell 與路徑規則，讓 Claude 不必猜。

## 程序的生命週期

既有橋接在連線結束後約 5 秒結束整個程序群組（Mac）或整個 Job（Windows）。內建伺服器改成：

- `run` 與一般的 `job_start`：跟著連線結束（工作階段結束、「全部停止」、停止帳號、daemon 結束）。
- `app_launch` 與 `job_start` 加 `detached: true`：脫離連線，Claude 工作階段結束後仍在執行（就像使用者自己開的 App）。脫離的建置要先排到名額才開始，排隊時還屬於這條連線（〈建置排隊與較低優先順序〉）。
  - Mac：以新的 session 啟動（`setsid`），不在 `cm-hostctl` 的程序群組裡；`.app` 經 LaunchServices 開啟。
  - Windows：daemon 以 `cm_platform::spawn_child_allowing_breakaway` 啟動 `cm-hostctl`，它的 Job 帶 `JOB_OBJECT_LIMIT_BREAKAWAY_OK`；脫離的程序以 `CREATE_BREAKAWAY_FROM_JOB` 啟動。一般指令不另建 Job（否則 PowerShell 一結束，它用 `Start-Process` 開的 App 就跟著被關），所以都留在 `cm-hostctl` 的 Job 裡，連線結束時一起結束。
- 脫離的程序由 `cm-hostctl` 記在帳號的狀態資料夾，之後的連線也能用 `job_list` 列出、`job_signal` 結束。脫離的指令由一層外殼啟動，指令結束時把結束碼寫到 log 旁的 `.exit` 檔，連線結束後也寫得到。
- 脫離的指令記下來以後才放手（建置在 Windows 上也是這時才拿到名額）：清單寫不進去就結束剛啟動的指令並回報，不會留下沒有人找得到的。清單由同一帳號的工作階段輪流改（`detached.lock`），最多 50 筆，滿了只刪已經結束的。
- `job_signal` 要求停下的工作記著「是要求停的」（脫離的另在 log 旁留一個 `.stop` 檔，之後的連線也知道）：它在 30 秒內以 0 以外的結束碼結束時說 `stopped (exit code N)`，不當成失敗；沒有理會、過了更久才自己失敗的是 `exited with code N`，自己以 0 結束的照舊是 `exited with code 0`，被訊號結束的是 `killed by signal N`，脫離的被強制結束、來不及寫下結束碼的是 `ended`。Windows 沒有訊號，被停掉的只剩結束碼，靠這個記號才分得出來。

怎麼停（2026-12-05）：

- 連線結束時，`cm-hostctl` 先對自己啟動的每個程序群組與看到的子孫送 SIGTERM，2 秒後仍在的 SIGKILL，並記下每個工作怎麼結束。Mac 上 daemon 對 `host` 先送 SIGTERM、最多等 8 秒才強制；daemon 結束時只送 SIGTERM，由 `cm-hostctl` 自己收尾。Windows 沒有溫和的停止方式，照舊靠 Job 物件結束整棵樹。以前「全部停止」直接 SIGKILL `cm-hostctl`，工作在自己的程序群組裡，會留在背景繼續跑。
- 跑到別的 session（`setsid`）的子孫在執行中每秒追蹤一次，停止時一併結束；指令自己正常結束後刻意常駐的程序不動。
- `cm-hostctl` 沒收尾就消失（當掉、被強制結束）時，daemon 依指令紀錄補做：只對「pid 加啟動時間」仍相符的程序送訊號；剛結束的連線另外結束原 shell 的程序群組。群組一旦看過是空的（`groupGone`），之後不再依群組編號處理（編號可能已經是別人的）。daemon 重新啟動時只依相符的程序清理。
- `job_signal` 對已經完全結束的工作回「已經結束」，不再對可能被重用的 pid 送訊號。

## 指令紀錄（2026-12-05）

- daemon 為每條 `host` 連線建一個私人資料夾 `instances/<帳號>/hostctl/jobs/<連線 uuid v7>/`，用 `--jobs` 交給 `cm-hostctl`。
- 每個指令一個 `<名稱>.json`（`j1`、`d1234`、`r2`）：種類、工作編號、pid 與啟動時間、指令（最多 4000 字；`run` 不記）、cwd、開始時間、脫離工作的 log 路徑、跑到群組外的子孫、輸出最後 8 KiB、結束（時間、結束碼或訊號、是否因連線結束）、指令結束後群組是否已確認清空（`groupGone`）。格式由 `crates/cm-hostctl/src/ledger/fixture.json` 固定，兩邊的測試都讀它。`run` 的紀錄只在指令結束後還有東西在跑時保留。daemon 每條連線最多讀 512 筆，依開始時間取最新的（脫離工作以 pid 命名，名稱看不出先後）。
- 指令與輸出可能含密碼：檔案權限 0600、資料夾 0700，不寫進任何 log、不放共用資料夾；結束的紀錄保留 7 天。
- 協作（`docs/crew.md`〈本機工作〉）靠它知道駕駛員與成員起的工作還在不在、怎麼結束的，並能停掉。daemon 停掉一個工作之前，先在它的紀錄旁留一個 `.stopped` 檔（指令自己已經結束、停掉的只是它留下的程序時不留，`run` 留下的除外），指令還在跑的脫離工作另在 log 旁留 `.stop`；`cm-hostctl` 說工作怎麼結束時也看這兩個，所以在協作頁停掉的，對話裡的說法和 `job_signal` 停掉的一樣，不當成失敗。指令自己先結束、停掉的只是它留下的程序時，照它自己的結束說；停不掉（例如別的使用者的程序）、過了 30 秒才自己帶著結束碼結束的，也照它自己的結束說，協作頁一樣。

## 平台實作

| 能力 | Mac | Windows |
|---|---|---|
| 截圖 | ScreenCaptureKit（`SCScreenshotManager`，程序內，不另開 `screencapture`） | Windows.Graphics.Capture；不支援時用 GDI `BitBlt`／`PrintWindow` |
| 視窗與螢幕 | `CGWindowListCopyWindowInfo`、`NSScreen` | `EnumWindows`、`GetWindowRect`、`EnumDisplayMonitors`、Per-Monitor DPI aware |
| 介面結構 | `AXUIElement`（Accessibility API） | UI Automation（COM `IUIAutomation`） |
| 滑鼠、鍵盤 | `CGEvent`（Unicode 文字用 `CGEventKeyboardSetUnicodeString`） | `SendInput`（Unicode 用 `KEYEVENTF_UNICODE`） |
| App | `NSWorkspace`、`NSRunningApplication` | `CreateProcessW`、`ShellExecuteExW`、`IApplicationActivationManager` |
| 剪貼簿 | `NSPasteboard` | Win32 Clipboard API |
| 指令 | 登入 shell（使用者資料庫） | `pwsh`／`powershell.exe` |

- Rust 相依沿用 workspace 已有的系列：Mac 用 `objc2` 0.6／`objc2-*` 0.3（新增 `objc2-screen-capture-kit`、`objc2-core-graphics`、`objc2-application-services` 等 feature），Windows 用 `windows` 0.62。圖片縮放與 JPEG／PNG 編碼用 `image` crate（只開需要的格式）。新增相依前檢查來源與已知漏洞。
- `crates/cm-hostctl/src/` 依職責分模組：`protocol/`（MCP）、`tools/`（每類工具一個檔案：參數驗證與回傳格式）、`shell/`（跨平台的指令與背景工作）、`imaging.rs`（縮放、編碼、座標換算）、`platform/macos/`、`platform/windows/`（每個能力一個檔案），平台介面以 trait 定義，讓兩邊並行開發。

## 權限與系統限制

- **Mac**：截圖需要「螢幕錄製」，點擊、輸入與介面結構需要「輔助使用」。實測（2026-10-30）daemon 啟動的程式要求螢幕錄製時，系統設定裡出現的是「Claude Manager」（`dev.zoe.claude-manager`），輔助使用推測相同，實作時確認。
  - `status` 回報兩項權限；缺少時工具回清楚的錯誤，說明要到哪裡打開。
  - App 在 MCP 頁的「這台電腦」區塊顯示兩項狀態，並有按鈕開啟對應的系統設定頁（擴充既有的 `open_system_settings`）。狀態由 daemon 執行 `cm-hostctl check` 取得，不由 App 程序自己判斷。
  - `host.status`（頁面開著時每 3 秒一次）每次執行一次檢查，最多等 5 秒。失敗分三種：程式無法啟動（`notStarted`）、逾時（`timedOut`，macOS 的權限查詢偶爾會卡住）、結束時沒有可讀的結果（`unreadable`）。只失敗 1 次時沿用上一次的結果（還沒有結果時是 `null`），畫面不跟著跳動；連續失敗 2 次後，回應帶 `checkProblem` 說明原因，兩項權限是 `null`；成功一次就清除。daemon 只在一連串失敗開始時記一次 warning（原因與錯誤鏈），恢復時記一次 info，不會每 3 秒記一次。
  - 介面只在還沒有任何結果時顯示「檢查中」。有 `checkProblem`，或 `host.status` 本身失敗時，兩項都顯示「無法檢查」，下方說明一次原因與建議（逾時：Mac 可能正在忙碌，會自動重試，持續發生時重新啟動 Mac；無法啟動：重新安裝 Claude Manager；無法辨識：會自動重試，持續發生時更新或重新安裝），並有［重新檢查］。
  - 系統擋下的情況：密碼欄位開啟安全輸入時無法模擬鍵盤；登入畫面無法操作。
  - **螢幕鎖定（2026-12-02）**：鎖定時輔助使用只回得出選單列，輸入送不到 App，系統都不會報錯。截圖、`ui_tree`／`ui_find`／`ui_act`（`wait_for` 等元素時也是）、滑鼠鍵盤與 `app_activate` 每次先讀 window server 工作階段的 `CGSSessionScreenIsLocked`：鎖定，或值不是「是／否」時一律拒絕，訊息說明螢幕已鎖定、要有人在這台電腦上解鎖；拿不到工作階段時回「畫面工作階段重新開始過」。`status` 也會說。指令、背景工作、剪貼簿、`app_launch`、`app_quit` 與 `windows`／`displays`／`apps` 清單照常。未在真的鎖定的螢幕上驗證（不能替使用者鎖定他的 Mac）；判斷以可注入的讀取函式測試，未鎖定時沒有這個鍵、讀成未鎖定已在實機確認（`cargo test -p cm-hostctl -- --ignored session`）。
  - **畫面工作階段重新開始過（2026-11-18）**：WindowServer 重新啟動（Mac 當住、userspace watchdog 逾時）後重新登入時，先前的 daemon 還在，屬於舊登入的 audit session；它啟動的 `cm-hostctl` 一碰 AppKit（`NSApplication sharedApplication`）就被 HIServices `_RegisterApplication` abort（SIGABRT）。
    - `check` 不建立桌面、不碰 AppKit：`CGSessionCopyCurrentDictionary` 取不到 window server 的工作階段，或它的 audit session（`kCGSSessionAuditIDKey`）和自己的不同、而自己屬於有畫面的登入時，印 `{"guiSession":"lost"}`；否則印 `{"guiSession":"active","screenRecording":…,"accessibility":…}`（Windows 兩項是 `null`）。背景工作階段（例如 launchd 的 `user/<uid>`）沒有畫面旗標，拿得到 window server 時不算失去。
    - `host.status` 一收到就帶 `isGuiSessionLost: true`（不等第二次），兩項權限是 `null`；daemon 只在開始時記一次 warning。介面兩項顯示「無法檢查」，說明「這台電腦的畫面工作階段重新開始過／背景服務需要重新啟動才能檢查與控制這台電腦」，按鈕「重新啟動背景服務」與「設定 › 關於與診斷」是同一個流程（有帳號在執行時先確認，會停止它們）。
    - `serve` 同樣先判斷：失去時不碰 AppKit，畫面、介面結構、輸入與 App 工具回錯誤，請使用者重新啟動背景服務；指令與背景工作照常可用。`guard` 直接以錯誤結束，不 abort。
    - App 連線時比對登入：`Welcome.login` 是 daemon 的 audit session（id、是否有畫面），兩邊都是有畫面的登入但 id 不同、且 `busy` 為 false 時，App 安靜地重新啟動 daemon 並記 log（每個 App 程序最多一次；CLI 不做）。有帳號在執行時只靠上一點的訊息。
    - 驗證：無法在本機重現 WindowServer 重新啟動；以清掉或弄斷 bootstrap port 的程序（拿不到 window server）跑新的 `check` 得到 `lost`、`serve` 的畫面工具回錯誤而指令可用，一般登入與 launchd 背景工作得到 `active`。舊登入「拿得到 window server 但 audit session 不同」這一支只有單元測試。
- **Windows**：不需要額外權限。daemon 以登入使用者、一般權限在互動工作階段執行，所以：
  - 以系統管理員身分執行的視窗（UIPI）無法輸入與讀取介面結構；UAC 確認畫面與鎖定畫面（安全桌面）無法操作。
  - 需要時可另做「以系統管理員身分執行的控制程式」，不在第一版。

## Claude Manager 端的整合

- **daemon**（`crates/cm-daemon/src/mcp/`）：
  - 新的來源 `Scope::BuiltIn`，id `builtin:hostctl`，指向 daemon 旁邊的 `cm-hostctl`，不展開 `${…}`；名稱 `host` 保留，手動加入時不可重名。
  - **每個帳號都有**（2026-11-19 起）：不存任何選擇，`mcp.list` 裡它的 `disabledFor` 一律是空的，`mcp.setEnabled` 對它回 `invalid_request`（「the host server is on for every account…」）。原本記錄逐帳號開啟的 `mcp_enabled`（migration 0012）裡 `host` 的舊列，由 migration 0047 刪掉。其他來源維持「預設開啟、可關閉」。
  - 啟動時傳入對應好的主機工作資料夾、這個帳號的 id 與名稱，以及脫離程序的記錄位置。
  - Windows：這個伺服器的 Job 允許 breakaway。
  - 每次工具呼叫由 `cm-hostctl` 在帳號的狀態資料夾（`instances/<id>/hostctl/calls.log`，超過 2 MiB 換檔、保留前一份）記一行：時間、帳號、工具、耗時、成功與否；不記指令內容、輸入文字與截圖。daemon 只看得到連線的開始與結束（log 也會記）。
- **App**（`apps/desktop/src/features/mcp/`）：MCP 頁最上方新增「這台電腦」區塊：
  - Mac 的兩項權限狀態與「開啟設定」按鈕；Windows 不需要權限，區塊只在有帳號正在操作時出現。
  - 有帳號正在操作時顯示「正在操作」與操作中的帳號，以及「全部停止」按鈕：結束所有 `cm-hostctl` 與它們的背景工作（不含已脫離的程序）。
- **守護程序與緊急停止**：有任何 `cm-hostctl` 連線時，daemon 另外啟動一個 `cm-hostctl --guard`（同時只有一個），沒有連線後結束。它啟動時記在 `run/pids/`，不論是自己離開、被停止，還是寫不進輸入而被放棄，結束時紀錄都會移除（2026-11-23 起；之前每次結束都留下一筆，一則回報裡的 daemon 重新啟動時清掉了約 430 筆這樣的舊紀錄）。它：
  - 顯示選單列圖示（Mac）或系統匣圖示（Windows），標示正在操作與帳號，選單裡有「全部停止」。App 沒開時也看得到。
  - 註冊全域快速鍵：Mac `Ctrl+Option+Cmd+.`、Windows `Ctrl+Alt+Shift+.`（衝突時再調整）。按下或選「全部停止」時通知 daemon，效果同 App 的按鈕。
  - 文案遵守 `docs/ux/glossary.md`：不加說明文字，狀態 20 字以內，按鈕用動詞。
- **CLI**：`cm mcp stop host`（全部停止）。`cm mcp enable|disable host` 顯示背景服務的拒絕原因：每個帳號都有，不能個別開關。
- **Claude Code 的工具確認**：這台電腦有 `cm-hostctl` 時，daemon 開的每個 `claude` 工作階段都在參數加上允許 `mcp__host` 所有工具的規則（和 `--mcp-config` 一樣只影響 Claude Manager 開的工作階段）。確切的參數寫法實作時以 Linux 裡的 Claude Code 版本驗證。

## 安全

- 每個帳號都完整控制這台電腦（2026-11-19 使用者決定，沒有逐帳號開關，也沒有總開關）。任何一個帳號被攻破的 Linux（或被網頁、檔案內容誘導的 Claude）都能以這台電腦使用者的身分做任何事：讀寫所有檔案、看到所有視窗、操作任何 App。使用者決定不設範圍限制。
- 授權會話（`docs/plugins.md`〈授權會話〉）期間也一樣：經由插件操作這裡 Claude Manager 的人，能叫帳號的 Claude 用這些工具，授權不會停掉它（2026-12-18 使用者決定）。確認框照實寫出這一點，見 `docs/security.md`〈2026-12-16 授權會話〉。
- 它在這台電腦上執行的指令走這台電腦自己的網路，不經帳號的代理伺服器：從這台電腦連出去的對外 IP 是這台電腦的，不是帳號的。
- 不限制能力、但保留的防線：
  - 操作中有明顯的提示，「全部停止」隨時可用。
  - daemon log 留下每次呼叫的紀錄（不含內容）。
  - 工具參數一律驗證並設上限（字串長度、逾時、輸出量、截圖尺寸、元素數量）；`cm-hostctl` 本身不經 shell 組字串執行指令以外的任何東西。
  - 輸入不能悄悄送錯地方：`app_activate` 會確認結果，點擊會檢查目標沒被別的視窗蓋住，按鍵與打字會回報收件的 App。
  - Mac 上 `cm-hostctl` 位於 App bundle 裡，系統會把它登記成 Claude Manager 這個 App；它啟動時把自己設成背景程式（`NSApplicationActivationPolicy::Prohibited`），否則它在要求別的 App 到前景時會自己搶到前景，讓之後的點擊和按鍵落到使用者原本的視窗（2026-10-30 從 VM 實測發現）。
- `docs/security.md` 的第 3 條與〈主機的 MCP 伺服器〉要改寫：內建的 `host` 伺服器是刻意給 Linux 完整的主機權限。

## 工作分配

Mac 與 Windows 同時做，兩條線只碰各自的 `platform/` 資料夾；共用部分先做好再分線。

| 階段 | 內容 | 誰做 |
|---|---|---|
| 1. 共用核心 | crate 骨架、MCP 協定、工具參數與回傳格式、平台 trait、指令與背景工作（兩平台都能測）、截圖縮放與座標換算 | 主線 |
| 2a. Mac 平台 | 截圖、視窗、介面結構、輸入、App、剪貼簿、權限檢查、選單列圖示與快速鍵 | 子代理 A |
| 2b. Windows 平台 | 同上的 Windows 版（系統匣圖示），交叉編譯 | 子代理 B |
| 3. 整合 | daemon 內建來源與預設關閉、工作資料夾、Job breakaway、App 區塊、CLI、打包（Mac bundle 與簽章、Windows `package.py` 與簽章清單）、文件 | 主線 |
| 4. 實機驗證 | 見下節 | 主線 |

- 子代理不得在使用者的 Mac 上產生滑鼠鍵盤輸入、搶前景或截圖（見既有規定）；Mac 上的 GUI 驗證由主線在使用者同意後進行。
- Windows 平台在 Windows 測試機上驗證；GUI 動作要在登入使用者的互動工作階段執行（以排程工作進入），動手前先徵得使用者同意。

## 驗證

| 層級 | 內容 |
|---|---|
| 單元測試 | MCP 協定、參數驗證與上限、截圖座標換算（含 Retina、多螢幕、負座標）、路徑換算、背景工作的輸出緩衝與訊號、輸出截斷 |
| 平台整合測試（`#[ignore]`） | 以專用的測試 App（各平台一個最小視窗程式：按鈕、文字欄位、清單）驗證截圖、`ui_tree`、`ui_act`、`click`、`type`、`key`、`drag`、`scroll`、`wait_for`，比對 App 自己記下的事件 |
| 橋接 | 在測試帳號的 VM 裡以 `cm-mcp connect builtin:hostctl` 呼叫每個工具；大圖與長輸出不卡住；連線結束後背景工作被清掉、脫離的程序仍在 |
| 端對端 | 已登入的帳號裡，由 Claude Code 建置並操作測試 App 完成一段固定流程（兩個平台各一次） |
| 效能目標 | 截圖（含編碼）< 300 ms、點擊與按鍵 < 50 ms、`run` 額外延遲 < 50 ms、`ui_tree`（400 個元素）< 500 ms |
