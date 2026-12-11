# 推播內容格式（`cm-remote` 的 `PushMessage`）

電腦經 `POST /v1/push` 送給手機的推播內容。程式在 `crates/cm-remote/src/push/`：`message.rs`（型別）、`message_codec.rs`（位元組）、`build.rs`（電腦端的建構函式）、`envelope.rs`（外層的電腦 id）、`limits.rs`（對外常數 `cm_remote::push_limits`）。舊的 `PushNotification` 照舊可用，它是同一份位元組的「只讀前 8 個欄位」讀法。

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
| 0x90 | quota window | Claude Code 的額度視窗名稱（`five_hour`、`seven_day`、`seven_day_opus`…，`[a-z0-9_]`） | 額度類必有 | 48 |
| 0x91 | quota until | u64，毫秒：恢復的時間 | 額度用完時（知道的話） | — |
| 0xA0 | crew project | 專案 id，`[A-Za-z0-9._-]` | 協作的任務、目標、回覆 | 16 |
| 0xA1 | crew goal | 目標 id | 協作的任務、目標、回覆必有 | 16 |
| 0xA2 | crew task | 任務 id | 協作的任務必有 | 16 |
| 0xA3 | crew member | 成員卡的名稱 | 協作的任務（有的話） | 128 |
| 0xA4 | crew need | u8：1 問你、2 成員要處理、3 任務要給資料夾、4 合併前問我、5 停在選單上、6 要授權一次、7 目標要給資料夾、8 沒有駕駛員能接、9 合不進去、10 要重新登入、11 找不到程式、12 組織不允許這個版本、13 要授權一次（成員）、14 啟動不了；第三期：15 駕駛員開了新目標、16 問題快到期限、17 問題過了期限、18 駕駛員的對話在等你、19 回報裡有給你的話、20 陣容等你確認；`crew4`（2026-12-11）：21 有一串討論交給你決定 | 協作的任務、目標、成員 | — |

- 種類：`PushMessageKind` = kind＋need。核准／提問／計畫審閱是 kind 1 加 need 1／2／3 **而且**有 card 與 conversation；缺一個就讀成一般的「需要你」。
- 細節（0x84–0x8A）只在手機的通知偏好 `isDetailed` 開著時才帶；電腦沒帶就是沒有。每則最多一組細節。
- 只有這些欄位：沒有檔案內容、路徑清單、環境變數、token。失敗原因只寫錯誤是什麼，不貼它印出的內容。
- **額度類**（2026-11-22，`remote.md`〈額度通知〉）：kind 5「額度用完」、6「額度恢復」。沒有對話與卡片（0x04 省略），**標題是帳號名稱**，視窗與恢復時間在 0x90、0x91：它們就是這則通知要說的事，不算細節，手機關掉細節也照帶。用完與恢復共用同一個 collapse id（每個帳號每個視窗一個），恢復取代用完。偏好的種類是 `quotaReached`、`quotaRestored`；fallback 例如「5 小時額度用完了，14:20 恢復 · MacBook Pro」「本週 Opus 額度恢復了，可以繼續使用 · MacBook Pro」（時間是電腦的時區）。舊手機讀成 `Other(5)`／`Other(6)`，顯示標題（帳號）＋fallback。

- **協作類**（2026-12-03，`remote.md`〈協作〉）：沒有對話與卡片（0x04 省略），account 是做事的帳號（本機 agent 為 0），標題是任務、目標或成員的名稱。0xA0–0xA4 是這則通知要說的事，不算細節，手機關掉細節也照帶；問題本身（0x87、0x88）與駕駛員回覆的一行（0x8A）是細節。7–9 的偏好是 `needsYou`、10 是 `finished`。id 不是對話，手機據它打開那個任務或目標。不能從通知回答（沒有動作）。缺了必有的 id 就讀成 `Other`。

## 動作（允許／拒絕）

點通知打開對話一定有。另外：

| 動作 | 條件（全部成立） |
|---|---|
| 拒絕 | 種類是核准、有 card 與 conversation、手機有「可以回答權限詢問」、卡片可在手機回答（`is_answerable_away`） |
| 允許 | 拒絕的條件，再加：帶了指令細節、指令非空；指令與工具名**沒有被截斷或改動**，說明沒有被截斷 |

- 指令取自卡片的完整輸入（`detail`），不用一行摘要 `subject`（它把路徑縮成檔名、網址縮成主機）。只有完整輸入是一行、放得進 512 位元組、清理前後完全相同時才算完整；多行、含控制或雙向字元、頭尾有空白、輸入本身被截過（`detailTotal`）都只顯示第一行並標成截斷。工具名被清理改動也算截斷。卡片沒帶完整輸入時顯示 `subject`，一律標成截斷。截斷時只有拒絕，手機另給「打開 App 查看」。

- 手機關掉細節時，電腦不帶細節，所以不給允許，拒絕保留（產品已決定的安全預設）。
- 手機讀取時再取交集：`actions` 先被截成上表允許的範圍；`actions_to_offer(shows_detail)` 在手機自己不顯示細節時再拿掉允許（電腦可能還沒聽到手機改了設定）。按允許前手機要先解鎖。

## 文字

- 所有文字先去掉控制字元、換行（換成一個空白）、雙向控制字元與其他格式字元（沿用 `fit_text` 的規則），去頭尾空白。
- 標題與細節：超過上限就在字元邊界截斷，**不加記號**，在 cut 標記被截斷的欄位；記號（例如「…」）由手機決定。
- fallback：電腦寫完整的一行，用 `fit_text` 截到 256（含「…」），任何手機原樣顯示。關掉細節時，它也不含細節。

## 大小

- 寫出的最大明文 1,709 位元組 → 補到 1,792；封好後 2,443 字元。額度類的兩個欄位最多 62 位元組，而且不和細節同時出現；協作類最多帶一組提問或一行的細節，沒有卡片與對話：最大值不變。
- 解讀的上限是 2,048 位元組 → 2,784 字元（`MAX_PUSH_TEXT_LEN`），低於伺服器的 3,000（`SERVER_PAYLOAD_LIMIT`），加上 APNs／FCM 外層仍遠低於 4,096（`PUSH_SERVICE_LIMIT`）。多出的 339 位元組留給之後的新欄位。
- 長度只露出「幾個 256 位元組區塊」，短的通知都是 256。

## 相容規則

- 舊讀法（`PushNotification`，只認 0x01–0x08）讀新內容：0x80 以上全部略過；核准、提問、計畫審閱看成「需要你」，標題照舊，fallback 就是它的內文。
- 新讀法（`PushMessage`）讀舊內容：同種類、沒有 card、沒有細節、沒有動作；標題與內文照舊可到 256／1280。
- 較新的電腦：不認得的 kind 讀成 `Other(code)`（這一版以前的手機看 5、6 也是，2026-12-03 以前的看 7–10 也是）、新的 need 讀成 `NeedsYou`，兩者都顯示標題＋fallback，沒有動作；新欄位要讓舊手機略過就用 0x80 以上的號碼（0x8B–0x8F 留給卡片類）。
- `SeenDigest` 把 5–10 照舊版的讀法標成 `other-5`…`other-10`，0x90、0x91、0xA0–0xA4 不在雜湊裡，所以新舊手機算出同一個值（額度類與協作類沒有卡片，本來也不會拿來回答）。
- 每個欄位單獨嚴格檢查（長度、字元、題數 ≥ 1），一個不合整則拒絕，手機顯示固定的預設文字；欄位之間的組合寬鬆：不屬於這個種類的欄位忽略，動作截成允許的範圍。
- 框架版本只有 1；版本 2 是不同的框架，舊手機一律拒絕。

## 電腦端

```rust
let message = PushMessage::build(
    PushTrigger::Card { id: &item.id, card: &card },   // 或 NeedsYou、Finished{summary}、Failed{reason}、Withdraw、CrewTask{..}、CrewGoal{..}、CrewWorker{..}、CrewReply{..}
    &PushTarget { computer, account, conversation, title, collapse_tag, created_at_millis, capabilities: &phone.capabilities },
    &phone.prefs,
    |message, language| words(message, language),       // 依手機語言寫 fallback；只拿得到允許的細節
)?;                                                     // Ok(None)＝這支手機不推
if let Some(message) = message { post(message.collapse_id.clone(), message.seal(phone.push_keys.current())?) }
```

- 回 `None`：偏好關掉這一類；手機沒有「看」的權限；卡片已不在等待。收回（`Withdraw`）一律產生，不看偏好，也不呼叫 fallback。
- 子對話卡、未知卡、卡片 id 放不進格式、沒有對話的卡：讀成一般的「需要你」、沒有動作。
- 何時推（有人正在看、人在電腦前、節流）是 daemon 呼叫前的判斷，不在這個函式裡。

## 手機端

1. `computer_of_collapse_id(c)` → 找那台電腦的推播金鑰；`ComputerId::to_string()` 就是當作鍵的字串。
2. `PushKeyRing::open_message(p)` → `PushMessage`；`matches_collapse_id(c)` 不成立就丟掉。
3. 已知種類自己在地化（種類＋標題＋細節）；`NeedsYou` 與 `Other` 用 fallback。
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
