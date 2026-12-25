# 編譯與測試在哪裡跑

狀態：實作完成（2026-11-19），尚未發布；2026-11-23 改成由每個工作階段自己帶 hook，不再寫 managed settings（見〈為什麼不用 managed settings〉）；2026-12-24 起 Codex 也照同一個選擇（見〈Codex 怎麼帶上〉）。帳號 Linux 裡的 agent 跑編譯、測試套件時，Linux 的記憶體與 CPU 用光，整台 VM 卡住。改成預設在這台電腦（Mac 或 Windows）上跑這類工作，Linux 只跑對話；使用者可以在聊天輸入框下方改回在 Linux 裡跑。

## 使用者決定的範圍（2026-11-19）

| 項目 | 決定 |
|---|---|
| 控制這台電腦 | 每個帳號一律提供，刪掉選擇帳號的功能（`docs/host-control.md`） |
| 預設 | 編譯、測試、安裝套件在這台電腦上跑；git 與看檔、搜尋這類輕量指令留在 Linux |
| 開關 | 聊天輸入框下方，每個帳號一個；在任一個對話切換，這個帳號的所有對話與終端機都跟著改 |
| 強制程度 | Linux 裡擋下並引導 agent 改用 `host` 工具，另外替它執行的指令設資源上限當備援 |
| 判斷方式 | 已知的編譯、測試、安裝工具清單；一行裡串了好幾個指令也逐段檢查 |
| 電腦端 | 在原本的共用資料夾裡跑、用這台電腦自己的工具；以較低優先順序執行；所有帳號合計同時最多 2 個，其餘排隊 |

## 設定

- `Instance.buildPlace`：`host`（預設，這台電腦）或 `linux`。存在 `instances.build_place`（`0048_build_place.sql`，既有帳號為 `host`）；設定備份與帳號封存都帶著（備份裡是 `host` 時不寫這個鍵）。
- `instance.update` 的 `patch.buildPlace`：寫進資料庫後立刻送進執行中的 Linux，不改 `pendingRestart`；Linux 沒在執行時，下次開機套用。
- 只用各家公開的介面，不改它們本身，也不碰帳號的登入資料：
  - Claude Code：工作階段自己的設定（`--settings`）裡的 hooks 與 `env`、`CLAUDE_CODE_SHELL_PREFIX`。**不寫它的 managed settings**（見〈為什麼不用 managed settings〉）。
  - Codex：全機的 `/etc/codex/requirements.toml` 裡的 `[hooks]`。

## 介面

聊天輸入框下方左側，資料夾與 worktree 之後：選這台電腦時顯示「硬體加速」（閃電圖示），選 Linux 時顯示「沙箱隔離」（盾牌圖示）；Mac 與 Windows 用同一組名稱，圖示刻意和資料夾的電腦圖示不同。選單標題「任務引擎」，每個選項是圖示方塊、名稱和右側的效能標籤，沒有說明文字：

| 選項 | 標籤 | 螢幕閱讀器另外讀出的說明 |
|---|---|---|
| 硬體加速 | Mac 原生效能（Windows：Windows 原生效能），強調色 | 編譯與測試交給這台 Mac 執行，沙箱只跑對話（Windows：這台電腦） |
| 沙箱隔離 | 一般效能，中性色 | 編譯與測試全部留在沙箱裡，不動用這台 Mac（Windows：這台電腦） |

和哪一家的對話都有這個開關，換的是同一個選擇。說明只給螢幕閱讀器（選項的 description），畫面上不顯示。切換成功時以螢幕閱讀器公告；失敗時顯示「沒能切換編譯位置」。

同一個選擇也在帳號設定 › 沙箱的最上方（`TaskEngineGroup`，2026-11-25 擁有者要求，讓只用桌面版的人不必開對話也能改）：「任務引擎」一組兩列，列的長相和選單相同（圖示方塊、名稱、效能標籤，選中的一列右側打勾），可用方向鍵切換；組下方的註腳說這個帳號的對話、終端機與桌面版都照這個選擇、聊天輸入框下方也能切換。兩處讀寫同一個 `Instance.buildPlace`，改了一處另一處跟著變；設定頁切換失敗時在組下方顯示錯誤。名稱、標籤與說明兩處共用 `features/buildPlace/engines.ts`。

## Linux 裡

`cm-instance` 的 `builds` 模組每次開機（`prepare`）與設定改變時，以 root 執行 `install.py`，只寫有變的檔案：

| 檔案 | 作用 |
|---|---|
| `/usr/local/libexec/cm/build-guard` | 每一家的 hook 都是它（`guard.py`） |
| `/usr/local/libexec/cm/heavy-commands.json` | 判斷規則，和這台電腦用的是同一份（`cm-model` 的 `heavy_command/table.json`） |
| `/usr/local/libexec/cm/claude-shell` | `CLAUDE_CODE_SHELL_PREFIX`：每個指令都在 `cm-commands.slice` 裡執行 |
| `/etc/systemd/user/cm-commands.slice` | 指令合計的上限：記憶體 70% 開始節流、75% 為上限，CPU 為 CPU 數 × 75%，權重 50 |
| `/etc/cm/builds.json` | 帳號的選擇與這台電腦的作業系統 |

全部是 root 的檔案、放在 root 的資料夾。

舊版寫的 `/etc/claude-code/managed-settings.d/40-claude-manager-builds.json` 同一支程式每次開機都會拿掉：只拿掉這一個檔（是連結時只拿掉連結本身），同一個資料夾裡的其他檔案（組織自己的託管設定、被監控席位的 `50-claude-manager-monitoring.json`）與資料夾本身都不動；那個位置是資料夾時也不動。

### 工作階段怎麼帶上

- daemon 在 Linux 開 `claude` 時（對話分頁、終端機分頁、`claudeN`／`cm claude`、別的帳號接手的協作任務、驗收時接續的對話；互動或 `-p` 都算，`--version`、`--help` 與子指令不算），所有路都經過同一個地方（`cm-daemon/src/runtime/real/build_guard.rs`），把和舊版 managed settings 內容相同的設定（`cm_instance::build_guard_settings`：`env.CLAUDE_CODE_SHELL_PREFIX` 與三個 hook）併進這個工作階段讀的那個 `--settings`（最後一個）。
- 合併是逐層的：物件逐鍵合併、清單補上缺的項目。所以對話分頁的 `CM_RENDEZVOUS`、協作任務的 `permissions`、使用者自己寫的 hook 都照留，同時多了 guard；同一個鍵工作階段自己給了值時以它的為準（例如自己設了 `CLAUDE_CODE_SHELL_PREFIX`）。沒有 `--settings` 時在最前面加一個 `--settings=…`。
- 另外在環境變數也設 `CLAUDE_CODE_SHELL_PREFIX`（排在最前面，工作階段自己的變數優先），給 `--settings` 是檔案、合併不進去的工作階段。
- 只在這次開機的 `install.py` 成功之後才帶（`InstanceRuntime::has_build_guard`，以這次開機的世代判斷）：prefix 指向不存在的程式會讓每個指令都失敗。開機時失敗，這次開機的工作階段都不帶，下次開機再試；這次開機成功之後，切換選擇時失敗，已放好的檔案還在，照樣帶。
- 不帶的：在 Shell 分頁或 `cm shell` 裡自己打的 `claude`（2026-11-23 產品擁有者同意的代價），以及 daemon 自己在 Linux 裡問 Claude Code 的 `claude -p /usage` 與模型清單（只讀額度與模型，不跑指令）。

### Codex 怎麼帶上

- `cm-instance` 放好 Codex 的檔案時，把同樣三個 hook 寫進 `/etc/codex/requirements.toml`（`builds::codex_hooks`、`codex/settings.rs`），指令多帶一個字：`build-guard bash codex`。內容從來不變，帳號選哪一邊由 `build-guard` 每次去讀 `/etc/cm/builds.json`，所以切換對正開著的對話馬上算數（`requirements.toml` 本身改了，要新開的對話才讀到）。
- 寫在 `requirements.toml`，使用者就不必先同意它。他自己的 hook 照樣跑，所以絕不寫 `allow_managed_hooks_only`。
- App 裡的對話與在終端機自己打的 `codex` 都照它做，因為跑它們的是同一個服務。
- 指令後面接了 `|| true`：`build-guard` 不在時 Python 以 2 結束，Codex 把 2 當成拒絕，連使用者送出的訊息都會被擋掉。實測（0.180.0）`build-guard` 不在、沒有 Python、答的不是 JSON、一直不答，訊息與指令都照常過去。
- 沒有指令前綴；它的指令能用多少由它的服務管（見〈資源上限〉）。

### 為什麼不用 managed settings

2026-11-19 的第一版把 hook 與 prefix 寫成 managed settings 的 drop-in。依 `docs/organizations.md`〈問題〉記錄的 Claude Code 行為（2.1.325），工作階段只要有 managed settings，Claude Code 內建的安全外掛就排到最外層，把提問、計畫核准、權限詢問的 hook 事件直接送過使用者層的 `cm` 外掛。結果是每個帳號（不論是不是組織）的對話檢視都收不到卡片，只能在終端機回答（2026-11-22 在真機上看到：外掛回報 `managed: true`、`tier: user`，事件被越過）。所以改成每個工作階段自己帶。

### Hook

事件後面的字說是哪一家（`build-guard bash codex`），沒寫是 Claude Code。判斷完全相同，只有說的話照它的名字與工具換：Codex 的 MCP 工具可能要先找才看得到，所以多說一句怎麼找。

- **執行指令之前**（`build-guard bash`）：選擇是這台電腦，而且指令裡有編譯、測試或安裝（照 `cd` 追蹤資料夾），資料夾又在共用資料夾裡（`virtiofs` 或 Windows 的 `fuse.sshfs` 掛載點，不含 `/mnt/cm` 本身與 `~/.claude` 底下）時，回 `permissionDecision: deny`，原因告訴它：改用 `mcp__host__run`（10 分鐘內）或 `mcp__host__job_start`＋`job_read`，`cwd` 用同一個資料夾；Windows 另外說明要寫成 PowerShell；這台電腦缺工具時告訴使用者，不要繞過。不在共用資料夾裡的（例如 Linux 的家目錄）照常在 Linux 跑，受上限約束。
  - Codex 不說被擋下的是哪一條指令，畫面與終端機都只拿得到原因，所以給它的原因第一行就是那條指令（最多 200 個字元）。對話裡顯示成「擋下了指令」，旁邊是那一行，打開是整段原因；終端機裡是 `Blocked by hook`。
- **工作階段開始**（`build-guard session`）：加一段說明到它的上下文：選擇是這台電腦時，一開始就用 `host` 工具；是 Linux 時，照常在 Linux 裡跑（協作任務的指示說「這個帳號在這台電腦上編譯時」才用 `host` 工具，以這段為準）。
- **使用者送出訊息**（`build-guard prompt`）：選擇和上次告訴這個工作階段的不同時，再說一次（紀錄在 `$XDG_RUNTIME_DIR/cm-builds/<session_id>`）。
- 任何意外（讀不到設定、輸入不是 JSON、解析不了指令、不認得的 agent）都放行，不讓 hook 擋掉指令。

### 資源上限

- `claude-shell` 以 `systemd-run --user --scope --slice=cm-commands.slice` 執行 Claude Code 傳來的整行指令；沒有使用者的 systemd（`$XDG_RUNTIME_DIR/systemd/private` 不在）時直接執行。
- 不論選擇是哪一邊都生效：選「在 Linux 裡」時，超量的編譯被限速或結束，Claude 本身與 Linux 不會卡住。
- 實測（2026-11-19，用 `cm-instance` 的 e2e 開一台丟棄式 VM，4 CPU、3.9 GB）：環境變數、目前資料夾、標準輸入、結束碼都照常；每個指令多約 33 ms；一個要 6 GB 的程式在 2.9 GB 時被 cgroup 的 OOM 結束（`CONSTRAINT_MEMCG`），範圍外的程式不受影響；從外面結束程序群組照常有效；4 個忙碌迴圈合計只用到 3 顆 CPU（74%）。

Codex 的指令由它的服務管（`cm-codex.service`，`codex/service.rs` 的 `unit`）：

- 數字和 `cm-commands.slice` 相同：記憶體 75% 為上限，CPU 為 CPU 數 × 75%，權重 50。服務自己、所有和 Codex 的對話、終端機裡的 `codex` 跑的指令都算在一起。不設節流（`MemoryHigh`），服務自己會跟著慢下來。
- 不替指令加前綴：加過的樣子會出現在批准卡片與「以後都允許」的規則裡，使用者會把前綴也記成規則。
- **`OOMPolicy=continue` 一定要寫**：記憶體到了上限，只有吃最多的那條指令被結束（結束碼 137），服務、別的對話與它們的指令都照常；不寫的話 systemd 把整個服務停掉。實測（2026-12-24，真的 systemd 257 與 0.180.0、假的模型，上限改成 900 MB，一條指令要 6 GB）：寫與不寫各走一次，就是這兩種結果。
- **兩家放不進同一個上限**：`cm-commands.slice` 屬於使用者自己的 systemd；系統的服務寫同一個名字，得到的是最上層另一個沒有上限的群組。所以各自限，最壞的情形是兩邊同時用滿：
  - 記憶體合計要到 150%，也就是 Linux 先用完，核心這時結束佔最多的那個程式，不管是哪一家的。實測（數字縮小，上層給 1200 MB，兩邊各要 700 MB）：只結束其中一個，另一邊、兩邊接下來的指令與旁邊的程式都照常。若是許多小程式一起佔滿，被結束的也可能是 Claude 或 Codex 自己；只有一家在用時走不到這一步，剩下的 25% 留給它。
  - CPU 用滿，但旁邊的程式照樣分得到：8 顆 CPU 上兩邊各跑 8 個忙碌迴圈時，第三個程式仍有 0.9 顆以上。

## 判斷規則

- `crates/cm-model/src/heavy_command/`：`table.json` 列出程式與子指令（例如 `cargo build`、`npm install`、`pytest`、`make`），`cases.json` 是兩邊共用的測試案例；`is_heavy(行, Syntax)` 支援 POSIX shell 與 PowerShell（反斜線是路徑）。`guard.py` 用同一份表、同樣的讀法，`cm-instance` 的測試確認兩邊對每個案例判斷一致。
- 會看穿的寫法：`cd x && …`、`A=b …`、`sudo`／`env`／`nice`／`timeout` 等前綴、`sh -c '…'`、`npx`／`pnpm exec`／`uv run` 後面的程式、`python -m pytest`、here-document 的內容不算指令。
- `--help`、`--version` 不算。只看指令本身，不看腳本的內容：直接寫 `docker build …` 算，`./build.sh`、`ssh 主機 'docker build …'` 不認得，在 Linux 裡由資源上限兜底，在這台電腦上不排隊。

## 這台電腦

`cm-hostctl` 的 `run` 與 `job_start` 用同一個判斷：耗資源的指令以較低優先順序執行，並且所有帳號合計同時最多 2 個，先到先得（2026-12-05）；開發伺服器與監看程式只降低優先順序、不占名額；加了 `detached: true`、在工作階段結束後繼續的建置同樣排隊、同樣占名額（見 `docs/host-control.md`〈建置排隊與較低優先順序〉）。誰在跑、誰在排看得到：帳號裡用 `build_queue` 工具（別的帳號只顯示排第幾與多久），使用者在協作的「機器與作業」。本機 agent 與使用者自己的終端機不排隊。

## 限制

- 只有 daemon 開的 `claude` 帶 hook 與 prefix：在 Shell 分頁裡自己打 `claude` 開的工作階段不帶，它的編譯照常在 Linux 裡跑，也不受指令上限約束（`cm-commands.slice` 只管經 prefix 執行的指令）。
- `--settings` 給的是檔案路徑時（例如 `claude2 --settings ~/my.json`），hook 併不進去：那個工作階段只有環境變數帶的 prefix（資源上限），沒有 guard 的攔截與提示。
- 組織的 managed settings 設了 `allowManagedHooksOnly`，或任何設定檔設了 `disableAllHooks` 時，`--settings` 帶的 hook 可能不會跑；以前寫在 managed settings 時不受前者影響（依 Claude Code 文件推論，沒有實測）。prefix 照常生效。
- Codex 往還開著的終端機裡輸入的字（官方的 `write_stdin`）不經過 hook：在裡面接著打的編譯擋不到，由它的服務的上限兜底。
- 在這台電腦上跑的指令走這台電腦自己的網路，不經帳號的代理。
- 編譯產物是這台電腦的版本（例如 macOS 的 `node_modules`），切回「在 Linux 裡」後要重新安裝或編譯。
- 端對端（已登入的帳號裡由 Claude Code 實際觸發 `--settings` 帶的 hook 與 prefix）尚未驗證；hook、安裝程式與上限已分別以單元測試與丟棄式 VM 驗證，daemon 帶上的參數與環境變數以 `cm-daemon/tests/real_runtime.rs`（真的帳號執行環境、假的 Linux）驗證。Codex 的那一半用真的 0.180.0 離線走過（假的模型）：擋下、換邊後同一段對話馬上放行、再換回來又擋下，App 的對話與終端機都看過；還沒在登入的帳號裡試過。
