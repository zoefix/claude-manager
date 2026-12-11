# 桌面 App（Tauri 殼）

`apps/desktop/src-tauri`（crate `cm-desktop`，執行檔 `claude-manager`）把 `apps/desktop/src` 的 React 介面接到真正的背景服務。殼只做五件事：傳話給背景服務、管理主視窗、選單與選單列圖示、系統原生功能、App 的生命週期。帳號、代理伺服器、資料夾等所有狀態與規則都在 `cm-daemon`；殼只依賴 `cm-proto`、`cm-client`、`cm-model`。

## 程式結構

| 模組 | 責任 |
|---|---|
| `shell.rs` | 組裝 App：外掛、狀態、指令、選單列，以及執行迴圈 |
| `link/` | 與背景服務的唯一一條連線：監督與重連（`supervisor`）、退避（`backoff`）、轉送請求（`forward`）、各視窗的事件流（`feed`），以及使用者要求的重新啟動（`restart`） |
| `streams/` | 各自一條連線的串流：終端機工作階段（`terminal`）、輸出的流量控制（`flow`）、記錄（`logs`）與 daemon 執行的對話的檢視者（`chat`），以 handle 管理，屬於開啟它的視窗 |
| `update/` | 安裝背景服務已下載並驗證的 App 更新（`update_install`）：macOS 解壓、檢查並由分離的 helper（`swap.sh`）替換 App（`macos`），另有 App 在磁碟上的位置（`location`，被 App Translocation 搬去執行時查出原位置：`translocation`）與「移到應用程式資料夾」（`relocate`）；Windows 先以系統管理員身分啟動安裝程式的更新模式，再由不提權的 helper 等它完成並重新開啟 App（`windows`、`handover`），之後的 App 顯示一次結果（`outcome`），見 `docs/release.md` |
| `commands/` | 前端能呼叫的指令：背景服務（`daemon`）、串流（`streams`）、生命週期（`app`）、原生功能（`host`）、背景服務沒有回應時的出路（`recovery`） |
| `commands/` | 前端能呼叫的指令：背景服務（`daemon`）、串流（`streams`）、生命週期（`app`）、原生功能（`host`） |
| `update/` | 安裝背景服務已下載並驗證的 App 更新（`update_install`）：macOS 解壓、檢查並由分離的 helper（`swap.sh`）替換 App（`macos`），Windows 靜默執行安裝程式（`windows`）；macOS 另有 App 在磁碟上的位置（`location`，被 App Translocation 搬去執行時查出原位置：`translocation`）與「移到應用程式資料夾」（`relocate`），見 `docs/release.md` |
| `commands/` | 前端能呼叫的指令：背景服務（`daemon`）、串流（`streams`）、生命週期（`app`）、原生功能（`host`）、拖進視窗的圖片（`dropped`）、背景服務沒有回應時的出路（`recovery`） |
| `diagnostics/` | 背景服務沒有回應時，殼自己收集的診斷資訊：版本、位置、占用資料夾的程序與記錄檔的結尾（`tail`），一律先遮蔽，見「背景服務沒有回應」 |
| `editor/` | 用這台電腦的編輯器開啟對話裡的檔案路徑（`open_in_editor`）：請求檢查（`mod`）、共用資料夾內的實際位置（`target`）、`vscode://` 連結（`vscode`）、選擇開啟方式（`launch`）、平台的偵測與啟動（`macos`、`windows`），見「開啟對話裡的檔案」 |
| `lifecycle.rs` | 第一次繪製後才顯示視窗、結束 App、Dock 與系統事件 |
| `window.rs` | 主視窗：顯示、叫到前面、關閉時隱藏、關掉 AppKit 的自動分頁 |
| `dock/` | macOS：Claude Manager 自己的 Dock 圖示，「在背景執行時隱藏 Dock 圖示」開啟時跟著主視窗進出 Dock（判斷在 `policy`），見「視窗與生命週期」 |
| `navigation.rs` | 讓主視窗只停在 App 自己的頁面，並只在主視窗凍結 `Object.prototype` |
| `menu/` | macOS 的選單列（`mod`）、項目的意義與 id（`actions`）、按鍵（`keys`）、各語言的文字（`labels`）；Windows 沒有選單列 |
| `browser_chrome.rs` | 讓 webview 不像瀏覽器：Windows 關掉 WebView2 的瀏覽器按鍵，右鍵選單只留剪下／拷貝／貼上／全選 |
| `tray/` | 選單列圖示（menu bar extra；Windows 是通知區域圖示）與它顯示的帳號模型（`model`） |
| `native.rs` | 讓選單語言、選單列圖示與系統通知跟著背景服務的事件更新 |
| `system_notice/` | 背景服務的幾種 `notice` 變成 macOS 的系統通知：哪些要通知（`mod`）、各語言的文字（`text`）、User Notifications framework（`macos`），見「系統通知」 |
| `selftest.rs` | 自我測試的開關與參數（見「自我測試」） |
| `voice/` | 語音輸入的 App 端（`docs/voice-input.md`）：全域快捷鍵（`hotkey`：判斷規則 `interpreter`、鍵名 `keys`、Mac 的 event tap、Windows 的 `WH_KEYBOARD_LL`）、錄音（`capture`：cpal，轉成 16 kHz 單聲道 PCM16 的 `convert` 與 `resample`）、一段錄音的流程（`session`）、填入（`insert`：自己的輸入框，或貼到其他 App）、膠囊視窗（`overlay`）、權限（`permissions`）、提示音（`sounds`）、對背景服務的呼叫（`daemon`，只有這裡）與指令（`commands`）。只在主 App 啟動；桌面版小程式、自我測試與被拒絕的啟動都不啟動 |
| `logging.rs`、`paths.rs`、`error.rs`、`accessibility.rs` | `gui.log`、`CM_HOME` 下的位置、錯誤、VoiceOver 狀態 |

## 與背景服務的連線

### 監督與重連

- 啟動時建立一條 `cm-client` 連線並訂閱事件。背景服務不在時，`cm-client` 會啟動執行檔旁的 `cm-daemon`。App bundle 以外的程式也可以用 `$CM_DAEMON_BIN` 指定別的背景服務；安裝好的 App 忽略它。
- 殼讀的每個 `CM_*`（`CM_HOME`、`CM_LOG`、`CM_SELF_TEST`）一律經過 `cm_client::env_override`：App bundle 裡的程式（安裝好的 App）忽略會改變信任的設定（`CM_PROFILE`、`CM_HOME`、`CM_USER_HOME`、`CM_DAEMON_BIN`、`CM_VMHELPER`、`CM_SECRETS`、`CM_RUNTIME`、`CM_SELF_TEST`），`CM_LOG` 與 `CM_DEBUG` 照常有效；被忽略的設定在啟動時記一則警告。
- 連線中斷後依 200 ms、400 ms … 最多 3 秒的間隔重試；成功連上就重設間隔。
- 背景服務不是這一版時，殼一律換成這一版（`Replace::Always`，使用者決定）：
  - 協定版本不同（握手回 `mismatch`），或握手的 `welcome.outdated` 為 `true`：App 更新時，背景服務的程式檔被換掉，它還在執行舊程式，macOS 不再信任它，例如鑰匙圈會直接拒絕、不會詢問。
  - `cm-client` 請它停止（`system.shutdown {force: true}`，有帳號在執行也一樣，帳號會停止），再啟動這一版。帳號因此停止時，新的背景服務會送一次 `daemon_updated`，主視窗顯示「Claude Manager 已更新…原本執行中的帳號都已停止」的提示條，可關閉。
  - 換過一次仍不是這一版（例如 App 裡的背景服務是舊的）：狀態變成 `incompatible`，介面頂端說明，殼每 3 秒再試一次。
  - 只有監督者的連線會替換背景服務；終端機與記錄檔的連線（`DaemonLink::options()`）是 `Replace::Never`，不會在使用中途停掉帳號。
- **只從「應用程式」資料夾啟動**（macOS 正式版）：App 不在 `/Applications` 或 `~/Applications`（任何深度）裡、或被 App Translocation 搬去執行時（例如從「下載項目」直接雙擊、從磁碟映像開啟），殼不連線也不啟動背景服務、不註冊登入項目，視窗只顯示「請先把 Claude Manager 移到「應用程式」」（`features/launch/LaunchBlockedScreen.tsx`），關閉視窗即結束。
  - 要做什麼由殼決定（`app_launch_blocked` 的 `settle`，介面不從路徑猜）：
    - `move`：複製到 `/Applications`（去掉隔離標記）後由 helper 換上並重新開啟；`/Applications` 不能寫入（例如不是管理者的使用者）時改放 `~/Applications`，沒有這個資料夾就建立。
    - `reopen`：已在任何一個「應用程式」資料夾（含 `~/Applications` 與子資料夾）裡卻仍被 translocate 的，去掉隔離標記後在原處［重新開啟］，不搬走。
    - `open`：目的地已有同一個 App 的相同或更新版本時，不覆蓋（永不降版），去掉它的隔離標記後改開那一份，這一份留在原處。
    - `manual`：沒有能寫入的「應用程式」資料夾、或那裡有同名的其他 App，只提供［在 Finder 中顯示］讓使用者自己拖。
  - 這次啟動雖然什麼都沒啟動，背景服務卻可能還在執行（例如「應用程式」裡那一份結束視窗後，帳號仍在背景執行）。`move` 會換掉那一份，所以按下時介面先問 `app_launch_blocked_service`：有帳號在執行（或是另一個協定版本、數不出帳號）時，顯示和一般「移到應用程式」相同的確認；同意後殼請它停止（另一個協定版本的，確認是這個 App 的 `cm-daemon` 後以 SIGTERM 停止），並把它的 pid 交給 helper 一起等。背景服務在卻沒有回應時拒絕移動（`app_move_failed`，`reason: service_unreachable`），不在它底下換掉 App。
  - 被拒絕的啟動不能連線、啟動或替換背景服務：殼的連線設定沒有 `cm-daemon`、`Replace::Never`，`rpc`、`events_subscribe`、`daemon_restart`、`update_install` 一律拒絕。
  - 被拒絕的啟動照樣寫入 `app-update/launched`：舊版 App 原地更新到這一版時，舊的 helper 等的是這份紀錄，沒寫的話它會在 120 秒後把舊版放回去。
  - 視窗開著時從「應用程式」資料夾打開這個 App（single-instance 交給這一份，或 Finder 把這一份本身搬進「應用程式」後再開），這一份會自動結束，改開那一份。
  - 開發版（debug）、自我測試與 `CM_HOME` 另開資料夾的執行不受限制；`just bundle` 建出的正式版要用 `just install` 放進 `/Applications` 再開。
- 背景服務接受連線、卻在 5 秒內沒有回答握手，而且它的程式檔（實際路徑）不是殼要啟動的那一份時（例如 App Translocation 執行的舊版卡住了），`cm-client` 確認它是這個 App 的 `cm-daemon` 後從外部停止它，再啟動這一版（`docs/protocol.md`「沒有回應的 daemon」）。程式檔就是這一份時不自動停止：啟動畫面顯示錯誤，由使用者決定是否［重新啟動背景服務］（見「背景服務沒有回應」）。
- 連線狀態：指令 `connection_state` 與事件 `cm://connection`，內容為 `{"state":"connecting"|"connected"|"reconnecting"|"waitingForKeychain"|"incompatible","daemonVersion"?}`。
  - `waitingForKeychain`（macOS）：連不上時，殼每秒看一次背景服務資料夾的 `run/keychain-wait`。背景服務每次呼叫鑰匙圈都會寫下這份紀錄（內容是它的 pid），呼叫結束就刪掉；紀錄超過 1.5 秒、而且寫它的就是目前持有資料夾鎖的那個背景服務時，表示它多半在等使用者回答 macOS 的鑰匙圈詢問（每次更新後都會再問，見 `docs/release.md`）。介面這時改為說明要在系統視窗輸入 Mac 登入密碼並按「永遠允許」，不提供［重新啟動背景服務］（重啟只會再問一次）；使用者允許後背景服務照常啟動，殼自動連上。紀錄只是提示：寫它的程序不再持有資料夾、或紀錄是連結時一律不採信。
- 結束 App 並停止全部時，殼先標記「不再重連」，再請背景服務停止；否則重連會立刻把背景服務叫回來。

### 請求：`rpc`

- `rpc(method, params)` 原樣轉送，結果與錯誤（`ApiError`）也原樣帶回。
  - `update.file`、`update.withoutPatch` 不轉送（回 `invalid_request`）：只有殼自己在 `update_install` 裡呼叫它們。
- 殼先用 `cm_proto::method::Call::decode` 解碼：格式錯誤的請求在殼裡就得到和背景服務相同的 `invalid_request`；`forward.rs` 的 `match` 必須列出每一個協定方法，新增方法時不會被遺漏。
- `events.subscribe` 不轉送：事件訂閱由殼自己持有。
- 第一次連上前的請求最多等 15 秒；重連中的請求立刻回 `disconnected`，介面顯示真實的失敗。
- 介面只透過 `src/ipc/methods.ts` 的 `PROTOCOL_METHODS` 呼叫背景服務。`forward.rs` 的測試比對這份清單與 `cm-proto` 的方法：`cm-proto` 新增或改名方法時，測試會列出缺少與多出的名稱，直到介面也更新。

### 事件流

- 視窗呼叫 `events_subscribe(channel)` 取得事件流；每個視窗一條（重新載入頁面時會取代自己的舊事件流，不影響其他視窗）。
- 事件流一定從 snapshot 開始：
  - 連線中訂閱時，殼替它要一份 `system.snapshot`；等待期間到達的事件先保留，在 snapshot 之後依序送出。事件帶完整實體，所以每個實體以最後一則為準。
  - 未連線時訂閱，等下一次連線時背景服務送來的 snapshot。
  - 保留的事件超過 4096 則時，改要一份更新的 snapshot。
- 背景服務只對第一位訂閱者送一次的 `daemon_recovered` 與 `daemon_updated` 通知，若到達時主視窗還沒有訂閱，殼會保留到主視窗的事件流開始。
- 選單語言與選單列圖示是殼內的監聽者，同樣由事件更新。

## 指令一覽

指令由 capability 決定哪個視窗能呼叫：只有主視窗（`capabilities/main.json`）。失敗時一律回 `ApiError`，介面以和背景服務錯誤相同的方式顯示。

| 指令 | 參數 | 結果 | 說明 |
|---|---|---|---|
| `rpc` | `method`、`params` | 結果 | 見上方 |
| `events_subscribe` | `channel` | — | 事件流，見上方 |
| `connection_state` | — | 連線狀態 | |
| `daemon_restart` | — | 只在失敗時回傳 | 停止背景服務並啟動這一版，執行中的帳號會停止；介面要先問過使用者。見「背景服務沒有回應」 |
| `logs_reveal` | — | — | 在 Finder／檔案總管開啟記錄檔資料夾 |
| `diagnostics_collect` | — | 文字 | 不經背景服務收集、已遮蔽的診斷資訊 |
| `terminal_open` | `request`（`AttachParams`）或 `chatHost`（`chatHost.attach` 的參數）、`channel` | handle | 開啟終端機工作階段（`request` 帶 `host` 時交給背景服務保管），或再次接上保管中的工作階段 |
| `terminal_write` | 原始 body；header `cm-terminal: <handle>` | — | 輸入，每次最多 1 MiB |
| `terminal_resize` | `handle`、`cols`、`rows` | — | |
| `terminal_ack` | `handle`、`bytes` | — | 介面的終端機已處理完的位元組數 |
| `terminal_close` | `handle`、`detach?` | — | 離開；工作階段的程式隨之結束。`detach` 時，保管中的工作階段只是離開、程式繼續（沒有保管的照樣結束） |
| `logs_open` | `request`（`TailLogs`）、`channel` | handle | 背景服務的記錄 |
| `logs_close` | `handle` | — | |
| `chat_watch_open` | `request`（`chat.watch` 的參數去掉 `viewer`，改成 `place`：`{chat, epoch?, after?, place}`）、`channel` | handle | 這個視窗的一個位置看一段 daemon 執行的對話，見「對話的檢視者」 |
| `chat_watch_ack` | `handle`、`messages` | — | 介面已處理完的訊息則數 |
| `chat_watch_close` | `handle` | — | 不再看；背景服務取消登記這位檢視者 |
| `app_ready` | — | — | 主視窗已有內容，可以顯示 |
| `app_quit` | `stopAll` | 只在失敗時回傳 | 結束 App；`stopAll` 時先停止所有帳號與背景服務 |
| `update_install` | — | 只在失敗時回傳 | 安裝已就緒的 App 更新並重新開啟。macOS：先檢查新版本，通過後停止所有帳號與背景服務，交給 helper，結束 App；新版本檢查不過時回 `update_invalid`／`update_failed`，App 所在的位置不能寫入時回 `update_location_read_only`，都是什麼都沒變；停止背景服務之後才失敗時，殼重新連線（背景服務隨之重新啟動，停掉的帳號不會自動再開）。Windows：先啟動安裝程式（系統管理員提示），拒絕時回 `update_failed`（`reason: elevation_declined`），什麼都沒停；之後才停止帳號與背景服務並結束，過程以 `cm://update-install` 事件（`{stage}`：`preparing`、`elevating`、`stopping`）告訴主視窗。介面要先問過使用者（會停止幾個執行中的帳號）。只有主視窗能呼叫，見 `docs/release.md` |
| `update_outcome` | — | `{kind: "updated", version}`、`{kind: "failed", version, stage, changed, detail}` 或 `null` | Windows：上一次更新的結果，每個結果只在一次啟動裡回傳（重複呼叫回同一個值）；其他平台一律 `null` |
| `app_location` | — | `{path, isTranslocated, isWritable, applications, settle}` 或 `null` | macOS：App 在磁碟上的位置（被 translocate 時是原位置）、執行的位置能不能寫入（translocate 時一律不能；不探測原位置，以免在「下載項目」裡就觸發 macOS 的存取詢問）、移到 `/Applications` 會放在哪裡或改開哪一份（已在那裡、那裡不能寫入或有同名的其他 App 時為 `null`），`settle` 同 `app_launch_blocked`；Windows 一律 `null` |
| `app_launch_blocked` | — | `{path, isTranslocated, isWritable, applications, settle}` 或 `null` | macOS：這次啟動因為不在「應用程式」資料夾而被拒絕時，回傳開啟的位置與要做的事（`settle`：`move`、`reopen`、`open`、`manual`；`applications` 是 `move` 的目的地或 `open` 要開的那一份）；否則 `null`（見下方〈只從「應用程式」資料夾啟動〉） |
| `app_launch_blocked_service` | — | `{state: "none"}`、`{state: "running", accounts}`（另一個協定版本時 `accounts` 為 `null`）或 `{state: "unreachable"}` | macOS：被拒絕的啟動找到的背景服務，不啟動也不替換它；只在被拒絕時可以呼叫 |
| `app_move_to_applications` | — | 只在失敗時回傳 | macOS：把 App 複製到「應用程式」資料夾（去掉隔離標記）、檢查後，和 `update_install` 一樣停止所有帳號與背景服務、交給 helper、結束 App，從新位置重新開啟；原本的那份在新版啟動後刪除（所在位置能寫入時）。那裡已有相同或更新的版本時不覆蓋，結束後改開那一份。被拒絕的啟動依 `settle` 處理（見〈只從「應用程式」資料夾啟動〉）。介面要先問過使用者；失敗回 `app_move_failed`。見 `docs/release.md` |
| `window_show` | — | — | 把視窗叫到前面（例如結束對話框需要回答時） |
| `attention_badge` | `count`（`null` 或 0 拿掉） | — | 協作「需要你」的任務數：Dock 圖示的數字（最多 9999）；App 不在 Dock 時改由選單列圖示表示（見「選單與選單列圖示」） |
| `attention_request` | `failed`（`{task, headline}` 或 `null`） | 只在失敗時回傳 | 讓 Dock 圖示跳一次；App 不在 Dock 而 `failed` 有值時改送系統通知（見「系統通知」）。`task` 是 1–64 個英數字、`-`、`_`，`headline` 不得空白、最多 4096 位元組，否則 `invalid_request` |
| `folder_pick` | — | 路徑或 `null` | 選擇要共用的資料夾 |
| `backup_pick` | — | 路徑或 `null` | 選擇要還原的 `.cmbackup` |
| `backup_destination` | `suggestedName` | `{path, replaces}` 或 `null` | 儲存位置；`replaces` 表示存檔面板已經問過要不要取代 |
| `reveal_path` | `path`（絕對路徑） | — | 在 Finder 中顯示 |
| `open_external` | `url` | — | 只接受 http／https 網址 |
| `open_in_editor` | `instance`（帳號 UUID）、`path`（Linux 的絕對路徑）、`line`（可省略，1 起算） | — | 用編輯器開啟帳號看得到的共用資料夾裡的檔案或資料夾，見「開啟對話裡的檔案」 |
| `open_system_settings` | `pane`（`filesAndFolders`、`storage`、`screenRecording`、`accessibility`、`microphone`） | — | 固定的系統設定頁面；Windows 上 `microphone` 是麥克風隱私權設定，`screenRecording`、`accessibility` 是隱私權首頁 |
| `voice_toggle` | `tab?` | `VoiceState` | 語音輸入：對話輸入框的麥克風按鈕，開始或結束錄音（`docs/voice-input.md`〈殼與介面之間〉） |
| `voice_cancel` | — | — | 取消這一段，或關掉失敗卡片 |
| `voice_state` | — | `VoiceState` | 語音輸入目前的狀態 |
| `voice_permissions` | — | `VoiceAccess` | 麥克風、「輔助使用」與快捷鍵的狀態 |
| `voice_request_permission` | `kind`（`microphone`、`accessibility`） | `VoiceAccess` | 請系統詢問，不能再問時打開系統設定 |
| `voice_suspend_hotkey` | `suspended` | — | 設定頁錄製快捷鍵時讓全域快捷鍵暫停：30 秒沒有續期、`false` 或主視窗失去焦點時恢復 |
| `clipboard_write` | `text`（最多 1 MiB） | — | |
| `autostart_get`／`autostart_set` | `enabled` | 是否開啟 | 登入時開啟（LaunchAgent，名稱為 App 識別碼；macOS 啟動參數帶 `--login-item`，安裝好的 App 每次啟動時若已開啟就重寫一次，舊的登入項目也帶上它） |
| `voice_over_running` | — | 是否開啟 | 外觀設定據此建議開啟螢幕閱讀器支援 |

另外允許外掛的 `log:allow-log`（介面回報錯誤與自我測試結果）、`core:event:allow-listen`／`allow-unlisten`（接收殼的事件）、`core:window:allow-start-dragging`／`allow-internal-toggle-maximize`（拖動視窗、雙擊標題列）。

### 背景服務沒有回應

啟動畫面拿不到登入狀態時（「無法取得登入狀態」，通常是 `disconnected`），除了［重試］，還有「詳細資訊」（錯誤代碼與訊息）與三個不需要背景服務的動作：

- **重新啟動背景服務**（`daemon_restart`）：先確認（執行中的帳號會停止），進行中顯示進度。殼呼叫 `cm_client::restart_daemon`：
  1. 找出占用資料夾的程序：連得上 socket 時是另一端的程序（macOS `LOCAL_PEEREPID`、Windows `GetNamedPipeServerProcessId`）；連不上時是 `run/daemon.pid` 記的 pid，而且只在有程序持有 `run/daemon.lock` 時才相信。
  2. 還會回答握手的，照替換舊版的方式請它停止（`system.shutdown {force: true}`）。
  3. 不回答的，只有驗證它是這個 App 的 `cm-daemon`（`docs/security.md`〈2026-11-17 停止不回應的背景服務〉）才從外部停止：macOS 先 SIGTERM（daemon 照常停止帳號後結束），40 秒後 SIGKILL（帳號最慢約 30 秒停好，提早殺掉會讓 Linux 在關機途中被切斷）；Windows 直接 `TerminateProcess`。驗證不過時回 `busy`，什麼都不做。
  4. 啟動這一版的 `cm-daemon`，等它回答握手，再等監督者連上（最多 15 秒）。連上後啟動畫面自動重新取得登入狀態；失敗時畫面顯示錯誤與詳細資訊。
  - 開發版連到安裝版的背景服務時（`Replace::Never`）一律拒絕（`invalid_request`），不會停止安裝版的背景服務；同時只能有一個重新啟動（`busy`）。
- **顯示記錄檔**（`logs_reveal`）：開啟記錄檔資料夾（macOS `~/Library/Logs/<識別碼>/`，Windows `<資料根目錄>\logs`，有 `CM_HOME` 時 `<CM_HOME>/logs`）。資料夾由殼決定、不接受介面傳來的路徑；不存在或是符號連結時回 `not_found`。
- **複製診斷資訊**（`diagnostics_collect`，再經 `clipboard_write` 寫入剪貼簿並顯示提示）：App 版本與識別碼、系統與架構、資料與記錄檔資料夾、連線狀態、占用資料夾的程序（pid、程式路徑、是否通過驗證、是不是這個 App 自己的程式），以及 `gui.log` 與最新的 `daemon.*.log` 的最後 200 行（每份最多 112 KiB，讀檔不跟隨符號連結）。整段以 `cm_model::redact` 遮蔽：家目錄寫成 `~`；這裡不知道誰是「自己」，所以每個 email 都遮蔽。
- **回報問題**不在這裡：只有背景服務和帳號伺服器說話、持有它的 token（`docs/membership.md`），殼不代送。畫面說明背景服務恢復後可以在「設定 › 關於與診斷」回報，在那之前先顯示記錄檔或複製診斷資訊。
- 記錄只寫 pid、錯誤碼與拒絕的原因，不寫路徑；`cm-client` 的錯誤訊息可能含程式路徑，所以殼只記錯誤碼。

### 開啟對話裡的檔案

聊天訊息裡點到的檔案路徑經 `open_in_editor` 開啟。路徑來自 Linux（Claude 寫的），共用資料夾的內容也可能是 Linux 寫的，所以殼不相信介面傳來的任何資料夾資訊，也絕不交給檔案類型的預設程式。

- **介面認得的連結**（`features/claudeChat/fileLinks.ts`）：http(s) 網址（`[文字](https://…)` 或直接寫出，句尾標點不算），點了用該帳號自己的瀏覽器開（`browser.open` 帶 `url`，背景服務只接受 http(s)、不帶帳密的網址；開不了時提示與帳號選單的「開啟瀏覽器」相同）。檔案路徑：程式碼標記裡的路徑（`README.md`、`src/auth.rs:42`、`src/`）、一般文字裡含資料夾與副檔名的路徑（`docs/setup.md`）、連結的目標（`[說明](docs/guide.md#L7)`）。相對路徑以分頁的資料夾為準，`.`／`..` 在介面先算好；`~/…` 是 Linux 的家目錄，這台電腦看不到，直接提示。`and/or`、`TCP/IP`、日期、`user.name`、`Node.js` 等不算檔案。
- **介面的提示**：`folder_not_shared` 說明檔案只在帳號的 Linux 裡、可以把它所在的資料夾共用；`not_found` 說找不到檔案；其他照一般錯誤提示。

- **檢查**：只有主視窗能呼叫。`instance` 必須是連字號形式的 UUID；`path` 最多 4096 位元組，經 `cm_model::host_path` 換成本機路徑（Mac 相同，Windows 是 `/mnt/cm-host/<磁碟>/…`），含 `.`、`..`、空段、控制字元時回 `invalid_request`；Windows 上不在 `/mnt/cm-host` 底下的正常路徑是 Linux 自己的檔案，回 `folder_not_shared`（和 Mac 一樣）；`line` 為 1～10,000,000。
- **資料夾**：殼自己呼叫 `folder.list`，只看 `instances` 含這個帳號、`state` 為 `ok` 的資料夾。路徑必須先在字面上位於其中一個資料夾裡（Linux 看到的共用資料夾就在那個路徑），否則直接回 `folder_not_shared`，不碰磁碟。
- **實際位置**：目標與各資料夾都 `canonicalize`（解開符號連結、Windows 的 junction），目標的實際位置必須逐段落在其中一個資料夾的實際位置底下，否則 `folder_not_shared`。不存在時，只有「解得開的部分仍在共用資料夾裡、且第一個不存在的部分不是連結」才回 `not_found`，其他一律 `folder_not_shared`，不透露共用資料夾以外是否有東西；讀不到（例如 macOS 的隱私權限）回 `folder_access_denied`，參數 `path` 是那個共用資料夾。只接受一般檔案與資料夾，其他（socket、裝置）回 `invalid_request`。
- **開啟方式**：

  | | 有 VS Code | 沒有 VS Code |
  |---|---|---|
  | 檔案 | `vscode://file/<實際路徑>[:<line>]` | macOS：`/usr/bin/open -t`（預設的文字編輯器）；Windows：`GetSystemDirectoryW` 裡的 `notepad.exe` |
  | 資料夾 | `vscode://file/<實際路徑>`（不帶行號） | macOS：`/usr/bin/open -R`（在 Finder 選取）；Windows：檔案總管選取 |

  - VS Code 的偵測：macOS 問 Launch Services（`NSWorkspace URLForApplicationToOpenURL:`，不經 Spotlight），處理 `vscode:` 的 App 存在才算；Windows 要 `HKEY_CLASSES_ROOT\vscode` 有 `URL Protocol`，而且 `AssocQueryStringW` 查到的執行檔存在，才交給 `ShellExecuteExW`，沒裝時不會跳出「找不到 App」的對話框。
  - 連結：路徑每段除了英數字與 `-._~` 一律百分比編碼（空白、中文、`#`、`?`、`%`、`:`），Windows 是 `C:/…`。VS Code 先解碼整段路徑、再從結尾讀 `:<行號>`，所以分隔用的 `:` 不編碼。
  - `.code-workspace` 檔案不交給 VS Code（它會當成工作區開啟，裡面的設定與資料夾可以指向任何地方），改用文字編輯器。
  - 外部程式都以參數陣列啟動、不經 shell：macOS 經 `cm_platform::std_child_output`，Windows 的 Notepad 經 `cm_platform::spawn_detached`。
- **記錄**：只在 debug 等級記下用了哪一種方式，不記路徑；錯誤的 `message` 與記錄也不含路徑。


## 終端機與記錄

- 每個工作階段是一條自己的 `cm-client` 串流連線，由一個工作執行。
- 輸出以 `InvokeResponseBody::Raw` 送到介面，在 JavaScript 是 `ArrayBuffer`；控制訊息（`progress`、`ready`、`notice`、`clipboard`、`exit`、`error`）是 JSON，形狀與 `cm-proto` 的 `StreamEvent` 相同。
- Linux 裡的拷貝：分頁開啟時一律帶 `clipboard: true`。xterm.js 本身不處理 OSC 52，所以 Claude Code 的拷貝（滑鼠選取、選取後 Ctrl+C、`/copy`）由背景服務挑出、依規則放行後（`docs/protocol.md` 的 `terminal.attach`），以 `clipboard` 事件送到分頁；介面經 `clipboard_write`（最多 1 MiB）寫進剪貼簿，並顯示「已拷貝到剪貼簿」（Windows：「已複製到剪貼簿」）。連續拷貝時新的提示取代舊的，不會堆疊；寫入失敗時顯示錯誤。設定的「一般」裡的「從 Linux 拷貝到剪貼簿」（偏好 `copyFromLinux`，預設開啟）可以關閉，關閉後序列照原樣交給 xterm（xterm 會忽略它）。
- Mac 圖片貼上：內建 Claude 分頁與 Mac 終端機的 `cm claude`／`claudeN` 都以 Control+V 貼圖。主機讀取 PNG 或 TIFF 並驗證容量及像素，再走 `SessionControl::paste_image`；Linux 內收到專用圖片檔案的 bracketed path，不依賴 Linux 剪貼簿。純文字貼上、Shell 及非互動管線保留原行為。內建分頁也處理輸入法直接產生的 Control+V 控制碼，以及圖片同時附帶檔案網址的剪貼簿格式。
- 2026-11-03 的 Mac 命令列實測使用真正 PTY、實體剪貼簿、獨立 VZ VM 與官方 Claude Code 2.1.316；正式 `cm` 的 SHA-256 為 `fb3d7faaf53a4b765e981cee771981e0587931725e496c2d4e844ceec2c4ec85`。Control+V 後出現 `[Image #1]`，guest PNG 與主機剪貼簿的尺寸、位元組數與雜湊一致，沒有送出圖片對話或模型請求；剪貼簿未改寫，所有測試程序及 VM 均正常結束。原始收據為 `/Volumes/Data/cm-real-image-845e338719444d3f993e3feae66cc27e.noindex/cli-acceptance/receipt.json`，彙整在 `target/agent-image-paste-20261103/cli-release-845e338719444d3f993e3feae66cc27e/final-summary.json`；這不是 Windows 或內建 WKWebView 完整傳輸的實機驗收。
- 合併輸出：每一則訊息都要在 App 的主執行緒執行一次腳本（1 KiB 以上還要多一次 fetch），所以連續到達的輸出合併成一則再送。單獨一段輸出（例如打字的回顯）立刻送出；後面還有輸出在排隊，或距離上一則不到 4 ms 時，繼續收集最多 4 ms 或 256 KiB。其他事件（例如 `exit`）一定排在它之前的輸出後面。
- 輸入的順序：介面依序送出輸入與尺寸變更，每一筆等前一筆完成；等待期間打的字合併成一筆。handle 還沒回來前的輸入先保留。
- 開啟前的檢查失敗（例如資料夾沒有共用）會以 `{"error": …}` 回到分頁。
- 每個串流屬於開啟它的視窗，只有那個視窗能送輸入或關閉它。某個視窗的頁面重新載入時（開發時的熱更新、檢閱器的重新整理），殼只結束那個視窗的串流：舊頁面已經收不到它們的輸出，其他視窗的不受影響。
- 背景服務保管的對話分頁（Claude 對話分頁的 `claude` 與橋接，`docs/daemon-chat/hosting.md`）：只有介面自己 `terminal_close`（不帶 `detach`）才送 `close`、結束程式。頁面重新載入與 App 結束時（關閉視窗只是隱藏，串流照常），殼只斷開連線、什麼都不送，程式繼續；介面帶 `detach` 時送 `detach`。macOS 與 Windows 相同（`streams/terminal.rs` 的 `farewell`，測試在 `streams/terminal/tests.rs`）。
- 記錄串流同樣以 `ArrayBuffer` 送出，介面把跨區塊的行接回來。

### 流量控制

輸出一路從程式、背景服務、殼到介面的 xterm。任何一段處理不及時，壓力都要一路傳回程式本身，記憶體不會無限增長；同時 Ctrl+C 之後，排在前面的輸出也不能多到讓提示字元很久才出現。

- **介面（`src/features/terminal/flowControl.ts`）**：xterm 處理完輸出後，介面以 64 KiB 為單位回報（`terminal_ack`），追上時立刻回報。交給 xterm 的每一段都停在字元邊界（`utf8Boundary.ts`）：xterm 6.0.0 會漏掉位元組分兩次寫入的某些字元（`…`、`。`、`「` 等），所以還沒收齊的字元開頭先留著，等其餘的位元組到了再一起交出去。背景服務持有的對話本來就以完整字元送出；這裡涵蓋其他終端機，以及介面自己的切段。
  - 一次只交給 xterm 一塊最多 64 KiB 的輸出，下一塊在新的 message-channel 工作裡才交出去。
  - 原因：xterm 用計時器分段處理，排隊的資料超過一段（12 ms）就由計時器再排計時器。WebKit 會把這種連鎖的計時器在隱藏的視窗裡壓到每秒一次，輸出幾乎停住。一次一小塊時這條鏈不會形成。
- **殼（`streams/flow.rs`）**：未回報的輸出超過上限時，停止從背景服務讀取。
  - 上限會自動調整：輸出從送出到 xterm 處理完要等超過 150 ms 時縮小（最少 256 KiB）；上限擋住讀取、而輸出很快就處理完時放大（最多 8 MiB）。一開始是 1 MiB。
  - 因此 Ctrl+C 之後，排在提示字元前面的輸出大約只有 150 ms 的量，不論視窗處理得快或慢。
  - 工作階段結束時以 debug 等級記錄總量、訊息數、等待介面的時間與最後的上限（`CM_LOG=debug`），用來分辨慢的是程式還是介面。

### 對話的檢視者

第 2 階段起，daemon 執行的對話（`docs/daemon-chat/stage2.md`、`docs/protocol.md`「`chat.watch`」）由視窗以「檢視者」來看。請求（`chat.hello`、`chat.start`、`chat.command` 等 12 個）照常經 `rpc`；只有 `chat.watch` 是殼自己的一種串流（`streams/chat.rs`），不經 `forward.rs`，介面也沒有任何指令能藉它送別的方法。

- **一條串流＝一位檢視者**：每條是一條自己的 `cm-client` 連線（`cm_client::watch_chat`）。介面只給位置（`place`：分頁 `tab` 或列表的預覽 `preview`），`viewer.window` 由殼填這個視窗的 label，頁面不能冒充別的視窗；參數多一個欄位（例如自己帶 `viewer`）、`session` 不合格式都在殼裡就回 `invalid_request`（`params.method` 是 `chat.watch`），形狀和背景服務的相同。
- **訊息**：全部是 JSON，依序：`{"watching":{"viewer"}}`（第一則，背景服務給這位檢視者的 id，`chat.command` 的 `viewer` 用它）、`{"opened":…}`、`{"events":…}`、`{"desktop":…}`、`{"appRequest":…}`、`{"followed":{"previous","chat"}}`，最後一則一定是 `{"error": ApiError}`。背景服務在串流開始前的拒絕（`not_found`、`instance_not_running`、`invalid_request` 帶 `reason: unsupported`）、中途的 `error`、連線中斷（`disconnected`）、一直追不上（`busy`）都以這一則交給介面，之後 handle 釋放。`lagged`、跳號與換 `epoch` 由 `cm-client` 自己以 `after` 重開，介面只看到新的 `opened`，看不到 `lagged`。
- **背壓**：介面每處理完一則就回報（`chat_watch_ack`，處理期間到的合在一起回報，同時只有一個回報在路上；handle 還沒回來前收到的，等 handle 回來再報）。未回報的超過 64 則或 2 MiB（下一則可以超過）時，殼停止從 `cm-client` 讀取，壓力一路傳回背景服務：這位檢視者的佇列超過 4 MiB 時背景服務送 `lagged` 並關閉，`cm-client` 再從最後一則事件接著看。介面跟不上時記憶體不會無限增長，和 `chatHost.attach` 的保證相同。
- **何時結束**：介面 `chat_watch_close`、視窗的頁面重新載入或視窗消失（`close_window_streams`，和終端機一樣只結束那個視窗的）時，殼放開這條串流，`cm-client` 送 `close` 並關閉連線；App 結束時連線直接中斷。背景服務兩種情況都隨即取消登記這位檢視者（閒置規則不再把它算進去）。檢視者沒有「保管」：不像保管中的終端機，結束就是離開。背景服務結束串流時（上面那則 `error`）也一樣釋放。
- **介面**（`src/ipc/tauri/chat.ts`、`src/ipc/chat.ts`）：`DaemonClient.watchChat(params, handlers)`，`handlers` 是 `onWatching?`、`onOpened`、`onEvents`、`onDesktop?`、`onAppRequest?`、`onFollowed?`、`onEnd(error)`；回傳 `{viewer(), close()}`，`close` 之後不再呼叫任何 handler，`onEnd` 只在不是自己 `close` 時呼叫一次。12 個請求另有 `chatCalls(client)` 的具型別函式。模擬環境的 `chat.*` 與 `watchChat` 由模擬的 daemon 對話服務回答（`src/ipc/mock/chats/`，`tabChats.ts`），和真的一樣開 host 的 `terminal` 角色、換 `claude`、排隊與接續。
- **分頁怎麼接上**（`src/features/claudeChat/viewer/`、`chatStart.ts`、`chatRoute.ts`）：
  - **開分頁**（`chatStart.ts`、`daemonStart.ts`）：0.1.56（2026-11-30）起每個對話分頁都由 daemon 執行，App 自己的引擎與「新版對話引擎」開關都刪了（`docs/daemon-chat/stage2.md`〈遷移與回退〉）。`chatHost.create` 回來的 host 先問 `chat.hello`（`chatContract.ts`，問不到時當作只有基本合約），再以 `chat.start {host, size, mode, confirmDangerous?, model?, effort, worktreeStart?, resume?, parent?}` 開：完整訪問權限帶 `confirmDangerous: true`（選單已經問過），worktree 照分頁的選擇給 `worktreeStart`（接續的對話自己回到它的 worktree，不帶）。回 `conversation_in_use` 時改接上正在跑它的 host（`daemonJoin.ts`）；其他拒絕讓分頁停在「無法開啟」並說明原因，可以重試，不換引擎。已經由 daemon 執行的 host 直接 `chat.watch`。0.1.56 以前這一步先看 `engine.isOn`，完整訪問權限與沒有名稱或自選起點的 worktree 走第 1 階段。
  - **畫面的狀態**：`chats[tabId]`（`ChatState`）由分頁的 `viewers[tabId]`（檢視者、本視窗狀態、送出後還沒等到 daemon 回覆的猜測）投影出來（`daemonProjection.ts`），畫面元件只讀 `chats`。送訊息、排隊與收回、停止、卡片回答、切模式／模型／強度、Ultracode、快速模式、輸出風格、停止背景任務、重連 MCP 與重新整理，都交給 `viewer/daemonChat.ts`。子對話、worktree、倒回與分岔、歷史、標題、@ 提及只經 `chatRoute.ts` 的 `send` `ask` `answerAppRequest` `detach`（與 `chatStart.ts` 的 `startTab`），以 `chat.ask`（bridge 回的幾行補上發問者等的 `requestId`，交給原本的接收者）或 `chat.desktopCommand` 問 daemon。0.1.56 以前同一套函式依 `isDaemonTab` 在新方式與舊方式的 `bridgeSession.ts` 之間分派。
  - **每個動作一個 key**（`daemonLink.ts`）：`<種類>-<uuid>`，連線斷掉的那一次以同一個 key 重送一次。`chat.command` 帶 `viewer`（`watching` 給的 id）。
  - **串流**（`daemonWatch.ts`）：第一則快照後才顯示對話；跳號、換 `epoch` 由檢視者要求以 `after` 重開（先關舊的再開，同一個視窗位置只有一條）；`disconnected` 等連線回來、`busy` 隔 2 秒再開，連續 5 次沒收到東西就當引擎失敗；`not_found`、`instance_not_running` 照程式結束處理；`unsupported` 與其他錯誤退回終端機並在終端機窗格上方給［重新開啟對話］（結束這個 host，開新的 host 以 `--resume` 在 daemon 的引擎上續接；0.1.56 以前是［以舊方式重新開啟］）。`followed` 之後的命令都對接班的對話。
  - **長內容與圖片**（`daemonContent.ts`）：結束串流的回答、跑完的工具輸出、計畫與權限的 detail 被截時，一次一項以 `chat.itemText` 補齊（全文最多 8 MiB）。自己送出的圖片先 `chat.addImage`，之後以本機預覽顯示；別處來的圖片沒有縮圖時以 `chat.image` 取原圖；收回到輸入框的等待訊息，圖片也從本機副本或 `chat.image` 拿回。
  - **紀錄 v2**（`daemonRecord.ts`、`daemonHandover.ts`、`daemonRestore.ts`）：chat 部分是 `{v: 2, pane, draft, cards, rewind, outbox}`，佇列、卡片與看過與否由 daemon 保存。v1 的紀錄（0.1.56 以前 App 自己的引擎寫的）只讀不寫：那種分頁放回時已隨更新結束，草稿與等著送出的訊息（圖片以 `chatHost.image` 讀回）放回輸入框、子對話待送的回報放回待送區（`hosting/restoreChat.ts`），［繼續］在 daemon 的引擎上接續同一段，之後寫的是 v2。放回分頁時先還原草稿、子對話待送的回報，第一則快照到了再還原窗格與倒回的一半。
  - **終端機窗格**（`terminal/daemonTerminal.ts`）：daemon 自己開 `claude`，分頁等 host 的 `terminal` 角色出現才 `chatHost.attach`（最多等 180 秒）。尺寸只在終端機窗格顯示時才送，150 ms 去抖；聊天窗格時扣住，切回終端機時補送（`stage2.md`〈畫面信任〉）。窗格上方的提示條蓋在終端機上，不改它的尺寸。
  - **合約補上的欄位**（合約 2026-11-21 的補充欄位，`docs/daemon-chat/protocol.md`〈桌面不退步的補充欄位〉）：前端直接讀產生的型別，沒有自己假設的欄位名。
    - 人說的話的 `ref`、`ChatDesktop.cli`：有了才能倒回、分岔、編輯重送；daemon 的第一份桌面資料到之前（`cli` 還不知道）這三個按鈕停用並說明「這段對話還不能回到這則訊息」。
    - 權限卡的原始輸入在 `ChatDesktop.cards`（以卡片 id 對），常常比卡片晚一份桌面資料才到：到之前、以及卡片答過之後，照卡片的 `subject`／`description`／`detail` 重組輸入（Edit、MultiEdit、Write 的卡片那時以文字顯示改動，不是對照圖）；到了就照原始輸入畫，和舊方式一樣有對照圖。`canRemember` 也從這裡讀。
    - `answered.label`：daemon 只知道字的回答（重播 bridge 紀錄時）以它當卡片答案的文字。`answer.question.isSkipped`：整張略過的問題卡顯示成已略過（同舊方式的拒絕）。分頁的 `chat.hello` 要求能力 `skipQuestions`，daemon 給了才能按［略過］。
    - `turnEnd.costUsd`、`ChatControls.pickedModel`、`modelOptions` 與 `ModelChoice.description`、`ChatStatus.isUnseen`（所有檢視者共用）、思考與工具的 `endedAt`（從快照開的視窗也看得到用了多久；被一輪的停止收掉、沒有輸出的工具照舊不顯示時間）、worktree 的 `base`／`defaultBranch`（只有新建的 worktree）、背景任務步驟的 `endedAt`。
    - `DesktopTask.isStopping`：另一個視窗（或之後的手機）按了停止，這裡的列也顯示停止中。`outcomes`：Ultracode、快速模式、輸出風格與停止背景任務以送出時的 key 查 CLI 最後怎麼說，失敗時把 CLI 的理由交給原本的提示；沒有結果時照舊等畫面顯示的狀態。
    - `isClearing`：`/clear` 之後、接班的對話還沒取得 session id 之前，聊天立刻清空（同舊方式）；在這中間送出的訊息，要等 CLI 命名接班的對話（下一輪開始）才出現。
    - ~~前端和舊方式仍然不同的地方，逐條寫在 `viewer/knownDifferences.ts`，`parity.test.ts` 以同一份情境比對兩種方式~~：0.1.56 隨舊方式刪除。
  - **分岔的代用名**（`daemonLink.ts`）：分岔的 `chat.start` 立刻回 daemon 產生的代用名；分頁在 link 上記著它（`standIn`），收到 `followed` 才換成自己的 session。代用名絕不存成之後要續接的 session（`ownSession.ts`）；在改名途中送出、被回 `invalid_request`（`reason: otherChat`）的指令，以同一個 key 對新的 session 重送一次。
  - **daemon 重新啟動之後**：host 的 `engine` 與 `chat` 存在它的 `record.json`，重新啟動後照樣讀回，所以分頁照原路放回（新方式的分頁讀 v2 紀錄、顯示已中斷與［繼續］）；［繼續］開新的 host（0.1.56 以前依開關重新決定），daemon 會從舊 host 的 `conversation.json` 接回佇列。
  - **worktree**（2026-11-30）：`chat.start` 的 `worktreeStart {name?, base?, setsBase?, isExisting?}` 說得出沒有名稱（CLI 自己取）、自選起點與已有的 worktree（`daemonStart.ts` 的 `worktreeStartOf`）。以前合約只有名稱，這兩種開法走第 1 階段。

### 實測

以「開發用的自我測試」量測，開發版、模擬執行環境、視窗隱藏（不含繪製），2026-10-14。調整後是三次執行的範圍：

| 項目 | 調整前 | 調整後 |
|---|---|---|
| `yes \| head -c 100000000 \| cat`（大量寫入，150 MB 終端機輸出） | 90 秒內只處理 26.5 MB（0.29 MB/s） | 9.7–9.9 秒（15.1–15.5 MB/s） |
| `yes \| head -c 20000000`（30 MB） | 3.0 MB/s | 2.9–3.1 MB/s |
| `yes` 執行中按 Ctrl+C，到下一個指令執行完 | 18.0 秒 | 0.04–0.17 秒 |
| `yes \| cat` 執行中按 Ctrl+C，到下一個指令執行完 | 16.3 秒 | 0.06–0.10 秒 |

- `yes | head -c …` 的上限在程式本身：模擬執行環境在 Mac 上直接執行程式，macOS 的 `head` 寫到終端機時一次只寫一行。同一個指令接到一個只負責讀取的終端機也只有 3.3 MB/s。真正的 Linux 帳號由 GNU `head` 整塊寫出，沒有這個限制。
- 視窗顯示時 xterm 還要繪製，數字需要在真實視窗另外量測（見 `docs/checklists/M5.md`）。

## 登入

Linux 裡的 Claude Code 要求登入時（`login.requested`），背景服務把登入網址交給同帳號的原生瀏覽器（`browser.open`，見 `docs/protocol.md`「登入（同帳號瀏覽器）」與 `docs/browser.md`）。殼不拷貝連結，也不開任何登入用的視窗。

- 介面（`app/useLoginLinkToasts.ts`）依 `login.requested`、`browser.status` 與 snapshot 的 `logins` 顯示提示：請使用者在帳號的瀏覽器登入，再把頁面上的驗證碼貼回 Claude 分頁。瀏覽器還沒開好時提示附［重試開啟瀏覽器］，以同一個網址再呼叫一次 `browser.open`；畫面與文字見 `docs/ux/screens.md`「登入 Claude」。
- 記錄不包含連結。

## 視窗與生命週期

- **外觀**：1180×760，最小 860×540；`titleBarStyle: Overlay`、隱藏標題、透明視窗；`windowEffects` 為 `liquidGlassRegular`，舊版 macOS 退回 `sidebar` 材質。紅綠燈位置 `(20, 30)`：按鈕在側邊欄左上角，中心距視窗頂端 28 pt，和頁首同一行；側邊欄隱藏時位置不變，［顯示側邊欄］按鈕與頁首接在它們右邊。拖動區域來自介面上的 `data-tauri-drag-region`（雙擊放大與還原）。
- **Windows 的標題列**：主視窗是 `decorations: false` 加 `shadow: true`，系統保留陰影、Windows 11 的圓角、邊緣調整大小、拖到螢幕邊緣貼齊、Alt+Space 與 Alt+F4；沒有原生標題列與選單列。介面在右上角畫 Windows 11 樣式的標題按鈕（`app/WindowControls.tsx`，各 46×32，字型是 Segoe Fluent Icons／MDL2 Assets，關閉按鈕停留時是紅色，放大時換成「向下還原」），經 `core:window` 權限呼叫最小化、放大／還原與關閉（關閉一樣只是隱藏）。滑鼠停在放大按鈕上的「貼齊版面配置」（Snap Layouts）出不來：那要 `WM_NCHITTEST` 在按鈕上回報 `HTMAXBUTTON`，而按鈕畫在 WebView2 自己的視窗裡；Win+Z 與拖到邊緣照常可用。頁面頂端在右邊留出按鈕的寬度（`--caption-width`），側邊欄左上角是 App 標誌與名稱；側邊欄隱藏時，［顯示側邊欄］按鈕在視窗左上角、頁首標題前面（`--leading-reserve`）。
- **不像瀏覽器**：介面在文字欄位、選取的文字與終端機（右鍵貼上靠它隱藏的文字欄位）以外取消右鍵選單（`app/contextMenuGuard.ts`），焦點不在可以輸入的文字欄位時也取消 Backspace 與 Shift+Backspace，免得 WebKit 回上一頁或下一頁（`app/backspaceGuard.ts`；唯讀的輸入框也算）；Windows 的殼另外把 WebView2 的右鍵選單裁到只剩剪下、拷貝、貼上、全選，並關閉它的瀏覽器按鍵（重新整理、列印、上一頁、尋找、檢視原始碼、開發者工具），介面也替這些鍵 `preventDefault`（`BROWSER_KEYS`）。終端機先拿到按鍵，所以 Ctrl+R 等照常送到 shell。
- **顯示時機**：視窗一開始隱藏。介面收到第一份資料後呼叫 `app_ready` 才顯示，不會先出現空白視窗；隱藏的視窗沒有動畫影格，所以介面用計時器而不是 `requestAnimationFrame` 判斷。背景服務連不上時 1.2 秒後照樣顯示（頂端說明正在連線）；介面本身 5 秒內沒有回報時，殼也會顯示視窗並記錄警告。
- **焦點**：啟動時 App 不會自己搶到前面（`activate_ignoring_other_apps(false)`），第一次顯示視窗也不搶焦點。
  - 使用者開啟 App 時，macOS 本來就會把它帶到前面。
  - 以登入項目或 `open -g` 在背景啟動時，App 留在背景。登入項目啟動、而「在背景執行時隱藏 Dock 圖示」也開著時，連視窗都不顯示，見下方。
  - 使用者的動作（Dock 圖示、選單列圖示、再次開啟 App、結束對話框需要回答）才會把視窗叫到前面並取得焦點。
- **關閉**：關閉視窗只是隱藏（全螢幕時先離開全螢幕）；帳號與背景服務繼續執行。按 Dock 圖示、選單列圖示的「開啟 Claude Manager」或再次開啟 App（single-instance）都會叫回視窗。
- **在背景執行時隱藏 Dock 圖示**（設定 › 一般，偏好 `hideIconInBackground`，預設關閉；擁有者 2026-11-26 決定，`dock/`）：只在 macOS。開啟後，主視窗關著時 App 改成 accessory app：Dock 與 ⌘Tab 都沒有 Claude Manager，選單列交回前一個 App，只留選單列圖示。主視窗開著（包括縮到 Dock、⌘H 隱藏 App）時照常是一般 App，⌘Tab、選單與編輯快捷鍵都在。
  - 何時離開 Dock：使用者關上主視窗時（關閉按鈕或 ⇧⌘W）。看的是「關上了、之後沒再顯示」，⌘H 讓視窗不在畫面上不算；反過來，視窗只要在畫面上就算開著。圖示回來（含啟動）後 1 秒內、以及全螢幕視窗關上（離開全螢幕有動畫）後 1 秒內都不離開：狀態裡記著「這之前不離開」的時刻，任何一次重新判斷都照它，到時再看一次；macOS 在短時間內進出 Dock 可能留下兩個圖示。App 剛啟動、視窗還沒顯示過時不離開。
  - 登入時開啟（擁有者 2026-11-26 決定）：登入項目以 `--login-item` 啟動的那一次，App 先以 accessory app 開始（不在 Dock），到頁面第一次繪製（或 5 秒沒繪製的備援）時才決定（`lifecycle::settle`、`policy::starts_in_background`）：這個偏好開著、而且選單列圖示在，就留在背景，沒有視窗也沒有 Dock 圖示，只有選單列圖示；否則照舊顯示視窗（偏好關著、背景服務還沒回報偏好、選單列圖示不在或建立失敗），這時才進 Dock。從 Finder、Spotlight、Dock 開啟一律照舊。在決定之前按選單列圖示要叫回視窗的，等第一次繪製再帶到前面，不會先出現空白視窗。App 已在執行時登入項目又啟動一次（single-instance 交給它）也不叫回視窗。
  - 叫回視窗的每一種方式（選單列圖示的「開啟 Claude Manager」與帳號列、再次開啟 App：Finder、Spotlight，以及被留在 Dock 的桌面版小程式不帶帳號開啟時對主 App 執行 `open`，都送 reopen；single-instance；結束對話框需要回答；按系統通知）都在主執行緒先換回一般 App，再顯示視窗、取得焦點。進出 Dock 之後的前景與選單列交給 macOS：實測關上時前景交回前一個 App，叫回時 App 在前景並擁有選單列，所以不另外讓出或再取得前景。
  - 不會找不到 App：選單列圖示不在（偏好關閉、建立失敗）時一律留在 Dock。背景服務套用偏好時把兩者綁在一起（`prefs.update`，設定與 `cm config` 都一樣）：打開這個偏好會一併打開「選單列圖示」，關掉「選單列圖示」會一併關掉這個偏好，同一次兩個都要時以關掉為準；設定的說明寫明這一點。沒有小程式時在這個程序裡的桌面版視窗開著（包括不取得焦點地出現）時也留在 Dock。「結束 App 時」不影響：關閉視窗從不結束 App，結束時圖示本來就跟著消失。關於視窗不算：主視窗關上時它照樣留在畫面上，只是 Dock 沒有圖示。自我測試一律不動它（整段都是 accessory app）。
  - Dock 圖示做不到的事交給選單列圖示：協作「需要你」的任務數（原本的 Dock 數字）改成選單列圖示上的小點與一列「協作：N 個任務等你」（按了開「協作」）；需要你（原本讓 Dock 跳一下）改成系統通知，見「系統通知」。
  - Windows 沒有這個開關：關閉視窗本來就是隱藏，工作列按鈕隨視窗消失，只留通知區域圖示；桌面版視窗有自己的工作列群組，不受影響。`cm config set hide-dock-icon` 在 Windows 上說明只在 Mac 有作用並拒絕。
- **一個資料夾一個 App**：single-instance 只認識別碼，不認資料夾，所以有自己 `CM_HOME` 的執行（只有 App bundle 以外的程式會接受）不註冊它：這樣的執行不會把自己交給已在執行的安裝版，安裝版之後開啟時也不會交給它。
- **背景節流**：`backgroundThrottling: disabled`，視窗隱藏時頁面不會被暫停；終端機輸出另外避開了 WebKit 對隱藏視窗的計時器節流（見「流量控制」）。
- **視窗位置**：記住大小、位置與是否放大。有 `CM_HOME` 時存在 `<CM_HOME>/window-state.json`，否則存在 App 的支援資料夾。
- **結束**：
  - ⌘Q（`結束 Claude Manager`）與選單列圖示的「結束」送出 `cm://quit {stopAll: false}`；⌥⌘Q（`全部停止並結束`）送出 `{stopAll: true}`。結束對話框依偏好決定：直接結束、詢問，或停止全部後結束。
  - 「繼續執行」：`app_quit {stopAll: false}`，只結束 App，帳號與背景服務留著，Claude 對話分頁也繼續（見下方「對話分頁怎麼撐過結束」）。
  - 「全部停止並結束」：`app_quit {stopAll: true}`。背景服務先回應 `system.shutdown {force: true}`，再停止所有帳號（每個帳號 15 秒後強制停止，桌面版開著的 25 秒後，強制停止最多再 5 秒；在這之前還要先關掉帳號的瀏覽器）；期間對話框顯示剩下幾個帳號，背景服務關閉連線後 App 才結束，最多等 45 秒。失敗時對話框以錯誤通知說明，App 不會結束。
  - 兩者之前，介面都先把每個對話分頁的紀錄（草稿、卡片上的選擇、子對話待送的回報）立刻寫給背景服務（`saveHeldChats`，最多等一下就照樣結束）。
  - 對話框的說明依分頁而定：有對話分頁時是「結束後仍可在終端機使用，對話也會繼續。」，還有其他分頁時加上「這個視窗的其他分頁會關閉。」；等著送出的訊息不另外說：佇列在 daemon，一輪結束就送，App 開不開都一樣（0.1.56 以前 App 自己的引擎的分頁另起一行「有 N 則訊息等著送出。」）。文字在 `src/i18n/locales/*/system.json` 的 `quit`。
  - 介面沒有回應（例如還沒載入完成）時，結束要求直接結束 App，帳號留著。
  - 最後一個視窗被銷毀時（正常情況不會發生）視同 ⌘Q。
- **系統直接結束 App**（Dock 選單的「結束」、登出）：AppKit 不經過殼的選單就結束 App，結果和「繼續執行」相同（不會先寫對話分頁的紀錄；`pagehide` 時介面仍會寫一次，來不來得及看系統給多少時間）。登出與關機也會結束背景服務，對話就像背景服務重新啟動一樣中斷。

### 對話分頁怎麼撐過結束

Claude 對話分頁的 `claude` 與橋接由背景服務保管（`docs/daemon-chat/hosting.md`、`docs/protocol.md`「保管中的對話分頁」）。Shell、純終端機與 SSH 伺服器分頁不保管，照舊隨 App 結束。

| 情況 | 對話分頁 | 再開 App 時 |
|---|---|---|
| 結束 App（繼續執行）、頁面重新載入 | 程式繼續；回合照常跑完，權限卡、提問與計畫一直等著回答 | 分頁照原本的順序、父子關係與選取放回；選取中的先接回，其餘在背景接回（同時最多 4 個），接回期間蓋著「正在接回…」；App 不在時發生的（一輪結束、子對話的回報、標題、通知）補上；草稿、等待中的訊息與卡片上的選擇都在，等待中的訊息這時才送出 |
| App 沒開時帳號停止 | 程式隨帳號結束 | 分頁放回，顯示「對話已中斷：帳號停止了。」與［繼續］，按了才開機以 `--resume` 續接 |
| 全部停止並結束、App 更新、背景服務重新啟動或當掉 | 所有帳號跟著停止（更新與全部停止先停帳號；當掉時 VM 隨 helper 的控制通道一起停），程式結束 | 分頁放回，顯示「對話已中斷：App 更新或背景服務重新啟動了。」與［繼續］；不會自動開機 |
| 沒人看、沒在工作超過 `idleStopMinutes` | 背景服務結束兩個程式，帳號之後照常閒置停止 | 「對話已暫停：閒置太久。」與［繼續］ |
| `claude` 自己結束 | 30 秒後背景服務關掉橋接 | 「對話在 App 沒開時結束了。」 |

- 進行中的那一輪被中斷時，續接只回到 Claude Code 工作階段檔裡已寫下的內容；未答的詢問消失，分頁說明原因。
- 另一個版本的 App 開的對話不接回，改走續接（橋接與外掛的協定可能不同）。
- 更新的確認對話框目前只說「開著的對話與 Shell 也會結束」，還沒有列出進行中的對話，也還沒有「這一輪結束後再更新」（已決定，`docs/daemon-chat/hosting.md`「已決定」1）。

## 選單與選單列圖示

選單列只在 macOS（依背景服務回報的介面語言建立，偏好改變時重建）。Windows 沒有選單列：每個動作的 Ctrl+Shift 快捷鍵本來就由網頁處理（`app/shortcuts.ts` 的第二欄），結束是 Ctrl+Shift+Q，關閉視窗是系統的 Alt+F4。

| 選單 | 項目 |
|---|---|
| Claude Manager | 關於、設定⋯（⌘,）、服務、隱藏、隱藏其他、顯示全部、結束（⌘Q）、全部停止並結束（⌥⌘Q） |
| 檔案 | 新增帳號⋯（⌘N）、新增 Claude 對話（⌘T）、新增 Shell（⌥⌘T）、共用資料夾⋯（⇧⌘O）、關閉對話（⌘W）、關閉視窗（⇧⌘W） |
| 編輯 | 還原、重做、剪下、拷貝、貼上、全選、尋找⋯（⌘F）、尋找下一個（⌘G）、尋找上一個（⇧⌘G）、清除終端機（⌘K） |
| 顯示方式 | 帳號總覽（⌥⌘0）、切換側邊欄（⌃⌘S）、放大文字（⌘=）、縮小文字（⌘−）、實際大小（⌘0）、進入全螢幕 |
| 帳號 | 啟動帳號（⌥⌘R）、停止帳號（⌥⌘.）、顯示上一個／下一個對話（⇧⌘[／⇧⌘]） |
| 視窗 | 縮到最小、縮放、將此程式的所有視窗移至最前 |

- 介面自己的動作以 `cm://menu {action}` 送給視窗，執行和鍵盤快捷鍵完全相同的程式（`app/menuActions.ts`、`triggerShortcut`），對話框開著時同樣不作用。殼與介面各有一份動作清單，`cm-desktop` 的測試確保兩邊一致。
- 按鍵先交給網頁：網頁處理了快捷鍵（`preventDefault`），選單就不會再執行一次；網頁沒處理的才由選單處理。放大文字在網頁裡 ⌘= 與 ⌘+ 都有效，選單上標示為 ⌘=。
- 關閉 AppKit 的自動視窗分頁，選單不會出現與分頁相關的項目。

選單列圖示（偏好「選單列圖示」開啟時才出現；第一份 snapshot 到達後才建立，關閉偏好的人不會看到它閃一下）：

- 每個帳號一列，例如「Work — 執行中」，按下開啟該帳號的工作區。狀態只用文字表示：macOS 27 的選單列選單不顯示項目圖片。
- App 不在 Dock 時（「在背景執行時隱藏 Dock 圖示」），協作有任務需要你就在帳號下方多一列「協作：N 個任務等你」（按下開「協作」），圖示加上小點；數字就是介面給 Dock 的那個（`attention_badge`）。圖示在 Dock 時照舊由 Dock 的數字表示。
- 開啟 Claude Manager、全部停止（有帳號在執行時才能按）、結束 Claude Manager。
- 未連線時顯示「正在連線到背景服務⋯」。滑鼠停在圖示上顯示執行中的帳號數。

## 系統通知

視窗關著也該讓人知道的事，殼直接變成 macOS 的系統通知（`system_notice/`）。目前有這幾種：

- `notice` `open_files_low`：整台 Mac 開啟的檔案到了上限的 85 %，這台電腦上的 agent 暫停啟動新的執行（`docs/delegation.md`〈這台 Mac 開啟的檔案〉）。
- `notice` `crew_ask_due`：駕駛員有期限的問題快到期限、或過了還沒答（`docs/crew.md`〈問使用者〉）。標題說快到或已過，內文是目標標題（最多 40 字）與問題（最多 120 字），去掉控制字元；id 是 `needs-you-due-<問題 id>`，同一題後一段取代前一段。按下開「協作」。
- 協作任務需要你、而 App 不在 Dock（沒有圖示可以跳）時：介面照舊呼叫 `attention_request`，帶任務 id 與它自己的提醒文字（例如「前端在「忘記密碼流程」等你回答」，已是介面語言）；殼在圖示在 Dock 時讓它跳一次，不在時改送通知，所以同一件事只會有其中一種。標題是那句提醒（去掉控制字元、最多 120 字），內文是「按一下前往「協作」查看原因。」；id 是 `needs-you-<任務 id>`，每個任務一則。按下開「協作」。

open_files_low 的細節：

- 文字跟著介面語言（繁中、簡中、日文、英文）：標題說檔案快用完，內文依序是使用率與數字、開最多檔案的程式（最多 3 個，只有名稱）、暫停到降回幾 % 以下會自動繼續、建議先停掉幾個任務。背景服務沒送或格式不對的參數整句省略，不顯示錯的數字；程式名稱去掉控制字元、最多 40 字。
- 通知的 id 固定（`open-files-low`），同一種通知新的取代舊的。背景服務每段高峰只送一次，殼不再另外去重。
- 第一次要通知時才向使用者要通知權限，不在啟動時要；拒絕後只記一行記錄。App 在前景時也顯示（橫幅、通知中心、聲音），因為視窗可能停在別的頁面。
- 按通知（包括之前啟動時送出、還留在通知中心的）會叫回主視窗，協作的開在「協作」：macOS 只讓 App 變成前景，視窗關著時（可能連 Dock 圖示都沒有）什麼也看不到。所以 delegate 在啟動時就設好，不等第一則通知。按通知而啟動 App 時，頁面第一次繪製前不叫回（第一次繪製本來就會顯示視窗，頁面也還聽不到要去哪裡）。
- 只有安裝好的 App 會送（App bundle 裡、有 bundle identifier）；自我測試、從建置資料夾執行的程式與 Windows 都不送：框架在 App bundle 以外會讓程式結束。
- 視窗裡沒有另外的提示條。

## 前端如何接上殼

- `src/ipc/connect.ts` 在 Tauri 裡（有 `window.__TAURI_INTERNALS__`）選用 `src/ipc/tauri`，在瀏覽器與測試中使用 mock。
- `src/ipc/tauri/`：`shell.ts`（每個指令一個有型別的函式）、`daemon.ts`（`DaemonClient`）、`terminal.ts`、`chat.ts`（對話的檢視者）、`logs.ts`、`host.ts`（`HostBridge`）、`index.ts`（另外把未處理的例外寫進 `gui.log`）。
- 介面偏好存在 `localStorage`（`app/uiPreferences.ts`）。
- 介面使用的每個方法都在協定裡（協定版本必須完全相同才連得上，所以不需要逐一檢查方法）。
- 代理伺服器（`src/ipc/proxyChecks.ts`）：
  - 帳號啟動中與執行中時，狀態以背景服務回報的實際連線狀況為準（`InstanceStatus.proxyHealth`、`proxy.health` 事件）；代理伺服器頁取使用它的帳號中最差的一個。
  - 出口 IP、國家與延遲只來自使用者按下的［測試］／［測試連線］（`proxy.test`；尚未儲存的設定用 `proxy.testDraft`）。打開任何畫面都不會自動測試。同時按兩次只送一次。
  - 介面記住每台代理伺服器最近一次的測試，直到 App 結束；新增代理伺服器前測試過的結果，儲存後也算這台的測試。位址或帳號密碼改變（`proxy.changed` 的 `updatedAt` 不同）或被刪除時，舊的結果作廢。
  - 代理伺服器本身的失敗（`proxy_unreachable`、`proxy_timeout`、`proxy_rejected`、`proxy_auth_failed`）是測試結果，畫面顯示「無法連線」或「帳號密碼錯誤」；其他失敗（例如連線中斷）以錯誤通知顯示。
  - 「依代理伺服器位置設定」時區與語言的帳號，在測試得知所在地後才套用。
  - 編輯已存帳號密碼的代理伺服器並改了位址時，密碼在背景服務那裡，無法拿來測試新位址：「測試連線」停用，並請使用者重新輸入帳號密碼。
- 元件：設定的「元件」顯示 Linux 基底映像的版本、大小與下載進度（`component.changed`），可以下載、取消、移除（移除前確認）。首次設定的「下載 Linux」一進入就開始下載。
- MCP 伺服器（`features/mcp`）：`mcp.list` 沒有對應的事件，所以每次打開頁面、視窗回到前面時都重新讀取（`useMcpServers`）。替帳號開關（`mcp.setEnabled`）先改快取，被拒絕時只還原那一個帳號；同一個伺服器還有別的開關在途中時，先回來的結果不寫進快取，避免閃回。新增（`mcp.add`）時環境變數與標頭的值只放在請求裡，快取與畫面只有名稱；移除（`mcp.remove`）只用在 Claude Manager 新增的伺服器。
- 子對話（Claude 用 `mcp__cm__start_session` 自己開的對話，`features/claudeChat/subSession`）：
  - 2026-12-05 起規則在背景服務（`docs/daemon-chat/remote.md`〈子對話（P3）〉）：開始的卡是對話裡一般的卡，App 畫它並以 `answer` 回答；背景服務在自己的 host 開子對話，App 看到卡片開始了就在上層分頁底下開背景分頁接上它。
  - 第一則訊息由背景服務組成一則一般訊息送進去（標題、任務、背景 `context`、從哪段對話開的、共用筆記資料夾），對話裡畫成「由 Claude 從「…」開啟」卡片：「任務」預設展開（長的摺起，［顯示更多］），「背景」預設收合，下方是共用筆記的路徑與［複製資料夾路徑］。卡片只從訊息文字讀出，從歷史接續時也一樣。
  - 共用筆記資料夾：一組對話（最上層對話與底下所有子對話）在帳號 Linux 裡共用 `~/.local/share/claude-manager/session-notes/<最上層對話的 id>`，由橋接程式建立（`notes_folder`），任何一個成員的工作階段檔還在就保留（`notes_member`），全部刪掉又 2 天沒有變動才清掉。
  - 分頁的［重新開啟］／［重試］接回子對話自己的工作階段（`--resume`），不會變成空白的新對話。
  - Claude 拿到的子對話 id 是它的工作階段 id（從頭開時以 `--session-id` 指定），不是分頁 id：換到新分頁接續、App 重新啟動後再打開、倒回成複本都還是同一個 id（`subSessionIds.ts`）。
- 協作（`docs/crew.md`）：
  - 「協作」頁（`features/crew`，網址 `/team`）：專案切換、「對話｜陣容」（⌘1／⌘2）、全部暫停（⇧⌘P）。改版前的網址（`team`、`job`、`terminal`、舊分頁名）由 `crewSearch.ts` 對到現在的位置。
  - 資料：`ipc/crewQueries.ts` 讀 `crew.*`，`ipc/crewEvents.ts` 以事件更新快取（每則帶整個實體，重複的不改變任何東西）；本機 agent 仍用 `team.agents` 等方法，`host.usage` 供陣容最上面的這台電腦。
  - 同一個狀態只有一種說法：成員、帳號與 agent 的用語都在 `model/words.ts`，任務的那一行在 `model/taskWords.ts`，目標的在 `chat/goalWords.ts`；顏色與外框在 `crewTheme.css`、`people/`。
  - 任務列的時間是它處在這個狀態多久（滑過說明量的是什麼），目標的時間是上次有變化。
  - 本機 agent 的任務：`task/useTaskTranscript` 先以 `crew.transcript` 讀最新一頁，之後接 `crew.taskEvents`，落後就補齊；`live/` 把事件轉成對話的列，畫法與自己的對話相同。帳號的任務就是一段對話（`chat.watch`）。
  - 對駕駛員說的話以 `crew.sendGoal` 立刻送（跑著、閒著、等人接都能送；圖片與斜線指令走對話本身，要對話開著）。還沒讀的訊息在對話最後，一行說明到哪了（`QueuedMessage.stage`，滿 5 秒加秒數），交給 Claude 前可撤回，讀之前可「立刻打斷」；讀了就成為一列，短暫顯示「已讀」。對話還看不到的來自目標的 `waitingMessages` 與這個視窗剛送的，以 key 併成一則（`crew/chat/outbox.ts`），直到佇列或對話裡有它。目標的 `delay` 在輸入框下方與目標清單各一行。預覽：`?leadBusy`、`?leadWaits`、`?leadDelay=linux|claude|handover|compacting`。
  - 駕駛員的 `crew` 工具只在協作頁的對話裡畫成小卡（`features/claudeChat/crew`）；別處是一般的工具列。背景服務送進對話的 `[Crew update]` 只顯示「任務有新消息」，按了才展開。
  - 改版前的對話：`mcp__team__*` 的呼叫是一般的工具列，以白話命名（`claudeChat/crew/pastTeam.ts`）；`[Collaboration update]` 同樣收成「任務有新消息」，去掉給 Claude 的欄位與任務編號。
  - 帳號自己的頁面只顯示它在哪些專案擔任什麼（`accounts/crewSeats`），按下去到那個專案的陣容。帳號「同時進行的任務」把在它裡面跑的協作任務（`crew.workers` 的 `running`）算進去。
  - 不必盯著也知道（`features/crew/attention`）：新的「需要你」與成員整體不可用各提醒一次；「需要你」的數量顯示在側邊欄與 Dock（`attention_badge`）。
- Claude 啟動參數（帳號設定的「一般」，`features/accounts/settings/launchOptions`）：
  - 目錄 `claude.launchOptions` 在背景服務執行期間不變，讀一次就快取（`staleTime: Infinity`）。每列的文字依 id 取 `accountSettings.launchOptions.items.<id>`：`label`、`description`，以及選用的 `note`（注意事項，以換行分成幾行，畫成說明下方的條列，也接到開關的 `aria-describedby`）。灰色等寬的內容與沒有文字的 id 的名稱相同，都是 `optionText.ts` 的 `additionsText`：先 `env` 的 `名稱=值`、再 `flags`，以空格隔開（`flags` 可以是空的）；`isExperimental` 的選項名稱旁加「實驗性」標籤（`accountSettings.launchOptions.experimental`）。所以新選項只要加目錄與翻譯。`isForApp: false` 的選項（「全螢幕介面」）不影響 App 自己開的分頁，說明寫在它的注意事項裡；App 的分頁在 `terminal.attach` 不帶繪製開關。
  - 開關以 `instance.update` 的 `claudeOptions` 整份取代：排序、去重，保留帳號已有但介面不認得的 id（較新版本開的）。送出期間以 `usePendingInstancePatch` 先顯示新值，開關改為唯讀（`isReadOnly`，焦點留在原處）直到完成，下一筆一定以上一筆的結果為基礎。`isRisky` 的選項開啟前先確認。
  - 擴充功能狀態 `browser.claudeExtension` 只讀帳號瀏覽器的設定檔，沒有事件：顯示時讀取，視窗的 `focus`、`visibilitychange` 與按下安裝後再讀一次（React Query 的 `refetchOnWindowFocus` 只看 `visibilitychange`，在 Tauri 切換視窗不會觸發，所以自己監聽）。回應的 `instance` 不是這個帳號、或讀取失敗時當作不知道。
  - 安裝按鈕以 `browser.open` 帶 `CLAUDE_EXTENSION_URL`（`ipc/browser.ts`）在帳號自己的瀏覽器開商店頁面；回傳 `blocked`／`failed` 時顯示與帳號選單相同的說明。
- 對話列表（`features/sidebar`，畫面見 `docs/ux/screens.md`〈對話列表〉）：
  - `useConversationIndex` 讀 `conversations.index`，`conversations.indexChanged`、帳號啟動或停止、分頁拿到或放掉一段對話、與背景服務重新連上時重讀，視窗在前景時每 60 秒再讀一次（活動時間）。回應的 `instance` 不是這個帳號時不用。
  - `sidebarTree.ts` 把索引、這個帳號的分頁（`sessionOf`）、子對話連結（App 記下的優先於背景服務的 `parent`）、與置頂（`conversations.labels`）組成一棵樹；同一個工作階段只對到第一個分頁。分頁的順序跟著列表（`arrange`）。
  - App 記下的子對話連結（`subSessionStore` 的 `links`）在列表看到該對話時以 `conversations.link` 交給背景服務，每次啟動每個連結最多送一次。
  - 專案順序先改畫面再存（`conversations.arrangeProjects`），被拒絕時還原並以錯誤通知說明；拖曳用指標事件，不用 HTML 拖放（Windows 上殼的檔案拖放會攔下）。
  - 存在 `localStorage`（`cm:sidebar`）：每個帳號收合的專案與對話、打開的已完成任務列、看過每段對話的時間（只留索引裡還有的，最多 4,000 筆）、是否顯示背景對話。讀回時只取格式正確的項目。
  - 背景對話：索引的 `isHeadless` 為真、又沒有分頁開著的對話，在建樹前濾掉（`visibleConversations`），除非帳號開了「顯示背景對話」（`ListFilterMenu`）；新對話畫面的「最近的對話」以 guest `history.py` 的 `headless` 欄位照同一個設定篩選。
  - 接續沒在執行的對話：先問 `conversations.inUse`（4 秒內沒答案就照常接續），帳號沒在執行時先確認再開分頁（開分頁就會啟動帳號）。
- 登入：`login.requested`／`login.finished` 與 snapshot 的 `logins` 由介面處理（`app/useLoginLinkToasts.ts`），見「登入」。
- 型別：`just gen` 以 `cm-proto` 的 `ts` feature 產生 `src/gen/proto/*.ts` 與 `index.ts`；`src/ipc/types.ts` 由它們組成，另外把有預設值的請求欄位標為可省略。`just gen-check` 在產生的型別過時時失敗。

## 桌布

- 整個 App 共用一張桌布（不分帳號），在「設定 → 外觀 → 桌布」選擇：檔案面板、拖進視窗或貼上，一選就生效，［移除］還原。圖片可以是 50 MiB 以內的 PNG、JPEG、WebP、GIF（帳號頭像仍是 10 MiB；HEIC 與 AVIF 由 WebView 解碼後轉成 JPEG 再送），以 `wallpaper.beginUpload`、每段最多 4 MiB 的 `wallpaper.uploadChunk` 分段送給背景服務，再以 `wallpaper.set` 保存：一個框架最多 16 MiB，放不下整張圖。背景服務解碼、轉正、縮到 5120 px 以內，重新編碼成不含中繼資料的 JPEG，存成資料夾裡的 `wallpaper.jpg`（`docs/protocol.md`「桌布」）。
- 偏好 `wallpaper`：`version`（只由 `wallpaper.set`、`wallpaper.clear` 改）、`dim`（暗度 0–80%，預設 30）、`blur`（模糊 0–40 px，預設 20）、`fit`（填滿、符合、置中）。每個視窗經 `prefs.changed` 得知新版本；拖動滑桿時只有這個視窗先預覽，放開才存。
- 讀取（`features/wallpaper`）：每個視窗依所在螢幕的實際像素取一個尺寸級距（1280、1920、2560、3840、5120），以 `wallpaper.get {maxEdge}` 讀一次，轉成 `blob:` 網址、解碼一次；版本或級距變了才重讀，新圖淡入蓋過舊圖，舊網址在沒有視窗使用後釋放。CSP 不變（`img-src` 原本就允許 `blob:`），頁面不載入任何檔案網址。
- 畫面：`WallpaperLayer` 在主視窗最底層，只對這一層的圖套一次 `saturate(1.3) blur()`（靜止的濾鏡，只在視窗改變大小時重畫）；暗度是一層遮罩，深色模式是黑、淺色模式是白。上面的表面改成半透明色層（`features/wallpaper/wallpaper.css`）：側邊欄玻璃（`--color-sidebar`）、頁面（`--color-content`）、卡片（`--color-surface-glass`：帳號頁的終端機與對話卡片、SSH 終端機）；對話清單（`--color-surface-muted-glass`）與對話本身（`--cc-bg-chat`）透明，輸入框半透明。不使用 `backdrop-filter`：底下的圖已經模糊，不必每次重繪都重新計算。
- 對話的「背景任務」面板：在對話旁邊時是卡片的一部分（透明）；視窗太窄、蓋在對話上時是毛玻璃板，和其他浮層一樣用 `--color-sheet` 並讓遮罩變淡；展開成整個對話區時面板透明，底下的對話淡出（`data-covered`），不會兩層玻璃疊在一起。任務列與指令、輸出區塊都是卡片的淡色調（`--cc-task-row`、`--cc-task-code` 改用 `--color-surface-inset`）。
- 協作頁：畫布就是視窗的內容底色（有桌布時透明），卡片與分頁用 `--color-surface-pane`／`--color-surface-glass`；浮層與抽屜是 App 的毛玻璃（`data-crew-glass`），裡面的面與文字另有一組色調（`crewTheme.css`）。頭像角落的記號以 `--crew-ring-gap` 留出空隙，有桌布時透明。
- 文字對比：圖片讀進來後，在畫布上逐次減半到 96 px，取最亮與最暗的一格（`tones.ts`）。各層的厚度由 `surfaces.ts` 計算：在套上暗度後最不利的那一格上，最淡的文字（有桌布時 `--color-text-tertiary` 加深一階）仍有 4.8:1（AA 的 4.5 加上餘裕），且不低於各層的下限；暗度越深，各層越薄。
- 終端機：背景改成同色半透明，厚度讓終端機本身的文字達到 7:1；xterm 的背景色設成「最不利的底色」並完全透明，再開啟 `minimumContrastRatio: 4.5`，所以每個 ANSI 顏色對那個底色至少都是 AA。選取與游標的顏色不變。有桌布時 Windows 也改用 DOM 繪製（xterm 的 WebGL 會把 dim 與斜體字的背景畫成實色方塊），移除桌布後回到 WebGL。
- App 的「降低透明度」、系統的降低透明度與增加對比、Windows 的強制色彩開啟時不畫桌布，所有表面維持原本的實色，設定頁會說明原因。
- 不進備份（和 `shortcuts` 一樣是這台電腦的偏好，還原時保留這台的值）；「移除所有資料」會一併刪除。

## 安全

- **CSP**：`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; frame-src 'none'; form-action 'none'`。
  - `style-src` 不讓 Tauri 加入雜湊（`dangerousDisableAssetCspModification: ["style-src"]`）：有雜湊時瀏覽器會忽略 `'unsafe-inline'`，而 xterm 與 React 的行內樣式需要它。`script-src` 照常由 Tauri 管理。
- **凍結 `Object.prototype`**：只在主視窗，由 `navigation.rs` 的外掛初始化腳本在任何頁面腳本之前執行（標籤是 `main` 才凍結）。設定檔的 `freezePrototype` 關閉：它會凍結每個 WebView，當初是為了不影響顯示 claude.ai 的登入視窗；登入視窗已移除，之後可以改用設定檔。xterm.js 的 `KeyCodeUtils` 命名空間會對普通物件指定 `toString`，在凍結的原型下會拋出例外；`apps/desktop/build/frozenPrototype.ts` 在打包與開發伺服器中把這個指定改成定義屬性，測試確保 xterm 的模組裡不再有這種指定。
- 沒有全域 `window.__TAURI__`（`withGlobalTauri: false`）。
- **權限**：`capabilities/main.json` 只給 `main` 視窗，只列出用到的指令與外掛權限。App 的指令都有 app manifest，沒有符合任何 capability 的視窗一個指令都不能呼叫。
- **語音輸入的膠囊**（`voice-capsule`，`voice/overlay`）沒有任何 capability：頁面不能呼叫指令，也不能 `listen`。殼以 `eval` 把狀態放進 `window.__cmVoiceState` 並送出 `cm-voice-state` DOM 事件；卡片的「複製」「關閉」導覽到 `https://voice-capsule.invalid/copy`、`/dismiss`，膠囊自己的導覽處理把這兩個網址當成動作並取消導覽，其他網址照一般規則（只能停在 App 自己的頁面）。頁面不送任何資料：複製的是殼保存的那一段文字。膠囊不存視窗位置，也不算進 Dock 圖示的「有視窗開著」（`dock`），不會讓 App 回到 Dock。
- **語音輸入的權限**：主程式的簽章帶 `com.apple.security.device.audio-input`（`macos/app.entitlements`；桌面版小程式沒有），麥克風的說明文字在 `src-tauri/Info.plist`。全域快捷鍵與模擬貼上需要「輔助使用」：沒有時不建立 event tap，也不在啟動時詢問，只在使用者按「授權」時詢問。模擬按鍵只送 Cmd+V／Ctrl+V（以及 Windows 的選單遮罩鍵 VK 0xE8），都帶標記，自己的 hook 不處理。滑鼠按下與捲動也會被聽（Mac 在同一個 event tap，Windows 是 `WH_MOUSE_LL`），只用來判斷單一修飾鍵是不是在跟滑鼠一起用，一律放行、不記錄位置。
- **導覽**：主視窗只能停在 App 自己的頁面（正式版 `tauri://localhost`，開發版另外允許 `devUrl` 的來源）。主視窗開著 webview 的拖放處理（`dragDropEnabled`），拖進視窗的檔案由它接住，頁面不會被帶走；意外的連結同樣被擋下，被擋下時只記錄網址的 scheme。頁面只拿到拖進來的檔案路徑；帳號頭像與桌布要用拖進來的圖時經 `dropped_image_read` 讀取：殼記住主視窗最近一次放下的路徑（最多 20 個，下一次放下就換掉），只讀其中的一般檔案、檔頭是 PNG／JPEG／GIF／WebP／HEIC、10 MiB 以內（頁面說明是給桌布用的 `purpose: "wallpaper"` 時 50 MiB 以內；位元組以二進位回應交給頁面，不經背景服務的框架），頁面自己指定的路徑一律拒絕。聊天的輸入框要附上拖進來的任何檔案時經 `dropped_file_read` 讀取，同樣只讀最近一次放下的一般檔案，30 MiB 以內，資料夾不讀。兩個指令都不讀路徑上任何一段（含檔案本身）是 symlink 的檔案（`dropped_file_read` 回 `invalid_request`、`dropped_image_read` 回 `avatar_invalid`，都帶 `reason: link`）：帳號的 Linux 能在可寫的共用資料夾裡放指向這台電腦任何位置的連結。Mac 以 `O_NOFOLLOW_ANY` 開檔，由核心在開檔當下檢查，路徑開頭是 macOS 自己的 `/tmp`、`/var`、`/etc` 時先換成 `/private/…`；Windows 在開檔前逐段檢查（含 junction），檢查之後才換上的連結擋不到。其他標籤的視窗同樣只能停在 App 自己的頁面。
- opener 外掛不攔截頁面上的連結（`open_js_links_on_click(false)`），開啟網址只能經過檢查過的 `open_external`。
- 殼的輸入都有驗證與上限：路徑必須是絕對路徑、網址只接受 http／https、建議檔名不得含 `/`、剪貼簿與終端機輸入有大小上限、同時開啟的終端機最多 64 個、記錄視窗最多 4 個。`open_in_editor` 只開帳號看得到的共用資料夾裡的實際位置，且只用編輯器或檔案管理員（見「開啟對話裡的檔案」）。
- 記錄不包含終端機內容、密碼或請求參數；只記方法名稱與錯誤碼。
- 安裝好的 App（`*.app/Contents/MacOS` 裡的程式）忽略 `CM_SELF_TEST`；自我測試只能從 App bundle 以外的程式（建置資料夾）執行，正式版也一樣。

## 記錄

- `gui.log`：與背景服務的記錄放在同一個資料夾（`~/Library/Logs/<識別碼>/`，有 `CM_HOME` 時為 `<CM_HOME>/logs`），最多 4 MiB，保留 3 份。
- 等級來自 `CM_LOG`（`error`、`warn`、`info`、`debug`、`trace`），預設 `info`。
- 內容：殼自己的訊息、`cm-client` 的訊息、介面未處理的例外，以及自我測試的結果。

## 自我測試

不需要任何人操作畫面，就能量測終端機的輸出速度與 Ctrl+C 的反應。

- 以 `CM_SELF_TEST=terminal` 啟動 App bundle 以外的程式（開發版或建置資料夾裡的正式版）時，殼不在 Dock 出現、不搶焦點、也從不顯示視窗；介面在隱藏的視窗裡執行測試，把結果寫進 `gui.log`，然後結束 App。安裝好的 App 忽略這個變數。
- 自我測試不註冊 single-instance、不讀寫視窗位置、也不建立選單列圖示，所以可以和使用者正在用的 App 同時執行（兩者連到同一個背景服務）。
- 測試程式碼是一個另外的區塊，只有收到 `CM_SELF_TEST` 時才載入。

### `terminal`

- 測試對第一個帳號、第一個共用給它的資料夾開 Shell 工作階段，走和分頁完全相同的程式：輸入經過終端機（和打字相同），每一項等終端機處理完命令之後印出的標記才算完成。
  - 大量輸出：`yes | head -c 20000000` 與 `yes | head -c 100000000 | cat`。
  - Ctrl+C：`yes` 與 `yes | cat` 輸出 1.5 秒後按 Ctrl+C，量到下一個指令執行完為止。
- 為了避免熱更新干擾，可以先以開發模式打包一份固定的介面再執行：

```sh
export CM_HOME=$(mktemp -d /tmp/cmst.XXXX) CM_RUNTIME=fake CM_SECRETS=memory
CM="${CARGO_TARGET_DIR:-$PWD/target}/debug/cm"
cargo build -p cm-cli -p cm-daemon --features cm-daemon/fake
mkdir -p target/selftest-share
$CM proxy add Tokyo 127.0.0.1:1080
$CM create SelfTest --proxy Tokyo
$CM folder add "$PWD/target/selftest-share" --account SelfTest
$CM config set menu-bar false
(cd apps/desktop && NODE_ENV=development pnpm exec vite build --outDir /tmp/cm-selftest-dist --emptyOutDir)
cat > /tmp/cm-selftest.json <<'EOF'
{"identifier": "dev.zoe.claude-manager.selftest",
 "build": {"devUrl": "http://localhost:1421",
           "beforeDevCommand": "pnpm exec vite preview --outDir /tmp/cm-selftest-dist --port 1421 --strictPort"}}
EOF
(cd apps/desktop && CM_SELF_TEST=terminal CM_LOG=debug pnpm tauri dev --no-watch \
  --config src-tauri/tauri.dev.conf.json --config /tmp/cm-selftest.json)
grep -E "self-test|terminal session ended" "$CM_HOME/logs/gui.log"
$CM daemon stop
```

- 另外的識別碼與連接埠讓開發伺服器可以和平常的開發版同時存在。

## 設定檔

| 檔案 | 用途 |
|---|---|
| `tauri.conf.json` | 正式版：識別碼 `dev.zoe.claude-manager`、視窗、安全性、打包（版本取自 `package.json`） |
| `tauri.dev.conf.json` | 開發版：識別碼 `dev.zoe.claude-manager.dev`，資料與正式版分開。開發版（debug build）可開網頁檢閱器，正式版沒有 `devtools` feature |
| `tauri.bundle.conf.json` | 只在打包時合併：`externalBin` 加入 `cm`、`cm-daemon`、`cm-vmhelper`、`cm-sandbox`（QEMU，見 `docs/vm.md`）、`cm-hostctl`、`xray`；`resources` 放 `qemu/`（韌體與授權）、`xray-core/`（授權與原始碼提供說明）與 `linux-bridge/` 等。`tauri.browser-macos.conf.json` 的兩份清單必須同步（合併時陣列整個取代）。放在基本設定外，乾淨的 checkout 也能直接 `cargo clippy` |

## 建置

| 指令 | 內容 |
|---|---|
| `just dev` | 建置 `cm`、含 `fake` feature 的 `cm-daemon` 與 VM helper，再以開發設定執行 `pnpm tauri dev`。預設 `CM_RUNTIME=fake`（設為空字串則不用模擬執行環境）與 `CM_SECRETS=memory`（代理伺服器密碼只放在記憶體，不寫進鑰匙圈） |
| `just gen`／`just gen-check` | 產生前端型別／確認它們沒有過時 |
| `just xray [profile]` | 依 `scripts/xray/xray-lock.json` 建置 Xray-core（第一次要下載原始碼、Go 模組與 Go 1.27.3，之後沿用），放到 `target/<profile>/xray`（daemon 旁邊）與 `xray-core/licenses/`；不是 SOCKS5 的代理需要它。`just bundle` 會自動執行 |
| `just bundle` | release 建置所有程式 → `scripts/macos/stage-binaries.sh` 放到 `src-tauri/binaries` → `pnpm tauri build --no-sign --bundles app`（合併打包設定）→ `scripts/macos/sign-app.sh` 由內而外簽章。產物在 `target/release/bundle/macos/`，這個 `bundle` 是指向 `bundle.noindex` 的連結：Spotlight 不索引 `.noindex` 資料夾，搜尋 App 時才不會多出建置中的副本 |
| `just install` | 先 `just bundle`，再以 `ditto` 複製成 `/Applications` 裡的隱藏暫存名稱，整份換上後刪除舊版和建置產物，並取消它們的登記（`scripts/macos/app-registry.sh forget`）。系統裡只留 `/Applications` 這一份：Launch Services 會記住看過的 App 副本（連垃圾桶裡的也會在垃圾桶變動時重新登記），可能開到舊的那份。`release.sh` 打包成 zip 後也刪掉建置產物 |

- 簽章順序：`cm-sandbox`（QEMU；只有 `com.apple.security.hypervisor`）→ `cm-vmhelper`（沒有 entitlement）→ `xray`（沒有 entitlement；簽完再以 `scripts/xray/build.py verify` 確認是鎖檔那一份）→ `cm-browser-launcher` → 核對 Chromium 核心的簽章 → `cm-daemon` → `cm` → 桌面版小程式 `Claude.app`、`Chrome.app` → App。身分為 `${CM_SIGN_IDENTITY:--}`（預設 ad hoc）。
- 圖示（「帶著走」，和手機 App 同一個）：`src-tauri/icons/source/*.svg` 是原始檔，改了之後執行 `scripts/macos/render-icons.sh`（要 `rsvg-convert`、`iconutil`、`python3`），產生的檔案和原始檔一起提交。
  - `piece-1024.svg`：設計定稿，原樣取自手機 repo 的 `docs/design/icons/b-piece/icon-1024.svg`（1024 滿版），不要改。
  - `app-icon.svg`（Mac）：定稿縮進 macOS 格線的 824 圓角方塊（連續曲率圓角，四周留 100），加上和 Apple 自己的 `.icns` 相同的淡陰影與一圈很淡的內緣，白底在淺色背景上才有邊界。它也是 `icon.png`（關於視窗、開發時的 Dock）與前端「移到應用程式」畫面用的圖。`app-icon-windows.svg`：同一張圖放進四周只留 64 的圓角方塊，沒有陰影。兩者都內含定稿的圖形，定稿改了要一起換。
  - 小尺寸各有一張對齊像素的圖：Mac `app-icon-16`／`-32`／`-64`，Windows `app-icon-windows-16`～`-48`。方塊邊緣落在整數像素、缺口與那一塊之間至少留 1 px；24 px 以下那一塊不旋轉，30 px 以上才轉 −8 度；小圖裡只有 48、64 px 畫了陰影與高光。
  - 產物：`icon.icns`（16～512 與各自的 @2x，64 px 以下用上面的小圖）；`icon.ico`（16、20、24、30、32、36、40、48、60、64、72、80、96、128、256，全部是 PNG 壓縮，NSIS 安裝程式與 QEMU 的版本資訊也用它）；`icon.png`（512）。
  - 選單列：`tray-icon.svg` 畫在 36 格上，輸出 36 px 的 `tray.png`（template image）。`tray-icon` 把它設成 18 pt 高，Retina 螢幕上剛好一像素對一像素。
  - Windows 通知區域不認 template image（黑色圖示在深色工作列上會消失），改用彩色 App 圖示：`tray-windows/16～48.png` 就是 `icon.ico` 裡的那幾張，`tray::windows_icon` 依主螢幕的縮放比例挑剛好的尺寸（100 % 是 16 px）。

## 已知限制與協定缺口

- Dock 選單的「結束」與登出不經過結束對話框（見上方）。
- 從還沒有 `outdated` 的版本更新上來時，舊的背景服務不會回報 `outdated`，App 也就不會替換它：那一次要先結束背景服務（`cm daemon stop`）再安裝。之後的更新都會自動替換。
