# 開發慣例

本 repo 的所有程式碼都適用，包含子代理寫的部分。

## 總則

- 寧可簡單：只做需求要的東西，不替沒用到的情境預留擴充點；不做通用狀態機框架、ORM。插件系統見 [plugins.md](plugins.md)。
- 一個模組只負責一件事。檔案超過約 400 行就依職責拆開；不要建立 `utils.rs` 這類雜物檔。
- 子代理與任何工具都不得把使用者的 email 或其他個資放進對外請求（包括 User-Agent）。

## Rust

- **工具鏈**：`rust-toolchain.toml` 釘在 1.99.0，edition 2024。`cargo fmt` 格式化；`cargo clippy --all-targets -- -D warnings` 必須零警告。
- **相依套件**：一律在根目錄 `Cargo.toml` 的 `[workspace.dependencies]` 宣告，crate 內寫 `xxx.workspace = true`，需要的 feature 在 crate 內補上。
- **錯誤處理**：
  - 函式庫 crate 用 `thiserror` 定義有意義的錯誤列舉。要保留原始錯誤（`#[source]`／`#[from]`），不得用 `map_err(|_| …)` 丟掉脈絡。
  - `anyhow` 只用在執行檔的最外層。
  - 非測試程式碼不得 `unwrap()`。`expect()` 只用在真正的不變條件，訊息要寫明原因。
- **非同步**：
  - 使用 tokio。async 函式中不做阻塞工作；SQLite 與大量檔案 I/O 改用 `spawn_blocking`。
  - 被取消（drop）時不能留下做一半的狀態。
- **unsafe**：workspace 預設 `unsafe_code = "deny"`。
  - 只有平台 FFI 模組可以加 `#[allow(unsafe_code)]`。
  - 每個 `unsafe` 區塊前都要有 `// SAFETY:` 說明。
- **可見性**：預設 `pub(crate)`，只公開跨 crate 真正需要的 API。
- **命名**：
  - 型別用名詞、函式用動詞，布林值用 `is_`／`has_` 開頭。
  - 不用縮寫，常見的 `id`、`ip`、`fd`、`tcp` 除外。
- **註解**：少量、英文，說明「為什麼」而不是「做什麼」。公開項目在用途不明顯時才寫 doc comment。
- **日誌**：
  - 用 `tracing` 並使用結構化欄位。
  - 不得記錄密碼、token、終端內容、OAuth code，也不得記錄完整 URL 的查詢字串。
- **機密**：用 `secrecy::SecretString` 或 `zeroize::Zeroizing` 包裝，不能經由 `Debug` 輸出內容。
- **時間**：需要計時的測試用 `tokio::time::pause()` 控制時間，不要真的 sleep 等待。

## 測試

- 單元測試放在檔案底部的 `#[cfg(test)] mod tests`；跨模組或對外行為的測試放在 crate 的 `tests/`。
- 測試名稱描述行為，例如 `rejects_name_that_looks_like_a_slot`。
- 測試不得連外網，也不得讀寫真實使用者的資料；暫存資料用 `tempfile`。
- 需要真實硬體、VM 或外網的測試：
  - 標上 `#[ignore]`。
  - 在測試檔開頭寫明執行方式與前置條件。

### 在 Linux 上編譯與測試

- Linux 只用來編譯與測試，不出 Linux 版產品。macOS 與 Windows 的程式碼不為它改變行為，發版前的整套檢查照舊在 macOS 上跑。
- cm-platform 的 Linux 部分：成檔的放在 `crates/cm-platform/src/linux/`；幾行就說完的留在原檔，用 `cfg` 分開。
- 不支援的一律回 `ErrorKind::Unsupported`，不 panic、不假裝成功：鑰匙圈（測試用 `MemoryStore`）、虛擬化（帳號不能執行）、保持喚醒與睡眠通知、資料夾變動通知。
- 新增平台函式時依序選：
  1. Linux 有同樣的辦法（`/proc`、`statvfs`、標準函式庫）就寫一份真的，小而清楚。
  2. 沒有就用 `linux::unsupported` 回錯誤。
- 不要用「不是 Windows」代表 macOS：只有 macOS 有的寫 `target_os = "macos"`，兩邊都能用的才寫 `unix`。
- 只在 macOS 有意義的測試標上 `#[cfg_attr(target_os = "linux", ignore = "macOS only: <一句英文原因>")]`；整個檔案都是，就在檔頭寫 `#![cfg(target_os = "macos")]` 與原因。「在 Linux 上沒過」不是原因。

## 安全

- 所有外部輸入都要驗證並設上限，包括 IPC、檔案、網路與 guest 輸出。
- 預設拒絕（fail-closed）：狀態不明時一律拒絕存取或連線。
- 路徑先正規化再比對；寫入時防範 symlink 與路徑穿越。
- 使用者的家目錄一律用 `cm_platform::user_home_dir()`（使用者資料庫，`getpwuid_r`），不讀 `$HOME`；CLI 與 App 經 `cm_client` 的同名 re-export。行程內的測試用 `Options` 等既有參數指定家目錄；另外啟動程式的測試設 `CM_USER_HOME`（安裝好的 App 忽略）。

### 開發用環境變數（`CM_*`）

- Mac 上的程式一律經 `cm_platform::env_override(EnvOverride::…)` 讀取（CLI 與 App 用 `cm_client` 的 re-export），不直接 `std::env::var("CM_…")`。`crates/cm-platform/tests/env_reads.rs` 會掃描各 crate 的 `src/`，抓出繞過它的讀取。
- 程式檔（以核心記錄的路徑為準，所以 `claudeN` 連結算是 App 裡的 `cm`）位在 `*.app/Contents/MacOS/` 時，視為安裝好的 App：改變信任的變數一律忽略，daemon 啟動時在 log 記一次警告（只記變數名稱）。不在 App bundle 裡的程式（`target/` 的建置、帶 `CM_HOME` 的 release 端對端測試）照常採用。

  | 變數 | 作用 | 類別 |
  |---|---|---|
  | `CM_LOG` | log 等級 | 無害：一律採用 |
  | `CM_DEBUG` | CLI 顯示錯誤碼等除錯細節 | 無害：一律採用 |
  | `CM_WINDOWS_BOOT_DIAGNOSTICS` | Windows 上 QEMU 主控台的開機診斷（有上限） | 無害：一律採用 |
  | `CM_PROFILE` | dev／prod（資料位置、鑰匙圈服務名稱、開發功能）；忽略時依建置決定，release 為 prod | 改變信任 |
  | `CM_HOME` | 資料根目錄 | 改變信任 |
  | `CM_USER_HOME` | 使用者的家目錄（預設取自使用者資料庫）；給另外啟動 `cm` 等程式的測試指向暫存的家目錄 | 改變信任 |
  | `CM_DAEMON_BIN` | 用戶端自動啟動的 daemon 程式 | 改變信任 |
  | `CM_VMHELPER` | VM helper 程式 | 改變信任 |
  | `CM_PROXY_CORE` | SOCKS5 以外的代理、以及經前置節點的 SOCKS5 所用的代理引擎程式 | 改變信任 |
  | `CM_SECRETS` | 代理帳密存放處（`memory`） | 改變信任 |
  | `CM_RUNTIME` | 帳號執行環境（`fake`、`none`） | 改變信任 |
  | `CM_SELF_TEST` | 桌面殼的自我測試 | 改變信任 |
  | `CM_DESKTOP_DEV_SOCKET` | 桌面版不經 daemon，改連這個 Unix socket，當成與 Linux 顯示程式之間的原始位元組串流（給 `e2e desktop-serve`；鑰匙圈那一行由它自己寫；Windows 不支援） | 改變信任 |
  | `CM_DESKTOP_SHARED_FRAMES` | `0`、`off`、`false` 或 `no`：Windows 桌面版的大畫面不走 WebView2 共享記憶體、照舊經 Tauri 的傳遞（同一版本開／關對比；`docs/claude-desktop.md`） | 無害：一律採用 |
  | `CM_DESKTOP_SHARED_FRAMES_FAULT` | 只在除錯版，或以 `--features cm-desktop/shared-frames-fault` 建的測試版：讓每次共享記憶體傳遞都失敗，驗證補發。不經 `EnvOverride`，發行版沒有這段程式 | 僅測試版 |
  | `CM_NATIVE_FIRST_FRAME_DIAGNOSTIC` | 僅測試程式使用的原生視窗尺寸診斷 | 改變信任 |
  | `CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS` | 僅測試程式使用的原生首幀診斷記錄 | 改變信任 |
  | `CM_SERVER_URL` | 改連另一台帳號伺服器（例如本機的） | 改變信任 |
  | `CM_SERVER_KEYS` | 帳號伺服器簽章用的額外公鑰檔 | 改變信任 |
  | `CM_STORE_KEYS` | 插件商店簽署套件用的額外公鑰檔（`docs/app-store.md`） | 改變信任 |
  | `CM_REMOTE_DAEMON` | 資料夾裡的 socket 通往另一台電腦上的 daemon：用戶端只連線，不自動啟動。外接視窗的程式不用它，改用程序內一次性的開關 `cm_platform::enter_linked_window()`（`docs/desktop.md`〈外接視窗〉） | 改變信任 |
  | `CM_FAKE_CHATS` | 模擬執行環境的 daemon 播放對話腳本的資料夾。只在以 `fake` 功能建置的版本 | 改變信任 |
  | `CM_FAKE_PRESENCE` | `confirm`：dev profile 把開啟開發者模式時的系統驗證當成已通過，讓需要它的測試不必有人在電腦前。只在以 `fake` 功能建置的版本；給使用者的版本絕不設定 | 改變信任 |

- 不是設定、不經上述 helper 的：`CM_OSC_TOKEN`、`CM_RENDEZVOUS`、`CM_MONITOR_WRITER`（Linux 裡的變數；最後一個由 `cm` 外掛在工作階段內設定，讓同一個行程裡只有一份外掛寫監控紀錄，見 `docs/monitoring-usage.md`）、`CM_ASSET_END_OF_FILE`（heredoc 分隔字串）、`CM_SIGN_IDENTITY`（只給 `justfile` 簽章用）、`CM_RELEASE_*`／`CM_WINDOWS_*`（只給 `release.sh`，見 `docs/release.md`）、`CM_PUBLIC_REPO`／`CM_EXPORT_TEST_*`（只給 `scripts/release/export-public.sh`，同上），以及編譯時讀的 `CM_BUILD_SERVER_URL`／`CM_BUILD_SERVER_KEYS`／`CM_BUILD_RELEASE_KEYS`／`CM_BUILD_STORE_KEYS`（`option_env!`，見 `docs/membership.md`、`docs/release.md`、`docs/app-store.md`）。
- 新增 `CM_*` 變數時加進 `EnvOverride` 並決定類別；拿不準就算改變信任。

### 啟動子程序

- macOS 沒有 `SOCK_CLOEXEC`、`pipe2`、`MSG_CMSG_CLOEXEC`：新的 socket、pipe、accept 進來的連線與 SCM_RIGHTS 收到的 fd，在設上 close-on-exec 之前都可以被繼承，而 Rust 的 `Command` 不設 `POSIX_SPAWN_CLOEXEC_DEFAULT`。
- 所以 daemon 程序裡（以及連結進 daemon 的 crate）每個子程序都經 `cm_platform::spawn_child`（tokio）、`spawn_std_child` 或 `std_child_output` 啟動：子程序在 exec 前把 3 以上的 fd 全部設成 close-on-exec，只留下標準輸入輸出。
- 需要多傳 fd 的程式改用 `posix_spawn`＋`POSIX_SPAWN_CLOEXEC_DEFAULT`＋明確的 fd 對應（cm-platform 的 `spawn_detached`），並以 `#[allow(clippy::disallowed_methods)]` 加註原因。
- 連結進 daemon 的 crate（cm-daemon、cm-platform、cm-vm、cm-instance、cm-guest、cm-netstack、cm-gitguard、cm-ssh）各有自己的 `clippy.toml`：根目錄 `clippy.toml` 的內容，加上禁止 `std`／`tokio` 的 `Command::spawn`／`output`／`status`、`libc::fork`、`libc::posix_spawn[p]`。clippy 只讀最近的一份設定，**修改根目錄的 `clippy.toml` 時要一併複製到這些檔案**。
- 測試與 examples：crate 依賴 cm-platform 時同樣用上述函式；否則在測試模組或 example 加 `#[allow(clippy::disallowed_methods)]` 並註明原因。

## 多代理協作

- 只修改自己負責的路徑。以下根目錄共用檔一律唯讀：
  - `Cargo.toml`、`Cargo.lock`、`justfile`、`rust-toolchain.toml`
  - `docs/architecture.md`、`docs/conventions.md`
- 需要 workspace 沒有的相依時：
  - 暫時寫在自己 crate 的 `Cargo.toml`，並附上明確版本。
  - 在回報中列出，由主代理統一移入 workspace。
- 執行 cargo 的規則：
  - 只針對自己的 crate 執行 `cargo fmt -p`、`cargo clippy -p`、`cargo test -p`。
  - 設定自己專用的 `CARGO_TARGET_DIR`，避免和其他代理搶鎖。
- 修改 `Cargo.toml` 後，立刻跑 `cargo metadata --no-deps -q > /dev/null` 確認仍能解析，避免整個 workspace 無法載入。
- `Cargo.lock` 若因同時寫入而解析失敗，重跑指令即可，不要刪除它。
- 不做 git commit。

## 前端（M0 之後）

- TypeScript strict；用 Biome 格式化與 lint。
- 檔名慣例：元件 `PascalCase.tsx`、hook `useX.ts`、CSS Modules `X.module.css`；匯入路徑用 `@/`。
- 介面文字一律走 i18n，不得寫死字串。
