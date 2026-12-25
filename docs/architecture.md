# 架構總覽

Claude Manager 讓一台 Mac 或 Windows 電腦同時使用多個 AI 程式設計帳號，每個帳號裡可以執行 Claude Code、Codex，或兩個都有。每個帳號（程式內稱 instance）有以下獨立環境：

- 一台背景常駐的 Debian VM。
- 一個指定的代理：VM 的所有流量只能經由它出去。單獨的 SOCKS5 由閘道直連；其他協定（HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2、WireGuard）與經前置節點的 SOCKS5，經 daemon 在這台電腦上啟動的 Xray-core（見 `docs/proxies.md`）。
- 使用者授權的共用資料夾：在 Mac 上，VM 內的路徑與這台電腦相同；在 Windows 上是 `/mnt/cm-host/<磁碟>/…`。
- 有哪一家就有哪一家的指令：`claudeN`、`codexN`，可以從任何終端機使用。
- 一個瀏覽器：帳號 Linux 裡的 Google Chrome（以自己的 App 顯示在 Dock／工作列），見 `docs/browser.md`。

## 程序模型

```
Mac 終端機 ─ claude1 ─┐                           ┌─ cm-vmhelper（每台 VM 一個）─ QEMU（HVF，沙箱內）─ Debian VM
                     ├─ Unix socket ─ cm-daemon ──┼─ cm-netstack（使用者態 TCP/IP）─ SOCKS5 代理（或 127.0.0.1 的 Xray-core ─ 節點）─ 網際網路
Claude Manager App ──┘   （每位使用者一個）         └─ SSH over virtio-serial（russh）─ VM 內 sshd
 (Tauri + React)
```

### 各程序

| 程序 | 角色 |
|---|---|
| `cm-daemon` | 唯一的狀態擁有者：設定資料庫、帳號狀態、VM、網路閘道，以及 Claude Manager 的登入與帳號登記（唯一和帳號伺服器說話的程序，見 `docs/membership.md`）、團隊納管帳號的狀態回報（`docs/monitoring.md`）。由 GUI 或 CLI 依需要自動啟動，以檔案鎖保證只有一個。 |
| `cm`／`claudeN`／`codexN` | 命令列客戶端。`claudeN` 與 `codexN` 是指向 `cm` 的 symlink，依 argv[0] 判斷要用哪個帳號、開哪一家的程式。 |
| App（Tauri） | 圖形客戶端。關閉視窗不影響 daemon 或執行中的 VM。 |
| `cm-vmhelper` | 每台 VM 一個：在沙箱裡啟動 QEMU、提供共用資料夾（virtio-fs）。控制通道一斷就停 QEMU 並結束（fail-closed）。Windows 改由 `cm-runtime-service` 啟動 QEMU。 |
| `cm-plugin-host` | 每個執行中的 WebAssembly 插件一個：在作業系統的沙箱裡用 Wasmtime 執行插件，經標準輸入輸出與 daemon 講插件通道（`docs/plugin-host.md`）。 |
| `cm-plugin` | 開發者的命令列工具：照商店收件的方式檢查、建置、打包插件（`docs/plugins.md`）。隨 App 安裝在 daemon 旁邊；開發者模式從資料夾載入插件時，daemon 在獨立的行程裡呼叫它。 |

### 停止時的行為

- daemon 停止或當掉時，所有 VM 一起停止，不做重新接管。
- 下次啟動後，所有帳號都顯示「已停止」。

## Crate 一覽

| Crate | 責任 |
|---|---|
| `cm-model` | 領域型別與驗證（不做 I/O） |
| `cm-proto` | IPC 框架、方法、事件、錯誤碼與雙語錯誤訊息、TypeScript 型別匯出 |
| `cm-chat-proto` | 對話的契約：daemon 送給檢視者（App 與手機）的內容與事件、檢視者能送的要求，以及各種上限（`docs/daemon-chat/protocol.md`） |
| `cm-store` | SQLite 開啟、遷移、存取 |
| `cm-platform` | 路徑、單例鎖、背景啟動、Keychain、資料夾身分、資料夾變動通知（FSEvents／`ReadDirectoryChangesW`） |
| `cm-client` | 客戶端連線（必要時啟動 daemon）、握手、呼叫、事件、串流 |
| `cm-netstack` | 使用者態網路閘道：SOCKS5、DNS、SNTP、目的地政策、健康度 |
| `cm-proxy-link` | 把代理的分享連結、WireGuard 設定檔與 Xray outbound JSON 讀成不含機密的摘要，加上 SOCKS5 帳密或檢查過的 Xray 設定片段（不做 I/O，`docs/proxies.md`） |
| `cm-vm` | Hypervisor 介面、基底映像、磁碟、cloud-init seed、QEMU 後端（macOS HVF、Windows WHPX） |
| `cm-vmhelper` | macOS 的 VM helper 程式，與它和 daemon 之間的協定 |
| `cm-runtime-service` | Windows 的 SYSTEM 服務：核對安裝檔、以受限權杖啟動 QEMU，與它和 daemon 之間的協定（`docs/windows/BUILD.md`） |
| `cm-virtiofs` | macOS 的 virtio-fs 裝置：vhost-user、FUSE、共用資料夾的檔案系統 |
| `cm-guest-bridge` | 走 virtio-serial 的管理通道（兩個平台）與 Windows 的 SFTP 共用資料夾 |
| `cm-conversations` | 帳號看到的對話：哪些專案資料夾來自這台電腦的對話庫、哪些是帳號自己的、什麼不能刪，以及怎麼把一份紀錄讀成清單的一列與對話內容（`cm-virtiofs` 與 `cm-guest-bridge` 都照它，`docs/conversation-sync.md`） |
| `cm-gitguard` | Git 防護：帳號執行時監看共用資料夾裡的 git 檔案，撤銷危險的設定、移走新的 hook，都能放回（`docs/git-guard.md`） |
| `cm-guest` | SSH 連線、PTY 與 exec 工作階段、登入連結與剪貼簿寫入攔截、掛載規劃 |
| `cm-ssh` | 連到使用者登記的 SSH 伺服器：直連／代理／跳板、主機金鑰、連線池、指令與 PTY、管線化 SFTP、tar 串流傳輸與同步、金鑰產生與匯入（`docs/ssh-servers.md`） |
| `cm-instance` | 單一帳號的執行協調：VM＋網路＋SSH（M2） |
| `cm-desktop-wire` | `cm-desktop-display` 與 App 桌面視窗之間的訊息：格式、上限與檢查 |
| `cm-desktop-display` | 在帳號的 Linux 裡執行的 Wayland 伺服器，沒有螢幕：Claude Desktop 或 Google Chrome 的每個視窗，在這台電腦上各是一個視窗（`docs/claude-desktop.md`） |
| `cm-chat-screen` | 讀對話分頁的終端機：由 CLI 的輸出留住畫面，認出選單、確認視窗與模式列，並給出要打進終端機的按鍵；規則和 App 的一致，手機也用它 |
| `cm-chat` | daemon 的對話邏輯（不做 I/O）：讀寫橋接程式的訊息、換成 `cm-chat-proto` 的契約、保管整段對話、看它的終端機畫面 |
| `cm-crew-news` | 把駕駛員對話裡的 `[Crew update]` 讀回一則則消息，讓手機用使用者的語言顯示；和 App 照同一份 `newsLines.json`，也放著兩邊共用的指令風險提示規則 `command_risk.json`（`docs/crew.md`） |
| `cm-remote` | 手機遙控兩端共用的部分（不做 I/O）：配對、端對端加密的工作階段、手機的 API、推播內容的加密（`docs/daemon-chat/remote.md`） |
| `cm-daemon` | 背景服務本體 |
| `cm-cli` | `cm`、`claudeN` 與 `codexN` |
| `cm-plugin-channel` | daemon 與插件程序之間的通道：框架、訊息與保留給官方插件的名稱 |
| `cm-plugin-host` | 插件執行程式：載入預先編譯的元件、宿主函式、上限與沙箱 |
| `cm-plugin-cli` | `cm-plugin`：插件的檢查、建置與打包 |
| `cm-hostctl` | 內建的 `host` MCP 伺服器：讓每個帳號控制這台電腦（指令、截圖、介面、輸入），以及操作中的圖示與停止快速鍵 |
| `cm-api-gen` | 開發工具：從 `cm-proto` 的方法表產生插件 API（`api/` 與 `wit/plugin/`，見 `api/README.md`） |
| `cm-patch` | App 增量更新的補丁（`.cmpatch`）：做出、檢查、套用，Windows 安裝程式也用它就地更新（`docs/release.md`〈增量更新〉） |

另有不在 `crates/` 裡的部分：
- `apps/desktop/`：Tauri 殼（`src-tauri/`，也在 Rust workspace 裡，套件名稱是 `cm-desktop`）與 React 前端。
- `scripts/macos/build-qemu.sh`：依 `qemu-lock.json` 建置 macOS 版 QEMU。
- `scripts/xray/build.py`：依 `xray-lock.json` 可重現地建置內附、未修改的 Xray-core（macOS 與 Windows，和 XTLS 發布的程式逐位元組相同），並產生它的授權檔與原始碼包；daemon 為不是 SOCKS5 的代理、以及經前置節點的 SOCKS5 啟動它（`docs/proxies.md`）。

### 相依規則

- 只有 `cm-daemon` 可以連結 `cm-store` 與各子系統 crate。
- `cm-cli` 只依賴 `cm-proto`、`cm-client`、`cm-model` 與 `cm-platform`；Tauri 殼另外用 `cm-desktop-wire`，macOS 再加 `cm-patch`。只有 `cm-cli` 的測試會連結 `cm-daemon`。
- `cm-netstack`、`cm-vm`、`cm-guest` 彼此互不依賴，由 `cm-instance` 組合。
  - 例如 `cm-vm` 只交出網卡的 fd，不知道 `cm-netstack` 的存在。

## 資料位置

正式版識別碼為 `dev.zoe.claude-manager`。開發版加上 `.dev` 後綴，兩者資料互不干擾。

```
~/Library/Application Support/dev.zoe.claude-manager/
  state.db                     使用者設定（帳號、代理、共用資料夾、偏好）；手機遙控的手機列 `remote_phones` 與操作紀錄 `remote_audit`；授權會話的紀錄 `plugin_grants`
  auth/device-id               這台電腦給帳號伺服器的 id
  auth/state.json              個人資料、離線起點、待送的帳號改名與刪除（以 Keychain 裡的金鑰封印）
  monitoring/state.json        團隊納管席位的 email、Linux 狀態與待送的狀態事件（同一把金鑰封印，登出時刪除）
  monitoring/cleanup.json      Linux 裡可能還留著回報 hook、下次開機要移除的帳號 id
  updates/<version>/           下載並驗證過的 App 更新（最多一個版本；`.part` 是續傳中的下載，`verified.json` 記錄驗證結果）
  app-update/                  安裝更新的紀錄：`swap.log`（替換過程）、`launched`（新版 App 啟動後寫入的版本）
  components/linux/<version>/  Debian 基底映像
  downloads/                   可續傳的下載暫存
  instances/<uuid>/vm/         磁碟、seed、UEFI 變數、log；也可以在別的磁碟上（`docs/data-model.md`〈帳號磁碟的位置〉）
  instances/<uuid>/keys/       SSH 金鑰
  instances/<uuid>/browser/    到 v0.1.62 為止的版本留下的主機瀏覽器資料，不再使用
  conversations/               跨帳號共用的 Claude Code 對話
  chats/<host>/record.json     背景服務保管的對話分頁：App 的資料（分頁、草稿、卡片上的選擇、子對話待送的回報；0.1.56 以前的 v1 另有等待中的訊息，讀得回、不再寫；最多 256 KiB），每次變動就整份換掉，跨背景服務重新啟動保留
  chats/<host>/conversation.json  背景服務跑的對話（0.1.56 起每個對話分頁都是，`docs/daemon-chat/stage2.md`）：id 鏈、啟動時的選擇、等待中訊息的全文、有沒有沒看過的結尾、標題與怎麼結束的；佇列或狀態一變就整份換掉，跨背景服務重新啟動保留，［繼續］依它接著跑
  chats/<host>/images/         同一個對話分頁的草稿與等待中訊息的相片（每個 32 張、64 MiB，全部 256 MiB）
  trash/                       刪除中的資料（每次啟動時清空；資料庫裡還有的帳號先放回去）
  run/                         daemon.lock、cm.sock、pids/（每次啟動時清空，只留鎖與 host-builds/）
  run/host-builds/             建置名額與隊伍的檔案鎖（`docs/host-control.md`〈建置排隊與較低優先順序〉）
  run/chats/<host>/            保管中對話的橋接紀錄 `bridge.jsonl`、`bridge.old.jsonl`（約 32 MiB；每次啟動時清空，對話結束即刪）
~/Library/Logs/dev.zoe.claude-manager/
~/Library/Caches/dev.zoe.claude-manager/
  feedback/<draft>/            回報草稿：清理過的記錄副本、截圖與打包的 zip（送出、捨棄或下次啟動時刪除）
  feedback/claude/             帳號裡的 Claude 經 cm-feedback 送出的回報副本（最多 50 份、保留 90 天；「移除所有資料」時刪除）
```

- 測試與 spike 用 `CM_HOME` 環境變數把資料根目錄指到別處（log 在 `<根>/logs`、快取在 `<根>/cache`）。
- 執行狀態（開機階段、出口 IP、工作階段數等）只存在 daemon 記憶體，不寫進資料庫。
- 保管中的對話分頁（`docs/daemon-chat/hosting.md`）：
  - `chats/` 與 `run/chats/` 只有擁有者能讀寫（資料夾 0700、檔案 0600；Windows 只給使用者的 ACL），在 Windows 是 `%LOCALAPPDATA%\dev.zoe.claude-manager\chats\` 與同一處的 `run\chats\`。
  - 終端機的輸出只在 daemon 記憶體（每個對話最多 2 MiB，加上畫面快照）；橋接紀錄只在 `run/`。兩者都含畫面與對話內容，不寫進 log，也不進備份（`.cmbackup`）、帳號副本與回報；`record.json`、`conversation.json` 與相片同樣不進這三者。
  - 刪除：關分頁（`chatHost.end`）刪掉該對話的全部檔案；刪除帳號時刪掉它的對話；「移除所有資料」刪掉整個 `chats/`；已結束的對話 14 天沒被接上也刪除。
- 代理帳密只存 Keychain；Claude Manager 的 refresh token 也是（`auth:session`），access token 只在 daemon 記憶體。
- 手機遙控（`docs/daemon-chat/remote.md`）：配對的依據是 Keychain（Windows 是認證管理員）的 `remote:pairings`，一份 JSON 含這台電腦的識別私鑰、各手機的公鑰與推播金鑰；`state.db` 的 `remote_phones` 只描述手機（名稱、平台、開關、最後上線），沒有對應配對的列在啟動時刪掉；`remote_audit` 只記種類與 id，保留 90 天、最多 10,000 列，不進備份與回報。偏好 `phoneRemote` 是開關。中繼的 access token、socket、加密連線、QR 碼的一次性祕密與登入碼、「有新的手機登入」與「沒能讓它登出」的提醒只在 daemon 記憶體。登出、換會員、移除所有資料時全部作廢。

## 主要流程

### `claude1` 與 `codex1`

1. `cm` 連上 daemon；daemon 不在就自動啟動它。
2. 確認目前資料夾已分享給該帳號。尚未分享時：互動終端會詢問，非互動情境直接報錯。
3. VM 沒開就開機，並在 stderr 顯示開機階段。
4. 透過 SSH PTY，在 VM 內相同的路徑執行 `claude`，`codex1` 則是 `codex`（先等什麼見 `docs/codex.md`〈終端機裡的 `codex`〉）。
5. 原樣轉送按鍵、輸出、視窗大小與離開碼。只有兩種輸出序列會在主機端先被挑出：登入連結（OSC 7701，見下方「登入」）與剪貼簿寫入（OSC 52）。

### 從 Linux 拷貝

1. VM 沒有圖形介面，Linux 裡的 Claude Code 拷貝時寫一段 OSC 52 給終端機；macOS 的「終端機」App 會忽略它，所以 `cm-guest` 在轉送前把它從 PTY 輸出中挑出來。
2. daemon 決定去向：用戶端宣告會寫剪貼簿（`clipboard`）、偏好 `copyFromLinux` 開啟、使用者 10 秒內操作過這個工作階段、沒超過頻率上限，才以 `clipboard` 事件把文字送給用戶端；用戶端沒宣告或偏好關閉時，序列照原樣送出，和以前一樣交給終端機（Ghostty、iTerm2 這類會自己處理）。
3. cm-cli 寫進這台電腦的剪貼簿（macOS 用 `/usr/bin/pbcopy`，Windows 用 Win32 API），不在終端機顯示任何東西；App 經 `clipboard_write` 寫入並顯示提示。
4. 只寫不讀：讀取剪貼簿的查詢一律移除、不回答，主機剪貼簿的內容只在使用者貼上時才送進 Linux（`docs/security.md`）。這裡說的是終端機與桌面；「控制這台電腦」的工具讀得到，見 `docs/host-control.md`。

### VM 網路

- VM 只有一張虛擬網卡，frame 經 socketpair（Windows 是 loopback）進入 daemon 的 `cm-netstack`。
- **TCP**：一律經 SOCKS5 CONNECT（連到代理，或該代理在 127.0.0.1 上的 Xray-core）。上游連上後才回 SYN-ACK；失敗時立即回 RST 或 ICMP。
- **DNS**：在閘道攔截，再經代理以 TCP 查詢上游。
- **其他 UDP**：SNTP 由閘道回答；其餘一律拒絕。
- **IPv6、區網與保留位址**：一律拒絕。
- **代理故障**：只讓新連線失敗，既有連線不受影響，VM 也不會被關機。

### 登入

1. VM 內的 `BROWSER`／`xdg-open` 輸出一段帶 token 的 OSC 7701 序列。
2. 主機端在轉送給任何終端之前，先攔截並移除這段序列。
3. daemon 不換 `redirect_uri`，把連結交給同帳號的 `browser.open`，開在 Linux 裡的 Google Chrome；使用者在那裡按同意，登入自己完成（`docs/browser.md`）。
4. Chrome 還沒裝好時，daemon 留著這次登入並自己安裝，裝好後在 Chrome 開啟；裝不起來就說原因、可以再試，從不改用別的瀏覽器。

### 主機的 MCP 伺服器

1. daemon 讀主機上 Claude Code 的 MCP 設定（加上在 Claude Manager 加入的），依每個帳號的開關與工作階段的資料夾，決定要給哪些。
2. `claude` 工作階段開始前，把設定寫進 Linux，以 `--mcp-config` 交給 Claude Code。
3. stdio 伺服器在主機上執行、本機或區網的 http／sse 由主機轉送：Linux 裡的 `cm-mcp hub` 收到連線就問 daemon，daemon 檢查後開一個新的 SSH exec channel（`cm-mcp attach`）承載它。網際網路上的伺服器由 Linux 經帳號的代理自己連。
4. 這是刻意新增的信任邊界，見 `docs/mcp.md` 與 `docs/security.md`。

### SSH 伺服器

使用者在 App 登記 SSH 伺服器並授權給帳號；daemon 以 `cm-ssh` 從這台電腦連線（連線池常駐重用），被授權帳號的 Claude 經內建 MCP 伺服器 `ssh` 使用，App 也能開 SSH 終端。密碼與私鑰只在鑰匙圈。見 `docs/ssh-servers.md`。

### 手機遙控

會員自己的手機（App「Agent Manager」）經會員伺服器的中繼、以 `cm-remote` 端對端加密，看與操作這台電腦上的對話。daemon 的 `remote/` 子系統擁有唯一一條到 `/v1/relay` 的 WebSocket、各手機的連線、配對與提醒；App 的「設定 › 手機」與選單列只經 `remote.*` 方法與 `remote.changed`、`remote.pairing` 事件操作它，手機叫不到任何 IPC 方法。見 `docs/daemon-chat/remote.md` 與 `docs/protocol.md`〈手機遙控〉。

### 分享頁

帳號裡的 Claude 以內建 MCP 伺服器 `cm-pages` 發布靜態展示頁：daemon 在帳號的 Linux 裡讀出檔案（只收白名單類型、有大小上限）、打包，以登入的人的身分上傳到帳號伺服器，伺服器在 `https://cmc.moe/<12 碼代碼>` 以沙箱（不透明來源）提供。使用者在設定的「分享連結」停用、設定到期或刪除。見 `docs/share-pages.md`。

## 規格文件

| 文件 | 內容 |
|---|---|
| `docs/conventions.md` | 開發慣例 |
| `docs/protocol.md` | IPC 協定、方法、事件、錯誤碼 |
| `docs/data-model.md` | 資料表、驗證規則、刪除流程 |
| `docs/crew.md` | 協作：專案、成員、目標、任務、駕駛員對話 |
| `docs/delegation.md` | 協作的底層：自動共用資料夾、這台電腦上的 agent、額度、這台電腦的資源 |
| `docs/codex.md` | 帳號裡的 Codex：登入、模型與額度、加入與移除，一段對話是哪一家、由誰來跑，對話用得到的工具，跟著官方換版本，離線試驗台，還沒有的部分 |
| `docs/netstack.md` | 網路閘道規格 |
| `docs/vm.md` | VM、helper、映像、seed、guest 存取、共用資料夾 |
| `docs/mcp.md` | 主機的 MCP 伺服器：探索、route、Linux 裡的橋接、安全 |
| `docs/host-control.md` | 內建的 `host` 伺服器：讓帳號控制這台電腦 |
| `docs/host-builds.md` | 編譯與測試在哪裡跑：預設在這台電腦，Linux 裡的 hook 與資源上限 |
| `docs/ssh-servers.md` | SSH 伺服器統一管理：登記、授權、內建的 `ssh` 工具、效能設計與測量 |
| `docs/membership.md` | 登入（email 與驗證碼，登入後可離線使用）、啟動限制、帳號登記與元件清單來自帳號伺服器 |
| `docs/monitoring.md` | 團隊納管帳號的狀態回報：清單比對、Linux 裡的 hook、事件與傳送 |
| `docs/release.md` | 發行腳本、發行金鑰、App 更新的檢查、下載、驗證與安裝 |
| `docs/feedback.md` | 回饋問題或建議：收集與清理診斷資料、上傳、限制 |
| `docs/share-pages.md` | 分享頁：帳號裡的 Claude 以內建的 `cm-pages` 發布靜態頁面到 `cmc.moe/<代碼>`，App 設定的「分享連結」管理 |
| `docs/ux/` | 用語、畫面、文案 |
