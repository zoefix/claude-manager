# 聊天邏輯移進 daemon（第 2 階段實作計畫）

第 1 階段（`hosting.md`）讓 daemon 保管對話分頁的 `claude` 與 bridge，邏輯仍在 App。這一階段把聊天狀態與終端畫面操作移進 daemon：daemon 跑 `cm-chat` 的 `Conversation`，App 改成看編號事件的檢視者（合約見 `protocol.md`），第 3 階段的手機（`remote.md`）用同一個服務。縮寫同 `hosting.md`，另加 `chat/`＝`crates/cm-daemon/src/chat/`（新）、`engine/`＝`crates/cm-chat/`、`screen/`＝`crates/cm-chat-screen/`、`mock/`＝`apps/desktop/src/ipc/mock/`。

## 1. 目標與不做的事

- 使用者看得到的只有兩件：對話列表直接標出每段開著的對話「工作中／需要你／需要到電腦上處理／完成未看」，同步開著時不開分頁、不開 Linux 也能讀已結束的對話；同一段對話可以有多位檢視者（現在是分頁與列表的預覽，之後是手機），卡片以第一個回答為準。其餘行為和今天一樣，macOS 與 Windows 都不能退步。
- ~~可以單獨發布：同一份 App 依開關，每段對話以舊方式（第 1 階段）或新方式跑~~：0.1.56 起只剩新方式（〈遷移與回退〉）。
- 留在前端、改呼叫 daemon：子對話的規則與轉送、worktree 流程、倒回與分岔、斜線指令的路由、@ 提及、草稿、資料夾記住的模型／強度／模式、在對話中尋找、背景任務面板、桌面通知。
- 不做：手機與中繼；Shell 與純終端機分頁；撐過 daemon 重啟（VM 一定停）；強迫 CLI 整頁重畫（沒有公開介面，這項不做）；改用 `$.prompt.submit` 送訊息（`protocol.md` 已決定 1）。

## 2. 架構

**服務與執行者。**
- `chat/service.rs` 的 `ChatService` 就是 `remote.md`〈相依與分包〉要的行程內介面：`open(viewer, OpenChat)`、`close`、`list`、`items(viewer, …)`、`item_text(viewer, …)`、`image`、`add_image`、`start`、`command(viewer, ChatCommand)`、`desktop`、`ask`，加上 `subscribe()`（狀態變化的 broadcast，給 `chat.listChanged`、之後的推播與 `awake.rs`）與 `current(chat)`（`chat/current.rs`：當下的狀態、模式、模型、等待中的卡片與出現時間、最後一行回覆、有沒有檢視者在看；給電腦端的手機遙控做第二層把關與推播，只有行程內介面，不做過濾）。IPC 與遠端 API 都只叫它。服務經 `chat/runners.rs` 的 `trait Runner` 叫執行者：真 daemon 是 `RunnerHandle`（`DaemonStarter` 帶著開角色的 opener），`fake` 建置的整合測試另有劇本式的執行者（`chat/scripted/`）。
- 每個以新方式開的 host 一個執行者任務（`chat/runner/`），擁有 `Conversation`（含 `/clear` 的接班者）、即時畫面與計時器；所有輸入進同一個 mailbox 依到達順序處理，同一段對話的指令天然一個一個做。`Config`：新對話的 `chat` 是 daemon 預先產生、以 `--session-id` 傳入的 id（續接沿用原 id），隨機 `epoch` 與 8 碼 `request_prefix`，啟動時的模式、模型、強度、`is_resumed` 與 `is_fork`，以及帳號能選的模型清單 `models`（`docs/engines.md`〈模型與思考強度〉；之後變了就送 `Input::Models`）。
- 分岔（`--resume <原 id> --fork-session`）在 `hello` 前不知道自己的 id：`chat` 是 daemon 產生的代用名（隨機 UUID，絕不是原對話的 id），`is_fork` 讓引擎把它當成還沒命名；`hello`（沒帶 session 時是第一輪的 `turn_start`）帶來自己的 id 時就地改名，同一份 log 與 `epoch` 接著走，不產生 `Cleared`、不接班。`chat.start` 立刻回代用名（不等命名），代用名不列進 `chat.list`。執行者送 `RunnerEvent::Named {stand_in, chat}`，服務把新 id 登記到同一個執行者，看著代用名的串流送 `followed{chat}` 再送新 id 的快照；改名後送給代用名的指令得到 `invalid_request`（`reason: otherChat`），前端以同一個 key 對新 id 重送，也絕不把代用名存成之後要續接的 session。手機沒有人告訴它新 id，所以它的串流不送 `followed`、接著走，它用代用名送的指令由服務換成新 id（`chat/phone_ids.rs`）。代用名不進 id 鏈、`Succeeded.previous` 與 `conversation.json`，所以和另一個分頁開著的原對話不會撞在一起。

**誰餵它。**
- 橋接行：執行者以行號跟著 `line_log`，像一位檢視者。保管工作寫完一批就以 `watch` 通知位置（`daemon/chat_host/tap.rs`，新），執行者從記憶體拿，落後時以 `spawn_blocking` 從磁碟補，從不擋住保管工作（bridge 不能停）。`Input::bridge_line(n, text)`；解不開的行略過並計數。
- 畫面：依位元組位置跟著 `terminal_log`，餵給執行者自己的 `Screen`（捲動區 200 列，xterm 放大時最多拉回這麼多；保管工作的底稿只在紀錄滿時才前進，不能共用），尺寸變更依序 `resize`；落後超過紀錄時以底稿快照加留著的輸出重建。`engine/src/watch/`（新）在每塊輸出後、每 50 ms 最多一次，只跑引擎正在等的解析器（新的 `Conversation::screen_interest()`：頁尾、底部對話框、CLI 自己的選單、`[Image #N]`、快速模式、Ultracode），答案變了才送 `Input::Screen`。`is_tail_redrawn(TAIL_ROWS)` 為真才讀 `tail`，否則讀〈畫面信任〉的 `fresh_tail`，兩者都沒有就不送：引擎逾時後照今天請使用者到終端機。
- 計時器：`StartTimer` 換成 `tokio::time::sleep_until`，到點送 `Input::Timer`。生命週期：host 角色狀態的 `watch` → `BridgeOpened`、`BridgeExited`、`ProgramExited{is_failure}`、`AccountStopping`。標題照 `docs/conversation-sync.md:79` 的順序以 `cm_conversations` 算 → `Fact::Title`。worktree：移植 `cc/worktree/worktreeSession.ts` 到 `chat/worktree.rs`，`cwd` 改變時以 bridge 的 `worktree_status` 問（含重試）→ `Fact::Worktree`／`StartedInWorktree`。
- 指令：`chat.command` → `Input::Command(ViewerCommand)`，圖片 id 先由 `chat/images.rs` 換成 `ChatImage`。

**誰執行效果**（`chat/effects.rs`）：

| `Request` | 做法 |
|---|---|
| `Bridge` | 編成一行，寫進 bridge 角色的輸入佇列 |
| `Type` | 寫進 terminal 角色的輸入佇列（和終端機窗格的打字同一個佇列）。寫前再驗一次：只能是內容沒有控制字元的 `bracketed_paste`，或 `ENTER` `ESCAPE` `SHIFT_TAB` `CONFIRM`；其他記錯誤、丟掉 |
| `SaveImage` | 從圖片庫讀出，以 bridge `image` 送進 Linux |
| `StartClaude(ready)` | `chat/launch.rs` 組參數（移植 `cc/bridgeSession.ts:105-168` 與 `cc/worktree/worktreeLaunch.ts`：`--plugin-dir`、含 `CM_RENDEZVOUS` 的 `--settings`、`--session-id`／`--resume [--fork-session]`、`--permission-mode`、`--model`、`--effort`、`--worktree`），以 `chat.start` 帶的尺寸（沒有時用 host 記的或 120×40）開 terminal 角色 |
| `Relaunch{mode}` | 結束 terminal 角色，以 `--resume <id>`、新模式與檢視者選的模型、強度再開；log 不中斷，終端機窗格跟到新的 `claude`（〈換 `claude`〉） |
| `CloseBridge` | 結束 bridge 角色 |

**換 `claude`（完整訪問權限，2026-11-30）。** 完整訪問權限只能在啟動時給，所以切進或切出它時，引擎要 `Relaunch{mode}`：執行者停掉這個 `claude`，等它結束，再以 `--resume` 在同一個 host 開新的；引擎把舊的結束當成換的一部分，新的說 `hello` 時以新模式接著走（`cm-chat` `conversation/relaunch.rs`）。剛 `/clear`、還沒說下一句時換，沒有東西可以 `--resume`：新的 `claude` 以新的 `--session-id` 開，接著清空後的那一段，不會回到清空以前（2026-12-23）。
- 換的期間 `ChatControls.switching.mode` 是目標模式，`setMode`、`setModel`、`setEffort` 回 `busy`（`reason: switching`）；送出的訊息照樣排隊，`hello` 後送出。舊的 `claude` 等指令的那次連線這時可能還開著（最久 20 秒），橋接一收到新的 `hello` 就讓它空手回去，指令只交給新的（`bridge.py` `wait_commands`）。電腦的模式選單顯示「正在切換到…」並暫停操作。
- 新的 `claude` 在 `hello` 前結束（開不起來、立刻離開），或 60 秒內沒有 `hello`：在時間線加一則 `mode_switch_failed`（`detail` 是沒切成的模式），再以原本的模式重開一次（切換前所在的那個，用 Shift+Tab 換過、或帳號的設定給的也算；還卡著的先停掉）；這次也失敗才以 `failed` 結束對話。帳號的對話還在搬進來或還沒掛上時，新的 `claude` 還不會開，這段等待不算在 60 秒裡：執行者以 `AwaitsRecords` 告訴引擎，計時停住，等到了才從頭算；最多等 10 分鐘，到了照上面的失敗處理。退回原本模式的那一次也一樣。換的期間 `claude` 結束不算意外，不觸發〈執行者當掉後的重建〉。
- 終端機窗格：daemon 執行的 host 裡，`claude` 結束時 `terminal` 的觀看者先留著（`chat_host/handover.rs`），不送 `exit`；執行者要換 `claude`（換模式或重建）時送 `relaunching`，新的佔到角色時送 `detached`（`relaunched`），桌面不帶 `after` 重新接上、清掉舊畫面（`features/terminal/heldTerminal.ts`），分頁一直開著，終端機窗格上蓋著「切換中」。沒有新的 `claude` 接上、host 結束時才送最後的 `exit`。協作頁駕駛員的終端機走同一條路。
- 測試：`cm-chat` `tests/conversation_relaunch.rs`（交接、切換中、退回原模式、兩次都失敗才結束）、`cm-daemon` `chat_host/handover_tests.rs` 與 `tests/chat_runner/relaunch.rs`（真的執行者與假 `claude`：窗格收到 `relaunching`、`relaunched` 而不是 `exit`；切進切出、切換中拒絕第二次、新 `claude` 立刻結束時退回原模式）、前端 `heldTerminal.test.ts`、`viewer/daemonActions.test.ts`。

**由 daemon 開 bridge。** `chat/guest.rs` 以 `include_str!` 內建 `guest/` 的 bridge 程式與外掛檔（清單同 `cc/guestFiles.ts`，測試對資料夾比對；0.1.56 以前舊方式由前端送同一份）。`chat.start` → 經 `chat_host::opening` 的新入口在行程內開 bridge 角色（`python3 -I -c BRIDGE_LOADER`，沒有 tty、不需要用戶端）→ 寫程式與 `init`（daemon 產生的 token，以 `secrecy` 包著；`claim`）→ `Fact::BridgeOpened` → `ready` 時引擎要 `StartClaude` → `hello` 後送 `view: chat`。這種 host 拒絕 `terminal.attach {host}`；`chatHost.attach` 只給 `terminal` 角色（終端機窗格）。

**檢視者與卡片。**
- `chat/viewers.rs`：`Viewer{id, kind: Desktop{connection, stream} | Phone{phone}, capabilities}`，開啟時登記、串流結束或斷線時取消；`HostState::has_viewer` 也算聊天檢視者（閒置規則）。每位一個佇列：約 100 ms 一批，同一項目連續的 `TextAppended` 先合併，桌面每批 256 KiB；落後 4 MiB 只給 `next`，以 `after` 重開。
- 第一個回答為準由引擎做（`answer_card`：`Pending` 才送 bridge，之後的得到 `AlreadyAnswered`）；`ItemChanged` 經 log 推給所有檢視者，別處的卡片隨即收起。`Answered` 加檢視者名稱（手機 id，`remote.md` 要的）。
- 只給桌面的部分：每位檢視者的 `Watch` 帶一個 `cm_chat_proto::StreamRedaction`，沒有 `terminal` 能力的檢視者拿不到 `ref`、思考內容（串流片段變空字串、`seq` 照舊）、工具的輸入／輸出／`detail`、斜線指令輸出、背景任務摘要、子對話卡片的 prompt；`chat.items`、`alreadyAnswered` 經 `redact_for`，`chat.itemText` 依 `ItemBody::is_text_for` 把關。清單見 `docs/protocol.md`〈daemon 執行的對話〉。
- 卡片留在聊天（`protocol.md` 已決定 2）：daemon 只送 `view: chat`，桌面切到終端機窗格不再交出。窗格上方加一條「Claude 在聊天裡等你回答」與［回到聊天］［在終端機回答］，後者是 `Answer{Terminal}` → bridge `answer` 的 `terminal`、卡片變 `InTerminal`。沒有檢視者時卡片照等（外掛沒有期限）。
- 子對話的請求（`app_request`、`permission` 的 session 種類）：2026-12-05 起由服務自己的子對話規則（`chat/sub_sessions/`）回答，開始的請求是對話裡一般的卡（`remote.md`〈子對話（P3）〉）；不再經桌面串流的 `appRequest` 交給桌面。

**`/clear` 與 session id。** `Effects.successor` 出現時執行者換成接班者；服務的 `by_chat` 表加上接班者的 `ChatRef`（命名前以 alias 收舊 id 的指令），舊的留成已結束、可讀，沒有檢視者 10 分鐘後丟掉。舊 log 以 `Cleared{next}` 結束，桌面串流送 `followed{chat}` 後在同一條串流接著送接班者的快照，登記不中斷。`conversation.json` 記下整條 id 鏈。

**列表與歷史。**
- `chat.list`：`live` 取自每個執行者（`ChatStatus` → `state` `need` `isUnseen`，標題、專案、worktree，`parent` 由 `chat.start` 帶入；分岔命名前不列）；舊方式的對話只有 `turns.rs` 知道的工作中與等回答，`need` 留空。`recent` 用 `cm_conversations::history::list`，`ListSource` 取自 `conversations.index` 的資料夾與規則，只在 Linux 的照 `LinuxOnly` 列出並標 `isLinuxOnly`。`chat.listChanged` 遇到需要你、或 `isUnseen` 變回沒有（新的一輪開始、有人看了）立刻送，其他每段每秒最多一則。
- `chat.items` 先給引擎記憶體的項目（游標 `o<order>`），到頭後依引擎的 `history_boundary()` 接著讀紀錄：`Before{reference}` 從那則人說的話在 `History` 的位置往前分頁（游標前綴 `h`，`chat/paging.rs`），`Latest`（續接的對話一開始）以紀錄的最後一頁當 `earlier`，`None`（記憶體就是全部）不接。放掉全文後的 `itemText` 改讀紀錄（〈放掉的全文〉）。沒開著的對話 `open` 回 `isLive: false` 的快照（`History::page` 的最新一頁），`itemText`、`image` 也走 `History`。只在 Linux 的（沒有同步，或檢視沒掛上）見下一點。
- **紀錄只在 Linux 時（2026-12-23，0.1.68）**：`chat.items`、`chat.itemText`、`chat.image` 與沒開著的對話的 `open` 都到帳號的 Linux 裡讀（`chat/linux_record.rs`、`cm_conversations::history` 的 `far.rs`），前後兩種地方的讀法、id、游標相同。服務在 Linux 執行一支唯讀的小程式（`far.py`），一次要一段：先要最後 4 MiB，頁面或項目需要更早的才往前要，一段最多 16 MiB，一段對話最多讀回最近 128 MiB，再早的照「讀不完整」的說明列出。讀回的段落放在沒有檔名的暫存檔，5 分鐘沒用就丟；不是所要的那一段一律不收。要它後來新增的部分時，連已有的最後 256 位元組一起要來比對：Claude Code 會收回最後幾行再接著寫，對不上就從最新一段重讀。同一段對話的讀取一個一個來（一頁的圖片會同時要），後面的用前一個讀好的，最多等 5 秒。這台電腦上可能留著以前檢視掛上時的舊副本，它停在檢視拿掉的那一刻，所以從不拿來代替。帳號沒開回 `instance_not_running`，Linux 沒有回應、帳號自己的對話還在搬到這台電腦時回 `guest_unreachable`，沒有這份紀錄回 `not_found`（`what: conversation`）。
- 這台電腦上超過 64 MiB 的紀錄也是先讀最後 64 MiB，翻到更早才往前讀，最多 256 MiB。
- 和 Codex 的對話沒有這種紀錄，讀的是官方的歷史或 daemon 自己留的那一份（`docs/codex.md`〈以前說的話〉）。游標同樣是 `hn` 與 `hb.<項目>`，沒有 `h1.…`；一段是哪一家由 `chat/provider.rs` 的 `whose` 判斷。
- 分岔在有人說第一句話之前沒有自己的紀錄（Claude Code 那時才寫），過去先從它的來源那一份讀（`RunnerStatus.origin`）。有了自己的紀錄以後，先前從來源那一份給出的游標照樣能用。
- 壓縮（`compact_boundary`）那一列有時指向一則沒有寫進紀錄的訊息：接續的線從它前面最後一則訊息往前走，不在那裡斷掉（`history/branch.rs`）。
- 接著讀紀錄的游標也跟著快照走：開啟、重建後的快照，以及分岔命名後 `followed` 接著的快照（2026-11-23 起，之前分岔的過去讀不到）都帶它。有過去就給游標，不管紀錄現在讀不讀得到（2026-12-23 起；之前讀不到時不給，檢視者以為是新對話）：讀不到由那一頁的錯誤說。同一個原因只在日誌記一行（帳號、代碼，不含路徑與內容）。
- **檢視者的責任（2026-11-23）**：續接、分岔、重建的對話，執行者的記憶體從那一刻開始，快照裡沒有任何人說的話，過去全在 `earlier` 那一頁。快照裡沒有人說的話、又有 `earlier` 時，檢視者立刻讀那一頁，等待時顯示「正在讀取對話」而不是新對話的開場頁；讀不到時照實說原因，給「再試」與「到終端機看」，並且自己再試（2026-12-23 起，電腦版 `viewer/pastRetry.ts`、`history/PastUnread.tsx`）。快照已有人說的話時，更早的照舊等人往上捲。舊引擎接續時以 `read_session` 一次讀回全部過去，這是新引擎對應的做法。電腦版（`viewer/chatViewer.ts` 的 `withPast`）照這樣做；手機要跟上（`remote.md`〈手機的檢視〉）。
- 紀錄的項目以檔案位置當 `order`（位移 × 1024），和記憶體的 `order`（事件序號）不能比：讀回的較早一頁一律排在已有的全部之前，同一頁裡照它自己的 `order`；之後的事件照記憶體的 `order` 接在後面。電腦版以每個項目的 `place` 排（`viewerItems.ts`），手機核心本來就這樣排（`places`）。
- Claude Code 自己寫的回覆不算 Claude 的回答：`isApiErrorMessage`，以及 `message.model` 是 `<synthetic>` 的（接續一段最後一句是人說的工作階段時，Claude Code 補上一則「No response requested.」）。兩份讀法（`cm_conversations::history::record`、guest 的 `history.py`）都不列出它們；只看標記，不比對文字。不改寫成「在這裡中斷後接續」的說明：Claude Code 何時補這一則只能從紀錄推測（看起來是最後一則紀錄是 `user` 型別時），而 `/model` 這類本機指令的輸出在紀錄裡也是 `user`，沒有中斷也可能補上，當成中斷的證據會說錯。
- **Claude 做事時人說的話也從紀錄讀回（2026-12-24）**：當場併進這一輪的話，Claude Code 寫成 `attachment` 紀錄（`attachment.type` 是 `queued_command`、`commandMode` 是 `prompt`，字與圖片在 `prompt`），不是 `user` 紀錄；之前兩份讀法都略過，重新開啟後那句話就不見了。現在是那個人說的一列，在 Claude 讀到它的地方，圖片也在。`origin` 寫明是人（`human`，或 App 代送的 `plugin` 加 `asUser`）才算，沒有寫的舊紀錄照舊略過；哪些字不算人說的，和 `user` 紀錄同一套（`prompt.rs`）。它不開一輪：不帶 `ref`（不能編輯後重送、也不能從它分岔，和當場看到的一樣），不當標題，倒轉掉的那一段裡的不列。
- **背景任務的結局也從紀錄讀回（2026-12-23）**：Claude 閒著時 Claude Code 用一則 `user` 紀錄告訴它，還在做事時寫成 `attachment` 紀錄（全文在 `attachment.prompt`）。兩種都讀，都要 `origin.kind` 是 `task-notification` 才算；沒有寫是誰說的舊紀錄照舊略過。轉到背景的 MCP 呼叫（`host/run`）結局只寫任務編號，用那次呼叫的結果裡「was moved to the background as task …」一句對回是哪一次呼叫（`record.rs` 的 `moved_to`），對不上的不列。這種結局的 `status` 不管結果都是 `completed`：`host/run` 看結果開頭的 `exit code N`、`killed by signal`、`timed out after`（`cm-chat` 的 `how_it_left`；代碼 1 還要看那條指令最後在做什麼，`left_with_one`），看不到就算結束了、不知道成敗（`TaskEnd::Unknown`）：不另起一列，那次呼叫自己那一列寫「已結束」；`host/job_start` 只是開始跑，不列，但把「started job …」還給那次呼叫。最後一則訊息之後才到的也列出；接在倒轉掉的那一段後面的不列。guest 的 `history.py` 也讀這兩種、照同一句話對回呼叫（2026-12-24 起），但只把結局與結果交給那次呼叫，不另列。

**放掉的全文。** 引擎放掉全文有兩種時候：沒有檢視者、超過 24 MiB 的對話由服務叫 `drop_full_texts()`；任何對話的全文合計超過 8 MiB 時，最舊的先放掉。之後的 `chat.itemText` 改讀 Claude Code 的紀錄，內容與分頁都和放掉前相同：
- 人說的話以 `ref` 找 `u-<ref>`，工具呼叫以呼叫 id 找 `c-<call>`（照 `History::item_text` 的讀法）。
- Claude 的回覆與思考在 bridge 的事件裡沒有紀錄的 id（外掛的 `turn.step` 片段只有輪與區塊的編號，紀錄的 uuid 要等 CLI 寫進檔案才有），所以引擎放掉時留下一份指紋（`cm_chat::conversation::TextPrint`，約 100 位元組，算在項目的固定額度裡）：保留下來的位元組數，以及用這段對話自己的隨機金鑰算的雜湊。讀回時（`History::let_go_text`）只看長度不小於它的 assistant 紀錄，從那一輪之前那則人說的話（引擎記得的 `ref`）往後找，再從最新往回，一次只讀一筆、一次最多讀 64 MiB；把同種區塊（`text`／`thinking`）的文字照引擎的上限截短（回覆 2 MiB、思考 64 KiB），長度與雜湊都一樣才算，分頁照記憶體的方式（`text_page`）。找到的位置跟著紀錄的索引記住（每份最多 64 個），之後的分頁只讀那一筆再比對一次。
- 外掛與 bridge 不必多帶資訊，舊版外掛一樣能讀回。分岔、`/clear` 前後各讀自己那份紀錄（`chat` 決定是哪一份）；續接的對話接著寫同一份紀錄。daemon 重新啟動後記憶體與它給的 id 都沒了：舊 id 回 `not_found`（`what: item`），同一則改以紀錄自己的 id（`a-<uuid>-<n>`）照 `History::item_text` 讀（`history.py` 的讀法：最多 200,000 字、去掉控制字元，所以超過的回覆比引擎當初給的短）；［繼續］之後新放掉的照上面讀回。
- 紀錄裡沒有逐字相同的那一段時回 `not_found`（`what: text`、`reason: notInRecord`），和不存在的項目（`what: item`）分得開。可能的原因：紀錄還沒寫到（之後再讀就有）、事件掉過（`gap`、bridge 丟掉超過 1 MiB 的行）、CLI 寫進紀錄的和串流的不同、在讀取範圍之外。紀錄只在帳號的 Linux 裡時到那裡讀，讀不到的代碼照前面的規則。
- 讀紀錄用的索引最多留 4 份、合計 32 MiB，5 分鐘沒用就丟（`chat/history.rs`）；比 32 MiB 大的用完不留。帳號的紀錄改到另一邊（這台電腦或 Linux）之後，留著的那一份不再用。

**daemon 重新啟動。**

| 東西 | 去向 |
|---|---|
| `claude`、bridge、引擎的 log 與 `epoch`、串流中的文字、未答的卡片、桌面專用狀態 | 遺失（VM 停了）；檢視者以新 `epoch` 拿快照，分頁照 `hosting.md` 已決定 1 顯示［繼續］ |
| 橋接行紀錄（`run/chats/`） | daemon 啟動時清空，重啟後用不到。同一個 daemon 裡執行者當掉時**不**以它重播（引擎沒有接手半途 log 的入口），改走下面〈執行者當掉後的重建〉：程式重開、`--resume`，和［繼續］同一條路 |
| `<資料>/chats/<host>/conversation.json`（新，daemon 擁有，原子替換，佇列或狀態一變就寫） | id 鏈、啟動選擇（模式、模型、強度、worktree、分岔來源、`parent`；worktree 由 Claude Code 取名時，得知後記下名稱與路徑 `madeWorktree`，還沒說過話就再開時，還在就開同一個，已移除（`.git` 檔被 git 防護收走的也算）或 2 秒內看不出來就照最初的選擇另建）、上次所知的模式與模型（`last`，2026-11-22：手機接續時用；［繼續］的模式照舊用啟動選擇，模型在啟動時有指定的，用之後最後選的那個，在 App 裡或自己在終端機裡選的都算，Claude Code 自己換的不算，2026-12-23）、佇列（文字與圖片 id，圖片在 host 的 `images/`；正在送進終端機、還沒按 Enter 的那一則排在最前面，2026-12-23；標著沒送出的那一則記 `isHeld`，接回後照樣等人再送一次，不自己走；已按 Enter、還沒寫進 Claude Code 紀錄的也在，同樣記 `isHeld`）、因額度用完而留著佇列時的 `limit`（哪個視窗、何時恢復，2026-12-23）、從佇列收回的訊息的 `key` 與時間（`withdrawn`，只留一小時內的，2026-12-23）、`isUnseen`、`isTurnUnfinished`（最後一輪沒有做完：寫下時還在跑，或底下的程式在它跑到一半時沒了、之後還沒開始下一輪；是的時候才寫，2026-12-23）、標題、`endedBy`、`isBlank`（新對話，從沒送過話，也沒有訊息在排隊；是的時候才寫，`chatHost.list` 據此說 `ChatHost.isBlank`）。［繼續］在新的 host 以 `chat.start {resume}` 開：daemon 找同帳號已結束的 host 裡最新一份記著那段 session 的 `conversation.json`（`chat/resume.rs`），照它 `--resume`，佇列連圖片搬到新 host，先以引擎的 `take_up_withdrawn` 交回收回過的 `key`，再以 `restore(now, waiting, limit, is_unseen)` 把佇列與沒看過的結尾交回，舊 host 之後不再有佇列，也不再記著沒做完的那一輪；這次 `chat.start` 帶的模式、模型、強度、尺寸、`parent` 優先。分岔在 `hello` 前 id 鏈是空的，［繼續］照原樣再分岔一次；說過話之後才 `--resume` 它自己的 id |
| `<資料>/chats/<host>/record.json` 的 `engine`、`chat` | 執行者接手 host 時與改名時寫入；重新啟動後讀回，分頁照原路放回（新方式的分頁讀 v2 紀錄） |
| Claude Code 的紀錄 | 時間線：快照與 `earlier` 都從它讀 |

**執行者當掉後的重建**（`chat/supervisor.rs`、`chat/recovery.rs`、`chat/runner/breakage.rs`、`chat/answered.rs`，2026-11-21）。daemon 還活著、但一段對話底下的東西意外結束時，由服務自己重建那一段，使用者與手機不必做任何事，其他對話不受影響。
- **算意外的**：執行者工作 panic；執行者工作自己結束、卻沒有人放掉它；bridge 結束而沒有人要它結束；`claude` 以失敗結束（訊號或非 0），而不是換模式的重開。另外，重建出來的那一段在 `hello` 前開不起 bridge 或 `claude`，也算（`startFailed`）。
- **不算、照舊結束的**：對話已經結束、帳號正在停、host 正在結束或已移除（閒置、`chatHost.end`）、對話交給帳號的 Claude Desktop（正在等著重建的也當場結束，不等到點）、`claude` 以 0 結束（使用者自己離開）、視窗送 `close` 結束它（下面的〈關分頁〉）、第一次開始時在 `hello` 之前就失敗（照 §5 的開始失敗），以及引擎自己判定的失敗（bridge 回 `failed`、等不到 `ready`、CLI 版本不支援）：這些照舊送出 `ended`，桌面照舊退回終端機。
- **等著重建時帳號停了**（2026-12-24）：重建從不把帳號叫起來。輪到它開 bridge 時先看帳號是不是在執行；正在停、已經停了、搬移中或壞了，這段對話就和同一個帳號裡的其他對話一樣結束（`instance_stopping`；daemon 自己要停的算 `daemon_restarted`，App 更新後照舊自己接回去），`ChatHost.recovery` 一併拿掉，等著下一個 `claude` 的終端機視窗也聽到原因。bridge 已經在開、因為帳號停下而沒跑起來的也一樣。人按［繼續］或再打開這段對話時照舊會開帳號，佇列照樣帶回。
- **怎麼重建**：`RunnerHandle` 背後是一個監督工作，一次一個執行者。意外時執行者不把事實交給引擎（交了就會 `ended`），先以 `HostHold` 留住 host（沒有角色在跑也不結束、不算閒置），再停掉剩下的程式、等它們結束（最多 10 秒）；監督讀 host 自己的 `conversation.json`，以 `resume_config()` 開下一個執行者（和［繼續］同一條路：`--resume` 自己的 session、佇列連圖片、`isUnseen`、id 鏈；圖片本來就在同一個 host），模式、最後選的模型（在 App 或終端機裡）與強度用當時正在用的；完整訪問權限不自動恢復，改回預設模式。還沒說過話的分岔沿用原來的代用名再分岔一次。新的執行者以 `adopt_again` 接回 host、清掉舊 bridge 留下的忙碌狀態，延遲到點才開 bridge；bridge 跑起來才放掉 hold。狀態（`RunnerStatus`）是同一份，每個執行者輪流寫。
- **檢視者看到的**：串流不斷（直接續上）：舊執行者的事件廣播一關，每位檢視者的 feed 就向下一個執行者重開，送新 `epoch` 的快照（`opened`，接著讀紀錄的 `earlier`），舊執行者留下、給桌面的子對話請求一律以 `isWithdrawn` 收回；重建中的呼叫等新的執行者，只讀的呼叫在新的執行者上重問。桌面另從 `ChatHost.recovery` 看到 `rebuilding`（原因、第幾次），新 `claude` 說 `hello` 就拿掉；對話檢視在輸入框上方以一列不擋操作的說明顯示，`stopped` 時底部狀態列說明原因並給［繼續］（`docs/ux/screens.md`〈終端機〉）。手機目前只看得到串流換成新的快照（見待決定 6）。
- **不會掉、也不會重做**：排隊的訊息與圖片（含正在送進終端機、還沒按 Enter 的那一則）、未讀照 `conversation.json` 回來；已按 Enter、Claude Code 還沒寫進紀錄的那一則（人自己的 `UserPromptSubmit` hook 可能先跑好幾秒）也回到佇列第一則，但標成沒送出、等人再送，自己再送可能送兩遍（2026-12-23）；斷的時候有一輪在跑，新的執行者一開始就先加一則 `turn_interrupted`，說那一輪沒有做完，人按［繼續］或手機接續的也一樣（照 `isTurnUnfinished`），下一輪開始以前每次接回都說；人停下的（停下來交給桌面版的也是）、人自己離開時還在跑的不算，目標裡的對話不加，它們自己會接著做（2026-12-23）；等待中的卡片隨舊的 `claude` 作廢（新的快照裡沒有，Claude Code 續接後不會再問）。舊執行者答過的 `key`，重送時回當時的結果、不交給新的引擎；從佇列收回過的，重建或［繼續］後照樣認得，`chat.sendState` 回 `withdrawn`，不說成送到了（2026-12-23）；送出後執行者還沒回答就沒了的 `key`，重送時回和第一次一樣的「已結束」，不做第二次。
- **放掉的全文跟著走**（`chat/earlier_texts.rs`）：因為意外而停下、要被重建的執行者，結束前先把引擎還留著的全文也放掉（`drop_full_texts`，串流中的那段除外），再把每則 Claude 的回覆與思考的項目（去掉文字）和指紋（`LetGo`：長度、雜湊、它之前那則人說的話的 `ref`）交給監督；之後的 `chat.item`／`chat.itemText` 在新的執行者找不到那個 id 時改用它們，照〈放掉的全文〉讀紀錄，內容與分頁和重建前相同，手機照樣讀不到思考。新執行者給出同一個 id 時以新的為準。最多留 2,000 則（`KEPT_ITEMS`），同一個 id 留最新的。執行者 panic 的那次沒有東西交出來：那一代的舊 id 回 `not_found`（`what: item`），和 daemon 重新啟動後一樣，新快照裡同一則改用紀錄自己的 id。
- **退避與上限**：同一段對話 10 分鐘內第 1、2、3 次重建前各等 1、5、25 秒；第 4 次就停：bridge／`claude` 意外結束的那次照舊交給引擎（`ended`）並停掉其餘程式，執行者 panic 的那次改開一個什麼都不開、立刻以 `failed` 結束的執行者（對話照樣可讀、佇列照存）；兩者 `ChatHost.recovery` 都是 `stopped`，host 在程式結束後結束，桌面的終端機窗格照「已中斷」給［繼續］，接著的 `chat.start {resume}` 帶回佇列。已結束、只剩可讀的對話不再擋［繼續］（以前會回 `conversation_in_use` 直到 10 分鐘沒人看）。`max_rebuilds` 設 0 等於關掉重建，行為和以前一樣。
- **日誌**：每次重建、放棄都記 `warn`（host、原因、第幾次、延遲），執行者 panic 記 `error`；不記對話內容。
- **整體保護**：panic 只影響那段對話的工作；共用表與 host 的鎖都以 `into_inner` 讀中毒的鎖，每段對話的列表監看在任何結束方式下都把它從表上拿掉（`Drop`），事件廣播在執行者結束時關閉、由 feed 重開，不影響其他對話。

**一段對話一個程序**（2026-11-22）。同一段對話（帳號＋session id）任何時候只有一個 `claude` 在跑；電腦的分頁、列表與手機都是它的檢視者，不論它是手機開的、電腦分頁開的，還是分頁關掉後交還給背景服務的。
- **daemon 兩邊把關**（`chat/claims.rs`）：App 引擎的 `terminal.attach`（有 `host` 或沒有）命令列以 `--resume <id>`（不帶 `--fork-session`）或 `--session-id <id>` 接上執行者正在跑的對話（還沒結束、host 還在；重建中也算）時，回 `conversation_in_use`（`place: daemon`），什麼都不啟動。`chat.start {resume}` 在 App 引擎的 `claude` 正跑同一段時回 `conversation_in_use`（`place: app`）：App 引擎那段在 bridge 說 `hello` 之前，以它啟動時的參數記在 host（`HostState::launched`），之後以外掛說的為準。兩邊都在 `chat.start` 一路持有的那把鎖下檢查並登記，兩個同時開始的不會都過。桌面版是不是開著這段對話要問帳號的 Linux，慢的要等上幾秒，而所有帳號的開始都等同一把鎖，所以在拿鎖以前先問；拿到鎖以後，只有等鎖的這段時間又有對話交給桌面版、或剛交完，或「沒有人開著」的答案已經超過 3 秒，才再問一次（`owners.rs` 的 `ahead`、`still`；手機接續也一樣）。帳號的磁碟能不能用也在拿鎖以前問，而且排在這之前：休眠中的磁碟最多等 3 秒，排在後面的話，等完那個答案就過期了，又得在鎖裡再問一次。手機接續的對話要算在另一個帳號時，放開鎖才問那個帳號的磁碟，問完全部重看一次；每個帳號只問一次。分岔是另一段對話，兩邊都不擋。對話交給帳號的 Claude Desktop 時（`conversations.continueInDesktop`，`docs/claude-desktop.md`〈在桌面版繼續〉）也在這把鎖下登記，直到 Claude Desktop 說沒接，或它自己的 Claude Code 在 Linux 裡登記為止（最多 15 秒），兩邊接續它都回 `conversation_in_use`（`place: desktop`）；手機送訊息來接續時一樣。`chat.start {resume}` 最後還查帳號的 Claude Desktop 是不是開著這段（`chat/owners.rs`）：開著，或 1.5 秒內問不出來（另帶 `unsure: true`），回 `conversation_in_use`（`place: openInDesktop`，`instance` 是那個帳號），使用者選了在這裡也繼續（`resume.takeOver`）才開。終端機裡的 `claude` 不在這裡擋，照舊由 App 的詢問決定。只問 Claude Desktop 在執行、而且看得到這段對話的帳號（自己的，以及共用了對話所在資料夾的），而且同時問：反應慢的帳號不會讓它看不到的對話也算成使用中。手機打開或接續舊對話時也一樣只問看得到的，但終端機裡的 `claude` 也算，並多問 App 引擎分頁還沒說自己跑哪一段的帳號。
- **App 的入口**（`claudeChat/chatStart.ts`、`viewer/daemonJoin.ts`）：列表點選／Return／選單「接續對話」、「在這裡也繼續」、歷史的「繼續這段對話」、worktree 的「接回對話」、協作通知，以及分頁的［繼續］［重試］，最後都經 `startTab`／`restartTab`。要接續的 session 有 daemon 的執行者在跑（`chatHost.list` 裡 `engine: daemon`、`live`、`chat` 相符、`claude` 在跑或重建中、同一個帳號）時，分頁直接接上那個 host：寫入自己的 `record`、以 `chat.watch` 看同一段對話、終端機窗格以 `chatHost.attach {role: terminal}` 接上同一個 `claude`；不建新 host、不送 `chat.start`、不跑 bridge，引擎開關開著關著都一樣。這個視窗已有分頁接著它時，切到那個分頁並收掉新開的。`conversations.inUse` 會因執行者的 `claude` 而說它開在帳號的 Linux 裡，所以這時不問它開在哪裡（`useContinueSession.ts` 的 `findOpenPlaces`）。`chat.start` 回 `conversation_in_use` 時一律不退回 App 引擎：找得到執行者就接上，否則分頁停在「無法開啟這個分頁」（「這段對話還開著」）並可［重試］；`place: openInDesktop` 時直接問要分岔還是在這裡也繼續（`continueInDesktop/useTakeBack.ts`），帶 `unsure` 時說還不能確定，不說它開著。「在這裡也繼續」只對那一次開始算數，不寫進分頁的 `record`，重試時再問。
- **手機開的對話**：host 的 `record` 是 `{"madeFor": "phone"}`。分頁接上時寫成 App 的 `record`，另加 `"origin": "phone"`，之後就是一般的分頁（重新開 App 照常放回）。關分頁時它的 `claude` 還在跑，`record` 改回 `{"madeFor": "phone"}`（交還給背景服務，`terminal/phoneHandBack.ts`），對話繼續，手機照常用；通知「對話仍在手機上進行」附［結束對話］（`chatHost.end`）。`claude` 已結束的照一般關分頁。電腦分頁開的對話關分頁照舊結束（見待決定 9）。
- **列表**：沒有分頁、由 daemon 跑著的對話，以 `chatHost.list` 加 `chat.list` 的 `live`（`chat.listChanged` 跟上）顯示為執行中與分頁的記號（等你回答、進行中、完成未看；都沒有、而 `chat.runningTasks` 說還有背景任務在跑時是在等背景任務；要到終端機處理時讀作「在電腦的終端機等你」），手機開的另有手機徽章（`sidebar/useBackgroundRuns.ts`）。
- **關分頁（2026-12-01）**：分頁的終端機只是檢視者，關分頁時送 `detach`，`claude` 隨 `chatHost.end` 結束；手機開的對話交還給手機時它一路沒停過（以前送 `close` 會先停掉 `claude`，再被當成中斷重建）。只有要移除或放開 worktree 時送 `close`：移除要等 `claude` 結束，所以 daemon 記下這是使用者自己結束的（`chat_host/engine.rs` `close_claude`），不重建、以 `exited` 結束這段對話，橋接留著回答 `worktree_remove`／`worktree_release`，答完 App 才 `chatHost.end`（record 先寫 `isClosing`，中途重開 App 不會把分頁放回來）。測試：`tests/chat_runner/recovery_served.rs` `a_claude_its_window_closed_…`、`terminal/heldTerminal.test.ts`、`terminal/hostEnd.test.ts`。
- **留在 worktree 上的鎖**：`claude --worktree`，以及在自己 worktree 裡工作的子代理，會給 worktree 上鎖（理由以 `(pid … start …)` 結尾），被掛斷時不會自己拿掉，清單就一直寫「使用中」、移除不了。分頁關閉時由 App 以 `worktree_release` 拿掉；沒有分頁來問的（手機結束、通知的［結束對話］、閒置太久、當掉以後收掉）由橋接在通道關上時自己拿（`worktrees.py` `release_left_worktrees`）：先讀 git 的 `locked` 檔，有自己的 `claude` 的鎖才等它結束（最多約 11 秒）再拿掉。別人的鎖、還在跑的 `claude` 的鎖都不動；拿掉前再讀一次，鎖換了人就不動（`take_off_lock`）。沙箱關機或被強制停止時橋接跟著結束，鎖先留著，等這個帳號的沙箱再啟動以後，讀清單或移除之前自己拿掉（`take_off_earlier_lock`）：橋接聽到 `claude` 時，在帳號自己的家目錄留一個空檔案（`~/.cache/cm/claude-<開機編號>-<pid>-<start>-<儲存庫>`，不寫進共用資料夾），理由對得上以前某次開機的檔案、寫下的時間又早於這次開機的鎖才拿。對不上的（別的帳號、這台電腦自己的 Claude Code、沒有橋接的 `claude`）都不動，有程式站在裡面的等它空下來才拿。開機時間取 `btime` 與 `/proc` 本身時間中較早的：電腦睡過以後時鐘會往前撥，`btime` 跟著變晚。沒有鎖再提到的檔案隨後刪掉，最多留 256 個。測試：`test_worktree_removal.py`、`test_worktrees.py`、`test_bridge_seat.py`。
- **正在結束時手機接續**：不加入快要走的 `claude`，也不在它旁邊另起一個：先等它走完再接續，最多 8 秒（`take_up.rs`；`remote.md`〈手機接續已結束的對話〉）。
- **結束讓每位檢視者知道**：host 被移除（`chatHost.end`、刪帳號）時，執行者先讓引擎以 `ended {exited}` 結束這段對話再停，手機與其他檢視者立刻看到它結束，而不是停在最後的樣子（`runner/lifecycle.rs`）。
- 測試：`tests/chat_runner/one_claude_served.rs`（兩邊把關、分岔照開、另一邊結束後可接續）、`tests/remote_chats/joined.rs`（電腦接上手機開的對話：兩邊送訊息與回答、先答為準、同一個終端機、交還；只有終端機能回應的詢問；Claude Code 準備好之前的對話框）、`tests/remote_chats/together.rs`（電腦分頁開的對話：App 不在時手機照用、App 回來看得到、關分頁手機立刻看到結束）；前端 `viewer/daemonJoin.test.ts`、`history/openPlaces.test.ts`、`terminal/hostEnd.test.ts`、`sidebar/ConversationSidebar.test.tsx`。

**第 1 階段的 `record`。** 新方式的 host 由 daemon 接手 `waiting`（佇列）與 `seenSeq`（改成引擎的 `isUnseen` 與 `chat.seen`），`record` 改為 `v: 2`，只剩畫面狀態：分頁 id、順序、父子、窗格、草稿、卡片上還沒送出的選擇、`pendingRewind`、子對話待送的回報；不再需要 `rehydrate.ts` 的兩段重播。`ChatHost` 加 `engine: app|daemon` 與 `chat`。v1 的 host 第一次以新方式續接時，前端把 `waiting` 依序以 `Send` 交給 daemon（相片先以 `chatHost.image` 讀回再 `chat.addImage`）。

**畫面信任（resize 之後）。**
- 問題：vt100 不重排，CLI 收到 SIGWINCH 只重畫輸入框與頁尾，上面被截的歷史留著。`screen/tests/resize.rs` 顯示第一次 resize 之後連頁尾的 6 列都不再被信任，也就是之後切模式、讀對話框、等 `[Image #N]` 全會逾時。
- 緩解（C 包第一週做；還沒在真實 CLI 驗證）：
  1. `Screen::fresh_tail(rows)`：讀 `freshness.rs` 從 resize 起維護的副本的末端。副本在舊文字處是空白，解析器只看到 resize 之後畫的東西，錨在底部的頁尾、對話框、輸入框標記與選單都在其中。測試：全部磁帶加新錄的「resize 後切模式」「resize 後附圖」，凡 `fresh_tail` 給出答案都必須和 xterm 的 oracle 相同，並統計 CLI 重畫輸入框之後讀得到頁尾的檢查點比例（目標 100%）。
  2. 少 resize：只有顯示終端機窗格的桌面檢視者改 PTY 尺寸，聊天窗格不送；150 ms 去抖；畫面操作（等標記、切模式、切模型或強度與它們的確認、切快速模式）進行中先扣住，最多 3 秒。頁尾、Ultracode 一直在讀、對話框可能等人很久，這三種不扣。
  3. 仍讀不到就照今天的備援，不猜。Ctrl+L 這類整頁重畫會清掉使用者的終端機畫面，不採用。

**上限與記憶體。**
- 每段：log 4,096 則／4 MiB、項目 2,000 加所有待答卡片、全文 8 MiB、key 1,024、佇列 20（`cm-chat-proto` 的 `limits`、`engine/src/conversation/items.rs`）；即時畫面最大 400×200、捲動區 200 列，約 7.7 MiB（120×40 約 1 MiB），信任副本另計。host 最多 32 個；已結束的對話沒有檢視者 10 分鐘就丟。B 包加 `approx_bytes()`，E 包以 32 段滿載量測，一段超過 24 MiB 時先丟沒有檢視者的對話的全文（`itemText` 改讀紀錄，見〈放掉的全文〉；讀紀錄的索引另有 4 份、32 MiB 的上限）。
- `chat.ask` 每段同時 4 個、逾時 30 秒（移除 worktree 180 秒，Windows 大型儲存庫見 B14）；沒有請求 id 的 `read_mcp`、`read_task_output` 由執行者把接著來的 `mcp`、同一個 task 的 `task_output` 事件交給發問者（檔案已經不在、讀不到時外掛一樣回，`text` 是空的、帶 `isUnreadable: true`，所以馬上放開名額，不必等到逾時），`notes_member` 沒有回答、不等；`chat.addImage` 用 `protocol.md` 的上限，id 10 分鐘、用一次。log 一律不記內容。

**daemon 自己跑的對話（駕駛員與成員，`docs/crew.md`）。**
- daemon 自己開始的第四種對話（`chat/team_chats.rs`）：`start_for_team` 在駕駛員帳號建一個專用 host（`chat_host/team_owned.rs`），以 `RunnerConfig.owned` 開執行者（2026-12-02 起駕駛員與協作成員共用：`start_owned(OwnedStart)`，成員的 `record` 另有 `task`，見 `docs/crew.md`〈執行〉）；不經 `chat.start`，不看新版引擎的開關（協作頁只能走 daemon 的引擎）。結束時 `end_for_team` 關掉執行者、移除 host；daemon 啟動時移除上一次留下的這種 host。
- `RunnerConfig.owned`（`OwnedLaunch`，只在記憶體，不進 `conversation.json`，重建時沿用）：`--append-system-prompt` 放駕駛員說明；駕駛員的伺服器 id（`builtin:crew/lead/<目標>/<token>`）經 `RoleSpec.server`（`OwnServer::Lead`）→ `SessionRequest.lead_tools` 進這段工作階段自己的 MCP 設定。成員是 `OwnServer::Member`（`builtin:task/<task>/<token>`）→ `SessionRequest.task_tools`，另帶 `env`（git 身分）；成員不重建（`max_rebuilds` 0，結束由協作決定）。`OwnedLaunch`、`OwnServer` 的 `Debug` 不印內容。在 `hello` 前結束的 `claude` 把終端機最後的畫面放進 `RunnerStatus.last_words`（組織不允許這個版本之類）。
- daemon 自己送的訊息（第一則、換駕駛員、`[Crew update]`）以 `Viewer::daemon()`（只有 `queue`、`images` 能力，不能送斜線指令）的 `Send{when: queue}` 進去，和人打的字同一條路。`tell_as_daemon`（引擎的 `Input::NextStep`，合約不變）則是給下一步的：回合中也立刻填進終端機的框再按 Enter，由 CLI 自己排隊、在下一步讀；排在等回合結束的訊息前面，不和它們併成一則；框裡有草稿就每 5 秒再試，對話框或卡片佔著時等它離開。`interrupt_as_daemon` 停下這一回合。
- 這種 host 不出現在 `chatHost.list`，也不送 `chatHost.changed`／`chatHost.removed`；它的 session 與協作任務的 session 記在 `ChatService.hidden`（`chat/hidden.rs`，由 `crate::crew` 維護），`chat.list`（live 與 recent）、`chat.listChanged`、`chat.runningTasks`／`chat.tasks`、手機的清單與推播（`ChatService::tell` 不送）、`conversations.index`、`conversations.origins` 都略過；`chat.watch`、`chat.command` 照常。
- 測試：`tests/crew_leads.rs`（劇本式執行者）；劇本式的對話多了 `lead_server()`、`typed()`，`ScriptedRunners::find(chat)`。劇本式執行者開始時和 daemon 的執行者一樣接下 host（`host.adopt`，重建時 `adopt_again`；fork 取得自己的 session、`/clear` 接續時 `rename_chat`），所以 fake 建置與手機的 hold 上 host 的 `chat` 有值，手機開的對話在列表標得出 `origin: phone`（2026-12-04，之前一直是 null；整合測試 `remote_chats/list.rs` 的 `a_conversation_a_phone_starts_from_the_list_is_the_phones_in_it`）。帳號從執行中停下（停止、閒置停止、失敗）時，劇本式的對話也和 host 一起結束，host 記為 `endedBy: instance_stopping`，和 daemon 的執行者的程式隨 Linux 結束時一樣；它們不在 Linux 裡跑任何程式，所以之前帳號停了仍停在「等你核准」，手機的 hold 在已停止的帳號旁還寫「1 段在等你」（2026-12-04；`testing.rs` 的 `follow_accounts`，整合測試 `a_conversation_waiting_when_its_account_stops_waits_no_more`）。真的 daemon 本來就這樣結束，電腦與手機都不再算等你。

## 3. 本機協定

型別在 `proto/chat.rs`、`proto/chat_desktop.rs`（新），引用 `cm-chat-proto`。每個方法都要加進 `proto/method.rs`、`shell/link/forward.rs` 與 `apps/desktop/src/ipc/methods.ts` 的 `PROTOCOL_METHODS`（`forward.rs` 的測試會比對），模擬 daemon 也要實作。★＝只收 `gui` 用戶端（避免意外，不是安全邊界）。新增的指令欄位只在 `capabilities` 有 `terminal` 時收，手機送不進來。

| 方法 | 參數 → 結果 |
|---|---|
| `chat.hello` | `ChatHello` → `ChatHelloReply`（2026-11-30 起不再帶開關的 `engine`） |
| `chat.list`、`chat.items`、`chat.itemText`、`chat.image` | `ChatListQuery`→`ChatListPage`、`ChatItemsQuery`→`ChatItemsPage`、`ItemTextQuery`→`ItemTextPage`、`ChatImageQuery`→`ChatImageChunk` |
| `chat.addImage` | `AddChatImage`，加可省略的 `upload` `offset` `total`（給第 3 階段分段）→ `ChatImageAdded` |
| `chat.start` | `StartChat`，加 `host`、`resume {session, isFork, takeOver?, unarchive?}`、`size`、`parent`，桌面的 `text` 可以空 → `ChatStarted`（加 `host`） |
| `chat.command`、`chat.seen` | `ChatCommand` → `ChatCommandResult`；`{chat}` → `()`（看過了） |
| `chat.desktop` ★ | `{chat}` → `ChatDesktop`：組織狀態、用量、context、MCP、計畫、斜線指令、建議、快速模式與輸出風格、Ultracode、背景任務、CLI 版本、桌面指令的結果、等待中權限卡的原始輸入、`isClearing`（引擎的 `chat_desktop()` 原樣送出，服務不另外組；`desktop_revision()` 變了才重送） |
| `chat.desktopCommand` ★ | `{chat, key, action}`，封閉列舉 `SetUltracode` `SetFast` `SetOutputStyle` `StopTask` `ReconnectMcp` `CloseMenu` `Refresh{usage\|context\|mcp\|commands\|modes}` `AnswerAppRequest` → `()`；前五種也進引擎（`Input::Desktop`）才知道在等誰的回答（`ReconnectMcp`：CLI 說要連的都連上了是 `done`、有沒連上的或外掛沒交給 CLI 是 `failed`、60 秒沒回先是 `unconfirmed`，之後回了就換成它說的；伺服器之後的狀態看 MCP 清單），`CloseMenu` 只由引擎做（判斷是 CLI 自己的選單才按 Esc，再重送被擋的訊息；卡片、提問、確認框、回合時 `busy`／`inTerminal`，沒有選單時 `not_found`） |
| `chat.ask` ★ | `{chat, question}` → bridge 的回答，經 `engine/src/wire` 檢查後以原形狀送回，`cc/worktree/worktreeProtocol.ts`、`cc/history/historyProtocol.ts` 照用：`list_files` `notes_folder` `notes_member` `read_mcp` `list_sessions` `read_session` `read_title` `read_image` `read_task_output` `copy_session` 與 worktree 6 種；取代 `cc/bridgeSession.ts:444-550` |
| `chat.sendState` ★ | `{chat, key}` → `{state, epoch}`：沒聽到回答的那個 `send` 後來怎樣（引擎的 `Conversation::send_state`；重建前的執行者收過的 key 也認得；說過「沒有及時開始」的那一則回 `unknown`，原樣再送會真的送出去，2026-12-23）。前端用在 `viewer/sendState.ts`、`viewer/unsureSend.ts` |
| `chat.subSessionModels`、`chat.switchSubSessions` ★ | `{chat}` → `{open, others}`；`{chat}` → `{sessions}`：模型選單的「子對話也用這個」（規則見 `remote.md`〈子對話（P3）〉）。前端用在 `models/useSubSessionModels.ts`、`models/subSessionSwitch.ts` |

- **串流** `chat.watch {chat, epoch?, after?, viewer: {window, place: tab|preview}}` ★：不經 `forward.rs`，`shell/streams/` 加一種、`cm-client` 加 `watch_chat`。daemon → 用戶端：`{"opened": ChatOpened}`，之後 `{"events": ChatEventBatch}`、`{"desktop": ChatDesktop}`（變了才送，每秒最多 4 次）、`{"appRequest": …}`、`{"followed": {chat}}`、`{"lagged": {next}}`（之後關閉）。一條串流＝一位檢視者：殼只有一條 daemon 連線，事件匯流排會送給所有視窗也沒有背壓，串流則隨視窗重新載入而結束、背壓同 `chatHost.attach`。`protocol.md` 的 `chat.open`／`chat.events`／`chat.close` 留給行程內介面與手機。
- **事件**：`chat.listChanged`（`ChatListChanged`）走既有的事件訂閱；`recent` 照舊看 `conversations.indexChanged`。
- **與 `chatHost.*` 並存**：兩種方式的分頁都用 `chatHost.create/update/end/list` 存與還原分頁，以 `chatHost.attach {role: terminal}` 顯示終端機窗格；只有舊方式用 `terminal.attach {host}` 開角色與 `chatHost.attach {role: bridge}`。0.1.56 舊方式刪除後 App 不再呼叫這兩個；daemon 端暫時留著（〈遷移與回退〉的「daemon 端保留的」）。`docs/protocol.md` 的方法表與〈串流連線〉由 A 包補上。

## 4. 前端

- 新的 `cc/viewer/`：`chatViewer.ts`（約 300 行：載入快照、依 `seq` 套用、`TextAppended` 只吃比手上新的、解不開的照樣推進、`hasLater`／`lagged` 以 `after` 重開、`earlier` 分頁）、`toChatState.ts`（約 250 行：合約狀態轉成今天的 `ChatState`，`ChatView`、`Composer`、`ChatTranscript` 與各卡片兩種方式都不用改）、`daemonChat.ts`（約 250 行：開分頁、串流生命週期、每個動作一個 key、`chat.ask`）、`engineSwitch.ts`（約 60 行）、`viewState.ts`（約 120 行：只屬畫面的 `phase` `pane` `hasDraft` 等）。`chatStore.ts` 的 `receive` 依 host 的 `engine` 走舊 reducer 或檢視者。
- 子對話、worktree、倒回、斜線指令與 @ 提及在過渡期間兩種方式都能用：它們只經一組同名函式（`ask`、`send`、`answerAppRequest`、`startTab`）呼叫，依分頁的 `engine` 分派到 `daemonChat.ts` 或 `bridgeSession.ts`，模組本身不必知道。
- **0.1.56（2026-11-30）**：舊方式刪除。`engineSwitch.ts`、`bridgeSession.ts`、`knownDifferences.ts` 與舊 reducer 都已刪除；`chatStore.ts` 只剩檢視者投影出的 `chats`，同名函式直接呼叫 `viewer/`。
- 實作（G 包，2026-11-21）：檔案在 `features/claudeChat/viewer/`（`chatViewer.ts`、`toChatState.ts`、`daemon*.ts`、`engineSwitch.ts`）與 `chatRoute.ts`、`chatStart.ts`，怎麼接上見 `docs/desktop.md`〈對話的檢視者〉。合約補上的欄位（`ref`、`cli`、`ChatDesktop.cards`／`outcomes`／`isClearing`、各種 `endedAt`、worktree 的 `base`／`defaultBranch`、`label`、`isSkipped` 等）都直接讀產生的型別；倒回與分岔、Edit 的對照圖、略過問題在新方式下照舊可用。和舊方式仍不同的地方逐條寫在 `viewer/knownDifferences.ts`。

| 模組（非測試行數） | 新方式下 |
|---|---|
| `protocol.ts` `wireValues.ts` `toolDetail.ts` `permission/suggestions.ts` `mcp/mcpProtocol.ts`（1,500） | 只給舊方式，隨它刪除；0.1.56 留下型別與檢查 `chat.ask` 回答的部分 |
| `chatModel.ts`（1,135） | 舊方式的 reducer；只屬畫面的部分移到 `viewer/viewState.ts`；0.1.56 起只剩型別 |
| `bridgeSession.ts` `guestFiles.ts` `relaunch.ts` `worktree/worktreeSession.ts`（1,140） | 由執行者、`launch.rs`、`guest.rs`、`worktree.rs` 取代；0.1.56 刪除，`worktreeSession.ts` 只留 daemon 路徑用的部分 |
| `composerSend.ts` `queue/waitingQueue.ts`（330） | `Send`（`queue`／`now`）；`WaitingList.tsx` 畫 `queue`，收回與刪除是 `Unqueue{isBackToBox}` |
| `modeControl.ts` `modeFooter.ts` `plan/planFollowUp.ts`（225） | `SetMode`、`Answer Plan{approve{then}}` |
| `modelSwitch.ts` `effortSwitch.ts` `terminalConfirm.ts`（223） | `SetModel`、`SetEffort`；`modelCatalog.ts` 留給標籤。`modelDialog.ts`（152）沒有接手的：清單由 daemon 給 |
| `ultracodeControl.ts` `sessionModes.ts` `useUltracode*`（350） | `chat.desktopCommand`；選單狀態讀 `chat.desktop` |
| `tasks/taskModel.ts` `tasks/taskStop.ts`（610） | `ChatDesktop` 的背景任務、`StopTask`；面板畫面留著 |
| `history/`（1,390） | 留著；列表與內容改成 `chat.list` 與沒開著的對話的 `chat.watch`；只在 Linux 的與 `copy_session` 仍經 `chat.ask`，`historyProtocol.ts` 照用 |
| `subSession/`（2,240） | 留著；請求來自串流的 `appRequest`，回答 `AnswerAppRequest`，開子對話 `chat.start{parent}`，轉送回報 `Send` |
| `worktree/` 其餘（3,300） | 留著；請求走 `chat.ask`，開啟 `chat.start{worktree}`；關分頁先 `chat.ask` 移除再 `chatHost.end` |
| `rewind/` `branch/`（690） | `copy_session` 走 `chat.ask`；`/rewind` 以斜線 `Send` 打進終端機；分岔是 `chat.start{resume, isFork}` |
| `mention/` `slashRoutes.ts` `draft/` `toolSummary.ts` `turnSummary.ts` `tabActivity.ts`（1,030） | 留著；檔案清單走 `chat.ask list_files`；分頁記號讀 `ChatStatus`、`isUnseen` 與還在跑的背景任務 |

- **模擬 daemon**（`mock/chat/`，新）：在既有的腳本 bridge（`mock/scripts/chatBridge.ts`）與模擬 CLI（`mock/scripts/claude.ts`）上實作 `chat.*` 與 `chat.watch`；引擎用 `crates/cm-chat-wasm`（新：`cm-chat` 與 `cm-chat-screen` 編成 WASM，JSON 進出，待決定 4），效果照執行者的表在 TS 裡做。開發用頁面加「新分頁走新方式（切換）」「模擬 daemon 重新啟動」「在列表預覽這段對話」「錄下這段對話」（給差分測試）。
  - **實際（2026-11-30）**：模擬 daemon 以 TS 寫在 `mock/chats/`（`tabChats.ts` 回答 `chat.*`，與駕駛員共用事件紀錄、串流與腳本化的 `claude`），沒有編 WASM；舊的腳本 bridge（`mock/scripts/chatBridge.ts` 與它的 `chat*` 腳本、`chatHarness.ts`）已刪。開發用頁面的對話腳本在 `features/dev/ChatScenarios.tsx`（例如「讓下一次切換完整訪問權限失敗」、接續時讀過去的快慢與失敗）。

## 5. 遷移與回退

**只剩 daemon 的引擎（2026-11-30，產品負責人決定）。** 「設定 › 進階」的「新版對話引擎（測試中）」開關、它的偏好 `chatEngine` 與第 1 階段的 App 引擎都已刪除：每個對話分頁（新對話、接續、分岔、worktree、完整訪問權限、子對話、協作頁的駕駛員）都由 daemon 執行，App 只是檢視者。
- **開始**：`chat.start` 一律帶分頁的 host。完整訪問權限以 `confirmDangerous: true` 開（選單已問過，分頁記著它的選擇）；worktree 以 `worktreeStart {name?, base?, setsBase?, isExisting?}` 開（沒有名稱時 CLI 取名、自選起點時帶 `base`），所以不再有「合約說不出來、改走舊方式」的開法。daemon 拒絕開始（host 用完、帳號停了、`invalid_request` 等）時，分頁停在「無法開啟這個分頁」並可［重試］，不會換到別的引擎。開始後引擎失敗，照舊退回終端機，終端機窗格上方給［重新開啟對話］：結束這個 host、在新的 host 以 `--resume` 接續同一段。
- **答應了才被拒絕**（2026-12-24）：`chat.start` 答應之後、bridge 還沒開就被拒絕的（沒有登入、要先更新、不准在這裡開的帳號複本、資料夾不見了或不再共用），對話照舊以 `failed` 結束，協作成員、外掛與手機開的看到的都和以前一樣。host 裡什麼都沒跑過，沒有東西會讓它結束，所以由執行者代 bridge 說出原因（`refuse_bridge`，和 Codex 走同一個入口），host 隨即結束：分頁馬上停在「無法開啟這個分頁」並寫著原因，［重試］或［繼續］開的是新的 host，還沒說過話的照原本的方式開，不會又接回死掉的那一個。以前 host 一直活著，分頁要空等三分鐘，也說不出原因。重建中的對話不走這裡（〈執行者當掉後的重建〉的 `startFailed`），跑過東西的 host 也不動。
- **舊的分頁**：0.1.56 之前以 App 引擎開的分頁，更新時隨 daemon 重新啟動而結束（更新一定停掉所有對話）。放回時讀它 v1 的 `record`：草稿、等著送出的訊息（連同圖片）放回輸入框，子對話待送的回報放回待送區，分頁顯示「已中斷」與［繼續］；［繼續］以分頁記著的 session（說過話之後就是它自己的那段）`chat.start {resume}`，在 daemon 的引擎上接續同一段，紀錄裡的過去照〈列表與歷史〉讀回。v1 `record` 只讀不寫：之後寫的一律是 v2。`ChatHost.engine` 的 `app` 只剩兩種意思：還沒有執行者接手的 host，或舊版開的 host。
- **偏好**：資料庫裡留著的 `chatEngine` 列讀的時候略過，下一次存偏好時刪掉；沒有其他影響。
- **伺服器的緊急關閉拿掉**：更新檢查的 `disabledFeatures` 不再讀（後端照送也無妨），`<資料>/server-features.json` 不再讀寫。理由：已經沒有舊引擎可以退回，「暫停」只會讓所有對話、手機遙控與協作的駕駛員一起停擺；出事時改以修正版加上「必須更新」（`cmb-server release require`）處理。手機協定裡的 `engineOff`／`enginePaused`（`CannotResume`、`chatStartBlocked`）保留在型別裡以免舊手機解不開，但電腦不再送出；同一版起手機以 `confirmDangerous` 開完整訪問權限的新對話也照合約接受（手機要有完整訪問權限的開關）。
- **daemon 端保留的**：第 1 階段保管分頁的入口（帶 `host` 的 `terminal.attach`、`chatHost.attach {role: bridge}`、`chat/claims.rs` 檢查 App 引擎的那一半、`chat_host/turns.rs`）仍在：它們和 daemon 引擎共用保管層，測試也靠它們驗保管層；App 已不再呼叫。

## 6. 測試

- **cm-chat-proto、cm-proto**：新欄位往返、指令仍 `deny_unknown_fields`、`ts_export` 含新型別、`method.rs` 的解碼表、`forward.rs` 比對方法清單。
- **cm-chat**：`Input::Desktop`、`screen_interest`、續接的 `earlier` 邊界、`approx_bytes`；`watch/` 以錄好的終端機磁帶（`screen/tests/fixtures/tapes` 加新錄的）驗證送出的 `Observation` 序列；`never_panics` 涵蓋新輸入；同一份錄音重播兩次事件完全相同。**cm-chat-screen**：`fresh_tail` 跑全部磁帶（〈畫面信任〉）。
- **cm-daemon 單元**：`Type` 只放行允許的形狀；`launch.rs` 的參數與 `init` 行對 TS 輸出（同一組輸入，Vitest 產生對照檔）；`guest.rs` 的清單對資料夾；`conversation.json` 原子寫入；跟行、跟位元組的落後與補讀；計時器用 `tokio::time::pause()`。
- **cm-daemon 整合**（`cargo test -p cm-daemon --features fake --test chat --test chat_runner`，同 `chat_host` 只在 Mac；`chat` 用劇本式的執行者，`chat_runner` 的 `*_served.rs` 從 `chat.start` 經真的執行者、劇本式的假 bridge 與假 `claude` 走完整條路）：假 runtime 跑劇本式的假 bridge（依收到的指令吐出錄好的行）與假 `claude`（印錄好的磁帶；Shift+Tab 換頁尾、Enter 開始一輪、貼上回顯）。驗：到 `hello` 的參數與打進 PTY 的位元組、事件連號、兩位檢視者先答為準、`after` 重開不漏不重、`/clear` 同串流接班、`lagged`、帳號停止、閒置規則算聊天檢視者、重啟後 `conversation.json` 的佇列、`chat.list` 的 live 與 recent、記憶體接紀錄的分頁、`addImage` → `SaveImage` → bridge `image`、`chatHost.end` 刪掉 `conversation.json`、32 段滿載的記憶體、50 MiB 輸出的 CPU、放掉的全文從紀錄逐字讀回（續接、分岔、`/clear` 兩邊、重新啟動後、紀錄沒有時的錯誤、1 MiB 回覆的耗時；`tests/chat/replies*.rs`）。重建（`recovery_served.rs`、`recovery_load.rs`；假程式以自己的 pid 結束自己，執行者以 `testing::break_chat` 弄壞）：執行者 panic、自己結束、bridge 被結束、`claude` 被結束各重建一次，串流沒有 `ended`、接著收到新 `epoch` 的快照，佇列與圖片回來、`hello` 後照順序各送一次，舊的 `key` 不重做；引擎回 `failed` 不重建；連續超過上限就 `stopped`、host 結束、［繼續］帶回佇列；另一段對話的事件照樣連號；32 段裡同時弄壞 8 段時其餘 24 段的回應時間與記憶體。Windows 跑單元測試與實機清單。
- **前端**（Vitest）：檢視者 reducer（重複、跳號、未知種類、快照、`after`）；~~同一份 fixture 經 `toChatState` 與舊 reducer 得到相同的 `ChatState`；`engineSwitch` 與開始失敗退回~~（0.1.56 隨舊方式刪除；開始失敗改測分頁停在「無法開啟」並可重試，舊分頁的 v1 `record` 改測放回與［繼續］）；`WaitingList` 吃 `queue`；子對話與 worktree 經分派函式。
- **差分測試**（`just chat-diff`；沒有做，0.1.56 舊方式刪除後也沒有對照的對象）：錄音 `*.chatrec.jsonl` 依時間記下橋接行、終端機輸出與尺寸、使用者動作（合約的 `ChatCommand`）。Rust 端 `cargo run -p cm-chat --example replay` 餵給引擎與 `watch/`、寫出事件；TS 端（`apps/desktop/src/test/chatDiff/`）把同一份錄音餵給舊邏輯（`applyBridgeMessage`、`composerSend` 等；`readTerminalTail` 改讀以 `@xterm/headless` 重播的同一份輸出；假時鐘），再把 Rust 的事件餵給新的檢視者 reducer。每個檢查點兩邊投影成同一種「檢視者看到的」（項目種類與文字、工具名稱／狀態／目標、卡片種類與狀態、notice 代碼、狀態與需要、模式／模型／強度、佇列文字、分頁記號），另比對寫給 bridge 的指令與打進 PTY 的位元組；允許的差異附原因列在 `known-differences.json`。錄音來自模擬 App 的腳本情境，以及只用合成提示的測試帳號在開發版錄的工作階段（提交前清掉路徑與帳號資訊）。沒有未解釋的差異是改預設的條件之一。
- **清單 `docs/checklists/chat-redesign.md`**：A 在模擬 App 以新方式重跑 A1 30–36、45–46，A2 52–61、65–67、71–76、80–83、87–89，A3 95–101、111–115、119–121、125–129、133–134，A5 143–144。B 以真實帳號在 macOS 與 Windows 各跑一次：B1 158、160–163、165–167、169，B2 177–179，B3 183–186，B4 190–192，B5 196–197，B6 201，B7 205–206，B9 217，B10 221，B11 225、227–228，B12 232，B13 236–237，B15 248–249；Windows 另跑 B14 241–244。H 包新增 C 段：分頁與列表預覽同看、一邊回答後另一邊的卡片收起；回合中結束 App 再開；App 沒開時排隊的訊息（依待決定 2）；更新後［繼續］帶回佇列；切模式、附圖、換模型時拖動視窗；不開分頁就在列表看到「需要你」；同步開著、Linux 停著時讀已結束的對話；`/clear` 後列表與分頁跟上；本機偏好與伺服器旗標關掉後新分頁走舊方式。

## 7. 工作分包

| 包 | 負責的檔案 | 輸入 → 交付 | 測試 | 依賴 |
|---|---|---|---|---|
| A 合約與協定 | `crates/cm-chat-proto/src/`；`proto/{chat.rs, chat_desktop.rs}`（新）與 `method.rs` `event.rs` `stream.rs` `lib.rs` `chat_host.rs`、`crates/cm-proto/Cargo.toml`；`crates/cm-model/src/preferences.rs`；`crates/cm-client/`；`docs/protocol.md` | `protocol.md`、`remote.md` → 第 1 天交型別、`watch_chat` 簽名與 TS bindings | 往返、嚴格解析、`ts_export` | 最先 |
| B 引擎補齊 | `engine/src/conversation/`、`engine/tests/conversation_*` | 〈架構〉→ `Input::Desktop`、`screen_interest`、續接邊界、`approx_bytes` | 引擎測試 | A 的 `DesktopAction` |
| C 畫面判讀 | `screen/`；`engine/src/watch/`（新）、`engine/src/lib.rs`、`engine/Cargo.toml` | 磁帶 → `fresh_tail`、watcher | 磁帶對 oracle | 無；第一週交〈畫面信任〉結果 |
| D daemon 執行者 | `chat/{runner, effects, follow, launch, guest, worktree, persist}.rs`；`daemon/chat_host/` 的 `tap.rs`（新）、`mod.rs` `output.rs` `opening.rs` `lifecycle.rs` `host.rs` `supervisor.rs`；`crates/cm-daemon/tests/{chat_runner.rs, chat/fixtures/}` | B、C 的介面 → 一個 host 從開始到結束 | 單元與整合 | A；第 1 天和 E 約定 `RunnerHandle` |
| E daemon 服務 | `chat/{mod, service, viewers, list, history, images, ask, desktop, handlers, stream}.rs`（`mod.rs` 第 1 天先宣告 D 的模組）；`daemon/{dispatch.rs, daemon.rs, startup.rs, streams/mod.rs}` 的接線；`crates/cm-daemon/tests/chat.rs` | `RunnerHandle`、`cm_conversations::history` → `ChatService` 與 IPC | 整合 | A、D |
| F 殼與 IPC | `shell/{link/forward.rs, streams/chat.rs（新）, streams/mod.rs, commands/streams.rs}`；`apps/desktop/src/ipc/{methods.ts, types.ts, client.ts, tauri/}`、`apps/desktop/src/gen/` | A → 方法轉送、`chat.watch` | `forward.rs` 測試、Vitest | A |
| G 前端 | `cc/`（新的 `viewer/` 與上表的改接）、`term/` 的新路徑分頁與窗格條、i18n | A、F → 新方式的分頁 | Vitest | `viewer/` 先寫；改接等第 1 階段的前端整合（另一個分支）合進來 |
| H 模擬 App | `crates/cm-chat-wasm/`（新）、`mock/chat/`（新）、`mock/index.ts`、開發用頁面、清單 C 段 | B、C → 模擬 daemon 的 `chat.*` | 清單 A | 待決定 4；第 1 階段的模擬 `chatHost.*` |
| I 差分測試 | `engine/examples/replay.rs`、`engine/tests/fixtures/sessions/`、`apps/desktop/src/test/chatDiff/` | 錄音 → 對照報告 | `just chat-diff` | B、C；G 的 `chatViewer.ts` |

- 順序：A（第 1 天）→ B、C、D、E、F、H、I 同時，G 先寫 `viewer/` → 第 1 階段前端整合合進來後 G 改接、H 接上 → 整合 → 清單。**關鍵路徑**：A → D → E → F → G → 整合 → 清單 B（兩個平台）。要等第 1 階段前端整合的：G 的改接、H、清單。C 的第一週結果與 I 的差分是「改成預設新方式」的閘門，不擋第一次發布。
- 主代理改共用檔：根 `Cargo.toml`（新 crate；`wasm-bindgen` 等相依查過來源與已知漏洞才加）、`justfile`（`chat-diff`、`gen` 加匯出 `cm-chat-proto`）、`docs/architecture.md`（`conversation.json`）。

## 8. 風險與待決定

### 已決定（2026-11-21）

產品負責人同意全部照推薦的做法：

1. 開放方式：**A**。第一個正式版預設舊方式，「設定 › 進階」可開「新版對話引擎（測試中）」，開發版預設新方式；差分測試與清單都過了的下一版才改預設。連帶：手機遙控只能用在以新引擎開的對話上，手機版上線時使用者要先在電腦上打開開關（已告知）。**2026-11-30 改為只剩新方式**，開關與舊方式刪除（〈遷移與回退〉）。
2. App 沒開時等待中的訊息：**B**。一輪結束就送，不管 App 開沒開；結束對話框不再提示「有 N 則訊息等著送出」。（取代 `hosting.md` 已決定 3 的過渡做法。）
3. 緊急關閉：**A**。本機偏好加伺服器旗標（只能關、不能替使用者開）；後端趕不上時先只靠本機偏好發布。**2026-11-30 兩者都拿掉**：沒有舊方式可退，出事以必須更新處理（〈遷移與回退〉）。
4. 模擬 App：**A**。把 `cm-chat` 編成 WASM，模擬環境跑真的引擎。**實際（2026-11-30）**：以 TS 寫在 `mock/chats/`，沒有編 WASM（〈前端〉的模擬 daemon）。
5. 列表點選：**A**。有分頁就跳過去；沒有分頁就在側欄預覽，可以回答卡片、不能打字，［開成分頁］接手。

| 風險 | 早期發現 |
|---|---|
| resize 之後讀不到頁尾與對話框，切模式、附圖、確認框逾時 | C 第一週以磁帶量 `fresh_tail` 讀得到的比例；執行者以 debug 計數因不信任而沒送的觀察（不含內容）；清單 C 的拖動視窗項目 |
| 引擎和 TS 行為不同，今天的聊天退步 | I 第一週起跑模擬情境；沒有未解釋的差異前預設維持舊方式 |
| daemon 自己開 bridge 時漏了組織已裝外掛、marketplace、`--plugin-dir` 的分支 | `init` 與參數對 TS 的對照測試；B13 提前在測試用組織帳號跑 |
| 大量輸出時解析器與引擎吃 CPU（B5 197） | D 的 50 MiB 量測，Windows 正式建置也量；超標就拉長節流 |
| 32 段對話的記憶體 | E 的滿載量測與 `approx_bytes` |
| 第 1 階段前端整合延誤，G、H 卡住 | 先寫新檔案；每週 rebase |

**最冒險的假設**：靠 `fresh_tail`、少 resize 與現有備援，就能在真實 CLI resize 之後把頁尾與對話框讀得和 xterm 一樣可靠。不處理時磁帶第一次 resize 後就全不可信，而這個緩解還沒在真實 CLI 上驗證。**尚未確認**：`--session-id` 能否和 `--resume --fork-session` 一起用以預先知道分岔的 id（現在不用這個組合：分岔以代用名起步、`hello` 時就地改名）；Ink 在寬度改變時清掉舊輸入框的方式，是否總讓副本與畫面的游標對得上。

**待決定**

1. **開關的預設與開放順序。** A：第一個正式版預設舊方式，設定 › 進階可開「新版對話引擎（測試中）」，開發版預設新方式；差分與清單都過了的下一版改預設。優點：出問題只影響自願的人；缺點：多一個版本才全面換。B：第一版就預設新方式，開始失敗自動退回；優點：最快；缺點：退步時是所有人的聊天。C：只在開發版；優點：最安全；缺點：沒有實際使用的回饋。**推薦 A。**
2. **App 沒開時等待中的訊息**（重議 `hosting.md` 已決定 3）。A：照舊扣住，等 App 再開才送；優點：和第 1 階段一致；缺點：daemon 要多一條規則，手機也會遇到「排了卻不送」。B：一輪結束就送，不管 App 開沒開；優點：符合「這一輪結束後送出」，第 3 階段本來就需要；缺點：結束 App 前排的訊息會在沒人看時送出。**推薦 B**，並拿掉結束對話框的「有 N 則訊息等著送出」。
3. **不發新版就關掉新方式。** A：本機偏好加伺服器旗標（後端加一欄，只能關不能開）；優點：出事時一次關掉所有人；缺點：要後端排程。B：只有本機偏好；優點：不用後端；缺點：要請每位使用者自己關。C：以 `minimumVersion` 強制更新到修好的版本；優點：沒有新機制；缺點：要先做出新版。**推薦 A**，後端趕不上時先以 B 發布。
4. **模擬 App 用什麼跑引擎。** A：`cm-chat` 編成 WASM；優點：清單 A 測到的就是真的引擎；缺點：多一套工具鏈與 `wasm-bindgen` 相依、建置變慢。B：TS 寫簡化版；優點：沒有新工具鏈；缺點：測到的不是真的，兩份會分歧。C：模擬只走舊方式；優點：零工；缺點：新方式只能靠 Rust 測試與實機。**推薦 A。**
5. **列表裡開著的對話點了怎麼辦。** A：有分頁就跳過去；沒有分頁（例如之後手機開的）就在側欄預覽，可以回答卡片、不能打字，［開成分頁］接手。優點：同看與「需要你」能就地處理，不會有兩個輸入框；缺點：預覽不能送訊息。B：預覽是完整的檢視者；優點：最彈性；缺點：同一段對話兩個輸入框容易搞混。C：只能看；優點：最單純；缺點：不能在預覽處理卡片。**推薦 A。**
6. **重建中的狀態給不給手機看**（〈執行者當掉後的重建〉，2026-11-21 先做最保守的）。現在只有桌面從 `ChatHost.recovery` 讀得到「重建中／已停止、原因」；手機只看到串流換成新的快照。A：`ChatStatus`（或 `ChatListEntry`）加可省略的 `recovery`；優點：桌面、列表、手機與推播同一個來源；缺點：要動引擎與手機遙控建構這兩個型別的地方，和那兩條線會撞。B：維持只在 `ChatHost`；優點：不動別人的程式；缺點：手機說不出原因。C：引擎加一個入口，在新的 log 開頭放一則 notice（「已重新連上，有 N 張卡片作廢」）；優點：卡片作廢有明確的一列，所有檢視者都看得到；缺點：要改引擎。**推薦 C 加 B**（等引擎那條線合併後再做 C）。
7. **只死了 bridge 時要不要連還在跑的 `claude` 一起重開。** 現在：會，`claude` 被停掉後以 `--resume` 再開，正在跑的那一輪會中斷（已做的工具動作留著，紀錄接得上）。A：照現在；優點：對話自己恢復、不必去終端機；缺點：那一輪的回覆斷掉。B：不重開，照以前退回終端機；優點：不打斷；缺點：要使用者自己處理。**推薦 A。**
8. **重建後的權限模式。** 現在：用當時正在用的模式、模型、強度，但完整訪問權限改回預設模式。A：照現在；優點：重建不會自己給出更大的權限；缺點：用完整訪問權限的人要再切一次。B：連完整訪問權限也恢復；優點：無感；缺點：沒有人重新確認就跳過權限。**推薦 A。**
9. **電腦分頁開的對話，手機還在看時關分頁**（〈一段對話一個程序〉，2026-11-22 先做最保守的）。現在：照舊結束對話，手機立刻看到它結束；只有手機開的對話關分頁時交還給手機。A：照現在；優點：「關分頁＝結束」不變；缺點：手機正在用時會被打斷。B：手機有連著看這段時一律交還給背景服務（同手機開的）；優點：手機不會被打斷；缺點：關分頁不再一定結束程式，要多一個「結束對話」的入口。C：關分頁時問一次；優點：明確；缺點：多一個對話框。**推薦 A**，實際使用後再看要不要 B。
