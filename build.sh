#!/usr/bin/env bash
# Build the Ace6 ChargeKit flashable module zip from src/module.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MOD="$ROOT/src/module"
VERSION="$(sed -n 's/^version=//p' "$MOD/module.prop" | head -n 1)"

[ -n "$VERSION" ] || { echo "module.prop has no version" >&2; exit 1; }
[ -f "$MOD/bin/obk" ] || { echo "missing bin/obk" >&2; exit 1; }
[ -f "$MOD/module.prop" ] || { echo "missing module.prop" >&2; exit 1; }

mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/Ace6-ChargeKit-${VERSION}.zip"
rm -f "$OUT" "$OUT.sha256"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -a "$MOD/." "$STAGE/"
chmod 0755 "$STAGE/bin/obk" "$STAGE/customize.sh" "$STAGE/service.sh" \
    "$STAGE/uninstall.sh" "$STAGE/unthrottle/service.sh" \
    "$STAGE/unthrottle/action.sh" "$STAGE/unthrottle/uninstall.sh"
(cd "$STAGE" && zip -qr "$OUT" .)
sha256sum "$OUT" > "$OUT.sha256"
echo "built: $OUT"
cat "$OUT.sha256"
