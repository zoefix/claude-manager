# 團隊納管帳號的狀態回報（daemon 的 `monitoring` 子系統）

有些 Claude 帳號是 Team 席位，席位的提供者想確認它是在 Claude Manager 裡使用，而不是經由轉發站。Claude Manager 伺服器的管理員登記這些帳號的 email（帳號 Linux 裡 Claude Code 登入的 Anthropic 帳號，Claude Code 沒登入時是桌面版登入的；不是 Claude Manager 的登入 email）；Linux 以這些 email 登入的帳號，daemon 會回報它的狀態，伺服器保存 90 天並推送給該席位指定的接收端。伺服器端的合約在後端 repo：`docs/api.md` §1.5／§4.8（精確格式）、`docs/monitoring-events.md`（事件的意思、接收端收到什麼）、`docs/design.md` §10。

實作：`crates/cm-daemon/src/monitoring/`（清單、判斷、事件、保存、傳送，由一個迴圈擁有全部狀態；`guest.rs` 管 Linux 裡的 hook；`owners.rs` 判斷每個工作階段算誰的；`offers.rs`、`run/proxies.rs` 管公司的代理）、`crates/cm-daemon/src/company_proxy.rs`（公司管理的代理）、`crates/cm-instance/src/monitor_hooks/`（hook 腳本 `hook.py`、輔助程式 `helper.py`、事件行的檢查）、`crates/cm-daemon/src/runtime/real/monitor.rs`（接上帳號的執行環境）、`apps/desktop/src/features/accounts/MonitoredBadge.tsx`（App 的提示；外掛清單在 `ReceiverPlugins.tsx`）。

## 使用者的決定（2026-11-14）

- 只監控清單上的 email。其他帳號完全不動（2026-12-02 起的例外：Claude Code 登入的不在清單上、桌面版登入的在清單上時，只回報桌面版的對話，見〈桌面版〉）：不裝 hook、不收集任何東西，它的 email 不離開這台電腦（雜湊也不送）。比對在用戶端做。
- 只回報狀態，不回報任何對話或工作內容；專案只有工作資料夾的最後一段名稱。
- 被監控的帳號在 App 裡看得到提示，說明回報什麼、不回報什麼。
- 事件由伺服器推送給接收端；可以有多個接收端，每個席位選一個。

## 哪些帳號

- 條件：已登入 Claude Manager、這次登入後已經拿到伺服器的清單，而且帳號的 `InstanceStatus.signedInAs`（`docs/protocol.md`）去頭尾空白、轉小寫後，`hex(sha256(salt + ":" + email))` 在清單的 `hashes` 裡（`salt` 用伺服器給的 hex 字串本身）。
- `signedInAs` 是誰由一條規則決定（`crates/cm-instance/src/account/identity.rs`，讀登入的腳本與監控的 `status` 共用）：桌面版沒有記錄過帳號時，就是 `~/.claude.json` 的 `oauthAccount`，和以前完全相同；有記錄時，Claude Code 有自己的登入就是它的帳號，沒有就是桌面版最後記錄的那一個（〈桌面版〉）。
- 每次帳號狀態變化、拿到新清單、登入或登出時重新判斷。被監控的帳號 `InstanceStatus.monitored` 為 `true`。
- 換成另一個也在清單上的 email 時，舊席位送 `claude.signed_out` 後結束，新席位重新開始。

## 回報什麼

除了下面的事件（Claude 的安全防護拒絕請求時也有，見〈安全防護的拒絕〉），被監控的席位也回報 Claude 的 5 小時與 7 天額度（用了多少、何時重置）、請求數與估算金額，由聊天外掛 `cm` 記錄、只送到 Claude Manager 伺服器（不推送給接收端），見 `docs/monitoring-usage.md`。另外回報席位的訂閱方案（下面的〈席位方案〉），以及 Linux 裡 Claude Code 的版本與 Claude Manager 的版本（〈版本〉）。

每個事件是 `{id, type, occurredAt, email, account, device, session, project, activity, reason}`，`session.refused` 另外有 `category`（其他類型沒有這個欄位）：`id` 是這裡產生的 UUID（伺服器與接收端以它去重），`occurredAt` 是毫秒精度的 UTC，`email` 是正規化後的席位，`account` 是帳號 id，`device` 是 `<資料>/auth/device-id`。

| `type` | 何時 | 另外有值的欄位 |
|---|---|---|
| `vm.started` | Linux 變成 `running` | — |
| `vm.stopped` | Linux 正常停止 | — |
| `vm.failed` | Linux 進入 `failed`（時間是失敗的時間，排在同一時間結束的工作階段之後）；或上一個 daemon 當掉時它還開著 | — |
| `session.started` | hook 第一次提到一個 Claude Code 工作階段 id（不論是哪個 hook 事件）；已結束的工作階段又被接續（`claude --resume`／`-c` 沿用原來的 id，App 的對話分頁也是這樣接續）時再送一次 | `session`、`project` |
| `session.working` | 送出指令（`thinking`）、開始用另一種工具，或等待結束後工具跑完；連續同一種只送一次 | 加上 `activity` |
| `session.waiting` | 等權限確認（`permission`：`PermissionRequest`、`permission_prompt` 通知），或等回答問題（`question`：AskUserQuestion、ExitPlanMode、MCP 表單 `elicitation_dialog`／`elicitation_url_dialog`） | 加上 `reason` |
| `session.idle` | 這一輪結束（`Stop`、`StopFailure`、`idle_prompt` 通知） | `session`、`project` |
| `session.refused` | Claude 的安全防護拒絕了一輪，而且沒有備用模型可以重試（主迴圈與子代理的都算）；每次都送 | `session`、`project`、`category` |
| `session.refusal_suspected` | Claude Code 自己換了工作階段的模型；每次都送 | `session`、`project` |
| `session.ended` | `SessionEnd`（daemon 自己問 Claude Code 有哪些模型時的開始與結束不算，`docs/engines.md`〈模型與思考強度〉）；跑它的 Claude Manager 終端機關閉後 5 秒內 hook 沒說；12 小時沒有任何一行、也不在開著的終端機裡（例如被強制結束）；同時追蹤滿 256 個時最久沒消息的那個；Linux 停止或失敗；Claude 登出或換帳號 | `session`、`project` |
| `reporting.interrupted` | Claude Manager 開的 `claude` 終端機（以帳號自己的登入執行的；第二個資料夾的不算）60 秒內沒有工作階段開始（hook 的 `SessionStart`；安裝 Claude Code 期間不算；終端機裡的工作階段結束而終端機還開著時，例如 `/clear`，重新等 60 秒），或裝過的 hook 檔案被改動、移除（換成上一版 Claude Manager 裝的檔案不算，見「檢查與還原」）；恢復前只送一次 | 前者有 `project`（終端機的資料夾名稱） |
| `reporting.resumed` | 中斷後又收到 hook 的行，或檔案已放回 | — |
| `claude.signed_out` | Linux 的 Claude 登入不再是這個 email；之後停止監控這個帳號 | — |

- `activity` 只依工具名稱：`editing`（Edit、Write、MultiEdit、NotebookEdit）、`running`（Bash、BashOutput、KillShell、PowerShell、Monitor）、`reading`（Read、Glob、Grep、LS）、`browsing`（WebFetch、WebSearch、所有 `mcp__*`）、`delegating`（Task、Agent），其他是 `other`。
- 工作階段的狀態只在改變時送；`session.refused`、`session.refusal_suspected` 是單次事件，不改變狀態、每次都送。hook 大多在背景執行，行可能亂序：比同一工作階段上一行舊的行不改變任何事。已結束的工作階段（記最近 64 個與結束的時間）晚到的行也不算；它的 `SessionStart`，或比結束晚 5 秒以上的行（依 Linux 的時鐘），表示它被接續了，重新開始。每個帳號最多同時追蹤 256 個工作階段，滿了就結束最久沒消息的那個（先挑不在開著的終端機裡的），新的照樣開始。
- 終端機和工作階段的對應：只有在終端機等待時（開啟後 60 秒內，或它的工作階段剛結束）開始的工作階段（`SessionStart`）才算它的，優先選資料夾名稱相同的終端機；資料夾不同（例如 `--worktree`）時先暫定給等待中的終端機，60 秒內有同資料夾的工作階段開始就改給那個。不是從 Claude Manager 終端機開的工作階段（shell 裡的 `claude -p`、腳本）不會因為任何終端機關閉而結束，12 小時沒消息才結束；之後再有行就重新開始。
- `occurredAt` 用 hook 記下的時間（Linux 的時鐘）；在未來或超過 24 小時前就改用收到的時間。早於這次 Linux 開好 10 秒以上的行是上次留下的，忽略。
- 同一個帳號的事件時間依 daemon 產生的順序嚴格遞增，接收端依時間排序也不會亂：事件放進待送佇列時，`occurredAt`（毫秒，和送出的一樣）若不晚於這個帳號上一個事件，就改成上一個加 1 ms，時間只會往後調；上一個時間存在 `state.json`，重新啟動後照樣成立。Linux 開好時 `vm.started` 排在所有工作階段事件之前；停止或失敗時先送每個開著的工作階段的 `session.ended`（失敗時以失敗的時間為準），再送 `vm.stopped`／`vm.failed`。
- `client.online`、`client.offline` 由伺服器依心跳產生，不是 daemon 送的。

### 席位方案

使用者的決定（2026-11-18）：後台要看得出被監控的席位是哪個 Claude 方案（Team 標準／高級席位、Max、Pro）。從 0.1.36 起：

- 讀取：讀登入 email 的同一個腳本、同一次執行（`crates/cm-instance/src/account.rs`，以使用者身分執行，10 秒逾時，回答最多 4 KiB），從 `~/.claude.json` 的 `oauthAccount` 多取 `planDisplayName`、`seatTier`、`billingType`，以及 `organizationType`、`organizationRateLimitTier`、`userRateLimitTier`（Claude Code 自己寫的欄位），輸出成一個 JSON 物件。目前的 CLI 不寫 `planDisplayName`，方案名稱改由 `organizationType` 換算：`claude_pro` 是 Pro、`claude_max` 是 Max（速率等級以 `_5x`／`_20x` 結尾時寫成 Max 5x／Max 20x）、`claude_team` 是 Team、`claude_enterprise` 是 Enterprise、`claude_free` 是 Free，其他值照原樣；有 `planDisplayName` 時以它為準。用量等級（後台用來分辨 Max 5x／20x，或 Team 席位對應的等級）取 `userRateLimitTier`，沒有時取 `organizationRateLimitTier`，例如 `default_claude_max_5x`。只讀這個檔案，不碰登入憑證。值不是字串、超過 64 字元（Python 先丟掉，回答的大小因此有上限）、去掉控制字元與雙向／隱形字元並去頭尾空白後是空的，或超過伺服器的上限（`planDisplayName` 64 字元，`seatTier`、`billingType` 與用量等級 32 字元）時當作沒有（`userRateLimitTier` 當作沒有時改用 `organizationRateLimitTier`）；舊版 CLI 沒有這些欄位，email 照讀。
- 什麼時候讀：和讀登入 email 的時機相同（Linux 開好、Claude Code 安裝完成、Claude 終端機關閉、登入流程、桌面版開著時它的帳號可能變了），不另外排程。`signedInAs` 是桌面版的帳號、而 `~/.claude.json` 寫的是別的 email 時，那份方案是別人的，當作沒有。讀到的結果連同當時的 email 記在 daemon 的記憶體裡（Linux 停止後保留），只有 email 等於席位的那一次才算數。
- 不顯示也不記錄：方案不在 `InstanceStatus`（介面、CLI 都看不到），也不寫進 log；只有被監控的席位會送出。
- 送出：`POST /v1/monitoring/events` 多一個選填的 `plans: [{email, name?, seatTier?, billingType?, rateTier?}]`（`name` 是 `planDisplayName`，沒有時是由 `organizationType` 換算的名稱；`rateTier` 是上面的用量等級）。每一項代表整個方案，沒有的值省略（伺服器當作 `null`）；只放這次 `present` 裡的席位，項目數不超過 `present`，與 `present` 一起算進 64 KiB（排在事件之前）。席位的方案和伺服器上次收下的不同就送；Linux 開著時，距上次收下滿 10 分鐘再送一次；其他請求不帶這個欄位（請求本來就完整）。伺服器回應成功才算收下；記錄只在記憶體，daemon 重新啟動後第一次讀到就再送一次。CLI 這四個值都沒寫時不送（不會把伺服器上的方案蓋成空的）。
- 伺服器端的規則見後端 `docs/api.md` §4.14：不合格的項目單獨略過，不影響同一個請求的其他內容；只收綁定給這位使用者的郵箱。

### 版本

使用者的決定（2026-11-18）：後台的郵箱清單與詳細頁要看得出每個席位用的 Claude Code 版本與 Claude Manager 版本。從 0.1.38 起：

- Claude Manager 的版本：每個請求本來就有 `X-CM-App-Version` 與 `X-CM-Platform`（0.1.32 起），伺服器自己記，App 不另外送。
- Claude Code 的版本：讀登入 email 的同一個腳本、同一次執行（`crates/cm-instance/src/account.rs`）也執行 `"$HOME/.local/bin/claude" --version`（CLI 的公開介面，最多 3 秒），有人登入時把第一行（最多 64 字元）放在回答的 `claudeVersion`；Rust 取第一個字（`2.1.327 (Claude Code)` 的 `2.1.327`）。讀的時機與記在記憶體的方式和方案相同；不顯示、不寫 log。
- 送出：同一個 `POST /v1/monitoring/events` 多一個選填的 `claude: [{email, version}]`，每一項剛好這兩個欄位。只放這次 `present` 裡、被監控的席位，項目數不超過 `present`；`version` 必須符合 `^\d{1,4}\.\d{1,4}\.\d{1,6}([-+.][0-9A-Za-z.-]{1,32})?$`（只有 ASCII 數字）、最多 48 字元，原樣比對、不修剪，否則那一項不送；沒有版本就不放那一項，從不送 `null`。和方案同樣的節奏：和伺服器上次收下的不同就送，Linux 開著時滿 10 分鐘再送一次，回應成功才算收下（實作 `monitoring/versions.rs`）。
- 伺服器端（後端 migration 0015）在 0.1.38 之前上線；它的 `Report` 不接受不認識的欄位，所以更舊的伺服器會整個拒收帶 `claude` 的請求。不合格的項目單獨略過；只收綁定給這位使用者的郵箱。

### 安全防護的拒絕

使用者的決定（2026-11-22）：被監控席位上的 Claude Code 被 API 的安全防護擋下時要回報，讓席位提供方的維運人員及時看到；只回報狀態，從不回報內容。每一種拒絕類別都回報並帶上類別；Claude Code 自己換模型（被拒的請求改用備用模型重試時就是這樣，但其他自動切換看起來一樣）當作「疑似」回報，沒有類別。員工只從〈App 的提示〉得知，每次發生時不另外提示。

- 來源：只有聊天外掛 `cm` 看得到（CLI 的公開外掛介面；不讀對話紀錄），所以只由 `cm` 在監控模式寫行，`hook.py` 不變。`turn.complete` 的 `reason` 是 `refusal` 時（模型拒絕、沒有備用模型可重試；主迴圈與子代理的一輪都算，工作階段 id 都是那個工作階段的）寫 `Refusal`；`classic.PostModelSwitch` 的 `source` 是 `auto` 時寫 `AutoModelSwitch`，其他 `source`（`command`、`picker`、`sdk`、`resume`）不寫。主迴圈被拒的一輪照樣結束，照舊寫 `Stop`，所以照舊有 `session.idle`。
- 行的格式（和其他 `cm` 的行在同一個檔案、同一個佇列）：

```json
{"v":2,"src":"cm","event":"Refusal","session":"<id>","project":"shop","category":"cyber","at":1763200000000,"desktop":null}
{"v":2,"src":"cm","event":"AutoModelSwitch","session":"<id>","project":"shop","at":1763200000000,"desktop":null}
```

- `category`：只取 API 給的類別，完全符合 `^[a-z0-9][a-z0-9_.-]{0,63}$`（不修剪、不改大小寫）才保留，否則是 `null`；API 沒給也是 `null`。`cm` 寫入前與 daemon 讀行時（`line.rs`）各檢查一次，不合格只丟掉類別、不丟掉這一行。API 的說明（`explanation`）從不讀進任何行或事件。`Refusal` 一定有 `category` 欄位（可以是 `null`），`AutoModelSwitch` 一定沒有；其他欄位、型別不對或多出欄位就整行不用。
- 誰的：和其他行相同（〈桌面版〉、`owners.rs`）：`desktop` 說這個工作階段用誰的登入，清單上的另一個席位以那個 email 回報，不在清單上的完全不回報；只回報桌面版對話的帳號只送桌面版對話的。`v: 1` 的行（讀不到環境變數時）照同一個工作階段之前的行。
- daemon：這兩種行沒有 `hook.py` 的副本，所以不論 hook 有沒有寫過這個工作階段都算（其他 `cm` 的行在那種情況下不算）。其他規則和一般的行相同：提到不認識的工作階段就先送 `session.started`；已結束的工作階段晚到的行不算，比結束晚 5 秒以上則重新開始；同一帳號的時間嚴格遞增（同一毫秒逐次加 1 ms）；待送佇列的上限。比同一工作階段最新一行早的拒絕照樣送（它確實發生了），只是不改變任何狀態。
- 送出：`category` 只出現在 `session.refused`（`null` 也照送）；其他事件的 JSON 和以前完全相同。

```json
{"id":"…","type":"session.refused","occurredAt":"2026-11-22T08:00:00.123Z","email":"seat@example.com","account":"…","device":"…","session":"s-1","project":"demo","activity":null,"reason":null,"category":"cyber"}
```

- 伺服器端要先上線：伺服器的事件不接受不認識的欄位，舊版伺服器會以 `invalid_request` 整個拒收帶 `category` 的請求。不會因此卡住（`sending.rs`，做法和用量、版本相同）：下一個請求一樣，只是拒絕不帶 `category`；伺服器收了，就記一次警告，到下次登入（或 daemon 啟動）前都不帶。舊版伺服器也不認得這兩種類型，只丟掉這兩種事件，其他照收，所以這些拒絕不會補送。不帶 `category` 還是被拒，就不是它的問題，照舊帶著。

**永遠不送**：指令、對話、Claude 的回覆、拒絕的說明與被拒絕的請求內容、工具的輸入與輸出、程式碼、計畫、檔案名稱與路徑（`project` 只有最後一段，家目錄與 `/` 是 `null`）、對話紀錄、token 用量、Claude Manager 的登入 email，以及不在清單上的帳號的任何資料。log 也不記 email。

## 運作方式

### 清單

- 登入後（或 daemon 啟動時已登入）立刻 `GET /v1/monitoring`，之後每 `refreshSeconds` 秒（限制在 1 分鐘到 1 小時之間）。失敗時 1 分鐘後重試，手上的清單照用。
- 鹽與每個雜湊必須是 64 個 hex、最多 100 000 個，否則當作失敗。舊版伺服器沒有這個端點（`not_found`）時當作沒有任何席位，5 分鐘後再問。
- 新清單不再列出的席位：停止監控，它還沒送出的事件一併丟掉。

### 保存的東西

| 位置 | 內容 |
|---|---|
| `<資料>/monitoring/state.json` | 每個被監控帳號的席位 email（只回報桌面版對話的帳號另記在 `desktops`，〈桌面版〉）、上次回報的 Linux 狀態（關、開、從何時失敗）、hook 是否裝過與裝的是哪個版本（兩個檔案的 SHA-256）、還沒送出的事件、每個帳號上一個事件的時間（只有帳號 id 與毫秒）、伺服器上次說要續期的席位與提醒（下面的〈到期提醒〉），以及每個帳號上次看到的 Claude 登入（〈帳號副本〉；不能複製的席位清單存在資料庫，登出後也保留）。以登入的 `stateKey` 封印（HMAC-SHA256，另外涵蓋用途標記 `monitoring`，不會和 `auth/state.json` 互相冒充）；被改過、壞掉或屬於另一次登入就整份不用 |
| `<資料>/monitoring/cleanup.json` | 只有帳號 id（沒有 email）：Linux 裡可能還留著 hook、下次開好時要移除的帳號；登出後也保留，清單空了就刪檔 |

- 席位 email 只存被監控的帳號：daemon 重新啟動後，Linux 還沒開機前 `signedInAs` 沒有值，靠這份紀錄繼續回報 `vm.*`。另外為〈帳號副本〉存每個帳號上次的登入，只用在這台電腦。
- 在背景寫入，不擋住迴圈，一次只寫一份：`state.json` 有變化時最多每 5 秒寫一次（最多 10 000 個事件，每秒重寫太重），`cleanup.json` 1 秒內；daemon 停止與登出前等寫完。權限 0600。

### Linux 裡的 hook

被監控帳號的 Linux 一開好，daemon 就檢查並安裝：

| 檔案 | 擁有者 | 內容 |
|---|---|---|
| `/usr/local/libexec/cm/monitor-hook` | root，0755 | hook 腳本（`hook.py`），Claude Code 以 `/usr/bin/python3 -IS` 執行 |
| `/etc/claude-code/managed-settings.d/50-claude-manager-monitoring.json` | root，0644 | Claude Code 的 managed settings drop-in：`hooks`、啟用 `cm` 的市集與 `enabledPlugins`（`docs/monitoring-usage.md`），以及 `"parentSettingsBehavior": "merge"`（下面的〈桌面版〉） |
| `~/.local/state/claude-manager/monitor-events.jsonl` | 使用者，0600（資料夾 0700） | hook 寫入的事件行，最多 8 MiB（滿了就不再寫） |
| `~/.local/state/claude-manager/renewal.json` | 使用者，0600 | 到期提醒，給 `cm` 在 Claude Code 裡顯示（下面的〈到期提醒〉）；沒有要提醒時不存在 |

- 用 drop-in 資料夾（Claude Code 2.1.83 起支援；Linux 裡的 Claude Code 由官方安裝程式裝最新版並自動更新），不寫 `managed-settings.json`，所以不會蓋掉既有的檔案。
- `helper.py install` 以 sudo 執行：`/usr/local/libexec/cm`、`/etc/claude-code`、`managed-settings.d` 設成 root:root 0755，是連結就換成真的資料夾；檔案先寫暫存檔再 `rename`，不跟隨連結。
- 使用的 hook 事件：`SessionStart`（同步，5 秒）、`SessionEnd`（同步，2 秒）；`UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PostToolUseFailure`、`PermissionRequest`、`Notification`、`Stop`、`StopFailure` 在背景執行（`async`，5 秒），Claude Code 不等它們。不設 matcher，所有工具都算。
- 腳本最多讀事件 JSON 的前 1 MiB（其餘讀掉丟棄），只取 `hook_event_name`、`session_id`、`tool_name`、`notification_type`、`cwd`，寫一行 JSON `{v: 2, event, session, project, kind, at, desktop}`：`project` 是 `cwd` 的最後一段（去掉不可列印的字元，最多 128 字元），`kind` 是工具或通知的種類（不是工具名稱），`at` 是毫秒，`desktop` 是這個工作階段所在的桌面版登入的 email（環境變數 `CLAUDE_CODE_ENTRYPOINT` 是 `claude-desktop` 時的 `CLAUDE_CODE_USER_EMAIL`，最多 254 bytes），不是桌面版的工作階段、或桌面版沒說是誰時是 `null`。一行超過 2048 bytes 時不留 `project`。指令、`tool_input`、`tool_response`、`transcript_path` 一律丟掉；通知只留權限、閒置、MCP 表單三種。不連網路；寫入前等鎖最多約 100 ms，等不到照樣寫。不論發生什麼，腳本都不輸出任何東西並以 0 結束，不會擋住 Claude Code。
- daemon 以使用者身分經 SSH 執行 `helper.py follow <inode> <offset>` 讀事件檔：每 0.25 秒看一次，5 秒沒有新行就送一次 keepalive，每次執行 50 分鐘後從原位置重來。讀完而且超過 64 KiB 的檔案，在 hook 寫入前也會拿的鎖（flock）之下清空；檔案被截斷或換掉時從頭讀。
- 同一時間只有一個 follower 讀檔：新的先把自己的隨機 token 寫進同一資料夾的 `monitor-follower`，再等 `monitor-follower.lock` 的 flock（最多 10 秒，等不到就 5 秒後重來）；舊的每 0.25 秒看一次 token，換人了就停下，不再讀也不清空。daemon 不再需要某個 follower 時（Linux 的工作結束、換席位、停止監控），送 SIGKILL 並關掉它的 SSH channel，不讓它在 Linux 裡繼續跑、把沒人收的行清掉；`clear` 也會先讓 follower 停下。
- 事件檔屬於使用者，所以 daemon 逐行重新檢查：最多 2048 bytes、不認得的欄位或值就整行不用（`v: 1` 是舊版 hook 與 `cm` 寫的，沒有 `desktop`，照收；`desktop` 和登入的 email 同樣檢查）、`session` 是 1–64 個 `A–Z a–z 0–9 - _ . :`。資料夾名稱再依伺服器的規則清理：去掉 `/`、`\`、控制字元與雙向／隱形字元，去頭尾空白，最多 128 字元，不能是 `.` 或 `..`；不合格的名稱變成 `null`，事件照送。

### 檢查與還原

- 開機後立刻、之後每 5 分鐘以使用者身分執行 `helper.py status`：兩個 root 檔案的 SHA-256 必須等於這個版本會寫的內容；不是一般檔案、不屬於 root、群組或其他人可寫、上層資料夾不是 root 的真資料夾，都算不對。同一份回答也帶 `~/.claude.json` 的 `oauthAccount.emailAddress`；桌面版記錄過帳號時再帶那個 email 與 Claude Code 自己用什麼登入，以〈哪些帳號〉的規則決定是誰。
- 不對就重新安裝。每個檔案若是這個版本或 `state.json` 記錄的上次安裝版本的內容（Claude Manager 更新後的第一次開機），只是過期：安靜地換成新版。否則，這個 Linux 裝過（`state.json` 記著，或這次開機裝的）時，先送 `reporting.interrupted`，放回後送 `reporting.resumed`。
- 聊天外掛的目錄（`/usr/local/share/cm/marketplace`，`docs/monitoring-usage.md`）：同一份 `status` 也回報它的雜湊，算法與 `bridge.py` 記在 `marketplace.digest` 的相同（`entries_digest(read_entries(...))`），只讀、不跟隨連結；目錄不存在或不是安裝留下的樣子（擁有者、權限、連結不對）時為 `null`。兩個 root 檔案都對、只有目錄不是這個版本的（例如 hook 沒變、只有 `cm` 更新的版本），就是一般的更新：重新執行一次 `install`，只記一行 info，不送 `reporting.interrupted`。寫過一次之後下一次檢查仍不對（`unavailable`，例如沒有 sudo），或 `install` 失敗，就記一次 warning、這次開機不再寫；下次開機，或之後看到目錄正確後又變了，才再試一次。兩個 root 檔案的竄改判斷與以前完全相同。
- 同一個帳號的檢查、安裝與移除依序進行，不會同時跑：正在進行的檢查做完才移除；Linux 直接換登另一個也在清單上的 email 時，新席位等舊席位的 hook 移除完才開始檢查與安裝（新席位從乾淨的狀態開始，不算被改動）。
- 登入的 email 不再是這個席位時：結束所有工作階段、送 `claude.signed_out`、停止監控。換成別的帳號（`signedInAs` 換了，或 `status` 讀到別人）立刻算；登出要 `signedInAs` 消失與 `status` 讀到登出兩邊都同意才算（`~/.claude.json` 可能只是正在改寫），只有一邊時立刻請另一邊再看一次。

### 不再監控時

清單不再列出、Claude 登出或換帳號、登出 Claude Manager 時：Linux 開著就立刻以 sudo 執行 `helper.py remove`（刪掉兩個 root 檔案，設定資料夾空了也刪），再執行 `clear`（刪掉事件檔）；沒開就記在 `cleanup.json`，下次開好時再做。帳號被刪除時一併忘掉。

## 桌面版

擁有者 2026-11-25 決定：被監控的席位照常可以開「桌面版」（Linux 裡的 Claude Desktop，`docs/claude-desktop.md`），不另外限制。

- **Code 分頁會回報**：它跑的 Claude Code 讀同一份 managed settings 與 drop-in，所以監控 hook 與 `cm` 照常記錄它的工作階段與用量，和終端機的一樣送出。
- **`parentSettingsBehavior: "merge"`**：Claude Desktop 以 embedding host 的身分把它自己的限制傳給 Code 分頁的工作階段；機器上有管理員的 managed settings（我們的 drop-in）時，Claude Code 預設丟掉 host 傳的那份。drop-in 加上這個鍵，兩邊都保留（Claude Code 的 settings-reference〈parentSettingsBehavior〉；只從最高優先的 managed 來源讀它，組織有 server-managed settings 時以組織的為準）。終端機與 daemon 開的工作階段沒有 host，不受影響。檔案內容變了，舊版裝的 drop-in 在下次檢查時算過期，安靜地換成新的（〈檢查與還原〉）。
- **只登入桌面版也算**（擁有者 2026-12-02 決定）：從沒在終端機登入 Claude Code 的人，桌面版登入的帳號就是這個帳號的 `signedInAs`（`InstanceStatus.signedInFromDesktop` 為 `true`），清單、公司的代理、接收端外掛、到期提醒與帳號副本都照它判斷。
  - **怎麼知道**：Claude Desktop 替 Code 分頁的每段對話啟動 Claude Code 時，環境變數有 `CLAUDE_CODE_ENTRYPOINT=claude-desktop`，知道是誰時再有 `CLAUDE_CODE_USER_EMAIL`（與帳號、組織的 UUID）；hook 繼承這些變數。桌面版專用外掛的 `SessionStart` hook（`crates/cm-instance/src/desktop/account_hook.py`，任何帳號都有，不只被監控的）把 email 與時間寫進 `~/.local/state/claude-manager/desktop-account.json`（`{"v":1,"email":…,"at":…}`，0600，先寫暫存檔再 rename，路徑的每一層都不跟隨連結）。只讀那兩個變數，不讀登入憑證；什麼都不印、不論發生什麼都以 0 結束；以 API 登入的桌面版（第三方模式，自稱 `claude-desktop-3p`）沒有帳號可記，只在旁邊的 `desktop-api.json` 記下時間（`{"v":1,"at":…}`），給「對話引擎」說明桌面版是怎麼登入的（`docs/engines.md`〈狀態與協定〉），監控不看它；變數沒有、或不是桌面版就什麼都不寫，一切和以前相同。
  - **怎麼告訴 daemon**：桌面版開著時，daemon 在帳號的 SSH 連線上多開一條 channel 執行一個小程式（`desktop/account_watch.py`）：每秒看一次那兩個檔案與 `~/.claude.json` 的 `oauthAccount.emailAddress`，有變就印一個 `C`（不印內容），daemon 就照平常的方法再讀一次登入，幾秒內生效。桌面版關閉時跟著結束。用一條常駐的 channel 而不是定時詢問，所以平常不開任何行程、不佔頻寬；不經顯示程式的串流，因為 daemon 不解析它。
  - **誰的登入算數**：Claude Code 有自己的登入（`~/.claude/.credentials.json` 有 `claudeAiOauth`，失效的也算），或以長期權杖、API 金鑰等登入（`claude auth status --json` 的 `loggedIn`，只在有桌面版的紀錄而沒有前者時才問）時，照舊是 `~/.claude.json` 寫的帳號；都沒有時是桌面版最後記錄的帳號。Claude Code 沒人登入時會把桌面版的帳號抄進 `~/.claude.json`，之後桌面版換帳號也不改；所以這種抄來的帳號不算數，桌面版一換就跟著換。
  - 席位來自桌面版時，`claude` 終端機可能一直停在登入畫面，所以不等它的 hook 出聲（不送 `reporting.interrupted`）。
- **桌面版引擎的工作階段**（`docs/engines.md`）：我們的對話與協作可以用桌面版的帳號執行；那個帳號和 Claude Code 自己的不同時，Claude Code 在 `~/.claude-desktop`（官方的 `CLAUDE_CONFIG_DIR`）執行，hook 與 `cm` 的行以那個資料夾登入的 email 為 `desktop`，和 Code 分頁同樣判斷。讀不出來時是不在任何清單上的 `unknown@claude-desktop.invalid`，絕不算成帳號自己的席位。在哪個資料夾執行要到開始前才決定（`engines/places.rs`），監控等到那時才認它的終端機：第二個資料夾的從不登記成席位的終端機，所以不等它的 hook 出聲、不會把席位的工作階段配給它，也不送它的資料夾名稱；它屬於清單上另一個席位時，工作階段照那個席位回報。
- **兩邊登入不同的帳號**：帳號的席位仍由上面的規則決定（Claude Code 的登入優先），每個工作階段則各算各的：事件行的 `desktop` 是帳號自己的席位，或不是桌面版的工作階段，就算帳號的；是清單上的另一個席位，`session.*` 與用量就以那個 email 回報，並在它有工作階段開著時列進 `present`；不在清單上的就完全不回報，那個 email 也不離開這台電腦。工作階段中途換了人（桌面版換帳號、在終端機接續），對原本的席位送 `session.ended`，再以新的身分開始。`v: 1` 的行沒說是誰，照同一個工作階段之前的行。`vm.*`、代理、外掛、到期提醒、方案與版本只跟帳號的席位：伺服器的事件、用量與心跳以 email 為準，一個帳號可以同時有兩個席位的事件，但一個 Linux 只有一個代理，裝不下兩個席位的。
- **只回報桌面版的對話**（擁有者 2026-12-02 決定；實作 `monitoring/run/desktops.rs`）：Claude Code 自己登入的 email 不在清單上、桌面版最後記錄的 email 在清單上時，`InstanceStatus.desktopMonitored` 為 `true`、`monitored` 不出現。
  - 回報：登入那個席位的桌面版對話的 `session.*`（含安全防護的拒絕）與用量（`cm` 在那些對話裡量到的），以席位的 email；開著至少一段這樣的對話時，席位列在 `present`（伺服器因此有 `client.online`／`client.offline`）。伺服器的合約以 email 為準，`present` 不要求有 `vm.*`，所以後端不用改。
  - 不回報：Claude Code 自己的工作階段（終端機、App 的對話、協作）與它的 email、`vm.*`、`reporting.*`、`claude.signed_out`、方案與版本（`~/.claude.json` 的方案與 `claude --version` 是另一個帳號的）。
  - 不算公司的帳號：不鎖代理、不裝接收端外掛、沒有到期提醒、複製限制照 `signedInAs`。`present` 帶出的公司代理與續期，因為沒有帳號登入那個席位而略過（後台會看到代理一直等待套用）。
  - 監控 hook 與 drop-in 照樣裝在 Linux 裡：Claude Code 的 hook 設定分不出桌面版與終端機，所以事件檔裡也有 Claude Code 自己工作階段的行，daemon 讀到就丟（`owners.rs`：沒有自己的席位時，行說是「自己的登入」就算不是任何人的）。被改動時照樣放回，只是不回報。
  - 桌面版換到另一個清單上的席位：hook 不動，每段對話照自己的 email。換到不在清單上的、席位移出清單、登出 Claude Manager、帳號刪除：結束回報中的工作階段（還在清單上才送），移除 hook（Linux 關著就記在 `cleanup.json`）。
  - Claude Code 之後登入清單上的 email：帳號變成那個席位的（〈哪些帳號〉），桌面版的工作階段先結束再以各自的身分開始，hook 留用、不重裝。反過來，原本是席位的帳號改登不在清單上的 email、桌面版仍在席位上：照舊送 `claude.signed_out`，hook 移除後重新裝上，之後只回報桌面版的對話。
  - 判斷用讀登入時一起讀到的桌面版 email（`SignedInAccount::desktop`，只在 Claude Code 有自己的登入時有值），只留在記憶體；狀態沒變時由迴圈每秒看一次。`state.json` 的 `desktops` 只記清單上的席位 email 與 hook 的狀態，和 `accounts` 分開：舊版 daemon 不認得它，不會把帳號當成席位而鎖代理。daemon 重新啟動後，還沒讀到 Linux 的登入之前照記著的算。
- **公司管理過的帳號的提醒**：帳號（`InstanceView.managed`）在桌面版開啟或開著、而 Linux 不在席位上（`monitored` 不是 `true`）時，帳號列下方提醒登入公司帳號：用終端機的 `/login`，或終端機沒有登入任何帳號時，在桌面版登入並開一段 Code 對話；附「打開終端機」。桌面版自己就在席位上時不提醒；登入已失效的帳號由它自己的提示處理。提醒可逐帳號關掉（`desktopSeatNoticeDismissed`，給已不屬於公司的帳號）。從未當過席位的帳號認不出來，不提醒。公司若在組織的 managed settings 加了要求外掛的檢查（例如 cm-report 的 `cm-loaded-check`），外掛裝好之前的對話會被它擋下。
- **聊天分頁不在回報範圍**：它在 claude.ai 的伺服器上執行，沒有 hook 也不載入 `cm`。用同一個席位時，額度數字仍會反映它用掉的部分。
- **限制**：
  - 席位由桌面版認出時，第一段 Code 對話已經開始，監控 hook 與 `cm` 才裝上，所以它不回報。Claude Code 2.1.334 實測（拋棄式 VM、離線）：工作階段開始時 `/etc/claude-code/managed-settings.d` 已經在的話，之後放進去的 drop-in 會在執行中生效；資料夾是後來才建立的就不會，要等下一段對話（或接續）。
  - 組織的 managed settings 設了 `allowManagedHooksOnly` 時，桌面版專用外掛的 hook 不執行（同一次實測），沒有紀錄可看。這時靠 Claude Code 抄進 `~/.claude.json` 的帳號認人（結果和以前相同，但桌面版開著時幾秒內就看到）；桌面版之後換帳號看不出來。組織自己啟用了 `cm` 時，`cm` 的行仍會說每段對話是誰的。
  - 只回報桌面版的對話時，daemon 當掉後進行中的對話沒有 `session.ended`，只有 `client.offline`。
  - 以長期權杖或 API 金鑰使用 Claude Code、又在桌面版換過帳號時，`~/.claude.json` 抄來的帳號照舊算數。
  - 桌面版登出沒有任何訊號：它最後記錄的帳號一直算到 Claude Code 登入，或桌面版換另一個帳號開 Code 對話。
  - 只登入桌面版時，席位方案可能是空的（Claude Code 抄的帳號只有 UUID 與 email）。
  - Claude Desktop 實際登入後會不會帶那些變數，Linux 版只確認到程式：官方套件 6.28899.6（arm64）的 `app.asar` 有 6 處 `CLAUDE_CODE_USER_EMAIL`，啟動 Claude Code 的地方在知道帳號、email 與組織時帶上三個變數；真的登入的 Linux 桌面版還沒實測。
- 未實測：Claude Desktop 自己的探測程序（用量探測、單次取樣）也是 Claude Code，可能多出很短的 `session.started`／`session.ended`；版本回報只讀 `~/.local/bin/claude`，Code 分頁自己下載的 CLI 版本不在後台。

## 傳送

- 同一時間只有一個 `POST /v1/monitoring/events`。有事件等著時每 10 秒送一次；有追蹤中的席位時，距上次送達超過 60 秒就算沒有事件也送（心跳）。`present` 是追蹤中的席位 email（每個一次，Linux 關著的也算），加上正有桌面版工作階段開著的另一個席位（〈桌面版〉）；有到期該送的席位方案時一起帶 `plans`（上面的〈席位方案〉）。這次登入還沒拿到清單之前不送。
- 每批從最舊的開始，最多 200 個事件、本文最多 64 KiB。
- 待送的事件最多 10 000 個（滿了丟最舊的），超過 7 天的丟掉（伺服器也不收）。
- `present` 最多 200 個、每個最多 320 bytes（伺服器的上限，超過整個請求會被拒）。
- 回應：成功就刪掉送出的事件（伺服器只丟掉單一格式不對的事件，計入 `dropped`）。`invalid_request`（`X-CM-Device` 不對、數量或大小超過上限、結構錯誤）或 `not_found` 是整個請求被拒，和事件本身無關：事件留著，10 秒後再試，之後每次等兩倍、最多 15 分鐘，log 只在開始被拒時記一次警告、恢復時記一次；其他（連不上、逾時、`rate_limited`、伺服器錯誤）留著，10 秒後再試。
- **離線**：事件留在 `state.json`，恢復後依序補送；伺服器 3 分鐘沒收到心跳就產生 `client.offline`。
- **重新啟動**：daemon 停止時，等帳號都停了再回報一次（Linux 停止、工作階段結束）並存檔，最多等 5 秒；這時帳號已不在執行中的清單裡，但席位照樣留在 `state.json`。下次啟動、仍是同一次登入時載入 `state.json` 繼續送（Linux 還沒開也照樣在 `present` 裡）。上一個 daemon 當掉時，記錄為開著的 Linux 回報 `vm.failed`。
- **登出 Claude Manager**：一切停止，`state.json` 刪除，還沒送出的事件不再送；hook 依上一節移除。
- **426**（`update_required`）：當作暫時失敗，事件留著、清單照用、繼續重試；更新後仍在 7 天內的事件照樣送出。這段期間帳號本來就不能啟動（`docs/membership.md`）。

## 公司管理的代理

使用者的決定（2026-11-17）：公司在後台的郵箱清單上替換郵箱背後那個帳號的代理（SOCKS5 欄位，或 App 也接受的分享連結／Xray outbound JSON），App 在一次心跳內套用；代理是否「公司管理」只由監控決定。後端的合約見後端 repo 的 `docs/api.md`。

### 哪些帳號、一旦如此就一直如此

- 帳號一開始被監控（上面的「哪些帳號」）就變成公司管理，不必等公司替換。標記存在資料庫的 `company_proxies`（`docs/data-model.md`），**監控停止後照樣保留**（席位移出清單、關掉監控、Linux 換登、登出 Claude Manager 都一樣），直到使用者刪除帳號。
- 那一刻帳號若用著使用者自己看得到的代理，帳號改用它自己的**隱藏副本**（位址、帳密或 Xray 節點複製進 `hidden-proxy:<新 id>`，列只有佔位位址與中性名稱）；使用者原本的代理留在清單上，其他帳號照用。複製失敗（例如鑰匙圈）時帳號仍先鎖定，1 分鐘後再試。沒有代理的帳號維持沒有，直到公司設定（沒有代理照舊無法啟動，`proxy_not_set`）。
- 公司管理的帳號：介面、`InstanceView`（`proxyHidden`、`managed` 都是 `true`）、膠囊、設定、代理清單、CLI 都不顯示代理的名稱、位址或出口 IP，只有位置、延遲與狀態；換代理、清除代理、修正出口位置都回 `proxy_managed`（daemon 檢查，資料庫的 trigger 也擋）；設定備份不含它，還原碰到它整份回 `proxy_managed`；匯出的帳號副本把代理標為 `hidden`，在別台電腦匯入時照樣隱藏。
- 匯入帳號副本（手動或公司交付）不再自己隱藏代理；以前隱藏的代理維持隱藏。舊的交付替換（`GET /v1/managed-accounts` 的 `proxy`／`proxyLink`）這個版本不再讀也不套用。

### 替換

- `POST /v1/monitoring/events` 的回應多了 `proxies`：`[{email, revision, proxy: {host, port, username|null, password|null} | null, proxyLink: string | null}]`，`present` 裡、郵箱啟用中且綁定這位使用者、版本比這位使用者回報過的新的席位各一筆，依 email 排序，`proxy` 與 `proxyLink` 恰好一個有值。伺服器只對 `X-CM-App-Version` 0.1.32 以上的 App 帶這個欄位（沒有就是 `[]`）；同一位使用者的多台電腦都回報這個席位時，回報前每台都可能拿到，各自套用無妨。
- 回應的位元組讀完就清除；`proxies` 跟計數分開讀，壞掉的 `proxies`（或其中一筆）不影響事件送達。最多 200 筆，`email` 去頭尾空白、轉小寫、最多 320 bytes，`revision` 1 到 2⁶³−1；不合格的那筆略過。`proxyLink` 由 `cm-proxy-link` 解析，規則同使用者貼上的連結（`docs/proxies.md`）。
- 每個 Linux 登入那個席位的帳號（`state.json` 記的席位，Linux 關著的也算）都套用：寫進帳號的隱藏代理（沒有就建立一個，取代它用著的代理），走一般的代理變更，執行中的帳號立刻切換。全部成功後 `POST /v1/monitoring/proxy-applied {email, revision}`（`{}`；伺服器重複收到也無妨）。
- 已套用的版本與席位（席位存 SHA-256，不存 email）和代理在同一個交易寫進 `company_proxies`：daemon 重新啟動後，或回報沒送到而伺服器再給一次同一個版本時，只再回報、不再套用。同一個席位一次只套用一個版本。
- 讀不懂或不能用的代理從不套用也不回報；每個版本只記一次警告，只寫帳號 id、版本與問題種類（例如 `unsupported_scheme`），不寫內容。套用失敗時不回報，下一次心跳伺服器再給，重試。回報只在收到那一筆之後送，不另外排隊重送：回 404（郵箱停用或不屬於這位使用者）時只記一行就放下，連不上時等伺服器下一次再給。
- log、錯誤與介面都不出現代理的位址、帳密、UUID、SNI 等（錯誤以中性名稱 `managed-…` 稱呼它，`docs/proxies.md`〈保證〉）。

## 到期提醒

使用者的決定（2026-11-18）：公司在後台替郵箱設到期日，到期前幾天（預設 3 天）起，用這個席位的帳號跑著時，App 每隔一段時間（預設 30 分鐘，後台可改）跳一次提醒請使用者聯絡公司財務續期；可以關，但不能永久關掉；到期後照樣提醒（改成「已到期」的說法），從不擋住使用。

- `POST /v1/monitoring/events` 的回應多了 `renewals?: [{email, expiresAt, expired, daysLeft}]` 與 `reminder?: {intervalMinutes, title, body, expiredTitle, expiredBody}`：`present` 裡、綁定這位使用者、在提前天數內到期或已到期的席位各一筆；文字已依 `Accept-Language` 選好語言，`{email}`、`{date}`、`{days}` 留給 App 填。伺服器只對 0.1.35 以上的 App 帶，沒有要提醒的就整個不帶。天數由伺服器算，這台電腦的時鐘不參與。
- daemon 每次收到成功的回應，就以它為準更新這次 `present` 裡每個席位：有列就記下，沒列就是已續期、刪掉（舊版伺服器也算沒列）。`renewals` 讀不懂（不是陣列、超過 200 筆）時什麼都不改；單一筆不合格（email 空的或超過 320 bytes、時間讀不懂、天數超過 ±36 500）就略過那筆。`intervalMinutes` 限制在 5 到 1440（沒有或讀不懂用 30）；文字去掉換行以外的控制字元，標題最多 200 字、內文最多 2000 字，空的當作沒有。
- 記錄隨 `state.json` 保存，daemon 重新啟動、伺服器連不上時照樣顯示；不再追蹤的席位、登出 Claude Manager 時一併刪除。
- 席位對到的每個帳號在 `InstanceStatus.renewal` 顯示 `{email, expiresAt, expired, daysLeft, intervalMinutes, title?, body?}`（`title`／`body` 依 `expired` 取對應的那組，沒有時 App 用自己的說法），Linux 關著也保留；變化時送 `instance.status`。
- **終端機裡的 Claude Code**（2026-11-18 的決定，0.1.36 起）：從終端機進帳號的人（`claudeN`、`cm claude`、SSH 後執行 `claude`）看不到 App 的對話框，所以由 Linux 裡的聊天外掛 `cm`（`apps/desktop/guest/claude-gui/plugin/hooks/renewal.tsx`）在 Claude Code 裡提醒。
  - 檔案：daemon 把帳號的 `InstanceStatus.renewal` 寫成使用者的 `~/.local/state/claude-manager/renewal.json`（`helper.py renewal`，以使用者身分、0600、先寫暫存檔再 `rename`、不跟隨連結），內容 `{v: 1, email, expiresAt, expired, daysLeft, intervalMinutes, title, body, language}`：`title`／`body` 是公司的文字（沒有時 `null`，外掛用 App 的說法），`language` 是 App 的介面語言（`en`、`zh-TW`、`zh-CN`、`ja`，給外掛自己的說法與日期格式用）。不含任何機密。
  - 什麼時候寫：只對被監控、Linux 執行中的帳號；每次 Linux 開好寫一次（磁碟留著上次的檔案，可能已過期），之後 `renewal` 一變就寫，沒有提醒時刪掉檔案。失敗時 1 分鐘後再試。Linux 關著時不動，下次開好再寫。不再監控時，移除 hook 的 `clear` 一併刪掉檔案；沒被監控過的帳號從不碰。
  - 外掛：只在被監控的席位（`cm` 找到 root 的標記）、互動的工作階段讀檔：工作階段開始時一次，之後跟著每分鐘看一次標記時再讀。有提醒時，提示詞上方有一條關不掉的提醒列（使用者只能用 Claude Code 自己的 `[-]` 收合），第一行是標題（快到期黃色、已到期紅色，粗體），第二行是內文；`{email}`、`{date}`（介面語言的日期格式）、`{days}`（不小於 0）一次填好。另外每 `intervalMinutes`（5 到 1440，預設 30）跳一次 toast（標題：內文，顯示 15 秒）：工作階段開始或提醒出現時立刻跳，提醒消失後再出現也立刻跳。連著 App 對話分頁的工作階段（有 bridge）不跳 toast，App 自己有對話框；提醒列照樣在。檔案消失（已續期）後一分鐘內提醒列跟著消失。`claude -p` 等非互動執行完全不讀也不顯示。讀不到、解析失敗或畫不出來都安靜略過，不影響工作階段。
- **App**：只在主視窗。帳號在執行中又有 `renewal` 時提醒：帳號一進入執行中、或執行中才出現 `renewal`，立刻跳出（之前關過也一樣）；關掉（按「我知道了」或 Esc）後，那個席位等 `intervalMinutes` 再跳。好幾個帳號合在同一個對話框（已到期的在前，各自附上公司的說明）。另一個對話框開著時等它關了才出現，不取代也不關掉它；`renewal` 消失（已續期）或帳號停止時跟著消失。延後的時間只記在記憶體，App 重新開啟會再提醒一次。`{date}` 用介面語言的日期格式。

## 帳號副本

使用者的決定（2026-11-18）：Linux 登入郵箱清單上 Claude 帳號的帳號是「席位」。沒有被公司列入白名單的使用者，不能匯出席位的帳號副本，也不能匯入裝著席位的 `.cmaccount` 副本；公司的雲端交付不受影響。白名單是後台使用者頁的開關，預設關閉。實作：`crates/cm-daemon/src/seat_copies.rs`（共用的判斷）、`monitoring/run/copies.rs`（迴圈的那一側）、`account_archive/`（匯出、匯入、檢視），以及隔離 worker 的 `crates/cm-instance/src/archive_export/worker.rs`。

- **清單**：`GET /v1/monitoring` 的回應多了 `restricted: string[]`：這位使用者不能複製的每個郵箱的雜湊（監控開或關都算），和 `hashes` 同一個鹽、同一種算法；白名單上的使用者是 `[]`。和 `hashes` 不同，它依呼叫者而定。
  - 和清單的其他部分分開讀：不是陣列、超過 100 000 個、或有一個不是 64 個 hex 時，只有這個欄位不算（記一行 log，不含 email），監控與外掛照常用清單的其他部分，`restricted` 沿用上一份。
  - 上一份存在資料庫的 `copy_restrictions`（鹽與雜湊，`docs/data-model.md`），不隨登入：登出 Claude Manager、登出後重新啟動 daemon、伺服器回 404（沒有清單）或連不上時都照用，直到一份新的、讀得懂的清單取代它；新登入的使用者的清單一到就取代。
  - 這台電腦從沒拿到過清單時什麼都不限制；舊版伺服器的清單不帶這個欄位時也是（取代上一份，視為沒有受限的席位）。
- **最後看到的登入**：Linux 讀到的每一次登入（開機後、設定完成後、Claude 登入網址開啟後、Claude 工作階段結束後，`runtime/real/mod.rs` 的 `refresh_signed_in`）由帳號的 actor 直接交給 `seat_copies.rs`。讀到沒人登入（例如 `claude /logout` 之後）時忘掉這個帳號上次的登入，匯出的事先檢查不再把它當成席位（匯出時 worker 照樣讀磁碟判斷）。每個帳號上次的登入（正規化）也隨 `state.json` 保存，所以 daemon 重新啟動後、Linux 關著時，仍知道它不能匯出；只存在這台電腦，依舊不離開。
- **狀態**：`InstanceStatus.copyRestricted`：帳號的 Linux 登入（或上次看到登入）受限的席位；`InstanceStatus.copyBlocked`：帳號是從檔案匯入、被擋下的副本，不能在這裡啟動（`docs/protocol.md`）。
- **匯出**（`account.archive.create`）：
  - 先看 `copyRestricted` 與即時的 `signedInAs`，受限就以 `account_copy_restricted` 拒絕，什麼都還沒做。
  - 有 Linux 磁碟時，隔離 worker 在複製任何東西前，先以唯讀掛上來源的 Linux 檔案系統，照 `account.rs` 讀 `~/.claude.json` 的方式只讀 `oauthAccount.emailAddress`（不跟隨連結、最多 32 MiB，讀不到就當沒登入），交給 daemon 判斷；受限就停掉 worker、清掉工作區，回 `account_copy_restricted`，和取消一樣不留下檔案。
  - 允許的副本把 worker 讀到的 email（正規化）記在帳號紀錄裡的 `claudeEmail`（`account_archive/README.md`〈Claude 登入〉）。
- **匯入與檢視**（`account.archive.import`、`account.archive.inspect`）：
  - 副本記著的 `claudeEmail` 只能用來提早拒絕：受限而且清單已知時，密碼解開 manifest 後立刻以 `account_copy_restricted` 拒絕，不再讀、不解開任何檔案；檢視也一樣，所以匯入的視窗在輸入密碼這一步就能說明原因。它從不放行或解除任何東西（manifest 使用者解得開，也能改寫）。
  - 其他從檔案匯入的副本一律照常匯入，並在同一個交易記下「監看中」（`copy_checks` 的 `watching`，`docs/data-model.md`），帳號存在多久就記多久，從不清掉；`email` 先是副本記著的（沒有就空著），之後每次讀到登入就換成讀到的。
- **監看與擋下**：
  - 監看中的帳號每次讀到登入，或每次新的清單到達（用上次讀到的 email），只要那個 email 受限就擋下：先在記憶體標記（所有啟動路徑共用的 `Auth::permit` 立刻回 `account_copy_restricted`），再存成 `blocked`，然後和登出時一樣送 `access_ended` 通知（`reason` 是 `account_copy_restricted`）、停止帳號。不刪除任何東西。
  - 例如副本登入的是個人帳號、匯入時不受限，但帳號 Linux 裡的 Google Chrome 還留著席位的 claude.ai 登入：之後在 Linux 裡 `claude /login` 登入席位，下一次讀到登入就擋下。
  - 已擋下的帳號不能啟動，重新啟動 daemon 後也一樣。Linux 再說什麼都不會解除；只有清單已知、而且擋下它的 email 不再受限（例如使用者被加入白名單）時，才回到監看中，之後照樣再被擋下。清單不明時什麼都不解除。
  - 公司的雲端交付（`crates/cm-daemon/src/delivery/`）以 `ImportOrigin::Delivery` 匯入，不檢查、不記錄。
  - **桌面版的登入**：2026-12-02 起，Claude Code 沒有自己的登入、桌面版記錄過帳號時，那個帳號就是 `signedInAs`，匯出的事先檢查與匯入後的監看照它判斷；匯出的 worker 仍只讀磁碟上 `~/.claude.json` 的帳號（Claude Code 抄進去的也算）。副本照樣帶著桌面版鑰匙圈的密碼，不論登入的是誰、從檔案或公司交付匯入都帶（擁有者 2026-11-26 決定，`account_archive/README.md`〈Claude Desktop sign-in〉）。桌面版只看得到 Code 分頁記錄過的帳號：終端機登入別的帳號、或只用過聊天分頁時，桌面版裡席位的登入仍能隨副本帶走。這是接受的限制。
  - **限制**：0.1.38 以前匯入的帳號沒有 `copy_checks` 的紀錄，不受監看，也不補記；這是接受的限制。在 Linux 裡改寫 `~/.claude.json` 冒充別的 email 不在處理範圍內（只用 CLI 的公開介面做不到）。沒有帳號伺服器的開發版本不執行監控迴圈，擋下只在記憶體生效，不存檔也不停止帳號。

## 接收端外掛

席位提供者可以要求在被監控帳號的 Linux 裡以 root 安裝自己的外掛；格式、下發與安裝見 `docs/receiver-plugins.md`。狀態在 `InstanceStatus.receiverPlugins`（`docs/protocol.md`），App 列在下一節的說明裡。

## App 的提示

`InstanceStatus.desktopMonitored` 為 `true` 的帳號（只回報桌面版的對話）：同樣的位置是「桌面版納管」標籤，圖示是桌面版的；說明寫明桌面版登入了團隊席位、Claude Code 登入的是別的帳號、不歸提供方管理，只列工作與工作類型、安全防護的拒絕、資料夾名稱、用量，並寫明不回報 Claude Code 自己的會話、Chat 分頁與沙箱開關機。側邊欄的小標記相同，列的無障礙名稱帶上「只回報桌面版的對話」。

`InstanceStatus.monitored` 為 `true` 的帳號：帳號頁的標題列與帳號列表的那一列有「團隊納管」標籤（窄的時候只剩圖示），側邊欄的帳號列有一個小標記（列的無障礙名稱也帶上「團隊納管帳號」）。按標籤（滑鼠或鍵盤）打開說明：帳號的 Claude 由提供方管理；會回報 Linux 開機與關機、Claude 工作階段是否在工作與工作類型、Claude 安全防護拒絕請求的時間與類別，以及 Claude 自動換用其他模型的時間（不含請求的內容）、專案資料夾名稱、Claude 用量（5 小時與 7 天額度、請求數、估算金額）、Claude 訂閱方案（方案名稱、席位類型、計費方式）、Claude Code 與 Claude Manager 的版本；不回報對話、提示詞、程式碼、檔案名稱與內容；最後一行說桌面版要用這個帳號登入、只回報 Code 分頁，不含 Chat 分頁。帳號也有 Codex 時，兩種說明都多一行：Claude Manager 不會回報 Codex 的會話與用量。帳號選單的「開啟桌面版」在這種帳號下多一行「請用這個帳號登入」；公司管理過、但 Linux 現在不在席位上的帳號開桌面版時，帳號列提醒終端機要登入同一個公司帳號（上面的〈桌面版〉）。四種介面語言都有。

有接收端外掛時，說明的最後列出每個外掛的名稱與狀態（安裝中、移除中有小的轉圈），並說明它們由提供方安排安裝、在 Linux 裡有完整權限；沒有外掛就不顯示這一段。有外掛失敗時，標籤變成琥珀色（不是紅色），標籤的名稱與提示帶上「N 個外掛出了問題」；失敗的外掛下面顯示 `detail`（可捲動、可選取、可複製）。

## 測試

| 指令 | 內容 |
|---|---|
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test desktop_seat` | 經 daemon、對假伺服器、帳號在模擬 hypervisor：只登入桌面版的席位在桌面版開著時認出、裝 hook、回報，換到不在清單上的帳號就送 `claude.signed_out` 並移除，關掉後不再詢問 Linux；Claude Code 自己的登入優先，登出後才是桌面版的；兩邊不同時事件、用量與 `present` 各算各的，不在清單上的那個人的工作階段與用量完全不送；安全防護的拒絕也算工作階段自己的席位，只回報桌面版的帳號只送桌面版的；Claude Code 登入的不在清單上時只回報桌面版的對話：沒有 `vm.*`、方案、版本，公司的代理與續期不套用，換席位、離開席位、移出清單（Linux 開著與關著）、Claude Code 登入席位與離開、daemon 重新啟動、登出 |
| `cargo test -p cm-instance --lib -- desktop::account account::` | 需要 Mac 上的 `python3`：桌面版的 hook 真的執行（只寫 email 與時間、0600、不跟隨連結、不是桌面版或沒有 email 就不寫、什麼都不印），watcher 只在帳號可能變時出聲；誰的登入算數的每一種組合，沒有紀錄時腳本印的和以前逐位元組相同 |
| `cargo test -p cm-instance --lib monitor_hooks::` | 需要 Mac 上的 `python3`：managed settings 只有 hook、啟用 `cm` 與 `parentSettingsBehavior: "merge"`、檔案以內容辨認、上一版的檔案算過期不算改動、事件行與 follower 輸出的檢查；`cm` 的拒絕行（類別不合格只丟掉類別、說明或多的欄位整行不用、行說的是誰的工作階段）；hook 只留事件、工作階段、資料夾名稱、種類與時間，略過不回報的事件，家目錄與奇怪的資料夾名稱，過大的事件，出錯時安靜結束；follower 的位置、清空、截斷與替換；新的 follower 接手後舊的停下、不清空沒讀的行，`clear` 讓 follower 停下；不是 helper 寫的檔案算 unsafe；`status` 回報外掛目錄的雜湊（不存在、權限不對、是連結時為 `null`），與 Rust 算出的這個版本的雜湊相同；`bridge.py` 寫的目錄也算這個版本的 |
| `cargo test -p cm-guest --test server` | 包含：以 `run_with_input_ended_on_drop` 執行的指令，future 被丟掉時在 guest 裡收到 SIGKILL |
| `cargo test -p cm-daemon --features fake --lib -- monitoring:: auth::sealed::` | 雜湊與清單檢查、事件格式、資料夾名稱的清理、批次大小與 `present` 上限、待送上限與過期、保存格式、同一帳號的事件時間嚴格遞增（同一毫秒逐次加 1 ms、重新啟動後仍成立）、Linux 開機與停止／失敗時的事件順序、工作階段的狀態與中斷、拒絕與疑似拒絕每次都送且不改變狀態（hook 寫過的工作階段也算、不認識的工作階段先開始、已結束的晚到不算、同一毫秒照順序）、`category` 只在 `session.refused` 的 JSON 裡、接續的工作階段重新開始、終端機只拿在它的資料夾開始的工作階段（worktree 暫定）、不是它的工作階段不因它關閉而結束、久無消息與超過上限的工作階段、上一版的 hook 檔案不算改動、只有外掛目錄過期時安靜地重裝一次（寫不進去也只試一次，下次開機再試）、改過的 hook 照舊回報中斷、被拒的請求保留事件並逐次拉長間隔、封印只對自己的用途標記與金鑰打得開；以及行程內假伺服器的 `/v1/monitoring*`（`auth::fake::tests::monitoring`：照真伺服器的規則，單一壞事件只丟它自己、結構錯誤／`X-CM-Device` 不對／超過上限整個拒收、同一 id 只存一次；雜湊由假伺服器與 daemon 各自計算） |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test monitoring`（`TMPDIR` 要短） | 經 daemon、對假伺服器、帳號在 cm-instance 的模擬 hypervisor（它的 Linux 模擬 hook 的檔案與事件檔）：清單上的席位回報 Linux 與工作階段並送心跳；不在清單上的 email 不離開這台電腦、Linux 不動；席位移出清單後停止回報並移除 hook；在 Linux 裡刪掉的 hook 會放回並回報中斷；hook 與設定是這個版本的、只有外掛目錄是舊版的，開機後更新一次、不回報中斷；Linux 換登別的 Claude 帳號或登出時結束回報；換登另一個清單上的 email 時，舊 hook 移除完才檢查、安裝新的，新席位照常回報、沒有中斷（多執行緒，順序不固定時也成立）；被拒的請求之後事件仍送達；`cm` 的拒絕行在 hook 的行旁邊照樣每次回報、只帶類別；不認得拒絕的舊伺服器只被拒一次，其他事件照收 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test monitoring_real -- --ignored --nocapture`（`CM_TEST_*` 設定見檔頭） | 端到端：daemon（帳號在模擬 hypervisor，每個帳號一個自己的 Linux）對本機真正的後端（`CMB_MONITOR_ALLOW_LOCAL_RECEIVERS=true`），後端推給測試裡的接收端。以 owner 管理員重建 `seat@example.com` 與接收端（所以只能指向有自己資料庫的開發伺服器）、經 Mailpit 註冊兩個使用者。席位的 `vm.*`／`session.*` 依序存下、全部推送一次（簽章正確、由舊到新），郵箱綁定第一個使用者；登入 `other@example.com` 的帳號 `monitored` 為 `false`、Linux 裡沒有任何 hook 操作，管理 API、推送與資料庫每張表（含它的雜湊）都沒有它；第二個使用者的回報被丟掉、`conflicts` 增加；解除綁定產生 `client.offline`，第二個使用者的心跳接著綁定並產生 `client.online` |
| `cargo test -p cm-store company` | `company_proxies`：舊資料庫升級後沒有公司管理的帳號；標記後換代理或清除代理被 trigger 擋下；使用者的可見代理複製成只屬於這個帳號的隱藏副本，原本的留給其他帳號；版本按席位記錄，替換時代理 id 不變、沒有隱藏代理的帳號接上新的；不合格的席位與版本整筆不寫 |
| `cargo test -p cm-daemon --features fake --lib -- monitoring::offers auth::fake::tests::mailbox_proxies company_proxy` | 回應裡 `proxies` 的讀法（SOCKS5、分享連結、問題種類不帶內容、不合格的略過、壞掉不影響其他）、回報的格式；假伺服器：郵箱屬於第一個回報它的使用者、回報前一直給、舊版 App 拿到舊的回應、回報的欄位檢查 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test company_proxy` | 經 daemon、對假伺服器：席位上清單後帳號立刻改用使用者代理的隱藏副本並鎖定（使用者的代理仍在清單、另一個帳號照用）；公司設 SOCKS5，一次心跳內套用並回報，執行中的帳號立刻改走新代理；讀不懂的連結不套用、不回報、只記一次；VLESS 連結寫進隱藏代理；重新啟動後伺服器再給同一個版本只回報不套用（Linux 關著也在 `present`）；監控停止後仍是公司管理；介面與 log 都不出現代理的位址、帳密或節點 |
| `cargo test -p cm-daemon --features fake --lib -- monitoring::renewals monitoring::saved auth::fake::tests::mailbox_renewals` | 回應裡 `renewals`／`reminder` 的讀法（沒有就是都已續期、讀不懂就不改、不合格的那筆略過、間隔與文字的上限）；只更新這次 `present` 的席位、不再追蹤的席位刪除、保存後讀回；假伺服器只對 0.1.35 以上帶、提前天數內與已到期 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test mailbox_renewal` | 經 daemon、對假伺服器：席位要續期時只有登入它的帳號在 `InstanceStatus.renewal` 顯示（公司的文字、到期後換成已到期的那組）；重新啟動、伺服器連不上時照樣顯示；伺服器不再列出後消失 |
| `cargo test -p cm-instance --lib monitor_hooks::renewal_tests` | 需要 Mac 上的 `python3`：`helper.py renewal` 寫出只有使用者能讀的檔案、沒有輸入時刪除、只收 64 KiB 以內的 JSON 物件、不跟隨連結、`clear` 一併刪除 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test renewal_reminder` | 經 daemon、對假伺服器：Linux 開好就刪掉留下的舊檔案；要續期時寫入狀態的內容、到期後改寫、續期後刪除；Linux 關著時不寫，下次開好才寫；不再監控後檔案隨 hook 移除，之後不再碰這個帳號 |
| `claude plugin test guest/claude-gui/plugin`（在 `apps/desktop`，`tests/renewal.test.ts`） | 提醒列在 terminal 與 desktop 都畫得出來、開始時跳 toast；每 `intervalMinutes` 才再跳；檔案消失後一分鐘內提醒列消失、再出現立刻跳；已到期換顏色與說法、沒有公司文字時用介面語言的說法；佔位字一次填好；連著 App 對話分頁時有提醒列但不跳；`-p` 不讀也不顯示；不是被監控的席位從不讀檔；壞掉的檔案安靜略過 |
| `pnpm test mailboxRenewal ArchiveProgress`（在 `apps/desktop`） | 提醒：帳號進入執行中或執行中出現 `renewal` 時跳出、關掉後隔 `intervalMinutes` 再跳、重新進入執行中立刻再跳、等其他對話框關了才出現、好幾個帳號合在一起、`renewal` 消失就收起、填入 `{email}`／`{date}`／`{days}` 與沒有公司文字時的說法；匯出進度的步驟清單從頭保留最多步驟與一條進度列的高度，「取消匯出」不會移動 |
| `cargo test -p cm-instance --lib account::` | 需要 Mac 上的 `python3`：腳本只印 email 與三個方案欄位；舊的 `~/.claude.json`（沒有方案）、不是字串的值、過長的值（不會連帶讓 email 讀不到）、壞掉的檔案；去掉隱形字元、空的當作沒有、伺服器的長度上限 |
| `cargo test -p cm-daemon --features fake --lib -- monitoring::plans monitoring::event auth::fake::tests::seat_plans` | 方案第一次送、變了再送、Linux 開著每 10 分鐘再送、Linux 關著只送變化、CLI 沒寫方案就不送、不再追蹤的席位重新開始；每一項的格式（沒有的值省略）、只放 `present` 裡的席位且不超過它、本文仍在 64 KiB 內；假伺服器照後端規則：數量超過 `present` 或不是陣列整個拒收、不合格的項目單獨略過、只收綁定給呼叫者的席位、每一項取代整個方案 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test seat_plan` | 經 daemon、對假伺服器：席位的方案只送一次、不隨每次心跳送，Linux 重新開機讀到新方案再送；只送字串值；帳號狀態不含方案；CLI 沒寫方案時從不帶 `plans` |
| `cargo test -p cm-daemon --features fake --lib -- seat_copies account_archive::copy_tests monitoring::list monitoring::saved auth::fake::tests::monitoring` | 清單沒說之前什麼都不限制、白名單是空的；讀到沒人登入就忘掉上次的登入，這次執行讀到的優先於 `state.json` 記的；監看中的副本一讀到受限的席位就擋下（存檔前就拒絕啟動），Linux 再說什麼都不解除，清單不再限制才回到監看中、之後的清單照樣再擋；沒人登入的監看帳號不因清單被擋；副本記著的 email 只會擋下；清單不明時什麼都不變；保存的清單啟動時就套用、換了新的才存；`restricted` 的讀法與上限（監控關掉的郵箱也算），壞掉或太長只丟掉這個欄位、清單其他部分照用，舊版伺服器不帶時不限制、404 時沿用；`claudeEmail` 在帳號紀錄裡、舊版 App 讀得懂、怪的值當作沒有；受限的副本在解開任何檔案前被拒；假伺服器的 `restricted` 依呼叫者而定、白名單是 `[]`、舊版伺服器不帶 |
| `cargo test -p cm-store copy_checks`、`cargo test -p cm-instance --lib archive_export::worker` | `copy_checks` 只有 `watching`／`blocked`、隨帳號刪除、沒有清除的方法、已擋下必須有 email，在已監看的帳號上再匯入保留原本的狀態，停在 0045 的資料庫升級後 `pending` 變成 `watching`；`copy_restrictions` 保存與取代清單、拒絕不合格的鹽與雜湊、壞掉時讀取失敗；worker 只信完整的 identify 回答、只讀 email、不跟隨連結（檔案或資料夾）、`identify` 只能是 `true` |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test seat_copy` | 經 daemon、對假伺服器、帳號在模擬 hypervisor：登入受限席位的帳號匯出被拒、什麼都沒寫，離線重新啟動後仍被拒，加入白名單後解除；Linux 登出 Claude 後不再被當成席位，重新啟動後也是；清單變成 404、登出 Claude Manager、登出後重新啟動，上一份清單照用，另一位白名單使用者登入後立刻取代；舊副本第一次開機看到受限席位時被停止（`access_ended`）、不能再啟動，重新啟動後仍擋著，加入白名單後解除並能啟動；記著個人帳號的副本照樣監看，之後登入席位時被停止，白名單解除後能啟動、白名單取消後再被擋下；記著受限席位的副本在檢視與匯入時被拒，沒記的照常匯入，同一份交付照常匯入不擋 |
| `cargo test -p cm-daemon --features fake --lib -- monitoring::versions monitoring::event auth::fake::tests::claude_versions` | 版本第一次送、變了再送、Linux 開著每 10 分鐘再送、Linux 關著只送變化、沒有或不合格的版本不送（伺服器的格式與 48 字元上限）、不再追蹤的席位重新開始；每一項剛好 `{email, version}`、只放 `present` 裡的席位且不超過它、本文仍在 64 KiB 內；假伺服器照後端規則：數量超過 `present` 整個拒收、多一個欄位或不合格的版本單獨略過、只收 `present` 裡綁定給呼叫者的席位 |
| `TMPDIR=/tmp/cmt cargo test -p cm-daemon --features fake --test claude_version` | 經 daemon、對假伺服器：`claude --version` 的版本只送一次、不隨每次心跳送，Linux 重新開機讀到新版本再送；不合格的版本從不送，請求也不帶 `claude` |
| `claude plugin test guest/claude-gui/plugin`（在 `apps/desktop`，`tests/monitor.test.ts`、`tests/journal.test.ts`） | 被拒的一輪（主迴圈與子代理）只寫類別、從不寫說明，主回合照舊有 `Stop`；不合格的類別寫成 `null`；只有 `source: 'auto'` 的換模型才寫；沒有監控記號或拿不到時鐘時什麼都不寫，事件照原樣傳下去 |
| `pnpm test MonitoredBadge`（在 `apps/desktop`） | 只在被監控的帳號顯示；鍵盤可打開，說明回報（含安全防護的拒絕、用量與訂閱方案）與不回報的內容；列出接收端外掛與各自的狀態，失敗的詳細資訊可用鍵盤捲動、可複製；只有外掛失敗時標籤才變琥珀色，沒有外掛時不多顯示任何東西；跟著介面語言；側邊欄列的名稱帶上它 |

模擬執行環境（`CM_RUNTIME=fake`）的帳號沒有 Linux 檔案，裝不了 hook：只回報 `vm.*`，開了 `claude` 終端機 60 秒後也會回報 `reporting.interrupted`。

## 已知限制

- Linux 裡有免密碼 sudo：在 Linux 裡的人可以改掉或移除 hook 的檔案。daemon 最多 5 分鐘內發現並放回、送 `reporting.interrupted`，但不能阻止，這段期間的狀態也不會回報。
- 組織若從 Claude 的後台推送 server-managed settings，Claude Code 預設只用那一份，不讀檔案層的 managed settings，hook 就不會執行；這會表現為 `reporting.interrupted`。
- 事件檔屬於使用者，Linux 裡的人可以寫入格式正確的假行；daemon 只檢查格式。
- 安全防護的拒絕只有 `cm` 看得到：沒有載入 `cm`（例如組織的託管設定沒有啟用它），或上層外掛把 `turn.complete`／`PostModelSwitch` 改掉或不往下傳時，不會回報。「疑似」也包括和拒絕無關的自動換模型。這條路徑只以測試驗證，沒有實際觸發過拒絕。
- 「hook 沒出聲」只對 Claude Manager 開的 `claude` 終端機（`claudeN`、App）檢查；在 `cm shell` 或 SSH 裡自己執行的 `claude` 一樣會被 hook 回報，但 hook 沒出聲時不會發現。
- 離線超過 7 天或累積超過 10 000 個事件時，較舊的事件會遺失（伺服器一直拒收請求時也一樣）。席位從清單移除或登出 Claude Manager 時，還沒送出的事件不再送。
- 終端機和工作階段只能靠 hook 回報的資料夾名稱與開始的時間對應：從 shell 開的 `claude` 剛好在 Claude Manager 終端機啟動的那幾秒內、在別的資料夾開始時，可能暫時被當成那個終端機的（同資料夾的工作階段一開始就改正）。
- daemon 異常結束時，state.json 最多少了最後 5 秒的變化。
- daemon 當掉時 Linux 一起停止（`docs/architecture.md`），下次啟動才回報 `vm.failed`，時間是回報當下，不是當掉的時間。
