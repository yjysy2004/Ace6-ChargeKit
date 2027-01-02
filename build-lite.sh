#!/usr/bin/env bash
# Build the Ace6 ChargeKit Lite module (dtbo only, no kernel binding).
# Full source in src/module; Lite overrides live in src/lite.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MOD="$ROOT/src/module"
LITE="$ROOT/src/lite"
VERSION="$(sed -n 's/^version=//p' "$LITE/module.prop" | head -n 1)"
[ -n "$VERSION" ] || { echo "lite module.prop has no version" >&2; exit 1; }
[ -f "$MOD/module.prop" ] || { echo "missing full module.prop" >&2; exit 1; }
[ -f "$LITE/module.prop" ] || { echo "missing lite module.prop" >&2; exit 1; }

DIST_DIR="${DIST_DIR:-$ROOT/dist}"
mkdir -p "$DIST_DIR"
OUT="$DIST_DIR/Ace6-ChargeKit-Lite-${VERSION}.zip"
rm -f "$OUT" "$OUT.sha256"
STAGE="$(mktemp -d)"
SRC_STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$SRC_STAGE"' EXIT
# Full module tree, then Lite overrides on top.
cp -a "$MOD/." "$STAGE/"
cp -a "$LITE/." "$STAGE/"
# Lite 不含 GPL 引擎/coexist/引擎策略脚本（纯 dtbo 路径）
rm -f "$STAGE/bin/cvchg" "$STAGE/bin/engine-policy.sh" "$STAGE/bin/coexist-apply.sh" \
      "$STAGE/bin/protocol-detect.sh" "$STAGE/post-fs-data.sh" 2>/dev/null || true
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

SRC_OUT="$DIST_DIR/Ace6-ChargeKit-Lite-${VERSION}-source.zip"
rm -f "$SRC_OUT" "$SRC_OUT.sha256"
PREFIX="Ace6-ChargeKit-Lite-${VERSION}-src"
mkdir -p "$SRC_STAGE/$PREFIX"
cp -a "$ROOT/." "$SRC_STAGE/$PREFIX/" 2>/dev/null || true
rm -rf "$SRC_STAGE/$PREFIX/.git" "$SRC_STAGE/$PREFIX/dist" 2>/dev/null || true
if (cd "$SRC_STAGE" && zip -qr "$SRC_OUT" "$PREFIX"); then
    sha256sum "$SRC_OUT" > "$SRC_OUT.sha256"
    echo "source: $SRC_OUT"
    cat "$SRC_OUT.sha256"
fi
