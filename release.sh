#!/usr/bin/env bash
# Builds, signs and checks a release of Claude Manager. Nothing leaves this Mac unless --commit
# is given; then the release becomes v<version> on GitHub (zoefix/claude-manager), tagged at that
# commit of the public repository. Usage, the keys, the files and the checks: docs/release.md.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
prog=release.sh
openssl="${CM_RELEASE_OPENSSL:-/opt/homebrew/opt/openssl@3/bin/openssl}"
release_key="${CM_RELEASE_KEY:-$HOME/.local/share/claude-manager-release/updates/release-private.pem}"
windows_key="${CM_WINDOWS_RUNTIME_KEY:-$HOME/.local/share/claude-manager-release/windows/release-private.pem}"
windows_stage="${CM_WINDOWS_STAGE:-$root/target/windows-runtime-stage}"
windows_target="${CM_WINDOWS_TARGET_DIR:-$root/target/windows-readiness}"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
artifacts="${CM_RELEASE_ARTIFACTS:-$root/target/release-artifacts}"
platforms=(macos-arm64 windows-x64)

# shellcheck source=scripts/release/lib.sh
source "$root/scripts/release/lib.sh"
# shellcheck source=scripts/release/macos.sh
source "$root/scripts/release/macos.sh"
# shellcheck source=scripts/release/preflight.sh
source "$root/scripts/release/preflight.sh"
# shellcheck source=scripts/release/production.sh
source "$root/scripts/release/production.sh"
# shellcheck source=scripts/release/patches.sh
source "$root/scripts/release/patches.sh"

usage() {
    cat <<'EOF'
Usage: ./release.sh <version|patch|minor|major> [options]
       ./release.sh --check [--platform macos|windows|all]

  --platform macos|windows|all   what to build (default: all)
  --notes <notes.json>           release notes: {"zh-TW": "…", "zh-CN": "…", "en": "…"}
  --commit <sha>                 publish as v<version> on GitHub, tagging this commit of the
                                 public repository (asks before publishing)
  --rebuild                      build again even if this version's artifacts exist
  --yes                          with --commit: do not ask (needed when not run from a terminal)
  --dry-run                      everything but the GitHub writes, which are printed instead
  --without-notarization         macOS: ship the Developer ID app before Apple notarizes it; it is
                                 sent to Apple without waiting and not stapled (docs/release.md)

Without --commit or --dry-run the script bumps the version, builds, signs, notarizes and checks
the artifacts under target/release-artifacts/<version>/, writes the update pointers, and uploads
nothing. --check only lists what this Mac lacks to release, changing nothing.
EOF
    exit "${1:-2}"
}

artifact_name() {
    case $1 in
        macos-arm64) echo "Claude-Manager-$version-macos-arm64.zip" ;;
        windows-x64) echo "Claude-Manager-$version-windows-x64-setup.exe" ;;
    esac
}

is_target() {
    local target
    for target in "${targets[@]}"; do
        [[ $target == "$1" ]] && return 0
    done
    return 1
}

human() { awk -v bytes="$1" 'BEGIN { printf "%.1f MB", bytes / 1000000 }'; }

# ---- arguments ----

[[ $# -ge 1 ]] || usage
case $1 in -h | --help) usage 0 ;; esac
spec=$1
shift
choice=all notes_source="" commit="" rebuild=0 assume_yes=0 dry_run=0
if [[ $spec == --check ]]; then
    case ${1:-} in
        "") ;;
        --platform) [[ $# -eq 2 ]] || usage && choice=$2 ;;
        --platform=*) [[ $# -eq 1 ]] || usage && choice=${1#*=} ;;
        *) usage ;;
    esac
    case $choice in
        macos) targets=(macos-arm64) ;;
        windows) targets=(windows-x64) ;;
        all) targets=(macos-arm64 windows-x64) ;;
        *) die "--platform must be macos, windows or all" ;;
    esac
    [[ $(uname -s) == Darwin ]] || die "releases are built on the Mac"
    tmp="$(mktemp -d "${TMPDIR:-/tmp}/cm-release.XXXXXX")"
    trap 'rm -rf "$tmp"' EXIT
    trusted_keys="$(trusted_release_keys)"
    check_only "${targets[@]}"
    exit
fi
while (($#)); do
    case $1 in
        --platform) [[ $# -ge 2 ]] || usage && choice=$2 && shift ;;
        --platform=*) choice=${1#*=} ;;
        --notes) [[ $# -ge 2 ]] || usage && notes_source=$2 && shift ;;
        --notes=*) notes_source=${1#*=} ;;
        --commit) [[ $# -ge 2 ]] || usage && commit=$2 && shift ;;
        --commit=*) commit=${1#*=} ;;
        --rebuild) rebuild=1 ;;
        --yes) assume_yes=1 ;;
        --dry-run) dry_run=1 ;;
        --without-notarization) notarize_wait=0 ;;
        -h | --help) usage 0 ;;
        *) say "unknown option: $1" && usage ;;
    esac
    shift
done
case $choice in
    macos) targets=(macos-arm64) ;;
    windows) targets=(windows-x64) ;;
    all) targets=(macos-arm64 windows-x64) ;;
    *) die "--platform must be macos, windows or all" ;;
esac
if [[ -n $commit ]]; then
    commit="$(tr 'A-F' 'a-f' <<<"$commit")"
    [[ $commit =~ ^[0-9a-f]{40}$ ]] || die "--commit takes the public commit's full 40-character SHA"
fi
publishing=0
if [[ -n $commit ]] || ((dry_run)); then
    publishing=1
fi
if [[ -z $commit ]] && ((assume_yes)); then
    die "--yes only applies with --commit"
fi
if [[ -n $notes_source ]]; then
    [[ -f $notes_source ]] || die "no notes file at $notes_source"
fi

# ---- what this release is ----

[[ $(uname -s) == Darwin ]] || die "releases are built on the Mac"
need python3
current_version="$(py current "$root")"
version="$(py following "$current_version" "$spec")"
out="$artifacts/$version"
tag="v$version"
# Every release also carries the source of the QEMU the apps ship and the license texts of the
# Rust crates and npm packages in them (docs/release.md).
qemu_source_name="Claude-Manager-$version-qemu-source.tar.xz"
licenses_name="THIRD-PARTY-LICENSES.txt"

# Sign-in and the plugin store stay on the production server: the binaries must carry its URL,
# its key and the store's.
production_server "$root/justfile" ||
    die "the justfile's bundle-production recipe is not what scripts/release/production.sh expects"
[[ $production_repo == "$github_repo" ]] ||
    die "the justfile's bundle-production looks for updates in $production_repo, not $github_repo"
trusted_keys="$(trusted_release_keys)"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/cm-release.XXXXXX")"
trap 'rm -rf "$tmp"; patch_cleanup' EXIT
: >"$tmp/expected"
use_download_base
use_patch_overrides

# Stand-in artifacts let a dry run exercise the pointers and the GitHub steps (tests).
fake=0
if [[ ${CM_RELEASE_FAKE_ARTIFACTS:-} == 1 ]]; then
    ((dry_run)) || die "CM_RELEASE_FAKE_ARTIFACTS only applies to --dry-run"
    fake=1
    say "note: the artifacts are stand-ins; their contents are not checked"
fi

# ---- checks before anything changes ----

open_release_key

reuse=0
if ((publishing && !rebuild)) && [[ $version == "$current_version" ]]; then
    reuse=1
    for target in "${targets[@]}"; do
        name="$(artifact_name "$target")"
        [[ -f $out/$name && -f $out/$name.release.json ]] || reuse=0
    done
fi
((reuse || !fake)) || die "the stand-in artifacts of $version are not all in $out"

# What the build needs (scripts/release/preflight.sh), all of it before anything changes. Without
# notarytool's credentials a real run stops; a dry run builds the app and leaves it unnotarized.
((reuse)) || prerequisites "${targets[@]}"

# The bundled Xray-core (MPL-2.0) points at upstream's source of the pinned commit; it must still
# be there, unchanged, before a release carrying it goes out (docs/proxies.md).
check_xray_source() {
    local lock="$root/scripts/xray/xray-lock.json" url digest
    url="$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["source"]["url"])' "$lock")"
    digest="$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["source"]["sha256"])' "$lock")"
    if ! curl -fsSL --proto =https --max-time 600 -o "$tmp/xray-core-source" -- "$url"; then
        stop "upstream's Xray-core source is no longer at $url (docs/proxies.md)"
    elif [[ $(shasum -a 256 "$tmp/xray-core-source" | cut -d' ' -f1) != "$digest" ]]; then
        stop "$url no longer serves the pinned Xray-core source (docs/proxies.md)"
    fi
}

# The app installs Linux from the image release scripts/linux-packages pins, never the latest one;
# that release must be out before an app that needs it, or nobody could create an account.
check_pinned_image() {
    local target arch image_version url code check archive size served
    for target in "${targets[@]}"; do
        # Not inside $(...): macOS's bash 3.2 misreads a case there.
        case $target in macos-arm64) arch=arm64 ;; windows-x64) arch=amd64 ;; esac
        read -r _ _ image_version _ <<<"$(py pin "$root/scripts/linux-packages/$arch.json" "$arch")"
        url="$download_base/download/linux-image-$image_version/components-$target.json"
        code="$(fetch "$url" "$tmp/components-$target.json")"
        if [[ $code == 000 ]]; then
            unanswered "whether the Linux image $image_version is published for $target"
            continue
        elif [[ $code != 200 ]]; then
            stop "the Linux image $image_version is not published for $target ($url: HTTP $code); publish it first with scripts/release/linux-image.sh"
            continue
        fi
        check="$(mktemp -d "$tmp/components.XXXXXX")"
        open_document "$tmp/components-$target.json" "$check" >/dev/null
        read -r archive size <<<"$(py pinned-components "$check/payload.json" "$target" "$image_version" "$github_releases")"
        if ! served="$(served_size "$download_base/download/linux-image-$image_version/$archive")"; then
            unanswered "the size of the Linux image $archive"
        elif [[ $served != "$size" ]]; then
            stop "the Linux image $archive is not served at $size bytes"
        fi
    done
}

if ((publishing)); then
    if ((!dry_run && !assume_yes)) && [[ ! -t 0 ]]; then
        die "--commit asks before publishing; pass --yes when not run from a terminal"
    fi
    need curl
    ((dry_run)) || need gh
    say "Checking GitHub ($github_repo) before building"
    check_identity
    if [[ -n $commit ]]; then
        check_commit "$commit"
    else
        say "dry run: no --commit given, so no commit is checked"
    fi
    check_new_tag "$tag"
    release_state "$tag" "${commit:--}" >/dev/null
    check_xray_source
    check_pinned_image
fi

# ---- build and sign ----

sign() {
    local file=$1 target=$2 work
    work="$(mktemp -d "$tmp/sign.XXXXXX")"
    py payload "$version" "$target" "$file" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$work/payload.json"
    sign_document "$work/payload.json" "$file.release.json"
}

contains() { LC_ALL=C grep -q -a -F -- "$2" "$1" || die "$1 does not contain $3"; }

# The bundled Xray-core is the build scripts/xray/xray-lock.json pins, with its licenses.
check_xray() {
    local program=$1 platform=$2 licenses=$3 name
    python3 -I "$root/scripts/xray/build.py" verify "$program" "$platform" ||
        die "$program is not the pinned Xray-core build"
    for name in LICENSE SOURCE.txt THIRD-PARTY-NOTICES.txt; do
        [[ -s $licenses/$name ]] || die "the Xray-core licenses lack $name ($licenses)"
    done
}

check_binaries() {
    local daemon=$1 shell=$2
    contains "$daemon" "$production_url" "the production server URL"
    contains "$daemon" "${production_keys#* }" "the production server key"
    contains "$daemon" "${production_store_keys#* }" "the store key"
    contains "$daemon" "$signing_public" "the release key $signing_id"
    contains "$daemon" "cm-build: app updates from GitHub Releases" "update checks (CM_BUILD_UPDATE_REPO)"
    # The CSP's origin may be compiled into instructions instead of one stored string: on Windows
    # a 15-byte https://cmc.moe became two 8-byte immediates, "https://" and "/cmc.moe".
    contains "$shell" "${production_url#*://}" "the server's host in its CSP"
}

build_macos() {
    local app="$target_dir/release/bundle/macos/Claude Manager.app" zip
    zip="$out/$(artifact_name macos-arm64)"
    (cd "$root" && just bundle-production)
    [[ $(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist") == "$version" ]] ||
        die "the built app is not version $version"
    # --without-notarization sends the release's zip after the checks instead (follow_notarization).
    ((!notarize_wait)) || notarize_app "$app"
    rm -f "$zip"
    ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
    # The zip is the release. An app left in target/ stays registered with macOS, which may then
    # open it instead of the installed one.
    "$root/scripts/macos/app-registry.sh" forget "$app"
    rm -rf "$app"
    sign "$zip" macos-arm64
}

build_windows() {
    local csp release_dir dist setup assembly
    csp="$(cd "$root" && CM_BUILD_SERVER_URL="$production_url" just _server-csp)"
    (cd "$root/apps/desktop" && pnpm build)
    (cd "$root" && CARGO_TARGET_DIR="$windows_target" CM_BUILD_SERVER_URL="$production_url" \
        CM_BUILD_SERVER_KEYS="$production_keys" CM_BUILD_STORE_KEYS="$production_store_keys" \
        CM_BUILD_UPDATE_REPO="$production_repo" TAURI_CONFIG="$csp" \
        cargo xwin build --frozen --release --target x86_64-pc-windows-msvc \
        -p cm-cli -p cm-desktop -p cm-daemon -p cm-hostctl -p cm-plugin-host -p cm-plugin-cli \
        -p cm-runtime-service \
        --bins --features tauri/custom-protocol)
    release_dir="$windows_target/x86_64-pc-windows-msvc/release"
    check_binaries "$release_dir/cm-daemon.exe" "$release_dir/claude-manager.exe"
    dist="$root/target/windows-dist/release-$version"
    setup="$(artifact_name windows-x64)"
    mkdir -p "$dist"
    # package.py stages this build's programs into the folder it is given: a copy, so the
    # reviewed stage keeps only what was reviewed and no other branch's build is left in it.
    # cp keeps links as links, so a link in the stage could bring in any file; refuse it.
    # (Across volumes cp -c makes a full copy, which is only slower.)
    link="$(find "$windows_stage" -type l -print -quit)"
    [[ -z $link ]] || die "the reviewed Windows stage holds a symbolic link: $link"
    assembly="$dist/runtime-stage"
    rm -rf "$assembly"
    cp -cR "$windows_stage" "$assembly"
    python3 "$root/scripts/windows/package.py" "$assembly" --release "$release_dir" \
        --key "$windows_key" \
        --build-id "cm-windows-$version" --output "$dist/$setup"
    check_xray "$assembly/xray.exe" windows-amd64 "$assembly/xray-core/licenses"
    # Each copy is the size of the stage; only this release's is kept to look into. Never the
    # reviewed stage itself, wherever CM_WINDOWS_STAGE points, a folder holding it or one in it.
    local earlier stage_real earlier_real
    stage_real="$(cd "$windows_stage" && pwd -P)"
    for earlier in "$root"/target/windows-dist/release-*/runtime-stage; do
        [[ $earlier != "$assembly" && -d $earlier && ! -L $earlier && ! -L ${earlier%/*} ]] ||
            continue
        earlier_real="$(cd "$earlier" && pwd -P)"
        if [[ $earlier_real != "$stage_real" && $stage_real != "$earlier_real"/* &&
            $earlier_real != "$stage_real"/* ]]; then
            rm -rf "$earlier"
        fi
    done
    rm -f "$out/$setup"
    cp -c "$dist/$setup" "$out/$setup" 2>/dev/null || cp "$dist/$setup" "$out/$setup"
    sign "$out/$setup" windows-x64
}

if ((reuse)); then
    say "Using the artifacts already built for $version in $out"
else
    if [[ $version != "$current_version" ]]; then
        say "Setting the version to $version (was $current_version); if a build fails, run ./release.sh $version again"
        py set-version "$root" "$version"
        (cd "$root" && cargo update --workspace --offline --quiet)
    fi
    mkdir -p "$out"
    for target in "${targets[@]}"; do
        name="$(artifact_name "$target")"
        rm -f "$out/$name" "$out/$name.release.json"
    done
    for target in "${targets[@]}"; do
        case $target in
            macos-arm64) build_macos ;;
            windows-x64) build_windows ;;
        esac
    done
fi
# The QEMU source archive comes from target/qemu-source/ until a QEMU lock or patch changes; the
# license texts are written with each build, so they match the copy the macOS app carries.
if ((fake)); then
    [[ -f $out/$qemu_source_name && -f $out/$licenses_name ]] ||
        die "the stand-ins for $qemu_source_name and $licenses_name are not in $out"
else
    say "Assembling the QEMU source archive"
    python3 -I "$root/scripts/release/qemu_source.py" --cache "$target_dir/qemu-source" \
        build --output "$out/$qemu_source_name" >/dev/null
    python3 -I "$root/scripts/release/qemu_source.py" verify "$out/$qemu_source_name" >/dev/null ||
        die "$qemu_source_name does not hold the pinned QEMU sources"
    if ((!reuse)) || [[ ! -f $out/$licenses_name ]]; then
        python3 -I "$root/scripts/release/licenses.py" generate --qemu-cache "$target_dir/qemu-source" \
            --output "$out/$licenses_name" >/dev/null
    fi
fi

notes_name="Claude-Manager-$version-notes.json"
if [[ -n $notes_source ]]; then
    py notes "$notes_source" "$out/$notes_name" >/dev/null
fi
notes_file="-"
if [[ -f $out/$notes_name ]]; then
    notes_file="$out/$notes_name"
fi

# ---- checks of the artifacts ----

# What is inside each artifact; stand-ins skip this.
check_contents() {
    local target=$1 file=$2 work=$3
    case $target in
        macos-arm64)
            mkdir "$work/app"
            ditto -x -k "$file" "$work/app"
            local app="$work/app/Claude Manager.app"
            [[ -d $app ]] || die "$file holds no Claude Manager.app"
            codesign --verify --deep --strict "$app" || die "the app in $file does not verify"
            check_mac_signer "$app" dev.zoe.claude-manager
            python3 -I "$root/scripts/macos/check-signing.py" --hardened --team "$mac_team" "$app" ||
                die "the programs in $file are not signed the way notarization needs (above)"
            check_gatekeeper "$app"
            [[ $(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist") == dev.zoe.claude-manager ]] ||
                die "the app in $file has another bundle identifier"
            [[ $(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist") == "$version" ]] ||
                die "the app in $file is not version $version"
            python3 -I "$root/scripts/macos/check-macos-binary.py" app "$app" >/dev/null ||
                die "the app in $file holds binaries that need a newer macOS than it declares"
            check_binaries "$app/Contents/MacOS/cm-daemon" "$app/Contents/MacOS/claude-manager"
            # The 桌面版 helpers: <bundle>:<what its identifier adds to the app's>
            local entry name suffix helper
            for entry in Claude:desktop Chrome:chrome; do
                IFS=: read -r name suffix <<<"$entry"
                helper="$app/Contents/Helpers/$name.app"
                [[ -d $helper ]] || die "the app in $file has no $name 桌面版 helper"
                check_mac_signer "$helper" "dev.zoe.claude-manager.$suffix"
                [[ $(plutil -extract CFBundleShortVersionString raw -o - "$helper/Contents/Info.plist") == "$version" ]] ||
                    die "the $name 桌面版 helper in $file is not version $version"
                check_binaries "$app/Contents/MacOS/cm-daemon" "$helper/Contents/MacOS/claude-manager"
            done
            check_xray "$app/Contents/MacOS/xray" darwin-arm64 "$app/Contents/Resources/xray-core/licenses"
            # The license texts the app carries are this release's, with the app's own license.
            cmp -s "$app/Contents/Resources/$licenses_name" "$out/$licenses_name" ||
                die "the app in $file does not carry this release's $licenses_name"
            for name in LICENSE NOTICE; do
                cmp -s "$app/Contents/Resources/$name" "$root/$name" ||
                    die "the app in $file does not carry Claude Manager's $name"
            done
            ;;
        windows-x64)
            [[ $(head -c 2 "$file") == MZ ]] || die "$file is not a Windows program"
            ;;
    esac
}

# Checks one artifact and records "<size> <sha256> <keyId>" in $tmp/checked-<target>.
verify() {
    local target=$1 file work id facts
    file="$out/$(artifact_name "$target")"
    work="$(mktemp -d "$tmp/verify.XXXXXX")"
    id="$(open_document "$file.release.json" "$work")"
    facts="$(py check-payload "$work/payload.json" "$version" "$target" "$file")"
    if ((!fake)); then
        check_contents "$target" "$file" "$work"
    fi
    printf '%s %s\n' "$facts" "$id" >"$tmp/checked-$target"
}

for target in "${targets[@]}"; do
    verify "$target"
done
# --without-notarization: the checked zip, built now or before, goes to Apple on the side.
mac_record="$out/Claude-Manager-$version-macos-arm64-notarization.json"
if ((!notarize_wait && !fake)) && is_target macos-arm64; then
    follow_notarization "$out/$(artifact_name macos-arm64)" "$mac_record"
fi

# ---- update patches ----

# From the newest published versions that apply patches to this one; those an earlier run made from
# the same files and checked are used as they are (scripts/release/patches.sh).
for target in "${targets[@]}"; do
    release_patches "$target"
done
patch_cleanup

# ---- update pointers ----

# latest-<target>.json, which the app reads from the latest release: the release document as a
# `latest` document with the notes, signed with the same key.
make_pointer() {
    local target=$1 name work patches=-
    name="$(artifact_name "$target")"
    work="$(mktemp -d "$tmp/pointer.XXXXXX")"
    open_document "$out/$name.release.json" "$work" >/dev/null
    [[ ! -f $tmp/patches-$target.json ]] || patches="$tmp/patches-$target.json"
    py pointer "$work/payload.json" "$(notes_for "$target")" "$patches" "$work/latest.json"
    sign_document "$work/latest.json" "$out/latest-$target.json"
}

# Checks the pointer <file> for <platform> as the app does, optionally that it carries the notes
# <notes.json or ->; prints "<version> <file> <size> <sha256>".
pointer_facts() {
    local work
    work="$(mktemp -d "$tmp/check.XXXXXX")"
    open_document "$1" "$work" >/dev/null
    py pointer-facts "$work/payload.json" "$2" "${@:3}"
}

# The patches the pointer <file> for <platform> lists, checked as the app checks them: a line
# "<from> <file> <size> <sha256>" each.
pointer_patches() {
    local work
    work="$(mktemp -d "$tmp/check.XXXXXX")"
    open_document "$1" "$work" >/dev/null
    py pointer-patches "$work/payload.json" "$2"
}

# The patches made for <target>, as pointer_patches prints them.
made_patches() {
    [[ ! -f $tmp/patches-$1.txt ]] || cat "$tmp/patches-$1.txt"
}

# The notes each platform's pointer carries.
notes_for() {
    if [[ $1 == macos-arm64 ]]; then printf '%s\n' "$mac_notes_file"; else printf '%s\n' "$notes_file"; fi
}

# The first Developer ID release asks the users of the self-signed versions to reinstall the Mac
# app once (docs/release.md 〈從自簽換成 Developer ID〉): their apps cannot install it themselves.
# Only the macOS pointer and the release text carry it.
mac_notes_file=$notes_file
if ((publishing)) && is_target macos-arm64; then
    previous_version=""
    code="$(fetch "$download_base/latest/download/latest-macos-arm64.json" "$tmp/latest-macos-now.json")"
    if [[ $code == 200 ]]; then
        read -r previous_version _ <<<"$(pointer_facts "$tmp/latest-macos-now.json" macos-arm64)"
    fi
    mac_notes_file="$(mac_release_notes "$notes_file" "$previous_version" "$tmp/notes-macos.json")"
    [[ $mac_notes_file == "$notes_file" ]] ||
        say "note: the notes ask the users of $mac_self_signed_last and older to reinstall the Mac app once"
fi

rm -f "$out"/latest-*.json
for target in "${targets[@]}"; do
    make_pointer "$target"
    read -r size digest _ <"$tmp/checked-$target"
    [[ $(pointer_facts "$out/latest-$target.json" "$target" "$(notes_for "$target")") == "$version $(artifact_name "$target") $size $digest" ]] ||
        die "latest-$target.json does not describe $(artifact_name "$target")"
    [[ $(pointer_patches "$out/latest-$target.json" "$target") == "$(made_patches "$target")" ]] ||
        die "latest-$target.json does not list the patches made for $target"
done

# Every release carries a pointer per platform. The newest release so far must be older than this
# one, and a platform not built this time keeps its current pointer, copied over unchanged.
carried=()
if ((publishing)); then
    for platform in "${platforms[@]}"; do
        previous="$tmp/previous-$platform.json"
        code="$(fetch "$download_base/latest/download/latest-$platform.json" "$previous")"
        if [[ $code == 404 ]]; then
            is_target "$platform" ||
                stop "the latest release has no latest-$platform.json to carry over; release every platform (--platform all)"
            continue
        elif [[ $code != 200 ]]; then
            stop "could not read latest-$platform.json of the latest release (HTTP $code)"
            continue
        fi
        facts="$(pointer_facts "$previous" "$platform")"
        read -r previous_version _ <<<"$facts"
        if ! py older "$previous_version" "$version"; then
            stop "the latest release already offers $previous_version for $platform"
            continue
        fi
        if ! is_target "$platform"; then
            cp "$previous" "$out/latest-$platform.json"
            carried+=("$platform $previous_version")
        fi
    done
fi

# ---- the release's files ----

for target in "${targets[@]}"; do
    name="$(artifact_name "$target")"
    add_asset "$out/$name"
    add_asset "$out/$name.release.json"
    if [[ -f $tmp/patches-$target.txt ]]; then
        while read -r _ name _ _ <&3; do
            add_asset "$out/$name"
        done 3<"$tmp/patches-$target.txt"
    fi
done
for platform in "${platforms[@]}"; do
    if [[ -f $out/latest-$platform.json ]]; then
        add_asset "$out/latest-$platform.json"
    fi
done
add_asset "$out/$qemu_source_name"
add_asset "$out/$licenses_name"
names=()
for path in "${asset_paths[@]}"; do
    names+=("$(basename "$path")")
done
(cd "$out" && shasum -a 256 -- "${names[@]}") >"$tmp/sums"
mv "$tmp/sums" "$out/SHA256SUMS"
add_asset "$out/SHA256SUMS"
py body "$mac_notes_file" "$version" "$out/github-release.md"

say ""
say "Release $version ($out)"
for target in "${targets[@]}"; do
    read -r size digest id <"$tmp/checked-$target"
    say "  $target  $(artifact_name "$target")  $(human "$size")  sha256 $digest  signed by $id"
    if [[ -s $tmp/patches-$target.txt ]]; then
        while read -r from name size digest <&3; do
            say "    patch from $from  $name  $(human "$size")  sha256 $digest"
        done 3<"$tmp/patches-$target.txt"
    elif [[ -f $tmp/patches-$target.txt ]]; then
        say "    no patches"
    fi
done
if ((!notarize_wait)) && is_target macos-arm64; then
    if ((mac_notarized)); then
        say "    notarized by Apple"
    elif [[ -f $mac_record ]]; then
        say "    not notarized yet: Apple is checking submission $(python3 -I "$root/scripts/release/notary.py" recorded "$mac_record" | cut -d' ' -f1)"
    else
        say "    not notarized and not sent to Apple (above)"
    fi
fi
for entry in ${carried[@]+"${carried[@]}"}; do
    read -r platform previous_version <<<"$entry"
    say "  $platform  stays at $previous_version (its pointer is carried over)"
done
for name in "$qemu_source_name" "$licenses_name"; do
    read -r size digest <<<"$(py file-facts "$out/$name")"
    say "  $name  $(human "$size")  sha256 $digest"
done
if [[ $mac_notes_file != - ]]; then
    say "  notes: $(py languages "$mac_notes_file")"
else
    say "  notes: none"
fi
say "  files: ${names[*]} SHA256SUMS"
if ((!publishing)); then
    say "Nothing was uploaded. To publish on GitHub: ./release.sh $version --platform $choice --commit <public commit>"
    exit 0
fi

# ---- GitHub ----

# After publishing: the pointers come back from both public addresses the app may use, byte for
# byte, and verify; each artifact is served at its full size.
check_served() {
    local platform url target size
    for platform in "${platforms[@]}"; do
        [[ -f $out/latest-$platform.json ]] || continue
        for url in "$download_base/download/$tag/latest-$platform.json" \
            "$download_base/latest/download/latest-$platform.json"; do
            fetch_published "$url" "$tmp/served.json" || die "$url is not served"
            cmp -s "$tmp/served.json" "$out/latest-$platform.json" || die "$url serves another file"
            pointer_facts "$tmp/served.json" "$platform" >/dev/null
        done
    done
    for target in "${targets[@]}"; do
        read -r size _ <"$tmp/checked-$target"
        check_size "$download_base/download/$tag/$(artifact_name "$target")" "$size"
        [[ -f $tmp/patches-$target.txt ]] || continue
        while read -r _ name size _ <&3; do
            check_size "$download_base/download/$tag/$name" "$size"
        done 3<"$tmp/patches-$target.txt"
    done
    for name in "$qemu_source_name" "$licenses_name"; do
        size="$(wc -c <"$out/$name" | tr -d ' ')"
        check_size "$download_base/download/$tag/$name" "$size"
    done
    say "  the pointers, artifacts, patches, QEMU source and license texts are served from $download_base"
}

say ""
((!dry_run)) || say "Dry run: the GitHub steps of a real run"
state="$(release_state "$tag" "${commit:--}")"
stage_draft "$state" "$tag" "Claude Manager $version" "$out/github-release.md" \
    "${commit:-PUBLIC_COMMIT_SHA}" --latest=false
confirm "Publish $tag (${targets[*]}) as the latest release of $github_repo?" "$version" ||
    die "not confirmed; the draft stays on GitHub until it is published or deleted"
github_write release edit "$tag" --repo "$github_repo" --draft=false --latest

if ((dry_run)); then
    if [[ $download_base != "$github_releases" ]]; then
        check_served
    else
        say "  would check the tag, the latest release and the files served from $github_releases"
    fi
    say "Dry run: nothing was written to GitHub."
    exit 0
fi
check_assets "$tag" published "$commit"
check_tag "$tag" "$commit"
latest="$(latest_tag)" || unanswered "the latest release"
[[ $latest == "$tag" ]] || die "GitHub's latest release is not $tag"
check_served
say "Published $tag: $github_releases/tag/$tag"
