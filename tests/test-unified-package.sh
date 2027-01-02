#!/bin/sh
# Host packaging test: build full module with dummy engine binaries and verify the unified zip layout.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT HUP INT TERM
mkdir -p "$T/bin" "$T/ko"
printf '#!/bin/sh\necho dummy-cvchg "$@"\n' > "$T/bin/cvchg"; chmod 0755 "$T/bin/cvchg"
for k in 6.6-android15-8-4k 6.12-android16-6-4k 6.12-android16-5-4k 6.1-android14-11-4k 6.18-android17-5-4k; do
    printf 'dummy-ko' > "$T/ko/$k.ko"
done
( cd "$ROOT" && DIST_DIR="$T/dist" ENGINE_RUST_BIN="$T/bin/cvchg" ENGINE_KO_DIR="$T/ko" bash build.sh >/dev/null )
V=$(sed -n 's/^version=//p' "$ROOT/src/module/module.prop" | head -n 1)
Z="$T/dist/Ace6-ChargeKit-$V.zip"
[ -f "$Z" ] || { echo "FAIL: unified zip missing ($Z)" >&2; exit 1; }
L=$(unzip -l "$Z")
for f in engine/bin/cvchg engine/bin/ko/6.6-android15-8-4k.ko engine/bin/ko/6.18-android17-5-4k.ko \
         engine/service.sh engine/bin/pdqc-watch.sh engine/cvchg.conf \
         webroot/engine/js/main.js webroot/engine/js/ui.js webroot/engine/engine.css bin/cvchg; do
    printf '%s\n' "$L" | grep -q " $f$" || { echo "FAIL: unified zip missing $f" >&2; exit 1; }
done
unzip -q "$Z" -d "$T/x"
grep -q 'DEFAULT_MODULE_DIR = "/data/adb/modules/ace6_charge_kit"' "$T/x/webroot/engine/js/constants.js" || { echo "FAIL: embedded engine UI default dir not patched" >&2; exit 1; }
grep -q 'id="engine-root"' "$T/x/webroot/index.html" || { echo "FAIL: engine root missing in main page" >&2; exit 1; }
grep -q 'id="tab-overview"' "$T/x/webroot/index.html" || { echo "FAIL: engine DOM not embedded in main page" >&2; exit 1; }
grep -q 'id="cvToast"' "$T/x/webroot/index.html" || { echo "FAIL: engine toast id not renamed" >&2; exit 1; }
grep -q 'data-view="engine"' "$T/x/webroot/index.html" || { echo "FAIL: engine tab missing" >&2; exit 1; }
[ ! -f "$T/x/webroot/engine/index.html" ] || { echo "FAIL: separate engine page still shipped" >&2; exit 1; }
grep -q '#engine-root .tab-panel' "$T/x/webroot/engine/engine.css" || { echo "FAIL: engine CSS not scoped" >&2; exit 1; }
grep -q 'engine/js/main.js' "$T/x/webroot/index.html" || { echo "FAIL: engine scripts not injected" >&2; exit 1; }
if unzip -p "$Z" webroot/index.html | grep -q 'id="engine-ui"'; then echo "FAIL: old separate engine link remains" >&2; exit 1; fi
grep -q 'ACE6_EMBEDDED_ENGINE=1' "$T/x/service.sh" || { echo "FAIL: service does not start embedded engine" >&2; exit 1; }
grep -q 'engine/uninstall.sh' "$T/x/uninstall.sh" || { echo "FAIL: uninstall does not clean engine" >&2; exit 1; }
[ -f "$T/x/post-fs-data.sh" ] || { echo "FAIL: root post-fs-data missing" >&2; exit 1; }
[ -x "$T/x/bin/cvchg" ] || { echo "FAIL: bin/cvchg shim not executable" >&2; exit 1; }
grep -q 'engine/bin/cvchg' "$T/x/customize.sh" || { echo "FAIL: customize must restore exec bit on engine/bin/cvchg" >&2; exit 1; }
grep -q 'engine/bin/pdqc-watch.sh' "$T/x/customize.sh" || { echo "FAIL: customize must restore exec bit on pdqc-watch.sh" >&2; exit 1; }
grep -q 'set_perm "$MODPATH/$f" 0 0 0755' "$T/x/customize.sh" || { echo "FAIL: customize exec-perm loop missing" >&2; exit 1; }
python3 - "$T/x/customize.sh" <<'PYPERM'
import sys
s=open(sys.argv[1]).read()
a=s.index('set_perm_recursive "$MODPATH" 0 0 0755 0644')
b=s.index('set_perm "$MODPATH/$f" 0 0 0755')
assert a < b, 'exec-perm restore must come after recursive 0644'
for f in ('engine/bin/cvchg','engine/bin/pdqc-watch.sh','engine/service.sh','bin/cvchg','engine-policy.sh','coexist-apply.sh','protocol-detect.sh'):
    assert f in s, 'customize perms missing '+f
PYPERM
grep -q 'exec "$_eng/bin/cvchg"' "$T/x/bin/cvchg" || { echo "FAIL: bin/cvchg shim wrong" >&2; exit 1; }
# SKIP_ENGINE=1 is only for dev/CI tests and must not include engine files
( cd "$ROOT" && DIST_DIR="$T/dist2" SKIP_ENGINE=1 bash build.sh >/dev/null 2>&1 )
Z2="$T/dist2/Ace6-ChargeKit-$V.zip"
[ -f "$Z2" ] || { echo "FAIL: SKIP_ENGINE build missing" >&2; exit 1; }
unzip -l "$Z2" | grep -q ' engine/bin/cvchg$' && { echo "FAIL: SKIP_ENGINE zip unexpectedly contains engine binary" >&2; exit 1; }
# missing engine env must fail (release full build must not silently drop engine)
if ( cd "$ROOT" && DIST_DIR="$T/dist3" bash build.sh >/dev/null 2>&1 ); then
    echo "FAIL: build.sh succeeded without engine binaries (must fail for release full)" >&2; exit 1
fi
echo "unified package: OK (embedded engine binary+ko, engine UI embedded in main page/nav, service/uninstall hooks; SKIP_ENGINE dev mode verified)"
