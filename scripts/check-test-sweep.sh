#!/usr/bin/env bash
set -euo pipefail
TMPDIR=$(mktemp -d -t check-owned.XXXXXXXX)
export TMPDIR
trap 'rm -rf -- "$TMPDIR"' EXIT
for name in wanderbooks-demo-2026-12-14 ledger-gui-old-313 wb-unrelated wb-stale wb-live wb-new wb-symlink wb-invalid; do
    mkdir "$TMPDIR/$name"
done
echo $$ > "$TMPDIR/wb-live/.wanderbooks-test-home"
echo 99999999 > "$TMPDIR/wb-stale/.wanderbooks-test-home"
echo 99999999 > "$TMPDIR/wb-new/.wanderbooks-test-home"
echo notes > "$TMPDIR/wb-invalid/.wanderbooks-test-home"
ln -s ../wb-new/.wanderbooks-test-home "$TMPDIR/wb-symlink/.wanderbooks-test-home"
touch -t 202402010100 "$TMPDIR"/{wanderbooks-demo-2026-12-14,ledger-gui-old-313,wb-unrelated,wb-stale,wb-live,wb-symlink,wb-invalid}
just sweep-test-tmp
test ! -e "$TMPDIR/wb-stale"
for name in wanderbooks-demo-2026-12-14 ledger-gui-old-313 wb-unrelated wb-live wb-new wb-symlink wb-invalid; do
    if [ ! -d "$TMPDIR/$name" ]; then echo "Deleted $name by mistake"; exit 1; fi
done
echo 'One abandoned test home removed, seven other directories preserved.'
