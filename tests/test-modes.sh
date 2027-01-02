#!/bin/sh
# Host/GitHub mock simulation for the 3-mode matrix (no real device, no real dtbo write).
# Verifies: coexist-apply -> correct profiles/device + simulated 3000/2000 state; policy/BL/protocol gates;
# engine-policy helper auto/set; protocol-detect recommendations.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT HUP INT TERM
PT="$T/mod"; mkdir -p "$PT/lib" "$PT/bin" "$T/vot" "$T/sys" "$T/cvchg"
cp "$ROOT/src/module/lib/env.sh" "$PT/lib/"
cp "$ROOT/src/module/bin/protocol-detect.sh" "$ROOT/src/module/bin/engine-policy.sh" "$ROOT/src/module/bin/coexist-apply.sh" "$PT/bin/"
cat > "$T/getprop" <<'ST'
#!/bin/sh
exit 0
ST
cat > "$PT/bin/obk" <<'ST'
#!/bin/sh
echo "$*" >> "$OBK_LOG"
case "$*" in
  *" prof apply"*) echo 3000 > "$DT_STATE" ;;
  *" prof revert"*) echo 2000 > "$DT_STATE" ;;
  *" prof list"*) echo "  pdqc_27w 开 未写入 dtbo" ;;
esac
exit 0
ST
chmod +x "$T/getprop" "$PT/bin/obk" "$PT/bin/"*.sh
printf 'androidboot.verifiedbootstate=orange androidboot.flash.locked=0\n' > "$T/unlocked"
printf 'androidboot.verifiedbootstate=green\n' > "$T/locked"
: > "$T/vot/WIRED_ICL"; : > "$T/vot/UFCS_CURR"
mkdir -p "$T/cvchg/bin"; : > "$T/cvchg/bin/cvchg"
export ACE6_CMDLINE_FILE="$T/unlocked" ACE6_GETPROP="$T/getprop" ACE6_CVCHG_MODULE_DIR="$T/cvchg" ACE6_CVCHG_SYSFS="$T/no-sys"
export ACE6_VOTABLE_DIR="$T/vot" ACE6_OPLUS_CHG_DIR="$T/sys" OBK_LOG="$T/obk.log" DT_STATE="$T/dt.state"
export ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" MODDIR="$PT"
export ACE6_EMBEDDED_ENGINE_DIR="$T/no-embedded-engine"
pass=0; fail=0
ok(){ pass=$((pass+1)); }; bad(){ echo "FAIL: $*" >&2; fail=$((fail+1)); }
expect_rc(){ label=$1 want=$2 got=$3; [ "$want" = "$got" ] && ok || bad "$label rc=$got want=$want"; }
# 1. coexist apply (unlocked, cvchg installed, wired+ufcs) -> expected args + simulated 3000
printf 'coexist\n' > "$PT/engine_policy"; : > "$T/obk.log"; echo 2000 > "$T/dt.state"
sh "$PT/bin/coexist-apply.sh" apply >"$T/apply.out" 2>&1; rc=$?
expect_rc "coexist apply" 0 "$rc"
grep -q -- "--profiles $PT/profiles --root /data/obk prof apply" "$T/obk.log" && ok || bad "coexist apply args wrong: $(cat "$T/obk.log")"
[ "$(cat "$T/dt.state")" = 3000 ] && ok || bad "coexist apply state not 3000 (mock)"
grep -q 'recommend=coexist' "$T/apply.out" && ok || bad "coexist apply did not log protocol recommendation"
# 2. revert -> main profile, state 2000
: > "$T/obk.log"; sh "$PT/bin/coexist-apply.sh" revert >/dev/null 2>&1; rc=$?
expect_rc "coexist revert" 0 "$rc"
grep -q -- "--profiles $PT/profiles --root /data/obk prof revert" "$T/obk.log" && ok || bad "coexist revert args wrong"
[ "$(cat "$T/dt.state")" = 2000 ] && ok || bad "coexist revert state not 2000 (mock)"
# 3. policy != coexist -> 2, no obk call
printf 'dtbo\n' > "$PT/engine_policy"; : > "$T/obk.log"
sh "$PT/bin/coexist-apply.sh" apply >/dev/null 2>&1; rc=$?
expect_rc "apply under dtbo policy" 2 "$rc"; [ ! -s "$T/obk.log" ] && ok || bad "obk called under dtbo policy"
# 4. BL locked -> 3
printf 'coexist\n' > "$PT/engine_policy"; ACE6_CMDLINE_FILE="$T/locked" sh "$PT/bin/coexist-apply.sh" apply >/dev/null 2>&1; rc=$?
expect_rc "apply BL locked" 3 "$rc"
# 5. no wired -> 4
export ACE6_CMDLINE_FILE="$T/unlocked"; mv "$T/vot/WIRED_ICL" "$T/WIRED.off"
sh "$PT/bin/coexist-apply.sh" apply >/dev/null 2>&1; rc=$?
expect_rc "apply no wired" 4 "$rc"
mv "$T/WIRED.off" "$T/vot/WIRED_ICL"
# 6. engine-policy helper: cvchg + ufcs -> coexist; no wired -> engine; no cvchg -> dtbo; set kernel -> engine
: > "$PT/engine_policy"
sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy")" = coexist ] && ok || bad "auto with cvchg+ufcs -> coexist"
mv "$T/vot/WIRED_ICL" "$T/WIRED.off"; mv "$T/vot/UFCS_CURR" "$T/UFCS.off"
sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy")" = engine ] && ok || bad "auto no wired -> engine"
mv "$T/WIRED.off" "$T/vot/WIRED_ICL"; mv "$T/UFCS.off" "$T/vot/UFCS_CURR"
rm -rf "$T/cvchg/bin"
sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy")" = dtbo ] && ok || bad "auto without cvchg -> dtbo"
sh "$PT/bin/engine-policy.sh" set kernel >/dev/null 2>&1
[ "$(cat "$PT/engine_policy")" = engine ] && ok || bad "set kernel -> engine"
if [ "$fail" -ne 0 ]; then echo "modes simulation: $fail failed, $pass passed"; exit 1; fi
echo "modes simulation: $pass passed, 0 failed (mock dtbo state 3000/2000; no real partition write)"
