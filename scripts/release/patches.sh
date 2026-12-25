# shellcheck shell=bash
# shellcheck disable=SC2034,SC2154 # the sourcing scripts set and read these variables
# App update patches (docs/release.md 〈增量更新〉), sourced after lib.sh by release.sh and
# scripts/release/make-patch.sh: making and checking one patch and, for release.sh, choosing the
# published versions to make them from and which patches of an earlier run to use as they are.
# Callers set root, target_dir, version (the version the patches lead to) and fake, and source
# macos.sh; release.sh also sets tmp, out, artifacts, commit, reuse, publishing, dry_run and
# trusted_keys, opens the release key, and runs patch_cleanup on exit.

# The first version on each platform that patches are made from. macOS: the first whose app applies
# them. Windows: the first without the browser core. An update from an older release removes the core's
# 1,180 files, and a patch renames each one in place before it deletes any; the full setup program
# deletes them where they are. Empty: the platform gets no patches.
patch_since_macos_arm64=0.1.55
patch_since_windows_x64=0.1.63
# How many of the newest published versions patches are made from (helper.py's PATCH_SOURCES).
patch_source_count=3

app_bundle="Claude Manager.app"
patch_tool=""
windows_patch_tool=""
patch_scratch=""
patch_package="$root/scripts/windows/patch_package.py"

# <platform>'s first version that patches are made from; nothing when it gets none.
patch_since() {
    local since=""
    case $1 in
        macos-arm64) since=${CM_RELEASE_PATCH_SINCE-$patch_since_macos_arm64} ;;
        windows-x64) since=${CM_RELEASE_PATCH_SINCE-$patch_since_windows_x64} ;;
    esac
    [[ -z $since || $since == - ]] || printf '%s\n' "$since"
}

# A dry run may choose the patches' versions from stand-ins (tests): CM_RELEASE_PATCH_SINCE
# replaces both platforms' first version (- for none), CM_RELEASE_PATCH_TAGS the releases GitHub
# lists.
use_patch_overrides() {
    local name
    for name in CM_RELEASE_PATCH_SINCE CM_RELEASE_PATCH_TAGS; do
        [[ -z ${!name+set} ]] || ((dry_run)) || die "$name only applies to --dry-run"
    done
}

# This run's folder for unpacked apps and downloads, under $target_dir/release-patches/: each app
# unpacks to over a gigabyte, and $TMPDIR may be on the system disk.
patch_begin() {
    [[ -z $patch_scratch ]] || return 0
    mkdir -p "$target_dir/release-patches"
    patch_scratch="$(mktemp -d "$target_dir/release-patches/run.XXXXXX")"
}

# Removes <folder>, also when an unpacked app made parts of it read-only.
remove_tree() {
    rm -rf "$1" 2>/dev/null || { chmod -R u+w "$1" && rm -rf "$1"; }
}

patch_cleanup() {
    [[ -n ${patch_scratch:-} ]] || return 0
    remove_tree "$patch_scratch" || say "could not remove $patch_scratch"
    rmdir "${patch_scratch%/*}" 2>/dev/null || true
    patch_scratch=""
}

# Builds cm-patch from this tree, once per run.
build_patch_tool() {
    [[ -z $patch_tool ]] || return 0
    need cargo
    say "Building cm-patch"
    (cd "$root" && CARGO_TARGET_DIR="$target_dir" cargo build --release --frozen --quiet -p cm-patch) ||
        die "could not build cm-patch"
    patch_tool="$target_dir/release/cm-patch"
    [[ -x $patch_tool ]] || die "cargo built no $patch_tool"
}

# Builds the cm-patch a Windows patch's setup program carries, and checks the tools that make
# one, once per run.
build_windows_patch_tool() {
    [[ -z $windows_patch_tool ]] || return 0
    need 7zz "7-Zip reads the Windows setup programs"
    need makensis
    cargo xwin --version >/dev/null 2>&1 || die "cargo-xwin is missing"
    say "Building cm-patch for Windows"
    (cd "$root" && CARGO_TARGET_DIR="$target_dir" cargo xwin build --release --frozen --quiet \
        --target x86_64-pc-windows-msvc -p cm-patch) || die "could not build cm-patch for Windows"
    windows_patch_tool="$target_dir/x86_64-pc-windows-msvc/release/cm-patch.exe"
    [[ -f $windows_patch_tool ]] || die "cargo built no $windows_patch_tool"
}

# Unpacks the app of version <version> from <zip> into the empty folder <dir>.
unpack_app() {
    local zip=$1 dir=$2 wanted=$3 app="$2/$app_bundle" plist
    ditto -x -k --noqtn "$zip" "$dir" || die "could not unpack $zip"
    [[ -d $app && ! -L $app ]] || die "$zip holds no $app_bundle"
    plist="$app/Contents/Info.plist"
    [[ $(plutil -extract CFBundleIdentifier raw -o - "$plist" 2>/dev/null) == dev.zoe.claude-manager ]] ||
        die "the app in $zip has another bundle identifier"
    [[ $(plutil -extract CFBundleShortVersionString raw -o - "$plist" 2>/dev/null) == "$wanted" ]] ||
        die "the app in $zip is not version $wanted"
}

# Makes <out file>, the patch from <from>'s artifact <old> to $version's <new>, and checks it.
# Needs patch_begin and build_patch_tool (and for Windows build_windows_patch_tool) first; any
# failure ends the run. <platform> <from> <old> <new> <out file>
make_patch() {
    case $1 in
        macos-arm64) make_macos_patch "$@" ;;
        windows-x64) make_windows_patch "$@" ;;
        *) die "nothing makes $1 patches" ;;
    esac
}

# The patch from the app of <from> in <old zip> to the app of $version in <new zip>: applied to
# the old app the way the app applies it, it must make the new one exactly, which must verify
# and (stand-ins aside) be signed with the team's Developer ID. Patches carry no extended
# attributes, so the new app may have none but the ones macOS adds. No patch is made (and none
# written) when the old app would refuse the new one's signature, as the apps signed by the
# earlier self-signed certificate refuse every Developer ID release: they install it by hand.
make_macos_patch() {
    local platform=$1 from=$2 old_zip=$3 new_zip=$4 patch=$5 work summary size
    work="$(mktemp -d "$patch_scratch/patch.XXXXXX")"
    mkdir "$work/old" "$work/new" "$work/applied"
    unpack_app "$old_zip" "$work/old" "$from"
    unpack_app "$new_zip" "$work/new" "$version"
    if ! accepts_update "$work/old/$app_bundle" "$work/new/$app_bundle"; then
        say "note: the app of $from would refuse $version's signature, so it cannot install a patch either; none is made from it"
        rm -f "$patch"
        remove_tree "$work"
        return 0
    fi
    xattr -r -s "$work/new/$app_bundle" >"$work/xattrs" ||
        die "could not list the extended attributes of the app in $new_zip"
    awk -F': ' '$NF != "com.apple.provenance" && $NF != "com.apple.quarantine"' "$work/xattrs" >"$work/unexpected"
    if [[ -s $work/unexpected ]]; then
        say "$(head -n 5 "$work/unexpected")"
        die "the app in $new_zip has extended attributes a patch cannot carry (above)"
    fi
    summary="$("$patch_tool" create --platform "$platform" --from "$from" --to "$version" \
        --old "$work/old/$app_bundle" --new "$work/new/$app_bundle" --out "$work/patch")" ||
        die "cm-patch could not make the patch from $from to $version"
    "$patch_tool" check --platform "$platform" --from "$from" --to "$version" \
        --old "$work/old/$app_bundle" --new "$work/new/$app_bundle" --patch "$work/patch" \
        --into "$work/applied/$app_bundle" >/dev/null ||
        die "the patch from $from does not make the app of $version"
    remove_tree "$work/old"
    remove_tree "$work/new"
    codesign --verify --deep --strict "$work/applied/$app_bundle" ||
        die "the app the patch from $from makes does not verify"
    if ((!fake)); then
        check_mac_signer "$work/applied/$app_bundle" dev.zoe.claude-manager
    fi
    rm -f "$patch"
    mv "$work/patch" "$patch"
    remove_tree "$work"
    size="$(wc -c <"$patch" | tr -d ' ')"
    say "  $(basename "$patch"): $size bytes, checked (cm-patch: $summary)"
}

# The setup program that patches an installation of <from> (setup program <old setup>) into
# $version (<new setup>). Both releases are unpacked to exactly their signed inventories
# (scripts/windows/patch_package.py). The patch must make the new release from the old one both
# ways cm-patch applies it: as a new folder, and in place on a copy of the old one with the
# setup program's own steps (stage, swap with the control files last, then clear the folders that
# emptied). The setup program is built around it and must carry it, cm-patch and the new runtime
# service unchanged.
make_windows_patch() {
    local platform=$1 from=$2 old_setup=$3 new_setup=$4 patch=$5 work summary size last
    local common=(--platform "$platform" --from "$from" --to "$version")
    work="$(mktemp -d "$patch_scratch/patch.XXXXXX")"
    python3 -I "$patch_package" unpack "$old_setup" "$work/old" --version "$from" >/dev/null ||
        die "could not unpack the Windows release $from from $old_setup"
    python3 -I "$patch_package" unpack "$new_setup" "$work/new" --version "$version" >/dev/null ||
        die "could not unpack the Windows release $version from $new_setup"
    summary="$("$patch_tool" create "${common[@]}" --old "$work/old" --new "$work/new" --out "$work/cmpatch")" ||
        die "cm-patch could not make the patch from $from to $version"
    "$patch_tool" check "${common[@]}" --old "$work/old" --new "$work/new" --patch "$work/cmpatch" \
        --into "$work/applied" >/dev/null ||
        die "the patch from $from does not make the release $version"
    remove_tree "$work/applied"
    mv "$work/old" "$work/installed"
    last="$(python3 -I "$patch_package" last)"
    if ! "$patch_tool" stage "${common[@]}" --patch "$work/cmpatch" --dir "$work/installed" --tag 0 >/dev/null ||
        ! "$patch_tool" swap "${common[@]}" --patch "$work/cmpatch" --dir "$work/installed" --tag 0 \
            --last "$last" >/dev/null; then
        die "the patch from $from does not update an installation of $from in place"
    fi
    python3 -I "$patch_package" prune "$work/installed" || die "could not clear the folders the patch from $from emptied"
    diff -r -q "$work/installed" "$work/new" >/dev/null ||
        die "the patch from $from updates an installation in place into something other than $version"
    remove_tree "$work/installed"
    python3 -I "$patch_package" build --new "$work/new" --from "$from" --to "$version" \
        --patch "$work/cmpatch" --tool "$windows_patch_tool" --output "$work/patch.exe" >/dev/null ||
        die "could not build the setup program of the patch from $from"
    rm -f "$patch"
    mv "$work/patch.exe" "$patch"
    remove_tree "$work"
    size="$(wc -c <"$patch" | tr -d ' ')"
    say "  $(basename "$patch"): $size bytes, checked (cm-patch: $summary)"
}

# ---- release.sh: the versions to make patches from ----

# A publishing run stops on it (a dry run reports it and goes on); a local run only notes it.
# Patches made before then stay in $out even when this run leaves them out: the next may use them.
patch_trouble() {
    patch_doubt=1
    if ((publishing)); then
        stop "$*"
    else
        say "note: $*"
    fi
}

# The pointer <tag> published for <platform>, verified as the app verifies it: prints
# "<version> <file> <size> <sha256>", or returns 1 when it cannot be read or does not verify and
# 2 without an answer.
tag_pointer() {
    local url="$download_base/download/$1/latest-$2.json" work code
    work="$(mktemp -d "$tmp/source.XXXXXX")" || return 1
    code="$(fetch "$url" "$work/latest.json")"
    [[ $code != 000 ]] || return 2
    if [[ $code != 200 ]]; then
        say "$url: HTTP $code"
        return 1
    fi
    (open_document "$work/latest.json" "$work" >/dev/null) || return 1
    py pointer-facts "$work/payload.json" "$2" || return 1
}

# Writes the versions to make <platform>'s patches from to $tmp/patch-sources-<platform>, newest
# first, and "<file> <size> <sha256>" of each one's artifact to
# $tmp/patch-source-<platform>-<version>: the newest versions from patch_since on that the
# published releases' pointers name (a release that did not build the platform names an older one).
choose_patch_sources() {
    local platform=$1 since listed tags=() tag facts failed named file size digest last="" found=()
    : >"$tmp/patch-sources-$platform"
    since="$(patch_since "$platform")"
    [[ -n $since ]] || return 0
    if [[ -n ${CM_RELEASE_PATCH_TAGS+set} ]]; then
        listed=$CM_RELEASE_PATCH_TAGS
    elif github_ask "$tmp/published" api "repos/$github_repo/releases?per_page=100" --paginate \
        --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name'; then
        listed="$(<"$tmp/published")"
    else
        patch_trouble "could not list the releases of $github_repo; there are no $platform patches"
        return 0
    fi
    read -r -d '' -a tags <<<"$listed" || true
    listed="$(py patch-tags "$since" "$version" ${tags[@]+"${tags[@]}"})"
    tags=()
    read -r -d '' -a tags <<<"$listed" || true
    # Newest first, the pointers name ever older versions: stop once enough are found.
    for tag in ${tags[@]+"${tags[@]}"}; do
        failed=0
        facts="$(tag_pointer "$tag" "$platform")" || failed=$?
        if ((failed == 2)); then
            patch_trouble "GitHub did not answer, so the $platform pointer of $tag could not be checked; no patch is made from it"
            continue
        elif ((failed)); then
            patch_trouble "the $platform pointer of $tag does not check out; no patch is made from it"
            continue
        fi
        read -r named file size digest <<<"$facts"
        if [[ $named != "${tag#v}" ]] && ! py older "$named" "${tag#v}" 2>/dev/null; then
            patch_trouble "the $platform pointer of $tag names the newer $named; no patch is made from it"
            continue
        fi
        [[ $named != "$last" ]] || continue
        last=$named
        found+=("$named")
        printf '%s %s %s\n' "$file" "$size" "$digest" >"$tmp/patch-source-$platform-$named"
        ((${#found[@]} < patch_source_count)) || break
    done
    py patch-sources "$since" "$version" ${found[@]+"${found[@]}"} >"$tmp/patch-sources-$platform"
}

# Sets patch_old to the <platform> artifact of <from>, exactly as its pointer describes it: the
# copy in $artifacts when it matches, otherwise downloaded from its release. Empty when it cannot
# be had (a publishing run stops, others go on without that patch).
source_artifact() {
    local platform=$1 from=$2 file size digest copy folder url code
    patch_old=""
    read -r file size digest <"$tmp/patch-source-$platform-$from"
    copy="$artifacts/$from/$file"
    if [[ -f $copy ]]; then
        if [[ $(py file-facts "$copy") == "$size $digest" ]]; then
            patch_old=$copy
            return 0
        fi
        say "note: $copy is not the published file; downloading that"
    fi
    url="$download_base/download/v$from/$file"
    folder="$(mktemp -d "$patch_scratch/download.XXXXXX")"
    say "Downloading $url to make the patch from $from"
    code="$(curl -sS -L --proto "$curl_proto" --proto-redir "$curl_proto" --max-time 3600 \
        -o "$folder/$file" -w '%{http_code}' -- "$url" 2>/dev/null || true)"
    if [[ $code != 200 ]]; then
        rm -rf "$folder"
        patch_trouble "could not download $url (HTTP $code); no patch is made from $from"
    elif [[ $(py file-facts "$folder/$file") != "$size $digest" ]]; then
        rm -rf "$folder"
        patch_trouble "$url is not the file the $platform pointer of $from describes; no patch is made from it"
    else
        patch_old="$folder/$file"
    fi
}

# ---- release.sh: patches of an earlier run ----

# A patch that passed every check has a record beside it, <patch>.checked.json, signed with the
# release key: the published file it was made from, the artifact it leads to, the patch itself and
# a digest of what makes and checks patches (helper.py's patch_document).

# Whether <patch>, from <from> to <target> ("<file> <size> <sha256>"), was checked by an earlier run
# and is what this one would make: its record verifies and says nothing else. Sets patch_facts to
# "<size> <sha256>" and patch_checked to the time of the check; otherwise patch_why to what does not
# match, empty when there is no patch. <platform> <from> <patch> <target>
kept_patch() {
    local platform=$1 from=$2 patch=$3 leads_to=$4 work answer size digest
    patch_facts="" patch_checked="" patch_why=""
    [[ -f $patch ]] || return 1
    if [[ ! -f $patch.checked.json ]]; then
        patch_why="nothing says it was checked"
        return 1
    fi
    work="$(mktemp -d "$tmp/kept.XXXXXX")" || die "could not make a folder in $tmp"
    if ! (open_document "$patch.checked.json" "$work") >/dev/null 2>&1; then
        patch_why="its record is not one signed with a release key"
        return 1
    fi
    answer="$(py patch-fits "$work/payload.json" "$patch" "$platform" "$from" "$version" \
        "$(<"$tmp/patch-source-$platform-$from")" "$leads_to" "$patch_recipe")" || answer=""
    if [[ $answer != "fits "* ]]; then
        patch_why="${answer#differs }"
        [[ -n $patch_why ]] || patch_why="its record cannot be read"
        return 1
    fi
    read -r _ size digest patch_checked <<<"$answer"
    patch_facts="$size $digest"
}

# Makes <patch> with every check, then its record. There is none afterwards when its source cannot
# be had, the old app would refuse the new one, or it would be no smaller than the whole release.
# <platform> <from> <patch> <target>
new_patch() {
    local platform=$1 from=$2 patch=$3 leads_to=$4 artifact full facts size work
    read -r artifact full _ <<<"$leads_to"
    rm -f "$patch" "$patch.checked.json"
    patch_begin
    source_artifact "$platform" "$from"
    [[ -n $patch_old ]] || return 0
    build_patch_tool
    [[ $platform != windows-x64 ]] || build_windows_patch_tool
    make_patch "$platform" "$from" "$patch_old" "$out/$artifact" "$patch"
    [[ $patch_old != "$patch_scratch"/* ]] || rm -rf "${patch_old%/*}"
    [[ -f $patch ]] || return 0
    facts="$(py file-facts "$patch")"
    read -r size _ <<<"$facts"
    if ((size >= full)); then
        say "note: the patch from $from is no smaller than the whole release; it is left out"
        rm -f "$patch"
        return 0
    fi
    work="$(mktemp -d "$tmp/record.XXXXXX")"
    py patch-record "$patch" "$platform" "$from" "$version" "$(<"$tmp/patch-source-$platform-$from")" \
        "$leads_to" "$patch_recipe" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$work/payload.json"
    sign_document "$work/payload.json" "$patch.checked.json"
}

# Removes the patches of $version for <platform>, and their records, that this run does not list.
drop_patches() {
    local file name
    for file in "$out/Claude-Manager-$version-$1-from-"*; do
        name="${file##*/}"
        grep -q -s -F -- " ${name%.checked.json} " "$tmp/patches-$1.txt" || rm -f "$file"
    done
}

# Puts <target>'s patches into $out, from the versions choose_patch_sources picks: those an earlier
# run checked as they are where nothing has changed, new ones otherwise. With --commit, one that an
# earlier run made for the artifact it built is not made again but stops the run: what goes out is
# the file that was tried. Lists them as "<from> <file> <size> <sha256>" in
# $tmp/patches-<target>.txt and as the pointer's list in $tmp/patches-<target>.json (only when there
# are some).
release_patches() {
    local target=$1 artifact leads_to full digest sources=() from name patch
    artifact="$(artifact_name "$target")"
    patch_doubt=0
    rm -f "$tmp/patches-$target.txt" "$tmp/patches-$target.json"
    if [[ -z $(patch_since "$target") ]]; then
        drop_patches "$target"
        return 0
    fi
    if ((fake)); then
        case $target in
            macos-arm64) zipinfo -1 "$out/$artifact" >"$tmp/stand-in-entries" 2>/dev/null || true ;;
            *) 7zz l -ba -slt "$out/$artifact" 2>/dev/null | sed -n 's/^Path = //p' >"$tmp/stand-in-entries" || true ;;
        esac
        if ! grep -q -e "^$app_bundle/" -e '^runtime-release\.json\.cm-new$' "$tmp/stand-in-entries"; then
            say "note: the $target stand-in holds no app; no patches are made"
            drop_patches "$target"
            return 0
        fi
    fi
    say "Update patches for $target"
    choose_patch_sources "$target"
    read -r -d '' -a sources <"$tmp/patch-sources-$target" || true
    read -r full digest _ <"$tmp/checked-$target"
    leads_to="$artifact $full $digest"
    patch_recipe="$(py patch-recipe "$root" "$target" "$fake")"
    : >"$tmp/patches-$target.txt"
    for from in ${sources[@]+"${sources[@]}"}; do
        name="$(py patch-name "$version" "$target" "$from")"
        patch="$out/$name"
        if kept_patch "$target" "$from" "$patch" "$leads_to"; then
            say "  $name: checked $patch_checked, used as it is"
        elif [[ -n $patch_why && -n $commit ]] && ((reuse)); then
            patch_trouble "$name cannot go out as it is: $patch_why; a --dry-run without --commit makes it again, to be tried before it goes out"
            continue
        else
            [[ -z $patch_why ]] || say "note: the patch from $from is made again: $patch_why"
            new_patch "$target" "$from" "$patch" "$leads_to"
            [[ -f $patch ]] || continue
            kept_patch "$target" "$from" "$patch" "$leads_to" || die "the record of $name does not check out: $patch_why"
        fi
        printf '%s %s %s\n' "$from" "$name" "$patch_facts" >>"$tmp/patches-$target.txt"
    done
    ((patch_doubt)) || drop_patches "$target"
    if [[ -s $tmp/patches-$target.txt ]]; then
        py patch-list "$version" "$target" "$tmp/patches-$target.txt" "$tmp/patches-$target.json"
    fi
}
