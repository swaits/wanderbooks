#!/usr/bin/env bash
# Verify the FINAL macOS .dmg as it will be distributed, mounted read-only:
#   verify-macos-dmg.sh FILE.dmg        (WB_NOTARY_TEAM_ID in the environment)
# The .dmg: Developer ID signature of the team, stapled ticket, Gatekeeper.
# The app inside it: the same, plus the hardened runtime and both Mac
# architectures. Any failure stops with a non-zero exit; nothing is skipped.
set -euo pipefail
dmg=${1:?usage: verify-macos-dmg.sh FILE.dmg}
team=${WB_NOTARY_TEAM_ID:?WB_NOTARY_TEAM_ID is empty: the signature cannot be checked against a team}
fail() { echo "verify-macos-dmg: $*" >&2; exit 1; }
test -f "$dmg" || fail "$dmg is not a file"

developer_id() { # path, what
  local info
  info=$(codesign -dv --verbose=4 "$1" 2>&1) || fail "$2 has no readable signature"
  case "$info" in *Signature=adhoc*) fail "$2 is signed ad hoc" ;; esac
  grep -q '^Authority=Developer ID Application:' <<<"$info" || fail "$2 is not signed with a Developer ID Application certificate"
  grep -qx "TeamIdentifier=$team" <<<"$info" || fail "$2 is not signed by team $team"
  [ "$3" = runtime ] && { grep -q 'flags=.*runtime' <<<"$info" || fail "$2 lacks the hardened runtime"; }
  return 0
}

codesign --verify --strict --verbose=2 "$dmg" || fail "the .dmg's signature does not verify"
developer_id "$dmg" "the .dmg" plain
xcrun stapler validate "$dmg" || fail "the .dmg has no valid notarization ticket"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg" || fail "Gatekeeper refuses the .dmg"

mnt=$(mktemp -d "${TMPDIR:-/tmp}/wbdmg.XXXXXX")
cleanup() { hdiutil detach "$mnt" -quiet || true; rmdir "$mnt" 2>/dev/null || true; }
trap cleanup EXIT
hdiutil attach "$dmg" -mountpoint "$mnt" -nobrowse -readonly -quiet
app="$mnt/Wanderbooks.app"
test -d "$app" || fail "no Wanderbooks.app in the .dmg"
test -L "$mnt/Applications" || fail "no Applications shortcut in the .dmg"
archs=$(lipo -archs "$app/Contents/MacOS/wanderbooks")
case "$archs" in *arm64*) ;; *) fail "the program lacks arm64 ($archs)" ;; esac
case "$archs" in *x86_64*) ;; *) fail "the program lacks x86_64 ($archs)" ;; esac
codesign --verify --deep --strict --verbose=2 "$app" || fail "the app's signature does not verify in the mounted image"
developer_id "$app" "the app" runtime
xcrun stapler validate "$app" || fail "the app has no valid notarization ticket"
spctl --assess --type execute --verbose=2 "$app" || fail "Gatekeeper refuses the app"
echo "verify-macos-dmg: $(basename "$dmg") is signed, notarized, stapled and accepted by Gatekeeper"
