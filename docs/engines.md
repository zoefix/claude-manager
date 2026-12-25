# 引擎：對話與協作用誰的登入

使用者 2026-12-02 決定：對話與協作可以選「CLI」或「桌面版」。只登入桌面版的人也要能用我們的對話與協作；App 的對話不用終端機登入。

這裡說的都是 Claude。帳號的 Codex 只有一個登入，和下面兩個互不影響，也沒有引擎可選（`docs/codex.md`）。

## 兩個引擎

同一個帳號的 Linux 可以有兩個登入，跑的都是我們自己的 Claude Code：

| 引擎 | 登入 | 放在哪裡 |
|---|---|---|
| `cli` | Claude Code 自己的登入（含長期權杖、API 金鑰） | `~/.claude`、`~/.claude.json` |
| `desktop` | 桌面版（Claude Desktop）登入的帳號，授權給 Claude Code 一次 | 見下 |

桌面版的登入由它自己加密保管，沒有公開的方法交給我們啟動的 Claude Code，也不讀、不搬任何憑證。所以第一次要用桌面版引擎時，帳號瀏覽器打開官方的授權頁，使用者按同意一次，之後就是 Claude Code 自己以那個帳號登入。桌面版的 email 是它的外掛記錄的那一個（`docs/monitoring.md`〈桌面版〉）；記錄被組織設定擋掉時，是沒登入的 Claude Code 抄進 `~/.claude.json` 的那一個。

`desktop` 的登入放在哪裡，依序（`cm_instance::SignIns::engines`）：

1. `~/.claude` 的登入就是桌面版的 email：同一個登入，沒有東西要授權（`isOneSignIn`）。
2. 第二個資料夾的登入是桌面版的 email：用第二個資料夾。
3. 都不是：要授權。`~/.claude` 沒有登入時就登入在那裡，否則登入在第二個資料夾。

第二個資料夾是 `~/.claude-desktop`，以官方的 `CLAUDE_CONFIG_DIR` 使用（官方文件：要同時登入多個帳號，就給每個帳號自己的設定資料夾）。桌面版換了帳號就要重新授權；不是桌面版 email 的登入絕不當成桌面版引擎：每次開始前以 `claude auth status` 確認是那個帳號、而且不是金鑰或權杖蓋過它。

### 第二個資料夾裡有什麼（`engine_place/place.py`，Claude Code 2.1.333 離線實測）

- 資料夾 0700，只認自己建的（`.claude-manager` 標記）；已經有別的東西就不碰，回報。
- 以連結共用 `~/.claude` 的：`projects`（對話與記憶，所以換引擎就是以同一個 id 接續）、`file-history`、`sessions`、`tasks`、`plans`、`history.jsonl`、`settings.json`、`CLAUDE.md`、`agents`、`commands`、`rules`、`output-styles`、`keybindings.json` 等。Claude Code 經連結寫 `settings.json`、`history.jsonl`（目標不存在也會建立），不會把連結換掉。`skills` 一個一個連結，因為 `skills/synced` 是各帳號從 claude.ai 同步的。
- 外掛以官方的 `CLAUDE_CODE_PLUGIN_CACHE_DIR` 共用 `~/.claude/plugins`（安裝紀錄、marketplace）；`plugins/synced` 仍是各自的。
- 分開的：`.credentials.json`、`.claude.json`、`backups`、組織的設定與限制（`remote-settings.json`、`policy-limits.json`）、快取、背景工作階段（`daemon`、`jobs`）。
- 每次開始前從 `~/.claude.json` 帶過去：使用者的 MCP 伺服器（含我們登記的）、工作資料夾與上層的信任與 MCP 設定、介面偏好、已完成初次設定。不帶帳號、費用與任何憑證；`~/.claude.json` 從不改。MCP 伺服器自己的登入要在這裡再登入一次。
- managed settings、監控 hook、`cm` 與公司的外掛是整個 Linux 的，兩邊都有。

## 選擇

- 帳號的設定 `Instance.engine`：`auto`（預設）、`cli`、`desktop`。`auto`：Claude Code 有登入就用 `cli`（失效的也算：不會自己換到另一個帳號），沒有就用 `desktop`。
- 每段對話可以自己選（`StartChat.engine`）；換的時候（`setEngine`）等這一輪結束（出錯、額度用完而結束的也算），以同一段對話重新啟動 Claude Code，起不來就換回去（`engine_switch_failed`）。記在 `conversation.json` 與 `conversation_engines`（帳號＋工作階段 id），所以繼續、分岔、子對話、手機接手、背景服務重啟都帶著走。
- **不自己換帳號**：沒有自己選的對話，繼續、分岔、子對話與背景重開都用上次執行的那一個引擎（`conversation.json` 的 `lastEngine` 與 `conversation_last_engines`，`ClaudeEngines::goes_on_with`）。那一個不能用時照樣拒絕開始，面板給「改用桌面版（x@…）繼續／改用 CLI（x@…）繼續」，由使用者選；帳號的預設改了、CLI 登出都不會把進行中的對話移到另一個帳號。兩邊是同一個 email 時沒有分別，用得了的那一邊。`setEngine` 不帶引擎是明確要跟著帳號，照當時的帳號。沒有紀錄的舊對話當成 CLI（帳號明確設成一個引擎時照設定）。
- 協作的成員卡與駕駛員卡：`CrewMember.engine`；沒選的，新的任務與目標跟著帳號，已經有對話的任務與目標用上次的那一個，不能用就等使用者。駕駛員套用陣容時不改使用者選的。進行中的任務用開始時的那一個。
- 終端機的 `cm claude`／`claudeN` 與終端機分頁：照舊用 Claude Code 自己的登入，除非帳號的設定是 `desktop`（還沒授權就回錯誤，不會用別的登入）；`auto` 不影響終端機。
- 解析只有 `ClaudeEngines::resolve`；開始前在 Linux 裡重新確認（`engines/launch.rs`），只有 Claude Code 自己、上次讀到就緒的登入省掉這一步。

## 狀態與協定

- `InstanceStatus.engines`：兩個引擎各是 `ready`、`needs_authorization`、`ended`、`signed_out`，帶 email；`auto` 現在是哪一個。Linux 停止、背景服務重啟後是最後讀到的（`engine_sign_ins`）。
- `engines.desktopSignIn`：桌面版沒有記錄帳號時，我們知道多少。只在 `desktop` 是 `signed_out` 時才有，狀態本身不變，舊的客戶端照舊。
  - `api`：上次用 Code 分頁時是以 API 登入（外掛的 hook 看到 Claude Code 自稱 `claude-desktop-3p`，記在 `~/.local/state/claude-manager/desktop-api.json`，只有時間）。
  - `unsure`：這個 Linux 裝過桌面版（安裝時留下的 `/var/lib/cm/desktop/state`），但沒有任何紀錄。桌面版要到 Code 分頁開始一段對話才說得出自己是誰，在那之前看不出有沒有登入。
  - 沒有這一欄才是沒登入：桌面版從沒在這個 Linux 裝過。桌面版自己保管的登入一概不讀。
  - 看不出來的改變：記錄過帳號的桌面版後來改用 API，照舊算那個帳號；用過 API 的改以帳號登入，要在 Code 分頁開始一段對話後才看得到。
- 不能開始時：`engine_not_authorized`、`engine_signed_out`、`engine_sign_in_ended`（`engine`、`account`、有的話 `email`；登入解決不了的另有 `reason`：`key`、`link`、`taken`）。對話在 host 終端機角色的 `failed.error`（`chat.start` 本身照常回答，不會自動重試），`setEngine` 直接回。
- 協作：`CrewProblem::needs_authorization`，任務照舊等、`next` 是使用者（「需要你」），目標等著時 `CrewGoalWaitReason::needs_authorization`；各說一次，授權好了自己接著做。
- 兩個登入是不同帳號時，用量上限、休息、失效各算各的（`crew/workers/sign_in.rs`），`CrewWorker.desktop` 是第二個的狀態。帳號的額度讀數（`claude -p /usage`、對話回報）只算 Claude Code 自己的；第二個登入沒有人替它讀，只有它自己的協作成員執行時回報的，對話的用量不算進帳號。所以用第二個登入的對話因額度用完留著話時，恢復的小窗照那段對話自己聽到的恢復時間說（`chat/limit_over.rs`），標題寫明是桌面版的；背景服務沒開著時恢復的，之後不補說；那段對話已經結束時也不說。帳號自己的額度恢復時，已結束的對話留著的話也算，但用第二個登入的、看不出用哪個登入的不算。
- 協作的額度快用完（`docs/crew.md`〈額度快用完〉）與組織受管設定載入不了（〈失敗〉）同樣各算各的：暫停、提醒、收件匣卡片與「照樣開始」「現在試試」只管那一個登入；第二個登入的提醒名稱帶「 (Claude Desktop)」。
- `engine.refresh` 重新讀；`engine.signOut` 登出一個引擎（`claude auth logout`，不動桌面版）。
- 登入桌面版之後的問題：快照的 `engineOffers`、事件 `engine.offer`、回答用的 `engine.declineOffer`，見〈登入後的提示〉。

## 授權

「帳號瀏覽器」是帳號 Linux 裡的 Google Chrome（`docs/browser.md`）：授權頁保留 Claude Code 的 `localhost` 回呼，按同意後通常自己完成，不必貼驗證碼。因為可能沒有驗證碼就結束，每次授權結束（含取消、逾時）都要實際核對，沒核對過不算已授權。終端機與桌面版的登入同樣開在 Chrome。

`engine.authorize {instance, engine, isSso?}`：需要時啟動 Linux，在看不見的終端機執行 `claude auth login --claudeai [--sso] --email=<email>`（email 是獨立的一個參數，不經 shell）。Claude Code 要開的頁面照登入的做法交給帳號瀏覽器（`docs/desktop.md`〈登入〉）；`engine.submitCode` 把頁面的驗證碼交給 Claude Code，`engine.openPage` 再開一次，`engine.cancel` 放棄，15 分鐘逾時。驗證碼送出後到有結果前不再收第二個。`engine.authorization` 事件與快照的 `authorizations`：`starting`（`isPreparingBrowser`：Linux 還沒有 Chrome，正在安裝）→ `waiting`（`isCodeRefused`：驗證碼不完整，再貼一次；`isAutomatic`：頁面自己交回 Claude Code，不用驗證碼）→ `checking` → `done`／`wrong_account`／`failed`／`cancelled`／`expired`。`engine: cli` 是登入 Claude Code 自己的，用同一套。

- **先有 Chrome 才開始**：Linux 還沒有 Chrome 時，先裝好才執行 `claude auth login`，所以頁面的連結一定是新的，也一定開在帳號的 Chrome。裝不起來就以 `failed` 說原因，可以再授權一次；中途取消不會停止安裝。
- 只有 App 的視窗可以開始、交驗證碼、取消、登出；排程、駕駛員、手機、Linux 裡的程式都不能。一個帳號一次一個。
- 這個工作階段只能要求一個頁面：官方網域的 `…/oauth/authorize`，而且 `login_hint` 是這次的 email；其他一律不開。
- **核對之前不算數**（`engines/unverified.rs`）：桌面版的帳號登入在 `~/.claude` 時，從 Claude Code 開始登入到核對完成，`cli` 都當作沒有登入（狀態、自動、開始對話、協作都一樣），記在 `engine_unverified`，背景服務重新啟動後也是，下一次讀或用之前先核對。驗證碼送出後不管怎麼結束（取消、逾時、失敗、`auth status` 沒回答），都再核對一次，不是桌面版的 email 就登出；問不到就維持不算數。一個帳號的下一次授權等上一次核對完才開始。
- Linux 設了 API 金鑰或長期權杖（`claude auth status` 說的不是 claude.ai 的登入）時，它排在任何帳號前面：授權不開始、對話拒絕，`engine_not_authorized` 帶 `reason: key`。`~/.claude` 是連結（`link`）、`~/.claude-desktop` 已經是別的東西（`taken`）時同樣說明原因。面板說該改什麼，不給授權按鈕。
- 完成後以 `claude auth status` 核對：不是桌面版的 email 就執行 `claude auth logout` 再回 `wrong_account`，絕不使用。
- 驗證碼、頁面的查詢字串、權杖不進記錄、事件與錯誤訊息；Claude Code 的失敗原因只取 `Couldn't log in` 那一行，含驗證碼就不取。
- **步驟不能再少**：App 裡按一下，官方頁面上同意一次，頁面自己交回。`claude auth login` 公開的參數只有 `--email`（先填好信箱，已在用）、`--sso`、`--console`，沒有跳過同意的；官方設定 `forceLoginOrgUUID` 只能先選定組織，同樣要按同意，也得改寫使用者的設定，所以不用（2026-12-22 查官方文件與 `--help`）。

## 登入後的提示

有人剛登入帳號的桌面版、而我們的對話還不能用那個登入時，App 問一次要不要用（`engines/offers/`）。daemon 只管問：按了「授權」才開始〈授權〉，桌面版自己保管的登入、它交給自己程式的登入一概不讀。

桌面版登入了不會告訴任何人。看得到的有兩件事，先到的那一件先問，同一次登入只問一次：

1. **官方登入頁交回桌面版**：帳號的瀏覽器把 `claude://` 連結交給執行中的桌面版時（`guest_browser`），只有三種算數：`claude://login/google-auth`（Google）、`claude://claude.ai/magic-link`（信裡的連結）、`claude://claude.ai/sso-callback`（組織登入）。只比對主機與路徑；`?`、`#` 後面是一次性的碼，不看、不存、不進記錄。它只表示有人從那一頁回來，不表示登入成功，也不知道是誰。
2. **桌面版的 email 和上次不同**：它的 Code 分頁打開一段對話、或送出新對話的第一句話時才寫下來（`docs/monitoring.md`〈桌面版〉）。在桌面版視窗裡輸入信件驗證碼的登入沒有連結，要等到這時才問得到，所以介面不說「馬上」。

| 帳號這時 | 問題 | 按「授權」 |
|---|---|---|
| 桌面版換了 email、要授權（或授權已失效） | 寫出 email | `engine.authorize`，`desktop` |
| 有人從官方頁回來，CLI 沒有登入、桌面版的帳號也還不能用，設定是 `auto` | 只說剛登入了桌面版，不說是誰 | `engine.authorize`，`cli`：在官方頁面確認是哪個帳號，完成後才寫出來 |

以前見過的 email 不算數：從官方頁回來的可能是同一個人，也可能換了人，所以一樣不寫。CLI 已經登入別的帳號時不這樣問，免得換掉那個登入，要等 email 變了才問；重新登入的還是上次那個帳號時看不出來，不會問。

不知道是誰的問題，後來知道換了 email 時原地換成寫出 email 的那一個，不會多跳一次。問之前先等 2 秒，讓帳號的其他狀態讀完；這時不能問的，每 2 秒再看一次，共看 5 次，因為名單、限制這些狀態可能還是上一個登入的。

**不問的**：Claude Code 已經能用那個帳號（同一個登入，或授權過）；帳號的設定選了 `cli`；公司管理的帳號、名單上的席位（直接比對名單，不等狀態更新）、受限制的副本；Linux 設了 API 金鑰或長期權杖，它排在任何帳號前面；用 API 登入的桌面版（沒有 Claude 帳號，也就沒有上面的連結與 email）；授權進行中（結束後還需要才問）；daemon 第一次讀到時就已經登入的（不是剛登入）。問了之後理由沒了，問題自己收起來。

**回答**

- 「以後再說」（`engine.declineOffer`）：這個桌面版帳號不再自己問，記在 `engine_offers`，背景服務重新啟動後也一樣。還不知道是誰時按的，算在接著換成的那個 email 上；一直沒換、又有人從官方頁回來時，算在上次見到的那個上。上次見到的 email 按過的，從官方頁回來也不問（多半是同一個人）。
- 開始授權：這一次登入就算問過了，完成、取消、選錯帳號或失敗都不再問；以後再登入同一個帳號、又需要授權時才再問。只有一種例外：還不知道是誰時開始、沒有完成，背景服務又重新啟動過，之後知道了 email 會再問一次。
- 沒回答的留著，背景服務重新啟動後還在。帳號設定與對話裡隨時可以授權。

有兩種少見的情況會漏問一次，照樣可以自己去授權：還不知道是誰時開始授權、沒有完成，後來換成的 email 一律算那一次的，即使其實是另一個人用驗證碼登入；還在等著問的時候背景服務重新啟動。

只有 App 的視窗可以回答；插件看不到也不能叫。

## 模型與思考強度（`crates/cm-daemon/src/claude_models`）

選模型、選強度與寫出模型名字的地方，都用帳號裡實際裝的 Claude Code 自己說的清單。它加了模型、加了強度、換了名字，不用改我們的程式就會出現。

- **怎麼讀**：在帳號的 Linux 執行一次 `claude -p --input-format stream-json --output-format stream-json --verbose --strict-mcp-config --no-session-persistence --settings '{"disableAllHooks":true}' --session-id <新的 id>`，從 stdin 送一行 `initialize` 控制請求就關掉 stdin，只讀回答的 `models`（解析和本機 agent 的同一份，`team/models.rs`）。不送任何訊息，所以沒有模型請求、不用額度，也不留對話紀錄（2.1.354 離線實測）。最多 15 秒，到時在 Linux 裡也結束它。
- **不算成對話**：使用者與外掛的 hook 都不跑。組織的託管設定照樣生效，它限制的模型（`availableModels`）與它自己的 hook 都是；託管的 hook（監控席位的也是）會說一段工作階段開始又結束，daemon 認得自己的工作階段 id，監控略過那兩行（`own_runs.rs`、`monitoring/run/lines.rs`）。
- **每個登入各一份**：`~/.claude` 與第二個資料夾各讀各的；兩個引擎是同一個登入時用同一份。存在 `claude_models` 表，daemon 重新啟動後馬上有。
- **什麼時候讀**：帳號啟動後、Claude Code 的版本或登入變了、上次讀到的超過 12 小時；有人打開模型選單而清單舊了，先給舊的，在背景讀，讀好以 `claude.modelsChanged` 更新，進行中的對話也跟著換。帳號開著時 Claude Code 自己更新了，不用重新啟動帳號：對話連上時說的版本（`hello.cli`）和已知的不同就讀一次，同一個版本只觸發一次。一個帳號一次只讀一個，剛試過的一分鐘內不因為有人看就再試；讀不到就留著上次的，沒有人看時約 10 分鐘後自己再試（例如帳號剛開機，Claude Code 15 秒內沒答完）。回答裡根本沒有清單的舊版，有人看也是隔一小時再問。
- **名字**由模型的完整 id 依一條規則寫成（`claude-opus-5-6` 是 Opus 5.6；`cm_proto::claude_model_name`，前端是 `modelCatalog.ts` 的 `modelName`，共用 `claude_model_names.json` 測試），沒有對照表。從來沒讀到過時只給不帶版本的 Opus、Sonnet、Fable、Haiku。
- **更多模型**（`ModelChoice.isOlder`）：別名以前代表、現在換掉了的，daemon 自己記下來；另有一份內建的（Opus 5.5、Sonnet 5.5、Opus 5、Sonnet 5、Opus 4.8），以後不必再加。家族不在清單上（組織不給）時，它的舊模型也不列。長上下文的 `[1m]` 項目不另列。
- **強度與快速模式**：每個模型只給它自己的級別（`supportedEffortLevels`），沒見過的字也照給、照傳；快速模式看 `supportsFastMode`。Claude Code 沒說時，強度用 `low` 到 `max` 五級，快速模式當作有、交給 CLI 決定，不照名字猜。

## 監控與副本

- 在第二個資料夾執行的工作階段，hook 與 `cm` 的行以那個資料夾的 email 為準（`session_account.py`、`journal.ts`，同一個 `desktop` 欄位）；讀不出來時是誰都不是的 `unknown@claude-desktop.invalid`，絕不算成 Claude Code 自己的席位。
- 匯出帳號副本時第二個資料夾和第一個一樣：留登入、去掉對話（準備時移到一旁的 `*.kept-*` 也去掉）；任一個登入是受限的席位就拒絕，匯入的副本也照樣監看（`seat_copies.rs`）。

## 介面（`apps/desktop/src/features/engines`）

沿用現在的視覺風格；文字少，說明放進 ⓘ。「CLI」是終端機圖示、「桌面版」是視窗圖示，各處相同（`engineGlyphs.ts`）。判斷都在 `engineModel.ts`（沒有 React、沒有文字）。

- **帳號設定 › 一般 › Claude 的「登入」**（`EngineSettingsGroup`，外框見 `docs/ux/screens.md`〈帳號設定〉的「程式助手」）：自動／CLI／桌面版，自動時寫出現在用哪一個；兩列各是 email、狀態與該做的一件事（授權、登入 CLI、開桌面版登入）。桌面版以 API 登入時寫「用 API 登入」，看不出來時寫「不確定是否登入」，下面一行說原因，按鈕是「開啟桌面版」；從沒裝過才寫「未登入」。授權與登入在那一列裡展開進行。能用的那一列在 ⋯ 裡：CLI 可再登入一次或登出，桌面版可取消授權（帳號執行中才能做）。
- **授權的步驟**（`EngineSteps`）：打開授權頁（還沒有 Chrome 時說正在準備、好了會自動打開）→ 在帳號的 Chrome 按同意（再開一次；頁面顯示驗證碼時貼回）→ 完成。結果（`EngineOutcome`）：同意的是另一個帳號（寫出兩個 email，再授權一次或在桌面版換帳號）、逾時、失敗。授權進行中不跳原本「把驗證碼貼回終端機」的提示（`useLoginLinkToasts`）。
- **登入後的提示**（`offers/`，只在這台電腦自己的主視窗，外接視窗不問）：右下角的提示，寫出帳號，「以後再說」和「授權」兩個按鈕，回答之前不會自己消失。不搶焦點（F6 走得到，但焦點在終端機裡時 F6 留給裡面的程式；讀屏輪到時才念）；一次只問一個帳號，其他的等前一個回答完；停在輸入框上面，不擋送出（`ui/toastFoot.ts`）。畫面上的對話正在問同一件事、或有人正在畫面上登入時先不出現（`offers/inPlace.ts`）；那個帳號的登入或授權還在進行時也不出現，關掉了它的畫面也一樣（再授權會取消進行中的那一個），結束後還需要才回來；對話框開著時也不出現，已經在的先隱去（F6 也不去那裡），免得蓋住它的按鈕，關掉後在原處回來。按「授權」開 `EngineSignInSheet`，好了自己收起來，再說一聲「授權好了」並寫出實際同意的帳號；對話仍然用 CLI 的另一個帳號時，多說一句在哪裡換。面板中途關掉，授權照樣進行：同意的是另一個帳號、或失敗了也說一聲，可以再授權一次（`offers/useAuthorize.ts`，視窗回到前面才說，面板或對話裡說過的不再說）。
- **對話裡**（`EnginePanel`，`TabContent`）：開始被 `engine_*` 擋下時，在對話的位置說是哪個帳號、給授權或登入，另一個引擎在旁邊。CLI 沒登入、桌面版有帳號時，不管被擋的是哪一個，第一個都是「用桌面版的帳號，按一次同意」並寫出 email，CLI 登入排在它下面；那個帳號已經能用時，主按鈕是「改用桌面版（x@…）繼續」，鍵盤仍先到「登入 CLI」，免得打字時換了帳號；剛登入桌面版、還不知道是誰時，第一個是「用剛才登入的帳號」。兩邊都沒登入時給兩張卡（桌面版登入、CLI 登入）；桌面版以 API 登入或看不出來時，標題說還沒有能用的登入，下面寫原因。好了就自己開始，不用再按；只有在這裡按的授權才接著換成那個引擎，在別處授權了另一個引擎時不自己換過去，照樣給「改用桌面版（x@…）繼續」。要開始時分頁先問了（桌面版也開著那一段）、使用者把詢問關掉的，留在原處給「繼續」，之後由人按（`useGoingOn.ts`）；分頁離開畫面再回來、而那個登入看起來已經能用時，另給「再試一次」。原因從分頁的 `error` 或 host 終端機角色的 `failed.error` 讀（`features/terminal/hostRefusal.ts`）；清單上那段對話的點是「等你」。只有狀態真的從不能變成能，或授權完成，才自動開始，不會重試個不停。
- **輸入框下方**（`claudeChat/engine/EnginePicker`）：模型旁的小控制項，只在兩個登入可選、或用的不是自動會選的那一個時出現。選了另一個：還沒說過話直接換；說過話先問（這一輪結束後重新啟動、接續同一段）；要授權的先授權再換。選回帳號預設的那個就是跟隨帳號（`setEngine` 不帶引擎）。
- **帶著走**：分岔、倒回、移到別的資料夾、在 worktree 開始、子對話，新分頁的 `engine` 是原本那段的選擇（`engineOption`），由 `chat.start` 帶去。
- **協作**：成員卡與駕駛員卡的浮層有「引擎」（跟隨帳號／CLI／桌面版，帳號才有；兩邊是同一個登入時不顯示），卡上只在與帳號不同時多一個小圖示。`workerAs` 以卡片的引擎看 `CrewWorker.desktop`。「要授權一次」是琥珀色（等人，不是故障），按鈕在卡片上、浮層、任務欄那一列的尾端與目標等待的面板；目標授權完就 `crew.openGoal`。
- **總覽**：兩個登入是不同的人時兩行（`AccountLogin`）。沒有 email、桌面版以 API 登入或看不出來時照實寫，不寫「未登入」。「登入已結束」的提示直接在帳號瀏覽器登入，不用終端機；帳號用桌面版而且能用時不提。
- **預覽**：`?engines=<情況>` 讓 Personal 一開始就在某個情況（`offerDesktopOnly`、`offerBoth`、`offerCliEnded`、`offerUnnamed`、`offerReturned` 帶著登入後的提示）、`?engineAuth=<結果>` 決定授權怎麼結束（`ipc/mock/engines.ts`）；開發者頁的「對話引擎（Personal）」也能切換。
