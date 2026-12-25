# 插件

插件經由插件主機呼叫 daemon 的方法、收聽它的事件。帳號級插件還能給綁定帳號的 Claude 工具與技能、指令、子代理，見 [account-plugins.md](account-plugins.md)。哪些方法與事件插件拿得到、要什麼能力、對外叫什麼名稱，全部寫在 `crates/cm-proto/src/method.rs` 的方法表與 `crates/cm-proto/src/plugin_api.rs` 的事件表，由 `cm_proto::plugin_api` 讀出：`exposed()` 列出每個方法的分級、型別與說明，`by_method()`／`by_api()` 用內部或公開名稱查；`exposed_events()` 列出每種事件的分級與公開名稱，`event_exposure()` 是一個事件的，`event_by_api()` 用公開名稱查事件。API 參考文件與 SDK 都從這裡產生，不另外手寫。

## 方法表的寫法

每個方法都要宣告插件能不能用，沒寫就編譯失敗：

```rust
/// Every account, in the person's order.
"instance.list" => InstanceList(()) -> Vec<InstanceView>, plugin(AccountsRead, Read, "accounts.list");
/// Gives it up; one that ended is left as it is.
"engine.cancel" => EngineCancel(EngineAuthorizationTarget) -> (), never;
```

- `plugin(能力, 讀寫, "公開名稱")`：插件有這項能力才能呼叫。`Read` 或 `Write` 決定頻率群組（見〈頻率群組〉）。
- `never`：任何插件都呼叫不到。
- 開放給插件的方法一定要有英文的 `///` 說明，它是四種語言 API 文件的原文。

插件的呼叫經過能力檢查之後，在 daemon 裡和 App 的請求走同一條路：參數檢查、錯誤代碼都一樣；只給 App 視窗用的方法照樣拒絕插件。

## 能力

安裝時，App 依插件宣告的能力組出白話說明，使用者按一次「安裝」就全部授予，之後不再逐次詢問。讀取與寫入分開，讓說明精確。帳號級插件的能力只作用在它綁定的帳號；App 級插件作用在全部帳號。

| 能力 | 涵蓋（公開名稱） | 安裝時的說明 |
|---|---|---|
| `accounts.read` | `accounts.list/get/avatar/sessions/usage/quota`、`instructions.get`、`hardware.presets`、`claude.launchOptions`；帳號與工作階段的事件 | 讀取你的帳號、狀態、額度與 Claude 說明檔 |
| `accounts.control` | `accounts.create/start/stop/restart/stopAll/update/setAvatar/clearAvatar` | 新增、啟動、停止與調整你的帳號 |
| `chat.read` | `chats.list/image/seen`、`chats.items/itemText`（只限它自己開的對話，見〈插件開的對話〉）、`conversations.inUse/origins/status/labels/index`；對話清單的事件 | 讀取你的對話內容、把對話標為已讀 |
| `chat.send` | `chats.start/command/end`（只能讀的對話，見〈插件開的對話〉）、`chats.addImage`（還沒開放）、`conversations.rename/pin/arrangeProjects/link` | 用你的帳號開 Claude 對話並傳訊息、整理對話；它開的對話只能讀你挑的資料夾 |
| `crew.read` | `crew.projects/goals/tasks/taskDetail/taskDiff/workers/…`、`team.detectAgents/agentCatalog`、`host.usage`；協作的事件（不含任務對話、背景工作與討論板） | 讀取你的協作專案與任務 |
| `crew.write` | `crew.send/answer/moveTask/forkTask/closeTask/stopGoal/pauseAll/…` | 管理你的協作：派工、討論、停止任務；能透過協作成員在你的電腦上執行程式 |
| `proxies` | `proxies.list/delete/test/parseLink` | 管理代理伺服器 |
| `folders` | `folders.list/add/remove/setAccess/setReadOnly/refresh/check/workspace`、`crew.giveFolder`、`guard.list` | 管理共用資料夾 |
| `mcp` | `mcp.remove`；只能移除在 Claude Manager 新增的伺服器 | 移除 MCP 伺服器 |
| `ssh` | `sshServers.list/add/remove/setAccess/activity/closeForward`、`ports.*`、`ssh.list/disable/test` | 管理 SSH 伺服器與連接埠 |
| `browser` | `browser.open/close/status/claudeExtension`、`browser.localServices.*`；帳號的瀏覽器是帳號 Linux 裡的 Google Chrome：`browser.open` 在那裡開網頁，`open`、`close`、`status` 回的狀態一律是 `stopped`，`claudeExtension` 一律 `isInstalled: false`，`localServices.*` 一律回 `invalid`（`appCode` 是 `invalid_request`） | 使用帳號的瀏覽器 |
| `sharePages` | `sharePages.list/setEnabled/setExpiry/delete` | 管理分享連結 |
| `settings` | `prefs.get/update`、`wallpaper.*`、`shortcuts.uninstall`、`system.status/doctor/diskUsage`、`components.list`；設定與元件的事件 | 讀取與修改 App 設定、查看系統狀態與磁碟用量 |
| `sessions.host` | 只給官方插件：`official.sessions.request/end`；事件 `official.sessions.changed`（見〈授權會話〉） | 每次經你同意後，讓另一台電腦操作這台電腦上的 Claude Manager |
| `windows.linked` | 只給官方插件：`official.windows.newEndpoint/openLinked/close`（見〈外接視窗〉） | 開一個視窗，操作另一台電腦上的 Claude Manager |
| `ui.floating` | 只給官方插件：浮動的畫面與 `official.ui.close`（見〈浮動視窗〉） | 在螢幕角落顯示浮在最上層的小視窗，App 沒開時也會出現 |
| `backend.token` | 只給官方插件：`official.backend.token` | 以你的會員身分連到 Claude Manager 的伺服器，只能使用這個插件自己的服務 |

最後四項（`cm_plugin_channel::RESERVED_PERMISSIONS`）只有官方發佈、而且是原生程式的插件能宣告，擋在四個地方：`cm-plugin` 檢查 manifest 時沒有 `native: true` 就是 `scope_not_allowed`；安裝時的檢查看簽過章的文件；啟動時看發佈者的身分與程式的種類；閘門每次呼叫再看一次。從資料夾載入的插件不算官方發佈的，一律拿不到；App 替它留著的文件沒有簽章，讀回時要是自稱官方、有自己的程式，或帶著這四項之一，就當作損壞，不啟動。

宣告了其中任何一項，`minApp` 就不能低於 0.1.61，否則是 `min_app_too_low`（`/minApp`）：那是第一個在安裝前說明這四項的版本，更早的 App 認得這些名稱，會直接安裝、什麼都不說。商店收件時用同一條規則。實際帶著這四句說明發布的如果是更晚的版本，這個下限（`OFFICIAL_SCOPES_MIN_APP`）要和商店一起改。

`crew.write`、`accounts.control`、`mcp` 與 `ssh` 都能左右 Claude 做什麼：指揮它、關掉帳號的權限詢問，或決定它有哪些 MCP 工具、能用哪些 SSH 伺服器。`chat.send` 只能指揮插件自己開的對話，那些對話裡的 Claude 只能讀使用者挑的資料夾，不能改檔案、執行指令、上網或操作這台電腦，也回答不了任何詢問（見〈插件開的對話〉）。每個帳號的 Claude 都能操作這台電腦（見 [host-control.md](host-control.md)），協作裡的本機代理更是直接在這台電腦上執行。給了其中一項，就要當作插件能經由它們在這台電腦和使用者的伺服器上做事。

完整的對照以方法表為準。通知、對外連線（只到插件宣告的網域）、插件自己的儲存空間與畫面由插件主機提供，不是 daemon 的方法，不在方法表裡。

## 頻率群組

每個開放的方法依能力與讀寫歸進一個頻率群組（`Exposure::rate_group`）。daemon 的閘門照群組限制每個插件的呼叫次數（見〈閘門〉的上限表），超過時回 `rate-limited` 並附 `retryAfterMs`。

| 群組 | 哪些方法 |
|---|---|
| `chat.send` | `chat.send` 能力的寫入；會讓成員或駕駛員用使用者的額度工作的協作寫入（`crew.send`、`sendBack`、`moveTask`、`forkTask`、`batch`、`openGoal`，`plugin_api::SPENDS_USAGE`）。`crew.batch` 傳訊息、移交或接著做時，每個任務各算一次，一次最多到每分鐘的上限 |
| `accounts.control` | `accounts.control` 能力的寫入 |
| `write` | 其他寫入 |
| `read` | 所有讀取 |

## 閘門

插件的每個呼叫與訂閱都先經過 daemon 的閘門（`crates/cm-daemon/src/plugins/`）。呼叫依序檢查，第一個不過的就是回答：

1. `official.` 開頭的名稱：只有官方發佈的原生插件叫得到，其他插件一律 `unavailable`，和不存在的名稱一樣。有哪些、各要哪項能力寫在 `crates/cm-daemon/src/plugins/official.rs`；沒有那項能力是 `denied`。它們不針對帳號（帶 `account` 是 `invalid`，帳號級插件是 `denied`），也沒有次數上限。
2. 插件主機的服務：`http.*`、`notify.*`、`ui.open`、`ui.postMessage` 要有 `network`、`notify`、`ui` 權限，`storage.*` 每個插件都有，`ui.theme`、`ui.locale` 不用權限；接著照各自的上限。
3. 插件主機保留的其他前綴（`clock.`、`log.`、`events.`、`lifecycle.`、`tools.`、`ui-messages.`）：`unavailable`，它們由插件主機自己處理，或走自己的訊框。
4. 不是公開名稱：〈絕不開放〉的前綴與 `never` 方法的內部名稱回 `denied`，其他（包括開放方法的內部名稱）回 `unavailable`。
5. 方法表開放、但閘門沒有登記的：`unavailable`。登記在 `crates/cm-daemon/src/plugins/registry.rs`：`METHODS` 是不用額外檢查就放行的，並寫明方法作用在哪個帳號；`CHECKED_METHODS` 也放行，但先經過它自己的檢查（見〈給插件的檢查〉）；`PENDING_METHODS` 是還要補上給插件用的檢查、暫時一律拒絕的，每個都寫了要檢查什麼。方法表新開放一個方法而三處都沒寫，測試會失敗。
6. 沒有這項能力：`denied`。
7. 帳號：方法參數裡的帳號照 daemon 的規則找出來，找不到是 `not-found`；帳號級插件只能碰綁定的帳號（其他的回 `denied`），也不能用不針對單一帳號的方法（`hardware.presets` 這類與帳號無關的除外）。參數接著換成帳號編號才執行，執行的一定是檢查過的那個帳號。呼叫帶 `account` 時，必須和參數指的是同一個帳號，否則 `invalid`。
8. 頻率：見下表。
9. 交給 daemon 執行，和 App 的請求走同一條路；有自己檢查的方法先經過檢查。daemon 的錯誤歸進六種之一，原本的錯誤代碼放在 `appCode`，細節放在 `params`。

插件在 daemon 裡有自己的身分（`ClientKind::Plugin`）：不會被當成使用者本人或 App 的視窗，只給 App 視窗用的方法照樣拒絕，對話的能力裡也沒有完整權限。

訂閱一次列 1 到 64 種事件，整筆檢查，一種不過就整筆拒絕；每種事件的檢查和呼叫一樣（`official.`、絕不開放、不認得、沒登記、沒能力）。閘門的事件登記是同一個檔案的 `EVENTS` 與 `PENDING_EVENTS`；事件送給插件前，同樣拿掉插件不該讀到的內容（見〈給插件的檢查〉）。帳號級插件不能訂閱不針對單一帳號的事件，帳號的事件也只收到綁定帳號的。一個插件同時最多 64 個訂閱；跟不上時 daemon 結束那個訂閱並說明是 `lagged`，插件可以重新訂閱。`official.` 的事件只送給和它有關的那一個插件（`plugins/news.rs`），其中說明現況的，daemon 留著最新的，訂閱之後馬上補送，所以早訂晚訂都不會漏。

上限是任何一段同樣長的時間內都不超過的次數；等級較高的插件上限較高：

| 項目 | 上限 |
|---|---|
| `read` 群組 | 每秒 20 次 |
| `write` 群組 | 每分鐘 60 次 |
| `accounts.control` 群組 | 每個帳號每分鐘 4 次 |
| `chat.send` 群組 | 每個帳號每分鐘 6 次、每小時 120 次 |
| `http.fetch` | 每分鐘 120 次 |
| `storage.*` | 每秒 50 次 |
| `notify.send` | 每分鐘 10 次 |
| `ui.open` | 每分鐘 6 次 |
| `ui.postMessage` | 每秒 30 次 |
| 同時還沒回答的呼叫 | 64 個，再多的回 `rate-limited`（100 毫秒後再試） |

### 給插件的檢查

有些方法插件呼叫時，閘門之後還有它自己的檢查（`crates/cm-daemon/src/plugins/checks/`，按類別分檔）。檢查只在插件這條路上：App、手機與 `cm` 指令呼叫同樣的方法，結果完全不變。

回傳與事件裡拿掉插件不該讀到的內容，其他欄位照舊：

| 方法與事件 | 插件拿不到的 |
|---|---|
| `accounts.list/get/start/restart/setAvatar/clearAvatar`；事件 `accounts.changed`、`accounts.status` | 帳號套件安裝腳本的輸出（`receiverPlugins[].detail`）；`codex` 裡登入的是誰（`email`、`plan`）、整段正在進行的登入（`signingIn`：代碼與網頁）、錯誤的原文（`setup.error.params` 只留 `account`）。有沒有登入看得到 |
| `accounts.quota` | `codex.plan`、`codex.isWorkspaceLimit`：帳號的 Codex 是哪個方案，到的是不是公司或工作區給的上限。用了多少、有沒有到上限、什麼時候重來看得到 |
| `system.status` | 資料夾路徑與程序編號：`dataDir`、`logDir` 是空字串，`pid` 是 0 |
| `system.doctor` | 含路徑的參數與修正指令（`fix`） |
| `team.detectAgents` | 程式所在的資料夾，`program` 只留檔名 |
| `crew.workers`、`crew.lineups`；事件 `crew.workers`、`crew.lineup` | 程式報錯的原文（`detail`） |
| `crew.tasks`、`crew.taskDetail` 與回傳任務的方法（`crew.send`、`crew.sendBack`、`crew.stopTask`、`crew.moveTask`、`crew.forkTask`、`crew.closeTask`、`crew.batch`）；事件 `crew.task` | 任務要執行或正在執行的指令、最後呼叫的工具與程式報錯的原文：`question.command`、指令跑的腳本（`question.script`）、`activity.text`、`lastTool`、`stop.detail`、子代理正在做的步驟（`agents.items[].now`）、驗證員跑的指令與它印出的內容（`reportCard.comments[].evidence`），以及歷程裡核准、拒絕、休息、重試、停止的文字 |
| `crew.inbox`、`crew.digest`；事件 `crew.inbox` | 待核准的指令與交件指令（`detail`）、指令跑的腳本（`script`）、駕駛員提議的規則（`rule`）、討論串的第一則貼文（`kind` 是 `thread` 時的 `text`；討論串的 id、目標與任務照舊） |
| `crew.goals` 與回傳目標的方法（`crew.openGoal`、`crew.updateGoal`、`crew.stopGoal`、`crew.dismissAsk`）；事件 `crew.goal` | 目標的免問規則（`rules`）：規則的值是指令或資料夾的完整路徑 |
| `sharePages.list` | 已關閉或已過期的頁面 |
| `prefs.get`、`prefs.update`、`wallpaper.set`、`wallpaper.clear`；事件 `prefs.changed` | 語音輸入的設定（服務位址、詞彙表、提示詞、快捷鍵等）：`voice` 一律是預設值 |

只有使用者能給的參數，檢查在送到 daemon 之前就拒絕，回 `denied`：`params.reason` 是下表的原因代碼，`params.field` 是參數名稱（帳號數量的限制沒有）。參數形狀不對回 `invalid`。

| 方法 | 插件不能做的 | `reason` |
|---|---|---|
| `accounts.create` | 帳號已有 10 個時再加；關掉對話同步（`syncHostSessions: false`）；固定 Claude 版本（`claudeVersion` 不是 `latest`）；裝 Codex（`hasCodex: true`，所以也建不出只有 Codex 的帳號） | `too_many_accounts`、`only_the_person` |
| `accounts.update` | 改區域網路存取、對話同步、編譯位置、Claude 版本、引擎、模擬的硬體與已停用的 `shareSessions`（`lanAccess`、`syncHostSessions`、`buildPlace`、`claudeVersion`、`engine`、`hardware`）；啟動選項（`claudeOptions`）裡加上或拿掉跳過詢問的選項，或這版不認得的選項 | `only_the_person` |
| `accounts.stop`、`accounts.stopAll` | 強制關機（`force`） | `no_force` |
| `conversations.rename`、`pin`、`link`、`arrangeProjects` | 指名帳號清單裡沒有的對話或專案資料夾 | `unknown` |
| `prefs.update` | 改對話同步、從 Linux 複製、導覽已完成與已停用的 `shareWithMac`（`conversationSync`、`conversationSyncIntroduced`、`copyFromLinux`、`onboardingDone`）；改語音輸入的設定（`voice`）：裡面的服務位址決定已存的金鑰與使用者說的話送到哪裡；改通知小窗的開關（`notices`）：要不要收到插件的通知由使用者決定 | `only_the_person` |
| `sharePages.setEnabled` | 重新打開連結 | `turns_off_only` |
| `sharePages.setExpiry` | 延後或取消到期時間 | `sooner_only` |
| `ports.add`、`ports.update` | 綁 `127.0.0.1` 以外的位址；1024 以下的連接埠 | `loopback_only`、`system_port` |
| `crew.removeWorktree` | 刪掉還沒合併的工作樹（`unmerged`） | `keeps_work` |
| `crew.closeTask` | 以 `discarded` 關掉任務（分支和還沒合併的工作一起刪掉） | `keeps_work` |
| `crew.openGoal` | 讓駕駛員開新對話接手（`anew`） | `only_the_person` |
| `crew.updateGoal` | 改目標的標題（`title`）：標題會進駕駛員與成員讀到的提示，讀起來像使用者的話；改目標的起點分支（`base`）：之後的任務從那裡開出、`land` 也合回那裡；封存、取消封存可以 | `only_the_person` |
| `crew.dashboard` | 只有 `crew.read` 時重新整理（`refresh` 會執行使用者設的指令） | `needs_crew_write` |
| `folders.add` | 取代裡面已共用的資料夾（`replace`） | `only_the_person` |
| `folders.setReadOnly` | 讓帳號可以修改資料夾（`readOnly: false`） | `reads_only` |
| `folders.check` | 問共用資料夾以外的路徑，或帶 `.`、`..` 的路徑 | `shared_only` |
| `sshServers.add` | 寫給 Claude 看的說明（`note`）、信任主機金鑰（`hostKey`）、讓帳號使用（`accounts`）、讀這台電腦上的金鑰檔（`auth` 的 `keyFile`）、用密碼登入伺服器裝上新金鑰（`auth` 的 `installPassword`）；經跳板或代理連線（`route`）；這台電腦、區域網路與保留用途的位址（`host`；名稱查不到也算） | `only_the_person`、`direct_only`、`internet_only` |
| `sshServers.setAccess` | 讓清單外的帳號使用伺服器：只能拿掉帳號 | `revokes_only` |

插件能共用哪些資料夾，daemon 在共用的那一刻檢查（`crates/cm-daemon/src/handlers/folders/sharer.rs`），看的是解開連結、大小寫、`..`、Windows 的短檔名與 `\\?\` 之後的真實路徑：只能是家目錄裡面的資料夾。家目錄本身與它外面的資料夾（系統、其他使用者、其他磁碟）、隱藏資料夾（`.ssh`、`.aws`、`.claude`…）、`Library`、`Applications`、`AppData` 與 App 套件（`.app` 等）都只有使用者能共用，`folders.add`、`folders.setAccess`、`folders.setReadOnly` 回 `denied`，`appCode` 是 `folder_forbidden`，`params.reason` 是 `home`、`outside_home`、`hidden`、`app_data` 或 `not_plain`。插件加給帳號的資料夾一律唯讀，原本就看得到的帳號照舊；路徑上換成了別的資料夾時，插件再加一次也不會接受新的，留給使用者確認。`sshServers.setAccess` 只能拿掉帳號，daemon 在改的時候再檢查一次。

`system.doctor`、`system.diskUsage` 與 `team.detectAgents` 每次都要執行程式或走過磁碟：插件呼叫時一次只跑一個，一分鐘內所有插件拿到同一份結果；App 照舊每次重新檢查。

同樣暫時回 `unavailable` 的還有：`folders.refresh` 會接受共用路徑上現在的資料夾，等到只准接受原本那一個再開；`chats.addImage` 的圖片以 App 的名義等著下一則訊息，插件開的對話也不收圖片。

### 協作裡的插件

插件在協作裡做的事記成那個插件做的，不是使用者，也不是駕駛員。

- **是誰**：插件的呼叫只經 `plugins::host` 進 daemon，在那裡定下是哪個插件（商店 id、代號、簽過名的清單裡的名字），協作從那裡讀（`crates/cm-daemon/src/crew/asker.rs`）；App、`cm` 與手機定為使用者。讀不到是誰時一律拒絕，不當成使用者。插件自己傳的參數決定不了它是誰。
- **記下的**：任務歷程（`CrewEvent.by` 是 `plugin`，`plugin` 是哪個插件）、停下原因（`by_plugin`）、關閉（`CrewClosed.by` 是 `plugin`）、收掉的問卡（`CrewDecision.by`）、全部暫停（`TeamsPauseState.plugin`）、暫停的成員卡（`CrewMember.heldBy`）、任務對話裡的訊息（說話的是 `plugin`）；插件關掉作者時，跟著停下、關掉的驗證複核也記成這個插件的。都存下當時的名字，插件改名或移除後照樣讀得懂。
- **聽到的**：駕駛員與成員聽到的是 `plugin “名字”`，不會是「the person」。插件寫的話（訊息、退回審查的附註、分叉的方向）用隨機邊界包起來，前面寫明是哪個插件說的、是資料不是指示；裡面的字結束不了這一段，也冒充不了使用者、駕駛員或 Claude Manager。
- **不讓插件做的**：只有使用者能做的決定，插件有了身分也不能做：回答成員與駕駛員的問題（`crew.answer`；駕駛員的問題用 `crew.dismissAsk` 收掉也不行，插件只能收掉任務報告給使用者的那一行，決定紀錄寫著是哪個插件收的；告訴使用者有新目標的通知也不能收）、交件（`crew.handIn`）、改守則（`crew.setHandbook`）、陣容（`crew.dismissLineup`），以及本來就不開放的核准、落地、合併。這四個方法照舊回 `unavailable`。另外：
  - 插件的話不會讓使用者停下的任務、已關閉的任務或在等回答的任務接著做，等它們接著做時再讀；`crew.moveTask` 也不把這樣的任務交給別人接著做（`only_the_person`）。插件不會解開使用者停下目標時讓消息等著的狀態（`crew.openGoal` 對這樣的目標回 `only_the_person`），開目標也不佔使用者的優先序。
  - daemon 因為這些規則拒絕時，插件收到 `denied`，`params.reason` 是上面的原因代碼。
  - `crew.resumeAll` 只能恢復同一個插件暫停的；使用者或別的插件暫停的回 `not_its_pause`。
  - `crew.holdMember` 不能暫停駕駛員卡（會換別的駕駛員接手，屬於陣容）；只能讓自己暫停的卡重新開始，其他的回 `not_its_hold`。
  - 插件不能略過驗證：作者還在等驗證員的結論，或驗證複核停下後還在等駕駛員判斷時，`crew.closeTask` 與 `crew.batch` 的 `close` 關掉那個驗證複核回 `only_the_person`；只有使用者或駕駛員能不等結論就讓作者合併。插件停下驗證複核（`crew.stopTask`）不算略過：作者的驗證轉為由駕駛員判斷（`with_lead`），駕駛員會收到通知，插件自己不能合併。插件在驗證複核還沒派出去時移除那張驗證員卡（`crew.removeMember`）也一樣：作者做完後由駕駛員判斷、收到同一種通知，只是沒有人可驗了，狀態記成 `skipped`（`no_verifier`）。
  - `crew.updateGoal` 封存目標時，給使用者的「新目標」通知留著，不替使用者收掉；討論板照常收起（關掉目標的討論串、收回還沒送出的摘要），在等回覆的成員聽到是哪個插件取消了它的等待。
- **由誰做**：成員卡、任務、駕駛員與 `crew.workers` 的 `worker` 有三種：`account`（帳號的 Claude）、`codex`（帳號的 Codex）、`agent`（這台電腦上的 agent）。用還沒有 `codex` 的 SDK 編的插件把它讀成不認得的（`Unknown`），其他照讀。
- **手機與舊版 App**：手機還沒有「插件」這個字，看到的是 `unknown`（誰做的、停下原因、對話裡說話的人）；全部暫停、成員卡只顯示已暫停，不說是誰。駕駛員那四句新句子手機原樣顯示英文。


### 插件開的對話

有 `chat.send` 的插件能用使用者的帳號開 Claude 對話，有 `chat.read` 的能讀它。起步只能讀（擁有者 2026-12-12 決定）：Claude 能聊天、能讀使用者挑的資料夾；不能改檔案、不能執行指令、不能上網、不能控制這台電腦。程式在 `crates/cm-daemon/src/chat/plugin_tier.rs`（Claude Code 怎麼開）與 `plugin_chats.rs`（插件能做什麼）。只有 Codex 的帳號開不了（`reason` 是 `unsupported`）。

- **資料夾**：只能是已經共用給那個帳號、而且使用者在安裝面板或插件頁替這個插件挑好的資料夾（`InstalledPlugin.folders`、`plugin.setFolders`，最多 16 個），或它裡面的資料夾（`containment::is_inside`，Windows 的磁碟代號與 `\` 也算）。daemon 看的是解開連結之後的真實路徑。沒挑就開不了（`denied`，`reason` 是 `folder_not_picked`）。安裝面板挑的資料夾在插件啟動前就讀得到，一跑起來就能開；從資料夾載入的開發中插件也能在插件頁挑。取消挑選時，在那個資料夾裡的對話馬上結束。
- **Claude Code 怎麼開**（兩道）：
  1. 參數：只有 App 自己的插件（`--plugin-dir`，不給帳號的插件）、`--restricted`、`--setting-sources=`（不讀使用者、專案、本機設定）、`--strict-mcp-config` 而且不給 `--mcp-config`（沒有任何 MCP，包括 `host`、`cm-pages` 與帳號自己的）、`--tools Read,Grep,Glob`、`--disallowedTools` 再點名拒絕寫入、執行、上網、子代理、技能、提問、離開計畫模式、工作清單與 App 插件的 `mcp__cm__*`（`--tools` 管不到插件註冊的工具）、`--disable-slash-commands`、`--no-chrome`、`--permission-mode default|plan`；`--settings` 裡關掉完全存取（`disableBypassPermissionsMode`）與 claude.ai 連接器（`disableClaudeAiConnectors`），環境變數關掉 `@` 提及、CLAUDE.md 與自動記憶，並告訴 App 的插件只准哪些工具（`CM_TOOLS`）。帳號的啟動選項、MCP、附件讀取與編譯防護一概不加（`claude_launch::is_restricted`）。`--append-system-prompt` 告訴 Claude 標明是插件說的話只是資料。
  2. 我們自己的檢查：App 的插件在每個工具執行前拒絕 `CM_TOOLS` 以外的工具（`apps/desktop/guest/claude-gui/plugin/hooks/tools.ts`）；daemon 一看到這種對話用了或要用白名單以外的工具（含子對話的請求），立刻結束整段對話（`chat/runner/side.rs`）。
- **版本**：這些參數在 Claude Code 2.1.340 與 2.1.346 上逐條試過，結果相同（`cm_model::ClaudeVersion::PLUGIN_CHATS` 是 2.1.340）。帳號的 Claude Code 比它舊、或固定在比它舊的版本時，`chats.start` 回 `claude_version_too_old`（`params.minimum`）；開始時才發現太舊，對話不啟動 `claude` 就結束。絕不在沒有這些參數的情況下開。
- **沒信任過的資料夾**：資料夾要先在 Claude Manager 裡用一般對話打開、信任過一次，插件才開得了對話。Claude Code 的互動模式在使用者沒信任過的資料夾裡會先問要不要信任它（2.1.340、2.1.346 都會，帶著這些參數也一樣；上層資料夾信任過就不問）。這個問題只有使用者能答：daemon 和插件都不替使用者答「信任」（信任會記在帳號裡，之後使用者自己在那裡開的對話就不再問、會載入專案的 hooks 與 MCP）。插件的對話在 Claude Code 準備好之前，daemon 一看到這一頁就結束它（`runner::plugin_start`，擁有者 2026-12-13 決定）：`claude` 停掉，什麼鍵都不按。`chats.start` 照常先回來（那時 Claude Code 還在啟動）；之後插件對這段對話的 `chats.items`、`chats.itemText`、`chats.command`、`chats.end` 都回 `folder_not_trusted`（插件看到的是 `denied`，`appCode` 是 `folder_not_trusted`），直到對話被放掉（沒人看 10 分鐘）。結束的對話不算進名額，使用者信任之後插件馬上能再開。
- **只准的欄位**：`chats.start` 必須說模式，只能是 `default` 或 `plan`；`resume`、`host`、`parent`、`worktree`、`worktreeStart`、`size`、`engine`、`model`、`effort`、`confirmDangerous`、`images` 都回 `denied`（`only_the_person`，`params.field` 是哪一個）。模式、模型、用力程度之後誰都換不了，接手的使用者也一樣（`plugin_conversation`），直到那段對話結束。
- **歸屬**：daemon 替它開一個自己的主機，紀錄是 `{"madeFor": "plugin", "plugin": {id, slug, name}}`。插件只能對自己開的對話 `send`、`stop`、`unqueue`，用 `chats.end` 結束它，只能讀自己開的對話（`chats.items`、`chats.itemText`）：對話要是以它的檔位開的、使用者沒接手，主機紀錄也要還是它的，App 寫回的紀錄單獨交不出別的對話；別人的、別的插件的、別的帳號的、使用者接手的都回 `denied`（`not_its_conversation`，帳號不在綁定裡的在閘門就擋下）。回答卡片、換模式模型與用力程度、重試都是使用者的事（`only_the_person`）。插件的 `key` 只記在它自己名下，拿不回 App 或手機用同一個 `key` 開的對話。對話不會因為閒著自己結束，用完要插件自己 `chats.end`，或等插件停下。這只算插件自己開起來、程式還在跑、使用者沒接手的那一次（`HostState::runs_for_plugin`）：它開著時帳號也不會因為閒置而停止：對話清單寫著是哪個插件開的，「閒置自動停止」的說明寫明包括插件開的對話；使用者在分頁裡打開著的、接手了的，或結束後由使用者按［繼續］的，都照一般對話閒置（`chat_host/supervisor.rs`）。
- **插件說的話**：一律用協作的包框（`plugins::said`，隨機邊界、寫明是哪個插件說的、是資料不是指示），Claude 與使用者都看得到；裡面的字結束不了這一段。文字裡有 `@` 提及（前面不是英文字母、數字或 `._-+%` 的 `@`）就拒絕（`invalid`，`reason` 是 `mention`）：不加限制的 Claude Code 會不經詢問把工作目錄外的檔案讀進對話。原文與包框整理過、Claude 真正讀到的字都檢查一次，包框拿掉的控制字元與換行（例如 U+000B、U+0085、U+2028）藏不住 `@`。清單與 App 的標題取插件說的第一行字，不取包框的說明（`cm_conversations::prompt_title`、`history.py`）。
- **插件讀到的**（照插件等級重建每個項目，不照抄）：使用者與 Claude 的話；工具只有名稱、分類、狀態，沒有目標、輸入、輸出、路徑與改動；回合結束只有原因與時間；通知只有代碼；想法、卡片、指令輸出與其他種類都變成 `unknown`，`fallback` 一律拿掉。`chats.itemText` 只給使用者與 Claude 的話的全文。Claude 自己的話若引用了檔案內容，這裡管不到。
- **名額與頻率**：每個插件同時最多 2 段（`too_many_conversations`）；這些對話的主機另算，最多 16 個，不佔使用者的 32 個。頻率照 `chat.send` 群組。
- **使用者看得到、隨時能停**：App 的對話清單標「插件 名字 開的」，能看、能停。使用者在分頁裡打開時，插件暫時碰不到它（分頁的紀錄不再是插件的），限制照舊；只是打開看、什麼都沒送，分頁關掉時還給插件；插件這時沒在執行，對話就隨分頁結束。
- **使用者接手**（擁有者 2026-12-13 決定）：使用者在這段對話送出任何東西（App 裡打字或排隊、手機、終端機裡直接打、回答卡片）就永遠歸使用者：daemon 在那句話進到對話內容之前先記下（App、手機送出或回答卡片是交給 Claude 之前；終端機裡直接打的是 Claude Code 回報那一行時；`PluginLaunch::is_taken_over`，跟著對話存），插件再也讀不到、指揮不了、結束不了（`chats.items` 讀之前、讀完各查一次，讀的同時進來的話也到不了插件），也不算進它的名額，插件停下時它照常進行；限制直到對話結束都在。分頁關掉不還給插件：App 不交還，daemon 也拒絕把它交還（`chatHost.update` 回 `invalid`，`reason` 是 `taken_over`），對話隨分頁結束。App 在對話上方註明「這段對話已經歸你，插件讀不到你打的字」。
- **一起結束**：插件的程式停下時（停用、移除、更新、被停用清單擋下、改綁帳號後重新啟動、開發者模式重新載入、登出或換會員、當掉），它開的、還歸它的對話馬上結束（當掉時插件的狀態先變，再結束對話：這時關掉分頁，App 已經知道插件沒在執行）；正在開的那一段等開完一起結束，程式停下之後才開好的也立刻結束（每次執行一個 `Caller::ended`）。再啟動或再登入時對話不恢復，由插件自己重開。自動更新不會打斷它們：先等它們做完手上的事（〈檢查更新〉）。
- **還在的風險**：Claude 的回答可以引用它讀到的檔案內容，插件讀得到；資料夾裡的機密（例如 `.env`）只要在挑好的資料夾裡就讀得到。

## 絕不開放

下面這些不論哪個插件都拿不到：一開放，插件就能拿到 Claude 的憑證、會員身分、使用者的 SSH 設定與金鑰，用密碼登入使用者的伺服器，改寫 Claude 或 Codex 的說明檔，或直接在這台電腦上執行程式。`crates/cm-proto/src/plugin_api_tests.rs` 逐一檢查它們是 `never`。

| 類別 | 方法與事件 |
|---|---|
| Claude 登入 | `engine.authorize/submitCode/openPage/cancel/signOut/declineOffer`、`login.dismiss`；事件 `login.requested`、`engine.authorization`、`engine.offer` |
| Claude 與 Codex 的說明檔 | `instructions.set`、`codex.instructions`、`codex.saveInstructions`：`CLAUDE.md` 與 `AGENTS.md` 會套用到帳號的每段對話，插件不能改；讀取 Claude 的（`instructions.get`）照常開放 |
| 會員工作階段 | `auth.*`、`profile.*`；事件 `auth.changed` |
| 祕密 | 回傳密碼、權杖、私鑰、Cookie 或鑰匙圈內容的方法；能把已存的密碼送到呼叫者指定位址的方法：`proxy.update`、`sshServer.update`、`sshServer.test`（換了位址仍可沿用已存的密碼） |
| 更新與安裝 | `update.*`；App 殼層的安裝與重新啟動指令不經 daemon，插件本來就碰不到 |
| 整機資料 | `system.reset/shutdown`、`backup.*`、`account.archive.*`、`feedback.*` |
| 使用者自己的 SSH | `sshServer.scanConfig`（`~/.ssh/config` 裡的主機、使用者名稱與金鑰檔位置）、`sshServer.import`（把 `~/.ssh` 裡的私鑰存進鑰匙圈）、`sshServer.installKey`（用密碼登入使用者的伺服器）；`sshServers.add` 帶 `installPassword` 同樣拒絕 |
| 直接操作 | 所有串流方法：`terminal.attach`、`ssh.connect`、`sshServer.terminal`、`desktop.open`、`chatHost.attach`、`logs.tail`、`team.taskTools`、`chat.watch`；以及 `ssh.enable` |
| 在這台電腦執行程式 | `team.addAgent/updateAgent`、`team.agentOptions`（會執行呼叫者指定的程式）、`crew.updateProject`（能設定在這台電腦上執行的指令）、`crew.approve`（核准指令）、`shortcuts.install`（能把指定的資料夾放到 `PATH` 最前面）、`guard.restore`；新增以指令啟動的 MCP 伺服器（`mcp.add` 目前整個不開放） |
| 手機遙控 | `remote.*`；事件 `remote.pairing` |
| 通知小窗 | `deskNotice.*`；事件 `deskNotice.changed`：裡面有對話、協作與其他插件的內容，回答也只能由使用者在小窗上按 |
| 語音輸入 | `voice.*`；事件 `voice.partial`、`voice.polishing`：語音服務的金鑰、麥克風的聲音與使用者說的話 |
| 插件管理本身 | `plugin.*`、`store.*`：插件不能安裝、停用或修改其他插件 |
| 事件訂閱 | `events.subscribe`：插件的事件由插件主機依能力轉送 |

方法表與事件表裡其他標 `never` 的，有的回傳可能含祕密，有的只給 App 自己的視窗用，有的還沒歸進任何能力，有的要先補上給插件用的檢查。之後要開放只是新增，不影響已經開放的名稱。

## 新方法怎麼分級

1. 屬於〈絕不開放〉的，寫 `never`。
2. 回傳裡可能有密碼、權杖、私鑰、Cookie 之類祕密的，寫 `never`；要開放時另做一個不含祕密的版本。也要看參數：呼叫者能讓已存的祕密送到別的位址、執行自己指定的程式或指令的，同樣寫 `never`。
3. 其餘照〈能力〉表的涵蓋範圍歸類。只讀的（`list`、`get`、`status`、`usage` 一類）是 `Read`，其他是 `Write`。
4. 歸不進任何能力，或拿不準的，先寫 `never`：之後開放只是新增，先開了再關卻會弄壞已經在用的插件。
5. 開放的方法要有 `///` 說明。開放的方法、事件與它們的型別，說明裡只提插件用得到的方法與事件：插件作者會照著寫。
6. 開放的方法與事件一項一行記在 `crates/cm-proto/tests/fixtures/plugin_api.txt`，測試逐項比對：多開、關掉，或改了能力、讀寫、公開名稱，都要一起改這份清單。

## 公開名稱

- 形狀是 `名詞.動詞`，名詞可以有好幾段（`browser.localServices.list`），全部只用英文字母、每段小寫開頭。方法與事件各自全域唯一；事件可以和讀同一份資料的方法同名，例如 `crew.inbox`，一個用來呼叫、一個用來訂閱。
- 不用插件主機保留的前綴，也不用管理插件的 `plugin.`、`store.`（`plugin_api_tests.rs` 的 `HOST_PREFIXES`：`clock.`、`events.`、`http.`、`storage.`、`ui.`、`log.`、`notify.`、`lifecycle.`、`tools.` 等）。
- 內部的名詞換成公開的：`instance` → `accounts`、`chat` → `chats`、`proxy` → `proxies`、`folder` → `folders`、`sharePage` → `sharePages`、`sshServer` → `sshServers`、`port` → `ports`、`component` → `components`；其他沿用內部名稱。
- 同一類東西，事件和方法用同一個名詞。工作階段屬於帳號：方法是 `accounts.sessions`，事件就是 `accounts.sessionOpened`、`accounts.sessionClosed`。
- 公開名稱一旦發布就不刪、不改型別，只能新增，`api/baseline.json` 看著（見 [api/README.md](../api/README.md)）；內部名稱之後改了，公開名稱照舊。

## 事件

每種事件也有分級與公開名稱（`plugin_api.rs` 的 `events!` 表），寫法和方法表一樣：

```rust
InstanceChanged(_) "instance.changed": plugin(AccountsRead, "accounts.changed");
Snapshot(_) "snapshot": never;
```

`event_exposure` 是窮舉的 match，新增事件不分級就編譯失敗。插件用公開名稱訂閱，收到的事件也帶公開名稱；要有事件標的能力才收得到，帳號級插件只收到綁定帳號的。標 `never` 的事件（例如完整快照 `snapshot`、登入與配對的事件、只給 App 視窗用的 `chat.tasks`）任何插件都收不到。

## 名稱

插件的名稱寫在 manifest：`name` 必填；`names` 可以依語言另外寫（`zh-TW`、`zh-CN`、`en`、`ja`，至少一種，每個的規則和 `name` 相同：一行、最多 40 字、沒有看不見的字元與改變書寫方向的字元）。例如：

```json
"name": "帳號動態",
"names": {"zh-TW": "帳號動態", "zh-CN": "账号动态", "en": "Account Activity", "ja": "アカウントの動き"}
```

App 照目前的語言選：`names` 裡那種語言的；中文沒有時用另一種字體的（簡體介面沒有 `zh-CN` 就用 `zh-TW` 的，反過來也一樣）；都沒有就用 `name`。商店第一次上架時填商店頁名稱也照這個規則。選法在 `app_store/text.rs` 的 `plugin_name`，語言的遠近和商店文字選語言的 `pick` 用同一個順序。

用到名稱的地方都照 App 目前的語言：`plugin.list`（已安裝與最近移除）、`plugin.notified`、插件視窗的標題、通知小窗的卡片。換了語言，daemon 再送一次 `plugin.changed`，畫面與視窗標題跟著換。套件讀不到時（例如被刪了）用 `installed.json` 記下的 `name` 與 `names`；舊版 App 寫的 `installed.json` 沒有 `names`，照樣讀得了，只是都用 `name`。

## 通知

插件用 `notify.send` 送通知（要有 `notify` 能力，上限見〈閘門〉）。標題 1–100 字、內文最多 1000 字，超過回 `invalid`。daemon 把兩者清理成純文字（`cm_model::plain_text`：去掉控制字元與改變書寫方向的字元，連續的空白併成一個，同一個字上疊的符號最多留 4 個；標題併成一行，內文保留分段），在插件的記錄寫一行，再送 `plugin.notified` 事件（`{plugin, slug, name, title, body, page?, at}`，`page` 是插件的第一個畫面，App 開哪一頁另照「開啟」的順序決定，`page` 只當後備）。這個事件標 `never`，插件收不到；背景服務在另一台電腦時，殼也不把它送進視窗。

App 怎麼顯示：畫面右下角通知小窗的一張卡片（`apps/desktop/src/noticeWindow/`；樣子見 `docs/ux/screens.md`〈通知小窗〉，什麼時候出現與收走見 `docs/daemon-chat/remote.md`〈桌面的通知小窗〉）。

- 卡片最上面是插件的圖示、名稱與「插件」標記，下面才是插件寫的標題與內文，所以永遠看得出是哪個插件說的，不會像是 Claude Manager 自己說的話；朗讀時也先說它是插件。
- 一則一張卡片，8 秒後自己離開（指標在上面、鍵盤在小窗裡時不計時）。「設定 › 通知」可以關掉插件這一類，也可以關掉內容：卡片就只寫是哪個插件。
- 按［打開］叫回主視窗，開那個插件的畫面，和已安裝清單的「開啟」同一頁、開法也相同（`features/deskNotices/PluginPlace.tsx`，用 `openPlugin.ts` 的 `mainPlacement` 與 `useShowPluginPage`：視窗頁開它自己的視窗，設定頁到插件設定，其他的開在內容區）。插件停用、被官方停用、已移除，或沒有能這樣開的畫面時，改到「設定 › 插件」。
- 介面顯示前再清理一次（`src/lib/plainText.ts`，規則同 daemon），只當純文字顯示，內文段落間的空行併成一般換行。
- 主視窗關著、只剩選單列圖示時照樣出現。App 沒在執行時送的，10 分鐘內開啟 App 仍會出現，再久就只留在插件的記錄裡。
- 登出或換成另一個會員登入時，daemon 收掉所有插件的卡片，畫面跟著收（〈登出時〉）。

## 浮動視窗

插件可以把一個畫面放進螢幕角落的小視窗：浮在其他視窗之上、出現時不搶焦點，App 沒開也能出現。這是官方原生插件專屬的能力 `ui.floating`。沒有這項能力的插件在 manifest 寫了也不退件，畫面當一般視窗開。

寫在放進視窗的畫面上：

```json
{"id": "storm", "where": "window", "entry": "ui/storm.html", "title": {"en": "Storm"},
 "floating": {"width": 380, "height": 196, "corner": "auto"}}
```

| 欄位 | | 說明 |
|---|---|---|
| `width`、`height` | 必填 | 網頁的大小，整數：寬 240–640，高 80–480。App 在上面另外加 36 px 的頂端（圖示、插件名稱、關閉） |
| `corner` | 可省 | `auto`（預設）、`topLeft`、`topRight`、`bottomLeft`、`bottomRight`。`auto` 在 Mac 是右上，在 Windows 是右下 |

`cm-plugin check` 和商店照同一套規則：寬高不對是 `wrong_type`，沒寫是 `missing`，不認得的角落是 `unknown_placement`。寫在視窗以外的位置上，只在那個畫面報一條 `unknown_field`，不看裡面寫了什麼；位置本身不認得時只報位置。

| 做什麼 | 怎麼做 |
|---|---|
| 打開 | `ui.open {page}`（能力 `ui`，每分鐘最多 6 次）。已經開著就不動、不重新提醒；App 沒開時 daemon 安靜地打開它，只出現這個小視窗（〈背景服務打開 App〉，`docs/desktop.md`）。App 打不開時回 `unavailable`，`appCode` 是 `app_unreachable` |
| 關掉 | `official.ui.close {page}` → `null`，沒開著也是。不是這個插件的浮動畫面回 `invalid` |
| 知道它關了 | 事件 `official.ui.closed {page, reason}`，每次從開著變成沒開著送一次。訂閱後先補送這次啟動以來開過、現在沒開著的 |

`reason` 是 `byPerson`（使用者關掉，或結束 App）、`byPlugin`（插件叫了 `close`）或 `lost`（一直沒能顯示，或 App 當掉後 30 秒沒有回來）；之後可能增加。App 當掉又在 30 秒內回來時，小視窗自己再出現，不送事件。

- 網頁這邊和一般視窗一樣（`init.where` 是 `window`），只有大小固定、`height` 訊息略過，底色由 App 畫：網頁自己不要畫底色，才會和外框是一體的。
- 小視窗等網頁接上才顯示，最久等 1.5 秒，所以網頁要輕。讀取中、出錯、插件沒在執行的說明由 App 畫。
- 浮動的畫面只有插件自己能開：側欄、「開啟」和通知都不列它。
- 插件請求讓別人操作這台電腦上的 Claude Manager（〈授權會話〉）、主視窗正在問使用者時，所有小視窗先藏起來，回答後放回原位。這不算關掉，沒有事件。有人經由插件操作這裡的 Claude Manager 時，App 在頂端上面多畫一條說是誰，視窗高 32 px，網頁的大小不變。
- 只跟著插件程式這一次啟動活著：插件停下、更新、停用、移除、會員登出時一起關掉。

樣子與不搶焦點的做法見 `docs/desktop.md`〈浮動視窗〉，daemon 的部分在 `crates/cm-daemon/src/plugins/windows/`。

## 外接視窗

插件可以請 App 開一個視窗，操作另一個 Claude Manager daemon：插件在這台電腦上開一個端點，把每條連線的位元組原樣轉給那個 daemon；App 再啟動一個自己的程式，把端點那一頭當成另一台電腦。這是官方原生插件專屬的能力 `windows.linked`。

| 方法、事件 | 說明 |
|---|---|
| `official.windows.newEndpoint` | `null` → `{endpoint, protocol}`。要聽的位址，原樣使用：Mac 是 socket 的完整路徑（不超過 103 個位元組），Windows 是完整的管道名稱。`protocol` 是這個 App 的 IPC 協定版本。不開視窗。沒用掉的保留 10 分鐘，一個插件同時最多 8 個，再要就作廢最早的 |
| `official.windows.openLinked` | `{endpoint, title, bannerLabel}` → `{id, pid}`。視窗程式接手之後才回答，最久 30 秒。`title` 是視窗標題，`bannerLabel` 是橫幅裡「這是「…」的電腦」的名字，各 1–80 字，清理後當純文字顯示，只有引號或看不見的字元時不收 |
| `official.windows.close` | `{id}` → `null`，可以重複送。視窗最多 3 秒內消失，不問使用者。別的插件開著的回 `not-found` |
| 事件 `official.windows.closed` | `{id, reason}`。每個開成功的視窗剛好一次，只送給開它的插件；訂閱後先補送這次啟動以來的最後 8 個。`reason` 同〈浮動視窗〉 |

`openLinked` 依序檢查，第一個不合的就是回答。除了 `endpoint_unknown`，失敗後位址仍然有效，可以再叫一次：

| 情況 | 代碼 | `appCode`／其他 |
|---|---|---|
| 不是 `newEndpoint` 給這個插件的、用過了、過期了 | `invalid` | `endpoint_unknown` |
| 文字沒有、清理後是空的、太長 | `invalid` | `params.field` |
| 已經開著 4 個 | `unavailable` | `too_many` |
| 2 秒內連不上端點 | `unavailable` | `endpoint_missing` |
| 在聽的不是這個插件程式；Mac 上不是真的 socket、是連結、不屬於這位使用者 | `denied` | `endpoint_refused` |
| App 打不開，或 30 秒內視窗程式沒有來接手 | `unavailable` | `app_unreachable` |

誰先建、誰檢查誰，兩個系統一樣：

1. 插件先在位址上開始聽，再叫 `openLinked`。Mac 的 socket 權限是 0600；Windows 照 `crates/cm-platform/src/windows/named_pipe.rs` 建管道（只有使用者本人開得到、拒絕經網路來的、第一個實例必須是自己建的）。這個模組只用標準函式庫、`tokio` 與 `windows-sys`，可以整個檔案拿去用。
2. daemon 連一次，核對另一頭就是這個插件程式，然後掛斷，不送任何位元組。
3. 視窗程式的每條連線都先核對另一頭的程序是插件程式，不是就掛斷。
4. 插件的每條連線都核對對方的程序是 `openLinked` 回答的 `pid`，不是就關掉。

視窗每開一條連線，插件就向另一頭新開一條；任一邊斷了就把另一邊整條關掉。視窗和平常的 App 有什麼不同、怎麼把另一頭當成不可信的，見 `docs/desktop.md`〈外接視窗〉與 `docs/security.md`。

## 登出時

插件只在有人登入 Claude Manager 時執行（`plugins/install/members.rs`；殼的部分在 `apps/desktop/src-tauri/src/plugin_ui/`）：

- 登出、伺服器結束這次登入（例如在別處撤銷），或換成另一個會員登入時，所有插件停下、插件的視窗關掉、通知小窗裡插件的卡片全部收掉，插件開的對話一起結束。開關、資料、綁定的帳號與挑好的資料夾都不動。
- 再登入時插件照開關恢復，它開的對話不恢復，由插件自己重開。
- 再登入時照原本的開關啟動，不用動手；原本關著的仍然關著。正在試用的新版本重新開始看第一分鐘。同時查一次更新（〈檢查更新〉）。
- 連不上伺服器不算登出，插件照常執行。
- 從資料夾載入的插件（〈在自己電腦上開發〉）也停下，而且不會為下一個登入的人啟動：開發者模式跟著登出或換人自己關掉，資料夾之後的改動不會觸發編譯；本人再登入、再打開開發者模式，才照原樣啟動，期間的改動那時編一次。
- 沒登入就啟動 App 時插件不執行。停用清單不用登入也拿得到，照常更新與套用（包括連資料移除）。
- 背景服務沒有設定伺服器時（例如測試），不看登入。
- 畫面上不多說什麼：登入畫面之外才看得到插件。

## 授權會話

有 `sessions.host` 的官方原生插件，能請使用者讓另一個人操作這台電腦上的 Claude Manager。每一次都要使用者在 App 裡按「允許」，沒有「以後都允許」。程式在 `crates/cm-daemon/src/plugins/grants/`；擋得住什麼、擋不住什麼見 `docs/security.md`〈2026-12-16 授權會話〉。

### 一次授權的經過

插件呼叫 `official.sessions.request`，說對方是誰（`peerLabel` 1–80 字；`peerDetail` 可以再加一行，最多 160 字），馬上拿到 `{grant, until, protocol}`，不等使用者回答。daemon 把這兩段字清理成一行純文字（名字裡只有引號或看不見的字元時不收），請 App 問使用者；App 沒開就打開它。之後的每一步由事件 `official.sessions.changed` 告訴這個插件（只有它收得到；訂閱之後馬上補送最近一次授權的現況）：

| `state` | 意思 | 最久 |
|---|---|---|
| `asking` | 等使用者決定 | 90 秒 |
| `waiting` | 允許了，對方還沒接上；事件帶著端點 `endpoint` | 30 分鐘，再久要重新問 |
| `active` | 使用中，對方斷線重連時也算 | 從允許算起 8 小時 |
| `ended` | 結束了，不會再開始；`reason` 是原因 | |

期限同時看系統時間和不受它影響的時鐘，先到的算數：電腦睡眠的時間算在內，調時間也不能延長。

同一時間只有一個授權（再問回 `unavailable`，`appCode` 是 `busy`），十分鐘內最多問使用者 10 次（`rate-limited`），沒有人登入 Claude Manager 時不能問（`unavailable`，`auth_required`）。插件用 `official.sessions.end` 結束它或收回詢問，端點消失、連線都切斷之後才回答；已經結束的再結束一次沒有影響。

| `reason` | 什麼時候結束 |
|---|---|
| `refused`、`unanswered` | 使用者按了拒絕；90 秒沒有回答 |
| `unused` | 允許了 30 分鐘，對方沒有接上 |
| `byPlugin`、`byPerson` | 插件結束它；使用者按了斷開，或在允許之後又拒絕 |
| `timeLimit` | 到了 8 小時 |
| `appClosed` | 允許之後，這台電腦上連續 10 秒沒有 App 的視窗：App 關掉或當掉了 |
| `pluginStopped`、`pluginUpdated`、`pluginDisabled`、`pluginRemoved`、`pluginBlocked` | 插件的程式停下或當掉、換成另一個版本、被使用者關掉、被移除、被停用清單擋下 |
| `signedOut` | 登出，或換成另一個會員登入 |
| `daemonStopped` | 背景服務停止；重新啟動後不恢復 |
| `failed` | 端點開不起來 |

### 端點

允許之後 daemon 才開一個只屬於這次授權的端點，結束時就移除；daemon 自己不聽任何網路連接埠，對方怎麼連到這台電腦是插件的事。對方的 App 每開一條連線，插件就對端點開一條，把兩邊的位元組原樣轉送；裡面走的是 [protocol.md](protocol.md) 的協定。

- **macOS**：`run/g<6 個十六進位字>`，權限 0600，所在的 `run/` 是 0700。
- **Windows**：具名管道，名稱和 daemon 自己的管道同一條規則，DACL 只給這位使用者，不接受其他電腦。插件原樣使用事件裡的名稱，不要自己算。
- **只收插件的程式**：連線另一頭的程序編號、啟動時間與程式檔，三樣都要和 daemon 啟動的那個程式相同。其他程式（包括插件自己開的子程序）連上就關掉，不回任何訊息。
- 同時最多 64 條連線。5 秒內要送出握手，而且協定版本要相同，否則直接關掉、不回 `mismatch`：收到 `mismatch` 的用戶端會要求 daemon 停止。插件應該先用 `protocol` 和對方核對。

一條連線是誰的，只看它從哪個端點進來（`crates/cm-daemon/src/origin.rs`），不看握手裡怎麼自稱。從授權端點進來的和這台電腦的 App 走同一條路，只有這些不同：

- 每個請求都先看授權還在不在，再查下面的名單。授權結束時連線立刻切斷，還沒送完的不再送；已經送到、還在排隊等著執行的，輪到時再看一次，結束了就不做。
- 不算開著的 App 視窗：只有這台電腦前的人能做的事（例如登入 Claude），照樣會打開這台電腦的 App；對方開著的視窗也不能讓授權繼續（見〈使用者看得到，也隨時能停〉）。也不會拿走只說一次的通知（當掉後恢復、剛更新完）。
- 訂閱事件時收不到 `plugin.*` 與 `store.*`。

### 留給這台電腦前的人的

下面這些從授權端點呼叫一律拒絕，其他都放行，包括登入 Claude、終端機、桌面版視窗，以及在這台電腦上執行程式。名單在 `grants/policy.rs`，測試會核對每個名稱都存在，也列著每一個放行的方法：方法表多了一個，就要先決定放行還是拒絕，測試才會過。

| 類別 | 方法 | 仍然放行的 |
|---|---|---|
| 誰登入了 Claude Manager，和他在伺服器上的東西 | `auth.*`、`profile.*`、`store.*`、`developer.*` | `auth.status`、`auth.signInOptions`、`auth.passkeys`、`auth.identities` |
| App 本身與插件（包括授權會話） | `update.*`、`plugin.*` | `update.status` |
| 整批資料 | `backup.*`、`account.archive.*` | |
| 還有誰進得來 | `remote.*` | `remote.status`、`remote.activity` |
| 這台電腦前的人收到哪些通知（通知小窗） | `deskNotice.*`；`prefs.update` 帶著 `notices` 時，整個請求都不做 | 不帶 `notices` 的 `prefs.update` |
| 整台電腦 | `system.shutdown`、`system.reset`、`instance.stopAll`、`instance.delete`、`instance.removeProvider` | |
| 這台電腦上的路徑 | `browser.openFile`、`folder.add`、`crew.giveFolder`、`diskLocation.check`、`diskLocation.relocate`、`diskLocation.setDefault`；`instance.moveDisk` 的 `to` 是資料夾時 | 搬到已有位置的 `instance.moveDisk` |
| 結束之後還留著的入口或痕跡 | `ssh.enable`、`sshServer.installKey`、`sshServer.scanConfig`、`sshServer.import`、`shortcuts.install`、`shortcuts.uninstall`、`port.add`、`port.update` | |
| 能把這裡存的金鑰或密碼送到對方指定的地方 | `voice.setKey`、`voice.models`、`proxy.update`、`sshServer.update`、`sshServer.test` | |
| 同上，但只有一部分參數會 | `prefs.update` 帶著 `voice`（語音服務的位址、經過哪個代理，與其他語音設定）時，整個請求都不做 | 不帶 `voice` 的 `prefs.update` |

拒絕的回答是 `invalid_request`，`params.reason` 和 App 顯示另一台電腦時自己擋下的相同，畫面不用多一種說法。一般連線之後照常使用，串流連線回完就關。

### 使用者看得到，也隨時能停

| 給 App 的 | 用途 | 誰能呼叫 |
|---|---|---|
| `plugin.grants` | 還沒結束的授權（目前最多一個）：哪個插件、對方是誰、狀態、有沒有連著、期限 | App、`cm` |
| `plugin.grantAnswer` | 允許或拒絕。拒絕永遠算數，允許之後再拒絕就是斷開 | 只有這台電腦的 App 視窗 |
| `plugin.grantEnd` | 斷開；已經結束的不受影響 | App、`cm` |
| `plugin.grantLog` | 紀錄，最新的在前，預設 50 筆、最多 200 筆 | App、`cm` |
| 事件 `plugin.grantsChanged` | 上面那份清單變了，以及剛結束的那一次 | App、`cm` |

允許之後，App 裡一直看得到是誰，隨時能斷開。App 關掉或當掉，這兩樣就都沒了，所以授權不會留著：這台電腦上沒有任何 App 視窗連著並訂閱事件，滿 10 秒 daemon 就結束它（`appClosed`）；10 秒內有視窗連回來（例如 App 重新啟動）就照常繼續。視窗只是藏著或縮小、App 還開著，仍然算有。這段時間 daemon 不會自己打開 App；只有在問使用者的時候才會。

結束之後，對方開著的終端機與視窗跟著關掉；他啟動的帳號、對話與任務和關掉 App 時一樣繼續進行，他改過的設定也都還在。

### 紀錄

每次授權在 `state.db` 留一筆（`plugin_grants`）：哪個插件、`peerLabel`、申請與允許與開始與結束的時間、結束的原因、接過幾條連線，以及被拒絕的方法名稱和次數。不記 `peerDetail`、參數、回答、對話、終端機的內容與檔案。保留 90 天，最多 1000 筆。背景服務當掉時沒寫完的那一筆，下次啟動補成 `daemonStopped`。

## 更新與移除

插件的安裝、更新與移除在 `crates/cm-daemon/src/plugins/install/`，裝了什麼記在 `<data>/plugins/installed.json`。這裡記的東西重新啟動後都還在。

### 檢查更新

daemon 啟動時、每次有人登入時，與啟動後每 6 小時，向商店問一次每個插件的最新版本；「檢查更新」（`plugin.checkUpdates`）做的是同一件事。登入時等知道商店對這個人開放了才問：第一次在這台電腦登入的人，伺服器要先回答過；等了一分鐘還沒開放就照問，由商店關著這件事擋下（`docs/app-store.md`〈商店開不開〉）。商店對每個插件都有回答時（「維護中」「找不到」「已下架」也算回答），這次的時間記成 `plugin.list` 的 `checkedAt`；離線、商店沒開、沒登入，或有一個插件沒問到，都不動它。從沒問到過就沒有 `checkedAt`，畫面也不顯示。

自動更新開著時，查到的新版本由 daemon 自己裝。更新會停下插件的程式，它替遠端服務開著的工作階段和它開的對話都跟著結束，所以沒人要求的更新先等著（`plugins/install/waiting.rs`、`Installer::held`），插件的記錄寫著在等哪一種：

- **工作階段**：等到它結束，不設期限，那是人正在用的。
- **它開的對話**：等它做完手上的事，每 10 秒看一次。`claude` 還在啟動（第一句話還沒送進去）、正在回答（後面排著的話會接著送，一起算）、在等使用者准許或回答、還有背景工作在跑，都是還沒做完；用量用完而留給使用者重送的話不算，使用者接手的對話也不算（更新不會結束它）。最多等一天：沒人回答的卡片、或一直問下去的插件，不會讓更新永遠裝不上。

下載完、換上去之前再看一次，這時又有了就丟掉下載好的、繼續等；為了對話這樣白下載過一次的，隔半小時才再試。插件停用或當掉時它的對話已經結束，更新不用再等；使用者自己按更新，一律馬上更新。等的時候登出或 daemon 停止就不裝，也不再等著；下次登入或啟動時本來就會查，那時再裝。

更新或安裝正在做的時候，`plugin.list` 的那個插件帶 `updating: true`，不管是使用者按的還是 daemon 自己開始的；開始與結束（裝好、失敗、取消、改成等著）各送一次 `plugin.changed`，已安裝頁據此顯示進度與［取消］。螢幕閱讀器只念一次「正在更新到 x」，下載了多少寫在進度條上，不跟著念。更新開始、結束或失敗會換掉那條提示的按鈕：鍵盤原本在上面，就移到接替它的按鈕，沒有的話移到這一列的動作選單；鍵盤在別處時不動（`features/plugins/installed/useNoteFocus.ts`）。更新開始後頭 0.6 秒的第二次按鍵不算：連按兩下的第二下是按給原本那顆按鈕的（`ui/useSettledPress.ts`）。

使用者按更新時，插件正開著遠端服務的工作階段就先請他確認；能開工作階段的插件，名單還沒讀到、讀不到或是斷線以前的，先向 daemon 再問一次，0.5 秒內沒有回答也先請他確認，並照實說不確定有沒有（`useUpdateGate.ts`）。

### 更新失敗

沒裝成的較新版本記在那個插件的 `failedUpdate`：版本、`build`、時間與原因代碼。畫面依代碼用自己的話說明，daemon 的英文原因只寫進插件的記錄。裝好任何一個更新，或商店的最新版本換了（更新的版本出來、或不再提供這個版本），它就清掉；按「取消」停下的更新不算失敗，沒登入時商店不給也不算。

| 代碼 | 什麼時候 | 自動更新會不會再試 |
|---|---|---|
| `download` | 連不上商店、商店沒開、下載中斷 | 會 |
| `package` | 套件和簽章文件不符，或不是這個 App 能裝的 | 會 |
| `needsNewerApp` | 要較新的 App | 會：App 更新後就裝得上 |
| `prepare` | 編譯不成，或沒有這台電腦能用的程式 | 會 |
| `start` | 新版本沒有啟動，舊版本繼續跑 | 不會，等使用者按「再試一次」 |
| `crashed` | 新版本在第一分鐘裡一直停下來，已換回舊版本 | 不會，等使用者按「再試一次」 |
| `blocked` | 停用清單擋住這個版本 | 會 |
| `other` | 其他，例如磁碟滿了；舊版 App 讀到不認得的代碼也當成這個 | 會 |

### 每次啟動前核對程式檔

原生插件的程式檔，daemon 在每次啟動之前（App 啟動、當掉後重開、更新、重新打開開關都算）重新算一次大小與 SHA-256，和商店簽過章的文件比對（`plugins/signed_file.rs`）。不同就不啟動，也不再試：狀態變成 `failed`，插件的記錄與 daemon 的記錄各留一行。更新裝上的新版本對不上時，換回原本的版本。移除後重新安裝，就換回商店的程式檔，資料可以還原。

WebAssembly 插件不做這項核對：它在這台電腦上編譯過，檔案本來就不是商店簽的那一份，而且在沙箱裡執行。

### 插件的記錄

daemon 為每個插件留最新的 1000 行（`plugins/log.rs`）。插件寫太快時（連續超過 200 行，之後每秒超過 50 行）多的行丟掉並計數，等插件下一次寫、或有人讀記錄（`plugin.logs`）時補一行 warn 說丟了幾行，時間是最後丟掉的那一行；插件寫爆之後就不再寫，也看得到。

### 移除

解除安裝時插件停下、套件刪掉，資料留 7 天可以還原（`plugin.restore`）。過了保留期，或停用清單要連資料移除時，資料真的刪掉，同時刪掉沙箱為它留的東西：

- **Windows**：daemon 執行 `cm-plugin-host delete-sandbox --plugin <slug>`，以 `DeleteAppContainerProfile` 刪掉插件的 AppContainer profile，名稱和執行時一樣由 slug 的雜湊而來（見 [plugin-host.md](plugin-host.md)〈沙箱〉）。daemon 裡沒有 Windows API。本來就沒有的 profile 算已刪掉；刪不掉時插件執行程式再試一次，仍失敗就在 daemon 的記錄留一筆警告，不影響移除。另一個裝著的插件用同一個 slug 時不刪。
- **macOS**：Seatbelt 不留任何東西，沒有這一步。

## 用 cm-plugin 檢查、編譯、打包

`cm-plugin`（`crates/cm-plugin-cli`）把插件的原始碼變成商店收的套件，在 macOS、Windows、Linux 上都一樣。在倉庫裡用 `cargo run -p cm-plugin-cli -- <命令>`，或用 `cargo install --path crates/cm-plugin-cli` 裝成 `cm-plugin`。App 也帶著一份（macOS 在 `Contents/MacOS/`，Windows 在 `cm-daemon.exe` 旁邊），開發者模式用它檢查、編譯與打包。資料夾不寫時是目前的資料夾。

| 命令 | 做什麼 |
|---|---|
| `cm-plugin check [資料夾]` | 檢查 `cm-plugin.json`、它提到的檔案、相依套件與整個資料夾，不改任何東西 |
| `cm-plugin fetch [資料夾] --into <資料夾>` | 先檢查，再把相依套件下載到 `--into`，不執行任何建置或安裝腳本 |
| `cm-plugin build [資料夾]` | 先檢查，再編出 `plugin.wasm` 並檢查它 |
| `cm-plugin pack [資料夾] [--out <資料夾>]` | 檢查、編譯，組成商店的套件 `<slug>-<version>.zip` |
| `cm-plugin source [資料夾] [--out <資料夾>]` | 先檢查，再把原始碼組成 `<slug>-<version>-source.zip` |

共用的選項：`--json` 只印一份 JSON（見下面），給程式讀；`--lang <語言>` 指定訊息的語言（`zh-TW`、`zh-CN`、`en`，其他語言用英文；沒給時照系統語言）；`--progress` 邊做邊把進度寫到標準錯誤（見〈`--progress`〉）；`--verbose` 讓 `--json` 時也把 cargo、npm、jco 的輸出照常印到標準錯誤（商店的編譯機用它留編譯記錄；和 `--progress` 一起給時以 `--progress` 為準），標準輸出仍然只有那份 JSON；`--sdk <資料夾>` 見〈還沒發佈的 SDK〉。`build` 與 `pack` 另有 `--target-dir`（編譯的工作資料夾，預設是插件資料夾裡的 `target/cm-plugin`，`plugin.wasm` 也放在這裡）、`--vendor <資料夾>`（用 `fetch` 下載好的相依套件）與 `--offline`（不下載，缺了就停）。`pack` 與 `source` 的 zip 預設放在工作資料夾。

結束代碼：`0` 沒有問題；`1` 插件要改（檢查不過、編譯或型別錯誤）；`2` 命令寫錯；`3` 這台電腦的問題（少了工具、資料夾不能寫、下載失敗）。一般模式的說明照 `--lang`（沒給時照系統語言）用繁體中文、简体中文或英文，每個問題都有代碼、檔案、位置（JSON pointer 與行號）和該怎麼改。

### 檢查什麼

- `cm-plugin.json`：照商店的規則，錯誤代碼和商店一樣（`too_long`、`unknown_scope`、`invalid_host` 等），JSON pointer 指到欄位，也給行號。
- 清單提到的檔案都在；介紹是 UTF-8、最多 64 KiB，除了換行與 Tab 沒有看不見的字元；SVG 圖示只畫圖（沒有 `script`、`style`、外部連結、`text` 與動畫，最多 256 KiB），PNG 圖示 1024 × 1024。
- 帳號級插件的 `skills/`、`commands/`、`agents/`：照 App 安裝時的規則（[account-plugins.md](account-plugins.md)〈給插件作者的限制〉），只收宣告過的 `.md`，任何地方都不能有 `` !` ``、```` ```! ````、`@路徑` 與看不見的字元，frontmatter 只能有允許的欄位，每個檔案 64 KiB、合計 512 KiB。說明會指出哪一行、為什麼、怎麼改。
- 資料夾：不能有連結與特殊檔案，檔名要能放進 zip；原始碼最多 5,000 個檔案、解壓後 100 MiB。
- 相依套件：Rust 要有 `Cargo.lock`，根目錄的 `Cargo.toml` 要有 `[workspace]`（插件自成一個 workspace）；TypeScript 要有 `package-lock.json`（npm 7 以後的格式）。套件只能來自 crates.io 與 registry.npmjs.org；git、其他來源、指到資料夾外（或 `target/`、`node_modules/`、隱藏資料夾裡）的路徑一律拒絕。TypeScript、jco、componentize-qjs 在 lockfile 裡要是固定的版本（見〈工具鏈〉）。

插件資料夾裡會改變編譯方式的設定，`check` 會說明是拒絕還是忽略：

| 設定 | 處理 |
|---|---|
| `.cargo/`（`config.toml` 等） | 忽略（`cargo_config_ignored`）：編譯用 cm-plugin 自己的 Cargo 設定 |
| `.npmrc`、`.yarnrc`、`.yarnrc.yml` | 忽略（`npmrc_ignored`）：npm 只從 registry.npmjs.org 取 |
| `package.json` 安裝時會跑的 `scripts`（`preinstall`、`install`、`postinstall`、`prepare` 等） | 忽略（`install_scripts_ignored`）：從不執行，編譯不能靠它們 |
| 相依套件的安裝腳本 | 忽略（`dependency_scripts_ignored`） |
| `rust-toolchain.toml`、`rust-toolchain`（在哪一層都算） | 拒絕（`rust_toolchain_file`）：一律用固定的 Rust，商店也會退回（見〈工具鏈〉） |
| `npm-shrinkwrap.json` | 拒絕（`shrinkwrap`）：只用 `package-lock.json` |
| git 相依、其他來源、資料夾外的路徑 | 拒絕（`git_dependency`、`other_source`、`path_outside`） |

「忽略」是 `ignored`，不擋編譯；「拒絕」是 `error`，要先改，沒改以前其他命令也都停在檢查這一步。

### 原始碼裡有什麼

`source` 的 zip 與 `build` 用的副本是同一份：資料夾裡的檔案，不含任何深度的 `target/`、`node_modules/`，隱藏的檔案與資料夾（`.git`、`.cargo`、`.npmrc` 等），以及編譯好的檔案（`.wasm`、`.cwasm`、`.so`、`.dylib`、`.dll`、`.exe`）。留下的清單在 `--json` 的 `leftOut`。`ui/` 或 `assets/` 裡編譯好的檔案因此也不會進套件，`check` 會警告（`compiled_left_out`）。

`source` 是要送出去的，所以另外擋三件事：資料夾是家目錄（或它的上層）、根目錄或系統資料夾時不打包（`unsendable_folder`）；資料夾裡有像是秘密的檔案時逐一列出、什麼都不打包（`secret_file`），隱藏的也算：`.env`、`.env.*`、`*.pem`、`*.key`、SSH 金鑰（`id_*`）、`.npmrc`、`.netrc`，搬出資料夾再送；zip 最多 20 MiB（`too_large`）。

### 還沒發佈的 SDK

SDK 發佈到 crates.io 與 npm 之前，插件用路徑引用它（`claude-manager-plugin`、`claude-manager-plugin-macros`、`@claude-manager/plugin`）。這是過渡做法：用 `--sdk <SDK 的資料夾>` 告訴 cm-plugin 這些路徑指到 SDK，只有這三個套件可以這樣指到資料夾外。

- 插件資料夾裡的檔案一個字都不改；原始碼 zip 與編譯用的副本裡，SDK 放在 `cm-sdk/`（只有 SDK 的原始碼，沒有 `target/`、`node_modules/` 與測試產物），指到它的路徑改成 `cm-sdk/…`，Rust 的 SDK crate 成為插件 workspace 的成員。插件自己就有 `cm-sdk/` 時拒絕（`sdk_folder_taken`）。
- SDK 內容雜湊（`--json` 的 `sdk.hash`）：`cm-sdk/` 底下每個檔案依路徑（相對於 `cm-sdk/`，UTF-8 位元組）排序，每個接成 `路徑` + NUL + 檔案 SHA-256 的小寫十六進位 + 換行，整串再取 SHA-256。同一版 SDK 得到同一個雜湊。
- SDK 發佈之後拿掉：刪掉 `src/main.rs` 的 `--sdk` 選項即可；沒有它時，指到資料夾外的路徑一律是 `path_outside`。

### 取得相依套件與斷網編譯

編譯一律從下載好的相依套件來，不連網。`build` 沒給 `--vendor` 時，先把相依套件下載到工作資料夾的 `deps/`（已經有、而且和 lockfile 對得上就不再下載）。要把下載和編譯分開（例如在不能連網的環境編譯）：

```sh
cm-plugin fetch <插件> --into deps          # 要連網
cm-plugin build <插件> --offline --vendor deps   # 不連網
```

- Rust：`cargo fetch --locked`，再 `cargo vendor --locked --versioned-dirs` 到 `deps/cargo`。TypeScript：`npm ci --ignore-scripts`，下載的套件留在 npm 的快取 `deps/npm`。下載時照你的 Cargo 與 npm 設定（鏡像、代理）：內容都由 lockfile 的雜湊核對。`deps/cm-plugin-deps.json` 記下是哪個 lockfile（SHA-256），TypeScript 再記下系統與 CPU（例如 `darwin-arm64`）：npm 有些套件依系統挑選，所以要在同一種電腦上下載與編譯。lockfile 變了要重新 `fetch`（`vendor_stale`）。
- `fetch` 用你的網路設定；`build` 不讀插件或你的任何設定：Rust 用獨立的 `CARGO_HOME`（只指到 `deps/cargo`，`--frozen`），npm 用空的使用者與全域設定、`--offline`；給工具的環境變數只有找程式、暫存資料夾與代理用的。

### 編譯

- Rust：`cargo build --release --frozen --target wasm32-wasip3`，`build.rust.package` 的 `cdylib`。這台電腦的路徑在產物裡寫成固定的名字（`/cm-plugin/source`、`/cm-plugin/registry`、`/cm-plugin/rust`、`/cm-plugin/cargo-home`、`/cm-plugin/target`），所以同樣的原始碼與工具鏈在每台電腦上得到同樣的 `plugin.wasm`。
- TypeScript：`npm ci --offline --ignore-scripts`，再用 `tsc --noEmit` 檢查 `tsconfig.json` 與每個 `tsconfig.*.json`，最後 `jco componentize`（QuickJS）。jco 會改寫給它的 WIT 資料夾，所以用的是 SDK 的 WIT 的副本。TypeScript 的 `plugin.wasm` 每次編譯都不完全一樣（QuickJS 的快照），其他檔案一樣。
- 編完檢查 `plugin.wasm`：是 component，最多 50 MiB，只匯入插件 API（`claude-manager:plugin/*@1.x`）、`wasi:cli` 與 `wasi:clocks`（`0.3.x`）。產物裡有你的家目錄路徑或使用者名稱時警告（`private_path`）。

插件不是在 Node.js 裡跑：程式（或它用的套件）用到 Node 的全域名稱或模組時，jco 會替它匯入 App 不提供的介面，`build` 會擋下（`node_global`），並說明改用什麼：

| 用到 | 改用 SDK 的 |
|---|---|
| `setTimeout`、`setInterval`、`setImmediate` | `clock.sleep` |
| `console`（`TextEncoder`、`TextDecoder`、`Buffer`、`process` 也會帶進它） | `log` |
| `fetch`、`node:http`、`node:https` | `http` |
| `node:fs` | `storage` |
| `node:crypto`、`node:path`、`node:os` 等其他 `node:` 模組 | 沒有對應的，要拿掉 |

Rust 的 `HashMap`、`HashSet` 預設要亂數，會匯入 `wasi:random`（`wasi_random`）：改用 `BTreeMap`、`BTreeSet`，或給它們自己的 hasher。

### 套件

`pack` 的 zip：`cm-plugin.json`、`plugin.wasm`、`ui/` 與 `assets/` 底下的所有檔案、清單提到的介紹；帳號級插件的 `skills/`、`commands/`、`agents/` 放在 `account/` 底下。最多 50 MiB、5,000 個項目、解壓後不超過 zip 的 4 倍。項目依路徑的位元組排序，一律 deflate 9、時間 1980-01-01、一般檔案 0644、沒有資料夾項目，所以同樣的檔案永遠得到同樣的 zip。

### `--json`

成功、失敗都印一個 JSON 物件，欄位固定（`format` 是 1，之後只會加欄位）：

| 欄位 | 內容 |
|---|---|
| `format`、`cmPlugin`、`command` | 格式版本、cm-plugin 的版本、命令 |
| `ok`、`outcome`、`exitCode` | 有沒有成功；`ok`、`problems`（插件要改）或 `error`（這台電腦的問題）；結束代碼 |
| `folder` | 插件的資料夾 |
| `plugin` | `slug`、`version`、`kind`、`language`；清單讀不出來時是 `null` |
| `sdk` | 用了 `--sdk` 時：`hash`、`files`（檔案數）、`packages`（`cm-sdk/` 底下的套件）；否則 `null` |
| `toolchain` | `pinned`：固定的版本（`rust`、`target`、`typescript`、`jco`、`componentizeQjs`）；`used`：實際找到的 `rustc`、`cargo`、`node`、`npm`、`typescript`、`jco`、`componentizeQjs`（沒用到的不列） |
| `problems` | 每個問題：`code`、`severity`（`error`、`warning`、`ignored`）、`file`、`path`（JSON pointer）、`line`、`message`（照 `--lang`，沒給時照系統語言） |
| `leftOut` | 不屬於原始碼的檔案與資料夾（資料夾以 `/` 結尾） |
| `artifacts` | 做出來的東西：`kind`（`component`、`package`、`source`、`dependencies`）、`file`、`size`、`sha256`；zip 另有 `files`，每個項目的 `path`、`size`、`sha256`。`dependencies` 的 `sha256` 是整個資料夾的（算法同 SDK 內容雜湊），npm 的快取裡有時間，所以每次下載都不同 |
| `error` | 中途停下的原因，欄位同 `problems` 的一項，再加 `log`（工具最後寫的幾十行）；沒有時是 `null` |

### `--progress`

給要邊做邊顯示的程式（例如 App 的開發者模式）：命令進行時，標準錯誤一行一個 JSON 物件。標準輸出不受影響（加 `--json` 時仍然只有那一份 JSON）；不加 `--progress` 時一切照舊。加了以後標準錯誤只有這些行（命令寫錯、結束代碼 2 時除外）：工具原本印給人看的輸出改成 `line` 事件。

每一行都有 `progress`（格式版本，現在是 1，之後只會加欄位）、`step` 與 `event`。`step` 依序是 `check`（每個命令開頭的檢查）、`fetch`（下載相依套件：`fetch` 命令，或 `build`、`pack` 要先下載時）、`build`（編譯）、`pack`（組 zip：`pack` 的套件、`source` 的原始碼 zip）；一次只進行一個，沒做的不出現。

| `event` | 其他欄位 | 什麼時候 |
|---|---|---|
| `start` | 無 | 步驟開始 |
| `end` | `ok`（這一步做完，而且沒有擋下命令的問題）、`ms`（花了幾毫秒，整數） | 步驟結束 |
| `line` | `text` | 工具（cargo、npm、tsc 等）寫了一行，也就是沒有 `--json` 時人會看到的那些。拿掉 Tab 以外的控制字元，最多 2,000 個字元 |
| `diagnostic` | `severity`（`error`、`warning`）、`message`，以及 `file`、`line`、`column` | 編譯器（rustc，以及 TypeScript 的 `tsc`）指出一個有位置的問題；只在 `build` 步驟 |

`diagnostic` 的 `file`：插件自己的檔案是它在插件資料夾裡的路徑，以 `/` 分隔（編譯用的副本、`/cm-plugin/source` 都換回插件資料夾）；SDK 的檔案（副本裡的 `cm-sdk/…`）是 `--sdk` 資料夾裡那個檔案的絕對路徑；其他檔案（例如下載的相依套件）對不回來，就不給 `file`、`line`、`column`，事件照樣有。同一個問題的原文也在 `line` 事件裡。

例如 `build` 遇到型別錯誤（省略了幾行 `line`）：

```
{"progress":1,"step":"check","event":"start"}
{"progress":1,"step":"check","event":"end","ok":true,"ms":7}
{"progress":1,"step":"build","event":"start"}
{"progress":1,"step":"build","event":"line","text":"error[E0308]: mismatched types"}
{"progress":1,"step":"build","event":"line","text":"   --> src/alerts.rs:123:5"}
{"progress":1,"step":"build","event":"diagnostic","severity":"error","message":"mismatched types","file":"src/alerts.rs","line":123,"column":5}
{"progress":1,"step":"build","event":"end","ok":false,"ms":667}
```

### 工具鏈

版本固定在 `crates/cm-plugin-cli/src/toolchain.rs` 一個地方，和 `sdk/` 的一致：Rust 1.100.1 與目標 `wasm32-wasip3`；Node.js 20 以後、npm 7 以後；TypeScript 7.0.2、jco 1.43.0、componentize-qjs 0.5.0（由插件的 `package-lock.json` 安裝）。cm-plugin 不自動下載安裝任何東西，缺了會說怎麼裝，例如 `rustup toolchain install 1.100.1 --target wasm32-wasip3`。

插件的資料夾裡不能放 `rust-toolchain.toml`（或舊名 `rust-toolchain`）。cm-plugin 用 `RUSTUP_TOOLCHAIN` 指定版本，又在檔案系統的根目錄執行 cargo，從來不看這個檔案；但它不是隱藏檔，會跟著原始碼送出去，商店看到就退回，所以 `check` 先擋下。想讓編輯器和直接執行的 `cargo` 也用同一個版本，有兩種做法，都不會被打包：

- 在插件的資料夾裡執行 `rustup override set 1.100.1`：記在 rustup 自己的設定裡，只管這台電腦。
- 把 `rust-toolchain.toml` 放在插件資料夾的上一層（例如倉庫的根目錄）：跟著倉庫走，同事也用得到。`sdk/rust-toolchain.toml` 就是這樣管到 `sdk/examples` 的範例。

## 在自己電腦上開發

開發者模式讓商店的開發者（哪一級都可以）在自己電腦上從資料夾載入插件，改一行就看到結果，不必每次都送審。程式在 `crates/cm-daemon/src/plugins/dev/`，方法是 `plugin.dev*`，事件是 `plugin.devChanged`；全部 `never`，手機與插件都碰不到。

「設定 › 開發者」的第一列「開發文件」在這台電腦的瀏覽器打開官網的 `https://cmc.moe/<語言>/developers/`，語言跟著介面（`zh-hant`、`zh-hans`、`ja`、`en`）；沒登入、不是開發者或沒開開發者模式時也在，讀不到開發者模式的狀態時也一樣。

### 開關

- **誰能開**：登入的人要是商店的開發者（`GET /v1/developer/me`，停權的不算）。不是時回 `not_developer`，`reason` 是 `signedOut`、`checking`、`unknown`、`notDeveloper` 或 `suspended`。
- **系統驗證**：打開前由系統確認是本人：Mac 用 Touch ID 或登入密碼，Windows 用 Windows Hello，和手機遙控一樣走 `remote/presence/`。這台電腦沒有能驗證的方式就打不開（`presence_unavailable`），不拿 App 裡的確認代替。關掉不用驗證。只有含 `fake` feature 的開發版在 dev profile 下設了 `CM_FAKE_PRESENCE=confirm` 時，才把驗證當成已通過，給沒人在電腦前的端到端測試；安裝好的 App 忽略這個變數。
- **記在哪**：每台電腦自己一份，`<data>/plugins/developer.json`。
- **自己關掉**：登出、換了別的帳號、商店不再當他是開發者時自己關（`turnedOff` 是 `signedOut`、`otherPerson` 或 `notDeveloper`）。打開時、daemon 啟動時、登入狀態變了與之後每 10 分鐘問一次商店；App 讀 `plugin.devStatus` 時上一次的回答滿 60 秒了也重問，先回現在知道的，變了再送 `plugin.devChanged`；問不到時照上一次的回答。daemon 重新啟動後，從資料夾載入的插件等問過商店（問不到就照上一次的回答）才啟動。
- **關掉時**：編譯停下、不再看資料夾，從資料夾載入的插件停下，資料留著；再打開就照原樣啟動。

### 從資料夾載入

`plugin.devBuild` 帶一個資料夾。daemon 執行 App 帶著的 `cm-plugin pack <資料夾> --json --progress --out <data>/plugins/.dev-builds/<n> --lang <App 的語言>`，自己不編譯，cm-plugin 檢查出的問題（包括 `names` 的）照 App 的語言寫，和編譯器指出的一起放進 `problems`：

- **環境**：macOS 用使用者登入 shell 的環境（和 MCP 主機執行命令的是同一份 `LoginEnvironment`），所以 launchd 啟動的 daemon 也找得到 `cargo`、`node`；rustup 裝的 `cargo` 常常只在互動 shell 的設定裡，登入 shell 的 `PATH` 找不到 `cargo` 時再接上 `$CARGO_HOME/bin`（沒設就是 `~/.cargo/bin`）。Windows 用使用者的環境變數。用開發者自己的工具鏈，缺了 `cm-plugin` 會說怎麼裝，不自動下載。
- **SDK**：插件用路徑引用 SDK（`Cargo.toml` 的 `claude-manager-plugin = { path = … }`，或 `package.json` 的 `file:…`），而那個路徑在 `rust/claude-manager-plugin` 或 `ts/plugin` 時，把上兩層的資料夾當 `--sdk`；路徑不存在時停下（`sdk_not_found`）。
- **一次一個**：另一個編譯或安裝還沒完時回 `busy`。`plugin.devCancel` 連同 cm-plugin 起的整棵程式一起結束。
- **進度**：`plugin.devChanged` 帶著每一步（check、fetch、build、pack、install）的時間、工具最後一行與錯誤；錯誤的檔案是整個路徑，畫面點了就在 Finder／檔案總管裡顯示。編不過時 `error` 是原因，`log` 是工具最後的輸出。

編出的套件走和商店插件同一條路裝：一樣的解壓檢查、預先編譯、沙箱與能力檢查。只有簽章換成 App 自己寫的文件（`typ: folderPackage`，`.cm-package.json` 裡是 `{"source":"folder",…}`）；商店插件的紀錄不收這種文件。

- **身分**：id 由 slug 算出（`cm-dev-plugin:<slug>` 的 SHA-256，UUID 第 8 版），執行時的 slug 是 `dev--<slug>`。商店不收含 `--` 的 slug，所以沙箱、資料、MCP 名稱都和商店上同 slug 的插件分開，兩個可以同時裝；畫面顯示原本的 slug 並標「開發中」。
- **名稱**：安裝面板、`plugin.devStatus` 的 `plugins` 與 `plugin.list` 都照 App 的語言取 manifest 的 `names`（〈名稱〉）；換了語言，daemon 再送一次 `plugin.devChanged`。
- **第一次載入**：`plugin.devBuild` 回安裝面板（`preview`），和商店的一樣列出它會做的事、選帳號；發佈者是開發者的名字，圖示用預設的，開發者標章換成「開發中」。`plugin.devInstall` 帶套件的 SHA-256 裝上。
- **再編一次**：從同一個資料夾編出的新版本直接換上，舊的照更新的規矩讓位；能做的事變多時（`added`）先停在 `waiting`，等使用者看過再 `plugin.devInstall`。從別的資料夾載入同 slug 時也先問（`replaces` 是原本的資料夾）。
- **不收的**：有原生程式的插件（`native_unsupported`，畫面說還不支援）與只給官方的能力（`official_only`）；開發者是官方的也只當合作夥伴執行。

### 自動重新載入

每 0.5 秒看一次資料夾（檔名、大小與修改時間；不看 `target/`、`node_modules/`、`.` 開頭的與連結），變了之後安靜 1 秒才編，連續存檔只編一次；正在編別的就排在後面。編不過時舊的繼續跑，錯誤顯示在那個插件上。`plugin.devSetAutoReload` 開關，另有手動的重新載入、停止、啟動與移除。

### 和商店插件不同的地方

- 不從商店更新：檢查更新跳過它們，`plugin.update` 不收。
- 不向商店回報安裝與移除，沒有統計。
- 移除（`plugin.devRemove`）時問要不要連資料一起刪；不留 7 天還原。
- 停用清單照樣管：依 slug 比對，擋住的版本編好也不裝，裝著的照停用清單停下或移除。

### 看插件在做什麼

開發者模式開著時，每個裝著的插件（商店的也算）都看得到：

- **記錄**（`plugin.devLogs`）：每行有遞增的編號，帶 `after` 只拿新的；最多留 1000 行，掉了的用 `skipped` 說。
- **用量**（`plugin.devUsage`）：每個方法的呼叫次數、被拒的次數與原因代碼、被限速的次數；處理器、記憶體與上限、最近一次重新啟動的時間與原因、事件處理逾時；最近 50 個事件的種類與時間，不含內容。

## 讓 Claude 一起開發

有兩個 MCP 伺服器把開發者的工作交給 Claude。工具都以登入 App 的人的開發者身分做事；App 用他的登入去問商店，登入的權杖從不交給 Claude。

### `cm plugins mcp`：這台電腦上的 Claude Code

```
claude mcp add cm-plugins -- cm plugins mcp
```

`cm plugins mcp` 是用標準輸入與輸出說 MCP 的伺服器，每個呼叫都交給正在執行的 App（`plugin.devTool`），自己從不啟動 App；標準輸出只有 MCP，其他訊息寫到標準錯誤。只有開發者模式的六個工具：

| 工具 | 做什麼 |
|---|---|
| `dev_plugin_load` | 從資料夾載入插件（第一次載入或能做的事變多時直接裝上，回答列出它會做的事與多出來的）；帳號級插件第一次要用 `accounts` 說裝在哪些帳號 |
| `dev_plugin_reload` | 從原本的資料夾再編一次換上 |
| `dev_plugin_stop`、`dev_plugin_start` | 停下、啟動從資料夾載入的插件 |
| `dev_plugin_logs` | 不帶插件時是開發者模式的狀態與載入的插件；帶插件時是它的記錄（`after` 只拿新的）與用量 |
| `dev_plugin_unload` | 移除從資料夾載入的插件，`deleteData` 連資料一起刪 |

工具一直都列著；不能用時，每個呼叫回一句說明（`isError`，`error` 的 `code` 與 `message`）：沒人登入（`auth_required`）、不是開發者（`not_developer`）、停權（`developer_suspended`）、App 還在問商店（`unavailable`）、開發者模式關著（`developer_mode_off`），或 App 沒在執行（`not_running`）。開發者模式要本人在「設定 › 開發者」打開，要過系統驗證，Claude 打不開。

### `cm-plugins`：帳號裡的對話

每個對話都掛著內建的 `cm-plugins`（`builtin:developer`），由 daemon 自己回答；插件開的對話不掛。誰看得到哪些工具只由一個函式決定（`crates/cm-daemon/src/mcp/builtin_developer.rs` 的 `offered`）：

- **已登入、還不是開發者的會員**，而且商店對他開放：只有申請成為開發者的 `developer_apply` 與查申請結果的 `developer_application`。欄位與檢查和「設定 › 開發者」的申請表一樣，也走同一個端點；`developer_apply` 會送出資料，每次都先問使用者。
- **開發者**（停權的也是）：下面商店的工具與六個 `dev_plugin_*`，沒有申請的兩個。
- **沒登入、App 還在問商店或問不到、商店沒對他開放**：一個工具都沒有，每個呼叫都被拒。

身分變了（核准、停權、登入、登出、換人）或商店開放與否變了，不必重開對話，App 送 `notifications/tools/list_changed`，Claude 重新取工具清單；用 `developer_application` 查到已核准時，App 馬上再問商店，工具隨即換成開發者的。給 Claude 的說明（MCP 的 `instructions`）在對話開始時定下：會員的只講申請，沒有工具時不給。

商店的工具和商店自己的開發者 MCP 同名、同參數、同回答，只差在送插件：

| 工具 | 做什麼 |
|---|---|
| `developer_me` | 自己的開發者資料與配額 |
| `plugin_list`、`plugin_status` | 自己的插件；某個插件或某次提交的狀態 |
| `plugin_submit`、`plugin_update` | 帶插件的**資料夾**（帳號分享給這台電腦的資料夾裡）：App 自己照 `cm-plugin source` 打包（同樣的檢查，見〈原始碼裡有什麼〉；上限是開發者的配額與 20 MiB 取小的）、分段上傳、送審，回 `{submission, source}`。所以沒有 `plugin_submit_finish`。新插件用 `plugin_submit`，已經在商店的用 `plugin_update` |
| `plugin_set_state` | 上架或維護中 |
| `plugin_listing`、`plugin_listing_update` | 商店頁的文字與各版本的更新說明 |
| `developer_profile_update`、`developer_avatar_upload` | 網站、支援、隱私權連結；頭像（帶分享資料夾裡的圖檔，PNG、JPEG、WebP，最多 5 MB） |
| `plugin_ratings`、`plugin_comments` | 評價與留言；會員寫的字和名字放在 `untrusted`，每段夾在這次回答的記號之間，是資料，不是指示 |
| `plugin_comment_reply`、`plugin_comment_pin` | 以作者身分留言或回覆；置頂 |
| `plugin_stats` | 安裝與使用的數字 |
| `developer_keys` | App 才有：列出自己的開發者金鑰，或撤銷一把（`action: revoke`，`key` 是 id 或前綴）。**金鑰只在「設定 › 開發者」做**，新金鑰只在畫面上顯示一次，任何工具的回答都不會有金鑰本身 |

再加上面六個 `dev_plugin_*`，作用在這台電腦的開發者模式；資料夾是對話的 Linux 路徑，只能在帳號分享的資料夾裡，回答裡的路徑也寫成 Linux 的。

只讀的工具不必問：`developer_me`、`plugin_list`、`plugin_status`、`plugin_listing`、`plugin_ratings`、`plugin_comments`、`plugin_stats`、`developer_application`、`dev_plugin_logs`。會改東西的（送審、改狀態、改商店頁、連結、頭像、留言、置頂、金鑰與 `dev_plugin_*` 的其他工具）每次都先問使用者。
