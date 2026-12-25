# Third-party notices

Claude Manager is licensed under the [Apache License 2.0](LICENSE). This file lists the
third-party software that this repository vendors and that the released apps include. Each
component stays under its own license; nothing here changes those terms. Where a component's
license text ships with the app, the path inside the app is given.

Besides the installers, every release on GitHub
(<https://github.com/zoefix/claude-manager/releases>) carries two files for this:

- `THIRD-PARTY-LICENSES.txt`: the license texts of QEMU and the libraries linked into it, and of
  the Rust crates and npm packages in the app (see
  [Rust crates and npm packages](#rust-crates-and-npm-packages)).
- `Claude-Manager-<version>-qemu-source.tar.xz`: the complete corresponding source of the QEMU the
  app ships (see [QEMU](#qemu-each-accounts-linux-virtual-machine)).

For the GPL and LGPL software the app ships unmodified, see the
[written offer](#written-offer-for-source-code) at the end.

Versions are the ones pinned in this repository at the time of writing. The lock files named
below are the authoritative record for any given commit.

## Vendored in this repository

### russh

- **What**: SSH client and server library, version 0.65.0 from crates.io.
- **Where**: `vendor/russh`, used instead of the crates.io release through `[patch.crates-io]`
  in the root `Cargo.toml`.
- **License**: Apache-2.0, see [`vendor/russh/LICENSE`](vendor/russh/LICENSE).
  Copyright 2016 Pierre-Étienne Meunier, as its source files state.
- **Upstream**: <https://github.com/Eugeny/russh>, tag `v0.65.0`.
- **Changes**: Claude Manager adds per-channel flow control. Every changed place is marked
  `Claude Manager patch (CM-PATCH.md)`, and [`vendor/russh/CM-PATCH.md`](vendor/russh/CM-PATCH.md)
  describes the changes (in Traditional Chinese).

### Patches to other projects

These folders hold changes to third-party source code. The programs built with them are covered
by the license of the project they change.

| Folder | Changes | Applies to |
|---|---|---|
| `scripts/macos/qemu-patches/` | macOS QEMU patches | QEMU (GPL-2.0) |
| `scripts/windows/qemu-patches/` | Windows QEMU patches | QEMU (GPL-2.0) |
| `scripts/firmware/ovmf/patches/` | x86_64 OVMF firmware patch | edk2 (BSD-2-Clause-Patent) |

## Downloaded inside accounts' Linux (not redistributed)

Each account's Linux gets these from their makers. Claude Manager does not ship, mirror or modify
them.

### Claude Code

- **What**: the official Claude Code, which Anthropic's installer (`https://claude.ai/install.sh`)
  puts into the Linux of an account that uses Claude, or the same steps for a fixed version, from
  `https://downloads.claude.ai/claude-code-releases`.
- **License**: proprietary, under Anthropic's terms for Claude Code.

### OpenAI Codex

- **What**: the official Codex CLI 0.180.0, OpenAI's complete package for Linux, from
  <https://github.com/openai/codex/releases/tag/rust-v0.180.0>. The Linux of an account downloads
  it when Codex is added to that account, and a later release after an update of the app.
  `crates/cm-instance/src/codex/release.rs` pins the release and the SHA-256 of its packages.
- **License**: Apache-2.0. The package also carries software by others under licenses of their
  own: ripgrep, bubblewrap and, for voice, GStreamer and GLib with the libraries they need
  (`codex-resources/voice/NOTICE.md` in the package). Codex's `NOTICE`:

```text
OpenAI Codex
Copyright 2025 OpenAI

This project includes code derived from [Ratatui](https://github.com/ratatui/ratatui), licensed under the MIT license.
Copyright (c) 2016-2022 Florian Dehau
Copyright (c) 2023-2025 The Ratatui Developers
```

### Google Chrome

- **What**: the official `google-chrome-stable`, installed inside each account's Linux from
  Google's apt repository (`https://dl.google.com/linux/chrome/deb/`), and updated from there. It
  is the account's browser.
- **License**: proprietary, under Google's terms for Google Chrome. Google Chrome is a trademark of
  Google LLC.

## Included in the released apps

### QEMU (each account's Linux virtual machine)

Each account's Linux runs in QEMU, installed as the `cm-sandbox` program.
Both platforms build QEMU 11.1.0 (commit `84f07211cc5b4fc6a371559bf8a5de4fb068e648` of
<https://github.com/qemu/qemu>) from source, with the patches listed above.

| | macOS | Windows |
|---|---|---|
| Build script | `scripts/macos/build-qemu.sh` | `scripts/windows/build-qemu.sh` |
| Lock file | `scripts/macos/qemu-lock.json` | `scripts/windows/qemu-build-lock.json` |
| Linked statically | glib 2.86.3 with the pcre2, libffi and gvdb its build bundles (and proxy-libintl where the system has no libintl), and libfdt from QEMU's dtc subproject | glib 2.86.3, pixman 0.46.4, zlib 1.3.2, libffi, the pcre2, gvdb and proxy-libintl versions glib pins, and libfdt from QEMU's dtc subproject |
| Licenses in the app | `Claude Manager.app/Contents/Resources/qemu/licenses/` | `linux\qemu\licenses\` in the install folder |

- **License**: QEMU is under the GPL-2.0 (`COPYING`), with parts under the LGPL-2.1
  (`COPYING.LIB`). glib, gvdb and proxy-libintl are under the LGPL-2.1 or later, pixman and libffi
  under the MIT license, zlib under the zlib license, pcre2 under the BSD-3-Clause license, and
  libfdt under the GPL-2.0-or-later or the BSD-2-Clause license.
- **Source**: every release carries `Claude-Manager-<version>-qemu-source.tar.xz`, which
  `scripts/release/qemu_source.py` assembles: QEMU at the commit above, the subprojects the builds
  use (dtc and keycodemapdb, at the commits QEMU's wrap files pin), every library linked in at the
  commit or version its lock or wrap file pins, the official QEMU 11.1.0 source release
  (`qemu-11.1.0.tar.xz`, which the Windows data files and firmware come from), and the patches,
  build scripts, device list and lock files, with a README that maps them to the shipped programs.
  Each upstream archive is checked against the SHA-256 that `scripts/release/qemu-source-lock.json`
  or glib's wrap files pin.
- **What ships with it**: QEMU's license files with those of glib (macOS), or of glib, pixman,
  zlib, pcre2, libffi and proxy-libintl (Windows), the patches, and `SOURCE.txt`, which names the
  exact upstream commits, the configuration and the toolchain used. `THIRD-PARTY-LICENSES.txt`
  (see [Rust crates and npm packages](#rust-crates-and-npm-packages)) carries the license texts of
  QEMU and of everything linked into either build, including those the folders above lack (gvdb,
  libfdt and keycodemapdb on both; pcre2, libffi and proxy-libintl on macOS; the mingw-w64 and GCC
  runtimes on Windows), taken verbatim from the pinned sources in the QEMU source archive.
- **Windows data files**: the Windows app also keeps the data files (such as firmware images and
  keyboard maps) and license files of the QEMU for Windows 11.1.0 package by Stefan Weil
  (<https://qemu.weilnetz.de/w64/>, pinned in `scripts/windows/qemu-source-lock.json`). Its
  `qemu-system-x86_64.exe` is replaced by the build above and its DLLs are removed. The data files
  come from QEMU's source tree and are under the licenses of the projects they come from.

### UEFI firmware (edk2)

- **macOS**: the edk2 firmware images that QEMU 11.1.0 ships for 64-bit Arm
  (`edk2-aarch64-code.fd`, `edk2-arm-vars.fd`), unmodified, with QEMU's `edk2-licenses.txt`
  (in `Resources/qemu/licenses/`).
- **Windows**: the x86_64 OVMF firmware, rebuilt from edk2 `edk2-stable202408` (commit
  `b158dad150bf02879668f72ce306445250838201` of <https://github.com/tianocore/edk2>) with the
  patch in `scripts/firmware/ovmf/patches/` (see `scripts/firmware/ovmf/README.md`). Its license
  notices ship as `linux\qemu\share\edk2-x86_64-code.fd.licenses.txt`.
- **License**: BSD-2-Clause-Patent, with bundled components under their own permissive licenses
  (listed in the license files above).

### Xray-core

- **What**: Xray-core 26.11.9 (commit `676eaf66f8f05d4d558ee7a74b4736623d3feeb9` of
  <https://github.com/XTLS/Xray-core>), unmodified. Claude Manager runs it as a separate program
  to reach proxy servers whose protocol isn't SOCKS5. `scripts/xray/build.py` rebuilds it from
  the pinned source, byte for byte the same as XTLS's release (`scripts/xray/xray-lock.json`).
- **License**: Mozilla Public License 2.0. The Go modules compiled into it are listed with their
  licenses in `THIRD-PARTY-NOTICES.txt`.
- **In the app**: `LICENSE`, `SOURCE.txt` and `THIRD-PARTY-NOTICES.txt` in
  `Resources/xray-core/licenses/` (macOS) and `xray-core\licenses\` (Windows).
- **Source**: <https://github.com/XTLS/Xray-core/releases/tag/v26.11.9>.

### Debian packages

- **What**: unmodified Debian 13 (trixie) packages that the app installs into each account's
  Linux: Git, Perl, ncurses-term and their dependencies on both platforms
  (`scripts/linux-packages/arm64.json`, `scripts/linux-packages/amd64.json`), and on Windows also
  the packages the management bridge's setup installs (`scripts/windows/debian-guest-lock.json`).
  The lock files name every package and version.
- **License**: each package's own. Every package carries Debian's copyright file for it, which
  is installed as `/usr/share/doc/<package>/copyright`; the first-time setup packages also ship
  those files unpacked in a `copyright/` folder next to them.
- **Source**: the Debian archive, with every version kept at <https://snapshot.debian.org/>.

### Debian cloud images

- **What**: the Linux base image every account starts from. The app downloads it from this
  repository's GitHub Releases (`linux-image-<version>`), where the official Debian 13
  `genericcloud` images for arm64 and amd64 are published unmodified. The current version,
  `20261021-2638`, is pinned in `scripts/linux-packages/arm64.json` and `amd64.json`; the
  originals are at <https://cloud.debian.org/images/cloud/trixie/20261021-2638/>.
- **License**: Debian is made of free software under many licenses. Each package's copyright
  file is in the image under `/usr/share/doc/<package>/copyright`, and Debian publishes a manifest
  of the packages in each image next to it.
- **Source**: the Debian archive and <https://snapshot.debian.org/>, for the package versions in
  the image's manifest. The images are built with Debian's own tools,
  <https://salsa.debian.org/cloud-team/debian-cloud-images>.

### Microsoft components (Windows)

The Windows installer runs Microsoft's Visual C++ Redistributable (`vc_redist.x64.exe`) and the
Microsoft Edge WebView2 Runtime bootstrapper, unmodified, under Microsoft's license terms
(`scripts/windows/windows-prerequisites-lock.json`).

### Rust crates and npm packages

The programs are built from Rust crates and the app's interface from npm packages, fetched at
build time from crates.io and the npm registry under their own licenses. The exact versions are
in `Cargo.lock` and `apps/desktop/pnpm-lock.yaml`.

- **License texts**: `THIRD-PARTY-LICENSES.txt` gives, for every crate compiled into a program the
  releases ship (for macOS, Windows and the Linux programs) and every npm package the interface
  pulls in at run time, its name, version and license with the license and notice files the
  package carries, followed by those of the Rust standard library and of musl libc. It starts with
  Claude Manager's own `LICENSE` and `NOTICE`, then QEMU and every library and runtime linked into
  it on either platform. `scripts/release/licenses.py` writes it from `cargo tree`, the crate
  sources, `node_modules` and the QEMU sources `scripts/release/qemu_source.py` verifies, and stops
  on a license it does not know or a source it does not have.
- **In the app**: `Claude Manager.app/Contents/Resources/THIRD-PARTY-LICENSES.txt`, next to
  `LICENSE` and `NOTICE` (macOS). The Windows installer carries no copy; every release publishes
  the file, and Settings › About and diagnostics › Open source licenses opens it on either system.

- Nearly all of them are under permissive licenses: MIT, Apache-2.0, BSD, ISC, Zlib,
  Unicode-3.0, BSL-1.0, 0BSD, CC0-1.0 or the Unlicense, often as a choice of several.
- A few Rust crates are under the Mozilla Public License 2.0 (`cssparser`, `cssparser-macros`,
  `selectors`, `dtoa-short` and `option-ext`). They are used unmodified, and their source is on
  crates.io.
- The Linux programs that run inside each account (`cm-guest-bridge`, `cm-desktop-display`) are
  linked statically with musl libc (MIT).
- `cm-desktop-display` speaks PulseAudio's protocol, so that the apps in an account's Linux have
  sound, with the `pulseaudio` crate (MIT), a native implementation of its own. No code of
  PulseAudio itself (LGPL) is included or installed for it.

## Written offer for source code

Some software the app ships, or earlier releases shipped, unmodified is under the GNU GPL or LGPL,
and its source does not come with the app or the release:

- the Debian packages in each account's Linux: those in the Debian cloud images the releases
  publish (`linux-image-<version>`) and those the app installs
  ([Debian packages](#debian-packages), [Debian cloud images](#debian-cloud-images));
- the LGPL parts of the Chromium-based browser core that releases up to v0.1.62 included, such as
  FFmpeg (`third_party/ffmpeg` in Chromium's source).

For at least three years after a release was last offered for download, the Claude Manager
maintainers will give anyone who asks the complete corresponding source code of these components
as that release ships them, free of charge as a download. Ask by opening an issue at
<https://github.com/zoefix/claude-manager/issues> that names the release and the component.

The same sources are available upstream:

- **Debian**: the image `20261021-2638` lists its packages and versions in the manifest Debian
  publishes next to it, <https://cloud.debian.org/images/cloud/trixie/20261021-2638/>; the lock
  files under `scripts/linux-packages/` and `scripts/windows/debian-guest-lock.json` list the
  packages the app installs. Every version of every package's source is kept at
  <https://snapshot.debian.org/> (`https://snapshot.debian.org/binary/<package>/` leads from a
  package to its source) and can be browsed at <https://sources.debian.org/>.
- **Browser core** (releases up to v0.1.62): the Chromium release that
  `scripts/browser/source-lock.json` pins at the release's tag, with the changes in
  `scripts/browser/` there. For v0.1.62: Chromium 158.0.8127.108, the official release archive
  <https://commondatastorage.googleapis.com/chromium-browser-official/chromium-158.0.8127.108.tar.xz>
  (or <https://chromium.googlesource.com/chromium/src> at revision
  `5ff9b21a37fbc784561076fb23670ae4694bb605`), with
  <https://github.com/zoefix/claude-manager/tree/v0.1.62/scripts/browser>.

## Trademarks and logos

The app shows the app icons of Claude Code, Codex, Gemini and Antigravity for the agents of this
computer that work in a crew (`apps/desktop/src/features/crew/people/icons/`), and the GitHub and
Google marks on the sign-in buttons (`apps/desktop/src/features/auth/MethodMark.tsx`). They belong
to their owners, aren't covered by the Apache-2.0 license, and are used only to name those
products.

Everywhere else the app names the agent of an account in words, beside which it draws marks of its
own (`apps/desktop/src/features/claudeChat/ProviderIcon.tsx`), never the companies' logos.
