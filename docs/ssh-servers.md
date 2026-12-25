# SSH 伺服器統一管理

狀態：已實作，待已安裝 App 的實機驗收（2026-11-16，分支 `feat/ssh-manager`）。

使用者在「管理 › SSH 伺服器」登記一次伺服器；被授權的帳號，Linux 裡的 Claude 經內建 MCP 伺服器 `ssh` 執行指令、傳檔、同步與轉發連接埠，使用者也能在 App 裡開終端。密碼與私鑰只在這台電腦的鑰匙圈，從不進對話、日誌或 Linux。**目標是極致的效能**：比每次呼叫系統 `ssh`／`scp` 快。

和「本機 SSH 連線」（`docs/security.md`〈2026-11-09〉，讓這台電腦的 `ssh claude1` 連進帳號 Linux）是兩回事：那是 `ssh.*` 方法，這裡是 `sshServer.*`。

## 使用者決定（2026-11-16）

| 項目 | 決定 |
|---|---|
| 登入方式 | 密碼、匯入現有私鑰（檔案或貼上，可有密語；支援 ed25519、ECDSA、RSA）、App 產生 ed25519 並用密碼登入一次自動安裝公鑰、從 `~/.ssh/config` 批次匯入 |
| 機密存放 | 系統鑰匙圈（macOS 鑰匙圈／Windows 認證管理員），每台一筆 |
| AI 能做的事 | 執行指令（含背景工作）、上傳／下載檔案與資料夾、目錄同步、連接埠轉發 |
| AI 的介面 | 內建 MCP 伺服器 `ssh`，由 daemon 回答（同 `team`） |
| 授權 | 每台伺服器勾選帳號；新伺服器預設沒有帳號 |
| 連線路徑 | 直連（預設）、經另一台已登記的伺服器跳板（可串接）、經「代理伺服器」頁的代理（單獨的 SOCKS5 直連；其他協定與經前置節點的 SOCKS5 經共用的 Xray-core，見 `docs/proxies.md`） |
| 工具確認 | 授權後自動允許（加進 `--allowedTools`），每次呼叫記錄 |
| 使用者自己用 | App 裡可以對伺服器開 SSH 終端 |
| Windows 伺服器 | 自動辨認，不加設定、不改資料庫；Claude 的指令一律在 Windows PowerShell 執行（不論預設 shell 是 cmd.exe 或 PowerShell）；安裝公鑰時系統管理員寫 `C:\ProgramData\ssh\administrators_authorized_keys`（ACL 只留 Administrators 與 SYSTEM），其他使用者寫 `%USERPROFILE%\.ssh\authorized_keys`（見〈Windows 伺服器〉） |

## 架構

```
Linux：Claude Code ─ cm-mcp connect builtin:ssh ─ hub ─ SSH exec（cm-mcp attach）─┐
App：SSH 終端分頁 ─ sshServer.terminal 串流 ────────────────────────────────────────┤
                                                                                  cm-daemon（ssh_servers/）
                                                 鑰匙圈 ssh:<id> ── 讀出機密 ──┤   └ cm-ssh 連線池 ── 直連／SOCKS5（或 Xray-core）／跳板 ── 伺服器
Linux 的 127.0.0.1:<port> ─ hub（forward）─ attach ─ direct-tcpip ─────────────┘
```

- 新 crate `cm-ssh`（連結進 daemon）：連線、驗證、主機金鑰、指令、PTY、SFTP、傳輸引擎、同步、連線池、金鑰產生、`~/.ssh/config` 與 `known_hosts` 解析。不依賴其他 cm crate 以外的狀態。
- daemon `ssh_servers/`：資料庫、鑰匙圈、授權檢查、`sshServer.*` 方法、MCP 工具、背景工作、傳輸、轉發、終端串流。
- 帳號 Linux 裡**不在共用資料夾**的路徑，經 daemon 對客體開的 exec 工作階段（`open_service`）以 `tar`／`cat`／`find` 讀寫；共用資料夾裡的路徑由 daemon 直接在這台電腦讀寫，不經 VM。

## 資料

- 資料表（migration 0027）：
  - `ssh_servers`：`id`、`name`（不分大小寫唯一）、`host`、`port`、`user`、`auth_kind`（`password`／`key`）、金鑰的 `key_algorithm`／`key_fingerprint`／`public_key`／`key_origin`（`imported`／`generated`）／`key_has_passphrase`、`route_kind`（`direct`／`jump`／`proxy`）、`jump_server_id`（→ `ssh_servers`，ON DELETE RESTRICT）、`proxy_id`（→ `proxies`，ON DELETE RESTRICT）、`host_key`（OpenSSH 一行，可為空）、`note`、`created_at`、`updated_at`。
  - `ssh_server_access`：`(server_id, instance_id)`，兩邊 ON DELETE CASCADE。
- 鑰匙圈：`ssh:<伺服器 id>`，內容是 JSON `{"password": …}` 或 `{"privateKey": "<OpenSSH 未加密格式>"}`。匯入有密語的金鑰時先解開再存，密語不保存（`key_has_passphrase` 只是紀錄）。Windows 依 MCP 的做法分段（每段 2048 bytes、最多 64 段）。
- 寫入順序同 `mcp.add`：先寫資料庫再寫鑰匙圈，鑰匙圈失敗就回復資料庫；刪除時先刪資料庫再刪鑰匙圈。
- 刪除帳號：存取紀錄跟著刪（CASCADE），並結束該帳號的背景工作、傳輸與轉發。`system.reset`：刪除所有伺服器與鑰匙圈項目。備份還原：伺服器設定不在帳號封存裡。
- 執行狀態（連線池、背景工作、傳輸、轉發）只在 daemon 記憶體。

## 效能設計

| 手段 | 做法 |
|---|---|
| 連線常駐重用 | 每台伺服器一個連線池（依 `id` 與 `updated_at`），閒置 10 分鐘才關；第一次呼叫才連。每條連線預先開好一個備用 channel，所以一個指令只要 exec 的 1 個來回；系統 `ssh` 每次要 TCP＋金鑰交換＋登入（5 個來回以上） |
| channel 上限 | OpenSSH 預設 `MaxSessions 10`，而且剛結束的程序會多算一段時間：傳輸時每條連線最多用 6 個 channel，滿了就開新連線（每台最多 8 條）；被拒的 channel 短暫重試 |
| 加密 | 優先 `aes128-gcm@openssh.com`、`aes256-gcm@openssh.com`（硬體 AES，aws-lc），其次 chacha20-poly1305；金鑰交換優先 curve25519；`TCP_NODELAY` |
| 視窗 | 我方 channel 視窗 16 MiB、封包 32 KiB（實測 32／64／256 KiB 沒有差別）；vendor russh 的視窗依讀取量重開，讀完八分之一就補回；上傳方向受對方視窗限制（OpenSSH 2 MiB），所以靠多 channel、多連線並行 |
| SFTP | 自己實作的 SFTP v3 客戶端，讀寫都管線化（同時 64 個請求、每個 256 KiB，依 `limits@openssh.com` 調整） |
| 大檔 | 切成區段，分給 4 條連線 × 每條 4 個 SFTP session 同時傳；寫到暫存檔再改名；可選 SHA-256 驗證 |
| 資料夾 | 對方有 `tar` 時用 tar 串流（一條 channel 傳完所有小檔，省掉每檔來回）；總量大時把檔案依大小分組，最多 16 條 tar 串流並行；沒有 `tar` 或 POSIX shell（例如 Windows 伺服器）才改用並行 SFTP；可選 gzip 壓縮 |
| 同步 | 兩邊各列一次清單（一個 `find` 指令，或 SFTP 讀目錄），比對大小與修改時間（可選雜湊），只把有差異的檔案用 tar 串流送過去，依需要刪除多餘檔案 |
| 不繞路 | 共用資料夾的檔案由 daemon 直接讀寫；只有 Linux 私有路徑才經 VM |
| 跳板 | 跳板連線與目的地一起放進連線池重用 |

測量（`crates/cm-ssh/examples/ssh_bench.rs`、`scripts/ssh-bench/`）：在這台電腦以一般使用者身分啟動一個暫時的 `sshd`（資料放在系統磁碟的暫存資料夾），可加上模擬延遲的 TCP 中繼（例如 RTT 0、20、80 ms），比較：

1. 連續 50 次短指令：我們（連線重用）vs `ssh host true`。
2. 1 GiB 單檔上傳、下載：我們 vs `scp`（以及 `sftp`）。
3. 5,000 個小檔（共約 200 MiB）的資料夾：我們 vs `scp -r` 與 `rsync`。
4. 改動 1% 後的同步：我們 vs `rsync`。

數據寫在本文〈測量結果〉。

## MCP 工具（`builtin:ssh`，Claude Code 裡叫 `ssh`）

只給「至少有一台伺服器授權給它」的帳號，`--mcp-config` 加上 `{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:ssh"]}`，`--allowedTools` 加 `mcp__ssh`。協作任務的工作階段照常有（只有 `team` 例外）。不在 `mcp.list`、不寫進 Linux 的持久設定；`ssh` 這個名稱保留給它。

| 工具 | 參數 | 作用 |
|---|---|---|
| `servers` | — | 這個帳號能用的伺服器：`name`、`user@host:port`、`note`、`os`（`unix`、`windows`，或連不上時 `unknown`；Windows 另有 `shell: powershell`）、是否已連線、主機金鑰是否已確認 |
| `run` | `server`、`command`、`cwd`、`stdin`、`timeout_ms`（預設 2 分鐘，最多 10 分鐘） | 執行並等它結束；回傳 stdout、stderr（各最多 30,000 字元，超過保留頭尾並註明）、結束碼、耗時 |
| `job_start` | `server`、`command`、`cwd`、`pty`（預設否） | 背景執行，立即回傳 `job`；工作階段結束時連同遠端程序群組一起結束 |
| `job_read` | `job`、`offset`、`wait_ms`（最多 50 秒） | 讀輸出（每個工作保留最後 8 MiB）、狀態、結束碼 |
| `job_write` | `job`、`data`、`close_stdin` | 寫入 stdin |
| `job_signal` | `job`、`signal`（`INT`／`TERM`／`KILL`／`HUP`） | 對遠端整個程序群組送訊號；Windows 沒有這些訊號，任何一個都結束整個程序樹 |
| `job_list` | — | 這條連線的背景工作 |
| `upload` | `server`、`source`（Linux 路徑）、`destination`（遠端路徑）、`verify`、`compress` | 檔案或資料夾；目的地是現有資料夾時放進去 |
| `download` | `server`、`source`（遠端）、`destination`（Linux 路徑）、`verify`、`compress` | 同上，反方向 |
| `sync` | `server`、`direction`（`up`／`down`）、`source`、`destination`、`delete`、`exclude`、`checksum`、`dry_run` | 只傳有差異的檔案；`delete` 不刪來源有、只差大小寫的名稱（Windows 與 Mac 的磁碟不分大小寫，`Readme.md` 與 `README.md` 是同一個檔） |
| `transfer_wait` | `transfer`、`wait_ms`（最多 50 秒） | 傳輸工具最多等 50 秒；還沒完成就回傳進度與 `transfer`，再用這個工具等 |
| `transfer_cancel` | `transfer` | 停止傳輸，刪掉暫存檔 |
| `forward_open` | `server`、`remote_port`、`remote_host`（預設 `127.0.0.1`）、`local_port`（選填） | 在 Linux 的 `127.0.0.1` 與 `::1` 開一個連接埠，連線經伺服器轉到目標 |
| `forward_close`、`forward_list` | `forward` | 關閉或列出這個帳號開的轉發 |

- 每個請求都檢查：呼叫者是 hub 所屬的帳號；伺服器存在、授權給它、主機金鑰已確認。
- 指令照原樣交給伺服器使用者自己的登入 shell（和 `ssh host '<指令>'` 相同）；daemon 只在前面加一段固定的 `/bin/sh` 開頭：印出程序群組 id、`cd -- '<cwd>' || exit 1`，再以 `exec "$SHELL" -c` 執行指令。外層只用 `exec` 與引號字串，sh、bash、zsh、fish 讀起來都一樣。訊號以 `/bin/sh -c 'kill -TERM -<群組>'` 送出（不寫 `--`：Debian／Ubuntu 的 dash 會把它當成 pid、什麼都不送，busybox 在 `-s TERM` 後也不略過它）；伺服器回報失敗而工作還在執行時，`job_signal` 回錯誤。停止方式依工作開始時的平台決定。Windows 伺服器改在 Windows PowerShell 執行，`run` 與 `job_start` 的回答多一個 `shell: powershell`（見〈Windows 伺服器〉）。
- Linux 路徑：絕對路徑，或相對於工作階段的資料夾；`~` 不展開（回錯誤）。共用資料夾裡的路徑由這台電腦直接讀寫，其他路徑經帳號 Linux 的 `tar`／`cat`。Claude Manager 自己的資料夾即使位於共用資料夾裡也不接受：讀取回報不存在、寫入被拒絕，和 Linux 看到的一致。
- `forward_open` 指定的 `local_port` 在 Linux 裡被占用時回錯誤，不改用別的連接埠；不指定時由 hub 選。
- 修改或刪除伺服器、改動它的跳板時，這台與經過它的伺服器上進行中的工作一併結束：照它開始時的設定連過去結束。連線還在建立時改了它們，或改了路上的代理，建好的那條不會留下來用：只有代理變了就照新的路線重連（連同第一次最多 3 次），伺服器或跳板變了就回報設定剛改過、請再試一次。
- 錯誤以 `isError: true` 的文字回給 Claude（英文、一行，不含機密）；主機金鑰變了時要求使用者到 Claude Manager 處理，AI 不能信任新金鑰。
- 上限：每個帳號同時 8 個工具呼叫、16 個背景工作、4 個傳輸、16 個轉發；`command` 64 KiB、`stdin` 1 MiB、路徑 4 KiB、`exclude` 64 條。
- 每次呼叫在 `instances/<帳號>/ssh/calls.log` 記一行（時間、帳號、工具、伺服器名稱、耗時、成功與否），不記指令、輸出與路徑。
- 轉發走 hub 既有的 `listen`（和 MCP forwarded 伺服器共用 64 個上限），hub 收到連線就 `open`，daemon 再開 `direct-tcpip`。帳號 Linux 停止或連線結束時一起關閉。

## Windows 伺服器

2026-11-16 起支援 Windows 內建的 OpenSSH（Microsoft 的移植版），預設 shell 是 cmd.exe 或 PowerShell 都可以。實機驗收：Windows 11 專業工作站版 10.0.28000、OpenSSH_for_Windows_9.5、Windows PowerShell 5.1、預設 shell cmd.exe。

- **辨認**：連線時看伺服器的識別字串，含 `Windows`（`OpenSSH_for_Windows_9.5`）或 `WinSSHD`（Bitvise）就是 Windows；`OpenSSH_…`、`dropbear…` 是 Unix，不多花任何來回。其他伺服器軟體才多跑一個指令 `echo %OS% $env:OS`（cmd.exe 與 PowerShell 都會印出 `Windows_NT`，POSIX shell 不會），失敗或逾時當成 Unix。結果記在連線上（`cm_ssh::Connection::platform()`），daemon 另依伺服器設定記在記憶體，給 `servers` 用；還沒有連線告訴過的伺服器，`servers` 會連過去（最多等 4 秒，沒等到的繼續在背景連）。
- **指令**：一律 `powershell -NoProfile -NonInteractive -EncodedCommand <base64>`。腳本先關掉進度輸出、把錯誤改回文字（Windows PowerShell 對 `-EncodedCommand` 會把 stderr 寫成 CLIXML，而且到結束才送出；這個內部旗標以 reflection 重設，失敗就維持原狀）、輸入輸出與子程式都用 UTF-8（中文不亂碼），印出 `cm-pid:<PowerShell 的 pid>:<啟動時間>`（UTC FILETIME），進入資料夾（失敗就結束碼 1、不執行），再把 Claude 的指令當成獨立的 script block 執行，所以錯誤的「At line:1」從指令第一行算起。
- **結束碼**：指令的 `exit N`；否則最後一個敘述失敗時，原生程式回它的結束碼、cmdlet 回 1；成功是 0。語法錯誤不執行任何東西，回 1 和錯誤位置。
- **長度**：cmd.exe 一行最多 8191 字元，裝得下（約 2,000 字元以內的指令）就整段放進指令行；更長的指令（最多 64 KiB）與資料夾改放在 stdin 最前面，由腳本精準讀走那些位元組，後面才是指令自己的輸入。終端機（`pty`）的輸入會被回顯，所以終端機工作的指令必須放得進一行，太長就回錯誤。
- **輸入**：原生程式照常讀 stdin；PowerShell 程式碼用 `[Console]::In.ReadToEnd()`（`$input` 是空的）。
- **工作控制**：`job_signal`、逾時、取消與連線結束都以 PowerShell 先確認這個 pid 的程序啟動時間仍和標記相同（Windows 會把結束程序的 pid 給新程序），才執行 `taskkill /PID <pid> /T /F`，結束 PowerShell 與它啟動的整個程序樹（Windows 的主控台程式收不到 `TERM` 之類的訊號）；不同或查不到就不動手。因為要啟動一次 PowerShell，停止約多 1 秒。
- **傳輸**：檔案與資料夾全走 SFTP（伺服器沒有給我們用的 POSIX shell 與 tar 串流）；`C:\x`、`C:/x`、`/C:/x` 都可以，送給 SFTP 時寫成 `/C:/x`。驗證與 `sync` 的 `checksum` 用 PowerShell 的 `Get-FileHash`。帳號 Linux 私有路徑與 Windows 之間：單一檔案以 PowerShell 腳本串流（先寫暫存檔、確認大小、設時間再換名），資料夾不支援（回錯誤，請經共用資料夾）。
- **公鑰安裝**：`whoami /groups` 有 `S-1-5-32-544`（Administrators，含 UAC 的 deny-only）就寫 `C:\ProgramData\ssh\administrators_authorized_keys`，並把 ACL 設成只有 Administrators 與 SYSTEM、不繼承（不然 sshd 會忽略這個檔）；其他使用者寫 `%USERPROFILE%\.ssh\authorized_keys`（沿用使用者資料夾的權限）。只附加不存在的那一把，以 UTF-8 寫入；檔案是 UTF-16（Windows PowerShell 的 `>` 會這樣存）時回錯誤，不改寫。
- **測試連線**：系統資訊改用 `Get-CimInstance Win32_OperatingSystem` 的名稱與版本加上 `PROCESSOR_ARCHITECTURE`。
- **使用者的終端機**：照常開伺服器使用者的預設 shell（cmd.exe 或 PowerShell）。
- **效能**：每個指令都要啟動一次 Windows PowerShell 5.1。測試電腦上空的 `powershell -Command exit` 約 1.1–1.3 秒、`cmd /c exit` 約 0.13 秒；我們的 `run whoami` 約 1.3–1.6 秒，指令用到 cmdlet 時再加模組載入（約 0.3–0.5 秒）。所以包裝腳本本身不呼叫 cmdlet，直接用 .NET。
- **已知限制**：終端機工作拿不到結束碼（Windows 的 OpenSSH 經 ConPTY 一律回 0），輸出開頭有主控台初始化的控制碼；Windows PowerShell 5.1 自己的 `Start-Process` 在名稱含 `[`、`]` 的資料夾裡會失敗（PowerShell 的問題，與包裝無關）。
- **測試**：`crates/cm-daemon/src/mcp/ssh_windows_tests.rs`（經 daemon 的 `ssh` 工具端對端）與 `crates/cm-ssh/tests/windows_server.rs`（公鑰安裝寫到暫存資料夾，不碰真的金鑰檔），都是 `#[ignore]`，執行方式寫在檔案開頭。

## 協定

方法見 `crates/cm-proto/src/method.rs` 的 `sshServer.*`，型別在 `crates/cm-proto/src/ssh_server.rs`，事件 `sshServer.changed`（整份清單）。新錯誤碼：`ssh_host_key_unknown`、`ssh_host_key_changed`、`ssh_auth_failed`、`ssh_connect_failed`、`ssh_key_invalid`、`ssh_key_passphrase_required`、`ssh_key_install_failed`、`ssh_server_in_use`、`ssh_server_name_invalid`。名稱重複、位址、連接埠沿用 `name_taken`、`invalid_host`、`invalid_port`。

- 名稱：1–64 個 `A-Z a-z 0-9 . _ -`，不分大小寫唯一。使用者名稱 1–64 字元、不可有空白與控制字元。`note` 最多 500 字元。
- 測試（`sshServer.test`）：主機金鑰不是已信任的就在登入前停下，結果帶 `hostKey`（`new` 或 `changed`）；使用者確認後帶 `acceptHostKey` 再測一次才登入。所以密碼從不送給沒確認過的主機。
- 已儲存的伺服器帶 `acceptHostKey` 時，只要握手出示的正是那把金鑰就保存為信任的金鑰（之後的登入失敗不影響，例如產生的公鑰還沒裝上）。
- 草稿用 `generate` 又沒有 `installPassword` 時還沒有金鑰：只連線並檢查主機金鑰，不登入，回 `isOk: false` 與 `ssh_auth_failed`，介面顯示「公鑰加到伺服器後才能登入」。
- 跳板與代理：跳板必須是已登記的另一台，不能形成迴圈，最多 4 層；每一層的主機金鑰都要已確認。代理沿用代理伺服器的帳密；刪除代理伺服器時，有 SSH 伺服器在用就以 `proxy_in_use` 拒絕。

## 畫面

`features/sshServers`，路徑 `/ssh`，側邊欄「管理」的第四項（在「MCP 伺服器」與「協作」之間），圖示是 lucide 的 `server`。

- **頁首**：標題「SSH 伺服器」、數量「12 台」，右側是［從 SSH 設定匯入］與［新增伺服器］。
- **清單**：一台一列。
  - 狀態點（已連線綠色、閒置灰色、主機金鑰未確認是橘色；金鑰變了要等測試或使用時才知道）、名稱；下一行是 `user@host:22`（等寬字）與路徑標籤（「經 bastion」「經 Tokyo 1」）。
  - 說明（`note`）一行，過長截斷。
  - 授權的帳號頭像；沒有時寫「沒有帳號可以使用」。
  - 列尾：［終端］（開啟 SSH 終端）、［測試］、「⋯」選單（編輯、複製 `ssh` 指令、刪除）。
  - 正在使用時列下方顯示活動：「2 個背景工作 · 1 個傳輸 · 轉發 5432 → 127.0.0.1:5432（Work）［關閉］」。
- 上方有搜尋欄（伺服器多時好找，⌘F 聚焦），以名稱、位址、說明篩選。
- **新增／編輯 sheet**：
  - 「貼上 SSH 指令」：`ssh -p 2222 user@host` 或 `user@host:port` 看得懂就填好下方欄位。
  - 名稱、位址、連接埠（預設 22）、使用者名稱、說明（「這台伺服器是做什麼的」）。
  - 登入方式（分段控制）：「App 產生金鑰（推薦）」「私鑰」「密碼」。
    - App 產生金鑰：一個「伺服器密碼（只用這一次，不會保存）」欄位；儲存時自動安裝公鑰。也可以不填密碼，儲存後複製公鑰自己加。
    - 私鑰：［選擇檔案…］或貼上文字，選填「密語」。顯示指紋與演算法。
    - 密碼：密碼欄位，編輯時「已存在鑰匙圈，留白則沿用」。
  - 連線路徑：「直接連線」「經另一台伺服器（跳板）」（選伺服器）「經代理伺服器」（選代理）。
  - 「可以使用的帳號」：每個帳號一列（頭像、名稱、`claudeN`）與開關，加上「全部」。說明「開啟的帳號可以在這台伺服器執行任何指令與傳檔，不需再經你確認。」
  - ［測試連線］：第一次遇到主機金鑰時顯示金鑰指紋卡（演算法、`SHA256:…`），［信任並繼續］／［取消］；變了時是紅色警告，需要再按一次確認。成功時顯示「已連線 · Linux 6.8.0-45-generic x86_64 · OpenSSH 9.6 · 38 毫秒」（`uname -srm` 的結果；Windows 是作業系統名稱、版本與處理器，例如「Microsoft Windows 11 Pro 10.0.26100 AMD64」）。
  - 底部：［取消］與［新增］／［儲存］。
- **匯入 sheet**：列出 `~/.ssh/config` 的主機（勾選），每列顯示別名、`user@host:port`、金鑰狀態（可用、需要密語、讀不到、沒有金鑰要輸入密碼）、`known_hosts` 是否有金鑰、已登記的灰掉；需要密語或密碼的列展開輸入欄位。底部可一起勾選授權帳號。完成後逐台顯示結果。
- **SSH 終端**：［終端機］開在 `/ssh/terminal`：上方分頁列（伺服器名稱，同一台開多個時加編號），「＋」選單可再開任一台，內容是和帳號終端相同的終端元件。離開這一頁時終端仍保持連線，SSH 伺服器頁首多一個［終端機 N］可回來；關閉分頁才結束。主機金鑰被拒時，分頁裡直接顯示金鑰卡，信任後自動重開。
- **刪除**：「刪除 SSH 伺服器「prod-web」？」、「鑰匙圈裡的密碼或私鑰會一起刪除，帳號將無法再使用它。」；有其他伺服器經它跳板時改為說明並列出。
- 空白狀態：「還沒有 SSH 伺服器」、「登記一次，授權的帳號就能在對話裡直接使用，不必交出密碼或金鑰。」，［新增伺服器］與［從 SSH 設定匯入］。
- 深色與淺色都依既有設計 token。

## 安全

- 新的信任邊界：**被授權帳號的 Linux → 這台電腦代為登入的伺服器**。被攻破的 Linux 能在授權的伺服器上做任何那個使用者能做的事，也能經轉發連到伺服器能連到的網路；這是使用者的授權決定，介面要明講。它拿不到密碼或私鑰本身。
- 呼叫者由 hub 決定，Linux 無法冒充別的帳號；每個請求重新檢查授權。
- 主機金鑰：只接受使用者確認過的金鑰；變了一律拒絕，AI 不能確認。匯入時只採用 `known_hosts` 裡完全符合的那一筆。
- 機密只在鑰匙圈與 daemon 記憶體（`SecretString`／`Zeroizing`），不進 log、錯誤訊息、事件或 `Debug`。App 送密碼給 daemon 只走本機 socket；daemon 從不把機密送回 App。
- 金鑰安裝：公鑰經 stdin 送到遠端的固定腳本（不拼進指令），只附加不存在的那一行，`~/.ssh` 0700、`authorized_keys` 0600。Windows 見〈Windows 伺服器〉。
- Windows 的指令行：腳本整段 base64（UTF-16LE）放在 `-EncodedCommand`，cmd.exe 與 PowerShell 都只看到英數字，沒有可被外層 shell 解讀的字元；Claude 的指令、資料夾與路徑在腳本裡是單引號字串（含 `‘’‚‛` 在內的單引號一律重複），太長時改由 stdin 送，都不會被當成程式碼拼接。
- 下載到共用資料夾：daemon 自己解 tar，拒絕絕對路徑、`..`、符號連結與裝置檔，不跟隨目的地既有的符號連結，最後確認仍在可寫的共用資料夾內。唯讀共用的帳號不能下載進去。Linux 私有路徑由 Linux 自己的 `tar` 寫入（那邊本來就不受信任）。
- 不使用 agent 轉發、X11 轉發；不讀使用者的 ssh-agent。
- log 只記伺服器 id、帳號 id、位元組數與耗時。

## 測量結果

2026-11-16，Apple M5 Pro、macOS 27.2.1、OpenSSH 10.5p1。伺服器是以一般使用者身分在這台電腦啟動的暫時 `sshd`，延遲由程式模擬（兩邊工具經過同一個中繼）。我方的時間**包含建立連線**；每次複製後都以 SHA-256 核對內容。方法、調校紀錄與完整表格在 `scripts/ssh-bench/results-2026-11-16.md`，以 `scripts/ssh-bench/run.sh` 重現。

| 情境 | RTT 0 ms | 20 ms | 80 ms |
|---|---|---|---|
| 連續 50 個短指令：我們（連線重用）vs 每次新開 `ssh` | 0.27 vs 2.43 秒（9.2×） | 1.69 vs 11.3 秒（6.7×） | 5.19 vs 35.9 秒（6.9×） |
| 1 GiB 上傳 vs `scp` | 0.54 vs 2.67 秒（4.9×） | 1.27 vs 13.2 秒（10.4×） | 4.26 vs 46.4 秒（10.9×） |
| 1 GiB 下載 vs `scp` | 0.36 vs 2.99 秒（8.3×） | 0.69 vs 13.4 秒（19.4×） | 1.72 vs 47.3 秒（27.5×） |
| 5,000 個小檔（199 MiB）上傳 vs `rsync -a`／`scp -r` | 0.80 vs 1.28／2.06 秒 | 1.05 vs 2.96／588\* 秒 | 2.04 vs 9.95／2044\* 秒 |
| 同上下載 | 0.58 vs 1.54／2.17 秒 | 0.78 vs 2.88／686\* 秒 | 1.57 vs 10.1／2387\* 秒 |
| 改動 1%（50 檔）後同步 vs `rsync -a` | 0.26 vs 0.43 秒 | 0.42 vs 0.70 秒 | 0.96 vs 1.48 秒 |

\* `scp -r` 在 20、80 ms 以 500 檔的子集量測再乘以 10（每個檔案都要來回，完整跑一次要數十分鐘）。

- 延遲越高差距越大：系統工具每個 channel 只有 OpenSSH 的 2 MiB 視窗（80 ms 下約 23 MB/s），我們同時用 4 條連線 × 4 個 channel，下載方向的視窗也大得多。
- 0 ms 時兩邊都受限於同一台電腦的 CPU 與磁碟，所以倍數較小；資料夾上傳在 0 ms 只比 `scp -r` 快 2.6 倍，是唯一沒達到原訂 5 倍目標的項目。
- 調校結果：SFTP 同時請求 64 → 128、封包 32 → 256 KiB 都沒有差別；每條連線的 SFTP session 1 → 4 讓 80 ms 下載從 301 提高到 718 MB/s；預先開好備用 channel 讓每個指令從 55 降到 29 ms（20 ms RTT）；vendor russh 的視窗改成讀完八分之一就補回，80 ms 的 1 GiB 下載再快約 10%。
- 這是本機模擬，不是真實網路：真實網路還有頻寬上限與封包遺失，倍數會因環境而異。帳號 Linux 私有路徑的傳輸要經過 VM，沒有納入這組測量。
