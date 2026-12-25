#!/usr/bin/env bash
# Publishes the Debian base images the app installs as the GitHub release linux-image-<version> of
# zoefix/claude-manager, which is never the latest release. Downloads the images
# scripts/linux-packages pins, checks them against Debian's SHA512SUMS and signs one components
# manifest per platform with the release key. Usage and the files: docs/release.md.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=linux-image.sh
openssl="${CM_RELEASE_OPENSSL:-/opt/homebrew/opt/openssl@3/bin/openssl}"
release_key="${CM_RELEASE_KEY:-$HOME/.local/share/claude-manager-release/updates/release-private.pem}"
debian_base="https://cloud.debian.org/images/cloud"
platforms=(macos-arm64 windows-x64)

# shellcheck source=scripts/release/lib.sh
source "$root/scripts/release/lib.sh"

usage() {
    cat <<'EOF'
Usage: scripts/release/linux-image.sh [options]

  --commit <sha>   tag this commit of the public repository (default: its default branch)
  --work <dir>     download folder (default: target/linux-image-release/<image version>)
  --yes            do not ask before publishing (needed when not run from a terminal)
  --dry-run        everything but the GitHub writes, which are printed instead

Publishes the Debian images pinned in scripts/linux-packages/{arm64,amd64}.json as the GitHub
release linux-image-<image version>, with a signed components manifest per platform.
EOF
    exit "${1:-2}"
}

arch_of() {
    case $1 in
        macos-arm64) echo arm64 ;;
        windows-x64) echo amd64 ;;
    esac
}

commit="" work="" assume_yes=0 dry_run=0
while (($#)); do
    case $1 in
        --commit) [[ $# -ge 2 ]] || usage && commit=$2 && shift ;;
        --commit=*) commit=${1#*=} ;;
        --work) [[ $# -ge 2 ]] || usage && work=$2 && shift ;;
        --work=*) work=${1#*=} ;;
        --yes) assume_yes=1 ;;
        --dry-run) dry_run=1 ;;
        -h | --help) usage 0 ;;
        *) say "unknown option: $1" && usage ;;
    esac
    shift
done
if [[ -n $commit ]]; then
    commit="$(tr 'A-F' 'a-f' <<<"$commit")"
    [[ $commit =~ ^[0-9a-f]{40}$ ]] || die "--commit takes the public commit's full 40-character SHA"
fi
need python3
need curl
((dry_run)) || need gh

tmp="$(mktemp -d "${TMPDIR:-/tmp}/cm-linux-image.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
: >"$tmp/expected"
use_download_base

# ---- the pinned images ----

image_version="" debian_release=""
for platform in "${platforms[@]}"; do
    arch="$(arch_of "$platform")"
    pinned="$(py pin "$root/scripts/linux-packages/$arch.json" "$arch")"
    read -r release name pinned_version manifest_sha512 <<<"$pinned"
    if [[ -n $image_version ]] && [[ $pinned_version != "$image_version" || $release != "$debian_release" ]]; then
        die "scripts/linux-packages pins different images per architecture ($debian_release $image_version, $release $pinned_version)"
    fi
    image_version=$pinned_version debian_release=$release
    printf '%s %s\n' "$name" "$manifest_sha512" >"$tmp/pin-$platform"
done
tag="linux-image-$image_version"
work="${work:-$root/target/linux-image-release/$image_version}"
source_url="$debian_base/$debian_release/$image_version"
source_proto="=https"
if [[ -n ${CM_RELEASE_DEBIAN_BASE:-} ]]; then
    ((dry_run)) || die "CM_RELEASE_DEBIAN_BASE only applies to --dry-run"
    source_url="${CM_RELEASE_DEBIAN_BASE%/}/$debian_release/$image_version"
    source_proto="=http,https"
fi

trusted_keys="$(trusted_release_keys)"
open_release_key

if ((!dry_run && !assume_yes)) && [[ ! -t 0 ]]; then
    die "this script asks before publishing; pass --yes when not run from a terminal"
fi
say "Checking GitHub ($github_repo)"
check_identity
if [[ -n $commit ]]; then
    check_commit "$commit"
fi
check_new_tag "$tag"
release_state "$tag" "${commit:--}" >/dev/null

# ---- download and check ----

progress=(-sS)
if [[ -t 2 ]]; then
    progress=(--progress-bar)
fi

debian_download() {
    curl -fL "${progress[@]}" --proto "$source_proto" --proto-redir "$source_proto" --retry 3 \
        --max-time 7200 "$@"
}

# Downloads <file> from Debian's folder for this version into the work folder, resuming a
# partial download once.
fetch_image() {
    local path="$work/$1"
    [[ ! -f $path ]] || return 0
    say "Downloading $source_url/$1"
    if ! debian_download -C - -o "$path.part" -- "$source_url/$1"; then
        rm -f "$path.part"
        debian_download -o "$path.part" -- "$source_url/$1" || die "could not download $source_url/$1"
    fi
    mv "$path.part" "$path"
}

mkdir -p "$work"
# Debian does not sign SHA512SUMS. It is fetched fresh over HTTPS and must still list the image
# manifest the package lock pinned, so it is the folder the packages were resolved against.
rm -f "$work/SHA512SUMS"
curl -fsSL --proto "$source_proto" --proto-redir "$source_proto" --max-time 120 --max-filesize 1048576 \
    -o "$work/SHA512SUMS" -- "$source_url/SHA512SUMS" || die "could not download $source_url/SHA512SUMS"

issued="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
summary=()
manifests=()
for platform in "${platforms[@]}"; do
    arch="$(arch_of "$platform")"
    read -r name manifest_sha512 <"$tmp/pin-$platform"
    base="$name-$image_version"
    [[ $(py sums "$work/SHA512SUMS" "$base.json") == "$manifest_sha512" ]] ||
        die "Debian's SHA512SUMS no longer lists the image manifest scripts/linux-packages/$arch.json pins"
    archive="$base.tar.xz"
    archive_sha512="$(py sums "$work/SHA512SUMS" "$archive")"
    raw_expected="$(py sums "$work/SHA512SUMS" "$base.raw")"
    fetch_image "$archive"
    facts="$(py digests "$work/$archive")"
    read -r size _ sha512 <<<"$facts"
    if [[ $sha512 != "$archive_sha512" ]]; then
        rm -f "$work/$archive"
        die "$archive is not the file Debian's SHA512SUMS lists; it was deleted, run again"
    fi
    say "Reading disk.raw out of $archive as the app does"
    raw_facts="$(py raw-sha512 "$work/$archive")"
    read -r raw raw_size <<<"$raw_facts"
    [[ $raw == "$raw_expected" ]] || die "the disk.raw in $archive is not the $base.raw Debian's SHA512SUMS lists"

    url="$github_releases/download/$tag/$archive"
    manifest="$work/components-$platform.json"
    py components "$platform" "$image_version" "$image_version" "$debian_release" "$name" "$url" \
        "$size" "$sha512" "$raw" "$issued" "$tmp/components-$platform"
    sign_document "$tmp/components-$platform" "$manifest"
    check="$(mktemp -d "$tmp/check.XXXXXX")"
    open_document "$manifest" "$check" >/dev/null
    py check-components "$check/payload.json" "$platform" "$image_version" "$url" "$size" "$sha512" "$raw" >/dev/null
    add_asset "$work/$archive"
    manifests+=("$manifest")
    printf '%s %s\n' "$archive" "$size" >"$tmp/served-$platform"
    summary+=("  $platform  $archive  $size bytes  disk.raw $raw_size bytes  sha512 ${sha512:0:16}…  raw ${raw:0:16}…")
done
for manifest in "${manifests[@]}"; do
    add_asset "$manifest"
done

cat >"$tmp/body.md" <<EOF
The Debian $debian_release genericcloud images $image_version that Claude Manager installs as each account's Linux, unchanged from $debian_base/$debian_release/$image_version/, with the component manifests the app reads (signed with the release key).

This is not an app release. Debian's sources for these images: https://snapshot.debian.org/
EOF

say ""
say "Linux image $image_version ($work), signed by $signing_id"
for line in "${summary[@]}"; do
    say "$line"
done

# ---- GitHub ----

# After publishing: the manifests come back byte for byte and verify; the images are served at
# their full size.
check_served() {
    local platform url archive size check
    for platform in "${platforms[@]}"; do
        url="$download_base/download/$tag/components-$platform.json"
        fetch_published "$url" "$tmp/served.json" || die "$url is not served"
        cmp -s "$tmp/served.json" "$work/components-$platform.json" || die "$url serves another file"
        check="$(mktemp -d "$tmp/check.XXXXXX")"
        open_document "$tmp/served.json" "$check" >/dev/null
        read -r archive size <"$tmp/served-$platform"
        check_size "$download_base/download/$tag/$archive" "$size"
    done
    say "  the manifests and images are served from $download_base"
}

say ""
((!dry_run)) || say "Dry run: the GitHub steps of a real run"
previous_latest="$(latest_tag)" || unanswered "the latest release"
state="$(release_state "$tag" "${commit:--}")"
stage_draft "$state" "$tag" "Linux image $image_version" "$tmp/body.md" "${commit:--}" \
    --prerelease --latest=false
confirm "Publish $tag on $github_repo (a pre-release, never the latest release)?" "$image_version" ||
    die "not confirmed; the draft stays on GitHub until it is published or deleted"
# Publishing a draft makes it the latest release unless told otherwise.
github_write release edit "$tag" --repo "$github_repo" --draft=false --prerelease --latest=false

if ((dry_run)); then
    if [[ $download_base != "$github_releases" ]]; then
        check_served
    else
        say "  would check the tag, that the latest release is still ${previous_latest:-the same}, and the files served"
    fi
    say "Dry run: nothing was written to GitHub."
    exit 0
fi
check_assets "$tag" published "${commit:--}"
check_tag "$tag" "${commit:--}"
if ! latest="$(latest_tag)"; then
    die "GitHub did not answer, so it is not known whether $tag became the latest release, which it must not be: check on GitHub${previous_latest:+, and make $previous_latest the latest again if so}"
fi
if [[ $latest == "$tag" ]]; then
    if [[ -n $previous_latest ]]; then
        github_write release edit "$previous_latest" --repo "$github_repo" --latest
    fi
    die "GitHub made $tag the latest release${previous_latest:+; $previous_latest was made the latest again}"
fi
check_served
say "Published $tag: $github_releases/tag/$tag"
