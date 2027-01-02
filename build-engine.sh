#!/usr/bin/env bash
# Package the GPL cvchg-fork engine module (Ace6 ChargeKit Engine).
# Uses upstream v2.6.0-beta.1 binary artifacts (bin/cvchg + bin/ko/*.ko) and
# overlays our engine/产物/cvchg metadata/scripts on top. Source stays in engine/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ENG="$ROOT/engine"
MOD="$ENG/产物/cvchg"
UP_TAG="v2.6.0-beta.1"
UP_ZIP="cvchg-universal-${UP_TAG}.zip"
UP_URL="https://github.com/aapplle/op13-cvchg/releases/download/${UP_TAG}/${UP_ZIP}"
VERSION="$(sed -n 's/^version=//p' "$MOD/module.prop" | head -n 1)"
[ -n "$VERSION" ] || { echo "engine module.prop has no version" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$ROOT/dist"
STAGE="$TMP/stage"
mkdir -p "$STAGE"
if [ -n "${ENGINE_RUST_BIN:-}" ] && [ -n "${ENGINE_KO_DIR:-}" ]; then
    # self-contained build from our GPL fork source + our built binaries (CI path)
    cp -a "$MOD/." "$STAGE/"
    cp -f "$ENGINE_RUST_BIN" "$STAGE/bin/cvchg"
    chmod 0755 "$STAGE/bin/cvchg"
    mkdir -p "$STAGE/bin/ko"
    cp -f "$ENGINE_KO_DIR"/*.ko "$STAGE/bin/ko/"
else
    BINZIP="${ENGINE_BIN_ZIP:-$TMP/$UP_ZIP}"
    if [ ! -f "$BINZIP" ]; then
        echo "downloading upstream binary package: $UP_URL" >&2
        curl -fsSL "$UP_URL" -o "$BINZIP"
    fi
    unzip -q "$BINZIP" -d "$STAGE"
    # overlay our module metadata/scripts (bin/cvchg stays from upstream package)
    cp -a "$MOD/." "$STAGE/"
fi
cp "$ENG/ACE6-FORK.md" "$STAGE/README-ACE6.md"
# sanity: required binaries present and version matches
[ -x "$STAGE/bin/cvchg" ] || { echo "missing bin/cvchg" >&2; exit 1; }
ls "$STAGE"/bin/ko/*.ko >/dev/null 2>&1 || { echo "missing bin/ko/*.ko" >&2; exit 1; }
grep -qx "version=$VERSION" "$STAGE/module.prop" || { echo "version mismatch" >&2; exit 1; }
chmod 0755 "$STAGE/bin/cvchg" "$STAGE/bin/webui.sh" "$STAGE/bin/pdqc-watch.sh" "$STAGE/customize.sh" \
    "$STAGE/service.sh" "$STAGE/post-fs-data.sh" "$STAGE/uninstall.sh" \
    "$STAGE/META-INF/com/google/android/update-binary" 2>/dev/null || true

OUT="$ROOT/dist/Ace6-ChargeKit-Engine-${VERSION}.zip"
rm -f "$OUT" "$OUT.sha256"
(cd "$STAGE" && zip -qr "$OUT" .)
sha256sum "$OUT" > "$OUT.sha256"
echo "built: $OUT"
cat "$OUT.sha256"

# GPL corresponding source for the engine fork
SRC_OUT="$ROOT/dist/Ace6-ChargeKit-Engine-${VERSION}-source.zip"
rm -f "$SRC_OUT" "$SRC_OUT.sha256"
SRC_PREFIX="Ace6-ChargeKit-Engine-${VERSION}-src"
mkdir -p "$TMP/src/$SRC_PREFIX"
cp -a "$ENG" "$TMP/src/$SRC_PREFIX/engine"
cp "$ROOT/LICENSE" "$ROOT/NOTICE.md" "$TMP/src/$SRC_PREFIX/"
cp -a "$ROOT/docs/licenses" "$TMP/src/$SRC_PREFIX/licenses" 2>/dev/null || true
(cd "$TMP/src" && zip -qr "$SRC_OUT" "$SRC_PREFIX")
sha256sum "$SRC_OUT" > "$SRC_OUT.sha256"
echo "source: $SRC_OUT"
cat "$SRC_OUT.sha256"
