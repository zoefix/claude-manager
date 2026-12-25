# shellcheck shell=bash
# shellcheck disable=SC2034,SC2154 # the sourcing scripts set and read these variables
# What this Mac needs to build a release (docs/release.md 〈前置條件〉), sourced by release.sh
# after lib.sh and macos.sh. A build checks it before anything changes and stops on whatever is
# missing, all of it listed at once; `release.sh --check` only lists it. Callers set root, prog,
# dry_run, windows_stage and windows_key; checking=1 for --check.

checking=0
lacking=()
lack() { lacking+=("$*"); }

# What a real run cannot do without: --check lists it, a build stops on it (a dry run reports it
# and goes on).
trouble() {
    if ((checking)); then
        lack "$*"
    else
        stop "$*"
    fi
}

have() {
    command -v "$1" >/dev/null 2>&1 || lack "$1${2:+ ($2)}"
}

# The identity sign-app.sh signs with: the team's one Developer ID Application certificate, or
# CM_SIGN_IDENTITY, which a real run takes only when it names that certificate.
macos_identity() {
    local ids
    ids="$(developer_ids)"
    if [[ -n ${CM_SIGN_IDENTITY:-} ]]; then
        is_developer_id "$CM_SIGN_IDENTITY" ||
            trouble "CM_SIGN_IDENTITY is not a Developer ID Application certificate of team $mac_team, so the app cannot be notarized"
    elif [[ -z $ids ]]; then
        lack "the Developer ID Application certificate of team $mac_team in the keychain (docs/release.md 〈Developer ID 與公證〉)"
    elif [[ $ids == *$'\n'* ]]; then
        lack "one Developer ID Application certificate of team $mac_team: the keychain has several; name one with CM_SIGN_IDENTITY=<SHA-1>"
    fi
}

macos_prerequisites() {
    local tool
    for tool in just pnpm cargo cargo-zigbuild go ditto codesign plutil xcrun spctl; do have "$tool"; done
    macos_identity
    check_notary
    if [[ -n $notary_problem ]]; then
        if ((notarize_wait || checking)); then
            trouble "$notary_problem"
        else
            say "warning: the app will be signed but not sent to Apple: $notary_problem"
        fi
    fi
}

windows_prerequisites() {
    local tool
    for tool in pnpm cargo cargo-zigbuild zig go makensis; do have "$tool"; done
    have 7zz "7-Zip, for the update patches"
    (cd "$root" && rustup target list --installed 2>/dev/null) | grep -qx x86_64-unknown-linux-musl ||
        lack "the Rust target for the Windows release's Linux programs (rustup target add x86_64-unknown-linux-musl)"
    cargo xwin --version >/dev/null 2>&1 || lack "cargo-xwin"
    [[ -d $windows_stage && ! -L $windows_stage ]] ||
        lack "the reviewed Windows runtime stage at $windows_stage (docs/windows/BUILD.md; set CM_WINDOWS_STAGE)"
    (py private-file "$windows_key" "the Windows runtime signing key" "$root") 2>/dev/null ||
        lack "the Windows runtime signing key at $windows_key, a private file (600)"
}

# Checks what building <target>… needs; a build stops listing whatever is missing, --check adds
# it to what it found before.
prerequisites() {
    local target
    ((checking)) || lacking=()
    for target in "$@"; do
        case $target in
            macos-arm64) macos_prerequisites ;;
            windows-x64) windows_prerequisites ;;
        esac
    done
    if ((checking || ${#lacking[@]} == 0)); then
        return 0
    fi
    for target in "${lacking[@]}"; do say "  missing: $target"; done
    die "this Mac lacks what the release needs (above)"
}

# release.sh --check: everything this Mac needs to build, sign, notarize and publish <target>…,
# without building or changing anything. Exits 1 when something is missing.
check_only() {
    local target login
    checking=1 lacking=()
    say "Checking what this Mac needs to release ${*}"
    have python3
    if [[ ! -x $openssl ]] || ! "$openssl" version 2>/dev/null | grep -q '^OpenSSL 3'; then
        lack "OpenSSL 3 at $openssl (brew install openssl@3)"
    elif ! (open_release_key) 2>/dev/null; then
        lack "the release signing key at $release_key: a private file (600) whose public key the app trusts (docs/release.md 〈金鑰與身分〉)"
    fi
    prerequisites "$@"
    have gh "to publish on GitHub"
    have curl
    if command -v gh >/dev/null 2>&1; then
        if ! login="$(github_value user .login)"; then
            say "  note: GitHub did not answer, so who gh is signed in as could not be checked"
        elif [[ -z $login ]] || ! github_writer "$login"; then
            say "  note: gh is signed in as ${login:-no one}; publishing on GitHub needs one of ${github_identities[*]} (docs/release.md 〈金鑰與身分〉)"
        fi
    fi
    # Never missing: the release the app goes with keeps working.
    say "  note: $(python3 -I "$root/scripts/codex/bump.py" --behind 2>&1 | tail -n 1)"
    if ((${#lacking[@]} == 0)); then
        say "This Mac has everything a release of ${*} needs."
        return 0
    fi
    for target in "${lacking[@]}"; do say "  missing: $target"; done
    say "${#lacking[@]} missing (above)."
    return 1
}
