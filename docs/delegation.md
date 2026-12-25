# 協作的底層

誰做、等什麼、怎麼合併，都在 `docs/crew.md`。本文是它底下的部分：自動共用資料夾、這台電腦上的 agent、即時過程、額度，以及這台電腦的資源。

2026-12-02 移除了舊的協作後端（主帳號＋協作對象、角色團隊、自動調度）。它的設計文件 `docs/role-teams.md`、`docs/team-dispatch.md` 與本文原本的其他章節一起刪除，要查就看 git 歷史；舊資料表留著給轉換讀（`docs/data-model.md`〈舊協作的資料表〉）。

## 自動共用資料夾（2026-11-23）

使用者決定（一則使用者回報之後）：多個帳號協同開發時自動共用資料夾，不再讓使用者手動共用。

- **何時**：帳號成員開始做任務之前（`crew/git/state.rs`），以及帳號接手駕駛員對話之前（`crew/lead/share.rs`）。這台電腦上的 agent 不經過帳號的 Linux，不需要。
- **共用什麼**：專案那個共用資料夾紀錄本身，不往上層擴大，也不碰家目錄或其他資料夾。帳號沒有它時加上（可以修改）；只能讀取時改成可以修改（使用者決定：協作需要改檔）。已經可以修改時什麼都不做，所以不會重複。
- **檢查**：沿用共用資料夾的規則與狀態（`sharing::unusable`：規則不允許、不在這台電腦、已換成別的資料夾、打不開都不共用），不能共用時任務不開始並說明原因。git 防護跟著 `folder.changed` 事件更新可以修改的帳號，和使用者共用時一樣。
- **生效**：共用後立刻重新計算所有帳號的資料夾（`sharing::sync`）：執行中的帳號立刻掛上，停止的帳號下次開機帶上；接著才開機（帳號沒在執行時）。
- **記下是哪次協作**：`folder_access` 的 `task_change`（`shared`／`writable`）、`task_leader`（駕駛員的帳號；駕駛員不是帳號時就是這個帳號自己）、`task_job`（任務或目標的 id）、`task_label`（當時的標題）、`task_at`（migration 0053）。`folder.list` 的 `FolderView.sharedForTasks` 帶出來，〈共用資料夾〉的列表寫「X 的權限由協作自動加上」，資料夾設定裡每個帳號底下寫是哪個任務，四種語言。daemon 的記錄：`a task changed an account's access to a folder so it can work there`（folder、instance、leader、job、label、change）。
- **之後**：自動共用的存取保留，之後的協作不用再共用。使用者手動移除後，標記一起消失，下一次協作會再自動加回。使用者在資料夾設定裡改「只能讀取」時，「改成可以修改」的標記清掉（使用者的決定為準）；下一次協作仍會再改成可以修改並重新標記。備份還原不保留這些標記（還原只帶回誰可以存取、是否唯讀）。
- **驗證**：`tests/task_sharing.rs`（fake harness：沒共用的帳號自動共用、第二次不重複、只能讀取的帳號改成可以修改、使用者改回唯讀時標記清掉、資料夾換成別的時回絕）；`cm-store` `tests/repositories.rs`；前端 `features/folders/FolderSheet.test.tsx`、`access.test.ts`。

## 同時進行的任務

每個帳號一個設定（`instances.task_limit`；App 在帳號設定的「一般」頁，CLI 是 `cm edit <帳號> --task-limit auto|N`，1–1024）。

- **自動**：沒有自己的上限。Claude 自己開的子對話照原本的上限：每段對話 8 個、每個帳號 12 個、10 分鐘 8 次、深度 6。
- **設為 N**：開新的子對話時，背景服務（`chat/sub_sessions/`，2026-12-05 從 App 搬過去）以還沒結束的子對話加上這個帳號進行中的協作工作計算，合計不超過 N；每段對話與每個帳號的子對話也都改成 N、10 分鐘 max(8, N) 次。協作工作是進行中的任務（帳號的 Claude 與 Codex 合起來算，`Crew::working_in`）和它的駕駛員對話；任務做完、在等或在問的時候不佔位置。
- 協作的派工不看這個設定，只看成員卡的席位（`docs/crew.md`〈席位〉）。使用者自己開的對話、終端機都不算。

## 這台電腦上的 agent（2026-11-13）

使用者決定：
- 協作除了帳號，再加上這台電腦（Mac／Windows）上使用者自己登入的 agent：Codex CLI、Claude Code CLI、Gemini CLI、Antigravity CLI、目錄裡的 CLI（〈agent CLI 目錄〉），以及使用者登記的自訂指令。
- 遠端伺服器與雲端（Codex Cloud 等）之後再做。
- 權限：全自動、不設限。agent 以使用者的身分在這台電腦上執行，用各自「不詢問、不沙盒」的模式。

### 登記

- 協作頁的專案設定裡按「新增 agent」。
- daemon 從使用者登入 shell 的 PATH 偵測 `codex`、`claude`、`gemini`、`agy` 與〈agent CLI 目錄〉裡的 CLI，並顯示版本；使用者也可以手動選程式路徑。
- 自訂指令要填：程式路徑、固定引數。任務文字一律從 stdin 傳入；模型寫在固定引數裡，登記時帶 `model` 會被拒絕。
- 每個 agent 有名稱，同類型的可以登記多個，例如兩個不同模型的 Codex。
- **模型與強度只來自 agent 本身**：登記時的 `model`、`effort` 必須是 `team.agentOptions` 讀到的（Codex 的 `app-server` `model/list`、Claude Code 的 `initialize`、Antigravity CLI 的 `agy models`，快取 5 分鐘），清單讀不到時只接受空白（用 agent 自己的預設）。Gemini CLI 沒有清單，`model`、`effort` 都必須空白。Claude Code 清單裡的 `default` 代表它自己的預設：選它時不帶 `--model`。目錄 CLI 例外：模型可以手填（〈目錄 CLI 的模型與推理強度〉）。
- **移除 agent**：它的任務在跑時拒絕。
- **檢查**：`--version` 與登入檢查各最多 10 秒，輸出只留 16 KiB、整個程序群組在結束時一起結束。Codex 以 `codex login status` 的結束碼判斷登入，Claude Code 以 `claude auth status --json` 的 `loggedIn`；Gemini CLI 與 Antigravity CLI 不檢查。自訂程式只看檔案，不執行。偵測略過指向 Claude Manager 自己的 `cm` 的 `claude`。檢查沒有問題時，用量上限的休息一併結束（讓下一個任務先試）。

### 執行

- **worktree 與分支**：git 在專案的 git 帳號的 Linux 執行；agent 直接用 worktree 的主機路徑工作。
- **程序**：
  - daemon 以使用者的登入環境啟動 agent，cwd 是 worktree。
  - Mac 用獨立的程序群組。Windows 用 job object；daemon 的環境變數有限，程式路徑在登記時就解析成絕對路徑，必要的使用者環境另外補上。
- **協作說明怎麼給**：Claude Code 用 `--append-system-prompt`；其他沒有對應的旗標，說明放在 stdin 的任務前面（`<說明>\n\n## Task\n\n<任務>`）。接續對話時不重送；自訂程式與目錄 CLI 每次重跑都重送，並附上一次的報告。
- **輸出解析**：每種 agent 有自己的事件解析，產出同樣的步驟、工作階段 id、模型與最終報告；解析時對每一行與總量都設上限。Codex 的任務走 `codex app-server`，開不起來才用下表的 `codex exec`（`docs/crew.md`〈執行〉）。
- **推理強度**：Claude Code 與 Antigravity CLI 加 `--effort <強度>`；Codex 加 `-c model_reasoning_effort="<強度>"`。目錄 CLI 照目錄寫的方式。Gemini CLI 與自訂程式帶了強度就拒絕（`invalid_request`）。
- **git 身分**：repo 自己的 `user.email` 問 git 帳號 Linux 的 `git config --local`；使用者的全域設定只讀檔（`~/.gitconfig`、`$XDG_CONFIG_HOME/git/config` 與 include，include 的條件一律當成立），daemon 不在這台電腦上執行 git。登入環境有 `GIT_AUTHOR_EMAIL` 或 `EMAIL` 也算有。都沒有時才加「<agent> (Claude Manager)」與 `<slug>@claude-manager.invalid`。
- **worktree 的 `.git` 改成相對路徑（所有平台、所有任務）**：Linux 的 git 在 worktree 的 `.git` 檔寫的是 Linux 路徑（Windows 上是 `/mnt/cm-host/…`），這台電腦上的 git（agent 的、使用者自己的工具）看不懂。`git worktree add` 成功後，在建 worktree 的那個 Linux 把它改成 `gitdir: ../../../.git/worktrees/<名稱>`；兩邊的 git 都從 `.git` 檔所在的位置解讀相對路徑，Mac 的 git 防護也這樣解讀。只動 `<儲存庫>/.claude/worktrees/cm-…` 裡那一個 `.git` 檔，而且只在它是一般檔案（不是 symlink）、指向儲存庫自己的 `.git/worktrees/` 時才改；`.git/worktrees/<名稱>/gitdir` 的反向連結保持 git 寫的樣子（Windows 上在這台電腦執行 `git worktree prune`，或三個月後的 `git gc`，會把它當成不存在而清掉）。改不成時只記 log，任務照常（Mac 上原本的連結也能用）。單元測試以真的 git 確認改完後 `git status`、`rev-parse` 照常，反向連結與其他檔案不變。
- **未 commit 的檔案不算行尾差異**：agent 在 Windows 上以 git 的 `core.autocrlf` 寫出 CRLF 檔案時，Linux 的 git 不知道這個設定，`git status` 會把只有行尾不同的檔案當成已修改。「有未 commit 的變更」改成：`git status --porcelain` 的結果中，只標成修改（` M`、`M `、`MM`）的檔案要在 `git diff --numstat --ignore-cr-at-eol HEAD` 仍有行數變動才算；刪除、新增、改名與未追蹤的檔案照算；沒有只標成修改的檔案時不跑 `git diff`。只有行尾不同時，`git worktree remove` 仍需要 `--force`，daemon 會自動加上，不需要使用者選 `force`。
- **程序樹**：Codex 把每個指令放在自己的程序群組或工作階段，只對 agent 的群組送訊號會漏掉它們。Mac 上 daemon 每秒與送訊號前依父程序記下 agent 的所有後代；取消、逾時、強制結束與 agent 結束時，對仍在執行的後代（及它們領頭的群組）也送訊號，之後補掃最多 3 次。要它停在這一步結束時的 SIGINT 只送 agent 的群組。Windows 的 job 不允許 breakaway，所有後代都在裡面，結束 job 就全部結束。
- **進度的寫法**：Codex 的 `command_execution` 寫成 `Bash <指令>`（去掉外層的 `/bin/zsh -lc "…"`），`file_change` 寫成 `Edit <路徑>`（多個檔案時加 `(+N)`），`mcp_tool_call` 寫成 `mcp__<伺服器>__<工具>`，`web_search` 寫成 `WebSearch <查詢>`；Gemini CLI 與 Antigravity CLI 的工具名稱換成 Claude Code 的（`run_shell_command`、`run_command`→`Bash`，`write_file`→`Write`，`replace_file_content`→`Edit` 等），Antigravity 的參數名稱也換成 Claude Code 的（`CommandLine`→`command`、`Path`／`TargetFile`→`file_path`）。Codex 的 `item.completed` 裡 `type: error` 的項目（例如設定警告）不算失敗；頂層的 `error` 與 `turn.failed` 才用來說明失敗原因。Codex 的事件沒有模型。
- **太久沒有動靜**（`team/watchdog.rs`）：任何輸出（stdout、stderr）都算進度。步驟之間安靜 15 分鐘、步驟中（工具呼叫開始了、還沒有結果）45 分鐘只告訴駕駛員一次，不結束任何東西：編譯或等別的機器可以安靜很久，結束會弄掉它在等的東西（`docs/crew.md`〈執行〉）。一有輸出就重新算。沒有任務時間上限（2026-11-19，使用者決定）。
- **Windows**：agent 以 `CREATE_NO_WINDOW` 啟動，沒有主控台可收 Ctrl+Break；要它停時等這一步結束再結束整個 job。只在 Mac 上編譯與以 `cargo xwin check` 檢查過，沒有實測。
- **system.reset**：所有 agent 一起清掉，進行中的任務被結束，送一則空的 `team.agents`。

#### 各 agent 的實際旗標

| agent | 新任務 | 接續 | 這台 Mac 上確認的 |
|---|---|---|---|
| Codex | `codex exec --json --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check -C <worktree> [-m <模型>] [-c model_reasoning_effort="<強度>"] -` | `codex exec resume --json --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check [-m <模型>] [-c model_reasoning_effort="<強度>"] <thread id> -`（`exec resume` 沒有 `-C`，靠 cwd） | codex-cli 0.163.0：`exec --help`、`exec resume --help` 的旗標；以假的暫存 repo 跑過一次真的 `codex exec`（一句提示），事件格式就是 `team/agents/codex_tests.rs` 的紀錄；`login status` 登入時結束碼 0。`exec resume` 沒有實際跑過 |
| Claude Code | `claude -p --output-format stream-json --verbose --permission-mode bypassPermissions [--model <模型>] [--effort <強度>] --append-system-prompt <說明>` | 同上加 `--resume <工作階段 id>` | 2.1.323：`--help` 列出這些旗標與 `auth status --json`（只讀 `loggedIn` 這個欄位）。沒有在這台電腦上以 agent 身分跑過任務 |
| Gemini CLI | `gemini --output-format stream-json --yolo [--model <模型>]`，任務從 stdin（stdin 不是終端機時為非互動模式） | 同上加 `--resume <工作階段 id>` | 沒有安裝，依文件與假資料實作，**未驗證**：旗標、`init`／`message`／`tool_use`／`tool_result`／`error`／`result` 事件的欄位、`--resume` 接受工作階段 id、`--yolo` 下是否另外啟用沙盒 |
| Antigravity CLI | `agy --print= --input-format stream-json --output-format stream-json --dangerously-skip-permissions --disable-slash-commands [--model <模型>] [--effort <強度>]`；stdin 是一行 `{"event":"user","message":{"content":"<說明與任務>"}}` | 同上加 `--conversation <對話 id>` | 1.5.8，實際跑過：`-p` 會把下一個引數當成提示，所以用 `--print=` 搭配 stream-json 輸入（任務放 stdin，不受命令列長度限制）。事件以 `event` 區分：`init`（`conversation_id`；帶 `--model` 時有 `init.model`）、`step_update`（`step_index`、`state` `ACTIVE`／`DONE`、`step_type` `tool`／`agent_response`／`user_input`／`system_message`、`tool_name`、`tool_info.parameters`、`text_delta`）、`result`（`status` `SUCCESS`／`ERROR`、`response`、`error`、`finished_reason`）。改檔、執行指令、`git commit` 的任務完成；`--model gemini-3.8-flash-low --effort low` 被接受。SIGINT 在 1 秒內結束（結束碼 1、`finished_reason: interrupted`），一併結束它正在跑的指令；之後 `--conversation <id>` 接續同一個對話、記得先前內容。`--disable-slash-commands` 讓任務文字不會被當成 slash command 或 skill 展開（例如會耗用大量額度的 `/swarm`） |
| 自訂 | `<程式> <固定引數…>`，stdin 傳入 | 沒有；重新執行 | 以假程式測試 |

- **Antigravity 的模型與強度**：`agy models` 每行 `<id><Tab><名稱>`（前面可能有 `Fetching available models...`），沒有標出預設模型；強度取自 `agy --help` 裡 `--effort` 那行括號內的值（1.5.8 是 `low|medium|high|xhigh|max`），每個模型都接受。兩個指令各最多 15 秒，結果一樣保留 5 分鐘。
- **中斷時不留報告**：`result` 的 `finished_reason` 是 `interrupted`（暫停或 Ctrl+C）時不當成結束，任務照暫停處理，下次以 `--conversation` 接續。

每個 agent 都以使用者的登入環境、cwd＝worktree（這台電腦的路徑）、自己的程序群組（Mac）／job（Windows）執行。

### 安全

這是刻意的信任邊界（`docs/security.md`）：駕駛員（在帳號的 Linux 裡）可以要求 daemon 在這台電腦上，以使用者的身分、不設限地執行使用者登記的 agent，等同使用者對那個 agent 的全部權限，包括它自己的登入與雲端帳號。防線：

- 只能執行使用者登記、而且在專案成員卡上的 agent。
- 程式與引數由使用者決定，駕駛員只能給任務文字（stdin）與 agent 自己列出的模型、強度、速度；目錄 CLI 的模型名稱可以是清單沒有的，但只能是一個引數、不能像旗標（〈目錄 CLI 的模型與推理強度〉）。
- cwd 固定是 worktree。
- 有頻率與數量上限。

## 即時過程（`crates/cm-daemon/src/team/live/`，2026-11-17）

這台電腦上的 agent 做任務時，App 看得到它在做什麼；帳號成員是聊天引擎的對話，不經過這裡。存放與分頁在 `crew/transcript.rs`（`crew.taskEvents`）。

- **同一個事件模型**：每種輸出都讀成 `TeamJobItem`（`crates/cm-proto/src/team_live.rs`）：`started`、`message`、`delivery`、`text`、`thinking`、`tool`／`toolResult`（工具名稱與參數一律用 Claude Code 的寫法）、`todos`、`output`、`notice`、`finished`。
  - 這台電腦上的 Claude Code：stream-json 的 `system/init`、`assistant`（文字、thinking、tool_use，`TodoWrite` 另外成為 `todos`）、`user` 的 tool_result（文字與圖片數）、`result`（時間、token）。子代理的內容帶 `parent`。
  - Codex：`thread.started`、`agent_message`、`reasoning`、`command_execution`（`Bash`，含輸出與結束碼）、`file_change`（`Edit`，只有路徑與種類，Codex 不給內容）、`mcp_tool_call`、`web_search`、`todo_list`、`error`、`turn.completed`／`turn.failed`。
  - Gemini CLI（未實測）：`init`、`message`（片段以 `group` 串起）、`tool_use`／`tool_result`、`error`、`result`。
  - Antigravity CLI：`init`、`step_update` 的工具步驟（開始時一筆 `tool`，結束時一筆 `toolResult`）與 `agent_response` 的 `text_delta`、`result`（中斷時不算結束）。
  - 自訂程式與目錄 CLI：stdout 每一行是 `output`；所有 agent 的 stderr 也是 `output`（`stderr`）。
- **不記錄的東西**：環境變數、協作說明（system prompt）、`init` 的其餘欄位都不記。文字一律去掉控制字元；終端機的 OSC（連結、標題、剪貼簿寫入，以及帶登入 token 的 7701）與其他控制序列整段去掉，只有工具輸出與程式輸出保留顏色（SGR）。
- **上限**：訊息、思考、報告 64 KiB；工具結果 24 KiB（保留頭尾並標出省略字數）；工具參數裡每個字串 16 KiB、每層最多 200 項、深度 8；程式輸出每行 4 KiB，連續的行合併成一筆（最多 16 KiB）；一筆事件寫檔時超過 256 KiB 再縮。
- **儲存**：事件依任務編號 `seq`（整個任務從 1 起算，跨執行與 daemon 重啟遞增），約每 250 毫秒附加到專案的逐字稿檔案 `<任務>.events.jsonl`。檔案超過 10 MiB 時改名為 `<任務>.events.old.jsonl`（取代更舊的那份），所以每個任務最多約 20 MiB。daemon 重啟後從檔案讀回，編號接著往下。
- **圖片**（`crew.addImage`）：限制同對話的輸入框（PNG、JPEG、GIF、WebP，最多 5 張、每張 8 MiB）。PNG／JPEG 去掉中繼資料重新編碼、長邊縮到 2000 px。收得下圖片的 agent 直接收，其他的存成 worktree 裡的 `.cm-attachments/<訊息>-<n>.<副檔名>`（資料夾內的 `.gitignore` 是 `*`，git 看不到），訊息裡列出路徑讓它自己開；遇到 symlink 一律拒絕。

## 建立與清理 worktree（`team/worktrees.rs`、`team/git_aside.rs`，2026-11-25）

經共用資料夾建檔每個約 13 ms（Mac 上不到 1 ms），同一個倉庫的 `git worktree add` 可能要好幾分鐘。

- `git worktree add` 與 `git worktree remove` 最多 10 分鐘（`WORKTREE_LIMIT`）；其他 git 指令 60 秒。逾時先送 kill 再放手，不讓 git 在背景繼續寫。
- **平行 checkout**：建 worktree 的那一個指令帶 `git -c checkout.workers=8`，不寫進任何 git 設定。
- **排隊**：同一個儲存庫一次只建一個，整台電腦同時最多建 2 個（`MAX_MAKING`，帳號與本機 agent 合計）；依到達順序，排在前面的在等忙的儲存庫時，後面別的儲存庫可以先用空出的名額。
- **快速清理**：在 Linux 裡把 worktree 裡除了 `.git` 以外的東西改名搬進旁邊的 `.claude/worktrees/.cm-task-aside.<worktree 名稱>.<亂數>`；再看一次有沒有未 commit 的變更或搬開之後才寫進去的，有就全部搬回去；`git worktree remove --force` 拿掉只剩 `.git` 的 worktree（不用 `prune`，Linux 看不到使用者在共用資料夾外的 worktree，會把它們清掉）；搬開的東西由 Linux 先改名成 `.cm-task-gone.<worktree>.<亂數>`，改名不成就隔 1 秒再試，共 3 次，還是不成就在裡面放一個 `.cm-task-gone.<亂數>` 標記；然後由這台電腦在背景刪（`team/clearing/`）。Windows 上這一版仍照舊由 Linux 刪（`DELETES_HERE`）：這台電腦刪的步驟還沒在真的 Windows 上跑過，測過才打開。經共用資料夾刪一個檔案要好幾個請求，Windows 上刪一個 worktree 要幾十萬個 SFTP 請求，那幾分鐘裡那個 Linux 其他的檔案操作都得排在後面；這台電腦刪一個檔案只要一步。這台電腦刪的規矩：從根目錄一層層打開到儲存庫的 `.claude/worktrees`，路上有連結（Windows 上還有 junction 與其他 reparse point）就不刪；只刪名字是 `.cm-task-gone.cm-….<亂數>` 的，或裡面有標記的 `.cm-task-aside.cm-….<亂數>`；每一步都從開著的資料夾做，連結只刪連結本身，從不跟進去；Windows 上唯讀檔照刪、長路徑寫成 `\\?\…`，開著的資料夾不讓別人改名或刪掉。標記最後才刪。刪不掉的（Windows 上被防毒或別的程式開著）隔 0.5、1、1.5、2 秒再試，還是不行就留到這個儲存庫下一次清理。同一個儲存庫一次只刪一個資料夾；Claude Manager 結束時，正在刪的停在下一個檔案之前。這台電腦打不開的（例如在 Linux 自己磁碟上的儲存庫）照舊由 Linux 以 `setsid -f` 另開的程序刪：標記最後才刪，資料夾刪不掉時每 2 秒再試，最多 5 次。搬不回去的改名成 `.cm-task-kept.<worktree>.<亂數>`，從不刪；全都搬回去之後空下來的搬開處直接刪，刪不掉就留著，下次當空的刪。同一個儲存庫一次只做一個清理。
- **沒做完的清理**（`team/leftovers.rs`）：搬開之後 Linux 停了或 Claude Manager 結束，檔案留在搬開處。同一個儲存庫下一次清理開始時：git 還列著那個 worktree 就搬回去，已經不列的就刪掉；空的在這台電腦直接刪，有標記的只刪不搬回。看 git 列不列由這台電腦讀 `.git/worktrees`（`docs/crew.md`〈git〉）。從不依時間刪。
- daemon 不在 Mac 上對共用資料夾跑 git（`docs/git-guard.md`）。

### 固定參數的 git 指令

合併與落地（`team/integration/commands.rs`）的每個指令都經 argv、不經 shell 字串，前面一律加 `-c core.hooksPath=/dev/null`（儲存庫的 hook 不在 git 帳號的 Linux 執行）。參數只會是：由 `rev-parse` 讀回、驗過是 40／64 位十六進位的 commit；daemon 產生或驗過的分支名；daemon 算出的路徑；daemon 組的 commit 訊息。Linux 的 git 沒有身分時帶 `GIT_AUTHOR_NAME`／`GIT_COMMITTER_NAME=Claude Manager`、`…_EMAIL=integration@claude-manager.invalid`，不改 git 設定。殘留：儲存庫自己設定的 merge driver、filter 仍由 git 照它的設定執行，同使用者自己合併時。

## 帳號暫不接單

- **登入失效**：Claude Code 2.1.332 在 Anthropic 以 `invalid_grant` 拒絕續期時清空憑證（或標上 `loginEnded`），`~/.claude.json` 的 `oauthAccount` 仍在。讀登入帳號的腳本（`cm-instance/src/account.rs`）同時讀 `.credentials.json`：`claudeAiOauth` 有 `loginEnded`，或 `refreshToken` 是空字串而 `accessToken` 也沒有值，就多印 `"loginEnded": true`；任何權杖與它的長度都不離開 Linux。`CLAUDE_CONFIG_DIR` 是絕對路徑時兩個檔案都從那裡讀。只有 access token、沒有 refresh token 的不算失效（到期前仍可用）；讀不到憑證檔也不算。
  - `InstanceStatus.signInEnded`（只在 true 時出現）：`signedInAs` 仍是原本的 email。帳號頁那一列的 email 旁換成警告圖示，下方一行說明與［打開終端機］（開一個 Claude 分頁，在裡面 `/login`）。
  - 什麼時候重讀：開機完成、`claude` 工作階段結束、被監控的帳號 Linux 回報登出、聊天分頁的一輪以「未登入」這類錯誤結束。登入連結送出後每 2 秒讀一次、最多 10 分鐘，讀到失效也繼續讀，直到重新登入。
  - 成員的任務怎麼等見 `docs/crew.md`〈失敗〉。
- **記憶體不夠**：開始任務前讀帳號 Linux 的 `MemAvailable`（含 Linux 隨時能放掉的檔案快取）：不到 600 MiB ×（1 ＋ 還沒開出程式的 ＋ 30 秒內開始的）就等（`scheduler/health.rs` 的 `SESSION_MEMORY`；600 MiB 是估計，沒有實測）。和用量表共用同一次讀取（`meters/capacity.rs`，每個帳號最多每 15 秒問一次 Linux），不另外輪詢、不開機、不算活動；Linux 60 秒沒回答就不算數，不擋。每次最多等 1 秒。
- **MCP 連線滿了**：一個帳號「再開一段工作階段的空間」以每段對話的上限 16 條計；開著的連線加上正在連線的（還沒開出程式的、30 秒內開始的各算 16 條）再開一段就超過 128 條時等（規則見 `docs/mcp.md`〈檢查每一個請求〉）。

## 額度（`team/quota/`，2026-11-21）

每個帳號的 5 小時與每週額度，只用 Claude Code 的公開輸出。協作頁、手機的帳號總覽（`docs/daemon-chat/remote.md`〈帳號總覽〉）與協作的排程讀的都是這一本。

- **來源**：聊天分頁的 `cm` 外掛送的 `usage` 事件、被監控席位的 `Usage` 行（`quota/session.rs`）；執行中的 `rate_limit_event`（`@internal` 的欄位不讀）；以上限結束時的訊息（`team/cause.rs`：「5-hour」→ 5 小時；「weekly」「Opus limit」等 → 每週；都沒寫時重置在 5 小時內算 5 小時）。閒置時：協作成員卡上、Linux 正在執行、讀數超過 10 分鐘的帳號，在 daemon 自己的工作階段（`open_service`，不算活動）執行 `claude -p /usage --output-format stream-json --verbose --no-session-persistence --strict-mcp-config`，讀 `usage_report.rate_limits.limits[]`；每個帳號最多 10 分鐘一次、同時兩個，不會為此開機。這個結構化輸出 Claude Code 標為實驗性、只在以 claude.ai 登入的訂閱帳號提供；以長期權杖登入的帳號要等接近或碰到上限時才有讀數（2026-11-21 實測，2.1.327）。
- 沒帶用量百分比的 `rate_limit_event` 不會蓋掉同一個視窗（重置時間差一分鐘以內）先前讀到的百分比。讀數存在 `team_quota`（`0049_team_quota.sql`），daemon 重啟後照樣有效；重置時間過了的讀數不再算數。
- **怎麼判斷**（`quota/book.rs`）：5 小時視窗取 `five_hour`；每週取各個 `seven_day*` 裡不分模型的最滿的一個。任一視窗 `rejected` 就是用完，到它的重置時間。快用完是 5 小時 ≥ 90% 或每週 ≥ 95%（`NEARLY_FULL_*_PERCENT`），只拿來顯示。只算某個模型或家族的每週額度列在後面（`name`、`minutes: 10080`，`quota/scoped.rs`）。
- **重置時間**（`cause::limit_until`）：`7pm (Asia/Taipei)`、`at 3:15 PM`（這台電腦的時區）、`Nov 20, 5pm (…)`、Codex 的 `at Nov 28th, 2026 3:05 PM`、`in 2 days 3 hours`、Antigravity 的 `in 127h14m10s`、Unix 時間。一行的「成功」結果只有 Claude Code 自己的說法（「You've hit your」「usage limit reached」「Not logged in」等）才算上限或未登入。
- API 本身的流量限制（429、`rate_limit_error`、「Rate limit exceeded」）幾分鐘就過去，不算額度用完。
- **現在試試**（`crew.endRest`）：帳號的上限與快用完的讀數改為「尚未讀到」（存進 `team_quota`，重啟後仍是），等它的 Claude Code 再回報。

### 本機 agent 的額度

agent 也有即時讀數（2026-11-30，擁有者決定：有官方或本機來源的用那個，沒有的照 Agent Speed 的做法用 agent 存在這台電腦的登入問廠商）。程式在 `team/agent_quota/`。

| 種類 | 來源（`TeamQuotaSource`） | 多久讀一次 |
|---|---|---|
| Codex | 自己的紀錄 `$CODEX_HOME`（沒有時 `~/.codex`，Windows `%USERPROFILE%\.codex`）`sessions/` 與 `archived_sessions/` 的 `rollout-*.jsonl` 裡 `token_count` 的 `rate_limits`（`codex_records`，只看最近幾天的日期資料夾、只讀檔案新增的部分，每分鐘最多 16 MiB）；`codex app-server` 的 `account/rateLimits/read`（`agent_command`）。`credits` 說還有（或不限）時視窗滿了也不算上限 | 紀錄每分鐘；app-server 每 5 分鐘 |
| Claude Code（本機） | 執行中的 `rate_limit_event`；閒著時 `claude -p /usage`（和帳號同一個指令，加 `--settings '{"disableAllHooks":true}'` 不跑使用者的 hook（組織 managed 設定的 hook 除外）；用 agent 的環境，固定在 Claude Manager 資料目錄裡的 `agent-usage`（0700），免得每次一個新資料夾讓 `~/.claude.json` 越來越大；只問版本 ≥ `ClaudeVersion::MINIMUM`（2.1.325）的，`claude_code`） | `/usage` 每 10 分鐘，只在它沒有執行時 |
| Antigravity | `agy -p /usage --output-format json --print-timeout 90s`（`agent_command`）：版本要 ≥ 1.1.11（問版本最多 10 秒，同一個程式檔只問一次）、標準輸入是空的、在 0700 的私人暫存資料夾、`AGY_CLI_DISABLE_AUTO_UPDATE=true`、`PATH` 前面放會失敗的 `open`／`xdg-open`（`BROWSER` 也指向它）所以不會開瀏覽器、100 秒、輸出最多 1 MiB；不讀別的程序的 CSRF token。**讀額度絕不能開出瀏覽器或登入頁**，而 agy 沒有不登入就能問「登入了沒」的指令或檔案，那些替身也擋不住 LaunchServices、絕對路徑或 Windows 的 `start`／rundll32：所以只在這個 agent 在 Claude Manager 裡最近一次執行以報告或用量上限結束（表示已登入）時才問，休息時也照讀；說未登入的執行或讀失敗就停，直到下一次成功的執行。Mac 與 Windows 相同：Windows 上已登入時的結果由使用者回報確認，agy 1.5.29 跑這個指令約 6.5 秒、結束碼 0，輸出的格式和 Mac 一樣。讀不到時，背景服務的紀錄寫出 `agy's usage was not read` 與原因（找不到程式、版本讀不出或太舊、沒在時限內跑完、報告裡沒有額度） | 最多每 5 分鐘 |
| Gemini CLI | `~/.gemini/oauth_creds.json` 的 `access_token` → `cloudcode-pa.googleapis.com` 的 `loadCodeAssist`、`retrieveUserQuota`；每個模型家族一個一天的視窗（`vendor`） | 最多每 5 分鐘 |
| Kimi Code | `credentials/kimi-code.json` → `api.kimi.com/coding/v1/usages`（`vendor`） | 最多每 5 分鐘 |
| Droid | `FACTORY_API_KEY`（agent 的環境，否則 `~/.factory/.env` 那一行）→ `api.factory.ai/api/billing/limits`（`vendor`） | 最多每 5 分鐘 |
| Qoder | 瀏覽器的 `qoder.com`（或 `.cn`）Cookie → `/api/v2/me/usages/big_model_credits`（`vendor`） | 最多每 5 分鐘 |

- **讀誰**：只讀已登記、而且在某個專案成員卡上的 agent；一個都沒有就什麼都不跑。共用同一個程式或同一份登入的 agent 共用一次讀取。Claude Manager 不替 Antigravity agent 分開登入資料夾：用同一個 `agy` 的 agent 是同一個 Google 登入，讀數與上限時間都一樣。不再是成員的 agent，讀數立刻忘掉。
- **節奏**：讀失敗等 15 分鐘；廠商回 401／403 就停，直到憑證改變。新憑證只解除這兩種等待，從不縮短 5 分鐘；廠商的憑證也最多每 5 分鐘看一次（Qoder 的是 `qoder.com` 那幾筆 Cookie 本身：主機、名稱、到期與存的值，不看資料庫檔案，瀏覽器每幾秒就會改寫它）。廠商的一次讀取最多 60 秒（含鑰匙圈的允許視窗），超過就算失敗、讓出名額；名額都滿時這一輪其餘的等下一輪，不卡住整個讀取。讀數只在記憶體，daemon 重新啟動後各來源重新讀：本機來源立刻讀，廠商等一分鐘後才第一次問，免得一直重啟的 daemon 每次都去問廠商（和鑰匙圈）。
- **擋派工**：已達上限（或用到 100%）休息到 `resetsAt`，它的任務等著（`docs/crew.md`〈失敗〉）。
- **有名稱的視窗**（某個模型或家族的：Antigravity 的 Claude/GPT、Gemini 的 Flash Lite、Claude Code 的 Opus）只在 agent 跑的就是那個模型時才擋：使用者設的模型，沒設時用 agent 自己說的預設（知道的話）；兩者都沒有就只有沒名稱的視窗會擋。每個視窗照樣顯示（`agent_quota/scope.rs`）。
- **確認不了的上限**：一週或更長、已達上限、讀到超過 1 小時、而且之後那個來源再讀都失敗（例如點數用完後 Cookie 也過期了），就不再擋派工；照樣顯示，`isStale` 為真、保留原本的 `observedAt`。5 小時、一天的上限照舊等到重置。
- **憑證**：每次請求前才讀，只留在那次請求的記憶體裡；不寫進 log、不存檔、不放進錯誤訊息、只送去上表那個來源的固定主機（HTTPS、不跟隨轉址、10 秒、回應最多 256 KiB）。不刷新 token。走 agent 自己的網路：agent 環境有 `HTTPS_PROXY`／`ALL_PROXY` 就用它，否則直連，不走帳號的代理。Claude 只用 Claude Code 自己的回報與 `/usage`：從不讀 Claude 的憑證或 `~/.claude.json` 的快取，也不呼叫 claude.ai。
- **Qoder 的鑰匙圈提示**：macOS 上解密 Chrome 系瀏覽器（Chrome、Edge、Brave、Arc、Vivaldi、Chromium）的 Cookie 要讀鑰匙圈的「<瀏覽器> Safe Storage」，macOS 會跳出允許視窗。只有 Qoder agent 已註冊、在某個成員卡上、而且到了讀取的時候才會讀；啟動時與其他時候都不讀，算憑證是否改變也不解密、不問鑰匙圈。整個 daemon 同時只問一次：一個視窗還沒人回答（或螢幕鎖著）時，下一次讀取當作沒有金鑰，不會在後面再疊一個視窗。使用者拒絕的瀏覽器，到 daemon 重新啟動或對 agent 按「現在試試」（`crew.endRest`）之前不再問。Firefox 的 Cookie 是明文，不必問；Safari 不讀（要完整磁碟取用權限）。Windows 用 DPAPI 解開瀏覽器的金鑰，不會跳視窗；Chrome 127 起的 `v20` Cookie 解不開，略過。
- **模擬帳號**（開發與測試的 fake runtime）：只問 agent 自己的程式，不讀 Codex 的紀錄與廠商憑證。

## 這台 Mac 開啟的檔案（2026-11-23）

一則使用者回報：同時跑 14～16 個派工啟動的 Codex 時，整台 Mac 能同時開啟的檔案（`kern.maxfiles`，那台是 122,880）用完，所有程式都打不開檔案，Mac 卡死後重開；診斷包看不出是誰。產品擁有者決定（2026-11-23）做「提早警告並暫停啟動新的」。實作在 `crates/cm-daemon/src/open_files/`，讀數在 `crates/cm-platform/src/open_files.rs`。

- **讀數**：daemon 每分鐘以 `sysctl` 讀一次整台 Mac 已開的檔案（`kern.num_files`）與上限（`kern.maxfiles`），不開檔、不要求權限。需要時再找開最多檔案的前 5 個程式：`proc_listpids(PROC_UID_ONLY)` 只列這位使用者的程序，`proc_pidinfo(PROC_PIDLISTFDS)` 數各自開著的檔案代號；讀不到的（別的使用者、系統保護的程序）略過。只記核心保留的程式名稱（最多 32 位元組）、pid 與數量，不記路徑。同一個開啟的檔案被幾個程序共用時各算一次，所以前幾名加起來可能比 `kern.num_files` 多；root 與其他使用者的程序看不到。
- **判斷**（`level.rs`，數字都是具名常數）：

  | 使用率 | 做什麼 |
  |---|---|
  | ≥ 70 %（`WARN_PERCENT`） | 記錄寫一行警告：使用率、數字與前 5 名（`programs=codex[812]=2400, node[90]=1300, …`）。同一段高峰之後每 10 分鐘最多一次，或比上次記的高 5 個百分點才再記 |
  | ≥ 85 %（`HOLD_PERCENT`） | 暫停在這台 Mac 上啟動新的 agent，記一行；這段高峰第一次暫停時通知小窗說一次 |
  | < 80 %（`RELEASE_PERCENT`） | 解除暫停，等著的任務自動開始；在 80～85 % 之間來回不會一下暫停一下解除 |
  | < 65 %（`CALM_PERCENT`） | 高峰結束，記一行「恢復正常」；之後再升過 70 % 算新的高峰，85 % 時會再通知一次 |

- **暫停什麼**：只擋「在這台電腦的 agent 上開始一次新的執行」（新任務、做完或停下後再傳話、回答後接著做、重試、重啟後接著做都一樣）；協作的任務 `waiting`／`memory`，`short` 是 `files`（`docs/crew.md`〈規則〉），不動成員、不叫醒駕駛員。已在跑的不動。帳號 Linux 裡的工作不受影響（VM 有自己的檔案上限，見 `docs/vm.md`〈共用資料夾〉；用完時協作任務停下的原因是 `open_files`，見 `docs/crew.md`〈停下的原因〉）。實作是 `crew/schedule/memory.rs` 的 `hold_agents`。
- **說明為什麼在等**：任務欄寫「這台電腦開啟的檔案快到上限，降下來就開始」，3 個以上併成一列；駕駛員在 `tasks` 看到 `short_of`。這不算「需要你」。
- **通知**：daemon 送一次 `notice`（`open_files_low`，參數 `percent`、`open`、`limit`、`resumeBelow`、`programs`），通知小窗（`docs/daemon-chat/remote.md`〈桌面的通知小窗〉）說一次。App 十分鐘內都沒開時只有記錄；daemon 重新啟動後，第一段高峰會再通知。
- **診斷包**：「回報問題」多一個 `system-files.json`（`docs/feedback.md`）：最近 3 小時每分鐘的讀數、daemon 啟動以來最滿的一次與當時的前 5 名、收集當下的讀數與前 5 名。記錄裡 70 % 以上的那幾行也在診斷包的背景服務記錄裡，Mac 重開後仍查得到。
- **Windows**：沒有整台電腦共用的檔案上限，這個功能不啟用：不讀、不暫停、診斷包沒有這個檔案。
- 讀數失敗時（不應該發生）記一次警告，暫停狀態維持原樣，等下一次讀到再判斷。
- **驗證**：`open_files/level.rs`（兩級門檻、遲滯、記錄的頻率、每段高峰只通知一次）、`history.rs`（保留的讀數與高峰）、`source.rs`、`mod.rs`（通知的參數）、`cm-platform` 的 `open_files`（在這台 Mac 實際讀）、`tests/open_files.rs`（fake：升降、通知次數、診斷包內容）、`crew/schedule/plan_tests.rs`（agent 等、帳號照開始）、`tests/crew_whole/files.rs`（fake：已在跑的不動、新任務與再傳話都等、80～85 % 之間照等、解除後自動開始並接續同一段對話）。

## 這台電腦的記憶體（2026-11-29）

在一台 18 GB 的 Mac 上：背景服務一重新啟動，排程器在同一輪把 29 個沒做完的任務全部恢復，一秒內在這台電腦開了 22 個 Codex／Antigravity，同時開機 3 個帳號的 Linux（4～6 GB），記憶體用光、Mac 當機。原本只有帳號 Linux 裡面有記憶體檢查（`memory_low`），這台電腦上的 agent 沒有檢查，也沒有數量上限。產品擁有者決定（2026-11-29）「依剩餘記憶體排隊」，已在跑的任務不動。實作在 `crates/cm-daemon/src/team/scheduler/host.rs`，讀數在 `crates/cm-platform` 的 `available_memory_bytes`。

- **讀數**：每一輪排程前讀一次這台電腦現在能直接給出的記憶體。Mac 是空閒頁、可丟掉的檔案快取頁與可清除頁（`vm.page_free_count`、`vm.page_pageable_external_count`、`vm.page_purgeable_count`，乘上 `hw.pagesize`），不算程式佔著、要壓縮或寫進交換檔才拿得回來的部分，意思和 Linux 的 `MemAvailable` 相同；Windows 是 `GlobalMemoryStatusEx` 的 `ullAvailPhys`。讀不到時不擋任何東西。
- **算法**（數字都是具名常數）：可用記憶體先扣掉保留給電腦本身與使用者的份（總記憶體的十分之一，1～3 GiB，`reserve`），再扣掉 1 分鐘內（`WARMUP`）剛開始、讀數還看不出用量的：每個 agent 的執行算 1 GiB（`AGENT_MEMORY`），正在開機或剛開機的帳號 Linux 各算 2 GiB（`LINUX_MEMORY`，最多到它自己的記憶體設定）。同一輪裡每開始一個 agent 的執行再扣 1 GiB，每為任務開機一個停著的帳號 Linux 再扣 2 GiB（同一個帳號只算一次）；剩下的不夠就不再開始，所以一大批任務會分好幾輪、隨讀數慢慢開始。已在跑的 Linux 接任務不另外扣（它裡面有自己的 `memory_low` 檢查）。這台電腦上一個 agent 都沒在跑時，一定讓一個開始，免得被別的程式佔住的記憶體卡死。
- **擋什麼**：只擋新的開始：這台電腦上的 agent、會讓停著的帳號 Linux 開機的任務，以及駕駛員對話要開機的（`crew/lead/memory.rs`）。已在跑的照常做完。
- **說明為什麼在等**：任務的等待原因是 `memory`；記憶體空出來後自己開始。
- **驗證**：`scheduler/host.rs`（保留份、一輪內累計扣除、剛開始的先扣、沒有 agent 在跑時放行一個、同一個 Linux 只算一次、讀不到不擋、這台電腦實際讀得到）、`crew/schedule/plan_tests.rs`、`crew/tests/memory.rs`、`cm-platform` 的 `process_memory`（Mac 與 Windows 實際讀）。

## agent CLI 目錄（2026-11-16）

使用者決定：主流的 agent CLI 都要能在這台電腦偵測到、一鍵加入、接受派工（第一階段）。每個 CLI 用它自己的無人值守模式執行：任務進去、最終結果出來，輸出的最新一行當作目前步驟，和自訂程式相同。完整的轉接（即時步驟、變更檔案、接續對話）是第二階段，只做最常用的幾個；模型與強度在 2026-12-22 先補上，查得到寫法的 CLI 都能選。Codex、Claude Code、Gemini CLI、Antigravity CLI 維持原本的轉接，不變。

### 怎麼運作

- **目錄是資料**：`crates/cm-daemon/src/team/agents/catalog/entries.rs` 每個 CLI 一筆：id、名稱、`PATH` 上的程式名稱、讀版本的引數、可選的辨識字樣、一次無人值守執行的固定引數、任務怎麼給（stdin 或最後一個引數）、執行時另外設定的環境變數、模型與強度怎麼給、舊版的寫法。
- **協定**：`HostAgentKind` 多一種 `cli`；`HostAgent`、`DetectedHostAgent` 帶 `cli`（`AgentCli`：id、名稱、能不能選模型與強度），`NewHostAgent` 帶 `cli`（目錄 id）。`team.agentCatalog` 列出整個目錄，給手動登記的類型選單。資料庫 `host_agents` 多一欄 `cli`（`0030_catalog_agents.sql`，只有 `kind = 'cli'` 有值）。daemon 不認得的 id（例如之後從目錄拿掉的）那一筆不載入，和不認得的 kind 相同。
- **偵測**：先找四個轉接，再依目錄順序找每個 CLI 的程式名稱（Windows 依 `PATHEXT` 試 `.exe`、`.cmd` 等，所以 npm 的 `.cmd` 啟動器找得到，只有 `.ps1` 的找不到）。各程式的 `--version` 同時進行。名稱和其他工具重複的（`dsh`、`goose`、`hermes`、`pi`）要在 `--version` 或 `--help` 的輸出裡看到辨識字樣才列出。
- **執行**：程式＋目錄的固定引數（選了模型或強度時緊接在子指令後面），從不經過 shell；VM 給的任務文字不會變成旗標。說明與任務的寫法和自訂程式相同（`<說明>\n\n## Task\n\n<任務>`），沒有對話可接續，所以追問或繼續時重跑，附上一次的報告。環境是使用者的登入環境，加上目錄指定的變數，`PWD` 改成 worktree（登入 shell 的 `PWD` 是家目錄，OpenCode 會相信它而跑到家目錄去）。
  - 任務走 stdin 時，寫完就關閉 stdin。
  - 任務是引數的 CLI（Cursor CLI、Kimi Code）：Mac 上整段文字是最後一個引數。Windows 上不行（npm 的 `.cmd` 經 Command Prompt，一行不能有換行、最多 8,191 字元；`.exe` 也最多 32,767 字元），改把文字寫進暫存檔（`<任務>-task-*.md`，執行結束就刪除），引數只說「指示與任務在這個檔案，先讀完再照做」。**Windows 上未實測。**
- **報告與失敗**：只讀 stdout；有安靜模式的 CLI 都開著，報告就是最後的回答。非 0 結束是失敗；stdout 沒有內容時，說明改看 stderr 的前 4 KiB（目錄 CLI 與自訂程式都適用）。認得的未登入字樣多了 `no model configured`、`no provider(s) configured`、`no authentication information found`、`[unauthenticated]`、`MISSING_CREDENTIAL`、`no api key`。目錄 CLI 沒有登入檢查（都沒有文件記載、便宜又可靠的指令），也不提供接手指令。

### 目錄

| CLI | 程式 | 無人值守執行（cwd＝worktree） | 不詢問的方式 | 依據 | 驗證 |
|---|---|---|---|---|---|
| Amp | `amp` | `amp -x`，任務走 stdin | 2026-05 的 Neo 起預設就不詢問；使用者自己設了 `amp.permissions` 時照它的規則 | ampcode.com/docs/cli/execute-mode、/news/neo | 文件 |
| Cline | `cline` | `cline -y`，stdin；環境 `CLINE_TRUST_WORKSPACE=1` | `-y`（略過所有核准、跑完這一輪就結束）；3.0.77 起，沒信任過的資料夾裡非互動執行會直接結束（碼 1），要這個變數 | npm `cline` 3.0.74 README、`apps/cli/src/main.ts`；信任資料夾：3.0.77 的 `CHANGELOG.md`、`apps/cli/src/main.ts:868-871`、`apps/cli/src/utils/workspace-trust.ts:15-26` | 文件、原始碼 |
| CodeBuddy Code | `codebuddy` | `codebuddy -p -y`，stdin | `-y`（＝`--dangerously-skip-permissions`） | 騰訊 CodeBuddy Code 文件（2.184.0） | 文件 |
| Crush | `crush` | `crush run -q`，stdin | `run` 自己核准所有權限請求 | `internal/cmd/run.go`、`internal/app/app.go`（0.101.0；更舊的版本子代理會卡在權限詢問） | 原始碼 |
| Cursor CLI | `cursor-agent` | `cursor-agent -p --force --trust --approve-mcps <文字>` | `--force`、`--trust`、`--approve-mcps` | cursor.com/docs/cli/reference/parameters | 文件；stdin 讀任務沒有文件，所以用引數。Windows 只有 `agent.cmd`／`.ps1`，偵測不到，可手動登記（未驗證） |
| DeepSeek Harness | `dsh` | `dsh headless --permission-mode danger-full-access --approval-policy never -`，stdin；環境 `DSH_PERMISSION_MODE=danger-full-access` | 同左（沒設環境變數時沙盒與核准的預設對不上任何預設組合，權限服務不啟動） | 本機 0.2.2-rc.1 的 `--help`、`--dump-config` | 實跑 |
| Factory Droid | `droid` | `droid exec --skip-permissions-unsafe`，stdin | `--skip-permissions-unsafe` | docs.factory.com/cli/droid-exec（1.12.0） | 文件 |
| GitHub Copilot CLI | `copilot` | `copilot --allow-all --no-ask-user -s`，stdin | `--allow-all`、`--no-ask-user` | docs.github.com 的 Copilot CLI command reference（1.0.112） | 文件 |
| Goose | `goose` | `goose run --no-session --quiet --instructions -`，stdin；環境 `GOOSE_MODE=auto` | `GOOSE_MODE=auto`（使用者設成 approve 時，headless 會直接失敗） | 本機 1.52.0 的 `run --help`；`crates/goose-cli/src/session/mod.rs` | 實跑 |
| Hermes Agent | `hermes` | `hermes chat --query-file - --oneshot --yolo --quiet --source tool`，stdin | `--yolo` | 本機 v0.22.2 的 `chat --help` | 實跑成功 |
| Kilo Code | `kilo`、`kilocode` | `kilo run --auto`，stdin | `--auto` | `@kilocode/cli` 7.8.27 的 `run.ts`（OpenCode 1.x 的分支） | 原始碼 |
| Kimi Code | `kimi` | `kimi -p <文字>` | `-p` 本身不詢問（不能再加 `--yolo`） | MoonshotAI/kimi-code 2.6.2 `cli/options.ts`；舊的 Python 版 kimi-cli 已封存，旗標不同 | 原始碼；不讀 stdin |
| Kiro CLI | `kiro-cli` | `kiro-cli chat --no-interactive --trust-all-tools`，stdin | `--trust-all-tools` | kiro.dev/docs/cli/headless（3.4.0；headless 需要 `KIRO_API_KEY`） | 文件 |
| Mistral Vibe | `vibe` | `vibe --auto-approve -p`，stdin | `--auto-approve` | `mistral-vibe` 3.1.2 | 文件、原始碼 |
| OpenCode | `opencode` | `opencode run --auto`，stdin | `--auto` | 本機 1.18.30 的 `run --help`；`run.ts`（1.18、2.3） | 實跑 |
| Pi | `pi` | `pi --print`，stdin | 不需要：Pi 沒有工具核准 | 本機 1.5.0 的 `--help`；pi 的 `main.ts`、`security.md` | 實跑 |
| Qoder CLI | `qodercli` | `qodercli -p --yolo`，stdin | `--yolo` | docs.qoder.com/cli（1.1.90） | 文件；新名稱 `qoder` 可能和 Qoder IDE 的啟動指令同名，所以只找 `qodercli` |
| Qwen Code | `qwen` | `qwen --yolo`，stdin | `--yolo`（不會開沙盒） | Qwen Code headless 文件、`packages/cli/src/config/config.ts`（0.27.4） | 文件、原始碼 |

沒有收進目錄的：

| CLI | 原因 |
|---|---|
| Aider | 不會執行 shell 指令（`--yes-always` 遇到指令一律回答 no），不是自主 agent；沒有 API key 時會開瀏覽器等 OpenRouter 登入 5 分鐘；只能用引數或檔案給任務；2026 年幾乎停止更新。需要時可用自訂指令登記 |
| Augment Auggie | 沒有一次核准全部工具的旗標，`--permission` 的寫法沒有文件；非互動模式可能被合約關閉 |
| OpenHands CLI | README 寫明不再維護 |
| Continue CLI（`cn`） | 儲存庫已唯讀、不再維護 |
| iFlow CLI | 服務已在 2026-04-17 停止 |
| Rovo Dev（`acli rovodev run`） | stdin、結束時機、沒加 `--yolo` 時的行為都沒有文件 |
| JetBrains Junie | 還在 EAP；headless 下的工具核准沒有文件（`--brave` 只限互動模式） |
| Letta Code | 和 Letta 伺服器的 `letta` 指令同名，沒有能驗證的辨識字樣；沒加 `--yolo` 時的行為沒有文件 |
| Devin CLI | 能驗證的資料不夠（任務檔與信任資料夾的組合） |

### 目錄 CLI 的模型與推理強度（2026-12-22）

以前從目錄加的 agent 在成員卡上沒有模型和推理強度，派工時也指定不了。現在查得到寫法的 CLI 都能選，用在 agent 本身、成員卡和駕駛員派工時寫的 `model`、`effort`。

- **能選什麼寫在目錄裡**：每個 CLI 的 `choices` 說它一次執行怎麼收模型與強度，只寫原始碼或官方文件證實的；查不到的不寫、不猜，卡上就沒有那一欄。會改到使用者自己設定的寫法不用，會連密鑰一起印出來的清單不讀。
- **沒選就和以前一樣**：引數與環境變數完全相同，也不多讀一次版本。任務寫的蓋過成員卡，成員卡蓋過 agent 登記的。
- **換了模型，舊的強度就不算**：強度是替當時那個模型選的。派工時寫了別的模型、沒寫強度，成員卡的強度就不帶過去（帳號和每一種 agent 都一樣），`start` 的 `warnings` 會說；目錄裡的 agent 自己登記的強度，也只在用它自己登記的模型時才傳。電腦和手機顯示的強度照同一條規則。Codex、Claude Code、Antigravity 登記時選的強度照舊，換了模型也傳。
- **不收的當場拒絕**：派工、提陣容、加或改成員卡時，寫了那個 CLI 不收的模型或強度就拒絕，錯誤說它收什麼（Cline 不收模型；Amp 的強度要和模型一起寫），免得任務顯示一個根本沒用上的模型。以前存下的卡可能還寫著不收的：派工、移交、分叉時略過，回答的 `warnings` 會說；下次存那張卡時清掉。自訂程式和 Gemini CLI 不在目錄裡，寫了它們不收的不會拒絕，也只在 `warnings` 說（`docs/crew.md`〈派工〉）。
- **模型可以手填**：清單只幫忙選，清單沒有的名稱（使用者自己加的模型、沒有清單的 CLI）直接填。名稱當成不可信的文字：以英數字開頭（所以不會是旗標），只有英數字與 `._:-[]/@+~=,`，最多 128 字元；存檔時不合就拒絕，執行前再檢查一次，不合的不傳、在 log 記一筆。它只成為一個引數、一個環境變數，或暫存設定檔裡的一個 JSON 字串，從不經過 shell（`limits::cli_model`、`catalog/choice.rs`）。
- **名稱對不對由 CLI 說**：登記時不去問清單。多數 CLI 遇到不認得的模型會以非 0 結束，任務失敗，說明就是它的訊息；例外寫在表裡。
- **強度只給它認得的詞**：清單說得出每個模型的強度時，選了模型就只列那個模型的；說不出時列全部，並註明不是每個模型都支援每一級。強度寫在模型名稱裡的（OpenCode 2.x）、兩個寫在同一個檔案的（DeepSeek Harness）、沒有模型就拒絕強度的（Amp），要先選模型才能選強度。
- **讀清單**：`team.agentOptions` 帶 `cli` 時執行表裡的指令：在空的暫存資料夾，不送訊息、不消耗用量，最多 15 秒、輸出最多 8 MiB、最多 3000 個模型，答案保留 5 分鐘。讀不到時說明原因，仍可手填。
- **舊版的寫法**：OpenCode 1.x 與 2.x 的寫法不同，所以選了模型或強度時才先讀它的 `--version`（`older`）；讀不出來就當成最新版。其他 CLI 比表上的版本舊時會說不認得那個旗標，任務失敗；更新它，或把欄位清空。
- **手機**：成員卡的選單只有清單裡的模型，加上這個 agent 登記的那一個；要填別的名稱在電腦上填。

依據都是 2026-12-22 查的原始碼、發布的套件與官方文件，**沒有實際執行過這些 CLI**（不用使用者的帳號去跑）。「級」由低到高；「～」表示中間的都有。

| CLI | 模型 | 推理強度 | 模型清單 | 從哪一版起 | 依據 |
|---|---|---|---|---|---|
| Amp | `--model`，值是 `provider/name` | `--effort`：none～max，依模型；沒有同時給模型就拒絕 | `amp models --json`，有每個模型的強度；要登入、要連網 | 模型與強度 2026-11-13（0.0.1794600035），清單 2026-12-14（0.0.1797278439） | `@ampcode/cli` 0.0.1797912038：程式裡的 `--model`、`--effort`、`models` 三處說明；ampcode.com/docs/model-selector、/docs/cli/execute-mode |
| Cline | 不提供：`-m` 會存進使用者的 `providers.json`，他自己之後也變成用它 | `--thinking`：none、low～xhigh；不會存 | 沒有 | 3.0.0 | npm `cline` 3.0.77：`apps/cli/src/commands/program.ts:39-42`、`:54-57`，`apps/cli/src/main.ts:795-801`、`:1228-1233` |
| CodeBuddy Code | `--model` | `--effort`：minimal～max；模型沒有的那一級改用較低的 | 沒有 | 模型 2.37.20，強度 2.109.3 | `@tencent-ai/codebuddy-code` 2.191.3：套件裡的 `en/cli/cli-reference.md:116`、`dist/codebuddy-headless.js:1571`、`CHANGELOG.md` |
| Crush | `--model`，值是 `provider/model`；這時另加環境變數 `CRUSH_CLIENT_SERVER=0`，因為使用者開著實驗中的 client/server 模式時，它會把模型寫進專案的 `.crush/crush.json`，改掉那個專案的預設模型 | `--reasoning-effort`：none～max，依模型；不支援的它拒絕並列出能用的 | `crush models`；沒設定好的 provider 也在裡面，沒有標記 | 模型 0.34.0，強度 0.94.0 | 1.1.0：`internal/cmd/run.go:104-112`、`:183-192`、`internal/cmd/root.go:379-402`、`internal/cmd/models.go:122-155` |
| Cursor CLI | 不提供：`--model` 會存進使用者的 `cli-config.json`，他自己之後也變成用它 | 不提供：只能寫成模型名稱的一部分 | 沒有用到 | — | `cursor-agent` 2026.12.15-99da7c2 的程式（`handleInitialModel`、`updateConfig`）。同一個程式名稱現在也可能是 Grok Build 2.x，寫法不同；官方文件已改寫成它的 |
| DeepSeek Harness | 沒有旗標或環境變數；`headless --patch <暫存檔>` 換掉這一次的 `agent-default-model` | 寫在同一個檔案，依模型；DeepSeek 的是 off、low、high、max，其他詞它拒絕 | 沒有 | 0.2.2-rc.1 | 0.2.2-rc.1、0.3.0-rc.4：`headless/src/startup.ts:53-65`、`cordis.patch.yml:90-94`、`docs/cli-help.md` |
| Factory Droid | `--model`；自己加的模型是 `custom:…` | `--reasoning-effort`：none、off、minimal～max，依模型；模型沒有的它不說，照預設跑。另有 `dynamic`，不在選單裡 | 沒有指令；`droid exec --help` 裡印的是說明文字，不讀 | 沒查到 | 1.39.0 的套件、1.34.0 的程式；docs.factory.com/droid-exec/overview、/droid-cli/cli-reference、/models |
| GitHub Copilot CLI | `--model`；自己加的 provider 是 `名稱/模型` | `--reasoning-effort`：none～max，依模型；模型沒有的它拒絕 | 沒有指令；`copilot help config` 印的是內建的名單，不是這個帳號能用的，不讀 | 強度 1.0.4（`max` 1.0.60），模型沒查到 | 1.0.129 的套件；docs.github.com 的 cli-command-reference、cli-programmatic-reference；`changelog.md` |
| Goose | `--model`，值是目前那個 provider 的模型名稱 | 沒有旗標；環境變數 `GOOSE_THINKING_EFFORT`：off、low、medium、high、max | 沒有 | 模型 1.10.0，強度 1.35.0 | 1.64.0：`crates/goose-cli/src/cli.rs:347-354`、`crates/goose/src/config/base.rs:1407-1412` |
| Hermes Agent | `--model`；費用或資料政策需要確認的模型，它在沒有終端機時拒絕執行 | `--reasoning`：none～max、ultra | 沒有 | 0.22.2 | 0.22.2、1.0.8：`hermes_cli/_parser.py:255-261`、`hermes_cli/main.py:958-1041`、文件 `reference/cli-commands.md:136` |
| Kilo Code | `--model`，值是 `provider/model` | `--variant`：依模型；不認得的它不說，照預設跑 | `kilo models --verbose`，有每個模型的強度；沒登入也會列出整個 Kilo Gateway | 7.0.26 | `@kilocode/cli` 7.10.0：`packages/opencode/src/cli/cmd/run.ts:179-183`、`:226-229`、`models.ts:8-68` |
| Kimi Code | `--model`，值是使用者 `config.toml` 裡的別名 | 沒有旗標；環境變數 `KIMI_MODEL_THINKING_EFFORT`：low～max，只對 `kimi` 類型的 provider 有效 | 不讀：`kimi provider list --json` 會連 API key 一起印出來 | 模型 0.5.0，強度 0.22.0 | 2.10.2：`apps/kimi-code/src/cli/commands.ts:68-73`、`docs/en/configuration/env-vars.md:141` |
| Kiro CLI | `--model`；換不成時它只在 stderr 警告一聲，任務照樣用別的模型跑完 | `--effort`：low～max，依模型 | `kiro-cli chat --list-models --format json`，沒有每個模型的強度；要登入、要連網 | 強度 2.27.0（3.13.0 以前可能沒用上），清單 1.28.0，模型沒查到 | 3.13.0：kiro.dev/docs/reference/cli-commands、/docs/cli/headless、/docs/models/effort 與更新記錄 |
| Mistral Vibe | `--model`，值是別名；使用者的預設 agent 自己帶模型時不理它 | `--thinking`：off、low～max | 沒有 | 模型 3.0.4，強度 3.1.3 | 3.2.7：`vibe/cli-rust/src/cli.rs:148-151`、`CHANGELOG.md:832`、`:1139`、docs.mistral.ai/vibe/code/cli/configuration |
| OpenCode 1.x | `--model`，值是 `provider/model` | `--variant`：依模型；不認得的它不說，照預設跑 | `opencode models --verbose`，有每個模型的強度 | 1.1.1 | `opencode-ai` 1.19.6：`packages/opencode/src/cli/cmd/run.ts:166-170`、`:213-216`、`models.ts:8-66` |
| OpenCode 2.x | `--model`，值是 `provider/model#強度`；2.4.5 起加 `--archived`（見下） | 接在模型後面，依模型；不認得的它拒絕 | `opencode models --standalone`，只有名稱 | 2.0.0 | `@opencode/cli` 2.6.6：`packages/cli/src/commands/commands.ts:446-450`、`:462-467`、`handlers/models.ts:10-25`、`packages/core/src/model.ts:360-382` |
| Pi | `--model`，值是 `provider/id`；名稱不完整時它可能對到別的模型 | `--thinking`：off、minimal～max；模型沒有的換成最接近的 | `pi --list-models --offline`，只有登入過的 provider；只說會不會思考，不說有哪幾級 | 0.52.10；`max` 是 0.80.6 | `@earendil-works/pi-coding-agent` 1.11.0：`dist/cli/args.js:100-105`、`:170-181`、`:237-245`、`dist/cli/list-models.js:23-87` |
| Qoder CLI | `--model`；不認得的它只警告一聲就改用 `auto`，任務照樣成功 | `--reasoning-effort`：none、low～max；模型不支援時它不理 | `qodercli --list-models`，要登入、要連網 | 1.0.0；清單 1.1.90 | 1.2.2 的套件；docs.qoder.com/cli/model.md、cli-reference.md |
| Qwen Code | `--model`；同一個名稱登記在兩個 provider 時用第一個 | 不提供：只有會存下來的設定 | 沒有 | 0.1.0 | 0.31.0：`packages/cli/src/config/top-level-options.ts:158-162`、`docs/users/features/headless.md:314` |

OpenCode 2.4.5 起，使用者沒有設預設模型時，不帶 `--model` 的執行會沿用最近一個沒封存的工作階段的模型。所以選了模型的派工加 `--archived`，才不會改到使用者自己的下一次；代價是這個工作階段不在 OpenCode 的清單裡。

### 新增一個 CLI

1. 在 `entries.rs` 依名稱排序的位置加一筆；id 定下後不能改或重用（它存在資料庫裡）。
2. 從官方文件、原始碼或 `--help` 確認：非互動的寫法、任務能不能走 stdin（不行就用 `Task::Argument`）、不詢問的旗標或環境變數，在註解寫一行原因。
3. 程式名稱和其他工具重複時加 `marker`。
4. 模型與強度查得到寫法時加 `choosing(…)`，查不到就不加；依據補進〈目錄 CLI 的模型與推理強度〉。會改到使用者自己預設的寫法不用。
5. 在 `catalog/tests.rs` 的 `EXPECTED` 補上它的固定引數，另外設定環境變數的也補進 `a_run_sets_only_what_its_cli_needs_to_go_on_unasked`，能選模型或強度的也在 `each_cli_is_given_a_model_and_an_effort_in_its_own_way` 補一列；`cargo test` 會檢查排序、id、程式名稱、Windows 的啟動器與引數的引號，以及不合格的名稱不會被傳出去。
6. 前端 mock 的 `apps/desktop/src/ipc/mock/crew/agentCatalog.ts` 同步一筆；本節的表格補上依據與驗證方式。
7. 安裝了的話，用 `team/agents/tests_real.rs` 實跑一次（見檔案開頭的指令）。

### 實測（這台 Mac，2026-11-16）

`tests_real.rs` 以登入 shell 的 `PATH` 偵測，再對每個 CLI 在 `/private/tmp` 的暫存 git 資料夾送一個任務（「執行 `echo OK > ok.txt`，再只回 DONE」），啟動方式和派工相同。

| CLI | 結果 |
|---|---|
| Hermes Agent v0.22.2 | 成功：沒有詢問就執行指令，`ok.txt` 建好，報告是 `DONE`，6 秒 |
| DeepSeek Harness 0.2.2-rc.1 | 指令正確，停在沒有 DeepSeek API key（`MISSING_CREDENTIAL`）；說明會顯示「沒有登入」 |
| Goose 1.52.0 | 指令正確，停在沒有設定 provider（`No provider configured`） |
| Pi 1.5.0 | 任務從 stdin 送到模型；這台電腦設定的模型拒絕 Pi 的 thinking 參數（400），在終端機直接執行也一樣 |
| OpenCode 1.18.30 | 使用者自己的資料庫和這個版本不相容（`opencode session list` 也失敗）；改用暫存的資料夾後任務送出、在 worktree 執行，但設定的 provider 每一步都回空的回應（0 token），OpenCode 一直重試直到被停掉 |

Gemini CLI 沒有安裝，偵測照原本的轉接。
