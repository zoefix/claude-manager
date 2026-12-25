# Codex：和 Claude 在同一個帳號

一個帳號的 Linux 最多有一個 Claude、一個 Codex（OpenAI 的），至少要有一個；要第二個 Claude 或 Codex，就另開帳號。兩家在同一個 Linux 裡，登入、版本、模型、額度與對話各自分開。登記在這台電腦上的 agent 是另一回事（`docs/delegation.md`〈這台電腦上的 agent〉），那裡的 Codex 照舊。

現在有的是兩家共用的底（一段對話是哪一家、由誰來跑，和協定、資料庫要用的型別）、帳號的 Codex 本身（裝好、啟動它的服務、登入、讀模型與額度、加入與移除），一段對話怎麼跑，以及協作裡當成員與駕駛員（`docs/crew.md`〈帳號的 Codex〉）。還沒有的見〈還沒有的〉。

## 帳號有哪一家

- `Instance.hasClaude`、`Instance.hasCodex`（資料庫的 `instances.has_claude`、`has_codex`）：至少一個是 `true`，`instance.create` 與資料庫的 `CHECK` 都不收兩個都沒有的。以前的帳號都只有 Claude。
- 帳號只說有沒有，不說「現在用哪一家」：那是每段對話自己的事。
- 說 Claude 的欄位不放 Codex 的：`signedInAs`（會拿去比對團隊納管的席位）、`engines`（Claude Code 的兩個登入）、`fiveHour`／`weekly` 與 `team_quota`（協作照它決定派不派工給帳號的 Claude）。Codex 的只放在 `InstanceStatus.codex` 與 `InstanceQuota.codex`（`docs/protocol.md`〈Claude 與 Codex〉）。
- 協定與資料庫都不帶 Codex 的權杖；登入頁的網址不寫進 log。

### 只有 Codex 的帳號

新增時只選 Codex，或從兩家都有的帳號移除 Claude。和有 Claude 的帳號差在這裡，其他都一樣：

| 什麼 | 只有 Codex 時 |
|---|---|
| 名字 | 指令、`ssh` 的主機名、錯誤與 `cm` 印的表都寫 `codexN`（`Instance::command()`）。兩家都有的帳號一個名字時寫 `claudeN`，兩個指令都能用。連線用的檔案與主機金鑰一直照 `claudeN` 記，加入或移除哪一家都不必搬 |
| 開機與安裝 | 系統與套件，接著是 Codex；沒有一步是 Claude 的（`docs/instance.md`〈沒有 Claude 的帳號〉） |
| 沒說哪一家的新對話、新專案的駕駛員 | 是 Codex |
| 代理的出口 | 一般網站看到的那一個，不問 `claude.ai`（`docs/proxies.md`〈以 Claude 看到的出口為準〉） |
| 只有 Claude 有的：引擎、`~/.claude/CLAUDE.md`、固定的版本、啟動參數、對話同步、桌面版 | 畫面不出現；直接叫方法回 `provider_missing`；背景的工作略過它 |
| 手機 | 第一次準備時寫「首次設定」，沒裝成時請人到電腦上看，都不提 Claude Code（`remote/accounts/summary.rs`） |
| 插件 | 讀得到 `hasClaude: false`；`accounts.create` 不能要 Codex，所以插件建不出這種帳號 |

## 帳號的 Codex 現在怎樣

Linux 裡的安裝與服務是 `cm-instance` 的事（`crates/cm-instance/src/codex/`）。daemon 這邊，`crates/cm-daemon/src/codex/` 的 `Accounts` 記著每個有 Codex 的帳號，變了就寫進 `InstanceStatus.codex`：

- **裝到哪**（`setup`）：帳號有 Codex 的話，Linux 啟動後自己在背景裝，裝到哪就顯示到哪。Linux 還沒開過是 `waiting`；沒裝成是 `failed`，錯誤是 `codex_not_installed`（`detail`：原因）。
- **版本**（`version`）：裝好就存進 `codex_accounts.version`。Linux 停著時、daemon 重新啟動以後都顯示上次看到的：裝過的仍然是 `ready`。
- **裝好了，服務卻起不來**：`setup` 是 `failed`，`version` 照舊，錯誤是 `codex_settings_broken` 或 `codex_server_failed`。下次起得來，或 Linux 停了，就不再顯示。
- **登入**（`signIn`）：上次讀到的樣子，沒讀過是 `unread`（不知道），不會說成沒登入。從帳號副本匯入的是 `leftBehind`：登入不在副本裡，Codex 說沒人登入也不改它，直到有人登入（見〈搬家與備份〉）。正在登入或上次沒成的在 `signingIn`，見〈登入〉。
- **模型與額度**不在狀態裡：`codex.models` 與 `instance.quota` 給上次讀到的，不因為有人問就去讀。換了人登入，或登出，額度就不再是他的，一起拿掉。額度怎麼顯示與提醒見〈額度〉。

這些都是問官方的服務得來的（見下一節），讀到就存進 `codex_accounts`，Linux 停著時、daemon 重新啟動以後照樣給得出來。問不到的那一項維持原樣。

和 Codex 的對話開始前先等 `ready`（`codex/ready.rs`），依序：

1. 帳號沒有 Codex：回 `provider_missing`，不啟動 Linux。
2. Linux 沒在執行：先看這個帳號准不准啟動（`Auth::permit`），再像開 session 那樣啟動。啟動失敗就回那個錯誤；中途有人停了它，回 `instance_not_running`，不會自己再啟動。
3. 等 Codex 裝好。先前沒裝成的會再試一次，還是不行就回 `codex_not_installed`。
4. 等它的服務開始聽。使用者自己的 `~/.codex/config.toml` 寫壞了，回 `codex_settings_broken`（`reason`：Codex 的原話）；其他原因回 `codex_server_failed`（`detail`）。已經有別的服務在聽的就用它，例如使用者先在終端機裡用自己裝的 `codex` 開的那一個；它不一定是我們裝的那一版，沒能打開對話時錯誤裡另有它的 `version`，畫面說得出是哪一版、怎麼換回來。打開對話最多等兩分鐘，不會一直轉。

有沒有登入不在這裡看。等的時候 Linux 不會因為閒置而停。

Codex 與它的服務說的話可能引到使用者設定裡的一行，所以只放在錯誤的參數裡，給畫面顯示；錯誤的 `message` 與 log 都不帶。

## 帳號自己的連線

每個帳號有一條自己的連線通到 Codex 的服務（`codex/line.rs`），讀誰登入了、模型與額度，登入與登出也走它；對話用的是各自的連線。兩種連線在 Linux 裡都是同一個小程式（`apps/desktop/guest/codex/relay.py`），帳號的這條用角色 `account` 開啟。它說的話裡有信箱與授權頁的網址，所以不存檔，也不寫 log。

- **什麼時候開**（`codex/keeper.rs`、`needs.rs`）：Linux 啟動、Codex 裝好以後看一次；有 Codex 的對話、有人在登入、兩分鐘內有人問過時一直開著。都沒有就關，再過三分鐘連服務也停掉（它佔兩百多 MB 的記憶體），下次有人要用時再啟動。別的程式正連著服務時不停，十分鐘後再看。
- 不為了讀狀態啟動 Linux；連線與服務也不算帳號有人在用，閒置的帳號照常會停。
- **什麼時候重新讀**：官方說登入變了；和 Codex 的對話跑完一輪（最快一分鐘一次）；有人在用時每十分鐘；有人叫 `codex.refresh`（算有人問過，連線因此開兩分鐘）。模型超過一小時才重讀，在背後做。
- 連線斷了，還有人要用就重新接，從隔 5 秒到隔 60 秒；沒有人要用就不接。

## 登入

`codex.signIn` 請官方的服務登入，這邊只負責開頁面和顯示進度（`codex/sign_in.rs`）。有兩種：

- `browser`：在帳號自己的 Google Chrome 打開 ChatGPT 的登入頁，登入以後頁面自己交回 Linux 裡的 Codex。Linux 還沒有 Google Chrome 就先裝（`isPreparingBrowser`）。不會用這台電腦自己的瀏覽器開。
- `deviceCode`：給登入頁沒辦法自己把結果交回來的時候用。畫面顯示一組代碼，［打開輸入代碼的網頁］一樣在帳號自己的 Google Chrome 裡開：登入都留在帳號自己的 Linux 和它的網路裡，所以畫面不寫出網址，也不請人拿別的裝置去開。

進度在 `InstanceStatus.codex.signingIn`：

1. 帳號不准啟動的，馬上回錯誤；其他的馬上回 `starting`，需要時在背後啟動 Linux、等 Codex 能用。
2. 輪到人登入時是 `waiting`。這段時間 Linux 不會因為閒置而停。
3. 官方說成了，就讀是誰；`signIn` 變成 `signedIn` 和拿掉 `signingIn` 是同一次狀態更新。
4. 沒成就停在 `failed`，直到再登入一次、按取消，或在別處登入成功。

| 沒成的原因 | 錯誤碼 |
|---|---|
| 等了十分鐘沒有人完成 | `codex_sign_in_timed_out` |
| ChatGPT 不讓這個人用代碼登入 | `codex_device_code_off` |
| 官方說的其他原因，例如交回登入的連接埠都被占了 | `login_callback_failed`（`message` 是官方的那一句，裡面的網址去掉參數） |
| 帳號開不起來、Codex 裝不起來、服務起不來、Google Chrome 裝不起來 | 那件事自己的錯誤碼 |

- 取消不算失敗，馬上就不顯示。再按一次登入會取代正在進行的那一次，`startedAt` 跟著變。Linux 停了或 daemon 重新啟動時，進行中的登入就沒了，也不顯示失敗。
- 登入一結束，不管是取消、沒成、登入好了、換成另一次還是 Codex 被移除，還在等 Google Chrome 打開的登入頁就跟著拿掉：之後為了別的事打開瀏覽器，不會冒出一頁用不了的登入頁。Chrome 已經開著的那一頁不動，留給使用者自己關。
- 使用者在帳號的終端機自己打 `codex login` 時，沒有誰會通知 daemon。所以 Linux 裡有程式要開 OpenAI 的授權頁時，接下來十分鐘每 5 秒看一次是誰登入了。自己打 `codex logout` 則要等服務下次重新啟動才看得到。
- `codex.signOut` 只登出 Codex。Claude 的兩個登入，和 Codex 的互不影響。
- 信箱、授權頁的網址、代碼都不寫進 log。

**登入失效**：對話被 OpenAI 以沒有登入為由拒絕時，會請帳號再看一眼（`doubt_sign_in`）：幾段對話同時被拒只看一次，最多十秒一次。這次會先請官方更新登入；官方明說不再有效，才顯示 `ended`（還寫著是誰），並提醒要重新登入。連不上網路、服務沒起來都不算，維持原樣。顯示 `ended` 以後，要 OpenAI 再肯回答，或重新登入，才會變回 `signedIn`。

## 額度

兩家的額度各算各的：分開讀、分開顯示、分開提醒，一家用完時另一家照常。

- **顯示**：帳號總覽每一列、兩家各一行（`features/accounts/quota/`，`docs/ux/screens.md`〈帳號總覽〉）。官方給幾個視窗就是幾個，不補空的：Pro 只有每週，用 API 金鑰登入的一個都沒有。量表與說法和協作的陣容共用（`features/quota/`）。協作怎麼照它派工、休息，見 `docs/crew.md`〈帳號的 Codex〉。
- **什麼時候問新的**：畫面平常只看上次讀到的。只有視窗在前面、讀數滿十分鐘，才替一個帳號叫一次 `codex.refresh`：游標或鍵盤停在哪一列就是哪個帳號；只有一個帳號問得到時就是它（`useAccountInFront.ts`、`useFreshQuota.ts`）。替清單上每個帳號定時問，會讓它們的 Codex 服務一直歇不下來，每個佔兩百多 MB 的記憶體。Linux 停著時不問，也不為此啟動，寫明是什麼時候讀到的。
- **到了上限**：`CodexQuota.isReached`。到的是公司或工作區給的上限時另有 `isWorkspaceLimit`：那不是自己哪個視窗用完，也沒有人知道幾時解除，所以寫「公司或工作區的上限到了」，不寫恢復時間。
- **提醒**（`remote/accounts/alerts.rs`，電腦的小窗與手機共用同一份判斷）：用完與恢復各說一次。兩家分開比，讀到一家的，不說另一家的事。Codex 的視窗在 `remote_quota_alerts` 裡叫 `codex_five_hour`、`codex_weekly`、`codex_other`、`codex_workspace`。時間到了就算恢復，不必等官方再說一次；Linux 停著也一樣。換了人登入或登出時，先前說過的不再說恢復。
- **寫明是哪一家**：Codex 的一律寫；Claude 的只有帳號兩家都有時才寫，只有 Claude 的帳號一個字都沒變。恢復時數留著的話（「有 2 則訊息還沒送出」），也只數那一家的對話。
- **對話裡**：官方說的是額度用完、又知道是哪個視窗時，寫「Codex 的 5 小時額度用完了，上午11:00 恢復」，排著的話先留著。方案不含 Codex、點數用完、公司的上限，官方用的是同一個錯誤名稱（`usageLimitExceeded`），這些照官方那句原樣顯示，不說成額度用完（`cm-chat/src/codex/ending.rs`、`features/claudeChat/limit/`）。哪裡都不提議換帳號。
- **自己換到下一個帳號**：只有協作有，每個專案一個開關，平常關著，使用者看過條款自己打開才會換（`docs/crew.md`〈額度用完自動換帳號〉）。平常的對話不會。

## 加入與移除

一個已有的帳號可以加入它沒有的那一家，也可以拿掉一家，至少留一家（`instance.addProvider`、`instance.removeProvider`）。兩家照同一份規則（`providers/mod.rs`），各自的做法在 `codex/change.rs` 與 `providers/claude.rs`。帳號有哪一家以資料庫為準；中途失敗時資料庫不變，再做一次會接著做。

- **從哪裡**：App 的帳號設定，或命令列，插件不能。`cm create <名稱> --proxy <代理> --with claude --with codex` 新建時就說要哪一家（沒寫是只有 Claude）；`cm edit <帳號> --add codex` 加入，接著說裝到哪、怎麼登入；`cm edit <帳號> --remove codex` 移除，先說清楚什麼會留著，要打出跟著消失的那個指令（`codexN`）才做，`--confirm codexN` 就不問。命令列一律留著對話、登入與設定，要一起刪（`deletesRecords`）只能在 App 裡。不能移除的原因，`cm` 說的和 App 一字不差（`commands/providers.rs` 的測試比對兩邊）。
- **加入**：不啟動 Linux。Linux 在執行就在背後裝，停著的等下次啟動。已經有、但上次沒裝成的，再試一次。公司管理的帳號也能加；回報給公司的仍然只有 Claude 的部分（`docs/monitoring.md`）。
- **移除**依序：
  1. 它是唯一的一家（`reason: only_provider`），它的協作成員卡還有沒做完的任務（`crew_member`），它當駕駛員正在回合中、正要開始、正要自己接著做（`crew_lead`，`goalTitle` 是哪一個目標），或有和它的對話正在回答或等人回答（`conversations_running`），就不移除，也不啟動 Linux。Claude 還要問執行中的 Linux：終端機、SSH 與桌面版裡有沒有 Claude Code 正在做事；五秒內問不到就不移除。
  2. Linux 沒在執行就先啟動，准不准啟動的檢查和開對話時一樣。啟動不了就回那個錯誤，什麼都不變。
  3. 放棄進行中的登入，結束開著但沒在做事的對話（最多等 10 秒），停掉它的程式再移除：Codex 是它的服務與程式；Claude 是 Claude Code 與桌面版（`docs/instance.md`〈沒有 Claude 的帳號〉）。
  4. `deletesRecords` 時連它的登入、對話與設定一起刪；程式剛被另一次移除拿掉的，也照樣刪。Codex 是 `~/.codex`，`~/.codex/worktrees` 裡還有檔案的話，只留下那個資料夾；Claude 是 `~/.claude`、`~/.claude.json` 與桌面版自己的。要刪的資料夾連到別的資料夾，或裡面掛著別的資料夾，就什麼都不動，回 `codex_not_removed` 或 `claude_not_removed`（`reason: linked`）。
  5. 最後才改資料庫。Codex 連同 `codex_accounts` 與 `codex_threads` 裡這個帳號的資料；Claude 只在 `deletesRecords` 時才動登入與額度（`engine_sign_ins`、`team_quota`）。`deletesRecords` 時，這台電腦替它的對話分頁存的紀錄也刪掉；Claude 還有帳號自己那一份對話（`<資料>/instances/<uuid>/conversations/`）與它們的標題、釘選、引擎和分岔關係。共用資料夾裡的對話不刪：看得到那個資料夾的帳號都有份。
- 移除程式或刪資料時沒做完，回 `codex_not_removed` 或 `claude_not_removed`：帳號仍然算有它，已經拿掉的會自己裝回來。
- 做完以後，這台電腦上的指令與 `ssh` 的名字跟著變；加入或移除 Claude 時，代理的出口也馬上再看一次。
- 拿掉的那一家，以前的對話不再列在帳號裡；沒有連記錄一起刪的，加回來就又有。

## 換版本

App 用哪一版 Codex 是寫死的（`crates/cm-instance/src/codex/release.rs`：版本、四個下載檔的大小與 SHA-256），別處都不寫。更新 App 可能帶來新的一版，帳號的 Linux 這樣換過去：

- **舊版先照用**。裡面那一版要是 `EARLIER` 裡的（以前的 App 帶過、現在的 App 也能用），對話馬上能開，新版在背後下載，裝在它旁邊。下載不影響任何人，也不擋 Linux 因閒置而停；下不來就一小時後，或網路恢復時再試，每次從上次停的地方接著下。
- **沒有人在用才換**：沒有一輪在跑、沒有背景的命令，也沒有人在終端機裡開著 `codex`。還有人用就一分鐘後再看。換的時候停掉服務、把 `current` 指到新版、再啟動；開著的對話自己接回來，看不出換過。
- **新版不行就用回舊版**：起不來，或問它有哪些對話答不出來，就指回上一版，這次開機不再試，下次開機再試一次。換過去以後才壞的（連著起不來）也一樣。
- **上一版留著**，直到新版真的有一輪跑完才刪。
- 不在 `EARLIER` 裡的舊版不能用（App 用到的東西它沒有）：對話要等新版裝好。
- 任何一步斷網、斷電或 Linux 停了，下次開機都從那裡接著做。
- 使用者自己在終端機裡開 `codex`，而新版起不來時，也會用回舊版；App 下一次用到服務時就知道。

| 在 Linux 的 `/usr/local/lib/cm/codex/` | 是什麼 |
|---|---|
| `<版本>/` | 官方的整包。解開、寫進磁碟以後才取這個名字，所以有名字的都是完整的 |
| `current` | 連到正在用的那一版 |
| `previous` | 換過去以前是哪一版；新版跑完一輪就沒了 |
| `.download/` | 還沒下完的 |

程式是 `install.sh`（下載、解開）、`codex-renew`（換過去、換回來）、`codex-busy`（問服務有沒有人在用），什麼時候跑在 `keep.rs`；都在 `crates/cm-instance/src/codex/`。

## 一段對話是哪一家

每段對話自己記得是 `claude` 還是 `codex`（`provider`），開始時決定，之後不變。`chat.start` 依序看（`chat/start.rs`，規則在 `chat/provider.rs`）：

1. **接續或分岔**（`resume`）：原來那段的。`provider` 寫了另一家就回 `invalid_request`（`reason: other_provider`、`field: provider`）。
2. **在分頁的 host 裡**（`host`）：建立 host 時定的。和 `provider` 或原來那段不同就回 `conflict`。
3. **其他**：`provider` 寫的；沒寫是 Claude，帳號沒有 Claude 才是 Codex。
4. 插件開的只能是 Claude，不是就回 `invalid_request`（`reason: unsupported`）。所以帳號只有 Codex 時，插件開不了對話。
5. 帳號沒有這樣決定出來的那一家：`provider_missing`（`provider`：`Claude` 或 `Codex`）。

- 原來那段是哪一家，依序看：它還在 daemon 手上時，它的 host；這個帳號裡 Codex 的 host 留下的紀錄（跑過的對話與分岔的來源）；daemon 這次啟動以來 Codex 在這裡開過或分出來的（剛分出來的一段馬上就會打開，那時列表還沒有它）；`codex_threads`；留在這台電腦上的那一份。都沒有就是 Claude。
- host 是哪一家由 `chatHost.create` 的 `provider` 決定，沒給是帳號預設的那一家（同第 3 條沒寫時）。所以要在分頁接續 Codex 的對話，建立 host 時就要給 `codex`。
- `provider` 寫 `codex` 的檢視者要有能力 `codex`（`docs/daemon-chat/protocol.md`〈對話是哪一家〉）。
- 是 Codex 的對話時，`chat.start` 不做只和 Claude 有關的事：不查 Claude Desktop 是不是開著它，也不沿用上次的引擎（`docs/engines.md`）。

## 由誰來跑

- `ByProvider`（`chat/by_provider.rs`）照對話的 `provider`，交給 Claude 的 `DaemonStarter` 或 Codex 的 `CodexStarter`。分頁、手機、插件、子對話與協作開的對話都在這裡分；Claude 的那條路沒有改。
- 聊天這邊只從 `CodexAccounts`（`crates/cm-daemon/src/codex/mod.rs`）認識帳號的 Codex：上次看到的狀態（`status`）與模型（`models`）、哪個帳號的變了（`changes`）、Linux 是不是正在執行（`is_up`）、等它能用（`ready`，需要時啟動 Linux）、在帳號自己的連線上送一個官方的請求（`call`）與聽官方的通知（`heard`）、登入被拒時請它再看一眼（`doubt_sign_in`）。實作是 `Accounts`，見〈帳號的 Codex 現在怎樣〉。`call` 不啟動 Linux：沒在執行回 `instance_not_running`，連不上服務回 `codex_server_failed`。Linux 剛開起來、還沒看過 Codex 裝好沒有時先等一下，最多 5 秒；還在下載或沒裝成就馬上回 `codex_not_installed`。
- Codex 自己替每段對話取 id，開始前不知道。所以新對話和分岔一樣，先用 daemon 產生的代用名：命名前不進列表，命名後看著它的檢視者跟到新的 id，之後送給代用名的指令照樣收下（Claude 的分岔回 `otherChat`，見 `docs/protocol.md`〈daemon 執行的對話〉；手機見 `docs/daemon-chat/remote.md`〈對話的編號〉）。命名前取的標題與置頂跟著它到新的 id；用代用名改名、置頂或刪除的，做在現在的那一段上。
- App 裡只有 `features/claudeChat/provider.ts` 比較是哪一家，其他檔案都問它。

## 一段對話怎麼跑

官方的常駐服務（`codex app-server`）在帳號的 Linux 裡，一個帳號一個；對話由它跑，也由它存。每段對話另外有三樣東西：

| | 在哪裡 | 做什麼 |
|---|---|---|
| 中轉 | `apps/desktop/guest/codex/relay.py` 的角色 `chat`，跑在 host 的橋裡 | 接上服務，兩邊的訊息原樣傳。一行超過 1 MiB 才剪短，剪了哪裡列在 `_cut`；圖片先存成 Linux 裡的檔案再送 |
| 引擎 | `crates/cm-chat/src/codex` | 把官方的訊息翻成對話的中立格式，決定對官方說什麼 |
| 執行者 | `crates/cm-daemon/src/chat/codex` | 開中轉，每一行交給引擎，做引擎要的事。它和 Claude 的執行者用同一個把手、監督者與訊息 |

這種對話沒有終端機，host 只開橋這一個角色。要在終端機裡看同一段，另外開官方的程式，見〈終端機裡的 `codex`〉。

- **開始**：等 `CodexAccounts::ready`，開中轉，`init`，引擎再請官方開始。哪一步都不等 Claude Code。開不成時，host 帶著錯誤碼結束（`codex_not_installed`、`codex_signed_out`、`codex_settings_broken`、`codex_server_failed`、`worktree_failed`；接續時還有封存著、沒有了、終端機裡正在跑的，見〈改名、刪除與拿回來〉）。對話的資料夾一律用 Linux 的寫法交給中轉與官方（`guest_folder`，Windows 上是 `/mnt/cm-host/c/…`），`RunnerStatus` 與列表仍是這台電腦的寫法；Linux 看不到的（例如網路上的）不開中轉，回 `folder_forbidden`。接續與分岔也每次把設定再給一遍：官方放下一段對話以後就不記得了；還有東西在跑時不給（〈對話用得到的工具〉）。
- **中轉斷了**，服務照跑。照 `chat/recovery.rs` 的次數與間隔重開，每次先等 `ready`；使用者停的、帳號停的不重開。新的執行者配新的引擎，從 `conversation.json` 接手：排著的話、哪幾句已經交給官方、收回的話、正在跑的那一輪，然後從官方讀回歷史。官方已經有的話不再送；剛開始的對話官方說沒有，先問十秒，還是沒有才另開一段。
- **先看到什麼**（`first_look.rs`）：過去只在官方那裡，讀回來以前不給檢視者空的快照，免得看起來像新的對話。剛打開的最多等 10 秒；已經開著的照舊顯示原來的，最多 40 秒。
- **剛好碰上官方放下它**：官方放下一段對話要不到一秒，這時請它打開會被拒絕（`is closing; retry thread/resume after the thread is closed`）。引擎認得這句，每秒再問一次，最多十次，連同設定一起給；畫面這段時間仍是「正在打開」。
- **結束**：沒有人接著，官方也不會停正在跑的那一輪，等人批准的也一直等著；留在背景的命令只多留一分鐘，之後官方放下整段對話，連同它的工具程式一起結束（`thread_unload_delay_secs`，預設 60 秒，每種狀態都試過）。所以使用者結束對話時，先停掉那一輪與背景的命令再放掉中轉，最多 5 秒；中轉已經不在，就另開一條只為了停的，最多 30 秒（`left.rs`）。手機或「繼續」接手時只讓路，不停；沒有人看而由 daemon 放掉的也不停，之後接得回來，只是背景的命令同樣只多留一分鐘。
- **閒置**（`chat_host/codex_turns.rs`）：一輪在跑、等人回答、子代理還在做、背景的命令還在跑，都不算閒置。計畫在等人看時也不算：那一輪在官方那裡已經結束，所以由引擎告訴 host（`Host::set_plan_open`）。
- **送圖片**：官方讀不了一張圖時不報錯，只有模型知道，所以送出前就要擋下來。App 先看每一張畫不畫得出來、有沒有超過 8 MB；daemon 再看一次格式；中轉存成 Linux 裡的檔案（`~/.cache/cm/codex-images/<host>/`，放掉中轉就刪），引擎才用官方的 `localImage` 帶著路徑送。有一張沒送成，那句話和它的圖都留著，並說是第幾張、為什麼（`docs/daemon-chat/protocol.md` 的 `image_failed`）。前一個中轉還佔著資料夾時，新的用旁邊的一個。
- **舊圖片**：官方的條目只剩路徑，圖在官方自己的紀錄裡（`~/.codex/sessions`、`archived_sessions`）。`chat.image` 要的不是剛送的那幾張時，請中轉照條目的編號和第幾張去找（`pictures.py` 的 `read_image`），分岔的沿著來源往上找，超過一行 1 MiB 的分段送；讀回來的在 daemon 留五分鐘（`chat/codex/old_images.rs`）。沒有打開的對話由帳號自己的中轉來讀，同時最多四張（`codex/pictures.rs`）；Linux 停著就讀不到，也不會為了一張圖把它打開。App 看到哪張才讀哪張，一次一張（`viewer/pastImages.ts`）。找不到就說讀不到，不拿別張頂替。回到以前的一句時，畫面手上只有那一輪的編號（官方照它分岔），所以也認這個：拿的是開那一輪的那句話的圖，同一輪裡後來補說的不算（`branch/branchActions.ts`）。回到第一句時開的是新的對話，畫面先看得到，中轉還沒開好，要圖會被回 `notReady`：隔 0.4 秒再要，最多 25 秒（`viewer/daemonAsk.ts`）；還是拿不到的，說出有幾張。官方有兩個還沒打開的功能（`rollout_image_blobs`、`local_thread_store_compression`）會把圖移出紀錄，換官方的版本時要再確認舊圖還讀得到。
- **計畫模式**：模式 `plan` 是官方的 `collaborationMode: plan` 加唯讀的沙箱；換回別的模式時要送 `default`，官方才會停止規劃。官方不等人對計畫說什麼：寫完計畫，那一輪就結束了。所以由引擎來問（`codex/plan.rs`、`conversation/plan.rs`）：那一輪好好結束、後面也沒有話要送時，寫著計畫的那一列變成計畫卡。中途停下、出錯或被剪短的計畫不問。
  - 「開始執行」：換成卡片上選的模式，再送官方自己那句 `Implement the plan.`。官方只認這一句，所以原樣送；對話裡顯示成通知 `codex_plan_go_ahead`，不露出英文；它開了新的一輪時帶著那一輪的編號（參數 `ref`，和人說的話一樣，只給桌面），從計畫那裡分岔、倒回才停得對地方。這句話沒送到時，卡片再問一次，模式也換回來。
  - 寫了要改什麼：當成人說的下一句話送出，照舊規劃。什麼都沒寫：把卡片收起來，計畫照原樣留在對話裡，官方什麼也不會做。
  - 人說了別的話、別的程式接著說，卡片就收起來；別處送來的正好是那一句時，算是在別處批准了，只是不知道用的是哪種模式。
  - 重新接上或再打開對話時，計畫是最後說的、對話還在計畫模式，才再問一次。
  - 官方的歷史先列先收尾的，計畫總比同一句話剩下的部分早收尾，所以讀回來時照開始的時間排。兩樣在同一毫秒開始時，把計畫放到緊跟著它的那句話後面（`past/plans.rs`），和當場看到的一樣。
- **不等人的提問**：官方的模型可以順口一問，問完照樣做下去：那是一句帶著 `questions` 的話（`agentMessage`，`delivery: async`），官方不等回答。引擎把那一列變成提問卡，標上 `isInPassing`（`codex/in_passing.rs`、`conversation/in_passing.rs`）。對話的狀態照舊，不說在等人，桌面的通知窗和手機的推播也不拿它當「需要你」；問完就收工時，它們寫的最後一句是還沒回答的題目（`chat/last_line.rs`）。卡片裝不下整句話時（多於四題、題目一樣、除了問還說了別的），照原樣留在對話裡。
  - 回答照官方桌面版的寫法當成一句話送出（`<send_user_message_question_reply>`）：排在別的話前面，自己一句，在跑的那一輪下一步就讀到；沒有在跑就另開一輪。對話、排隊和手機上看到的只是答案，不露出那段標記。還沒送出就收回時，卡片再問一次。
  - 人看到以後說了別的話，卡片就變回模型說的那句話。問出來以前就寫好的不算，不管還在排隊還是已經交給這一輪；子對話的回報、協作送來的也不算，那不是人說的。這些靠我們自己的 key 認，從歷史重讀時分不出先後，後面有話就當作說過了。中途停下、那一輪結束、斷線重接、daemon 重新啟動以後，卡片都還在。別處用同一種寫法回答的也算數，只是不知道是誰。
  - 往回翻歷史時，沒有回答的是模型說的話；只有接上對話時才再問。最多留著最新的五十句。
- **要保密的提問**：題目可以標著 `isSecret`（官方沒有把這個標記教給模型，平常少見）。它是一張停下來等人的提問卡，回答原樣交給官方，我們這邊只留下「答了」：卡片上那一題的回答是空的（`codex/asking.rs` 的 `kept`），不進事件、通知與 log，`QuestionAnswer` 印出來也只有字數。斷線後官方再問一次時，要重新打。手機和桌面的通知窗打的字都看得見，所以不能在那裡回答。官方自己的紀錄（`~/.codex/sessions`）照樣留著原文，這是我們管不到的，卡片上會寫明。
- log 不寫對話的內容、信箱與網址的參數。

## 子代理、命令、技能、速度與插話

都走對話自己的中轉：引擎決定對官方說什麼，畫面只看協定的欄位，所以手機和舊的畫面看到不認得的欄位也照常。

- **子代理**（`codex/subagents/`）：官方用兩種項目說同一件事。新的 `subAgentActivity` 一開始就說子代理自己那段對話（官方的 thread）的 id，不說交代了什麼；舊的 `collabAgentToolCall` 帶著交代的話，做完才說 id。引擎把兩種都變成 `Agent` 工具，所以任務面板、點開看和手機都和 Claude 的一樣，做了什麼取自它自己的那段對話。
  - **停**（`conversation/stop.rs`）：官方的 `turn/interrupt` 只停一段對話的一輪。停一個子代理只動它自己那一輪和它等著的命令；停這一輪、結束對話時，每個還在做的子代理都一起停。
  - **面板沒有列的**：往上翻的舊頁和重新打開的對話裡，子代理點開時才讀（`chat.ask` 的 `read_subagent`，帶著那一列的 id），一次讀一個，回的和面板的任務同一個樣子。走帳號自己的連線，不啟動 Linux：沒在執行、官方已經沒有那段對話，都寫明原因。留在這台電腦上的那一份不含子代理做了什麼。
- **背景的命令**（`codex/running/`）：一輪結束還在跑的命令列在任務面板，看得到它寫的最後一段，可以停（`thread/backgroundTerminals/terminate`）。
- **命令**（`codex/slash/`、`conversation/orders.rs`）：官方的服務不認得「/」開頭的字，能用的只有 App 自己列的。`/compact`（`thread/compact/start`）和 `/review`（`review/start`）由引擎做；`/new`、`/model`、`/skills`、`/mcp`、`/usage` 由 App 打開對應的畫面（`features/claudeChat/slash/`）。其他「/」開頭的，還有帶著圖的，都是一般的話。
  - **算不算命令**只看 `cm_chat::codex::is_command`：大小寫要對；`/compact` 後面不能有字；`/review` 後面可以接 `branch <分支>`、`commit <提交> [標題]` 或自己的話，沒寫就看還沒提交的變更。App 的 `slash/agentCommand.ts` 照同一套，兩邊的測試是同一組例子。
  - 兩個都自成一輪，用對話接下來的設定跑：先用 `thread/settings/update` 說好模式、模型、強度與速度，官方收下才開始。前一輪還在跑就排著，因為官方會為了它停掉那一輪。
  - **壓縮**不是人說的話，也不算做完一輪：對話裡沒有那句 `/compact`，正在壓縮時 `ChatDesktop.compactingSince` 有值，做完留一行通知 `codex_compacted`，不通知「完成了」。**審查**那句 `/review …` 留在對話裡，結果是它最後說的話；官方的 `turn/started` 與 `turn/completed` 給的 id 不同，兩個都算同一輪。
- **技能**（`codex/slash/skills.rs`）：打開對話時、官方說 `skills/changed` 時問 `skills/list`，和命令一起給桌面，標著 `isSkill`。只列名字是一個詞的，最多 200 個；和命令同名的不列。那句話以 `/名字` 開頭時，引擎換成官方的 `skill{name, path}`，後面的字照送；自己打的 `$名字` 是一般的字。
- **速度**（`codex/controls/speed.rs`）：模型的 `serviceTiers` 就是 `ModelChoice.tiers`，不列標準的那一檔。人選過才對官方說，之後每一輪都帶著，也和對話存在一起。接下來的模型沒有那一檔就送 `default`（標準），換回有的模型時又照選的跑；官方收到模型沒有的檔不會說，所以由引擎看。官方複製出來的對話不帶速度，分岔的那一段從標準開始。
- **插話**（`conversation/steer.rs`）：工作時送出的話平常等這一輪結束。「現在就告訴它」（`SendWhen::NextStep`；已經排著的用 `DesktopAction::TellNow`）用 `turn/steer` 放進正在跑的那一輪，下一步就讀到，什麼都不停。官方收下、模型還沒讀到時，那句的 `stage` 是 `handed`，不能再收回或改；中途停下時還沒讀到的，停下以後再送一次。壓縮和審查不收別的話，剛好結束的那一輪也收不到：那句留在原來的位置，等這一輪結束。圖片可以插進去；帶技能的不行，官方只在一輪開始時把技能的內容交給模型，中途照收卻不給，也不說，所以和命令一樣等這一輪結束（`orders.rs` 的 `needs_own_turn`）。
- **沒有獲准的步驟**：官方標 `declined` 的命令與改檔、被人拒絕的 MCP 呼叫，引擎標上 `isRefused`，狀態仍是 `stopped`。網頁看這個標記寫「沒有執行 …」和「已拒絕」（`toolActivity.ts` 的 `isTurnedDown`）。先被 Codex 自己的限制擋下、再請人放開而被拒絕的跑過一次，官方說的是 `failed`，照失敗顯示；規則直接不准的命令，官方只告訴模型，對話裡看不到。Claude 不送這個標記，它的列照舊。
- **Codex 的提醒**（`conversation/warnings.rs`）：官方的 `warning` 變成一行通知 `codex_warning`，`detail` 是原話，同一段對話裡同一句只寫一次。子代理的不寫；為了我們自己打開的功能而說的也不寫。

## 開在 worktree 裡

新對話可以開在新的或已有的 worktree 裡，和 Claude 的一樣。`claude --worktree` 由 Claude Code 自己建；官方的常駐服務不會建，所以由對話的中轉來（`guest/codex/worktrees.py`）：`init` 帶著 `worktree {name, base, isExisting}`，先建好或打開，再接上服務，對話從一開始就在那個資料夾裡。

- **建在哪裡**：地方和名字都和 Claude Code 的一樣：`<儲存庫>/.claude/worktrees/<名稱>`，分支 `worktree-<名稱>`；沒給名稱就取一個沒人用過的。起點 `fresh` 是這個儲存庫上次看到的遠端預設分支（不去遠端拿新的），沒有遠端就是現在的 commit；`head` 是分頁的資料夾現在的 commit。同名的已經在了，就直接打開它。大的儲存庫在慢的共用資料夾上要好幾分鐘，最多等 15 分鐘。
- **同一份清單**：清單、狀態、移除、忽略用的都是原來那一套（`guest/claude-gui/worktrees.py`），不管是和哪一家的對話建的。那一套只找得到 Claude 的對話紀錄，所以每個 worktree 最後一段對話由 daemon 補上 Codex 的（`chat/codex/in_worktrees.rs`，從 `codex_threads`）：兩家裡最近說過話的那一段算數。
- **有人在用**：對話的指令由共用的服務跑，兩個指令之間沒有任何程式站在 worktree 裡。所以中轉自己站進去，再替它上 git 的鎖（`codex session <名稱> (pid … start …)`，寫法和 Claude Code 的一樣，別的帳號的 Linux 也認得），對話結束才放開；有對話開著就不能移除。反過來，服務替對話開的 MCP 程式一直站在那裡，對話結束了也不走，那不算有人在用。
- **關分頁時一起移除**：App 把移除交給正在結束的那段對話。執行者先請引擎停掉還在跑的，才把移除交給中轉（`lifecycle.rs` 的 `say_last_words`）；中轉離開 worktree，等裡面沒有人了再移除，回答完就結束。
- **接續與分岔**：官方記得每段對話在哪個資料夾，接續時不寫資料夾，它就留在原處，中轉跟過去站好、上鎖。寫了別的資料夾，官方會把它搬走，所以只有分岔到選定的 worktree 時才寫。它的 worktree 已經被移除的，改在分頁的資料夾裡接著做，對話裡寫一行「離開 worktree …」。
- **重開**：名稱是自動取的、一句話都還沒說就斷了的，重開時用同一個，不再建一個（`chat/codex/worktree.rs`）。
- **開不成就不開始**，絕不改在原來的資料夾裡開：host 帶著 `worktree_failed` 結束，`reason` 是原因，`detail` 是 git 自己說的那一句。建到一半的由中轉收拾乾淨。
- **`codex --worktree` 開的**：使用者在終端機裡自己開的，官方放在 `~/.codex/worktrees/<編號>/<資料夾名稱>`，沒有分支。清單在我們的後面列出它們，名稱是那個編號，標上 `keeper: codex`；看得到裡面有什麼、接得回那裡的對話，但是不移除、不上鎖，也不改它的 `.git`。帳號沒有 Codex 時不列，手機的清單也不列。

## 對話列表

帳號的 Codex 有哪些對話，由官方存在 Linux 裡。daemon 在帳號自己的連線上問（`codex/threads.rs`，`thread/list`），記在 `codex_threads`；側邊欄、手機的列表與最近的對話都從資料庫來（`docs/conversation-sync.md`〈對話列表〉），所以 Linux 停著時照樣在，看列表也不會啟動它。

- **什麼時候讀**：連線每次打開就整份讀一次，因為關著時什麼都聽不到。開著時，官方說哪一段開始、開始或跑完一輪、改名、封存、拿回來或刪除了，0.3 秒後只讀那幾段。官方的程式在終端機裡自己做的（`codex exec`、`codex archive`）誰都不通知：有人在電腦上看列表，而上次整份讀已經過了 1 分鐘（連線沒開著時是 10 分鐘），就再整份讀一次；手機看列表時也是，但只在連線開著時，歇著的服務不會因此啟動；終端機裡的 `codex` 正用著服務時也是。
- **怎麼問**：依開始的時間翻，一頁 100 段；只要指定的幾段時用 `includedThreadIds`，一次最多 100 段。`useStateDbOnly` 一定要是 `true`，不然官方每次都翻過所有的檔案，三千段要好幾秒。`modelProviders` 給空的，不然只列現在設定的那一家。有一頁讀不到就當作沒有讀，資料庫不動。
- **哪些不列**：子代理的、附在別段上的、不留紀錄的、還沒有人說過話的。封存的記著，但不列。
- **標題與時間**：官方的 `name` 是使用者取的標題（〈改名、刪除與拿回來〉），沒有就用第一句話的第一行。第一句只有圖片時，官方寫的是英文的 `[Image]`：當作沒有字，和 Claude 的一樣用資料夾的名字。時間看 `recencyAt`；`updatedAt` 在封存的拿回來時也會變。
- **`codex exec` 跑的**算背景執行，預設不顯示；有人在 App 裡接著聊過以後，就一直是一般的對話。
- **新分頁上「最近的對話」**：這個資料夾裡的，也從這張表來（`chat/codex/recent.rs`，`chat.ask` 的 `list_sessions`），中轉程式沒有這份清單。
- 每個帳號的 Codex 各有各的對話，不像 Claude Code 的能由幾個帳號共用。

## 對話用得到的工具

和 Codex 的對話拿到的 MCP 伺服器，和 Claude Code 在同一個資料夾拿到的是同一份（`mcp/offer.rs`），只換成 Codex 的寫法（`mcp/codex/spelling.rs`），開始、接續、分岔時放在 `config` 的 `mcp_servers` 裡交給官方（`mcp/codex/servers.rs`）。它只算這段對話的，不寫進任何設定檔。

- **準備不好的時候**（電腦太忙、Linux 沒有回答）：等多久、試幾次和 Claude Code 用同一份（`mcp/session.rs` 的 `Tries`，`docs/mcp.md`〈`claude` 工作階段的設定〉）。要等的是帳號自己的那條連線、hub 和 `config/read`；官方答這幾句都不到 10 毫秒（0.180.0 實測），慢的是到它那裡的路。log 逐次寫明每一步花了幾秒（`steps`），做不成的另有 `reason`。
  - 成員與駕駛員的不開：host 帶著 `busy`、`reason: tools_not_ready` 結束，協作照沙箱太忙自己再試。中轉斷了重開時也一樣。
  - 使用者的照開，`ChatDesktop.lacksTools` 說沒接上，畫面和 Claude 的是同一句。關掉再打開就會接上：那時是新的連線，官方照新帶的設定打開它（0.180.0 實測），說過的話都在。
  - 官方還開著、不帶設定接續的（見下面〈接續時不打斷還在跑的〉），有什麼工具照它打開時的；當時沒接上的，daemon 記著，照舊寫沒接上。成員與駕駛員的不這樣將就，帶設定重開。
  - 已知的限制：同一段對話也開在終端機裡時，官方不照新帶的設定重開它，關掉再打開也接不上；終端機那邊也關掉再開。
- **等工具多久**：每個伺服器都寫明 `tool_timeout_sec`，和 Claude Code 等得一樣久。官方預設 5 分鐘，在這台電腦編譯光排隊就可能超過。
- **不給的**：名字官方不收的（只收英數字與 `_:@/.-`），和舊式的 `sse` 網址，官方沒有辦法連。帳號級插件只有工具，它帶的技能、指令與子代理不給（`docs/account-plugins.md`）。
- **不用問人的**只有 Claude Manager 自己的工具，照給 Claude Code 的同一份規則（`--allowedTools`）寫成 `approval_mode = "approve"`。認的是伺服器的 id，不是名字：使用者的、專案的、插件的工具，叫什麼名字都照樣問。
- **令牌**：一個帳號的所有對話都在官方的同一個程式裡，它們的 MCP 程式也都由它啟動，看 pid 分不出是哪一段。所以每段對話有一個自己的令牌，放在 `cm-mcp` 的環境變數 `CM_CONVERSATION` 裡，連線時交給 daemon（`docs/mcp.md`〈Linux 裡的 `cm-mcp`〉），daemon 換成對話的名字以後不再往下傳。令牌跟著對話，改名與 daemon 重新啟動都不換；不寫進 log、錯誤與官方的對話紀錄；換一個帳號就沒有用。它只用來分出是哪一段，不是安全邊界：同一個 Linux 裡的程式本來就讀得到彼此的環境。
- **協作的 `task` 與 `crew`**：官方可能讓同一個 MCP 程式跨過好幾次執行。所以設定裡只寫 `builtin:own/task`、`builtin:own/crew`，不寫那次執行的憑證；每次呼叫才看這段對話現在在哪一次執行裡（`crew/tools/own.rs`），兩次之間的呼叫會被拒絕。
- **子對話的三個工具**：`start_session`、`send_to_session`、`list_sessions` 在名叫 `cm` 的伺服器裡（`builtin:own/cm`，`mcp/builtin_sessions.rs`），和 Claude 的對話從外掛得到的一樣，照同一份規則（`docs/daemon-chat/remote.md`〈子對話（P3）〉）。只有使用者自己的對話有，協作的沒有，終端機裡的 `codex` 也沒有。官方只在接上伺服器時讀一次工具，所以帳號後來才有的另一家，工具說明要到對話下次開啟才寫出來；`list_sessions` 說的一直是現在的。
- **使用者自己設過的名字留給他**：先用 `config/read` 一層一層看（`mcp/codex/theirs.rs`），`~/.codex/config.toml` 與專案裡有的整個不給，標頭與環境變數也不給。官方把幾層設定逐項合起來：給了同名的，我們標頭裡的金鑰就會送到他寫的那個網址去。還沒決定信不信任的專案也算，因為官方可能就在開始對話時信任它；他說了不信任的才不算。只有協作的 `task` 與 `crew` 例外，他有同名的程式時照樣給，不然那段對話沒辦法回報。
  - 只寫了 `enabled = false` 的，是把我們給的那個關掉，照他的。
  - 同一個名字在兩層裡一個是程式、一個是網址時，官方不肯開任何對話，所以也不給。
- **第一輪等多久**：伺服器還沒起來時最多等 10 秒，daemon 自己開的對話 30 秒（`mcp_optional_startup_grace_ms`）；使用者寫過就照他的。起不來的伺服器馬上算失敗，不擋對話。
- **接續時不打斷還在跑的**：官方還開著這段對話時，帶任何設定去接（即使和原來的一樣），它都會重開一次，背景的命令跟著結束。所以有一輪在跑、有背景的命令或子代理還在做，或只是中轉斷過時，接續不帶設定，只請官方把結束了的 MCP 程式再啟動（`config/mcpServer/reload`）；這之間換的模式與模型隨下一輪送。只為了停下它而開的中轉（`left.rs`）不給工具。

### 終端機裡的 `codex`

官方自己的程式在帳號的終端機裡照樣能用，用的是同一個服務，所以和 App 看的是同一段對話：一邊說的話，另一邊馬上看得到；一邊答掉的卡片，另一邊的跟著收掉；關掉終端機，正在跑的那一輪照樣做完。都在離線試驗台上用真的 Codex 0.180.0 看過。

- **App 開的**（桌面的［在終端機繼續］，`features/terminal/besideChat.ts`）：一個 Shell 分頁，跑 `codex resume <編號>`。協定沒有為它多一種程式：舊的視窗讀不出沒見過的種類。它是哪一家寫在 `SessionInfo.provider`。
  - 在對話自己的資料夾裡開（對話在 worktree 裡就是那個 worktree）。從別的資料夾開，官方會先問要用哪一個。
  - 還沒說過話的對話接不起來，官方說找不到，所以那時沒有這個按鈕。
- **先等什麼**：帳號有 Codex 時，要開的指令是 `codex` 就先等 `CodexAccounts::ready`（`streams/attach/opening.rs` 的 `await_codex`），等的是 Codex 裝好，不是 Claude Code 裝好；等的時候打的字留著。沒裝成就說是哪裡沒裝成。服務起不來、設定寫壞了照樣開，官方的程式最會說是哪裡不對；沒登入也照樣開，它有自己的登入畫面。
- **這台電腦的終端機**：`codexN` 和 `claudeN` 並列，帳號有 Codex 才有；`cm codex <帳號>` 是同一件事。在帳號裡、目前的資料夾執行 `codex`，參數原樣交過去。資料夾還沒共用、Linux 沒開時，問的與說的都和 `claudeN` 一樣。帳號沒有 Codex 就說沒有，不為它開機。
- **使用者自己打的**：`codex` 是我們放的一小段（`cm-instance` 的 `codex/codex-launcher`），先把服務叫起來再換成官方的程式。不這樣，官方會在 `~/.codex/packages` 放一份自己的副本（490 MB），另外開一個服務和一個更新程式。

不管怎麼開的，我們都沒有機會替那段對話帶設定。所以在每個資料夾都一樣的那些伺服器（這台電腦 user 範圍的、手動加入的、內建的、`ssh`、帳號級插件的），另外寫進全機的設定 `/etc/codex/config.toml`：

- **什麼時候給**（`mcp/codex/account.rs`）：Linux 在執行、Codex 裝好、hub 也在的時候給一次，之後清單變了才再給。App 裡改的馬上給，這台電腦的設定檔與插件每分鐘看一次。已經開著的對話從下一輪起照新的。
- 這裡的工具一律先問人。`cm-mcp` 帶的是 `CM_CONVERSATION=any`，表示哪一段對話都可能：不然它們看起來全是官方那一個程式的，會一起擠在一段對話的連線上限裡。
- **帶標頭的網址不給**：標頭裡多半是金鑰，而這一份只有一個檔案，每個資料夾都照它，專案寫了同名的別的網址時，金鑰就會送到那裡去。所以這種伺服器只有 App 裡的對話用得到，那裡開始前先看過專案寫了什麼；「MCP 伺服器」頁上會說。
- App 裡的對話也看得到這一份。同名的和它自己那一份逐項合起來，兩邊都寫了的照對話的，所以令牌與不用問人的規則照舊。`task` 與 `crew` 這兩個名字留給協作，這一份裡沒有。

**使用者自己的設定先算數，而且從不改它。** 官方把幾層設定合起來看，只要有一個名字合不起來（一層說是程式、另一層說是網址；或他寫了 `enabled = false`，卻沒有哪一層說怎麼連），就一段對話都不開，服務也起不來。所以全機的設定由 Linux 裡的 `codex-settings` 來寫（`cm-instance` 的 `codex/settings.rs`、`codex/settings.py`），我們的程式每次要啟動 Codex 前（開始對話、終端機的 `codex`、放好我們的檔案時）都先跑它：

1. 用使用者的身分讀 `~/.codex/config.toml`、`~/.codex/*.config.toml`，與專案的 `.codex/config.toml`。只讀。官方收 TOML 1.1，Python 的 `tomllib` 只到 1.0，所以多出來的那幾種寫法先換成舊的再讀；官方自己也讀不了的當作沒說，它會告訴他。
   看的專案是他信任的，加上要開對話的資料夾，不論信不信任：官方可能就在開始對話時才信任它。App 開對話時把資料夾交給 `codex-service start`，終端機的 `codex` 交的是打指令的地方，或 `-C`、`--cd` 寫的。這份設定只有一個檔案，其他時候跑 `codex-settings` 的又不知道資料夾，所以最近的 16 個記在 `/run/cm-codex-settings.folders`，之後每次都算。
   每個資料夾和官方看得一樣遠：往上到最近一個有 `.git` 的，沒有就只看它自己。再上面的不看，把整個家目錄分享給帳號的人，那裡的 `.codex` 是這台電腦自己的 Codex 的。
   共用資料夾可能一直不回答，讀它的程式這時誰也結束不了。所以每個掛載點由一個自己的程序去讀，2 秒沒有回答就當作沒說；同一個地方最多留一個在等，之後的馬上跳過。
2. 他說了怎麼連的名字整個留給他；他只多寫了幾項的（例如逾時）用我們的；我們沒有這個名字，或他寫的和我們的連法合不起來，就補一個關著、什麼都不做的。
3. 內容變了才寫，寫了就請服務重讀（`config/mcpServer/reload`）。看不了他的設定時，已經有的檔案照舊。

清單裡的網址可能有金鑰：daemon 交來的那份（`/etc/cm/codex-servers.json`）只有 root 讀得到，寫好的設定也只有 root 與這個帳號的使用者讀得到。

還是會合不起來的，官方就不肯在那裡開對話：

- 剛看完，那個檔案就變了；或在終端機裡已經開著的 `codex` 用 `/new` 開新的一段，那不經過我們的程式。再開一次就好，終端機裡是離開再打一次 `codex`。正開著的對話不受影響。
- 使用者自己的兩個檔案（例如 `~/.codex/config.toml` 與專案的）把同一個名字寫成兩種連法。官方本來就不收，要他把其中一個換個名字。
- 他用 `project_root_markers` 換了專案最上層的記號，官方就比我們看得遠。

App 收到的是 `codex_settings_broken`，帶著那個名字（`server`）：畫面說是這個資料夾自己的設定和帳號裡的合不起來，請他再試一次，不叫他去改帳號的設定檔；手機與 `cm` 說的也是這一句。

### 用量面板裡的 MCP 伺服器

面板列的是這段對話真的有的伺服器，樣子和 Claude 的對話一樣（引擎的 `codex/conversation/mcp.rs`）。官方只在每個伺服器啟動時說一聲（`mcpServer/startupStatus/updated`）。後來自己結束的、使用者關掉的、接上連線以前就在跑的，還有各有幾個工具，它都不說，所以面板開著時才去問（`mcpServerStatus/list`）：

- **用名字一個一個問**：官方照這段對話現在的樣子回答，有一輪在跑也馬上回。每個在聽到它的消息以後問一次；連著的之後每 30 秒再問一次，回答裡有它全部的工具，所以不更勤。
- **整份只問一次**：為的是沒有人說過的名字。官方這時會把沒連上的每個都再連一次，有一個不回答就要半分鐘以上，所以等到沒有伺服器在啟動才問。這份回答來得晚，它說的和聽到的不同、只有設定檔才有、只有這段對話才有的，都再用名字問過才算。
- 沒連上的原因用官方當時說的那句。要登入的不寫原因，畫面自己說怎麼登入。

「重新連線」請官方把伺服器都重新載入（`config/mcpServer/reload`），成不成看那個伺服器自己的狀態，不看載入的回答：帳號裡只要有一段對話的設定合不起來，官方就回錯誤，其他對話裡結束了的伺服器卻照樣再啟動。有一輪在跑時官方也馬上載入，不等它結束（跑著指令、叫著工具、模型還在回答都試過）。但不回答的伺服器要等到它自己的期限，所以 60 秒沒有結果先回 `unconfirmed`，之後的結果用同一個 key 蓋過去。

## 編譯在哪裡跑

和 Codex 的對話照帳號的同一個選擇（輸入框下方的「硬體加速／沙箱隔離」，`docs/host-builds.md`）：選這台電腦時，在共用資料夾裡編譯、測試、安裝套件的指令會被擋下，請它改用 `host` 工具；換到沙箱，同一段對話的下一條指令就放行。擋的是 `/etc/codex/requirements.toml` 裡的 hook，所以在終端機自己打的 `codex` 也一樣。它在沙箱裡跑的指令最多用多少記憶體與處理器，見同一份的〈資源上限〉。

官方對被擋下的指令只說原因，歷史裡也沒有它，所以那一列只在對話開著時看得到，從官方讀回來的過去沒有。

## 帳號自己的說明文件

和 Codex 的每段對話都照帳號自己的 `~/.codex/AGENTS.md` 做，就像 Claude Code 照 `~/.claude/CLAUDE.md`。帳號設定的「個性化」頁可以編它：`codex.instructions`、`codex.saveInstructions`，做法見 `docs/protocol.md`〈CLAUDE.md 與 AGENTS.md〉。官方怎麼讀它（用 0.180.0 試過）：

- 不論多長都整份讀。專案的那幾份另有上限：從專案最上層往下合起來算，超過的截掉，再後面的整份不讀，官方只在對話開始時警告一次，畫面上看不到。官方的上限是 32 KiB，而 Claude Code 是整份讀的，所以我們在 `/etc/codex/config.toml` 放到 256 KiB（`project_doc_max_bytes`），使用者自己的 `config.toml` 寫了就照他的。
- 存了就算數：正開著的對話從下一句話起照新的做，不必重開。
- 專案裡沒有 `AGENTS.md` 時讀它的 `CLAUDE.md`，兩個都有就只讀 `AGENTS.md`。這是我們在 `/etc/codex/config.toml` 寫的（`project_doc_fallback_filenames`），使用者自己的 `config.toml` 寫了就照他的。
- `~/.codex/AGENTS.override.md` 裡有字時，官方只讀它、不讀 `AGENTS.md`。設定頁不編它，也不提。

## 改名、刪除與拿回來

都由 Codex 自己做（`codex/titles.rs`、`codex/removal.rs`），走帳號自己的連線，所以在終端機裡看到的也一樣。App 另外記的只有標題、置頂與子對話連結，和 Claude 的對話同一處（`conversations/codex.rs`）。

- **改名**：標題馬上存進 `conversation_labels`，Linux 停著也能改；Codex 在下一次讀列表時知道（`thread/name/set`），改名之後會馬上讀那一段。Codex 沒收下的（例如封存著），下次再說。空白併成一格、去掉控制字元、200 字以內，兩邊記的一樣，所以每個標題只說一次。
- **兩邊都改過名**：Codex 還沒聽說的那個算新的；它已經知道、後來在別處又改了的，以別處的為準，App 裡的標題就拿掉。Codex 的資料庫沒了、自己重建時名字會全部不見，那不算改名：App 裡的標題留著，再告訴它一次。
- **拿掉標題**：Codex 不會放棄取過的名字，所以改成第一句話的第一行，第一句只有圖片的改成資料夾的名字；從來沒有取過名字的，就是沒有標題。
- **刪除**（`thread/delete`）：Codex 裡的、留在這台電腦上的那一份、標題、置頂與連結一起刪。Linux 沒在執行時不能刪。App 裡開著、或有一輪正在跑時（`thread/read` 的 `status`），先回 `conversation_in_use`（`place: linux`），使用者同意才結束它再刪。子代理的對話 Codex 會一起刪；Worktree 留著。
- **審查留下的**（`/review`）：每次審查在 Codex 裡另有一份自己的紀錄，裡面有它讀過的程式碼，哪個列表都不顯示，Codex 也不會跟著對話一起刪。所以對話真的刪掉以後，App 找出在它裡面做的審查一起刪（`codex/reviews.rs`）。清單不說一份審查是誰的，要用 `thread/read` 逐份看 `parentThreadId`，只刪正好是這段對話的；讀不到、沒說是誰的都留著。找不到或刪不掉時，對話照樣算刪掉了，日誌記一行。
- **終端機裡正在跑它**：`codex exec` 不經過帳號的服務。它跑著的時候，Codex 不讓別人刪除、封存、打開那段對話（`already has an active writer`），`thread/read` 卻說沒有開著。所以刪除與接續都回 `conversation_in_use`（`place: terminal`），使用者同意結束（`stop`）也一樣：App 停不了那個程式，等它跑完就好。以前說的話照樣讀得到，改名與分岔也照常。
- **還有從它分出去的對話**：那些對話前面說過的話還在它這裡，Codex 不肯刪。這時改成封存（`thread/archive`），它馬上離開列表，答案帶 `isKeptForForks`；資料庫記下 `wants_delete`。等最後一段需要它的也刪了，不管是在 App 還是在終端機裡刪的，下一次讀列表時就真的刪掉它。
- **拿回來**（`thread/unarchive`）：打開封存著的對話時說它已經從列表拿掉；使用者要拿回來，就帶著 `resume.unarchive` 開始對話，先拿回來再接上。拿回來過的不會再被刪，在終端機裡用 `codex unarchive` 拿回來的也是。中途斷線重接時不會再拿回來一次。

## 分岔與倒回

都從對話自己的中轉請官方複製（`chat/codex/ask.rs`，`thread/fork`），原來那段一個字都不動。

- **停在哪裡**：官方只在兩輪之間切，所以停在人開了一輪的那句話之前（`beforeTurnId`），或整段都要。有一輪正在跑也能分岔：停在它之前，或連它一起帶走，已經做到哪裡就到哪裡。插進正在跑的那一輪裡的話沒有自己的一輪，不能停在那裡。
- **複製好以後**馬上放手（`thread/unsubscribe`），接它的那個分頁再用 `thread/resume` 打開，照新對話自己的模式、模型與 MCP 伺服器。那句話之前什麼都沒說過的，複製出來是空的，刪掉它，改成開一段新的。
- **倒回**就是分岔出新的一段接替原來那段。只有對話退回去，**檔案不會退回**；原來那段留在列表裡，標題加上「倒回前」。
- **從計畫那裡**：人同意計畫的那句話也算開了一輪（〈一段對話怎麼跑〉的「計畫模式」），所以停得到它之前。官方複製出來的不在計畫模式，接它的人就用計畫模式開始，引擎才會再問一次計畫（App 的 `branch/branchActions.ts`、手機的 `chat/phone_branch.rs`）。那句英文不會回到輸入框。
- **回到輸入框的**是那句話裡人自己打的字，還有幾張圖。

## 留在這台電腦上的對話

對話的內容由官方存在 Linux 裡，Linux 停著就讀不到。所以 daemon 自己留一份（`codex/kept/`），放在 `<資料>/instances/<uuid>/codex-conversations/<對話 id>.jsonl`，只有使用者自己能讀。**它是明文**：說過的話、工具做了什麼、指令印了什麼都在裡面，和 Claude 的對話庫一樣；沒有誰登入了，也沒有圖片本身。Linux 開著時一律讀官方的，這一份只在讀不到時用，而且寫明到什麼時候為止。

- **什麼時候寫**：每次讀完對話列表，就把有變化的各補到最新，一段接一段，最近說話的先，走帳號自己的連線。不為它啟動 Linux 或 Codex 的服務，也不在 Codex 裡打開對話。有沒有變看官方的 `updatedAt`：`recencyAt` 在一輪開始時就定了，跑完、退回到前面都不變。
- **寫什麼**：跑完的每一輪，樣子和畫面上的相同。還在跑的那一輪先不寫，只問它還在不在跑，「到什麼時候為止」也算到它開始時。終端機裡的 `codex exec` 正在跑的那一輪，官方說成「中斷」、沒有結束時間：先照樣寫，下次有變化時讀回來換掉。
- **多大**：一段最多 32 MiB，再長就留最新的 24 MiB，前面的只有 Linux 開著時讀得到；一個帳號最多 512 MiB，很久沒說話的先放掉。
- **什麼時候刪**：在 App 裡刪掉的對話、刪掉的帳號，都馬上一起刪；移除 Codex 時選了連對話一起刪，也一起刪。Codex 不再列出的（例如在終端機裡用 `codex delete` 刪的），daemon 分不出是刪了還是官方的列表壞了，所以再留 30 天才刪。
- 封存的對話不再更新，已經留的不動。

## 以前說的話

打開一段沒有人開著的對話、往上翻、把剪短的長文字展開，都由 `chat/codex/past.rs` 讀，再由引擎的 `codex::past` 翻成和現場相同的項目：同一輪在現場、在官方的歷史和在留底裡，id 都一樣。

- **先問官方**：走帳號自己的連線（`thread/turns/list`、`thread/items/list`），一次幾輪。不在 Codex 裡打開對話：打開過的要到沒有人開著滿一分鐘才放下，那以前「繼續」帶的設定不生效。只有官方沒有索引的（從別處複製進來的紀錄檔），第一頁是空的，才打開一次再放掉；這裡有人開著的，或剛結束的，從不這樣做。
- **讀不到才讀留底**：Linux 停著就直接讀，不啟動它；開著時從頭到尾最多等 8 秒。快照與每一頁帶 `kept`，說到什麼時候為止。兩份的游標相同，這一頁來自官方、下一頁來自留底也接得上。留底沒有留的開頭，翻到那裡時說要等 Linux；連留底都沒有的，打開時就說。
- **官方說封存了、沒有了**：有留底的照樣讀得到，快照的 `cannotResume` 說為什麼不能繼續。這時列表往往還沒聽說，所以順便請它重讀那一段。
- **過去還沒讀回來就結束了**（重接時帳號停了、重開失敗太多次）：檢視者的對話結束以後就不再往上翻，所以 daemon 直接把最新的一頁放進快照（`chat/paging.rs` 的 `give_past`），原來看得到的還看得到。

## 手機

手機上兩家一樣用：看、說話、核准、分岔與倒回，額度、通知與協作都看得出是哪一家。電腦這一半是「手機遙控」的一部分，規則都在 `docs/daemon-chat/remote.md`〈Codex〉：手機先說自己會 `codex`，沒說的舊手機照有 Codex 以前的樣子，只聽得到有 Claude 的帳號；和 Codex 的對話看得到、核准得了，字和照片送不進去。畫面在手機自己的儲存庫。

加入、登入、移除 Codex 只在電腦上做；它的終端機手機也看不到。

## 讀官方的回答

`codex/reading.rs` 與 `codex/reading/` 把 `codex app-server` 的回答讀成協定的型別：只看收到的 JSON，不連線、不碰帳號，也不寫 log。欄位少了、多了、型別不對時，只不要讀不懂的那一項。

- **誰登入了**（`sign_in`，`account/read`）：沒有登入、用 ChatGPT（信箱與方案；方案是 `unknown` 算沒有說）、用 API 金鑰。登入過期時，官方的回答和沒有登入一模一樣，要再問 `getAuthStatus`（`holds_sign_in`）：`authMethod` 還有值是過期，`null` 才是沒有登入。官方回錯誤時（連不上 OpenAI 也是）不能當成登出，維持上次的樣子。
- **模型**（`models`，`model/list`）：照官方的順序，各頁接在一起（`next_cursor`），重複的只留第一個，`hidden` 的不列，`persistent` 那檔強度拿掉。每個模型自己的預設強度是 `ModelChoice.defaultEffort`（Claude 不寫），比標準快的檔是 `ModelChoice.tiers`。
- **額度**（`Limits`，`account/rateLimits/read` 與 `account/rateLimits/updated`）：視窗照分鐘數認（300 是 5 小時，10080 是一週），不看排第幾個，沒見過的長度也留著；只算 `codex` 自己的那一份。`updated` 只帶變了的欄位，併進上一份：寫了長度的照長度找，沒寫的是上次在同一個位置的那個。官方說到了上限之後，要重新讀一整份才算恢復。`rateLimitReachedType` 以 `workspace_` 開頭，或 `spendControlReached` 是真，是公司或工作區給的上限（`is_workspace_limit`），還有點數也過不了。讀欄位的方式和這台電腦的 Codex（`team/agent_quota/codex_server.rs`）共用。
- **授權頁**（`login/urls.rs` 的 `is_openai_authorization`）：使用者在終端機裡自己打 `codex login` 時打開的頁面，只認 `https://auth.openai.com/oauth/authorize`。它不算 Claude 的登入頁。

`codex/reading/fixtures/` 是官方的程式離線錄下的回答，信箱是編的。

## 跟著官方換版本

官方常常出新版（正式版約一週一個），不必每一版都跟：`scripts/release/preflight.sh` 每次說一聲現在這版比最新的舊幾天，不擋發版。要換時，在 Linux 裡跑（要 bubblewrap、zstd，和 `target/codex` 底下約 2 GB）：

```sh
python3 -I scripts/codex/bump.py <版本>
```

它照次序做這些，有一項不對就什麼都不寫，並說出是哪一項、我們的哪些檔案用到它：

1. 下載 x86_64 與 arm64 的整包，照官方公布的大小與 SHA-256 核對，再問裡面的程式是不是那一版。
2. **我們用到的還在不在**：比對兩版的協定、設定、功能開關與命令列參數（舊版的記在 `scripts/codex/protocol.json`）。用到哪些由 `uses.py` 直接從原始碼找，不另外列清單。新版沒有了、改了型別、改了預設，都算；多出來的只列給人看。
3. **我們拿來認的那幾句話還在不在**：官方有些情況只用一句英文說（例如 `no rollout found`），程式裡找不到就擋。
4. **照樣做一遍**：〈離線試驗台〉的每個場景。其中 `releases` 拿同一份對話從舊版換到新版、再換回來：兩版列得一樣、都接得下去，也不用重建列表。重建時官方先把全部對話讀完才開始聽（三千段，或合起來 750 MB，都要二十多秒），`service.rs` 卻只等 20 秒；讀到一半被停掉，接下來 15 分鐘官方每次啟動都只等 30 秒就結束。所以官方換了列表的檔名（現在是 `state_5.sqlite`）時，要先想好帳號怎麼過渡。
5. 對每一個舊版（`EARLIER`，和現在這版）也做 2 到 4：帳號換過去以前還在用它，我們用到的東西兩版都要有。要是舊版真的跟不上，加 `--without <舊版>`，用它的帳號就要等新版下載好才能開對話。
6. 都對了才寫：`release.rs`、`protocol.json`、`cm-chat` 與 `cm-daemon` 測試用的樣本、`THIRD-PARTY-NOTICES.md`。

- 只想先看看，加 `--look`：做到第 3 步，什麼都不寫。
- 還沒正式出的（`-alpha`）也能拿來先走一遍，看下一版會改到什麼。官方把這種當成自己編的，不替它跑更新程式。
- 查過、確定不要緊的差別，連同理由寫進 `scripts/codex/decided.json`（`{"<版本>": {"<名字>": "<理由>"}}`），下次就不擋。
- 它寫完以後，樣本整份都是新錄的，看不出改了什麼；要看的是重播出來的畫面。跑 `UPDATE_CODEX_PICTURES=1 cargo test -p cm-chat --test codex_replay`，它把每段對話最後的畫面，和官方說的歷史跟聽到的不同之處（`told_otherwise.txt`），重寫到 `crates/cm-chat/tests/fixtures/codex/pictures/`。裡面沒有時間和編號，所以 `git diff` 留下的都要看過。多半只是這一次停得早一點或晚一點、兩件事誰先誰後：同一版重錄一次，三百多份裡也有四十幾份不同。拿不準的，把那個場景兩版各多跑幾次再比；每次都一樣的差別，才是官方改了做法。
- 看過以後再跑 `cargo test -p cm-chat -p cm-instance`、`cargo test -p cm-daemon --features fake codex` 與 `python3 -I -B -m unittest discover -s scripts/codex -p 'test_*.py'`。

### 離線試驗台

`python3 -I scripts/codex/scenes.py [場景…]` 用官方的程式真的做一遍，全部離線：每個場景各在一個沒有網路的盒子（bubblewrap）和自己的家目錄裡，模型、OpenAI 的伺服器、帳號都是假的，不會去讀誰的 `~/.codex`。每個場景自己說過沒過；沒過的再單獨試一次，還是不對就寫出是哪一件事、我們的哪些檔案靠它；等的東西一直沒來的另外寫明，電腦太忙也會這樣。官方回答的格式和樣本不同的也列出來。

- 一件事一個檔（`scripts/codex/bed/scenes/`），開頭的說明最後一段是「Relied on by」和用到它的檔案。只放兩種：錄樣本用的，和官方一改我們就會壞的行為。
- 加一個：照旁邊的寫一個檔，要驗的每件事各用一次 `check`。一定會來的東西照預設等（`PATIENCE`，很寬，電腦忙的時候才不會誤報）；要看的是「不會來」，才自己寫一個短的時間。要讓 Rust 的測試也用它的錄音，先在 `crates/cm-chat/tests/fixtures/codex/samples/` 放一個同名的空檔，再跑 `scenes.py --record <場景>`。
- 驗不了的：真的登入、真的額度、真的模型會怎麼回答。這些要用真的帳號試。

## 記在哪裡

| 哪裡 | 記什麼 |
|---|---|
| `<資料>/chats/<host>/record.json` 的 `provider` | host 是哪一家，建立時就寫 |
| `<資料>/chats/<host>/conversation.json` 的 `launch.provider` | 對話是哪一家，和模式、模型、強度放在一起 |
| 同一個檔的 `mcpToken` | 對話的令牌（〈對話用得到的工具〉） |
| `codex_accounts`、`codex_threads`（`docs/data-model.md`） | 上次看到的 Codex：版本、登入、模型、額度，和它的對話 |
| `<資料>/instances/<uuid>/codex-conversations/` | 和 Codex 說過的話，見〈留在這台電腦上的對話〉 |

是 Claude 時一律不寫：這兩個檔、`ChatHost`、快照、列表項與 `conversations.index` 都一樣，沒寫的讀成 Claude。所以以前留下的對話照樣讀得回，Claude 的對話送出與存下的 JSON 也和以前相同。

## 搬家與備份

一份登入只給一台電腦用，所以**登入資料不搬**，動手以前就說要重新登入。

| 做什麼 | Codex 的什麼會怎樣 |
|---|---|
| 帳號副本（`.cmaccount`） | 帶使用者自己寫的設定、指令、技能與子代理；不帶登入、對話、圖片與工作樹，也不帶我們替這台電腦寫的設定與程式，和 Codex 的服務寫過的系統日誌檔（裡面會有舊電腦的位址）。名單只寫「留下哪些」，官方以後多出來的不會漏帶。有工作樹會先問；登入存在金鑰環的先請人登出。見 `crates/cm-daemon/src/account_archive/README.md`〈Codex〉 |
| 設定備份（`.cmbackup`） | 記著帳號有 Claude、Codex 或兩個都有，還原後一樣；既有帳號只會補上，不會被拿掉哪一家。沙箱不在備份裡，所以 Codex 的設定、登入與對話都不帶。備份裡有「只有 Codex」的帳號時，舊版 App 打不開，會請人更新。見 `docs/data-model.md`〈設定備份〉 |
| 把沙箱搬到別的磁碟 | 整個磁碟一起搬，對話和登入都在：還是同一台電腦 |
| 刪除帳號，或移除 Codex 時選「一起刪掉」 | 這台電腦上留著的對話（`instances/<id>/codex-conversations/`）與資料庫裡的紀錄一起刪；移除時沒選就都留著 |
| 刪除一段對話 | 沙箱裡的、留著的那一份與紀錄一起刪，在它裡面做過的審查留下的紀錄也是 |

## 還沒有的

- 新的 worktree 不照 `.worktreeinclude` 抄檔案；Claude Code 自己開的會。
- 終端機裡的 `codex` 不能直接貼圖片，`claude` 可以。要給圖片，在 App 的對話裡貼。
