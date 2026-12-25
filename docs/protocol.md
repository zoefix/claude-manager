# IPC 協定

`cm-daemon` 與所有用戶端（`cm`、`claudeN`、`codexN`、App）之間的通訊規格。型別定義在 `crates/cm-proto`；這份文件說明它們在線路上的樣子與使用規則。

## 傳輸

- macOS 走 Unix socket：`<資料根目錄>/run/cm.sock`，權限 0600，所在的 `run/` 資料夾為 0700。
  - 路徑必須短於 104 bytes（macOS 的 `sun_path` 限制），太長時 daemon 與用戶端都會直接報錯。
- Windows 走具名管道，由 daemon 建立（`crates/cm-platform/src/ipc/windows.rs`、`crates/cm-platform/src/windows/named_pipe.rs`）：
  - 名稱是 `\\.\pipe\claude-manager-<雜湊>`：把這位使用者的 SID（文字形式）和 `<資料根目錄>\run\cm.sock` 的完整路徑（UTF-16LE）接在一起算 SHA-256，寫成 64 個十六進位字。用戶端照同一條規則算出名稱。磁碟上沒有 `cm.sock` 這個檔案，也沒有上面的長度限制。
  - 只有這位使用者開得到：擁有者、群組與 DACL 都只寫這位使用者，並拒絕經網路來的連線。
  - daemon 只在名稱沒有人用時建得成（`FILE_FLAG_FIRST_PIPE_INSTANCE`），不會接在別人的管道後面；每接一條連線就先建好下一個實例，名稱不會空出來讓別人占走。
  - 所有實例剛好都有人在用時，用戶端得到 `ERROR_PIPE_BUSY`（231），稍後再試。
- 兩端都在送出任何訊息之前核對對方是不是同一位使用者，不是就立刻關閉連線：
  - macOS 比對對方的有效 uid（`peer_cred`）。
  - Windows 問出管道另一端的程序編號（daemon 用 `GetNamedPipeClientProcessId`，用戶端用 `GetNamedPipeServerProcessId`），比對那個程序的使用者 SID，再問一次編號，確定還是同一個程序。
- 官方插件的授權會話有自己的端點，只在授權期間存在（`docs/plugins.md`〈授權會話〉）。走的是同一套協定，差別在握手版本不同時直接關閉，以及有些方法留給這台電腦前的人。
- 每條連線只做一件事：
  - **請求連線**：送多個請求、收回應，訂閱後也會收到事件。
  - **串流連線**：只送一個串流方法（`terminal.attach`、`chatHost.attach`、`chat.watch`、`logs.tail`、`ssh.connect`、`desktop.open`、`sshServer.terminal` 或 `team.taskTools`），成功後整條連線變成串流。

## 框架

```
u32 長度（big-endian，涵蓋 tag 與內容） | u8 tag | 內容
```

| tag | 名稱 | 方向 | 內容 |
|---|---|---|---|
| `0x01` | CONTROL | 雙向 | 一個 JSON 物件 |
| `0x02` | DATA | 雙向 | 原始 bytes：終端輸入輸出、畫面、log 行 |
| `0x03` | STDERR | daemon → 用戶端 | 沒有終端的工作階段的標準錯誤輸出 |

- 單一框架（tag＋內容）上限 16 MiB；超過時兩端都會拒絕並關閉連線。
- 長度為 0 或 tag 不認得，都視為協定錯誤並關閉連線。

## 握手

目前協定版本為 **4**：第 3 版新增帳號瀏覽器狀態事件，第 4 版移除已退役的 Android 方法、事件與欄位。CLI、App 與 daemon 一起發行；版本不同時依下方的版本不符流程處理，避免把不認得的訊息當成連線損毀。之後新增的 `team.*` 方法與事件（帳號協作）沒有提高版本：`cm-client` 略過解不開的事件，舊用戶端也不會呼叫新方法；新 App 遇到還沒換掉的舊 daemon 時，`team.*` 會回 `invalid_request`（不認得的方法），換成新 daemon 後就正常。

連線後第一則訊息一定是握手。**這三種形狀永遠不會改變**，任何版本的用戶端都能藉此得知版本不符。

用戶端：

```json
{"hello":{"protocol":1,"client":"cli","version":"0.1.0"}}
```

`client` 為 `cli` 或 `gui`。daemon 必須在 5 秒內收到 hello，否則關閉連線。

daemon 回覆其中一種：

```json
{"welcome":{"protocol":1,"daemonVersion":"0.1.0","pid":4242,"profile":"dev","language":"zh-TW","outdated":false,"busy":false}}
{"mismatch":{"protocol":2,"daemonVersion":"0.2.0","busy":false}}
```

- `protocol` 必須完全相同才會收到 `welcome`。從授權會話的端點進來而版本不同的，不回 `mismatch`，直接關閉。
- `language` 是使用者選的介面語言（`zh-TW`、`zh-CN`、`ja` 或 `en`）；偏好設為「跟隨系統」時依系統的第一個語系決定：`zh-Hans`／`zh-CN`／`zh-SG` 為 `zh-CN`，`zh-Hant`／`zh-TW`／`zh-HK` 與沒有標明的 `zh` 為 `zh-TW`，`ja` 為 `ja`，其餘為 `en`。加入 `zh-CN`、`ja` 之前（0.1.25 以前）的用戶端讀不懂這兩個值，選了這兩種語言時會把交握當成版本不相容。
- `outdated`：daemon 啟動後，它的程式檔已被換掉（App 更新了），它還在執行舊程式。macOS 不再信任這樣的程序（例如鑰匙圈會直接拒絕、不會詢問），所以應該換成新的 daemon。判斷方式是比對程式檔的裝置、inode、大小與修改時間；只改了屬性（ctime）不算。`busy`：有帳號在執行或有工作階段。兩者都是後來加的，舊 daemon 沒有時視為 `false`。
- 收到 `mismatch` 後，用戶端唯一能送的是 `system.shutdown`（形狀同樣固定）。是否替換由用戶端的 `Replace` 決定（`cm-client` 的 `ConnectOptions.replace`），`welcome.outdated` 為 `true` 時也一樣：
  - 替換方式：送 `{"id":1,"method":"system.shutdown","params":{"force":true}}`，等舊 daemon 結束後啟動自己版本的 daemon。
  - `Never`（不能啟動 daemon 的連線、App 裡的終端機與記錄檔連線）：`mismatch` 回報 `incompatible_version`（參數 `daemonVersion`）；`outdated` 的 daemon 照常使用。
  - `WhenIdle`（命令列）：只在 `busy` 為 `false` 時替換，使用者不會察覺；`busy` 時 `mismatch` 回報 `incompatible_version`，`outdated` 則照常使用，並提示開啟 App 改用新版。
  - `Always`（App 的監督連線，使用者決定）：一律替換，執行中的帳號會停止。
  - 每次連線最多替換一次；換過仍是 `mismatch` 就回報 `incompatible_version`。
- `login`（macOS，2026-11-18 起；其他平台與舊 daemon 沒有）：daemon 所在的登入（audit session），`{"id":…,"isGraphical":…}`。App 的監督連線（`Never` 以外）發現 daemon 屬於另一個有畫面的登入（WindowServer 重新啟動後留下的舊 daemon），而自己也在有畫面的登入裡、`busy` 為 `false` 時，同樣以 `system.shutdown` 替換，每個 App 程序最多一次；`busy` 時照常使用，改由 `host.status` 的 `isGuiSessionLost` 讓使用者決定（`docs/host-control.md`）。命令列不做這項替換。
- **沒有回應的 daemon**：連得上 socket，卻在 5 秒內沒有回答握手（例如 App Translocation 執行的舊版卡住了，只有核心替它接受連線）。沒有任何請求能到達它，只能從外部停止：
  - 用戶端由 socket 另一端的程序找到它（macOS `LOCAL_PEEREPID`、Windows `GetNamedPipeServerProcessId`），先驗證它是這個 App 的 `cm-daemon`（`cm_platform::DaemonProcess`，規則見 `docs/security.md`〈2026-11-17 停止不回應的背景服務〉）。
  - 它的程式檔（實際路徑）不是用戶端要啟動的那一份時，`WhenIdle` 與 `Always` 都替換它：macOS 送 SIGTERM，20 秒後還在就 SIGKILL；Windows 直接結束它。之後啟動自己的 daemon。它無法回報是否忙碌，但已經沒有用戶端能使用它，所以命令列（`WhenIdle`）也替換。
  - 程式檔就是這一份、看不出是哪一份，或驗證不過時，不停止它，回報 `disconnected`（`the background service did not answer`）；App 的啟動畫面讓使用者決定是否重新啟動它（`docs/desktop.md`「背景服務沒有回應」，使用 `cm_client::restart_daemon`）。
  - `Never` 一律不替換；和其他替換共用「每次連線最多一次」。

## 請求連線

### 請求與回應

```json
{"id":7,"method":"instance.start","params":{"instance":"claude2","wait":true}}
{"id":7,"result":{"state":{"kind":"running"},"since":"2026-10-14T10:00:00Z", "...": "..."}}
{"id":8,"error":{"code":"proxy_unreachable","message":"…","params":{"proxy":"tokyo"}}}
```

- `id` 由用戶端決定（u32），daemon 原樣帶回；同一連線上的請求會同時處理，回應順序不保證，靠 `id` 配對。
- 沒有參數的方法，`params` 省略或給 `null`。
- 同一連線最多同時處理 64 個請求，超過時 daemon 暫停讀取（背壓）。
- 方法名稱不認得、參數格式錯誤：回 `invalid_request`。參數內容不合規則：回對應的錯誤碼（例如 `invalid_name`）。

### 事件

- 送出 `events.subscribe {instance?}` 之後，這條連線開始收到事件，第一個一定是 `snapshot`。
- 指定 `instance` 時，只收到該帳號的帳號事件；其他種類（代理伺服器、資料夾、偏好、通知、daemon 停止）照常收到。
- 事件一律帶完整實體，不送差異，因此重複或亂序都無害。
- 訂閱者跟不上時（緩衝 1024 則），daemon 改送一份新的 `snapshot`。
- 上次 daemon 異常結束時，第一位訂閱者會在 snapshot 之後收到一次 `notice`（`daemon_recovered`）；上次 daemon 因為更新被替換、停掉了執行中的帳號時，收到的是 `daemon_updated`。

```json
{"event":"instance.status","data":{"instance":"0192…","status":{"state":{"kind":"starting","phase":"checkingProxy"}, "...": "..."}}}
{"event":"daemon.stopping"}
```

| 事件 | `data` |
|---|---|
| `snapshot` | `{system, instances[], proxies[], folders[], preferences, components[], logins[], browsers[], desktopWanted[], guestBrowser}`（見「元件」、「登入」與 `docs/browser.md`；`browsers` 一律是空表；`desktopWanted` 是還在等 App 開啟的 `{instance, app}`，事件在 App 啟動途中會漏掉，所以快照也帶；`guestBrowser` 同 `browser.guest` 的 `isActive`，macOS 與 Windows 上恆為 `true`，舊版 daemon 沒有時當成 `false`） |
| `instance.changed` | `InstanceView`：`{instance, status, proxyHidden?, managed?}`（建立或修改設定後；後兩個欄位見下方「隱藏的代理伺服器」） |
| `instance.removed` | `{id}` |
| `instance.status` | `{instance, status}`（狀態、開機階段、工作階段數變化） |
| `instance.progress` | `{instance, phase, percent}`（階段內的進度，例如下載） |
| `instance.traffic` | `TrafficSample`：`{instance, up, down, sent, received}`，帳號的網路流量，見下方「帳號的網路流量」 |
| `instance.moveDisk.progress` | `DiskMoveProgress`：`{instance, stage, done, total}`，搬移走到哪裡，見「搬移帳號的磁碟」。`done`、`total` 是這個階段的位元組數，只算磁碟上實際寫過的，還不知道時 `total` 為 0。每個帳號每秒最多 4 則，換階段時立刻一則 |
| `instance.moveDisk.ended` | `DiskMoveEnded`：`{instance, from, to, outcome}`，每次搬移結束時一則，在帳號的狀態改變之後送；`from`、`to` 是兩個位置的路徑，`outcome` 見「搬移帳號的磁碟」 |
| `session.opened` | `SessionInfo` |
| `session.closed` | `{instance, session}` |
| `proxy.changed` | `Proxy` |
| `proxy.removed` | `{id}` |
| `proxy.health` | `{instance, proxy, health}`：該帳號經代理連線的狀況變了，見「代理伺服器檢查」 |
| `folder.changed` | `FolderView` |
| `folder.removed` | `{id}` |
| `prefs.changed` | `Preferences` |
| `diskLocation.changed` | `DiskLocations`：帳號磁碟的位置加入了、換了路徑、不見或恢復了，或新帳號改放別處，帶每一個位置，見「帳號磁碟的位置」。不屬於任何帳號 |
| `component.changed` | `ComponentInfo`：安裝、移除，或安裝中的進度（每秒最多 4 則） |
| `claude.modelsChanged` | `ClaudeModels`：帳號的 Claude Code 提供的模型、思考強度或預設模型和上次讀到的不同了，帶整份清單，內容同 `claude.models`；兩個引擎用同一個登入時各送一則 |
| `login.requested` | `LoginRequest`：Claude Code 要開啟登入頁面 |
| `login.finished` | `{requestId, instance, outcome}`：這個登入要求已結束 |
| `engine.offer` | `{instance, offer?}`：有人登入了帳號的桌面版，問要不要讓對話也用那個帳號；`offer` 是 `{instance, engine, email?}`（`engine` 是按「授權」時要授權的，沒有 `email` 是還不知道是誰），沒有 `offer` 是問題收起來了。還在等回答的都在快照的 `engineOffers`，見 `docs/engines.md`〈登入後的提示〉 |
| `browser.status` | `BrowserStatus`：留在協定裡，不再送出（這台電腦不執行帳號的瀏覽器） |
| `notice` | `{code, instance?, params}`，`code` 見下方 |
| `auth.changed` | `AuthStatus`：登入或登出、連不連得上伺服器、個人資料或公告變了，見 `docs/membership.md` |
| `update.changed` | `UpdateStatus`：檢查中、有新版本、下載進度（每秒最多 4 則）、已就緒、失敗，或最低版本變了，見 `docs/release.md` |
| `conversations.labels` | `ConversationLabels`：帳號對話的自訂標題或置頂變了，帶整份清單 |
| `conversations.indexChanged` | `{instance}`：帳號的對話列表變了（有對話出現、消失、改標題、換資料夾或不再是背景執行，專案被排序，子對話被連結或對話被刪除），用戶端重新讀 `conversations.index`。只有時間或「開著」變了時，同一帳號 20 秒最多一則，見 `docs/conversation-sync.md`〈對話列表〉 |
| `team.agents` | `HostAgent[]`：這台電腦上登記的 agent（整份清單）在新增、修改、移除、檢查或 `system.reset` 之後，見「這台電腦上的 agent」 |
| `sshServer.changed` | `SshServer[]`：SSH 伺服器新增、修改、移除、授權變更或 `system.reset` 之後的整份清單，見 `docs/ssh-servers.md` |
| `delivery.changed` | `DeliveryUpdate`：`{id, fileName, state, percent?, instance?, accountName?, error?}`，公司交付的帳號副本的進度，見 `docs/membership.md`「公司交付的帳號」。`state` 為 `downloading`（`percent` 0–100，每秒最多 4 則）、`importing`、`imported`（`instance`、`accountName`）、`failed`（`error` 是 `ApiError`，之後的檢查會再試）。不屬於任何帳號 |
| `account.archive.progress` | `AccountArchiveProgress`：`{operation, stage, stages, done, total}`，帶 `operation` 的帳號副本匯出、檢查或匯入走到哪裡，見「帳號副本」。每個作業每秒最多 4 則，換階段時立刻一則。不屬於任何帳號 |
| `feedback.progress` | `FeedbackProgress`：`{draft, phase, sentBytes, totalBytes}`，回報正在壓縮（`packing`）、上傳（`uploading`，每秒最多 4 則）或等伺服器檢查（`finishing`）。不屬於任何帳號 |
| `feedback.claudeSent` | `ClaudeFeedbackSummary`：`{id, reference, kind, title, instance, account, sentAt, items, images}`，帳號的 Claude 或 Codex 用內建的 `cm-feedback` 自己送出了一份回報（App 顯示「已自動送出一份回報」），見 [feedback.md](feedback.md)。屬於 `instance` 帳號 |
| `sharePage.changed` | 無：帳號的 Claude 用內建的 `cm-pages`，或 App 用 `sharePage.*` 發布、修改、停用或刪除了分享頁；用 `sharePage.list` 重新讀清單，見 [share-pages.md](share-pages.md)。不屬於任何帳號 |
| `chatHost.changed` | `ChatHost`：保管中的對話分頁建立了，或 `record`、角色狀態、觀看者變了，帶整個 host（含 `record`），見下方「保管中的對話分頁」。屬於 host 的帳號 |
| `chatHost.removed` | `{id}`：host 刪除了（`chatHost.end`、帳號刪除、太久沒接上）。只剩 id，不屬於任何帳號 |
| `remote.changed` | `RemoteStatus`：手機遙控的任何部分變了（開關、連線狀態與原因、手機的在線與連線、名稱、開關、配對進度、提醒、不讓電腦睡著），帶整份，見下方「手機遙控」。不屬於任何帳號 |
| `remote.pairing` | `PairingView`：加入手機的進度變了，之後緊接著帶同一份配對的 `remote.changed`，見下方「手機遙控」。不屬於任何帳號 |
| `chat.listChanged` | `ChatListChanged`：`{entry}`，一段 daemon 執行中的對話在列表上的整筆資料（`chat.list` 的 `live`）變了：變成需要你、或 `isUnseen` 變回沒有時立刻送，其他每段每秒最多一則，見下方「daemon 執行的對話」。`recent` 照舊看 `conversations.indexChanged`。屬於對話的帳號 |
| `chat.tasks` | `ChatRunningTasks`：`{chat, tasks}`，一段 daemon 執行中的對話現在在跑的子代理與背景任務，整份（`DesktopRunningTask`，最舊的在前）。有任務開始或結束時立刻送，只有最新的一步或模型變了時每段每 2 秒最多一則（`RUNNING_TASKS_EVERY`）；一個都沒跑過的對話不送，跑過的在全部結束、`/clear` 接班或對話不再執行時補送一則空的。見下方「daemon 執行的對話」的「側邊欄的任務」。屬於對話的帳號 |
| `deskNotice.changed` | `DeskNotices`：App 自己的通知小窗現在該顯示的整份清單（`docs/daemon-chat/remote.md`〈桌面的通知小窗〉）。只給這台電腦的 App，不屬於任何帳號 |
| `desktop.wanted` | `{instance, app, fromGuest?}`：有網頁等著開在帳號的 Google Chrome（`app` 為 `chrome`），App 開啟或帶出它。`fromGuest: true`（沒有時省略）表示只有 Linux 裡的程式要開、不是使用者：App 不自己開，改跳通知讓使用者按「開啟 Chrome」（焦點見 `docs/browser.md`）；快照的 `desktopWanted` 也帶這個欄位 |
| `browser.guest` | `{isActive}`：留在協定裡，不再送出：帳號的瀏覽器一律是帳號 Linux 裡的 Google Chrome（`docs/browser.md`），不會換；快照的 `guestBrowser` 在 macOS 與 Windows 上恆為 `true`。不屬於任何帳號 |
| `plugin.windowsChanged` | `PluginWindows`：插件想開著的視窗變了，帶整份清單，只有 App 的殼用，見下方「插件開的視窗」。不屬於任何帳號 |
| `voice.partial` | `VoicePartial`：`{session, text, isFinal}`，語音輸入到目前為止辨識出的完整文字（不是增量）；最後一包的結果 `isFinal: true`。見 [voice-input.md](voice-input.md)。不屬於任何帳號 |
| `voice.polishing` | `VoicePolishing`：`{session, text}`，潤色到目前的全文，每秒最多約 10 則；只有 `voice.finish` 送，`voice.polish` 不送。不屬於任何帳號 |
| `daemon.stopping` | 無 |

`notice.code`：`daemon_recovered`、`daemon_updated`（上一個 daemon 因為更新被替換時停掉了執行中的帳號）、`daemon_stopping`、`instance_stopping`、`idle_stopped`、`setup_failed`（帳號裡的 Claude Code 安裝失敗，`params.detail` 是原因，之後會自動重試），以及 Git 防護的 `git_config_reverted`、`git_hook_quarantined`、`git_link_quarantined`、`git_guard_failed`、`git_guard_throttled`（參數見「Git 防護」），和 `access_ended`（帳號不能再執行，立刻停止：`params.reason` 是原因的錯誤碼，`auth_required` 是沒有人登入了（在這裡登出，或伺服器結束了工作階段），`account_copy_restricted` 是公司席位不能執行的副本（`docs/monitoring.md`〈帳號副本〉）；因此結束的工作階段也以這個代碼結束，見 `docs/membership.md`），以及 `browser_memory_warning`、`browser_memory_page_stopped`、`browser_memory_closed`（留在協定裡，不再送出），和 `open_files_low`（沒有 `instance`：整台 Mac 開啟的檔案到了上限的 85%，這台電腦上的 agent 暫停啟動新的執行；`params.percent`、`open`、`limit`、`resumeBelow`（降到幾 % 以下解除）、`programs`（開最多檔案的程式名稱，每行一個，最多 3 個）；同一段高峰只送一次，通知小窗說一次，見 `docs/delegation.md`〈這台 Mac 開啟的檔案〉），以及 `crew_quota_nearly_full`（協作用的登入快滿；帳號的帶 `instance`，agent 沒有；`params.name`（帳號自己的名字，第二個登入加「 (Claude Desktop)」）、`provider?`（帳號的哪一家，`claude`／`codex`；帳號只有 Claude 時沒有）、`window`（`five_hour`／`weekly`）、`percent`、`resetsAt?`、`level`（`90`／`95`）、`holds`（`true`：新任務現在等著它）；同一登入、視窗、重置、level 只送一次，見 `docs/crew.md`〈額度快用完〉），以及 `crew_ask_due`（沒有 `instance`：駕駛員有期限的問題快到期限或過了還沒答；`params.stage`（`soon`／`overdue`）、`due`、`project`、`goal`、`ask`、`title`（目標標題）、`question`（前 200 字）；每題每一段只送一次，見 `docs/crew.md`〈問使用者〉），以及 `crew_terminal_waits`（沒有 `instance`：協作任務的對話被只有人能答的東西佔住（終端機裡的，或帳號的 Codex 對話裡的卡片），問題 10 分鐘、1 小時還沒答；`params.minutes`（`10`／`60`）、`project`、`goal`、`task`、`title`（任務標題）、`member`、`question`（問題 id）、`kind`（`permission`／`plan`／`question`／`terminal`）、`menu?`（選單標題）、`place?`（`conversation`：它沒有終端機，在對話裡答）；每題每一段只送一次，見 `docs/crew.md`〈終端機卡住〉），以及 `crew_lead_nearly_full`（帶 `instance`：目標的駕駛員帳號某個視窗用到 90 %，又沒有別的駕駛員卡能先接手；`params.goal`、`title`、`name`（駕駛員卡的名稱）、`provider?`（同上）、`window`、`percent`、`resetsAt?`；同一目標、帳號、視窗、重置只送一次，見 `docs/crew.md`〈駕駛員對話〉的計畫換手），以及 `disk_leftover`（沒有 `instance`：刪除帳號或移除所有資料時，它們的 Linux 磁碟所在的位置不在，留在那裡的等位置接回來再自動刪除；`params.path`、`accounts`（帳號名稱，每行一個）；每個位置一則）與 `disk_leftover_removed`（接回來以後刪掉了；`params.path`、`accounts`、`bytes`（空出多少）），見 `docs/data-model.md`〈磁碟在別的位置時〉。

- 帶帳號的事件：`instance.*`、`session.*`、`notice`（有 `instance` 時）、`proxy.health`、`login.requested`、`login.finished`、`engine.offer`、`browser.status`、`conversations.labels`、`conversations.indexChanged`、`chatHost.changed`、`chat.listChanged`、`chat.tasks`。只訂閱某個帳號時，只收到該帳號的這些事件；`component.changed` 照常收到，`team.agents` 同樣照常收到（不屬於任何帳號）。

#### 帳號的網路流量

- 執行中（`state` 為 `running`）的帳號每秒一則 `instance.traffic`；啟動中、停止中、已停止的帳號不送。
- `up`／`down`：上一秒的速率，單位是位元組／秒（以實際經過的時間換算）。上行是從帳號到外界，下行相反。
- `sent`／`received`：這次啟動以來的累計位元組數（從帳號上次停止時的計數器算起，開機期間的流量也算進去）。
- 帳號離開 `running`（停止、重新啟動或被刪除）時，再送一則 `up`、`down` 為 0 的樣本，`sent`／`received` 是這次執行的總量，之後不再送，介面據此清掉顯示。
- 計的是帳號的網路閘道經代理與外界交換的資料：Linux 的 TCP 內容，加上閘道替它向 DNS resolver 查詢的訊息。不含協定標頭、SOCKS 握手，也不含閘道自己回答的部分（DNS 快取、ICMP、校時），也不含區網存取直接交換的資料（見下方「區網存取」），見 `docs/netstack.md`。macOS 與 Windows 相同。
- 模擬執行環境的帳號沒有網路，一律回報 0。
- 只訂閱某個帳號時一樣收得到。

## 方法

帳號參數 `instance` 可以是 UUID、slot 數字（`2`）、指令名稱（`claude2`）或名稱（不分大小寫），依此順序解析。名稱規則保證最多只會對到一個帳號。

| 方法 | 參數 | 結果 | 說明 |
|---|---|---|---|
| `system.status` | 無 | `SystemStatus` | 版本、pid、profile、執行環境、是否從異常結束中恢復、帳號與工作階段數、資料與 log 路徑 |
| `system.snapshot` | 無 | `Snapshot` | 與訂閱時的第一則事件相同 |
| `system.shutdown` | `{force}` | `null` | 有帳號在執行且沒有 `force` 時回 `busy`；先回應，再開始停止 |
| `system.doctor` | 無 | `Check[]` | 檢查帳號需要的一切，見「診斷」 |
| `system.diskUsage` | 無 | `DiskUsage` | App 資料實際佔用的磁碟空間，依類別與帳號列出，見「磁碟用量」 |
| `system.reset` | `{confirm}` | `null` | 移除所有帳號（包括放在別的位置的 Linux 磁碟）、代理伺服器、共用資料夾、偏好與桌布；`confirm` 必須是 `remove all data`，見「移除所有資料」 |
| `feedback.prepare` | `{summary}` | `FeedbackDraft` | 收集並清理這台電腦的記錄、當機報告與系統檢查，存成草稿（不送出），列出可以附上的檔案，見 [feedback.md](feedback.md) |
| `feedback.addImage` | `{draft, data?, path?}` | `FeedbackImage` | 加入一張截圖（base64 的 PNG／JPEG，或拖進視窗的檔案路徑），重新編碼成不含中繼資料的 PNG |
| `feedback.removeImage` | `{draft, image}` | `null` | |
| `feedback.submit` | `SubmitFeedback` | `FeedbackReceipt` | 送出回報與選定的附件；未登入 `auth_required`。途中送 `feedback.progress`；失敗後以同一份草稿再送一次會從中斷處接著傳 |
| `feedback.discard` | `{draft}` | `null` | 停止傳送並刪除草稿與它收集的檔案 |
| `feedback.claudeList` | 無 | `ClaudeFeedbackSummary[]` | 帳號的 Claude 自己送出的回報，新的在前（最多 50 份、90 天） |
| `feedback.claudeGet` | `{id}` | `ClaudeFeedback` | 那份回報送出的完整內容：`{summary, description, items: FeedbackItem[], images: [{width, height, size, preview, path}]}`；`preview` 是長邊最多 1600 的 JPEG `data:` 網址，`path` 是送出的 PNG 在這台電腦上的位置。找不到時 `not_found` |
| `sharePage.list` | 無 | `SharePages` | 登入的人在分享伺服器上的所有頁面（`SharePage[]`，最新變更在前）與用量 `{pages, bytes, quotaBytes, maxPages}`；未登入 `auth_required`，連不上 `server_unreachable`，見 [share-pages.md](share-pages.md) |
| `sharePage.setEnabled` | `{id, enabled}` | `SharePage` | 停用（連結顯示已停用，頁面保留）或重新開啟；員工停用的頁面要開啟時 `invalid_request`（`reason=locked`） |
| `sharePage.setExpiry` | `{id, expiresAt}` | `SharePage` | 連結自動失效的時間，`null` 為永久；過去或超過 10 年 `invalid_request`（`field=expiresAt`） |
| `sharePage.delete` | `{id}` | `null` | 刪除頁面與它的檔案，連結不再有效 |
| `events.subscribe` | `{instance?}` | `null` | 見「事件」 |
| `instance.list` | 無 | `InstanceView[]` | 依 `sortOrder`、slot 排序 |
| `instance.get` | `{instance}` | `InstanceView` | |
| `instance.create` | `NewInstance` | `InstanceView` | 沒有人登入時回 `auth_required`，什麼都不建立；否則先在本機建立（離線也可以），之後的同步向帳號伺服器登記，沒有帳號數上限，見 `docs/membership.md`。時區沒給時跟著代理的出口（`followProxyRegion`），查到出口才啟動得了，見下方「時區與語言跟隨代理」；從不用這台電腦的時區（網頁會因此知道使用者在哪裡）。資源預設取自偏好。`shareSessions`（和其他開啟它的帳號共用 Claude Code 對話）沒給時是 `false`：它會打破帳號之間的隔離，一個帳號能讀取、修改其他帳號的對話。`claudeVersion`（`2.1.325` 這種 `x.y.z`）讓帳號固定使用這個 Claude Code 版本，沒給或 `latest` 跟著最新版；格式不對回 `invalid_claude_version`（參數 `version`），比 2.1.325 舊回 `claude_version_too_old`（`version`、`minimum`），什麼都不建立，見下方「Claude Code 的版本」。`hasClaude`（沒給是 `true`）與 `hasCodex`（沒給是 `false`）是帳號有哪一家；兩個都是 `false` 回 `invalid_request`，見下方「Claude 與 Codex」。|
| `instance.update` | `{id, patch}` | `InstanceView` | 執行中修改資源時，`status.pendingRestart` 變成 `true`，回應和 `instance.changed` 裡就是新的值（最多等帳號 1 秒；帳號正在停止或沒有回應時不等，之後的 `instance.status` 才會說）。啟動途中修改時，這次開機還沒取走的設定直接用新的值，不算；已經取走的才算，啟動完成後 `pendingRestart` 也留著。時區與語系、更換代理伺服器都立刻生效，不需要重新啟動：時區與語系在執行中的 Linux 裡立刻套用（之後開的工作階段看得到；套用不了時退回原來的值並回錯誤，什麼都不改，Linux 不認得時是 `invalid_timezone`／`invalid_locale`），停止時在下次啟動套用。`followProxyRegion` 決定時區與語言跟不跟著代理的出口，見下方「時區與語言跟隨代理」。`lanAccess` 也立刻生效、不改 `pendingRestart`，見下方「區網存取」。`claudeOptions` 只影響之後新開的 `claude`，不改 `pendingRestart`，見下方「Claude 啟動參數」。`taskLimit` 立刻生效、不改 `pendingRestart`，見下方「同時進行的任務」。`buildPlace`（`host`／`linux`）寫入後立刻送進執行中的 Linux、不改 `pendingRestart`，見 `docs/host-builds.md`。`claudeVersion`（`{"kind":"latest"}` 或 `{"kind":"pin","value":"2.1.330"}`）在下次啟動時套用，執行中修改時 `pendingRestart` 變成 `true`，見下方「Claude Code 的版本」 |
| `instance.delete` | `{id, confirm, deleteProxy}` | `null` | `confirm` 必須等於該帳號的指令（如 `claude2`）。`deleteProxy` 時一併刪除它的代理伺服器；還有別的帳號、SSH 伺服器或代理伺服器在用時留下。Linux 磁碟在別的位置時一起刪除；那個位置不在時帳號照樣刪除，留在那裡的之後自動刪除（`notice` 的 `disk_leftover`） |
| `instance.setAvatar` | `{instance, image, crop?}` | `InstanceView` | 帳號的頭像：`image` 是原始圖檔的 base64，`crop` 是要留下的正方形，見下方「帳號頭像」 |
| `instance.clearAvatar` | `{instance}` | `InstanceView` | 回到帳號名稱的第一個字加顏色 |
| `instance.avatar` | `{instance}` | `InstanceAvatar \| null` | `{version, dataUrl}`：512×512 PNG 的 `data:` URL；沒有頭像時 `null` |
| `instance.start` | `{instance, wait}` | `InstanceStatus` | `wait` 時等到執行或失敗；開機中再呼叫會加入同一次開機。帳號的時區還沒由它的代理確認時先查出口，最多 45 秒，見下方「時區與語言跟隨代理」。需要有人登入（`auth_required`），離線照常啟動；另外拒絕太舊的版本（`update_required`）與公司席位不能執行的副本（`account_copy_restricted`），見 `docs/membership.md` |
| `instance.stop` | `{instance, force}` | `InstanceStatus` | 開機中呼叫會取消開機 |
| `instance.restart` | `{instance, wait}` | `InstanceStatus` | |
| `instance.stopAll` | `{force}` | `null` | 平行停止 |
| `instance.sessions` | `{instance}` | `SessionInfo[]` | `kind` 是 `claude` 或 `shell`。跑的是另一家自己的程式時 `kind` 仍是 `shell`，另有 `provider`（例如 `codex`）；`claude` 的不帶 |
| `instance.usage` | `{instance, linux?}` | `InstanceUsage` | 帳號的 Linux 現在在這台電腦上用掉多少處理器、記憶體與磁碟，見下方「帳號的用量」。不會啟動 Linux；沒在執行時各項讀數為 `null`，不是錯誤 |
| `instance.quota` | `{instance}` | `InstanceQuota` | 帳號的 5 小時與每週額度：`{fiveHour, weekly, readAt}`，每個視窗是 `{percent, resetsAt}`（`percent` 0–100，已到上限算 100）。讀數來自帳號裡的 Claude Code 工作時自己回報的額度（對話分頁、協作成員、被監控的席位都算），每個視窗取目前最滿的一筆；`weekly` 是所有模型共用的那個，只限某個模型的不算。從沒讀到、或讀到之後已經重置的視窗是 `null`（三項都可能是 `null`），不是錯誤；為了讀額度不會啟動帳號，也不會呼叫 Claude。這三項只說 Claude 的；帳號的 Codex 讀過額度時另有 `codex`：`{windows, isReached, isWorkspaceLimit?, plan?, readAt?}`，每個視窗是 `{kind, percent, resetsAt?, minutes?}`，`kind` 依長度是 `fiveHour`（一天以內）、`weekly`（一週以內）或 `other`（更長，或沒說多長）。`isWorkspaceLimit`：到的是公司或工作區給的上限，不是哪個視窗用完，沒有人知道幾時解除。給的一律是上次讀到的，不因為有人問就去讀；要新的叫 `codex.refresh` |
| `instance.moveDisk` | `{instance, to}` | `null` | 把停著的帳號的 Linux 磁碟搬到另一個位置，檢查過、排進去就回應，見下方「搬移帳號的磁碟」。`to`：`{"kind":"default"}`（資料資料夾）、`{"kind":"location","id":…}`（已有的位置）或 `{"kind":"folder","path":…}`（使用者選的資料夾）。帳號在執行或有工作階段時回 `busy` |
| `instance.moveDisk.cancel` | `{instance}` | `null` | 還沒改變任何東西時（`switching` 之前）取消搬移，之後以 `cancelled` 結束；更晚，或沒有在搬移時什麼都不做 |
| `instance.moveDisk.back` | `{instance}` | `null` | 回到上次搬移以前的位置，並刪掉新的那份；不會失去任何東西時才可以（`oldDisk.canGoBack`） |
| `instance.moveDisk.removeOld` | `{instance}` | `null` | 現在就刪掉上次搬移留在原位置的檔案（`oldDisk`），之後不能再搬回。搬走以後別的電腦用過那個磁碟時不刪，回 `internal`（`reason: used_elsewhere`），`oldDisk.isUsedElsewhere` 跟著變 |
| `instance.moveDisk.keepOld` | `{instance}` | `null` | 使用者知道了原位置的檔案是別的電腦的（`oldDisk.isUsedElsewhere`）：不再顯示，`oldDisk` 拿掉，這筆搬移也結束。一個檔案都不刪，之後也不會自己刪。還搬得回去（`canGoBack`），或沒有別的電腦用過時回 `invalid_request` |
| `instructions.get` | `{instance}` | `ClaudeInstructions` | 帳號 Linux 裡的 `~/.claude/CLAUDE.md`：`{path, content, revision, maxBytes}`；沒有檔案時 `content` 為空字串、`revision` 為 `null`。Linux 沒在執行時回 `instance_not_running`，不會啟動它 |
| `instructions.set` | `{instance, content, revision}` | `ClaudeInstructions` | 以客體使用者身分寫回，見下方「CLAUDE.md 與 AGENTS.md」 |
| `browser.open` | `{instance: UUID, url?}` | `BrowserStatus` | 開在帳號 Linux 裡的 Google Chrome，一律回 `stopped`：Chrome 還沒開時網址先排隊，送 `desktop.wanted`；`url` 只收不含帳密的 http(s)，其他回 `invalid_request`。詳見 `docs/browser.md` |
| `browser.openFile` | `{instance: UUID, path}` | `BrowserStatus` | 在同一個 Chrome 裡打開這台電腦上的一個檔案，App 自己用，插件與授權會話都不能呼叫。`path` 是這台電腦上的絕對路徑，解開連結後必須是這個帳號看得到的資料夾裡的一般檔案，其他一律回 `invalid_request`；交給 Chrome 的 `file://` 網址由 daemon 自己組 |
| `browser.close` | `{instance}` | `BrowserStatus` | 這台電腦不執行帳號的瀏覽器：什麼都不做，一律回 `stopped` |
| `browser.status` | `{instance}` | `BrowserStatus` | 一律回 `stopped` |
| `browser.claudeExtension` | `{instance}` | `{instance, isInstalled}` | 一律 `isInstalled: false` |
| `claude.launchOptions` | 無 | `ClaudeLaunchOption[]` | daemon 認得的 Claude 啟動參數，見下方「Claude 啟動參數」 |
| `claude.models` | `{instance, engine?}` | `ClaudeModels` | 帳號的 Claude Code 提供的模型與思考強度（`docs/engines.md`〈模型與思考強度〉）：`{instance, engine, models, defaultModel?, readAt?}`。`models` 是 `ModelChoice`：`id`（給 `--model`、`/model` 的）、`label`、`description?`、`model?`（別名代表的完整 id）、`efforts?`（它接受的級別，由低到高；沒有這個欄位是 Claude Code 沒說）、`hasFast?`、`isOlder`（舊模型，排在後面）。`engine` 省略時是帳號用的那一個。馬上回最後讀到的，不為此啟動 Linux；清單舊了就在背景讀，結果以 `claude.modelsChanged` 送出。插件不能叫 |
| `proxy.list` | 無 | `Proxy[]` | 不含隱藏的代理伺服器（`snapshot.proxies` 與 `proxy.changed` 也一樣）。`Proxy` 有 `protocol`（`socks5` 等）、不含機密的簡述 `detail`，與先經過的代理伺服器 `frontId`（直接連線時是 `null`），見 [proxies.md](proxies.md) |
| `proxy.parseLink` | `{link}` | `ProxyLinkPreview` | 只解析、不儲存：`{protocol, host, port, detail, name?, hasCredentials, insecure, overUdp}`。`insecure`：機密不經 TLS（只准在這台電腦或區網）；`overUdp`：這台電腦用 UDP 連它，不能先經過別的代理伺服器。看不懂或 Xray-core 做不到的連結回 `proxy_link_invalid` |
| `proxy.create` | `{name, host, port, credentials?, front?}` 或 `{name, link, front?}` | `Proxy` | 帳密只存 Keychain。`front` 是先經過的代理伺服器的 id，不能用時回 `proxy_front_invalid`，什麼都不建立，見 [proxies.md](proxies.md)〈不能選的情況〉。有 `link`（分享連結或 Xray outbound JSON）時由它決定整個代理，host／port／credentials 留空；經 Xray-core 的（不是 SOCKS5，或 SOCKS5 經前置節點）節點設定存在 `proxy-core:<uuid>` |
| `proxy.update` | `{id, patch, credentials, front?}` | `Proxy` | `credentials` 為 `"keep"`、`"clear"` 或 `{"set":{username,password}}`；`front` 為 `"keep"`（沒給時也是）、`"clear"`（改成直接連線）或 `{"set":"<id>"}`，不能用時回 `proxy_front_invalid`，什麼都不改；`patch.link` 換掉整個代理（協定、節點與機密）。使用它、或經過它的帳號立刻改用新設定，見下方「代理伺服器變更」 |
| `proxy.delete` | `{id}` | `null` | 仍有帳號使用、SSH 伺服器使用或別的代理伺服器經過它時回 `proxy_in_use`（參數見下方的表），什麼都不改：帳號的代理伺服器只能更換，不能被拿掉 |
| `proxy.test` | `{id}` | `ProxyCheck` | 使用者的測試：經由已儲存的代理伺服器查詢出口 IP，見「代理伺服器檢查」；時區跟隨它的帳號也用這個結果。插件叫的照 `proxy.recheck` 的規則問 `claude.ai` |
| `proxy.recheck` | `{id, providers?}` | `ProxyCheck` | App 自己的檢查，每幾分鐘一次，新增帳號時也用它；插件不能叫：同上，但只在該問的時候才問 `claude.ai`（`docs/security.md`〈什麼時候會問誰〉）。`providers` 是替哪幾家問（`["codex"]`），見「代理伺服器檢查」 |
| `proxy.testDraft` | `{host, port, credentials?, front?, providers?}`、`{link, front?, providers?}` 或 `{saved, front?, providers?}` | `ProxyCheck` | 同上，但用還沒儲存的設定；什麼都不儲存（經 Xray-core 的用一個短命的）。`saved` 測已儲存的那一台、但前置用這裡的 `front`（沒給就是直接連線），給了 `saved` 時其他設定要留空，否則回 `invalid_request` |
| `folder.list` | 無 | `FolderView[]` | `state`：`ok`、`missing`、`changed`、`inaccessible`；`issue?`：不是 `ok` 時 daemon 知道的更多（`docs/data-model.md`）：`cause?`（`refused`：macOS 拒絕背景服務（`EPERM`）；`noPermission`：資料夾本身的權限（`EACCES`）；`diskMissing`：資料夾所在的磁碟沒有連接）、`osError?`（`{code, message}`，例如 `EPERM`，給「詳細資訊」）、`unreachableSince?`（daemon 每幾秒看一次，持續發現它 `missing` 或 `inaccessible` 時，第一次發現的時間；恢復後消失）；`readOnly`：只能讀取的帳號，其他能存取的帳號都可以修改，見「可以修改共用資料夾的帳號」；`workspaceOf?`：這個資料夾是哪個帳號的「這臺電腦」資料夾（帳號 id），使用者自己共用的資料夾沒有這個欄位；`sharedForTasks?`：協作工單改過存取的帳號，每筆 `{instance, change: shared｜madeWritable, leader, job, label, at}`（`docs/delegation.md`〈自動共用資料夾〉），沒有時不出現 |
| `folder.add` | `{path, instances[], replace?}` | `FolderView` | 已存在的資料夾會增加可存取的帳號，並接受目前的資料夾身分。共用資料夾不重疊，規則見下方「共用資料夾不重疊」 |
| `folder.setAccess` | `{id, instances[]}` | `FolderView` | 以帳號 id 完整取代存取清單；留下的帳號維持原本能否修改，新加入的帳號可以修改 |
| `folder.setReadOnly` | `{id, instance, readOnly}` | `FolderView` | 讓能存取資料夾的帳號只能讀取（`true`）或可以修改（`false`）；帳號不能存取時回 `folder_not_shared`；執行中的帳號在回應前就套用 |
| `folder.remove` | `{id}` | `null` | |
| `folder.refresh` | `{id}` | `FolderView` | 接受路徑上目前的資料夾（重新共用）；路徑若已指向別處則回 `folder_changed`。打不開時和 `folder.add` 一樣回 `folder_access_denied`（`reason`：`refused` 是 macOS 拒絕背景服務（`EPERM`），`no_permission` 是資料夾本身的權限（`EACCES`）；`errno` 是系統的錯誤名稱），不見時回 `folder_missing`（磁碟沒有連接時 `reason: disk_missing`） |
| `folder.check` | `{path, instance}` | `FolderCheck` | `{folder?, isShared, suggestion?}`；建議值為 git 根目錄或路徑本身 |
| `folder.workspace` | `{instance}` | `FolderView` | 帳號自己的「這臺電腦」資料夾：第一次呼叫時建立並只共用給這個帳號，之後一律回同一個；見下方「帳號自己的資料夾」 |
| `prefs.get` | 無 | `Preferences` | |
| `prefs.update` | `PreferencesPatch` | `Preferences` | 只改有給的欄位；不能改 `shortcuts`、`newAccountDiskLocation`、`wallpaper.version`、`notices.quietUntil` 與 `phoneRemote`（桌布的 `dim`、`blur`、`fit` 可以；`notices.quietUntil` 只由 `deskNotice.setQuiet` 改，`phoneRemote` 只由 `remote.setEnabled` 改）。0.1.56 起沒有 `chatEngine`（以前選對話分頁走哪一種引擎）：資料庫裡留著的那一列讀時略過、下一次存偏好時刪掉，見下方「daemon 執行的對話」 |
| `crossAccount.setConsent` | `{organization, agreed}` | `Preferences` | 同意或收回：這個組織的帳號之間接續對話時，由 App 回答 Claude Code 的「This session belongs to another account」（偏好 `crossAccountConsents`，`docs/cross-account.md`；這一版 App 不回答，設定頁也不列出）。重複同意保留第一次的時間，收回立刻生效。只收 `gui`；從別台電腦放進來的連線拒絕 |
| `wallpaper.beginUpload` | `{size}` | `{upload}` | 開始傳一張桌布的圖檔：`size` 是檔案的位元組數（1 到 50 MiB），見下方「桌布」 |
| `wallpaper.uploadChunk` | `{upload, offset, data}` | `null` | 依序傳一段圖檔：`data` 是最多 4 MiB 的 base64，`offset` 是它在檔案裡的起點 |
| `wallpaper.set` | `{upload}` | `Preferences` | App 的桌布：傳完的圖檔重新編碼成不含中繼資料的 JPEG；回傳的偏好帶著新的 `wallpaper.version`，見下方「桌布」 |
| `wallpaper.clear` | 無 | `Preferences` | 移除桌布；沒有桌布時不改偏好 |
| `wallpaper.get` | `{maxEdge?}` | `Wallpaper \| null` | `{version, dataUrl, width, height}`：JPEG 的 `data:` URL，長邊大於 `maxEdge` 時縮小；沒有桌布時 `null` |
| `shortcuts.status` | 無 | `ShortcutStatus` | 詢問登入 shell 每個指令名稱會執行什麼，見「終端機指令」 |
| `shortcuts.install` | `{dir?, addToPath}` | `ShortcutStatus` | 建立或修復連結；`addToPath` 只在使用者同意時才可為 `true` |
| `shortcuts.uninstall` | 無 | `ShortcutStatus` | 只移除 Claude Manager 自己的連結與 PATH 區塊 |
| `diskLocation.list` | 無 | `DiskLocations` | 帳號的 Linux 磁碟可以放的每個位置，附可用空間與放在那裡的帳號，見「帳號磁碟的位置」 |
| `diskLocation.check` | `{path}` | `DiskFolderCheck` | 使用者選的資料夾能不能放帳號的磁碟，不改變任何東西；不能時回 `disk_location_unusable`。第一次看一個磁碟時，可能要等使用者回答 macOS 的詢問 |
| `diskLocation.recheck` | 無 | `DiskLocations` | 現在就再看一次每個位置，不等幾秒後的那一次；恢復了的，那裡的帳號可以再啟動 |
| `diskLocation.setDefault` | `{to}` | `DiskLocations` | 新帳號的磁碟改放 `to`：檢查同 `diskLocation.check`，並建好專用資料夾。既有帳號留在原處 |
| `diskLocation.relocate` | `{location, path}` | `DiskLocations` | 磁碟換了代號或名稱時，指出 `location` 現在在哪個資料夾；那裡的帳號都能再啟動。那裡還有帳號在執行時回 `busy`（附 `account`）；不是原來的位置時回 `disk_location_unusable`（`not_here`） |
| `backup.create` | `{path, password, overwrite?}` | `{path, summary}` | 把設定寫成加密的備份檔，見「設定備份」 |
| `backup.inspect` | `{path, password}` | `BackupSummary` | 解密並檢查備份，回傳內容摘要，不做任何修改 |
| `backup.restore` | `{path, password}` | `RestoreReport` | 有帳號在執行時回 `busy`；同一份備份還原兩次，第二次不會再改變任何東西 |
| `account.archive.create` | `{instanceId, path, password, overwrite?, withoutBrowser?, withoutCodexWorktrees?, operation?}` | `AccountArchiveCreated` | 匯出一個已停止的帳號副本（`.cmaccount`），見下方「帳號副本」 |
| `account.archive.inspect` | `{path, password, operation?}` | `AccountArchiveSummary` | 解密並檢查整份副本，不解開 |
| `account.archive.import` | `{path, password, operation?}` | `AccountArchiveImported` | 把副本匯入成新的帳號 |
| `account.archive.cancel` | `{operation}` | `null` | 停止名為 `operation` 的匯出、檢查或匯入，它隨後回 `cancelled`；已結束的不算錯誤 |
| `components.list` | 無 | `ComponentInfo[]` | 見「元件」 |
| `components.install` | `{id}` | `ComponentInfo` | 開始安裝後立刻回應（回應的狀態已是進行中），進度以 `component.changed` 送出 |
| `components.cancel` | `{id}` | `ComponentInfo` | 停止進行中的安裝；下載到一半的檔案保留，下次安裝會接續 |
| `components.remove` | `{id}` | `ComponentInfo` | 安裝中，或有帳號正在等待、複製映像時回 `busy` |
| `engine.authorize` | `{instance, engine, isSso?}` | `EngineAuthorization` | 把 Claude Code 登入到引擎的帳號（`docs/engines.md`〈授權〉）；只有 App 的視窗，需要時啟動 Linux，進度在 `engine.authorization` |
| `engine.submitCode` | `{id, code}` | `EngineAuthorization` | 頁面的驗證碼，交給 Claude Code |
| `engine.openPage` | `{id}` | `BrowserStatus` | 在帳號的 Google Chrome 再開一次授權頁 |
| `engine.cancel` | `{id}` | `null` | 放棄；已結束的不變 |
| `engine.refresh` | `{instance}` | `ClaudeEngines` | 現在重新讀兩個登入；沒在執行回 `instance_not_running` |
| `engine.signOut` | `{instance, engine}` | `ClaudeEngines` | `claude auth logout`；不動桌面版 |
| `engine.declineOffer` | `{instance, email?}` | `null` | 對 `engine.offer` 按「以後再說」，`email` 照問題裡的（沒有就省略）；這個桌面版帳號不再自己問。只有 App 的視窗，見 `docs/engines.md`〈登入後的提示〉 |
| `instance.addProvider` | `{instance, provider}` | `InstanceView` | 讓帳號也有 Claude 或 Codex（`provider` 是 `claude` 或 `codex`，見下方「Claude 與 Codex」）；已經有的什麼都不變，但那一家上次沒裝成的再試一次。Linux 執行中時在回應之後接著裝（Claude 裝到哪在 `InstanceStatus.setup`，Codex 在 `InstanceStatus.codex`），停著的下次啟動才裝，不會為此啟動 Linux。App 的視窗與命令列（`cm edit --add`）能叫，插件不能 |
| `instance.removeProvider` | `{instance, provider, deletesRecords?}` | `InstanceView` | 從帳號拿掉 Claude 或 Codex；本來就沒有時回 `provider_missing`。不能拿掉時回 `invalid_request`，`reason` 說為什麼：`only_provider`（只有這一家）、`crew_member`（它的協作成員卡還有沒做完的任務）、`crew_lead`（它當駕駛員正在領一個目標，`goalTitle` 是目標的標題）、`conversations_running`（和它的對話正在回答或等人回答；只是開著的會先結束）。做完才回應：Linux 沒在執行時先啟動它。`deletesRecords`（預設 `false`）連它在 Linux 裡的登入、對話與設定一起刪；不刪就留著，再加回來時還在。沒移除乾淨回 `claude_not_removed` 或 `codex_not_removed`，再叫一次會接著做。App 的視窗與命令列（`cm edit --remove`）能叫，插件不能；`deletesRecords` 只有 App 的視窗能給。見 `docs/codex.md`〈加入與移除〉 |
| `codex.signIn` | `{instance, way}` | `CodexStatus` | 登入帳號的 Codex，需要時啟動 Linux。這個與下面七個都只有 App 的視窗能叫；`way` 是 `browser` 或 `deviceCode`。馬上回應，進度在 `InstanceStatus.codex.signingIn`，沒有另外的事件。正在登入時再叫一次，取代進行中的那一次。見 `docs/codex.md`〈登入〉。帳號沒有 Codex 時，`codex.*` 都回 `provider_missing` |
| `codex.openSignInPage` | `{instance}` | `BrowserStatus` | 在帳號的瀏覽器再開一次這次登入的頁面；沒有在等人登入時回 `not_found` |
| `codex.cancelSignIn` | `{instance}` | `null` | 放棄登入，也拿掉上次失敗的；沒有在登入時什麼都不做 |
| `codex.signOut` | `{instance}` | `CodexStatus` | 登出 Codex（同 `codex logout`）；不動 Claude 的登入。沒在執行回 `instance_not_running` |
| `codex.refresh` | `{instance}` | `CodexStatus` | 現在重新讀 Codex 的登入、模型與額度；先前起不來的服務再啟動一次，還是不行就在 `setup` 裡。沒在執行回 `instance_not_running` |
| `codex.models` | `{instance}` | `CodexModels` | 帳號的 Codex 提供的模型與思考強度，給上次讀到的，不會啟動 Linux：`{instance, models, defaultModel?, readAt?}`，`models` 同 `claude.models` 的 `ModelChoice`，還沒讀過時是空的 |
| `codex.instructions` | `{instance}` | `ClaudeInstructions` | 帳號 Linux 裡 Codex 的 `~/.codex/AGENTS.md`，其餘同 `instructions.get`；見下方「CLAUDE.md 與 AGENTS.md」 |
| `codex.saveInstructions` | `{instance, content, revision}` | `ClaudeInstructions` | 寫回那個檔案，規則同 `instructions.set` |
| `login.dismiss` | `{requestId}` | `null` | 放棄這個登入要求；已結束的要求再放棄一次不算錯誤 |
| `guard.list` | 無 | `GuardItem[]` | Git 防護從共用儲存庫拿掉的東西，最新的在前，最多 200 個，見「Git 防護」 |
| `guard.restore` | `{id}` | `GuardItem` | 放回一個項目；被動過的檔案在那之後又改變時回 `guard_file_changed`，什麼都不改 |
| `mcp.list` | 無 | `McpServers` | 主機設定與各 VM 的最後同步清單；不啟動已停止的 VM，見「主機與 VM 的 MCP 伺服器」 |
| `mcp.setEnabled` | `{server, instance, enabled}` | `McpServer` | 主機來源可對個別帳號開關，內建 `host`（`builtin:hostctl`）除外：每個帳號都有，回 `invalid_request`；VM 來源只接受來源帳號，回寫該 VM 設定，下次 Claude Code 讀取時生效。不認得的 `server` 回 `not_found` |
| `mcp.add` | `NewMcpServer` | `McpServer` | 加入主機共用來源；名稱不合格或已被主機來源使用時回 `invalid_request`，VM 的同名項目不衝突 |
| `mcp.remove` | `{server}` | `null` | 可移除 `manual:` 或 `vm:` 來源；VM project 僅在來源帳號隱藏並停用，不改共用 `.mcp.json`。其他主機來源只能關閉 |
| `auth.status` | 無 | `AuthStatus` | `{state, user?, offlineSince?, server: {url, turnstileUrl}, announcements}`：`state` 是 `signedOut` 或 `signedIn`（登入後離線多久都是）；`offlineSince` 只是資訊，見 `docs/membership.md` |
| `auth.signInOptions` | 無 | `SignInOptions` | `{turnstile, methods}`：寄驗證碼是否需要人機驗證，以及伺服器提供哪些在瀏覽器登入的方式（`{github, google, passkey}`，伺服器沒說時全部 `false`）。不需要登入；伺服器沒有明確回 `false`（舊版伺服器沒有這個端點、426、429、回應壞掉、連不上、5 秒內沒回應）時一律是 `true`，不會失敗，見 `docs/membership.md` |
| `auth.sendCode` | `{email, purpose, turnstileToken}` | `null` | 寄 email 驗證碼；`purpose` 為 `register`／`login`。`auth.signInOptions` 說不需要人機驗證時 `turnstileToken` 是空字串。daemon 只在伺服器最近一次明確回答「關閉」時才送出空字串（還沒問過就先問）；否則不送出，直接回 `turnstile_failed`，和伺服器的回答相同 |
| `auth.register` | `{email, code}` | `AuthStatus` | 註冊並登入；隨即同步一次，把這台電腦既有的帳號登記到伺服器 |
| `auth.login` | `{email, code}` | `AuthStatus` | 同上 |
| `auth.logout` | 無 | `AuthStatus` | 登出並立刻停止所有執行中的帳號 |
| `auth.startWebSignIn` | `{method}` | `{url}` | `method` 是 `github`、`google`、`passkey`。開一個只收一次的 `127.0.0.1` 監聽，回答系統瀏覽器要開的網址；送 `auth.changed`，`webSignIn` 是 `{method, state: "waiting"}`。瀏覽器回來後登入（和 `auth.login` 一樣），或 `webSignIn` 變成 `{state: "failed", problem}`：`access_denied`、`no_verified_email`、`account_banned`、`expired`、`server_error`、`invalid_code`、`timed_out`（10 分鐘）、`server_unreachable`、`not_saved`。再開始一次會結束前一個，見 `docs/membership.md`〈在瀏覽器登入〉 |
| `auth.cancelWebSignIn` | 無 | `AuthStatus` | 不再等瀏覽器（關掉監聽），也清掉失敗的那一個 |
| `auth.passkeys` | 無 | `Passkey[]` | `{id, name, createdAt, lastUsedAt?}`；未登入 `auth_required` |
| `auth.removePasskey` | `{id}` | `null` | 不認得的 `not_found` |
| `auth.addPasskey` | 無 | `{url}` | 伺服器給的一次性頁面（和伺服器同一個 origin），在瀏覽器新增 Passkey；App 不會被告知何時完成，再讀一次 `auth.passkeys` |
| `auth.identities` | 無 | `LinkedIdentity[]` | `{provider, email, createdAt}`：登入過的 GitHub、Google 帳號 |
| `profile.update` | `{username}` | `AuthStatus` | 1–32 字 |
| `profile.setAvatar` | `{image, mime}` | `AuthStatus` | base64 的 PNG／JPEG／WebP，最多 5 MB |
| `profile.removeAvatar` | 無 | `AuthStatus` | |
| `update.status` | 無 | `UpdateStatus` | App 更新的狀態，見 `docs/release.md` |
| `update.check` | 無 | `UpdateStatus` | 立刻向帳號伺服器檢查；失敗時 `state` 為 `failed`（背景的定期檢查失敗只寫 log） |
| `update.download` | 無 | `UpdateStatus` | 開始下載最新版本（中斷後從斷點續傳），進度以 `update.changed` 送出；沒有新版本回 `not_found`，已在下載或已就緒時直接回目前狀態 |
| `update.file` | 無 | `UpdateFile` | `{version, platform, path, sha256, patchFrom?}`：已驗證的下載檔，回答前重算一次雜湊；`patchFrom` 表示它是從這個版本起的差異補丁（`docs/release.md`〈增量更新〉）；只給桌面殼安裝用，webview 叫不到；沒有就緒的更新回 `not_found`，檔案變了回 `update_invalid` |
| `update.withoutPatch` | 無 | `UpdateStatus` | 殼套用補丁失敗時呼叫：捨棄補丁、改下載完整版（同 `update.download`，進度以 `update.changed` 送出）；沒有就緒的補丁回 `not_found`；只給桌面殼，webview 叫不到 |
| `ssh.list` | 無 | `SshAccess[]` | 每個帳號一筆（順序同 `instance.list`）：這台電腦的 `ssh` 能不能連進它的 Linux，見「本機 SSH 連線」 |
| `ssh.enable` | `{instance}` | `SshAccess` | 把帳號寫進使用者的 SSH 設定，並讓它的金鑰進入 Linux；已開啟時再呼叫一次是修復。被拒絕時什麼都不改 |
| `ssh.disable` | `{instance}` | `SshAccess` | 結束該帳號的 SSH 連線，移除它在這台電腦上的設定與金鑰，再移除 Linux 裡的授權；沒開啟時不算錯誤 |
| `ssh.test` | `{instance}` | `SshAccessTest` | 以這台電腦的 `ssh` 實際登入一次並執行 `true`；不啟動帳號 |
| `sshServer.list` | 無 | `SshServer[]` | 登記的 SSH 伺服器，依名稱排序（不分大小寫）；不含任何機密，見「SSH 伺服器」 |
| `sshServer.add` | `NewSshServer` | `SshServer` | `{name, host, port, user, auth, route, hostKey?, note?, accounts?}`；`auth` 是 `password`、`key`、`keyFile`、`generate`（可帶 `installPassword` 自動安裝公鑰）。名稱、位址、連接埠、金鑰或安裝失敗時什麼都不存。成功後送 `sshServer.changed` |
| `sshServer.update` | `UpdateSshServer` | `SshServer` | 帳號以外全部取代；`auth: {kind:"keep"}` 沿用鑰匙圈裡的機密。用舊設定開的連線全部關閉；換了位址或連接埠又沒給 `hostKey` 時，忘記已信任的主機金鑰 |
| `sshServer.remove` | `{server}` | 無 | 刪除伺服器與鑰匙圈項目，結束使用它的背景工作、傳輸、轉發與終端；還有伺服器經它跳板時回 `ssh_server_in_use`（`name`） |
| `sshServer.setAccess` | `{server, accounts}` | `SshServer` | 整份取代可以使用的帳號；被拿掉的帳號在這台伺服器上的工作立即結束 |
| `sshServer.test` | `TestSshServer` | `SshTestResult` | `{server}` 或 `{draft}`，可帶 `acceptHostKey`。主機金鑰不是已信任的就在登入前停下並回傳它（`status` 為 `new`／`changed`）；失敗放在結果的 `error`，不當成請求錯誤 |
| `sshServer.installKey` | `{server, password}` | `SshServer` | 以密碼登入一次，把伺服器的公鑰加進 `~/.ssh/authorized_keys`，再確認金鑰能登入；密碼不保存 |
| `sshServer.scanConfig` | 無 | `SshConfigHost[]` | `~/.ssh/config`（含 `Include`）裡指向單一主機的項目，附金鑰狀態、`known_hosts` 裡的主機金鑰與已登記的同一台 |
| `sshServer.import` | `{hosts, accounts?}` | `SshImportResult[]` | 每台各自匯入，一台失敗不影響其他；daemon 重新讀設定，只採用用戶端給的別名、名稱、密語與密碼 |
| `sshServer.activity` | 無 | `SshServerActivity[]` | 每台伺服器目前的連線數、背景工作、傳輸、終端與轉發；只在記憶體 |
| `sshServer.closeForward` | `{id}` | 無 | 關閉帳號的 Claude 開的轉發 |
| `conversations.status` | 無 | `ConversationSyncStatus[]` | 每個帳號一筆 `{instance, state, projects, error, problem}`：對話同步是否進行中（`off`、`syncing`、`stopped`、`failed`）、看得到幾個專案的對話（算不出來時 `null`）、出錯的原因（`problem`：`folderUnavailable`、`notMounted`、`migrationIncomplete`；`error` 是英文說明）。一個帳號問不到不會讓整個請求失敗，見 `docs/conversation-sync.md`〈狀態〉 |
| `conversations.labels` | `{instance}` | `ConversationLabels` | `{instance, labels}`：使用者給這個帳號的對話取的標題（`title`，沒有時省略）與是否置頂（`pinned`），以 Claude Code 的工作階段 id（`session`）為鍵，存在 App 的資料庫，不寫 Claude Code 的檔案。置頂的在前、依置頂的先後，其餘在後 |
| `conversations.rename` | `{instance, session, title}` | `ConversationLabels` | 去掉前後空白後存下；`null` 或只有空白時刪掉標題，改回自動標題。`session` 不是 UUID 時回 `invalid_request`（參數 `session: invalid`），標題超過 200 字（`title: tooLong`）或含控制字元（`title: invalid`）也是；每個帳號最多 2000 筆（`reason: too_many_labels`）。成功後送 `conversations.labels`。和 Codex 的對話也會告訴 Codex，Linux 停著時等它開了再說；標題裡連續的空白併成一格，拿掉標題時改成第一句話（`docs/codex.md`〈改名、刪除與拿回來〉） |
| `conversations.pin` | `{instance, session, pinned}` | `ConversationLabels` | 置頂排在已置頂的後面；再置頂一次不改順序。沒有標題也沒置頂的那筆會刪掉。成功後送 `conversations.labels` |
| `conversations.delete` | `{instance, session, stop}` | `{removed, isKeptForForks?}` | 永久刪除對話，見 `docs/conversation-sync.md`〈刪除對話〉。帳號的 Linux 沒在執行時回 `instance_not_running`；這台電腦的 Claude Code 或其他帳號開著它時回 `conversation_in_use`（`place: thisComputer`／`account`＋`name`），一律不替它們結束；只有這個帳號的 Linux 開著時，`stop` 為 `false` 回 `conversation_in_use`（`place: linux`），為 `true` 先結束那些 Claude Code 再刪。問不出某處是否開著時回 `guest_unreachable`（`place`，帳號時加 `name`），不刪。`session` 不分大小寫，一律以小寫處理。什麼都沒刪到、也沒有標題、置頂或子對話連結時回 `not_found`；連結（兩個方向）一併忘掉並送 `conversations.indexChanged`。`removed` 是刪掉的檔案與資料夾數。和 Codex 的對話由 Codex 刪，刪掉是 `1`；終端機裡的 `codex exec` 正在跑它時回 `conversation_in_use`（`place: terminal`），`stop` 為 `true` 也一樣；還有從它分出去的對話時，Codex 要留著它，`removed` 是 `0`、`isKeptForForks` 是 `true`：它先離開列表，等那些也刪了再真的刪掉（`docs/codex.md`〈改名、刪除與拿回來〉） |
| `conversations.continueInDesktop` | `{instance, session, stop?}` | `{answer}` | 把對話交給這個帳號開著的 Claude Desktop 接著聊，見 `docs/claude-desktop.md`〈在桌面版繼續〉。先結束這個帳號的 Linux 裡開著它的 Claude Code（Claude Desktop 自己的留著），再以 `desktopOpenUri` 送 `claude://resume?session=<id>`，等它的回答，最多約 70 秒。`answer`：`opened`、`notSignedIn`、`signInExpired`、`refused`、`noRecord`、`atWork`、`declined`、`failed`、`closed`（還沒接就關掉了）、`silent`（40 秒沒有動靜）；`opened` 時那段對話的 host 改成 `endedBy: claude_desktop`，其他回答時就是一般的結束。拒絕時什麼都沒結束，依序是：id 不是 UUID 回 `invalid_request`；帳號沒在執行回 `instance_not_running`；協作的對話、插件的 `claude` 還在跑的對話回 `invalid_request`（`reason: crew`／`plugin`；daemon 剛啟動、還不知道哪些是協作的時候回 `busy`）；開在這台電腦或其他帳號時回 `conversation_in_use`（同 `conversations.delete`），問不出來時回 `guest_unreachable`；在這個帳號裡還在忙而 `stop` 不是 `true` 時回 `conversation_in_use`（`place: linux`）；最後才是 Claude Desktop 沒開，回 `not_found`（`app: claude`），由 App 先打開它再送一次。結束不了（`place: linux`）時不交。從交過去到桌面版自己的 Claude Code 登記為止（`opened` 之後最多再 15 秒），接續同一段對話的 `chat.start`、`terminal.attach` 回 `conversation_in_use`（`place: desktop`），`conversations.inUse` 也答開在這個帳號的桌面版 |
| `conversations.index` | `{instance}` | `ConversationIndex` | 帳號的整份對話列表 `{instance, source, projects, conversations, isArranged, isPartial, readAt}`，見 `docs/conversation-sync.md`〈對話列表〉。對話同步開著時在這台電腦讀（帳號停止時也一樣），`source` 一律 `live`；關著時問執行中的 Linux（`live`），停止或問不到時給上次 Linux 給的列表（`saved`，`readAt` 是那時），從沒問過時 `unknown`、清單是空的。`projects` 是專案資料夾（worktree 併入所屬的 repository），依使用者的順序；`conversations` 新的在前，最多 5000 筆，超過、10 秒內讀不完或有資料夾讀不了時 `isPartial`；只在背景跑過（`claude -p`、Agent SDK）的對話照樣列出並標 `isHeadless`，由 App 決定是否顯示。`provider` 是對話是哪一家，Claude 的不寫；Codex 的來自資料庫，Linux 停著時照樣列（`docs/codex.md`〈對話列表〉）。自訂標題與置頂仍由 `conversations.labels` 提供 |
| `conversations.arrangeProjects` | `{instance, projects}` | 無 | 整份取代使用者排的專案順序（`IndexedProject.path`），空清單改回依最近活動排列。超過 500 個（`projects: tooMany`）、路徑超過 4096 bytes（`tooLong`）、空字串或含控制字元（`invalid`）、重複（`duplicate`）時回 `invalid_request`。有變動時送 `conversations.indexChanged` |
| `conversations.link` | `{instance, session, parent?, title?}` | 無 | 記下子對話 `session` 是從 `parent` 開出來的、開出來時的標題（規則同 `conversations.rename`）；省略 `parent` 時忘掉。id 不是 UUID（`session`／`parent: invalid`）或連到自己（`parent: same`）時回 `invalid_request`。每個帳號最多 5000 筆，超過時丟掉最舊的。有變動時送 `conversations.indexChanged`；`conversations.delete` 刪掉對話時一併忘掉它的連結（兩個方向） |
| `team.agents` | 無 | `HostAgent[]` | 這台電腦上登記的 agent，依登記順序；每個都重新檢查一次（程式在不在、`--version`、Codex 與 Claude Code 是否登入；自訂 agent 只看程式在不在），各自最多 10 秒、同時進行 |
| `team.detectAgents` | 無 | `DetectedHostAgent[]` | `{kind, cli?, program, version?}`：在使用者登入 shell 的 `PATH`（Windows：daemon 的 `PATH`／`PATHEXT`）找到的 `codex`、`claude`、`gemini`、`agy`（Antigravity CLI），再依目錄順序列出找到的 agent CLI（`kind: cli`，`cli` 是一筆 `AgentCli`，見下一列；名稱和其他工具重複的要在輸出看到辨識字樣，見 `docs/delegation.md`〈agent CLI 目錄〉），附 `--version` 的第一行，各程式同時檢查。指向 Claude Manager 自己的 `cm`（`claudeN` 連結）的不列。不登記任何東西 |
| `team.agentCatalog` | 無 | `AgentCli[]` | `{id, name, takesModel?, listsModels?, efforts?, effortNeedsModel?}`：daemon 能以無人值守模式執行的 agent CLI，依名稱排序；給手動登記的類型選單。後四個說它一次執行能選什麼，沒有的就不出現：`takesModel` 能指定模型；`listsModels` 能用 `team.agentOptions` 問出模型清單，不能的由使用者填名稱；`efforts` 是它認得的推理強度，由低到高，某個模型可能少幾級；`effortNeedsModel` 是強度只能和模型一起指定。每個 CLI 的依據見 `docs/delegation.md`〈目錄 CLI 的模型與推理強度〉 |
| `team.addAgent` | `NewHostAgent` | `HostAgent` | `{name, kind, cli?, program, args?, model?, effort?, concurrency?, codexHome?}`（`codexHome` 只有 `codex` 能給、要是絕對路徑；`concurrency` 預設 1；`cli` 是 `kind: cli` 的目錄 id，只有它要給、而且必須是目錄裡的，否則回 `invalid_request`；`cli` agent 不接受 `args`；`model`、`effort` 只有它的 `AgentCli` 說能選的才接受：`model` 是英數字開頭、只有英數字與 `._:-[]/@+~=,`、128 字元內的一個名稱，`effort` 是它認得的詞，`effortNeedsModel` 的要連 `model` 一起給。不問它的清單：清單沒有的名稱也能用，對不對由 CLI 說）。`program` 不是存在、可執行的一般檔案的絕對路徑，名稱空白、超過 60 字元或已被使用（ASCII 不分大小寫），非 `custom` 帶了 `args`，`custom` 帶了 `model`，Codex、Claude Code、Antigravity CLI 的 `model` 不在 `team.agentOptions` 列出的模型裡、`effort` 不是那個模型（沒給 `model` 時是預設模型）接受的強度、或清單讀不到卻帶了 `model` 或 `effort`，Gemini CLI 帶了 `model` 或 `effort`，`custom` 帶了 `effort`，`concurrency` 是 0 時回 `invalid_request`。`concurrency` 沒有上限。登記前檢查一次（同 `team.agents`），成功後送 `team.agents` |
| `team.updateAgent` | `UpdateHostAgent` | `HostAgent` | `{agent, name, program, args, model?, effort?, concurrency, codexHome?}`：除了 id 與 `kind` 全部取代，規則同 `team.addAgent`；不認得的 agent 回 `not_found`。正在進行的任務用開始時的設定，下一次執行才用新的 |
| `team.removeAgent` | `{agent}` | 無 | 它有任務在跑時回 `invalid_request`。移除後送 `team.agents`，它的成員卡跟著消失；它做過的任務保留。不認得的 agent 回 `not_found` |
| `team.checkAgent` | `{agent}` | `HostAgent` | 只重新檢查這一個（同 `team.agents`），送 `team.agents`；檢查沒有問題時，它因用量上限的休息一併結束（同 `crew.endRest`） |
| `team.agentOptions` | `AgentOptionsQuery` | `AgentOptions` | `{kind, cli?, program, refresh, codexHome?}` → `{models: [{id, label, description?, efforts, defaultEffort?, isDefault}], problem?}`：直接問 agent 本身提供哪些模型與推理強度，登記前也能用。`cli` 是 `kind: cli` 的目錄 id，只有它要給、而且必須是目錄裡的（否則回 `invalid_request`，`param` 是 `cli`）。`codexHome` 只有 `codex` 能給、要是絕對路徑（否則回 `invalid_request`，`param` 是 `codexHome`）：列那個 `CODEX_HOME` 的登入提供的模型，沒給時是 Codex 自己的。Codex：執行 `<program> app-server`，依序送 `initialize`、`initialized`、`model/list`（跟著 `nextCursor` 最多 5 頁），略過 `hidden` 的模型。Claude Code：在空的暫存資料夾執行 `<program> -p --input-format stream-json --output-format stream-json --verbose --strict-mcp-config --no-session-persistence`，送 `initialize` 控制請求，只讀回應裡的 `models`（回應也帶帳號資料，一律不讀、不記、不存），不送任何訊息、不消耗用量。Antigravity CLI：執行 `<program> models`（每行 `<id><Tab><名稱>`）與 `<program> --help`（每個模型的強度取自 `--effort` 那行括號內的值），不建立對話、不消耗用量，沒有標出預設模型。目錄 CLI：在空的暫存資料夾執行它列出模型的指令（`docs/delegation.md`〈目錄 CLI 的模型與推理強度〉），最多 3000 個；`efforts` 是清單說的，清單沒說時是這個 CLI 認得的全部；沒有這種指令的（`listsModels` 沒有出現）`models` 是空的、也沒有 `problem`。每次最多 15 秒，結束後整個程序樹一起結束；每種 kind（目錄 CLI 是每個 CLI）、程式與 `codexHome` 的答案保留 5 分鐘，`refresh` 時重問。Gemini CLI 與 `custom` 的 `models` 是空的，`problem` 說明它沒有提供模型清單。`program` 不是絕對路徑時回 `invalid_request`；找不到、不是可執行檔、逾時、沒登入、讀不懂時 `problem` 依介面語言說明 |
| `chatHost.list` | `{instance?, after?}` | `ChatHost[]` | daemon 保管的對話分頁，每個角色的狀態、`first`／`next`、尺寸與有沒有觀看者；App 啟動與重新連上後先叫。沒給 `instance` 時是所有帳號的，見下方「保管中的對話分頁」。一次回覆約 8 MiB 為限（2026-12-23）：執行中的全部在第一次，已結束的從最新建立的放起；放不下時其中一個 host 帶 `next`，以它當 `after` 再問，直到沒有 `next`。讀不懂的 `after` 回 `invalid_request` |
| `chatHost.create` | `{instance, cwd, record, provider?}` | `ChatHost` | 開對話分頁時建立 host；之後兩個角色以帶 `host` 的 `terminal.attach` 開啟。`provider`（`claude` 或 `codex`）是裡面的對話是哪一家，沒給時有 Claude 就是 Claude、否則是 Codex；帳號沒有時回 `provider_missing`。`cwd` 不在共用給帳號的資料夾內時錯誤同 `terminal.attach`；已有 32 個時回 `busy` |
| `chatHost.update` | `{host, record, revision}` | `ChatHost` | host 仍在 `revision` 時整份取代 `record`，`revision` 隨之改變；不符時什麼都不改，回 `conflict`（見下方） |
| `chatHost.end` | `{host}` | `null` | 關分頁：結束兩個程式，刪掉 host、`record` 與圖片，之後送 `chatHost.removed` |
| `chatHost.putImage` | `{host, data}` | `{id, mediaType}` | 草稿與等待中訊息的相片，跟著 host 保存：`data` 是 PNG、JPEG、GIF 或 WebP 的 base64，依檔頭判斷，原樣保存、不重新編碼 |
| `chatHost.image` | `{host, image}` | `{id, mediaType, data}` | 取回保存的圖片（base64） |
| `chatHost.dropImage` | `{host, image}` | `null` | 刪掉一張圖片 |
| `deskNotice.list` | 無 | `DeskNotices` | App 自己的通知小窗現在該顯示的整份清單；連上後先叫（`snapshot` 不含它），之後跟著 `deskNotice.changed`。四個 `deskNotice.*` 都只給這台電腦的 App，見 `docs/daemon-chat/remote.md`〈桌面的通知小窗〉 |
| `deskNotice.dismiss` | `{ids, isSeen?}` | `null` | 卡片離開小窗；還要處理的事在 App 裡照舊。`isSeen`：讀過了，做完的對話同 `chat.seen`。最多 200 個，不認得的 id 略過 |
| `deskNotice.setQuiet` | `{until?}` | `Preferences` | 免打擾：`hour`（一小時）、`morning`（下一個早上 8 點），不帶就是現在結束 |
| `deskNotice.setSight` | `{window, isFront?, chats?, project?, goal?}` | `null` | 這個視窗在前面（`isFront`）時正顯示什麼，看得到的不彈卡片；只帶 `window` 表示它不在前面了。連線結束就忘掉 |
| `remote.status` | 無 | `RemoteStatus` | 手機遙控的開關、到中繼伺服器的連線、配對過的手機與進行中的配對；App 連上後先叫（`snapshot` 不含它），之後跟著 `remote.changed`。見下方「手機遙控」 |
| `remote.setEnabled` | `{enabled}` | `RemoteStatus` | 改 `phoneRemote` 偏好。關閉時先告訴在線的手機再斷線，配對保留；不需要登入。只收 `gui` |
| `remote.reconnect` | 無 | `null` | 連線在 `replaced`、`retrying`、`keychainFailed` 時立刻再試，其他狀態什麼都不做 |
| `remote.pairBegin` | 無 | `{qr, expiresAt}` | 加入手機：新的 QR 碼文字與到期時間，作廢進行中的配對；之後送 `remote.pairing {state: waiting}`。`qr` 是機密。只收 `gui` |
| `remote.pairCancel` | 無 | `null` | 結束進行中的配對（要求配對的手機收到拒絕），沒有時什麼都不做。只收 `gui` |
| `remote.pairAnswer` | `{allow, canUseFullAccess?}` | `PairingView` | 允許或拒絕 `requested` 的手機，回 `paired` 或 `refused`；`canUseFullAccess: true` 讓它加入時就開著完整訪問權限（先經〈系統驗證〉）。允許只收要求那個 QR 碼的同一條連線。只收 `gui` |
| `remote.phoneSet` | `{phone, name?, canSend?, canAnswer?, canUseFullAccess?, canStartStop?, canUseTerminal?}` | `PairedPhone` | 在這台電腦改名，或改這支手機的五個開關；沒給的不變，手機的下一個請求就照新的；任何一個開關從關打開先經〈系統驗證〉。只收 `gui` |
| `remote.phoneRemove` | `{phone, signOut?}` | `{isSignedOut}` | 移除手機；`signOut`（「手機遺失」，省略時為 `true`）另外請伺服器讓它登出，沒成功時留下 `signOutFailed` 提醒。只收 `gui` |
| `remote.activity` | `{phone, limit?}` | `RemoteActivity[]` | 這支手機最近的操作，新的在前，最多 50 筆 |
| `remote.noticeDismiss` | `{device}` | `null` | 收起一則提醒，手機照舊。只收 `gui` |
| `remote.phoneSignOut` | `{device}` | `{isSignedOut}` | 請伺服器讓提醒裡的手機登出（配對在這裡的先移除）；沒成功時提醒留著，可以再試。只收 `gui` |
| `remote.phoneTerminalEnd` | `{phone, host}` | `null` | 讓這支手機離開這個 host 的終端機（它的串流以 `ended{closedOnComputer}` 結束），手機可以再打開；沒開著時什麼都不做。只收 `gui`（2026-12-09，第三期） |
| `voice.start` | `StartVoice` `{session}` | `null` | 語音輸入開始一段辨識，daemon 立刻連上火山引擎；`session` 是 App 產生的 UUID。另一段進行中時回 `busy`，沒有辨識金鑰時回 `voice_not_configured`。細節見 [voice-input.md](voice-input.md)〈協定〉 |
| `voice.audio` | `VoiceAudio` `{session, seq, pcm}` | `null` | 一段 PCM16 LE、16 kHz 單聲道的錄音（base64，解碼後最多 64 KiB）；`seq` 從 0 連續，跳號或重複回 `invalid_request`（`expected`）；這段已失敗時回它的錯誤；累計超過 10 分鐘回 `voice_too_long` |
| `voice.finish` | `FinishVoice` `{session, style?}` | `VoiceResult` | 結束錄音、等最終辨識（最後一包後 15 秒）、依風格潤色；潤色失敗不算錯誤，回辨識原文與 `polishError` |
| `voice.cancel` | `VoiceTarget` `{session}` | `null` | 放棄這一段（等待中的 `voice.finish` 回 `cancelled`）；不認得的 session 什麼都不做 |
| `voice.polish` | `PolishVoice` `{text, style?}` | `VoiceResult` | 只潤色（設定頁的「試試看」），`text` 最多 64 KiB |
| `voice.test` | `TestVoice` `{part}` | `VoiceTest` `{ok, message, latencyMs}` | 以存著的金鑰測試 `asr`（送半秒靜音）或 `llm`（潤色一句範例）；失敗時 `message` 是 App 語言的說明 |
| `voice.status` | 無 | `VoiceStatus` `{hasAsrKey, hasLlmKey, builtinStyles}` | 金鑰存了沒有（從不回傳金鑰），以及內建風格在 App 目前語言的文字 `[{id, prompt}]` |
| `voice.setKey` | `SetVoiceKey` `{part, key}` | `VoiceStatus` | 存入金鑰（Keychain `voice:asr`／`voice:llm`），`key: null` 時刪除；`key` 必填 |
| `voice.models` | `ListVoiceModels` `{protocol, baseUrl}` | `VoiceModels` `{models: [{id, name?, ownedBy?, created?}]}` | 潤色服務列出的聊天模型（表單目前的協定與位址、存著的金鑰、偏好的代理）；不提供清單時回 `voice_models_unsupported`，見 [voice-input.md](voice-input.md)〈模型清單〉 |
| `chat.hello` | `ChatHello` `{protocol, capabilities}` | `ChatHelloReply` | 聊天合約的版本與這個用戶端能用的能力（0.1.56 起不再帶開關的 `engine`：每個分頁都走 daemon 的引擎）。其他 `chat.*` 都依它給的能力檢查，見下方「daemon 執行的對話」 |
| `chat.list` | `ChatListQuery` `{instance?, cursor?, limit?}` | `ChatListPage` `{live, recent, cursor?}` | 所有開著的對話（不分頁），加上一頁最近的對話（預設 50、最多 200） |
| `chat.items` | `ChatItemsQuery` `{chat, cursor, limit?}` | `ChatItemsPage` `{items, earlier?}` | 快照或上一頁 `earlier` 之前的項目：先記憶體，再 Claude Code 的紀錄 |
| `chat.itemText` | `ItemTextQuery` `{chat, item, offset}` | `ItemTextPage` `{text, next?}` | 項目裡放不下的全文，每頁 256 KiB；daemon 為了省記憶體放掉的全文改從 Claude Code 的紀錄讀，內容與分頁和放掉前相同。紀錄裡沒有逐字相同的那段時回 `not_found`（`what: text`、`reason: notInRecord`），沒有這個項目時是 `what: item`（見下方「daemon 執行的對話」） |
| `chat.image` | `ChatImageQuery` `{chat, image, offset}` | `ChatImageChunk` `{mediaType, data, next?}` | 項目裡圖片的原圖，每塊 512 KiB（base64） |
| `chat.addImage` | `AddChatImage` `{instance, data, upload?, offset?, total?}` | `ChatImageAdded` `{id, image, next?}` | 給之後 `send`／`chat.start` 用的圖片，id 10 分鐘內、用一次；有 `imageParts` 能力時可分段（見下方） |
| `chat.addFile` | `AddChatFile` `{instance, name, data, upload?, offset?, total?}` | `ChatFileAdded` `{id, next?, path?}` | 訊息的附件寫進執行中帳號的 Linux，訊息逐行寫它的路徑；整個或分段（見下方）。只收 `gui` 用戶端 |
| `chat.start` | `StartChat` | `ChatStarted` `{chat, host?}` | 開新對話或接續舊的；`provider?` 是哪一家（`docs/codex.md`〈一段對話是哪一家〉）；桌面的分頁帶 `host`、`resume?`、`size?`、`parent?`、`worktreeStart?`，這時第一則訊息可以空；`bypass` 要 `confirmDangerous: true` |
| `chat.command` | `ChatCommand` `{chat, key, action, viewer?}` | `ChatCommandResult` | `send`、`stop`、`answer`、`setMode`、`setModel`、`setEffort`、`unqueue`、`retry`（桌面）；同一個 `key` 一小時內重送拿到第一次的結果 |
| `chat.seen` | `{chat}` | `null` | 使用者看過了：所有檢視者的 `isUnseen` 一起消失 |
| `chat.desktop` | `{chat}` | `ChatDesktop` | 只有桌面顯示的狀態：組織、用量、context、MCP、計畫、斜線指令、建議、快速模式與輸出風格、Ultracode、背景任務。只收 `gui` 用戶端 |
| `chat.desktopCommand` | `ChatDesktopCommand` `{chat, key, action}` | `null` | `setUltracode`、`setFast`、`setOutputStyle`、`stopTask`、`reconnectMcp`、`refresh {what}`、`answerAppRequest`。只收 `gui` 用戶端 |
| `chat.ask` | `AskChat` `{chat, question}` | `ChatAskAnswer` `{replies}` | 問對話的 bridge 一個問題（bridge 指令去掉 `requestId`），回答是 bridge 原樣的那幾行。只收 `gui` 用戶端 |
| `chat.sendState` | `ChatSendQuery` `{chat, key}` | `ChatSendState` `{state, epoch}` | 送出途中斷了線、沒聽到回答的那則訊息後來怎樣，以它送出時的 `key` 問：`waiting`（在佇列上，等人按了才送的也算）、`taken`（收下了）、`withdrawn`（在佇列上被收回，哪裡都沒去）、`unknown`（沒聽過）。記錄只記得自己收過的 `key`，也只記一小時：`epoch` 和送出時不同，或過了一小時，`unknown` 就不代表沒收到。只收 `gui` 用戶端 |
| `chat.subSessionModels` | `{chat}` | `SubSessionModels` `{open, others}` | 這段對話開著幾段子對話、其中幾段的模型或強度和它自己不同（已經在等著換過來的不算）。只收 `gui` 用戶端 |
| `chat.switchSubSessions` | `{chat}` | `SubSessionSwitches` `{sessions}` | 讓開著的子對話換成這段對話自己的模型與強度，正忙的等這一輪結束；每段一列 `{session, title, outcome, reason?, said?}`，`outcome` 是 `switched`、`already`、`waiting`、`modelOnly`、`failed`、`closed`。規則見 `docs/daemon-chat/remote.md`〈子對話（P3）〉。閒著的都有了結果才回，最久 100 秒。只收 `gui` 用戶端 |
| `chat.runningTasks` | `RunningTasksQuery` `{instance}` | `ChatRunningTasks[]` | 這個帳號每段 daemon 執行中、有任務在跑的對話，各自在跑的任務（同 `chat.tasks`）；之後的變化看 `chat.tasks`。只收 `gui` 用戶端 |
| `chat.promptHistory` | `PromptHistoryQuery` `{instance, folder, session?, after?}` | `PromptHistoryPage` `{prompts, next?}` | Claude Code 自己的輸入歷史裡在 `folder` 送出的那些，新的在前，一頁最多 25 則，給訊息框的 ↑↓（見下方〈訊息框的 ↑↓〉）。只收 `gui` 用戶端 |
| `terminal.attach` | `AttachParams`，可加 `host` | `{sessionId}` | 串流方法，見下方 |
| `chatHost.attach` | `{host, role, after?}` | `{}` | 串流方法：再次接上保管中的工作階段，先重播再即時輸出，見下方 |
| `chat.watch` | `WatchChat` `{chat, epoch?, after?, viewer}` | `ChatWatching` `{viewer}` | 串流方法：一個視窗位置成為一段對話的檢視者，先快照或漏掉的事件，再即時，見下方 |
| `logs.tail` | `{lines, follow}` | `{}` | 串流方法，見下方 |
| `ssh.connect` | `{instance}` | `{}` | 串流方法：連到帳號 Linux 裡 SSH 伺服器的位元組串流，見下方 |
| `desktop.open` | `{instance, app?}` | `{}` | 串流方法：帳號 Linux 裡的 Claude Desktop（或帳號的 Google Chrome），需要時先開機與安裝，之後是它視窗的位元組，見下方 |
| `sshServer.terminal` | `{server, tty}` | `{}` | 串流方法：在登記的 SSH 伺服器開登入 shell（PTY），見下方 |

### CLI 的 `--json`

下面的指令加上 `--json` 時，把方法的回應原樣印成 JSON，給腳本讀：欄位名稱、時間與空值的寫法就是協定的，不隨介面語言改變；清單沒有項目時印出 `[]`。

| 指令 | 印出的回應 |
|---|---|
| `cm list --json` | `instance.list` |
| `cm folder list --json` | `folder.list`。`instances`（能存取的帳號）與 `readOnly`（其中只能讀取的）是帳號 id，對照 `cm list --json` 的 `instance.id`；`path` 是解析過符號連結的完整路徑，Windows 上開頭是 `\\?\` |
| `cm proxy list --json` | `proxy.list`。只說有沒有帳密（`hasCredentials`），不含帳密本身；`frontId` 是先經過的代理伺服器的 `id` |
| `cm components list --json` | `components.list`，見「元件」 |
| `cm config list --json` | `prefs.get`：所有偏好（`docs/data-model.md`〈`preferences`〉），比不加 `--json` 時多。名稱是協定的，不是 `cm config get`／`set` 用的，例如 `idle-stop-minutes` 是 `idleStopMinutes`、`hide-dock-icon` 是 `hideIconInBackground`、`default.memory` 是 `defaultResources.memoryMib`（以 MiB 計） |

`cm mcp list`、`cm guard list`、`cm plugins list`、`cm port list` 與 `cm ssh list` 也有 `--json`。

### 共用資料夾不重疊

`folder.add` 先取得標準路徑，再和現有的共用資料夾比對：

| 情況 | 結果 |
|---|---|
| 路徑就是某個共用資料夾 | 把帳號加進它的存取清單 |
| 路徑在某個共用資料夾裡，且所有指定帳號都已能存取那個資料夾 | 不建立新的共用，直接回傳外層資料夾的 `FolderView` |
| 路徑在某個共用資料夾裡，但有帳號還不能存取 | 回 `folder_inside_shared`（`path`、`folder`、`accounts`）；用戶端徵得同意後，改用外層資料夾的路徑再呼叫一次 |
| 路徑裡有共用資料夾，沒有 `replace` | 回 `folder_contains_shared`（`path`、`folders`、`count`），什麼都不改 |
| 路徑裡有共用資料夾，且 `replace: true` | 在同一個交易中建立新資料夾、刪除裡面的共用資料夾；存取清單是指定帳號加上原本所有能存取它們的帳號。先送出被取代資料夾的 `folder.removed`，再送 `folder.changed` |
| 都沒有重疊 | 建立新的共用資料夾 |

- 規劃與修改在同一次資料庫呼叫中完成，同時送來的請求不會造成重疊。
- 舊版留下的重疊資料夾不會自動合併；路徑落在多個外層資料夾時，以最內層為準。
- `folder.check` 與 `folder_not_shared` 的 `suggestion`：路徑在別的共用資料夾裡時，建議那個資料夾；否則依序考慮 git 根目錄與路徑本身，優先選不會取代其他共用資料夾的那一個。

### 帳號自己的資料夾（這臺電腦）

`folder.workspace {instance}` 給不需要專案的對話（例如排解這台電腦的問題）一個工作的地方：Claude 仍在帳號的 Linux 裡執行，但產生的檔案在這台電腦的 Finder／檔案總管看得到。

- 位置：`<家目錄>/Claude Manager/<帳號名稱>`。名稱裡 Windows 或 macOS 不接受的字元（`/ \ : * ? " < > |` 與控制字元）換成 `_`，去掉開頭與結尾的點和空白，Windows 保留的裝置名稱（`CON`、`NUL`、`COM1` 等）前面加 `_`；什麼都不剩時用帳號指令（`claude1`）。
- 路徑已經存在、已有共用資料夾或另一個帳號記錄了這個路徑（大小寫不分）時，改用 `<名稱> 2`、`<名稱> 3`……，不會用到別人的檔案。
- 資料夾以一般使用者資料夾的權限建立（macOS 0755 減去 umask；Windows 繼承使用者資料夾的權限），`Claude Manager` 不存在時一併建立。
- 選定的路徑記在資料庫（`docs/data-model.md`〈帳號自己的資料夾〉）。之後一律用它：帳號改名後不變；資料夾被刪除時在原處重新建立並接受新的資料夾身分；不再共用（`folder.remove`）後再次呼叫，會重新共用同一個路徑。路徑若改指向別處（例如換成連結）回 `folder_changed`。
- 共用方式和 `folder.add` 相同：只給這個帳號、可以修改，送出 `folder.changed` 並在回應前套用到執行中的帳號。再次呼叫而沒有任何改變時，直接回傳 `FolderView`，不送事件。
- 不擴大任何帳號的存取：路徑在共用資料夾裡（不論共用給誰），或裡面有共用資料夾時，回 `workspace_overlaps_shared`（`path`、`folder`、`account`），不建立資料夾也不改任何設定。資料夾規則不允許時回 `folder_forbidden`；已達共用上限時回 `too_many_folders`。
- 刪除帳號時記錄跟著刪除，資料夾與裡面的檔案留在磁碟上，共用清單裡的那一筆變成沒有帳號、沒有 `workspaceOf` 的一般資料夾。

### 可以修改共用資料夾的帳號

能存取共用資料夾的帳號預設都可以修改它，所以多個帳號可以同時在同一個專案裡開發；`FolderView.readOnly` 列出的帳號在 Linux 裡看到的是唯讀。可寫的帳號能在資料夾裡放進其他帳號（或 Mac）之後會執行的東西，所以 Mac 端有 Git 防護（見 `docs/git-guard.md`）；只能讀取的帳號也從不會被自動改成可以修改：

| 情況 | 能否修改 |
|---|---|
| `folder.add` 建立新的共用資料夾 | 列出的帳號都可以修改 |
| `folder.add` 以 `replace` 取代裡面的資料夾 | 列出的帳號與被取代資料夾的帳號都能存取；在任何一個被取代的資料夾裡只能讀取的帳號，在新的資料夾也只能讀取 |
| `folder.add` 把帳號加進已共用的資料夾 | 新加入的帳號可以修改；原本就能存取的帳號不變 |
| `folder.setAccess` | 留下的帳號不變，新加入的帳號可以修改；拿掉的帳號失去存取權（刪除帳號也一樣） |
| `folder.setReadOnly {id, instance, readOnly}` | `instance` 必須能存取這個資料夾，否則回 `folder_not_shared`（`path`、`account`） |
| 還原備份 | 原本就能存取的帳號不變；新加入的帳號依備份的 `readOnly`（見 `docs/data-model.md`「設定備份」） |

- 變更在回應之前就套用到執行中的帳號（裝置的分享與 Linux 裡的 bind 都改成唯讀或可寫，見 `docs/instance.md`）。
- 舊版留下的巢狀資料夾，帳號只拿到最外層那個，唯讀與否依帳號在最外層資料夾的設定。
- 多個帳號同時修改（使用者的決定，2026-11-08：只提示，不阻擋）：
  - 每個帳號的寫入都直接落在 Mac 上的同一個資料夾。macOS 版經 virtio-fs，項目與屬性快取 1 秒，所以對方最多約 1 秒後看得到；Windows 版經 SFTP，sshfs 名稱快取 1 秒、屬性 0.1 秒，新建的檔案與檔案內容立即看得到，大小、修改時間與刪除最多約 0.1 秒後看得到（`docs/vm.md`〈Windows：共用資料夾裡的 git〉）。
  - 「不存在才建立」的檔案（`O_EXCL`，git 的 `index.lock` 等鎖檔就是這樣建立）在 Mac／Windows 上原子完成，兩個帳號同時執行 git 時，後者會收到鎖檔已存在的錯誤。
  - `flock`／`fcntl` 鎖只在各自的 Linux 裡有效；同一個檔案同時被修改時，後存的會蓋過先存的。介面在有兩個以上帳號可以修改時提示這一點，並建議各自用不同的 git 分支或 worktree。

### 終端機指令

帳號有哪一家，就有哪一家的指令：有 Claude 的是 `claude<slot>`，有 Codex 的是 `codex<slot>`，兩家都有就兩個都有。另有管理用的 `cm`。它們都是指向 `cm` 程式的 symlink，放在同一個資料夾。

- **連結的目標**：daemon 執行檔旁邊的 `cm`（解開 symlink 後的真實路徑）。App 內是 `…/Claude Manager.app/Contents/MacOS/cm`，開發時是 `target/<profile>/cm`。
- **預設資料夾**：正式版 `~/.local/bin`；開發版 `~/.local/share/dev.zoe.claude-manager.dev/bin`，兩個 profile 不會互相干擾。
- **名稱上的檔案分成四種**：

  | 狀態（`LinkState`） | 意思 | 安裝時 | 移除時 |
  |---|---|---|---|
  | `missing` | 沒有東西 | 建立連結 | 不動 |
  | `installed` | 指向這個 `cm` 的連結 | 不動 | 刪除 |
  | `broken` | 指向安裝時記錄的 `cm` 位置（例如 App 搬家後），或指向這個 `cm` 但它已不存在 | 以改名方式換成新連結 | 刪除 |
  | `conflict` | 其他任何東西 | 回 `shortcut_conflict`，什麼都不改 | 不動 |

- **怎麼認出自己的連結**：只看連結指向哪裡，不看名稱。安裝時把 `cm` 的位置記在偏好裡；連結指向它（或指向目前的 `cm`）才算 Claude Manager 的。別的工具留下、同樣叫 `cm` 的懸空連結一律不碰。
- **安裝**：
  - 先檢查資料夾（屬於使用者、其他人不能寫入，否則回 `shortcut_dir_not_writable`）、所有名稱有沒有衝突，以及要改的啟動檔；全部通過才開始修改。
  - 先完成新的安裝，再拆掉舊的：資料夾換了（以實際路徑比對，不看拼法）就移除舊資料夾裡自己的連結與舊的 PATH 區塊；登入 shell 換了、區塊要寫到另一個啟動檔時，也把舊檔裡的區塊移走。
  - 中途失敗時，移除這次剛建立的連結。
- **管理指令的名稱**：`cm` 已被其他程式、alias 或 function 使用時，改用 `claude-manager`（Claude Manager 自己在別的資料夾的 `cm` 不算）；安裝在同一個資料夾時名稱不變。
- **安裝狀態**存在偏好 `shortcuts`（見 `docs/data-model.md`）。安裝後：
  - 新增或刪除帳號、替帳號加入或移除其中一家時，自動建立或刪除那幾個連結。
  - daemon 每次啟動時（開始服務前）修復連結：補上缺少的、換掉 `broken` 的、刪除已不存在帳號的連結；`conflict` 只記 log。所有連結都更新後，把 `cm` 的新位置記下來。
- **PATH 與衝突偵測**：
  - 從使用者資料庫（`getpwuid`，不看 `$SHELL`）取得登入 shell，以 `<shell> -l -i -c <script>` 執行；zsh、bash 另加 `+m` 關掉 job control。
  - 子程序在新的 session 中執行（沒有控制終端機），stdin 為 `/dev/null`，最多 5 秒、輸出上限 1 MiB；結束或逾時後，它在背景啟動的程序也一併結束。
  - 環境只有 `HOME`、`USER`、`LOGNAME`、`SHELL`、`PATH=/usr/bin:/bin:/usr/sbin:/sbin`、`TERM=xterm-256color`（和 Terminal 相同，避免啟動檔對 `dumb` 提早結束）、`LANG`／`LC_ALL=en_US.UTF-8` 與 `TMPDIR`。
  - script 用每次隨機產生的標記框住輸出，只讀標記之間的 `$PATH` 與每個名稱的 `type -a`。
  - 只支援 zsh、bash、fish；其他 shell 回報 `shellProblem: "unsupported"`。
- **PATH 區塊**（只有 `addToPath: true` 時；資料夾已在 PATH 中就不加）：

  ```sh
  # >>> claude-manager >>>
  export PATH="$HOME/.local/bin:$PATH"
  # <<< claude-manager <<<
  ```

  - 寫入位置：
    - zsh：`${ZDOTDIR:-$HOME}/.zshrc`。
    - bash：`~/.bash_profile`、`~/.bash_login`、`~/.profile` 中第一個存在的；都不存在時建立 `~/.bash_profile`。
    - fish：`<fish 設定資料夾>/conf.d/claude-manager.fish`，內容為 `set -gx PATH "$HOME/…" $PATH`。
  - 資料夾在家目錄裡時寫成 `$HOME/…`，開發版的資料夾也一樣。
  - 只會附加在檔案最後；已有完全相同的區塊就不再加。
  - 移除時只刪掉完全相同的三行，其他位元組不變；檔案原本沒有結尾換行時也能還原。檔案是 Claude Manager 建立的，移除後變成空檔就刪除。
  - 以暫存檔加改名的方式寫入，保留原本的檔案權限。
  - 檔案是指向家目錄以外的 symlink、不是一般檔案、屬於其他使用者、超過 1 MiB、有其他硬連結或無法寫入時，回 `shell_config_not_writable`（`file`、`dir`）；加入與移除區塊都適用。
  - 登入 shell 不是 zsh、bash、fish 時，回 `shortcut_dir_not_on_path`（`dir`、`shell`）。

`ShortcutStatus`：

```json
{
  "installed": true,
  "dir": "/Users/me/.local/bin",
  "managerName": "cm",
  "shell": "/bin/zsh",
  "dirOnPath": true,
  "shellProblem": null,
  "rcFile": "/Users/me/.zshrc",
  "commands": [
    {"name": "cm", "instance": null, "link": "installed", "resolution": {"kind": "ours"}},
    {"name": "claude1", "instance": "0192…", "link": "installed",
     "resolution": {"kind": "alias", "definition": "ssh old-vm claude"}}
  ]
}
```

- `dirOnPath`、`resolution` 在無法詢問 shell 時為 `null`，原因放在 `shellProblem`（`unsupported`、`timedOut`、`failed`）。
- `resolution.kind`：`ours`（新的終端機會執行這個連結）、`notFound`，或會先被執行的 `alias`（`definition`）、`function`（`file?`）、`builtin`、`keyword`、`program`（`path`）。

### 診斷

`system.doctor` 回傳 `Check[]`，依下表順序，每個檢查一筆；`disk_location` 與 `disk_location_encryption` 是每個位置各一筆（依路徑排列），沒有用過其他位置時就沒有：

```json
{"id": "disk_space", "status": "warning", "outcome": "low", "params": {"free": "25"}, "fix": null}
```

| `id` | 檢查內容 | `outcome` |
|---|---|---|
| `daemon` | 背景服務在執行，協定版本相同 | `ok`；用戶端另外產生 `unreachable`、`version_differs` |
| `data_dir` | 資料夾與 `run/` 為 0700、socket 為 0600，擁有者是使用者 | `ok`、`insecure`、`wrong_owner`、`unreadable` |
| `disk_space` | 資料所在磁碟的可用空間：少於 30 GiB 警告、少於 10 GiB 錯誤 | `ok`、`low`、`critical`、`unknown` |
| `disk_location` | 放帳號磁碟的其他位置（`docs/data-model.md`〈帳號磁碟的位置〉）在不在、讀不讀得到，以及所在磁碟的可用空間（標準同 `disk_space`）。沒有帳號的磁碟在那裡、新帳號也不放那裡時，有問題也只是提示。已刪除的帳號還有東西留在那裡時，另有一筆 `leftover`（提示） | `ok`、`low`、`critical`、`missing`（不在、沒有回應，或已經不是同一個位置）、`denied`、`leftover`、`unknown` |
| `filevault` | 資料所在磁碟是否以 FileVault 加密（`diskutil info -plist`，只會警告） | `ok`、`off`、`unknown` |
| `disk_location_encryption` | 只有 macOS：讀得到的其他位置，所在磁碟是否加密（只會警告） | `ok`、`off`、`unknown` |
| `virtualization` | `kern.hv_support` | `ok`、`unavailable`、`unknown` |
| `vm_helper` | QEMU（`cm-sandbox`，0.1.39 以前的 bundle 是 `qemu-system-aarch64`）與它需要的檔案都在 helper 旁邊、有簽章，且只有 `com.apple.security.hypervisor` 權限 | `ok`、`missing`、`unsigned`、`wrong_entitlements`、`unknown` |
| `shortcuts` | 終端機指令已安裝、連結完整、沒有被其他東西蓋過 | `ok`、`not_installed`、`broken`、`conflict`、`shadowed`、`unknown` |
| `shortcuts_path` | 指令資料夾在新終端機的 PATH 中 | `ok`、`not_on_path`、`unknown` |
| `keychain` | 查詢一個不存在的項目，確認鑰匙圈有回應（不會建立任何項目） | `ok`、`denied`、`failed`、`no_answer` |
| `linux_image` | `components/linux/current` 指向的基底映像存在 | `ok`、`missing`（尚未下載，屬於提示） |

- `status`：`ok`、`info`、`warning`、`error`。
- 位置的檢查帶 `params.path`（專用資料夾）；`leftover` 另有 `accounts`（帳號名稱，每行一個）。
- `fix`：可以直接執行的指令，例如 `cm shortcuts install --add-to-path`；已安裝且管理指令叫 `claude-manager` 時改用那個名稱；沒有時為 `null`。
- 外部程式（`diskutil`、`codesign`）與鑰匙圈查詢都有時間上限與輸出上限，卡住的檢查會變成 `unknown` 或 `no_answer`。其他位置同時檢查，20 秒內沒有回應的磁碟當成不在。
- 使用者看到的文字來自 `crates/cm-proto/locales/checks.{en,zh-TW,zh-CN,ja}.json`，鍵為 `<id>.<outcome>`，以 `params` 填入。測試會確認每個 `id` 與 `outcome` 的組合在每種語言都有文字，且參數名稱一致。

### 磁碟用量

`system.diskUsage` 回傳 App 資料實際佔用的空間（bytes，已配置的區塊，不是稀疏檔案的表面大小）：

```json
{"linuxImages":1194000000,"downloads":0,"logs":1200000,"trash":0,
 "conversations":52000,"other":180000,
 "accounts":[{"instance":"0192…","linux":3400000000}],"isPartial":false}
```

- 類別：`linuxImages`（`components/linux`）、`downloads`、`logs`、`trash`（包括其他位置的 `.trash/`）、`conversations`（帳號間共用的對話）、`other`（設定資料庫等其他所有東西）。
- `accounts`：每個帳號一筆，依顯示順序。`linux` 是 `instances/<uuid>/` 裡的檔案（Linux 磁碟、seed、金鑰…）；Linux 磁碟在別的位置時（`docs/data-model.md`〈帳號磁碟的位置〉），加上那裡這個帳號的檔案，搬移還沒收完時兩邊的都算。位置裡的其他東西不算，例如另一台電腦的帳號。
- 帳號的 Linux 磁碟是基底映像的 APFS clone：帳號的檔案只計算沒有和其他檔案共用的區塊（`getattrlist` 的 `ATTR_CMNEXT_PRIVATESIZE`），基底映像這個 clone 的來源則計算全部區塊，所以各類別加起來約等於實際佔用的空間。不支援的磁碟格式改用配置的區塊數。
- 不跟隨任何 symlink、不跨到其他卷宗，硬連結只算一次。在 blocking 執行緒上計算，最多 10 秒；其他位置排在最後，慢的外接磁碟不會少算別的項目。做不完、有資料夾讀不到，或有帳號的檔案在一個不在的位置時，`isPartial` 為 `true`，數字是下限。
- 位元組數是 JSON 數字（2^53 以下精確），TypeScript 型別為 `number`。

### 帳號的用量

`instance.usage` 回答帳號的 Linux 此刻在這台電腦上的花費。App 只在帳號頁面看得到、視窗在前景時每 2 秒問一次，細節面板開著時才帶 `linux: true`。

```json
{"cpuCores":0.42,"cpus":4,"memory":1932735283,"memoryLimit":4294967296,
 "diskRead":0,"diskWrite":131072,"diskUsed":3400000000,"diskSize":34359738368,
 "linux":{"cpuBusy":0.08,"memoryTotal":4110000000,"memoryUsed":980000000,"memoryCached":1500000000}}
```

- 只在被問時讀：daemon 沒有定時取樣的工作，不會啟動 Linux、不會讓它免於閒置關機，也不算帳號的活動。沒人問就完全沒有花費。
- 帳號不在 `running`，或是模擬執行環境時：`cpus`、`memoryLimit`、`diskSize` 取自帳號設定，其餘為 `null`。找不到帳號時 `not_found`。
- `cpuCores`：Linux 在這台電腦上的程序用掉的處理器時間，除以經過的時間；1.0 是一個核心全忙，也就是活動監視器或工作管理員顯示的百分比除以 100。macOS 算 QEMU 加上 VM helper（它也負責共用資料夾），Windows 算 QEMU。
- `memory`：同一組程序的記憶體，和活動監視器、工作管理員顯示的一樣：macOS 是實體記憶體佔用（`phys_footprint`），Windows 是私人工作集。不是承諾大小，那會一直等於 Linux 的全部記憶體。
- `diskRead`／`diskWrite`：Linux 對它的磁碟每秒讀寫的位元組，來自 QEMU 的 `query-blockstats`（根磁碟那一個）。QEMU 不給時，這次開機之後都是 `null`。
- 速率比較的是同一帳號上一次的 `instance.usage`（同一次開機、同一組程序）。沒有上一次、或上一次超過 10 秒前時，這次讀兩次、相隔 250 毫秒。兩個用戶端幾乎同時問時，相隔不到 200 毫秒的那次沿用上一次的速率。
- `cpus`／`memoryLimit`：這次開機給 Linux 的處理器與記憶體；執行中改了設定，重新啟動之前仍是舊值。
- `diskUsed`：Linux 磁碟在這台電腦上佔的空間。macOS 只算沒和基底映像共用的區塊（APFS clone），Windows 是稀疏檔實際配置的空間。約每分鐘在 blocking 執行緒上量一次，回覆最多等 300 毫秒，量不完就先給上一次的值（第一次是 `null`）。`diskSize`：磁碟檔的長度，也就是 Linux 看到的大小。
- `linux`（只在 `linux: true` 時）：Linux 自己的說法，讀 `/proc/stat` 與 `/proc/meminfo`。每個帳號最多每 `LINUX_USAGE_PERIOD_SECS`（10）秒問一次，中間重複上一次的答案，同時問的用戶端共用同一次；5 秒沒回答就給上一次的答案（第一次是 `null`）。`cpuBusy` 是兩次回答之間處理器忙碌的比例（第一次為 `null`）；`memoryUsed` 是 `MemTotal - MemAvailable`；`memoryCached` 是 `Active(file) + Inactive(file)`。
- 帳號停止、被刪除，或 3 分鐘沒人問時，daemon 忘掉它的上一次讀數。

### 這台電腦的用量

`host.usage`（無參數）回答 `HostUsage`：這台電腦此刻留給 agent 的執行與帳號 Linux 的空間，協作陣容「這台電腦」那一格。App 只在畫面上看得到時每 2 秒問一次；沒人問就沒有花費。

```json
{"memoryTotal":17179869184,"memoryAvailable":6442450944,"memoryReserve":1717986918,
 "cpuPercent":23.5,"agentsRunning":2,"tasksWaitingForMemory":1,"observedAt":"2026-11-30T08:00:00Z"}
```

- `memoryTotal`／`memoryAvailable`：位元組，和排程讀的一樣（`docs/delegation.md`〈這台電腦的記憶體〉）；`memoryAvailable` 是不必壓縮或換出就能給的記憶體。`memoryReserve` 是排程留給電腦與使用者的量（總量的十分之一，1–3 GiB）：會吃進這塊的執行不開始。讀不到記憶體時回 `internal`。
- `cpuPercent`：所有處理器從上一次 `host.usage` 到現在忙碌的比例，0–100，取到小數一位（macOS `host_statistics(HOST_CPU_LOAD_INFO)`，Windows `GetSystemTimes`）。沒有上一次、或上一次超過 15 秒前時，這次讀兩次、相隔 250 毫秒。讀不到時省略。
- `agentsRunning`：這台電腦上 agent 正在進行的執行數。`tasksWaitingForMemory`：因這台電腦記憶體不夠而等待（`waiting.reason: host_memory_low`）的任務數。

### 移除所有資料

`system.reset {confirm}` 把設定恢復成剛安裝的樣子。`confirm` 必須剛好是 `remove all data`（`RESET_CONFIRMATION`，與介面語言無關；用戶端先請使用者輸入自己語言的確認文字），否則回 `confirmation_mismatch`（`expected`），什麼都不改。

1. 停止每個帳號，並標記為刪除中（工作階段收到 `instance_stopping`）。正在還原備份或刪除帳號時回 `busy`，什麼都不改。停下以後才讀每個帳號的磁碟在哪個位置，搬移可能剛換過。
2. 把每個帳號在別的位置的 Linux 磁碟移進那個位置的 `.trash/`，再把 `instances/<uuid>` 移到 `trash/`，然後在同一個資料庫交易中刪除帳號、所有共用資料夾、沒有其他帳號需要的代理伺服器（別人先經過的也算需要）、在 Claude Manager 加入的 MCP 伺服器與所有帳號的 MCP 開關，以及 `shortcuts` 以外的偏好（包括桌布的版本與顯示方式）。交易失敗時把檔案搬回原處，帳號恢復為「已停止」。
3. 交易成功後：刪除桌布 `wallpaper.jpg`（持有桌布鎖；刪除失敗只記 log）；刪除每個帳號的 `claudeN`、`codexN` 連結；移除本機 SSH 連線的設定與金鑰（見「本機 SSH 連線」）；刪除代理伺服器在 Keychain 裡的帳密與 MCP 伺服器的值；結束進行中的語音輸入並刪除它的兩把金鑰（`voice:asr`、`voice:llm`）；清空帳號間共用的對話；在背景清除 `trash/` 與剛移進各位置 `.trash/` 的檔案，位置的專用資料夾空了就一起刪掉。有位置不在時不會停下來：留在那裡的先記著，送出 `notice`（`disk_leftover`），等位置接回來再刪除（`docs/data-model.md`〈磁碟在別的位置時〉）。
4. 依序送出 `instance.removed`、`proxy.removed`、`folder.removed`，最後是 `prefs.changed`（預設值，`onboardingDone` 為 `false`）。

- 保留：下載的元件（`components/`、`downloads/`）、log、`next_slot`（slot 永不重用，之後新帳號從下一個號碼開始）、終端機指令的安裝紀錄（`cm` 與 PATH 區塊不動，`cm` 仍可使用）。
- 除了 App 的資料夾、這些帳號在別的位置的 Linux 磁碟（與空了的專用資料夾）、這些帳號自己的 `claudeN`、`codexN` 連結、Claude Manager 自己寫進 `~/.ssh` 的東西（`~/.ssh/config` 裡的那三行與 `~/.ssh/claude-manager.d/`，開啟過本機 SSH 連線才有）、以及 App 自己的 Keychain 項目之外，不碰任何東西：共用資料夾裡的檔案、Mac 的 `~/.claude`、shell 啟動檔都不會改變。

### 設定備份

備份檔的格式與還原規則見 `docs/data-model.md`「設定備份」。這裡只說明方法本身。

- `path` 是 Mac 上的絕對路徑，1024 bytes 以內，不得含控制字元，也不得有空的、`.` 或 `..` 路徑段；不符合時回 `invalid_request`。CLI 會先把相對路徑換成絕對路徑。
- `password` 只有從用戶端送往 daemon 時才以明文經過本機 socket，不會寫進 log，也不會出現在任何錯誤訊息裡。
- 錯誤參數裡的路徑是用戶端送來的路徑；建立備份時若是所在的資料夾有問題（不存在、沒有權限），則是那個資料夾。

`backup.create`：

- 密碼至少 12 個字元，否則回 `backup_password_too_short`（`min`）；超過 1024 bytes 回 `invalid_request`。
- 檔案已存在（包括懸空的 symlink）且沒有 `overwrite: true` 時回 `backup_file_exists`（`path`），原本的檔案不會被動到。
- 代理伺服器帳密從 Keychain 讀出；Keychain 拒絕時回 `keychain_denied`／`keychain_failed`，不會寫出缺少帳密的備份。
- 檔案權限 0600：先寫進同一資料夾裡的隱藏暫存檔，`fsync` 後再以改名放到 `path`。沒有 `overwrite` 時以不覆蓋的方式改名，即使檔案是在這段期間才出現也不會被取代。失敗時不會留下暫存檔。
- 資料夾不存在回 `not_found`；沒有權限回 `folder_access_denied`；磁碟已滿回 `not_enough_disk`。

```json
{"path":"/Users/me/settings.cmbackup","summary":{"createdAt":"2026-10-14T10:00:00Z","appVersion":"0.1.0",
 "accounts":[{"name":"Work","slot":1,"proxyName":"tokyo"}],"proxies":1,"folders":2,"hasCredentials":true}}
```

`BackupSummary`：`createdAt`、`appVersion`（建立備份的版本）、`accounts[]`（`{name, slot, proxyName?, hasClaude?, hasCodex?}`，依 slot 排序；`hasClaude`、`hasCodex` 是帳號有哪一家）、`proxies` 與 `folders`（數量）、`hasCredentials`（備份裡有代理伺服器帳密）。

`backup.inspect` 與 `backup.restore` 讀取備份時：

| 錯誤碼 | 參數 | 情況 |
|---|---|---|
| `not_found` | `what`、`reference` | 檔案不存在 |
| `folder_access_denied` | `path` | 沒有權限讀取 |
| `backup_corrupt` | 無 | 不是一般檔案、超過 16 MiB、不是以密碼加密的 age 檔案、內容被截斷或改動、JSON 讀不懂，或內容自相矛盾（見 `docs/data-model.md`） |
| `backup_wrong_password` | 無 | 密碼錯誤 |
| `backup_unsupported_version` | `version` | `format` 不是 `cm-backup`、`version` 比這個版本新，或要求的 scrypt 工作係數超過上限 |

`backup.restore` 另外：

- 有帳號不是「已停止」或「啟動失敗」，或還有工作階段時回 `busy`，什麼都不改。還原期間啟動或刪除帳號也會收到 `busy`。
- 資料庫與 Keychain 一起成功或一起失敗；交易提交後才發出 `proxy.changed`、`instance.changed`、`folder.changed` 與 `prefs.changed`。
- 共用資料夾超過上限時回 `too_many_folders`（`limit`），什麼都不改。

`RestoreReport` 列出備份裡的每一項目前的樣子：

```json
{
  "accounts": [
    {"id": "0192…", "name": "Work (2)", "slot": 4, "backupName": "Work", "backupSlot": 1,
     "hasClaude": true, "hasCodex": false, "isNew": true}
  ],
  "proxies": [
    {"id": "0192…", "name": "tokyo", "backupName": null, "hasCredentials": true, "isNew": false}
  ],
  "folders": [
    {"path": "/Users/me/Developer/app", "state": "ok"},
    {"path": "/Users/me/old", "state": "missing"}
  ]
}
```

- `backupName`、`backupSlot`：名稱或 slot 已被其他帳號（或代理伺服器）使用，因而改用新的名稱或 slot 時，記下備份裡原本的值；沒有改變時為 `null`。
- `hasClaude`、`hasCodex`：帳號現在有哪一家。新帳號照備份的；既有的帳號補上備份裡有的，已經有的不拿掉。
- `isNew`：這次還原才建立的項目。新帳號還沒有 Linux 磁碟，第一次啟動時會從頭設定 Linux。
- `folders[].state`：`ok`、`missing`（這台 Mac 上沒有這個路徑）、`changed`（路徑上是別的東西，或已經指向別處）、`inaccessible`（無法檢查，例如 macOS 拒絕存取）、`forbidden`（共用資料夾規則不允許）。不是 `ok` 的資料夾要重新共用後才能使用。

### 帳號副本

格式、範圍與安全規則見 `crates/cm-daemon/src/account_archive/README.md`。這裡只說明方法、進度與錯誤。

- 一次只跑一個帳號副本作業（匯出、檢查、匯入或公司交付的匯入），其他的回 `busy`。
- 用戶端斷線不會中止作業；`operation` 是用戶端取的名字（1–64 個英數字、`-` 或 `_`），用來對應 `account.archive.progress`，也是 `account.archive.cancel` 的對象。沒有 `operation` 時不送進度，也不能取消。
- `withoutBrowser` 留在協定裡，daemon 不理會：帳號 Google Chrome 的資料在 Linux 磁碟裡，跟著副本走。
- 帳號有 Codex 時，副本只帶使用者自己寫的 Codex 設定，不帶登入、對話與工作樹。沙箱裡有 `codex --worktree` 開的工作樹時，什麼都還沒複製就回 `codex_worktrees_left_out`；帶 `withoutCodexWorktrees: true` 再送一次才會不帶它們匯出。
- `AccountArchiveSummary` 的 `hasClaude`、`hasCodex` 是副本裡的帳號有哪一家；沒有這兩欄的是以前的副本，只有 Claude。匯入有 Codex 的副本後，帳號的 `signIn` 是 `leftBehind`，要重新登入。
- 取消：匯出在任何階段都會停下並刪掉暫存檔，原本的帳號不受影響；檢查立刻停止；匯入在開始加入帳號之前可以停止，之後會做完。
- Linux 磁碟在別的位置的帳號照樣完整匯出，副本不記它原本放在哪裡。匯入的帳號先放在資料資料夾；偏好 `newAccountDiskLocation` 設了位置時，匯入完成後接著把磁碟搬過去，沒搬成就留在資料資料夾，照樣能用。

`account.archive.progress` 的 `stage`，依序：

| 作業 | `stage` | `total` |
|---|---|---|
| 匯出 | `preparing` | 0 |
| | `linuxCopy`、`linuxCheck`（帳號有 Linux 磁碟時） | 隔離的整理用 Linux 回報的資料量；回報前為 0 |
| | `scanning` | 帳號檔案的邏輯大小（含磁碟裡的空洞） |
| | `writing` | 要加密寫入的資料量 |
| | `verifying` | 原本的 Linux 磁碟資料量 |
| 檢查 | `reading` | 副本檔的大小 |
| 匯入 | `extracting`、`finishing` | 副本檔的大小；`finishing` 為 0 |

`stages` 是這個作業會經過的所有階段，執行中可能變長（例如知道帳號有 Linux 磁碟後）。`done` 不超過 `total`；`total` 為 0 時進度未知。`browser` 留在協定裡（到 v0.1.62 為止的版本處理瀏覽器資料時用），現在不會出現。

匯出與匯入的錯誤（訊息不含路徑；`path` 參數是使用者選的位置）：

| 錯誤碼 | 參數 | 情況 |
|---|---|---|
| `not_enough_disk` | `reason`（`archive_destination` 存放位置／`archive_workspace` 這台電腦的暫存空間），可能有 `needed`、`available`（bytes） | 開始寫入前就知道放不下時帶兩個數字；寫到一半才滿時沒有 |
| `folder_access_denied` | `reason: archive_destination`、`path`（資料夾）；或 `reason: archive_file`、`path`（副本檔） | 存放位置或副本檔沒有權限（含 Mac 的檔案存取權限、Windows 的勒索軟體防護、OneDrive）；或存放位置在帳號自己的資料夾、放帳號磁碟的專用資料夾裡（別台電腦的也算），那裡不收副本 |
| `disk_missing` | `account`、`path`（位置的專用資料夾）、`reason`（`not_connected`、`folder_missing`、`refused`、`no_permission`、`unreadable`） | 匯出：帳號的 Linux 磁碟在別的位置，現在讀不到；或帳號啟動過，卻找不到它的磁碟（放在資料資料夾時，`path` 是帳號的 `vm/`，`reason` 是 `folder_missing`）。不會做出少了 Linux 的副本 |
| `folder_missing` | `reason: archive_destination`、`path` | 存放的資料夾不見了，或磁碟已退出 |
| `not_found` | `reason: archive_file`、`path`、`reference`（檔名） | 要檢查或匯入的副本檔不見了 |
| `file_name_invalid` | 無 | 檔名或路徑太長，或含有磁碟不接受的字元 |
| `file_too_large` | 無 | 磁碟格式（例如 FAT32）放不下這麼大的單一檔案 |
| `file_in_use` | `item`（`linux_disk`、`account_files`、`archive_file`、`workspace`） | 其他程式（防毒掃描、備份工具、剛停止的 Linux）占用檔案；Windows 上先重試幾秒 |
| `account_archive_source_changed` | 無 | 帳號的檔案在複製期間被改動、縮短或消失 |
| `account_archive_unsupported` | 可能有 `reason: linux_disk_damaged` | 有 `reason` 時：帳號 Linux 的檔案系統自己記錄了錯誤，或 e2fsck 在其中找到錯誤；沒有時：磁碟格式不支援、重播 journal 的空間不足或無法重播、無法建立不含對話的副本，或帳號裡有副本放不下的東西。Linux 被強制關機、沒來得及卸載檔案系統不算，會自動處理 |
| `keychain_failed` | 可能有 `reason: not_stored`、`proxy`（名稱） | 匯出：有 `reason` 時，這台電腦上沒有存著帳號代理的連結或帳密（存著的密碼是空的也算，那樣的副本沒有 App 收），要重新填一次；公司管理的代理不帶 `proxy`。沒有 `reason` 時是讀不出來 |
| `codex_worktrees_left_out` | `count` | 沙箱裡有這麼多個 Codex 的工作樹不會帶走，而要求裡沒有 `withoutCodexWorktrees`；還沒複製任何東西 |
| `codex_sign_in_in_keyring` | 無 | Codex 的登入存在沙箱的金鑰環裡（`cli_auth_credentials_store = "keyring"`），沒辦法只拿掉它，所以不匯出；先登出 Codex 就可以 |
| `browser_core_damaged` | `reason: browser_core` | 留在協定裡（到 v0.1.62 為止的版本無法轉換瀏覽器資料時回），現在不會出現 |
| `cancelled` | 無 | 用 `account.archive.cancel` 停止，或 daemon 正在結束 |
| `internal` | 無 | 其他無法歸類的失敗；訊息只寫出在做什麼與作業系統的錯誤代碼，完整原因寫進 daemon 的記錄 |

`backup_corrupt` 只在檢查和匯入時回，說的是使用者選的那個副本檔。匯出沒有讀任何副本，不會回它。

### 帳號磁碟的位置

帳號的 Linux 磁碟（介面稱「沙箱」）在資料資料夾，或在使用者選的資料夾裡的專用資料夾，後者稱為「位置」（`docs/data-model.md`〈帳號磁碟的位置〉）。搬到另一個位置見「搬移帳號的磁碟」。`diskLocation.*` 不開放給插件。

`DiskLocations` 是 `diskLocation.check` 以外每個方法的回應，也是 `diskLocation.changed` 的資料。`snapshot` 不含它，連上後用 `diskLocation.list` 讀：

```json
{"default":{"path":"/Users/me/Library/Application Support/…","availableBytes":440234147840,
  "accounts":[{"instance":"0192…","bytes":25125558681,"neededBytes":26199300505}]},
 "locations":[{"id":"0192…","path":"/Volumes/T7/Claude Manager Linux","accounts":[{"instance":"0192…"}],
  "missing":{"path":"/Volumes/T7/Claude Manager Linux","cause":"notConnected","since":"2026-12-23T09:41:00Z"}}],
 "newAccounts":"0192…"}
```

- `default` 是資料資料夾（沒有 `id`），`locations` 是其他位置，先加入的在前。`accounts` 依顯示順序：`bytes` 是磁碟在那裡佔的空間（算法同 `system.diskUsage`），`neededBytes` 是搬到另一個磁碟時那裡要有的可用空間（整份複本，加上讓它長大的餘地）。位置讀不到時沒有這兩個數字，也沒有 `availableBytes`。
- `newAccounts` 是新帳號的磁碟要放的位置，即偏好 `newAccountDiskLocation`；沒有就是資料資料夾。帳號目前的位置是 `Instance.diskLocation`，沒有也是資料資料夾。
- `DiskTarget`（`diskLocation.setDefault` 與 `instance.moveDisk` 的 `to`）：`{"kind":"default"}`（資料資料夾）、`{"kind":"location","id":"0192…"}`（已有的位置）或 `{"kind":"folder","path":"/Volumes/T7"}`（使用者選的資料夾；選到專用資料夾本身也一樣）。
- `DiskFolderCheck`：`{path, availableBytes, fileSystem, isExternal, isEncrypted?, hasOtherUsers?, existing?}`。`path` 是專用資料夾，不論建立了沒有；`fileSystem` 是使用者認得的名稱，例如 `APFS`；`isExternal` 是拔得掉的磁碟；`isEncrypted` 在系統沒說時省略；`hasOtherUsers`（只在 `true` 時出現）表示這台電腦還有其他使用者；`existing` 是已經在那裡的位置。`isExternal`、`isEncrypted`、`hasOtherUsers` 只供介面提醒，不影響能不能用。
- 位置讀不到時有 `missing`（`{path, cause, since, osError?}`），放在那裡的帳號 `InstanceStatus.diskMissing` 也是同一份（TypeScript 是 `diskMissing?: DiskMissing`），啟動回 `disk_missing`。daemon 每幾秒再看一次，恢復後兩處都自己消失。`osError` 是系統的錯誤 `{code, message}`，給「詳細資訊」。

| `missing.cause` | `disk_missing` 的 `reason` | 情況 |
|---|---|---|
| `notConnected` | `not_connected` | 磁碟沒有連接，或那個路徑上是另一個磁碟 |
| `folderMissing` | `folder_missing` | 磁碟在，專用資料夾不在，或已經不是這個位置 |
| `refused` | `refused` | macOS 拒絕背景服務（`EPERM`） |
| `noPermission` | `no_permission` | 專用資料夾本身的權限（`EACCES`） |
| `unreadable` | `unreadable` | 其他讀取錯誤，包括磁碟沒有回應 |

`disk_location_unusable` 的 `path` 是有問題的那一層，可能在使用者選的資料夾上面。`reason`：

| `reason` | 情況 |
|---|---|
| `missing`、`not_a_folder` | 資料夾不在；選到的不是資料夾 |
| `disk_missing`、`locked` | 磁碟沒有連接；Windows：BitLocker 還沒解鎖 |
| `not_local_path`、`unusable_name`、`path_too_long` | 不是這台電腦上的完整路徑；路徑裡有不能用的名稱；路徑太長 |
| `unsupported_characters` | Windows：路徑裡有這台電腦「非 Unicode 程式的語言」沒有的字 |
| `link`、`drive_alias` | 路徑經過連結；Windows：磁碟機代號指向另一個資料夾（`SUBST`） |
| `network`、`cloud` | 網路上的位置；會同步到雲端的資料夾 |
| `file_system` | 磁碟格式不行（macOS 只收 APFS，Windows 收 NTFS 與 ReFS）；`file_system` 是它的格式，例如 `exFAT` |
| `read_only`、`not_writable` | 唯讀的磁碟；資料夾裡不能建立東西 |
| `removable`、`unsupported_drive` | Windows：隨身碟這類卸除式磁碟；光碟、記憶體磁碟與虛擬磁碟 |
| `drives_hidden` | Windows：查不到任何磁碟機代號指向哪裡，通常是別的程式用降低的權限打開了 Claude Manager；重新打開後，背景服務也要重新啟動 |
| `unsafe_parent`、`unsafe_drive` | Windows：其他使用者能改動資料夾或它的上層；能改動整個磁碟 |
| `efs_encrypted` | Windows：資料夾開了檔案加密（EFS），Linux 打不開裡面的檔案 |
| `own_folder`、`taken` | Claude Manager 自己的資料夾；那裡的專用資料夾不屬於這位使用者 |
| `shared` | 在共用資料夾裡；`account` 是看得到它的帳號 |
| `not_enough_space` | 可用空間不夠：`needed`、`available`（bytes） |
| `refused`、`no_permission`、`unreadable` | 同上表；`code` 是系統的錯誤名稱，例如 `EIO` |
| `not_here` | 不是要找的那個位置，或裡面少了帳號（`account`）的磁碟 |

### 帳號的執行環境

`system.status.runtime` 說明這個 daemon 怎麼執行帳號：

| 值 | 意思 |
|---|---|
| `real` | 每個帳號一台 Linux VM（QEMU；macOS 經 `cm-vmhelper`，Windows 經 `cm-runtime-service`）。預設值 |
| `fake` | 模擬帳號：開發版、`CM_RUNTIME=fake` 且含模擬執行環境時才有 |
| `none` | 無法執行帳號（`CM_RUNTIME=none`，或這台 Mac 不支援虛擬化、找不到 helper）；啟動帳號回 `virtualization_unavailable` |

`CM_RUNTIME` 等開發用的環境變數只有 App bundle 以外的程式（建置資料夾、端對端測試）才採用，安裝好的 App 一律忽略，見 `docs/conventions.md`「開發用環境變數」。

啟動帳號（`instance.start`、`terminal.attach` 的自動開機）時，`Starting` 的階段依序出現（不需要的會略過）：

| 階段 | 做什麼 |
|---|---|
| `waitingForDownload` | 還沒有 Linux 基底映像：自動安裝（同 `components.install`），以 `instance.progress` 回報下載百分比 |
| `checkingProxy` | 讀取代理伺服器與 Keychain 裡的帳密，經代理試連一次。時區還沒確認的帳號另外先查代理的出口，這一段在 `waitingForDownload` 之前（見下方「時區與語言跟隨代理」） |
| `preparingDisk` | 第一次啟動：產生金鑰、從基底映像 clone 磁碟、寫入 cloud-init seed |
| `startingLinux` | 啟動 helper、接上網路閘道 |
| `tidyingFirmware` | 只有 Windows，取代 `waitingForLinux`：韌體變數區快滿，韌體先整理再開 Linux，等 SSH 的期限放寬為 300 秒 |
| `waitingForLinux` | 等 SSH |
| `firstTimeSetup` | 第一次開機：等 cloud-init 完成 |
| `connectingFolders` | 輔助腳本、共用資料夾、時鐘 |
| `ready` | Linux 已就緒，接著狀態變成 `running` |

- 帳號沒有代理伺服器時，啟動在任何事之前（包括下載基底映像）就以 `proxy_not_set`（`account`）失敗：不啟動 helper。沒有任何「佔位」代理：帳號的網路閘道在載入代理伺服器之前沒有任何出口。
- 代理伺服器連不上或拒絕帳密時，啟動直接失敗（`proxy_unreachable`、`proxy_timeout`、`proxy_auth_failed`），不會開機。代理伺服器有回應、只是拒絕了試連的目的地，或 8 秒內沒有回答，仍照常啟動。
- 時區跟隨代理、還沒由現在這個代理確認的帳號，查不到出口就不啟動，見下方「時區與語言跟隨代理」。

- `running` 之後，Linux 裡第一次安裝 Claude Code 的進度放在 `InstanceStatus.setup`：`{"kind":"pending"}`、`{"kind":"running","step":"system"|"packages"|"claudeCode"}`、`{"kind":"done"}`、`{"kind":"failed","error":{…}}`。沒有 `browser` 步驟：帳號的 Google Chrome 在 `done` 之後才在背景安裝（`docs/instance.md`〈首次佈建〉）。失敗時另外送一次 `notice`（`setup_failed`）；代理伺服器恢復或開啟 `claude` 工作階段時會自動重試。只有 Linux 在執行時才有這個欄位。
  - `claudeCode` 步驟在安裝程式執行後多一個 `progress`：`{"attempt":2,"bytes":44040192,"bytesPerSecond":1258291,"retryInSeconds":7}`。`packages` 步驟只在 App 內附的套件無法使用、改從 Debian 下載時才有 `progress`（`attempt` 固定 1）。知道下載的完整大小時另有 `done`／`total`（bytes，上限 `u32::MAX`）：Claude Code 是安裝程式要下載的檔案（依版本的 manifest）與它目前的大小，`packages` 是 `apt-get install` 要下載的總量與 apt 回報的進度；`apt-get update` 期間沒有。`attempt` 是第幾次嘗試；`bytes` 是這次嘗試 Linux 收到的位元組（上限 `u32::MAX`）；`bytesPerSecond` 是最近幾秒的平均。下載停滯或安裝程式失敗、等待重試時，`bytesPerSecond` 為 0，`retryInSeconds` 是距離下一次嘗試的秒數，每秒更新一次（介面可顯示「下載停滯，N 秒後重試」）；沒在等待時沒有這個欄位。
  - 換步驟立刻送出；只有進度改變時，同一個帳號每秒最多一則 `instance.status`。
  - 模擬執行環境也一樣：第一次啟動後依 `pending`、`system`、`packages`、`claudeCode`（附模擬的下載進度）、`done` 送出，每步約 25 個模擬開機步驟（開發時約 2.5 秒）；`claude` 工作階段等到 `done` 才開始，等待時同樣收到 `{"progress":{"phase":"firstTimeSetup"}}`；shell 不等。安裝完成後的啟動直接是 `done`。
- `InstanceStatus.proxyHealth`：`unknown`、`healthy`、`degraded`、`down`、`authFailed`，只有啟動中與執行中才有；變化時另送 `proxy.health`。
- `InstanceStatus.signedInAs`：Linux 登入 Claude 的 email：Claude Code 的（讀 `~/.claude.json` 的 `oauthAccount`），Claude Code 沒有自己的登入、而桌面版記錄過帳號時是桌面版的（規則見 `docs/monitoring.md`〈桌面版〉）。開機完成、`claude` 工作階段結束、桌面版開著時它的帳號變了時更新（被監控的帳號，Linux 的檢查讀到登出或別人時也會再讀，`docs/monitoring.md`）；只在記憶體裡，停止後保留上次的值。
- `InstanceStatus.signedInFromDesktop`（只在 true 時出現；TypeScript 是 `signedInFromDesktop?: boolean`）：`signedInAs` 是桌面版的登入，終端機的 Claude Code 沒有登入。介面在 email 前換成桌面版的圖示。判斷 Claude Code 能不能用的地方要看 `InstanceStatus::is_claude_code_signed_in()`，不是只看 `signedInAs`。
- `InstanceStatus.signInEnded`（只在 true 時出現）：`signedInAs` 仍是那個 email，但它的登入已失效（`~/.claude/.credentials.json` 的權杖被 Claude Code 清空或標上 `loginEnded`），要重新登入才能用。和 `signedInAs` 一起讀，另外在協作任務或聊天分頁的一輪以未登入的錯誤結束時再讀；協作排程不派工給它（`docs/delegation.md`〈帳號暫不接單〉）。
- `InstanceStatus.monitored`：`true` 表示這個 email 是團隊納管的席位，帳號的使用狀態會回報給席位的提供者，介面據此顯示提示（`docs/monitoring.md`）。只在 `true` 時出現（TypeScript 是 `monitored?: boolean`）。由 daemon 的監控決定：Linux 停止後仍保留；清單不再列出、Claude 登出或換成不在清單上的帳號、登出 Claude Manager 時消失。變化時送 `instance.status`。
- `InstanceStatus.desktopMonitored`（只在 true 時出現；TypeScript 是 `desktopMonitored?: boolean`）：Claude Code 登入的不是團隊納管的席位、桌面版登入的是，只回報桌面版的對話；帳號本身不算公司的，`monitored` 不會同時出現（`docs/monitoring.md`〈桌面版〉）。變化時送 `instance.status`。
- `InstanceStatus.receiverPlugins`：席位提供者要求安裝在帳號 Linux 裡的外掛（`docs/receiver-plugins.md`），依安裝順序，每個是 `{name, state, detail?}`。`state`：`installing`、`installed`、`failed`、`removing`；`detail` 說明上次安裝或移除為什麼失敗（腳本的結束碼與最後的輸出）。沒有外掛時不出現（TypeScript 是 `receiverPlugins?: ReceiverPluginStatus[]`）。介面列在 `monitored` 的提示裡（`docs/monitoring.md`〈App 的提示〉）。
- `InstanceStatus.copyRestricted`：帳號的 Linux 登入（或上次看到登入）公司管理、這位使用者不能複製的 Claude 帳號，`account.archive.create` 會以 `account_copy_restricted` 拒絕（`docs/monitoring.md`〈帳號副本〉）。`copyBlocked`：帳號是從檔案匯入的這種副本，不能在這裡啟動，啟動一律回 `account_copy_restricted`。都只在 `true` 時出現（TypeScript 是 `copyRestricted?: boolean`、`copyBlocked?: boolean`），由 daemon 的監控決定，變化時送 `instance.status`。
- `InstanceStatus.renewal`：席位的郵箱快到期或已到期，公司要求續期（`docs/monitoring.md`〈到期提醒〉）：`{email, expiresAt, expired, daysLeft, intervalMinutes, title?, body?}`。`email` 是正規化的席位、`daysLeft` 由伺服器算、`intervalMinutes` 是關掉後隔多久再提醒；`title`／`body` 是公司對目前狀態的說法，`{email}`、`{date}`、`{days}` 由介面填入，沒有時介面用自己的。只在要提醒時出現（TypeScript 是 `renewal?: MailboxRenewal`），Linux 停止後仍保留，伺服器不再列出、監控停止或登出 Claude Manager 時消失。變化時送 `instance.status`。
- `InstanceStatus.diskMissing`：帳號的 Linux 磁碟所在的位置現在讀不到，見上方「帳號磁碟的位置」。`InstanceStatus.oldDisk`：上次搬移留在原位置的檔案，見下方「搬移帳號的磁碟」。都只在有的時候出現，變化時送 `instance.status`。
- `InstanceStatus.codex`：帳號的 Codex 上次看到的樣子，只在帳號有 Codex 時才有，見下方「Claude 與 Codex」。
- Linux 自己停止或當掉時：閒置停止是 `stopped` 加上 `notice`（`idle_stopped`）；VM 內關機是 `stopped`；helper 結束或 VZ 錯誤是 `failed`（`vm_crashed`），可以再啟動。工作階段都會收到 `instance_stopping` 或 `idle_stopped` 後結束。
- 錯誤參數：Linux 相關的錯誤帶 `account`（帳號的指令，例如 `claude2`）與 `detail`（給 log 與詳細資訊用的一行英文，最多 600 字元）；代理伺服器相關的帶 `proxy`（名稱）與 `reason`（代理伺服器的拒絕原因）；元件相關的帶 `component`。

| 錯誤碼 | 情況 |
|---|---|
| `vm_start_failed` | helper 無法設定或啟動 VM、帳號檔案不完整 |
| `vm_crashed` | helper 或 QEMU 異常結束（開機中或執行中） |
| `guest_unreachable` | 開機逾時（首次 180 秒、之後 60 秒）、主機金鑰不符、Linux 無法準備 |
| `timezone_not_set` | Linux 起來了，卻一直沒收下帳號的時區；帳號（`account`）已經停下，不會用別的時區開放。再啟動一次就會重新設定 |
| `claude_not_installed` | `claude` 工作階段等到的 Claude Code 安裝失敗（重試一次後） |
| `claude_version_unavailable` | 帳號固定的 Claude Code 版本（`version`）不存在，`account` 裝不了；不重試 |
| `claude_version_switch_failed` | `account` 已裝著的 Claude Code 換不成固定的版本（`version`），原本的版本還在；`detail` 是原因，會自動重試 |
| `invalid_claude_version`、`claude_version_too_old` | `claudeVersion` 不是 `x.y.z`（`version`），或比最低版本舊（`version`、`minimum`） |
| `provider_missing` | 帳號沒有要用的那一家（`provider`：`Claude` 或 `Codex`） |
| `codex_not_installed` | 帳號的 Linux 還沒裝好 Codex，或裝不起來 |
| `codex_server_failed` | Codex 自己的背景服務啟動不了，或不再回應 |
| `codex_signed_out` | 帳號的 Codex 沒有人登入，或登入已經失效 |
| `codex_settings_broken` | Codex 不收使用者自己的 `~/.codex/config.toml`（`reason`：它的原話，含第幾行）；有 `server` 時，是對話的資料夾自己的設定和帳號的把同一個 MCP 伺服器寫成兩種連法 |
| `codex_sign_in_timed_out` | 登入 Codex 等了太久（十分鐘）還沒完成，已經停了；只出現在 `CodexSigningIn.step` 的 `failed` 裡 |
| `codex_device_code_off` | ChatGPT 不讓這個人用代碼登入 Codex；同樣只在 `failed` 裡 |
| `codex_not_removed` | `instance.removeProvider` 沒能把 Codex 從 Linux 移除乾淨；帳號仍然算有 Codex，再移除一次會接著做 |
| `claude_not_removed` | 同上，沒移除乾淨的是 Claude |
| `codex_conversation_archived` | Codex 把這段對話收起來了（官方的 `thread/archive`）；拿回來就能繼續 |
| `codex_conversation_missing` | Codex 那邊已經沒有這段對話；留底照樣讀得到，但不能接著聊 |
| `worktree_failed` | 對話要開在 worktree 裡，卻建不起來或打不開（`reason`：原因的代號；`detail`：git 的原話）；對話沒有開始，也不會改在原來的資料夾裡開 |
| `component_missing` | 需要基底映像時剛好被移除 |
| `download_failed`／`checksum_mismatch` | 自動安裝基底映像失敗 |
| `not_enough_disk` | 建立或擴大磁碟時空間不足 |
| `disk_missing` | 帳號的磁碟所在的位置讀不到（見「帳號磁碟的位置」）；不會開機，也不會另外建立磁碟 |
| `disk_move_in_progress` | 帳號的磁碟正在搬移，或排著隊；再搬一次時，也可能是上一次搬過去以後還沒啟動過，或上一次還有一步卡在沒有回應的磁碟上（失敗、取消、刪舊的或搬回時；見「搬移帳號的磁碟」） |
| `invalid_timezone`／`invalid_locale` | Linux 不認得帳號的時區或語系（參數 `timezone`／`locale`） |
| `proxy_location_unknown` | 代理伺服器（`proxy`）能用，卻查不出它的出口在哪裡，帳號的時區因此還沒確認；再試一次，或自己選時區 |
| `folder_changed`／`folder_unresponsive`／`folder_missing`／`folder_access_denied`／`folder_forbidden`／`folder_replaces_linux` | Linux 拒絕一個共用資料夾（參數 `path`）：已搬走或被換掉、磁碟 5 秒沒回應、不存在、打不開、規則不允許、會蓋住 Linux 自己的資料夾（另有 `linux_path`） |

#### Claude Code 的版本

`Instance.claudeVersion`（沒有這個鍵＝最新版）：帳號固定使用的 Claude Code 版本。Linux 怎麼安裝與關掉自動更新見 `docs/instance.md`〈Claude Code 的版本〉。

- 只收 `x.y.z`（三段十進位數字，不帶前導零、`v` 或後綴，前後空白不算），而且至少 2.1.325（App 的對話需要它）；`latest`（不分大小寫）是最新版。daemon、CLI 與 App 用同一套規則（`cm_model::ClaudeVersion`、App 的 `lib/claudeVersion.ts`），以 daemon 為準。
- `instance.create` 的 `claudeVersion`；`instance.update` 的 `patch.claudeVersion`：`{"kind":"latest"}` 回到最新版，`{"kind":"pin","value":"2.1.330"}` 固定（`pin` 的值是 `latest` 也回 `invalid_claude_version`）。下次啟動時套用：執行中的帳號 `pendingRestart` 變成 `true`，這次開機照舊。
- `InstanceStatus.claudeCode`（只在 Linux 就緒時）：`version` 是 `claude --version` 印出的版本（讀到之後才有），`pinned` 是這次開機固定的版本（跟著最新版時沒有）。帳號設定的 `claudeVersion` 和 `pinned` 不同，就是改了、還沒重新啟動。
- 換版本失敗（帳號已經裝著別的版本）：`setup` 是 `failed`，錯誤 `claude_version_switch_failed`（`account`、`version`、`detail`），重試規則同其他安裝失敗。
- 下次啟動才套用的意思：這次開機還沒取走設定（還沒走到準備 Linux 的那一步）時，修改直接用在這次開機，`pendingRestart` 不變。
- 固定的版本不存在（下載伺服器回 404）：`setup` 是 `{"kind":"failed","error":{"code":"claude_version_unavailable","params":{"account","version"}}}`，這次開機不再重試；`claude` 工作階段直接回同一個錯誤。改選其他版本或最新版，下次啟動時套用。
- 設定備份（`claudeVersion`，最新版時不寫）與帳號封存都帶著。
- CLI：`cm create … --claude-version <版本|latest>`、`cm edit <帳號> --claude-version <版本|latest>`，送出前先照同一套規則檢查；`cm list --json` 的 `instance.claudeVersion`。
- 舊的固定版本照樣讀得回來：讀取（資料庫、備份、帳號封存、協定）只檢查格式，最低版本只在新的輸入（`instance.create`、`instance.update`、CLI、App）檢查；以後提高最低版本時，既有的固定版本不會變成最新版。

#### Claude 與 Codex

`Instance.hasClaude`、`Instance.hasCodex`：帳號有沒有 Claude、有沒有 Codex，至少有一個；沒有這兩個鍵的（舊版 daemon、以前的帳號封存）只有 Claude。每段對話各自記得是哪一家，規則與還沒有的部分見 `docs/codex.md`。

- 建立時由 `instance.create` 決定，之後只由 `instance.addProvider`、`instance.removeProvider` 改；`instance.update` 的 `patch` 沒有這兩欄。
- `InstanceStatus.codex`（`{setup, version?, signIn, signingIn?}`）：帳號的 Codex 上次看到的樣子，Linux 停止後保留。只在帳號有 Codex 時才有。
  - `setup`：`{"kind":"waiting"}`（下次啟動 Linux，或前面的做完才裝）、`{"kind":"installing","percent":42}`（下載的進度，還不知道時沒有）、`{"kind":"ready"}`、`{"kind":"failed","error":{…}}`。`version` 是 Linux 裡正在用的版本，讀到之後才有；更新 App 以後，新的一版在背後裝好、換上去以前都是舊的，`setup` 照樣是 `ready`。
  - `signIn`：`{"kind":"unread"}`（還沒讀過）、`{"kind":"signedOut"}`、`{"kind":"signedIn","email":"…","plan":"plus","isKey":false}`（`plan` 是 OpenAI 自己的字；`isKey` 是以 API 金鑰登入，說不出是誰）、`{"kind":"ended","email":"…"}`（登入失效，要重新登入）、`{"kind":"leftBehind"}`（帳號是從副本匯入的，登入不在副本裡，要重新登入）。`email`、`plan` 不知道時沒有。
  - `signingIn`：正在進行的登入，或上一次失敗的：`{way, step, startedAt}`。`way` 是 `browser`（在帳號的瀏覽器登入 ChatGPT，頁面自己交回）或 `deviceCode`（在 OpenAI 的頁面輸入代碼，用哪個瀏覽器都行）；`step` 是 `{"kind":"starting","isPreparingBrowser":false}`、`{"kind":"waiting","userCode":"…","page":"…"}`（代碼與輸入它的頁面，只有 `deviceCode` 才有）、`{"kind":"failed","error":{…}}`。登入成功時，它和新的 `signIn` 在同一次更新裡消失；沒成就留在 `failed`，直到再登入一次、取消，或在別處登入成功。
- `signedInAs`、`engines` 與 `instance.quota` 的 `fiveHour`、`weekly` 只說 Claude 的。
- 帳號沒有 Claude 時：`signedInAs` 是 `null`，`engines`、`claudeCode` 不出現，`fiveHour`、`weekly` 是 `null`；`setup` 只有 `system`、`packages` 兩步就是 `done`，Codex 自己的在 `codex.setup`。`instance.create` 帶 `claudeVersion`，或 `instance.update` 改只對 Claude 有用的設定（`engine`、`claudeVersion`、`claudeOptions`、`syncHostSessions`、`shareSessions`），都回 `provider_missing`。對這種帳號叫 Claude 才有的方法（`engine.*`、`claude.models`、`instructions.*`、Claude 桌面版的）也一樣。

#### 代理伺服器變更

帳號的 Linux 經帳號的網路閘道連外，代理伺服器的變更由閘道直接套用：

- `proxy.update` 改了主機、連接埠、帳密、連結或前置，或 `instance.update` 換了 `proxyId`：執行中的帳號立刻改用新設定。代理伺服器改了，直接或間接經過它的代理伺服器也跟著變，用到其中任何一台的帳號與 SSH 路線都一樣。經舊代理的連線全部中斷（guest 收到 RST），DNS 快取清空，健康度從 `unknown` 重新開始，不需要重新啟動。停止中的帳號在下次啟動時讀取。
- 改名等不影響連線的變更不會中斷連線。
- 新設定讀不出來（例如鑰匙圈拒絕，或路線裡有一段讀不出來）或帳號不再有代理伺服器時，不會沿用舊的代理：閘道改為沒有出口（新連線立刻失敗、DNS 回 SERVFAIL、什麼都不連），Linux 繼續執行但連不上網路。`InstanceStatus.lastError` 說明原因（`proxy_not_set`、`keychain_failed` 等），`proxyHealth` 消失；之後有可用的代理設定時立刻恢復，`lastError` 清除。
- 帳號的代理伺服器只能更換、不能拿掉：`instance.update` 的 `patch` 不能清除 `proxyId`，使用中或有別的代理伺服器經過的，`proxy.delete` 回 `proxy_in_use`。

#### 時區與語言跟隨代理

什麼時候查、怎麼決定、問誰，見 [proxies.md](proxies.md)〈時區與語言跟隨代理〉。

- `Instance.followProxyRegion`：`true` 是時區與語言跟著代理的出口，`false` 是使用者自己選的。沒有這個鍵表示還沒有人說過（從 0.1.66 或更早升級的帳號；daemon 先當作只跟時區時也一樣），介面當作跟隨。
- `Instance.isTimezoneSettled`：時區是自己選的，或已由帳號現在這個代理的出口確認。換了代理、代理的位址、連結、帳密或前置變了，都會回到 `false`。
- `instance.create` 的 `followProxyRegion`：沒給時，有 `timezone` 是 `false`，沒有就是 `true`。`false` 又沒有 `timezone` 回 `invalid_request`。
- `instance.update` 的 `patch.followProxyRegion`：`true` 開始跟隨並立刻查出口；`false` 是自己選，不再查。沒給而有新的 `timezone` 或 `locale`，也是自己選。跟隨、而 `isTimezoneSettled` 是 `false` 的帳號改成自己選時要一起給 `timezone`，否則回 `invalid_request`。App 用它說出舊帳號原本的選擇；daemon 已經先改過時區的帳號，說 `false` 會放回原本的時區。
- `instance.start` 與 `terminal.attach` 的自動開機：`isTimezoneSettled` 是 `false` 時，在所有事之前先以 `checkingProxy` 查出口，最多 45 秒，`instance.stop` 可以取消。查不到就失敗：代理伺服器的問題照原來的錯誤碼，代理能用而出口不明是 `proxy_location_unknown`。是 `true` 時照常啟動，同時查一次。Linux 起來後沒有帳號的時區時會再給它幾次，還是不行就停下，回 `timezone_not_set`。
- `timezone` 可以是舊名稱（`Asia/Calcutta`、`US/Pacific`）：照原樣存下，交給 Linux 時換成現在的名稱。不是地名、`Etc/…`、`UTC` 或 `GMT` 的回 `invalid_timezone`。
- `proxy.test` 與 `proxy.recheck` 查到的出口，立刻用在跟隨這個代理的每個帳號，不論有沒有在執行；`proxy.testDraft` 不會，`proxy.recheck` 的 `providers` 看的出口和那些帳號不是同一種時也不會。
- daemon 自己改了時區、語言或確認了時區，同樣送 `instance.changed`。

#### 隱藏的代理伺服器

公司管理的帳號（它的 Linux 登入過監控清單上的席位，`docs/monitoring.md`「公司管理的代理」）與帶著隱藏代理的帳號（以前匯入的副本，或副本裡標為 `hidden` 的代理），代理伺服器由公司管理（規則見 `docs/data-model.md`「隱藏的代理伺服器」、`company_proxies`）：

- `InstanceView.proxyHidden` 為 `true`：用戶端顯示「代理由公司管理，如需更換請聯絡管理員」，只顯示位置、延遲與狀態，不提供代理伺服器選擇。`instance.proxyId` 仍是一個 id，但它不在 `proxy.list` 裡；公司管理、還沒有代理的帳號 `proxyId` 為 null。`InstanceView.managed` 為 `true` 表示帳號是公司管理的（監控過），公司可以從遠端替換它的代理伺服器。兩個欄位只有 `true` 時才出現。
- `instance.update` 把 `proxyId` 換成別的或設定出口位置修正、`proxy.update`／`proxy.delete` 這個 id、`instance.create`、SSH 伺服器或別的代理伺服器的 `front` 用這個 id，都回 `proxy_managed`，什麼都不改。`patch` 帶著原本的 `proxyId` 不算更換。
- `proxy.test` 與 `proxy.recheck` 照常可用（健康度與出口位置），錯誤只以中性名稱 `managed-<32 位十六進位>` 稱呼它（參數 `proxy`），訊息與參數都不含它的位址、連接埠或使用者名稱；失敗的 log 也不記原因鏈。
- 刪除帳號時隱藏的代理伺服器一定一併刪除（不論 `deleteProxy`），不送 `proxy.removed`。

#### 區網存取

`Instance.lanAccess`（預設 `false`）開啟時，帳號的 Linux（含帳號的 Google Chrome）可以從這台電腦直接連到私有位址（`10.0.0.0/8`、`172.16.0.0/12`、`192.168.0.0/16`、`100.64.0.0/10`）：可用 TCP、UDP 與 ping，對方看到的是這台電腦的區網 IP；連到網際網路仍只經過帳號的代理伺服器。閘道的處理方式見 `docs/netstack.md`。

- `instance.update` 的 `patch.lanAccess`：寫進資料庫後立刻套用到帳號的網路閘道，Linux 不必重新啟動，`pendingRestart` 不變；Linux 沒在執行時同樣立刻生效，下次啟動沿用。關閉時，這個帳號經區網的連線全部中斷。值沒有改變時什麼都不做。
- 新帳號一律關閉：`instance.create` 沒有這個欄位。
- 還原備份或匯入帳號之後一律關閉，要由使用者再開啟一次：設定備份不帶這項設定；帳號封存帶著原本的值，但匯入時改為關閉（和服務連接埠「保留規則、匯入後停用」的做法相同，見 `docs/service-ports.md`）。`system.reset` 之後留下的帳號（例如重設途中才建立的）也是關閉。
- 從區網連進 Linux 不受這個設定影響，仍用服務連接埠。
- 閘道的開關改變時，daemon 的 log 記一行 info，只有帳號 id 與開或關。
- CLI：`cm edit <帳號> --lan-access on`，關閉時改為 `off`；`cm create` 沒有這個參數。
- 區網直接交換的位元組不算進 `instance.traffic`（那是經代理的流量）。

#### Claude 啟動參數

帳號可以開啟一組 Claude Code 參數與環境變數，daemon 在這個帳號之後新開的每個 `claude` 前面加上參數、在它的環境裡設好變數（終端機分頁、對話分頁、子工作階段、在 Mac 終端機用 `claudeN`、派工任務；`-p` 是否也加、App 的分頁是否也加依各項而定）。已經在跑的工作階段保留開始時的參數。清單在 daemon（`crates/cm-daemon/src/claude_launch/catalog.rs`），新增一個參數＝清單加一筆，再加上 App 各語言的文字。

`claude.launchOptions` 回傳 `ClaudeLaunchOption[]`：`id`、`flags`（加上的參數，可以是空的）、`env`（設定的環境變數，`{name, value}[]`）、`decidedBy`（工作階段自己帶了其中任何一個，這項就不加）、`isForPrintMode`（`-p` 是否也加）、`isForApp`（App 自己的終端機與對話分頁是否也加；`false` 時只給在這台電腦的終端機執行的 `claudeN`／`cm claude`，也就是用戶端是 `cm`、而且有 `tty` 的 `claude`）、`isRisky`（App 開啟前先確認）、`isExperimental`（Claude Code 標為實驗性的功能，App 在名稱旁標「實驗性」）。目前四項：

| `id` | 加上 | 視為已自行決定 | `-p` | 說明 |
|---|---|---|---|---|
| `chrome` | `--chrome` | `--chrome`、`--no-chrome` | 加 | 讓 Claude 經瀏覽器裡的 Claude 擴充功能操作網頁 |
| `skip-permissions` | `--dangerously-skip-permissions`，並在 `--settings` 加 `skipDangerousModePermissionPrompt: true` | `--dangerously-skip-permissions`、`--allow-dangerously-skip-permissions`、`--permission-mode` | 加 | 在帳號的 Linux 裡執行指令、改檔都不再詢問；App 開啟時已先確認，所以不再顯示 CLI 自己的警告畫面 |
| `code-mode` | 環境變數 `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1`（實驗性） | 無 | 不加 | [Code Mode](https://code.claude.com/docs/en/code-mode)：Claude 寫 JavaScript 把多個工具呼叫串在一步裡執行，長指令跑著時也能回話。見下方「Code Mode」 |
| `fullscreen` | 環境變數 `CLAUDE_CODE_NO_FLICKER=1`；只給終端機裡的 `claudeN`／`cm claude`（`isForApp: false`） | 無 | 不加 | [全螢幕介面](https://code.claude.com/docs/en/fullscreen)：Claude Code 畫在終端機的備用畫面上。新帳號預設開啟。見下方「全螢幕介面」 |

- **只加給工作階段**：參數中有 `--version`／`-v`／`--help`／`-h`，或第一個不是選項的字是子指令（`mcp`、`config`、`update`、`doctor`、`plugin`、`install`、`setup-token`、`auth`、`agents`、`attach` 等，清單在 `arguments.rs`），一律不加。只看 `--` 之前的參數。
- **明確的參數優先**：帶了 `decidedBy` 的任何一個（單獨或 `旗標=值`）就不加這一項。對話分頁自己選權限模式時（`--permission-mode …`／`--dangerously-skip-permissions`）不受 `skip-permissions` 影響；沒選時照常加上。
- **`--settings`**：Claude Code 只讀最後一個 `--settings`，所以參數要的設定合併進呼叫端最後一個 JSON 物件形式的 `--settings`（呼叫端已設的鍵優先），沒有時另加 `--settings=<JSON>`。呼叫端給的是設定檔路徑時不動它、也不加設定。
- **`-p`（無人操作）**：兩項都加。`--chrome` 在 `-p` 照樣生效；擴充功能沒連上時 Claude Code 只會回報工具不能用，不影響執行。派工任務自己帶 `--permission-mode bypassPermissions`，所以只會多 `--chrome`。注意：在略過權限的模式下，Claude Code 讓瀏覽器工具也略過擴充功能的網站權限確認。
- **順序**：依清單順序放在最前面，之後才是 `--mcp-config` 等 daemon 自己加的參數與工作階段的參數。
- **環境變數**：經 Linux 的 session launcher 以 `-e` 設定，排在工作階段自己的變數（終端機的 `COLORTERM` 等、派工任務的 git 身分）前面；launcher 依序設定，所以同名時工作階段自己的值為準。只有直接開的 `claude` 有；`cm shell` 裡自己打的 `claude` 沒有。不用 `--settings` 的 `env`：對話分頁自己的 `--settings` 已有 `env`，合併只看第一層的鍵，會把我們的變數蓋掉。
- `instance.update` 的 `patch.claudeOptions` 整組取代。每個 id 都要在清單裡，或本來就在這個帳號上（較新版本開的）；否則回 `invalid_request`（參數 `option`、`known`），什麼都不改。結果整理成排序、不重複，最多 32 個。
- 新帳號一律是 `["fullscreen"]`（`cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS`，store 建立帳號時寫入）；在這之前就有的帳號由 migration 0041 補上一次。設定備份（`claudeOptions`，空的時不寫這個鍵）與帳號封存都帶著，還原、匯入照原值：還原這一版之前的備份會照備份的內容，沒有 `fullscreen`。公司交付的帳號同樣可以設定。
- CLI：`cm edit <帳號> --launch-option chrome=on`（可重複；`off` 關閉；id 裡的 `_` 視為 `-`，所以 `code_mode=on` 也可以）；不認得的 id 會列出可用的與各自加上的東西（如 `code-mode (CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1)`）。`cm list --json` 的 `instance.claudeOptions`。

##### Code Mode

依 Claude Code 文件（`code.claude.com/docs/en/code-mode`、changelog）與在測試帳號上的實測：

- **哪裡有**：終端機分頁、`claudeN`、對話分頁與子工作階段（後兩者也是互動的 `claude`，經同一條路徑）。派工任務與所有 `-p` 不加：Claude Code 的 Code Mode 只在終端機裡的互動工作階段運作，`-p` 不支援（在測試帳號上帶不帶變數，`-p` 的工具呼叫與 stream-json 事件都一樣，也沒有多出任何輸出；但那個帳號經閘道，本來就進不了 Code Mode，所以這只證明變數不妨礙 `-p`）。
- **Claude Code 自己檢查條件**：2.1.323 以上、直接連 Anthropic 的訂閱或 Console 登入（不經閘道、`ANTHROPIC_BASE_URL`、`apiKeyHelper`／`ANTHROPIC_AUTH_TOKEN`）、支援的模型、沒有關掉功能旗標下載（`DISABLE_TELEMETRY` 等）、沒有 OpenTelemetry 匯出。不符合時工作階段照常開始，開頭一行說明原因（例如「Code Mode (experimental) isn't available: … only works directly with the Anthropic API …」，`/status` 也看得到），用一般工具。daemon 不預先判斷，也不改帳號的設定檔。
- **第一次確認**：每個 Linux 使用者第一次進 Code Mode 時，Claude Code 在終端機問要不要開啟（答案記在 `~/.claude.json`），同意後自己重新啟動一次。`CLAUDE_CODE_EXPERIMENTAL_CODE_MODE_RESTART`、`CLAUDE_CODE_EXPERIMENTAL_CODE_MODE_RESTARTED_FROM` 不在文件裡，看來是 Claude Code 這次重新啟動時自己設給新行程的記號；我們不設定、也不轉送它們。2.1.327 之前在 Linux 上這次重新啟動偶爾會直接回到 shell（工作階段結束），2.1.327 修正。
- **對話分頁**：Claude Code 2.1.326 以前，只要有外掛（mod）掛了工具呼叫的 hook 就不開 Code Mode；我們的 `cm` 外掛掛了 `tool.check`／`tool.call`，所以對話分頁照常用一般工具。2.1.327 起不再因此拒絕，對話分頁也會進 Code Mode。依文件，Code Mode 裡每個工具呼叫照樣經權限規則、`PreToolUse`／`PermissionRequest` hook，以原本的名稱（`Bash`、`Edit`…），執行程式碼的工具叫 `REPL`（輸入在 `tool_input.code`）。外掛的 `tool.call` 對每個工具一視同仁，所以推測對話檢視會把 `REPL` 顯示成一般工具列（輸入是那段程式碼），裡面的工具呼叫照常各自一列、權限詢問照常出現在對話裡。這部分沒有實測（見下）。
- **其他限制**（Claude Code 的）：Code Mode 的對話只能在 Code Mode 開著時恢復，關掉後 `--resume`／`--continue` 會被拒絕；在 Code Mode 開始前就有的對話恢復時不進 Code Mode。Code Mode 工作階段裡不能用 Claude in Chrome、Remote Control、computer use。
- **沒有實測的部分**：測試帳號 Demo／Demo1 經 `ANTHROPIC_BASE_URL` 閘道連線，Claude Code 一律不開 Code Mode；所以第一次確認與重新啟動、對話分頁在 Code Mode 下的工具列／權限詢問／結果，都只依文件推論。要驗證需要一個直接以 Anthropic 帳號登入、Claude Code 2.1.327 以上的帳號。

##### 全螢幕介面

依 Claude Code 文件（`code.claude.com/docs/en/fullscreen`、`env-vars`）與在測試帳號上的實測：

- **是什麼**：`CLAUDE_CODE_NO_FLICKER=1` 讓 Claude Code 用全螢幕的繪製方式：畫在終端機的備用畫面（alternate screen，`CSI ?1049h`）上，像 `vim`；輸入框固定在下方、只畫看得到的訊息，長對話記憶體不增加。結束時回到原本的畫面，shell 的歷史與我們的問題都在原處，Claude Code 只在下面印出「Resume this session with …」。
- **使用上的不同**（Claude Code 的）：捲動用滑鼠滾輪或 PgUp／PgDn（Mac 鍵盤是 Fn+↑／↓），捲到最下面或按浮出的「Jump to bottom」回到最新；滑鼠點選、拖曳選取都由 Claude Code 處理，放開時自動拷貝（Linux 裡沒有剪貼簿程式，走 OSC 52，由 `cm` 寫進這台電腦的剪貼簿，見 `docs/architecture.md`）；終端機自己的 `Cmd+F` 搜不到對話，改按 `Ctrl+O` 進對話紀錄再按 `/`，或按 `[` 把整段對話寫進終端機的捲動緩衝區。暫時要終端機原生的選取，Terminal.app 按住 Fn、iTerm2 按住 Option 拖曳。
- **只給終端機裡的 `claudeN`／`cm claude`**（`isForApp: false`，`SessionRequest.surface()`：用戶端是 `cm` 而且有 `tty`）。App 的終端機分頁與對話分頁照舊用原本的繪製方式：對話分頁讀它背後的終端機畫面（例如 `claudeChat/terminalConfirm.ts` 的自動確認），換成只畫可見範圍的備用畫面需要另外驗證；終端機分頁的「尋找」與選取也會看不到對話；而且這兩種分頁本來就是乾淨的新畫面，沒有要遮住的 shell 歷史。派工任務（`-p`、沒有 `tty`）、管線模式的 `claudeN` 也不加。
- **預設開啟**：新帳號與既有帳號（migration 0041）都有這一項；帳號在「一般 → Claude → 啟動參數」或 `cm edit <帳號> --launch-option fullscreen=off` 關閉。
- **終端機自己說了算**（`terminal.attach` 的 `env`，排在啟動參數之後，所以同名時為準）：
  - 使用者在 shell 自己設的 `CLAUDE_CODE_NO_FLICKER`、`CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN`、`CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT` 原樣轉送（只收 1–8 個英數字，其他值不送），例如 `CLAUDE_CODE_NO_FLICKER=0 claude1` 單次改回原本的畫面。依文件，`DISABLE_ALTERNATE_SCREEN=1` 比 `NO_FLICKER` 優先。
  - Claude Code 在 Linux 裡看不到 Mac 的終端機，所以文件裡它自己會改回原本畫面的情況由 `cm` 判斷，沒有自己設 `NO_FLICKER` 時送 `0`：在 tmux 裡（有 `TMUX`）且 `tmux display-message -p '#{client_control_mode}'` 回 `1`（iTerm2 的 `tmux -CC`；2 秒沒回答當作不是）；Windows 上經 SSH 連進來（有 `SSH_CONNECTION` 或 `SSH_CLIENT`）。
  - Windows Terminal 等 ConPTY 主控台會把全螢幕介面的局部重畫弄亂、留下殘影，文件要在 Windows 上直接開的全螢幕工作階段設 `CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT=1`（每一格都重畫）。Linux 裡的 Claude Code 不知道畫面在 Windows 上，所以 Windows 版的 `cm` 一律送這個值（使用者自己設了就用他的）；在傳統畫面下它沒有作用。
- **`cm` 自己的問題不留在畫面上**：開啟工作階段前問的「要和 claudeN 共用 … 嗎？[Y/n]」（以及共用時的「要繼續嗎？[y/N]」）在工作階段開成之後，從畫面上擦掉（游標上移那幾列再清到底，列數依終端機寬度與字寬計算），所以 Claude 從那裡開始畫，結束後也不會在 shell 歷史下面再看到。回答「否」、或開啟失敗時保留，讓錯誤有上下文。開機進度本來就會自己清掉。`cm folder add` 的同一組問題不擦，那是指令的結果。
- **結束時把終端機還原**：`cm` 邊轉送邊記下程式開了、還沒關的終端機模式（備用畫面 1049／1047／47、滑鼠回報 1000／1002／1003／1005／1006／1015／1016、焦點 1004、括號貼上 2004、同步輸出 2026、隱藏游標、kitty 鍵盤協定的 `CSI > … u`）。工作階段結束時還開著的（Claude Code 當掉、帳號被停止、連線中斷），依相反順序關掉，免得 shell 停在備用畫面、滑鼠移動變成亂碼輸入。Claude Code 正常結束會自己關，這時不多送任何東西。
- **實測**（Demo1，Claude Code 2.1.327，經已安裝 App 的 `cm shell -t`、在偽終端機裡）：帶 `CLAUDE_CODE_NO_FLICKER=1` 時，`claude` 行程的環境裡有這個變數，輸出一開始就是 `CSI ?1049h` 與滑鼠模式 1000／1002／1003／1006，Haiku 回了「ok」，`/exit` 後依序關掉滑鼠模式與 `CSI ?1049l`；不帶或帶 `=0` 時沒有備用畫面（這個帳號原本就是傳統畫面）。daemon 依帳號設定加變數、`cm` 的判斷、問題擦除與模式還原，以 fake runtime 在偽終端機裡測過（`crates/cm-cli/tests/fullscreen.rs`）。
- **沒有實測**：Windows 版（Windows Terminal、主控台、經 SSH）只依文件與 Mac 上的 xwin 編譯；iTerm2 的 `tmux -CC` 只以假的 `tmux` 測過判斷。

#### 同時進行的任務

`Instance.taskLimit`（沒有這個鍵＝自動，沒有自己的上限）：Claude 自己開的子對話與進行中的協作任務合計，同時最多幾個；使用者自己開的對話不算。規則見 `docs/delegation.md`〈同時進行的任務〉。

- `instance.update` 的 `patch.taskLimit`：`{"kind":"auto"}` 回到自動，`{"kind":"set","value":N}` 設為 N（1–1024，其他回 `invalid_request`，什麼都不改）；省略時不變。立刻生效、不改 `pendingRestart`；正在進行的工作不受影響。
- `terminal.attach` 的 `subSession: true`：App 替 Claude 自己開的子對話的 `claude` 工作階段加上，那個工作階段開著時計入這個帳號的數量（派工時由 daemon 檢查）。其他用戶端不帶。
- 新帳號一律自動；設定備份（`taskLimit`，自動時不寫這個鍵）與帳號封存都帶著，還原、匯入照原值，超出範圍的值當成自動。
- CLI：`cm edit <帳號> --task-limit auto|N`；`cm list --json` 的 `instance.taskLimit`。

#### 搬移帳號的磁碟

`instance.moveDisk` 把帳號的 Linux 磁碟搬到另一個位置（`docs/data-model.md`〈帳號磁碟的位置〉）。一次只搬一個帳號，其他的排隊。帳號在這段期間能做什麼見 `docs/instance.md`〈搬移帳號的磁碟〉。

- 狀態：`{"kind":"moving","to":…,"stage":…,"stages":[…]}`，從排隊到 `instance.moveDisk.ended` 都是。`to` 是目的地的路徑，`stage` 是現在的階段，`stages` 是這次搬移會經過的階段，依序。

  | `stage` | 在做什麼 | 可以取消 |
  |---|---|---|
  | `waiting` | 等別的帳號搬完 | 可以 |
  | `preparing` | 檢查帳號與目的地 | 可以 |
  | `copying` | 複製 | 可以 |
  | `verifying` | 重讀複本，和原來的比對 | 可以 |
  | `switching` | 複本成為帳號的磁碟 | 不行 |
  | `confirming` | 從新的位置啟動一次，確認能用，再停下 | 不行 |
  | `removingOld` | 刪除原來的 | 不行 |

- 結果（`outcome`，以 `kind` 區分）：

  | `kind` | 意思 |
  |---|---|
  | `moved` | 搬過去了，也能用。`freed` 是原來的磁碟空出多少位元組；原來的還刪不掉時為 0（見 `oldDisk`） |
  | `notChecked` | 搬過去了，但和磁碟無關的原因（`error`，例如代理沒有回應）讓它沒辦法啟動一次來確認；原來的留到它下次啟動 |
  | `startFailed` | 搬過去了，但從那裡啟動失敗（`error`）；原來的留著，`instance.moveDisk.back` 可以搬回 |
  | `failed` | 還在原位置，`error` 是原因，例如 `disk_move_failed` |
  | `cancelled` | 還在原位置：使用者取消了 |

- `InstanceStatus.oldDisk`（有才出現；TypeScript 是 `oldDisk?: OldDisk`）：上次搬移留在原位置的檔案，`{path, bytes, canGoBack, isUsedElsewhere?}`。`path` 是那個位置，`bytes` 是刪掉能空出多少（上次量到的；那個磁碟不在或沒有回應時，是搬移時量到的大小）。`canGoBack` 為 `true`：帳號還沒從現在的位置啟動過，搬回去不會失去任何東西；啟動過就是 `false`，只等著刪除，由 daemon 自己刪。`isUsedElsewhere`（省略就是沒有）：搬走以後別的電腦用過這個磁碟，裡面是它的檔案了，daemon 不會刪，使用者知道了以後可以不再顯示（`instance.moveDisk.keepOld`）；搬移結束、daemon 啟動、帳號啟動、有人要刪、磁碟接回來時各核對一次；還搬得回去時，有人察看各個位置（`diskLocation.list`）也核對一次，所以磁碟離開過而 daemon 沒發現也看得出來。讀不到那個磁碟時照上次核對的說。
- 目的地空間不夠一律是 `disk_location_unusable`（`reason: not_enough_space`、`path`、`needed`、`available`，後兩個是位元組數）；複製到一半才滿的是 `disk_move_failed`（`reason: target_full`）。
- 切換以前 daemon 就結束了的搬移，下次啟動時作罷：帳號還在原位置，並送一次 `notice`（`disk_move_unfinished`，帶 `instance`，`params.path` 是原本要去的位置）。已經以 `failed` 或 `cancelled` 結束的，以及送過這個通知的，再啟動時都不送，即使那個磁碟不在、複本還沒刪掉。

### 帳號頭像

每個帳號可以有一張自己的頭像，只存在這台電腦。圖檔是帳號資料夾裡的 `avatar.png`，資料庫與 `Instance` 只帶它的版本 `avatar`（PNG 的 SHA-256 前 16 個十六進位字元；`null` 表示沒有頭像，介面顯示名稱的第一個字加帳號顏色）。

- `instance.setAvatar`：`image` 是使用者選的原始圖檔（PNG、JPEG、WebP，或 GIF 的第一格），base64 之前最多 10 MiB（`MAX_AVATAR_INPUT_BYTES`）；`crop` `{x, y, size}` 是要留下的正方形，以套用 EXIF 方向後的原圖像素計（就是瀏覽器顯示的 `naturalWidth`／`naturalHeight`），可超出邊緣 1 像素以容許四捨五入；沒給時取置中最大的正方形。
- daemon 在解碼前先看檔頭：邊長超過 16384、總像素超過 5000 萬，或解碼要配置超過 256 MiB 時一律拒絕，所以壓縮炸彈不會真的被解開。解碼後裁成正方形、以 Lanczos 縮放成 512×512，重新編碼成不含任何中繼資料（EXIF、位置、文字區塊）的 8-bit PNG；全不透明的圖不帶 alpha。同時最多兩張圖在處理。
- 讀不懂、格式不支援、太大或空的圖回 `avatar_invalid`（參數 `field: "image"`）；`crop` 不在圖內回 `invalid_request`（`field: "crop"`）。失敗時什麼都不改。HEIC 由介面先轉成 PNG 再送（WebView 讀得懂時）。
- 寫入順序：先在帳號資料夾寫暫存檔並 `fsync`，記下新版本，再以改名換上 `avatar.png`；改名失敗時把版本改回去。和 `instance.update` 共用同一把帳號更新鎖。成功後發出 `instance.changed`，每個視窗依新的版本再取一次圖。
- `instance.clearAvatar` 清掉版本並刪除檔案；刪除帳號時檔案隨帳號資料夾一起移除。`instance.update` 與設定還原都不會改動版本（還原只在備份帶著頭像時換上它）。
- `instance.avatar` 讀 `avatar.png`（不跟隨連結；不是 PNG 或超過 2 MiB 的檔案視為沒有），回 `{version, dataUrl}`，`version` 由實際讀到的位元組算出。
- 帳號封存與設定備份都帶著頭像，見 `crates/cm-daemon/src/account_archive/README.md` 與 `docs/data-model.md`「設定備份」；公司交付的帳號是帳號封存，所以同樣帶著。

### 桌布

App 介面後面可以放一張使用者選的圖，只存在這台電腦。圖檔是資料資料夾裡的 `wallpaper.jpg`，不進資料庫；偏好 `wallpaper` 只帶它的版本與顯示方式 `{version, dim, blur, fit}`（預設與範圍見 `docs/data-model.md` 的 `preferences`）。`version` 是 JPEG 的 SHA-256 前 16 個小寫十六進位字元，`null` 表示沒有桌布；只有 `wallpaper.set`、`wallpaper.clear` 與「移除所有資料」會改它。`prefs.update` 的 `wallpaper` 只能改 `dim`、`blur`、`fit`，帶著 `version` 也會被忽略。`dim` 與 `blur` 怎麼呈現（深色外觀調暗、淺色外觀調淡）由介面決定，daemon 只保存。

- 圖檔是使用者選的原始檔案（PNG、JPEG、WebP，或 GIF 的第一格），最多 50 MiB（`MAX_WALLPAPER_INPUT_BYTES`）：4K、8K 的圖存成 PNG 常有幾十 MB。一個框架最多 16 MiB，所以分段傳：
  - `wallpaper.beginUpload {size}` 回 `{upload}`；`size` 是 0 或超過 50 MiB 時回 `avatar_invalid`。上傳只放在 daemon 的記憶體，同時最多兩個（第三個取代最舊的），60 秒沒有新的一段就作廢。
  - `wallpaper.uploadChunk {upload, offset, data}` 依序送：`data` 是 1 位元組到 4 MiB（`WALLPAPER_CHUNK_BYTES`）的 base64，`offset` 必須等於已收到的位元組數，合計不得超過 `size`，否則回 `invalid_request`（`field: "offset"` 或 `"data"`）；daemon 先看 base64 的長度，超過就不解碼，解碼在 blocking 執行緒；不是 base64 回 `avatar_invalid`。作廢或不認得的上傳回 `not_found`。
  - `wallpaper.set {upload}` 取走整個上傳（不論成敗，之後都不能再用）；還沒傳完回 `invalid_request`。
- 7680×4320 的 8K 圖在解碼上限內（16-bit RGBA 也只要約 253 MiB）。長邊超過 5120 的 1.25 倍時直接以面積平均縮到 5120，不經 Lanczos：Lanczos 要把整個寬度在新高度上以浮點數暫存，8K 的圖要好幾百 MB。
- 解碼和頭像相同：先看檔頭，邊長超過 16384、總像素超過 5000 萬，或解碼要配置超過 256 MiB 時一律拒絕，所以壓縮炸彈不會真的被解開；依 EXIF 方向轉正。
- 透明的部分疊在黑色上；長邊超過 5120（`WALLPAPER_MAX_EDGE`）時等比例縮小（超過 1.25 倍時以面積平均，否則以 Lanczos），然後從像素重新編碼成 baseline JPEG（品質 90），所以 EXIF、XMP、位置、註解與色彩描述檔都不會留下。同一張圖每次得到同樣的位元組與版本。細節多到超過 9 MiB（保存上限，base64 後仍遠小於一個框架的 16 MiB）時依序改用品質 80、70，仍放不下就縮成 3/4 再試，最多四次；還是放不下回 `avatar_invalid`。同時只處理一張圖。
- 讀不懂、格式不支援、太大、空的或不是 base64 的圖回 `avatar_invalid`（參數 `field: "image"`，和頭像共用錯誤碼），什麼都不改。
- 寫入順序：在資料資料夾寫暫存檔並 `fsync`，記下新版本，再以改名換上 `wallpaper.jpg`；改名失敗時把版本改回去。圖放好之後才發出 `prefs.changed`，每個視窗依新的版本再取一次圖。`wallpaper.set`、`wallpaper.clear` 與「移除所有資料」共用一把桌布鎖。成功時回傳更新後的 `Preferences`，並記 log（版本、尺寸、位元組數，不含圖的內容）。
- `wallpaper.clear` 先清掉版本再刪除檔案（刪除失敗只記 log，之後的桌布會取代它），發出 `prefs.changed`；沒有桌布時不改偏好，也不發事件（留下的檔案照樣刪除）。
- `wallpaper.get {maxEdge?}` 讀 `wallpaper.jpg`（不跟隨連結；不是 JPEG 或超過 9 MiB 的檔案視為沒有），回 `{version, dataUrl, width, height}`；偏好沒有版本或檔案不在時回 `null`。
  - `version` 一律是保存的檔案的版本（由讀到的位元組算出，和偏好的 `wallpaper.version` 相同），即使回的是縮小的圖；`width`／`height` 是回傳那張圖的尺寸（保存的圖從 JPEG 檔頭讀出，不必解碼）。
  - `maxEdge` 必須在 256–16384 之間，否則回 `invalid_request`（`field: "maxEdge"`）。保存的圖長邊大於 `maxEdge` 時，在 blocking 執行緒解碼、等比例縮小（規則同上）並編成品質 88 的 JPEG（不保存；和 `wallpaper.set` 共用同一個處理名額）；否則原封不動回傳保存的檔案。
- 整個 `wallpaper` 偏好描述這台電腦：不進設定備份，還原時保留目前的值；帳號封存也不帶著它。「移除所有資料」清掉版本與顯示方式，並刪除檔案。

### 元件

只有一個元件：Linux 基底映像（`id` 為 `linux`，來源是 Debian 官方的 cloud image）。

```json
{"id":"linux","state":{"kind":"downloading","percent":42,"receivedMib":120,"totalMib":290},"version":"20261001-2618","sizeMib":1194}
```

- `state.kind`：`notInstalled`、`resolving`（查詢最新版本）、`downloading`（`percent?`、`receivedMib`、`totalMib?`）、`extracting`（`percent?`）、`installed`、`failed`（`error`）。
- `version`、`sizeMib`：目前安裝的版本與實際佔用的空間；更新進行中或更新失敗時仍是舊版本。
- 同一時間只有一個安裝；再次 `components.install` 會回傳進行中的狀態。安裝的是最新版本，已安裝時只會確認版本。
- `components.cancel`：下載到一半的檔案留在 `downloads/`，下次安裝從中斷處接續。下載完成後（驗證或解壓縮中）無法中途停止：安裝會做完並成為目前版本，`components.cancel` 最多等 5 秒，回傳當下的狀態（仍是 `extracting`）。
- `components.remove`：把 `components/linux` 移到 `trash/` 並刪除下載暫存。已建立的帳號磁碟是獨立的 clone，不受影響；新帳號第一次啟動時會重新下載。
- 帳號啟動時若沒有基底映像，會自動安裝（階段 `waitingForDownload`）。安裝失敗或被取消時，啟動以同一個錯誤（或 `cancelled`）失敗。
- 下載直接由 Mac 連線（不經任何代理），User-Agent 為 `claude-manager-dev`；細節見 `docs/vm.md`「基底映像」。

### 代理伺服器檢查

`proxy.test`、`proxy.recheck` 與 `proxy.testDraft` 經由代理伺服器查詢出口 IP：

```json
{"exitIp":"203.0.113.7","country":"US","latencyMs":815,
 "location":{"country":"United States","countryCode":"US","region":"California","city":"Los Angeles",
             "timezone":"America/Los_Angeles","source":"ipwho.is"},
 "isSplit":true}
```

- `exitIp`、`country` 與 `location` 是 Claude 看到的出口；還沒看到，或走這個代理的帳號都沒有 Claude 時，是一般網站看到的。`isSplit` 是 `true` 表示代理按網站分流，一般網站看到的在另一個國家；只有 `true` 時才出現。`othersIp` 是一般網站看到的位址，只有代理沒有分流、Claude 看到的又是另一個位址時才出現；使用者替兩個位址中任何一個做的修正，對這個出口都算數。見 [proxies.md](proxies.md)〈以 Claude 看到的出口為準〉。
- `location` 是出口位址所在的地方，經同一個代理問位置服務，只給它出口位址；`source` 是回答的服務。查不到時是 `null`，測試照樣算成功。見 [proxies.md](proxies.md)〈問誰、給它什麼〉。
- 先以 SOCKS5 對查詢服務做一次 CONNECT（名稱交給代理解析），用來分辨代理本身的問題；不是 SOCKS5 的、經前置節點的與先經過別的代理伺服器的，經它的 Xray-core 做同樣的事，Xray-core 起不來回 `proxy_core_failed`，節點連不上（CONNECT 回了成功卻立刻關閉）回 `proxy_unreachable`（不是 `proxy_rejected`）；再以 HTTPS 查詢 `https://www.cloudflare.com/cdn-cgi/trace`，失敗時依序改問 `https://api.ipify.org`、`https://checkip.amazonaws.com`（都沒有國家）。
- `providers` 說這次替哪幾家問，每一家各自知道要問誰，沒寫到的一家不問：有 `claude` 才問下面的 `claude.ai`；`codex` 看一般網站看到的就夠。空的也只問一般的。沒給時照走這個代理的帳號有哪幾家（`proxy.testDraft` 看 `saved` 那一台；沒有的話看全部帳號）。
- 同時問 `https://claude.ai/cdn-cgi/trace`：`proxy.test` 與 `proxy.testDraft` 一律問，`proxy.recheck` 該問的時候才問；沒有帳號經它用 Claude 時都不問（[proxies.md](proxies.md)〈以 Claude 看到的出口為準〉）。名稱照帳號的方式經代理問 resolver，再連 IPv4 位址；它沒有回應不算失敗，最多多等 10 秒。
- TLS 只信任程式內建的 Mozilla 根憑證，不使用 macOS 的驗證器（它可能自行連網，不經代理）。
- 錯誤：連不上代理為 `proxy_unreachable`，逾時為 `proxy_timeout`，帳密被拒為 `proxy_auth_failed`，代理拒絕連線或查詢服務沒有正確回答為 `proxy_rejected`（`reason`）。代理本身可用（連得上第一個查詢服務），但三個查詢服務與 `claude.ai` 都沒有經由它回答出口 IP 時為 `exit_ip_unavailable`（`detail` 是每個服務的原因，給 log 用）：這不是代理的問題，帳號仍可使用它；只有時區跟隨它、又還沒確認的帳號不能啟動（`proxy_location_unknown`）。`proxy` 參數：`proxy.test` 是名稱，`proxy.testDraft` 是 `主機:連接埠`（用 `saved` 時是名稱）。
- 路線不只一台伺服器（經前置節點，或先經過別的代理伺服器）、又連不上或逾時時，最多多花 10 秒查是哪一段：`proxy_front_unreachable`、`proxy_exit_unreachable`、`proxy_auth_failed` 或 `proxy_exit_no_internet`，查不出來時照舊是原來的錯誤。做法與判斷見 [proxies.md](proxies.md)〈測試連線怎麼分段〉；公司管理的代理伺服器不查。
- `proxy.testDraft` 的主機、連接埠、帳密規則與 `proxy.create` 相同，錯誤碼也相同。

`proxy.health` 事件來自每個帳號自己的網路閘道（同一個代理伺服器在不同帳號可能不同）：

```json
{"event":"proxy.health","data":{"instance":"0192…","proxy":"0192…","health":"down"}}
```

### 登入（同帳號瀏覽器）

帳號的瀏覽器是 Linux 裡的 Google Chrome（見 `docs/browser.md`）：`browser.open` 一律開在 Chrome，`browser.status` 回報 `stopped`。Claude Code 的登入網址原樣開在那裡，由它在 Linux 裡的 `localhost` 回呼直接完成登入；還沒有 Chrome 時，登入等它裝好，從不改用別的瀏覽器。Linux 裡沒有終端機的程式要開網頁時，`cm-mcp open-url` 經 hub 送一行 `{"browse": url}`（Linux 不可信：只接受 http(s) 與 `claude://`，有速率限制，查詢字串不進記錄）。

1. Linux 裡的 Claude Code 要開啟瀏覽器時，終端輸出中的 OSC 7701 序列在送到任何終端之前就被攔截並移除（見 `docs/vm.md`）。
2. 網址原封不動。`redirect_uri` 通常指向 Claude Code 在 Linux 裡的監聽（`http://localhost:<port>/…` 或 `http://127.0.0.1:<port>/…`）；是 `https://platform.claude.com/oauth/code/callback` 時，頁面會顯示要貼回 Claude Code 的驗證碼。
3. 網址必須是 `https`、主機是 `claude.ai`、`claude.com`、`anthropic.com` 或它們的子網域、沒有帳密與特殊連接埠、長度 4 KiB 以內；其他網址只記一則警告（不記查詢字串），不做任何事。
4. 通過時產生 `LoginRequest` 並送出 `login.requested`；`snapshot.logins` 列出所有進行中的要求。同一個工作階段再要求同一個網址不算新的要求。Linux 裡還沒有 Chrome 時，要求帶 `browser` 說明頁面在等什麼：`{"kind":"preparing"}`（daemon 正在安裝）或 `{"kind":"failed","error":ApiError}`（裝不起來；以同一個 `url` 呼叫 `browser.open` 就再裝一次）。`browser` 改變時以同一個 `requestId` 再送一次 `login.requested`，裝好後沒有這一欄。沒有任何 App 視窗（`client` 為 `gui` 的連線）訂閱事件時，以 `open -b <App 識別碼>` 開啟 App；開不起來也沒關係：等著的登入與頁面留在快照（`logins`、`desktopWanted`），App 打開後接著處理。App 視窗在 `events.subscribe` 回應之前就算數，訂閱之後馬上出現的要求不會再開一次 App。

```json
{"event":"login.requested","data":{"requestId":"0192…","instance":"0192…","url":"https://claude.com/cai/oauth/authorize?…&redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&…","createdAt":"2026-10-14T10:00:00Z","browser":{"kind":"preparing"}}}
```

5. 有 Chrome（或剛裝好）時，daemon 將 `url` 交給同帳號的 `browser.open`，開在帳號的 Chrome（Chrome 還沒開時先排隊，送 `desktop.wanted`），不啟動另一個 VM、不複製網址或改開系統瀏覽器。剛裝好時先確認 Claude Code 還在聽 `redirect_uri` 的連接埠，沒有就以 `expired` 結束，不開死連結；使用者要求登入前 10 秒內在那個終端機打過字，或按了再試一次的，Chrome 才自己開，否則 `desktop.wanted` 帶 `fromGuest`。頁面顯示驗證碼時，代碼貼回 Claude Code 的終端機。daemon 不經手代碼，也不知道登入何時完成：產生新的要求後，每 2 秒讀一次登入的帳號，讀到或 10 分鐘後停止；`claude` 工作階段結束時也會再讀一次 `signedInAs`。
6. 要求在以下情況結束並送出 `login.finished`：交給帳號的 Chrome（顯示驗證碼的頁面除外，它留著）、`login.dismiss`，或等 Chrome 時同一個工作階段又要求登入（`dismissed`）；發出要求的工作階段結束、Claude Code 不再等它，或超過 15 分鐘（`expired`）。等 Chrome 安裝的時間不算，裝好或裝不起來時才開始計時。`dismissed` 只表示頁面已交給 Chrome 或要求已放棄，不能當成登入成功。每個帳號最多保留最新的 4 個要求（全部最多 16 個），擠掉的以 `expired` 結束。已結束的要求再 `login.dismiss` 一次不算錯誤；不認得的要求回 `not_found`。
7. log 只記網址的主機與路徑，從不記查詢字串、state 或登入的 email。

### Git 防護

帳號正在執行、而且能寫入某個共用資料夾時，Mac 端會撤銷它寫進該資料夾 git 儲存庫的危險設定，並把新的 hook 與指向外面的 `.git` 連結移到隔離區；規則與限制見 `docs/git-guard.md`。

`GuardItem`：

```json
{"id":"12","time":"2026-10-14T10:00:00Z","kind":"config","folder":"/Users/me/Developer",
 "repo":"/Users/me/Developer/app","path":"/Users/me/Developer/app/.git/config",
 "details":["core.fsmonitor","alias.st"],"accounts":["claude2"],"state":"quarantined","restorable":true}
```

- `id`：十進位數字的字串，永不重用。
- `kind`：`config`（設定檔裡的項目被拿掉）、`hook`（hook 被移走）、`link`（`.git` 檔、`commondir` 或 symlink 被移走）。
- `repo`：儲存庫的工作樹；沒有工作樹時是 git 資料夾本身。`path`：被動過的設定檔、hook 資料夾或連結。
- `details`：拿掉的設定名稱（整個檔案被換掉時為 `["*"]`）、移走的 hook 檔名，或連結原本指向的路徑。
- `accounts`：當時能寫入該資料夾的帳號指令。
- `state`：`quarantined`（副本保存中）、`restored`（已放回）、`expired`（副本已因空間上限被刪除）；`restorable` 表示現在可以 `guard.restore`（超過 16 MiB 的 hook 沒有副本，不能放回）。

`guard.restore {id}`：

- 只有每個被動過的路徑都還是防護留下的樣子（以雜湊比對）才放回；否則回 `guard_file_changed`（`path`、`saved`：保存副本的資料夾），什麼都不改。
- 已放回或副本已刪除的項目回 `guard_not_restorable`（`id`、`state`）；不認得的編號回 `not_found`（`what` 為 `guard item`）。
- 放回的內容同時成為基準：即使帳號仍在執行，也不會再被撤銷。

通知（`notice` 事件，參數都是字串；`instance` 是當時唯一能寫入的帳號，否則為 `null`）：

| `code` | `params` | 說明 |
|---|---|---|
| `git_config_reverted` | `id`、`folder`、`repo`、`path`、`keys`、`account` | 拿掉了會執行程式的設定；`keys` 以 `, ` 分隔，最多列 8 個 |
| `git_hook_quarantined` | `id`、`folder`、`repo`、`path`（hook 資料夾）、`hooks`、`account` | hook 被移到隔離區 |
| `git_link_quarantined` | `id`、`folder`、`repo`、`path`、`target`、`account` | 指向共用資料夾以外的 `.git` 檔或連結被移走 |
| `git_guard_failed` | `folder`、`repo`、`path`、`detail`、`account` | 無法撤銷，或讀不到 `.git` 檔讓 git 讀的外部設定（`path` 是那個檔案；`.git` 檔另以 `git_link_quarantined` 通知，見 `docs/git-guard.md`〈外部 git 資料夾的設定〉）；檢查之前不要在那裡執行 git。沒有 `id`，不能放回 |
| `git_guard_throttled` | `folder`、`count`、`account` | 同一個資料夾的通知太多，又有 `count` 則沒有逐一通知；`guard.list` 都有 |

- 前三種的 App 提示應附「放回」按鈕，呼叫 `guard.restore {id}`。
- 每個資料夾最多連續 5 則通知，之後每 20 秒多 1 則；同一個路徑 60 秒內再被撤銷會併入前一個項目，不另外通知。
- `account` 是帳號指令（例如 `claude2`），多個時以 `, ` 分隔。

### CLAUDE.md 與 AGENTS.md（個人指示）

`instructions.get`／`instructions.set` 讀寫帳號 Linux 裡 Claude Code 的使用者層級指示檔 `~/.claude/CLAUDE.md`（例如 `/home/george/.claude/CLAUDE.md`），`codex.instructions`／`codex.saveInstructions` 讀寫 Codex 的 `~/.codex/AGENTS.md`；App 設定視窗的「個性化」頁使用。四個用同一套程式，只差在哪個檔案；外掛只能讀 Claude Code 的。

- 都只在帳號狀態為 `running` 時運作，否則回 `instance_not_running`；不會啟動 Linux。讀取不算活動，不影響閒置停止。
- 經帳號既有的 SSH 連線，以客體使用者身分執行 cm-instance 內建的 Python 腳本（`crates/cm-instance/src/claude_instructions/`），不經 sudo；建立的 `~/.claude`、`~/.codex`（0700）與檔案都屬於該使用者。
- 不跟隨符號連結：檔案或它的資料夾是連結、檔案不是一般檔案、內容不是 UTF-8 文字（或含 NUL）、資料夾不屬於該使用者時回 `instructions_unsupported`，不讀也不改。
- 上限 256 KiB（UTF-8 位元組，`maxBytes`）；讀到或要寫的內容超過時回 `instructions_too_large`。
- `revision` 是內容的 SHA-256（小寫十六進位）。存的時候帶上次讀到的 `revision`（沒有檔案時為 `null`）；檔案在那之後被改過（例如 Claude Code 自己存了記憶）就回 `instructions_changed`，什麼都不寫。
- 寫入時先在同一個資料夾裡建立暫存檔、寫完並 `fsync` 後以 `rename` 取代，保留原檔權限（新檔 0644）；內容相同時不改動檔案。同一帳號的多個儲存以資料夾鎖排隊；呼叫端中途放棄也會做完。

### 主機與 VM 的 MCP 伺服器

主機 MCP 可以提供給多個帳號；VM 原生 MCP 也會列入同一份清單，但僅供來源帳號使用，仍在原 VM 執行或連線。設計、檢查與限制見 `docs/mcp.md`；原有 `mcp.*` 方法的參數沒有變更。

`McpServer`：

```json
{"id":"local:/Users/me/game:unity","name":"unity",
 "source":{"claudeProject":{"path":"/Users/me/game"}},
 "transport":{"http":{"url":"http://localhost:8090/mcp","headerNames":["Authorization"]}},
 "route":"forwarded","disabledFor":["0192…"],"problem":null}
```

- `id`：主機來源為 `user:<名稱>`、`local:<資料夾>:<名稱>`、`project:<資料夾>:<名稱>`、`manual:<名稱>`；VM 來源為 `vm:<來源帳號 UUID>:<scope、path、name 的 SHA-256>`。來源與名稱不變就不變，同名不同帳號或範圍不合併。
- `source`：`claudeUser`（主機 `.claude.json` 的 user scope）、`{claudeProject: {path}}`（主機 local／project scope）、`manual`，或 `{vm: {instance, scope, path}}`。VM 的 `instance` 是唯一可用的來源帳號 UUID，`scope` 為 `user`、`local`、`project`，`path` 為 VM 的專案絕對路徑，user 為 `null`。
- `transport`：`{stdio: {command, args, envNames}}`、`{http: {url, headerNames}}`、`{sse: {url, headerNames}}`。主機來源照設定原樣（`${…}` 未展開），VM 來源只回 metadata：引數遮蔽為 `<stored in VM>`，網址只保留 origin；不回傳 env／header 的值。VM 原生設定的完整內容不送到主機。
- `route`：`thisComputer`（stdio，在主機上執行）、`forwarded`（主機或區網網址，由主機轉送）、`direct`（帳號經自己的代理連網），或 `inVm`（仍由來源 VM 執行或連線，不能轉為主機執行）。
- `disabledFor`：主機來源為關閉它的帳號 id，其他帳號可用；VM 來源只有 owner 在啟用時可用，停用時此欄含 owner，其餘帳號永遠不可用，不能只看是否在 `disabledFor` 裡判斷權限。
- `problem`：主機來源無法提供的原因，有問題時不提供給帳號，例如不支援的 type、未設定的 `${VAR}`、帳號可寫的 `.mcp.json`；VM 來源則表示讀取／支援限制或保留上次資料，實際載入仍由來源 VM 的 Claude Code 決定。VM 診斷使用固定訊息，不回送原始設定錯誤或機密。

`NewMcpServer`：`{name, transport}`，`transport` 為 `{stdio: {command, args?, env?}}`、`{http: {url, headers?}}` 或 `{sse: {url, headers?}}`；`env`／`headers` 是名稱對值的物件，值存在 Keychain。名稱為 `[A-Za-z0-9_-]{1,64}`。

VM 原生清單在 VM 執行時約每 20 秒同步，管理頁可見時每 5 秒重新讀取 daemon 清單，背景暫停。離線保留快取，`mcp.setEnabled`／`mcp.remove` 回 `instance_not_running`，不為此啟動 VM；`setEnabled.instance` 不等於來源帳號時回 `invalid_request`。更新前比對設定指紋及原檔，衝突重新讀取快取後回 `busy`，不覆蓋終端剛修改的內容。

VM user／local 開關與移除會更新來源 VM 的原生設定；project 只改該帳號私有 `.claude.json` 的 `projects[path].disabledMcpServers`，移除時另外在管理清單隱藏，不修改共用 `.mcp.json` 或核准專案伺服器。變更在 Claude Code 下次讀取設定時生效，不能把回應成功當成既有連線已中斷。

### 協作

`crew.*` 是協作；這台電腦上的 agent 由 `team.*` 登記與檢查（方法在上表）。設計見 `docs/crew.md` 與 `docs/delegation.md`。舊協作的 `team.*`、`teams.*` 方法與事件已移除（2026-12-02）。

#### 這台電腦上的 agent（`docs/delegation.md`〈這台電腦上的 agent〉）

`HostAgent`：

```json
{"id":"a3f9k","name":"Codex","kind":"codex","program":"/Users/me/.local/bin/codex","args":[],
 "model":"gpt-5-codex","effort":"high","concurrency":1,"version":"codex-cli 0.163.0"}
```

- `kind`：`codex`、`claude_code`、`gemini`、`antigravity`、`custom`、`cli`。`program` 是絕對路徑；`args` 只有 `custom` 有；`cli`（`AgentCli`）只有 `kind: cli` 有。
- `model`：傳給 agent 的 `-m`／`--model`；沒有時用 agent 自己的預設。
- `model`／`effort` 只能是 agent 自己列出的（`team.agentOptions`），不能隨意輸入。目錄 CLI 例外：`model` 可以是任何合格的名稱（`team.addAgent`）。
- `effort`：推理強度，每次執行都傳給 agent（Claude Code 的 `--effort`、Codex 的 `model_reasoning_effort`、目錄 CLI 各自的寫法）；沒有時用 agent 自己的預設。
- `concurrency`：至少 1。協作不看它，只看成員卡的席位（`docs/crew.md`〈席位〉）。
- `codexHome`：只有 `codex`：它用的 `CODEX_HOME`（絕對路徑），一台電腦可以放幾個 Codex 登入；沒有時是 Codex 自己的。
- `version`：上次檢查時 `--version` 的第一行（自訂 agent 不執行，沒有）。
- `problem`：現在不能用的原因，依介面語言寫成：找不到程式、不是可執行檔、`--version` 失敗（附原因）、沒登入；可以用時省略。後兩種只是提醒（任務照樣開始，失敗時說明會講原因）。

- 串流方法 `team.taskTools {job, token}`：這台電腦上的 agent 以 `cm team-task <任務> <token>` 連到它的 `task` MCP 工具，接受後雙向只有 DATA frame（MCP 的換行分隔 JSON-RPC）；token 不是那次執行的、或執行已結束就拒絕。

#### 額度的讀數（`docs/delegation.md`〈額度〉）

- `TeamQuotaReading`：`window`（`five_hour`／`weekly`）、`minutes`（視窗長度，300、1440、10080、43200…；額度池沒有長度時省略）、`name`（視窗只算某個模型或家族時的名稱，如 `Fable`、`Opus`、`Pro`、`Flash`）、`source`（`TeamQuotaSource`）、`isStale`（只有 agent：一週或更長、已達上限、讀到超過 1 小時、之後那個來源再讀都失敗的視窗為 `true`，照樣顯示、保留 `observedAt`，但不再擋）、`runsOutAt`（照最近讀數上升的速度、會在重置前用完時的時間；讀數不夠或過時就省略，見 `docs/crew.md`〈額度快用完〉）等。一天以內的視窗是 `five_hour`，更長的（週、月、額度池）是 `weekly`。
- `TeamQuotaSource`：`claude_code`（Claude Code 自己的回報：執行中的 `rate_limit_event` 或 `/usage`）、`codex_records`（Codex 在這台電腦的工作階段紀錄）、`agent_command`（agent 自己的指令或協定：`codex app-server`、`agy -p /usage`）、`vendor`（用 agent 存在這台電腦的登入問它的廠商）。
- `CrewWorker.windows`：沒名稱的依長度在前，有名稱的在後。`CrewWorker.familyRests`（`CrewFamilyRest`：`family`、`until?`、`cards`、`others?`）：agent 整體可用、只有某個模型家族到上限時才有。

#### 協作（crew，`docs/crew.md`）

型別在 `cm-proto` 的 `crew*.rs`（`crew.rs`、`crew_tasks.rs`、`crew_lineup.rs`，2026-12-05 加的 `crew_asks.rs`、`crew_diff.rs`、`crew_handin.rs`、`crew_jobs.rs`、`crew_overview.rs`、`crew_report.rs`、`crew_waits.rs`，2026-12-07 的 `crew_flow.rs`，2026-12-11 討論板的 `crew_board.rs`）。

| 方法 | 說明 |
|---|---|
| `crew.projects`、`createProject`、`updateProject`、`deleteProject` | 專案。`createProject` 的 `lead` 是第一張駕駛員卡的帳號，`leadProvider?`（`claude`／`codex`）是帳號的哪一家，沒寫是 Claude，帳號沒有 Claude 才是 Codex。`updateProject` 給了什麼就換什麼，空的 `name` 是清掉；有任務在做時不能刪。只有使用者能改的設定也在這裡：`handIn {command, status?}`（空的 `command` 是停用）、`keepMergedWorktrees`、`spareWorktrees`（0–3）、`memberCommands`（最多 32 條）、`machineCommand`（空的是沒有）、`leadsOpenGoals`（駕駛員可以開新目標，預設 true）、`maxOpenGoals`（駕駛員開到幾個未封存的目標為止，1–100，預設 12）、`board`（討論板 `on`｜`lead_only`｜`off`，預設 `on`，`CrewProject.board` 一律送）、`boardIgnored`（鎖定檔以外不算改動的檔案，相對於儲存庫，最多 32 個、每個 200 字，絕對路徑與 `..` 回 `relative`；`[]` 是只有內建的）、`newsMinutes`（駕駛員多久聽一次不急的消息，0–60 分鐘，預設 5，0 是隨到隨送；手機的專案看不到也改不了）、`switchCodexAccounts`（Codex 額度用完時自己換到下一個 Codex 帳號，預設 false，開著時 `CrewProject` 才帶；`docs/crew.md`〈額度用完自動換帳號〉）。手機改不了 `board`、`boardIgnored`、`switchCodexAccounts` |
| `crew.addMember`、`updateMember`、`removeMember`、`moveMember`、`holdMember`、`setMemberImage`、`memberImage` | 成員卡。`updateMember` 整張換；做到一半的任務沿用開始時的設定。有任務在做時不能移除，其餘任務留給駕駛員 `move` |
| `crew.handbook`、`setHandbook` | 專案手冊 |
| `crew.workers`、`endRest` | 這台電腦上每個帳號與 agent 現在的樣子，Claude 與 Codex 都有的帳號是兩個；`endRest` 只給一個：`helper`（帳號的 Claude）、`codex`（帳號的 Codex）或 `agent`，讓在休息的現在就試，也解除這個登入的額度暫停（到那次重置為止），駕駛員用這個帳號時一起重試 |
| `crew.goals`、`startGoal`、`openGoal`、`sendGoal`、`updateGoal`、`stopGoal`、`landGoal`、`dismissLanding` | 目標。`sendGoal` 是使用者對駕駛員說的話（同一個 `key` 只送一次），沒人在跑就立刻接手；`delay` 說回應在等什麼。`openGoal {goal, anew?}`：`anew` 讓駕駛員改在一段新對話接著做（`docs/crew.md`〈駕駛員對話〉）；駕駛員對話的紀錄超過 500 MB 時目標帶 `record {bytes, limit}`。`stopGoal` 打斷駕駛員、取消駕駛員自己的等待條件，並停下它等待、進行、詢問中的任務（駕駛員不會因此被叫醒，下次說話時才知道）。`dismissLanding {goal}`：使用者忽略擋住合併的事（`docs/crew.md`〈git〉），`landing` 帶 `dismissed {problem, commit?, at}`；`landing` 是 `blocked` 時才有意義，沒有東西可忽略時回 `not_now` |
| `crew.tasks` | 一個專案或目標的任務，新的在前。沒給 `closed` 是還沒收掉的，給了**只有**收掉的；給了 `result`（`landed`／`unlanded`／`unmerged`，`docs/crew.md`〈結果〉）是那一種、不論狀態；`after` 是上一頁的 `next`。任務帶 `result`，收掉的 `closed` 帶 `landedAt`；目標的 `counts` 另有 `landed`、`unlanded`、`unmerged` |
| `crew.taskDetail` | 規格、報告、歷史；`files` 由 git 算，帳號的 Linux 都沒在跑時是空的（不為了看檔案開機） |
| `crew.oldWorktrees`、`cleanOldWorktrees` | 舊版轉來、已收掉的任務還留著的 worktree，與上次為什麼沒清掉。`cleanOldWorktrees` 是使用者同意清理（每個專案一次，之後在背景清），也讓沒清掉的再試一次；只在 App，手機連線沒有 |
| `crew.transcript`、`addImage` | 本機 agent 的逐字稿（`job` 是任務 id）；訊息的圖片 |
| `crew.send`、`answer`、`stopTask`、`moveTask`、`mergeTasks`、`closeTask` | 對任務做的事。`send` 的回條 `when` 一定照實：`next_step`／`interrupts`（已交給執行中的對話）、`turn_end`（這一輪結束、還不能算完成之前）、`resumes`（現在接著做）、`with_start`（有空位時一起給）。`mergeTasks` 一次最多 50 個，逐一處理；已收掉的任務回錯誤；收下了也可能有 `reason`：留下了什麼（例如像機密的檔案），或途中來了訊息、任務接著做 |
| `crew.lineups`、`applyLineup`、`dismissLineup` | 陣容提案：待決定的與 7 天內決定的 |
| `crew.pauseAll`、`resumeAll`、`pauseState` | `held`：做到一半而停著（或正要停）的；`waiting`：只因為暫停而沒開始的 |
| `crew.inbox` | `{project}` → 要使用者處理的事（`docs/crew.md`〈批次、收件匣與每日摘要〉） |
| `crew.digest` | `{project, day: today｜yesterday}` → 那一天的摘要 |
| `crew.flow` | `{goal}` → 今天與昨天合入工作分支幾件、還差幾件與平均等多久、工作分支紅綠、最卡的幾關（`docs/crew.md`〈流動〉） |
| `crew.batch` | `{tasks, action: send｜close｜move｜stop｜first｜continue, text?, how?, member?}`，1–200 個任務 id → 每個一個結果（`id`；成功帶 `task`，否則 `error` 與 `reason`） |
| `crew.forkTask` | `{task, direction, member?}` → 新任務 |
| `crew.taskDiff` | `{task, path?}` → 改動的檔案；給 `path` 時帶那個檔案的差異 |
| `crew.handIn` | `{task, step: withdraw｜mark_merged｜mark_rejected｜dont_wait, reason?, commit?}` → 任務（`docs/crew.md`〈交件〉） |
| `crew.worktrees`、`removeWorktree` | `{project}`／`{project, path, unmerged}` → 專案的協作 worktree（含大小） |
| `crew.watches`、`cancelWatch` | `{project}`／`{watch}`：駕駛員的條件與成員的等待（待處理的與最近結束的） |
| `crew.jobs`、`stopJob` | `{project}`／`{project, job}`：駕駛員與成員起的本機工作 |
| `crew.machines` | `{project}` → 建置名額與機器狀態指令的結果 |
| `crew.handover` | `{goal}` → 交接頁：未收掉的任務、等使用者的事、駕駛員的條件與計時、跑著的本機工作、今天回答的提問與合併的任務、駕駛員的交接筆記（最近 5 則）、正在計畫的換手（`planned?`） |
| `crew.answerAsk`、`dismissAsk` | `{goal, ask, answer}`／`{goal, ask}` → 目標 |
| `crew.decisions` | `{project, goal?, text?, after?, limit?}` → `{decisions, next?}`：使用者回答或略過的駕駛員問題與給你的話，新的在前（`docs/crew.md`〈問使用者〉） |
| `crew.approve` | `{task, question, approve, note?}`：回成員要跑指令的請求（`docs/crew.md`〈指令核准〉） |
| `crew.sendBack` | `{task, comments?, note?}`：審查任務的意見退回給作者；`comments` 是意見的位置（沒給是全部），回作者的任務 |
| `crew.board` | `{goal, filter?: {kind?, member?}, after?}` → `CrewBoard{project, goal, threads, decisions, budget, next?}`：目標的討論板，最近有動靜的串在前，一頁最多 50 串（`after` 是上一頁的 `next`）。`filter.kind` 是開串的種類，`filter.member` 是那張卡的任務寫過或收過的串；不認得的欄位拒收。`decisions` 是釘選的決定（新的在前，不受篩選影響）；`budget` 是 `CrewBoardBudget{turns, limit, mode, brakedUntil?}`：這一小時討論板引起的回合、上限 20、專案設定、煞車到幾點（`docs/crew.md`〈討論板〉） |
| `crew.thread` | `{thread}` → `CrewThread`：一串，貼文舊的在前；那串裡給使用者的貼文記成已讀 |
| `crew.boardPost` | `PostCrewBoard{goal, thread?, kind, to?, isToLead?, isToAll?, paths?, text}` → 那一串：使用者發文。`kind` 是 `question`、`answer`、`warning` 或 `decision`；問題點名一個任務（`to`）或 `isToLead`，沒點名時依 `paths` 找擁有者；答一定給 `thread`；`isToAll` 只配警示與決定；串裡沒點名的決定送給這串的人。不認得的欄位拒收（沒有派工、核准、合併的欄位）；專案的討論板關著時拒絕 |
| `crew.boardSettle` | `SettleCrewThread{thread, to: decided｜closed｜open｜lead, text?}` → 那一串：`text` 先檢查（長度、像機密）才動任何東西；`decided` 要 `text`（「我來決定」，送給這串的人，取代這串原本釘選的決定）；收起的串要先重開；`closed`、`open` 的 `text` 只是附在板上的一行；`lead` 交給駕駛員（`passedUp: by_you`，叫醒駕駛員），已決定或收起的要先重開 |
| `crew.boardWake` | `{thread}` → 那一串：串的 `canWake` 那個任務（做完或停下，不在合併或收掉中）帶著問題接著做（「叫醒它回答」） |

- 由誰做（`TeamMemberRef`：成員卡、任務、目標的駕駛員、換人的紀錄、`crew.workers`）：`{"account":"<uuid>"}` 是帳號的 Claude，`{"codex":"<uuid>"}` 是帳號的 Codex，`{"agent":"a7k2"}` 是這台電腦上的 agent。讀到不認得的種類時整份照讀：任務、成員卡與 `crew.workers` 裡的那一個當成不認得，駕駛員、換人的紀錄與收件匣則少寫那一項。
- 錯誤帶 `reason`：`not_now`（這個狀態不行）、`answered`（問題已回答或任務已往下走）、`working`、`paused`、`nothing_to_land`、`name`（不合格或重複）、`last_lead`、`too_long`、`secret`、`worker_gone`、`decided`、`handed_in`、`no_hand_in`、`not_a_review`、`not_a_command`、`needs_approval`（只有看得到完整指令的地方能核准）、`notice`（`new_goal` 只能略過）、`too_many_goals`、`needs_person`、`queue_full`、`active`、`unmerged`、`archived`、`ended` 等；`field` 是哪個欄位。
- 指令核准在手機上只看得到核准或拒絕：成員對話裡那則訊息只說誰核准或拒絕，任務歷史的這兩種事件記成「已回答」、不帶文字；指令只在電腦上看得到（`docs/daemon-chat/remote.md`〈協作〉）。
- 讀不到或轉換失敗時每個方法都回 `internal`，`reason` 是 `crew_unreadable`：什麼都沒跑、沒刪，下次啟動再試。
- 討論板的型別（`crew_board.rs`，2026-12-11）：
  - `CrewThread{id, project, goal, kind, state, passedUp?, isForYou?, canWake?, posts, at, updatedAt}`：`kind` 是開串那則的種類；`passedUp` 只在 `with_lead`；`isForYou` 是在等使用者（駕駛員問使用者，或串交給了駕駛員而駕駛員現在不能跑）；`canWake` 是可以叫醒來回答的任務。
  - `CrewPost{id, thread, kind, by, to?, isToAll?, paths?, text, fact?, at}`：一則寫了就不改；`by` 與 `to[].who` 是 `CrewPoster{kind: task｜lead｜you｜system, task?, member?, name?}`（`name` 是發文或送出時的卡名），`to[].stage` 是那位的送達階段；`paths` 相對於儲存庫；`fact` 只在 `system`：`CrewPostFact{kind, task?, title?}`。
  - 字值：`CrewPostKind`（`question`、`answer`、`warning`、`claim`、`decision`、`system`）、`CrewThreadState`（`open`、`answered`、`with_lead`、`decided`、`closed`）、`CrewPassUp`（`named`、`cannot_answer`、`unanswered`、`too_long`、`withdrawn`、`lead_only`、`by_you`）、`CrewPostStage`（`pending`、`delivered`、`read`、`later`、`withdrawn`）、`CrewBoardFact`（`merged`、`goal_merged`、`landed`、`overlap`、`handoff`、`review`）、`CrewBoardMode`（`on`、`lead_only`、`off`）、`CrewSettleTo`（`decided`、`closed`、`open`、`lead`）。
  - 既有型別多的：`CrewTask.board?`（`CrewTaskBoard{owed?, warnings?, asked?}`：別人問它還沒答的、送給它還沒讀的警示與系統提醒、它自己問了還沒人答的；都是 0 時沒有），`CrewTask.unread` 不再算討論板摘要；`CrewCondition` 多 `answer{thread, from?}`（`wait{answer}`；`from` 是被問的任務，沒有是駕駛員）；`CrewInboxKind` 多 `thread`（`goal`、`id` 是串、`task?` 是開串的成員、`title` 是目標的標題、`text` 是第一則）；`CrewProject` 多 `board`（一律送）與 `boardIgnored?`；`CrewHandover` 多 `threads?`（交給駕駛員或在等使用者的串，新的在前，最多 50）與 `decisions?`（釘選的決定，新的在前）。
- 討論板第二期的型別（2026-12-11，`docs/crew.md`〈驗證員〉〈沒有 MCP 的成員（`CM-POST`）〉）：
  - 成員卡多 `isVerifier`（`addMember`／`updateMember` 沒帶就照原本的，新卡是否；駕駛員卡帶 `true` 回 `invalid`，`reason` 是 `lead`）。專案多 `defaultVerifier`（卡的 id；`updateProject` 給空字串是不指定，不是專案的卡回 `unknown`、不是驗證員回 `not_verifier`，`field` 是 `defaultVerifier`）。
  - `CrewTask.verification?`：`CrewVerification{state, member?, memberName?, chosen?, skip?, review?, round?, isSameFamily?}`；`state`：`pending`、`waiting`、`verifying`、`passed`、`sent_back`、`with_lead`、`skipped`；`chosen`：`named`、`default`；`skip`：`declined`、`review`、`no_branch`、`no_verifier`。舊的任務沒有這個欄位。
  - 審查意見 `CrewReviewComment` 多 `evidence?`（跑過的指令與輸出，≤ 2,000 字）與 `isUnproven?`（成員的工具寫 `unproven`）。`crew.sendBack` 指定 `isUnproven` 的意見回 `invalid`，`reason` 是 `unproven`；沒指定時略過它們。
  - `crew.mergeTasks` 與交件從任務回報做完到驗證員給結論（`waiting`、`verifying`、`sent_back`，以及回報做完、驗證任務還沒開的 `pending` 與有新工作的 `passed`）時，那一個的結果是 `refused`，原因「its verifier has not given its verdict yet: …」（App 的 `mergeNotes.json` 認作 `verifying`）。
  - `CrewPost.isFromText?`：`CM-POST` 讀出的貼文。
- 任務的子代理（2026-12-11，`crew_agents.rs`）：`CrewTask.agents?` 是 `CrewAgents{running, done, failed, items}`，成員的程式這一次執行開的子代理（Claude Code 的 Task 工具之類），是成員自己的幫手，不是協作的成員；`failed` 是出錯或取消的。`items` 最多 12 個（`MAX_CREW_AGENT_ITEMS`）：所有在跑的，再來是最新結束的，舊的在前；每個是 `CrewAgent{id, title, kind?, model?, state: running｜done｜failed, started, ended?, steps, now?, isBackground?}`：`id` 是那次工具呼叫的代號，`title` 是說明或種類（≤ 120 字），`kind` 是種類（`Explore`、`general-purpose`…），`model` 只在不是沿用時有，`steps` 是它呼叫工具的次數，`now` 是在跑的那個最新一步的短標題。沒開過時沒有這個欄位。手機不送。
- 事件：`crew.project`、`crew.projectRemoved`、`crew.handbook`、`crew.workers`（最多每秒一次）、`crew.goal`（數量變了也會送）、`crew.task`（動作變化最多每 250 毫秒一次）、`crew.taskEvents`、`crew.lineup`、`crew.pauseState`、`crew.watch`、`crew.job`、`crew.inbox`（整份）、`crew.board`（`CrewBoardChange{project, goal, threads, budget}`：一個目標變了的串，每串整個，加這一小時的預算；只有預算變了時 `threads` 是空的）。
- MCP：成員的執行連 `builtin:task/<任務>/<token>`；本機 agent 經 `team.taskTools`。駕駛員連 `builtin:crew/lead/<目標>/<token>`，伺服器名 `crew`，帳號與 token 都要相符（不看 session：`/clear` 會換），執行結束就失效。兩種 token 都不寫進 log。

### 本機 SSH 連線

開啟後，這台電腦上的 `ssh claude1`（開發版 `ssh claude1-dev`）就能登入該帳號的 Linux，給只會執行系統 `ssh` 的其他程式使用。每個帳號各自開關，預設關閉；安全上的取捨見 `docs/security.md`「本機 SSH 連線」。

`SshAccess`：

```json
{"instanceId":"0192…","alias":"claude1","command":"ssh claude1","user":"george",
 "enabled":true,"state":"error",
 "problem":{"code":"ssh_alias_conflict","message":"…","params":{"alias":"claude1"}}}
```

- `alias`：`ssh` 用的名稱，正式版是帳號的指令（`claude<slot>`），開發版多一個 `-dev`，兩者可以同時安裝。`command` 是給人複製的 `ssh <alias>`。
- `user`：登入 Linux 的使用者；帳號還沒啟動過（Linux 尚未建立）時是空字串。
- `state`：

  | 值 | 意思 |
  |---|---|
  | `disabled` | 沒有開啟；使用者的 SSH 設定裡沒有這個帳號 |
  | `stopped` | 已開啟，但帳號沒在執行；連線會失敗，不會啟動帳號 |
  | `ready` | 已開啟，`command` 連得上 |
  | `error` | 已開啟，但 `command` 連不上，原因在 `problem` |

- `problem`（只有 `error` 時）：

  | `problem.code` | 情況 | 處理 |
  |---|---|---|
  | `ssh_client_missing` | 這台電腦沒有系統的 `ssh` | 安裝或修復後再開啟一次 |
  | `ssh_config_not_writable`（`file`） | `~/.ssh/config` 或受管理的資料夾無法讀寫 | 修正檔案後再開啟一次 |
  | `ssh_access_disabled` | 這台電腦上的設定不完整：`~/.ssh/config` 裡的區塊被拿掉了，或帳號的金鑰不見了 | 再呼叫一次 `ssh.enable` 會補回來 |
  | `ssh_alias_conflict`（`alias`） | 使用者後來在自己的設定裡加了同名的 `Host` | 改名或移除後再開啟一次 |
  | `guest_unreachable`（`account`、`detail`、`reason?`） | Linux 不接受金鑰：`~/.ssh/authorized_keys` 無法安全地修改（`reason` 為 `folder`、`owner`、`link`、`special`、`size`），或帳號記錄的主機金鑰不能用 | 在 Linux 裡修正後重新啟動帳號，或關閉再開啟 |

寫進這台電腦的東西（由 `cm_platform::SshConfigFiles` 寫入，背景服務決定時機）：

- 使用者自己的 `~/.ssh/config` 最前面加三行，其他位元組不動；最後一個帳號關閉時移除，檔案回到原本的樣子（檔案是 Claude Manager 建立的、移除後變空就刪除）：

  ```
  # >>> claude-manager >>>
  Include claude-manager.d/config
  # <<< claude-manager <<<
  ```

- `~/.ssh/claude-manager.d/`（開發版 `claude-manager-dev.d/`，0700）整個屬於 Claude Manager，每次都整個重寫：`config`（每個開啟的帳號一段）、`known_hosts`（每個帳號一行，取自帳號記錄的主機公鑰）、`keys/<alias>` 與 `keys/<alias>.pub`（0600）。沒有任何帳號開啟時整個資料夾刪除。
- 每個帳號一把自己的 ed25519 金鑰，沒有 passphrase。私鑰只存在這個資料夾：不在資料庫、備份、log 或任何回應裡。
- 設定段的 `ProxyCommand` 是 `"<cm 的絕對路徑>" ssh-proxy <帳號 UUID>`；`cm` 的位置和終端機指令的連結目標相同（背景服務執行檔旁邊的 `cm`）。段落固定 `IdentitiesOnly yes`、`IdentityAgent none`、`ForwardAgent no`、`ForwardX11 no`、`ClearAllForwardings yes`、`StrictHostKeyChecking yes`。

`ssh.enable` 依序（全程持有一把鎖，同時間只有一個變更）：

1. 檢查 `~/.ssh/config` 能安全地修改（規則同終端機指令的啟動檔：不是指向家目錄以外的 symlink、是使用者自己的一般檔案、不超過 1 MiB、沒有其他硬連結、可寫入），否則回 `ssh_config_not_writable`（`file`）。
2. 使用者自己的設定裡已有同名的 `Host` 時回 `ssh_alias_conflict`（`alias`）：Claude Manager 的區塊在最前面，會無聲地蓋過它，所以不寫。
3. 找不到系統的 `ssh`（macOS `/usr/bin/ssh`，Windows `%SystemRoot%\System32\OpenSSH\ssh.exe`，不看 `PATH`）時回 `ssh_client_missing`。
4. 帳號的 Linux 還沒建立（從未啟動過）時回 `instance_not_running`（`account`）：還沒有可以登入的使用者與主機金鑰。啟動過一次之後，停止時也可以開啟。
5. 產生金鑰（已開啟的帳號沿用原本的），重寫受管理的資料夾，加上 `Include` 區塊。
6. 執行 `ssh -G <alias>`（只印出設定，不連線；最多 5 秒），確認 `ssh` 讀到的就是這個帳號的設定段。不是的話把資料夾與區塊還原成呼叫前的樣子，回 `ssh_config_not_writable`（`file` 是 `~/.ssh/config`，`message` 帶 `ssh` 的最後一行輸出；`ssh` 什麼都沒說時帶它的結束狀態）。Windows 的 `ssh` 沒有 `ProgramData` 這個環境變數就會無聲地以 255 結束，而背景服務的環境不帶它，所以背景服務執行 `ssh` 時向 Windows 問出這個資料夾（問不到時讀登錄裡記錄的位置，補上 Windows 所在的磁碟機），只交給這個子行程。
7. 在資料庫記下已開啟；失敗同樣還原。
8. 帳號正在執行時立刻把公鑰加進 Linux；沒在執行時留到下次啟動。這一步失敗不會撤回開啟：回應的 `state` 是 `error`，`problem` 說明原因。

- 第 1–4 步被拒絕時什麼都沒寫。
- `ssh.disable`：先拒絕新的 `ssh.connect` 並結束該帳號進行中的串流（它們以 `ssh_access_disabled` 結束），從資料庫移除，重寫（或刪除）這台電腦上的檔案，最後移除 Linux 裡的授權；帳號沒在執行時，Linux 裡那一行留到下次啟動才移除，期間私鑰已經刪除、`ssh.connect` 也一律拒絕。這台電腦上的檔案清不乾淨時回 `ssh_config_not_writable`，但帳號已經是關閉的。
- Linux 裡的授權（`docs/instance.md`「本機 SSH 金鑰」）：每次帳號啟動完成後對帳一次，開啟的帳號只留它那一把，沒開啟的帳號清空（清掉隨匯入的磁碟帶來的舊授權）。啟動後的第一條 `ssh.connect` 會等這次對帳做完。
- 背景服務每次啟動時（開始服務前）重寫受管理的資料夾：`cm` 的位置會隨 App 更新改變。這時不會修改使用者的 `~/.ssh/config`；沒有任何帳號開啟時完全不碰 `~/.ssh`。
- 刪除帳號、`system.reset`、還原備份、匯入帳號之後，這台電腦上的設定段、`known_hosts` 行與私鑰跟著資料庫更新。還原的帳號（包括原本已開啟、被備份取代的帳號）與匯入的帳號一律是 `disabled`：備份與帳號封存都不帶這項設定，也不帶金鑰。
- 沒有對應的事件；介面需要時重新呼叫 `ssh.list`。

`ssh.test` 以系統的 `ssh` 執行 `ssh -T -o BatchMode=yes -o ConnectTimeout=10 -o ControlMaster=no -o ControlPath=none -- <alias> true`，最多 25 秒：

```json
{"instanceId":"0192…","isReachable":false,"detail":"george@claude1: Permission denied (publickey)."}
```

- 沒開啟回 `ssh_access_disabled`，找不到 `ssh` 回 `ssh_client_missing`，帳號沒在執行回 `instance_not_running`（不會啟動它）；這三種情況都不執行 `ssh`。
- `isReachable`：`ssh` 登入成功並執行了指令。`detail`（失敗時）：`ssh` 印出的最後一行，收成一行、最多 600 字元；逾時或無法執行時是一句英文說明。

### SSH 伺服器

使用者登記一次、授權給帳號的 SSH 伺服器（`sshServer.*`），設計與畫面見 `docs/ssh-servers.md`。和上面的「本機 SSH 連線」（`ssh.*`）無關。

- 名稱 1–64 個 `A-Z a-z 0-9 . _ -`（`ssh_server_name_invalid`），不分大小寫唯一（`name_taken`）；位址同代理伺服器（`invalid_host`）；連接埠 1–65535（`invalid_port`）；使用者名稱 1–64 字元，不可有空白與控制字元；`note` 最多 500 字元。其他不合格的參數回 `invalid_request`。
- 密碼、私鑰與密語只從用戶端送到 daemon（`SshSecret`，`Debug` 不印內容），存在鑰匙圈的 `ssh:<id>`，任何回應與事件都不帶回來。
- 主機金鑰：沒有已信任的金鑰就不登入。`sshServer.test` 遇到新的或變了的金鑰時在登入前停下並回傳它；使用者確認後帶 `acceptHostKey` 再測一次。`add`／`update` 的 `hostKey` 是使用者在測試中確認過的那一行。跳板的每一層都要已信任。
- 路徑：`{kind:"direct"}`、`{kind:"jump", via}`（另一台已登記的伺服器，不能成環，最多 4 層）、`{kind:"proxy", proxy}`（代理伺服器頁的代理，任何協定；不是 SOCKS5 的、經前置節點的與先經過別的代理的，經共用的 Xray-core；有 SSH 伺服器在用時刪除代理伺服器回 `proxy_in_use`）。

### 保管中的對話分頁

Claude 對話分頁的兩個程式交給 daemon 保管：結束 App、重新載入頁面時照常執行，App 再接上（設計見 `docs/daemon-chat/hosting.md`）。型別在 `cm-proto` 的 `chat_host` 模組，daemon 端在 `cm-daemon` 的 `chat_host` 模組。帶 `host` 的 `terminal.attach` 與 `chatHost.attach` 只接受 `gui` 用戶端。

```json
{
  "id": "…", "instance": "0192…", "cwd": "/Users/me/Developer/app",
  "record": {"v": 1, "…": "…"}, "revision": 7, "appVersion": "0.1.41",
  "state": {"kind": "live"},
  "terminal": {"state": {"kind": "running"}, "first": 0, "next": 52311,
               "size": {"cols": 120, "rows": 40}, "hasViewer": false},
  "bridge": {"state": {"kind": "running"}, "first": 1, "next": 388, "size": null, "hasViewer": true},
  "engine": "app", "chat": null
}
```

- `engine`：這個分頁的對話由誰執行：`daemon`（`chat.start` 帶了這個 `host` 之後，見下方「daemon 執行的對話」）或 `app`（0.1.56 起只表示還沒有執行者接手的 host，或舊版以 App 自己的引擎開的 host）；`chat` 是 daemon 在裡面執行的那段對話（`/clear` 之後是接班的那段，分岔命名前是它的代用名），`app` 時是 `null`。兩欄都存在 host 的 `record.json`（`app` 時不寫），daemon 重新啟動後照樣讀回，已結束的 host 也照原路放回；舊的資料沒有這兩欄，讀成 `app` 與 `null`。
- `provider`（可省略，是 Claude 時省略，舊版 daemon 沒有）：裡面的對話是哪一家（`docs/codex.md`），建立時決定、之後不變；對話的快照還沒到以前，檢視者只能看這一欄。存在 `record.json`，是 Claude 時不寫。
- `isBlank`（可省略，只有 `true` 時才有，舊版 daemon 沒有；2026-12-23）：只在 `chatHost.list` 說，`chatHost.changed` 與其他方法的回應沒有。已經結束的 host 裡，daemon 執行的是一段新對話，沒有任何視窗或手機在裡面送過話，沒有訊息還在等著送出，使用者也沒有替它取標題或置頂：除了 `record` 裡的東西（例如草稿），沒有可以回去的。App 重開時不放回這樣的分頁（`docs/ux/screens.md`）。
- `recovery`（可省略，舊版 daemon 沒有，只在 `daemon` 的 host 出現）：daemon 執行的對話底下的執行者或程式意外結束時，daemon 自己重建它（`docs/daemon-chat/stage2.md`〈執行者當掉後的重建〉）。`{state, cause, attempt, at}`：`state` 是 `rebuilding`（重建中，新的 `claude` 說 `hello` 後這欄就拿掉）或 `stopped`（短時間內連續壞太多次，對話停在已結束，host 在程式結束後跟著結束，等［繼續］）；`cause` 是最後一次壞掉的原因：`runnerFailed`（daemon 執行對話的工作本身出錯）、`bridgeEnded`、`claudeEnded`、`startFailed`（重建時程式開不起來）；`attempt` 是連續第幾次重建；不認得的值讀成 `unknown`。不存進 `record.json`，daemon 重新啟動後沒有這欄。
- `phoneTerminals`（可省略，沒有時省略，舊版 daemon 沒有；2026-12-09，第三期）：正開著這個 host 終端機的手機，依打開的順序，`[{phone, name, typedAt?}]`；`typedAt` 是它最後在這裡按鍵或送出文字的時間。手機不登記成觀看者，所以 `terminal.hasViewer` 照舊只說電腦這邊。App 在終端機窗格上方與選單列顯示（`docs/ux/screens.md`）。
- `terminalFit`（可省略；2026-12-11）：`{phone, cols, rows}`，`phoneTerminals` 裡的一支手機讓終端機用它的大小時才有，`cols`、`rows` 是終端機現在的大小（每次改都重送 `chatHost.changed`）；窗格或沒有人拿著時省略。窗格照這個大小置中顯示，見 `docs/daemon-chat/remote.md`〈終端機跟著手機〉。
- `next`（可省略；2026-12-23；舊版 daemon 沒有）：只在 `chatHost.list` 說，`chatHost.changed` 與其他方法的回應沒有。一次回覆放不下全部時，其中一個 host 帶著它：以它當 `after` 再問，就得到還沒給的，都是已經結束、建立時間更早的。內容不透明；說出它的 host 後來刪掉了也照樣能用。沒有 host 帶它就是全部給完了。沒收到過 `next` 就不要送 `after`：舊版 daemon 不認得，回 `invalid_request`。執行中的 host 一定都在第一次回覆裡，只找執行中的不必再問。
- `ChatHost` 是程序的容器，不是對話：裡面的 Claude Code 工作階段 id 會因 `/clear`、續接而換。`id` 由 daemon 產生，分頁自己的 id 放在 `record`。`appVersion` 是建立它的 App 在握手時報的版本；和現在的 App 不同時，App 不接回、改走續接。
- 兩個角色（`role`）：`terminal`（`claude` 的 PTY）與 `bridge`（橋接的管線）。還沒開過，或 daemon 重新啟動之後，該角色是 `null`。
  - 角色狀態 `state.kind`：`starting` → `running` → `exited`（`status?`：同串流的 `exit`；跟著帳號結束時沒有）或 `failed`（`error`）。
  - 位置：`terminal` 是輸出的累計位元組數，`bridge` 是行號（從 1 起）。`first` 是重播最早能從哪裡開始（終端機更早的輸出只留在畫面快照裡），`next` 是下一筆輸出的位置。
  - `size`：終端機目前的尺寸，沒有視窗時保持最後的尺寸；`bridge` 是 `null`。`hasViewer`：有視窗接著。
  - `waitsFor`（可省略，沒有在等時省略，舊版 daemon 沒有）：還在 `starting` 時，接續對話的 `claude` 在等什麼才開：`conversations_moving`（帳號的對話還在搬到這台電腦）、`conversations_not_mounted`（這台電腦的對話資料夾還沒掛在帳號的 Linux 裡）。
  - 等不到時 `failed`，錯誤是 `conversations_not_mounted`：這台電腦上有這段對話，而那個 Linux 自己的一份可能是舊的，所以什麼都沒開；再開一次就再等一次（`docs/conversation-sync.md`）。
- host 狀態：還有角色在啟動或執行時（以及剛建立、角色都還沒開時）是 `{"kind":"live"}`，否則 `{"kind":"ended","endedBy":…}`；`endedBy`：`exited`（程式自己結束或被關掉）、`instance_stopping`（帳號停止）、`idle`（依閒置規則結束）、`daemon_restarted`（daemon 重新啟動時還在執行，程式沒有延續；在那之前就結束的，重新啟動後仍是原本的原因）、`claude_desktop`（對話改在帳號的 Claude Desktop 繼續，`conversations.continueInDesktop`）。
- `record`：App 自己的資料，必須是 JSON 物件，最多 256 KiB（`MAX_CHAT_RECORD_BYTES`）、巢狀最多 32 層（`MAX_CHAT_RECORD_DEPTH`）；daemon 不解讀，每次變動就寫進磁碟，跨 daemon 重啟保留。App 以鍵 `v` 標版本。`Debug` 不印內容，也不進 log、回報與備份。
- `revision`：每次 `record` 改變就換一個值。`chatHost.update` 帶上 App 最後看到的 `revision`，不符時回 `conflict`（參數 `revision` 是現在的值；多個觀看者時用）。已結束的 host 仍可 `update`、存取圖片與 `end`，只有接上（`chatHost.attach`、帶 `host` 的 `terminal.attach`）會被拒絕。
- 圖片：每張最多 8 MiB（解碼後，`MAX_CHAT_IMAGE_BYTES`），每個 host 最多 32 張、合計 64 MiB，所有 host 合計 256 MiB；只收 PNG、JPEG、GIF、WebP（看檔頭）。不是圖片或超過上限時回 `invalid_request`。
- 使用者的 host 同時最多 32 個 `live`（`MAX_CHAT_HOSTS`）；已結束的不算，分頁還開著也一樣，它的 `record` 與圖片照樣留著，分頁照樣能打開、［繼續］。滿了回 `chat_limit_reached`（`limit`）；有 host 結束（程式結束、閒置結束，或 App 關掉分頁時的 `chatHost.end`）就空出位子。協作成員與插件的 host 另算。不認得或帳號已刪的 host 回 `not_found`。
- 終端機尺寸：保管中的 `terminal` 最多 400 欄 × 200 列，`tty` 與 `resize` 超過時改成上限（`resize` 事件告知實際尺寸），讓一個 host 的 vt100 底稿最多約 17 MiB（每格 32 bytes × 400 欄 ×（200 列＋1000 列捲動區＋200 列替代畫面））。
- 閒置：`claude` 正在工作（`turn_start` 到 `turn_end`）、有等待回答的權限詢問、提問或計畫（到橋接送出它的 `answered`、`permission_cancel` 或 `permission_settled` 為止）、Claude Code 在終端機等著，或一輪結束時留下的背景工作還在跑時，host 一律不算閒置；橋接的某一行讀不懂時也算在工作，直到下一個 `turn_end`。插件開著、還歸插件的對話也不算閒置，它跟著插件的程式結束（`docs/plugins.md`〈插件開的對話〉）。其餘情況沒有觀看者超過 `idleStopMinutes` 時，daemon 結束兩個程式（`endedBy: idle`），帳號之後照常閒置停止。有觀看者時從不因此結束。
  - 時間：閒置從「一輪結束」與「最後一位觀看者離開」中較晚的那一刻起算。帳號自己的閒置倒數（真正的 Linux 在 `cm-instance`，模擬執行環境在帳號的 actor）要等最後一個工作階段結束才開始，所以沒人看的對話一輪結束後，約 `idleStopMinutes` 時程式結束，約 2 × `idleStopMinutes` 時帳號才停止。要縮成一段，得讓帳號的倒數知道保管中的對話從何時起閒置，改的是帳號的計時器，不在 `chat_host` 裡，第 1 階段不改。Mac 睡眠的時間兩段都不算。
- `terminal` 結束、整個 host 又沒有觀看者時，daemon 30 秒後關掉 `bridge`；這段期間有觀看者接上就交給 App 決定。
- `ended` 的 host 14 天沒被接上、也沒有 `update` 就刪除（`chatHost.removed`）。

### 手機遙控

會員自己的手機經中繼伺服器看與操作這台電腦上的對話（設計見 `docs/daemon-chat/remote.md`）。這裡的 `remote.*` 只給 App 的「設定 › 手機」與選單列；手機走端對端加密的通道，叫不到任何 IPC 方法。型別在 `cm-proto` 的 `remote` 模組。會改變東西的方法（`setEnabled`、`pairBegin`、`pairCancel`、`pairAnswer`、`phoneSet`、`phoneRemove`、`noticeDismiss`、`phoneSignOut`）只收握手時 `client` 為 `gui` 的連線（避免誤用，不是安全邊界），其他回 `invalid_request`（`method`），並在稽核記 `localRefused`。真正的把關是下方〈系統驗證〉：產生 QR 碼、打開手機遙控、打開手機任何一個開關之前，daemon 自己請作業系統確認使用者本人；允許配對不再驗證，但只收要求那個 QR 碼的同一條連線。手機能叫的遠端方法（討論板的五個 `crew.board`、`crew.thread`、`crew.boardPost`、`crew.boardSettle`、`crew.boardWake` 見 `remote.md`〈協作（P4）〉的 `crew4`）、每個要的開關、手機讀到的代碼與推播種類見 `docs/daemon-chat/remote.md`〈遠端方法〉〈能力把關〉〈手機讀到的代碼一覽〉，實作的規則見〈遠端方法與通知的實作〉。模擬背景服務與 daemon 由同一份 `apps/desktop/src/ipc/mock/remoteContract.json` 測試，`remote.changed` 的順序要一致。

```json
{
  "isEnabled": true,
  "link": {"state": "connected", "since": "2026-11-21T10:00:00Z"},
  "phones": [{
    "id": "5f0c…", "name": "Zoe 的 iPhone", "platform": "ios", "appVersion": "1.0.3",
    "pairedAt": "2026-11-20T09:00:00Z", "lastSeenAt": "2026-11-21T08:30:00Z",
    "isOnline": true, "isConnected": false, "isSignedOut": false,
    "canSend": true, "canAnswer": true, "canUseFullAccess": false, "canStartStop": false,
    "canUseTerminal": false, "hasTerminalApp": true
  }],
  "pairing": {"state": "requested", "name": "Pixel of Zoe", "platform": "android",
              "appVersion": "1.0.3", "check": "482913", "expiresAt": "2026-11-21T10:02:00Z"},
  "isKeepingAwake": false,
  "phoneLimit": 5,
  "notices": [{"device": "0b9e…", "kind": "newPhone", "name": "Galaxy S25",
               "at": "2026-11-21T10:01:00Z"}]
}
```

- `isEnabled` 是偏好 `phoneRemote`（預設關，登出不改它），只由 `remote.setEnabled` 改；`prefs.update` 帶它會被忽略。開啟不需要登入：識別金鑰在需要時由 `remote.pairBegin` 產生。從關打開要先經〈系統驗證〉，關掉不驗證；開啟時先切換、再存偏好，偏好存不進去就再關掉。關掉時鑰匙圈的配對資料另外記下「使用者關了」（`isOff`），之後只有經過驗證的開啟才清掉它：直接改 `state.db` 的偏好開不了，daemon 啟動時看到偏好是開、鑰匙圈說關，就維持關並在稽核記 `switchesMismatch`。
- `link.state`：`off`（關著）、`idle`（開著但沒有要連的：沒有配對過的手機也沒有進行中的配對，或沒有登入）、`connecting`、`connected`、`retrying`（連不上或伺服器要等，`retryAt` 是下次嘗試的時間）、`replaced`（這台電腦在別處連上了，暫停到 `remote.reconnect`）、`keychainFailed`（讀不到鑰匙圈，Windows 是認證管理員；`remote.reconnect` 再試）。`since` 是進入這個狀態的時間，同一個狀態不變。
- `link.reason`（只在 `idle`、`retrying`；舊版 daemon 沒有）：`idle` 是 `signedOut`（沒登入會員）或 `noPhones`（沒有配對過的手機也沒有進行中的配對）；`retrying` 是 `unreachable`（連不上或斷線，指數退避）、`serverBusy`（伺服器重啟、忙碌或要求等待，`1012`、`429`、`503`、`4005`）、`deviceLimit`（會員同時連線的裝置已滿，`relay_limit_reached`，5 分鐘後）、`rejected`（伺服器不接受這個版本的連線，`1003`、`1009`、`4008`、`400`；較舊伺服器的訂閱檢查 `4003` 與升級回 403 `subscription_expired` 也算；5 分鐘後自己再連）、`phoneRemoteOff`（伺服器的總開關關著，升級回 503 `phone_remote_off`：照伺服器的 `Retry-After` 再試，至少 5 分鐘，沒給就 1 小時；`remote.reconnect` 立刻再試一次；畫面寫「手機遙控暫停中」）。
- `phones`：依配對順序。`id` 是 daemon 配對時產生的 UUID，就是其他方法的 `phone`；`name` 是手機自己報的名稱，或在這裡改過的；`platform`：`ios`、`android`、`other`；`appVersion` 是手機 App 最後報的版本；`lastSeenAt` 是伺服器最後報它在線的時間，剛配對時等於 `pairedAt`；`isOnline` 是伺服器報它在線；`isConnected` 是它現在跟這台電腦開著加密連線（「使用中」）；`isSignedOut` 是伺服器說它已登出會員。
- 三個開關（「看」配對就有，沒有開關）：`canSend`「可以送訊息」（送訊息、停止、切換模式或模型、開新對話（停著的帳號順帶啟動）、上傳圖片，配對時開；關掉時這支手機只能看）、`canAnswer`「可以回答權限詢問」（權限、問題、計畫卡，以及 `acceptEdits`「自動接受編輯」、`auto`、`bypass` 這三種模式：切到、以它開始或在這種對話裡送訊息；配對時開）、`canUseFullAccess`「可以使用完整訪問權限」（涵蓋 `auto`「自動」與 `bypass`「完整訪問權限」：切到、以它開始或在這種對話裡繼續，以及帶選項的允許與 `allowSession`；這兩種模式同時要 `canAnswer`；`acceptEdits` 不需要；配對時關）。規則是 `cm-remote` 的 `mode_needs_full_access` 與 `mode_needs_answer`：`acceptEdits` 下 Claude 不經詢問改專案裡的檔案，`.claude/settings*.json`、`.mcp.json`、hooks 也在內，等於繞過「回答」，所以要「回答」（2026-11-21，安全複查 S8）；`auto`、`bypass` 下 Claude 不經詢問就執行指令，同樣沒有任何詢問要回答，所以除了完整訪問也要「回答」（2026-11-21 定案）。開關一層疊一層（2026-11-22）：「回答」要「送訊息」開著，「完整訪問」要「回答」開著，只能看的手機不會開著回答或完整訪問。daemon 讀開關時下面那層關著的一律當作關（`Switches::grounded`），啟動時把鑰匙圈與副本都改成這樣；`remote.phoneSet` 關掉一個開關時疊在上面的一起關，打開時下面那層（照這次請求改完後）要開著，否則回 `invalid_request`（`needs`：`canSend` 或 `canAnswer`，缺兩層時是 `canSend`），在跳系統驗證之前就拒絕。所以實際上不會有「只開完整訪問、沒開回答」的手機；萬一有（鑰匙圈被改），它照上面的規則用不了這兩種模式，兩個都缺時回 `notAllowed{answer}`。第四個開關 `canStartStop`「啟動與停止帳號」（2026-11-22）：手機按「啟動」（`account.start`）與「停止」（`account.stop`）都要它；送訊息或開新對話時順帶啟動停著的帳號照舊只要 `canSend`。它只疊在「送訊息」上（不需要「回答」），配對時關，關掉「送訊息」時一起關，打開時「送訊息」要開著，否則 `needs: canSend`；舊版 daemon 沒有這個欄位，讀成關。手機在 session 裡拿到的能力（`computer.get` 的 `capabilities` 與之後的變化）就是 `view` 加上開著的這四個（`send`、`answer`、`fullAccess`、`startStop`）。第五個開關 `canUseTerminal`「終端機」（2026-12-09，第三期，`docs/daemon-chat/remote.md`〈第三期契約〉）：手機看與操作對話的終端機（按鍵、整段送出），能執行任何指令、能切到略過權限，所以疊在「完整訪問」上，關掉「完整訪問」（或它下面的）時一起關，打開時「完整訪問」要開著；配對時關。`hasTerminalApp` 是這支手機的 App 最後一次連上時有沒有宣告 `chatTerminal`，沒有時開關打不開。兩欄舊版 daemon 都沒有，讀成關；能力值是 `chatTerminal`，只告訴宣告了它的手機。
- 開關存在鑰匙圈（Windows：認證管理員）裡那支手機的配對資料（`remote:pairings` 的 `switches`），以它為準；`state.db` 的 `remote_phones.can_answer`／`can_full_access` 只是給畫面的副本。啟動時兩邊不一致就取較低的、兩邊都改成較低的；副本說的比鑰匙圈多（只有繞過 daemon 改資料庫才會）時，在稽核記 `switchesMismatch`（帶手機 id）。所以直接改 `state.db` 不能讓任何一支手機多一個能力。舊版（`v: 1`）的配對資料沒有開關，讀成只有「送訊息」。
- `isKeepingAwake`：正為手機不讓電腦閒置睡眠。`phoneLimit` 是每台電腦最多幾支手機（`MAX_PAIRED_PHONES`，5）。
- `pairing`：從 `remote.pairBegin` 起，到 `remote.pairCancel` 或下一次 `remote.pairBegin` 為止；結束的狀態（`paired`、`refused`、`expired`、`conflict`）也留到那時。沒有時省略。配對結束而沒有手機時連線隨即回到 `idle`（被拒絕的手機先收到拒絕）。
- `notices`（新的在前，最多 8 則，`MAX_PHONE_NOTICES`；沒有時省略）：`{device, kind, name?, phone?, at}`。`kind` 是 `newPhone`（中繼的 `0x04`：一支手機用會員某台電腦的登入碼登入了會員；這台電腦自己剛配對的那支不算，顯示 QR 碼期間收到的等配對結束才決定）或 `signOutFailed`（「手機遺失」時伺服器沒讓它登出）。`device` 是伺服器上的裝置 id，`name` 是手機自己給的名稱（清過、64 位元組內），`phone` 是它還配對在這裡時的 id。同一台裝置只留最新一則；只在記憶體，登出、換會員、`system.reset` 時清掉。

配對（`PairingView`，以 `state` 區分）：

| `state` | 其他欄位 | 意思 |
|---|---|---|
| `waiting` | `expiresAt` | QR 碼顯示中，還沒有手機來要求 |
| `requested` | `name`、`platform`、`appVersion`、`check`、`expiresAt` | 有手機要求配對。daemon 收到要求就立刻回覆握手的第二則訊息，不等使用者；握手完成後兩邊各自從完整握手算出 `check`，6 位數，不含空白（畫面寫成「482 913」），手機讀到回覆才有數字。`expiresAt` 之前沒有回答就逾時，最多 2 分鐘（`PAIRING_REQUEST_TIMEOUT`）。授權資料等 `remote.pairAnswer` 允許後才另外送出 |
| `paired` | `phone`、`name`、`isUnverified?` | 加入了；`isUnverified: true` 表示這台電腦沒有可用的系統驗證，只靠 App 內的「允許」（系統驗證過時省略） |
| `refused` | — | 拒絕了，或允許時失敗（`remote.pairAnswer` 的錯誤說明原因） |
| `expired` | — | QR 碼或要求逾時 |
| `conflict` | — | 兩支手機用了同一個 QR 碼：兩個都拒絕，這個 QR 碼作廢 |
| `withdrawn` | — | 要求配對的手機在回答前取消了（中繼的 `0x08`，只有發起這次請求的手機做得出、也只撤得回這一次）；QR 碼已用掉，畫面說「手機已取消」並可重新產生。沒有手機時連線回到 `idle` |

- `remote.pairBegin`：`{qr, expiresAt}`，`expiresAt` 取伺服器登入碼的期限與 120 秒（`PAIRING_OFFER_LIFETIME`）中較早的；到期不自動重產。同時只有一個配對，再叫一次就作廢舊的。`qr` 是機密：裡面有會員的一次性登入碼，拿到它的人在到期前都能讓一支手機登入會員並要求配對，所以只留在顯示它的 sheet 的記憶體，不進 log、事件與狀態；`Debug` 不印它。順序：先檢查下面這些拒絕條件（免得驗證完才被拒）→〈系統驗證〉（說明是「加入一支手機遙控這台電腦」）→ 結束進行中的配對 → `GET /v1/devices` 記下會員現有的裝置 → `POST /v1/phone/sign-in-codes`。關著時回 `invalid_request`，沒登入回 `auth_required`（只需要登入），伺服器限頻回 `rate_limited`（`retryAfter`），伺服器沒回應（含裝置清單拿不到）回 `server_unreachable`，伺服器的總開關關著回 `phone_remote_off`（`retryAfter`），鑰匙圈失敗回 `keychain_failed`／`keychain_denied`（`reason: phone_pairings`），已有 5 支手機時回 `phone_limit_reached`（`limit`）；驗證沒通過回〈系統驗證〉的那些錯誤，什麼都不改，伺服器也沒被問；對話框顯示期間被 `remote.pairCancel`、另一個 `remote.pairBegin` 或關掉手機遙控取代時回 `cancelled`。
- **配對沒成功的手機自動移出會員**：掃了這台電腦 QR 碼的手機先用登入碼登入了會員，配對沒成功就會佔住會員的手機名額，還看得到裝置清單。所以配對被拒絕、`remote.pairCancel`、逾時、兩個要求衝突、手機撤回、關掉手機遙控、產生下一個 QR 碼，以及允許後 10 分鐘沒有 session 確認時，daemon 對用了這個 QR 碼祕密（要求做得出來）、而且產生 QR 碼時不在會員裝置清單裡的手機呼叫 `DELETE /v1/devices/{device}`；配對結束後 2 分鐘內才到、用同一個祕密做得出來的要求也算。產生 QR 碼前已經在會員裡的手機（例如配對在別台電腦、又掃了這個 QR 碼的）、配對在這裡的手機、伺服器清單說不是手機的裝置都不移除；清單可能被截斷（200 台）時也不移除。移除前再 `GET /v1/devices` 確認它還在、還是手機；伺服器說沒有了（404）也算完成。伺服器連不上或拒絕時記在 `state.db` 的 `remote_removals`（遷移 0051，最多 32 筆），30 秒後再試、每次加倍、最多 1 小時，daemon 重啟後繼續，配對進行中暫停；登出、換會員或作廢所有配對時清掉。成功時稽核記 `unpairedSignedOut`，這支手機的「新手機登入」提醒也不再顯示。
- 只收 `gui` 的方法被其他用戶端叫時回 `invalid_request`（`method` 是方法名），並在稽核記 `localRefused`（種類是對方自稱的，所以只是避免誤用）。顯示 QR 記 `qrShown`，打開或關掉完整訪問權限記 `fullAccessGranted`／`fullAccessRevoked`；這三種都不出現在 `remote.activity`。
- `remote.pairAnswer {allow, canUseFullAccess?}`：沒有 `requested` 的配對回 `not_found`。`allow: true` 不再跳驗證（產生 QR 碼時驗證過），但只收要求那個 QR 碼的同一條連線（App 只有一條）；其他連線回 `invalid_request`（`reason: otherConnection`），稽核記 `localRefused`，配對仍是 `requested`。`canUseFullAccess: true` 讓這支手機加入時就開著完整訪問權限，這時先經〈系統驗證〉一次（說明寫手機名稱與完整訪問權限）。之後兩邊沒有共同的協定版本回 `incompatible_version`，剛好滿 5 支回 `phone_limit_reached`，配對寫不進鑰匙圈回 `keychain_failed`／`keychain_denied`（`reason: phone_pairings`）；這些情況手機都收到拒絕，配對變成 `refused`。驗證沒有通過時什麼都不改：手機沒有收到任何東西，配對仍是 `requested`，可以再叫一次。`allow: false` 不驗證，任何 App 連線都可以。允許時 daemon 先把手機寫進鑰匙圈與 `remote_phones`，寫入成功後才以握手給的金鑰封好授權資料（wire tag `0x09`）送給那支手機。`paired` 的 `isUnverified` 在產生 QR 碼或完整訪問權限那次沒有可用的系統驗證時為 `true`。
- `remote.phoneSet {phone, name?, canSend?, canAnswer?, canUseFullAccess?, canStartStop?}`：`name` 只改這台電腦顯示的名稱，手機不會知道；1–64 位元組（`MAX_PHONE_NAME_BYTES`），不可有控制字元、Unicode 格式字元，前後不可有空白，否則回 `invalid_name`（`reason`：`empty`、`too_long`、`invalid_characters`，不帶名稱）。不認得的手機回 `not_found`。四個開關裡任何一個從關打開，先經〈系統驗證〉一次（說明列出這次要打開的，例如「讓「Mika 的 Pixel」送訊息並回答權限詢問」），沒有通過就整個請求都不改（同時帶的名稱、其他開關也不改）；原本已開著、關掉、改名都不驗證。開關一層疊一層（見上方 `phones` 的說明）：關掉「送訊息」也關掉「回答」、「完整訪問」與「啟動與停止帳號」，關掉「回答」也關掉「完整訪問」，各記一筆稽核；打開「回答」或「完整訪問」時下面那層要開著（可以在同一個請求裡一起打開），否則回 `invalid_request`（`needs`），不跳驗證、什麼都不改。開關先寫進鑰匙圈，再寫資料庫的副本；鑰匙圈寫不進去回 `keychain_failed`／`keychain_denied`，什麼都不改。每個開關的變化各記一筆稽核（`sendGranted`／`sendRevoked`、`answerGranted`／`answerRevoked`、`fullAccessGranted`／`fullAccessRevoked`、`startStopGranted`／`startStopRevoked`），連著的手機立刻收到新的能力。回答的 `PairedPhone` 只有在這次打開而且沒有可用的系統驗證時帶 `isUnverified: true`，`remote.status` 裡永遠沒有。之後送 `remote.changed`。
- `remote.phoneRemove`：先斷掉它的連線，再刪金鑰與資料列；成功就一定從這台電腦移除。`signOut` 省略時為 `true`（「手機遺失」預設勾選：從這台電腦移除的手機，預設也不該留在會員帳號裡）。`isSignedOut` 是伺服器確實讓它登出了：沒要求或伺服器失敗時是 `false`，失敗時另外留下 `signOutFailed` 提醒。不認得的手機回 `not_found`。之後送 `remote.changed`。
- `remote.noticeDismiss`、`remote.phoneSignOut`：`device` 必須是 `notices` 裡的，否則回 `not_found`（不會登出會員的其他電腦或任意裝置）。`phoneSignOut` 對配對在這裡的手機先照 `phoneRemove` 移除，再請伺服器 `DELETE /v1/devices/{device}`；伺服器說它已不存在（404）也算登出。`isSignedOut: true` 時提醒消失；`false` 時提醒留著，可以再叫一次。
- `remote.activity`：`limit` 1–50（`MAX_REMOTE_ACTIVITY`，預設 50），超出回 `invalid_request`；不認得的手機回 `not_found`。每筆 `{at, action, instance?, conversation?, outcome}`，只有種類與 id，不含任何內容。`action`：`paired`、`sessionStarted`、`sessionEnded`、`send`、`stop`、`answer`（權限、問題或計畫）、`setMode`、`fullAccess`（切到或以 `auto`、`bypass` 開始或接續）、`setModel`、`startChat`、`resumeChat`（手機接續一段已結束的對話，2026-11-22）、`startAccount`、`stopAccount`（手機停止帳號；顯示的數字變了而沒有停時是 `refused`）；協作的 `crew*`（見 `remote.md`〈協作〉）；帳號列表的 `renameChat`、`pinChat`、`arrangeProjects`、`deleteChat`（2026-12-04，見 `remote.md`〈對話列表〉）；終端機的 `terminalOpen`、`terminalClose`、`terminalKeys`（每分鐘最多一筆）、`terminalSend`、`terminalInterrupt`（2026-12-09，第三期）；討論板的 `crewBoardPost`、`crewBoardSettle`、`crewBoardWake`（2026-12-11，`crew4`）；`conversation` 是 Claude Code 的工作階段 id；`outcome`：`succeeded`、`refused`（開關沒開、太頻繁或請求不合格）、`failed`。
- **帳號總覽**（2026-11-22）：手機的「電腦」分頁讀的帳號額度、狀態、進行中的對話、席位、代理伺服器與沙箱資源，以及「停止帳號」與額度用完／恢復的通知，只走手機的加密通道（`accounts.overview`、`accounts.watch`、`account.detail`、`account.stop`），沒有對應的 IPC 方法；資料從哪裡來、怎麼節流、停止怎麼保證只停手機看到的，見 `docs/daemon-chat/remote.md`〈帳號總覽〉。App 這邊只多了 `canStartStop` 開關與 `stopAccount` 紀錄。`account.stop` 可帶 `key`，同一支手機對同一個帳號一小時內重送回第一次的回答、不會停兩次；`account.detail` 的資源裡不知道的 `cpus`、`memoryLimit`、`diskSize` 省略（之前是 0）。手機的 `chat.resume` 同樣以 `key` 回第一次的完整回答。
- 手機名稱常含人名：`PhoneName` 的 `Debug` 不印內容。log 不記手機名稱與 QR 內容（`docs/daemon-chat/remote.md`〈記錄〉）。

#### 系統驗證

以下這些之前，daemon 自己向作業系統要求驗證使用者本人，拿到結果才動手（`crates/cm-daemon/src/remote/presence/`、`crates/cm-platform/src/presence/`）：產生 QR 碼（`remote.pairBegin`：QR 碼裡的登入碼與一次性祕密讓一支手機進來）、從關打開手機遙控（`remote.setEnabled {enabled: true}`）、把一支手機的任何一個開關從關打開（`remote.phoneSet`、`remote.pairAnswer {canUseFullAccess: true}`）。允許配對涵蓋在產生 QR 碼那次驗證裡，同一次「加入手機」只按一次；換成只收同一條連線。App 或其他程式都沒辦法替使用者回答：呼叫端只能請 daemon 去問，答案由系統直接交給 daemon。

為什麼不改用「檢查連線對端的程式簽章」：評估過（`cm-platform` 有取對端 pid 的 `ipc::peer_process_id` 與以 `codesign` 驗證的 `code_signature`），兩個平台都不可靠。macOS 的 App 目前以自建憑證簽章、沒有開 hardened runtime（`scripts/macos/sign-app.sh`），同使用者的程式可以用 `DYLD_INSERT_LIBRARIES` 啟動真的 App、把自己的程式碼載進去，簽章檢查照樣通過；以 pid 驗證還有 pid 重用與 exec 換程式的空檔（`codesign` 收不了 audit token）。Windows 沒有 Authenticode 驗證，而且同使用者的程式本來就能注入別的程式。所以兩個平台都用系統驗證涵蓋 QR 碼與打開手機遙控。App 改成 hardened runtime 簽章後可以再評估（`docs/security.md`）。

- **macOS**：LocalAuthentication 的 `deviceOwnerAuthentication`：Touch ID 或配對的 Apple Watch，沒有或失敗時改用登入密碼。對話框由系統顯示（daemon 不需要視窗），寫「“<程式>”正在嘗試<說明>。」，所以說明是接在後面的一句話。
- **Windows**：Windows Hello（臉部、指紋或 PIN）的 `IUserConsentVerifierInterop::RequestVerificationForWindowAsync`，對話框掛在當時的前景視窗下（使用者剛在 App 按下按鈕，所以是 App 的視窗）；App 轉送這兩個請求前先 `AllowSetForegroundWindow(daemon 的 pid)`，讓對話框能出現在最上層。說明會寫上「Claude Manager：」，因為 Windows 的對話框不顯示是哪個程式在問。
- **說明文字**：依 App 的語言（繁中、簡中、英文、日文）寫要允許什麼：「加入一支手機遙控這台電腦」、「打開手機遙控」、「讓「Mika 的 Pixel」送訊息」、「讓「Mika 的 Pixel」送訊息、回答權限詢問並使用完整訪問權限」、「讓「Mika 的 Pixel」啟動與停止帳號」。手機名稱是對方給的：先拿掉控制、格式與換行字元，再拿掉雙引號、「」『』等引號與括號（名稱關不了引號，也冒充不了系統的話），空白縮成一格，最多 24 個字元（多的換成「…」），什麼都不剩時寫「未命名的手機」。
- **一次一個、有時限**：同一時間只有一個系統對話框，另一個請求回 `busy`（`reason: presence`）。60 秒（`PRESENCE_TIMEOUT`）沒有回答回 `presence_timed_out`（`seconds`），對話框關掉。要驗證的那件事先結束時（配對逾時、手機撤回、`remote.pairCancel`、另一個 `remote.pairBegin`、關掉手機遙控、手機被移除），對話框也關掉，請求回 `not_found`（產生 QR 碼時是 `cancelled`）。
- **只對那一次有效**：daemon 在跳出對話框前發一張票，綁住這個 QR 碼、這個配對請求，或這支手機的這台裝置與這幾個開關；結果只能用在同一張票上，用過、被更新的票取代、或那件事已結束都不算。另一支手機、另一個配對請求、另一個開關、另一種操作都拿不到這次的結果。
- **沒有通過**：取消回 `presence_cancelled`；認證錯太多次或被鎖住回 `presence_failed`（`reason: failed`），對話框無法顯示（沒有畫面的登入、Windows 沒有前景視窗）回 `presence_failed`（`reason: notShown`），系統驗證本身出錯回 `presence_failed`（`reason: system` 或 `busy`）。這些情況什麼都不改，可以再按一次。
- **節流**：取消、失敗、逾時連續 3 次後，下一次要等 30 秒，之後每多一次加倍，最多 5 分鐘；期間不跳對話框，回 `rate_limited`（`retryAfter`、`reason: presence`）。驗證通過就重新計算；沒有可用的驗證與無法顯示不算。
- **沒有可用的系統驗證**（macOS 沒有設定登入密碼；Windows 沒有可用的 Windows Hello：沒有設定、沒有裝置、被原則停用，或系統沒有給桌面程式用的介面，文件寫 Windows 11 起才有，Windows 10 待實機確認）：不當作已驗證。daemon 照舊以 App 內的操作為準，在回答標 `isUnverified: true`（配對是 `paired` 的 `isUnverified`），稽核記 `presenceUnavailable`，畫面寫「這次沒有經過系統驗證」。其他無法判斷的錯誤一律當作沒有通過，不會走這條路。
- **稽核**：`presenceVerified`、`presenceUnavailable`（產生 QR 碼與打開手機遙控時不帶手機 id，接著是 `qrShown`／`turnedOn`；打開開關時帶手機 id，接著是各開關的 `…Granted`）、`presenceCancelled`、`presenceFailed`、`presenceTimedOut`、`presenceThrottled`。都不出現在 `remote.activity`。
- **模擬執行環境**（`CM_RUNTIME=fake`，安裝好的 App 忽略）不跳對話框、直接當作驗證通過，開發版與測試因此不會跳出系統視窗。實機試對話框用 `cm-daemon presence-check --purpose add-phone|turn-on|send|answer|full-access|start-stop|all`（只跳一次對話框、不碰任何帳號與配對，見 `docs/checklists/phone-remote.md`）。

### 插件開的視窗

官方原生插件能請 App 開兩種視窗（`docs/plugins.md`〈浮動視窗〉、〈外接視窗〉）。該開著哪些由 daemon 記著，App 的殼照著開關，不轉給網頁。

```ts
type PluginWindows = {
  linked: { id: string }[];      // 等著開、還沒有程式接手的外接視窗；id 是 32 個十六進位字
  floating: FloatingWindow[];    // 現在該開著的浮動視窗
};
type FloatingWindow = {
  id: string;                    // 32 個十六進位字，每次打開都是新的：關掉再開是另一個視窗
  plugin: string; slug: string;
  name: string; title: string;   // App 的語言
  page: string;                  // manifest 裡畫面的 id
  width: number; height: number; // 網頁的大小（邏輯像素），不含 App 的頂端
  corner: 'auto' | 'topLeft' | 'topRight' | 'bottomLeft' | 'bottomRight';
};
```

| 方法、事件 | 參數 → 結果 | 說明 |
|---|---|---|
| `plugin.windows` | 無 → `PluginWindows` | 現在的清單。殼每收到一次 `snapshot` 就問一次 |
| `plugin.windowClosed` | `{id, reason}` → 無 | 一個浮動視窗沒了。`reason` 是 `byPerson`（使用者關掉，或結束 App）或 `lost`（App 開不起來）。已經不在清單裡的 `id` 略過，即使同一個畫面又開了。只收本機 App（`gui`）的 |
| 串流 `plugin.linkedWindow` | `{id}` → `LinkedWindow` | 見「串流連線」 |
| 事件 `plugin.windowsChanged` | `PluginWindows` | 清單變了，整份 |

- 照整份清單做：缺的開出來，多的浮動視窗關掉。外接視窗有程式接手後就不在清單裡，不必關。
- 沒有本機 App 的視窗訂閱著事件時，daemon 等 1 秒就安靜地打開 App（`docs/desktop.md`〈背景服務打開 App〉）。30 秒內沒有 App 來處理，就從清單拿掉並告訴插件。
- 插件一律不能呼叫（`never`）；App 連著另一台電腦的 daemon 時，殼不轉送也不照做。

### daemon 執行的對話

第 2 階段起，對話分頁的聊天狀態與邏輯由 daemon 執行，App 的視窗只是「檢視者」（設計見 `docs/daemon-chat/stage2.md`，合約見 `docs/daemon-chat/protocol.md`）；0.1.56（2026-11-30）起只剩這一種，App 自己的引擎與它的開關都刪了（`stage2.md`〈遷移與回退〉）。型別是 `cm-chat-proto` 的聊天合約（桌面與之後的手機共用），由 `cm-proto` 的 `chat` 模組整份轉出；`chat_desktop` 模組是只給桌面的部分。以下到「其餘 `chat.*` 照樣 `unsupported`」是 0.1.56 以前的做法：開關關著（`engine.isOn: false`）時 `chat.start` 回 `invalid_request`，`reason` 是 `engineOff`（偏好或建置預設選了舊方式）或 `enginePaused`（伺服器暫停了新方式），和其他的 `unsupported` 分得開（2026-11-22 前是 `unsupported`），App 照第 1 階段開分頁；手機收到的是 `unsupported{what: engineOff|enginePaused}`（`docs/daemon-chat/remote.md`〈帳號的頭像與能不能開對話〉）。App 的模擬環境可以切換三種狀態（關著、伺服器暫停、開著；開發用頁面或網址參數 `?chatEngine=`），`prefs.update {chatEngine}` 照同樣的順序影響它的 `chat.hello`；它的 `chat.start` 引擎關著時回 `engineOff`／`enginePaused`，開著時照樣 `unsupported`（模擬環境沒有 daemon 的聊天服務），其餘 `chat.*` 照樣 `unsupported`。

- **版本**：聊天合約有自己的版本（`CHAT_PROTOCOL`，現在 1），和握手的版本分開；`chat.hello` 交換版本與能力（`capabilities`），範圍沒交集時請使用者更新。daemon 送出的資料寬鬆解讀（不認得的種類變 `unknown`，不認得的欄位略過，一則事件解不開仍保留它的 `seq`）；檢視者送的請求嚴格解讀（任何一層有不認得的欄位、種類或值都回 `invalid_request`，`reason: unsupported` 表示這個 daemon 不收）。新能力只在 daemon 列出對應的 capability 時才送。
- **開關**（0.1.56 拿掉）：以前 `chat.hello` 的回答帶 `engine {isOn, reason?}`，由偏好 `chatEngine`、伺服器更新檢查的 `disabledFeatures.chatEngine` 與建置預設決定新分頁走哪一種引擎，`chat.start` 被拒時那段改走舊方式。0.1.56 起這些都沒有了：`chat.hello` 只交換版本與能力，`chat.start` 一律帶分頁的 host；daemon 拒絕時分頁停在「無法開啟這個分頁」並可重試，不換引擎。偏好 `chatEngine` 留在資料庫的那一列讀時略過、下一次存偏好時刪掉；`disabledFeatures` 不再讀，`<資料>/server-features.json` 不再讀寫。
- **兩種方式並存**（0.1.56 以前）：兩種分頁都以 `chatHost.create`／`update`／`end`／`list` 存與還原分頁，以 `chatHost.attach {role: terminal}` 顯示終端機窗格。只有舊方式用帶 `host` 的 `terminal.attach` 開兩個角色與 `chatHost.attach {role: bridge}`；新方式的 host 由 daemon 開 bridge，拒絕這兩種接上。0.1.56 起 App 只用前者；daemon 仍收後兩種（保管層的測試靠它們），但 App 不再呼叫。以前開的分頁（`ChatHost.engine` 是 `app`）放回時已結束，［繼續］以 `chat.start {resume}` 在 daemon 的引擎上接續同一段，v1 `record` 的草稿與等著送出的訊息放回輸入框。
- **檢視者**：桌面每條 `chat.watch` 是一位檢視者，以視窗與位置（`tab` 或列表的 `preview`）命名（App 的視窗只給位置，`viewer.window` 由殼填那個視窗的 label，見 `docs/desktop.md`「對話的檢視者」）；daemon 給它的 id（`ChatWatching.viewer`）同一個視窗位置每次相同。桌面所有請求共用一條連線，所以 `chat.command` 帶 `viewer`（需要 `terminal` 能力，手機送不進來），卡片的 `answered` 因此帶 `viewer {id, name?}`：和自己的 id 相同就是自己答的，否則是另一個視窗，或帶 `name` 的手機（例如「由 Zoe 的 iPhone 允許」）。手機的 id 在它的 `chat.hello` 回答（`viewer`）裡。
- **指令**：`key` 是 1–64 個 `[A-Za-z0-9_-]`，每個使用者動作一個；同一段對話記住最近 1,024 個 key 的結果一小時，重送回同一個結果、不做第二次（`chat.start` 以帳號為範圍）。卡片以第一個回答為準，之後的得到 `alreadyAnswered` 與目前的卡片，不算錯誤。`answer {card, answer: {kind: terminal}}` 是明確交給終端機：卡片變 `inTerminal`，CLI 在自己的對話框問。卡片等太久、外掛的 hook 時限前自己轉到終端機時變 `inTerminal {isExpired: true}`，之後的回答是錯誤 `busy`（`reason: expired`），不是 `alreadyAnswered`：沒有人收下它（`docs/daemon-chat/remote.md`〈等太久轉到終端機〉）。`unqueue {entry, isBackToBox: true}` 回 `withdrawn {text, images}`：整則訊息與圖片（圖片 id 重新有效，可以直接再送）。有 `retry` 能力（桌面）時，`retry` 把佇列第一則沒送出的訊息再送一次（回合進行中等它結束；有圖的訊息打字前先清掉輸入框裡上次留下的圖片），第一則沒有失敗時什麼都不做，終端的對話框或選單占著鍵盤時是 `busy`（`reason: inTerminal`）。有 `skipQuestions` 能力（桌面）時，問題卡可以整張略過：`answer {card, answer: {kind: question, answers: [], isSkipped: true}}`，bridge 收到 `deny`。記住的結果合計最多 2 MiB（`KEPT_KEY_BYTES`）：超過時最舊的 `withdrawn` 先放掉訊息，重送那個 key 改回 `done`；`alreadyAnswered` 只記卡片 id，重送時給卡片現在的樣子。key 本身只因時間或數量放掉，所以同一個動作絕不做兩次。
- **開始**：`chat.start` 的 `host`、`resume {session, isFork, takeOver?, unarchive?}`、`size {cols, rows}`、`parent` 只收有 `terminal` 能力的用戶端；帶 `host` 時第一則訊息可以空（分頁先開、等使用者打字），`size` 超過 400×200 時改成上限。回答的 `host` 是對話所在的 host。帳號停著、而它的沙箱正在搬移或磁碟讀不到時，不論從 App、外掛或手機都當場拒絕（`disk_move_in_progress`、`disk_missing`），什麼都不建立，第一則訊息還在送的人手上；3 秒內沒有答話的磁碟多半是睡著了，照常開始，由開機等它；先前已經查過、認定讀不到的，仍然當場拒絕。帶 `parent` 的是子對話，算進帳號的工作數上限。
  - **分岔**（`isFork: true`）在外掛說 `hello`（沒帶 session 時是第一輪的 `turn_start`）之前沒有自己的 id：`chat.start` 立刻回一個 daemon 產生的代用名（隨機 UUID，絕不是原對話的 id），之後的指令與 `chat.watch` 都用它。代用名不進 `chat.list`。命名後看著代用名的串流送 `followed {chat}` 與新 id 的快照，`chat.list` 出現新 id；之後送給代用名的指令回 `invalid_request`（`reason: otherChat`），所以 App 不可把代用名當成之後要續接的 id。手機例外：沒有人告訴它新的 id，它用代用名送的照樣收下（`docs/daemon-chat/remote.md`〈對話的編號〉）。
  - **Claude 或 Codex**（`provider`，寫 `codex` 要有能力 `codex`）：開始時決定，之後不變，規則見 `docs/codex.md`〈一段對話是哪一家〉。Codex 的新對話也沒有自己的 id，照分岔的做法先用代用名。
  - **［繼續］**：`resume` 一段 session 時，daemon 找同帳號已結束的 host（或 `claude` 剛結束、bridge 還沒停的那一個）裡最新一份記著它的 `conversation.json`（daemon 重新啟動或程式結束後留下的），接著用它的 id 鏈、啟動選擇、佇列（圖片一起搬到新的 host）與「完成未看」；這次 `chat.start` 帶的模式、模型、強度、尺寸與 `parent` 優先。佇列只交給一個新分頁：舊 host 的 `conversation.json` 之後不再有佇列。
  - **找不到紀錄**：`claude` 結束前說 `No conversation found with session ID: <要接的那一段>` 時，host 的 `terminal.state` 由 `exited` 改成 `failed`，錯誤是 `not_found`（`what` 是 `conversation`、`reference` 是那個 session）。編號不同、或任何別的結束原因照舊是 `exited`；協作的對話不標，由 `docs/crew.md`〈駕駛員對話〉的「紀錄不在了」處理。
- **列表**：`chat.list` 與 `chat.listChanged` 的對話項目可以帶 `previous`：同一個 `claude` 以 `/clear` 接替的那些 session，舊的在前，最多最新的 16 個（`MAX_LIST_PREVIOUS`），沒有時省略。同一段對話換過編號的，以前的編號也在裡面：Codex 的伺服器另取了一個，或手機先拿到的是代用名（`docs/daemon-chat/remote.md`〈對話的編號〉）。它和 `parent`（子對話是從哪段開出來的）不同，子對話永遠沒有 `previous`；檢視者要知道「舊對話被哪一段接替」時讀它，不要從 `parent` 推斷。不認得這個欄位的舊檢視者照常讀其餘的。
- **同一段對話只列一次**（2026-11-22）：多個帳號共用一個資料夾時，對話庫裡同一份紀錄每個帳號都看得到。`chat.list` 一頁裡同一個 session 只出現一次，`ChatRef.instance` 依序取：正在跑它的帳號（daemon 的執行者；0.1.56 以前還有 App 自己的引擎的分頁，以 bridge 說的 session 為準）→ 這台電腦上最近跑過它的 host 的帳號 → 來源紀錄（`conversation-origins.jsonl`）說開始它的帳號 → 看得到它、Linux 正在執行的帳號 → 看得到它的帳號中最早建立的那個。live 的只在 `live`、不再出現在 `recent`。不帶 `instance` 時共用的資料夾只讀一次；帶 `instance` 時照舊列這個帳號看得到的，但不列正在別的帳號跑的。
- **以別的帳號問同一段對話**：沒有 `terminal` 的檢視者（手機）以 `ChatRef{另一個帳號, session}` 開啟、讀取、送指令或 `chat.seen` 時，daemon 找這台電腦上正在跑同一個 session 的那段：`chat.open` 給它的快照（快照的 `chat` 是正確的帳號），指令照常執行（附圖照請求的帳號找）；App 自己的引擎在跑時（0.1.56 以前）快照帶 `cannotSend: inUse`、`chat` 是那個分頁的帳號，指令回 `busy`（`inUse`）。桌面的 `chat.watch` 不改向。所以舊手機帶著舊的帳號也不會拿到「可以送」的歷史快照。之後的事件照送，手機的每一批 `chat.events` 的 `chat` 是它 `chat.open` 時給的那個（2026-11-22 起；之前送到一半就停）。
- **不能送的原因**（`ChatStatus.cannotSend`）：`inTerminal`、`queueFull`、`inUse`，以及 2026-11-22 新增的 `notRunning`：沒有任何地方在跑、只有紀錄，要先接續才能送。沒開著的對話的快照一律帶 `inUse` 或 `notRunning`；給手機的狀態（快照與 `statusChanged`）在 `isLive: false` 又沒有原因時補上 `notRunning`。舊版檢視者讀成 `unknown`，一樣不能送。
- **接不下去的原因**（`ChatStatus.cannotResume`，2026-11-22，可省略）：只在給手機的 `notRunning` 狀態上：`noRecord`（這台電腦讀不到紀錄，也沒有保管它）、`folderGone`（原本的資料夾不見或不再共用給它的帳號），以及 0.1.56 以前的 `engineOff`、`enginePaused`（值留在型別裡給舊手機，電腦不再送）；省略表示手機可以用 `chat.resume` 接下去。桌面收不到這些（桌面的［繼續］自己判斷），舊版檢視者略過它。Codex 的對話另有兩個，桌面也收得到（2026-12-24）：`archived`（Codex 把它收起來了，拿回來就能繼續）、`missing`（Codex 那邊已經沒有這段）。手機開著這段時原因一變（資料夾或帳號變了，另外每 30 秒看一次；0.1.56 以前還有引擎開關與伺服器暫停），daemon 補送一則只差在 `cannotResume` 的 `statusChanged`：它不佔新的編號（`seq` 是手機已有的最後一個，剛拿到快照時是 0；`next`、`epoch` 不變），狀態是整份，照常套用即可；這種對話帶 `after` 重開時一律給快照（2026-11-22，`docs/daemon-chat/remote.md`〈手機接續已結束的對話〉）。
- **沒開成的原因**（`ChatStatus.cannotStart`，2026-12-23，可省略，只給手機）：對話說它開始了，沙箱卻開不起來而結束時：`diskMoving`、`diskMissing`、`conversationsNotMounted`（見 `docs/daemon-chat/remote.md`〈手機讀到的代碼一覽〉）；桌面從 host 的角色讀到完整的錯誤。
- **手機開的對話**：手機（沒有 `terminal` 的檢視者）的 `chat.start` 不帶 `host`：daemon 在共用給那個帳號的資料夾裡自己開一個 host（`record` 是 `{"madeFor": "phone"}`，不是 App 會還原成分頁的那種），只開新對話、不收 `resume`。手機接續已結束的對話走自己的遠端方法 `chat.resume`（沒有 IPC），一樣開這種 host、以 `--resume` 接續，所以下面說的列表、接成分頁、交還與移除都一樣（`docs/daemon-chat/remote.md`〈手機接續已結束的對話〉）。App 的列表照常列出它，可以預覽或接成分頁（接手時寫自己的 `record`，加 `"origin": "phone"`）；分頁關閉時它的 `claude` 還在跑，App 把 `record` 改回 `{"madeFor": "phone"}` 交還給 daemon，對話照常繼續。還是 daemon 自己的 host 時，對話結束且 10 分鐘沒人看、daemon 放掉它之後，host 一起移除；daemon 重新啟動留下的則照 host 的保留期限，留給［繼續］。
- **一段對話一個 `claude`**（`docs/daemon-chat/stage2.md`〈一段對話一個程序〉）：`chat.start {resume}` 在執行者或 App 引擎的 `claude` 正跑同一段時（不論在哪個帳號：共用資料夾的同一個 session 只算一段）回 `conversation_in_use`（`place: daemon`／`app`）；App 引擎的 `terminal.attach`（有沒有 `host` 都一樣）以 `--resume <id>`（不是分岔）或 `--session-id <id>` 接上執行者正在跑的對話時回 `conversation_in_use`（`place: daemon`），什麼都不啟動。檢視者遇到 `place: daemon` 時改以 `chat.watch` 接上那個 host 的對話。對話正在交給 Claude Desktop 時（`conversations.continueInDesktop` 還沒回答，或答了 `opened` 而它自己的 Claude Code 還沒登記），兩者都回 `conversation_in_use`（`place: desktop`）；分岔不受影響。Claude Desktop 已經開著它，或一時問不出來時，`chat.start {resume}` 回 `conversation_in_use`（`place: openInDesktop`，`instance` 是那個帳號，問不出來時另帶 `unsure: true`），什麼都不啟動；使用者選了在這裡也繼續，用戶端才帶 `resume.takeOver: true` 再送一次（daemon 的能力有 `takeOver` 時才送得出去）。
- **舊方式的對話**（0.1.56 以前；daemon 的判斷仍在，但 App 不再開這種分頁）：App 自己的引擎（第 1 階段）開著的分頁，daemon 只讀得到紀錄：`chat.open` 給紀錄的快照（`isLive: false`），那個分頁的 bridge 說的 session 正是這段時另帶 `cannotSend: inUse`；`chat.command` 回 `busy`（`reason: inUse`）。它們只出現在 `chat.list` 的 `recent`。不論以哪個帳號問都算（session 是這台電腦的一段對話）。daemon 在外掛的 `hello` 之後才知道分頁跑哪段 session（之後每一輪的 `turn_start` 若帶 session 也更新；`/clear`、分岔、接續都會換）；`hello` 之前（`claude` 啟動中，或外掛始終沒連上 bridge），對話快照另問那個帳號的 Linux 有哪些 Claude Code 開著（最多等 1.5 秒），問不到就當作 `inUse`。Claude Manager 自己在背景審查的對話也是 `inUse`。
- **分段上傳圖片**（`imageParts` 能力，給手機）：每段 `data` 解碼後最多 192 KiB（`MAX_IMAGE_PART_BYTES`），每段都帶 `offset`（之前已送的位元組數）與 `total`（整張圖的位元組數，最多 8 MiB），第一段之後的帶第一段回答的 `id` 當 `upload`。回答有 `next` 時還沒收完（`image` 只有大小，`mediaType` 是 `unknown`），從 `next` 送下一段；最後一段到了才檢查格式，這時的 `id` 才能用在 `send`。
- **桌面專用**：`ChatDesktop` 整份推送（變了才送、每秒最多 4 次、最多 1 MiB），背景任務每個最多留最新 50 個步驟、結果前 64 KiB（`resultTotal` 是全長）、步驟輸出前 4 KiB，停止中的任務帶 `isStopping`，步驟結束後帶 `endedAt`；daemon 記的所有任務合計最多 8 MiB（`KEPT_TASK_BYTES`，超過時的取捨見 `docs/daemon-chat/protocol.md`〈大小限制〉）。另有 `cli`（CLI 版本，倒回與分岔用）、`outcomes`（`chat.desktopCommand` 中要等 CLI 回答的那些最後怎樣了，最新 16 筆，失敗時帶 CLI 的理由）、`cards`（等待中的權限卡收到的原始輸入與 `canRemember`，合計最多 256 KiB，超過的那張只能照卡片的 `detail` 畫）與 `isClearing`（`/clear` 之後、接班的對話還沒取得 session id）。背景指令完整的輸出用 `chat.ask` 的 `read_task_output`。`appRequest`（Claude 問 App 本身的：子對話清單、傳訊息給子對話、要開子對話）2026-12-05 起由 daemon 的子對話規則自己回答，不再送給桌面；要開子對話是對話裡一般的卡（`CardAsk::SubSession`，以 `chat.command` 的 `answer` 回答，見 `docs/daemon-chat/remote.md`〈子對話（P3）〉）。`answerAppRequest` 仍收，但 App 不再送。
- **側邊欄的任務**（`chat.runningTasks`、`chat.tasks`，只給 App）：每段對話只列還在跑的任務，最新的 50 個（`RUNNING_TASKS`）。`DesktopRunningTask` 是面板任務的精簡版：`id`（同 `DesktopTask.id`，App 以它在背景任務面板定位）、`kind`、`title`（最多 200 字）、`detail`（子代理的類型，最多 100 字）、`isBackground`、`startedAt`、`cliId`、`parent`（開它的子代理的 `cliId`）、`model`、`effort`，以及子代理最新的一步 `latestStep`（`DesktopTaskStep`，沒有輸出，輸入只留前 12 個純量欄位、每個字串最多 512 位元組）。只有任務在跑的變化：步驟、模型與任務的開始結束才讓它改變；`chat.listChanged` 不因此多送（列表項目的 `updatedAt` 不動）。App 讀 `chat.runningTasks` 期間收到的 `chat.tasks` 優先於讀到的結果。App 自己引擎的分頁，任務取自那個分頁的聊天，daemon 不知道。
- **訊息框的 ↑↓**（`chat.promptHistory`，只給 App）：讀帳號 Linux 裡 Claude Code 自己的輸入歷史 `~/.claude/history.jsonl`（有絕對路徑的 `CLAUDE_CONFIG_DIR` 時讀那裡的；桌面引擎的 `~/.claude-desktop` 以連結共用同一份，見 `docs/engines.md`），所以終端機裡打的和 App 送的都在裡面：App 的訊息由外掛填進 Claude Code 的輸入框再按 Enter，Claude Code 自己記下，daemon 從不寫這個檔。挑法照 Claude Code 自己的 ↑：`project` 和 `folder` 完全相同（子資料夾不算；`folder` 結尾的 `/` 去掉，也比對它的實際路徑）、`display` 是字串、`timestamp` 是數字的行，依在檔案裡的位置取最新的 100 則（`PROMPT_HISTORY_DEPTH`），其中 `session` 這段對話自己的排在前面；重複的照樣列，讀不懂的行略過，空的不給。貼上的文字（`[Pasted text #N …]`）換回原文：在行內的直接用，存在 `paste-cache/<hash>.txt` 的去讀（每頁最多讀 64 個、每個最多 1 MiB），讀不到就留著佔位字；圖片（`[Image #N]`）留著佔位字。每則最多 200,000 字（同 `send`），一頁最多 25 則（`PROMPT_HISTORY_PAGE`）、約 100 萬字。`next` 是 daemon 自己的字（第一頁時檔案的長度與已走過的則數），原樣帶回 `after`，所以之後新送的訊息不會擠動後面的頁。在 Linux 裡以使用者身分唯讀：不跟隨連結（`O_NOFOLLOW`）、只讀這個使用者自己的一般檔案，從檔尾往前最多讀 64 MiB，超過 4 MiB 的一行略過；檔案不在、是連結或不是一般檔案時給空的一頁。帳號要在執行中（不會因此啟動），否則回 `instance_not_running`；讀不成回 `internal`。內容只在 daemon 和 App 之間傳，不寫進 log。
- **子代理的上層**：外掛 0.1.25 起 `agent_start` 帶 `parent`（`agent.spawn` 的 `parentAgentId`，主迴圈開的是 `null`），子代理自己發出的 Agent 或背景指令呼叫（`tool_start` 帶 `agent`）也記下上層；`DesktopTask` 與 `DesktopRunningTask` 以 `parent` 帶出，省略表示主迴圈的。
- **`chat.ask`**：問題是 bridge 指令去掉 `requestId`（`list_files`、`notes_folder`、`notes_member`、`read_mcp`、`list_sessions`、`read_session`、`read_title`、`read_image`、`read_task_output`、`copy_session`、`repo_info`、`list_worktrees`、`worktree_status`、`worktree_remove`、`worktree_ignore`、`worktree_release`），回答 `replies` 是 bridge 回的那幾行（歷史是多行，`notes_member` 沒有），經過檢查、保持原形，最多 12 MiB。只有和 Codex 的對話有 `read_subagent {item}`：那一列派出的子代理做了什麼，由 daemon 從官方的紀錄讀出來，回 `{type: "subagent", task}`，`task` 是 `DesktopTask`，那一列沒有派出子代理時是 `null`。每段對話同時 4 個，逾時 30 秒（`worktree_remove` 180 秒）。路徑是 Linux 的絕對路徑、不能有 `..`。`list_worktrees` 每列的 `session` 是那個 worktree 裡最後一段對話，由 daemon 把兩家的合起來看：是 Codex 的寫 `provider: codex`，Claude 的不寫。`keeper: codex` 的是 `codex --worktree` 自己開的，只能看和接回；帳號沒有 Codex 時不列（`docs/codex.md`〈開在 worktree 裡〉）。
- **`chat.addFile`**（訊息的附件，只給 App，手機沒有）：`data` 是 base64。沒有 `total` 時一次給整個檔案（受框架大小限制）；有 `total` 時分段：第一段不帶 `upload`，之後每段帶第一段回答的 `id` 當 `upload`、上次回答的 `next` 當 `offset`、同一個 `total`。回答有 `next` 就送下一段，有 `path` 表示檔案已寫好。最大 30 MiB。帳號要在執行中（不會因此啟動），否則回 `instance_not_running`。檔案寫在 `~/.cache/cm/attachments/<id>/<名稱>`（資料夾 0700、檔案 0600，不覆蓋），回答的 `path` 是它的絕對路徑，沒有空白、引號、控制或格式字元。名稱只留字母、數字、`.`、`-`、`_`，其他換成 `_`，開頭不留 `.`，約 100 字（保留副檔名），結尾一定是 ASCII 英數或 `_`（Claude Code 讀 `@path` 只讀到最後一個這種字元），空的叫 `file`。每次寫入時順手刪掉超過 30 天的附件資料夾。刪完、寫檔前看附件資料夾所在檔案系統的可用空間（`df -Pk`），不到檔案大小加 512 MiB 就什麼都不寫，回 `not_enough_disk`（`available` 可用、`needed` 需要，都是 bytes；另有 `account`、`detail`）；分段時是最後一段回這個錯誤，那個上傳也就沒了，重試要從第一段送起。分段中的檔案閒置 10 分鐘就丟掉；收段中與寫入中的檔案最多 20 個、合計 256 MiB，超過回 `busy`。太大回 `invalid_request`（`reason: tooLarge`、`limit`）；段落順序或大小不對回 `invalid_request`（`reason: partOrder`，順序不對時帶 `next`）；沒有這個上傳回 `not_found`（`what: file upload`）。檔名與內容不寫進 log。讀附件不用詢問權限：daemon 開的每個 Claude Code 工作階段（互動或 `-p`，不論有沒有建置守衛；`--version`、`--help` 與子命令不算）都在它的 `--settings` 併入 `{"permissions":{"allow":["Read(~/.cache/cm/attachments/**)"]}}`，原有的設定保留；只准讀、只有這個資料夾。呼叫端自己用檔案給 `--settings` 時不併入。
- **上限**：見 `cm_chat_proto::limits`（一則事件 256 KiB、桌面每批 256 KiB、快照與一頁 1 MiB、`send` 200,000 字、每則 5 張圖、每張 8 MiB、佇列 20 則）。
- **放掉的全文**：沒人看、超過 24 MiB 的對話，以及全文合計超過 8 MiB 的對話（最舊的先），daemon 只留項目的開頭，`chat.itemText` 改讀 Claude Code 的紀錄：人說的話與工具輸出照紀錄的 id，Claude 的回覆與思考照引擎留下的指紋（長度與雜湊）在紀錄裡找逐字相同的那段，外掛不必多帶資訊。檢視者拿到的和放掉前一樣，分頁的 `next` 也一樣。讀不回時：紀錄裡沒有逐字相同的那段 → `not_found`（`what: text`、`reason: notInRecord`；紀錄之後寫到了就讀得到）；紀錄只在帳號的 Linux 裡 → `invalid_request`（`reason: unsupported`），帳號停著時 `instance_not_running`；daemon 重新啟動後舊的項目 id → `not_found`（`what: item`），同一則改用紀錄快照裡的 id。設計見 `docs/daemon-chat/stage2.md`〈放掉的全文〉。
- **只給桌面的欄位**：daemon 送給沒有 `terminal` 能力的檢視者（之後的手機，以及不是 App 的用戶端）的每一份事件、快照、分頁、串流中的文字與 `alreadyAnswered`，都先經 `cm_chat_proto` 的 `redact_for(能力)`／`StreamRedaction` 拿掉只給桌面的部分；有 `terminal` 時什麼都不動。`chat.itemText` 也照同一份規則：看不到的項目回 `not_found`。

  | 手機看得到 | 手機看不到 |
  |---|---|
  | 人說的話（文字、圖片、`fromQueue`）、Claude 的回覆與串流中的字 | 人說的話、同意 Codex 計畫那一行的 `ref`（倒回與分岔用） |
  | 思考項目本身（`isStreaming`、`endedAt`，可算思考多久） | 思考的內容（`text` 清空、`textTotal` 拿掉；串流中的片段變成空字串、`seq` 照舊） |
  | 工具呼叫的名稱、分類、`group`、一行的 `target`、狀態、`isBlocked`、`fileChange`、`endedAt` | 工具的原始輸入 `input`、輸出 `output`／`outputTotal`、型別化的 `detail`（Bash 輸出、Edit 的對照、網頁、圖片） |
  | 卡片：權限卡的工具、對象、說明、選項與 `detail`（核准的是什麼）、提問、計畫 | 子對話卡片的 `prompt`；權限卡的原始輸入（本來就只在 `ChatDesktop.cards`） |
  | 通知、`turnEnd`（含 `files`、`costUsd`）、worktree 項目 | 斜線指令輸出項目的 `text`、背景任務結果的 `summary` |
  | | 整個 `ChatDesktop`、`appRequest`（不在手機的串流上） |

  串流中的片段只標項目 id，所以 `StreamRedaction` 跟著這位檢視者看過的項目判斷：只保留它看過、正在串流的 Claude 回覆的片段；它開始看之前就已經在串流的項目，片段也是空的，等那段結束時的 `itemChanged` 帶來全文。

  手機收到的內容在遠端層再把關一次（`remote/api/shown/`，預設不給、明確列出可以給的）：快照、補事件（`chat.open` 帶 `after`）、串流事件、往上翻的歷史（`chat.items`）、`alreadyAnswered` 的卡片，每個項目都依上表重新組出，只放進手機看得到的欄位，每個型別都完整列名，聊天合約新增欄位或種類時不改這裡就編不過；拿掉內容的項目也不帶 `fallback`。`chat.itemText` 先查項目本身，只有人說的話、Claude 的回覆、權限卡與計畫卡讀得到全文（只在紀錄裡的項目只收 `u-`、`u@`、`a-`、`a@`）；`chat.image` 只收只會指到人附的圖的 id（`img-`、`i-`、`i@`），工具讀到的圖沒有 id、只在工具的 `detail` 裡。被擋下的都不會叫到聊天服務。權限卡的 `detail` 整段給手機，手機要顯示完整指令才能核准。

  第二期（2026-12-05）起，`computer.get` 給了 `fullItems` 的手機（`docs/daemon-chat/remote.md`〈第二期契約〉P1）：上表「手機看不到」的除了 `ref` 都在聊天服務這一層放行；遠端層讓它看得到思考（每項 ≤ 16 KiB，串流中的片段同一界線）、斜線指令輸出、背景任務摘要、子對話卡的提示，`chat.itemText` 多收思考（紀錄裡的 `t-`、`t@`）。工具在項目裡仍只有一行，明細與工具讀到的圖走 `chat.toolDetail` 與 `chat.image` 的 `tool:` id。沒有 `fullItems` 的手機照上表，收到的每個位元組都不變。

  帶附件的訊息，App 在文字後逐行寫各檔的路徑，再附一段給 Claude 的 `<cm-attachment-note>` 說明（`apps/desktop/src/features/claudeChat/attachmentNote.ts`）。遠端層給手機人說的話時照 App 同一套規則拿掉這段說明、留下路徑（`remote/api/shown/attachment_note.rs`）：項目（快照、事件、分頁）、佇列、收回的訊息，以及 `chat.itemText` 的全文（`offset` 與 `next` 以拿掉後的文字計）。只拿掉一字不差、後面是換行或只剩空白的整段（合併送出的幾則各自拿掉）；只有已知被截斷的文字（帶 `textTotal` 的項目、滿 2000 字的佇列預覽）才連切到一半的說明一起拿掉。Claude 收到的與保存的內容不變。

  外掛只送超過 32K 字元（UTF-16）的輸入的開頭：`{"truncated": "<輸入 JSON 的開頭>", "totalBytes": <整段的 UTF-8 位元組數>}`。引擎把這種卡片一律標成被截斷（`detailTotal`；計畫卡是 `planTotal`），至少比留著的多 1 位元組；舊版外掛沒有 `totalBytes` 時，`truncated` 剛好到上限（差一個代用字元以內）也算被截斷。被截斷的卡只能在電腦上回答，手機拿到的卡片也帶著 `detailTotal`。

## 串流連線

串流方法必須是連線上的第一個（也是唯一一個）請求。在請求連線上呼叫會回 `invalid_request`。

### `terminal.attach`

參數：

```json
{
  "instance": "claude2",
  "program": {"claude": {"args": ["-p", "hi"]}},
  "cwd": "/Users/me/Developer/app",
  "tty": {"cols": 120, "rows": 40, "term": "xterm-256color"},
  "env": {"colorterm": "truecolor", "termProgram": "Apple_Terminal", "termProgramVersion": "455"},
  "origin": "ttys003",
  "clipboard": true
}
```

- `program` 為 `{"claude":{"args":[…]}}` 或 `{"shell":{"argv":[…]|null}}`（`null` 為互動 shell）。帳號有 Codex、`argv` 的第一個字是 `codex` 時，先等它裝好、服務開始聽：還在裝時送一則 `progress`（`firstTimeSetup`），沒裝成回 `codex_not_installed`；服務起不來或設定寫壞了照樣開，由官方的程式自己說（`docs/codex.md`〈終端機裡的 `codex`〉）。
- 有 `tty` 時用終端模式；沒有時為管線模式（stdout 與 stderr 分開）。
- `env` 只有這六個欄位，加上 `tty.term`，就是用戶端能給工作階段的全部環境變數（`TERM` 預設 `xterm-256color`）：`colorterm`、`termProgram`、`termProgramVersion`，以及 Claude Code 的繪製開關 `claudeCodeNoFlicker`、`claudeCodeDisableAlternateScreen`、`claudeCodeAltScreenFullRepaint`（可省略；對應 `CLAUDE_CODE_NO_FLICKER` 等，見上方「全螢幕介面」）。它們排在帳號啟動參數的變數之後，同名時為準。
- 上限：參數最多 4096 個、合計 256 KiB，不得含 NUL；終端尺寸 1–2000；環境變數值 128 bytes 內、只能是可列印 ASCII；三個繪製開關只能是 1–8 個英數字。
- `clipboard`（能力宣告，預設 `false`）：用戶端會把 `clipboard` 事件的文字寫進這台電腦的剪貼簿。只有宣告的用戶端會收到這個事件（舊用戶端遇到不認得的事件會讓工作階段失敗）。cm-cli 在終端模式、能寫剪貼簿時宣告（macOS 與 Windows）；App 的終端機分頁一律宣告。
- `subSession`（預設 `false`）：這是 Claude 自己開的子對話，開著時計入帳號的「同時進行的任務」（見上方）。只有 App 在子對話分頁的 `claude` 工作階段帶上。
- `host`（可省略）：`{"id":"…","role":"terminal"|"bridge"}`，把這個工作階段交給 `chatHost.create` 建立的 host 當那個角色保管（見上方「保管中的對話分頁」）。其餘參數與啟動方式不變；不同的是用戶端斷線只是離開，程式繼續，要結束得送 `close` 或呼叫 `chatHost.end`。這條連線也是那個角色的觀看者，會收到 `detached`（見下方 `chatHost.attach`），也可以送 `detach`。

預先檢查失敗時，以一般錯誤回應並關閉連線，用戶端可以處理後重試：

| 錯誤碼 | 參數 | 情況 |
|---|---|---|
| `not_found` | `reference` | 沒有這個帳號 |
| `folder_not_shared` | `path`、`account`、`suggestion?` | `cwd` 不在任何共用給該帳號的資料夾內 |
| `folder_missing` / `folder_changed` / `folder_access_denied` | `path`；`reason?`（`refused`、`no_permission`、`disk_missing`）、`errno?` | 共用資料夾不見、被替換或無法存取 |

成功時回 `{"id":1,"result":{"sessionId":"…"}}`，之後連線進入串流模式。

daemon → 用戶端：

```json
{"progress":{"phase":"startingLinux"}}   帳號仍在開機（每換一個階段一則）
{"ready":{}}                              工作階段已開啟，之後是輸出
DATA / STDERR 框架                         輸出
{"notice":{"code":"instance_stopping","instance":"…"}}
{"clipboard":{"text":"…"}}                 Linux 裡的程式拷貝了文字（只給宣告 clipboard 的用戶端）
{"exit":{"code":7}}  或  {"exit":{"signal":"INT"}}   最後一則，之後關閉連線
{"error":{…}}                              失敗，之後關閉連線
```

用戶端 → daemon：

```json
DATA 框架                    輸入
{"resize":{"cols":100,"rows":30}}
{"eof":{}}                   輸入結束
{"signal":"INT"}             只限 INT、TERM、HUP，且只在沒有終端時
{"close":{}}                 離開；工作階段隨之結束
{"detach":{}}                離開；保管中的工作階段繼續，daemon 關閉連線。沒有保管的工作階段同 close
{"takeSize":{}}              只對 daemon 執行的對話的終端機：從拿著大小的手機拿回來，之後的輸入之前套上最後一次 resize 的大小；其他串流忽略
```

- 帳號尚未執行時會自動開機；開機中用戶端斷線，帳號仍繼續開機。
- `claude` 工作階段會等 Linux 裡的 Claude Code 安裝好才開始；等待期間送一次 `{"progress":{"phase":"firstTimeSetup"}}`，安裝失敗（重試一次後）回 `claude_not_installed`。shell 工作階段不等。
- 開機期間收到的輸入（上限 64 KiB）與尺寸變更，會在工作階段開啟後依序送出。
- 用戶端斷線或送 `close`，工作階段的程式會被結束。帶 `host` 的工作階段例外：只有 `close` 會結束它。
- 背壓：任一方處理不及時就停止讀取 socket，壓力一路傳到程式本身。
- 訊號名稱只用 macOS 與 Linux 編號相同的訊號：`HUP INT QUIT ILL TRAP ABRT FPE KILL SEGV PIPE ALRM TERM`。其他訊號結束時，以 `{"exit":{"code":128+N}}` 表示。
- Linux 裡的拷貝（OSC 52，終端模式才有；cm-guest 怎麼從輸出中挑出來見 `docs/vm.md`）。daemon 依序判斷：
  1. 用戶端沒宣告 `clipboard`，或偏好 `copyFromLinux` 關閉：原本的序列照樣以 DATA 送出，和以前一樣交給終端機。
  2. 用戶端最近 10 秒內沒送過輸入給這個工作階段（DATA 框架：按鍵、貼上、滑鼠與焦點回報都算；整段都是終端機自動回答程式的，例如游標位置、終端機型號、顏色，還有尺寸變更與開機期間暫存的輸入，都不算）：丟棄，剪貼簿和終端機都看不到。
  3. 超過頻率上限（連續 5 次，之後每 500 ms 補 1 次，也就是每秒 2 次）或文字超過 1 MiB：丟棄。
  4. 其餘以 `{"clipboard":{"text":"…"}}` 送出，原本的序列不再送出。
  - 讀取剪貼簿的查詢（`?`）一律移除、從不回答，也不交給終端機；剪貼簿的內容只在使用者貼上時才送進 Linux。log 只記長度，不記內容。這裡說的是終端機與桌面；「控制這台電腦」的工具讀得到，見 `docs/host-control.md`。

### `chatHost.attach`

再次接上保管中的工作階段（例如重新載入頁面、重新開啟 App 之後）：先重播 daemon 留著的輸出，再接著即時輸出。參數 `{host, role, after?}`，不接受其他欄位：

- `after`：用戶端已經有多少輸出，`terminal` 是位元組數、`bridge` 是最後一行的行號；重播從它之後開始。沒給，或比留著的最早位置（`first`）還早時，從 `first` 開始，並在 `replay.from` 標明。
- 從不開機；不認得、已結束或帳號已刪的 host 回 `not_found`，角色還沒開過時也是。只接受 `gui` 用戶端（避免意外，不是安全邊界）。host 還在、但這個角色的程式已經結束時，重播之後緊接著那個 `exit`（或 `error`）；daemon 執行的對話的 `terminal` 例外，見下方「換 `claude`」。
- 每個角色同時只有一位觀看者：新的 `chatHost.attach`（或同一角色帶 `host` 的 `terminal.attach`）接手，舊的收到 `{"detached":{"reason":"taken_over"}}`。

成功時回 `{"id":1,"result":{}}`。daemon → 用戶端：

```json
{"replay":{"from":0,"next":52311,"snapshot":0}}   第一則：之後的重播從哪裡到哪裡
{"resize":{"cols":120,"rows":40}}                  只有 terminal：從這裡起的尺寸
DATA 框架                                           重播的輸出
{"resize":{"cols":100,"rows":30}}                  紀錄裡的尺寸變更：前面的輸出寫完才換
DATA 框架
{"live":{"next":52388}}                            重播結束：從位置 next 起是即時輸出
DATA / STDERR 框架                                  即時輸出
{"detached":{"reason":"taken_over"}}               daemon 放開這位觀看者（之後關閉連線），程式繼續
{"relaunching":{}}                                 只有 daemon 執行的對話：換一個新的 claude，之後是 detached（relaunched）或 exit
```

- `replay.from`：重播的第一筆輸出的位置；`replay.next`：開始重播時輸出到了哪裡。重播期間新寫出的輸出也照順序重播，所以 `live.next` 可以比 `replay.next` 大；`live` 之後的輸出從 `live.next` 接著算。
- `replay.snapshot`：終端機的輸出超過保留上限、最舊的部分已截掉時，重播最前面這麼多位元組是 daemon 畫出的畫面快照（捲動區、畫面、游標與輸入模式），重現 `from` 那時的終端機；之後才是 `from` 起留著的輸出。快照的位元組不算位置。沒截過（終端機依同樣的位元組與尺寸順序重建，和原本一致）與 `bridge` 時是 `0`。
- `resize`（daemon → 用戶端）：只在 `terminal` 角色。緊接在 `replay` 之後的那一則是 `from` 時的尺寸（有快照時也是快照的尺寸），之後每一則是紀錄裡的一次尺寸變更：用戶端先把它前面的輸出寫完，再換尺寸。重播完依自己的視窗大小送 `resize`，CLI 收到 SIGWINCH 自己重畫。
- `bridge` 的輸出是整行（以換行結尾），行號從 1 起連續；stderr 不留紀錄、不重播。橋接每接受一個回答就送一行 `{"type":"answered","id","decision","label"?}`（`decision`：`allow`、`allow_session`、`deny`、`terminal`；`label` 是卡片上那個回答的文字，最多 2,000 字，App 有給才帶），在下層判斷之前、只送一次；所以重播時答過的卡片仍是已回答，不會又變成等待中（`guest/claude-gui/plugin/README.md`「What sits beneath still judges」）。
- `detached` 的 `reason`：`taken_over`（另一位觀看者接手）、`lagged`（這位觀看者落後太多，以 `after` 重新接上就能補齊）、`relaunched`（見下一點）。之後 daemon 關閉連線，程式照常執行。
- **換 `claude`**（2026-11-30）：daemon 執行的對話（`engine: daemon`）在同一個 host 換一個新的 `claude` 時（切進或切出完整訪問權限、執行者當掉後的重建），`terminal` 的觀看者不會收到舊 `claude` 的 `exit`：daemon 先送 `{"relaunching":{}}`（換的時候才接上的觀看者也會收到），新的 `claude` 佔到角色時送 `{"detached":{"reason":"relaunched"}}` 並關閉；用戶端不帶 `after` 重新接上，從乾淨的畫面看新的 `claude`。沒有新的接上、對話就此結束（host 結束）時，才送最後那個 `claude` 的 `exit`（或 `error`）。帳號停止、閒置結束、`chatHost.end` 照舊直接送 `exit`。只有 App 引擎的 host 照舊在程式結束時送 `exit`。
- 其他訊息同 `terminal.attach`（`notice`、`clipboard`、`imagePasted`、`exit`、`error`），但沒有 `progress` 與 `ready`：前端收到 `ready` 會重送橋接程式。
- 用戶端 → daemon 同 `terminal.attach`：輸入、`resize`、`eof`、`signal`、`pasteImage`；`close` 結束程式（daemon 執行的對話：視為使用者自己結束，不重建，橋接留到 host 結束）；`detach` 或直接斷線只是離開，程式繼續。
- **終端機跟著手機**（2026-12-11，`docs/daemon-chat/remote.md`〈終端機跟著手機〉）：daemon 執行的對話，手機可以讓終端機改成手機的大小。手機拿著時，`terminal` 觀看者的 `resize` 只記成窗格想要的大小，終端機實際的大小照舊以 `resize` 事件告訴觀看者；`{"takeSize":{}}`、新接上（換 `claude` 或落後後 30 秒內接回的不算）、手機放掉時拿回來。
- 背壓：daemon 一直讀兩個程式的輸出，不等觀看者。`terminal` 的觀看者跟不上（佇列 1 MiB 滿了）時暫停讀 PTY，最多 5 秒，之後送 `lagged`；`bridge` 從不暫停，觀看者落後超過 4 MiB 時送 `lagged`。

### `chat.watch`

一個視窗位置看一段 daemon 執行的對話：先給快照或漏掉的事件，再即時推送，直到串流結束。串流就是檢視者：開啟時登記，結束（`close` 或斷線，例如視窗重新載入）時取消；開著時卡片留在聊天、host 不算閒置。只接受 `gui` 用戶端（避免意外，不是安全邊界），不經過殼的轉送，`cm-client` 的 `watch_chat` 開啟。參數 `{chat, epoch?, after?, viewer: {window, place: "tab"|"preview"}}`，不接受其他欄位：

- `after`：檢視者已經有的最後一個 `seq`。`epoch` 和 daemon 現在的相同、而且 `after` 之後的事件還留著時，先給這些事件；否則給快照。沒開著的對話給 `isLive: false` 的快照（紀錄的最後一頁）。
- 不認得的對話回 `not_found`；只在 Linux、帳號沒開時回 `instance_not_running`。

成功時回 `{"id":1,"result":{"viewer":"main:tab"}}`。daemon → 用戶端（每則一個 CONTROL 框架，沒有 DATA）：

```json
{"opened":{"kind":"snapshot","chat":{…},"epoch":"…","next":42,"…":"…"}}   第一則：快照
{"opened":{"kind":"events","events":[…],"next":42,"hasLater":false}}        或：after 之後的事件
{"events":{"chat":{…},"epoch":"…","events":[…],"next":43}}                  約每 100 ms 一批
{"desktop":{"chat":{…},"org":{…},"tasks":[…],"…":"…"}}                     只有桌面顯示的狀態，整份
{"appRequest":{"id":"…","kind":"sessions","input":{…},"isWithdrawn":false}} Claude 問 App 的
{"followed":{"chat":{…}}}                                                    /clear：同一個 claude 接著當另一段對話
{"lagged":{"next":57}}                                                       落後太多，之後關閉
{"error":{…}}                                                                失敗，之後關閉
```

- 事件依 `seq` 連號；每段對話、每個 `epoch` 從 1 起算，daemon 重新啟動或 log 重建時換 `epoch`。`hasLater` 為真時其餘的事件接著以 `events` 送來，不必重開。一批太大時只給 `next`（`events` 空），用 `after` 重開補齊。
- 重複無害：`itemChanged` 帶整個項目；`textAppended` 只套用比手上新的 `seq`。
- `followed` 之後在同一條串流接著送接班對話的 `opened`（快照），登記不中斷；舊對話晚到的批次可以略過。
- `desktop` 變了才送，每秒最多 4 次；開啟後先送一次。`appRequest` 開啟時把還沒回答的全部送一次。
- 用戶端 → daemon 只有 `{"close":{}}`（或直接斷線）。指令走請求連線的 `chat.command`，帶 `ChatWatching.viewer`。
- 背壓：daemon 每位檢視者一個佇列，落後超過 4 MiB 時送 `lagged` 並關閉。
- `cm-client` 的 `watch_chat` 自己處理重開：收到 `lagged`、一批跳號或換了 `epoch` 時，先離開再以 `epoch` 與最後的 `seq`（換了 `epoch` 時都不帶）重開，呼叫端只看到新的 `opened`；`followed` 給 `Followed {previous, chat}`，之後重開都用接班的對話。連續重開超過 5 次都沒收到事件時以 `busy` 結束。
- App 的視窗經殼的 `chat_watch_open` 開啟（`docs/desktop.md`「對話的檢視者」）：一條串流一條 `cm-client` 連線，殼填 `viewer.window`；介面處理不及時殼就停止讀取，壓力傳回這裡的佇列，由 `lagged` 接手。

### `logs.tail`

- 參數 `{lines, follow}`，`lines` 上限 10000。
- 回應 `{}` 後，以 DATA 框架送出最新 log 檔的最後幾行。
- 不跟隨時送 `{"exit":{"code":0}}` 後關閉；跟隨時持續送出新的 log。daemon 停止前會先送 `notice`（`daemon_stopping`）與 `exit`。

### `ssh.connect`

把用戶端與帳號 Linux 裡 SSH 伺服器（只聽 `127.0.0.1:22`）之間的位元組原樣轉送；使用者 SSH 設定裡的 `ProxyCommand`（`cm ssh-proxy <帳號 UUID>`）就是它的用戶端。位元組走帳號既有的管理連線（和服務連接埠相同的 direct-tcpip 通道，見 `docs/service-ports.md`），不開任何本機連接埠。

- 參數 `{instance}`，不接受其他欄位。依序檢查，失敗時以一般錯誤回應並關閉連線：

  | 錯誤碼 | 情況 |
  |---|---|
  | `not_found`（`reference`） | 沒有這個帳號 |
  | `busy` | 連線太多：每個帳號最多同時 16 條，全部帳號合計 64 條 |
  | `ssh_access_disabled` | 這個帳號沒有開啟本機 SSH 連線（每次連線都問資料庫），或正在關閉 |
  | `instance_not_running`（`account`） | 帳號沒在執行。**不會啟動帳號** |
  | `guest_unreachable`（`account`） | Linux 裡的 SSH 伺服器 5 秒內沒有接受連線 |

- 成功時回 `{"id":1,"result":{}}`，之後雙向都是 DATA 框架。daemon → 用戶端的最後一則訊息，之後關閉連線：

  ```json
  {"exit":{"code":0}}                 Linux 那一端關閉了連線（SSH 工作階段正常結束）
  {"error":{"code":"instance_not_running", "...": "..."}}   帳號停止了（包括閒置停止與背景服務停止）
  {"error":{"code":"ssh_access_disabled", "...": "..."}}    連線中途被 ssh.disable 關閉
  {"error":{"code":"guest_unreachable", "...": "..."}}      和 Linux 的連線中斷
  ```

- 用戶端 → daemon：DATA 框架是輸入；`{"eof":{}}` 表示輸入結束（Linux 那一端看到 EOF，仍可繼續回應）；`{"close":{}}` 或直接斷線表示離開，Linux 裡的連線隨之關閉。`resize`、`signal`、`pasteImage` 沒有意義，一律忽略。
- **不算使用中**：這條串流不會讓帳號保持執行，帳號照常閒置停止，串流隨之結束（服務連接埠的連線則算使用中）。
- 背壓同 `terminal.attach`：任一方處理不及時就停止讀取。Linux 送來的資料每個框架最多 32 KiB。
- log 只記帳號 id 與兩個方向的位元組數，不記內容。

### `desktop.open`

帳號 Linux 裡 Anthropic 官方的 Linux 版 Claude Desktop，或 `app: "chrome"` 時的 Google Chrome（設計與兩端的格式見 `docs/claude-desktop.md`）。以下的指令與安裝說明以 Claude Desktop 為準；Chrome 執行 `/usr/local/libexec/cm/cm-chrome-session`，同樣先在 stdin 第一行收到帳號的鑰匙圈密碼（同一把，下方「鑰匙圈密碼」），缺少時先安裝，開啟時從不找新版（每天的更新在背景，`docs/browser.md`）；`desktopInstalling` 同樣回報下載進度，`desktopOpenUri` 帶的是要開的 http(s) 網頁，或 daemon 為共用資料夾裡的檔案組的 `file://` 網址（`browser.openFile`），殼轉成 `ToGuest` 的 `open_page`。`desktopOpenUri` 的 `fromGuest: true`（沒有時省略）表示是 Linux 裡的程式要開的，不是使用者：殼不得因此帶出 App 或讓視窗取得焦點。Claude Desktop 的串流也會收到帶 `fromGuest` 的 `claude://`（Linux 裡的程式或 Chrome 交回的登入，見 `docs/claude-desktop.md`〈Google／公司帳號登入的回程〉），殼照樣轉給 Claude Desktop，但不帶到前面，另用一組額度；不帶 `fromGuest` 的 `claude://resume?session=…` 是使用者要在 Claude Desktop 繼續的對話（`conversations.continueInDesktop`），殼把它帶到前面，第一個視窗還沒出現時先留著。daemon 開機、需要時安裝，再開一條 exec channel 執行 `/usr/local/libexec/cm/cm-desktop-session`，之後把顯示程式的位元組（`cm-desktop-wire`）原樣轉送，不解析。

- 參數 `{instance, app?}`，不接受其他欄位。`app` 是 `claude`（沒給時；開 Claude Desktop 的要求不寫這個鍵，舊版 daemon 照樣收）或 `chrome`（帳號 Linux 裡的 Google Chrome，帳號的瀏覽器；macOS 與 Windows）。依序檢查，失敗時以一般錯誤回應並關閉連線：

  | 錯誤碼 | 情況 |
  |---|---|
  | `not_found`（`reference`） | 沒有這個帳號 |
  | `busy`（`account`） | 這個帳號的 Claude Desktop 已經開著或正在開啟：每個帳號同時只有一條。App 改把已開的視窗帶到前面 |
  | `auth_required`、`update_required` 等 | 帳號沒在執行、而這台電腦目前不能啟動帳號（同 `instance.start`） |

- 成功時回 `{"id":1,"result":{}}`。daemon → 用戶端：

  ```json
  {"progress":{"phase":"startingLinux"}}              帳號仍在開機（每換一個階段一則）
  {"desktopInstalling":{"received":5242880,"total":190000000}}   正在安裝或更新 Claude Desktop；total 在 apt 算出下載大小後才有
  {"ready":{}}                                        Claude Desktop 已啟動，之後是 DATA 框架
  {"desktopOpenUri":{"url":"claude://…","fromGuest":true}}   Linux 裡的程式交回 Claude Desktop 的連結（帳號的 Chrome 交回的 Google／公司帳號登入也是）；殼轉成 ToGuest 的 open_uri，不帶到前面；每分鐘最多 5 個，同一個連結 10 秒內只送一次
  DATA 框架                                            顯示程式的 stdout（ToHost 訊息），每個框架最多 32 KiB
  {"exit":{"code":0}}                                 Claude Desktop 的工作階段自己結束了
  {"error":{…}}                                       失敗，之後關閉連線
  ```

  `ready` 之前的 `error`：`desktop_keyring_failed`（這台電腦的鑰匙圈讀不到或存不進鑰匙圈密碼，在開機之前就檢查）、`vm_start_failed` 等開機錯誤、`desktop_unsupported`（`account`、`architecture`）、`desktop_install_failed`（`account`；`reason` 為 `signing_key` 時套件庫的金鑰不是釘選的那一把，為 `download` 時下載一直失敗或停滯）、`instance_not_running`（`account`，帳號中途停止）、`guest_unreachable`。之後帳號停止或 daemon 關閉時以 `instance_not_running` 結束；Linux 的顯示程式 30 秒都沒收下任何等著它的輸入，或等著的輸入超過 8 MiB 時，以 `guest_unreachable`（`account`）結束。

- 用戶端 → daemon：DATA 框架是 `ToGuest` 訊息；`{"eof":{}}` 表示輸入結束；`{"close":{}}`、`{"detach":{}}` 或直接斷線表示離開，channel 隨之關閉，Linux 裡的顯示程式結束 Claude Desktop。`resize`、`signal`、`pasteImage` 一律忽略。`ready` 之前送來的 DATA（上限 1 MiB）在 Claude Desktop 啟動後依序送出。
- 安裝（`cm-instance` 的 `desktop` 模組，root script，經帳號的代理）：等 apt 自己的工作與帳號的首次佈建結束（`apt-get update` 不等清單鎖）；缺 `curl`／`gpg`／憑證時先裝 `curl gnupg ca-certificates`；下載 `https://downloads.claude.ai/claude-desktop/key.asc`，只有唯一一把主金鑰、指紋是 `31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE` 才放進 `/usr/share/keyrings/claude-desktop-archive-keyring.asc` 並寫入 `/etc/apt/sources.list.d/claude-desktop.list`；`apt-get install -y --no-install-recommends libglib2.0-bin gnome-keyring dbus-user-session xdg-desktop-portal-gtk fonts-noto-cjk claude-desktop`；最後放上顯示程式（從 stdin 收、在 Linux 裡驗 sha256）與啟動腳本，寫 `/var/lib/cm/desktop/state`（兩個檔案的 sha256 與這次檢查的時間）。進度與停滯同 Claude Code 的安裝（`docs/instance.md`〈安裝 Claude Code〉）：只在下載階段判斷停滯，停滯或下載失敗就結束這次、等一下再試（apt 會接著用已下載的部分），最多 4 次、合計 2 小時。同一個帳號同時只跑一次安裝：之後來的請求等它並看到它的進度；用戶端離開不會中斷安裝。
- 更新：Linux 的 apt 計時器關著，所以由這裡負責。已安裝、但上次檢查超過 24 小時時，開啟前只向 Claude Desktop 的套件庫 `apt-get update`，再 `apt-get install --only-upgrade claude-desktop`；有東西要下載時才送 `desktopInstalling`。更新失敗只記警告，照舊開啟已安裝的版本，下次開啟再試（最多 30 分鐘）。daemon 帶的顯示程式與 Linux 裡的不同（App 更新後）時只換這兩個檔案，不經網路。
- 鑰匙圈密碼：Claude Desktop 與 Google Chrome 共用（鑰匙圈裡有 Claude Desktop 的登入，也有 Chrome 的 Cookie 與密碼的金鑰）。每個帳號 32 個隨機 bytes（64 個十六進位字元），第一次開啟其中一個時產生，存在這台電腦的鑰匙圈（`desktop:<帳號 id>`）；只以 stdin 的第一行交給 Linux，不經 argv、環境變數或 log。存著的值不是 64 個十六進位字元時回 `desktop_keyring_failed`，不會換新的（換了就打不開 Linux 裡保存的登入與 Chrome 加密的資料）。刪除帳號與 `system.reset` 會刪掉它。帳號副本帶著它，匯入時存在新帳號 id 底下（`crates/cm-daemon/src/account_archive/README.md`〈Claude Desktop sign-in〉）。
- **算使用中**：開機、安裝與工作階段期間帳號不會閒置停止。
- 背壓：Linux 的輸出照用戶端的速度送。用戶端的框架一律持續讀取，所以 Linux 不收輸入時 `close` 也立刻生效；還沒交給 Linux 的輸入排在有上限的佇列裡（見上一條）。顯示程式的 stderr 只以 debug 等級記進 log（每行最多 200 字元、每個工作階段最多 200 行），stdout 從不記錄。log 只記帳號 id 與兩個方向的位元組數。
- Mac 上以 `--buttons hidden` 啟動（紅綠燈代替 Linux 版自己的視窗按鈕），Windows 上以 `--buttons default`。

### `plugin.linkedWindow`

參數 `{"id": "5f0c8a52…"}`（32 個十六進位字）。外接視窗的程式用它接手一個視窗，之後這條連線開著就代表視窗開著。

- 結果是 `LinkedWindow`：`{endpoint, serverPid, plugin, name, icon, title, bannerLabel, appearance, language}`。`endpoint` 是 `cm_platform::ipc::connect` 收的路徑，`serverPid` 是唯一可以在那裡回應的程序（插件程式），`appearance` 與 `language` 是這台電腦的設定。
- 只給 App 自己的主程式（核對方法和 App 核對 daemon 程式的一樣），而且每個 `id` 只給第一個來拿的。id 不認得、已經被拿走、或來的不是 App：一律 `not_found`。
- 用戶端 → daemon 只有 `{"close":{}}`：使用者關掉了視窗。沒有說就斷線，當成視窗不見了。
- daemon 要關掉視窗時直接斷線。

### `sshServer.terminal`

App 的 SSH 終端：在登記的伺服器開一個 PTY 登入 shell。參數 `{server, tty: {cols, rows}}`。連線取自該伺服器的連線池（沒有就開新的），主機金鑰必須已信任。

- 失敗時以一般錯誤回應並關閉連線：`not_found`、`ssh_host_key_unknown`、`ssh_host_key_changed`、`ssh_auth_failed`、`ssh_connect_failed`。
- 成功時回 `{}`，之後雙向都是 DATA 框架；`resize`、`eof`、`close` 同 `terminal.attach`，`signal` 與 `pasteImage` 忽略。shell 結束時送 `{"exit":{"code":n}}`，連線中斷時送 `error`。
- 伺服器被修改或移除時，終端以 `not_found` 或 `ssh_connect_failed` 結束。log 只記伺服器 id 與位元組數。

## 錯誤

```json
{"code":"name_taken","message":"the name \"Work\" is already in use","params":{"name":"Work"}}
```

- `code`：封閉的 snake_case 列舉，已發布的代碼永不改名。
- `message`：英文，只給 log 與除錯用。
- `params`：字串對字串，用來填入訊息範本。
- 使用者看到的文字來自 `crates/cm-proto/locales/errors.{en,zh-TW,zh-CN,ja}.json`：每個代碼有 `title`（發生什麼事）與 `hint`（怎麼處理），以 ICU 形式的 `{param}` 填入參數。測試會確認每種語言都有每個代碼，且參數名稱一致。
- `disconnected` 只由用戶端產生，表示和 daemon 的連線中斷。
- 終端機指令與共用資料夾相關錯誤的參數：

  | 錯誤碼 | 參數 |
  |---|---|
  | `shortcut_conflict` | `command`（第一個衝突的名稱）、`path`、`commands`（所有衝突的名稱） |
  | `shortcut_dir_not_writable` | `dir` |
  | `shortcut_dir_not_on_path` | `dir`、`shell` |
  | `shell_config_not_writable` | `file`、`dir` |
  | `folder_inside_shared` | `path`、`folder`（外層的共用資料夾）、`accounts`（還不能存取的帳號指令） |
  | `folder_contains_shared` | `path`、`folders`（會被取代的資料夾）、`count` |
  | `folder_replaces_linux` | 只有 Mac：`path`、`linux_path`（會被蓋住的 Linux 資料夾，例如 `/usr`、`/`、`/mnt/cm`） |
  | `workspace_overlaps_shared` | `path`（帳號自己的資料夾）、`folder`（重疊的共用資料夾，多個時以 `, ` 分隔）、`account`（帳號指令） |
  | `folder_unresponsive` | `path`：存放共用資料夾的磁碟（例如失去回應的網路卷宗）5 秒內沒有回應 |
  | `disk_missing` | `account`（帳號指令）、`path`（位置的專用資料夾）、`reason`（見「帳號磁碟的位置」）；系統有給錯誤時另有 `code` |
  | `disk_location_unusable` | `path`、`reason`；有些原因另有 `account`（帳號指令）、`file_system`、`needed`、`available`、`code`（見「帳號磁碟的位置」） |
  | `exit_ip_unavailable` | `proxy`、`detail` |
  | `proxy_in_use` | `proxy`，和用到它的其中一種（名稱以 `, ` 分隔）：`accounts`（帳號指令）、`servers`（SSH 伺服器）、`proxies`（先經過它的代理伺服器） |
  | `proxy_front_unreachable` | `proxy`；`front`：連不上的前置的名稱，沒有時是和 `proxy` 一起貼上的前置節點 |
  | `proxy_exit_unreachable` | `proxy`；`front`：緊鄰它、連得上的前置，沒有時同上 |
  | `proxy_exit_no_internet` | `proxy` |
  | `proxy_location_unknown` | `proxy` |
  | `timezone_not_set` | `account` |
  | `proxy_front_invalid` | `proxy`：路線不合的那一台；`reason`：`loop`（繞回自己）、`too_many`（前面超過 `limit` 個代理伺服器）、`servers`（整條路線超過 `limit` 台伺服器）、`udp`（這台電腦用 UDP 連它）、`export_size`（和前置合在一起放不進帳號匯出檔），見 [proxies.md](proxies.md)〈不能選的情況〉 |
  | `proxy_link_invalid` | `proxy`：已存的代理才有，是它的名稱；`reason`：`forbidden_setting`（有不能用的設定，`setting` 是它的名稱，例如 `domainStrategy`）、`environment_value`（有值用 `env:` 讀環境變數，`setting` 是那個設定的名稱，例如 `address`）、`forbidden_mask`（`finalmask` 裡有不能用的混淆，`setting` 是它的 `type`，例如 `realm`）、`repeated_setting`（同一個設定寫了兩次，只差大小寫）、`skips_verification`（要求不驗證憑證 `allowInsecure`，Xray-core 已不支援）、`front_missing`（貼上的內容裡沒有 `dialerProxy` 指的 `tag`）、`same_tag`（兩段的 `tag` 一樣）、`front_loop`（幾段互相經過）、`several_proxies`（幾段連不成一條線）、`credentials`（SOCKS5 的使用者名稱和密碼不完整、太長，或沒有寫在 Xray-core 會讀的 `user`、`pass`）、`one_server`（和前置節點一起貼上時，有一段 SOCKS5 寫了不只一台伺服器或一組帳密）、`front_unclear`（已存的 SOCKS5，記錄和鑰匙圈對「有沒有前置節點」說法不一，見 [proxies.md](proxies.md)〈絕不繞過前置節點〉；或先經過的代理伺服器不見了），其他原因沒有 |
  | `backup_file_exists` | `path` |
  | `backup_password_too_short` | `min` |
  | `backup_unsupported_version` | `version` |
  | `guard_file_changed` | `path`、`saved` |
  | `guard_not_restorable` | `id`、`state` |
  | `instructions_changed` | `path` |
  | `instructions_unsupported` | `path`、`reason`（`link`、`special`、`text`、`folder`、`owner`） |
  | `instructions_too_large` | `path`、`limit`（例如 `256 KB`） |
  | `virtualization_unavailable` | 只有 Windows：`reason`（`feature_off`、`restart_pending`、`not_running`、`unknown`、`runtime_verification_failed`、`runtime_failed`，見 `docs/windows/BUILD.md`） |
  | `vm_start_failed` | `account`、`detail`；Windows 上公司政策擋下 Linux 的輔助帳號時另有 `reason`（`windows_helper_account`、`windows_helper_logon`、`windows_helper_conflict`，見 `docs/security.md`〈2026-11-19 Windows：公司帳號使用者的 Linux 輔助帳號〉）。帳號的磁碟在別的位置時還可能是 `windows_disk_location_refused`（那個位置不再安全，或不是原來的資料夾）、`windows_drives_hidden`（和 `disk_location_unusable` 的 `drives_hidden` 同一個原因）或 `windows_runtime_service_outdated`（執行環境服務是舊的，要重新安裝）。帳號檔案或安裝資料夾的路徑裡，有這台電腦「非 Unicode 程式的語言」沒有的字時是 `windows_disk_path_characters`、`windows_install_path_characters`。都見同一份文件的〈2026-12-22 Windows：Linux 磁碟放在別的磁碟上〉 |
  | `disk_move_failed` | `account`、`path`（要去的位置）；帳號還在原位置。`reason`：`mismatch`（複本和原來的不同）、`target_lost`（要去的磁碟不見了）、`target_full`（要去的磁碟滿了）、`copy`（其他讀寫失敗，另有 `detail`） |
  | `disk_move_in_progress` | `account` |
  | `phone_limit_reached` | `limit`（每台電腦最多幾支手機） |
  | `chat_limit_reached` | `limit`（使用者的對話同時最多進行幾個；已結束的不算） |
  | `provider_missing` | `provider`（`Claude` 或 `Codex`） |
  | `codex_not_installed`、`codex_server_failed` | `account`、`detail`（英文；或 Codex 的服務最後說的話）；沒能打開對話，而在聽的不是 App 裝的那一版時，另有 `version`（那一版） |
  | `codex_settings_broken` | `account`、`reason`（Codex 的原話）；兩份設定把同一個 MCP 伺服器寫成兩種連法時另有 `server`（它的名字） |
  | `codex_not_removed`、`claude_not_removed` | `account`、`detail`（移除腳本自己的一句英文，不含檔名）；`reason: linked`：要一起刪掉的資料夾（`~/.codex`；`~/.claude` 或 Claude 桌面版自己的）連到別的資料夾，或裡面掛著別的資料夾，什麼都沒有動 |
  | `worktree_failed` | `reason`：`no_git`（沒有裝 git）、`not_repository`、`no_commits`（還沒有任何 commit）、`name`（名稱不能用）、`gone`（要打開的已經不在）、`taken`（同名的資料夾裡已經有東西，或另一段對話正在建它）、`branch`（同名的分支有別處沒有的 commit，或正在別的地方使用）、`slow`（git 太久沒做完）、`failed`（其他原因）；git 有話說時另有 `detail`（它的一行原話） |
  | `keychain_failed`（代理伺服器） | `reason: not_stored`：鑰匙圈有回應，但這台電腦上沒有存著它的連結或帳密（例如設定是從另一台電腦搬來的，或那一項被刪掉了）。再試也一樣，要重新填一次；`proxy`：它的名稱，隱藏的代理不帶。鑰匙圈讀不出來時沒有 `reason` |
  | `keychain_failed`、`keychain_denied`（`remote.*`） | `reason: phone_pairings`：手機的配對，不是代理密碼 |
  | `invalid_name`（`remote.phoneSet`） | `reason`：`empty`、`too_long`、`invalid_characters` |
  | `rate_limited` | `retryAfter`（秒） |
  | `invalid_request`（`sharePage.*`） | `reason`：`locked`（員工停用的頁面）；`field`：`expiresAt`（期限不在未來或超過 10 年） |
  | `email_code_invalid` | `attemptsLeft`（伺服器有給時） |
  | `update_required` | `minimumVersion` |
  | `feedback_too_large` | `size`、`limit`（例如 `25 MB`；伺服器拒絕時 `size` 是 `> 25 MB`） |
  | `update_failed` | `detail` |
  | `update_location_read_only` | `path`（App 在磁碟上的位置，被 translocate 時是原位置）、`applications`（移到「應用程式」資料夾會放的位置，只在能移過去時） |
  | `app_move_failed` | `detail`（英文一行）、`path` |
  | `ssh_config_not_writable` | `file`：無法安全修改的檔案或資料夾，家目錄裡的寫成 `~/…`（例如 `~/.ssh/config`） |
  | `ssh_alias_conflict` | `alias`（例如 `claude1`） |
  | `ssh_host_key_unknown` | `fingerprint`（`SHA256:…`）、`server`（伺服器名稱，跳板時是那一台） |
  | `ssh_host_key_changed` | `fingerprint`、`expected`、`server` |
  | `ssh_auth_failed` | `user`、`server` |
  | `ssh_connect_failed` | `host`、`detail`（英文一行） |
  | `ssh_key_invalid` | `detail` |
  | `ssh_key_install_failed` | `detail` |
  | `ssh_server_in_use` | `name`（經它跳板的伺服器） |
  | `conversation_in_use` | `place`（`thisComputer`、`account`、`linux`；和 Codex 的對話另有 `terminal`：終端機裡的 `codex exec` 正在跑它，等它跑完；接續對話時另有 `daemon`、`app`、`desktop`、`openInDesktop`）、`name`（`account` 時的帳號名稱）、`instance`（`openInDesktop` 時開著它的帳號）、`unsure`（`true`：那個帳號的 Linux 一時問不出來） |
  | `conflict` | `revision`（host 現在的 `revision`） |
  | `ssh_server_name_invalid` | `name`、`reason`（`empty`、`too_long`、`characters`） |
  | `desktop_install_failed` | `account`；`reason`：`signing_key`（套件庫的金鑰不是釘選的那一把）、`download`（下載一直失敗或停滯），其他失敗沒有 `reason` |
  | `desktop_unsupported` | `account`、`architecture`（Linux 的 dpkg 架構，例如 `armhf`） |
  | `voice_not_configured` | `part`（`asr`、`llm`）、`field`（`key`、`model`、`address`） |
  | `voice_auth_failed`、`voice_quota_exceeded`、`voice_timeout` | `part` |
  | `voice_unreachable` | `part`、`host`、`detail`（`connect`、`request`、`send`、`connection lost` 等，不含網址） |
  | `voice_service_failed` | `part`、`code`（服務自己的錯誤碼或 HTTP 狀態）、`detail`（服務的訊息，最多 160 字、去掉金鑰） |
  | `voice_models_unsupported` | `part`（`llm`） |
  | `voice_resource_not_granted` | `part`（`asr`）、`resource`（辨識的資源 ID） |

  終端機指令錯誤的路徑在家目錄裡時寫成 `~/…`；共用資料夾錯誤的路徑是標準路徑。

代碼：`invalid_request`、`not_found`、`busy`、`internal`、`cancelled`、`disconnected`、`incompatible_version`、`invalid_name`、`name_taken`、`invalid_host`、`invalid_port`、`invalid_resources`、`invalid_timezone`、`invalid_locale`、`invalid_claude_version`、`claude_version_too_old`、`confirmation_mismatch`、`proxy_unreachable`、`proxy_auth_failed`、`proxy_rejected`、`proxy_timeout`、`proxy_in_use`、`proxy_not_set`、`proxy_link_invalid`、`proxy_core_failed`、`proxy_front_unreachable`、`proxy_exit_unreachable`、`proxy_exit_no_internet`、`proxy_front_invalid`、`proxy_location_unknown`、`virtualization_unavailable`、`vm_start_failed`、`vm_crashed`、`guest_unreachable`、`timezone_not_set`、`not_enough_disk`、`disk_missing`、`disk_location_unusable`、`disk_move_failed`、`disk_move_in_progress`、`instance_not_running`、`claude_not_installed`、`claude_version_unavailable`、`claude_version_switch_failed`、`component_missing`、`download_failed`、`checksum_mismatch`、`folder_not_shared`、`folder_missing`、`folder_changed`、`folder_forbidden`、`folder_replaces_linux`、`folder_access_denied`、`not_a_directory`、`too_many_folders`、`folder_inside_shared`、`folder_contains_shared`、`workspace_overlaps_shared`、`shortcut_conflict`、`shortcut_dir_not_on_path`、`shortcut_dir_not_writable`、`shell_config_not_writable`、`keychain_denied`、`keychain_failed`、`login_expired`、`login_callback_failed`、`gui_unavailable`、`backup_wrong_password`、`backup_corrupt`、`backup_unsupported_version`、`backup_password_too_short`、`backup_file_exists`、`exit_ip_unavailable`、`folder_unresponsive`、`guard_file_changed`、`guard_not_restorable`、`instructions_changed`、`instructions_unsupported`、`instructions_too_large`、`auth_required`、`server_unreachable`、`proxy_managed`、`email_taken`、`email_not_registered`、`email_code_invalid`、`email_code_expired`、`rate_limited`、`turnstile_failed`、`user_banned`、`avatar_invalid`、`update_required`、`update_invalid`、`update_failed`、`update_location_read_only`、`app_move_failed`、`ssh_access_disabled`、`ssh_config_not_writable`、`ssh_alias_conflict`、`ssh_client_missing`、`ssh_host_key_unknown`、`ssh_host_key_changed`、`ssh_auth_failed`、`ssh_connect_failed`、`ssh_key_invalid`、`ssh_key_passphrase_required`、`ssh_key_install_failed`、`ssh_server_in_use`、`ssh_server_name_invalid`、`conversation_in_use`、`conflict`、`phone_limit_reached`、`desktop_install_failed`、`desktop_unsupported`、`desktop_keyring_failed`、`unavailable`、`store_closed`、`muted`、`store_suspended`、`plugin_unavailable`、`plugin_maintenance`、`plugin_not_installed`、`plugin_package_invalid`、`plugin_blocked`、`plugin_needs_newer_app`、`plugin_unsupported`、`plugin_start_failed`、`not_developer`、`developer_mode_off`、`presence_unavailable`、`folder_not_trusted`、`voice_not_configured`、`voice_auth_failed`、`voice_quota_exceeded`、`voice_unreachable`、`voice_timeout`、`voice_no_speech`、`voice_service_failed`、`voice_too_long`、`voice_models_unsupported`、`voice_resource_not_granted`、`chat_limit_reached`、`conversations_not_mounted`、`provider_missing`、`codex_not_installed`、`codex_server_failed`、`codex_signed_out`、`codex_settings_broken`、`codex_sign_in_timed_out`、`codex_device_code_off`、`codex_not_removed`、`claude_not_removed`、`codex_conversation_archived`、`codex_conversation_missing`、`worktree_failed`。

## 型別慣例

- JSON 欄位一律 camelCase；方法名稱為 `名詞.動詞`；錯誤碼為 snake_case。
- 時間戳記在線路上是 RFC 3339 字串（資料庫內則是 Unix 毫秒）。
- 線路型別不使用 u64（ts-rs 會產生 `bigint`）；數量與大小用 u32。例外是可能超過 4 GiB 的位元組數（`DiskUsage`、帳號磁碟的位置與搬移）、保管中工作階段的位置（`first`、`next`、`after`、`from`）與聊天的編號（`seq`、`order`、`next`、`after`）：u64 以 JSON 數字傳送，TypeScript 型別標成 `number`（2^53 以下精確）。
- 帳號狀態是帶 `kind` 的物件：`{"kind":"starting","phase":"checkingProxy"}`、`{"kind":"failed","error":{…}}`。
- 開啟 `cm-proto` 的 `ts` feature 後，可匯出 TypeScript 型別：

  ```sh
  TS_RS_EXPORT_DIR=/path/to/bindings cargo test -p cm-proto --features ts --test ts_export
  ```

## 用戶端連線流程（cm-client）

1. 連 socket；不存在或被拒絕時，從 `$CM_DAEMON_BIN`（預設為與目前程式同一資料夾的 `cm-daemon`；安裝好的 App 忽略這個變數）以 `cm-daemon run` 背景啟動 daemon。
2. 每 50 ms 重試，最多 10 秒；仍連不上的期間，每秒重新啟動一次（多出來的 daemon 會因為鎖而立刻結束）。
3. 握手；遇到 `mismatch`、`outdated` 或沒有回答時，依上方規則處理。
4. 啟動 daemon 時只傳遞必要的環境變數（`HOME`、`USER`、`LOGNAME`、`PATH`、`SHELL`、`TMPDIR`、`LANG`、`TZ`、`LC_*`、`CM_*`），避免把 shell 裡的金鑰帶進長駐程序。
