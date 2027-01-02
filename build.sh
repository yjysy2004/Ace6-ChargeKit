#!/usr/bin/env bash
# Build the Ace6 ChargeKit full module zip (unified: dtbo + embedded GPL engine).
# Engine binaries must be built from this repo's fork (see engine-build.yml):
#   ENGINE_RUST_BIN=<bin/cvchg> ENGINE_KO_DIR=<dir with KMI .ko files> bash build.sh
# For host/CI packaging tests only: SKIP_ENGINE=1 builds a dtbo-only development zip.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MOD="$ROOT/src/module"
ENG="$ROOT/engine/产物/cvchg"
VERSION="$(sed -n 's/^version=//p' "$MOD/module.prop" | head -n 1)"
DIST_DIR="${DIST_DIR:-$ROOT/dist}"
ENGINE_RUST_BIN="${ENGINE_RUST_BIN:-}"
ENGINE_KO_DIR="${ENGINE_KO_DIR:-}"
SKIP_ENGINE="${SKIP_ENGINE:-0}"

[ -n "$VERSION" ] || { echo "module.prop has no version" >&2; exit 1; }
[ -f "$MOD/bin/obk" ] || { echo "missing bin/obk" >&2; exit 1; }
[ -f "$MOD/module.prop" ] || { echo "missing module.prop" >&2; exit 1; }

HAVE_ENGINE=1
if [ "$SKIP_ENGINE" = "1" ]; then
    HAVE_ENGINE=0
    echo "WARNING: SKIP_ENGINE=1 -> building dtbo-only development zip (not a release full package)" >&2
else
    [ -n "$ENGINE_RUST_BIN" ] && [ -f "$ENGINE_RUST_BIN" ] || {
        echo "error: full package needs embedded GPL engine: set ENGINE_RUST_BIN=<fork-built bin/cvchg> and ENGINE_KO_DIR=<KMI .ko dir> (or SKIP_ENGINE=1 for dev test)" >&2; exit 1; }
    [ -n "$ENGINE_KO_DIR" ] && [ -d "$ENGINE_KO_DIR" ] && ls "$ENGINE_KO_DIR"/*.ko >/dev/null 2>&1 || {
        echo "error: ENGINE_KO_DIR must contain KMI .ko files: $ENGINE_KO_DIR" >&2; exit 1; }
    [ -f "$ENG/service.sh" ] && [ -f "$ENG/bin/pdqc-watch.sh" ] || { echo "error: missing engine template files under $ENG" >&2; exit 1; }
fi

mkdir -p "$DIST_DIR"
OUT="$DIST_DIR/Ace6-ChargeKit-${VERSION}.zip"
rm -f "$OUT" "$OUT.sha256"
STAGE="$(mktemp -d)"
SRC_STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$SRC_STAGE"' EXIT
cp -a "$MOD/." "$STAGE/"
install -m 0644 "$ROOT/NOTICE.md" "$STAGE/NOTICE.md"
mkdir -p "$STAGE/licenses"
install -m 0644 "$ROOT/docs/licenses/GPL-2.0.txt" "$STAGE/licenses/GPL-2.0.txt"

if [ "$HAVE_ENGINE" = "1" ]; then
    # Embedded GPL engine (self-contained under engine/; MODDIR for the engine is <module>/engine).
    ED="$STAGE/engine"
    mkdir -p "$ED" "$ED/bin/ko"
    cp -a "$ENG/." "$ED/"
    cp -f "$ENGINE_RUST_BIN" "$ED/bin/cvchg"
    chmod 0755 "$ED/bin/cvchg"
    cp -f "$ENGINE_KO_DIR"/*.ko "$ED/bin/ko/"
    chmod 0755 "$ED/bin/pdqc-watch.sh" "$ED/bin/webui.sh" "$ED/service.sh" "$ED/post-fs-data.sh" "$ED/uninstall.sh" 2>/dev/null || true
    # Embed engine UI into the ChargeKit page (same webroot/navigation; no separate engine page).
    python3 "$ROOT/scripts/embed-engine-ui.py" \
        "$STAGE/webroot/index.html" "$ENG/webroot/index.html" "$ENG/webroot/style.css" \
        "$ENG/webroot/js" "$STAGE"
fi

chmod 0755 "$STAGE/bin/obk" "$STAGE/bin/engine-status.sh" "$STAGE/bin/engine-policy.sh" \
    "$STAGE/bin/coexist-apply.sh" "$STAGE/bin/protocol-detect.sh" "$STAGE/bin/cvchg" \
    "$STAGE/customize.sh" "$STAGE/service.sh" "$STAGE/post-fs-data.sh" \
    "$STAGE/uninstall.sh" "$STAGE/unthrottle/service.sh" \
    "$STAGE/unthrottle/watchdog.sh" "$STAGE/unthrottle/action.sh" \
    "$STAGE/unthrottle/uninstall.sh" 2>/dev/null || true

if [ "$HAVE_ENGINE" = "1" ]; then
    [ -x "$STAGE/engine/bin/cvchg" ] || { echo "error: embedded engine binary missing" >&2; exit 1; }
    ls "$STAGE/engine/bin/ko"/*.ko >/dev/null 2>&1 || { echo "error: embedded ko missing" >&2; exit 1; }
    [ -f "$STAGE/webroot/engine/js/main.js" ] && [ -f "$STAGE/webroot/engine/engine.css" ] || {
        echo "error: embedded engine UI assets missing" >&2; exit 1; }
    grep -q 'DEFAULT_MODULE_DIR = "/data/adb/modules/ace6_charge_kit"' "$STAGE/webroot/engine/js/constants.js" || {
        echo "error: embedded engine UI default module dir not patched" >&2; exit 1; }
    grep -q 'id="engine-root"' "$STAGE/webroot/index.html" && grep -q 'id="tab-overview"' "$STAGE/webroot/index.html" && grep -q 'engine/js/main.js' "$STAGE/webroot/index.html" || {
        echo "error: engine UI not embedded into ChargeKit index.html" >&2; exit 1; }
    grep -q 'id="cvToast"' "$STAGE/webroot/index.html" || { echo "error: engine toast id not renamed" >&2; exit 1; }
    [ ! -f "$STAGE/webroot/engine/index.html" ] || { echo "error: separate engine page must not be shipped" >&2; exit 1; }
    [ -f "$STAGE/engine/cvchg.conf" ] || { echo "error: embedded engine config missing" >&2; exit 1; }
fi
(cd "$STAGE" && zip -qr "$OUT" .)
sha256sum "$OUT" > "$OUT.sha256"
echo "built: $OUT"
cat "$OUT.sha256"

# 同时生成完整源码包（供回滚/审计）。打包工作树内容而非 git HEAD：
# 这样构建后尚未提交的改动也会进入源码包，避免源码 ZIP 落后于模块 ZIP。
# 排除 .git 与 dist（构建产物）。
SRC_OUT="$DIST_DIR/Ace6-ChargeKit-${VERSION}-source.zip"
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
