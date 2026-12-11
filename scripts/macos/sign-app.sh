#!/usr/bin/env bash
# Signs Claude Manager.app from the inside out: every helper first, the app last, each with the
# hardened runtime, a secure timestamp and only the entitlements its file in macos/ grants, as
# Apple's notarization requires (docs/release.md 〈Developer ID 與公證〉). The identity is the
# team's "Developer ID Application" certificate in the keychain; CM_SIGN_IDENTITY names another
# one (its SHA-1 or exact name, for example an Apple Development certificate for a local test
# build) or "-" for ad hoc, which has no hardened runtime. The browser core must already be signed
# by the same certificate (scripts/browser/package_macos.py resign).
# Usage: sign-app.sh <path to Claude Manager.app>
set -euo pipefail

app="${1:?usage: sign-app.sh <path to Claude Manager.app>}"
team="6ZFGXDJSXR"
root="$(cd "$(dirname "$0")/../.." && pwd)"

# The one valid Developer ID Application identity of the team, by SHA-1; nothing when there is
# none, and a stop when there are several (after a renewal: say which with CM_SIGN_IDENTITY).
developer_id() {
  local found
  found="$(security find-identity -v -p codesigning 2>/dev/null |
    sed -n -E "s/^ *[0-9]+\) ([0-9A-F]{40}) \"Developer ID Application: .* \($team\)\"$/\1/p" | sort -u)"
  if [[ $found == *$'\n'* ]]; then
    echo "sign-app.sh: several Developer ID Application certificates of $team are in the keychain; name one with CM_SIGN_IDENTITY=<SHA-1>" >&2
    exit 1
  fi
  printf '%s' "$found"
}

identity="${CM_SIGN_IDENTITY:-}"
if [[ -z $identity ]]; then
  identity="$(developer_id)"
  identity="${identity:--}"
fi
programs="$app/Contents/MacOS"
core="$app/Contents/Resources/browser/Chromium.app"
devtools="$app/Contents/Resources/mcp/chrome-devtools"

python3 -I "$root/scripts/mcp/stage.py" verify "$devtools"

# The core was signed when it was staged; it must be this identity's, and hardened like the rest.
python3 - "$root" "$core" "$identity" <<'PY'
import sys
from pathlib import Path

sys.path.insert(0, str(Path(sys.argv[1]) / "scripts/browser"))
from package_macos import signer_certificate, verify_signer

verify_signer(Path(sys.argv[2]), signer_certificate(sys.argv[3]))
PY

sign() {
  local attempt
  if [[ $identity == - ]]; then
    codesign --force --timestamp=none --sign - "$@"
    return
  fi
  for attempt in 1 2 3; do
    codesign --force --options runtime --timestamp --sign "$identity" "$@" && return 0
    # Apple's timestamp server now and then answers nothing ("A timestamp was expected").
    ((attempt < 3)) && sleep $((attempt * 2))
  done
  return 1
}
entitled() {
  sign --entitlements "$root/macos/$1.entitlements" "${@:2}"
}

# QEMU gets exactly one entitlement: Hypervisor.framework. The helpers need none.
entitled qemu "$programs/cm-sandbox"
sign "$programs/cm-vmhelper"
sign "$programs/xray"
python3 -I "$root/scripts/xray/build.py" verify "$programs/xray" darwin-arm64
sign "$programs/cm-browser-launcher"
codesign --verify --deep --strict "$core"
sign "$programs/cm-hostctl"
# Node's own signature asks for more than the JIT it needs (debugging and loading foreign
# libraries among it); it gets only macos/node.entitlements.
entitled node "$devtools/node"
python3 -I "$root/scripts/mcp/stage.py" refresh-signed-node "$devtools"
sign "$programs/cm-daemon"
sign "$programs/cm"
# The 桌面版 helper apps (desktop-helper.sh): bundles of their own, so each is sealed on its own
# first.
sign "$app/Contents/Helpers/Claude.app"
sign "$app/Contents/Helpers/Chrome.app"
# Only the app's own program records voice input; the helper apps, copies of the same program,
# keep none.
entitled app "$app"

codesign --verify --deep --strict --verbose=2 "$app"
if [[ $identity == - ]]; then
  python3 -I "$root/scripts/macos/check-signing.py" "$app"
  echo "Signed $app (ad hoc)"
else
  python3 -I "$root/scripts/macos/check-signing.py" --hardened "$app"
  echo "Signed $app ($identity, hardened runtime)"
fi
