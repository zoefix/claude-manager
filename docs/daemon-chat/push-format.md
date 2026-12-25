# 推播內容格式（`cm-remote` 的 `PushMessage`）

電腦經 `POST /v1/push` 送給手機的推播內容。程式在 `crates/cm-remote/src/push/`：`message.rs`（型別）、`message_codec.rs`（位元組）、`words.rs`（電腦自己的話的代號，0x8B）、`build.rs`（電腦端的建構函式）、`envelope.rs`（外層的電腦 id）、`limits.rs`（對外常數 `cm_remote::push_limits`）。舊的 `PushNotification` 照舊可用，它是同一份位元組的「只讀前 8 個欄位」讀法。

## 外層：伺服器、Apple、Google 看得到的

伺服器把 `{t, c, p}` 原樣交給 APNs（`cm` 物件）與 FCM（data）。

| 欄位 | 內容 |
|---|---|
| `t` | `alert`；收回（`Withdraw`）用 `dismiss` |
| `c` | collapse id：**`<電腦 id>.<tag>`**。電腦 id 的唯一寫法是 `ComputerId` 的 32 位**小寫**十六進位（`COMPUTER_ID_TEXT_LEN`，不加連字號、不收大寫，`ComputerId::parse` 只認這一種）；tag 1–31 個 `[A-Za-z0-9._-]`（`MAX_COLLAPSE_TAG_LEN`），每段對話（或帳號）一個，由 daemon 以 HMAC 產生，外人看不出是哪段對話。全長 ≤ 64。產生：`push_collapse_id`；手機解析：`computer_of_collapse_id` |
| `p` | base64url（不帶 `=`）的 `nonce(24) ‖ XChaCha20-Poly1305 密文 ‖ tag(16)`，AAD 為 `cm-remote push v1`，金鑰是配對時給的推播金鑰 |

手機在解密前先從 `c` 取出電腦 id、找到那台電腦的金鑰；解開後用 `PushMessage::matches_collapse_id(c)` 確認明文的 collapse id 與電腦都和外層一致，不一致就丟掉。

## 明文

`version: u8 (=1) | fields_len: u16 | fields | 0…`，補零到 256 的倍數，最多 2048 位元組（和 `PushNotification` 同一個框架）。欄位是 `number: u8 | len: u16 | value`，號碼嚴格遞增；整數 big-endian；文字是 UTF-8。不認得的欄位：號碼 ≥ 0x80 的略過，其他的整則拒絕。

| 號碼 | 欄位 | 值 | 必有 | 上限（位元組） |
|---|---|---|---|---|
| 0x01 | kind | u8：1 需要你、2 完成、3 失敗、4 收回、5 額度用完、6 額度恢復、7 協作的任務、8 協作的目標、9 協作的成員、10 駕駛員的回覆、11 以上＝較新的種類 | 是 | — |
| 0x02 | computer | 16 位元組 `ComputerId` | 是 | — |
| 0x03 | account | 帳號 UUID 16 位元組 | 是 | — |
| 0x04 | conversation | 對話（Claude Code session）UUID 16 位元組 | 卡片類必有 | — |
| 0x05 | title | 對話標題 | 是（可空） | 寫 128、讀 256 |
| 0x06 | fallback | 電腦依手機語言寫好的一行 | 是（可空） | 寫 256、讀 1280 |
| 0x07 | collapse id | 同外層 `c` | 是 | 64 |
| 0x08 | created at | u64，毫秒 | 是 | — |
| 0x80 | need | u8：1 核准、2 提問、3 計畫審閱（只在 kind=1 時有意義） | 卡片類 | — |
| 0x81 | card | 卡片 id（聊天合約的 item id），`[A-Za-z0-9._-]` | 卡片類必有 | 64 |
| 0x82 | actions | u8 位元：1 允許、2 拒絕 | 有動作時 | — |
| 0x83 | cut | u16 位元：哪些文字被電腦截斷（1 標題、2 工具、4 指令、8 說明、16 問題、32 錯誤、64 一行、128 協作的成員） | 有截斷時 | — |
| 0x84 | tool | 核准的工具名，例如 `Bash` | 選填 | 64 |
| 0x85 | command | 要核准的指令或對象 | 核准的細節 | 512 |
| 0x86 | explanation | Claude 的說明 | 選填 | 512 |
| 0x87 | question count | u8，≥ 1 | 提問的細節 | — |
| 0x88 | question | 第一個問題 | 提問的細節 | 512 |
| 0x89 | error | 失敗原因 | 失敗的細節 | 512 |
| 0x8A | line | 完成時的一行 | 完成的細節 | 512 |
| 0x8B | words | 細節裡電腦自己寫的話，各是哪個代號（見下面〈代號〉），JSON | 卡片帶了代號、放得下時，只給拿到 `codex` 的手機 | 這則剩下的空間 |
| 0x90 | quota window | Claude Code 的額度視窗名稱（`five_hour`、`seven_day`、`seven_day_opus`…，`[a-z0-9_]`）；Codex 的是 `codex_five_hour`、`codex_weekly`、`codex_other`，公司或工作區給的上限是 `codex_workspace` | 額度類必有 | 48 |
| 0x91 | quota until | u64，毫秒：恢復的時間 | 額度用完時（知道的話；`codex_workspace` 沒有） | — |
| 0xA0 | crew project | 專案 id，`[A-Za-z0-9._-]` | 協作的任務、目標、回覆 | 16 |
| 0xA1 | crew goal | 目標 id | 協作的任務、目標、回覆必有 | 16 |
| 0xA2 | crew task | 任務 id | 協作的任務必有 | 16 |
| 0xA3 | crew member | 成員卡的名稱 | 協作的任務（有的話） | 128 |
| 0xA4 | crew need | u8：1 問你、2 成員要處理、3 任務要給資料夾、4 合併前問我、5 停在選單上、6 要授權一次、7 目標要給資料夾、8 沒有駕駛員能接、9 合不進去、10 要重新登入、11 找不到程式、12 組織不允許這個版本、13 要授權一次（成員）、14 啟動不了；第三期：15 駕駛員開了新目標、16 問題快到期限、17 問題過了期限、18 駕駛員的對話在等你、19 回報裡有給你的話、20 陣容等你確認；`crew4`（2026-12-11）：21 有一串討論交給你決定 | 協作的任務、目標、成員 | — |
| 0xB0 | provider | u8：1 說的是 Codex。Claude 的不寫；其他值讀成不認得的一家，其餘欄位照讀 | 和 Codex 有關時，只給拿到 `codex` 的手機 | — |

- 種類：`PushMessageKind` = kind＋need。核准／提問／計畫審閱是 kind 1 加 need 1／2／3 **而且**有 card 與 conversation；缺一個就讀成一般的「需要你」。
- 細節（0x84–0x8B）只在手機的通知偏好 `isDetailed` 開著時才帶；電腦沒帶就是沒有。每則最多一組細節。
- 只有這些欄位：沒有檔案內容、路徑清單、環境變數、token。失敗原因只寫錯誤是什麼，不貼它印出的內容。
- **額度類**（2026-11-22，`remote.md`〈額度通知〉）：kind 5「額度用完」、6「額度恢復」。沒有對話與卡片（0x04 省略），**標題是帳號名稱**，視窗與恢復時間在 0x90、0x91：它們就是這則通知要說的事，不算細節，手機關掉細節也照帶。用完與恢復共用同一個 collapse id（每個帳號每個視窗一個），恢復取代用完。偏好的種類是 `quotaReached`、`quotaRestored`；fallback 例如「5 小時額度用完了，14:20 恢復 · MacBook Pro」「本週 Opus 額度恢復了，可以繼續使用 · MacBook Pro」（時間是電腦的時區）。舊手機讀成 `Other(5)`／`Other(6)`，顯示標題（帳號）＋fallback。Codex 的 fallback 寫明是哪一家，例如「Codex 的 5 小時額度用完了，14:20 恢復 · MacBook Pro」「Codex：公司或工作區的上限到了 · MacBook Pro」；只送給說自己會 `codex` 的手機，別的會把它說成 Claude 的。

- **協作類**（2026-12-03，`remote.md`〈協作〉）：沒有對話與卡片（0x04 省略），account 是做事的帳號（本機 agent 為 0），標題是任務、目標或成員的名稱。0xA0–0xA4 是這則通知要說的事，不算細節，手機關掉細節也照帶；問題本身（0x87、0x88）與駕駛員回覆的一行（0x8A）是細節。7–9 的偏好是 `needsYou`、10 是 `finished`。id 不是對話，手機據它打開那個任務或目標。不能從通知回答（沒有動作）。缺了必有的 id 就讀成 `Other`。

- **是哪一家**（2026-12-24，`remote.md`〈Codex〉）：0xB0 說做事的是哪一家：那段對話的、協作裡做這件事的駕駛員或成員的、額度是哪一家的。手機自己組的句子照它寫名字，兩家都寫（「Claude 在等你回答」「Codex 在等你回答」）。沒拿到 `codex` 的手機沒有這一欄，每個位元組都和以前一樣；電腦寫的 fallback 對哪一種手機都寫對名字。

## 代號（0x8B）

卡片上電腦自己寫的話（Codex 要連到哪裡、這次不受限制、哪個子代理在問…）是中文，另外帶著代號與幾個值（`Card.words`，`remote.md`〈Codex〉）。通知也帶同一份，讓手機用自己的語言說；讀出來就是 `PushMessage.words: Vec<CardWords>`，每一項 `{code?, params, text, place?}` 和對話裡那張卡的一樣，用同一個函式換。

- **哪幾行、換哪裡**：沒有 `place` 的幾行照順序接起來，是核准的**整段說明**（一行一句），或第一個問題的**開頭**；`place: subject` 的那一行就是整個指令（一次改好幾個檔案時的「a.txt、b.txt 等 7 个文件」）。卡片上別處的話（內容裡的、選項的）通知沒有顯示，不帶。
- **沒有代號或手機不認得代號的那一行**：印它的 `text`。沒有這一欄、或 `words` 是空的：說明、問題、指令照原樣印。
- **說明被截斷時**：`text` 是還留著的部分（可能是空的），代號與值是完整的，所以手機說得出整句。允許照舊看原文有沒有被截斷，不因為代號說得完整就給。
- **位元組**：JSON 陣列，一行一個物件 `{"c": 代號, "p": {值}, "e": 結束}`，沒有的不寫。`e` 是這一行在說明（或第一個問題）裡結束的位元組位置，`text` 由手機從那裡切出來，所以同一句話不重複占空間；沒有 `e` 的是 `subject` 那一行。
- **放不下**（補零前超過 2,048）時整欄不帶，原句留著，而且**不給允許**：看不懂中文的人不該對著一句讀不懂的話按下去。卡片的代號和說明對不上時一樣。
- **讀不懂時**（不是這種 JSON、`e` 不在字元邊界或往回走、核准的說明有哪一段沒有哪一行說到、代號或值裡有看不見或會改變順序的字）當成沒有這一欄，其餘照讀：這是唯一不會讓整則被拒絕的欄位。
- 值裡的文字和其他文字一樣先清理過。

## 動作（允許／拒絕）

點通知打開對話一定有。另外：

| 動作 | 條件（全部成立） |
|---|---|
| 拒絕 | 種類是核准、有 card 與 conversation、手機有「可以回答權限詢問」、卡片可在手機回答（`is_answerable_away`） |
| 允許 | 拒絕的條件，再加：帶了指令細節、指令非空；指令與工具名**沒有被截斷或改動**，說明沒有被截斷；卡片帶了代號時，代號也一起帶到了（見〈代號〉） |

- 指令取自卡片的完整輸入（`detail`），不用一行摘要 `subject`（它把路徑縮成檔名、網址縮成主機）。只有完整輸入是一行、放得進 512 位元組、清理前後完全相同時才算完整；多行、含控制或雙向字元、頭尾有空白、輸入本身被截過（`detailTotal`）都只顯示第一行並標成截斷。工具名被清理改動也算截斷。卡片沒帶完整輸入時顯示 `subject`，一律標成截斷。截斷時只有拒絕，手機另給「打開 App 查看」。

- **Codex 的指令在哪個資料夾跑**（2026-12-24）：它的卡片在指令底下多一行 `cwd: …`，照上一條算第二行，就永遠不給允許。給拿到 `codex` 的手機，那一行寫的正好是這段對話自己的資料夾時先拿掉再建構（`remote/push/allow.rs` 的 `as_notified`），所以指令是完整的一行。要**完全相等**（兩邊都用這台電腦的寫法，只不計結尾的 `/`）；子資料夾、上一層、讀不出來、後面還有別的欄位（網址、更多權限）都照舊算內容。沒拿到 `codex` 的手機、Claude 的卡片一個位元組都不變。電腦核對回答時用的是原來那張卡。
- **允許要連說明一起看**：說明裡可能寫著「這次不受限制」「要連到哪裡」，手機在讓人按允許的那一頁要看得到指令、工具與說明。鎖定畫面沒有地方放說明，規則更嚴，見 `remote.md`〈Codex〉。
- 手機關掉細節時，電腦不帶細節，所以不給允許，拒絕保留（產品已決定的安全預設）。
- 手機讀取時再取交集：`actions` 先被截成上表允許的範圍；`actions_to_offer(shows_detail)` 在手機自己不顯示細節時再拿掉允許（電腦可能還沒聽到手機改了設定）。按允許前手機要先解鎖。

## 文字

- 所有文字先去掉控制字元、換行（換成一個空白）、雙向控制字元與其他格式字元（沿用 `fit_text` 的規則），去頭尾空白。
- 標題與細節：超過上限就在字元邊界截斷，**不加記號**，在 cut 標記被截斷的欄位；記號（例如「…」）由手機決定。
- fallback：電腦寫完整的一行，用 `fit_text` 截到 256（含「…」），任何手機原樣顯示。關掉細節時，它也不含細節。

## 大小

- 不算代號（0x8B）時，寫出的最大明文 1,713 位元組（Claude 的 1,709，沒有 0xB0）→ 補到 1,792；封好後 2,443 字元。代號用剩下的空間，最多到 2,048，放不下就不帶。額度類的兩個欄位最多 62 位元組，而且不和細節同時出現；協作類最多帶一組提問或一行的細節，沒有卡片與對話：最大值不變。
- 解讀的上限是 2,048 位元組 → 2,784 字元（`MAX_PUSH_TEXT_LEN`），低於伺服器的 3,000（`SERVER_PAYLOAD_LIMIT`），加上 APNs／FCM 外層仍遠低於 4,096（`PUSH_SERVICE_LIMIT`）。多出的 335 位元組給代號，與之後的新欄位；新欄位要在代號之前算進去。
- 長度只露出「幾個 256 位元組區塊」，短的通知都是 256。

## 相容規則

- 舊讀法（`PushNotification`，只認 0x01–0x08）讀新內容：0x80 以上全部略過；核准、提問、計畫審閱看成「需要你」，標題照舊，fallback 就是它的內文。
- 新讀法（`PushMessage`）讀舊內容：同種類、沒有 card、沒有細節、沒有動作；標題與內文照舊可到 256／1280。
- 較新的電腦：不認得的 kind 讀成 `Other(code)`（這一版以前的手機看 5、6 也是，2026-12-03 以前的看 7–10 也是）、新的 need 讀成 `NeedsYou`，兩者都顯示標題＋fallback，沒有動作；新欄位要讓舊手機略過就用 0x80 以上的號碼（0x8C–0x8F 留給卡片類）。
- `SeenDigest` 把 5–10 照舊版的讀法標成 `other-5`…`other-10`，0x8B、0x90、0x91、0xA0–0xA4、0xB0 不在雜湊裡，所以新舊手機算出同一個值（額度類與協作類沒有卡片，本來也不會拿來回答）。
- 每個欄位單獨嚴格檢查（長度、字元、題數 ≥ 1；0x8B 例外，見〈代號〉），一個不合整則拒絕，手機顯示固定的預設文字；欄位之間的組合寬鬆：不屬於這個種類的欄位忽略，動作截成允許的範圍。
- 框架版本只有 1；版本 2 是不同的框架，舊手機一律拒絕。

## 電腦端

```rust
let message = PushMessage::build(
    PushTrigger::Card { id: &item.id, card: &card },   // 或 NeedsYou、Finished{summary}、Failed{reason}、Withdraw、CrewTask{..}、CrewGoal{..}、CrewWorker{..}、CrewReply{..}
    &PushTarget { computer, account, conversation, provider, title, collapse_tag, created_at_millis, capabilities: &phone.capabilities },
    &phone.prefs,
    |message, language| words(message, language),       // 依手機語言寫 fallback；只拿得到允許的細節
)?;                                                     // Ok(None)＝這支手機不推
if let Some(message) = message { post(message.collapse_id.clone(), message.seal(phone.push_keys.current())?) }
```

- 回 `None`：偏好關掉這一類；手機沒有「看」的權限；卡片已不在等待。收回（`Withdraw`）一律產生，不看偏好，也不呼叫 fallback。
- 子對話卡、未知卡、卡片 id 放不進格式、沒有對話的卡：讀成一般的「需要你」、沒有動作。
- 何時推（有人正在看、人在電腦前、節流）是 daemon 呼叫前的判斷，不在這個函式裡。
- 沒拿到 `codex` 的手機：daemon 先拿掉卡片的 `words`，`provider` 一律寫 Claude，那則就和以前一個位元組都不差。

## 手機端

1. `computer_of_collapse_id(c)` → 找那台電腦的推播金鑰；`ComputerId::to_string()` 就是當作鍵的字串。
2. `PushKeyRing::open_message(p)` → `PushMessage`；`matches_collapse_id(c)` 不成立就丟掉。
3. 已知種類自己在地化（種類＋標題＋細節，細節裡電腦自己寫的話照 `words` 換成自己的語言）；`NeedsYou` 與 `Other` 用 fallback。
4. 動作用 `actions_to_offer(本機是否顯示細節)`；文字的 `is_cut` 為真時自己加記號。
5. 重播與過期用明文裡的 `created_at_millis` 與 collapse id（都在加密範圍內）。
6. 從這則通知回答時，回答帶上 `SeenDigest::of(&message)`（下一節）。

## 通知顯示過的內容（`SeenDigest`）

手機從通知回答（「允許」「拒絕」，或打開通知後在畫面上回答那張卡）時，在 `chat.command` 帶上 `seen`：`cm_remote::api::SeenDigest::of(&message)` 的 32 個小寫十六進位字，`message` 就是它開啟並顯示的那則 `PushMessage`。電腦送出推播時用同一個函式算好記下，回答時比對：不同、或電腦沒有紀錄，回 `invalid{field: "seen"}`（畫面說「內容變了，請打開對話再看一次」）。

- 內容：SHA-256 的前 128 位元，依序是標籤 `cm-remote seen v1\0`、種類（`approval`、`question`、`planReview`、`needsYou`、`finished`、`failed`、`withdraw`、`other-<碼>`）、對話 id 的 16 位元組（沒有時是空的）、卡片 id、標題（文字＋`is_cut`）、細節（種類名稱加各欄位的文字＋`is_cut`，問題卡另有題數）、fallback；每一段前面都有 8 位元組的長度。送出時間、collapse id、動作不在內。
- 只含這個版本認得的欄位；之後加欄位不改這份雜湊（要改就換標籤）。
- 只是比對用，不是祕密；兩端都以推播金鑰解開的內容計算，中繼與推播服務碰不到。

## 範例

一則核准（標題 `Fix login`、fallback `Approve: ls`、工具 `Bash`、指令 `ls`、允許＋拒絕），補零前的 189 位元組，測試 `the_bytes_of_one_approval_are_pinned` 釘住：

```
01 00ba                                   版本 1，欄位 186 位元組
01 0001 01                                kind 1（需要你）
02 0010 0101…01                           computer
03 0010 0202…02                           account
04 0010 0303…03                           conversation
05 0009 "Fix login"                       title
06 000b "Approve: ls"                     fallback
07 0035 "0101…01.Qm9vazEyMzQ1Njc4OTAx"    collapse id（電腦 id + "." + tag）
08 0008 0000000000000001                  created at
80 0001 01                                need：核准
81 0009 "request-7"                       card
82 0001 03                                允許＋拒絕
84 0004 "Bash"                            tool
85 0002 "ls"                              command
00…                                       補零到 256
```

舊讀法看到的是：`NeedsYou`、標題 `Fix login`、內文 `Approve: ls`。

一則額度用完（標題 `Work`、fallback `5-hour limit reached`、視窗 `five_hour`、恢復時間 2 毫秒），補零前 165 位元組，測試 `the_bytes_of_a_reached_limit_are_pinned` 釘住：

```
01 00a2                                   版本 1，欄位 162 位元組
01 0001 05                                kind 5（額度用完）
02 0010 0101…01                           computer
03 0010 0202…02                           account
05 0004 "Work"                            title：帳號名稱
06 0014 "5-hour limit reached"            fallback
07 0035 "0101…01.Qm9vazEyMzQ1Njc4OTAx"    collapse id
08 0008 0000000000000001                  created at
90 0009 "five_hour"                       quota window
91 0008 0000000000000002                  quota until
00…                                       補零到 256
```

舊讀法看到的是：`Other(5)`、標題 `Work`、內文 `5-hour limit reached`。

## 即時動態（`cm_remote::live`）

2026-12-10 起，電腦替每支配對的 iPhone 封一份「這台電腦現在在做什麼」的摘要，經 `POST /v1/live` 交給伺服器，伺服器組成即時動態（靈動島、鎖定畫面）的推播，只在手機上解開。這裡是兩端共用的位元組。程式在 `crates/cm-remote/src/live/`：`kdf.rs`（HMAC-SHA256 與 HKDF-SHA256，用 `sha2` 寫成，不加相依）、`seal.rs`（`LiveKey`）、`summary.rs`（`LiveSummary` 等型別）、`fit.rs`（放得下）、`tests.rs`。

### 金鑰

- `push` ＝這支手機對這台電腦的推播金鑰（32 位元組；電腦用 `PushKeys::current()`，手機用它存的同一把：current，有 previous 時也算一把）。
- `live_key = HKDF-SHA256(IKM = push, salt = 空, info = "cm-remote live key v1", L = 32)`
- `key_id  = HKDF-SHA256(IKM = push, salt = 空, info = "cm-remote live key id v1", L = 4)`
- 空 salt 等於 32 個 0（RFC 5869）。推播金鑰輪替後電腦立刻以新金鑰重封重送；手機以 `key_id` 在 current／previous 兩把裡挑。

### 位元組

```
格 = base64url_不補等號( header[6] ‖ nonce[12] ‖ ChaCha20-Poly1305（IETF）密文 ‖ tag[16] )
header = 0x01（版本） ‖ 0x01（種類：電腦摘要） ‖ key_id[4]
AAD    = "cm-remote live v1"（17 位元組） ‖ 0x00 ‖ header[6] ‖ 電腦 id 的 16 個原始位元組（共 40 位元組）
明文   = UTF-8 JSON（下表），尾端補 0x20 到 64 的倍數，最多 1,024
```

- nonce 每次隨機（`getrandom`）。封好最多 1,058 位元組＝1,411 字元（`MAX_LIVE_STATE_LEN`），最少 98 位元組＝131 字元（`MIN_LIVE_STATE_LEN`）；長度只露出 64 位元組的區塊數。
- 開啟（`LiveKey::open`）：版本或種類不是 1 → `FormatError`；`key_id` 不符 → `Error::LiveKeyMismatch`；AEAD 失敗（壞掉、被搬到別台電腦的格、header 被改）→ `Error::PushRejected`。只把這一格當讀不到。
- `LiveKey::seal` 不裁切：超過 1,024 位元組回 `Error::TooLong`，先呼叫 `LiveSummary::fit`。

### 明文

鍵名短、省略＝沒有。「細節」只在那支手機的通知偏好 `isDetailed` 開著時才帶。文字一律先經 `fit_text`（去控制與雙向字元、空白合一、截斷加「…」），只有 `y.q` 截斷時不加記號、標 `qc`，記號由手機加。

| 鍵 | 內容 | 細節 | 上限 |
|---|---|---|---|
| `v` | 1 | | |
| `t` | 電腦封的時間（Unix 秒） | | |
| `n` | 電腦名稱 | | 48 B |
| `p` | `run`／`done`／`asleep`／`off` | | |
| `i` | 項目，最多 3 項：需要你的在前，其次協作目標，再依 `a` 新到舊 | | |
| `o` | 在工作但沒放進 `i` 的項目數 | | |
| `d` | 這一段工作裡做完或停下的項目數 | | |
| `f` | 最後一個做完的項目標題 | ✓ | 60 B |
| `y` | 最上面那件需要你的事 | | |

項目（`i[]`）：`k`（`goal`／`chat`）、`pv`（這段對話是和哪一家的：`codex`；Claude 與協作的不寫，沒拿到 `codex` 的手機也不寫）、`s`（`work`／`you`，需要你滿 5 秒才是 `you`）、`h` 標題（✓，60 B）、`w` 對話的帳號名稱（✓，24 B）、`a` 開始的時間（Unix 秒）、`g` 目標的 `[needsYou, working, waiting, forLead, closed]`、`x` 目前這一步 `{k, t?, m?}`（`k`：`reply`、`lead`、`starting`、`thinking`、`command`、`tool`、`retrying`；`t` 指令、工具或最後一行 ✓ 80 B；`m` 成員 ✓ 24 B）、`r` 點了去哪（`c/<帳號 uuid>/<對話 uuid>` 或 `g/<專案>/<目標>`，只在 `i[0]` 與 `you` 的項目，80 B）。

需要（`y`）：`i`（屬於 `i` 的第幾項）、`k`（`approval`／`question`／`plan`／`terminal`／`crew`）、`pv`（是哪一家在等：`codex`；Claude 與協作的不寫，沒拿到 `codex` 的手機也不寫）、`c`（協作需要代碼，同上表 0xA4）、`w` 成員（✓，24 B）、`tl` 工具（✓，64 B）、`q` 指令或第一個問題（協作取問題或一行；✓，200 B）、`qc`（`q` 被截斷）、`qn` 問題數、`act`（位元：1 允許、2 拒絕）、`ans`（`act ≠ 0` 才有：`{a: 帳號 uuid, c: 對話 uuid, k: 卡片 id, ct: collapse tag, s: SeenDigest（只在有允許時）}`）。`y` 的內容與按鈕只取自電腦推給這支手機的那則卡片或協作通知：沒推過就只有 `i`、`k`（與 `c`），沒有按鈕；允許另外要 `q` 完整（沒有 `qc`）、手機顯示細節、卡片現在的模式下這支手機可以允許；Codex 的還要是一條普通指令，因為這裡看不到說明（`remote.md`〈Codex〉的「允許」）。`plan`、`question`、`terminal`、`crew` 沒有按鈕。

**放不下 1,024 時依序拿掉**（每步之後重量）：`i[1..]` 的 `x.t`、`x.m`、`w` → `i` 的最後一項（不是 `y` 指的那項，計入 `o`）→ `f` → `y.q`、`y.tl`（`act` 只留拒絕）→ `i[0].h`。只有標題滿是要跳脫的字（引號、反斜線）時才用得到的後備步驟：`i[0]` 的 `x.t`、`w`、`x.m`，`y.w`，`i[0].r`，名稱縮到 16 位元組。每個欄位都到上限時放得下（`every_field_at_its_limit_still_fits`）。

### 測試向量

`live::tests::the_test_vector_seals_byte_for_byte_and_opens` 釘住：

```
push key   000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
computer   a0a1a2a3a4a5a6a7a8a9aaabacadaeaf
live_key   c7f9b230e60dade66af42b2be1dfe9963741613625472c89763b9bf2acf0287d
key_id     8cad2017
header     01018cad2017
AAD        636d2d72656d6f7465206c6976652076310001018cad2017a0a1a2a3a4a5a6a7a8a9aaabacadaeaf
nonce      404142434445464748494a4b
JSON（185 位元組，補 7 個空白到 192）
{"v":1,"t":1765400000,"n":"MacBook Pro","p":"run","i":[{"k":"goal","s":"work","h":"整理推播設定","a":1765399000,"g":[0,2,1,0,3],"x":{"k":"command","t":"cargo test"}}],"o":0,"d":0}
tag        7037f773e1c8730d9e0fad9cefedc476
封好 226 位元組，SHA-256 716976cc634254084b83f5b96208cfdad0c554b06f50bb3d124b4a278f4fd860
格（302 字元）
AQGMrSAXQEFCQ0RFRkdISUpL2Nag0mkuqUvfN9yaGeQStIwrrD8DNbf_t9fkL2RUrJnnY1mvXGqJcZhEN4GhGVpg_9J4CbHrFhkeKtY6-9kglx4vpgblMmaTEIdJdu3lqF19m78oOcDFZ6hBHqp5zMRWO25UNGdxLQr-6NhYZaZg2F9XF8CWtkj0qQ67zyaz-qmY_xIdfGSYPvydwMcDwzKhOUyPAuEPAhe8FVbwe7Sd_dY4aPw1LiKrtvnSkZmP33bWKNKnLAu0mB69n-Mwvr7vcDf3c-HIcw2eD62c7-3Edg
```

反例同樣釘住：AAD 的電腦 id 改一個位元組開不了；另一把推播金鑰得到 `LiveKeyMismatch`；改 header 的版本、種類或 key id 都開不了。HMAC 與 HKDF 另以 RFC 4231 案例 1、2、6 與 RFC 5869 案例 1 驗證。
