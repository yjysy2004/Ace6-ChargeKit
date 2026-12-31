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
# 如果存在 git 工作树，同时生成完整源码包（供回滚/审计）
if [ -d "$ROOT/.git" ]; then
    SRC_OUT="$ROOT/dist/Ace6-ChargeKit-${VERSION}-source.zip"
    rm -f "$SRC_OUT" "$SRC_OUT.sha256"
    if git -C "$ROOT" archive --format=zip --prefix="Ace6-ChargeKit-${VERSION}-src/" -o "$SRC_OUT" HEAD 2>/dev/null; then
        sha256sum "$SRC_OUT" > "$SRC_OUT.sha256"
        echo "source: $SRC_OUT"
        cat "$SRC_OUT.sha256"
    fi
fi
