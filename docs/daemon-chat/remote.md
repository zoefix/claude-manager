# 手機遙控：電腦這一端（第 3 階段）

目標：會員自己的手機經中繼伺服器看與操作這台電腦上的對話。第 1 階段（`hosting.md`）讓對話撐過 App 結束，第 2 階段（`protocol.md`）把聊天狀態與指令放進 daemon；這裡定 daemon 的 `remote` 子系統、「設定 › 手機」與選單列。端對端加密層是已完成的 `crates/cm-remote`（`phone-remote-channel` 分支），伺服器的合約是後端的 `docs/phone-remote.md` 與 `docs/api.md` §4.18，手機的資料與動作見 mobile repo 的 `docs/app-model.md`。縮寫同 `hosting.md`，另加 `remote/`＝`crates/cm-daemon/src/remote/`。

## 模組與資料

| 檔案（各 400 行內） | 責任 |
|---|---|
| `remote/mod.rs` | `Remote`：依偏好、登入狀態與配對數決定要不要連；一個 actor 任務擁有 socket、各手機的連線與配對中的狀態，不用鎖 |
| `remote/relay/{socket.rs, frame.rs, backoff.rs}` | 到 `/v1/relay` 的 WebSocket、§4.18 訊框編解碼（照抄 `cmb_core::relay` 的測試向量）、退避 |
| `remote/{peer.rs, pace.rs}` | 每支手機的 `current`／`pending` `Channel`、`KeepAlive`、`Serving`、訂閱；整條 socket 的送出預算與每支手機的在途視窗 |
| `remote/{pairing.rs, store.rs, limits.rs, audit.rs}` | 登入碼、offer、等待允許的請求、確認碼；祕密與資料庫的讀寫與作廢；頻率上限；操作紀錄 |
| `remote/api/`（`session.rs`、`deferred.rs`、`events.rs`、`work.rs`、`gate.rs`、`command.rs`、`reads.rs`、`shown/`、`text.rs`、`chats.rs`、`machine.rs`、`options.rs`、`notes.rs`、`errors.rs`、`kept.rs`、`resumable.rs`、`watch_feed.rs`） | 遠端方法：`cm_remote` 的 `Dispatcher` 讀請求、做第一層把關後呼叫 `Session`；要等的工作交給工作任務，答案回到 session 再送出；第二層把關（`gate.rs`，指令在 `command.rs`）、讀取（`reads.rs`）與手機看得到什麼的第二道把關（`shown/`）、`@` 去活化、錯誤轉換、稽核；帶 `key` 的請求重送回第一次的回答（`kept.rs`）；手機開著的對話接不接得下去變了就補說（`resumable.rs`、`watch_feed.rs`） |
| `remote/push/{policy.rs, pace.rs, allow.rs, words.rs, collapse.rs, send.rs}`、`actor/push.rs` | 何時推、節流、「允許」的條件、fallback 文字、collapse tag、`POST /v1/push`；推播金鑰輪替在 `actor/push_keys.rs` |
| `crates/cm-daemon/src/desk_notices/`（不在 `remote/` 裡） | App 自己的通知小窗要顯示什麼；判斷和 `remote/push/` 共用，手機遙控沒開也在跑（〈桌面的通知小窗〉） |
| `remote/live/{mod.rs, inputs.rs, stretch.rs, build.rs, cards.rs, pace.rs, send.rs}`、`actor/live.rs` | iPhone 的即時動態（〈通知〉的「鎖定畫面的即時動態」）：什麼在工作、一段工作的計數、每支手機的摘要、它收到的卡片通知、何時送、`POST /v1/live`；封法在 `cm_remote::live`（`push-format.md`〈即時動態〉） |
| `remote/{awake.rs, handlers.rs}` | 何時不讓電腦睡著；給 App 的 `remote.*` |
| `remote/accounts/`（`daemon.rs`、`summary.rs`、`quota.rs`、`alerts.rs`、`stop.rs`、`fake.rs`）、`remote/api/accounts.rs`、`actor/quota.rs`、`push/quota_words.rs` | 帳號總覽：每個帳號的額度、狀態、工作、席位、代理；停止帳號；額度用完與恢復的判斷、記錄與推播（〈帳號總覽〉） |
| `remote/crew/`（`mod.rs` 的 `Crews`、`daemon.rs`、`choices.rs`、`view/`）、`remote/api/crew/`（`read.rs`、`act.rs`、`feed.rs`、`fit.rs`、`errors.rs`）、`push/crew*.rs`、`actor/crew.rs` | 協作：手機讀到的樣子（逐欄重做）、方法、兩種串流、裁到放得下、拒絕的原因；協作的通知（〈協作〉）。動作走 `crew/person.rs`，和 App 同一段 |
| cm-platform `power/`、`SecretStore` | 防閒置睡眠與睡眠／喚醒通知（macOS、Windows 各一個 FFI 檔）；新的祕密項目 |

| 位置 | 內容 | 為什麼 |
|---|---|---|
| 祕密儲存 `remote:pairings`（Keychain／認證管理員；超過 2,560 位元組時照 `windows/secret_pieces.rs` 切開） | 一份 JSON（`v: 2`）：`{v, userId, computerId, identity（X25519 私鑰）, collapseSalt, isOff?, phones: {<phone>: {deviceId, publicKey, wireFloor, protocolFloor, push: {current, offered?, rotatedAt}, switches: {send, answer, fullAccess, startStop?}, signedInForPairing?}}}`（`startStop` 只在開著時寫，舊版 daemon 照樣讀得到其他配對） | 私鑰與推播金鑰是機密（`conventions.md`〈機密〉）。決定「誰算配對過」的公鑰和版本下限、每支手機能做什麼的開關，以及「使用者關了手機遙控」（`isOff`）跟金鑰放同一份：一次寫入就是一次完整的變更，改 `state.db` 加不進手機、也給不了手機更多；登出時刪這一份就全部作廢。`v: 1` 的舊資料讀成只有「送訊息」 |
| `state.db` `remote_phones`（遷移 0049） | `phone`（daemon 產生的 UUID）、`device_id`、名稱、平台、App 版本、`paired_at`、`confirmed_at`、`last_seen_at`、`can_answer`、`can_full_access`（只是鑰匙圈開關的副本）、通知偏好與語言、`push_state` | 只給畫面用、常改、不是機密。沒有對應祕密的列在啟動時刪掉：祕密儲存才是依據；副本比鑰匙圈說得多時以較低的為準並記 `switchesMismatch` |
| `state.db` `remote_removals`（遷移 0051） | `device_id`、`user_id`、`added_at`、`attempts`，最多 32 筆 | 配對沒成功、要請伺服器移出會員的手機，伺服器連不上時重試到成功，重啟後繼續 |
| `state.db` `remote_audit` | 時間、手機、動作種類、帳號與對話 id、結果；不含內容。保留 90 天或 10,000 列 | 〈安全〉 |
| `state.db` `remote_phones.can_start_stop`、`notify_quota_reached`、`notify_quota_restored`，`remote_quota_alerts`（遷移 0052） | 「啟動與停止帳號」開關的副本；額度通知的兩個偏好；告知過的額度用完（每個帳號每個視窗一列，兩家的視窗名不同）與是否已告知恢復 | 副本同其他開關，鑰匙圈為準；告知過的留在資料庫，重新啟動不重複推 |
| 偏好 `phoneRemote`（`Preferences`，預設關） | 手機遙控開關 | 登出不改它 |
| 只在記憶體 | access token、socket、各 `Session`／`Channel`、offer 的一次性祕密、登入碼、檢視者登記 | daemon 重啟就重來 |

- 通知偏好整份存在 `remote_phones`（遷移 `0050`：`notify_failed`、`notify_detailed`，加上原有的 `notify_needs_you`、`notify_finished`、`language`）：手機每次 `push.setPrefs` 就寫，daemon 重新啟動後、手機再說一次之前照它上次說的推（含要不要細節）。遷移前的列：失敗跟著「需要你」，沒有細節。

- `last_seen_at` 先記在記憶體，每分鐘與連線結束時才寫。上限：每台電腦 5 支手機（伺服器文件待決定 1 的推薦值，定案後跟著改）；配對請求同時一個；每支手機 1 條連線加 1 條等待 hello 的。
- 識別金鑰在第一次開啟手機遙控時產生，綁定當時的 `userId`。**作廢**＝關掉 socket、取消配對、刪掉 `remote:pairings` 與手機列、記稽核：登出（任何原因，含伺服器結束工作階段）、換會員（`signed_in_user` 與記下的不同）、`system.reset`、移除所有資料。之後再開啟就是新的識別金鑰與 `computerId`，舊手機只會收到 `UnknownPhone`。備份不含祕密，還原出的列啟動時就清掉，配對不會跟著備份到別台電腦。

## 連線

- **何時連**：`phoneRemote` 開著、有人登入、讀得到鑰匙圈，而且有配對過的手機或正在加入手機；否則沒有 socket。關閉開關時先對在線的手機送 `computer.changed {state: remoteOff}`，再以 1000 關閉。登出時不連。
- **連上**：`wss://<伺服器>/v1/relay`（loopback 開發伺服器用 `ws://`），沿用 `auth::client::Http` 的 rustls 設定（內建根憑證、不走代理、不跟隨轉址），帶 `Sec-WebSocket-Protocol: cm-relay.1`、`Authorization: Bearer`（`Auth` 新增 `relay_access(stale)`，回 `Zeroizing<String>`）、`X-CM-App-Version`、`X-CM-Platform`、`X-CM-Device`。WebSocket 用 `tokio-tungstenite`（新相依，主代理查過來源與已知漏洞才加進 workspace）。
- **升級失敗**：401 `unauthorized` 換一次 token 再試；`session_revoked`／`user_banned` 交給 auth 登出（隨即作廢）；較舊伺服器的 403 `subscription_expired` 當成 `rejected`，5 分鐘後自己再連；帶錯誤碼或 `Retry-After` 的 429、503 照它等；帶錯誤碼的 400、`relay_limit_reached` 5 分鐘後。伺服器沒有明說的一律照一般斷線退避：握手途中斷線（伺服器重啟時）、TLS 中斷、不是 WebSocket 的回應、沒有錯誤碼的 4xx／5xx（伺服器前面的代理）。
- **心跳與重連**：每 25 秒送 WebSocket ping，10 秒沒 pong 就當作斷線。重連 1 秒起、最多 30 秒的指數退避加完整抖動；1012 隨機 1–5 秒；4005 立刻；4002 先讓 auth 換 token，失敗就是登出；4003（較舊伺服器的訂閱檢查）和 403 `subscription_expired` 一樣當成 `rejected`、5 分鐘後再連；4001（同一台裝置開了新 socket）不自動重連，停在 `replaced` 等［重新連線］；1003、1009、4008 是程式錯誤，記 error、5 分鐘後再試。`HostResumed` 與 `power` 的已喚醒通知讓退避歸零、立刻重連。
- **一條 socket 給所有手機**：`hello` 記下最大 payload 與閒置秒數；`presence` 維護配對過的手機誰在線（不認得的裝置忽略），手機離線就丟掉它的連線、更新最後上線。`data` 依來源裝置 id 找手機，再 `WireMessage::parse`：

| 收到 | 處理 |
|---|---|
| `PairingRequest` | 有有效 offer 才進〈配對流程〉，否則回 `PairingRefusal{Expired}` |
| `SessionRequest` | 先過頻率。`accept_session` 的 `is_paired` 要公鑰在配對裡**而且**它記的 `deviceId` 等於來源，不合回 `SessionRefusal{UnknownPhone}`。成功的放進那支手機的 `pending`（取代舊的 pending，15 秒沒有 hello 就丟掉）並回 `SessionAnswer` |
| `SessionFrame` | 依 session id 交給 `pending` 或 `current`，其他 id（舊連線晚到的）丟掉。`pending` 收到 `Established{version}` 才取代 `current`；舊的放掉進行中的請求、訂閱與檢視者登記 |
| 其他、壞掉的 | 丟掉；比 `WIRE_VERSION` 新的請求回 `refuse_unsupported` |

- **`undeliverable`**：data 的序號由 daemon 每條 socket 遞增，最近 4,096 個記著對應的手機與 session。`offline` 丟掉那支手機的連線；`busy`／`rate_limited` 表示那個 session 少了一個訊框，Noise 的 nonce 接不回來，那條 `Channel` 立刻作廢讓手機重連，送出預算減半 1 分鐘。
- **送出節奏**（`pace.rs`）：整條 socket 每秒 80 個訊框、1.5 MiB（伺服器是 100、2 MiB），各手機輪流 `poll_transmit`。每支手機在途最多 256 KiB（伺服器替它排的佇列是 256 個、1 MiB）：每交出 64 KiB 就排一個 `ping`（payload 是自己的計數），收到對應的 `Pong` 才放回那 64 KiB。控制訊息排在還沒交出的資料前、已交出的資料後，所以不必改 cm-remote。每條連線的 `KeepAlive` 30 秒沒消息就 ping、20 秒沒回就斷。
- **版本**：daemon 說 `ProtocolVersions[1]`。配對時記下手機用的 wire 版本（`wireFloor`）與給它的協定版本（`protocolFloor`）；低於它們的 session request 或 `Established` 一律關掉不回，談到更高的就把下限往上推並存起來。refusal 未經驗證，只顯示、不採用。
- **session request 的頻率**（中繼可以重放，每次都要做 DH）：解密前以來源裝置 id 計，每台每 2 秒 1 個、可連 5 個、每分鐘 20 個；整台電腦每分鐘 60 個；超過的不回應，每分鐘記一行數量。
- **記錄**：socket 開關（關閉碼、秒數、退避）、手機的短 id（裝置 id 前 8 碼）、session 建立與結束原因、談到的版本、每個遠端請求的方法、結果碼與耗時（debug）、推播的種類與 HTTP 狀態。不記任何 payload、文字、標題、路徑、手機名稱、QR 內容、登入碼、金鑰、token。

## 配對流程

1. App：「設定 › 手機 › 加入手機」→ `remote.pairBegin`；已有 5 支手機時回 `phone_limit_reached`。
2. daemon：必要時產生並寫入識別金鑰、連上中繼；`POST /v1/phone/sign-in-codes` 取得 `{code, expiresAt}`；`PairingOffer::new`；QR 文字是 `PairingInvite{server, code, computerDevice, offer}`（cm-remote 要加，見〈不合的地方〉3）；回 `{qr, expiresAt}`，期限取伺服器的與 120 秒中較早的。同時只有一個 offer，再叫一次就作廢舊的（伺服器也作廢舊碼）。到期不自動重產（伺服器每 10 分鐘 10 個），顯示［重新產生］。
3. 手機：只接受 App 內建清單裡的伺服器；沒登入就 `POST /v1/auth/phone`，回來的 `pairedComputer` 必須等於 QR 裡的電腦；連上中繼，對那台電腦送 `PairingRequest`。
4. daemon：沒有有效 offer 回 `Expired`（剛結束的 offer 2 分鐘內仍拿來辨認這個要求是不是用它做的，見第 9 點）；`PendingPairing::receive` 失敗回 `Invalid`（同一個 offer 10 次就作廢）。第一個成功的請求用掉 offer，daemon **立刻**回第二則握手訊息（wire `0x02`，48 位元組，不帶任何資料），不等使用者：握手完成，兩邊各自從完整握手的雜湊算出確認碼。手機要先交出第一則訊息才看得到電腦新的暫時金鑰，所以挑不了數字。又來一個用同一個祕密做出的請求時，兩個都回 `Expired`、作廢 offer，畫面說「另一支手機也掃了這個 QR 碼」，要重新加入。成功後立刻 `DELETE /v1/phone/sign-in-codes/current`，送 `remote.pairing {state: requested}`。
5. 手機在電腦回答前離開配對畫面時送 `withdraw()` 的 payload（wire tag `0x08`，34 位元組，讀到回覆前後都一樣）；daemon 以 `PendingPairing::is_withdrawn_by` 比對，相符才丟掉請求、收下提示並顯示「手機已取消」與［重新產生］。證明是以兩把長期金鑰的 DH 為鑰、對這次握手雜湊算的 HMAC，只有發起這次請求的手機做得出來，也只撤得回這一次；舊電腦不認得這個 tag，照舊等到逾時。
6. 畫面：「「Zoe 的 iPhone」要求配對」、平台與 App 版本、「確認碼 482 913」（手機讀到回覆後同時顯示；兩邊共用 `ConfirmationCode::derive`，取自完整握手的雜湊與兩把公鑰）、［拒絕］［允許］，預設焦點在［拒絕］。最多等 2 分鐘，逾時回 `Expired`、顯示「已逾時」與［重新產生］；［拒絕］或關掉 sheet 回 `Declined`。
7. ［允許］→ `remote.pairAnswer {allow: true}`：系統驗證在第 1 步產生 QR 碼時做過（`protocol.md`〈系統驗證〉），這裡不再跳，但只收要求那個 QR 碼的同一條本機連線；要加入時就開完整訪問權限（`canUseFullAccess: true`）時另外驗證一次。協定版本取兩邊共同的最高版本（沒有就回 `UnsupportedVersion`）；產生 `PushKey`；先把手機寫進 `remote:pairings`（開關：送訊息、回答開，完整訪問權限依要求）與 `remote_phones`（同一把公鑰已在就取代），**寫入成功後**才 `accept(&grant)`，以握手給的金鑰封好授權資料送出（wire `0x09`）；寫不進去回 `Declined`，畫面顯示鑰匙圈的錯誤。`grant.computer_name` 是電腦名稱去掉不合 `Text::Name` 的字元、以 `fit_text` 截到 64 位元組。
8. 手機第一次建立 session 時記 `confirmed_at`；10 分鐘內沒有確認的（授權資料在路上丟了）刪掉，是用這個 QR 碼才登入會員的，也照第 9 點移出會員。
9. **配對沒成功的手機移出會員**：第 1 步在要登入碼之前先 `GET /v1/devices` 記下會員現有的裝置（拿不到就不給 QR 碼）。配對被拒絕、取消、逾時、衝突、撤回、關掉遙控，或剛結束的 offer 2 分鐘內收到的要求，凡是做得出這個 QR 碼祕密、又不在那份清單裡的手機，daemon 都請伺服器 `DELETE /v1/devices/{device}`；先再看一次清單，裝置已不在（或 404）就算完成，清單說是電腦就不動。連不上時記在 `remote_removals`，30 秒起加倍、最多 1 小時再試，配對進行中暫停，重啟後繼續，登出或換會員時清掉。原本就在會員裡的手機（例如已配對另一台電腦的）、配對成功的手機都不動。

- **移除**：`remote.phoneRemove {phone, signOut}` 先對在線的連線送 `phone.removed`、關掉，再刪祕密與資料列、記稽核。勾了「手機遺失」（`signOut`）另外 `DELETE /v1/devices/{deviceId}`：伺服器撤銷它所有的登入、關掉它的 socket；失敗時本機的移除照樣成立，提示可以再試。手機自己要求（`phone.forget`）走同一條，不登出。
- **對帳**：每次連上與之後每 10 分鐘 `GET /v1/devices`；清單完整（不到 200 台）時，已不在清單（被移除）的手機刪掉配對；`signedIn: false` 的留著，在列上標示。

## 遠端方法

`Request.method` 用下表名稱（共 86 個，其中協作的 47 個在〈協作〉、列表的 11 個在〈對話列表〉，與 `cm_remote::api::Method::ALL` 一致），`body` 是 UTF-8 JSON（型別沿用 cm-proto 的 `chat` 模組，camelCase，指令類 `deny_unknown_fields`）。出錯回 `RemoteError`：`code` 取最接近的類別，`message` 放 `{code, params}` 的 JSON（daemon 的錯誤碼，不含句子），手機自己組字。每個請求與回應最多 256 KiB，大的一律分頁；每支手機同時 16 個請求（`Serving::new(16)`）、每分鐘 120 個；同一段對話的 `chat.command` 依到達順序一個一個做。

| 方法 | 對應 | 限制 |
|---|---|---|
| `computer.get` | 名稱、平台、`computerId`、這支手機的開關、帳號清單（`instance.list`：id、名稱、代表色、`isRunning`，以及 `Auth::permit` 的結果；可省略的 `avatar`＝頭像的版本、`chatStartBlocked`＝現在不能替手機開新對話的原因，見下方〈帳號的頭像與能不能開對話〉），本文帶 `chat` 時另回聊天合約的 `chat.hello`（檢視者與能力）；沒有「看」的手機拿不到帳號清單 | — |
| `computer.watch` | 開一個訂閱：`account.changed`、`chat.listChanged`、`chat.recentChanged`（提示重讀第一頁）、`computer.changed`（`asleep`、`remoteOff`、改名） | 每條連線一個 |
| `account.start` | `instance.start`（先 `before_start`、`permit`）；進度在 `account.changed`。要「啟動與停止帳號」開關 | 和 `account.stop` 合計每分鐘 6 次 |
| `folder.list` | `folder.list` 裡這個帳號看得到、狀態正常的，帳號自己的資料夾在最前面，其餘依建立時間由新到舊：`id`、`name`、`location`（家目錄寫成 `~`）、`isReadOnly`。`name` 是資料夾的名稱；帳號自己的資料夾（`~/Claude Manager/<帳號>`）改寫成依手機語言的「這臺電腦」（繁中「這臺電腦」、簡中「这台电脑」、日文「このコンピュータ」、其他「This computer」；語言取這次 daemon 啟動後手機 `push.setPrefs` 說的，還沒說過時是英文） | 200 個 |
| `chat.list` | 同 `protocol.md`；`live` 不分頁，`recent` 每頁最多 50 | — |
| `chat.open`、`chat.close` | 同 `protocol.md`，以 `Viewer::Phone{phone}` 登記檢視者（卡片因此留在聊天）；回應帶訂閱 id，之後 `chat.events` 是那個訂閱的 `Event`（`sequence` 每個訂閱從 1 數，聊天的 `seq` 在 body 裡），每批最多 32 KiB；落後超過 512 KiB 只送 `{next}`，手機以 `after` 重開。每一批的 `chat` 一律是手機 `chat.open` 時給的那個（以別的帳號開也一樣，2026-11-22 起）。快照塞不進 256 KiB 時少給項目，其餘用 `earlier`。哪裡都沒在跑的對話帶 `after` 重開時一律給快照（狀態是當下的）。連線斷了就取消登記 | 每條連線同時 8 段 |
| `chat.items`、`chat.itemText`、`chat.image` | 同 `protocol.md`；每頁最多 50 項、`itemText` 每頁 64 KiB、`image` 每塊 192 KiB。全文讀不到（聊天服務回 `not_found`、`what: text`）時回 `notFound{what: text}`，和項目不存在（`item`）分開 | 256 KiB |
| `chat.seen` | 聊天合約的 `chat.seen`（`MarkChatSeen {chat}`）：手機看過這段對話，各檢視者的 `isUnseen` 變 false，推播隨之收回 | — |
| `image.begin`、`image.part`、`image.finish`、`image.cancel` | 給訊息用的圖分段上傳：`begin {account, mediaType, bytes}` 給上傳 id 與每段的上限（192 KiB），`part` 依序送，`finish` 到了才檢查格式、交給聊天服務的 `chat.addImage` 並給圖片 id，`cancel` 放棄 | 每則 5 張、每張 8 MiB、每分鐘 20 張 |
| `account.options` | 帳號的新對話可選的模型與權限模式（代號＋顯示名稱）與各自的預設；每個模式由 dispatcher 標上 `isDangerous`（要完整訪問：`auto`、`bypass`；`acceptEdits` 不算）、`isAllowed`（這支手機的開關選不選得到），不認得的模式不給。資料只來自 daemon 自己有的（見下方〈帳號選項的來源〉），拿不到的欄位省略；電腦沒實作時回空的，手機只給「預設」 | — |
| `account.avatar` | `{account, version?}` → `{version?, picture?: {mediaType, size, data}}`：帳號頭像的縮圖（見下方〈帳號的頭像與能不能開對話〉）。手機給的 `version` 和現在的一樣時只回 `version`；沒有頭像（或讀不到）時兩個都省略 | — |
| `chat.resume` | `{chat, key, text, images?, confirmDangerous?}` → `{chat, mode, previousMode?, isJoined?, sent?, unsent?}`：把哪裡都沒在跑（`cannotSend: notRunning`）的對話接下去並送第一則訊息（〈手機接續已結束的對話〉）。同一支手機以同一個 `key` 一小時內重送，回第一次的完整回答（2026-11-22 起）。方法表有它才叫；舊電腦沒有，手機維持唯讀 | 和 `chat.start` 合計每分鐘 10 次 |
| `chat.start` | `StartChat`；資料夾必須在 `folder.list` 裡；帳號沒開就開機。0.1.56 以前，新版對話引擎沒開時回 `unsupported{what: engineOff}`、被伺服器暫停時回 `unsupported{what: enginePaused}`；0.1.56 起只剩 daemon 的引擎，不再這樣拒絕，確認過的完整訪問權限（`bypass` 加 `confirmDangerous`）也照〈能力把關〉開 | 每分鐘 10 次 |
| `chat.command` | `Send`（`queue`／`now`）、`Stop`、`Answer`（權限、問題、計畫）、`SetMode`、`SetModel`、`Unqueue`。本文是聊天合約的 `ChatCommand` 加上這份協定自己的可省略欄位 `seen`：從通知回答時，那則通知顯示的內容的雜湊（`SeenDigest`，32 個小寫十六進位字，見 `push-format.md`〈通知顯示過的內容〉）；只能跟回答一起送，格式不對回 `invalid{field: seen}` | `Send` 每分鐘 30 次 |
| `viewer.visible` | 手機前景正顯示的對話、協作的目標或任務（`chat`、`goal`、`task`，都可省略；都沒有就是沒在看），給推播判斷 | — |
| `push.setPrefs` | 通知偏好 `{language, isDetailed, kinds}`：要哪幾種（`needsYou`、`finished`、`failed`；方法表有 `accounts.overview` 的電腦另收 `quotaReached`、`quotaRestored`，同一種只能列一次）、要不要細節，以及語言 | — |
| `phone.forget` | 手機要這台電腦忘記它 | — |
| `accounts.overview` | 帳號總覽：電腦（名稱、版本、平台、是否保持喚醒）與每個帳號的額度、執行狀態、工作、遮蔽過的登入身分、席位、代理伺服器、不能啟動的原因，以及和 `computer.get` 同一個值的 `avatar`、`chatStartBlocked`（〈帳號總覽〉） | 最多 100 個帳號 |
| `accounts.watch`、`accounts.unwatch` | 開一個訂閱：`changed`（整個帳號）、`removed`、`computer`；只在手機看著時才算、才送 | 每條連線一個；每秒最多讀一次總覽 |
| `account.detail` | 一個帳號的總覽列，加上這次請求當下量的沙箱資源（`instance.usage`）；不知道的數字省略。`signIns`（2026-12-03，可省略）是兩個登入各自的：`engine`（`cli`、`desktop`）、`state`、遮蔽過的 `identity`、`isInUse`（沒選引擎的新對話用它） | — |
| `account.stop` | 停止帳號：帶手機顯示過的對話數與工作階段數，還一樣才停；可省略的 `key` 一小時內重送回第一次的回答（〈帳號總覽〉） | 和 `account.start` 合計每分鐘 6 次 |

- daemon 自己檢查：`SetModel` 只收 `controls.models` 的 id、`SetMode` 只收 `controls.modes` 的；`Answer` 的選項必須是卡片列出的；開關見〈能力把關〉。
- **收回排隊中的訊息**（`Unqueue`，要「看」＋「送訊息」）：任何排隊中的訊息都可收回。聊天合約分不出是誰排的（`QueuedMessage.key` 每個檢視者都看得到，不能當證明），而各端是同一個人。`isBackToBox` 的回答 `withdrawn` 帶回全文與圖，手機放回自己的輸入框；放不進 256 KiB 時從最後一張起拿掉預覽圖。這份回答是訊息唯一的副本，所以 daemon 先以 `limits::withdrawal_fits` 檢查，放不下就回 `too_large`、不動佇列。
- **手機永遠不能**：終端機（`terminal.attach`）、`bridge` 原始角色、`Answer Terminal`、桌面的 viewer、`@` 列檔以外的檔案瀏覽、共用或新增資料夾、帳號（刪除帳號、登入）、代理伺服器、SSH、備份、偏好、會員、`system.*`、配對或移除其他手機、改自己的開關。斜線指令、強度、倒回與分岔、worktree、子對話卡片與桌面的其他控制，第二期起照〈第二期契約〉給宣告了的手機。停止帳號只在打開「啟動與停止帳號」的手機上、照〈帳號總覽〉的規則。遠端只看得到上表與〈第二期契約〉的方法，cm-proto 的 IPC 方法一個都叫不到。
- **每支手機的開關**：看、送訊息、回答（權限、問題、計畫卡）預設開；完整訪問權限與「啟動與停止帳號」預設關。「啟動與停止帳號」只疊在「送訊息」上：關掉送訊息時一起關，打開時送訊息要開著（`needs: canSend`），和「回答」無關。「送訊息」「回答」要同時有「看」才有效。開關一層疊一層：「回答」要「送訊息」、「完整訪問」要「回答」開著（`remote/switches.rs` 的 `Switches::grounded`、`changed`）；關掉下面那層時上面的一起關，打開上面的時下面那層要開著，否則 `remote.phoneSet` 在跳系統驗證之前就回 `invalid_request`（`needs`）。畫面照同一個規則停用並說明（`docs/ux/screens.md`〈手機〉）。

## 能力把關

被改過的手機 App 能送任何請求，所以每項開關都在電腦端強制：`Dispatcher` 在呼叫 `Computer` 之前就以 `notAllowed{capability}` 拒絕。規則在 `cm-remote` 的 `api/needs.rs`，手機核心與電腦共用；`tests/api_capabilities.rs` 逐格證明「有開關就過、少一個就拒絕、`Computer` 沒被叫到」，新增方法、動作、回答或模式沒填表就編不過。

- **「看」是前提**：需要「送訊息」或「回答」的請求都同時需要「看」。看不到對話的手機即使記得對話 id，也不能盲目送訊息或核准卡片。
- **完整訪問權限**涵蓋所有讓 Claude 不經確認就執行指令的路：`auto`、`bypass` 與任何不認得的模式，以及會持續生效的回答。
- **`auto`、`bypass` 另外要「回答」**（2026-11-21 決定）：在這兩種模式（與不認得的模式）裡 Claude 不經詢問就執行指令，權限詢問不再出現，等於替手機回答了所有詢問。所以切到它們、以它們開始、在這種對話裡送訊息與回答，都要「看＋送訊息（或回答）＋回答＋完整訪問」：只開完整訪問、沒開「回答」的手機用不了這兩種模式。規則同樣在 `mode_needs_answer`（這兩種模式也回 `true`）；兩個都缺時回報 `notAllowed{answer}`（照「看、送訊息、回答、完整訪問」的順序找第一個缺的）。
- **`dontAsk`（不詢問）和 `default` 要的一樣**（2026-12-23）：沒有事先允許的直接拒絕，比手動核准更嚴。現有的手機不認得它，會當成要完整訪問的模式，所以給手機的一律寫成 `default`（`remote/api/shown/controls.rs`：對話的控制項、`chat.resume` 與 `chat.branch` 的回覆、`account.options`）；電腦自己把關用真的模式。
- **`acceptEdits`（自動接受編輯）不要完整訪問，但要「回答」**：Claude 在工作資料夾裡改檔案不再逐次問（Claude Code 也放行那裡的 `mkdir`、`mv`、`rm` 這類檔案指令，確切範圍以 Claude Code 為準），其他指令仍要核准。但它能不經詢問改專案裡的 `.claude/settings*.json`、`.mcp.json`、hooks 與 `.git/hooks`，下一個指令就照新的設定跑，等於繞過「回答」這個開關（安全複查 S8）。所以切到它、以它開始、在這種對話裡送訊息都要「看＋送訊息＋回答」（`mode_needs_answer`）；有「回答」的一般手機照常能用，計畫卡的「核准後自動接受編輯」本來就要「回答」。

| 請求 | 需要 |
|---|---|
| `computer.get`、`chat.close`、`image.cancel`、`viewer.visible`（無對話）、`push.setPrefs`、`phone.forget` | — |
| `computer.watch`、`chat.list`、`chat.open`、`chat.items`、`chat.itemText`、`chat.image`、`chat.seen`、`account.avatar`、`viewer.visible`（指定對話） | 看 |
| `accounts.overview`、`accounts.watch`、`account.detail` | 看 |
| `accounts.unwatch` | — |
| `crew.overview`、`watch`、`goals`、`goal`、`tasks`、`taskDetail`、`taskText`、`transcript`、`followTask`、`handbook`、`memberImage`、`hostUsage`、`lineups`；`viewer.visible`（指定目標或任務） | 看 |
| `crew.unwatch`、`unfollowTask` | — |
| `list.get`、`list.rows`、`list.watch`、`list.path` | 看 |
| `list.unwatch` | — |
| `list.rename`、`list.pin`、`list.moveProject`、`list.resetOrder`；`list.start` 照 `chat.start` 依模式 | 看＋送訊息 |
| `list.delete`（另要 `confirm: true`） | 看＋送訊息＋回答＋完整訪問 |
| `crew.folders`、`memberChoices`、`stopTask`、`stopGoal`、`pauseAll`、`holdMember` | 看＋送訊息 |
| 其餘的 `crew.*`（〈協作〉）；協作的對話裡的 `send`（不論模式） | 看＋送訊息＋回答＋完整訪問 |
| `account.start`、`account.stop` | 看＋送訊息＋啟動與停止帳號 |
| `folder.list`、`account.options`、`image.begin`／`part`／`finish` | 看＋送訊息 |
| `send`、`stop`、`setModel`、`unqueue`；`setMode` 與 `chat.start` 的 `default`、`plan`、不指定；`chat.resume`（模式由電腦以共用協定的 `resume_mode` 決定：手機用不了上次的模式就以 `default` 接續，見〈手機接續已結束的對話〉） | 看＋送訊息 |
| `setMode` 與 `chat.start` 的 `acceptEdits`；`acceptEdits` 對話裡的 `send` | 看＋送訊息＋回答 |
| `setMode` 與 `chat.start` 的 `auto`、`bypass`（`bypass` 另要 `confirmDangerous`）；這種對話裡的 `send` | 看＋送訊息＋回答＋完整訪問 |
| 允許這一次、拒絕、回答問題、繼續規劃、核准計畫後以 `default`／`plan`／`acceptEdits` 進行 | 看＋回答 |
| 允許並套用卡片的選項（規則、目錄、切模式，只切到 `acceptEdits` 的也算）、`allowSession`、核准計畫後以 `auto` 進行 | 看＋回答＋完整訪問 |
| `setEffort`、斜線指令、不認得的模式、未確認的 `bypass`、核准計畫後轉 `bypass`、`subSession`、`terminal`、桌面的 `viewer`、不認得的動作或回答 | 一律拒絕 |

- **卡片的選項**：回答只帶選項編號，dispatcher 看不到卡片，分不出那是規則、目錄還是只切到 `acceptEdits`，所以一律要完整訪問。沒有完整訪問、但有「送訊息」與「回答」的手機可以先「允許這一次」，再把對話切到 `acceptEdits`，結果相同。
- **對話當下的模式**：dispatcher 只看得到請求。對話已在 `auto`、`bypass` 或不認得的模式時，送訊息要「回答＋完整訪問」，「拒絕、繼續規劃」以外的回答也要完整訪問（回答本來就要「回答」）；在 `acceptEdits` 時送訊息要「回答」；停止、收回、切模型、切模式照上表，手機永遠能把對話切回 `default`、`plan`（有「回答」時也能切到 `acceptEdits`）。daemon 執行 `chat.command` 時**必須**以「那一刻的模式＋手機那一刻的開關」呼叫 `check_in_mode`，而且檢查與執行在同一步：把檢查時看到的模式帶給聊天服務，不一致就不執行（〈遠端方法與通知的實作〉）；開對話時以實際要用的模式（沒指定就是帳號預設）呼叫 `check_start_mode`，並以檢查過的模式開。
- **開關中途改變**：`Dispatcher::set_capabilities` 之後的下一個請求就照新的；收回「看」立刻關掉所有訂閱，收回「看」或「送訊息」都丟掉上傳中的圖。daemon 改了開關要立刻呼叫它。
- **通知上的「允許」**：只在通知顯示的就是完整輸入時才給（`push-format.md`〈動作〉）。

## 手機讀到的代碼一覽（2026-11-22）

三條工作（一段對話一個程序、帳號總覽、清單歸屬與事先說明）合併後，手機會遇到的代碼都在這裡；舊手機讀不懂的一律有後備（列舉落到 `unknown`，錯誤保留類別）。

| 出現在 | 值 | 意思 |
|---|---|---|
| 錯誤 `notAllowed{capability}` | `view`、`send`、`answer`、`fullAccess`、`startStop` | 少了哪個開關（〈能力把關〉）；`startStop` 是新的，只出現在 `account.start`、`account.stop` |
| 錯誤 `busy{reason}` | `requests`、`queueFull`、`inTerminal`、`inUse`、`uploads`、`subscriptions`、`expired`（2026-11-23 新） | `inUse`：這段由 App 舊引擎的分頁（0.1.56 以前）或別處開著，不論手機以哪個帳號問；`chat.resume` 遇到另一個 `claude` 在跑它也是這個。`expired`：回答的卡片等太久、已轉到電腦的終端機（〈等太久轉到終端機〉），回答沒有送出；舊手機讀成 `unknown`。`inTerminal`：在等終端機裡的人；沒拿到 `codex` 的手機把話送給 Codex 時也回這個（〈Codex〉）。帳號的沙箱正在搬到別的磁碟時，`account.start`、`chat.start`、`chat.resume` 等方法回 `unknown`：什麼都沒開始，搬完再試；手機沒有專屬的名稱，說明在 `startBlocked` |
| 錯誤 `crew{reason, field?, line?}`（2026-12-03 新） | `not_now`、`answered`、`working`、`paused`、`nothing_to_land`、`name`、`last_lead`、`secret`、`worker_gone`、`decided`、`crew_unreadable` 等 | 協作不做這件事的原因，同 App 的 `crew.*` 錯誤的 `reason`；沒有句子。舊手機讀不懂時保留類別，`reason` 不認得讀成 `unknown` |
| 錯誤 `engineBlocked{block}`（2026-12-03 新） | `block`：`account`、`engine`（`cli`、`desktop`）、`state`、`reason?`（`key`、`link`、`taken`）、遮蔽過的 `identity?` | `chat.start`、`chat.resume`、`chat.command` 與協作的動作要用的那個登入等人在電腦上處理；手機不能授權。舊手機保留類別 |
| 錯誤 `codexBlocked{block}`（2026-12-24 新，類別同 `engineBlocked`） | `block`：`account`、`problem`（`notInstalled`、`signedOut`、`signInEnded`、`settingsBroken`、`serverFailed`）、`server?` | 帳號的 Codex 現在開不了對話，多半要人到電腦上處理（〈Codex〉）。只有帳號有 Codex 時會遇到；舊手機保留類別 |
| 錯誤 `chatArchived`（2026-12-24 新，類別同 `notFound`） | — | 和 Codex 的這一段收起來了，要在電腦上拿回來（〈Codex〉）；舊手機讀成找不到 |
| `ChatStatus.engineBlock`（2026-12-03，只給手機，可省略） | 同上 | 這段對話停在等人在電腦上授權或登入 |
| `ChatStatus.codexBlock`（2026-12-24，只給拿到 `codex` 的手機，可省略） | 同 `codexBlocked` 的 `block` | 這段對話停在帳號的 Codex 上 |
| `ChatStatus.cannotStart`（2026-12-23，只給手機，可省略） | `diskMoving`、`diskMissing`、`conversationsNotMounted` | 這段對話沒開成、已經結束的原因：帳號的沙箱正在搬到別的磁碟；沙箱所在的磁碟沒有接上或讀不到；這台電腦的對話資料夾還沒掛進沙箱，沙箱裡的那份可能是舊的。不帶路徑，不認得的值讀成 `unknown`；舊手機略過這個欄位，照舊只看到對話結束了。和 `engineBlock` 一樣，daemon 放掉這段對話（結束後 10 分鐘沒人看）之後就不再說 |
| 錯誤 `unsupported{what}` | `crew`（`chat.resume` 一段協作的對話）；`engineOff`、`enginePaused`（0.1.56 起電腦不再送，值留給舊手機）；`unsupported`、`slashCommand`、`desktopOnly`、`notOffered`；`accounts`（電腦沒有帳號總覽，只在不照方法表呼叫時）；`codex`（沒拿到這項功能）、`provider`（不認得的一家）（2026-12-24） | 0.1.56 以前 `chat.start` 被新版對話引擎擋下時，`what` 與帳號的 `chatStartBlocked` 同一個字 |
| 錯誤 `notFound{what}` | `account`、`conversation`、`item`、`card`、`image`、`folder`、`upload`、`text`；`project`、`member`、`worker`、`goal`、`task`、`lineup`（協作，2026-12-03） | `account.avatar`、`account.detail`、`account.stop` 的帳號不存在回 `account`；`chat.resume` 讀不到紀錄回 `conversation`，原本的資料夾不見或不再可用回 `folder`（不帶路徑） |
| 錯誤 `invalid{field}` | 例如 `seen`、`version`（`account.avatar`）、`kinds`（同一種通知列兩次） | 請求本身不合 |
| 錯誤 `accountStopped`、`accountStarting`、`tooLarge`、`rateLimited`、`unknownMethod`、`uploadOffset`、`uploadHash`、`internal` | — | 照舊；帳號的沙箱所在的磁碟沒有接上時也回 `accountStopped`（`chat.start`、`chat.resume` 也是，什麼都沒開始），要有人到電腦前處理，說明在 `startBlocked` |
| `ChatStatus.cannotSend` | `inTerminal`、`queueFull`、`inUse`、`notRunning`（新） | `notRunning`：哪裡都沒在跑、只有紀錄；舊手機讀成 `unknown`，一樣不能送 |
| `ChatSnapshot.kept`、`ChatItemsPage.kept`（2026-12-24） | 可省略的 `{until, isCut?}` | 只有 Codex 的對話有：它的紀錄現在讀不到，畫面上是電腦自己留的那一份，到 `until` 為止。舊手機忽略這個欄位，照樣讀得到內容 |
| `ChatNeed` 的 `terminal`（2026-11-23） | 可省略的 `isExpired: true` | 卡片等太久沒人回答、已轉到電腦的終端機；`reason` 照舊是 `question`／`plan`／`permission`。舊手機不認得這個欄位，讀成一般的「要到電腦的終端機回答」 |
| `ChatNeed` 的 `terminal`（2026-12-11） | 可省略的 `prompt {title, options?[{number, text, isSelected?}]}` | `reason: menu` 時 CLI 自己的選單顯示什麼（`docs/daemon-chat/protocol.md`）。舊手機忽略這個欄位，照舊讀成要到電腦的終端機處理 |
| 卡片狀態 `inTerminal`（2026-11-23） | 可省略的 `isExpired: true` | 這張卡是等太久自己轉過去的（不是有人按「交給終端機」）；之後的回答回 `busy{expired}`。舊手機讀成一般的 `inTerminal` |
| `ChatStatus.cannotResume`（2026-11-22，只給手機；`archived`、`missing` 也給桌面） | `noRecord`、`folderGone`；Codex 的對話另有 `archived`（它收起來了，拿回來就能繼續）、`missing`（那邊已經沒有這段），2026-12-24；`engineOff`、`enginePaused`（0.1.56 起不再送，值留給舊手機） | 只跟著 `cannotSend: notRunning` 出現：這段現在接不下去的原因；省略＝可以用 `chat.resume` 接下去（電腦的方法表要有它）。`inUse` 不另外說，`cannotSend` 已經是 `inUse`。不認得的值讀成 `unknown`。手機開著這段時原因一變，電腦就補送一則 `statusChanged`（不佔新的 `seq`，見〈手機接續已結束的對話〉的「打字前就知道」） |
| `chat.resume` 的回答 | `mode`（實際用的模式）、`previousMode?`（上次的模式，和 `mode` 不同時才有）、`isJoined?`、`sent?`（`queued{position}`／`done`）、`unsent?`（錯誤，同上面的代碼） | `unsent` 時對話已經接起來、訊息沒進去，手機保留草稿；`unsent` 不認得的代碼讀成 `internal`。同一個 `key` 重送拿到的是第一次的這份（`sent.position` 也是當時的） |
| `Account.chatStartBlocked`、`AccountSummary.chatStartBlocked` | `engineOff`、`enginePaused` | 同一個值；可以開新對話時省略。0.1.56 起沒有開關與暫停，一律省略，欄位留給舊手機 |
| `AccountSummary.startBlocked`、`AccountRun.error` | `{code, message?}` | daemon 的錯誤代碼（例如 `seat_limit_reached`）與手機語言的一句；沙箱正在搬移（`disk_move_in_progress`）、所在的磁碟沒有接上（`disk_missing`）時也由 `startBlocked` 說明，不帶路徑；`run.state` 為 `failed` 時 `code` 也是 daemon 的代碼。`computer.get` 的 `Account.state` 失敗時一律是 `startFailed` |
| `account.stop` 的回答 | `stopping{account}`、`changed{work}` | `changed`：數字和手機顯示的不同，什麼都沒停。帶 `key` 重送時是第一次的回答，不會停第二次；`key` 格式不對回 `invalid{field: key}`，舊電腦不認得 `key`，回 `invalid{field: body}`（什麼都沒做） |
| `AccountResources`（`account.detail`） | `cpus?`、`memoryLimit?`、`diskSize?`（2026-11-22 起可省略） | 電腦不知道時省略；舊電腦不知道時寫 0，手機把 0 也當成不知道 |
| `AccountsEvent` | `changed{account}`、`removed{account}`、`computer{computer}` | `accounts.watch` 的串流，每則都是整份 |
| 稽核動作（`remote.activity`） | `crewStartGoal`、`crewSend`、`crewAnswer`、`crewStop`、`crewPause`、`crewResume`、`crewHold`、`crewGoal`、`crewLand`、`crewMove`、`crewMerge`、`crewClose`、`crewProject`、`crewFolder`、`crewMember`、`crewRest`、`crewLineup`（2026-12-03） | 手機在協作做的事；`conversation` 放它說的專案、目標、任務、成員或陣容的 id，不放內容 |
| 稽核動作（`remote.activity`） | `resumeChat`（新） | 手機接續一段對話；以 `auto`、`bypass` 接續時記 `fullAccess` |
| 稽核動作（`remote.activity`） | `renameChat`、`pinChat`、`arrangeProjects`、`deleteChat`（2026-12-04） | 手機在帳號的列表做的事；`conversation` 放 session id。`list.start` 記成 `startChat`／`fullAccess` |
| 錯誤 `chatOpen{place, account?}`（2026-12-04 新，類別 busy） | `place`：`thisComputer`、`account`（`account` 是哪個帳號）、`linux`、`terminal`（2026-12-24：帳號的終端機裡有 `codex` 正在跑它，電腦停不了）、`unknown` | `list.delete` 的對話還開著；只有 `linux` 能帶 `stop: true` 再送（結束它再刪）。舊手機不刪，讀到也保留類別；`terminal` 舊手機讀成 `unknown`，接續與分岔時也會遇到 |
| 推播 kind | 1 需要你（need 1 核准、2 提問、3 計畫）、2 完成、3 失敗、4 收回、5 額度用完、6 額度恢復；7–10 協作（2026-12-03，〈協作〉） | 5、6 是新的，舊手機讀成 `Other(5)`／`Other(6)`；偏好的種類是 `quotaReached`、`quotaRestored`（`push-format.md`）。卡片等太久轉到終端機時是「需要你」、不帶卡片，fallback 一行寫「已轉到電腦的終端機，請到電腦上回答」（2026-11-23） |
| 能力（`PhoneCapability`） | `view`、`send`、`answer`、`fullAccess`、`startStop` | `startStop` 舊手機讀成 `unknown` |
| 串流（`StreamKind`） | session（訂閱 0）、computer、chat、accounts；crew、crewTask（2026-12-03）；list（2026-12-04） | accounts 是新的，`accounts.watch` 開、`accounts.unwatch` 關，有缺號時再送 `accounts.watch` 並重讀 `accounts.overview` |

## 手機的檢視（2026-11-23）

協定沒有變，這兩條是檢視者本來就該照做、手機要對齊電腦版的地方（`stage2.md`〈列表與歷史〉）：

- **快照沒有人說的話、又有 `earlier`，就立刻讀那一頁。** 在電腦或手機接續、分岔或重建的對話，執行者的記憶體從那一刻開始，過去全在 `earlier`（紀錄的最新一頁）。只等人捲到最上面的話，時間軸是空的時候就永遠不會讀（iOS 的時間軸沒有項目時不放「更早的訊息」那一列）。讀的時候顯示讀取中，不要顯示空的對話。紀錄只在帳號的 Linux 裡時（2026-12-23，0.1.68），讀取可能回 `accountStopped{account}`（帳號沒開）或 `busy`（Linux 暫時沒有回應，或它的對話還在搬到電腦）：說清楚在等什麼，稍後再要，不要當成沒有過去。
- **讀回的較早一頁一律排在已有的全部之前。** 紀錄的 `order` 是檔案位置，比記憶體的大得多；照 `order` 排會把過去排到新訊息後面。手機核心已經這樣排（`places`），換寫法時保留。

電腦送給手機的項目不再有 Claude Code 自己補的回覆（`<synthetic>` 模型的「No response requested.」與 API 錯誤），手機不必辨識；已經快取起來的舊頁面重新讀過才會消失。

## 通知

| 種類 | 何時推 | ttl |
|---|---|---|
| `NeedsYou` | 對話變成要核准、回答、審查計畫或「需要到電腦上處理」，5 秒後仍是如此（期間被處理就不推） | 6 小時 |
| `Finished` | 一輪正常結束，而且這時沒有手機在前景看它（桌面見待決定 3） | 1 小時 |
| `Failed` | 一輪出錯，或 claude／bridge 異常結束 | 6 小時 |
| `QuotaReached` | 帳號某個額度視窗到達上限，Claude 與 Codex 各算各的（〈帳號總覽〉的「額度通知」）；同一次用完只推一次 | 6 小時 |
| `QuotaRestored` | 那個視窗恢復：重置時間到了，或之後的讀數有餘裕；只推一次，取代用完的那則 | 6 小時 |
| `CrewTask`、`CrewGoal`、`CrewWorker`、`CrewReply` | 協作（〈協作〉的「通知」） | 6 小時；`CrewReply` 1 小時 |
| `Withdraw`（伺服器的 `dismiss`） | 需要的東西在任何地方處理掉（卡片有了回答、這一輪繼續或停止），或那段對話在任何檢視者上被看過（`isUnseen` 變 false） | 1 小時 |

- `push/policy.rs` 直接訂閱聊天服務的狀態變化，不經 IPC。只推給開了那一種通知、`push_state` 正常的手機；只要有一支手機在前景顯示那段對話（`viewer.visible`，連線還在），那段對話一律不推。電腦前有人時要不要推，見待決定 3。
- **內容**：`PushNotification{kind, computer, account, conversation, title: 對話標題（120 位元組內）, body: 依手機語言組的一行，例如「等你核准：pnpm test -- auth · Work · MacBook Pro」, collapseId, createdAt}`；文字先去掉控制字元與雙向格式字元。細節要不要上鎖定畫面，見待決定 5。
- **collapse id**：每段對話一個，`base64url(HMAC-SHA256(collapseSalt, computerId‖conversation))` 的前 22 字：伺服器、Apple、Google 看不到對話 id，推播金鑰輪替後也不變；新的取代舊的，收回用同一個。帳號層級的（開機失敗）以帳號 id 算。
- **送出**：`POST /v1/push`（`Auth::authed_detailed`）。`push_not_registered` → `push_state = unregistered`，等手機下次連上送 `push.setPrefs`（每次連上都送）才恢復；`push_unavailable`／`push_failed` 不重試，只計數。記下每個 collapse id 推給了哪些手機，收回只送它們。自己的上限低於伺服器：同一段對話每支手機 30 秒內最多一則（期間的變化併成最後一則）、每支手機每天 300 則、整台電腦每分鐘 50 則。
- **金鑰輪替**：連線建立後，`offered` 還在就照原樣再送；否則 `current` 超過 30 天就 `offer()`。先把含 `offered` 的 `PushKeys` 寫進祕密儲存，成功才送出；收到 `PushKeyAccepted` 時在複本上 `confirm`，寫入成功才換掉使用中的：否則重啟後會用舊金鑰封，而手機開過新金鑰的推播就丟掉了舊的。
- **鎖定畫面的即時動態**（2026-12-10，端對端加密）：電腦替每支配對的 iPhone（有「看」）各封一份這台電腦的摘要（`cm_remote::live`，金鑰從那支手機的推播金鑰以 HKDF 推導，位元組見 `push-format.md`〈即時動態〉），以 `POST /v1/live` 一次交給伺服器；伺服器只存、只轉，組成 `liveactivity` 推播，內容只在手機上解開。
  - **什麼算在工作**（`remote/live/inputs.rs`）：清單裡不是無頭、不是子對話的對話，回覆中或需要你（`policy::needs`）；人在電腦前看著的不算，除非它需要你（`AtDesk`，同「完成」通知）。協作目標：沒封存，`Starting`、駕駛員正在一輪中（`Running` 只表示駕駛員的程式開著，最後一輪後最多 30 分鐘才收掉，不算工作）、有任務在工作或需要你（`counts.needsYou`、`need_of`、`menuSince`）。需要你滿 5 秒才是 `you`。只有放進摘要的前 3 項才讀對話的現況（回合開始時間、最後一行、等著的卡片與模式）與目標的工作中任務。
  - **每支手機的摘要**（`build.rs`）：照手機的語言與「顯示細節」；細節（標題、帳號、指令、成員、最後做完的標題）只給要細節的手機。需要你的那一項只說、只給「這支手機收到的那則卡片或協作通知」說過、給過的（`cards.rs` 的 `LiveCards`，推播送出時記、收回或送不出時清）；允許另外要指令完整（200 位元組內）、手機顯示細節、卡片現在的模式下這支手機可以允許；Codex 的還要是一條普通指令（見〈Codex〉的「允許」）。回答帶那則通知的 `SeenDigest`，和從通知回答一樣被檢查。
  - **何時送**（`pace.rs`）：內容變了最快在上次送出 15 秒後送，期間的變化併成一份；開始工作、需要你滿 5 秒（再等 1 秒讓同一刻的卡片通知先記下）、手機的語言或細節偏好變了、推播金鑰換了、新配對的手機都立刻送；工作期間每 10 分鐘重封重送；最後一項消失後 20 秒內照舊（佇列的下一則、駕駛員的下一輪常在這之間開始），之後送一次 `p: done`、`active: false` 就停。要睡了在既有的 1 秒內盡力送 `p: asleep`；關手機遙控在斷線前盡力送 `p: off`；登出不送（伺服器自己清）。手機被移除送 `state: null`，之後不再送它。看什麼在工作最多每秒一次。
  - **伺服器的回答**：404（舊伺服器）6 小時內不送；503 照 `retryAfter`（沒給時 1 小時）；429 照 `retryAfter`；409 `computer_id_taken` 10 分鐘內不送；其他只計數。日誌只記結果碼、手機數與位元組數，不記格、名稱、文字。
  - 不加遷移、不改 `remote_phones`、不改 `push.setPrefs`：即時動態的開關只在手機與伺服器之間，電腦對每支 iPhone 都送，伺服器丟掉沒開的。測試：`remote/live/`（暫停時鐘）、`tests/remote_chats/live_activity.rs`（含外洩測試）、`tests/remote_crew/live_activity.rs`。

## 桌面的通知小窗

App 自己的通知視窗（右下角一小疊卡片，怎麼畫見 `docs/desktop.md`〈通知小窗〉）要顯示什麼、什麼時候收回，由 daemon 決定，規則和手機的通知同一套。手機遙控沒開、沒有配對的手機時照樣能用。它只給這台電腦前的人：手機、插件與授權會話都叫不到 `deskNotice.*`，也收不到它的事件。型別在 `crates/cm-proto/src/desk_notices.rs`，實作在 `crates/cm-daemon/src/desk_notices/`。

| 方法與事件 | 作用 |
|---|---|
| `deskNotice.list`、事件 `deskNotice.changed` | 現在該顯示的清單（`DeskNotices`）。每次都是完整的一份，不送差異，所以重新連線、漏了事件都不必補。`epoch` 是 daemon 的這一次執行，換了就丟掉以前的；同一個 `epoch` 裡 `revision` 大的比較新，不管哪一份先到 |
| `deskNotice.dismiss {ids, isSeen?}` | 卡片離開小窗。還要處理的事只是從小窗收起來，App 裡和 Dock 上的數字照舊。`isSeen` 表示讀過了：做完的對話同時算看過（同 `chat.seen`） |
| `deskNotice.setQuiet {until?}` | 免打擾：`hour` 是一小時，`morning` 是到這台電腦時鐘的下一個早上 8 點；不帶 `until` 就是現在結束 |
| `deskNotice.setSight {window, isFront?, chats?, project?, goal?}` | App 的視窗在前面（`isFront`）時正顯示什麼，變了就送；到了後面只送 `window`。連線一斷就忘掉 |
| `prefs.update {notices}` | 總開關、五類各一個開關、「在通知裡顯示內容」、提示音。`quietUntil` 只有 `deskNotice.setQuiet` 能改 |

**沒有回答用的方法。** 卡片的 `answer` 說答案送去哪裡，小窗用 App 的頁面本來就用的方法送（`chat.command`、`crew.answer`、`crew.approve` 等），所以把關、紀錄、「誰先回答算誰的」都和在頁面上回答一樣。

### 什麼事有卡片

| 類別（`group`） | 什麼事 | 何時出現 | 何時收回 |
|---|---|---|---|
| `needsYou` | 對話等著核准、回答、看計畫、開子對話，或停在終端機裡；協作的收件匣（駕駛員的提問、成員轉給使用者的問題與指令、陣容、合併前的同意……）、駕駛員與成員停在終端機裡；收件匣沒有、但輪到使用者的任務，只能打開：交給合併佇列以後沒有指令能查狀態（「已交給合併佇列，結果要你來標記」），或佇列合了這裡接不進來（「佇列已合併，這台電腦還接不上」，附原因），或成員的帳號不能用專案的資料夾 | 滿 5 秒仍然需要 | 在 App、手機、小窗任何一處處理了，或不再需要 |
| `finished` | 對話的一輪做完、駕駛員回覆了、目標做完、帳號的沙箱搬好了，而且沒有人看過 | 2 秒後還沒有人看過，目標那時也真的沒有事在做 | 被看過，或又開始做事；小窗顯示 8 秒後收走 |
| `failed` | 一輪出錯、帳號的 Claude 或 Codex 要重新登入、協作成員不能工作、帳號的沙箱沒有搬成（沒有搬過去，或在新位置啟動不了） | 一輪出錯與沙箱沒有搬成是 2 秒後還沒有人看過，其他是滿 5 秒仍然如此 | 被看過，或已經好了 |
| `computer` | 帳號的額度用完與恢復（那個帳號有話因此留著時，恢復的那張寫有幾則還沒送出 `waiting`，按了打開那段對話；已經結束的對話留著的也算（從 `conversation.json` 讀，`chat/kept_messages.rs`），開著的在前，其餘最近用過的先；對話用的是第二個登入時，帳號的額度讀數不管它，照那段對話自己聽到的恢復時間說，寫明是桌面版的（`isDesktop`）和對話的名稱，`chat/limit_over.rs`）。Codex 的寫明是 Codex 的（`provider`），Claude 的只有帳號兩家都有時才寫；兩家各有各的卡片，一家的不收掉另一家的，留著的話也只數那一家的對話。公司或工作區給的上限沒有恢復時間（`quotaReachedUndated`）。另有協作的額度快用完（寫的是哪個登入，例如「Work (Claude Desktop)」）、這台電腦開著的檔案太多 | 立刻，只說一次 | 小窗顯示 8 秒後收走；沒有小窗在顯示時 10 分鐘後作廢。寫有幾則還沒送出的恢復不會自己走：看過那段對話、按 ×，或有更新的一則時才收走 |
| `plugin` | 插件的 `notify.send` | 立刻，只說一次 | 同上；登出或換成另一個會員登入時全部收掉 |

- **判斷和手機共用。** 對話需要什麼、做完或出錯，用 `push/policy.rs` 的 `Policy` 與 `needs`；5 秒是同一個 `NEEDS_YOU_AFTER`；寫檔案的工具是同一份 `writes_files`；額度的字是同一份 `quota_words`。小窗有自己的一份狀態，手機的推播照舊由 `actor/` 送，兩邊互不影響。
- **協作自己的對話不另外出卡片。** 駕駛員與成員的對話不在對話清單裡，它們要的東西從協作的收件匣來，一件事只有一張卡。
- **成員不能工作是一張卡片**（`follow/workers.rs`，編號 `worker:<成員>`）：不管有幾個任務、幾個專案在等它，都是成員自己的那一張，按了開「陣容」。daemon 執行中才變成不能工作的會自己出現；啟動時本來就不能工作的，要有任務在等它（或收件匣有它的項目）才出現。
- **兩家的登入各有一張卡片**：編號是 `sign_in:<帳號>`（Claude）與 `sign_in:codex:<帳號>`，`provider` 說是哪一家，沒寫就是 Claude。一家登入好了只收自己那一張。Codex 的跟著 `InstanceStatus.codex` 走（`follow/codex.rs`）：變成過期（`ended`）才有；從來沒登入過、或自己登出的沒有，還沒讀到時維持原樣，移除 Codex 就收走。因為這樣而停下來的對話也指到同一張，照那段對話是哪一家的原話判斷；Codex 只說沒有登入（`Not logged in`）的算一輪出錯。
- **自動重試不算好了**：不能工作的成員隔一陣子會再試一次，試的時候 `crew.workers` 已經不說它不能用。多數問題檢查看不出來（登出、版本不允許、起不來、組織設定），所以只是在重試的最多再算 2 分鐘不能用（`Crew::workers_down`）：同一個問題又出現時不是新的一張，「稍後」也還算數。它的任務有一輪做完、或 2 分鐘沒有再出問題，卡片就收走；檢查看得出來的（找不到程式、沒有授權）一通過就收走。成員從所有專案移除、帳號或 agent 刪掉時也收走。
- **看得到就不彈。** 視窗在前面而且正顯示那段對話、那個目標時沒有卡片；離開之後還需要的，再等 5 秒才出現。做完、額度這類只說一次的，看得到就算看過了。協作裡沒有選目標的頁面（「陣容」「新目標」）只看得到不屬於任何目標的事，各個目標的照樣出卡片。
- **App 自己會說的，視窗在前面就不彈**：搬移帳號的沙箱要幾分鐘，結果由 App 的視窗用通知說，不管正在看哪一頁（`About::told_to`）。所以視窗在前面（`isFront`）就算看到了；回到前面時，還在的卡片以 `seen` 收走。結束以後才連上的 App 沒有聽到那個結果，在前面也照樣有卡片；沒有人登入時的也一樣，那時視窗停在登入畫面，什麼都沒說。又開始搬、在新位置啟動了、帳號刪除時收走；使用者自己取消的不說。
- **剛問完就處理掉的不出現**：5 秒內在任何地方回答、取消，都沒有卡片。
- **討論板的一串又問了一題，就是另一張卡片**：編號帶著那一則問題，之前那張收回（`over`）。打到一半的字、正在倒數的答案、「稍後」都只屬於原來那一題。
- **離開的原因**：`left` 列出最近一分鐘離開的卡片與原因（`answered` 有人回答了；開子對話的帶 `refusal` 時是沒有開成，寫著原因、`seen` 在別處看過、`over` 不再需要、`putAway` 收起來、關掉那一類，或是免打擾、登出），讓正在卡片上打字的人知道發生了什麼。協作的項目分不清是回答還是作廢時算 `over`。
- **「稍後」記得住**：收起來的事存在資料庫（`crew_meta` 的 `notices_put_away`，最多 500 件、30 天），daemon 更新或重新啟動後不會再彈；事情結束就忘掉。daemon 沒在跑時結束的，啟動 5 分鐘後忘掉（到那時還沒有人說它在等的協作與成員的卡片），下次再有同一件事就照常提醒；5 分鐘是留給要到終端機或帳號的 Linux 裡讀的。駕駛員的提問到了該提醒的時刻、成員在終端機裡等更久了，`reminder` 會變，收起來的那張再出現一次。
- **免打擾**時清單是空的：只說一次的事不留到之後，還需要使用者的（也包括有訊息還沒送出的額度恢復）在結束後出現。時鐘以牆上的為準，電腦睡著時也算。總開關或某一類關掉時也一樣，只是沒有結束的時間。
- **沒有人登入 Claude Manager 時照免打擾處理**：登出、登入被撤銷或停用、停在登入畫面時清單是空的，登入後還在等的自己出現。協作的事和誰登入無關，一直留在資料庫裡，所以在清單這裡擋。沒有伺服器的版本不必登入，不受影響。和免打擾不同的是，寫到一半的那張也要收走，免得問題的內容留給之後坐到電腦前的人看：清單帶 `isSignedOut`，介面收到就清掉所有卡片。登出和登入時即使清單本來就是空的，也送新的一份。
- **很多件同時來**：最多給 60 張，其他的在 `more` 裡數；需要使用者的排前面，各自由舊到新。一次畫幾張、其餘怎麼收由介面決定，`brief`（誰、什麼事，照 App 的語言寫好也裁好）與 `at` 就是收成一行時用的。

### 卡片上的字與「允許」

- Claude、成員、插件寫的都不可信：先清理成純文字（`cm_model::plain_text`：去掉控制字元、改變書寫方向與看不見的字元），再裁到上限（一般 2,000 字，超過的帶 `isCut`）。介面只能當文字畫，不能當 Markdown 或連結。是誰在問只看 `source`，那是 daemon 填的，內容裡寫什麼都改不了它。
- 選項的 `label` 一定是原文，因為回答要用它指認；原文裡有會被清理掉的字元時，那張卡不能在小窗回答（`openFor: hiddenCharacters`）。
- 合併的卡片帶 `into`：會合到哪個分支（目標的 `landing.into`），讓同意的人看得到；不知道就不送。
- `canAllow` 才能放［允許］（或［批准］、［同意］），規則照手機的通知（`push/allow.rs`）從嚴，不行時 `openFor` 說原因：

| `openFor` | 什麼時候 |
|---|---|
| `tooLong` | 卡片放不下整段：超過 10 行、每行 40 個半形字寬（小窗的指令區），或 daemon 自己手上就不是全文。提問是題目、選項名或選項的說明太長，卡片上只有開頭 |
| `hiddenCharacters` | 有看不見、或讓字換方向的字元，或清理時拿掉了什麼（例如疊在一個字上太多的附加符號）：看到的和會執行的不一樣 |
| `writesFiles` | 會寫檔案的工具（`Write`、`Edit`、`NotebookEdit` 等） |
| `fullAccess` | 這段對話的模式不問就執行指令（自動或完整訪問） |
| `appOnly` | 要在看得到全部的地方決定：陣容、資料夾、規則、登入、終端機裡的選單、會跑腳本的指令、答案要保密的提問（小窗的字不遮），或不知道對話現在的模式 |
| `contentHidden` | 「在通知裡顯示內容」關著 |

- 計畫的［批准］接著用計畫給的模式裡問得最多的那一個（`then`），不會從小窗打開不問就執行的模式。
- 「在通知裡顯示內容」關掉時，`body` 是 `hidden`，`source` 只留帳號、成員或插件的名稱，也沒有 `answer`：卡片只說「某帳號需要你」。
- 日誌只記錯誤碼，不記標題、內容與指令。

### 檔案

| 檔案（`desk_notices/`） | 責任 |
|---|---|
| `mod.rs`、`handlers.rs` | `NoticeWindow`：一把鎖裡的狀態，變了就在鎖裡送事件，清單的順序因此不會亂；`deskNotice.*` |
| `stack.rs`、`card.rs`、`sight.rs`、`kept.rs`、`quiet.rs` | 純狀態：哪些卡片還在、誰說的、現在該顯示哪些；視窗正顯示什麼；收起來的；免打擾到幾點 |
| `chats.rs`、`crew.rs`、`ends.rs`、`news.rs`、`moves.rs`、`allow.rs`、`text.rs`、`words.rs` | 一段對話、一件協作的事、一個消息、一次沙箱搬移怎麼變成卡片；［允許］；裁字；收成一行的字 |
| `follow/` | 跟著聊天服務、協作、帳號、沙箱搬移、額度與事件，把上面的卡片放進去；落後時整份重讀 |

測試：各檔旁的 `*_tests.rs`、`follow/*_tests.rs`（暫停的時鐘：出現、5 秒內處理掉、收回、免打擾、關掉某一類、重新連線、同時很多件），整個 daemon 的在 `tests/chat_runner/notices_served.rs`。

## 設定 › 手機與選單列

新分類 `phone`（「SSH 連線」之後），`apps/desktop/src/features/phoneRemote/`。用語表新增：手機遙控｜Phone remote｜`remote`；配對｜Pair｜`pairing`。

| `RemoteLink.state` | 開關列的狀態文字 | 按鈕 |
|---|---|---|
| `off` | — | — |
| `idle`（開著、沒有手機） | 還沒有手機 | ［加入手機］ |
| `connecting` | 正在連線… | — |
| `connected` | 已連線；有手機在線時「已連線 · 1 支手機在線」 | — |
| `retrying` | 連不上伺服器，10 秒後重試 | ［立即重試］ |
| `replaced` | 這台電腦在別處連上了，已暫停 | ［重新連線］ |
| `keychainFailed` | 無法讀取鑰匙圈（Windows：認證管理員） | ［重試］ |

- 「已加入的手機」群組：每支一列，名稱與「iPhone · 可送訊息與回答 · 在線」「Android · 只能看 · 2 小時前」「iPhone · 完整訪問權限 · 已登出會員」，連著時加「使用中」。點開是四個開關「送出訊息」「回答核准與提問」「使用完整訪問權限」「啟動與停止帳號」（各有一句打開後能做什麼；一層疊一層，第四個只疊在送出訊息上，下面那層關著時停用並說明要先打開哪個；打開任何一個都先經系統驗證，關掉不用，關掉時疊在上面的一起關並通知）、「最近的操作」（最多 50 筆）與［移除…］。群組下方［加入手機］；滿 5 支時背景服務回 `phone_limit_reached`，sheet 寫「最多 5 支手機」。
- 「加入手機」sheet：QR、「1:43 後失效」（到期換成［重新產生］）、「用手機的 Claude Manager 掃描」，QR 下方提醒錄影或直播時別開（視窗不排除在螢幕分享之外，遠端桌面也看得到），有「新的手機登入」提醒時列在最上面；確認碼下寫明「手機上也是這組數字才按允許；手機顯示 QR 碼已經用過了或沒有數字就按拒絕」；之後依〈配對流程〉換成請求、逾時或衝突的畫面；成功是「已加入「Zoe 的 iPhone」」與［完成］。
- **系統驗證**：按［加入手機］後，QR 碼的位置先是「等待系統驗證…」與「請在系統視窗用 Touch ID 或這台 Mac 的登入密碼確認是你本人，確認後就會顯示 QR 碼。」（Windows：「請在「Windows 安全性」視窗用 Windows Hello 確認是你本人，確認後就會顯示 QR 碼。」）；取消、沒通過、逾時、嘗試太多次各有一句（例如「已取消驗證，沒有做任何更改」＋「要加入手機，再按一次「重試」。」）與［重試］。按［允許］不再驗證，只有按鈕轉圈。打開手機遙控、打開「送出訊息」「回答核准與提問」時開關轉圈，沒通過就維持關並在下方說明。伺服器暫停手機遙控時開關列寫「手機遙控暫停中，60 分鐘後重試」與［立即重試］。完整訪問權限的確認框在驗證期間留著、按鈕轉圈，沒通過時同樣在框內說明，可以再按一次；開關只在 daemon 說好之後才打開。沒有可用的系統驗證時，加入的畫面多一句「這次沒有經過系統驗證」，打開完整訪問權限時跳出警告色的通知。
- 移除對話框：「從這台電腦移除「Zoe 的 iPhone」？」、勾選框「手機遺失：同時讓它登出」（預設勾選）、［取消］［移除］。登出對話框加一句「這台電腦配對的 2 支手機也會一起登出。」
- **選單列圖示**（開著時）：帳號清單下多一列「手機遙控：已連線」（短字同上表，`off` 時不顯示），點了開「設定 › 手機」（選單動作 `openPhoneSettings`）；有配對請求時那列改成「「Zoe 的 iPhone」要求配對」，圖示加一個點，點了開在那個要求上；有新手機登入會員時多一列「有新的手機登入了你的會員帳戶」，圖示也加點；不讓電腦睡著時再加一列「對話進行中，暫不睡眠」。殼的 `tray/model.rs` 訂閱 `remote.changed`。
- **IPC**（cm-proto 新的 `remote.rs`；每個方法都要加進 `shell/link/forward.rs` 與 `apps/desktop/src/ipc/methods.ts` 的 `PROTOCOL_METHODS`，模擬 daemon 也要實作）：

| 方法 | 參數 → 結果 |
|---|---|
| `remote.status` | — → `RemoteStatus {isEnabled, link: {state, retryAt?, since, reason?}, phones: PairedPhone[], pairing?, isKeepingAwake, phoneLimit, notices?: PhoneNotice[]}` |
| `remote.setEnabled` | `{enabled}` → `RemoteStatus` |
| `remote.reconnect` | — → `()`（`replaced`、`retrying` 時） |
| `remote.pairBegin`／`remote.pairCancel` | — → `{qr, expiresAt}`／`()` |
| `remote.pairAnswer` | `{allow, canUseFullAccess?}` → `PairingView`（允許先經系統驗證） |
| `remote.phoneSet` | `{phone, name?, canSend?, canAnswer?, canUseFullAccess?, canStartStop?}` → `PairedPhone`（打開任何一個開關先經系統驗證；開關一層疊一層，下面那層關著時回 `invalid_request`（`needs`）） |
| `remote.phoneRemove` | `{phone, signOut}` → `{isSignedOut}` |
| `remote.activity` | `{phone, limit?}` → `RemoteActivity[]` |
| `remote.noticeDismiss`／`remote.phoneSignOut` | `{device}` → `()`／`{isSignedOut}`（只接受 `notices` 裡的裝置） |

- 事件：`remote.changed`（整份 `RemoteStatus`）、`remote.pairing`（`PairingView {state: waiting|requested|paired|refused|expired|conflict, name?, platform?, appVersion?, check?}`）。會改變東西的方法（開關、配對的開始／取消／答覆、手機的開關與移除、提醒）只收 `gui` 用戶端（避免意外，不是安全邊界）；`qr` 只在 sheet 的記憶體，不寫 log。
- `link.reason` 說明 `idle`（`signedOut`、`noPhones`）與 `retrying`（`unreachable`、`serverBusy`、`deviceLimit`、`rejected`、`phoneRemoteOff`）的原因；`notices` 是「有新的手機登入了你的會員帳戶」（中繼的 `0x04`，自己剛配對的除外）與「手機遺失」沒能登出的手機，只在記憶體、最多 8 則，可從提醒直接「移除並讓它登出」或再試一次。已有 5 支手機時 `remote.pairBegin` 回 `phone_limit_reached`（`limit`）。

## 不讓電腦睡著

- **何時持有**：`phoneRemote` 開著、已登入、有配對過的手機，而且有任何一段對話的一輪正在進行（回覆中，或這一輪停在權限、問題、計畫卡上，停在卡上最多算 30 分鐘），或協作在做事（成員工作中、駕駛員回合中、駕駛員的本機工作在跑（從這一段開始有工作在跑時、最早起跑的那個算 12 小時：期間一直有工作在跑就不重算，之後再開的、或先開的停掉都不延長，全部停下後再開的才重新算；開發伺服器之類不會讓電腦一直醒著）；2026-12-05，每 60 秒再看一次）。最後一件結束 60 秒後才放掉（排隊的下一輪接著開始時不會一放一拿）；關開關、登出時立刻放掉。範圍見待決定 4。
- **macOS**：`IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleSystemSleep, …)`，名稱寫明是手機遙控（`pmset -g assertions` 看得到），`IOPMAssertionRelease` 放掉。只擋閒置睡眠：螢幕照常變暗；闔上螢幕（沒接外接螢幕時）、選單的「睡眠」、電量過低照樣睡。`IORegisterForSystemPower` 收到 `kIOMessageSystemWillSleep` 時對在線的手機送 `computer.changed {state: asleep}`（最多等 1 秒）再 `IOAllowPowerChange`，手機據此顯示「睡眠中」與最後上線。
- **Windows**：`PowerCreateRequest`（理由字串同上）＋`PowerSetRequest(PowerRequestSystemRequired)`，`PowerClearRequest` 放掉；`PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK)` 的 `PBT_APMSUSPEND` 同樣送 `asleep`。闔上與電源鍵照系統設定睡眠。**未驗證**：Modern Standby 的電腦上，這個要求擋不擋得住螢幕關閉後進入待機，要實機確認（可能還要 `PowerRequestExecutionRequired`）。
- FFI 只在 cm-platform 的 `power/macos.rs`、`power/windows.rs`（`#[allow(unsafe_code)]` 與 `// SAFETY:`），`remote/awake.rs` 只決定時機。

## 安全

- **被偷、沒鎖的手機**能做這支手機能做的一切：讀這台電腦所有帳號的對話、叫 Claude 做事，有「回答」時還能回答權限詢問、把對話切到 `acceptEdits` 讓它不經確認改檔案。內建的 `host` 伺服器讓每個帳號都能以這台電腦使用者的身分執行程式（`security.md`），所以這等於能在這台電腦上執行程式。緩解：手機的 App 鎖（預設開）；完整訪問權限預設關；任何一台電腦［移除…］並勾「手機遺失」，立刻斷線、刪金鑰並撤銷它的會員登入，伺服器關掉它的 socket，它對其他電腦也連不上（refresh 失敗，而登入碼只有電腦發得出），其他電腦在下一次對帳刪掉配對。手機不能移除電腦，也不能帶出新手機。
- **被入侵的中繼**看得到誰、何時、多大、哪支手機在用，以及推播的種類與時間；可以丟、延遲、重送、重排訊框，偽造 refusal 與 presence，阻斷服務。它看不到內容、偽造不了指令（AEAD；重送或重排的訊框直接讓 session 失敗），配對不了自己的手機（沒有 QR 的一次性祕密），冒充不了電腦（手機有 QR 裡的公鑰），解不開推播，也看不到對話 id（collapse id 經 HMAC）。
- **重放**：session request 解密前限頻，`pending` 在 hello 前什麼都不做、也不取代 `current`；配對請求的 offer 一次有效、2 分鐘；指令的 `key` 一小時內重送只得到同一個結果（`protocol.md`）；舊推播由手機丟掉 `createdAt` 比同一 collapse id 已顯示的還舊的。**降級**：`wireFloor`、`protocolFloor` 只升不降，refusal 只顯示。
- **打進終端機的文字**：手機的文字從不直接進 PTY，只走 daemon 的送出流程：`cm_chat_screen::input::sanitize_for_paste` 去掉控制字元（結束不了 bracketed paste，也不能當按鍵）→ 去掉開頭空白後以 `/` 開頭的回 `invalid_request`（`reason: slashCommand`，斜線指令只給宣告 `slashCommands` 的本機桌面）→ `input::as_prompt` 在開頭的 `!`、`#` 前加空白（不切到 bash 或記憶模式）。附圖只貼 daemon 自己產生的路徑；模型與模式只能從清單選，按鍵由 daemon 自己按；回答的 `note` 與「其他」走 bridge 的 `answer`，2,000 字內並去掉控制字元。
- **同一台電腦上的其他程式**：以使用者身分執行的程式連得上 daemon、可以自稱是 App，所以「只收 `gui`」擋不住它。讓手機進來或多做事的時機——產生 QR 碼（裡面有會員登入碼）、打開手機遙控、打開手機任何一個開關——因此要作業系統驗證使用者本人，由 daemon 自己要求、自己收結果（`protocol.md`〈系統驗證〉），那支程式沒辦法替使用者按下去；允許配對只收要求 QR 碼的同一條連線。它只能讓對話框跳出來，一次一個、60 秒、連續 3 次沒通過就暫停。開關與「關了手機遙控」存在鑰匙圈裡，改 `state.db` 給不了手機更多。檢查連線對端的程式簽章評估後沒有採用（App 沒有 hardened runtime，同使用者的程式能注入它；Windows 同使用者本來就能注入）。仍擋不住的：使用者自己在不明的對話框上驗證；這台電腦沒有可用的系統驗證時（退回 App 內確認，畫面與稽核標明）；能注入 App 或 daemon 程序的程式；Windows 上能寫認證管理員的程式（`security.md`〈2026-11-22〉）；macOS 上刪掉鑰匙圈項目（等於解除所有配對）。
- **QR 被偷拍**：偷拍的人也拿得到一次性祕密（伺服器文件 §9），名稱可以假冒，所以靠兩邊顯示的確認碼，與「兩個請求用了同一個 QR」就全部作廢。
- **稽核**：`remote_audit` 記配對的要求、允許、拒絕、逾時，系統驗證的結果（`presenceVerified`、`presenceUnavailable`、`presenceCancelled`、`presenceFailed`、`presenceTimedOut`、`presenceThrottled`），移除與作廢，session 建立與結束，以及每個會改變東西的遠端動作（送出、停止、回答與決定、切模式含完整訪問權限、切模型、開對話、開帳號）與結果。卡片的 `Answered.by` 另帶手機 id，桌面的對話寫「由 Zoe 的 iPhone 允許」。只記 id 與種類，不記內容，不進回報與備份。
- 遠端輸入一律檢查長度、格式與控制字元；回給手機的錯誤不含路徑與內部細節。電腦端的 `Channel` 只收 `MAX_PHONE_MESSAGE_LEN`（一個 256 KiB 的請求加標頭）以內的訊息，在第一個訊框就拒絕，緩衝隨訊框到達才長大。
- **握手綁定**：配對與 session 的 Noise prologue 含 wire 版本與開頭訊息的 tag，中繼改了版本位元組或種類，握手就失敗。這改變了握手的位元組：**手機與電腦必須同版**。
- **`Debug`**：請求、回應、事件、上傳、推播與配對的型別只印種類與長度，不印內文、名稱、圖與金鑰。

## 安全提案（未實作，待決定）

1. **確認碼改由完整握手推導**（2026-11-22 已實作，見〈配對流程〉第 4、7 步；原提案如下）。現在的 6 位數取自第一則握手訊息之後的狀態，內容全由發起方決定：偷拍到 QR、又看得到真手機確認碼的人，離線換暫時金鑰約 100 萬次就能湊出同一組數字（還要擋住真手機的請求，否則「兩個請求」會讓兩邊都作廢）。新流程（使用者看到的步驟不變，仍是核對 6 位數後在電腦上按允許）：
   - 手機送第一則（不變）→ 電腦**立刻**回第二則，帶新的暫時金鑰、不帶授權資料 → 兩邊握手完成，確認碼取自完整握手的雜湊。發起方必須先交出第一則才看得到電腦的暫時金鑰，無從挑選。
   - 使用者核對並按允許後，電腦才以加密通道送出 `ComputerGrant`（新 wire tag）；拒絕或逾時就丟掉狀態，不送任何東西。
   - API：`PairingRequest::finish` 拆成「讀第二則、得到確認碼」與「讀授權資料」；`PendingPairing` 多一步「回第二則」，`accept` 改為封授權資料。舊函式保留到兩端都換新版。
   - 遷移：prologue 改成 `pairing v2`、新增 tag；還沒發布，兩端同版一起換，不必相容舊流程。
2. **回答綁定使用者看到的內容**（2026-11-21 以較小的做法實作：`chat.command` 的可省略欄位 `seen`，雜湊由兩端各自從通知內容算出，見〈遠端方法與通知的實作〉；下面是原提案）。通知的「允許」只帶卡片 id。卡片 id 是 `request-<bridge 的序號>`，`bridge.py` 每次啟動從 1 數起，重啟後留在手機上的舊通知可能指到另一張卡（未驗證：聊天服務重啟後是否保留舊卡片）。做法：cm-remote 提供 `card_digest(card id, CardAsk)`（SHA-256：標籤、卡片 id、工具、完整輸入、`detailTotal`、選項）；推播加欄位 `0x8B seen`（32 位元組，0x80 以上，舊手機略過）；回答走新方法 `card.answer {chat, key, card, answer, seen}`，daemon 比對仍在等待的那張卡的雜湊，不符就回 `invalid{field: "seen"}`，已不在等待就回 `notFound{what: card}`。沒有直接做：`chat.command` 的本文是聊天合約的嚴格型別 `ChatCommand`（不能改），只加欄位放不進回答請求，必須新增方法與 `Computer` 的掛鉤。較小的替代：讓 bridge 的序號每次啟動帶隨機前綴。
3. **collapse id 改用每支手機的別名**。外層的 `<電腦 id>` 讓 Apple／Google 看得出兩支手機配的是同一台電腦。別名＝`HMAC-SHA256(配對時另給的別名鑰, "cm-remote collapse alias v1")` 前 16 位元組，寫法同電腦 id，外層格式不變；但手機要改成以別名找金鑰，`matches_collapse_id` 也不能再比對外層前綴與明文的電腦 id，兩端邏輯都要改，所以沒有直接做。別名鑰若用推播金鑰推導，輪替時別名會變、舊通知收不回，因此建議授權資料多帶一把固定的別名鑰。
4. **session id 綁進 prologue**。現在綁了版本與種類；session id 沒綁，中繼能把 session request 換個 id 重送（電腦會回答，但中繼沒有金鑰，接不下去）。要綁就得有收 session id 的新 `SessionRequest::start`／`accept_session`，兩端同時換。價值低，先不做。

## 不合的地方（伺服器設計與 cm-remote）

1. **單則 payload**：中繼最多 65,536 位元組，`cm-remote` 的 `MAX_PAYLOAD_LEN` 是 65,545（Noise 訊框 65,535＋10），送滿的 session frame 會讓伺服器以 1009 關掉整條 socket、所有手機一起斷。cm-remote 要讓 `Channel` 的每訊框上限可設（取 `hello` 的最大 payload 減 26），預設就不超過 65,536。
2. **丟訊框＝session 結束**：`undeliverable busy／rate_limited` 丟掉的訊框接不回來（Noise 的隱含 nonce，沒有重送），電腦必須自己控速與開視窗（〈連線〉）。伺服器不必改，但它文件裡「由端對端協定重送」應改成「端對端重連」。
3. **QR 內容**：伺服器要 QR 帶伺服器網址、登入碼、電腦的裝置 id、公鑰與一次性祕密，`PairingOffer::encode` 只有後兩者而且長度固定。cm-remote 要加 `PairingInvite`（新前綴的欄位格式，手機核心用同一份解析）與確認碼函式。
4. **推播**：`PhoneHello` 沒有語言，daemon 靠 `push.setPrefs`；伺服器的 `collapseId` 只收 `[A-Za-z0-9._-]`，cm-remote 的 `Text::Token` 允許所有可列印 ASCII，應收窄成同一組；`Text::Free` 的標題與內文沒擋控制字元，daemon 先清，cm-remote 也該擋。
5. **睡眠中、沒開手機遙控**：app-model 有 `asleep`、`remoteOff`，presence 只有在不在線；第一版靠電腦斷線前在加密通道說的最後一句，當時沒連著的手機只看得到離線。要讓它們也知道，伺服器可加一個裝置自設、斷線後保留的狀態位元組（選配）。
6. **即時動態**（2026-12-10 已解決）：伺服器加了 `POST /v1/live` 與 `liveactivity` 推送，內容端對端加密，不必選 B 的「沒有內容」（〈通知〉的「鎖定畫面的即時動態」）。
7. **大附圖**：`protocol.md` 的 `AddChatImage` 一次帶 base64 的 8 MiB 圖，超過 cm-remote 一則 8 MiB 的上限，也違反分頁；改成〈遠端方法〉的分段上傳。
8. **手機說不出終端機在等什麼**（2026-11-22）：`ChatNeed::Terminal` 只有 `reason`，手機說得出「要到電腦的終端機核准」，說不出是哪個工具、哪個指令；引擎其實知道進行中的那個呼叫。要讓手機說得出，`cm-chat-proto` 的 `Terminal` 可加可省略的 `tool`、`subject`（同 `Approval`，照手機的遮蔽規則截短）。另外 Claude Code 在外掛 `hello` 之前停在自己的對話框時，引擎目前沒有任何需要可報；要報就得讓引擎在等 `hello` 時也讀畫面底部的對話框（現在只在切換時讀），並給 `Terminal {reason: dialog}`。兩項都要動共用協定或引擎，這次沒做。
9. **帳號總覽串流的起點**（2026-11-22 已修）：原本 `accounts.watch` 的串流在背景讀第一份總覽當比較基準、而且在背景才開始聽變化，手機隨後的 `accounts.overview` 若比基準早讀到，中間那次變化要等那個帳號再變才送到。現在 `accounts.watch` 回答前就開始聽，串流第一次被叫醒時不比對、整份送出（電腦與每個帳號各一則），之後才只送不同的。代價是每次 `accounts.watch` 之後第一次有變化時多一批事件（重複的無害）。單元測試 `remote/api/accounts.rs` 的 `the_first_reading_after_watching_goes_out_whole`。
10. **狀態變了，開著畫面的手機不知道**（2026-11-22 已修，手機核心報告 J4）：電腦上關掉新版對話引擎、伺服器暫停它、資料夾不見時，正開著一段已結束對話的手機收不到新的 `cannotResume`，打字前仍顯示可以接，送出才被拒。現在原因一變就補送 `statusChanged`（〈手機接續已結束的對話〉的「原因變了就說」）；進行中的對話與開新對話畫面要的 `chatStartBlocked` 本來就在 `computer.watch`、`accounts.watch` 上。整合測試 `tests/remote_chats/links.rs`。
11. **接續的回答丟了，重送不知道模式換了**（2026-11-22 已修，手機核心報告 J3）：同一個 `key` 重送 `chat.resume` 回的是「本來就在跑」加送訊息的結果，沒有第一次的 `mode`、`previousMode`（`remote/api/deferred.rs` 的 Running 分支固定給 `previous_mode: None`）。現在重送回第一次的完整回答（〈手機接續已結束的對話〉的「同一個請求重送」）。整合測試 `tests/remote_chats/resumed.rs`，單元測試 `remote/api/kept.rs`。
12. **以不是持有它的帳號打開對話，事件會斷**（2026-11-22 已修，手機核心報告推測、已重現）：串流以手機請求的 `ChatRef` 當鍵，聊天服務的批次帶持有它的帳號，`Streams::chat_events` 找不到就停止跟隨，舊手機以帳號 B 打開帳號 A 正在跑的對話後只看得到快照。重現：共用資料夾、兩個帳號，手機以 B `chat.open` A 的分頁正跑著的 session，之後 Claude 回覆，手機 10 秒內一則事件都沒收到（修正拿掉時 `links.rs` 的 `a_conversation_opened_under_the_account_that_only_shares_it_goes_on_streaming` 逾時失敗）。現在每一批改用手機開啟時的名稱。新的手機核心看到快照帳號不同就改用持有者重新追蹤，本來就不受影響。
13. **`account.stop` 沒有冪等鍵**（2026-11-22 已修）：回答在路上丟了，手機沒辦法安全重送。現在可以帶 `key`（〈帳號總覽〉的「停止帳號」）。單元測試 `remote/tests/accounts.rs` 的 `a_stop_sent_again_with_its_key_gets_the_first_answer`。
14. **資源數字分不出「不知道」**（2026-11-22 已修）：`AccountResources` 的 `cpus`、`memoryLimit`、`diskSize` 不知道時是 0。現在省略（舊手機的解讀有預設值，讀成 0，和以前一樣）。
15. **關掉分頁的對話從手機清單消失**（2026-11-22 查明，手機核心報告第 4 節第 5 點）：只有假環境如此。`recent` 只從 Claude Code 的紀錄（對話庫的 `<專案代碼>/<session>.jsonl`，與帳號的私人區）列出；`chatHost.end` 會連同 host 的資料夾與它保管的 `conversation.json` 一起刪掉，所以關掉分頁後要靠紀錄。真環境裡 Claude Code 自己寫紀錄、帳號預設開著對話同步，這台電腦讀得到，有人說過話的對話關掉分頁後留在 `recent`（`links.rs` 的 `a_conversation_whose_tab_closed_stays_listed_with_its_record`）。假環境原本三樣都沒有：劇本不寫紀錄、種下的帳號關著同步、模擬的 Linux 列不出任何對話，所以那段對話一關就不見。現在劇本在有自己的家目錄（`CM_USER_HOME`）時會寫紀錄、種下的帳號開著同步（〈假環境的劇本對話〉）。兩種環境都一樣的：沒有人說過話的對話（只有 `hello`、沒有任何 `user` 訊息）不算對話，關掉分頁後本來就不列，和 App 的列表相同；手機核心的 B8 若沿用「只說 hello 的分頁」，關掉後仍不會出現在清單。

## 相依與分包

- 第 1 階段：`ChatHost` 讓對話在 App 關掉後繼續；E 的端對端測試與實際使用都要它，D 不用。
- 第 2 階段：cm-proto 的 `chat` 模組，以及 daemon 聊天服務的行程內介面 `open(viewer, …)`、`list`、`items`、`item_text`、`image`、`add_image`、`start`、`command(viewer, …)` 與狀態變化的廣播（含檢視者登記、卡片留在聊天、Rust 讀歷史、依畫面送出與切模式）。E 與 D 的 `awake.rs` 只呼叫它、不經 IPC，在它完成前對假的介面開發。`chat` 模組要多的 `Viewer::Phone`、`Answered.by` 的手機 id、分段的 `addImage` 由第 2 階段的負責人加。
- 伺服器：中繼已有（D 可以開始）；登入碼要等它下一輪（配對的端對端測試），推播同樣（通知的端對端測試）。

| 包 | 負責的檔案 | 內容 | 依賴 |
|---|---|---|---|
| A 合約 | `crates/cm-proto/src/remote.rs`（新）與 `method.rs`、`event.rs`、`lib.rs` 的加入；`crates/cm-model/src/preferences.rs` | `remote.*` 型別、遠端方法的 body 型別、`phoneRemote` | 最先，第 1 天交出 |
| B cm-remote | `crates/cm-remote/` | 訊框上限、`PairingInvite`、確認碼、文字檢查（〈不合的地方〉1、3、4） | 無；格式和手機核心一起定 |
| C 平台 | `crates/cm-platform/src/power/`（新）、`secrets.rs`、`secrets/{store.rs, memory.rs}`、`windows/secrets.rs` | 防閒置睡眠、睡眠與喚醒通知、`remote:pairings` 項目 | 無 |
| D 連線與配對 | `remote/` 除了 `api/`、`push/` 的全部；`auth/mod.rs` 的 `relay_access`；`crates/cm-store/src/remote.rs` 與遷移 `0049`；`dispatch.rs`、`daemon.rs`、`startup.rs` 的接線；`crates/cm-daemon/tests/remote.rs`（假中繼加 cm-remote 的手機端） | 〈模組與資料〉〈連線〉〈配對流程〉〈不讓電腦睡著〉 | A、B、C 的介面；`awake.rs` 另需第 2 階段的狀態廣播 |
| E 遠端方法與通知 | `remote/api/`、`remote/push/`；`crates/cm-daemon/tests/remote_api.rs` | 〈遠端方法〉〈通知〉 | A；D 的 `Peer` 介面第 1 天約定；第 2 階段 |
| F 殼與畫面 | `shell/link/forward.rs`、`shell/tray/`；`apps/desktop/src/ipc/{methods.ts, types.ts, mock/}`；`apps/desktop/src/features/phoneRemote/`（新）、`features/settings/{sections.ts, SettingsPage.tsx}`、`features/auth` 的登出對話框、i18n；`docs/ux/{screens.md, glossary.md}` | 設定 › 手機、選單列 | A；先對模擬 daemon |

順序：A、B 第 1 天 → C、D、E、F 同時 → 接上第 2 階段與伺服器的登入碼、推播 → 實機清單（兩支手機與桌面同看、卡片先答為準、離線與重連、闔上螢幕、Windows 睡眠與 Modern Standby、移除與遺失、登出作廢）。`docs/architecture.md` 的資料位置、`docs/protocol.md` 的 `remote.*`、`docs/security.md` 的新段落由主代理寫。

## 遠端方法與通知的實作（電腦端，2026-11-21）

**與聊天服務的介面。** `remote/api/chats.rs` 的 `Chats` 是第 2 階段 `ChatService` 的子集，daemon 用的是 `remote/api/chat_service.rs` 的 `ServiceChats`（合併後接上，見本節最後）：`open(viewer, OpenChat) → (ChatOpened, ChatFeed)`（丟掉 `ChatFeed` 就是離開）、`list`、`items`、`item_text`、`image`、`add_image`、`start(viewer, StartChat)`、`command(viewer, ChatCommand)`、`subscribe()`（`Listed`／`Gone`），另加 **`current(chat) → ChatState`**（當下的 `status`、`controls`、等待中的卡片與其 `since`、排隊中的訊息全文 `queued`、最後一行），把關與通知都靠它；合併時由執行者的狀態提供。檢視者是 `PhoneViewer{phone, name, capabilities}`（id `phone-<id>`，`ViewerRef` 帶配對時的名稱），合約能力是 V1、沒有斜線指令；沒有完整訪問權限開關時也沒有 `fullAccess`，引擎自己也會擋 `bypass`。帳號、資料夾、帳號選項與頭像由 `machine.rs` 的 `Machine` 提供（daemon 版在 `machine_daemon.rs`：讀 `instance.list`／`folder.list`，資料夾以 `f<uuid>` 為 id，路徑不出電腦；帳號選項是共用協定的 `AccountOptions`，`account.options` 由 `Session` 的 `Computer::account_options` 回答，哪些模式危險、這支手機選不選得到由 dispatcher 標）。`NoChats`（清單是空的，其他回 `unsupported`）只剩給只測連線的測試用。

**帳號的頭像與能不能開對話（2026-11-22）。** 帳號清單（`computer.get`）與帳號變更事件（`computer.watch` 的 `accountChanged`，每次都是整份帳號）多兩個可省略欄位，舊手機略過：
- `avatar`：頭像的版本（`instances.avatar`，PNG 的 SHA-256 前 16 個十六進位字元）；沒有頭像時省略。`instance.setAvatar`／`clearAvatar` 送出 `instance.changed` 時，daemon 重讀那個帳號，有變就送 `accountChanged`（改名、換顏色同樣會送；新帳號送 `accountChanged`，移除的帳號送 `accountRemoved`）。
- `chatStartBlocked`：**0.1.56 起一律省略**（只剩 daemon 的引擎，伺服器的暫停也拿掉，`docs/daemon-chat/stage2.md`〈遷移與回退〉；值留在 `cm-remote` 的型別給舊手機）。以前的規則：`engineOff`（新版對話引擎沒開：偏好或建置預設）或 `enginePaused`（伺服器的 `disabledFeatures` 暫停了它）；可以開時省略。手機開的對話一定跑在 daemon 自己的引擎上，電腦這時新開的分頁也走舊引擎（手機只能看、不能傳），所以這是整台電腦的狀態，每個帳號都帶同一個值；已經在 daemon 引擎上跑的對話不受影響，照常能傳。偏好 `chatEngine` 或伺服器的旗標一變（`EngineSwitch::changes`），daemon 對每個帳號送 `accountChanged`。`chat.start` 這時回 `unsupported`，`what` 就是同一個字（`ChatStartBlock::of_error`）。
- `account.avatar {account, version?}`（要「看」，算一般請求的頻率）：只收這台電腦有的帳號（沒有回 `notFound{account}`），路徑只由帳號 id 組出、`version` 只拿來比對（1–64 個英數字，不合回 `invalid{field: version}`）。讀 `instances/<id>/avatar.png`（不跟隨連結、2 MiB 內、必須是 PNG），取中央的正方形縮到邊長最多 192 像素（`AVATAR_SIDE`），重新編成 PNG（只有 IHDR、IDAT、IEND，不帶任何中繼資料）；超過 96 KiB（`MAX_AVATAR_BYTES`，base64 後約 128 KiB，在一則 256 KiB 的回應內）時改成鋪在白底上的 JPEG，品質 85、70、55、40 依序試。縮圖以版本為鍵留在記憶體（每個帳號一張）。沒有頭像、讀不到或縮不了時回空的（`{}`），日誌只記帳號 id 與錯誤種類。
- 手機核心：`computer.get` 與每則 `accountChanged` 的 `avatar` 和自己存的版本不同時才叫 `account.avatar`（帶自己存的版本）；回 `{version}` 表示不用換，`{}` 表示沒有頭像（顯示字母色塊，等 `avatar` 再變才重取），有 `picture` 就以 `version` 為鍵存下。舊電腦的 `methods` 沒有 `account.avatar`，也不會帶 `avatar`。

**帳號選項的來源（2026-11-22；模型 2026-12-22 改）。** `account.options` 不讀 CLI 的設定檔，手機問的時候也不為此啟動 `claude`：模型是 daemon 最後一次從帳號的 Claude Code 讀到的清單（`docs/engines.md`〈模型與思考強度〉），模式在 `chat/known_controls.rs`（重新啟動時從保管的對話讀回）：
- `models`：帳號用的引擎現在的清單，和 App 的選單同一份，舊模型（`isOlder`）不給；`model`：這個帳號沒指定模型的新對話（啟動時沒有 `--model`、之後也沒人換過；接續的對話用它原本的模型，不算）CLI 實際用的模型，還沒有這種對話時是清單說的預設。CLI 回報的完整 id（`claude-opus-5-6`）是清單裡某一列代表的模型時給那一列的代號，不多一列；不在清單裡的補上一列，名稱依規則寫成「Opus 5.6」（`[1m]` 加「(1M context)」；寫不出名稱的維持代號）。對話快照與 `controlsChanged` 給手機的 `controls.models`、`controls.model` 也這樣處理（`remote/api/model_names.rs`、`shown/controls.rs`），所以手機的模型按鈕寫得出名稱。
- `mode`：使用者在這台電腦最近一次開新分頁時用的模式（0.1.56 以前只算以新引擎開的）（App 的資料夾記住的模式，經 `chat.start` 帶來）。daemon 重新啟動後、還沒有新分頁之前，從它保管的對話設定讀回（`chat/known_recall.rs`：每個帳號最新建立的 host 裡、分頁自己開的新對話的 `conversation.json` 的 `launch.mode`；手機開的、接續的、分岔的、子對話不算，`record` 是 `madeFor: phone` 或 `origin: phone` 的 host 不看；只讀 daemon 自己的檔案、不刪任何 host）。沒有時，帳號開了 Claude 啟動參數 `skip-permissions` 就是 `bypass`；都沒有就省略。手機沒指定模式時照〈第二層把關〉的「開新對話的模式」：用得了這個預設就以它開，用不了（例如預設是 `auto`、手機沒有完整訪問權限）就以 `default` 開。
- 拿不到的：舊引擎分頁的模型與模式（只在 App 裡，0.1.56 起沒有這種分頁）、CLI 自己設定檔裡的預設模式。帳號從來沒啟動過、清單還沒讀到時，`models` 是不帶版本的 Opus、Sonnet、Fable、Haiku。

**同步的 `Computer` 與要等的工作。** `Dispatcher` 同步呼叫 `Computer`；要等聊天服務或 daemon 的方法留下一個工作（`PhoneSession::defer`），在 session 自己的任務裡跑，結束後喚醒 actor，`Live` 再補上 `Dispatcher` 在同步路徑上會做的事（`chat.open` 的串流編號、`computer.get` 的方法表與開關、沒有「看」時清空帳號），編碼後 `Serving::finish`。同一支手機的 `chat.command` 依到達順序一個一個做；其他工作並行（最多 16 個）。session 結束時所有任務一起取消。

**第二層把關（`gate.rs`，執行前讀聊天服務當下的狀態與檢查器裡最新的開關）。** 模式與回答要哪些開關，一律呼叫共用協定的 `check_in_mode`（以 `mode_now`：切換中的目標比目前的要求更多時取目標，順序是完整訪問＞回答＞一般；不在執行或還不知道時是 `Unknown`）、`check_start_mode`、`mode_needs_full_access`、`mode_needs_answer`；daemon 不另存一份規則。`account.start`、`folder.list`、`account.options`、上傳圖片也以 `Method::capabilities()` 對最新的開關再查一次。

| 情況 | 需要 |
|---|---|
| 任何動作 | 共用協定 `check_in_mode` 的開關（送訊息、回答都要「看」；對話當下是 `auto`、`bypass`、不認得或還不知道的模式時，送訊息要「回答＋完整訪問」，拒絕、繼續規劃以外的回答要完整訪問；`acceptEdits` 時送訊息要「回答」；帶選項的允許與 `allowSession` 要「回答＋完整訪問」）。只因為模式還不知道（電腦開的對話沒指定模式，`claude` 還在啟動）而不夠的回 `busy`，手機稍後再試，不說缺完整訪問 |
| 開新對話的模式 | 共用協定 `check_start_mode`，以實際要用的模式；`Unknown` 一律拒絕。沒指定時是帳號預設（`account.options` 的 `mode`）；這支手機用不了那個預設（例如預設是 `auto` 而手機沒有完整訪問權限），或預設不明而手機沒有完整訪問權限時，改以 `default` 開（2026-11-22 起，原本是拒絕）；預設不明時有完整訪問的手機以最危險的計。檢查過的模式明確帶給聊天服務（帳號預設是 `bypass` 時除外），開始前帳號預設改了也照檢查過的開。手機自己指定的模式照指定的檢查，不夠就拒絕 |
| 回答卡片 | 卡片仍在等待、可在手機回答（`is_answerable_away`；和 Codex 的對話、手機又拿到 `codex` 時是 `is_answerable_by`）、答案種類與選項屬於這張卡、問題的標籤是列出的；計畫的 `then` 必須是卡片列出的 |
| 這支手機收過這張卡的通知 | 卡片內容雜湊（`card_digest`：卡片 id＋完整 `CardAsk`）與通知時相同，且卡片不是通知之後才出現的；不符回 `invalid{field: "seen"}`。手機打開對話查看不會清掉這筆紀錄（只有通知收回時才清），所以從通知回答前先看一眼的手機也照這筆比對 |
| 回答帶 `seen` | 必須等於電腦記下的這張卡最近一則通知的 `SeenDigest`；沒有紀錄（例如 daemon 重新啟動過）或不符回 `invalid{field: "seen"}`。沒帶 `seen` 的舊版手機照上一列 |
| `setModel`、`setMode` | id 在對話 `controls` 的清單裡 |
| `chat.start` | 資料夾在 `folder.list` 裡；模型在帳號清單裡（不知道清單時只收預設）；沒指定模式時照上一列 |
| `unqueue` | 只收 `isBackToBox: true`；那則訊息要在 `queued` 裡（否則 `notFound{item}`），而且 `limits::withdrawal_fits` 放得下，放不下回 `tooLarge{field: "text"}`，不呼叫聊天服務、不動佇列 |

**檢查與執行在同一步（`command.rs`）。** 遠端層檢查完，把當時看到的模式、切換中的目標，以及回答的那張卡的 `CardAsk`（`cm_chat::conversation::Checked`）連同指令交給聊天服務（`ChatService::command_checked`）。引擎在處理這個指令的同一步先比對（`conversation/checked.rs`）：模式或切換目標不同就回 `modeChanged`，等待中的卡片內容不同就回 `cardChanged`，什麼都不做。遠端層收到 `modeChanged` 就照新的狀態重新檢查（最多 3 次，之後回 `busy`），所以在電腦上剛好切到完整訪問時，沒有完整訪問的手機得到 `notAllowed{fullAccess}`，訊息不會進到那段對話；`cardChanged` 回 `invalid{field: "seen"}`。桌面的指令不帶 `Checked`，照舊。

**手機看得到什麼，第二道把關（`shown/`）。** 聊天服務以手機檢視者過濾之後，遠端層把快照、補事件、串流事件、往上翻的歷史與 `alreadyAnswered` 的項目逐一重新組出，只放 `protocol.md`〈只給桌面的欄位〉表裡手機看得到的欄位（權限卡的 `detail` 整段保留），串流片段只留這支手機看過、正在串流的 Claude 回覆的；`chat.itemText` 先查項目，只有人說的話、Claude 的回覆、權限卡、計畫卡讀得到全文；`chat.image` 只收人附的圖的 id。被擋下的不會叫到聊天服務。`remote/tests/shown.rs` 以一個什麼都不過濾的假聊天服務逐條證明。

手機訊息（送出與開新對話）中，開頭或空白後的 `@` 提及若指向絕對路徑、`~`、含 `..`、含 `:`（MCP 資源、磁碟代號、網址）、控制字元或 `%`，在 `@` 後插一個空白使它失效（`text.rs`）；工作目錄內的相對提及不動。每個會改變東西的動作（送出、停止、回答、切模式／完整訪問、切模型、開對話、開帳號）寫一筆稽核（只有 id 與種類，結果 `succeeded`／`refused`／`failed`），第一層就被擋下的也記 `refused`。

**通知（`push/`、`actor/push.rs`）。**

- 觸發：需要你（核准、提問、計畫、終端機對話框）5 秒後仍是如此；變成 `idle` 且 `isUnseen`、而這次沒看過的結束還沒說過＝完成，不看之前有沒有顯示工作中（一秒內結束的一輪在清單上看不到「工作中」；`isUnseen` 只在一輪結束時變成有、下一輪開始或被看過時才變回沒有，所以一直沒看過就是同一次結束，只說一次，之後的 `/compact`、別的斜線指令、背景代理的請求處理完都不再說；重建或［繼續］的對話在交回引擎前狀態就維持未讀，不會因此再算一次，見 `chat/runner/apply.rs`）；變成 `failed`＝失敗；需要的東西被處理或對話被看過＝收回（只送給收過的手機）。
- 不推：任何一支手機以仍在的連線把那段對話設為前景（`viewer.visible`）；偏好關掉的種類；`push_state = unregistered`。「需要你」一律推，人在電腦前也推（2026-11-23 產品負責人改定，取代決定 3B 的這一半：坐在電腦前用別的 App 時，手機也要知道）。人在電腦前只擋「完成」與「失敗」，由 `push/desk.rs` 的 `AtDesk` 判斷：App 有視窗位置（分頁或列表的預覽）以 `chat.watch` 看著那段對話（聊天服務分開數桌面與手機的檢視者），而且系統說 2 分鐘內有鍵盤或滑鼠輸入（cm-platform 的 `since_last_input`：macOS 讀 `IOHIDSystem` 的 `HIDIdleTime`，Windows 用 `GetLastInputInfo`；讀不到算不在）。在電腦上回答後，手機上的通知照「收回」的規則拿掉。模擬執行環境的輸入是測試給的（`cm_daemon::testing::touch_the_computer`）。
- 推之前才讀對話當下的樣子（`Chats::current`，在 actor 外讀完再交回），所以卡片、模式與最後一行是那一刻的。`/clear` 接班者的項目帶 `previous` 時，被接替的那段照「不再進行」處理（收回、不再算一輪）。
- 節流：同一段對話每支手機 30 秒一則，期間的變化併成最後一則（包括收回）；每支手機 24 小時 300 則，超過的丟掉並記一行數量；整台電腦每分鐘 50 則，超過的等有空位。ttl：需要你 6 小時、完成 1 小時、失敗 6 小時、收回 1 小時。
- 內容：卡片原樣交給 `PushMessage::build`（只有 Codex 的指令先拿掉它自己的資料夾，見〈Codex〉的「允許」），它從完整輸入（`detail`）寫指令，不完整就標成截斷、不給「允許」。daemon 再查一次（`allow.rs`）：「允許」只在完整輸入是一行、512 位元組內、清理前後完全相同、沒有 `detailTotal`、不是寫檔工具（`Write`、`Edit`、`MultiEdit`、`NotebookEdit`），建好的訊息確實顯示完整輸入，而且手機按下去的回答（允許這一次）在對話當下的模式過得了共用協定的 `check_in_mode` 時保留：`auto`、`bypass` 的對話裡沒有完整訪問權限的手機只有「拒絕」，`acceptEdits` 照常。fallback 依手機語言（繁中、簡中、日文，其他英文）：「等你核准：<指令> · <標題> · <帳號> · <電腦>」。手機在這次 daemon 啟動後還沒送過偏好時，用資料列記的種類、語言與要不要細節（從沒說過的手機不帶細節）。
- collapse tag：`base64url(HMAC-SHA256(collapseSalt, computerId‖對話 UUID))` 前 22 字（沒有對話時用帳號 UUID）。
- 伺服器回 `push_not_registered` 或 404 → `push_state = unregistered`，手機下次 `push.setPrefs` 才恢復（`ok`）；`push_unavailable`、`push_failed`、`rate_limited` 不重試，只計數。
- 推播金鑰：連線建立後，若 `offered` 還在或 `current` 滿 30 天，先把含 `offered` 的金鑰寫進鑰匙圈，成功才送出（記 rotation id）；收到 `PushKeyAccepted` 且 id 相符才在複本上 `confirm`、更新 `rotatedAt`，寫入成功才換掉，並記稽核 `pushKeyRotated`。

**連線與本機的把關。** 手機在 hello 之後才算在線（中繼重放 session 請求不再讓它顯示在線）。握手額度：未配對的來源共用每分鐘 60 個，已配對手機的裝置只受它自己的每分鐘 20 個限制。會改變東西的 `remote.*`（`setEnabled`、`pairBegin` 的 QR 全文、`pairCancel`、`pairAnswer`、`phoneSet` 的改名與三個開關、`phoneRemove`、`noticeDismiss`、`phoneSignOut`）在 `remote/handlers.rs` 的同一處檢查，只收 `gui` 用戶端，其他回 `invalid_request`（`method`）並記稽核 `localRefused`；顯示 QR 記 `qrShown`，開關完整訪問記 `fullAccessGranted`／`fullAccessRevoked`。用戶端種類是對方自稱的，所以這仍只是避免誤用。`remote.phoneRemove` 的 `signOut` 省略時為 `true`，「設定 › 手機」的確認也預設勾選。新手機登入的通知（中繼的 `0x04`）放進 `RemoteStatus.notices` 的 `newPhone`（最多 8 則，只在記憶體）。

**不讓電腦睡著。** `awake.rs` 的 `ChatTurns` 跟著聊天服務的 `Listed`／`Gone`：`replying` 是回覆中的對話數，`waitingSince` 是停在卡片上最近的開始時間；與手機 5 分鐘內的請求一起交給既有的 `AwakeRule`。

**配對撤回。** 等待允許的配對收到中繼的 `0x08` 時，只在來源是發起請求的那台裝置、而且 `PendingPairing::is_withdrawn_by` 相符時才結束：`PairingView` 變成 `withdrawn`（`remote.pairing` 與 `remote.changed` 照舊送出），記稽核 `pairingWithdrawn`，沒有手機時連線回到 `idle`；QR 碼已在收到請求時用掉，畫面顯示「手機已取消」與［重新產生］。其他裝置送的、別的請求的、被改過的撤回都不算，也不回任何東西。

**接上聊天服務（2026-11-21）。** `ServiceChats` 以 `ChatService` 實作 `Chats`：手機以 `Viewer::Phone{phone}`（id `phone-<id>`、配對時的名稱、V1 能力，有完整訪問權限開關才有 `fullAccess`）開啟、讀頁、讀全文、上傳圖片、開對話與下指令，所以去掉只給桌面的欄位、卡片的 `answered` 帶手機都由聊天服務做。`current(chat)` 由 `chat/current.rs` 的 `ChatNow` 提供：快照的狀態、`controls`、等待中的卡片與出現時間、已不再等的卡片 id、最後一行，以及執行者的 `waiting()` 給的排隊訊息全文（依 `key` 對上檢視者看到的預覽）。

- 一則回答塞得進手機：快照超過一則回答時從最舊的項目少給（等待中的卡片不拿），`earlier` 改成記憶體的 `o<order>` 或紀錄的 `hb.<item>`；`chat.open` 帶 `after` 拿到的事件頁太大時改給快照；`chat.items` 每頁最多 50 項、放不下就減半重讀；`chat.list` 的 `recent` 每頁最多 50。
- 卡片已被別的檢視者答過（`ChatState.settled`）時，第二層把關讓回答過去，聊天服務不做任何事、回 `alreadyAnswered` 與現在的卡片，手機因此知道是誰先答的；不認得的卡片仍回 `notFound{card}`。略過整張問題卡仍只給桌面。
- 手機開的對話：`chat.start` 不帶 `host`，聊天服務在帳號共用的資料夾自己開 host（`record` 為 `{"madeFor": "phone"}`），結束且 10 分鐘沒人看、被放掉時一起移除（`chat/phone_hosts.rs`）；App 把它接成分頁後就是 App 的。
- **電腦與手機同時在同一段對話上**（2026-11-22，`stage2.md`〈一段對話一個程序〉）：一段對話只有一個 `claude`。電腦的對話列表上，手機開的對話顯示執行中、記號與手機徽章，點一下就接成分頁：分頁看的就是手機在看的那一段、接上同一個終端機，兩邊都能送訊息、回答、停止、切模式，卡片誰先答算誰的、另一邊立刻收到 `alreadyAnswered` 或卡片的變化。App 不論引擎開關、不論從哪個入口，都不會為它另起 `claude` 或 `--resume` 第二份（daemon 也會拒絕：`conversation_in_use`，`place: daemon`）。關分頁時對話交還給背景服務、繼續給手機用；電腦分頁自己開的對話，關分頁照舊結束，手機立刻看到 `ended`。
- **提問與核准一定是卡片（2026-11-22 查明）**：手機開的、電腦分頁開的、電腦接上手機開的對話，提問（`AskUserQuestion`）、計畫核准與權限詢問都由 `cm` 外掛的 hook 交給橋接程式，daemon 做成卡片，手機與電腦都看得到、誰先答算誰的，答案回到外掛成為 hook 的結果。daemon 只對橋接程式送 `view: chat`，桌面切到終端機窗格也不交出（`stage2.md`〈檢視者與卡片〉），所以不會因為檢視者是誰而退回終端機。2026-11-22 真機上「提問、核准都變成要到電腦上處理」的原因不在這條路，而是 Linux 裡有 managed settings：「編譯在哪裡跑」把它的 hook 寫成 managed settings 的 drop-in，Claude Code 的內建安全外掛因此排到最外層，把這些 hook 事件送過使用者層的 `cm`（`docs/host-builds.md`〈為什麼不用 managed settings〉）。改成每個工作階段自己帶之後恢復。`tests/remote_chats/real_plugin.rs` 以真的外掛（`tests/real_plugin/claude.mjs` 依外掛的型別與測試扮演 Claude Code）、真的 `bridge.py`、這支安裝程式佈置的 Linux 與 daemon 的執行者，確認上面三種卡片在手機與電腦出現、答案回到外掛、沒有任何一個留給終端機；Linux 裡有 managed settings 時則重現真機的樣子。
- **等太久轉到終端機**（2026-11-23）：Claude Code 給外掛每個 hook 的時間有限（2.1.330 是 1200 秒，算進等橋接的時間），超過就跳過 hook、改在終端機顯示自己的選單；之前卡片會留在手機與電腦上，回答沒人接（真機上一個多小時後回答，電腦毫無反應）。現在外掛在時限前 60 秒收回卡片（`permission_cancel {reason: expired}`）並交給終端機的選單，橋接發現某張卡 60 秒沒有人來問答案（hook 被跳過、當掉或 `claude` 結束）也自己收回；不替使用者回答或核准。交給外掛的回答，橋接再留 60 秒：外掛那次沒收到時再問一次還拿得到，按了停止才忘掉。daemon 把卡片改成 `inTerminal {isExpired: true}`，對話的需要改成 `terminal {reason, isExpired: true}`（狀態照卡片種類是 `needsAnswer`／`needsPlanReview`／`needsApproval`，`cannotSend: inTerminal`），5 秒後推一則「需要你」，取代原本那則卡片推播（之前的「允許」按鈕跟著消失）。之後才到的回答，不論手機或電腦，一律回 `busy {reason: expired}`、不送到橋接；剛好在收回那一刻送出、橋接已不收的回答，橋接回 `answer_refused`，卡片同樣改成已轉到終端機。到電腦上這段對話的終端機回答後，Claude 照常繼續（`tool_end`／`text`／`turn_end` 讓需要消失），手機與電腦自動回到進行中。設計與實測見外掛 README〈When nobody answers in time〉、`tests/remote_chats/real_timeout.rs`。
- **只有終端機能回應的詢問**：Claude Code 自己的權限對話框出現、外掛的權限 hook 卻沒被叫到（組織的託管設定讓內建安全外掛把事件送過使用者層的 `cm`，見 `docs/organizations.md`〈問題〉；或其他原因讓 `classic.PermissionRequest` 沒有到外掛）時，沒有卡片，外掛以 `attention {reason: permission}` 告知（約 6 秒，或 Claude Code 的通知事件；提問與計畫是工具開始 1.5 秒後外掛自己的 hook 還沒被叫到，`reason: question`／`plan`，`skipped: true`）。手機看到的是 `need: terminal {reason: permission}`、狀態 `needsApproval`，推播是 `NeedsYou`。電腦上打開這段對話就接上同一個終端機，在那裡回答；回答後 `tool_end`／`turn_end` 讓需要消失，手機跟著更新。Claude Code 準備好（外掛說 `hello`）之前就停在對話框（例如信任資料夾）時，第一則訊息在佇列等，手機看不出原因（見〈不合的地方〉8）。
- 舊方式（App 自己的引擎，0.1.56 以前）開著的對話：只在 `recent`；開啟得到紀錄的快照加 `cannotSend: inUse`，指令回 `busy{inUse}`（daemon 從那個分頁的 bridge 說的 `hello`，或之後帶 session 的 `turn_start`，知道它跑哪段 session；外掛報到前以它的 `claude` 啟動時的 `--resume`／`--session-id` 為準；不論手機以哪個帳號問）。分頁還沒說 `hello`、`claude` 也不是以指定的 session 啟動時（新對話啟動中、外掛沒連上），快照另問那個帳號的 Linux 開著哪些 Claude Code，問不到就算 `inUse`。
- 手機看過：`chat.seen` 交給聊天服務的 `chat.seen`，各檢視者的 `isUnseen` 變 false，推播的 policy 因此送出收回（`remote_chats` 的整合測試驗證）。
- **共用資料夾的對話只列一次**（2026-11-22，`chat/owners.rs`）：對話庫裡一個資料夾共用給幾個帳號，每個帳號都看得到同一份紀錄；手機核心以 session id 當一台電腦裡的對話 id，所以 `chat.list` 每個 session 只給一筆。歸屬：正在跑它的帳號（執行者，或 App 引擎的分頁）→ 這台電腦最近跑過它的 host 的帳號 → 來源紀錄說開始它的帳號 → Linux 執行中的 → 最早建立的。live 的不再出現在 `recent`。整合測試：`remote_chats/accounts.rs`。
- **手機以別的帳號問同一個 session**：`chat.open`、`chat.items`、`chat.itemText`、`chat.image`、`chat.command`、`chat.seen` 與第二層把關讀的 `current` 都先找這台電腦上持有這個 session 的那段（`ChatService::resolve`）：執行者跑著就開它（快照的 `chat` 是正確的帳號）、指令照常做；App 引擎跑著就是 `inUse`。舊手機帶著清單舊的帳號也拿不到「可以送」的歷史快照。之後的事件照送：串流以手機 `chat.open` 給的 `ChatRef` 為準，聊天服務的每一批（帶持有它的帳號）送出前改成那個名稱（`remote/api/events.rs` 的 `batch_of`）。2026-11-22 前這裡找不到串流就停止跟隨，舊手機以帳號 B 打開帳號 A 跑著的對話後，畫面停在快照（〈不合的地方〉12）。
- **不是 live 的對話**：快照帶 `cannotSend`（`inUse` 或新的 `notRunning`），結束了的 live 對話給手機的狀態也補上 `notRunning`，手機在打字前就能說明；`notRunning` 另帶 `cannotResume`（接不下去的原因，可以接時省略），手機就知道能不能用 `chat.resume` 接下去（〈手機接續已結束的對話〉）。指令在第二層把關讀不到 `current` 時直接回聊天服務說的原因（`busy{inUse}`、`notFound{conversation}`），不再因為「模式不明」回 `notAllowed`。host 正在結束的對話（`chatHost.end` 移除了、閒置太久、帳號正在停止）不再收指令，和結束了一樣回 `notFound{conversation}`，手機改用 `chat.resume`；電腦上的視窗剛結束它的 `claude`、還沒走完時，`send` 也一樣。只標了 `isClosing` 的分頁不在此限：它的工作樹還要經這段對話移除。
- **手機的清單不列沒人開過的對話**（`isHeadless`：腳本、委派任務、Claude Manager 自己的審查），和 App 的列表預設隱藏一樣；給手機的標題照帳號列表那一列（見〈對話列表〉的「其他地方的標題」），列表還沒有的 live 對話沒有標題時用資料夾名稱（執行者在 `hello` 之後也是這樣命名）。daemon 在帳號 Linux 裡的短命工作階段（列出對話、問開著哪些、讀用量等）不是對話分頁，從不進清單。

**手機接續已結束的對話（2026-11-22，`chat.resume`）。** 手機打開一段哪裡都沒在跑的對話（`cannotSend: notRunning`）時，直接打字送出就把它接下去，像它從沒結束過。協定選了新方法而不是讓 `chat.start` 帶 `resume`：`chat.start` 要的是 `folder.list` 的資料夾 id 與帳號，接續要的是對話本身（session id），電腦自己決定帳號、資料夾與模式；新方法也讓手機只看方法表（`computer.get` 的 `methods`）就知道這台電腦能不能接續，舊電腦沒有這個方法，手機維持唯讀。電腦端在 `chat/take_up.rs`（`ChatService::take_up_for_phone`、`resume_block`），遠端層在 `remote/api/deferred.rs` 的 `resume`。

- **怎麼接**：和分頁的［繼續］同一條路：在一個 daemon 替手機開的新 host 裡以 `--resume <session>` 開 `claude`（`resume.rs`：有 daemon 保管的 `conversation.json` 時沿用它的 id 鏈、佇列連圖片、未讀與上次的啟動選擇；還沒說過話的照原樣再開），第一則訊息照手機開新對話的方式排進佇列、`claude` 準備好就送。host 的 `record` 和手機開的對話一樣是 `{"madeFor": "phone"}`：電腦的清單照樣顯示執行中、手機徽章，可以接成分頁、接上同一個 `claude`，結束且 10 分鐘沒人看就移除，推播與稽核也比照。接續之前保管它的 host 若是 daemon 替手機開的，接起來後移除（它不會再被任何視窗結束）；若是電腦分頁的，只把佇列交出來，分頁照舊（分頁再按［繼續］會回 `conversation_in_use`，App 接上手機的這一段）。
- **帳號**：照清單的歸屬規則（`owners.rs`：跑它的 → 最近跑過它的 host → 來源紀錄 → Linux 開著的 → 最早建立的），不論手機以哪個帳號問；但手機問的那個帳號自己也要看得到它（這台電腦的紀錄裡有它，或那個帳號的 host 保管了它），否則回 `notFound{conversation}`。所以手機不能藉接續碰到它看不到的帳號。
- **資料夾**：保管的 host 的資料夾，否則紀錄說的資料夾（以那個帳號的共用規則換成這台電腦的路徑）。它必須仍是那個帳號可以開對話的（`chat.start` 對資料夾的同一個標準：在共用給這個帳號的資料夾裡、狀態正常，`require_shared`），否則回 `notFound{folder}`，不帶路徑。工作樹：照［繼續］的規則以 `--resume` 回到它的工作樹；紀錄說的工作樹資料夾已經不在時，退回它所屬的儲存庫。
- **模式與模型**：上次所知的模式與模型（執行者最後的狀態，或 `conversation.json` 新的 `last`，沒有時是它開始時的選擇）。用共用協定的 `resume_mode`（手機核心也有同一份）決定：這支手機用得了那個模式（`check_start_mode`）就用它，`bypass` 另外要手機送 `confirmDangerous: true`；用不了、或上次的模式不知道，一律明確以 `default`（手動核准）開。回答的 `mode` 是實際用的，`previousMode` 是上次的（兩者不同時才有）。所以 `auto`、`bypass` 的對話不會因為沒有完整訪問權限的手機接續而照舊不經詢問執行指令。
- **能力與頻率**：方法本身要「看＋送訊息」（dispatcher），執行前以當下的開關再查一次；模式由上面那條決定，不會因為手機開關不夠而被拒，只會退回 `default`。和 `chat.start` 共用每分鐘 10 次。帳號沒在跑時順帶啟動（和送訊息一樣）；它的沙箱正在搬到別的磁碟、或磁碟讀不到時當場拒絕，結束了的那段照舊留著。0.1.56 以前，新版對話引擎沒開或被伺服器暫停時回 `unsupported{engineOff|enginePaused}`（和 `chatStartBlocked` 同一個字）；0.1.56 起沒有這種拒絕。
- **一段對話一個 `claude`**：整個接續在 `chat.start` 持有的那把鎖下做（`claims.rs`）。daemon 的執行者已經在跑它（不論哪個帳號）：不另起，回答就是那段 live 的對話（`isJoined: true`），訊息照一般 `chat.command` 的 `send` 送進去（照當下的模式檢查）。兩支手機同時按：只有第一個起 `claude`，第二個成為上面那種加入。它正要結束時不加入、也不另起：放開鎖等它走，最多 8 秒（`take_up.rs` 的 `LEAVES_WITHIN`），等到了就照結束了的對話接續，等不到回 `busy{inUse}`，什麼都沒送。和 Codex 的那段沒有 `claude` 可看：從背景服務放手起，到它在跑的都停下來為止都算（最多 5 秒）；Linux 裡的中轉程式可以更晚走，它那時只收拾自己的東西，不再碰對話。分頁標著 `isClosing` 時也等；8 秒後工作樹還在移除就回 `busy{inUse}`，沒有在移除就照舊：還在跑的加入，結束了的接續。App 舊引擎的分頁開著它（或 Linux 裡別的 Claude Code、Claude Manager 自己的審查）：`busy{inUse}`。帳號的 Claude Desktop 開著它，或正要接過去時也是（2026-12-22，`docs/claude-desktop.md`〈在桌面版繼續〉）：Claude Desktop 在執行、而且看得到這段對話的帳號，各問一次它的 Linux（同時問；1.5 秒沒答的算使用中，看不到這段的帳號不問，慢了也不影響），從紀錄讀出的快照因此先說 `cannotSend: inUse`。
- **同一個請求重送**（同一支手機、同一段對話、同一個 `key`，一小時內，2026-11-22 起）：回第一次的完整回答（`mode`、`previousMode`、`isJoined`、`sent`／`unsent` 都一樣），什麼都不再做、也不再記稽核；所以第一次的回答在路上丟了，手機重送仍知道模式被換成手動核准。記在 daemon 的記憶體（`remote/api/kept.rs`，跨手機的連線，daemon 重新啟動就忘），最多 1,024 個；第一次還在做時重送的等它做完拿同一份。工作在自己的任務裡做，手機斷線不會中途取消，回答照樣留給重送。回錯誤（什麼都沒做）的不記，重送再做一次。2026-11-22 前重送回的是「本來就在跑」加送訊息的結果，沒有第一次的 `mode`、`previousMode`（〈不合的地方〉11）。
- **訊息**：只有在對話收下訊息後才算送出：`sent` 是 `queued{position}`（等 `claude` 準備好）或 `done`。對話接起來了但沒收下時（例如佇列滿），回答照樣成功、`chat` 照給，但沒有 `sent`、改帶 `unsent`（錯誤代碼），手機保留草稿。
- **無縫**：回答的 `chat` 是之後要開的 live 對話（帳號可能和手機問的不同）；手機用舊的識別再 `chat.open`、`chat.command` 時一樣會被帶到這段（`ChatService::resolve`）。`chat.list` 裡它從 `recent` 移到 `live`，仍然只列一次。
- **打字前就知道**：給手機的快照與 `statusChanged`（`remote/api/chat_service.rs`）在 `cannotSend: notRunning` 時另帶 `cannotResume`：`noRecord`（這台電腦讀不到它的紀錄，也沒有保管它）、`folderGone`（原本的資料夾不見或不再可用），Codex 的對話另有 `archived`、`missing`；省略就是可以接。0.1.56 以前另有 `engineOff`、`enginePaused`；在電腦分頁開著（App 舊引擎）時 `cannotSend` 本來就是 `inUse`。0.1.56 起電腦的分頁都由 daemon 執行，手機直接接上同一段。
- **原因變了就說**（2026-11-22）：手機開著一段 `notRunning` 的對話時，電腦在這些時候重算 `cannotResume`，和手機上一次拿到的不同就補送一則 `statusChanged`（整份狀態，只有 `cannotResume` 不同）：daemon 的資料夾或帳號事件（`FolderChanged`、`FolderRemoved`、`InstanceChanged`、`InstanceRemoved`、`InstanceStatus`），以及每個聊天 tick（30 秒，涵蓋資料夾在磁碟上被搬走這種沒有事件的）。這則不佔新的編號：`seq` 是手機已有的最後一個（剛拿到快照、還沒有事件時是 0），`at` 是這段對話最後變動的時間，批次的 `epoch`、`next` 不變；狀態本來就是整份，重複無害。手機帶 `after` 重開這種對話時一律拿到快照，斷線期間的變化也在裡面。實作在 `remote/api/resumable.rs`（`Standing` 記手機手上的狀態，`conditions` 數會影響的事），只做在手機的串流上，桌面不受影響。（0.1.56 以前另有偏好的 `chatEngine` 與伺服器的暫停一變，`EngineSwitch::changes`；開新對話畫面要的 `chatStartBlocked` 則由 `computer.watch` 的 `accountChanged` 與 `accounts.watch` 的 `changed` 在引擎開關一變時送。0.1.56 起兩者都沒有了。）2026-11-22 前手機要等送出才被拒（〈不合的地方〉10）。
- **稽核**：新的動作 `resumeChat`（以 `auto`、`bypass` 接續時記 `fullAccess`），「設定 › 手機」的最近操作顯示「接續已結束的對話」。
- 整合測試：`tests/remote_chats/resumed.rs`（手機開的對話結束後接續並收到回覆、重送拿到第一次的回答且不起第二個、電腦接成分頁、稽核只記一次；電腦分頁的對話以 `auto` 結束後以 `default` 接續、重送仍說原本是 `auto`、daemon 重新啟動後再接續且佇列帶回；`acceptEdits` 照舊；資料夾不見、App 舊引擎分頁開著時的說明與拒絕（0.1.56 以前另有引擎關掉）；共用資料夾時歸屬的帳號與兩個同時接續只起一個 `claude`）；`tests/remote_chats/links.rs`（開著已結束的對話時資料夾搬走與搬回都收到新的 `statusChanged`（0.1.56 以前還有引擎開關與伺服器暫停），沒變時不送，帶 `after` 重開是快照；以另一個帳號開的對話事件照送、批次名稱不變；有紀錄的對話關掉分頁後留在 `recent`）。

**假環境的劇本對話（2026-11-21）。** 給另外啟動的 daemon 跑整條路（手機、伺服器、daemon 三套真程式，例如手機 repo 的 `tools/full-chain`），不必登入任何 Claude 帳號：以 `--features cm-daemon/fake` 建置、`CM_PROFILE=dev`、`CM_RUNTIME=fake` 啟動，再設 `CM_FAKE_CHATS=<控制資料夾的絕對路徑>`（`cm_platform::EnvOverride::FakeChats`，只在 cm-platform 的 `fake` feature 裡有，安裝好的 App 忽略）。daemon 啟動後（`src/fake_chats/`）：會員登入了、還沒有任何帳號時建一個（`Work`，伺服器要先知道才建得成；代理 `127.0.0.1:1080` 只是紀錄、不會連）並共用 `<控制資料夾>/project`；`chat.start` 的對話跑在 daemon 自己的執行者上，每個 host 的 bridge 換成 `perl <控制資料夾>/bridge.pl <控制資料夾>/<host id 前 8 字>`，`claude` 換成 `claude.pl`（兩支就是整合測試用的同一份，搬到 `src/fake_chats/`）。外面的程式扮演 Claude：寫進 `<host>/say/` 的行由 bridge 原樣送出（事件、權限卡、提問卡），`<host>/commands.jsonl` 是執行者送給 bridge 的指令（`fill_prompt` 的文字、卡片的 `answer`），`claude-N.args`／`claude-N.input` 是第 N 個 `claude` 的參數與收到的按鍵；`bridge.pl` 與 `claude.pl` 各把自己的 pid 寫在 `<host>/pid`、`claude-N.pid`。要收掉就照 App 關分頁（`chatHost.end`）；用 `<host>/exit`、`claude-N.exit` 讓它們自己結束，執行者會當成程式意外結束而重建。

**劇本：結束 → 被接續 → 回覆（2026-11-22）。** 手機開一段對話後（host 甲，第 1 個 `claude`）：
1. 讓它說過話：對 `<甲>/say/` 寫 `turn_start`（帶 `session`）、`user`、`text`、`turn_end` 四行（和整合測試的 `turn()` 一樣）；這之後 `conversation.json` 才記下要以 `--resume` 接續的 session。在 `fill_prompt` 出現在 `<甲>/commands.jsonl` 後至少等 0.2 秒再結束，否則那則訊息還沒按下 Enter，會留在佇列、接續時跟新訊息一起送。
2. 結束：寫空的 `claude-1.exit`（結束碼 0＝使用者自己離開，不會被重建）。手機正開著那段時收到 `statusChanged`：`isLive: false`、`cannotSend: notRunning`，沒有 `cannotResume`；之後電腦上關掉引擎、伺服器暫停或資料夾不見時，手機再收到一則帶新 `cannotResume` 的 `statusChanged`。手機沒開著時 10 分鐘（測試裡是 `KEPT`）沒人看，host 甲連同保管的狀態被移除；之後要接續就得有 Claude Code 的紀錄：daemon 有自己的家目錄（`CM_USER_HOME`）時劇本會留下（見下方〈假環境的紀錄〉），沒有時沒有紀錄，劇本裡接續前要讓手機開著那段。
3. 手機送 `chat.resume {chat, key, text}`：daemon 開新的 host 乙（`chatHost.list` 裡 `record` 是 `{"madeFor": "phone"}`、`chat.session` 相同的那個；控制資料夾多一個 `<乙 的前 8 字>/`）與第 2 個 `claude`，`claude-2.args` 含 `--resume <session>` 與 `--permission-mode <mode>`；host 甲被移除。
4. 對 `<乙>/say/` 寫 `hello`（同一個 session），等 `<乙>/commands.jsonl` 出現 `fill_prompt`（文字是手機送的訊息加一個空格），再寫一輪 `turn_start`…`turn_end`：手機在回答的 `chat` 上 `chat.open` 就看到 live 的對話與這段回覆。
5. 要演 daemon 重新啟動後接續：第 3 步之後重新啟動 daemon（同一個資料目錄），host 乙回來時是已結束（`daemon_restarted`），手機照樣 `chat.resume`，換成第 N 個 `claude` 與新的 host 丙；還沒送進去的訊息會排在新訊息前面一起送。「人在電腦前」：App 的 `chat.watch` 照舊，鍵盤滑鼠在 `<控制資料夾>/at-desk` 存在時算剛用過、刪掉就算沒人。模擬執行環境的祕密只在記憶體（`CM_SECRETS=memory`），所以 daemon 重新啟動後會員登入與配對都沒了。沒有 `fake` feature 的建置沒有這些程式，也沒有這個變數名稱。

**假環境的紀錄（2026-11-22）。** 真的 Claude Code 會把對話寫進 `~/.claude/projects/<專案代碼>/<session>.jsonl`，手機的 `recent`、歷史快照與接續都靠它。劇本照做：daemon 以 `CM_USER_HOME` 啟動時（`tools/full-chain` 就是），每個 bridge 多拿到一個參數 `<CM_USER_HOME>/.claude/projects`，`bridge.pl` 把它印出的每一則人說的話（`say/` 裡的 `{"type":"event","event":{"kind":"user","origin":"prompt","text":…}}`，屬於最近一則 `hello` 或 `turn_start` 說的 session）照 Claude Code 的格式追加一行到那裡（`type: user`、`uuid`、`parentUuid`、`cwd`、`sessionId`、`timestamp`、`entrypoint: cli`、`message.content`），專案代碼由它的工作目錄（host 的資料夾）算出；超過 200 字元的代碼（Claude Code 會加雜湊）不寫。只記人說的話，Claude 的回覆不寫，所以歷史快照只看得到人的訊息。種下的帳號這時開著對話同步（`sync_host_sessions`），daemon 才在這台電腦讀它的紀錄。沒有 `CM_USER_HOME` 時什麼都不寫（不會寫進任何人自己的 `~/.claude`），日誌記一行原因，行為和以前一樣。要讓一段對話關掉分頁後仍在清單上，劇本至少要讓它說過一句話（`turn_start` 帶 `session`，再一則 `user`）。整合測試的 bridge 預設不寫，`setup.rs` 的 `Computer::keep_records` 打開。

**假環境的帳號狀況（2026-11-22）。** 同一個控制資料夾的 `accounts/<帳號名稱>.json`（不分大小寫）設定模擬執行環境說不出的帳號狀況，`src/remote/accounts/fake.rs` 每 250 毫秒看一次，內容變了才再讀：`{"signedInAs": "demo@example.com", "limits": [{"kind": "five_hour", "percentUsed": 100, "resetsAt": "2026-11-22T12:00:00Z"}]}`。`limits` 照聊天外掛的 `usage` 事件那樣進入帳號的額度讀數，所以總覽、協作排程與額度通知都聽得到（`percentUsed` 100 就是用完，之後寫一份較低的就是恢復）；`signedInAs` 取代模擬執行環境的登入身分（`null` 是讀不到信箱，拿掉這個欄位也是；手機不會因此說要登入）。執行狀態照常用 App 的啟動、停止。行程內的測試用 `cm_daemon::testing::report_usage(data, 帳號, &[(視窗, 百分比, 重置時間)])` 與 `sign_in_as(data, 帳號, Some(Some(信箱)))`；`ask_to_sign_in(data, 帳號)` 讓帳號的 Claude Code 像打開登入頁那樣要求登入（`login.requested`）。只在 `fake` feature 的建置裡。

**安全複查後的修正（2026-11-21）。** S2：外掛截斷過的輸入帶 `totalBytes`，卡片一律標成被截斷，只能在電腦上回答。S5：上面的第二道把關。S8：`acceptEdits` 要「回答」。S9：查看不清掉通知紀錄，回答可帶 `seen`。S15：檢查與執行在同一步。

## 帳號總覽（2026-11-22）

手機的「電腦」分頁改成帳號總覽：每個帳號一列，量表畫剩下多少，有狀況的排上面，點進去看細節，可以啟動與停止帳號，額度用完與恢復時推播。電腦端在 `remote/accounts/`（判斷與資料）、`remote/api/accounts.rs`（每個 session 的方法與串流）、`actor/quota.rs`（推播）。協定型別在 `cm-remote` 的 `api/accounts.rs`、`api/quota.rs`，測試向量在 `crates/cm-remote/tests/api_accounts.rs`。

**額度讀數從哪裡來。** 讀數在協作排程原有的 `team_quota`（每個帳號每種視窗一列，`team/quota/`）。做協作任務的帳號有：執行中的 `rate_limit_event`、執行以上限結束的訊息、閒置時對成員卡上的帳號問 `/usage`。另外收兩個專案已經在用的公開管道，所有帳號都記（`team/quota/session.rs` 的 `observe_session_usage`）：

1. 聊天分頁的 `cm` 外掛每輪結束與工作階段開始時，以外掛介面的 `$.session.usage().rateLimits` 送出的 `usage` 事件。兩種引擎的分頁都是 daemon 保管的 host，daemon 讀 bridge 的行時就接到（`chat_host/signals.rs`），App 有沒有開著都一樣。
2. 被監控的席位上 `cm` 寫進監控紀錄的 `Usage` 行（`docs/monitoring-usage.md`），只用終端機也有。

不為了讀額度啟動 `claude`，也不讀 CLI 的檔案。所以：帳號在這台電腦上以聊天分頁跑過至少一輪（或被監控、或做過工單）之後才有讀數，之後留在資料庫，重新啟動也在；一個視窗的重置時間過了（沒說重置時間的，讀到 30 分鐘後）就不算，那個視窗回到「還沒讀到」；一個都沒有時整個帳號是 `unknown`。只用終端機、沒被監控的帳號，以及不是以 claude.ai 訂閱登入的帳號（外掛介面沒有 `rateLimits`），維持未知。給手機的視窗只有 `five_hour`、`seven_day` 與 `seven_day_<模型>`（`team/quota` 已有的名稱）；用量加購之類的不給。彙整（`remote/accounts/quota.rs`）和排程同一套門檻：任一視窗用完是 `limited`（`until` 取最晚恢復的，兩個都用完時是每週的），5 小時 ≥ 90% 或每週 ≥ 95% 是 `nearlyFull`（兩個都快用完時以每週為準），其他有讀數是 `available`。

**其他欄位（`remote/accounts/summary.rs`，拿不到就省略）。** 執行狀態與進入時間、啟動中的步驟（含 Linux 裡第一次安裝 Claude Code）、最後的錯誤（代碼，加上錯誤目錄在手機語言的標題；標題只填帳號與代理伺服器的名稱，錯誤自己的參數一個都不用，填不完就只給代碼）、`needsComputer`（執行中、安裝完成，而且帳號裡的 Claude Code 要求登入、還在等人在電腦上完成時（有待處理的 `login.requested`）是 `signIn`；只是讀不到登入身分不算，用 API 金鑰之類的方式登入就沒有信箱可讀，照一般執行中顯示（2026-11-25 起；之前讀不到信箱就說要在電腦上登入）；第一次安裝失敗是 `setup`）。`work`：這台電腦保管的對話裡 Claude 正在跑的段數、其中在一輪中的、其中等你處理的，以及帳號的工作階段數（終端機與對話自己的都算）。登入身分在電腦上就遮成第一個字加網域（`w•••@example.com`，`cm_remote::api::mask_email`）。席位：被監控、代理由公司管理或有到期提醒時才有，提醒只給到期日、是否已到期、剩幾天，不給它的信箱。代理伺服器：名稱與連線狀況（只在 Linux 執行中才知道），公司管理的只說「公司管理」；不給位址與出口 IP。`startBlocked`：這台電腦不能啟動它的原因（`Auth::permit` 的代碼與標題，例如沒有人登入、需要更新、公司席位不能執行的副本；都沒有時，看它的沙箱是不是正在搬移、所在的磁碟有沒有接上）。`avatar` 與 `chatStartBlocked`：和 `computer.get` 的帳號同一個值（〈帳號的頭像與能不能開對話〉），手機在總覽與開新對話處照同一個欄位說話、不必另外對照帳號清單；`startBlocked` 是帳號的 Linux 能不能啟動，`chatStartBlocked` 是能不能替手機開新對話，兩者無關。電腦：名稱、Claude Manager 版本、平台、是否因手機遙控保持喚醒。`account.detail` 另外量一次沙箱資源（`instance.usage`：處理器以千分之一核計、記憶體、磁碟），只在手機叫它時量，沒有人看就不量；量不到的數字省略，`cpus`、`memoryLimit`、`diskSize` 是 0（不知道）時也省略（2026-11-22 起，`remote/accounts/resources.rs`；之前寫 0）。

**串流與節流。** `DaemonAccounts`（`daemon.rs`）聽 daemon 的事件（帳號狀態、帳號改變或刪除、代理伺服器與它的連線狀況、會員狀態、保管的對話、額度讀數（`Team::accounts_usage`）、手機遙控的保持喚醒、Claude Code 要求登入與要求結束）與保管的對話送的「工作變了」（0.1.56 以前還有新版對話引擎的開關，`EngineSwitch::changes`），只負責叫醒看著的 session。每個 `accounts.watch` 的 session 有自己的串流（`remote/api/accounts.rs`）：被叫醒後等 1 秒，把這段時間的變化合在一起讀一次總覽，只送跟上次送的不同的帳號（整個帳號），帳號不見了送 `removed`，電腦變了送 `computer`；所以同一個帳號每秒最多一則。沒有人 `accounts.watch` 就什麼都不讀、不送；`accounts.unwatch`、收回「看」、session 結束都停。重置時間到了沒有任何事件，所以 `DaemonAccounts` 在下一個視窗重置後 1 秒自己醒來重看一次。手機要先 `accounts.watch` 再 `accounts.overview`，中間的變化才不會漏（重複的無害）。串流在 `accounts.watch` 回答前就開始聽變化，第一次被叫醒時整份送出（不和任何基準比），之後才只送跟上次送的不同的，所以手機讀總覽前後的變化都會到（〈不合的地方〉9）。

**停止帳號（`stop.rs`）。** `account.stop {account, seen: {conversations, sessions}}`：`seen` 是手機確認框上顯示的段數與工作階段數。daemon 先比一次，不一樣就回 `changed`（附現在的數字），什麼都不做；一樣時拿帳號的更新鎖，再由帳號的 actor 在**同一步**裡再比一次工作階段數並開始停止（`Command::StopIfUnchanged`）：比之前開的工作階段會被數到（回 `changed`），比之後才要開的會因為帳號正在停止而被拒，所以不會有「看到 0 段、按下去時已經有 1 段」的空窗。開始停止後回 `stopping`（最多等 2 秒讓狀態變成停止中），其餘在總覽的串流上。工作階段收到的是和電腦上停止相同的 `InstanceStopping`，對話照電腦上停止帳號那樣結束（兩邊的畫面都是）。帳號本來就沒在跑時回 `stopping` 與它現在的樣子。每一次都記稽核 `stopAccount`：停了是 `succeeded`，數字變了或開關沒開是 `refused`。**重送**（2026-11-22）：請求可以帶 `key`（1–64 個 `[A-Za-z0-9_-]`，每次使用者按「停止」一個），同一支手機對同一個帳號以同一個 `key` 一小時內重送，回第一次的回答（`stopping` 時的帳號樣子、或 `changed` 的數字），不再比對、不再停、不再記稽核；記法同 `chat.resume` 的重送（`remote/api/kept.rs`：記憶體、跨連線、daemon 重新啟動就忘，回錯誤的不記）。沒帶 `key` 的照舊，每次都重新比對：第一次停了之後數字已經變了，重送會得到 `changed`。舊電腦不認得 `key`（請求嚴格解讀），回 `invalid{field: body}`、什麼都沒做，手機這時去掉 `key` 再送一次即可。限制：要「啟動與停止帳號」開關（請求到時由 dispatcher 擋，執行前再以當下的開關擋一次，開關中途關掉的請求不會做），和 `account.start` 合計每分鐘 6 次，同一支手機的停止依到達順序一個一個做。

**額度通知（`alerts.rs`、`actor/quota.rs`）。** 每次讀數變了與每個視窗重置後，`DaemonAccounts` 拿每個帳號現在算數的讀數和告知過的比：某個視窗的讀數說用完、而這次用完還沒告知過 → 「用完」（帳號、視窗、恢復時間）；告知過用完、現在已經沒有說用完的讀數（重置時間過了，或之後的讀數有餘裕）→ 「恢復」。告知過的存在 `remote_quota_alerts`，先寫進資料庫再推，所以同一次用完只推一次、恢復只推一次，daemon 重新啟動也不重複（寫入後、推出前當機時寧可少一則）。讀到時已經超過一小時的用完不推（例如升級後第一次看到舊讀數），但照樣記下，恢復時仍會推。推給每支打開了那種通知（`quotaReached`、`quotaRestored`，可以個別關）、可以「看」、有推播 token 的手機；和人是否在電腦前、手機是否正看著哪段對話無關。內容照 `push-format.md` 的額度類（標題是帳號名稱，視窗與恢復時間是欄位，fallback 依手機語言），collapse tag 是 `HMAC(collapseSalt, computerId‖SHA-256("cm quota\0"‖帳號‖視窗) 的前 16 位元組)`，用完與恢復共用、外人看不出是哪個帳號或視窗；ttl 6 小時。額度通知不經對話的 30 秒節流（同一個帳號同一個視窗一次用完最多兩則）。遷移前的手機列兩個偏好都是 0，新配對的手機在說出偏好前是 1；手機每次連上都會送偏好。

**Codex 的額度（`docs/codex.md`〈額度〉）。** 帳號的 Codex 讀到額度時（`Accounts::changes`）也看一次，和 Claude 的分開比（`Alerts::observe_codex`）：讀到一家的，不說另一家恢復了。視窗名帶著是哪一家（`codex_five_hour`、`codex_weekly`、`codex_other`；公司或工作區給的上限是 `codex_workspace`，沒有恢復時間，到了與解除各推一次），名字和是哪一家由 `alerts.rs` 的 `whose` 說。Codex 的讀數在 Linux 停著時不會再變，所以告知過的恢復時間到了，`DaemonAccounts` 自己醒來說恢復。推給手機時，密封內容的 `provider` 照那一家填；只推給說自己會 `codex` 的手機，因為舊手機會把它說成 Claude 的 5 小時額度。Claude 的通知一個字都沒變。

**相容。** 新方法舊手機不會叫；舊電腦的方法表沒有它們，新手機看方法表決定要不要顯示總覽、要不要送額度的通知種類（`NotificationKind::QUOTA`）。新的能力 `startStop` 舊手機讀成 `Unknown`、不影響其他開關；但 `account.start` 從此要這個開關，沒打開的手機（含舊手機）按「啟動」會得到 `notAllowed`，送訊息時順帶啟動照舊。新的推播種類 5、6 舊手機讀成 `Other`，顯示帳號名稱與電腦寫好的一行。

**安全。** 每個新方法要的能力見〈能力把關〉；`account.stop` 的開關在 dispatcher 與執行前各查一次，重放的請求遇到關掉的開關一樣被擋，數字不合就不停，同一支手機的停止排隊執行、和啟動共用頻率上限。給手機的資料沒有完整信箱、出口 IP、代理位址、路徑、錯誤的參數與訊息原文；`AccountIdentity` 的 `Debug` 不印內容。總覽最多 100 個帳號、一則回應 256 KiB 內，串流每帳號每秒最多一則，沙箱資源只在請求時量。

## 協作（2026-12-03）

手機能做電腦版協作原有的操作（`docs/crew.md`）。清理舊版 worktree（`crew.oldWorktrees`、`cleanOldWorktrees`）與 2026-12-05 新增的（收件匣、每日摘要、批次、分叉、看改動、交件的設定與撤回或標記、worktree、外部條件、本機工作、機器、回答駕駛員的 `ask_user`、決定紀錄（`crew.decisions`）、指令核准、審查退回）只在 App，手機不增加方法；新的狀態值併到最接近的舊值。手機的 `crew.mergeTasks`（四個開關全開）是使用者自己的合併：專案有交件指令時就是交件，立刻在這台電腦執行交件指令，和 App 一樣（`docs/crew.md`〈交件〉）；駕駛員等使用者同意的交件（收件匣的 `hand_in`）手機看不到卡片、也沒有推播。型別在 `cm-remote` 的 `api/crew/`，是這份協定自己的，由電腦逐欄做出來（`remote/crew/view/`），不是 IPC 的型別原樣轉送。

**讀**（看）

| 方法 | 內容 |
|---|---|
| `crew.overview {after?}` | 暫停狀態、全部專案（含成員卡）、全部成員的現況、每個專案最新 100 個沒封存的目標、輪到使用者的任務（最多 200 個，等最久的在前）、待決定的陣容建議。分頁，各頁是問第一頁那一刻的樣子；`next` 只到下一次問第一頁為止 |
| `crew.goals`、`crew.goal` | 一個專案的目標（含封存的，分頁）；一個目標 |
| `crew.tasks`、`crew.taskDetail`、`crew.taskText` | 一個專案或目標的任務（兩個都給就都要符合；分頁、成員、`closed`、文字）；規格、報告、變更的檔案、時間線；放不下的規格、報告、問題的其餘部分（同 `chat.itemText` 的分頁） |
| `crew.transcript {task, after?, before?, limit?}` | 本機 agent 的逐字稿；帳號成員與駕駛員用 `chat.open`（`task.chat`、`goal.chat`） |
| `crew.handbook`、`crew.memberImage`、`crew.hostUsage`、`crew.lineups` | 手冊與使用者上一次寫的（專案的 `handbookChangedAt` 說駕駛員改過、使用者還沒重寫，不必每個專案都讀）；成員的圖（縮圖，帶版本，同 `account.avatar`）；這台電腦的記憶體與 CPU；陣容建議，待決定的在前 |
| `crew.folders`、`crew.memberChoices`（看＋送訊息） | 分享給帳號、狀態正常的資料夾；一個成員可選的模型、強度、速度、引擎，與現在沒選時實際用的模型。帳號的模型與強度是它的 Claude Code 說的（舊模型也在，排在後面） |

**做**：`stopTask`、`stopGoal`、`pauseAll`、`holdMember` 要「看＋送訊息」；`startGoal`、`openGoal`、`sendGoal`、`updateGoal`、`landGoal`、`send`、`answer`、`moveTask`、`mergeTasks`、`closeTask`、`resumeAll`、`createProject`、`updateProject`、`deleteProject`、`addMember`、`updateMember`、`removeMember`、`moveMember`、`setMemberImage`、`setHandbook`、`giveFolder`、`endRest`、`applyLineup`、`dismissLineup`、`beginImage`、`finishImage` 要四個開關全開：駕駛員與成員在完整訪問權限下工作，讓他們動起來等於在那種對話裡說話。開關在 dispatcher 查一次，真的要做之前再查一次（開關可能剛關掉），兩次都寫進操作紀錄。

- **資料夾用代號**：`CrewFolder{id, name, location}`，`id` 是路徑的雜湊、看不出路徑，`location` 是上層資料夾的顯示文字（家目錄寫成 `~`，同 `folder.list`）。手機給的代號只在它能選的資料夾裡找，找不到回 `notFound{folder}`。手機從不送路徑或指令。
- **說的話**：`@` 照聊天的規則去活化；換行統一成 `\n`，其他控制字元回 `crew{control}`（進不了對話的字會永遠擋在目標的佇列最前面）；斜線指令（`is_slash_command`：`/` 加名稱）不能開目標、也不能說給駕駛員（`unsupported{slashCommand}`）；以檔案路徑開頭的是一般的話，照收。
- **忽略了的合併**：使用者在 App 忽略了擋住合併的事（`docs/crew.md`〈git〉），手機讀到的 `landing` 是 `open`（還差幾個提交），沒有原因與檔案，也沒有 `need`；沒有「忽略」的手機照常顯示。手機沒有忽略的方法。
- **`key`**：`startGoal`、`sendGoal`、`send`、`createProject`、`addMember` 的 `key` 一小時內重送回第一次的回答，不再做、不再記一次；daemon 重新啟動也算（`remote/api/crew/again.rs`，只存雜湊與協作自己的 id）。重送可以換過圖片的代號；同一個 `key` 說別的事回 `invalid{key}`。
- **順序**：同一支手機對協作說的話依到達的順序一個一個做；合併、收掉、合進工作分支同時最多 2 個，其餘排隊，不會擋住別的手機或駕駛員。
- **圖片**：`beginImage {for: project｜goal｜task｜member}`、`image.part`、`finishImage`（成員的圖以 `setMemberImage` 的 `upload` 取用），上限同聊天的圖。
- **駕駛員與成員的對話**：以 `chat.open` 看。不論它說自己在什麼模式，`chat.command` 的 `send` 都照完整訪問把關（停止照舊）；`chat.resume` 回 `unsupported{crew}`：沒在跑的由 `crew.openGoal`、`crew.sendGoal`、`crew.send` 接。daemon 啟動中還不知道哪些是協作的，`chat.resume` 與停止以外的 `chat.command` 回 `busy`。目標或任務沒在跑時帶最後一段對話的 `ChatRef`（`isChatLive: false`），沒有紀錄就不帶。沒在跑的時候開的是紀錄，之後開始跑也不會變成即時：`chat`、`isChatLive` 每次開始與結束都會變並送 `goal`／`task`（同一個帳號接續同一段時 `chat` 不變，只有 `isChatLive` 變），手機看到變了就重新 `chat.open`。駕駛員的 `mcp__crew__*` 呼叫在項目上另帶 `crew`：電腦從輸入與輸出讀出來的任務、結果、衝突的檔案，讀不出來就不帶；輸入與輸出本身照舊不給，別的對話裡同名的伺服器也不帶。這些對話的快照 `cwd` 只有儲存庫的名稱，不是 worktree 的路徑。
- **任務用什麼**（2026-12-03，0.1.57 起電腦版也這樣顯示）：`CrewTask` 帶 `model`（id）、`modelName`（畫面上的名字）、`effort`、`takesEffort`（只有已知那個模型不吃強度才送 `false`，其餘省略）、`tier`、`tierName`（只有高於標準的速度才有）。電腦照 App 的 `runsWith.ts` 算好（`remote/crew/view/runs.rs`）：程式自己說的 → 駕駛員或成員卡選的 → agent 自己的設定 → 它清單裡的預設；只有成員自己知道的就省略，手機寫「預設模型」「預設強度」。帳號用它的 Claude Code 列的名字，agent 用它列過的名字，都沒有就依規則從 id 寫出來或就是 id。只讀已經問過的清單，不會為了這個去問 agent；agent 的設定或清單變了，用到的任務各送一則 `task`。每個值照程式說的話清理、最多 256 bytes，手機讀的時候再裁一次，型別不對的當沒有；`Debug` 只寫長度。
- **放得下**：每個回答 256 KiB 以內，清單頁 128 KiB。總覽分頁；任務頁少給幾個、`next` 指到沒給的；詳情先少給檔案、再少給舊的時間線；合併結果少給衝突檔案（`reason` 是什麼結果都可能有：`refused` 是為什麼，`merged`、`nothing` 是 worktree 為什麼留著或任務為什麼繼續；程式說的話照下面清理）。專案設了交件指令時，合併是把任務交給專案的合併佇列（交件），電腦回 `merged` 加 `isHandedIn: true`，`reason` 寫「已交給專案的合併佇列，佇列合併後任務才結束」（英文原句），任務等佇列確認合併後才關閉；2026-12-05 前電腦回協定不認得的 `handed_in`，手機讀成 `unknown`、當成沒有原因的「被拒」，其實已經交件。舊手機不認得 `isHandedIn`，讀到的是 `merged` 與那句說明，不會誤以為被拒；逐字稿留靠近問的那一端。

**串流**

- `crew.watch` 開一個 `crew` 串流（每條連線一個，再叫一次是同一個訂閱）：`pause`、`project`、`projectRemoved`、`worker`、`workerRemoved`、`goal`、`task`、`lineup`、`handbook`（只說換了，內容再讀；同時送一則 `project`）、`reload`（重讀總覽）。每則是整份；同一樣東西每秒最多一則、留最新的。手機跟不上（排隊超過 512 KiB）時先留在電腦，跟上了各送最後的樣子，不會漏。看總覽的期間送出去的，在最後一頁之後再說一次（頁是舊的樣子）。漏聽了電腦自己的事件就說 `reload`。
  - **協作讀不出來時**：`crew.watch` 照樣成立，這段期間什麼都不說；協作一讀得到（電腦每 2 秒看一次）就說一次 `reload`，手機不用重新訂閱，收到就讀總覽。`crew.overview` 與其他讀取、動作在這段期間拒絕：daemon 剛啟動、還在讀時是 `busy`，讀取或轉換失敗是 `crew{crew_unreadable}`（下次啟動才再試，什麼都沒改、沒刪）。`crew.followTask` 也拒絕，手機等 `reload` 再追。
- `crew.followTask` 開一個 `crewTask` 串流（最多 4 個）：逐字稿的新項目，帶它涵蓋的編號；接不上就用 `crew.transcript` 補。電腦漏聽了事件、或任務收掉了，送一則空的、`from` 是逐字稿現在的位置。

**通知**（`push/crew.rs`）

| 種類 | 何時 | 偏好 |
|---|---|---|
| `CrewTask` | 任務輪到使用者（成員問你、要登入才能做、要給資料夾），5 秒後仍是如此；同一個需要一次（同 App 的 `needsYou.ts`：同一個任務的另一個問題是另一個需要），daemon 啟動前就在等的不算。要核准指令的只說到電腦上看，不帶指令也不帶提問內容（手機回答一律回 `crew{needsPerson}`）。開著細節的手機在標題下另有一句寫死的話（照手機的語言，例如「要執行一條指令，等你核准」，鎖定畫面的即時動態同一句） | 需要你 |
| `CrewGoal` | 目標自己等使用者：合併前問我、終端機停在選單上、要授權一次、要給資料夾、沒有駕駛員能接、合不進去要使用者清（在 App 忽略了就不算，已推的收回）。只是在等對話資料夾的，多半幾秒就好，連續等了 5 分鐘才推（`RECORDS_AFTER`；兩種原因之間換來換去不重算，daemon 重新啟動後沒推過的重新算）。每一種一次：推過的（目標與種類）存在 `crew_meta`，daemon 重新啟動後還在等同一件事就不再推，直到有駕駛員接手或不再需要 | 需要你 |
| `CrewWorker` | 某個專案的成員整體從能用變成不能用 | 需要你 |
| `CrewReply` | 駕駛員一輪結束，而且那一輪讀了使用者的話、沒有手機在看它、電腦前沒有人在看它 | 完成 |
| `CrewGoal`（2026-12-05） | 目標另有要使用者決定的新事：駕駛員的問題過了期限、快到期限（每題每段一次），駕駛員對話裡有卡片、駕駛員的 `ask_user`、回報裡給使用者的話、別的目標的駕駛員開了它（2026-12-07）、等確認的陣容（依這個順序說是哪一種），5 秒後仍在才推；daemon 啟動前就在的不算 | 需要你 |
| `NeedsYou`（2026-12-05） | 嚴重故障：背景服務異常結束後重新啟動、git 防護擋下可疑變更、這台電腦開啟的檔案快用完、專案成員帳號的 Linux 異常停止。只在受影響的專案有沒封存的目標時推，每一種每小時最多一次；只帶種類與帳號名，不帶路徑與指令 | 需要你 |

處理掉（不再需要、成員回來、看過回覆、專案刪了）就以同一個 collapse id 收回，只送給推過的手機（daemon 重新啟動前推的收不回）。看過回覆是 `chat.seen`：協作的對話不進任何清單與一般推播，被看過只有這裡聽得到（`ChatService::subscribe_hidden_seen`）；沒在跑的對話的 `chat.seen` 也算。手機前景正顯示那個任務、目標或它的對話時，哪一支都不推。節流、金鑰、收回照〈通知〉，和對話共用上限。

**不給手機的**：worktree 路徑、資料夾的完整路徑、帳號的信箱、token、Linux 的主機 id、agent 的程式位置與參數、工具的輸入與輸出、想的內容、要核准的指令與核准紀錄的內容。成員寫的字裡的 worktree、專案資料夾與家目錄改寫成相對的樣子；手冊與成員備註裡的家目錄寫成 `~`，手機原樣送回時存的還是原文；程式或供應商說的話（為什麼停、為什麼不能用、為什麼不合併）另外拿掉其他絕對路徑、信箱與網址的細節，像金鑰、token 或密碼的整行換成「…」（`remote/crew/view/text.rs`；本機 agent 的標準錯誤輸出與失敗的最後一句也算）。錯誤只給原因的代碼。分支名與提交可以。

**相容**：新手機看方法表有沒有 `crew.overview`；舊手機不叫這些方法，新的通知種類讀成 `Other`、顯示電腦寫好的一行，新的串流與錯誤照各自的後備（`cm-remote` 的 `tests/older_phone.rs`）。

**測試**：`remote/tests/crew.rs`（逐方法的開關）、`remote/crew/view/tests.rs`（什麼都不洩漏）、`remote/api/crew/feed_tests.rs`、`push/crew_tests.rs`，以及整條路的 `tests/remote_crew.rs`（專案、目標、派工、提問、回答、合併、合進工作分支、陣容、暫停、通知，並檢查送出去的每一個位元組）。

## 對話列表（2026-12-04）

手機的「對話」照電腦帳號頁左側的列表 1:1（手機儲存庫的 `docs/list-tree.md`）：每個帳號一份，置頂 → 專案 → 對話 → 子對話 → 執行中的子代理與背景任務。型別在 `cm-remote` 的 `api/list/`，規則在 `api/list/rules/`（標題、專案分組與同名提示、子對話與防繞圈、置頂、任務的列），電腦用它算，手機連舊電腦時也可以拿它分組 `chat.list`。電腦端在 `remote/list/`（組列表、分頁、修訂號與變動）與 `remote/api/list/`（方法）。

**和電腦側邊欄同一份資料、同一套規則**：資料就是 App 側邊欄讀的那些——`conversations.index`（含子對話連結、專案順序、由誰開始、是否只在背景跑過）、`conversations.labels`（自訂標題、置頂先後）、聊天服務在跑的對話（狀態、等你的原因、未看）、哪些是手機開的（host 的紀錄）、`chat.runningTasks`、哪些資料夾是帳號自己的（「這臺電腦」）。規則是 `sidebarTree.ts`、`rowTitles.ts`、`projectPaths.ts`、`chatTaskRows.ts` 的 Rust 版；`crates/cm-daemon/src/remote/list/sidebar_cases.json` 的 11 組案例由 App 的 TS 規則算出答案（`sidebarParity.test.ts`，`CM_WRITE_SIDEBAR_CASES=1` 重寫），daemon 的 `parity_tests.rs` 讀同一份比對，任何一邊改了規則另一邊就會失敗。電腦還沒讀到紀錄、但聊天服務已在跑的新對話也列出來，排在它的專案最前面（像電腦的新分頁）。

**讀**（看）

| 方法 | 內容 |
|---|---|
| `list.get {account, background?, rows?, after?}` | 一頁約 192 KiB：第一頁有 `summary`（`source`：`live`／`saved`／`nothing`、`isPartial`、`isArranged`、藏起來的背景對話數、`readAt`）；之後依序是全部專案（`ListProject`），再來是置頂的對話與它底下的子對話，然後每個專案的前 `rows` 段（預設 8，最多 5000）各帶子樹。一段對話的子樹可以跨頁。各頁是問第一頁那一刻的樣子（session 保存），`after` 只到下一次問第一頁為止，對不上回 `invalid{after}` |
| `list.rows {account, project, background?, offset, limit?}` | 一個專案的頂層對話從 `offset` 起最多 `limit` 段（預設 20、最多 500，放不下就少給），各帶子樹，不含置頂；`next` 是下一段的 offset。現在的樣子 |
| `list.watch {account, background?}`、`list.unwatch` | 一條連線一個 `list` 串流；再叫一次是同一個訂閱、改看這份。先 watch 再 get |
| `list.path {account, project｜session}` | 專案的資料夾，或對話工作的資料夾（有 worktree 就是 worktree 的），家目錄寫成 `~`；給「複製資料夾路徑」，其他地方都不放路徑 |

- **專案** `ListProject{id, name, hint?, isThisComputer, isLinuxOnly, conversations, updatedAt, rev}`：`id` 是 `j`＋路徑鍵雜湊的 24 個十六進位字，看不出路徑；`hint` 是同名時分辨用的上層資料夾（`Work`、`Work/client`），「這臺電腦」不帶；`isThisComputer` 只給帳號自己的資料夾本身，它裡面的資料夾用自己的名字；`conversations` 是電腦顯示的頂層段數。順序就是電腦的順序（手動排過照手動，否則依最近活動，新出現的在前）。每一列的 `project` 都在 `projects` 裡：只有置頂的對話（或掛在別的專案的對話底下的子對話）所在的專案，電腦側邊欄不列在「專案」區、只在置頂列旁寫它的名字（`pinnedWhere`），所以排在電腦列出的專案之後、`conversations` 是 0、不在 `order` 裡、不能上移下移（`list.moveProject` 對它什麼都不做），名字照資料夾名、和所有專案同名時一樣補 `hint`（電腦在這裡寫完整路徑，手機不給路徑）。它最後一段被取消置頂而回到頂層時送 `project`（`conversations` 變成 1）與新的 `order`；沒有任何列在它裡面時才送 `projectRemoved`。
- **對話** `ListChat`：`chat`、`provider?`（哪一家，Claude 的不寫；`docs/codex.md`）、`project`（id）、`parent?`（掛在哪段底下，電腦已拿掉會繞圈與指向自己的）、`title`（自訂 → `/rename` → 子對話開始時給的 → Claude Code 取的 → 第一則訊息 → 「貼上的內容」→ worktree 名／「這臺電腦」／資料夾名，後兩種字依手機 `push.setPrefs` 的語言）、`titleFrom`、`isCustom`、`automatic?`（自訂時改回自動會是什麼）、`pin?`（置頂順位，只在頂層；置頂的子對話留在上層底下）、`createdAt?`、`updatedAt`、`state`／`need?`／`isUnseen`（聊天服務在跑時照它；沒在跑但 Claude Code 在 Linux 或這台電腦開著是 `idle`（和 `list.delete` 擋下 `chatOpen` 的判斷同一個來源）；否則 `finished`）、`isBackground`、`isLinuxOnly`、`worktree?`、`origin?`（`computer`、`phone`（電腦正為手機跑它時）、`account{account}`）（`phone` 和電腦側邊欄同一套判斷：手機開的 host（`madeFor: phone`，或 App 接手後的 `origin: phone`）正在跑這段，也就是 daemon 的、還活著、`claude` 開始中／在跑／還沒開或正在重建；`cm-proto` 的 `ChatHost::runs_conversation` 對應 App 的 `runsConversation`，兩邊以 `crates/cm-proto/src/host_runs.json` 對齊。host 結束後（保留期內、daemon 重開後）就照 `conversations.index` 的來源，和側邊欄一樣：手機開始的是這個帳號的、不標，手機接手這台電腦開始的標 `computer`。2026-12-04 前結束的 host 也算，最長 14 天）、`said?`（第一則訊息前 120 字，給搜尋；標題就是它時省略）、`tasks`（最多 6 列，已排成顯示順序：父在前、同層依開始時間；`under` 是掛在哪個任務下）、`moreTasks`、`rev`。任務只給類型、名稱、子代理類型、目前的工具名、模型、開始時間，不給工具的輸入輸出。
- **排序**（手機照做）：頂層依 `updatedAt` 新到舊；子對話依 `createdAt`，沒有的排最後；任務接在子對話之後。
- **修訂號**：每列、每個專案的 `rev` 是它最後一次變的修訂號，`list.get` 的 `revision` 是頁的、事件的 `revision` 是那批之後的。手機留 `rev` 較大的；`rowRemoved` 用那批的 `revision` 擋掉之後送來的較舊副本。修訂號以時間（微秒）起算、只增不減，daemon 重啟後也比之前大（時鐘沒倒退時）。

**串流**：`ListChanges{account, background, revision, changes}`，`changes` 是 `row{row}`、`rowRemoved{session}`、`project{project}`、`projectRemoved{project}`、`order{projects}`（電腦列在「專案」區的全部 id，`conversations` 為 0 的不在內）、`summary{summary}`、`reload`。列表的資料變了（`conversations.indexChanged`、`conversations.labels`、`chat.listChanged`、`chat.tasks`、`chatHost.*`、帳號狀態、資料夾）時，電腦把那個帳號標成要重讀，每秒最多重讀一次、只重讀有手機在看的、合併成一批；沒變就不送。每 60 秒也重讀一次（同時讓 `conversations.index` 繼續追檔案；這些讀不算 App 的視窗讀過，App 照樣收到 `conversations.indexChanged`——2026-12-04 審查：之前手機先讀到的新對話、改名、刪除，App 左側要等 60 秒的輪詢或永遠收不到）。反方向也一樣：對話紀錄的變動由 daemon 的監看另外通知手機的列表，不靠 `conversations.indexChanged`，App 視窗先讀到變動（每 60 秒、取回焦點時都會讀）不會吃掉手機的通知（2026-12-04，之前手機要等自己 60 秒一次的重讀）。一批超過 64 KiB、手機落後（通道排隊超過 512 KiB）或電腦漏聽事件時送 `reload`，手機重讀 `list.get`、只留它給的。沒人看也沒人問的列表 10 分鐘後丟掉。`list.rows`、`list.path`、`list.start` 用最近一次讀到的列表，但電腦說過它變了、或裡面沒有手機說的專案或對話時當場再讀一次（2026-12-04 審查：之前沒人看的那份最久會舊 10 分鐘，新對話複製不到路徑、新專案開不了對話）。電腦每送出一次列表變動記一行 INFO「told a phone what changed in a list」（帳號、批數、變動數、新列數、是否 reload，不記標題與路徑），手機落後而暫緩時記「held a list's changes back while a phone catches up」，給真機走查對照（2026-12-05）。

**其他地方的標題**（2026-12-04，`remote/list/names.rs`）：`chat.list`、`computer.watch` 的 `chat.listChanged` 與通知裡的對話標題，和它在帳號列表的那一列同一套規則（上面〈對話〉的 `title`，自訂名稱優先，字依手機的語言）；列表還沒有的（剛開始、紀錄還沒讀到）照聊天服務的標題，和列表給它那一列的一樣，有自訂名稱時用自訂名稱。之前聊天服務的標題是 Claude Code 的標題 → 這次接手後說的第一句 → 資料夾名，不看自訂名稱：手機「需要你」與通知寫資料夾名，看過那個帳號的列表後才變成第一句話。電腦為此另外讀索引、自訂名稱與「這臺電腦」的資料夾：只在對話出現、消失、讀起來不一樣（標題、第一則訊息、資料夾）、有人改名或資料夾變了時重讀，對話在做什麼、紀錄長大都不算（daemon 的監看另給標題一份通知，不受 App 視窗與手機列表的讀取影響），每個帳號每秒最多一次；有手機要時另外每 60 秒重讀一次（也讓索引繼續追檔案），10 分鐘沒人要就丟掉。某段的標題因此變了，它若在執行中，`computer.watch` 再送一次它的 `chat.listChanged`。通知送出前也先這樣讀一次（最多等 2 秒），手機沒連時通知上的標題一樣是列表那一列的。實測（2026-12-04，`remote_chats/list_cost.rs` 的 `list_cost`，opt-level 3、未開 LTO；帳號 5000＋300＋300 段，各帳號一段在跑、紀錄每 0.5 秒長大、每 2 秒一個回合，各量 1 分鐘，daemon 在測試行程裡）：手機連著看大帳號的列表時平均 3.3%、最忙一秒 7.4% 單核，記憶體 51～69 MiB，列表重建 90 次（App 視窗的監看 45、手機列表 36、標題 9）；同樣在跑但手機沒連 1.5%；手機連著但沒對話在跑 0.6%（和沒手機一樣）。標題原本跟著列表的每個變動重讀時是 6.4%／11.0%、重建 219 次（標題 139 次）。`chat.list` 最多等 2 秒讀標題，來不及的帳號那一頁先用聊天服務的標題。舊手機只讀這個欄位，只會更一致。

**做**

| 方法 | 需要 | 做什麼 |
|---|---|---|
| `list.rename {chat, title}` | 看＋送訊息 | `conversations.rename`：前後空白拿掉，空的改回自動；最多 200 字、不能有控制字元 |
| `list.pin {chat, pinned}` | 看＋送訊息 | `conversations.pin`；子對話回 `unsupported{subSession}`（電腦的選單也沒有） |
| `list.moveProject {account, project, direction, background?}` | 看＋送訊息 | 和手機看到的（同一個 `background`）上一個或下一個專案交換，存成全部專案的手動順序（`conversations.arrangeProjects`）；只有背景對話的專案留在原位。已在最前或最後時什麼都不做 |
| `list.resetOrder {account}` | 看＋送訊息 | 改回依最近活動 |
| `list.delete {chat, confirm: true, stop?}` | 看＋送訊息＋回答＋完整訪問 | `conversations.delete`，不可復原：紀錄與只屬於它的檔案（這台電腦與 Linux）、標題、置頂、子對話連結；子對話本身與 worktree 留著。沒有 `confirm` 回 `invalid{confirm}`；帳號沒在跑回 `accountStopped`（電腦的選單此時也停用並寫「要先啟動帳號」）、啟動中回 `accountStarting`；還開著回 `chatOpen{place}`：這台電腦或別的帳號開著一律不關，只有這個帳號的 Linux 開著時可以帶 `stop: true` 再送。電腦自己在跑的（手機開的）也算 Linux 開著；帶 `stop` 時電腦先正常收掉它、移除 host，不會重建，之後列表、`chat.list` 都沒有它。答案帶 `isKeptForForks: true` 時（只有和 Codex 的對話會），還有從它分出去的對話要用它：它先離開列表，等那些也刪了再真的刪掉，手機要這樣告訴使用者 |
| `list.start {account, project, key, text, …}` | 照 `chat.start` 依模式 | 在專案的資料夾開新對話（電腦的「在這裡開始新對話」）；手機只給專案 id，電腦查到路徑後照 `chat.start` 的規則（資料夾要還是這個帳號能用的，模式與模型的檢查同 `chat.start`）。只在 Linux 的專案回 `unsupported{linuxOnly}` |

改名、置頂、刪除只動帳號列表（含背景對話）裡此刻有的對話：協作的對話、子代理、別的帳號的、任何其他 id 都回 `notFound{conversation}`（2026-12-04 審查：之前只擋已知是協作的，daemon 剛啟動還分不出時、或列表沒有的 id 都會照做）。每個動作在 dispatcher 查一次開關、執行時讀完列表後、動手前再查一次，結果寫進操作紀錄（`renameChat`、`pinChat`、`arrangeProjects`、`deleteChat`；`list.start` 記 `startChat`／`fullAccess`），並在獨立的 task 裡做完，session 斷了也不會做一半。電腦的 App 從同一份資料讀，手機改了名稱、置頂、順序或刪了對話，`conversations.labels`／`conversations.indexChanged` 事件讓電腦左側立刻跟著變。

**不給手機的**：任何路徑（除了 `list.path` 的那一個）、帳號的信箱、token、工具的輸入與輸出、任務的輸出。標題、第一則訊息、名稱經 `fit_text` 清掉控制與偽裝字元並截短；`Debug` 只寫長度。

**相容**：新手機看方法表有沒有 `list.get`；連 0.1.57 以前的電腦時自己用 `chat.list` 分組（可用 `cm_remote::api::list_rules`）。舊手機（500334af、de6ced84e）不叫 `list.*`，新的錯誤與串流照各自的後備（`cm-remote` 的 `tests/older_phone.rs`）。

**測試**：`cm-remote` 的 `tests/api_list.rs`、`tests/api_capabilities.rs`（逐方法的開關）；daemon 的 `remote/list/parity_tests.rs`（和 App 的規則一致）、`remote/tests/list.rs`（每項資料、每個動作與權限、5000 段的分頁都在 256 KiB 內、變動事件的合併與 `reload`、刪除的確認流程、協作的對話、稽核），以及整條路的 `tests/remote_chats/list.rs`（電腦的紀錄、App 的連結與改名、手機改的回到 App 的標籤）。

## 第二期契約（2026-12-05）

手機和電腦的對話與協作 1:1（手機儲存庫 `docs/chat-parity.md`）。全部是新增：`API_VERSION`、`CHAT_PROTOCOL` 都維持 1。型別在 `cm-remote` 的 `api/chat/`（對話）與 `api/crew/`（協作），電腦逐欄做出來，不給電腦自己的位置（工作階段的資料夾、CLI、外掛目錄）；worktree 只給代號與名稱。

**怎麼對上**
- 手機在 `computer.get` 宣告：`chat.capabilities` 另列 `Capability::PHONE` 的 `fullItems`、`slashCommands`、`skipQuestions`、`retry`、`subSessions`、`unqueueDrop`、`effort`、`worktreeStart`，以及可省略的 `features: ["crew2"]`（`PhoneFeature`）。`computer.get` 照舊寬鬆讀。
- 電腦只回「手機要了、電腦也做得到」的（`Granted`，`Dispatcher::complete_description`）：回答的 `chat.capabilities` 只多出這些，`features` 只列給了的。`terminal`、`tasks`、`desktopControls` 永不給手機（`sees_desktop_fields` 只看 `terminal`）。舊手機沒宣告，收到的每個位元組都和以前一樣。
- `methods` 只列電腦做得到的（`Computer::serves`）；沒列的方法回 `unsupported{notYet}`，不計次、不讀內容。這個工作階段之後的請求照給了什麼來讀（`ApiRequest::decode_granted`），沒給的回 `unsupported{能力名}`。
- 新手機連舊電腦：方法表沒有第二期的方法時，不送新欄位（`chat.start`／`list.start` 的 `worktree`、`crew.updateProject` 的新欄位）；沒給的能力或方法，App 先停用並說「更新電腦版」。

**對話的新方法**（「送」＝每分鐘 30 次那一類，「開新」＝和 `chat.start` 合計每分鐘 10 次）

| 方法 | 請求 → 回答 | 需要 | 計次 |
|---|---|---|---|
| `chat.toolDetail` | `{chat, item, offset}` → `ToolDetailPage`：第一頁有 `input`、`detail`（放不下時 `isDetailCut`）、`images`；`output` 每頁 ≤ 64 KiB | 看＋`fullItems` | 一般 |
| `chat.panel` | `{chat}` → `ChatPanel`：待辦、用量、context、MCP、斜線指令（每個帶 `route`）、建議、公告、背景任務、快速與風格、ultracode、登入、等待中權限卡的原始輸入、`outcomes`；≤ 256 KiB，放不下先拿掉最舊的已結束任務與卡片輸入並設 `isCut`。沒有 `fullItems` 時任務不帶 `summary`、`result`，`cards` 是空的 | 看 | 一般 |
| `chat.watchPanel`、`chat.unwatchPanel` | `{chat}` → 訂閱；一條連線一個，再叫是同一個訂閱、改看這段。事件 `PanelChanges{chat, revision, parts}`，每個 part 是整份；每秒 ≤ 1 則、每則 ≤ 32 KiB，放不下或手機落後送 `reload` | 看／— | 一般 |
| `chat.panelRefresh` | `{chat, part: usage｜context｜mcp｜commands｜modes}` → `{}`，新的那一部分從串流來 | 看 | 一般 |
| `chat.setting` | `{chat, key, action: fast｜outputStyle｜ultracode｜engine｜reconnectMcp｜tier（要 `codex`，見〈Codex〉）}` → `{}`；CLI 的結果之後在 `outcomes`（同一個 key）；登入要授權時回 `engineBlocked` | 四個全開 | 送 |
| `chat.stopTask` | `{chat, task, key}` → `{}`；結果在 `outcomes`，停不掉時說「要在電腦的終端機停」 | 看＋送 | 送 |
| `chat.taskOutput` | `{chat, task, offset}` → `TaskOutputPage`，每頁 ≤ 64 KiB | 看＋`fullItems` | 一般 |
| `chat.files` | `{chat, query}` → `{files}`：≤ 12 個相對路徑，根目錄固定是對話的資料夾 | 看＋送 | 一般 |
| `chat.branch` | `{chat, key, kind: rewind｜fork｜duplicate, from?, confirmDangerous?}` → `ChatBranched{chat, mode, previousMode?, draft?}`。`from` 是自己的訊息時複製到它之前、它當草稿回來；是回覆時複製到下一則訊息之前、沒有草稿。倒回時原對話開在電腦的分頁或 Linux 終端機回 `chatOpen{place}`，什麼都不動 | 四個全開 | 開新 |
| `chat.end` | `{chat, key}` → `{}`：只結束電腦替手機跑的（`madeFor: phone`），紀錄留著；別處開著回 `chatOpen{place}` | 看＋送 | 送 |
| `worktree.list` | `{account, project}` → `WorktreeList`（≤ 50，新的在前） | 看 | 一般 |
| `worktree.status` | `{account, worktree}` → `WorktreeStatus`（分支、變更、領先幾個提交、`merge`） | 看 | 一般 |
| `worktree.remove` | `{account, worktree, key, confirm, unmerged?}` → `removed`，或沒帶 `unmerged` 而有別處沒有的東西時 `unmerged{ahead, changedFiles}`、不刪；有對話在用回 `chatOpen` | 四個全開 | 送 |

**既有請求的新增**
- `chat.command`：`/` 開頭的 `send`（`slashCommands`）、`setEffort`（`effort`，只收 `controls.efforts` 的值）、`retry`、`answer` 的 `subSession`（`subSessions`）與 `question` 的 `isSkipped`（`skipQuestions`）、不帶 `isBackToBox` 的 `unqueue`（`unqueueDrop`，電腦端把關）。斜線指令、強度、子對話「開始」要四個全開；子對話「略過」、整張略過要看＋回答；`retry`、刪除要看＋送。`send`、`retry`、`setEffort` 算「送」。終端機類的斜線指令（`route: terminal`）電腦一律回 `unsupported{terminalMenu}`。
- `chat.start`、`list.start` 加 `worktree {name?, base?: fresh｜head}`（`worktreeStart`）；帶 `worktree` 或第一句是 `/` 指令時要四個全開。`chat.resume` 第一句是 `/` 指令時也是。
- 工具回傳的圖用 `chat.image`，id 是 `tool:<序號>:<項目 id>`（`tool_image_id`）。
- 串流只放小的：思考每項 16 KiB 內，其餘走 `chat.itemText`；工具明細只走 `chat.toolDetail`。

**協作的新方法**（細節見 `docs/crew.md`〈手機〉；「全」＝四個全開）

| 方法 | 請求 → 回答 | 需要 | 計次 |
|---|---|---|---|
| `crew.inbox` | `{project, after?}` → `CrewInbox` | 看 | 一般 |
| `crew.answerAsk`、`crew.dismissAsk` | `{goal, ask, answer}`／`{goal, ask}` → `CrewGoal` | 全 | 送／一般 |
| `crew.reviewComments`、`crew.sendBack` | `{task, after?}` → `CrewReviewComments`；`{task, comments, note?}` → `CrewTask` | 看／全 | 一般／送 |
| `crew.forkTask` | `{key, task, direction, member?}` → `CrewTask` | 全 | 開新 |
| `crew.batch` | `{key, tasks ≤ 200, action, text?, how?, member?}` → `CrewBatchResult`（每個只有代號與原因），電腦逐一把關 | `stop` 看＋送，其餘全 | 一般；`send` 另算送 |
| `crew.digest` | `{project, day, after?}` → `CrewDigest` | 看 | 一般 |
| `crew.handIn` | `{task, step: withdraw｜release｜mark_merged｜mark_rejected, …}` → `CrewTask` | 全 | 一般 |
| `crew.watches`、`crew.cancelWatch` | `{project}` → `CrewWatches`；`{watch}` → `CrewWatch` | 看／全 | 一般 |
| `crew.jobs`、`crew.stopJob` | `{project, after?}` → `CrewJobs`；`{project, job}` → `CrewJob` | 看／看＋送 | 一般 |
| `crew.machines` | `{project}` → `CrewMachines`（狀態指令用電腦 20 秒的快取） | 看 | 一般 |
| `crew.openGoalAnew` | `{goal}` → `CrewGoal` | 全 | 開新 |
| `crew.taskDiff` | `{task, file?, after?}` → `CrewTaskDiff`（沒有 `file` 時列檔案與代號；每頁 128 KiB，放得下就整個 hunk；一個 hunk 超過一頁時切成幾段，每段照 git 的算法標自己的起始行與行數，`next` 是 `n<hunk>_<行>`，照 `next` 讀得完） | 看 | 一般 |
| `crew.approve` | `{task, question, approve, note?}` → `CrewTask`；指令放不下全文（`isCut`）時電腦拒絕 | 全 | 送 |
| `crew.worktrees`、`crew.removeWorktree` | `{project, after?}` → `CrewWorktrees`；`{project, id, confirm, unmerged?}` → `CrewWorktrees` | 看／全 | 一般 |
| `crew.agents`、`crew.setAgentChoice` | `{project}` → `CrewAgents`；`{project, agent, model?, effort?}` → `CrewAgent` | 看／全 | 一般 |
| `crew.oldWorktrees`、`crew.cleanOldWorktrees` | `{project}` → `CrewOldWorktrees`；`{project, confirm}` → `CrewOldWorktrees` | 看／全 | 一般 |

沒宣告 `crew2` 的手機：電腦送出前呼叫 `ForOlderPhone::for_older_phone`，新欄位拿掉、新字值併成最接近的舊值，`inbox`、`watch`、`job` 事件（`is_crew2_only`）不送。`crew.updateProject` 的新欄位（合併後保留、備用 worktree 0～3）與成員卡的新欄位電腦照收（只送給方法表有第二期協作方法的電腦）；帶指令欄位一律 `invalid{body}`。

**新代碼**：`Missing` 加 `ask`、`watch`、`job`、`worktree`、`agent`、`file`，`unsupported` 的 `what` 加 `notYet`、`terminalMenu` 與各能力名；舊手機讀成 `unknown`。**稽核**（`remote.activity`，只記代號）：`slashCommand`、`setEffort`、`setting`、`stopTask`、`branch`、`endChat`、`worktree`、`subSession`、`crewAsk`、`crewReview`、`crewFork`、`crewBatch`、`crewHandIn`、`crewWatch`、`crewJob`、`crewApprove`、`crewWorktree`、`crewAgent`；`retry` 記成 `send`。

**電腦端怎麼分**：`cm-daemon` 的 `remote/api/served.rs` 列出還沒做的方法（`NOT_YET`）與會給的能力、features。各包做完自己的就從 `NOT_YET` 拿掉方法、在 `CAPABILITIES`／`FEATURES` 加上能力，註解行留著。每個動作 dispatcher 查一次開關，執行前再以當下的模式與開關查一次；手機開關的說明（「設定 › 手機」四種語言）跟著各包補。

### 對話「看」（P1）

電腦給 `fullItems`（`served.rs`），`chat.toolDetail`、`chat.panel`、`chat.watchPanel`、`chat.unwatchPanel`、`chat.panelRefresh`、`chat.taskOutput` 已做好。

- **項目與串流**：聊天服務的 `redact_for`／`StreamRedaction` 對有 `fullItems` 的手機只拿掉訊息的 `ref`（駕駛員工具的 `crew` 一律算出）。`remote/api/shown/` 以 `Sight` 再決定一次：宣告的手機看得到思考（每項 ≤ 16 KiB，串流片段同一界線，超過後的片段留空，等 `itemChanged` 與 `chat.itemText`）、斜線指令輸出、背景任務摘要、子對話卡的提示；工具在每個項目裡都只有一行摘要，明細只走 `chat.toolDetail`。`chat.itemText` 多給思考（記憶體與紀錄的 `t-`、`t@`），工具輸出不給。沒宣告的手機每個位元組不變：`remote/tests/older_bytes.rs` 對照在 349ae2309 錄下的 `older_bytes.json`。
- **`chat.toolDetail`**：記憶體的項目，沒有就讀紀錄（`History::item`）。第一頁有 `input`、`detail`（圖不帶位元組，改給 `images`），`output` 每頁 ≤ 64 KiB；項目只存頭尾時經聊天服務的 itemText 讀全文，讀不到時第一頁退回項目自己存的那段。放不下一個回答時先拿掉 `detail`（`isDetailCut`），再縮 `output`。駕駛員的工具與成員請求核准指令的那一行（`mcp__task__ask`）回 `notFound{item}`。
- **工具的圖**：`chat.image` 的 `tool:<n>:<item>` 只給有 `fullItems` 的手機，讀同一個項目 `detail` 裡的位元組；其他手機照舊 `notFound{image}`，也不碰聊天服務。
- **`chat.taskOutput`**：面板任務的結果（電腦端最多 64 KiB，`total` 是全長）；還在跑的背景指令先向外掛重讀最新的尾巴（`read_task_output`，最多等 5 秒；讀不到時照樣給上一次讀到的）。每頁 ≤ 64 KiB。
- **`chat.panel`**：從電腦的 `ChatDesktop` 逐欄做出（`remote/api/panel/made.rs`，每個欄位都點名，新欄位不決定就編不過）。不給 `sessionCwd`、`cli`、`org`、`baseRef`、`attention`、`compactingSince`（手機照狀態看到在忙，能停）、`usageLimit`（手機照佇列看到第一則沒送出，能再送一次或收回）與子代理的每一步（只給最後一步的工具名 `latestTool`）。任務最多 50 個；沒有 `fullItems` 時任務不帶 `summary`、`result`，`cards` 是空的。≤ 256 KiB，放不下依序拿掉已結束的舊任務、卡片輸入，並設 `isCut`。沒在跑的對話回空的面板。斜線指令的 `route` 要讀 P2 搬出的共用 JSON，P2 合併前一律 `unknown`（`panel/route.rs` 的 TODO）。
- **`chat.watchPanel`**：一個工作階段一個，再叫只換看的對話。手機讀過那段的 `chat.panel` 之後才開始告知；每次讀整份都重設比對的基準，`revision` 加一。電腦每秒最多看一次，和手機手上的比，變了的部分整份送，一則 ≤ 32 KiB，放不下的留到下一秒；單一部分就放不下，或手機落後（佇列超過 512 KiB），送 `reload`。對話停了面板變空，重新跑起來自動接上（看 `ChatChange::Listed`）。
- **`chat.panelRefresh`**：轉成電腦自己的 `DesktopRefresh`。五種都只向 CLI 讀（`$.session.usage`、`$.command.list`、設定、MCP 狀態），不會在對話裡跑任何東西，所以只要「看」。

### 對話「做」（P2）

電腦給 `slashCommands`、`skipQuestions`、`retry`、`unqueueDrop`、`effort`、`worktreeStart`（`served.rs`），`chat.setting`、`chat.stopTask`、`chat.files`、`chat.branch`、`chat.end`、`worktree.list`、`worktree.status`、`worktree.remove` 已做好。dispatcher 照開關與給了的能力讀一次；執行前再以當下的開關（`gate::still_allowed`）與這個工作階段給了的能力（`gate::check_given`）查一次；每個動作都記進 `remote.activity`。

- **斜線指令**：哪些指令開終端機畫面，電腦 App 與背景服務讀同一份表 `crates/cm-daemon/src/remote/api/slash_routes.json`（`slashRoutes.ts` 經 `@slashRoutes` 讀，背景服務是 `remote/api/slash.rs`）。手機以 `/` 開頭的訊息（`chat.command` 的 `send`，`chat.start`、`list.start`、`chat.resume` 的第一句）指令名不分大小寫、前面的空白不算，是 42 個終端機畫面（`terminalScreens`）之一就回 `unsupported{terminalMenu}`；`terminalScreensAlone` 的 7 個（`/export`、`/goal`、`/fast`…）只有單獨打才開畫面，後面有字就照送；`/usage` 相反，後面有字時才開，也回 `terminalMenu`；其他照送（要四個全開）。`/cd` 到還沒去過的資料夾也會開畫面，不在表裡（去過的不開），電腦 App 與手機都照送。電腦 App 自己還認得 `/undo`、`/plugins` 這類別名（`slashRoutes.ts` 的 `OTHER_NAMES`）：Claude Code 的指令清單不列它們，清單裡出現同名的就是使用者自己寫的指令，照一般訊息送，否則換成它的本名再查表（`/plugins install x` 等於 `/plugin install x`）；手機送來的別名不擋。`chat.panel` 的每個指令帶 `route`：`context`、`model`、`effort`、`cost`、`usage` 由手機開自己的面板，`terminal`，其餘 `conversation`。
- **強度、再送一次、刪除等待中、整張略過**：`setEffort` 只收 `controls.efforts` 列出的值，否則 `unsupported{effort}`；`retry` 要對話在跑；不帶 `isBackToBox` 的 `unqueue` 要那則還在佇列，否則 `notFound{item}`；提問卡 `isSkipped` 照常對照那張卡。這幾項、斜線指令與子對話的回答，`check_given` 再對照給了的能力，沒給回 `unsupported{能力名}`（`unqueueDrop` 只有電腦查）。
- **`chat.setting`**：轉成電腦 App 自己的命令（`SetFast`、`SetOutputStyle`、`SetUltracode`、`SetEngine`、`ReconnectMcp`、`SetTier`），只為這一次加上 `desktopControls`。先對照電腦現在的面板：CLI 沒說過快速模式回 `unsupported{fast}`；風格鎖住或不在清單回 `unsupported{outputStyle}`；伺服器不是 `all` 也不在清單回 `unsupported{server}`；模型沒列那一個速度檔回 `unsupported{tier}`；對話沒在跑回它為什麼沒在跑。登入要電腦前的人授權時回 `engineBlocked`，什麼都不改。CLI 的結果在面板的 `outcomes`（同一個 key）；MCP 重新連線的 `done` 是 Claude Code 說要連的伺服器都連上了，有任何一個沒連上（或它不認得）是 `failed`；各自怎樣看 `mcpServers`，剛連完時它可能還是上一次的。回合進行中要等它結束才會去連：60 秒沒有回答先是 `unconfirmed`，之後 Claude Code 說了，同一個 key 換成它說的結果。
- **`chat.stopTask`**：只停面板上還在跑的任務（否則 `notFound{task}`），用電腦的 `StopTask`（只為這一次加 `tasks`）；結果在 `outcomes`。
- **`chat.files`**：問對話自己的 bridge（`list_files`，根目錄是對話現在的資料夾，問 24 個，同電腦 App），只留 `@` 放得下的相對路徑（沒有引號、`#`、控制或格式字元），最多 12 個。
- **`chat.branch`**（`chat/phone_branch.rs`）：倒回與分岔要對話在背景服務裡跑，以它的 bridge 複製 Claude Code 的紀錄（`copy_session`，只讀），新對話在電腦替手機開的 host 以 `--resume` 接著跑；那則之前什麼都沒有時，在同一個資料夾與 worktree 開新的。複製成新對話用 Claude Code 的 `--fork-session`，原對話跑不跑都行；它的編號要等新的 Claude Code 報到才知道，所以那時才回答，最多 20 秒，等不到就回代用名（〈Codex〉的〈對話的編號〉，兩家相同）。新對話的模式照 `chat.resume` 選（`resume_mode`）。從自己的訊息：複製到它之前，紀錄裡的原文當草稿回來，圖重新存成這個帳號的上傳；從回覆：複製到下一則訊息之前，沒有下一則就整段。倒回時原對話結束（同電腦關掉分頁），只限電腦替手機跑的；開在電腦分頁或 App 的引擎回 `chatOpen{thisComputer}`，Linux 的 Claude Code 開著回 `chatOpen{linux}`，什麼都不動（已定 6.1）。倒回完成後，背景服務照電腦 App 的做法把兩段分清楚（`conversations/rewound.rs`）：原對話的名稱前面加「（倒回前）」（用 App 的語言，同名時編號，已有標記的不再加），使用者自己取的名稱與置頂跟到新的那段；沒能改名時倒回照樣算數，只記一行日誌。分岔與複製成新對話不改名。正在回覆或等卡片時、那則還沒寫進紀錄時回 `busy`；協作的對話回 `unsupported{crew}`；同一個 key 再送拿到第一次的回答。草稿放不下一個回答時先拿掉圖的預覽（從最後一張），再縮文字並設 `isCut`。
- **`chat.end`**（`chat/phone_acts.rs`）：只結束電腦替手機開的 host（`madeFor: phone`）裡的對話，紀錄留著；開在電腦分頁或 App 的引擎回 `chatOpen{thisComputer}`，Linux 的 Claude Code 開著回 `chatOpen{linux}`；已經沒在跑就是已結束，回 `{}`。
- **worktree**（`remote/api/worktrees.rs`）：清單、狀態、移除都問這個帳號正在跑的對話的 bridge（`worktrees.py`，忙碌、鎖住、有沒有別處沒有的東西和電腦 App 同一套判斷），電腦不在這台機器上跑 git。帳號在這個專案（狀態與移除：在任何專案）沒有對話在跑時回 `notFound{conversation}`，手機先說明再停用。id 是 worktree 路徑的雜湊（32 個十六進位字元），不帶路徑；`worktree.status`、`worktree.remove` 也收對話列上的 worktree 名稱。`worktree.list` 最多 50 個、新的在前，`conversations` 是這個專案的對話列裡在它裡面的數目。`worktree.remove` 有沒提交的變更或領先的提交、沒帶 `unmerged` 時回 `unmerged{ahead, changedFiles}`、不刪；有程式在裡面回 `chatOpen{linux}`；鎖住回 `busy`；同一個 key 再送拿到第一次的回答。
- **以 worktree 開新對話**：`chat.start`、`list.start` 帶 `worktree` 時，電腦先看資料夾在不在 git 儲存庫裡（只看這台電腦上有沒有 `.git`，不跑 git），不在就回 `unsupported{worktree}`，不讓 Claude Code 開到一半才失敗；名稱是儲存庫已有的 worktree 就開那個（不改起點），其他名稱或沒有名稱開新的；有給 `base` 才把起點交給 CLI（`worktree.baseRef`）。
- **稽核**：`slashCommand`、`setEffort`、`setting`、`stopTask`、`branch`、`endChat`、`worktree`；`retry` 記成 `send`，刪除等待中記成 `unqueue`。dispatcher 擋下的也記（`audit_refusal`）。「設定 › 手機」的完整訪問說明（四種語言）列出新增能做的事。

### 子對話（P3）

子對話的規則從 App 的 `subSession/` 搬進背景服務（`cm-daemon` 的 `chat/sub_sessions/`），桌面與手機看同一張卡、照同一套規則。

- **卡片**：Claude 要開子對話（`mcp__cm__start_session`）時，對話裡有一張一般的卡 `CardAsk::SubSession {title, prompt, folder?, isWorktree?, session?, refusal?, limit?, provider?, resetsAt?}`，id 是 `request-<bridge id>`。等待中時不改變對話的狀態（列表不算「需要你」，和以前一樣）。回答是 `chat.command` 的 `answer {kind: subSession, isStarted}`：開始要四個全開、略過要看＋回答（`needs.rs`），手機另要拿到 `subSessions`。`is_answerable_away()` 對子對話卡是真。
- **背景服務做的事**：照原本的規則決定（使用者這一輪自己的訊息允許一次免卡片開始、每段對話 8 個／每個帳號 12 個／10 分鐘 8 次／深度 6，設了「同時進行的任務」時照它算、資料夾必須在上層的資料夾或共用給帳號的資料夾、要 worktree 時檢查 git），通過就在自己開的 host（記錄 `{"madeFor": "subSession"}`）以新的工作階段 id 開子對話：沿用上層的模式、模型、強度與引擎，第一則訊息是任務說明（含群組的共用筆記資料夾），並以 `conversations.link` 記下上下層。不通過時回絕並告訴 Claude 原因與數字。開 host 時使用者同時進行的對話已滿（`chat_limit_reached`，已結束的不算）回絕 `chatLimit`，`limit` 是最多同時進行幾個，告訴 Claude 請使用者關掉幾個不再需要、還在進行的對話分頁；開 host 的其他失敗照舊回絕 `folder`。`list_sessions`、`send_to_session` 也由背景服務直接回答；`list_sessions` 每段帶現在的模型與強度，後面是這段對話自己的，和它的選單有哪些模型、各有哪些強度。
- **卡片的結果**：背景服務回答外掛時把結果放進 `label`（`{"kind":"subSession","isStarted",session?,refusal?,limit?,resetsAt?}`），外掛回 `answered` 後卡片變成已回答，`ask.session` 或 `ask.refusal`（`chatLimit` 時連同 `ask.limit`）一起出現；重建或重播時從同一個 `label` 讀回。開始＝有 `session`，回絕＝有 `refusal`，略過＝兩者都沒有。
- **回報**：子對話每輪結束，最後一段回覆（長的只留開頭與結尾）以 `[Sub-session update]` 開頭交回上層；上層閒著、佇列是空的、沒有等待中的卡、電腦的輸入框沒有字、也沒有附圖或附檔（host 記錄的 `chat.draft`、`chat.hasAttachments`），也沒有倒回進行中，才在 0.7 秒後送出；同時等著的回報併成一則。子對話壞掉、不能再用時也告訴上層，附上最後一段回覆；同一段子對話的回報一份接一份送，這一句一定排在它各輪的回報後面，上層最後聽到的就是它不能用了。等著的回報存在 `<資料>/sub_sessions/<session>.json`，檔名是上層目前的 session，送完就刪；背景服務重新啟動後，上層接續時讀回來送出，換了 host 也一樣。回報項目帶 `isReport: true`。
- **換模型與強度**（2026-12-23）：一段對話可以把它開著的子對話換到別的模型與思考強度。兩個入口，規則只有背景服務這一份（`chat/sub_sessions/switching.rs`；怎麼說在 `switch_words.rs`）：
  - **Claude 用 `mcp__cm__set_session_model`**：外掛送 `{kind: "session_model", input: {sessions?, model?, effort?, isAsked}}`。只有使用者自己的訊息開始的那一輪才換，和免卡片開始看同一個紀錄（`consent.rs`），但不佔用那一次；其他時候直接回絕，請 Claude 先問使用者，不另外出卡。`model` 照這段對話自己的模型選單認（id、全名或名稱），選單沒有就回絕並列出有的；`effort` 是 `low`…`max`，`extra` 讀成 `xhigh`。不帶 `sessions` 是開著的全部。
  - **桌面的模型選單**：`chat.subSessionModels` 說開著幾段、其中幾段不同，`chat.switchSubSessions` 讓它們換成這段對話自己的模型與強度，每段回一列結果。只收 `gui` 用戶端，外掛介面不開放，手機協定沒有對應的方法或動作。
  - **換得到哪些**：這段對話自己直接開的、還開著的。沒開著的只說沒開著，不替使用者打開。駕駛員與成員的對話、外掛開的對話都不能用。
  - **什麼時候換**由子對話自己的引擎決定（`cm-chat` 的 `conversation/wanted.rs`，`Input::SwitchWhenIdle`）：閒著的馬上換；正在回覆、壓縮、等卡片或等回答的，等這一輪結束後 0.3 秒，在下一則等著的訊息送出之前換；還在啟動的，在第一則訊息之前換。先換模型，確認生效了才換強度。
  - **換不成的**：開著快速模式而新模型沒有快速模式時不換；新模型沒有那個強度時只換模型，不替使用者另挑一個；已經是的不動。模型沒換成，強度也不換。
  - **使用者後來選的為準**：等著換的時候，使用者在那段子對話裡另外選了模型、強度或 Ultracode（畫面、終端機都算），等著的就作廢；沒被收下的（例如佇列滿了）不算。再要求一次時以後一次為準。Claude Code 自己換的（外掛事件 `model` 的 `isAuto`）不算使用者選的。
  - **等多久**：每一步照舊 30 秒沒有回音就算沒有確認；每段各自換，一段卡住不拖住別段，整個請求最多等 100 秒。子對話的 `claude` 比模型清單舊、別名在那裡還是前一版時，改用全名再送一次。
  - **之後的結果**：換成了不另外送訊息，`list_sessions` 看得到；沒換成的，在那段子對話的下一次回報裡加一行。還在等的（與還沒告訴上層的失敗）存在子對話 host 的對話記錄（`switch`），背景服務重新啟動或接續後照樣換。
  - **新對話也會沿用**：帶名稱的 `/model`、`/effort` 會把選的存成這個帳號之後新對話的預設（`max` 不存），沒有只換這一段的寫法（2.1.357 試過）。終端機裡不帶名稱時打開的選單可以按 `s` 只用在這一段，但它佔住終端機、只列幾個模型，要替使用者操作畫面，所以不走那條。Claude Manager 也不去改帳號的設定檔，改成說清楚：工具的回答請 Claude 告訴使用者哪一項成了預設（真的換了的才說），選單的小字也寫著。以後 Claude Code 要是有不佔住終端機、只換這一段的寫法，就改用它。
- **桌面**：App 改畫背景服務的卡並以 `answer` 回答；看到卡片開始了、而背景服務還在自己的 host 跑那個工作階段時，在上層分頁底下開一個背景分頁接上它（`resume`）。背景服務不再把 `appRequest` 送給桌面。
- **協作的對話**：駕駛員與成員的對話（背景服務自己跑的）沒有子對話：這四個工具的請求都不成為卡片，背景服務馬上回絕，並請 Claude 改用協作自己的工具，不讓那一輪等著。
- **舊版 App 存著的待送回報**：0.1.57 以前 App 存在分頁記錄（`chat.outbox`）裡、還沒送出的子對話回報，更新後不送。它們留在更新前那個 host 的記錄裡（更新一定先結束所有對話，子對話也一起結束，上層分頁按［繼續］時由新的 host 接手記錄）。要送出得在背景服務啟動時做一次性的搬移：改寫 App 擁有的記錄，或另外記下「已搬過」，否則每次重新啟動都會再送同一則；而且只有更新那一刻剛好有回報在等才會發生。風險與工作量不划算，所以不做。
- **兩家互開的欄位**：帳號裡 Claude 和 Codex 都有時，`start_session` 多一個可以不寫的 `agent`（`claude`、`codex`），不寫就是這段對話自己那一家。
  - **外掛怎麼知道有哪幾家**：背景服務送 bridge 一行 `{"type":"session_agents","agents":["claude","codex"],"about":"…"}`，只在帳號有兩家時才送，登入、裝好、加入或移除之後說法變了再送一次；變回只有一家時送空的（`"agents":[],"about":""`），工具回到原樣。bridge 在 `/hello` 的回答裡帶 `sessionAgents`，外掛已經打過招呼的就排進它的指令。外掛照著把 `about` 接在工具說明後面、把 `agents` 當成 `agent` 能填的字，說法變了才把工具重新登記一次（模型會重讀一次工具）；沒收到時工具和以前一字不差。
  - **卡片**：`provider` 是要交給哪一家，只在和這段對話不同家時才有，Claude 也寫出來。關於某一家的回絕（`providerMissing` 沒有這一家、`notInstalled` 還沒裝好、`signedOut` 沒登入、`serverFailed` 起不來、`noWorktree` 還不能在新的 worktree 裡開始、`nearLimit` 額度快用完）說的就是 `provider`，沒寫時是這段對話自己那一家；`nearLimit` 知道什麼時候恢復時帶 `resetsAt`。告訴模型的字帶那一家的名字（`agents.rs`、`refusal.rs`）。
  - **文字**：交代、追問與回報只在兩家不同時多說是哪一家：任務說明的最後一段多 `which is with Claude`，追問的開頭多 `the Claude conversation`，兩者都寫明對方的話不是使用者的話；回報在 `(id …)` 之後多 `, with Codex,`。同一家之間一個字都沒變。`list_sessions` 每段多 `agent`，最後一行說帳號有哪幾家、哪一家現在不能用。
- **兩家互相交代**（2026-12-24）：Claude 的對話和 Codex 的對話可以互相交出一件事、拿回結果、再追問。以下只在兩家不同時才有，同一家之間照舊。
  - **Codex 的對話也有這些工具**：`start_session`、`send_to_session`、`list_sessions`，由背景服務自己的 `builtin:own/cm` 給（`mcp/builtin_sessions.rs`），哪一段對話在叫看連線的令牌（`docs/codex.md`〈對話用得到的工具〉）。檢查、上限、卡片與回報是同一份規則。協作的對話沒有，子代理叫了會被回絕。`set_session_model` 它沒有；Claude 的也只換得到同一家的子對話。
  - **開始的時候**：權限模式跟著上層，絕不比它寬；模型與強度用那一家在這個帳號裡的預設。另一家起來要幾秒，這段時間卡片寫著正在開始，不能再按略過；起來了才回答上層，最多等 15 秒。沒起來的，上層當場聽到原因，卡片也寫著，不另外送回報。
  - **來回滿十次先停下來**（`exchanges.rs`）：任務說明、每一句追問、每一次回報各算一次。使用者一直沒說話時，第十一次先留著，上層的對話裡出一張一般的提問卡：［繼續］再給十次，［停在這裡］就不再送。使用者在兩段中的任何一段說了話，次數從頭算，留著的也送出去；按［繼續］時子對話已經關了，就告訴上層那一句在等它被打開。下面〈結束〉的那些消息不算來回，也不用等，照樣告訴上層。次數、留著的話與卡片存在 `<資料>/sub_sessions/exchanges/<上層的 session>.json`，背景服務重新啟動後照舊。
  - **停在終端機裡**：Claude Code 在沒去過的資料夾會先問要不要信任它，背景服務只說出來、不替人按（`docs/daemon-chat/protocol.md`〈`dialog` 的 `prompt`〉）。卡片寫著它在等使用者，上層也聽到；回答以後，它的任務自己送進去。三十秒還沒開始、畫面又認不出來的，說它停在終端機裡，請使用者打開看看。
  - **額度快用完**：那一家的用量到了協作停止派工的那條線（`Archive::near_limit`），新的子對話不開，追問也不送，上層當場聽到幾點恢復；不重試，也不換帳號。上層自己這一家快用完時，回報照樣送到，但在不是使用者開頭的那一輪裡它不能再把話交給另一家：那一句沒有送，它聽到幾點恢復，先停下來把情況說清楚。使用者開頭的那一輪照常。
  - **結束**：除了每輪做完的回報，這些也馬上告訴上層，寫明打開以後會怎樣：還沒做完就被使用者停下；做到一半被關掉；還沒拿到任務就關了；不能再用這裡的畫面，改在終端機裡跑；程式不能再跑了。停掉上層不影響子對話。結束 App 或停止帳號時正做到一半的，也算被關掉：那一句留在上層的待送清單裡，下次打開上層時送進去，它會自己先跑一輪。
  - **刪除**：刪掉一段對話時，等著送進它的話、它和子對話來回的次數與留著的話一起刪（`conversations/between.rs`）。別的帳號還留著同一段的不刪。
- **舊手機／舊電腦**：沒拿到 `subSessions` 的檢視者收不到 `folder`、`isWorktree`、`session`、`refusal`、`limit` 與 `isReport`（`redact_for`）；沒拿到 `codex` 的手機收不到 `provider` 與 `resetsAt`。舊電腦沒有這張卡，手機照舊只在列表樹看到子對話。`refusal` 只是一個字（不帶欄位），不認得的讀成 `unknown`：0.1.59 起的電腦 App 照「無法開始」顯示、不寫原因，Rust 端（手機、讀回 `label` 的舊背景服務、外掛 SDK）讀成 `Unknown`；`limit` 是新的可省略欄位，舊的一方略過。Linux 裡的外掛只把 `message` 交給 Claude（最多 300 字），不讀 `label`。

### 協作（P4）

電腦提供 `crew2`（`served.rs` 的 `FEATURES`）與上表全部協作方法。實作在 `remote/api/crew/look.rs`（讀）、`steer.rs`（動作），手機看到的樣子在 `remote/crew/view/`（`notes.rs` 任務標記、等待、提問、回報卡、交件、條件；`inbox.rs` 收件匣、駕駛員提問、今日；`work.rs` 背景作業、機器、worktree、本機 agent、改動）。

- **兩種手機**：`View.crew2` 由這個工作階段的 `computer.get` 決定；`View` 的對外方法（任務、詳情、目標、專案、成員、合併、傳話）沒有 `crew2` 時在裁切前就呼叫 `for_older_phone`，所以裁切與分頁也和第一期一樣。`crew.watch` 的 `inbox`、`watch`、`job` 只給 `crew2`，中途換了 `computer.get` 也照新的給。協作方法的拒絕對沒有 `crew2` 的手機一樣先併成舊的代碼。合併交件時 `crew2` 讀到 `handed_in`，舊手機讀到 `merged`（兩者都帶 `isHandedIn`）。
- **代號**：worktree 是 `w` 加路徑的 SHA-256 前 16 個十六進位字，改動的檔案是 `f` 加「任務＋路徑」的同樣雜湊；手機照代號移除或讀檔，電腦當下重列一次找回路徑，找不到回 `notFound{worktree｜file}`。移除時任務還在做或已交件回 `crew{active}`；沒併而手機沒帶 `unmerged` 回 `crew{notNow}`、`field: unmerged`，手機再問一次才帶。背景作業的代號是電腦的 `<連線>.<名稱>` 把 `.` 換成 `_`（請求的代號不能有 `.`）。
- **分頁**：收件匣、今日、審查意見、背景作業、worktree、改動的 hunk 用 `after: n<已給幾筆>`，每頁 ≤ 128 KiB；今日把五個清單依序接起來算筆數。條件、舊版 worktree、本機 agent 只有一頁，放不下的從尾端拿掉。
- **指令**：核准卡、收件匣的核准與交件卡、專案 `workflow` 照原文（`CrewCommandText::of`）；背景作業的指令與輸出、改動的 hunk 像工具輸出：家目錄寫 `~`、像機密的行換成 `…`，私鑰整段（BEGIN 到 END 每一行，hunk 的行一起看，`teams/secrets.rs`）也是。`crew.approve` 先讀任務的提問：題號不符回 `crew{answered}`，指令放不下全文（`isCut`）回 `crew{needsPerson}`，都不動任務。
- **路徑**：範圍、超出範圍、回報卡的檔案與佐證、審查意見、條件的路徑都寫成相對於 worktree 或專案資料夾；在外面的只剩最後一段。本機 agent 的程式、參數、Codex 資料夾只把家目錄寫成 `~`。
- **只改得到的**：`crew.updateProject` 收 `keepMergedWorktrees`、`spareWorktrees`；成員卡收 `specTemplate`、`handbookSections`。`crew.setAgentChoice` 的模型與強度要在 `crew.memberChoices` 列出的裡面（讀不到清單時照格式檢查），程式、參數、並行數、Codex 資料夾照舊。
- **動作的通道**：回答或略過提問、退回審查、核准、批次的傳話走「話」的順序；分岔、交件、移除 worktree、清理舊版、批次的收掉佔 git 名額；看改動、審查意見、worktree 清單、機器佔讀程式的名額。分岔與批次以 `key` 防重送（`again.rs`）。
- **PR #8、#9 新增的（2026-12-09 併入）**：給宣告 `crew3` 的手機（〈第三期契約〉）。只有 `crew2` 的手機照第二期讀，由 `ForCrew2Phone::for_crew2_phone` 併：駕駛員開的新目標（提問與收件匣的 `new_goal`）與交接的 `nearly_full` 讀成 `unknown`；「任何一個檔案」的條件（`files`）讀成 `file`，路徑以「, 」接成一個（≤ `CREW_PATH_BYTES`）；駕駛員交給使用者的指令提問 `to` 是 `you`；`crew.approve` 只核准這一次。提問與收件匣的輕重緩急、期限與提醒、成員的白話說明（`summary`）、駕駛員的建議（`passedOn`）、背景作業的 pid、機器面板的對話名額與磁碟、成員的模型家族休息、額度預估、專案的唯讀資料夾、儀表板指令、駕駛員開目標的設定、目標的三種收掉結果都不給它。
- **討論板第一期（`crew4`，2026-12-11，`docs/crew.md`〈討論板〉〈手機〉）**：手機在 `computer.get` 宣告 `crew4`；要 `crew4` 就等於也要 `crew3` 與 `crew2`，電腦只在同時給了 `crew3` 時給 `crew4`（`PhoneFeature::granted`；`PhoneFeature::ALL` 依序是 `crew2`、`crew3`、`crew4`、`chatTerminal`、`chatTerminalFit`、`codex`；`served.rs` 的 `FEATURES` 有 `Crew4`）。daemon 的 `Sight` 多 `crew4`，`View.crew4` 只在 `crew3` 也成立時才成立。沒有新方法、沒有新的請求欄位，只多兩種字值：
  - 收件匣的 `CrewInboxKind::Thread`：討論板的一串在等使用者（`goal`、`id`＝串、`task`＝開串的成員、`title`＝目標的標題、`text`＝第一則貼文）。手機在收件匣列出這一項；看與回覆用下面第二期的方法。
  - 條件的 `CrewCondition::Answer{thread, from?}`：成員用 `wait{answer}` 等討論板的回答（`thread` 裁到名稱的長度；`from` 是被問的任務，沒有是駕駛員）。
  - 降級：沒拿到 `crew4` 的手機（只有 `crew3`，或只有 `crew2`）把這兩種讀成 `unknown`：`view/inbox.rs` 經 `CrewInboxKind::for_crew3_phone`，`view/notes.rs` 的條件直接給 `unknown`；`ForCrew2Phone::for_crew2_phone` 也把兩者併成 `unknown`。收件匣的件數照樣對得上，其他位元組不變（`crew3_tests.rs` 的 `only_a_phone_given_crew4_reads_the_board`）。
  - 不送的：交接頁的 `threads` 與 `decisions`、專案的 `board` 與 `boardIgnored`（模式在 `crew.board` 的 `budget.mode`）；`crew.updateProject` 不收討論板的設定（只在電腦改）；聊天合約的 `CrewCall` 還沒有 `board` 工具。
- **討論板第二期（`crew4`，2026-12-11）**：看與回覆討論板、收尾、叫醒，和任務的討論標記與驗證。型別在 `cm-remote` 的 `api/crew/board.rs`（欄位與字值同 `cm-proto` 的 `crew_board.rs`；手機寬鬆讀，不認得的字值是 `unknown`），檢查在 `checks4.rs`；電腦端在 `remote/api/crew/fourth.rs`（請求）、`remote/crew/view/board.rs`（手機的樣子）、`feed.rs`（事件）。`served.rs` 只在五個方法都做好時給 `Crew4`。
  - 方法（都只收拿到 `crew4` 的工作階段，其他回 `unsupported{crew4}`；格式不合回 `invalid{field}`，在檢查 `crew4` 之前）：

    | 方法 | 請求 → 回答 | 開關 | 計次 | 稽核 |
    |---|---|---|---|---|
    | `crew.board` | `CrewBoardQuery{goal, filter?: {kind?, member?}, after?}` → `CrewBoard{project, goal, threads, decisions, budget, next?}` | 看 | 一般 | — |
    | `crew.thread` | `GetCrewThread{thread}` → `CrewThread`；給使用者的貼文記成已讀 | 看 | 一般 | — |
    | `crew.boardPost` | `PostCrewBoard{key, goal, thread?, kind, to?, isToLead?, isToAll?, paths?, text}` → 那一串；同一個 `key` 重送回第一次那串，不會發兩次（`again.rs`） | 四個全開 | 送 | `crewBoardPost`（目標） |
    | `crew.boardSettle` | `SettleCrewThread{thread, to: decided｜closed｜open｜lead, text?}` → 那一串 | 四個全開 | 送 | `crewBoardSettle`（串） |
    | `crew.boardWake` | `WakeCrewThread{thread}` → 那一串 | 四個全開 | 送 | `crewBoardWake`（串） |

  - 手機的檢查（電腦照 App 的路再檢查一次，`crew::handlers` 的同一組呼叫）：串的代號是 `h` 加 12 個小寫十六進位字；`kind` 只能是 `question`、`answer`、`warning`、`decision`（`claim`、`system` 回 `invalid{kind}`）；`answer` 要 `thread`；`isToAll` 只配 `warning`、`decision`；`to` 最多 4 個任務、不重複；`paths` 最多 20 個，相對於儲存庫（開頭 `/`、`~`、磁碟代號、`\`、`..` 段都回 `invalid{paths}`），每個 ≤ 512 位元組；`text` 非空白、≤ 2,000 字、沒有控制字元（換行與 tab 可以）；`to: decided` 要 `text`；`filter.member` 是卡的代號；`after` 是電腦的游標（一行、≤ 2 KiB）。文字送進電腦前照 `said` 清理（與 `crew.send` 同），像機密的照 App 回 `crew{secret}`。
  - 手機的樣子：貼文是模型的話，地方照手機讀法、像機密的行換成「…」；卡名一行、≤ 256 位元組；`CrewPoster` 是任務時多 `title?`（那個任務的標題，一行、照任務標題的上限；收掉的任務也有，電腦還留著紀錄就給，讀不到就沒有；駕駛員、你、系統沒有）；路徑相對於儲存庫，在外面的只剩最後一段；系統貼文的 `fact.title` 一行。`crew.board` 一頁最多 50 串，每串只帶開串那則與最新一則（`CREW_THREAD_PREVIEW_POSTS`），每則 ≤ 1 KiB（`total` 說原長），`more` 是沒帶的則數；`decisions` 最多 20 則，同樣 ≤ 1 KiB。放不下 128 KiB 時從尾端少給串（`next` 改成最後一串的游標，與電腦同格式 `<毫秒>:<串>`），再不夠從最舊的決定拿掉。`crew.thread`、動作的回答、事件的串是整串，每則 ≤ 8 KiB；放不下 256 KiB 時保留開串那則、從其後最舊的拿掉，`more` 說幾則。
  - 事件：協作串流的 `CrewChange::Board{board: CrewBoardChange{project, goal, threads, budget}}`（`kind: "board"`），只給在 `crew.watch` 且有 `crew4` 的工作階段。每串變了各送一則、`threads` 只有那一串（整串，同上）；只有預算變時 `threads` 是空的。依串（只有預算時依目標）保留最新的，每秒最多一次，同其他變化。
  - 審查意見：`crew.reviewComments` 的每則多 `evidence?`（審查跑的指令與輸出，照工具輸出清理、≤ 2 KiB，`CrewText`）與 `isUnproven?`（未證實：`crew.sendBack` 會拒絕它，回 `crew{unproven}`），只給 `crew4`，手機據此不讓人勾選。
  - 成員卡：陣容卡與 `crew.applyLineup`／`addMember`／`updateMember` 的卡多 `isVerifier?`（是不是驗證員；沒給是照卡原本的，新卡為否），只有 `crew4` 讀得到也寫得進：沒有 `crew4` 的工作階段寫了也不採用，套用編修過的陣容時照提案的。
  - 任務：`CrewTask.board`（`{owed?, warnings?, asked?}`，都是 0 時沒有）與 `CrewTask.verification`（`{state, member?, memberName?, chosen?, skip?, review?, round?, roundLimit?, isSameFamily?}`；`roundLimit` 是交給駕駛員前的輪數 3，沒人驗證時沒有）只給 `crew4`；只有 `crew3` 或更舊的手機兩者都沒有（`ForCrew2Phone` 也拿掉）。
  - 拒絕：`crew{reason, field?}`。討論板加的字值（只在討論板方法出現，所以只有 `crew4` 會遇到）：`no_owner`（問題的路徑沒有擁有者，點名任務或駕駛員）、`too_wide`、`too_many_questions`、`too_many_posts`、`no_question`（串裡沒有可叫醒來答的問題）、`not_yours`、`closed`。驗證的 `unproven`（標成未證實的意見不退回）來自 `crew.sendBack`，任何手機都可能遇到，沒有 `crew4` 的讀成 `unknown`。`verifying` 保留未用：合併還在等驗證員時，`crew.mergeTasks` 回 `refused` 的那筆 `CrewMerge`，`reason` 是電腦的英文原句（`mergeNotes.json` 的 `verifying`），手機照原句對應自己的說法，對不上就照原文顯示。狀態變了、討論板關著、任務收掉了都是 `not_now`，手機重讀那一串；`too_long` 是 `tooLarge{field, limit}`；串或任務不存在等其他原因是 `invalid{field}`（`thread`、`to`、`answer`、`kind`、`paths`、`after`）。
  - 推播：一串開始等你（收件匣多一項 `thread`）時推一次，`CrewGoal` 的 need `thread`（碼 21，`push-format.md`；舊手機讀成 `Other`），標題是目標，fallback「有一串討論交給你決定」，不帶貼文；那個目標沒有串在等你時收回；跟著「需要我時」（`needsYou`）。依收件匣事件判斷（`push/crew.rs` 的 `inbox`），daemon 啟動前就在等的不推。

## 第三期契約（2026-12-09）

手機看與操作對話的終端機（手機儲存庫 `docs/terminal.md`），和同事 PR #9 的協作補齊（`docs/crew-pr9-parity.md`）。全部是新增：`API_VERSION`、`CHAT_PROTOCOL` 都維持 1。型別在 `cm-remote` 的 `api/terminal/`（終端機）與 `api/crew/`（協作，欄位與字值標 `crew3`）；畫面的讀法在 `cm-chat-screen`，電腦與手機核心共用。

**怎麼對上**
- 手機在 `computer.get` 的 `features` 多宣告 `chatTerminal`、`crew3`（`PhoneFeature::ALL` 依序是 `crew2`、`crew3`、`chatTerminal`；2026-12-11 在 `crew3` 後面加了 `crew4`，見〈協作（P4）〉；2026-12-24 最後加了 `codex`，見〈Codex〉）。要 `crew3` 就等於也要 `crew2`；電腦沒給 `crew2` 就不給 `crew3`。電腦只回「手機要了、電腦也做得到」的（`served.rs` 的 `FEATURES`）。
- 新開關 `PhoneCapability::ChatTerminal`（`"chatTerminal"`）：只告訴拿到 `chatTerminal` 的工作階段。沒拿到的（舊手機、`computer.get` 之前），`computer.get` 的 `capabilities` 與 `capabilitiesChanged` 都拿掉這一項，收到的位元組和以前一樣（`Dispatcher::told`，`older_phone.rs` 有測）。聊天合約的 `Capability::terminal` 照舊永不給手機。
- 開關疊在完整訪問上：終端機的每個方法都要「看、送、回答、完整訪問、終端機」五個全開（`capability::CHAT_TERMINAL`），所以合約這一層不會比完整訪問少要求；`Switches::grounded`、鑰匙圈與 `state.db` 的副本由 Q1 做。
- `served.rs`：五個 `chatTerminal.*` 與四個新的協作方法先列在 `NOT_YET`（`computer.get` 不列、回 `unsupported{notYet}`），`FEATURES` 先不給 `chatTerminal`、`crew3`。測試釘住「給了功能就一定做好了它全部的方法，反之亦然」：Q1 拿掉終端機的方法時同時在 `FEATURES` 加 `ChatTerminal`，Q4 拿掉協作的四個時加 `Crew3`，註解行留著。
- 舊電腦：方法表沒有 `chatTerminal.open` 時手機停用終端機並說「更新電腦版」；`computer.get` 沒回 `crew3` 時不送 `crew3` 的請求欄位、不叫新方法。舊手機：不宣告，什麼都不變。

**終端機的方法**（「送」＝每分鐘 30 次那一類；「鍵」＝`RateClass::TerminalKey`，每支手機每分鐘 240 個，一次請求的鍵全部算進去或一個都不算，`RateLimits::take_many`）

| 方法 | 請求 → 回答 | 需要 | 計次 |
|---|---|---|---|
| `chatTerminal.open` | `OpenChatTerminal{chat}` → `TerminalOpened{subscription, sequence, terminal, generation, cols, rows, isDesktopWatching}`。`chat` 只收 `instance`、`session`（同 `chat.open`，協作用 `goal.chat`、`task.chat`）；請求不帶任何驗證證明（T1＝A）。同一段對話再開一次：同一個 `terminal` 與訂閱，接著送新的 `screen` | 五個全開 | 一般 |
| `chatTerminal.close` | `{terminal}` → `{}`；不是這個工作階段的也回 `{}` | — | 不計 |
| `chatTerminal.keys` | `PressTerminalKeys{terminal, generation, n, keys}` → `{}`。`keys` 1～16 個；`n` 從 1 起、這次打開內遞增，不大於上一次的不再按（回 `{}`） | 五個全開 | 一般＋每鍵一「鍵」 |
| `chatTerminal.send` | `SendToTerminal{terminal, generation, key, text, enter?}` → `{}`。`text` 不能空、≤ `MAX_SEND_CHARS`（且在 256 KiB 的請求內）；同一個 `key` 一小時內再送回第一次的答案 | 五個全開 | 送 |
| `chatTerminal.resync` | `{terminal}` → `Watching{subscription, sequence}`：串流從 `sequence` 接著走，那裡的第一則是新的 `screen` | 五個全開 | 一般 |

- `TerminalKey`（`camelCase`，不認得的一律拒收）：`esc`、`tab`、`backTab`、`up`、`down`、`left`、`right`、`enter`、`one`、`two`、`three`、`interrupt`。位元組固定在 `TerminalKey::bytes(is_application_cursor)`：方向鍵照這份畫面的游標鍵模式送 `ESC [ A` 或 `ESC O A`，`backTab` 是 `ESC [ Z`，`enter` 是 `\r`，`interrupt` 是 0x03（不是訊號）。
- `send` 的文字由電腦一律做成一次 bracketed paste（`cm_chat_screen::input::bracketed_paste`，去掉換行與 tab 以外的控制字元）再視 `enter` 按一次 `\r`；不經 `as_prompt` 與斜線指令的擋法。合約只擋空字串與長度。
- 手機的 `chat.command` 的 `answer {kind: terminal}`（權限卡「交給終端機」）：拿到 `chatTerminal` 的工作階段才讀得進（不帶 `viewer`），要五個全開，在任何模式都一樣（`needs.rs`）；其他工作階段照舊 `unsupported{terminal}`。電腦端照舊用 `check_in_mode` 再查一次。

**終端機的串流**（`StreamKind::ChatTerminal`，事件 `TerminalEvent`，`kind` 標籤；每則照訂閱的 `sequence` 連號，缺號時手機叫 `chatTerminal.resync`，`PhoneClient` 自己做）

| 事件 | 內容 |
|---|---|
| `screen` | `{generation, cols, rows, part, parts, data}`：一份快照（`Screen::snapshot_within(192 KiB)`）切成 `parts` 段，`part` 從 1 起，每段原始 ≤ 24 KiB、`data` 是 base64。手機收到第 1 段就以這個大小開新畫面，收齊才顯示。畫面本身就大於 192 KiB 時會更大，最多 256 段 |
| `output` | `{generation, at, data}`：快照之後的原始輸出，`at` 是這一代輸出裡的位元組位置；對不上就 `resync` |
| `resize` | `{generation, cols, rows}`：終端機改了大小（電腦的窗格，或拿到 `chatTerminalFit` 的手機，見〈終端機跟著手機〉），依序夾在輸出之間。手機永遠照它畫 |
| `relaunching` | 電腦正在換 `claude`，之後是新代別的 `screen` |
| `desktop` | `{isWatching}`：電腦有沒有人開著這個終端機窗格 |
| `ended` | `{reason}`：`exited`、`accountStopped`、`hostGone`、`switchOff`、`timeUp`、`computerAsleep`、`closedOnComputer`（2026-12-09 加：電腦上的人在窗格上方中斷了這支手機，`remote.phoneTerminalEnd`；手機可以再打開）（不認得的讀成 `unknown`）。之後這個訂閱不再有事件，雙方都不再跟 |

- 事件與請求的 `Debug` 只印長度，不印位元組與文字。
- 手機那一端：`PhoneClient` 收到 `TerminalOpened` 就開始跟，事件交成 `Delivery::ChatTerminal{terminal, event}`；缺號送 `chatTerminal.resync`，答案回來以新的 `sequence` 重新跟；`ended` 之後的事件丟掉。

**dispatcher 做的**（`api/dispatch/`、`api/streams/terminal.rs`）
- 一個工作階段最多 2 個終端機（`MAX_SESSION_TERMINALS`），開第三段對話的回 `busy{terminals}`，不叫電腦；電腦給同一段對話另一個 `terminal` 時舊的訂閱讓位。電腦給的 `terminal` 不是合法的 key 時回 `internal` 並叫 `close_terminal`。
- `keys`、`send` 的終端機不是這個工作階段開著的回 `notFound{terminal}`，不叫電腦。
- `set_capabilities` 後只要缺五個中的任何一個，這個工作階段所有終端機立刻結束：`CapabilitiesApplied.ended_terminals` 列出每個的 `terminal` 與 `ended{switchOff}` 事件，電腦先送 `event` 再送這些，並停掉跟隨者。工作階段結束時 `Dispatcher::open_terminals()` 給要停的跟隨者（`end()` 不送事件）；電腦要睡著等時用 `streams().end_terminals(reason)`。

**電腦要做的**（Q1；`Computer` 的新方法預設回 `unsupported{notYet}`）
- `open_terminal`：不登記成觀看者、不改大小，照 `follow/bytes.rs` 的做法以 `tap` 與 `terminal_since` 讀，餵自己的 `Screen`（捲動區 300 列，`TERMINAL_SCROLLBACK_ROWS`），先送 `screen`；擋看不到的對話、不在背景服務 host 裡的（`unsupported{notHosted}`）、每支手機 2 個與整台 6 個的上限（`busy{terminals}`）。
- `press_terminal_keys`、`send_to_terminal`：寫進 PTY 前再以當下的開關、這次的訂閱、`generation`（不符 `busy{terminalChanged}`）、`n` 查一次；電腦正在讀畫面時等，最多 3 秒（`busy{screenBusy}`）；`send` 在程式關著 bracketed paste 時 `busy{noPaste}`。
- 輸出每 100 ms 最多一則、每則原始 ≤ 24 KiB；積壓超過 256 KiB 就丟掉、改送新的 `screen`；代別換了或紀錄不含跟隨者的位置（`Rebuilt`）照樣重送 `screen`；一次打開最多 30 分鐘（`ended{timeUp}`）。
- `snapshot_within` 拿掉了最舊的捲動列時，之後畫面變高、要從捲動區拉回的列比保留的多，手機那份會和電腦不同：這時改送新的 `screen`，不送 `resize`（`cm-chat-screen` 的說明）。
- 稽核：`terminalOpen`、`terminalKeys`（數字）、`terminalSend`（字數級距）、`terminalInterrupt`，擋下的照 `audit_refusal` 記；位元組與文字不寫記錄、不進推播。

**協作 `crew3` 的新方法**（「看」＝`view`；Q4 做，先列在 `NOT_YET`；只讀給拿到 `crew3` 的工作階段，其他回 `unsupported{crew3}`）

| 方法 | 請求 → 回答 | 需要 | 計次 |
|---|---|---|---|
| `crew.handover` | `{goal}` → `CrewHandover{goal, at, tasks, more?, watches, jobs, asks, answered, merged, notes, planned?}`。`tasks` 是沒收掉的任務、不帶 `notes`；放不下時先少給任務，`more` 以 `CrewCounts` 的各組說還有幾個。交接筆記每則 ≤ 4 KiB、最多 5 則，標明是駕駛員寫的 | 看 | 一般 |
| `crew.flow` | `{goal}` → `CrewFlow{goal, landedToday, landedYesterday, queue, queueSince?, branch?{state, at}, stages[{step, count, oldest}]}` | 看 | 一般 |
| `crew.dashboard` | `{project, refresh?}` → `CrewDashboard{project, hasCommand, metrics[{key, label, value, unit?, better?, days[{day, value}]}], status?, readAt?, checkedAt?, problems[], isChecking}`；`value` 是 JSON 數字 | 看；`refresh` 看＋送 | 一般 |
| `crew.decisions` | `{project, goal?, text?, after?}` → `CrewDecisions{project, decisions[], next?}`；`text` ≤ 200 字、一行、不含控制字元；`after` 照傳電腦的游標 | 看 | 一般 |

**`crew3` 加在既有型別上的**（沒有 `crew3` 的手機一律沒有；名稱照 `cm-proto`）
- 字值：`CrewAskKind::NewGoal`、`CrewInboxKind::NewGoal`（`goal`＝新目標、`title`＝它的標題、`text`＝開它的目標的標題、`id`＝提問）、`CrewHandoverCause::NearlyFull`（只在 `actualCause`；`cause` 照舊是最舊的字）、`CrewCondition::Files{paths ≤ 8}`；新的字：`CrewUrgency`、`CrewDueStage`、`CrewTaskResult`、`CrewFlowStep`、`CrewBranchState`、`CrewDashboardStatus`、`CrewMetricBetter`、`CrewDashboardProblemKind`、`CrewMetricFault`。
- 欄位：駕駛員提問 `CrewAsk` 的 `urgency`（一般不送）、`due`、`reminded{stage, at}`；收件匣 `CrewInboxItem` 的 `urgency`、`due`、`summary`、`passedOn{advice?{approve, note?}, at}`；任務提問 `CrewQuestion` 的 `summary`、`passedOn`；任務的 `result`、`closed.landedAt`；目標 `counts` 的 `landed`、`unlanded`、`unmerged`；專案的 `leadsOpenGoals`、`maxOpenGoals`、`maxWatches`、`readFolders[CrewFolder]`、`workflow.dashboard`（指令原文）；成員的 `familyRests[{family, until?}]`、額度視窗的 `runsOutAt`；背景作業的 `pid`（紀錄檔永遠不送）；機器面板的 `chats{inUse, limit, waiting}`、`disks[{name, freeBytes, totalBytes?, hasProject, isNetwork, isLow}]` 與每台機器的 `disks`（不帶掛載路徑）。
- 請求欄位（只讀給拿到 `crew3` 的工作階段，其他回 `unsupported{crew3}`）：`crew.approve` 的 `always`（只在 `approve: true` 時，否則 `invalid{always}`；四個全開，同方法）、`crew.updateProject` 的 `leadsOpenGoals`、`maxOpenGoals`（1～100，否則 `invalid{maxOpenGoals}`）、`maxWatches`（8～128，否則 `invalid{maxWatches}`；`readFolders` 與 `dashboardCommand` 照舊 `invalid{body}`）、`crew.tasks` 的 `result`。
- 推播：`PushCrewNeed` 加 `newGoal`、`askDueSoon`、`askOverdue`、`card`、`report`、`lineup`（碼 15～20，接在既有的 14 個後面），舊手機讀成 `Other`。什麼時候送由 Q4 決定。

**給 `crew2` 手機的併法**（從 daemon 搬進 cm-remote）
- `ForCrew2Phone::for_crew2_phone`（`api/crew/crew3.rs`）：`crew3` 的欄位拿掉，`NewGoal`、`NearlyFull` 讀成 `unknown`，`Files` 以「, 」接成一個 `File`、裁到 `CREW_PATH_BYTES`。電腦一律先做 `crew3` 的樣子，沒有 `crew3` 的手機呼叫它，沒有 `crew2` 的再呼叫 `for_older_phone`。
- daemon：`View` 多 `crew3`，`Sight{crew2, crew3}` 取代原本的 `crew2: bool`（`api/crew/mod.rs` 的 `sight_of`）；`View::shown` 兩層都做，第二期自己的方法（收件匣、今日、條件、背景作業、機器）用 `View::shown_to_crew2`。`view/words.rs` 的 `handover_as_is`、`ask_kind`、`inbox_kind` 與 `view/notes.rs` 的多檔條件改成照實做出。`crew3` 的新欄位 Q0 都先不填（`None`／空），Q4 填。
- Q4（電腦端，`feat/phone-p3-crew`）做的，`served.rs` 的 `FEATURES` 給 `Crew3`、四個方法拿出 `NOT_YET`：
  - 新欄位由 `remote/crew/view/` 照實填：提問與收件匣的 `urgency`（一般不送）、`due`、`reminded`；`summary` 與 `passedOn` 只在指令核准（收件匣的 `approval`、任務提問的 `kind: command`），兩者都是模型寫的，經 `Places::output` 把像機密的行換成「…」，`summary` ≤ 400 字、建議的附註 ≤ `CREW_ASK_BYTES`；任務的 `result`、`closed.landedAt`；目標 `counts` 的三個結果數；專案的 `leadsOpenGoals`、`maxOpenGoals`、`maxWatches`、`readFolders`（照 `CrewFolder`，最多 16 個）、`workflow.dashboard`（原文）；成員的 `familyRests`（不帶卡片 id，家族名照不可信文字、一行、≤ 100 字）、額度的 `runsOutAt`；背景作業的 `pid` 只在執行中（`log` 永遠不送）；機器面板的 `chats`、這台與每台機器的 `disks`（不帶 `path`，名稱照不可信文字、一行、≤ 100 字，每組 ≤ 16 顆）。
  - 新方法在 `remote/api/crew/third.rs`，手機的樣子在 `remote/crew/view/third.rs`。`crew.handover`：任務不帶 `notes`；作業同 `crew.jobs` 但不帶 `pid`；交接筆記照模型的字清理（像機密的行換成「…」）、≤ 4 KiB、最多 5 則；其他各列最多 50 筆。放不下 256 KiB 時先從最舊的任務拿掉，`more` 依目標的分組說各拿掉幾個；只剩其他列還放不下時從最長那列的尾端拿。`crew.flow` 照電腦的，沒有路徑與指令。`crew.dashboard`：指標的 key、名稱、單位照不可信文字、一行、照電腦的字數上限；問題的細節照程式的話清理；`refresh` 要看＋送訊息，走動作的路（`kind::logged`、稽核 `crewDashboard`），不等指令跑完。`crew.decisions`：電腦一頁 50 筆，放不下 128 KiB 時從尾端少給，`next` 改成最後一筆的時間游標（`crew::decision_cursor`，與電腦的同格式）。
  - `crew.approve` 的 `always`：照收（只在 `approve: true` 時、只給拿到 `crew3` 的工作階段，放不下全文照舊 `crew{needsPerson}`），電腦不驗證手機有沒有做確認與裝置驗證。稽核記成 `crewApproveAlways`（設定 › 手機 › 最近的操作：「核准成員的指令，本任務內同樣的指令都允許」，四種語言），與只核准一次的 `crewApprove` 分開。允許的範圍照電腦的（同一任務、去頭尾空白後一字不差、到任務收掉或背景服務重啟、每任務 32 條）。
  - `crew.updateProject` 的 `leadsOpenGoals`、`maxOpenGoals`、`maxWatches` 照收（稽核照 `crewProject`）；`crew.tasks` 的 `result` 照傳。
  - 推播：目標的決定（`Subject::Decision`）依電腦自己的說法給需求碼：過期 `askOverdue`、快到 `askDueSoon`、卡片 `card`、提問 `question`、回報 `report`、新目標 `newGoal`、陣容 `lineup`；舊手機讀成 `Other`。
  - 聊天合約的 `CrewCall`（`cm-chat-proto/src/crew_call3.rs`）多 `decisions[{task, title?, result?, isAlways}]`（`result`：`approved`、`denied`、`passed_on`、`refused`；回答前沒有）、`isPassedOn`、`isAlways`、`goal`（`move` 的目標，只收目標代號的格式），工具多 `goals`、`watch`、`ask_user`、`machines`。沒有 `crew3` 的檢視者：新的聊天能力 `Capability::Crew3` 不在手機的 hello 裡，由電腦在工作階段拿到 `crew3` 時加進這支手機的檢視者能力（`session.rs` 的 `viewer_of`）；沒有它的檢視者，`redact_for` 在讀出 `CrewCall` 後呼叫 `CrewCall::for_older_viewer`：新欄位拿掉、新工具讀成 `unknown`，位元組和以前一樣（有測）。
  - 共用的 `cm-crew-news`（C2＝A）與風險提示的共用規則表見 `docs/crew.md`〈手機〉第三期。

**`cm-chat-screen` 新的讀法**（電腦與手機共用）
- `Screen::rows(from, count) -> Vec<ScreenRow>`：列號 0 起是捲動區（舊的在前），接著是畫面；每列是從第 0 欄起首尾相接的 `CellRun{col, cells, text, look, isWide}`，同一段的格子一樣寬，每格一個字元（空格子是空白）；一格放了多個字元（組合字、VS16、ZWJ）的自成一段。被擦除的格子只留背景色（同 xterm），尾端預設樣式的擦除格不給。`ScreenRow.isWrapped` 是程式的字在這列尾端折到下一列。
- `Screen::cursor()`（畫面內的列與欄、是否顯示）、`scrollback_len()`、`is_alternate()`（替代畫面沒有捲動區）。
- `Screen::snapshot_within(max)`：放不下就從最舊的捲動列拿掉，畫面本身就放不下時只給畫面。

**新代碼**：`Missing::Terminal`；`BusyReason` 加 `terminalChanged`、`screenBusy`、`noPaste`、`terminals`；`unsupported` 的 `what` 加 `chatTerminal`、`notHosted`、`crew3`。舊手機叫不到會回這些的方法，讀到也是 `unknown`。

## 第三期：電腦的終端機服務（Q1，2026-12-09）

程式在 `remote/api/terminal/`：`serve.rs`（工作階段的五個方法與串流）、`follower.rs`（跟隨者）、`copy.rs`（給手機的那份畫面）、`backlog.rs`（等著送的事件與節奏）、`input.rs`（按鍵與貼上的最後一關）、`opening.rs`（一次打開共用的狀態與稽核）、`room.rs`（每支手機 2 個、整台 6 個）。

- **找 host**：`ChatService::terminal_host`（`chat/phone_terminal.rs`）。背景服務正在執行的對話給它的 host；App 舊引擎的分頁或帳號 Linux 裡別的 Claude Code 開著（`runs_on_app`、`held_elsewhere`）回 `unsupported{notHosted}`；沒在跑或不認得回 `notFound{conversation}`。
- **跟隨者**：訂閱 host 的 `tap`，第一次與換代別時以 `terminal_since(代別, u64::MAX)` 從紀錄的底稿重建（`Rebuilt`），之後照位置讀；不登記觀看者、不送 resize、不設 `hold`。自己的 `Screen` 只吃到「沒收完的控制序列」之前，那一段留到下一則一起送，所以快照永遠切在兩個序列之間；送出的 `output` 就是這份畫面吃下的位元組。大於 64 KiB 或做快照時放 blocking 執行緒。
- **節奏**：`output` 每 100 ms 最多一則、每則原始 ≤ 24 KiB；等著的輸出超過 256 KiB 就丟掉、改送新的 `screen`。通道裡已排了 256 KiB（手機收得慢）時什麼都不送，等它消化。`resync` 與同一段對話再開一次：清掉等著的、下一則一定是新的 `screen`，接著再送一次 `desktop{isWatching}`。快照拿掉過最舊的捲動列（`snapshot_within`）之後畫面變高時改送新的 `screen`。
- **結束原因**：帳號停止中或 host 以 `instanceStopping` 結束 → `accountStopped`；host 以 `exited` 結束、或 `claude` 結束而 host 不再等下一個 → `exited`；host 被移除或以閒置、daemon 重新啟動結束 → `hostGone`；開關（跟隨者每 250 ms 也自己看一次）或這次給的功能沒了 → `switchOff`；開滿 30 分鐘 → `timeUp`；電腦上的人在窗格上方中斷這支手機（`remote.phoneTerminalEnd {phone, host}`，`room.rs` 記著每次打開）→ `closedOnComputer`，手機可以再打開。工作階段道別時先送 `ended`：電腦要睡 → `computerAsleep`，關掉遙控、登出、移除手機 → `switchOff`。
- **按鍵與送出**：都走對話的有序工作，寫入前再查當下的五個開關、這次給的功能、這次打開還在、手機看到的代別就是終端機現在的與跟隨者的那一份（否則 `busy{terminalChanged}`）；電腦讀畫面（`tap` 的 hold）時等，最多 3 秒（`busy{screenBusy}`）。方向鍵照跟隨者那份畫面的游標鍵模式；`send` 是一次 bracketed paste，100 ms 後（同對話自己的打字）再查一次才按 Enter；程式沒開 bracketed paste 時 `busy{noPaste}`。同一個 `key` 一小時內回第一次的答案、不再貼。
- **稽核**：`terminalOpen`（對話 id）；`terminalClose`（每次打開結束時一列，不論誰關的）；`terminalKeys` 的 `amount` 是按鍵數，每次打開累計、滿一分鐘後的下一次按鍵或關閉時寫一列；`terminalInterrupt` 每次 ⌃C 一列；`terminalSend` 的 `amount` 是字數級距（1：≤ 100、2：≤ 1,000、3：≤ 10,000、4：更多）。擋下的照 `audit_refusal` 記，寫入時被拒的也記。`remote.activity` 多一個可省略的 `amount`；`state.db` 的 `remote_audit.amount`（`0069_remote_terminal.sql`）。
- **開關**：`Switches::can_terminal` 疊在完整訪問上（`grounded`、`changed` 缺完整訪問時回 `needs: canUseFullAccess`），打開要系統驗證（理由句「使用終端機」四種語言），鑰匙圈 `switches.terminal` 只在開著時寫，`state.db` 的 `remote_phones.can_terminal` 是副本；`remote_phones.features` 記手機最後一次 `computer.get` 拿到的功能字，`PairedPhone.hasTerminalApp` 照它。`remote.phoneSet` 的 `canUseTerminal`、`PairedPhone.canUseTerminal`。
- **電腦看得到**：`ChatHost.phoneTerminals: [ChatHostPhone{phone, name, typedAt?}]`，打開與關閉時送 `chatHost.changed`；`typedAt` 是最近一次按鍵或送出，最多每秒更新一次，給窗格的「剛從…輸入」。
- **權限卡交給終端機**：`Answer{Terminal}` 只給拿到 `chatTerminal` 的工作階段（`given.rs`），照 `check_in_mode` 要五個全開；交給服務時只為這一個指令在觀看者的權利加上 `terminal`（命令不帶 `viewer` 才加），回答照手機的檢視遮掉。
- **測試**：`terminal/*_tests.rs`、`switches_terminal_tests.rs`；整條路在 `tests/remote_chats/terminal.rs`（`cm_daemon::testing::phone_terminals_last` 把 30 分鐘縮短）。
- 擦掉的格子只留背景色：對照過 xterm 6 的 `InputHandler._eraseAttrData`（只留目前的背景色，前景與屬性都清掉），和 `cm-chat-screen` 一致。

## 終端機跟著手機（2026-12-11）

手機用終端機時，PTY 改成手機的大小，Claude Code 照手機的寬度重畫（真實 CLI 2.1.345 收到 SIGWINCH 會清畫面、整頁照新寬度重畫，所以 vt100 不重排也沒關係）；最後一個用的算數。電腦的窗格同時開著時顯示一條橫幅，按一下或在窗格裡打字就把大小拿回來。手機那一端的做法在手機儲存庫；這裡全部是新增，舊手機與舊電腦什麼都不變。

**怎麼對上**
- 手機在 `computer.get` 的 `features` 多宣告 `chatTerminalFit`（`PhoneFeature::ChatTerminalFit`，`ALL` 裡接在 `chatTerminal` 後面）；只和 `chatTerminal` 一起給（`PhoneFeature::granted`）。電腦在 `served.rs` 的 `FEATURES` 給它。
- 新方法只列給拿到這項功能的工作階段（`Method::feature`，`Dispatcher::complete_description`）：沒拿到的手機，`computer.get` 的 `methods` 和以前一個位元組都不差（`cm-remote/tests/api_terminal_fit.rs` 釘住）。新方法排在 `Method::ALL` 最後。
- 沒拿到的手機送 `size`、新方法或滾輪鍵，一律 `unsupported{chatTerminalFit}`（`CHAT_TERMINAL_FIT`）；它收到的開啟回答與串流事件和以前一樣，不會有 `owner`。

**方法**（權限同 `chatTerminal.open`：五個全開）

| 方法 | 請求 → 回答 | 計次 |
|---|---|---|
| `chatTerminal.open` | 多一個可省略的 `size: {cols, rows}`（`TerminalSize`）。有的話這支手機拿到大小：PTY 先改成這個大小、等 CLI 重畫安靜下來（輸出停 60 ms，最多 300 ms，`TERMINAL_FIT_SETTLE`；畫面被讀著時最多再等 3 秒），才回答與送第一份 `screen`，手機不會先看到寬的畫面。回答的 `cols`、`rows` 是那時的大小 | 一般 |
| `chatTerminal.size` | `SizeChatTerminal{terminal, cols, rows}` → `{}`：這支手機拿到大小 | 一般 |
| `chatTerminal.release` | `{terminal}` → `{}`：這支手機不要大小了；已經關掉的也回 `{}`。關閉、串流結束、斷線都等於放掉。整條路的測試會用 | 一般 |

- 大小限制：寬 30～400、高 8～200（`MIN_FIT_COLS` 等）；超出時 `open` 回 `invalid{size}`，`size` 回 `invalid{cols}`／`invalid{rows}`。
- 套用：同一個終端機最多每 200 ms 改一次大小（`TERMINAL_FIT_INTERVAL`），連續幾個只套最後一個。

**滾輪**：`TerminalKey` 多 `wheelUp`、`wheelDown`，只收拿到 `chatTerminalFit` 的手機。電腦照自己那份畫面的滑鼠模式（`cm_chat_screen::wheel`，`Screen::mouse_reports`）送：SGR（1006）是 `ESC [ < 64 ; x ; y M`（下是 65），x、y 是畫面正中（`ceil(cols/2)`、`ceil(rows/2)`）；1000／1002／1003 沒有 1006 時是 X10 的三個位元組（1005 時大於 95 的值寫成 UTF-8）；沒開滑鼠回報（含只有 `?9`）時丟掉。滾輪一格算一個 `RateClass::TerminalWheel`（每支手機每分鐘 1200），不算「鍵」；整個請求都是滾輪時也不算「一般」（dispatcher 讀出請求後把先記的那一次還回去；這一分鐘的「一般」已經用完時，讀之前那一關照樣擋）。和按鍵共用 `n` 的順序與重送規則；只有滾輪的請求不記成按鍵、不更新 `typedAt`。

**串流**：新事件 `owner {owner}`，`self`、`desktop`、`otherPhone`、`none`（`TerminalOwner`，不認得的讀成 `unknown`），只送給拿到 `chatTerminalFit` 的手機：每份新的 `screen` 之後（第一份、`resync`、換代別），以及大小換人時。大小本身照舊由 `resize` 帶。

**誰的大小**（每個 host 一份，`chat_host/fit.rs` 的狀態、`sizes.rs` 接到 host，套用在 `keeper.rs` 的 `forward` 與 `tap/pace.rs` 的 `SizePace`）
- 記著窗格「想要的大小」（它最後一次 `resize`）和實際套用的大小。窗格沒說過時，第一支手機拿走前的大小就算窗格的。
- 手機拿大小（帶 `size` 開啟、`chatTerminal.size`）：大小給這支手機，最後一個算數，兩支手機之間也是。
- 窗格拿回來：窗格新接上（開分頁、開窗格、App 重開後接回）、窗格送 `takeSize`（橫幅的按鈕；或在窗格裡打字、貼上、輸入法送字、貼圖之前，App 先送它）。拿回時窗格想要的大小立刻套用，排在它之後送來的輸入之前（`forward` 在這個大小套上之前不讀輸入）。換 `claude`（`relaunched`）與落後（`lagged`）之後 30 秒內接回來的，是同一個窗格回來，不拿回。
- 手機拿著時窗格的 `resize` 只更新「想要的大小」。
- 拿著的手機放掉、關閉或斷線：窗格接著時回到窗格想要的大小、給窗格；沒有窗格時回到預設 120×40、沒有人拿。拿著大小的窗格離開時沒有人拿（`none`），開著的手機收到後自己再拿。
- 電腦正在讀畫面（`tap` 的 hold）時，大小照舊最多等 3 秒再套；手機的要求不會因此失敗。
- 換 `claude`：誰拿著不變，新的 `claude` 以拿著的手機的大小啟動（`chat/runner/lifecycle.rs` 的 `open_terminal`）。
- 只有背景服務自己執行的對話（`tap` 有人跟）才有這套；App 舊引擎的分頁照舊直接套窗格的大小。

**電腦的 App**
- `ChatHost.terminalFit: ChatHostFit{phone, cols, rows}`：手機拿著大小時才有，`cols`、`rows` 是 PTY 現在的大小（每次改都重送 `chatHost.changed`）。
- 串流指令 `{"takeSize": {}}`（`StreamCommand::TakeSize`，`cm_client` 的 `SessionControl::take_size`）：只對背景服務的聊天終端機有用，其他串流不理它。
- 窗格（聊天的終端機窗格與協作的 `HostTerminal`）：手機拿著時上方一條橫幅（手機圖示、「手機正在使用這個終端機，寬度跟著手機」、靠右的「改回電腦寬度」），xterm 固定成 PTY 的大小、置中在窗格底色上，不再跟著窗格調；窗格大小變了只把想要的大小告訴背景服務。按鈕先送窗格想要的大小再送 `takeSize`；打字是送 `takeSize` 再送字。滑鼠回報、焦點回報與 xterm 自動回的查詢不算打字（Claude Code 開了 `?1003` 任意移動回報，滑鼠移過去就有輸入）。

**`cm-chat-screen`**：`wheel` 模組（`MouseReports`、`Wheel`、`wheel_bytes`）與 `Screen::mouse_reports`。
- 窄畫面（`tests/narrow.rs`）：沒有真實 CLI 在 30～50 欄的錄音，所以把 25 個轉錄的真實 CLI 畫面照 Ink 的排法在 30、40、46 欄重排（線畫滿寬、其他列照字詞折行、折下去的列縮排到文字開頭，`⎿`、`❯`、選項號碼之後），每個解析器的結論要和 80 欄時 App 的測試一樣。這是模型，不是錄音。
- 為此改的讀法：`/model` 的說明縮排 5～7 格（不是對話框自己有記號的列）也算接續；只有別名的選項列，名稱與說明從下一列讀；版本被折到下一列（`Sonnet` ／`5.5 · …`）時接回名稱；名稱後面以 `·` 結尾也讀得到。`/fast` 被拒的句子折到下一列（縮排不少於句子開頭）時接起來。確認對話框（最多 16 列）在 30 欄時剛好放得下；手機橫放或鍵盤打開、畫面只剩十幾列時，`/model` 等高的對話框可能超出畫面，讀不到就照舊逾時退回，不會讀錯（沒有測到）。

**假的 Claude Code**（`src/fake_chats/claude.pl`）：開始時與每次 SIGWINCH 在 `claude-N.size` 加一行 `<cols> <rows>`；SIGWINCH 時照真實 CLI 先 `ESC[2J ESC[H`，第一行寫 `size 44x30`，再照新寬度重畫輸入框（線最寬 40）或 `/model` 對話框。

**測試**：`cm-remote/tests/api_terminal_fit.rs`（功能、方法表、位元組、計次）；`chat_host/fit_tests.rs`、`sizes_tests.rs`、`tap/pace.rs`（狀態與節奏）；`remote/api/terminal/input.rs`（滾輪的位元組）；整條路在 `tests/remote_chats/terminal_fit.rs`（帶大小開啟與第一份畫面、窗格改大小只記著、打字與按鈕與新接上拿回、放掉與關閉、`none`、換 `claude`、三種滑鼠模式、計次、大小限制、沒宣告的手機）。兩支手機「最後一個算數」在 `sizes_tests.rs` 以 host 的層級測（整條路的測試台一次只配對一支手機）。

## Codex（2026-12-24）

帳號可以有 Claude、有 Codex（OpenAI 的），或兩家都有（`docs/codex.md`）。手機上兩家一樣用：看、說話、核准、停、分岔、倒回，協作、通知和額度都看得出是哪一家。全部是新增：`API_VERSION`、`CHAT_PROTOCOL` 都維持 1，沒有新的方法，Claude 的每個位元組都不變。

手機上不做的：加入、登入、移除 Codex（只說要到電腦上做什麼）；Codex 的終端機（官方沒有給人看的終端機畫面）；模型、模式與強度以外的 Codex 設定；用完額度時換到下一個 Codex 帳號的開關。

**怎麼對上**

- 手機在 `computer.get` 的 `features` 多宣告 `codex`（`PhoneFeature::Codex`，排在 `ALL` 最後），和別的功能互不包含。給了沒有，只看回答的 `features`：`chat.capabilities` 不會多一個 `codex`，手機在那裡宣告也沒有用（聊天合約的 `Capability::Codex` 由電腦在工作階段拿到功能時加進它的檢視者能力，`session.rs` 的 `viewer_of`）。
- 沒給以前，下面的新東西一樣都不送，要它的請求一律回 `unsupported{codex}`：帶 `provider` 的（寫 `claude` 也算）、協作裡 Codex 的成員、`leadProvider`。`provider` 是不認得的字回 `unsupported{provider}`。不分手機都送的只有列表列與快照的 `provider`，Claude 的不寫，舊手機略過。
- 型別在 `cm-remote` 的 `api/codex.rs`、`cm-chat-proto` 的 `codex.rs`；每種手機聽得到哪些帳號，規則在 `remote/api/whose.rs`。

**沒拿到 `codex` 的手機**以有沒有 Claude 認帳號，和有 Codex 以前一樣，只有一件不同：它的字和照片不送給 Codex。

| 情況 | 電腦怎麼做 |
|---|---|
| 兩家都有的帳號 | 照常列。和 Codex 的對話也列，讀起來和 Claude 的一樣，打得開；允許、拒絕、選選項、按停、換模型與模式、通知和即時動態都照常 |
| 把話或照片送進和 Codex 的對話 | 送話（排隊、立刻、接在下一步）與 `chat.resume` 回 `busy{inTerminal}`。`chat.branch` 的三種也是，在動到原來那段以前就拒絕：開出來的那段它一句也說不了。把排著的一句拿回輸入框（`unqueue` 帶 `isBackToBox`）也是，那一句留在佇列裡；直接刪掉照收。卡片上自己打的字（提問的 `other`、拒絕的原因、對計畫的意見）回 `unsupported{card}`，不寫字的回答照收。協作的對話不擋 |
| 只有 Codex 的帳號 | `computer.get`、總覽、列表、串流都沒有它，指名它的請求回 `notFound{account}`；它的對話不推播，也不進即時動態：聽得到的都做完，這支手機的即時動態就照常結束，那個帳號還在做也一樣。在電腦上照常用 |
| 帳號不再有 Claude | 說一次帳號不見了；又有了就是新的帳號 |
| 開新對話 | 和帳號的 Claude |
| 額度 | 只有 Claude 的視窗；Codex 的用完與恢復不推給它 |
| 要保密的提問 | 沒有選項，回答回 `unsupported{card}`：這種手機打的字看得見 |
| 沒有選項的提問，或不是 2–4 個選項的 | 照給，回答回 `unsupported{card}`：這種手機留給電腦回答 |
| 協作裡帳號的 Codex | `CrewWorkerRef` 讀成 `unknown`，名字照樣在 `CrewWorkerName.name`；不在成員的清單、串流與今日裡。帳號只有 Codex 時，目標與任務不帶對話 |

字和照片不收，是因為這種手機第一次送出前的那張說明只寫由 Claude 處理，列表裡又看不出哪一段是和 Codex 的（`given.rs` 的 `check_words`、`check_reader`，`chat.branch` 在 `branch.rs`）。`inTerminal` 在這裡的意思只是「到電腦上做」，只回給這種手機，它們聽到都這樣說；對話沒有進終端機，狀態不變。不回 `unsupported{codex}`，因為它們聽到會說電腦的版本不支援，讓人白白去更新電腦。協作不擋，因為那張說明裡寫了成員可以是 Codex。

**帳號**（`remote/accounts/codex.rs`）

- `Account` 與 `AccountSummary` 多 `hasClaude`（不寫就是有）與 `codex`（沒有 Codex 就不寫）。`computer.get` 的是一個字 `CodexStanding`；總覽與 `account.detail` 的是 `AccountCodex{standing, identity?, plan?, isKey?, quota}`。
- `CodexStanding`：`settingUp`（等著裝、正在裝）、`ready`（有人登入）、`unread`（裝好了，還沒讀到是誰登入）、`signedOut`、`signInEnded`（登入過期）、`failed`（沒裝成，或服務起不來）。正在移除時不另外說，拿掉了 `codex` 就不寫。
- `identity` 和 Claude 的一樣在電腦上就遮過；`plan` 是 OpenAI 自己的字（`plus`）；`isKey` 是用 API 金鑰登入，沒有信箱、方案與額度。
- `quota` 是 Codex 自己的一組，不和 Claude 的合起來算。視窗的 `kind` 是 `codex_five_hour`、`codex_weekly`、`codex_other`，門檻和 Claude 的相同；公司或工作區給的上限到了，另有一個 `codex_workspace`，沒有百分比與恢復時間。
- 都是上次讀到的，帳號的 Linux 停著時照樣說；過了重置時間的視窗不算。變了走原來的 `accounts.watch`。`run`、`needsComputer`、`signIns` 照舊只說 Linux 與 Claude。

**開新對話**

- `chat.start`、`list.start`、`account.options` 可以帶 `provider`（`claude`、`codex`）；沒帶就是帳號的 Claude，沒有 Claude 才是 Codex。
- `account.options` 回那一家的模型與模式，手機照它畫：Codex 沒有 `auto`。預設的模式照電腦上最近一個那一家的分頁；沒有開過就不寫，由帳號自己的 Codex 設定決定。
- 帳號沒有那一家：要 Claude 回 `invalid{provider}`，要 Codex 回 `codexBlocked{notInstalled}`。帳號開著而 Codex 沒裝成、沒登入或登入過期時，馬上回 `codexBlocked`，不先開一段再壞掉；還在裝的會等它裝好。

**Codex 開不了對話的原因**：錯誤 `codexBlocked{block}`，和已經打開的那一段的 `ChatStatus.codexBlock`，裡面同樣是 `CodexBlock{account, problem, server?}`。

| `problem` | 意思，手機請人做什麼 |
|---|---|
| `notInstalled` | 帳號沒有 Codex，或在它的 Linux 裡沒裝成：到電腦上看 |
| `signedOut`、`signInEnded` | 沒登入、登入過期：到電腦上登入 |
| `settingsBroken` | 帶 `server` 時，這個資料夾自己的 `.codex/config.toml` 和帳號裡都有叫這個名字的 MCP 伺服器，連的方式卻不同：到電腦上把一個改名，或再試一次。沒帶時，是帳號的 `~/.codex/config.toml` 讀不了 |
| `serverFailed` | 它的服務起不來，或中途不回答了：再試一次 |

只帶代碼與那個伺服器的名字（128 位元組內）。Codex 的原話可能引到使用者設定裡的一行，不離開電腦。

**對話的編號**（`chat/phone_ids.rs`）：Codex 自己替對話取編號，剛開始、分岔、倒回時還不知道，先用 daemon 的代用名（`docs/codex.md`〈由誰來跑〉）；Claude 只有複製成新對話是這樣，別的一開始就知道。電腦的檢視者會跟到新的編號，手機沒有這一步，所以手機拿到的回答裡就要是官方的那一個：

- `chat.start`、`list.start`、`chat.resume`、`chat.branch` 等官方給了編號才回答，最多 20 秒。手機等一個回答要比它長（30 秒），等的時候寫「正在打開」，不能當成連不上。
- **手機一律照回答裡的 `chat` 打開**，不照自己問的那個：接續還沒說過話的一段、分岔與倒回，回答的是另一個。同一個 `key` 重送，回的也是官方的編號。
- 20 秒還沒有名字（例如 Linux 剛在開機）：回代用名，對話照樣進行。官方的編號到了以後，清單那一列的 `previous` 帶著代用名（只有真的這樣回答過手機的才帶），手機照它跟過去，不會列成兩段。還沒跟過去的一直用代用名也行：打開、送訊息、改名、刪除與接續都對到同一段，打開著的那一條事件流也不中斷（電腦的視窗照舊跟到新的編號；和 Claude 的那段，視窗再用代用名送的回 `otherChat`）。和 Claude 的那段下了 `/clear` 以後，代用名仍是 `/clear` 之前的那一段。倒回例外，回 `codexBlocked{serverFailed}`，原來那段不動，免得換成一段不一定開得成的。
- Codex 不肯開的：回原因。什麼都沒說進去，圖留著，同一個 `key` 可以再試。
- 電腦記得以前的編號帶到哪一個（最近 512 段，兩家相同），手機拿舊的來問，照樣找到同一段，它結束以後也是。這份只在記憶體裡，daemon 重新啟動就忘了。
- 電腦送的事件，一律用手機打開時的那個編號（〈遠端方法〉的 `chat.open`）。

**打開、接續與繼續讀**

- 打開一段沒有人開著的 Codex 對話，過去要先從它的 Linux 讀回來，最多 10 秒才回答；帳號停著時給電腦自己留的那一份（`kept`，到什麼時候為止）。
- `chat.resume` 先等 Codex 說它打得開（最多 10 秒），訊息才進去：收起來了、在終端機裡跑著、沒登入時，手機手上還有沒送出的話。
- 收起來的（`docs/codex.md`〈改名、刪除與拿回來〉）不在列表裡，從舊的列表或通知點進來時：讀得到留底的照樣打開，`cannotResume` 是 `archived`；要接續，或什麼都沒有留，是錯誤 `chatArchived`（和「找不到」同一類）。這兩種手機都寫成「這段對話收起來了，請在電腦上拿回來」，不放按鈕。
- 使用者在帳號的終端機裡跑著同一段（`codex exec`）：`chatOpen{terminal}`。電腦停不了那個程式，所以手機只說「等它跑完再試」，不放「結束」。
- 計畫在等人看時，Codex 的那一輪已經結束，所以照樣能從手機分岔、倒回；Claude 的要先回答。
- `chat.itemText`：Codex 的項目編號看不出是什麼，所以電腦先讀出那一項，再照同一套規則決定手機讀不讀得到全文。
- 刪除的規則兩家相同；`list.delete` 帶 `isKeptForForks` 的見〈對話列表〉。

**卡片與指令**

- **用手機的語言說**：核准卡上電腦自己寫的句子，另外放在 `Card.words`，一行一項：`CardWords{code?, params, text, place?}`。手機照 `code` 與 `params` 用自己的語言寫；不認得的代號、沒有代號的照 `text` 印。`place` 是 `subject`、`detail` 的說那一行在哪裡，不寫的依序就是說明那一段。代號與它的值由 `cm-chat/src/codex/approval/line.rs` 定，桌面照同一份寫（`features/claudeChat/permission/cardLines.ts`）。Claude 的卡片從來沒有。
- 卡片與提示裡的資料夾已經是這台電腦的寫法（Windows 是 `C:\…`），手機不換算。
- **要保密的提問**（`isSecret`）：拿到 `codex` 的手機答得了（`CardAsk::is_answerable_by`），條件是它遮住打的字，答過以後只寫「已回答」，不進快取、草稿與 log。通知上一律不能答。
- **順口一問**（`isInPassing`）：不算「需要你」，不推播也不計數；回答就是下一句話。
- **選項有幾個都答得了**：Codex 會問沒有選項的（順口一問常常這樣），也可能多於四個。手機有幾個畫幾個，一個都沒有就只畫輸入框，答案放在 `other`。題數、選項名稱的長度照舊有上限（`CardAsk::is_answerable_by`）。
- **速度檔**：面板的 `modes` 有 `tiers`（這個模型列出的、標準以外的檔 `{id, label, description?}`，名稱與說明是 OpenAI 自己的字）、`tier`（下一則訊息會用的，不寫就是標準）與 `isSwitchingTier`（正在跑的那一輪用的是另一檔）。用 `chat.setting` 的 `{"kind": "tier", "tier": "<id>"}` 換，不帶 `tier` 是回到標準。沒拿到 `codex` 的手機看不到這三欄，換了回 `unsupported{codex}`；`isFast` 照舊只有 Claude 用。
- **沒獲准的步驟**：工具那一項的 `isRefused` 說人或規則沒有准，所以沒有執行；`state` 照舊是 `stopped`。只送給拿到 `codex` 的手機，寫「已拒絕」；別的手機照舊寫「已停止」。被鉤子擋下的指令也帶著它：`chat.toolDetail` 裡沒有 `input`，`output` 就是原因，手機寫「沒有執行」和那段話。
- 指令清單照電腦給的，`route` 一律是 `conversation`：Codex 沒有會停在終端機的畫面，所以不查 `slash_routes.json`。它沒有的 `chat.setting`（快速、風格、ultracode、換 Claude Code 的登入）照舊回 `unsupported{…}`。
- `chatTerminal.open` 回 `unsupported{notHosted}`。

**協作**

- `CrewWorkerRef` 多 `{"codex": "<帳號>"}`；`CrewWorkerKind` 與 `CrewQuotaSource` 各多 `account_codex`（`CrewWorkerKind` 的 `codex` 早就是「這台電腦自己的 Codex」）。成員卡、目標與任務的成員、換人、陣容都收這種寫法。
- 名字照電腦給的：帳號兩家都有時是「工作 · Claude」「工作 · Codex」，只有一家時只有「工作」。
- `crew.createProject` 可以帶 `leadProvider`，要和 `lead` 一起給（只給它回 `invalid{leadProvider}`）；沒帶就是帳號的 Claude，沒有 Claude 才是 Codex。
- 動作因為帳號的 Codex 做不了時，錯誤是同一個 `codexBlocked`；成員平常為什麼不能用，照舊在它的 `problem`。

**通知與即時動態**

- 密封的內容帶 `provider`（`push-format.md` 的 0xB0），即時動態的每一段對話與「需要你」那一項帶 `pv`：手機兩家都寫名字。都只給拿到 `codex` 的手機。電腦自己寫的那一句，四種語言都換成那一家的名字。
- **說明用手機的語言說**：核准卡的說明、第一個問題前面那幾句是電腦寫的，通知另外帶卡片的同一套代號（`push-format.md`〈代號〉，`cm-remote/src/push/words.rs`），只給拿到 `codex` 的手機。放不下時整欄不帶，原句留著，也不給「允許」。
- **允許**（`remote/push/allow.rs`）：Codex 的卡片在指令底下寫著它在哪個資料夾跑。拿到 `codex` 的手機，那正好是這段對話自己的資料夾時（兩邊都用這台電腦的寫法，要完全相等，只不計結尾的 `/`），通知只問那條指令，於是和 Claude 的一樣能在通知上允許；別的資料夾、讀不出來、指令以外還有別的欄位，都是要看的內容，照舊只有拒絕。
- **鎖定畫面與動態島的允許更嚴**：那裡只放得下工具與指令，看不到說明，所以只給一條普通指令，而且照代號比，列出來的才給（`SAID_OF_PLAIN`：哪個子代理要的、「始終允許」會記住什麼）。要連網、要更多權限、這次不受限制、它說了原因、往開著的終端機打字、沒有代號的話，和以後官方多出來的種類，都只有拒絕，要允許就打開來看。我們不認得的種類，卡片上照官方給它的名字寫一行 `kind: …`。
- Codex 的額度用完與恢復（`codex_…` 的視窗）各推一次，見〈帳號總覽〉的「Codex 的額度」。

**測試**：`cm-remote` 的 `tests/api_codex.rs`（功能、每種請求在有無 `codex` 時）、`tests/api_crew.rs`、`push/provider_tests.rs`、`push/words_tests.rs`、`live/`；`cm-chat-proto` 的 `tests/codex.rs`；daemon 的 `remote/tests/codex.rs`、`crew_codex.rs`（整個工作階段，兩種手機）、`remote/live/tests/codex_allow.rs`（通知與鎖定畫面的允許，每一種請求一條）、`remote/api/whose_tests.rs`、`chat/provider_start_tests/phone_ids.rs`、`remote/crew/view/codex_tests.rs`。舊手機的資料照舊由 `tests/older_phone*.rs` 與 `remote/tests/older_bytes.rs` 對照。

## 已決定（2026-11-21）

1. 鎖定畫面：**A**。第一版不做即時動態，電腦不送即時動態的推送。改用一般通知：內容在手機上解密後顯示，通知上直接有「允許／拒絕」，按「允許」前要先解鎖（產品負責人定案）。2026-12-10 改做端對端加密的即時動態（〈通知〉的「鎖定畫面的即時動態」）：內容由電腦封、只在手機解開，伺服器讀不到；一般通知照舊。
2. 每支手機的權限：**A**。按「允許」後能看、能送訊息、能回答核准與提問；「可以使用完整訪問權限」預設關，在「設定 › 手機」個別打開（產品負責人定案）。
3. 人在電腦前：**B**，2026-11-23 改定：「需要你」一律推（人在電腦前也推）；只有「完成」「失敗」在桌面 App 正顯示那段對話、且 2 分鐘內有鍵盤滑鼠操作時不推。
4. 不讓電腦睡著：**B**。一輪進行中（停在卡上最多 30 分鐘），加上有手機連著且 5 分鐘內送過東西時。
5. 推播細節：**A**。通知帶細節（要核准的指令、第一個問題、錯誤原因，截短）；手機的「這支手機」提供「通知顯示細節」開關（產品負責人定案）。
6. `acceptEdits`：**不需要完整訪問權限**（使用者定案，取捨見〈能力把關〉）；原本「另設開關」的提案不做。`auto`、`bypass`、不認得的模式與卡片選項照舊。2026-11-21 起另外要「回答」（安全複查 S8：這個模式能不經詢問改專案的設定與 hooks）。
7. 「送訊息」「回答」都要同時有「看」（使用者定案）。
8. `auto`、`bypass`：除了完整訪問權限，**也要「回答」**（2026-11-21 定案）：切到、以它們開始、在這種對話裡送訊息與回答都算。兩層把關都照共用協定的 `mode_needs_answer`，見〈能力把關〉。
9. 「提高權限要系統驗證」涵蓋三個開關：送訊息、回答、完整訪問權限，任何一個從關打開都先經系統驗證（`protocol.md`〈系統驗證〉）。

伺服器那邊照它設計的推薦值：每位會員最多 5 支手機、同時 10 台裝置連線；新手機登入時寄信並通知各台電腦；手機只能移除自己。App 沒有訂閱了；較舊的伺服器仍可能以訂閱檢查拒絕連線（4003、403 `subscription_expired`），App 當成 `rejected`，5 分鐘後自己再連。

## 待決定（原始選項）

1. **鎖定畫面的即時動態**（iOS 以推播更新的內容，手機解不了密）。A：第一版不做，電腦什麼都不送；不洩漏任何東西、伺服器不用改，但鎖定畫面只有一般通知。B：之後做沒有內容的即時動態，名稱只在手機開著時於本機設定，推播只更新「幾段需要你、幾段進行中、從何時開始」；一眼看到狀態，但伺服器與 Apple 看得到數量與時間，伺服器也要加新的推送。C：推播帶明文標題；最完整，但違反「伺服器讀不到內容」。**推薦 A**，B 等 app-model 加入即時動態時再做。
2. **每支手機的權限開關**。A：按「允許」後就能看、送訊息、回答卡片；「可以回答權限詢問」預設開、「可以使用完整訪問權限」預設關，都能在設定改；配對完就能用、危險模式多一道，但配對時一次就給了回答權。B：回答卡片也預設關，要另外打開（`hosting.md` 原本的寫法）；最保守，但多數人會以為壞了。C：不設開關；最簡單，但被偷的手機能直接切完整訪問權限。**推薦 A。**
3. **人在電腦前時要不要推播**。A：照推，只有手機正在前景看那段對話時不推；單純、不會漏，但坐在電腦前手機也會響。B：桌面 App 正顯示那段對話、而且電腦 2 分鐘內有鍵盤滑鼠操作時不推，人離開後才補推「需要你」；不打擾，但要讀系統閒置時間、規則多一段。**推薦 B。**
4. **不讓電腦睡著的範圍**。A：只在一輪進行中（停在卡上最多 30 分鐘）；符合已定的「Claude 工作中」、筆電不會整夜醒著，但兩輪之間用手機打字時電腦可能剛好睡著。B：A 再加上「有手機連著而且 5 分鐘內送過東西」；用手機聊天不會中斷，耗電稍多（手機到背景時連線就斷，影響有限）。**推薦 B。**
5. **推播裡要不要有細節**。A：有，例如「等你核准：pnpm test -- auth」、第一個問題、錯誤原因（截短）；不用解鎖就知道要做什麼，但鎖定畫面上別人看得到指令（手機系統的「解鎖時才顯示預覽」可擋）。B：只有種類與對話標題，例如「需要你核准 · 修正登入頁」；鎖定畫面洩漏少，但要打開才知道是什麼。**推薦 A**，之後在手機的「這支手機」加「通知顯示細節」開關。
