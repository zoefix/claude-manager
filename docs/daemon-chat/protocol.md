# 聊天合約：daemon 擁有、桌面與手機共用

第二階段起，聊天的狀態與邏輯由 daemon 擁有，桌面前端與手機都只是「檢視者」。這份文件定出 `cm-proto` 的 `chat` 模組；程序怎麼常駐、手機怎麼連進來見同資料夾的 `hosting.md`。縮寫：`cc/` 是 `apps/desktop/src/features/claudeChat/`，`guest/` 是 `apps/desktop/guest/claude-gui/`。

## 現況清單

**(a) 線路。** bridge 的 stdout 是 JSON 行，經一條沒有終端的 `terminal.attach`（`cc/bridgeSession.ts:398-428`）原樣送到前端，由前端檢查（`cc/protocol.ts:858-972`）。

| 方向 | 訊息 | 位置 |
|---|---|---|
| bridge → UI 頂層 | `ready` `failed` `hello` `permission`（permission／question／plan／session；sessions、session_message、session_model 轉成 `app_request`）`permission_cancel` `image_saved/failed` `files(_failed)` `notes_folder/_failed`；超過 1 MiB 的行變 `dropped` | `cc/protocol.ts:224-266`、`guest/bridge.py:190-196,242-287` |
| 外掛事件（40 種） | 內容 `user` `user_ref` `turn_start` `text` `thinking` `tool_start` `tool_end` `turn_end` `command_output` `notice` `gap`；卡片 `permission_settled` `attention`；背景 `agent_start/end/step` `task_end` `task_output` `tasks_inflight` `plan`；模式 `step` `model` `effort` `models` `modes` `fast` `output_style` `ultracode`；環境 `tokens` `usage` `context` `commands` `mcp` `cwd` `agent_worktree` `company_announcements` `suggestion`；回答 `prompt_filled` `task_stop` `mcp_reconnect` | `cc/protocol.ts:87-210,608-855` |
| 歷史、worktree | `history_list/chunk/end` `history_image_chunk/end` `session_copied` `session_title` `history_failed`；`repo_info` `worktree_list/status/removed/ignored/released/failed` | `cc/history/historyProtocol.ts:53-73`、`cc/worktree/worktreeProtocol.ts` |
| UI → bridge | `init`（第一行）`view` `answer` `session_agents` `image` `list_files` `notes_folder/member` `read_mcp`、歷史 5 種、worktree 6 種 | `guest/bridge.py:905-943`、`cc/protocol.ts:268-336` |
| UI → bridge → 外掛 | `abort` `switch_model` `switch_effort` `set_ultracode` `set_fast` `set_output_style` `fill_prompt` `stop_task` `usage` `context` `list_commands` `list_models` `read_modes` `read_task_output` `reconnect_mcp`；外掛另收 `submit`（`$.prompt.submit`），App 沒用 | `guest/bridge.py:46-63,447-488`、`guest/plugin/hooks/commands.ts:175-241` |
| UI → 終端機 PTY | 訊息（外掛填框後按 Enter，不行時 bracketed paste）、圖片路徑、斜線指令、Shift+Tab、確認框按 1、開 `/rewind`；並讀 xterm 畫面末端 | `cc/composerSend.ts:47-130`、`cc/modeControl.ts:11-45`、`cc/terminalConfirm.ts:1-6` |

**(b) reducer 狀態**（`cc/chatModel.ts:259-349`；`ChatItem` 在 129-184，最多 2,000 項）。

| 檢視者需要 | 欄位 |
|---|---|
| 時間線 | `user` `assistant` `thinking` `command` `tool`（input、output、detail、blocked）`request` `notice` `worktree` `turn_summary` `task_result` |
| 卡片 | `request.state`：pending／allowed／denied／moved（交給終端）／cancelled，加 `settled`（下層 hook 推翻）、`suggestions`、`planMode` |
| 狀態 | `isRunning` `awaitingTurn` `turnStartedAt` `turnTokens` `hasUnseenEnd` `attention`；分頁標記 waiting／working／unseen／tasks（`cc/tabActivity.ts`） |
| 模式與模型 | `mode`（讀頁尾）`model` `effort` `switching*` `pickedModel` `modelOptions` `models`（daemon 給的清單）`isUltracode` `modes` |
| 佇列、計畫、背景 | `waiting`（最多 20，113 行）、`plan`、`tasks`（含子代理，`cc/tasks/taskModel.ts:12`）、`teamJobs` |
| 錯誤 | `NoticeCode`（93-111）：turn_error（`detail` 是 CLI 的原話；因額度用完而結束的另帶 `kind`＝`usage_limit`，知道時再帶 `window`、`resetsAt`）、turn_stopped（還有背景任務在跑時帶 `tasks`＝幾個）、turn_interrupted（最後一輪隨底下的程式一起斷了，之後重新接上：自動重建、［繼續］或手機接續）、turn_not_started（打進終端機後 20 秒內沒有開始一輪，`detail` 是那句話的前 2,000 字；背景任務結束自己引來的一輪不算，那一輪還在跑時從它結束起重新算 20 秒）、events_lost、submit_failed／blocked、image_failed（Codex 的引擎另帶是哪一張、為什麼：`image`＝第幾張、`images`＝共幾張、`reason`＝`format` 官方讀不了、`size` 太大、`storage` 存不進 Linux、`gone` 這台電腦上已經沒有了）、plan_mode_failed、codex_plan_go_ahead（人同意了 Codex 的計畫：替他送出的官方那句話不顯示；它開了新的一輪時帶 `ref`，和人說的話的一樣）、model／effort_reread、history_* |
| 其他 | `usage` `context` `mcpServers` `commands` `sessionId` `sessionCwd` `worktree` `baseRef` `org` `companyAnnouncements` `title` `cliTitle` `suggestion` |
| 只屬於畫面（不進 daemon） | `phase` `reason` `pane` `hasDraft` `sentImages` `ultracodeReply` `pendingRewind` `isLoadingHistory` |

**(c) 使用者動作。** 「終端」＝要打字進 PTY；「畫面」＝還要讀終端畫面。

| 動作 | 管道 | 位置 |
|---|---|---|
| 送文字、斜線指令 | 外掛 `fill_prompt`＋PTY Enter，不能填時貼上；斜線指令也一樣（終端） | `cc/composerSend.ts:74-130`、`cc/slashRoutes.ts` |
| 附圖 | bridge `image` 存進 Linux → 貼路徑 → 等畫面出現 `[Image #N]`（終端＋畫面） | `cc/composerSend.ts:37-62` |
| 工作中送出／立刻送 | 前端佇列，`turn_end` 時送下一批；立刻送＝abort 再送（終端） | `cc/queue/waitingQueue.ts:20-40,105-160` |
| 停止、Esc | bridge `abort` → `$.turn.abort` | `cc/bridgeSession.ts:643-717` |
| 權限卡、問題卡 | bridge `answer`（allow／allow_session／deny＋message＋suggestion；問題以題目文字為鍵） | `cc/bridgeSession.ts:652-727` |
| 計畫：核准並選模式／繼續規劃 | allow 後 Shift+Tab 切模式（終端＋畫面）；繼續規劃＝deny＋message | `cc/plan/planFollowUp.ts:76-106` |
| 切權限模式 | Shift+Tab 讀頁尾（終端＋畫面）；完整訪問權限要重新啟動 claude | `cc/modeControl.ts:75`、`cc/relaunch.ts:30` |
| 切模型、強度 | 外掛 `/model`、`/effort`；能選的由 daemon 給（`docs/engines.md`〈模型與思考強度〉），強度的確認框由 App 按 1（畫面） | `cc/terminalConfirm.ts` |
| Ultracode、快速模式、輸出風格 | 外掛執行，結果讀畫面確認（畫面） | `cc/ultracodeControl.ts`、`cc/sessionModes.ts` |
| 背景工作、MCP、用量 | 外掛 | `cc/tasks/taskStop.ts`、`cc/mcp/` |
| 新對話、續聊、分岔、worktree | 新分頁啟動 claude（`--session-id`、`--resume [--fork-session]`、`--worktree`…） | `cc/bridgeSession.ts:105-125,161-168` |
| rewind、子對話、@ 檔案 | `copy_session`＋終端 `/rewind`（終端）；其餘經 bridge | `cc/rewind/rewindActions.ts:1-4`、`cc/subSession/` |
| 改名、置頂、刪除 | daemon `conversations.*` | `crates/cm-proto/src/method.rs:390-421` |

**(d) 列表與歷史。** 列表由 daemon 的 `conversations.index` 給（`crates/cm-proto/src/conversation_index.rs:63-129`，`docs/conversation-sync.md:89-100`），不必開分頁，但沒有「工作中／需要你」，那只在前端。內容只能經分頁的 bridge `read_session`（`guest/history.py` 把 jsonl 轉成 user／text／thinking／tool／stopped，最多 2,000 項，`cc/history/historyProtocol.ts:33-51`），也就是要 Linux 開著、開一個分頁。daemon 已在主機讀紀錄頭尾（`crates/cm-conversations/src/transcript.rs`），但沒有轉成時間線的程式。另外用戶端斷線時 claude 會被結束（`docs/protocol.md:1121`）。

## 事件與快照

新模組 `crates/cm-proto/src/chat/`（`event.rs` `item.rs` `command.rs` `list.rs`，各 400 行內），慣例同 `team_live.rs`：camelCase、`kind` 標籤、`seq` 是 u64（TS 標成 number）。省略的 derive 與 `#[serde(default, skip_serializing_if…)]` 同 cm-proto。

```rust
pub const CHAT_PROTOCOL: u32 = 1;
pub struct ChatRef { pub instance: InstanceId, pub session: String }   // Claude Code's id, lower case
pub struct ChatEvent { pub seq: u64, pub at: Timestamp, pub body: ChatEventBody }
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatEventBody {
    ItemAdded { item: ChatItem }, ItemChanged { item: ChatItem },        // whole item, replaced by id
    TextAppended { id: String, text: String },                           // a streamed piece
    StatusChanged { status: ChatStatus }, ControlsChanged { controls: ChatControls },
    QueueChanged { queue: Vec<QueuedMessage> },                          // { id, key, text, images, isFailed, stage? }
    Cleared { next: ChatRef },                                           // `/clear`: the claude goes on as `next`
    Ended { reason: ChatEndReason },
    #[serde(other)] Unknown,
}
pub struct ChatItem { pub id: String, pub order: u64, pub at: Timestamp,   // order: the seq it was added at
    pub fallback: Option<String>,                                        // plain text for viewers that lack `body`
    pub body: ItemBody }
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemBody {
    User { text: String, text_total: Option<u32>, images: Vec<ChatImage>, from_queue: bool },
    Assistant { text: String, text_total: Option<u32>, is_streaming: bool },
    Thinking { text: String, text_total: Option<u32>, is_streaming: bool },
    Tool(Box<ToolCall>), Card(Box<Card>),
    Notice { code: String, params: BTreeMap<String, String> },           // codes as NoticeCode
    TurnEnd { reason: TurnEndReason, files: Vec<FileChange>, duration_ms: Option<u32>, tokens: Option<TurnTokens> },
    Command { name: String, text: String }, Worktree { change: WorktreeChange, name: String, branch: Option<String> },
    TaskResult { task: String, title: String, state: TaskEnd, summary: String },  // these three: desktop
    #[serde(other)] Unknown,
}
pub struct ToolCall { pub call: String, pub name: String,
    pub category: ToolCategory,          // read/edit/create/command/search/web/agent/other (cc/toolSummary.ts:1-9)
    pub group: String,                   // calls in a row share it: one summary line on the phone
    pub target: Option<String>, pub state: ToolState, pub file_change: Option<FileChange>, // { path, added, removed, isCreated }
    pub input: Option<Value>, pub output: Option<String>, pub output_total: Option<u32>, pub detail: Option<ToolDetail> }
pub struct Card { pub ask: CardAsk, pub state: CardState }               // the card's id is its item's
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CardAsk {
    Permission { tool: String, subject: String, description: Option<String>, options: Vec<PermissionOption> },
    Question { questions: Vec<Question>, is_in_passing: bool },          // 1–4: { text, header?, options, isMulti, isSecret? }
    PlanReview { plan: String, then: Vec<PermissionModeId> },
    SubSession { title: String, prompt: String },                        // desktop
    #[serde(other)] Unknown,
}
pub struct PermissionOption { pub index: u8, pub kind: OptionKind, pub scope: OptionScope, pub subjects: Vec<String> }
#[serde(tag = "state", rename_all = "camelCase")]
pub enum CardState { Pending, Answered { answer: CardAnswer, by: ViewerKind, at: Timestamp },
    Settled { answer: CardAnswer, outcome: Overruled, reason: String }, InTerminal, Cancelled, #[serde(other)] Unknown }
pub struct ChatStatus { pub state: ConversationState, pub need: Option<ChatNeed>, pub is_live: bool,
    pub turn_started_at: Option<Timestamp>, pub turn_tokens: u32, pub cannot_send: Option<CannotSend> }
pub struct ChatControls { pub mode: Option<PermissionModeId>, pub modes: Vec<PermissionModeId>, // …/bypass/dontAsk
    pub model: Option<String>, pub models: Vec<ModelChoice>, pub effort: Option<String>, pub efforts: Vec<String>,
    pub switching: Option<Switching> }   // ModelChoice: docs/engines.md 〈模型與思考強度〉; efforts: the running model's own
pub struct ChatSnapshot { pub chat: ChatRef, pub provider: Provider, pub epoch: String, pub next: u64, pub title: String, pub cwd: String,
    pub status: ChatStatus, pub controls: ChatControls, pub queue: Vec<QueuedMessage>,
    pub items: Vec<ChatItem>,            // the newest, plus every pending card
    pub earlier: Option<String>,         // cursor for chat.items
    pub kept: Option<KeptCopy> }         // what the computer kept is shown, not the record itself
pub struct KeptCopy { pub until: Timestamp, pub is_cut: bool }
pub struct OpenChat { pub chat: ChatRef, pub epoch: Option<String>, pub after: Option<u64> }   // deny_unknown_fields
pub enum ChatOpened { Events { events: Vec<ChatEvent>, next: u64, has_later: bool }, Snapshot(Box<ChatSnapshot>) }
```

- `seq` 每段對話、每個 `epoch` 從 1 起算；`epoch` 是 daemon 為這份 log 取的隨機字串，daemon 重新啟動或 log 重建時換掉，帶來的不同就回快照。
- `chat.open {chat, epoch?, after?}`：`after` 之後的事件還在就回 `Events`，否則回 `Snapshot`；之後這條連線收到 `chat.events {chat, epoch, events, next}`（同 `team.jobEvents`，`crates/cm-proto/src/team_live.rs:69-86`），直到 `chat.close` 或斷線。開啟也登記一位檢視者（桌面或手機），卡片歸屬看它。
- 保留：開著的對話在記憶體留最後 4,096 則事件或 4 MiB。daemon 停止時 claude 也停（`docs/architecture.md`），所以 log 不寫磁碟，之後的內容來自 Claude Code 的紀錄。快照由 daemon 的 reducer 狀態組成，不是重播。
- 推送約每 100 ms 一批，同一項目連續的 `TextAppended` 先合併再編號；一批超過上限時 `events` 為空、只給 `next`，檢視者以 `after` 補（team 的做法）。
- 重複無害：`ItemChanged` 帶完整項目；`TextAppended` 只套用比手上新的 `seq`；每段 assistant／thinking 結束時一定再送全文的 `ItemChanged`，漏掉片段的檢視者也會被補正。
- `earlier`：`chat.items` 給的較早一頁排在檢視者已有的全部之前，同一頁裡照 `order`；紀錄的項目以檔案位置當 `order`，和記憶體的事件序號不能互相比。快照裡沒有任何人說的話、又有 `earlier` 時（接續、分岔、重建的對話一開始），檢視者立刻讀那一頁，不等人往上捲（`stage2.md`〈列表與歷史〉）。

## 指令

```rust
pub struct ChatCommand { pub chat: ChatRef, pub key: String, pub action: ChatAction }   // deny_unknown_fields
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatAction {
    Send { text: String, images: Vec<String>, when: SendWhen },          // ids from chat.addImage; queue | now | nextStep
    Stop, Answer { card: String, answer: CardAnswer },
    SetMode { mode: PermissionModeId, confirm_dangerous: bool }, SetModel { model: String }, SetEffort { level: String },
    Unqueue { entry: String, is_back_to_box: bool },                     // desktop
    Retry,                                                               // desktop, needs `retry`
}
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CardAnswer {
    Permission { decision: PermissionDecision, option: Option<u8>, note: Option<String> },  // allow/allowSession/deny
    Question { answers: Vec<QuestionAnswer> },                           // in question order: { labels, other? }
    Plan { decision: PlanDecision },                                     // approve { then } | keepPlanning { note }
    SubSession { is_started: bool }, Terminal,                           // desktop
}
pub struct StartChat { pub instance: InstanceId, pub folder: String, pub key: String, pub text: String, pub images: Vec<String>,
    pub mode: Option<PermissionModeId>, pub confirm_dangerous: Option<bool>, pub model: Option<String>, pub effort: Option<String>,
    pub worktree: Option<String>, pub worktree_start: Option<WorktreeStart>,
    pub provider: Option<Provider> }     // claude | codex; + host, resume, size, parent (desktop, stage2.md §3)
pub struct WorktreeStart { pub name: Option<String>, pub base: Option<DesktopWorktreeBase>, pub sets_base: Option<bool>, pub is_existing: Option<bool> }
pub struct AddChatImage { pub instance: InstanceId, pub data: String }  // base64 → { id, image: ChatImage }
pub enum ChatCommandResult { Done, Queued { position: u8 }, AlreadyAnswered { item: ChatItem } }  // tag = "outcome"
```

- `key`：1–64 個 `[A-Za-z0-9_-]`，檢視者每個動作產生一個。daemon 記住每段對話最近 1,024 個 key 的結果一小時，重送回同一個結果、不做第二次；還在佇列裡的（含正在送進終端機的那一則）與從佇列收回的，daemon 重新啟動或執行者重建後也認得；`StartChat` 以帳號為範圍。送出時斷了線，檢視者不知道有沒有送到：桌面把話放回輸入框並記下它的 key，連上後佇列或對話裡有它就從框裡拿掉，沒有就以同一個 key 再送；人改過那句話就是新的一則。`Unqueue` 拿走的字只在回答裡，斷線時連上後以同一個 key 再問，直到有回答（2026-12-23）；執行者重建過、只答得出 `done` 的，桌面放回清單上的字與自己手上的圖片（最多前 2,000 字，會說明）；daemon 重新啟動過、那個 key 沒有人認得的，對話再打開時以那一則的 key 問 `chat.sendState`，`withdrawn` 或答不出來就放回（2026-12-24，`viewer/unqueue.ts`）。圖片 id 10 分鐘內有效、只能用一次（同 team 的 `images.rs`）。
- 第一個回答為準：第一則 `Answer` 遇到 `Pending` 才送給 bridge，卡片改成 `Answered {by}` 並推送 `ItemChanged`，其他檢視者的卡片隨即收起；之後的回答得到 `AlreadyAnswered` 與目前的卡片，不算錯誤。bridge 本來就只收第一個（`guest/bridge.py:223`），但不會告訴第二個人。`option` 必須是卡片列出的索引（bridge 再查一次，224-226），`note` 最多 2,000 字。
- 工作中的 `Send` 進 daemon 的佇列（20 則；連續純文字併成一則、有圖的單獨送，同 `cc/queue/waitingQueue.ts:20-40`）；`when: now` 是先停再送，佇列第一則沒送出時連它一起。佇列裡標著沒送出、等人再送的，人自己再送一則話時照原順序一起走，正忙就等這一輪結束；斜線指令不是話，不帶它們走，也不等它們，`/clear` 把它們帶到新的對話，照樣標著（2026-12-23）。斜線指令在前面沒有會自己送進去的話時立刻打進終端（工作中也是），有就回 `Queued`、照寫的先後排在後面，輪到時單獨送；它後面的話等 CLI 回報這個指令（它開始了一輪就等那一輪結束），2 秒沒有回報就接著送，所以 `/clear` 前面的話留在舊對話、後面的進新對話。
- `Retry`（桌面，要 `retry`，2026-12-05）：佇列第一則沒送出（圖片沒附上、輸入框不收，或因額度用完留著）時再送一次，回合進行中就等這一輪結束；有圖的訊息打字前先清掉框裡上次留下的圖片；純文字的只清 daemon 記得是自己留下的，框裡其他內容（含人貼的圖）照舊擋下。框裡有人自己打的字一律不蓋掉。第一則沒有失敗時什麼都不做；終端的對話框或選單占著鍵盤時回 `busy`（`reason: inTerminal`）。
- 斜線指令是 `/` 加名字；第一個詞裡還有別的 `/` 的是路徑，算一般的話。終端的對話框或選單占著鍵盤時 `Send` 一個指令一律回 `busy`（`reason: inTerminal`），什麼都不打；填的時候才發現框裡有字或開著對話框，就放回佇列第一則、標成沒送出。
- 對沒開著的對話 `Send`：daemon 以 `--resume` 啟動 claude（必要時開機）；正開在這台電腦或別的帳號時回 `conversation_in_use`；CLI 正在終端等對話框時回 `busy`（`reason: inTerminal`）。
- `Stop` 在這一輪還沒開始時也算數：還沒按 Enter 的放回佇列第一則、標成沒送出，填進框裡的字清掉；已按 Enter 的等它那一輪一開始就停，20 秒內沒有開始就作罷，並加一則 `turn_not_started`（沒按停止的也一樣）：字可能還在終端機的框裡，不自動再送，免得送兩遍。停在一輪開始以前時，排在後面的不再自己走，第一則標成沒送出；桌面照終端機的 Esc 把整串收回輸入框，外掛的話與子對話的回報留在佇列等人（`viewer/daemonStop.ts`）。停下的那一輪 Claude 還沒說也沒做任何事時，那句話連圖片也放回輸入框。目標裡的對話（駕駛員、任務成員）只停進行中的一輪，照舊。
- 已按 Enter 的話，到 Claude Code 寫進紀錄（外掛的 `user_read`）或它那一輪開始以前，由引擎留著（2026-12-23，`conversation/unrecorded.rs`）：這時底下的程式結束，它連圖片回到佇列第一則、標成沒送出，等人再送。20 秒沒有下文只說一次，仍然留著，因為人自己的 hook 可能跑得更久：下一輪一開始就不再留；事件漏掉過（`gap`）、它那一輪可能早就做完了的，20 秒後不留。斜線指令、讓 Claude Code 結束的 `exit` 這類字、背景服務自己送的與目標裡的對話不算。
- 額度用完（2026-12-23）：一輪因此結束時，排在後面的不接著送（送了也只會一則一則失敗），第一則標成沒送出；`ChatDesktop.usageLimit` 說是哪個視窗、什麼時候恢復，不知道的省略。只認 `detail` 開頭就是 CLI 那幾句話的（`You've hit your … limit`、`You're out of extra usage`、`You're out of usage credits`）；伺服器暫時限流（CLI 自己寫明 `not your usage limit`）、過載、逾時、登入失效都不算，照舊接著送。什麼時候都不自己送，恢復以後、換了登入（`setEngine`）或背景服務重新啟動以後也一樣：CLI 可能自己把那一輪接著做完，順利結束的一輪與換好的登入只把 `resetsAt` 改成不晚於現在。只有人能讓它們走：按 `Retry`、`when: now`，或恢復後（不知道何時恢復時隨時）自己再送一則話，就連同留著的一起送，CLI 正自己接著做那一輪時等它結束；恢復前一般的 `Send` 排在它們後面，外掛與背景服務送的什麼時候都是。斜線指令不等它們，也不帶它們走：還沒連上或正忙時排在它們前面；`/clear` 把它們帶到新的對話，照樣留著。協作的對話不留，由協作自己處理。手機只看得到佇列：第一則沒送出，照樣能再送一次或收回。
- 壓縮對話（2026-12-23）：外掛說它開始時 `ChatDesktop.compactingSince` 記下時刻，直到外掛說結束、CLI 回報 `compact` 這個指令，或事件有遺漏為止。人打的 `/compact` 不是一輪（沒有 `turn_start`），這段時間仍算在忙：`status.state` 是 `replying`、`turnStartedAt` 省略，送來的話排隊，壓縮完送出。這時的 `Stop` 送一次 Esc（外掛的 `abort` 停不了它），3 秒沒有消息也當作停了；CLI 會把 `/compact …` 放回自己的框，下一則送出前先清掉那幾個字，人之後打的不動。排隊的話和停下一輪時一樣，停好後接著送。一輪裡的自動壓縮照舊停那一輪。
- `StartChat` 的 `confirmDangerous` 與 `worktreeStart`（2026-11-30，0.1.56）：以 `bypass` 開始一定要帶 `confirmDangerous: true`，而且只給有 `fullAccess` 的檢視者（同 `SetMode`）；桌面分頁的完整訪問權限與手機確認過的完整訪問權限都這樣開。`worktreeStart` 只給桌面分頁（要 `terminal`，不能和 `worktree` 一起給）：省略 `name` 時 CLI 取名，`base` 是人選的起點（`setsBase` 時交給 CLI 的 `worktree.baseRef`），`isExisting` 表示打開已有的 worktree；daemon 照它組 `--worktree` 與開始那一列，和以前 App 自己開的一樣。
- 模式 `dontAsk`（「不詢問」，2026-12-23）：沒有事先允許的一律直接拒絕，沒有詢問也沒有卡片。只有 CLI 的設定（`permissions.defaultMode`）或 `--permission-mode dontAsk` 開得出來，Shift+Tab 轉不到它：`ChatControls.mode` 會是它，`modes` 不列；`StartChat` 收它（接回時照原來的模式），`SetMode` 與核准計畫的 `then` 拒絕（`unsupported`）。舊版讀成不認得，以帳號的預設啟動。
- 安全：每支手機每分鐘最多 30 次 `Send`、20 次 `addImage`、10 次 `StartChat`（`rate_limited`）；斜線指令只收宣告 `slashCommands` 的本機桌面（以檔案路徑開頭的是一般的話，誰都能送）；`bypass` 要 `confirmDangerous`（`StartChat` 與 `SetMode` 都是）；所有字串檢查長度與控制字元；手機不能直接輸入 PTY，`Answer` 要使用者對那台裝置開啟過（hosting.md〈安全〉）。

## 對話列表與歷史

```rust
pub struct ChatListQuery { pub instance: Option<InstanceId>, pub cursor: Option<String>, pub limit: Option<u32> } // 50, ≤ 200
pub struct ChatListPage { pub live: Vec<ChatListEntry>, pub recent: Vec<ChatListEntry>, pub cursor: Option<String> }
pub struct ChatListEntry { pub chat: ChatRef, pub provider: Provider, pub title: String, pub project: String, pub worktree: Option<String>,
    pub updated_at: Timestamp, pub state: ConversationState, pub need: Option<ChatNeed>,
    pub is_unseen: bool, pub is_linux_only: bool, pub parent: Option<String> }
pub enum ConversationState { NeedsApproval, NeedsAnswer, NeedsPlanReview, Replying, Idle, Finished, Failed, #[serde(other)] Unknown }
pub enum ChatNeed { Approval { tool: String, subject: String }, Questions { count: u8 }, PlanReview,   // tag = "kind"
    Terminal { reason: AttentionReason, is_expired: bool, prompt: Option<TerminalPrompt> }, #[serde(other)] Unknown }
pub struct TerminalPrompt { pub title: String, pub options: Vec<TerminalOption> }   // options 空時省略
pub struct TerminalOption { pub number: u8, pub text: String, pub is_selected: bool } // false 時省略
pub struct ChatItemsQuery { pub chat: ChatRef, pub cursor: String, pub limit: Option<u32> }   // → { items, earlier, kept }
```

- `Terminal` 的 `reason`：`question` `plan` `permission` `elicitation` 是外掛說 CLI 在終端等的；`dialog` 是 CLI 自己的確認框；`menu` 是 CLI 自己的選單或畫面（`/mcp`、`/config` 等，聊天畫不出來）：輸入框因對話框拒收訊息，而對話知道的卡片、確認框、切換、回合都不是時才算。提示框下的 footer 回來就結束，被擋的訊息自動重送；桌面可用 `closeMenu` 按 Esc 關掉。舊的檢視者把 `menu` 讀成 `unknown`。
- `menu` 的 `prompt`（可省略）：daemon 從終端機畫面底部讀到的選單（`cm-chat-screen` 的 `menu_prompt`，只在選單佔著鍵盤時讀最後 40 列）：`title` 是選單的第一列，`options` 是編號選項（最多 8 個，`isSelected` 是 CLI 的 `❯` 游標所在，Enter 會選它），文字各最多 200 字。讀不到（畫面還沒畫好、不像選單）就省略，選單關掉時跟著消失。只供顯示：關選單照舊只用 `closeMenu`（Esc，不選任何選項）。舊的檢視者忽略這個欄位。
- `dialog` 的 `prompt`（可省略）：Claude Code 還沒開始，就停在終端機裡等人（`runner/start_prompt.rs`，外掛說 `hello` 以前每 0.15 秒看一次畫面，問出來以後每秒一次）。`title` 是它問的那一句，例如要不要信任這個資料夾，`options` 是它的選項；過了 30 秒（要先建 worktree 的是 5 分鐘）還沒開始、畫面不動又認不出來時，`title` 是空的，也沒有 `options`。背景服務只讀畫面，不替人按；使用者先送的話排著，它開始以後自己送進去。說的是使用者自己新開的對話、駕駛員的，和另一家的對話開的子對話；接續的、分岔的，和 Claude 替自己開的子對話不說。插件的對話一遇到就結束（`docs/plugins.md`）。
- `live` 一律是所有開著的對話（「需要你」只會在這裡），不分頁；`recent` 依 `updatedAt` 分頁，來自 `conversations.index`。`chat.listChanged {entry}`（整筆）在開著的對話狀態改變時送：需要你、或 `isUnseen` 變回沒有時立刻送，其他每段每秒最多一則；`recent` 沿用 `conversations.indexChanged`。
- `need` 是結構化的；「等你核准：pnpm test -- auth」「Claude 問了 2 個問題」由檢視者依自己的語言組字，daemon 不送翻好的句子。`title` 順序同桌面（`docs/conversation-sync.md:79`）；手機的 `computerId` 由中繼那一層補上。
- 歷史：`chat.items` 先給記憶體裡的項目（最多 2,000），再往前讀 Claude Code 的紀錄。沒開著的對話，`chat.open` 回 `isLive: false` 的快照、紀錄的最後一頁。解析從 `guest/history.py` 移到 `cm-conversations`（待決定 5）：同步開著時在主機讀；只在 Linux 的到帳號的 Linux 裡一段一段讀，帳號沒開時回 `instance_not_running`（`stage2.md`〈列表與歷史〉）。

## 大小限制

| 項目 | 上限 | 超過時 |
|---|---|---|
| 一則事件／推送一批 | 256 KiB JSON（同 team）／手機 32 KiB、桌面 256 KiB | 文字拆成多則；一批過大只給 `next`，用 `after` 拉 |
| 一頁（`after`、`chat.items`）／快照 | 1 MiB、400 則或 200 項／1 MiB：最新 200 項＋所有待回答的卡片 | `hasLater`、`earlier` |
| assistant 文字 | 項目內 64 KiB，全文 2 MiB（`cc/chatModel.ts:56`） | `textTotal`；`chat.itemText {chat, item, offset}`，每頁 256 KiB |
| thinking／計畫內容 | 項目內 16 KiB，全文 64 KiB（`guest/history.py:28`）／64 KiB | 同上 |
| 送出的文字 | 200,000 字（`cc/composerFiles.ts:4`）；項目內 64 KiB | `invalid_request` |
| 工具 input／output | 每個字串 16 KiB、整份 32 KiB／16 KiB 取頭尾 | `outputTotal`＋`chat.itemText` |
| target、subject | 一行、200 字 | 截斷 |
| 卡片 | 問題 1–4 題、選項 2–4、「其他」2,000 字；權限選項 8 個（`guest/bridge.py:88`） | 超出的卡片只能在桌面回答；一題有幾個選項，對有能力 `codex` 的手機不算（〈Codex 才會填的卡片欄位〉） |
| 附圖／項目裡的圖 | 每則 5 張、每張 8 MiB、PNG／JPEG／GIF／WebP（`cc/composerFiles.ts:1-2`）／縮圖 48 KiB、原圖 `chat.image` 每塊 512 KiB | `invalid_request` |
| 佇列 | 20 則；每則顯示前 2,000 字 | `busy`（`reason: queueFull`）。退回佇列的（停止、程式結束、接回時正在送進去的那一批）不受此限，一則也不丟，檢視者要全部顯示（2026-12-23） |
| 背景任務（daemon 記的，合計） | 8 MiB（`KEPT_TASK_BYTES`）；每個結果記前 64 KiB、每個步驟的輸出記前 4 KiB、最多 200 個步驟、400 個任務 | 由最舊的往新的：已結束的先只留最新 50 個步驟，再放掉全部步驟、結果只留 4 KiB，再整個放掉；還在跑的最後才同樣變瘦（最新 10 個步驟、不留輸入），但不會被丟掉（超過 800 個在跑才丟最舊的）。面板看到步驟變少（`stepCount` 仍是總數）、結果變短（`resultTotal` 是全長）、最舊的已結束任務消失 |
| key 記住的結果（合計） | 2 MiB（`KEPT_KEY_BYTES`）；1,024 個 key、一小時 | 最舊的 `withdrawn` 先放掉訊息，重送它的 key 改回 `done`；`alreadyAnswered` 只記卡片 id，重送給卡片現在的樣子（卡片已不在記憶體時回 `no card`）；key 本身留著，動作不會做第二次 |
| `ChatDesktop.cards`／`outcomes` | 等待中權限卡的輸入合計 256 KiB（`MAX_DESKTOP_CARD_BYTES`，每個字串 16 KiB、整份 32 KiB）／最新 16 筆 | 放不下的那張卡沒有 `input`，桌面照 `detail` 畫 |

## 版本相容

- 聊天合約有自己的 `CHAT_PROTOCOL`，和 IPC 握手的版本（現在 4，要完全相同）分開，因為手機與 daemon 各自更新。`chat.hello {protocol, capabilities}` → `{protocol, minProtocol, capabilities}`；範圍沒交集時手機請使用者更新 App 或電腦上的 Claude Manager。
- 只做加法：新欄位一律可省略；已發布的欄位與種類不改名、不移除、不改型別，要改就提高主版本。
- daemon 送出的型別不用 `deny_unknown_fields`；會增加的列舉（事件、項目、卡片與其狀態、`ConversationState`、`ChatNeed`、`ToolCategory`）都有 `#[serde(other)] Unknown`；新的項目種類附 `fallback` 純文字給舊檢視者。
- 檢視者逐則解碼（先取 `seq` 再解 `body`），解不開的照樣推進 `seq`，不讓整批失敗（`cm-client` 現在也略過解不開的事件，`docs/protocol.md:31`）。
- 檢視者送的指令維持 `deny_unknown_fields`（預設拒絕）：新欄位或動作只在 daemon 的 `capabilities` 有列時才送；不認得的回 `invalid_request`（`reason: unsupported`）。
- `capabilities` v1：`images` `queue` `planModes` `fullAccess` `itemText` `history`；桌面另有 `slashCommands` `tasks` `subSessions` `terminal` `desktopControls`（用量、context、MCP、Ultracode 等）、`skipQuestions`（問題卡整張略過）、`retry`（沒送出的訊息再送一次）與 `takeOver`（`chat.start` 自己查 Claude Desktop 是不是開著要接續的對話，並收 `resume.takeOver`）。
- App 的視窗還可以宣告 `codex`，見下一節。

## 對話是哪一家（`provider`，2026-12-23）

一段對話是 Claude 的還是 Codex 的，開始時決定、之後不變；怎麼決定、現在還沒有什麼見 `docs/codex.md`。型別 `Provider`（TypeScript 是 `ChatProvider`）是 `claude` 或 `codex`，不認得的讀成 `unknown`。

| 欄位 | 誰送 | 內容 |
|---|---|---|
| `StartChat.provider` | 檢視者 | 可省略：新對話要和哪一家。接續的對話與分頁的 host 已經定了是哪一家，寫另一家就拒絕 |
| `ChatSnapshot.provider` | daemon | 這段對話是哪一家 |
| `ChatListEntry.provider` | daemon | 同上，不必打開對話就知道 |
| `ChatSnapshot.kept`、`ChatItemsPage.kept` | daemon | `{until, isCut?}`，可省略：Codex 的紀錄現在讀不到（Linux 停著、問不到，或那邊已經沒有這段），給的是這台電腦自己留的那一份。`until` 是它到什麼時候為止，之後說的不在裡面；`isCut` 是太長，開頭沒有留 |
| `ChatStatus.cannotResume` 的 `archived`、`missing` | daemon | Codex 把這段收起來了（拿回來就能繼續）／Codex 那邊已經沒有這段（不能接著聊，有留底的照樣讀得到）。App 的視窗也收得到，其他原因照舊只給手機 |

- daemon 送出的兩欄是 Claude 時省略，沒有這一欄的就是 Claude：Claude 的對話讀起來和以前一樣，舊的檢視者也照常讀。
- 能力 `codex`：`StartChat.provider` 寫 `claude` 以外的要有它。只有 App 的視窗在 `chat.hello` 宣告時才給，不在 `Capability::DESKTOP` 裡，是另外加上的；插件、`cm` 與手機宣告了也拿不到。手機另外由遠端協定的功能 `codex` 決定，拿到的工作階段才有這個能力（`docs/daemon-chat/remote.md`〈Codex〉）。
- 沒有這個能力卻寫了 `codex`，或寫了 daemon 不認得的一家，都回 `invalid_request`（`reason: unsupported`），什麼都不開始。
- 寫 `claude` 或不寫都不看能力。兩者不完全一樣：帳號只有 Codex 時，寫 `claude` 是 `provider_missing`，不寫就是 Codex 的對話，手機開的也是。

### Codex 才會填的卡片欄位（2026-12-24）

都可以省略；Claude 的卡片一欄也不寫，寫出來的 JSON 和以前一字不差。除了寫明的，手機都看得到。

| 欄位 | 誰填 | 內容 |
|---|---|---|
| `CardAsk.question.isInPassing` | 引擎 | 順口一問：模型不等回答，繼續做。卡片照樣是 `pending`，但沒有人在等它：狀態不是 `needsAnswer`，也沒有 `need`（`Card::is_waited_for` 是假的）。回答就是這個人的下一句話；人直接說了別的話，或按了略過，這一項就變回模型說的話（`assistant`），不能再回答。舊的檢視者把它當成一般的提問卡，答了一樣送得到 |
| `Question.isSecret` | 引擎 | 答案是密碼之類的祕密：打字時遮住，也不留下。這一題在 `answered` 的 `answers` 裡是空的（沒有 `labels`，也沒有 `other`），檢視者寫「已回答」而不寫內容。有這種題的卡片 `is_answerable_away` 是假的，送給沒有能力 `codex` 的手機時這一題也不帶選項（沒有選項的題目手機留給電腦回答）：不認得這一欄的手機會把打的字照樣顯示出來。有這個能力的照給，也答得了（`CardAsk::is_answerable_by`） |
| `Question.options` 是空的，或不是 2–4 個 | 引擎 | Codex 會問沒有選項的（順口一問常常這樣），也可能多於四個。沒有選項就用自己的話回答，答案在 `other`。有能力 `codex` 的手機照樣答得了；沒有的留給桌面，和以前一樣 |
| `Card.words` | 引擎 | 卡片上我們自己寫的句子，一行一項的 `{code?, params, text, place?}`：檢視者照代號用自己的語言寫。只送給有能力 `codex` 的手機；桌面從 `ChatDesktop.cards` 讀同一份 |

對話開不成時，`ChatStatus.codexBlock` 說帳號的 Codex 缺了什麼（`{account, problem, server?}`），也只送給有這個能力的手機；桌面看 host 的錯誤。

計畫卡照做以後可以用哪些模式，照原來的 `CardAsk.planReview.then`：Codex 只有「自動編輯」與「手動批准」，沒有 `auto`，也不提議完整存取。檢視者照這份清單列，不要自己寫死。

## 桌面不退步的補充欄位（2026-11-21）

新方式下桌面原本有、合約卻給不出來的東西，全部以可省略的欄位補上（舊的讀法照舊；新的布林與清單在沒有內容時不送）。「手機」欄指 daemon 送給沒有 `terminal` 能力的檢視者時看不看得到。

| 欄位 | 誰填 | 手機 | 內容 |
|---|---|---|---|
| `ItemBody.user.ref` | 引擎：`user_ref` 到了送 `ItemChanged`；紀錄的頁面由 `cm-conversations` 以紀錄的 uuid 填 | 看不到這一欄（`redact_for` 拿掉）；但往前翻的位置（`earlier` 的 `hb.u-<uuid>`）和紀錄裡那則話自己的 `id`（`u-<uuid>`）會帶著同一個 id | 那則話在 session 檔裡的 id，倒回與分岔用 |
| `ItemBody.turnEnd.costUsd` | 引擎：bridge `turn_end` 的 `costUsd`（負數與非數字不收） | 看得到 | 一輪的花費，只有依用量計費的 session 才有 |
| `ItemBody.thinking.endedAt`、`ToolCall.endedAt` | 引擎：思考的最後一片到時、工具結束（或一輪結束時被停下）時 | 看得到（思考的內容與工具的輸入、輸出看不到） | 和項目的 `at` 相減就是用了多久；從快照開的視窗也有 |
| `ItemBody.worktree.base`、`defaultBranch` | 引擎：`Fact::StartedInWorktree` 帶來的（daemon 的 `worktree.rs` 給），`created` 時 `base` 以 `hello` 的 `baseRef` 為先 | 看得到 | 新 worktree 從哪裡開始、預設分支 |
| `CardState.answered.label` | 引擎：重播 bridge 紀錄時，不是 daemon 自己給的 `answered.label` | 看得到 | 只知道字時的回答文字；daemon 自己給的回答重播時會完整讀回，不用這欄 |
| `CardAnswer.question.isSkipped` | 檢視者送（要 `skipQuestions`）；引擎回 bridge `deny` | 能力把關（現在只給桌面） | 整張問題卡略過，`answers` 必須是空的 |
| `StartChat.resume.takeOver` | 檢視者送（要 `takeOver`） | 能力把關（只給桌面） | Claude Desktop 開著這段對話，使用者選了在這裡也繼續；沒帶時 daemon 不啟動，回 `conversation_in_use`（`place: openInDesktop`） |
| `StartChat.resume.unarchive` | 檢視者送（要 `codex`） | 能力把關（只給桌面） | 這段對話已經從列表拿掉（`cannotResume` 是 `archived`），使用者選了拿回來；沒帶時接不上，回 `codex_conversation_archived` |
| `ChatStatus.isUnseen` | 引擎：一輪結束時變真，一輪開始或 `chat.seen` 時變假 | 看得到 | 同列表的 `isUnseen`；`Conversation::seen(now)` 會立刻送 `StatusChanged` |
| `ChatControls.pickedModel` | 引擎：`--model` 或 `setModel` 的寫法，CLI 收了才記（別名代表的正是現在的模型時，看它說的 `Set model to`），自己換掉時清掉 | 看得到 | 從這個分頁開新分頁時沿用 |
| `ChatControls.models`、`efforts` | 引擎：daemon 給的帳號清單（開始時的 `Config::models`，之後變了就送 `Input::Models`；`docs/engines.md`〈模型與思考強度〉） | 看得到 | 每一種對話從第一個事件起就有，`/clear`、換 `claude` 之後照舊；清單變了，一輪進行中也立刻送 `ControlsChanged`，內容相同就不送。`efforts` 是正在用的模型那一列的 `efforts`（沒有強度的模型是空的）；它不在清單裡時是各列強度的聯集 |
| `ModelChoice` 的 `model`、`efforts`、`hasFast`、`isOlder`、`description` | daemon：Claude Code 自己說的 | 看得到 | `model` 是 `id` 現在代表的全名；`isOlder` 是 Claude Code 不再列出、仍可用全名選的舊模型 |
| `ModelChoice` 的 `tiers`、`defaultEffort` | daemon：Codex 自己說的，Claude 不寫 | 拿到 `codex` 的手機看得到 | `tiers` 是標準以外的檔（`{id, label, description?}`），不列標準；`defaultEffort` 是那個模型自己預設的強度，選單標出是哪一檔 |
| `ChatDesktop.modes` 的 `tiers`、`tier`、`isSwitchingTier` | 引擎 | 桌面專用 | 下一則訊息可以用的檔、會用的檔（沒有就是標準），以及正在跑的那一輪是不是另一檔。`setTier` 換：`default` 是標準，其他的要在 `tiers` 裡 |
| `ToolCall.isRefused`、`DesktopTaskStep.isRefused` | 引擎：官方說被拒絕的 | 前一個拿到 `codex` 的手機看得到，任務的步驟只給桌面 | 人或規則沒有准，所以沒有執行；`state` 照舊是 `stopped`。只有 Codex 會有 |
| `ChatDesktop.commands` 的 `isSkill` | 引擎 | 桌面專用 | 這一項是技能，不是指令 |
| `DesktopAction.tellNow` | 檢視者送 | 桌面專用 | 排著的話都在正在跑的那一輪裡、下一步就讀，什麼都不停；那幾則照 `SendWhen::NextStep` 走，進度在 `QueuedMessage.stage` |
| `ChatControls.modelOptions` | 引擎：plugin 的 `models` | 看得到 | CLI 自己選單裡的名稱；daemon 沒有清單時 `models` 用它 |
| `ChatDesktop.cli` | 引擎：`hello` 的 `cli`，之前用 `ready` 的 | 桌面專用（手機永遠收不到 `ChatDesktop`） | CLI 版本，倒回與分岔判斷能不能做 |
| `ChatDesktop.outcomes` | 引擎的 `Desktop.outcomes`（最新 16 筆） | 桌面專用 | `{key, action, result, reason?}`：桌面指令最後怎樣了；快速模式畫面上的拒絕理由也在這裡 |
| `ChatDesktop.cards` | 引擎：等待中的權限卡的 bridge 請求 | 桌面專用 | `{card, input?, canRemember}`：原始輸入（同工具輸入的上限），Edit／MultiEdit／Write 的對照圖與標題用 |
| `ChatDesktop.isClearing` | 引擎 | 桌面專用 | `/clear` 之後、接班的對話還沒有 session id；這時 `ChatDesktop` 已經是接班者的（組織、用量、還在跑的任務照舊，計畫與 context 清掉），`Conversation::desktop()`、`tasks()` 也一樣 |
| `ChatDesktop.lacksTools` | 執行者：開對話時 `mcp/session.rs`（Claude）、`mcp/codex/servers.rs`（Codex）說工具沒準備好 | 桌面專用 | 這段對話沒接上 Claude Manager 的工具；關掉再打開就會接上（`docs/mcp.md`〈`claude` 工作階段的設定〉、`docs/codex.md`〈對話用得到的工具〉） |
| `DesktopTask.isStopping`、`DesktopTaskStep.endedAt` | 引擎：`stopTask` 等 CLI 回答時；子代理的步驟結束時 | 桌面專用 | |

- **把關**：服務送給每位檢視者前呼叫 `redact_for(那位檢視者的 capabilities)`（`ChatItem`、`ChatEvent`、`ChatEventBatch`、`ChatSnapshot`、`ChatOpened`、`ChatItemsPage`、`ChatCommandResult` 都有），串流則經每位檢視者一個的 `StreamRedaction`；有 `terminal` 時什麼都不動。沒有 `terminal` 時拿掉：`ref`（人說的話的，和 `codex_plan_go_ahead` 參數裡的）、思考的內容（串流片段變空字串）、工具的 `input`／`output`／`outputTotal`／`detail`、斜線指令輸出的 `text`、背景任務結果的 `summary`、子對話卡片的 `prompt`；權限卡的 `detail` 保留（手機要知道自己核准什麼）。`chat.itemText` 依 `ItemBody::is_text_for` 只給人說的話、Claude 的回覆、權限卡與計畫。完整的「手機看得到／看不到」清單在 `docs/protocol.md`〈daemon 執行的對話〉。權限卡的原始輸入、背景任務、用量等一律只放 `ChatDesktop`，手機的串流沒有它，不靠把關。
- **回答的 label**：daemon 送 bridge `answer` 時帶 `label`＝這個回答的合約 JSON（太長時 `other` 與 `note` 各截到放得下、後面加「…」，連一個字都放不下才拿掉，再放不下就不帶；`terminal` 不帶），bridge 在 `answered` 原樣送回。重播時讀得回來而且和卡片、decision 對得上，就是完整的回答（問題的選項、計畫核准後的模式、權限的選項與 note）；讀不回的字放 `Answered.label`；是 JSON 卻對不上的不採用。`by` 重播時一律是 `unknown`（檢視者的名稱不送進 Linux）。
- **縮圖不保證**：項目與佇列的 `ChatImage.thumbnail` 仍可省略（紀錄裡的圖、解不開的圖都可能沒有）。檢視者沒有縮圖時畫一個佔位圖，要看時以 `chat.image` 拿原圖；自己送的圖用本機預覽。不在合約保證縮圖，因為 daemon 不一定解得開每張圖。
- **接上的部分**（第 2 階段整合）：畫面判讀（`watch/facts.rs`）在快速模式被拒時送 `Observation::FastRefused(第一句)`。daemon 的 `worktree.rs` 送 `Fact::StartedInWorktree` 時帶 `base`（開始時選的，只有新建的 worktree）與 `defaultBranch`（執行者在 `hello` 後以 `repo_info` 問，那一列最多等 10 秒）。

## 對照表

| 現在（bridge） | 提議 |
|---|---|
| `user`、`user_ref` | `ItemAdded User`（以 key 對上佇列項目）；`user_ref` 到了再送 `ItemChanged User`，帶 `ref`（只給有 `terminal` 的檢視者，倒回與分岔用） |
| `turn_start`／`turn_end` | `StatusChanged(replying)`／`ItemAdded TurnEnd`（帶 CLI 給的 `costUsd`）＋`StatusChanged`（`isUnseen`），error、aborted 加 `Notice`，開著的工具改 stopped／error 並記 `endedAt`、卡片 `Cancelled`；帶 `isCut` 的（Claude Code 自己切斷的，沒有人按停止）不加 `TurnEnd` 也不加 `Notice`，照樣算回覆中，等下一輪；20 秒沒有下一輪才當成 error 收尾 |
| `text`、`thinking` | 第一片 `ItemAdded`，之後 `TextAppended`；下一段、工具或 `turn_end` 到時送全文 `ItemChanged`。⚠ 外掛沒有段落結束事件，要推斷 |
| `tool_start`、`tool_end` | `ItemAdded Tool(running)`／`ItemChanged Tool`，`fileChange` 從 patch 算；子代理的呼叫只進桌面的 tasks |
| `permission`（permission、question、plan）、`permission_cancel`、`permission_settled`、`answered` | `Card(Pending)`（suggestions 依 `cc/permission/suggestions.ts` 轉成選項；權限卡的原始輸入與 `canRemember` 只在 `ChatDesktop.cards`）→ `Answered`（`answered` 的 `decision` 與 `label`，重播也成立：daemon 送 `answer` 時把整個回答以合約的 JSON 放在 `label`，重播時讀回完整的回答；不是它給的 label 放進 `Answered.label`）／`InTerminal`／`Cancelled`／`Settled`；`permission_cancel` 的 `reason: expired`（等太久，外掛或橋接收回）與 `answer_refused`（橋接不收的遲到回答）→ `InTerminal {isExpired: true}`，連同 daemon 自己已記成 `Answered`、橋接沒收下的那張，並把對話的需要設成 `terminal {isExpired: true}` |
| `permission`（session）、`app_request` | `Card SubSession`（每位檢視者都有，手機要 `subSessions`）／daemon 自己回答：規則在 `cm-daemon` 的 `chat/sub_sessions/`（2026-12-05 從 `cc/subSession/` 搬進來，見 `remote.md`〈子對話（P3）〉） |
| `attention` | `StatusChanged(need: Terminal)`。⚠ 手機無法處理 |
| `step` `model` `effort` `models` `modes` `fast` `output_style` `ultracode` | `ControlsChanged`（後四種只給桌面）。`model` 的 `isAuto`（外掛 0.1.30 起）：Claude Code 自己換的，不是誰選的 |
| `plan` `agent_*` `task_*` `tasks_inflight`、`tokens` `usage` `context` `commands` `mcp` `cwd` `agent_worktree` `company_announcements` `suggestion` | 桌面專用事件（能力 `tasks`、`desktopControls`） |
| `command_output` | `/clear` → `Cleared {next}`（⚠ 一個 claude 換了 session id）；其他 → `Command`（桌面） |
| `notice`、`gap`／`prompt_filled` `task_stop` `mcp_reconnect`／`ready` `hello` `failed` | `Notice`（gap 另清掉等待中的 handover）／daemon 內部的回答，不進 log／daemon 內部，失敗 → `Ended`＋`failed` |

| 提議指令 | daemon 做什麼 | 終端畫面 |
|---|---|---|
| `Send` 文字、佇列、`now` | 等對話框關上 → `fill_prompt` → PTY Enter（不能填時貼上）；`turn_end` 送下一批；now＝`abort` 再送 | ⚠ 要：PTY 輸入、看有沒有對話框 |
| `Send` 附圖 | bridge `image` → 貼路徑 → 等 `[Image #N]` | ⚠ 要 |
| `Stop`、`Answer` 權限／問題 | bridge `abort`、`answer`（多選以「, 」連接） | 不用 |
| `Answer` 計畫 | 核准：`answer allow`，計畫呼叫結束後 `SetMode(then)`；繼續規劃：deny＋note | ⚠ 核准後切模式要 |
| `SetMode` 一般／進出 `bypass` | Shift+Tab 直到頁尾顯示目標；切換中再收到就改走向新目標，CLI 的循環沒有目標（例如停用了 auto）就停在越過後的模式；從 `dontAsk` 走時第一下就是手動核准，之後回不去；CLI 正在問權限或問題時不按鍵（Shift+Tab 會替人答「允許」），回 `busy`（`reason: inTerminal`）／等這一輪結束，以 `--resume` 重新啟動 claude，log 不中斷 | ⚠ 要／不用 |
| `SetModel`、`SetEffort` | bridge `switch_model`、`switch_effort`；能選的模型與強度是 daemon 給的清單（`docs/engines.md`〈模型與思考強度〉），開始對話時不打任何字去讀，第一則訊息不用等。強度是 CLI 自己的一個小寫字（字母開頭，之後可以有數字、`-`、`_`，最多 20 個字元），不限這版 App 認得的：清單裡任何一列有的都收，其餘拒絕（`invalid_request`）；CLI 說 `auto` 就是交回給模型。別名對上名稱裡有它的模型，清單裡的 id 也對上那一列的 `model`。強度確認框按 1 | ⚠ 確認框要 |
| `StartChat` | 起 bridge 與 claude（`--session-id` `--permission-mode`（`bypass` 是 `--dangerously-skip-permissions`，要 `confirmDangerous`）`--model` `--effort` `--worktree`，桌面分頁照 `worktreeStart`），`hello` 後 `Send` | 同 `Send` |
| `Answer Terminal`（桌面） | 交給 CLI 的對話框 | 要 |

## 手機第一版用到的部分

- **方法**：`chat.hello`、`chat.list`／`chat.listChanged`、`chat.open`／`chat.events`／`chat.close`、`chat.items`、`chat.itemText`、`chat.image`、`chat.addImage`、`chat.start`、`chat.command` 的 `Send` `Stop` `Answer`（權限、問題、計畫）`SetMode` `SetModel`。
- **項目**：`User`、`Assistant`（`isStreaming`）、`Tool`（同 `group` 合成 toolSummary，`fileChange` 畫成 fileChanges）、`Card` 的三種、`Notice`、`TurnEnd`。
- **只給桌面**：`Answer Terminal` 與桌面分頁的 viewer、`worktreeStart` 與分頁的 `host`／`resume`／`size`／`parent`、`chat.desktop` 這種桌面自己的型別、訊息的 `ref`。第二期（2026-12-05）起，手機宣告並拿到能力後也有：Thinking、工具細節、Command、TaskResult、子對話卡片的提示（`fullItems`）；斜線指令（`slashCommands`）、強度（`effort`）、`Unqueue` 刪除（`unqueueDrop`）、`Retry`、整張略過（`skipQuestions`）、子對話卡片（`subSessions`）、以 worktree 開始（`worktreeStart`）；待辦與背景工作、用量／context／MCP、建議的下一句、公司公告、其他模式改由 remote API 自己的 `chat.panel` 給，倒回、分岔、worktree、@ 檔案是 remote API 的新方法（`remote.md`〈第二期契約〉）。
- **app-model 要、電腦版現在給不了**：
  - 照片、切權限模式、計畫核准後的模式都靠讀終端畫面，今天只有前端的 xterm 讀得到。
  - App 關掉時對話照常進行：今天用戶端斷線 claude 就結束（hosting.md）；看沒開著的對話內容也要開分頁、Linux 要開機。
  - 「需要到電腦上處理」：CLI 在終端等聊天沒拿到的東西（MCP 的 elicitation、組織的安全外掛先處理掉的 hook、確認框），app-model 沒有這種狀態。
  - 「這個專案都允許」只有 CLI 這次給了專案範圍的建議才有；選項要照卡片給的畫。
  - 對話正開在這台電腦自己的 Claude Code 或別的帳號時，要選「前往」那個帳號（開在別的帳號時才有）、「分岔」或「在這裡也繼續」，app-model 沒寫。
  - 「第一個回答為準、其他畫面收起」：bridge 只做到前半。

## 搬遷順序（第二階段）

| 順序 | 搬進 `cm-daemon/src/chat/` | TS 行數 | 風險 |
|---|---|---|---|
| 1 | 線路檢查：`protocol.ts` 996、`historyProtocol.ts` 267、`worktreeProtocol.ts` 208、`mcpProtocol.ts` 124、`toolDetail.ts` 179、`permission/suggestions.ts` 178 | ≈ 2,000 | 低：純函式；`protocol*.test.ts` 約 900 行當規格 |
| 2 | reducer：`chatModel.ts` 1,135、`tasks/taskModel.ts` 558、`turnSummary.ts` 86、`toolSummary.ts` ≈ 150；標題已有 Rust 版（`cm-conversations/src/title.rs`） | ≈ 1,950 | 中：先拆出畫面狀態；`chatModel*.test.ts` 約 1,700 行當規格 |
| 3 | 宿主：`bridgeSession.ts` 819 的啟動參數、ready／hello、回答等待、handover | ≈ 800 | 高：daemon 要自己持有 claude 的 PTY 與 bridge 通道（hosting.md） |
| 4 | 終端操作：`composerSend.ts` 171、`queue/waitingQueue.ts` 160、`modeControl.ts` 95、`modeFooter.ts` 25、`plan/planFollowUp.ts` 106、`terminalConfirm.ts` 122、`modelDialog.ts` 152、`ultracodeControl.ts` 155、`sessionModes.ts` 160、`effortSwitch.ts`＋`modelSwitch.ts` 100 | ≈ 1,250 | 最高：daemon 要從畫面讀字（沿用 hosting.md 第 1 階段的 `vt100` 畫面），CLI 改版就可能壞 |
| 5 | 歷史解析：`guest/history.py` 的時間線部分（642 行 Python）移到 `cm-conversations` | ≈ 450 Python | 中：bridge 那份退役前兩份要一致 |
| 6 | 留在前端、改呼叫 daemon：`subSession/` ≈ 1,700、`worktree/` ≈ 2,000、rewind、branch、tasks 面板、斜線指令、@ 提及 | — | 第二階段之後 |

第 3 步之後前端只留一個小的檢視者 reducer（套用 `ChatEventBody`，約 300 行）與畫面狀態，`chatStore.ts` 的 `receive` 改吃 `chat.events`。

## 已決定（2026-11-21）

五項都採推薦的做法：1 送訊息仍在 PTY 打字並由 daemon 讀畫面（A）；2 只要有聊天檢視者，卡片就留在聊天，要在終端機回答得明確按「在終端機回答」（A，產品負責人定案）；3 對話的身分是 Claude Code 的 session id（A）；4 列表狀態照 A，並加上「需要到電腦上處理」；5 沒開著的對話由 Rust 在主機讀（A）。

## 待決定（原始選項）

1. **送訊息走哪條路。** A：維持在 PTY 打字（外掛填框＋Enter、貼圖片路徑），daemon 從 hosting.md 的 `vt100` 畫面讀字；保留 `/rewind` 檢查點、@ 提及、附圖、斜線指令，但 CLI 改版容易壞。B：改用外掛的 `$.prompt.submit`；不必讀畫面，但沒有檢查點、不展開 @、不能附圖（`cc/composerSend.ts:12-17`），手機的照片做不到。**推薦 A**：切模式與確認框本來就要讀畫面。
2. **多個檢視者時卡片歸誰。** A：只要有任何聊天檢視者（手機也算），卡片就留在聊天；桌面切到終端機不再自動交出，要按「在終端機回答」；手機上的卡片不會無故消失，但桌面的人要明確交出。B：照現在，桌面一切到終端機就交給終端（`guest/bridge.py:198-215`）；桌面行為不變，但手機常常回答不了。**推薦 A。**
3. **對話的身分。** A：Claude Code 的 session id，`/clear` 或分岔後是新的一段，舊 log 以 `Cleared {next}` 結束；和列表、標題、刪除一致，但同一個 claude 會換 id，daemon 要把檢視者搬過去。B：daemon 自己的對話 id，底下可換多個 session；檢視者不必搬，但標題、刪除都以 session id 為鍵，要多一層對應。**推薦 A。**
4. **列表狀態的定義。** A：`idle`＝claude 開著、等你；`finished`＝沒開（只有紀錄）；`failed`＝最後一輪出錯或 claude／bridge 異常結束；另有 `isUnseen`；CLI 在終端等聊天拿不到的東西也算「需要你」並說明要到電腦上處理。B：`finished`＝這一輪結束還沒看、`idle`＝看過；接近分頁的「未看」標記，但分不出開著和沒開著。**推薦 A**，並在 app-model 加上「需要到電腦上處理」。
5. **沒開著的對話怎麼讀內容。** A：把 `history.py` 的解析移到 Rust（`cm-conversations`），同步開著時在主機讀，只在 Linux 的走查詢 helper；手機看最近的對話不必開機，但要移植約 640 行、bridge 那份退役前兩份並存。B：照現在經 bridge 讀，daemon 為此啟動一個 bridge；不寫新程式，但看歷史就要開 Linux（約 20 秒），帳號停著時手機什麼都看不到。**推薦 A。**

**尚未確認**：手機經中繼的單則訊息上限（這裡假設至少 64 KiB，見 hosting.md）；以空白開頭能否讓 `/` 不被當成斜線指令（所以這裡改成直接拒絕）；`text` 段落的結束點只能從後續事件推斷，沒在真實工作階段驗證。
