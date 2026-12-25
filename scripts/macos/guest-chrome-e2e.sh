#!/usr/bin/env bash
# Google Chrome and OpenAI's Codex in an account's Linux, end to end on a throwaway VM, beside the
# installed Claude Manager and without touching it (crates/cm-daemon/tests/desktop_real_vm.rs).
# Its data lives in $CM_CHAIN_HOME; the installed app's VM helper, QEMU and Linux bridge are only
# read, through links. Debug builds only: never `just install` or `just bundle`, never the
# production profile, and nothing is ever killed by name.
#
# Usage: guest-chrome-e2e.sh <step>
#   prepare  the data folder, and a copy of the installed app's base Linux image (read only)
#   build    the display program for Linux, the dev proxy and the harness (no VM)
#   opens    VM: a fresh account, Claude Desktop installed, opened, closed, opened again
#   chrome   VM: Google Chrome in the account of the last run (CM_CHAIN_FRESH=1 for a new one,
#            which replaces it)
#   codex    VM: OpenAI's Codex in accounts of its own, without a sign-in
#            (crates/cm-daemon/tests/desktop_real_vm/codex/mod.rs). One part of it: `codex setup`
#            (first: it makes the account), sign-in, talk, past (questions, pictures and closed
#            conversations), removal, proxy or plain (an account without Codex). `codex list`:
#            such an account by the daemon that `serve` runs, which may be an earlier version's;
#            `codex browser`: pages like a sign-in's in its browser. `codex link`: a person's
#            first steps there, with the proxy's share link in $CM_CHAIN_LINK; with the account
#            they made, `codex both`: Claude and Codex hand work to each other (CM_CHAIN_TRUSTED=1
#            for a folder Claude Code was told to trust before), `codex crew`: they lead and work
#            on goals of the crew, `codex without`: Claude is taken out and given back, and
#            `codex gone`: it is deleted, and nothing of it is kept.
#            `codex alone`: one with Codex alone, with a share link too. $CM_CHAIN_MEANWHILE runs
#            at moments worth a picture: asks (whether to trust the folder), changes (it asks
#            whether it may change a file), ten (whether the two go on), codex-leads,
#            claude-leads, without, again, alone
#   serve    VM: that account's daemon, until Ctrl-C or `stop`; without an account, the person
#            makes theirs in the app
#   app      the development app and its helpers, built (no VM)
#   vite     the frontend's development server on port 1420, for `run-app`
#   run-app  the development app, on the daemon `serve` runs
#   stop     asks `serve` to stop
#   disk     free space and what this run takes
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
export CM_CHAIN_HOME="${CM_CHAIN_HOME:-/Users/Shared/cmdev/h}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export PATH="$HOME/.cargo/bin:$PATH" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
export TMPDIR="/private/tmp/cmch/"
export CM_VMHELPER="$CM_CHAIN_HOME/chain/vm/MacOS/cm-vmhelper"
app="/Applications/Claude Manager.app/Contents"
display="$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/cm-desktop-display"
[[ -f $display ]] || display="$app/Resources/linux-desktop/cm-desktop-display"
export CM_CHAIN_DISPLAY="${CM_CHAIN_DISPLAY:-$display}"
# For proxies other than SOCKS5, which the person may give an account of theirs.
export CM_PROXY_CORE="${CM_PROXY_CORE:-$app/MacOS/xray}"
# This network rewrites plain DNS and does not reach the dev proxy's own DNS-over-HTTPS server.
export CM_CHAIN_SOCKS_ARGS="${CM_CHAIN_SOCKS_ARGS---doh-endpoint https://dns.google/dns-query}"
# A harness that is built already (`desktop_real_vm-<hash>`), run in place of building it.
harness_program="${CM_CHAIN_HARNESS:-}"
# Settings of another run must not leak into this one.
unset CM_HOME CM_PROFILE CM_RUNTIME CM_SECRETS CM_DAEMON_BIN CM_CHAIN_APP CM_CHAIN_REUSE

installed="$HOME/Library/Application Support/dev.zoe.claude-manager/components/linux"
# Kept free on the disk, and what a VM run may add.
keep_gb=8
vm_gb=10

die() {
  echo "$*" >&2
  exit 1
}

# Not in a home folder: account VMs share folders from there, and the run's keyring password
# lives in this one.
case "$CM_CHAIN_HOME" in
  "$HOME" | "$HOME"/*) die "CM_CHAIN_HOME must be outside the home folder: $CM_CHAIN_HOME" ;;
  /*) ;;
  *) die "CM_CHAIN_HOME must be absolute" ;;
esac

free_gb() {
  df -g /Users/Shared | awk 'NR == 2 { print $4 }'
}

need_space() {
  local free
  free="$(free_gb)"
  ((free >= keep_gb + $1)) || die "only ${free} GB free; this step wants $1 GB on top of the $keep_gb GB kept free"
}

folders() {
  local base
  base="$(dirname "$CM_CHAIN_HOME")"
  [[ -d $base ]] || mkdir -m 700 "$base"
  mkdir -p "$TMPDIR" "$CM_CHAIN_HOME/components"
  chmod 700 "$TMPDIR" "$CM_CHAIN_HOME" 2>/dev/null || true
}

harness() {
  if [[ -n $harness_program ]]; then
    [[ ${1:-} != --no-run ]] || return 0
    shift
    (cd crates/cm-daemon && RUST_MIN_STACK=8388608 exec "$harness_program" "$@")
    return
  fi
  cargo test -p cm-daemon --features fake --test desktop_real_vm "$@"
}

# <test name>
run_vm() {
  need_space "$vm_gb"
  folders
  [[ -f $CM_CHAIN_HOME/components/linux/current ]] || die "run the prepare step first"
  [[ -f $CM_CHAIN_DISPLAY ]] || die "run the build step first"
  ! lsof -nP -iTCP:"${CM_CHAIN_SOCKS_PORT:-21095}" -sTCP:LISTEN >/dev/null 2>&1 ||
    die "port ${CM_CHAIN_SOCKS_PORT:-21095} is taken; is another run still up?"
  harness -- --ignored --nocapture --exact "$1"
}

# <part>
codex() {
  case "$1" in
    setup) run_vm codex::sets_up_beside_claude_code ;;
    sign-in) run_vm codex::asks_to_sign_in_and_gives_up ;;
    talk) run_vm codex::talks_until_the_service_rests ;;
    past) run_vm codex::asks_and_keeps_what_was_said ;;
    removal) run_vm codex::goes_and_comes_back ;;
    proxy) run_vm codex::survives_a_proxy_that_goes_away ;;
    plain) run_vm codex::leaves_an_account_without_it_alone ;;
    list | browser | link | both | crew | without | alone | gone)
      [[ -S $CM_CHAIN_HOME/run/cm.sock ]] || die "start the serve step first"
      local test
      case "$1" in
        list) test=codex::lists_an_account_of_a_served_daemon ;;
        browser) test=codex::opens_pages_by_a_served_daemon ;;
        link) test=codex::begins_as_a_person_does ;;
        both) test=codex::hands_work_to_the_other_agent ;;
        crew) test=codex::works_in_the_crew ;;
        without) test=codex::gives_claude_up_and_takes_it_back ;;
        alone) test=codex::has_codex_alone_from_new_to_deleted ;;
        gone) test=codex::goes_with_all_that_was_kept ;;
      esac
      harness -- --ignored --nocapture --exact "$test"
      ;;
    *) die "no such part: $1" ;;
  esac
  echo "report $CM_CHAIN_HOME/chain/codex-$1.txt"
}

cd "$root"
case "${1:-}" in
  prepare)
    folders
    if [[ ! -f $CM_CHAIN_HOME/components/linux/current ]]; then
      [[ -f $installed/current ]] || die "the installed app has no base image at $installed"
      # A clone (APFS): next to no space, and the source is only read.
      cp -Rc "$installed" "$CM_CHAIN_HOME/components/"
    fi
    echo "base image $(cat "$CM_CHAIN_HOME/components/linux/current") in $CM_CHAIN_HOME"
    ;;
  build)
    need_space 5
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
      cargo build --release --target aarch64-unknown-linux-musl \
      -p cm-desktop-display --bin cm-desktop-display
    cargo build -p cm-instance --example dev_socks
    harness --no-run
    ;;
  opens)
    run_vm opens_claude_desktop_from_scratch_then_reuses_it
    ;;
  chrome)
    if [[ -z ${CM_CHAIN_FRESH:-} ]]; then
      [[ -f $CM_CHAIN_HOME/chain/state.json ]] || die "no account yet: run opens, or set CM_CHAIN_FRESH=1"
      export CM_CHAIN_REUSE=1
    fi
    run_vm google_chrome_is_the_accounts_browser
    echo "report $CM_CHAIN_HOME/chain/chrome-report.txt, pictures $CM_CHAIN_HOME/chain/frames/"
    ;;
  codex)
    if [[ -n ${2:-} ]]; then
      codex "$2"
      exit
    fi
    failed=()
    for part in setup sign-in talk past removal proxy plain; do
      scripts/macos/guest-chrome-e2e.sh codex "$part" || failed+=("$part")
    done
    ((${#failed[@]} == 0)) || die "not as expected: ${failed[*]}"
    ;;
  serve)
    run_vm serve_for_the_app
    ;;
  app)
    need_space 5
    # The development identifier, built in: never the installed app's.
    TAURI_CONFIG="$(cat apps/desktop/src-tauri/tauri.dev.conf.json)" cargo build -p cm-desktop
    scripts/macos/desktop-helper.sh dev "$CARGO_TARGET_DIR/debug/claude-manager"
    ;;
  vite)
    cd apps/desktop
    exec pnpm dev
    ;;
  run-app)
    program="$CARGO_TARGET_DIR/debug/claude-manager"
    [[ -x $program ]] || die "run the app step first"
    [[ -S $CM_CHAIN_HOME/run/cm.sock ]] || die "start the serve step first"
    lsof -nP -iTCP:1420 -sTCP:LISTEN >/dev/null 2>&1 || die "start the vite step first"
    # CM_DAEMON_BIN: the app must never start a daemon of its own here.
    CM_HOME="$CM_CHAIN_HOME" CM_PROFILE=dev CM_DAEMON_BIN=/usr/bin/false exec "$program"
    ;;
  stop)
    touch "$CM_CHAIN_HOME/chain/stop"
    ;;
  disk)
    echo "free: $(free_gb) GB (kept free: $keep_gb GB)"
    du -sh "$CM_CHAIN_HOME" "$CM_CHAIN_HOME-share" "$CARGO_TARGET_DIR" 2>/dev/null || true
    ;;
  *)
    sed -n '/^# Usage/,/^set /p' "$0" | sed '$d' >&2
    exit 2
    ;;
esac
