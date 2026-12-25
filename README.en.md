<p align="center">
  <a href="README.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <b>English</b> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://cmc.moe/en/"><img src="docs/images/brand/app-icon.png" width="152" height="152" alt="Claude Manager icon"></a>
</p>

<h1 align="center">Claude Manager</h1>

<p align="center">
  <b>Let Claude reach without bounds, truly serving all humanity.</b><br>
  We leave Claude entirely intact, and simply help you keep to its user agreement with ease.
</p>

<p align="center">
  Claude Manager lets one Mac or Windows PC use several AI coding accounts at the same time. Each account runs in its own Linux sandbox, with its own network exit, its own browser, and only the folders you share with it; it can run Claude Code, OpenAI Codex, or both. You can talk with them in the app, or type <code>claude1</code> or <code>codex1</code> in any terminal to work as that account.
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/zoefix/claude-manager?label=release&color=0A84FF"></a>
  <a href="https://github.com/zoefix/claude-manager/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/zoefix/claude-manager/total?color=0A84FF"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-0A84FF"></a>
  <img alt="Platforms: macOS and Windows" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555">
  <a href="https://t.me/claude_manager_group"><img alt="Telegram group" src="https://img.shields.io/badge/Telegram-claude__manager__group-26A5E4?logo=telegram&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/en/docs/"><b>Docs</b></a>
  &nbsp;·&nbsp;
  <a href="#community"><b>Community</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/en/"><b>Website</b></a>
</p>

<br>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/chat-dark-en.png">
    <img src="docs/images/readme/chat-light-en.png" width="100%" alt="Claude Manager: talking with an account’s Claude Code in the app">
  </picture>
</p>

> Claude Manager is an independent project. It isn't affiliated with or endorsed by Anthropic or OpenAI. Accounts run unmodified Claude Code and OpenAI Codex, which they install from Anthropic and OpenAI inside their sandboxes, and you sign in with your own Claude or ChatGPT account.

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/accounts-dark-en.png">
        <img src="docs/images/readme/accounts-light-en.png" width="100%" alt="Accounts overview">
      </picture>
      <p><b>Accounts and sandboxes</b><br>Every account runs in its own Linux virtual machine, with Claude Code, OpenAI Codex or both in it. Its files, settings and sign-in are kept apart. Start, stop and manage them all from one list.</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/network-dark-en.png">
        <img src="docs/images/readme/network-light-en.png" width="100%" alt="Proxy servers">
      </picture>
      <p><b>Network exit</b><br>Each account goes online only through the proxy server you assign it, DNS included. SOCKS5 works directly; HTTP(S), Shadowsocks, VMess, VLESS, Trojan, Hysteria 2 and WireGuard go through a bundled Xray-core.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/folders-dark-en.png">
        <img src="docs/images/readme/folders-light-en.png" width="100%" alt="Shared folders">
      </picture>
      <p><b>Shared folders</b><br>Choose which accounts get each folder and whether they can change it. A sandbox sees nothing else. On a Mac, a shared folder has the same path inside the sandbox.</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/terminal-dark-en.png">
        <img src="docs/images/readme/terminal-light-en.png" width="100%" alt="Claude Code running in an account’s terminal">
      </picture>
      <p><b>Terminal commands</b><br><code>claude1</code> and <code>codex1</code> open that account's Claude Code or Codex in the current folder; <code>cm</code> manages accounts, folders and proxy servers.</p>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top"><b>Conversations</b><br>Talk with each account's Claude Code and OpenAI Codex in the app. Tool progress, file changes and permission requests are easy to follow, and the terminal is one click away.</td>
    <td width="50%" valign="top"><b>Account browser</b><br>Each account has its own Google Chrome in its Linux, with its own cookies, sign-ins and history, connecting only through the account's network exit.</td>
  </tr>
  <tr>
    <td valign="top"><b>Claude Desktop</b><br>Install Anthropic's Claude Desktop for Linux in an account's sandbox with one click; each of its windows shows up as a native window on your computer.</td>
    <td valign="top"><b>MCP servers</b><br>See the MCP servers set up on this computer and in each sandbox on one page, and choose which accounts can use each one.</td>
  </tr>
  <tr>
    <td valign="top"><b>Control this computer</b><br>The coding agent in an account can run commands, take screenshots, read the interface, click and type on this computer, for building and testing Mac and Windows software. One click stops everything.</td>
    <td valign="top"><b>SSH servers</b><br>Add a server once and give accounts access; passwords and private keys stay in this computer's keychain.</td>
  </tr>
  <tr>
    <td valign="top"><b>Collaboration</b><br>You talk to the pilot, and it answers at once. Members are cards with a duty: accounts, or Codex, Claude Code and Gemini on this computer, each with its own model and effort; accounts also choose the CLI or Claude Desktop. The pilot names who does what, members work on their own branches, and the pilot merges onto yours, never pushing. Any task's conversation opens beside the pilot's, and you can pause or resume everything.</td>
    <td valign="top"><b>Conversation sync</b><br>Conversations with Claude in shared folders exist once, so any account, or Claude Code on this computer, can pick them up.</td>
  </tr>
  <tr>
    <td valign="top"><b>Share links, backup and transfer</b><br>Publish pages made in an account as links; save encrypted backups of your settings, or move an account to another computer.</td>
    <td valign="top"><b>Updates</b><br>New versions come from this repository's GitHub Releases and install only after their signature checks out.</td>
  </tr>
  <tr>
    <td colspan="2" valign="top"><b>Phone remote</b><br>Follow and steer the conversations on this computer from the Agent Manager phone app, end-to-end encrypted. On Android, install it from the website's <a href="https://cmc.moe/en/download/">download page</a>; on iPhone, use the TestFlight link on the same page.</td>
  </tr>
</table>

## Download

Download the latest version from [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest):

<table>
  <tr>
    <th width="50%">macOS · Apple silicon</th>
    <th width="50%">Windows · x64</th>
  </tr>
  <tr>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;version&gt;-macos-arm64.zip</code></a></p>
      <p>Unzip it, move Claude Manager to the Applications folder, and open it. The first time, macOS asks whether to open an app downloaded from the internet; choose <b>Open</b> (<a href="https://cmc.moe/en/docs/start/install-mac/">how</a>).</p>
    </td>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;version&gt;-windows-x64-setup.exe</code></a></p>
      <p>The installer isn't code-signed yet, so SmartScreen may stop it; choose <b>More info › Run anyway</b> (<a href="https://cmc.moe/en/docs/start/install-windows/">how</a>).</p>
    </td>
  </tr>
</table>

Every release lists the SHA-256 of its files in `SHA256SUMS`. After that, the app updates itself. Each release also carries the complete source of the QEMU the app ships (`Claude-Manager-<version>-qemu-source.tar.xz`) and the third-party license texts (`THIRD-PARTY-LICENSES.txt`).

## Community

Questions, tips and news about new versions: join a group.

<table align="center">
  <tr>
    <th width="33%">Telegram group</th>
    <th width="33%">QQ group</th>
    <th width="33%">WeChat group</th>
  </tr>
  <tr>
    <td align="center">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="160" alt="QR code of the Telegram group"></a>
    </td>
    <td align="center">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="160" alt="QR code of the QQ group"></a>
    </td>
    <td align="center">
      <p>Its QR code changes every week: scan the current one on the community page at cmc.moe.</p>
      <a href="https://cmc.moe/en/community/#wechat"><img src="https://img.shields.io/badge/WeChat-Scan%20the%20QR%20code-07C160?style=for-the-badge&logo=wechat&logoColor=white" alt="Scan the WeChat group's QR code at cmc.moe"></a>
    </td>
  </tr>
  <tr>
    <td align="center"><a href="https://t.me/claude_manager_group">@claude_manager_group</a></td>
    <td align="center"><a href="https://qm.qq.com/q/jXX6M6zBu2">Group 1138315552</a></td>
    <td align="center"><a href="https://cmc.moe/en/community/#wechat">Community page at cmc.moe</a></td>
  </tr>
</table>

## Requirements

| | Mac | Windows |
|---|---|---|
| Processor | Apple silicon (M1 or later) | 64-bit Intel or AMD, with hardware virtualization (Intel VT-x or AMD-V) turned on |
| System | macOS 26 or later | Windows 10 21H2 (build 19044, including LTSC 2021) or later, or Windows 11 |
| Other | Run it from the Applications folder | Administrator rights to install; the installer turns on Windows Hypervisor Platform |

Intel Macs and Windows on Arm aren't supported. Each running account uses memory and disk space: by default 4 CPU cores, a 4 GB memory limit and a 32 GB disk, and memory and disk are used only as needed. Keep at least 30 GB free on the disk that holds your accounts. See [System requirements](https://cmc.moe/en/docs/start/requirements/).

You also need:

- **A Claude account for each account, or a ChatGPT account to sign in to Codex with.** Claude Manager runs Claude Code and OpenAI Codex; it doesn't replace them. The sandbox installs them from Anthropic and OpenAI, and you sign in to your own account there.
- **A Claude Manager sign-in.** Sign in with a code sent to your email, or with GitHub, Google or a passkey through `cmc.moe`. This account service is operated separately and isn't part of this repository.
- **A proxy server** for each account. Several accounts can share one.
- **An internet connection**, to sign in, download the Linux base image and get updates.

> **Why is there no Linux version?** If you're at home on Linux, you can already build your own sandboxes, proxies and isolation — what Claude Manager does for everyone else would take you an afternoon. So we spend our effort on people on Mac and Windows who'd rather not deal with any of it. The source is on GitHub; Linux experts, help yourselves.

## Build from source

Release builds are made on an Apple silicon Mac, which also cross-compiles the Windows version. To just look at the interface, `cd apps/desktop && pnpm install && pnpm dev` opens it in a browser, with no account server needed.

<details>
<summary><b>Tools, commands and things to know</b></summary>

<br>

You need:

- Xcode Command Line Tools.
- Rust through [rustup](https://rustup.rs). `rust-toolchain.toml` selects the toolchain (Rust 1.99.0 with rustfmt and clippy).
- Node.js 22.22.2 or later and pnpm 11.20.0, the versions `apps/desktop/package.json` names (`corepack enable` picks the pnpm version from it).
- [just](https://github.com/casey/just).
- [Zig](https://ziglang.org) and [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), for the programs that run inside each account's Linux.
- Go, for Xray-core (only when bundling). `scripts/xray/build.py` then fetches the exact Go version it pins.

| Command | What it does |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | The interface alone, at <http://localhost:1420> in a browser, with a built-in mock of the background service. Nothing real runs, and no account server is needed. |
| `just dev` | The desktop app in development mode, with the background service on a simulated runtime. The first run builds QEMU from source, which takes a few minutes. |
| `just check` | rustfmt and clippy for the whole workspace. |
| `just test` | The Rust tests. |
| `cd apps/desktop && pnpm check` | The interface's lint, type checks and tests. |
| `just bundle` | Builds `Claude Manager.app` in `target/release/bundle/macos/`. |
| `just bundle-production` | The same, built for the production account service at `cmc.moe`. |

Things to know:

- `just dev` and `just bundle` use a local development account server at `http://127.0.0.1:58080`, which isn't part of this repository. Use `just bundle-production` to sign in with `cmc.moe`; only its public key is built in.
- The Windows version is built with `cargo xwin` and packaged by `scripts/windows/package.py`; see [`docs/windows/BUILD.md`](docs/windows/BUILD.md). The installer's list of runtime files is signed with a key whose public half is built into the Windows runtime service, so a Windows build of your own needs your own key pair.
- Official releases are signed with keys only the maintainer has: the macOS code signing certificate, the Windows runtime key, and the offline release key that signs the update and Linux image manifests. Builds of your own are signed ad hoc (or with `CM_SIGN_IDENTITY`) and don't check for updates unless you build them with `CM_BUILD_UPDATE_REPO=<owner>/<repo>`, and then also `CM_BUILD_RELEASE_KEYS` with your own release key.

</details>

## How it's organized

A background service, `cm-daemon`, owns all state: settings, accounts, their virtual machines, networking and browsers. The desktop app and the `cm` command are clients of it. Each account's Linux runs in QEMU (Hypervisor.framework on macOS, Windows Hypervisor Platform on Windows), and a user-space network gateway lets its traffic out only through the account's proxy server.

<details>
<summary><b>Code map</b></summary>

<br>

| Path | What it is |
|---|---|
| `apps/desktop` | The desktop app: React interface (`src/`) and Tauri shell (`src-tauri/`, crate `cm-desktop`); `guest/claude-gui` is the Claude Code plugin that connects a session to the app's conversation view, and `guest/codex` the relay to Codex's resident server. |
| `crates/cm-daemon` | The background service. |
| `crates/cm-cli` | The `cm` command line tool, and the `claudeN` and `codexN` commands. |
| `crates/cm-client` | Client side of the service's local connection: starts the service when needed, calls, events, streams. |
| `crates/cm-proto` | The protocol between the service and its clients: framing, methods, events, error codes, TypeScript types. |
| `crates/cm-model` | Domain types and validation, without I/O. |
| `crates/cm-store` | SQLite storage for settings. |
| `crates/cm-platform` | Paths, process helpers, the system keychain and other operating-system integration. |
| `crates/cm-instance` | Runs one account: its virtual machine, network gateway, guest access and lifecycle. |
| `crates/cm-vm` | Hypervisor abstraction, base images, disks, cloud-init seeds and the QEMU backend. |
| `crates/cm-vmhelper` | The macOS helper that starts QEMU in a sandbox for each account, and its protocol. |
| `crates/cm-virtiofs` | The macOS virtio-fs device that serves shared folders. |
| `crates/cm-runtime-service` | The Windows service that starts QEMU, with its local protocol and release verification. |
| `crates/cm-netstack` | User-space network gateway that sends guest traffic only through the account's proxy. |
| `crates/cm-proxy-link` | Reads proxy share links, WireGuard profiles and Xray configurations. |
| `crates/cm-guest-bridge` | The management channel to each account's Linux over virtio-serial, and Windows shared folders. |
| `crates/cm-guest` | SSH sessions inside each account's Linux, sign-in link handling and mount planning. |
| `crates/cm-ssh` | SSH client for the servers you add in the app. |
| `crates/cm-gitguard` | Protects git repositories in shared folders from configuration and hooks a sandbox could plant. |
| `crates/cm-hostctl` | The built-in MCP server that lets the coding agent in an account control this computer. |
| `crates/cm-conversations` | How an account's conversations are shared through the conversation library. |
| `crates/cm-chat`, `cm-chat-proto`, `cm-chat-screen` | The service-side conversation engine, its contract with the app and the phone, and its terminal reader. |
| `crates/cm-desktop-display`, `cm-desktop-wire` | The display server that shows Claude Desktop's Linux windows on this computer, and its wire format. |
| `crates/cm-remote` | Pairing and end-to-end encryption between this computer and the phone app. |
| `scripts/` | Builds of QEMU, Xray-core, firmware and Linux packages, the release scripts, and the script that changes the version of Codex. |
| `vendor/russh` | A patched copy of the russh SSH library (see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)). |

</details>

The design documents are in [`docs/`](docs/), written in Traditional Chinese. [`docs/architecture.md`](docs/architecture.md) is the place to start.

## Privacy

- **Stays on your computer**: each account's sandbox, files, conversations and browser data stay on your computer, and passwords and keys stay in the macOS Keychain or Windows Credential Manager.
- **Sent to sign you in**: the background service talks to the Claude Manager account service at `cmc.moe` to sign you in and keep you signed in: it sends your email and sign-in codes, the name and picture you set, a random ID for this computer, the app version, platform and interface language, and each account's ID and name.
- **Only when you use them**: reports you send, pages published from an account as share links, and phone remote messages (which are end-to-end encrypted) go through it only when you use those features.
- **Monitored seats**: if Claude in an account signs in with a Claude seat that the service has registered for monitoring, such as a Team seat from a provider, the app also reports that seat's status and usage, never its conversations or files, and shows a notice in the app ([`docs/monitoring.md`](docs/monitoring.md)).
- **Never sent**: your conversations, prompts, files and code never go to the account service; each account reaches Anthropic and OpenAI through its own proxy server.
- **From GitHub**: updates and the Linux base image.

See [Privacy and data](https://cmc.moe/en/docs/help/privacy/).

## Security

Please report vulnerabilities privately; see [SECURITY.md](SECURITY.md).

## Trademarks

Claude Manager is an independent project and is not affiliated with, sponsored by or endorsed by Anthropic or OpenAI. Claude and Claude Code are trademarks of Anthropic, PBC. OpenAI, ChatGPT and Codex are trademarks of OpenAI. Other product names and logos shown in the app belong to their owners.

## License

Claude Manager is licensed under the [Apache License 2.0](LICENSE); see also [NOTICE](NOTICE). Third-party components keep their own licenses; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Every release on GitHub also carries the license texts of QEMU, the Rust crates and the npm packages in the app (`THIRD-PARTY-LICENSES.txt`, which the app opens from Settings › About and diagnostics) and the complete source of the QEMU it ships.
