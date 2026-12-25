<p align="center">
  <a href="README.md">简体中文</a> · <b>繁體中文</b> · <a href="README.en.md">English</a> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://cmc.moe/zh-hant/"><img src="docs/images/brand/app-icon.png" width="152" height="152" alt="Claude Manager 圖示"></a>
</p>

<h1 align="center">Claude Manager</h1>

<p align="center">
  <b>讓 Claude 無界觸達，真正服務全人類。</b><br>
  我們不破壞 Claude 分毫，只助你從容恪守使用者協議。
</p>

<p align="center">
  Claude Manager 讓一台 Mac 或 Windows 電腦同時使用多個 AI 程式設計帳號。每個帳號在自己的 Linux 沙箱裡執行，有自己的網路出口、自己的瀏覽器，只看得到你分享給它的資料夾；裡面可以執行 Claude Code、OpenAI Codex，或兩個都有。你可以在 App 裡和它們對話，也可以在任何終端機輸入 <code>claude1</code> 或 <code>codex1</code>，以那個帳號開始工作。
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/zoefix/claude-manager?label=release&color=0A84FF"></a>
  <a href="https://github.com/zoefix/claude-manager/releases"><img alt="下載次數" src="https://img.shields.io/github/downloads/zoefix/claude-manager/total?color=0A84FF"></a>
  <a href="LICENSE"><img alt="授權：Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-0A84FF"></a>
  <img alt="平台：macOS 與 Windows" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555">
  <a href="https://t.me/claude_manager_group"><img alt="Telegram 群組" src="https://img.shields.io/badge/Telegram-claude__manager__group-26A5E4?logo=telegram&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><b>下載</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/zh-hant/docs/"><b>使用說明</b></a>
  &nbsp;·&nbsp;
  <a href="#社群"><b>社群</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/zh-hant/"><b>官網</b></a>
</p>

<br>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/chat-dark-zh-hant.png">
    <img src="docs/images/readme/chat-light-zh-hant.png" width="100%" alt="Claude Manager：在 App 裡和一個帳號的 Claude Code 對話">
  </picture>
</p>

> Claude Manager 是獨立的專案，與 Anthropic、OpenAI 都沒有關係，也未經它們認可。帳號裡執行的是未經修改的 Claude Code 與 OpenAI Codex，由帳號在自己的沙箱裡分別向 Anthropic 與 OpenAI 安裝，並由你用自己的 Claude 或 ChatGPT 帳號登入。

## 功能

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/accounts-dark-zh-hant.png">
        <img src="docs/images/readme/accounts-light-zh-hant.png" width="100%" alt="帳號總覽">
      </picture>
      <p><b>帳號與沙箱</b><br>每個帳號在自己的 Linux 虛擬機器裡執行，裡面可以有 Claude Code、OpenAI Codex，或兩個都有。檔案、設定與登入狀態彼此分開。所有帳號在同一個清單裡啟動、停止與管理。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/network-dark-zh-hant.png">
        <img src="docs/images/readme/network-light-zh-hant.png" width="100%" alt="代理伺服器">
      </picture>
      <p><b>網路出口</b><br>每個帳號只經過你指定的代理伺服器上網，DNS 查詢也一樣。SOCKS5 直接連線；HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2 與 WireGuard 經由內附的 Xray-core。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/folders-dark-zh-hant.png">
        <img src="docs/images/readme/folders-light-zh-hant.png" width="100%" alt="共用資料夾">
      </picture>
      <p><b>共用資料夾</b><br>決定每個資料夾給哪些帳號、能不能修改，其他的沙箱都看不到。在 Mac 上，共用的資料夾在沙箱裡的路徑和這台電腦完全一樣。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/terminal-dark-zh-hant.png">
        <img src="docs/images/readme/terminal-light-zh-hant.png" width="100%" alt="帳號的終端機裡執行的 Claude Code">
      </picture>
      <p><b>終端機指令</b><br><code>claude1</code>、<code>codex1</code> 在目前的資料夾開啟對應帳號的 Claude Code 或 Codex；<code>cm</code> 用來管理帳號、資料夾與代理伺服器。</p>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top"><b>對話</b><br>在 App 裡和每個帳號的 Claude Code、OpenAI Codex 對話。工具的進度、檔案的變更與權限詢問都看得清楚，需要時可以一鍵到終端機裡接著用。</td>
    <td width="50%" valign="top"><b>帳號瀏覽器</b><br>每個帳號的 Linux 裡都有自己的 Google Chrome，Cookie、登入與歷史紀錄分開保存，連線只經過帳號的網路出口。</td>
  </tr>
  <tr>
    <td valign="top"><b>桌面版</b><br>一鍵在帳號的沙箱裡安裝 Anthropic 的 Linux 版 Claude Desktop，每個視窗都是這台電腦上的原生視窗。</td>
    <td valign="top"><b>MCP 伺服器</b><br>這台電腦與各帳號沙箱裡設定的 MCP 伺服器全部列在同一頁，逐一決定哪些帳號可以使用。</td>
  </tr>
  <tr>
    <td valign="top"><b>控制這台電腦</b><br>帳號裡的程式助手可以在這台電腦上執行指令、截圖、讀取介面、點擊與輸入，適合開發與測試 Mac 和 Windows 軟體。隨時一鍵全部停止。</td>
    <td valign="top"><b>SSH 伺服器</b><br>登記一次伺服器並授權給帳號，密碼和私鑰只留在這台電腦的鑰匙圈。</td>
  </tr>
  <tr>
    <td valign="top"><b>協作</b><br>你只和駕駛員說話，它馬上回。成員是一張張職責卡：帳號，或這台電腦上的 Codex、Claude Code、Gemini，各有自己的模型與推理強度，帳號還能選 CLI 或桌面版。駕駛員指定誰做什麼，成員各在自己的分支完成，由駕駛員合併到你的分支，從不推送。每個任務的對話都能在旁邊打開，隨時全部暫停或繼續。</td>
    <td valign="top"><b>同步對話</b><br>共用資料夾裡和 Claude 的對話只有一份，任何帳號和這台電腦上的 Claude Code 都能接著聊。</td>
  </tr>
  <tr>
    <td valign="top"><b>分享連結、備份與搬移</b><br>把帳號裡做的頁面發布成連結；把設定存成加密備份，或把帳號搬到另一台電腦。</td>
    <td valign="top"><b>更新</b><br>新版本來自這個儲存庫的 GitHub Releases，簽章驗證無誤才會安裝。</td>
  </tr>
  <tr>
    <td colspan="2" valign="top"><b>手機遙控</b><br>用手機上的 Agent Manager 查看與操作這台電腦上的對話，全程端對端加密。Android 從官網的<a href="https://cmc.moe/zh-hant/download/">下載頁</a>安裝，iPhone 從同一頁的 TestFlight 連結安裝。</td>
  </tr>
</table>

## 下載

從 [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest) 下載最新版本：

<table>
  <tr>
    <th width="50%">macOS · Apple 晶片</th>
    <th width="50%">Windows · x64</th>
  </tr>
  <tr>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;版本&gt;-macos-arm64.zip</code></a></p>
      <p>解壓縮後把 Claude Manager 移到「應用程式」資料夾，開啟就能使用。第一次開啟時，系統會問要不要打開這個從網路下載的 App，點「打開」即可（<a href="https://cmc.moe/zh-hant/docs/start/install-mac/">步驟</a>）。</p>
    </td>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;版本&gt;-windows-x64-setup.exe</code></a></p>
      <p>安裝程式還沒有程式碼簽章，SmartScreen 可能會擋下它，點「其他資訊 › 仍要執行」即可（<a href="https://cmc.moe/zh-hant/docs/start/install-windows/">步驟</a>）。</p>
    </td>
  </tr>
</table>

每個版本都在 `SHA256SUMS` 列出各檔案的 SHA-256。之後 App 會自行更新。每個版本還附有 App 所附 QEMU 的完整原始碼（`Claude-Manager-<版本>-qemu-source.tar.xz`）與第三方授權全文（`THIRD-PARTY-LICENSES.txt`）。

## 社群

有問題、想分享用法，或想第一時間知道新版本，歡迎加入群組。

<table align="center">
  <tr>
    <th width="33%">Telegram 群組</th>
    <th width="33%">QQ 群</th>
    <th width="33%">微信群</th>
  </tr>
  <tr>
    <td align="center">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="160" alt="Telegram 群組的 QR 碼"></a>
    </td>
    <td align="center">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="160" alt="QQ 群的 QR 碼"></a>
    </td>
    <td align="center">
      <p>群 QR 碼每週更新，請到 cmc.moe 的社群頁面掃描最新的。</p>
      <a href="https://cmc.moe/zh-hant/community/#wechat"><img src="https://img.shields.io/badge/%E5%BE%AE%E4%BF%A1%E7%BE%A4-%E6%8E%83%E6%8F%8F%20QR%20%E7%A2%BC-07C160?style=for-the-badge&logo=wechat&logoColor=white" alt="到 cmc.moe 掃描微信群的 QR 碼"></a>
    </td>
  </tr>
  <tr>
    <td align="center"><a href="https://t.me/claude_manager_group">@claude_manager_group</a></td>
    <td align="center"><a href="https://qm.qq.com/q/jXX6M6zBu2">群號 1138315552</a></td>
    <td align="center"><a href="https://cmc.moe/zh-hant/community/#wechat">cmc.moe 社群頁面</a></td>
  </tr>
</table>

## 系統需求

| | Mac | Windows |
|---|---|---|
| 處理器 | Apple 晶片（M1 或更新） | 64 位元 Intel 或 AMD，並開啟硬體虛擬化（Intel VT-x 或 AMD-V） |
| 系統 | macOS 26 或更新版本 | Windows 10 21H2（組建 19044，包括 LTSC 2021）或更新版本，或 Windows 11 |
| 其他 | 從「應用程式」資料夾開啟 | 安裝需要系統管理員權限；安裝程式會開啟 Windows Hypervisor Platform |

不支援 Intel 處理器的 Mac 與 Arm 處理器的 Windows 電腦。每個執行中的帳號都會使用記憶體與磁碟空間：預設 4 個 CPU 核心、4 GB 記憶體上限與 32 GB 磁碟，記憶體與磁碟都是用多少佔多少。存放帳號的磁碟建議至少保留 30 GB 可用空間。詳見[系統需求](https://cmc.moe/zh-hant/docs/start/requirements/)。

另外需要：

- **每個帳號需要一個 Claude 帳號，或用來登入 Codex 的 ChatGPT 帳號。** Claude Manager 執行 Claude Code 與 OpenAI Codex，並不取代它們。沙箱會向 Anthropic 與 OpenAI 安裝它們，你在那裡登入自己的帳號。
- **Claude Manager 登入。** 用寄到 email 的驗證碼登入，或經由 `cmc.moe` 以 GitHub、Google 或 Passkey 登入。這個帳號服務另外營運，不屬於這個儲存庫。
- **代理伺服器**：每個帳號都需要一個，多個帳號可以共用。
- **網路連線**：登入、下載 Linux 基底映像與取得更新時都需要。

> **為什麼沒有 Linux 版？** 能在 Linux 上自在折騰的人，早就有本事自己搭好沙箱、代理和隔離環境——Claude Manager 替大家做的這些事，對你來說大概只是一個下午的工夫。所以我們把力氣留給 Mac 和 Windows 上不想碰這些細節的人。原始碼都在 GitHub 上，Linux 高手們請自由取用。

## 從原始碼建置

正式版在 Apple 晶片的 Mac 上建置，Windows 版也在這台 Mac 上交叉編譯。只想看看介面的話，`cd apps/desktop && pnpm install && pnpm dev` 就能在瀏覽器裡開啟，不需要帳號伺服器。

<details>
<summary><b>需要的工具、常用指令與注意事項</b></summary>

<br>

需要：

- Xcode 命令列工具。
- 透過 [rustup](https://rustup.rs) 安裝的 Rust。`rust-toolchain.toml` 會選定工具鏈（Rust 1.99.0，含 rustfmt 與 clippy）。
- Node.js 22.22.2 或更新版本與 pnpm 11.20.0，即 `apps/desktop/package.json` 指定的版本（`corepack enable` 會依它選用 pnpm 的版本）。
- [just](https://github.com/casey/just)。
- [Zig](https://ziglang.org) 與 [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)，用來建置在每個帳號 Linux 裡執行的程式。
- Go，用來建置 Xray-core（只有打包時需要）。`scripts/xray/build.py` 會再下載它鎖定的 Go 版本。

| 指令 | 做什麼 |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | 只有介面，在瀏覽器開 <http://localhost:1420>，背景服務由內建的模擬環境代替。不執行任何真的東西，也不需要帳號伺服器。 |
| `just dev` | 開發模式的桌面 App，背景服務使用模擬的執行環境。第一次執行會從原始碼建置 QEMU，約需數分鐘。 |
| `just check` | 整個 workspace 的 rustfmt 與 clippy。 |
| `just test` | Rust 測試。 |
| `cd apps/desktop && pnpm check` | 介面的 lint、型別檢查與測試。 |
| `just bundle` | 在 `target/release/bundle/macos/` 建置 `Claude Manager.app`。 |
| `just bundle-production` | 同上，但連到正式的帳號服務 `cmc.moe`。 |

注意事項：

- `just dev` 與 `just bundle` 使用本機的開發用帳號伺服器 `http://127.0.0.1:58080`，它不屬於這個儲存庫。要用 `cmc.moe` 登入，請用 `just bundle-production`；建置時只放進它的公鑰。
- Windows 版以 `cargo xwin` 建置、由 `scripts/windows/package.py` 打包，見 [`docs/windows/BUILD.md`](docs/windows/BUILD.md)。安裝程式裡的執行環境檔案清單以一把金鑰簽章，它的公鑰內建在 Windows 的執行環境服務裡，所以自己建置 Windows 版需要自己的金鑰對。
- 正式版以只有維護者持有的金鑰簽章：macOS 的程式碼簽章憑證、Windows 執行環境的金鑰，以及簽署更新與 Linux 映像清單的離線發行金鑰。自己建置的版本以 ad hoc 簽章（或用 `CM_SIGN_IDENTITY` 指定的身分），除非建置時設定 `CM_BUILD_UPDATE_REPO=<owner>/<repo>`，否則不檢查更新；設定時還要以 `CM_BUILD_RELEASE_KEYS` 指定自己的發行金鑰。

</details>

## 架構

背景服務 `cm-daemon` 擁有所有狀態：設定、帳號、帳號的虛擬機器、網路與瀏覽器。桌面 App 與 `cm` 指令都是它的客戶端。每個帳號的 Linux 在 QEMU 裡執行（macOS 用 Hypervisor.framework，Windows 用 Windows Hypervisor Platform），使用者態的網路閘道只讓它的流量經由帳號的代理伺服器出去。

<details>
<summary><b>程式碼結構</b></summary>

<br>

| 路徑 | 內容 |
|---|---|
| `apps/desktop` | 桌面 App：React 介面（`src/`）與 Tauri 殼（`src-tauri/`，crate `cm-desktop`）；`guest/claude-gui` 是把工作階段接到 App 對話畫面的 Claude Code 外掛，`guest/codex` 是連接 Codex 常駐服務的中繼程式。 |
| `crates/cm-daemon` | 背景服務。 |
| `crates/cm-cli` | `cm` 命令列工具，以及 `claudeN`、`codexN` 指令。 |
| `crates/cm-client` | 背景服務本機連線的客戶端：必要時啟動服務、呼叫、事件、串流。 |
| `crates/cm-proto` | 背景服務與客戶端之間的協定：訊框、方法、事件、錯誤碼、TypeScript 型別。 |
| `crates/cm-model` | 領域型別與驗證，不做 I/O。 |
| `crates/cm-store` | 存放設定的 SQLite。 |
| `crates/cm-platform` | 路徑、行程輔助、系統鑰匙圈與其他作業系統整合。 |
| `crates/cm-instance` | 執行單一帳號：虛擬機器、網路閘道、存取 Linux 與生命週期。 |
| `crates/cm-vm` | Hypervisor 介面、基底映像、磁碟、cloud-init seed 與 QEMU 後端。 |
| `crates/cm-vmhelper` | macOS 上替每個帳號在沙箱裡啟動 QEMU 的輔助程式與它的協定。 |
| `crates/cm-virtiofs` | macOS 上提供共用資料夾的 virtio-fs 裝置。 |
| `crates/cm-runtime-service` | Windows 上啟動 QEMU 的服務，含本機協定與發行版驗證。 |
| `crates/cm-netstack` | 使用者態網路閘道，只讓 Linux 的流量經由帳號的代理出去。 |
| `crates/cm-proxy-link` | 讀取代理分享連結、WireGuard 設定檔與 Xray 設定。 |
| `crates/cm-guest-bridge` | 經 virtio-serial 通往每個帳號 Linux 的管理通道，以及 Windows 的共用資料夾。 |
| `crates/cm-guest` | 每個帳號 Linux 裡的 SSH 工作階段、登入連結處理與掛載規劃。 |
| `crates/cm-ssh` | 連到你在 App 裡登記的 SSH 伺服器的用戶端。 |
| `crates/cm-gitguard` | 保護共用資料夾裡的 git 儲存庫，不讓沙箱埋入的設定或 hook 在這台電腦上執行。 |
| `crates/cm-hostctl` | 讓帳號裡的程式助手控制這台電腦的內建 MCP 伺服器。 |
| `crates/cm-conversations` | 帳號的對話如何經由對話庫共用。 |
| `crates/cm-chat`、`cm-chat-proto`、`cm-chat-screen` | 背景服務的對話引擎、它和 App 與手機之間的約定，以及它的終端機畫面讀取。 |
| `crates/cm-desktop-display`、`cm-desktop-wire` | 把 Claude Desktop 的 Linux 視窗顯示在這台電腦上的顯示伺服器，以及它的傳輸格式。 |
| `crates/cm-remote` | 這台電腦與手機 App 之間的配對與端對端加密。 |
| `scripts/` | QEMU、Xray-core、韌體與 Linux 套件的建置、發行腳本，以及更換 Codex 版本的腳本。 |
| `vendor/russh` | 修改過的 russh SSH 函式庫（見 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)）。 |

</details>

設計文件在 [`docs/`](docs/)，以繁體中文撰寫，建議從 [`docs/architecture.md`](docs/architecture.md) 開始看。

## 隱私

- **留在你的電腦上**：每個帳號的沙箱、檔案、對話與瀏覽器資料都留在你的電腦上，密碼與金鑰存在 macOS 的鑰匙圈或 Windows 認證管理員。
- **登入時送出的資料**：背景服務會和 Claude Manager 帳號服務 `cmc.moe` 連線，讓你登入並維持登入：送出你的 email 與驗證碼、你設定的名稱與頭像、這台電腦的隨機 ID、App 版本、平台與介面語言，以及每個帳號的 ID 與名稱。
- **只在你使用時**：你送出的回報、帳號裡發布成分享連結的頁面，以及手機遙控的訊息（端對端加密），只有在你使用這些功能時才會經過它。
- **受監控的席位**：如果帳號裡的 Claude 登入的是帳號服務登記要監控的 Claude 席位（例如提供者給的 Team 席位），App 也會回報那個席位的狀態與用量，絕不回報對話或檔案，並在 App 裡顯示提示（[`docs/monitoring.md`](docs/monitoring.md)）。
- **從不送出**：你的對話、提示、檔案與程式碼從不送到帳號服務；每個帳號經由自己的代理伺服器連到 Anthropic 與 OpenAI。
- **來自 GitHub**：更新與 Linux 基底映像。

詳見[隱私與資料](https://cmc.moe/zh-hant/docs/help/privacy/)。

## 安全性

請私下回報安全漏洞，見 [SECURITY.md](SECURITY.md)。

## 商標

Claude Manager 是獨立的專案，與 Anthropic、OpenAI 都沒有關係，也未受它們贊助或認可。Claude 與 Claude Code 是 Anthropic, PBC 的商標；OpenAI、ChatGPT 與 Codex 是 OpenAI 的商標。App 裡出現的其他產品名稱與標誌屬於各自的擁有者。

## 授權

Claude Manager 以 [Apache License 2.0](LICENSE) 授權，另見 [NOTICE](NOTICE)。第三方元件保有各自的授權，見 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。GitHub 上的每個發行版另附 App 所含 QEMU、Rust crate 與 npm 套件的授權全文（`THIRD-PARTY-LICENSES.txt`，App 的「設定 › 關於與診斷」也能開啟），以及 App 所附 QEMU 的完整原始碼。
