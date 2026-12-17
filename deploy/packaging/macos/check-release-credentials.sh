#!/usr/bin/env bash
# The credential matrix of an official macOS release (WB_RELEASE=1): every
# credential present and the identity a Developer ID Application one for the
# notary's team, or nothing is built. Run first by the release workflow (before
# its hours of tests) and again by build-macos.sh. Names what is missing, never
# prints a value. Reads the environment:
#   APPLE_CERTIFICATE_P12_BASE64, APPLE_CERTIFICATE_PASSWORD   (import-certificate.sh)
#   WB_SIGN_IDENTITY, WB_NOTARY_APPLE_ID, WB_NOTARY_TEAM_ID, WB_NOTARY_PASSWORD
set -euo pipefail
bad=0
refuse() { echo "check-release-credentials: $*" >&2; bad=1; }
for name in APPLE_CERTIFICATE_P12_BASE64 APPLE_CERTIFICATE_PASSWORD WB_SIGN_IDENTITY \
            WB_NOTARY_APPLE_ID WB_NOTARY_TEAM_ID WB_NOTARY_PASSWORD; do
  [ -n "${!name:-}" ] || refuse "$name is empty or missing: an official macOS release is signed and notarized, never unsigned"
done
team=${WB_NOTARY_TEAM_ID:-}
case "$team" in
  [A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]) ;;
  *) [ -z "$team" ] || refuse "WB_NOTARY_TEAM_ID is not a 10-character Apple team id" ;;
esac
identity=${WB_SIGN_IDENTITY:-}
if [ -n "$identity" ]; then
  case "$identity" in
    "Developer ID Application: "*"($team)") ;;
    *) refuse "WB_SIGN_IDENTITY is not a 'Developer ID Application: Name (TEAMID)' identity of the notary team (an ad hoc '-' or a development certificate cannot pass Gatekeeper)" ;;
  esac
fi
for name in WB_NO_ICNS WB_BUNDLE_ONLY WB_PROGRAM; do
  [ -z "${!name:-}" ] || refuse "$name is a test shortcut: a release never sets it"
done
[ "$bad" = 0 ] || exit 1
echo "check-release-credentials: the macOS release credentials are all present (values not shown)"
