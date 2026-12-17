#!/usr/bin/env bash
# Delete the temporary signing keychain import-certificate.sh made, whatever
# happened to the build (the workflow runs this with `if: always()`).
set -euo pipefail
security delete-keychain "${RUNNER_TEMP:?not on a GitHub runner}/wanderbooks-signing.keychain-db" 2>/dev/null || true
