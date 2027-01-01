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
SRC_STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$SRC_STAGE"' EXIT
cp -a "$MOD/." "$STAGE/"
install -m 0644 "$ROOT/NOTICE.md" "$STAGE/NOTICE.md"
mkdir -p "$STAGE/licenses"
install -m 0644 "$ROOT/docs/licenses/GPL-2.0.txt" "$STAGE/licenses/GPL-2.0.txt"
chmod 0755 "$STAGE/bin/obk" "$STAGE/bin/engine-status.sh" "$STAGE/customize.sh" "$STAGE/service.sh" \
    "$STAGE/uninstall.sh" "$STAGE/unthrottle/service.sh" \
    "$STAGE/unthrottle/watchdog.sh" "$STAGE/unthrottle/action.sh" \
    "$STAGE/unthrottle/uninstall.sh"
(cd "$STAGE" && zip -qr "$OUT" .)
sha256sum "$OUT" > "$OUT.sha256"
echo "built: $OUT"
cat "$OUT.sha256"
# 同时生成完整源码包（供回滚/审计）。打包工作树内容而非 git HEAD：
# 这样构建后尚未提交的改动也会进入源码包，避免源码 ZIP 落后于模块 ZIP。
# 排除 .git 与 dist（构建产物）。
SRC_OUT="$ROOT/dist/Ace6-ChargeKit-${VERSION}-source.zip"
rm -f "$SRC_OUT" "$SRC_OUT.sha256"
PREFIX="Ace6-ChargeKit-${VERSION}-src"
mkdir -p "$SRC_STAGE/$PREFIX"
cp -a "$ROOT/." "$SRC_STAGE/$PREFIX/" 2>/dev/null || true
rm -rf "$SRC_STAGE/$PREFIX/.git" "$SRC_STAGE/$PREFIX/dist" 2>/dev/null || true
if (cd "$SRC_STAGE" && zip -qr "$SRC_OUT" "$PREFIX"); then
    sha256sum "$SRC_OUT" > "$SRC_OUT.sha256"
    echo "source: $SRC_OUT"
    cat "$SRC_OUT.sha256"
fi
