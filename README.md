<p align="center">
  <b>简体中文</b> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.en.md">English</a> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://cmc.moe/zh-hans/"><img src="docs/images/brand/app-icon.png" width="152" height="152" alt="Claude Manager 图标"></a>
</p>

<h1 align="center">Claude Manager</h1>

<p align="center">
  <b>让 Claude 无界触达，真正服务全人类。</b><br>
  我们不破坏 Claude 分毫，只助你从容恪守用户协议。
</p>

<p align="center">
  Claude Manager 让一台 Mac 或 Windows 电脑同时使用多个 AI 编程账号。每个账号在自己的 Linux 沙箱里运行，有自己的网络出口、自己的浏览器，只看得到你共享给它的文件夹；里面可以运行 Claude Code、OpenAI Codex，或者两个都有。你可以在应用里和它们对话，也可以在任何终端输入 <code>claude1</code> 或 <code>codex1</code>，以那个账号开始工作。
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/zoefix/claude-manager?label=release&color=0A84FF"></a>
  <a href="https://github.com/zoefix/claude-manager/releases"><img alt="下载次数" src="https://img.shields.io/github/downloads/zoefix/claude-manager/total?color=0A84FF"></a>
  <a href="LICENSE"><img alt="许可证：Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-0A84FF"></a>
  <img alt="平台：macOS 和 Windows" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555">
  <a href="https://t.me/claude_manager_group"><img alt="Telegram 群组" src="https://img.shields.io/badge/Telegram-claude__manager__group-26A5E4?logo=telegram&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><b>下载</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/zh-hans/docs/"><b>使用文档</b></a>
  &nbsp;·&nbsp;
  <a href="#社区"><b>社区</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/zh-hans/"><b>官网</b></a>
</p>

<br>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/chat-dark-zh-hans.png">
    <img src="docs/images/readme/chat-light-zh-hans.png" width="100%" alt="Claude Manager：在应用里和一个账号的 Claude Code 对话">
  </picture>
</p>

> Claude Manager 是独立的项目，与 Anthropic、OpenAI 都没有关联，也未经它们认可。账号里运行的是未经修改的 Claude Code 和 OpenAI Codex，由账号在自己的沙箱里分别从 Anthropic 和 OpenAI 安装，并由你用自己的 Claude 或 ChatGPT 账号登录。

## 功能

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/accounts-dark-zh-hans.png">
        <img src="docs/images/readme/accounts-light-zh-hans.png" width="100%" alt="账号总览">
      </picture>
      <p><b>账号与沙箱</b><br>每个账号在自己的 Linux 虚拟机里运行，里面可以有 Claude Code、OpenAI Codex，或者两个都有。文件、设置和登录状态彼此分开。所有账号在同一个列表里启动、停止和管理。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/network-dark-zh-hans.png">
        <img src="docs/images/readme/network-light-zh-hans.png" width="100%" alt="代理服务器">
      </picture>
      <p><b>网络出口</b><br>每个账号只经过你指定的代理服务器上网，DNS 查询也一样。SOCKS5 直接连接；HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2 和 WireGuard 经由内置的 Xray-core。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/folders-dark-zh-hans.png">
        <img src="docs/images/readme/folders-light-zh-hans.png" width="100%" alt="共享文件夹">
      </picture>
      <p><b>共享文件夹</b><br>决定每个文件夹给哪些账号、能不能修改，其他的沙箱都看不到。在 Mac 上，共享文件夹在沙箱里的路径和这台电脑完全一样。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/terminal-dark-zh-hans.png">
        <img src="docs/images/readme/terminal-light-zh-hans.png" width="100%" alt="账号的终端里运行的 Claude Code">
      </picture>
      <p><b>终端命令</b><br><code>claude1</code>、<code>codex1</code> 在当前文件夹打开对应账号的 Claude Code 或 Codex；<code>cm</code> 用来管理账号、文件夹和代理服务器。</p>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top"><b>对话</b><br>在应用里和每个账号的 Claude Code、OpenAI Codex 对话。工具的进度、文件的更改和权限请求都看得清楚，需要时可以一键到终端里接着用。</td>
    <td width="50%" valign="top"><b>账号浏览器</b><br>每个账号的 Linux 里都有自己的 Google Chrome，Cookie、登录信息和历史记录分开保存，连接只经过账号的网络出口。</td>
  </tr>
  <tr>
    <td valign="top"><b>桌面版</b><br>一键在账号的沙箱里安装 Anthropic 的 Linux 版 Claude Desktop，每个窗口都是这台电脑上的原生窗口。</td>
    <td valign="top"><b>MCP 服务器</b><br>这台电脑和各账号沙箱里配置的 MCP 服务器全部列在同一页，逐一决定哪些账号可以使用。</td>
  </tr>
  <tr>
    <td valign="top"><b>控制这台电脑</b><br>账号里的编程助手可以在这台电脑上运行命令、截图、读取界面、点击和输入，适合开发和测试 Mac 与 Windows 软件。随时一键全部停止。</td>
    <td valign="top"><b>SSH 服务器</b><br>登记一次服务器并授权给账号，密码和私钥只留在这台电脑的钥匙串里。</td>
  </tr>
  <tr>
    <td valign="top"><b>协作</b><br>你只和驾驶员说话，它马上回。成员是一张张职责卡：账号，或这台电脑上的 Codex、Claude Code、Gemini，各有自己的模型和推理强度，账号还能选 CLI 或桌面版。驾驶员指定谁做什么，成员各在自己的分支完成，由驾驶员合并到你的分支，从不推送。每个任务的对话都能在旁边打开，随时全部暂停或继续。</td>
    <td valign="top"><b>同步对话</b><br>共享文件夹里和 Claude 的对话只有一份，任何账号和这台电脑上的 Claude Code 都能接着聊。</td>
  </tr>
  <tr>
    <td valign="top"><b>分享链接、备份与迁移</b><br>把账号里做的页面发布成链接；把设置存成加密备份，或把账号迁移到另一台电脑。</td>
    <td valign="top"><b>更新</b><br>新版本来自本仓库的 GitHub Releases，签名验证无误才会安装。</td>
  </tr>
  <tr>
    <td colspan="2" valign="top"><b>手机遥控</b><br>用手机上的 Agent Manager 查看和操作这台电脑上的对话，全程端到端加密。Android 从官网的<a href="https://cmc.moe/zh-hans/download/">下载页</a>安装，iPhone 从同一页的 TestFlight 链接安装。</td>
  </tr>
</table>

## 下载

从 [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest) 下载最新版本：

<table>
  <tr>
    <th width="50%">macOS · Apple 芯片</th>
    <th width="50%">Windows · x64</th>
  </tr>
  <tr>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;版本&gt;-macos-arm64.zip</code></a></p>
      <p>解压后把 Claude Manager 移到“应用程序”文件夹，打开就能用。第一次打开时，系统会问要不要打开这个从网络下载的应用，点击“打开”即可（<a href="https://cmc.moe/zh-hans/docs/start/install-mac/">步骤</a>）。</p>
    </td>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;版本&gt;-windows-x64-setup.exe</code></a></p>
      <p>安装程序还没有代码签名，SmartScreen 可能会拦下它，点击“更多信息 › 仍要运行”即可（<a href="https://cmc.moe/zh-hans/docs/start/install-windows/">步骤</a>）。</p>
    </td>
  </tr>
</table>

每个版本都在 `SHA256SUMS` 里列出各文件的 SHA-256。之后应用会自行更新。每个版本还附有应用所附 QEMU 的完整源代码（`Claude-Manager-<版本>-qemu-source.tar.xz`）和第三方许可证全文（`THIRD-PARTY-LICENSES.txt`）。

## 社区

有问题、想分享用法，或想第一时间知道新版本，欢迎加入群组。

<table align="center">
  <tr>
    <th width="33%">微信群</th>
    <th width="33%">QQ 群</th>
    <th width="33%">Telegram 群组</th>
  </tr>
  <tr>
    <td align="center">
      <p>群二维码每周更新，请到 cmc.moe 的社区页面扫描最新的。</p>
      <a href="https://cmc.moe/zh-hans/community/#wechat"><img src="https://img.shields.io/badge/%E5%BE%AE%E4%BF%A1%E7%BE%A4-%E6%89%AB%E6%8F%8F%E4%BA%8C%E7%BB%B4%E7%A0%81-07C160?style=for-the-badge&logo=wechat&logoColor=white" alt="到 cmc.moe 扫描微信群二维码"></a>
    </td>
    <td align="center">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="160" alt="QQ 群的二维码"></a>
    </td>
    <td align="center">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="160" alt="Telegram 群组的二维码"></a>
    </td>
  </tr>
  <tr>
    <td align="center"><a href="https://cmc.moe/zh-hans/community/#wechat">cmc.moe 社区页面</a></td>
    <td align="center"><a href="https://qm.qq.com/q/jXX6M6zBu2">群号 1138315552</a></td>
    <td align="center"><a href="https://t.me/claude_manager_group">@claude_manager_group</a></td>
  </tr>
</table>

## 系统要求

| | Mac | Windows |
|---|---|---|
| 处理器 | Apple 芯片（M1 或更新） | 64 位 Intel 或 AMD，并开启硬件虚拟化（Intel VT-x 或 AMD-V） |
| 系统 | macOS 26 或更高版本 | Windows 10 21H2（内部版本 19044，包括 LTSC 2021）或更高版本，或 Windows 11 |
| 其他 | 从“应用程序”文件夹打开 | 安装需要管理员权限；安装程序会开启 Windows Hypervisor Platform |

不支持 Intel 处理器的 Mac 和 Arm 处理器的 Windows 电脑。每个运行中的账号都会使用内存和磁盘空间：默认 4 个 CPU 核心、4 GB 内存上限和 32 GB 磁盘，内存和磁盘都是用多少占多少。存放账号的磁盘建议至少保留 30 GB 可用空间。详见[系统要求](https://cmc.moe/zh-hans/docs/start/requirements/)。

另外需要：

- **每个账号需要一个 Claude 账号，或用来登录 Codex 的 ChatGPT 账号。** Claude Manager 运行 Claude Code 和 OpenAI Codex，并不取代它们。沙箱会从 Anthropic 和 OpenAI 安装它们，你在那里登录自己的账号。
- **Claude Manager 登录。** 用发到邮箱的验证码登录，或通过 `cmc.moe` 以 GitHub、Google 或通行密钥登录。这个账号服务另行运营，不属于本仓库。
- **代理服务器**：每个账号都需要一个，多个账号可以共用。
- **网络连接**：登录、下载 Linux 基础镜像和获取更新时都需要。

> **为什么没有 Linux 版？** 能在 Linux 上随心折腾的人，早就有本事自己搭好沙箱、代理和隔离环境——Claude Manager 替大家做的这些事，对你来说大概只是一个下午的功夫。所以我们把力气留给 Mac 和 Windows 上不想碰这些细节的人。源代码都在 GitHub 上，Linux 高手们请随意取用。

## 从源代码构建

正式版在 Apple 芯片的 Mac 上构建，Windows 版也在这台 Mac 上交叉编译。只想看看界面的话，`cd apps/desktop && pnpm install && pnpm dev` 就能在浏览器里打开，不需要账号服务器。

<details>
<summary><b>需要的工具、常用命令和注意事项</b></summary>

<br>

需要：

- Xcode 命令行工具。
- 通过 [rustup](https://rustup.rs) 安装的 Rust。`rust-toolchain.toml` 会选定工具链（Rust 1.99.0，含 rustfmt 和 clippy）。
- Node.js 22.22.2 或更高版本和 pnpm 11.20.0，即 `apps/desktop/package.json` 指定的版本（`corepack enable` 会按它选用 pnpm 的版本）。
- [just](https://github.com/casey/just)。
- [Zig](https://ziglang.org) 和 [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)，用来构建在每个账号 Linux 里运行的程序。
- Go，用来构建 Xray-core（只有打包时需要）。`scripts/xray/build.py` 会再下载它锁定的 Go 版本。

| 命令 | 作用 |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | 只有界面，在浏览器打开 <http://localhost:1420>，后台服务由内置的模拟环境代替。不运行任何真实的东西，也不需要账号服务器。 |
| `just dev` | 开发模式的桌面应用，后台服务使用模拟的运行环境。第一次运行会从源代码构建 QEMU，约需几分钟。 |
| `just check` | 整个 workspace 的 rustfmt 和 clippy。 |
| `just test` | Rust 测试。 |
| `cd apps/desktop && pnpm check` | 界面的 lint、类型检查和测试。 |
| `just bundle` | 在 `target/release/bundle/macos/` 构建 `Claude Manager.app`。 |
| `just bundle-production` | 同上，但连接正式的账号服务 `cmc.moe`。 |

注意事项：

- `just dev` 和 `just bundle` 使用本机的开发用账号服务器 `http://127.0.0.1:58080`，它不属于本仓库。要用 `cmc.moe` 登录，请用 `just bundle-production`；构建时只放入它的公钥。
- Windows 版用 `cargo xwin` 构建、由 `scripts/windows/package.py` 打包，见 [`docs/windows/BUILD.md`](docs/windows/BUILD.md)。安装程序里的运行环境文件清单用一把密钥签名，它的公钥内置在 Windows 的运行环境服务里，所以自己构建 Windows 版需要自己的密钥对。
- 正式版用只有维护者持有的密钥签名：macOS 的代码签名证书、Windows 运行环境的密钥，以及签署更新和 Linux 镜像清单的离线发布密钥。自己构建的版本使用 ad hoc 签名（或用 `CM_SIGN_IDENTITY` 指定的身份），除非构建时设置 `CM_BUILD_UPDATE_REPO=<owner>/<repo>`，否则不检查更新；设置时还要用 `CM_BUILD_RELEASE_KEYS` 指定自己的发布密钥。

</details>

## 架构

后台服务 `cm-daemon` 拥有所有状态：设置、账号、账号的虚拟机、网络和浏览器。桌面应用和 `cm` 命令都是它的客户端。每个账号的 Linux 在 QEMU 里运行（macOS 用 Hypervisor.framework，Windows 用 Windows Hypervisor Platform），用户态的网络网关只让它的流量经由账号的代理服务器出去。

<details>
<summary><b>代码结构</b></summary>

<br>

| 路径 | 内容 |
|---|---|
| `apps/desktop` | 桌面应用：React 界面（`src/`）和 Tauri 外壳（`src-tauri/`，crate `cm-desktop`）；`guest/claude-gui` 是把会话接到应用对话界面的 Claude Code 插件，`guest/codex` 是连接 Codex 常驻服务的中转程序。 |
| `crates/cm-daemon` | 后台服务。 |
| `crates/cm-cli` | `cm` 命令行工具，以及 `claudeN`、`codexN` 命令。 |
| `crates/cm-client` | 后台服务本机连接的客户端：必要时启动服务、调用、事件、流。 |
| `crates/cm-proto` | 后台服务与客户端之间的协议：帧、方法、事件、错误码、TypeScript 类型。 |
| `crates/cm-model` | 领域类型与验证，不做 I/O。 |
| `crates/cm-store` | 存放设置的 SQLite。 |
| `crates/cm-platform` | 路径、进程辅助、系统钥匙串和其他操作系统集成。 |
| `crates/cm-instance` | 运行单个账号：虚拟机、网络网关、访问 Linux 和生命周期。 |
| `crates/cm-vm` | Hypervisor 接口、基础镜像、磁盘、cloud-init seed 和 QEMU 后端。 |
| `crates/cm-vmhelper` | macOS 上为每个账号在沙箱里启动 QEMU 的辅助程序及其协议。 |
| `crates/cm-virtiofs` | macOS 上提供共享文件夹的 virtio-fs 设备。 |
| `crates/cm-runtime-service` | Windows 上启动 QEMU 的服务，含本机协议和发布版验证。 |
| `crates/cm-netstack` | 用户态网络网关，只让 Linux 的流量经由账号的代理出去。 |
| `crates/cm-proxy-link` | 读取代理分享链接、WireGuard 配置文件和 Xray 配置。 |
| `crates/cm-guest-bridge` | 经 virtio-serial 通往每个账号 Linux 的管理通道，以及 Windows 的共享文件夹。 |
| `crates/cm-guest` | 每个账号 Linux 里的 SSH 会话、登录链接处理和挂载规划。 |
| `crates/cm-ssh` | 连接你在应用里登记的 SSH 服务器的客户端。 |
| `crates/cm-gitguard` | 保护共享文件夹里的 git 仓库，不让沙箱埋入的配置或 hook 在这台电脑上运行。 |
| `crates/cm-hostctl` | 让账号里的编程助手控制这台电脑的内置 MCP 服务器。 |
| `crates/cm-conversations` | 账号的对话如何经由对话库共享。 |
| `crates/cm-chat`、`cm-chat-proto`、`cm-chat-screen` | 后台服务的对话引擎、它与应用和手机之间的约定，以及它的终端画面读取。 |
| `crates/cm-desktop-display`、`cm-desktop-wire` | 把 Claude Desktop 的 Linux 窗口显示在这台电脑上的显示服务器，以及它的传输格式。 |
| `crates/cm-remote` | 这台电脑与手机应用之间的配对和端到端加密。 |
| `scripts/` | QEMU、Xray-core、固件和 Linux 软件包的构建，发布脚本，以及更换 Codex 版本的脚本。 |
| `vendor/russh` | 修改过的 russh SSH 库（见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)）。 |

</details>

设计文档在 [`docs/`](docs/)，用繁体中文撰写，建议从 [`docs/architecture.md`](docs/architecture.md) 开始看。

## 隐私

- **留在你的电脑上**：每个账号的沙箱、文件、对话和浏览器数据都留在你的电脑上，密码和密钥存放在 macOS 的钥匙串或 Windows 凭据管理器。
- **登录时发送的信息**：后台服务会连接 Claude Manager 账号服务 `cmc.moe`，让你登录并保持登录：发送你的邮箱和验证码、你设置的名称和头像、这台电脑的随机 ID、应用版本、平台和界面语言，以及每个账号的 ID 和名称。
- **只在你使用时**：你发送的报告、账号里发布成分享链接的页面，以及手机遥控的消息（端到端加密），只有在你使用这些功能时才会经过它。
- **受监控的席位**：如果账号里的 Claude 登录的是账号服务登记要监控的 Claude 席位（例如提供方给的 Team 席位），应用也会报告那个席位的状态和用量，绝不报告对话或文件，并在应用里显示提示（[`docs/monitoring.md`](docs/monitoring.md)）。
- **从不发送**：你的对话、提示、文件和代码从不发送到账号服务；每个账号经由自己的代理服务器连接 Anthropic 和 OpenAI。
- **来自 GitHub**：更新和 Linux 基础镜像。

详见[隐私与数据](https://cmc.moe/zh-hans/docs/help/privacy/)。

## 安全

请私下报告安全漏洞，见 [SECURITY.md](SECURITY.md)。

## 商标

Claude Manager 是独立的项目，与 Anthropic、OpenAI 都没有关联，也未受它们赞助或认可。Claude 和 Claude Code 是 Anthropic, PBC 的商标；OpenAI、ChatGPT 和 Codex 是 OpenAI 的商标。应用里出现的其他产品名称和标志属于各自的所有者。

## 许可证

Claude Manager 以 [Apache License 2.0](LICENSE) 授权，另见 [NOTICE](NOTICE)。第三方组件保留各自的许可证，见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。GitHub 上的每个发行版另附应用所含 QEMU、Rust crate 与 npm 包的许可证全文（`THIRD-PARTY-LICENSES.txt`，也可在应用的“设置 › 关于与诊断”中打开），以及应用所附 QEMU 的完整源代码。
