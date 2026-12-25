# shellcheck shell=bash
# shellcheck disable=SC2034,SC2154 # the sourcing scripts set and read these variables
# Shared by release.sh and scripts/release/linux-image.sh: messages, the release key, signed
# documents and the GitHub steps. Callers set root, prog, openssl, release_key, trusted_keys,
# dry_run, assume_yes and tmp. docs/release.md describes the documents and the steps.

github_repo="zoefix/claude-manager"
# The GitHub accounts that may write releases, one login each (docs/release.md 〈金鑰與身分〉
# says how to add or remove one). gh's signed-in account is checked against it before every
# write; nothing here switches gh accounts, signs in or signs out.
github_identities=(zoefix fengqing-git)
github_releases="https://github.com/$github_repo/releases"
# GitHub's limit for one release file.
asset_limit=$((2 * 1024 * 1024 * 1024))
download_base=$github_releases
curl_proto="=https"
asset_paths=()

say() { printf '%s\n' "$*" >&2; }
die() {
    say "$prog: $*"
    exit 1
}
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is missing${2:+ ($2)}"; }
py() { CM_RELEASE_PROG=$prog python3 -I "$root/scripts/release/helper.py" "$@"; }

# What stops a real run; a dry run reports it and goes on.
stop() {
    if ((dry_run)); then
        say "dry run: a real run stops here: $*"
    else
        die "$*"
    fi
}

# ---- the release key and signed documents ----

# The release keys the app trusts: CM_BUILD_RELEASE_KEYS when set (a test build trusts only
# those), otherwise the daemon's built-in RELEASE_KEYS.
trusted_release_keys() {
    if [[ -n ${CM_BUILD_RELEASE_KEYS+set} ]]; then
        say "note: trusting the release keys in CM_BUILD_RELEASE_KEYS, not the built-in ones"
        printf '%s\n' "$CM_BUILD_RELEASE_KEYS"
        return
    fi
    sed -n -E 's/^const RELEASE_KEYS: &str = "([^"]+)";$/\1/p' "$root/crates/cm-daemon/src/releases/mod.rs" | grep . ||
        die "could not find the release keys in crates/cm-daemon/src/releases/mod.rs"
}

# Checks the release key before anything else: OpenSSL 3, a private file outside the
# repository, and one of the keys the app trusts. Sets signing_id and signing_public.
open_release_key() {
    local signer
    if [[ ! -x $openssl ]] || ! "$openssl" version | grep -q '^OpenSSL 3'; then
        die "OpenSSL 3 is needed at $openssl (brew install openssl@3)"
    fi
    py private-file "$release_key" "the release signing key" "$root"
    "$openssl" pkey -in "$release_key" -pubout -outform DER >"$tmp/signer.der" 2>/dev/null ||
        die "could not read the release signing key"
    signer="$(py signer "$tmp/signer.der" "$trusted_keys")"
    read -r signing_id signing_public <<<"$signer"
}

# Signs <payload> into the envelope <out>: Ed25519 over exactly the payload's bytes.
sign_document() {
    "$openssl" pkeyutl -sign -rawin -inkey "$release_key" -in "$1" -out "$1.sig"
    py envelope "$1" "$1.sig" "$signing_id" "$2"
}

# Verifies the envelope <document> as the app does, leaves its payload in <dir>/payload.json and
# prints the signer's key id.
open_document() {
    local id
    id="$(py unpack "$1" "$2/payload.json" "$2/signature")"
    py public-der "$trusted_keys" "$id" "$2/key.der"
    "$openssl" pkeyutl -verify -rawin -pubin -keyform DER -inkey "$2/key.der" \
        -in "$2/payload.json" -sigfile "$2/signature" >/dev/null ||
        die "the signature of $1 does not verify"
    printf '%s\n' "$id"
}

# ---- GitHub ----

github() { env -u GH_REPO GH_HOST=github.com GH_PROMPT_DISABLED=1 GH_NO_UPDATE_NOTIFIER=1 gh "$@"; }

# How often GitHub is asked in all when it does not answer, and the seconds in between.
github_tries=4
github_pause=5

# After try <n> of a question that got no answer (<why>): says so and waits, or fails when that
# was the last. Only for questions; what writes to GitHub goes out once.
ask_again() {
    if (($1 >= github_tries)); then
        say "GitHub did not answer $1 times in a row ($2)"
        return 1
    fi
    say "GitHub did not answer ($2); asking again in $github_pause s ($(($1 + 1)) of $github_tries)"
    sleep "$github_pause"
}

# Runs gh with <arguments>, which must only read, and leaves what it prints in <out>. Asks again
# when the connection fails or breaks off or GitHub has a server error; any other answer is taken
# at once. Returns 1 when GitHub refused and 2 when it never answered, with why in github_said.
github_ask() {
    local out=$1 try=0 failed said
    shift
    while :; do
        try=$((try + 1)) failed=0
        said="$(github "$@" 2>&1 >"$out")" || failed=$?
        ((failed)) || return 0
        github_said=${said%%$'\n'*}
        # A refusal comes with its HTTP status, which `gh release view` puts in words. gh exits
        # with 4 when it is not signed in, and the shell with 126 or 127 when it cannot run gh.
        case $failed:$said in
            *"HTTP 5"[0-9][0-9]*) ;;
            4:* | 12[67]:* | *"HTTP "[1-4][0-9][0-9]* | *"GraphQL: "* | *"release not found"*) return 1 ;;
        esac
        ask_again "$try" "$github_said" || return 2
    done
}

# Stops a run that GitHub gave no answer about <what>.
unanswered() { stop "GitHub did not answer, so $1 could not be checked"; }

# Prints <jq> of an API read, nothing when GitHub refuses it; fails when it does not answer.
github_value() {
    local out result=0
    out="$(mktemp "$tmp/value.XXXXXX")"
    github_ask "$out" api "$1" --jq "$2" || result=$?
    ((result < 2)) || return "$result"
    ((result)) || cat "$out"
}

# Whether <login> is one of github_identities, exactly.
github_writer() {
    local allowed
    for allowed in "${github_identities[@]}"; do
        [[ $1 == "$allowed" ]] && return 0
    done
    return 1
}

check_identity() {
    local login
    if ! login="$(github_value user .login)"; then
        unanswered "who gh is signed in as"
    elif [[ -z $login ]] || ! github_writer "$login"; then
        stop "gh is signed in as ${login:-no one}, which may not write releases (${github_identities[*]} may); make one of them gh's active account yourself, then run again"
    fi
}

# Every GitHub write goes through here: the identity is asked first, and a dry run only prints.
github_write() {
    if ((dry_run)); then
        local quoted
        quoted="$(printf ' %q' "$@")"
        say "  would run: gh$quoted"
        return
    fi
    check_identity
    github "$@"
}

# An API read: prints the HTTP status (000 without an answer) and leaves the body in <out>.
github_read() {
    local response status="" result=0
    response="$(mktemp "$tmp/response.XXXXXX")"
    github_ask "$response" api -i "$1" || result=$?
    ((result == 2)) || status="$(head -n 1 "$response" | awk '{ print $2 }')"
    awk 'body { print } !body && /^\r?$/ { body = 1 }' "$response" >"$2"
    printf '%s\n' "${status:-000}"
}

# The commit to tag must be on the public repository's default branch, not only reachable
# through a fork.
check_commit() {
    local status branch compare
    status="$(github_read "repos/$github_repo/commits/$1" "$tmp/commit.json")"
    if [[ $status == 000 ]]; then
        unanswered "commit $1"
        return
    elif [[ $status != 200 ]]; then
        stop "commit $1 is not in $github_repo on GitHub (HTTP $status)"
        return
    fi
    if ! branch="$(github_value "repos/$github_repo" .default_branch)" ||
        ! compare="$(github_value "repos/$github_repo/compare/$branch...$1" .status)"; then
        unanswered "whether commit $1 is on $github_repo's ${branch:-default} branch"
        return
    fi
    case $compare in
        identical | behind) ;;
        *) stop "commit $1 is not on $github_repo's ${branch:-default} branch (${compare:-GitHub cannot compare them})" ;;
    esac
}

check_new_tag() {
    local status
    status="$(github_read "repos/$github_repo/git/ref/tags/$1" "$tmp/tag.json")"
    case $status in
        404 | 409) ;; # 409: the repository has no commits yet
        200) stop "the tag $1 already exists in $github_repo" ;;
        000) unanswered "the tag $1" ;;
        *) stop "could not ask GitHub about the tag $1 (HTTP $status)" ;;
    esac
}

# Prints none, or draft when an earlier run left a draft of <tag> at <commit> (- for any).
release_state() {
    local state
    if ! github_ask "$tmp/releases.json" api "repos/$github_repo/releases?per_page=100" --paginate \
        --jq ".[] | select(.tag_name == \"$1\") | {draft, target_commitish, html_url}"; then
        stop "could not list the releases of $github_repo ($github_said)"
        echo none
        return
    fi
    if ! state="$(py release-state "$tmp/releases.json" "$2")"; then
        stop "$1 cannot be released"
        state=none
    fi
    echo "$state"
}

# Adds <path> to the release's files once it fits GitHub's limit; check_assets compares
# GitHub's record with the list this keeps.
add_asset() {
    local facts size
    facts="$(py file-facts "$1")"
    read -r size _ <<<"$facts"
    ((size <= asset_limit)) || die "$(basename "$1") is $size bytes; GitHub takes at most $asset_limit per file"
    printf '%s %s\n' "$(basename "$1")" "$facts" >>"$tmp/expected"
    asset_paths+=("$1")
}

# Creates the draft, or reuses the one an earlier run left (<state> from release_state), uploads
# every file and checks what GitHub stored.
# <state> <tag> <title> <text file> <commit, or - for the default branch> [more create flags]
stage_draft() {
    local state=$1 tag=$2 title=$3 text=$4 commit=$5 target=()
    shift 5
    [[ $commit == - ]] || target=(--target "$commit")
    if [[ $state == draft ]]; then
        say "Reusing the draft of $tag that an earlier run left"
        github_write release edit "$tag" --repo "$github_repo" --title "$title" --notes-file "$text"
        github_write release upload "$tag" --repo "$github_repo" --clobber "${asset_paths[@]}"
    else
        github_write release create "$tag" --repo "$github_repo" ${target[@]+"${target[@]}"} \
            --draft "$@" --title "$title" --notes-file "$text"
        github_write release upload "$tag" --repo "$github_repo" "${asset_paths[@]}"
    fi
    if ((dry_run)); then
        say "  would check the draft's files on GitHub: names, sizes and SHA-256 digests"
    else
        check_assets "$tag" draft "$commit"
    fi
}

# GitHub's record of <tag>'s files must match the list exactly. <tag> <draft|published> <commit or ->
check_assets() {
    github_ask "$tmp/view.json" release view "$1" --repo "$github_repo" --json assets,isDraft,targetCommitish ||
        die "could not read the release $1 from GitHub ($github_said)"
    py check-release "$tmp/view.json" "$tmp/expected" "$2" "$3"
}

check_tag() {
    local sha
    sha="$(github_value "repos/$github_repo/git/ref/tags/$1" 'select(.object.type == "commit") | .object.sha')" ||
        unanswered "the tag $1"
    [[ -n $sha ]] || die "GitHub has no tag $1 on a commit"
    [[ $2 == - || $sha == "$2" ]] || die "the tag $1 points at $sha, not $2"
}

# Prints the tag of the latest release, nothing when there is none; fails without an answer.
latest_tag() { github_value "repos/$github_repo/releases/latest" .tag_name; }

# Asks for <word> to be typed, unless --yes was given; a dry run never asks.
confirm() {
    ((assume_yes || dry_run)) && return 0
    local answer
    printf '%s Type %s to confirm: ' "$1" "$2" >&2
    read -r answer
    [[ $answer == "$2" ]]
}

# ---- public downloads ----

# A dry run may read the public files from a stand-in for GitHub's download URLs (tests).
use_download_base() {
    [[ -n ${CM_RELEASE_DOWNLOAD_BASE:-} ]] || return 0
    ((dry_run)) || die "CM_RELEASE_DOWNLOAD_BASE only applies to --dry-run"
    download_base=${CM_RELEASE_DOWNLOAD_BASE%/}
    curl_proto="=http,https"
}

# Reads the public <url> with curl's <arguments>; prints the HTTP status, or 000 when nothing
# answered or the answer broke off.
read_public() {
    local url=$1 code
    shift
    code="$(curl -sS -L --proto "$curl_proto" --proto-redir "$curl_proto" -w '%{http_code}' "$@" \
        -- "$url" 2>/dev/null)" || code=000
    printf '%s\n' "$code"
}

# read_public, asking again as github_ask does; what broke off is written anew from the start.
# Prints 000 when it never got an answer.
ask_public() {
    local try=0 code
    while :; do
        try=$((try + 1))
        code="$(read_public "$@")"
        [[ $code == 000 || $code == 5* ]] || break
        ask_again "$try" "$1: HTTP $code" || {
            code=000
            break
        }
    done
    printf '%s\n' "$code"
}

# Downloads <url> to <out>; prints the HTTP status (000 without an answer).
fetch() { ask_public "$1" --max-time 300 -o "$2"; }

# A newly published file may take a moment to be served.
fetch_published() {
    local attempt
    for attempt in 1 2 3 4 5 6 7 8 9 10 11 12; do
        [[ $(read_public "$1" --max-time 300 -o "$2") == 200 ]] && return 0
        ((attempt == 12)) || sleep 5
    done
    return 1
}

# The size <url> serves, from a one-byte range request (or the whole length without ranges);
# nothing when it is not served; fails without an answer.
served_size() {
    local code
    code="$(ask_public "$1" --max-time 120 -r 0-0 -D "$tmp/served-headers" -o /dev/null)"
    [[ $code != 000 ]] || return 1
    [[ $code == 20[06] ]] || return 0
    tr -d '\r' <"$tmp/served-headers" | awk '
        /^HTTP\// { range = ""; len = "" }
        tolower($1) == "content-range:" { count = split($3, part, "/"); range = part[count] }
        tolower($1) == "content-length:" { len = $2 }
        END { print (range != "" ? range : len) }'
}

# After publishing: <url> must be served at <size> bytes.
check_size() {
    local served
    served="$(served_size "$1")" || die "GitHub did not answer, so the size of $1 could not be checked"
    [[ $served == "$2" ]] || die "$1 serves ${served:-no} bytes, not $2"
}
