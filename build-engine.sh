#!/usr/bin/env bash
# INTERNAL ONLY: standalone cvchg package is no longer published; the release is the unified full
# package built by build.sh (engine embedded under engine/). Kept for local/CI artifact checks.
# Package the GPL cvchg-fork engine module (Ace6 ChargeKit Engine).
# Requires binaries built from THIS fork's source (CI):
#   ENGINE_RUST_BIN=<path to bin/cvchg> ENGINE_KO_DIR=<dir with 5 KMI .ko>
# The old upstream-binary fallback is intentionally removed: upstream v2.6.0-beta.1
# ko lacks pdqc_cap_ma, so mixing it with fork version/scripts is a silent failure.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ENG="$ROOT/engine"
MOD="$ENG/产物/cvchg"
VERSION="$(sed -n 's/^version=//p' "$MOD/module.prop" | head -n 1)"
[ -n "$VERSION" ] || { echo "engine module.prop has no version" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$ROOT/dist"
STAGE="$TMP/stage"
mkdir -p "$STAGE"
[ -n "${ENGINE_RUST_BIN:-}" ] && [ -n "${ENGINE_KO_DIR:-}" ] || {
    echo "error: build-engine.sh requires ENGINE_RUST_BIN and ENGINE_KO_DIR built from this fork (use .github/workflows/engine-build.yml); upstream v2.6.0-beta.1 binaries are NOT compatible with the PD/QC hook." >&2
    exit 1
}
[ -x "$ENGINE_RUST_BIN" ] || [ -f "$ENGINE_RUST_BIN" ] || { echo "error: ENGINE_RUST_BIN missing: $ENGINE_RUST_BIN" >&2; exit 1; }
[ -d "$ENGINE_KO_DIR" ] || { echo "error: ENGINE_KO_DIR missing: $ENGINE_KO_DIR" >&2; exit 1; }
# self-contained build from our GPL fork source + our built binaries
cp -a "$MOD/." "$STAGE/"
cp -f "$ENGINE_RUST_BIN" "$STAGE/bin/cvchg"
chmod 0755 "$STAGE/bin/cvchg"
mkdir -p "$STAGE/bin/ko"
cp -f "$ENGINE_KO_DIR"/*.ko "$STAGE/bin/ko/"
cp "$ENG/ACE6-FORK.md" "$STAGE/README-ACE6.md"
# GPLv2: binary distribution must carry license/notice
cp "$ROOT/LICENSE" "$STAGE/LICENSE"
cp "$ROOT/NOTICE.md" "$STAGE/NOTICE.md"
mkdir -p "$STAGE/licenses"
cp "$ROOT/docs/licenses/GPL-2.0.txt" "$STAGE/licenses/GPL-2.0.txt"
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
(cd "$ROOT/dist" && sha256sum "$(basename "$OUT")" > "$(basename "$OUT").sha256")
echo "built: $OUT"
cat "$OUT.sha256"

# GPL corresponding source for the engine fork
SRC_OUT="$ROOT/dist/Ace6-ChargeKit-Engine-${VERSION}-source.zip"
rm -f "$SRC_OUT" "$SRC_OUT.sha256"
SRC_PREFIX="Ace6-ChargeKit-Engine-${VERSION}-src"
mkdir -p "$TMP/src/$SRC_PREFIX"
cp -a "$ENG" "$TMP/src/$SRC_PREFIX/engine"
cp "$ROOT/LICENSE" "$ROOT/NOTICE.md" "$ROOT/build-engine.sh" "$TMP/src/$SRC_PREFIX/"
mkdir -p "$TMP/src/$SRC_PREFIX/.github/workflows" "$TMP/src/$SRC_PREFIX/tests"
cp "$ROOT/.github/workflows/engine-build.yml" "$TMP/src/$SRC_PREFIX/.github/workflows/engine-build.yml"
cp "$ROOT/tests/test-engine-pdqc.sh" "$TMP/src/$SRC_PREFIX/tests/test-engine-pdqc.sh"
cp -a "$ROOT/docs/licenses" "$TMP/src/$SRC_PREFIX/licenses" 2>/dev/null || true
cp "$ROOT/release-notes/engine-v2.6.0-beta.1-ace6.1.md" "$TMP/src/$SRC_PREFIX/" 2>/dev/null || true
(cd "$TMP/src" && zip -qr "$SRC_OUT" "$SRC_PREFIX")
(cd "$ROOT/dist" && sha256sum "$(basename "$SRC_OUT")" > "$(basename "$SRC_OUT").sha256")
echo "source: $SRC_OUT"
cat "$SRC_OUT.sha256"
