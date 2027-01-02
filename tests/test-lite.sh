#!/bin/sh
# Lite: dtbo-only; keep jailbreak detection; keep BL unlock gate; ignore cvchg/kernel env.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
. "$ROOT/src/lite/lib/env.sh"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
printf '#!/bin/sh\nexit 0\n' > "$T/getprop"; chmod +x "$T/getprop"
ACE6_GETPROP="$T/getprop"
ACE6_CVCHG_MODULE_DIR="$T/cvchg"
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"; : > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
export ACE6_GETPROP ACE6_CVCHG_MODULE_DIR
export ACE6_CVCHG_SYSFS="$T/cvchg-sys"
export ACE6_EMBEDDED_ENGINE_DIR="$T/no-embedded-engine"
fail=0; n=0
expect() { n=$((n+1)); if [ "$1" != "$2" ]; then echo "FAIL $3: got [$1] want [$2]"; fail=$((fail+1)); fi; }
run() { # cmdline file, extra env assignment handled outside
    ACE6_CMDLINE_FILE="$1"; engine_select
}
# unlocked without cvchg: dtbo allowed
printf 'oplusboot.verifiedbootstate=orange androidboot.verifiedbootstate=orange androidboot.flash.locked=0\n' > "$T/unlocked"
ACE6_CVCHG_MODULE_DIR="$T/no-cvchg" ACE6_CMDLINE_FILE="$T/unlocked"; export ACE6_CVCHG_MODULE_DIR ACE6_CMDLINE_FILE; unset KSU_LATE_LOAD; engine_select
expect "$ENGINE" dtbo "unlocked engine"; expect "$ENGINE_REASON" bl-unlocked "unlocked reason"; expect "$DTBO_WRITE_ALLOWED" 1 "unlocked allowed"; expect "$BL_STATE" unlocked "unlocked BL"; expect "$CVCHG_STATE" missing "cvchg missing"; expect "$KERNEL_ENGINE" missing "kernel engine removed"; expect "$JAILBREAK" 0 "not jailbreak"
# unlocked + cvchg present: Lite must detect and deny (P1-4)
ACE6_CVCHG_MODULE_DIR="$T/cvchg" ACE6_CMDLINE_FILE="$T/unlocked"; export ACE6_CVCHG_MODULE_DIR ACE6_CMDLINE_FILE; unset KSU_LATE_LOAD; engine_select
expect "$ENGINE" dtbo "cvchg engine stays dtbo"; expect "$ENGINE_REASON" cvchg-present "cvchg reason"; expect "$DTBO_WRITE_ALLOWED" 0 "cvchg denied"; expect "$CVCHG_STATE" installed "cvchg detected"; expect "$KERNEL_ENGINE" missing "no kernel engine"
# locked
printf 'oplusboot.verifiedbootstate=green androidboot.verifiedbootstate=green\n' > "$T/locked"
ACE6_CMDLINE_FILE="$T/locked"; export ACE6_CMDLINE_FILE; unset KSU_LATE_LOAD; engine_select
expect "$ENGINE" dtbo "locked engine"; expect "$ENGINE_REASON" bl-locked "locked reason"; expect "$DTBO_WRITE_ALLOWED" 0 "locked denied"
# unknown
printf 'oplusboot.verifiedbootstate=yellow\n' > "$T/unknown"
ACE6_CMDLINE_FILE="$T/unknown"; export ACE6_CMDLINE_FILE; unset KSU_LATE_LOAD; engine_select
expect "$ENGINE" dtbo "unknown engine"; expect "$ENGINE_REASON" bl-unknown "unknown reason"; expect "$DTBO_WRITE_ALLOWED" 0 "unknown denied"
# jailbreak retained
KSU_LATE_LOAD=1 ACE6_CMDLINE_FILE="$T/unlocked"; export KSU_LATE_LOAD ACE6_CMDLINE_FILE; engine_select
expect "$JAILBREAK" 1 "jailbreak detected"; expect "$ENGINE_REASON" jailbreak "jailbreak reason"; expect "$DTBO_WRITE_ALLOWED" 0 "jailbreak denied"; expect "$ENGINE" dtbo "jailbreak dtbo engine"
unset KSU_LATE_LOAD
# static: no kernel environment whitelist in lite installer/service; no kernel engine branches in lite gates
if grep -qE 'match_env|NEW_ENV|mismatch\)' "$ROOT/src/lite/customize.sh" "$ROOT/src/lite/service.sh"; then echo "FAIL lite still binds kernel env"; fail=$((fail+1)); fi
if ! grep -q 'cvchg_detect' "$ROOT/src/lite/lib/env.sh" || ! grep -q 'cvchg-present' "$ROOT/src/lite/lib/env.sh"; then echo "FAIL lite must detect cvchg"; fail=$((fail+1)); fi
if grep -qE 'KERNEL_ENGINE.*cvchg|内核引擎=cvchg' "$ROOT/src/lite/customize.sh" "$ROOT/src/lite/service.sh" "$ROOT/src/lite/unthrottle/service.sh"; then echo "FAIL lite must not hand off to kernel engine"; fail=$((fail+1)); fi
if grep -q 'cvchg-present' "$ROOT/src/lite/customize.sh" || grep -q 'cvchg-present' "$ROOT/src/lite/webroot/app.js"; then :; else echo "FAIL lite UI/installer cvchg reason missing"; fail=$((fail+1)); fi
if ! grep -q 'jailbreak_mode' "$ROOT/src/lite/lib/env.sh"; then echo "FAIL lite lost jailbreak detection"; fail=$((fail+1)); fi
if ! grep -q 'ENV="lite"' "$ROOT/src/lite/customize.sh"; then echo "FAIL lite installer ENV"; fail=$((fail+1)); fi
if ! grep -q 'abort_clean "Lite 安装取消' "$ROOT/src/lite/customize.sh"; then echo "FAIL lite install must abort on gate"; fail=$((fail+1)); fi
if grep -qE '假回锁|内核引擎接管|DTBO_WRITE_ALLOWED=' "$ROOT/src/lite/webroot/app.js"; then echo "FAIL lite UI still exposes full-engine wording"; fail=$((fail+1)); fi
if grep -q 'v1.6.0-lite-ace6.65' "$ROOT/src/lite/module.prop" && grep -q '^id=ace6_charge_kit$' "$ROOT/src/lite/module.prop"; then :; else echo "FAIL lite module.prop"; fail=$((fail+1)); fi
if [ "$fail" -ne 0 ]; then echo "lite tests: $fail failed"; exit 1; fi
echo "lite tests: $n passed, 0 failed"
