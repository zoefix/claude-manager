<p align="center">
  <a href="README.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.en.md">English</a> · <b>日本語</b>
</p>

<p align="center">
  <a href="https://cmc.moe/ja/"><img src="docs/images/brand/app-icon.png" width="152" height="152" alt="Claude Manager のアイコン"></a>
</p>

<h1 align="center">Claude Manager</h1>

<p align="center">
  <b>Claude を境界なく届け、真にすべての人のために。</b><br>
  Claude を少しも損なうことなく、利用規約を無理なく守れるようお手伝いします。
</p>

<p align="center">
  Claude Manager は、1 台の Mac や Windows PC で複数の AI コーディングアカウントを同時に使えるようにするアプリです。アカウントはそれぞれ専用の Linux サンドボックスで動き、専用のネットワークの出口と専用のブラウザを持ち、共有したフォルダだけが見えます。中では Claude Code と OpenAI Codex のどちらか、または両方を動かせます。App の中で会話することも、どのターミナルからでも <code>claude1</code> や <code>codex1</code> と入力して、そのアカウントで作業を始めることもできます。
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><img alt="最新バージョン" src="https://img.shields.io/github/v/release/zoefix/claude-manager?label=release&color=0A84FF"></a>
  <a href="https://github.com/zoefix/claude-manager/releases"><img alt="ダウンロード数" src="https://img.shields.io/github/downloads/zoefix/claude-manager/total?color=0A84FF"></a>
  <a href="LICENSE"><img alt="ライセンス：Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-0A84FF"></a>
  <img alt="プラットフォーム：macOS と Windows" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555">
  <a href="https://t.me/claude_manager_group"><img alt="Telegram グループ" src="https://img.shields.io/badge/Telegram-claude__manager__group-26A5E4?logo=telegram&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/zoefix/claude-manager/releases/latest"><b>ダウンロード</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/ja/docs/"><b>ドキュメント</b></a>
  &nbsp;·&nbsp;
  <a href="#コミュニティ"><b>コミュニティ</b></a>
  &nbsp;·&nbsp;
  <a href="https://cmc.moe/ja/"><b>公式サイト</b></a>
</p>

<br>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/chat-dark-ja.png">
    <img src="docs/images/readme/chat-light-ja.png" width="100%" alt="Claude Manager：App の中でアカウントの Claude Code と会話している画面">
  </picture>
</p>

> Claude Manager は独立したプロジェクトで、Anthropic とも OpenAI とも提携関係はなく、両社の承認も受けていません。アカウントは改変していない Claude Code と OpenAI Codex を動かします。どちらもアカウントのサンドボックスの中に、それぞれ Anthropic と OpenAI からインストールされ、あなた自身の Claude アカウントまたは ChatGPT アカウントでサインインします。

## 機能

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/accounts-dark-ja.png">
        <img src="docs/images/readme/accounts-light-ja.png" width="100%" alt="アカウントの一覧">
      </picture>
      <p><b>アカウントとサンドボックス</b><br>アカウントはそれぞれ専用の Linux 仮想マシンで動き、Claude Code と OpenAI Codex のどちらか、または両方を入れられます。ファイル、設定、サインイン状態は互いに分かれています。すべてのアカウントを、ひとつのリストで起動、停止、管理できます。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/network-dark-ja.png">
        <img src="docs/images/readme/network-light-ja.png" width="100%" alt="プロキシサーバ">
      </picture>
      <p><b>ネットワークの出口</b><br>各アカウントは、指定したプロキシサーバだけを経由してインターネットにつながります。DNS の問い合わせも同じです。SOCKS5 は直接、HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2、WireGuard は同梱の Xray-core を経由します。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/folders-dark-ja.png">
        <img src="docs/images/readme/folders-light-ja.png" width="100%" alt="共有フォルダ">
      </picture>
      <p><b>共有フォルダ</b><br>フォルダごとに、どのアカウントに共有するか、変更を許可するかを決められます。それ以外はサンドボックスから見えません。Mac では、共有したフォルダのサンドボックス内のパスがこのコンピュータとまったく同じです。</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/terminal-dark-ja.png">
        <img src="docs/images/readme/terminal-light-ja.png" width="100%" alt="アカウントのターミナルで動く Claude Code">
      </picture>
      <p><b>ターミナルコマンド</b><br><code>claude1</code>、<code>codex1</code> で、今いるフォルダで対応するアカウントの Claude Code や Codex が開きます。<code>cm</code> ではアカウント、フォルダ、プロキシサーバを管理できます。</p>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top"><b>会話</b><br>App の中で、各アカウントの Claude Code や OpenAI Codex と会話できます。ツールの進み具合、ファイルの変更、権限の確認がはっきり見え、必要なときはワンクリックでターミナルに移って続けられます。</td>
    <td width="50%" valign="top"><b>アカウントのブラウザ</b><br>アカウントごとに、その Linux の中に専用の Google Chrome があり、Cookie、サインイン状態、履歴は別々に保存され、通信はアカウントのネットワークの出口だけを経由します。</td>
  </tr>
  <tr>
    <td valign="top"><b>デスクトップ版</b><br>ワンクリックで、Anthropic の Linux 版 Claude Desktop をアカウントのサンドボックスにインストールできます。どのウインドウもこのコンピュータのネイティブなウインドウとして表示されます。</td>
    <td valign="top"><b>MCP サーバ</b><br>このコンピュータと各アカウントのサンドボックスに設定されている MCP サーバを 1 ページにまとめ、どのアカウントが使えるかを 1 つずつ決められます。</td>
  </tr>
  <tr>
    <td valign="top"><b>このコンピュータを操作</b><br>アカウントのコーディングアシスタントは、このコンピュータでコマンドの実行、スクリーンショット、画面の読み取り、クリック、入力ができ、Mac や Windows のソフトウェアの開発とテストに向いています。いつでもワンクリックですべて停止できます。</td>
    <td valign="top"><b>SSH サーバー</b><br>サーバーを一度登録してアカウントに使用を許可します。パスワードと秘密鍵はこのコンピュータのキーチェーンにだけ残ります。</td>
  </tr>
  <tr>
    <td valign="top"><b>コラボレーション</b><br>話す相手はパイロットだけで、すぐに答えます。メンバーは担当ごとのカードで、アカウントのほか、このコンピュータの Codex、Claude Code、Gemini も加えられます。それぞれモデルと推論の強さを選べ、アカウントは CLI かデスクトップ版も選べます。パイロットが担当を指名し、各メンバーは自分のブランチで進め、パイロットがあなたのブランチへマージします。プッシュはしません。どのタスクの会話も横に開け、すべてをまとめて一時停止・再開できます。</td>
    <td valign="top"><b>会話の同期</b><br>共有フォルダ内の Claude との会話は 1 つだけなので、どのアカウントからも、このコンピュータの Claude Code からも続きを話せます。</td>
  </tr>
  <tr>
    <td valign="top"><b>共有リンク、バックアップと移行</b><br>アカウントで作ったページをリンクとして公開できます。設定を暗号化したバックアップとして保存したり、アカウントを別のコンピュータに移したりできます。</td>
    <td valign="top"><b>アップデート</b><br>新しいバージョンはこのリポジトリの GitHub Releases から届き、署名を確認できたものだけがインストールされます。</td>
  </tr>
  <tr>
    <td colspan="2" valign="top"><b>スマートフォン連携</b><br>スマートフォンの Agent Manager で、このコンピュータの会話を確認し、操作できます。通信はすべてエンドツーエンドで暗号化されます。Android は公式サイトの<a href="https://cmc.moe/ja/download/">ダウンロードページ</a>から、iPhone は同じページの TestFlight リンクからインストールできます。</td>
  </tr>
</table>

## ダウンロード

最新バージョンは [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest) からダウンロードできます。

<table>
  <tr>
    <th width="50%">macOS · Apple シリコン</th>
    <th width="50%">Windows · x64</th>
  </tr>
  <tr>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;バージョン&gt;-macos-arm64.zip</code></a></p>
      <p>展開して Claude Manager を「アプリケーション」フォルダに移動すれば、開いてすぐに使えます。初回は、インターネットからダウンロードした App を開くかどうかを macOS が確認するので、「開く」を選んでください（<a href="https://cmc.moe/ja/docs/start/install-mac/">手順</a>）。</p>
    </td>
    <td valign="top">
      <p><a href="https://github.com/zoefix/claude-manager/releases/latest"><code>Claude-Manager-&lt;バージョン&gt;-windows-x64-setup.exe</code></a></p>
      <p>インストーラはまだコード署名されていないため、SmartScreen に止められることがあります。「詳細情報 › 実行」を選んでください（<a href="https://cmc.moe/ja/docs/start/install-windows/">手順</a>）。</p>
    </td>
  </tr>
</table>

各リリースでは、ファイルの SHA-256 を `SHA256SUMS` に記載しています。インストール後は App が自動でアップデートします。各リリースには、App に同梱する QEMU の完全なソースコード（`Claude-Manager-<バージョン>-qemu-source.tar.xz`）とサードパーティのライセンス全文（`THIRD-PARTY-LICENSES.txt`）も添付しています。

## コミュニティ

質問や使い方の共有、新しいバージョンの知らせは、グループでどうぞ。

<table align="center">
  <tr>
    <th width="33%">Telegram グループ</th>
    <th width="33%">QQ グループ</th>
    <th width="33%">WeChat グループ</th>
  </tr>
  <tr>
    <td align="center">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="160" alt="Telegram グループの QR コード"></a>
    </td>
    <td align="center">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="160" alt="QQ グループの QR コード"></a>
    </td>
    <td align="center">
      <p>QR コードは毎週変わります。最新のものは cmc.moe のコミュニティページで読み取ってください。</p>
      <a href="https://cmc.moe/ja/community/#wechat"><img src="https://img.shields.io/badge/WeChat-QR%20%E3%82%B3%E3%83%BC%E3%83%89%E3%82%92%E8%AA%AD%E3%81%BF%E5%8F%96%E3%82%8B-07C160?style=for-the-badge&logo=wechat&logoColor=white" alt="cmc.moe で WeChat グループの QR コードを読み取る"></a>
    </td>
  </tr>
  <tr>
    <td align="center"><a href="https://t.me/claude_manager_group">@claude_manager_group</a></td>
    <td align="center"><a href="https://qm.qq.com/q/jXX6M6zBu2">グループ番号 1138315552</a></td>
    <td align="center"><a href="https://cmc.moe/ja/community/#wechat">cmc.moe のコミュニティページ</a></td>
  </tr>
</table>

## システム要件

| | Mac | Windows |
|---|---|---|
| プロセッサ | Apple シリコン（M1 以降） | 64 ビットの Intel または AMD。ハードウェア仮想化（Intel VT-x または AMD-V）を有効にすること |
| OS | macOS 26 以降 | Windows 10 21H2（ビルド 19044、LTSC 2021 を含む）以降、または Windows 11 |
| その他 | 「アプリケーション」フォルダから開くこと | インストールには管理者権限が必要。インストーラが Windows Hypervisor Platform を有効にします |

Intel プロセッサの Mac と Arm プロセッサの Windows PC には対応していません。起動中のアカウントはそれぞれメモリとディスクを使います。既定は CPU 4 コア、メモリ上限 4 GB、ディスク 32 GB で、メモリとディスクは必要な分だけ使われます。アカウントを保存するディスクには、30 GB 以上の空きを残すことをおすすめします。詳しくは[システム要件](https://cmc.moe/ja/docs/start/requirements/)をご覧ください。

ほかに次のものが必要です。

- **アカウントごとに Claude アカウント、または Codex にサインインするための ChatGPT アカウント。** Claude Manager は Claude Code と OpenAI Codex を動かすもので、置き換えるものではありません。サンドボックスが Anthropic と OpenAI からインストールし、そこであなた自身のアカウントにサインインします。
- **Claude Manager のサインイン。** メールに届くコードでサインインするか、`cmc.moe` を通じて GitHub、Google、パスキーでサインインします。このアカウントサービスは別に運営されており、このリポジトリには含まれていません。
- **プロキシサーバ**：アカウントごとに 1 つ必要です。複数のアカウントで共有できます。
- **インターネット接続**：サインイン、Linux のベースイメージのダウンロード、アップデートに必要です。

> **Linux 版がないのはなぜですか？** Linux を自在に使いこなせる方なら、サンドボックスもプロキシも分離環境も、ご自身で組み立てられるはずです——Claude Manager がみなさんの代わりにやっていることは、あなたにとっては午後ひとつ分の作業でしょう。だから私たちは、こうした細部に関わりたくない Mac と Windows のユーザーに力を注いでいます。ソースコードは GitHub にあります。Linux の達人のみなさん、ご自由にお使いください。

## ソースからビルドする

正式版は Apple シリコンの Mac でビルドし、Windows 版も同じ Mac でクロスコンパイルします。画面だけを見たいなら、`cd apps/desktop && pnpm install && pnpm dev` でブラウザに開けます。アカウントサーバは不要です。

<details>
<summary><b>必要なツール、コマンド、知っておくこと</b></summary>

<br>

必要なもの：

- Xcode コマンドラインツール。
- [rustup](https://rustup.rs) でインストールした Rust。ツールチェーン（rustfmt と clippy を含む Rust 1.99.0）は `rust-toolchain.toml` が選びます。
- Node.js 22.22.2 以降と pnpm 11.20.0。`apps/desktop/package.json` が指定するバージョンです（`corepack enable` で pnpm のバージョンがそこから選ばれます）。
- [just](https://github.com/casey/just)。
- [Zig](https://ziglang.org) と [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)。各アカウントの Linux で動くプログラムのビルドに使います。
- Go。Xray-core のビルドに使います（バンドルするときだけ）。`scripts/xray/build.py` がさらに、固定された Go のバージョンを取得します。

| コマンド | 内容 |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | 画面だけをブラウザの <http://localhost:1420> で開きます。バックグラウンドサービスは内蔵のモックが代わりを務めます。実際には何も動かず、アカウントサーバも不要です。 |
| `just dev` | 開発モードのデスクトップ App。バックグラウンドサービスはシミュレートされた実行環境で動きます。初回は QEMU をソースからビルドするため、数分かかります。 |
| `just check` | ワークスペース全体の rustfmt と clippy。 |
| `just test` | Rust のテスト。 |
| `cd apps/desktop && pnpm check` | 画面側の lint、型チェック、テスト。 |
| `just bundle` | `target/release/bundle/macos/` に `Claude Manager.app` をビルドします。 |
| `just bundle-production` | 同じものを、本番のアカウントサービス `cmc.moe` 向けにビルドします。 |

知っておくこと：

- `just dev` と `just bundle` は、ローカルの開発用アカウントサーバ `http://127.0.0.1:58080` を使います。これはこのリポジトリに含まれていません。`cmc.moe` でサインインするには `just bundle-production` を使ってください。組み込まれるのはその公開鍵だけです。
- Windows 版は `cargo xwin` でビルドし、`scripts/windows/package.py` でパッケージにします。[`docs/windows/BUILD.md`](docs/windows/BUILD.md) をご覧ください。インストーラ内の実行環境のファイル一覧は、公開鍵が Windows の実行環境サービスに組み込まれた鍵で署名されるため、Windows 版を自分でビルドするには自分の鍵ペアが必要です。
- 正式版は、メンテナだけが持つ鍵で署名されています。macOS のコード署名証明書、Windows の実行環境の鍵、そしてアップデートと Linux イメージの一覧に署名するオフラインのリリース鍵です。自分でビルドしたものはアドホック署名（または `CM_SIGN_IDENTITY` で指定した ID）になり、`CM_BUILD_UPDATE_REPO=<owner>/<repo>` を設定してビルドしない限りアップデートを確認しません。設定する場合は、`CM_BUILD_RELEASE_KEYS` で自分のリリース鍵も指定してください。

</details>

## 構成

バックグラウンドサービス `cm-daemon` が、設定、アカウント、その仮想マシン、ネットワーク、ブラウザといったすべての状態を持ちます。デスクトップ App と `cm` コマンドはそのクライアントです。各アカウントの Linux は QEMU で動き（macOS は Hypervisor.framework、Windows は Windows Hypervisor Platform）、ユーザー空間のネットワークゲートウェイが、その通信をアカウントのプロキシサーバ経由でだけ外に出します。

<details>
<summary><b>コードの構成</b></summary>

<br>

| パス | 内容 |
|---|---|
| `apps/desktop` | デスクトップ App：React の画面（`src/`）と Tauri のシェル（`src-tauri/`、crate `cm-desktop`）。`guest/claude-gui` は、セッションを App の会話画面につなぐ Claude Code プラグイン、`guest/codex` は Codex の常駐サービスにつなぐ中継プログラムです。 |
| `crates/cm-daemon` | バックグラウンドサービス。 |
| `crates/cm-cli` | `cm` コマンドラインツールと、`claudeN`、`codexN` コマンド。 |
| `crates/cm-client` | バックグラウンドサービスへのローカル接続のクライアント側：必要ならサービスを起動し、呼び出し、イベント、ストリームを扱います。 |
| `crates/cm-proto` | サービスとクライアントの間のプロトコル：フレーミング、メソッド、イベント、エラーコード、TypeScript の型。 |
| `crates/cm-model` | ドメインの型と検証。I/O はしません。 |
| `crates/cm-store` | 設定を保存する SQLite。 |
| `crates/cm-platform` | パス、プロセスの補助、システムのキーチェーンなど、OS との連携。 |
| `crates/cm-instance` | 1 つのアカウントを動かします：仮想マシン、ネットワークゲートウェイ、Linux へのアクセス、ライフサイクル。 |
| `crates/cm-vm` | ハイパーバイザの抽象化、ベースイメージ、ディスク、cloud-init seed、QEMU のバックエンド。 |
| `crates/cm-vmhelper` | macOS でアカウントごとにサンドボックス内で QEMU を起動するヘルパーと、そのプロトコル。 |
| `crates/cm-virtiofs` | macOS で共有フォルダを提供する virtio-fs デバイス。 |
| `crates/cm-runtime-service` | Windows で QEMU を起動するサービス。ローカルのプロトコルとリリースの検証を含みます。 |
| `crates/cm-netstack` | Linux の通信をアカウントのプロキシ経由でだけ外に出す、ユーザー空間のネットワークゲートウェイ。 |
| `crates/cm-proxy-link` | プロキシの共有リンク、WireGuard のプロファイル、Xray の設定を読み込みます。 |
| `crates/cm-guest-bridge` | virtio-serial で各アカウントの Linux に通じる管理チャネルと、Windows の共有フォルダ。 |
| `crates/cm-guest` | 各アカウントの Linux での SSH セッション、サインインリンクの処理、マウントの計画。 |
| `crates/cm-ssh` | App に登録した SSH サーバーにつなぐクライアント。 |
| `crates/cm-gitguard` | 共有フォルダ内の git リポジトリを、サンドボックスが仕込んだ設定や hook から守ります。 |
| `crates/cm-hostctl` | アカウントのコーディングアシスタントがこのコンピュータを操作するための内蔵 MCP サーバ。 |
| `crates/cm-conversations` | アカウントの会話を会話ライブラリでどう共有するか。 |
| `crates/cm-chat`、`cm-chat-proto`、`cm-chat-screen` | サービス側の会話エンジン、App やスマートフォンとの取り決め、ターミナル画面の読み取り。 |
| `crates/cm-desktop-display`、`cm-desktop-wire` | Claude Desktop の Linux のウインドウをこのコンピュータに表示するディスプレイサーバと、その通信形式。 |
| `crates/cm-remote` | このコンピュータとスマートフォンの App とのペアリングとエンドツーエンド暗号化。 |
| `scripts/` | QEMU、Xray-core、ファームウェア、Linux パッケージのビルド、リリース用スクリプト、Codex のバージョンを変えるスクリプト。 |
| `vendor/russh` | 変更を加えた russh SSH ライブラリ（[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) を参照）。 |

</details>

設計ドキュメントは [`docs/`](docs/) にあり、繁体字中国語で書かれています。まず [`docs/architecture.md`](docs/architecture.md) から読むのがおすすめです。

## プライバシー

- **あなたのコンピュータに残るもの**：各アカウントのサンドボックス、ファイル、会話、ブラウザのデータはあなたのコンピュータに残り、パスワードと鍵は macOS のキーチェーンまたは Windows の資格情報マネージャーに保存されます。
- **サインインのために送るもの**：バックグラウンドサービスは、サインインとその維持のために Claude Manager のアカウントサービス `cmc.moe` と通信し、メールアドレスとサインインコード、設定した名前と画像、このコンピュータのランダムな ID、App のバージョン、プラットフォーム、表示言語、各アカウントの ID と名前を送ります。
- **使うときだけ**：あなたが送るレポート、アカウントから共有リンクとして公開するページ、スマートフォン連携のメッセージ（エンドツーエンドで暗号化）は、それらの機能を使うときだけこのサービスを経由します。
- **監視対象の席**：アカウントの Claude が、アカウントサービスに監視対象として登録された Claude の席（たとえば提供元から渡された Team の席）でサインインした場合、App はその席の状態と使用量も報告します。会話やファイルは決して報告せず、App に案内を表示します（[`docs/monitoring.md`](docs/monitoring.md)）。
- **決して送らないもの**：会話、プロンプト、ファイル、コードがアカウントサービスに送られることはありません。各アカウントは自分のプロキシサーバを経由して Anthropic と OpenAI に接続します。
- **GitHub から届くもの**：アップデートと Linux のベースイメージ。

詳しくは[プライバシーとデータ](https://cmc.moe/ja/docs/help/privacy/)をご覧ください。

## セキュリティ

脆弱性は非公開で報告してください。[SECURITY.md](SECURITY.md) をご覧ください。

## 商標

Claude Manager は独立したプロジェクトで、Anthropic とも OpenAI とも提携関係はなく、両社の後援や承認も受けていません。Claude と Claude Code は Anthropic, PBC の商標です。OpenAI、ChatGPT、Codex は OpenAI の商標です。App に表示されるその他の製品名やロゴは、それぞれの所有者に帰属します。

## ライセンス

Claude Manager は [Apache License 2.0](LICENSE) のもとで提供されています。[NOTICE](NOTICE) もご覧ください。サードパーティのコンポーネントにはそれぞれのライセンスが適用されます。[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) をご覧ください。GitHub の各リリースには、アプリに含まれる QEMU、Rust クレート、npm パッケージのライセンス全文（`THIRD-PARTY-LICENSES.txt`。アプリの「設定 › 情報と診断」からも開けます）と、アプリに同梱する QEMU の完全なソースコードも添付しています。
