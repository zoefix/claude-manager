# 介面用語

介面文字以使用者熟悉的說法為準，不使用工程用語。程式碼內的名稱可以不同，對照如下。

| 繁體中文 | English | 程式碼 |
|---|---|---|
| 帳號 | Account | `instance` |
| 帳號工作區 | Workspace | `workspace` |
| 帳號總覽 | Overview | `overview` |
| 代理伺服器 | Proxy | `proxy` |
| 代理連結（分享連結） | Proxy link | `link`（`vless://` 等，或 Xray outbound JSON） |
| 協定 | Protocol | `protocol`（`socks5`、`vless`…） |
| 前置節點（和代理一起貼上的；列上寫「經前置節點」，路線裡寫「自帶的前置節點」） | Front node；through a front node | `chained`（`dialerProxy` 指的那一段） |
| 先經過（選另一台已存的代理伺服器；列上寫「經過 Tokyo 1」，匯出時叫「前置代理」） | Go through first；through Tokyo 1 | `frontId`、`front` |
| 共用資料夾 | Shared Folder | `folder` |
| 目前的資料夾（新對話在那裡開始） | Current folder | `currentFolder` |
| 終端機指令 | Terminal command | `shortcut` |
| 沙箱 | Sandbox | `vm`（帳號的 Linux 與它的磁碟） |
| 沙箱位置（預設的叫「預設位置」） | Sandbox location；Default location | `diskLocation` |
| 搬移（沙箱換位置；帶到另一台電腦是匯出、匯入）。簡體寫「移动」，句子裡寫「搬到」 | Move | `moveDisk` |
| 磁碟未連接 | Disk not connected | `diskMissing` |
| 程式助手（Claude、Codex 都算，不提是哪一家時用） | Coding agent | `provider`（`claude`、`codex`） |
| 對話 | Conversation | `session` (Claude Code transcript)、`thread`（Codex） |
| 工作階段 | Session | `session` (terminal) |
| 接回（保管中的對話） | Reconnecting / Take back | `chatHost.attach` |
| 背景服務 | Background service | `daemon` |
| 對外 IP | Exit IP | `exit_ip` |
| 備份密碼 | Backup password | `backup passphrase` |
| 會員（會員帳戶） | Membership | `user`（伺服器上的使用者，不是 Claude 帳號） |
| 手機遙控 | Phone remote | `remote` |
| 配對 | Pair | `pairing` |
| 確認碼 | Confirmation code | `check`（配對時兩邊畫面都顯示的 6 位數） |
| 授權會話（畫面上只寫「授權」「授權紀錄」） | Session；Access history | `grant`（插件經你同意讓別人操作這台電腦上 Claude Manager 的一次） |

## 寫作原則

- **先講結果**：例如「claude2 已就緒」，而不是「啟動流程完成」。
- **錯誤訊息的結構**：先說發生了什麼，知道原因就接著說原因，最後一定附上可以直接修正的按鈕；錯誤碼只放在「詳細資訊」。
- **按鈕用動詞**：「停止」「共用資料夾…」「重新共用」。
- **不寫開發狀態**：不出現「實驗性」「尚未驗證」這類字眼；功能沒有完成就不顯示。
- **少寫說明**：介面只放標籤、狀態、數量、錯誤（發生什麼＋修正按鈕），以及危險或無法復原的操作前的一句提醒。下列一律不寫：
  - 頁面副標題、段落開頭的介紹、頁尾小提示。
  - 重述標籤的說明（「語言：選擇介面語言」）。
  - 解釋內部運作（「背景服務會…」「只會經過…，沒有其他出口」）、行銷語氣與安撫語氣。
  - 「這裡可以…」「你可以…」「就能…」這類引導句。
- **短**：提示與列的說明盡量 20 個字以內；只有一個短語時不加句號。對話框與錯誤訊息是完整句子，照常加句號。
- **台灣用語**：資料夾、設定、伺服器、網路、預設、登入、帳號、檔案、視窗、支援、序號（不用「卡密」）。
- **帳號只指 Claude Manager 裡的帳號**：一個 Linux，裡面有 Claude、Codex 或兩家都有。登入 Claude Manager 的身分一律叫「會員」或「會員帳戶」；拿去登入 Codex 的寫「ChatGPT 帳號」。
- **哪一家都適用的句子不寫 Claude**：能不提就不提，非提不可時寫「程式助手」。只和一家有關的寫那一家的名字；跟著對話或帳號走的，由程式把名字填進去（`features/claudeChat/provider.ts`）。
- **標點與排版**：
  - 使用全形標點，引號用「」。
  - 中文與英文或數字之間空一格。
  - 英文介面使用 sentence case。
