#!/bin/sh
# Engine gate host tests: BL / jailbreak / cvchg detection + engine selection.
# Read-only: fake getprop + temp cmdline file + temp cvchg dirs; never reads real
# /proc/cmdline, never touches /sys/module/cvchg or /data/adb/modules.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
MOD="$ROOT/src/module"
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT HUP INT TERM

pass=0
fail=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }

# fake getprop reads key=value lines from $FAKE_PROPS; every scenario rewrites that file.
mkdir -p "$T/bin"
cat > "$T/bin/getprop" <<'ST'
#!/bin/sh
[ -n "${FAKE_PROPS:-}" ] || exit 0
awk -v k="$1" 'index($0, k "=") == 1 { print substr($0, length(k) + 2); exit }' "$FAKE_PROPS" 2>/dev/null
ST
chmod +x "$T/bin/getprop"

mkdir -p "$T/cvmod"
: > "$T/props"
: > "$T/cmdline"

export PATH="$T/bin:$PATH"
export FAKE_PROPS="$T/props"
export ACE6_CMDLINE_FILE="$T/cmdline"
export ACE6_CVCHG_MODULE_DIR="$T/cvmod"
export ACE6_CVCHG_SYSFS="$T/cvmod-sys"
export ACE6_GETPROP="$T/bin/getprop"
export ACE6_EMBEDDED_ENGINE_DIR="$T/no-embedded-engine"
# 既有用例按默认 coexist 基线（有 cvchg 让位、无 cvchg 回 dtbo）；dtbo/纯引擎策略在文末单独覆盖。
export ACE6_ENGINE_POLICY=coexist

props() { : > "$FAKE_PROPS"; for kv in "$@"; do printf '%s\n' "$kv" >> "$FAKE_PROPS"; done; }
cmdline() { : > "$ACE6_CMDLINE_FILE"; printf '%s\n' "$*" >> "$ACE6_CMDLINE_FILE"; }
reset_env() {
    props
    cmdline
    rm -rf "$ACE6_CVCHG_MODULE_DIR/bin" "$ACE6_CVCHG_SYSFS" "$ACE6_CVCHG_MODULE_DIR/logs"
    rm -f "$ACE6_CVCHG_MODULE_DIR/disable" "$ACE6_CVCHG_MODULE_DIR/remove"
    unset KSU_LATE_LOAD KSU_RUNTIME_MODE
}

OUT=""
SCENARIO=""
run_engine() {
    SCENARIO="$1"
    OUT=$(sh -c '. "$1/lib/env.sh"; engine_env' sh "$MOD" 2>&1)
}
field() { printf '%s\n' "$OUT" | sed -n "s/^$1=//p" | head -n 1; }
expect() {
    got=$(field "$1")
    if [ "$got" = "$2" ]; then ok; else bad "$SCENARIO: $1 expected [$2], got [$got]"; fi
}
expect_dtbo() {
    expect ENGINE dtbo
    expect ENGINE_REASON bl-unlocked
    expect DTBO_WRITE_ALLOWED 1
}
expect_kernel() { # reason
    expect ENGINE kernel
    expect ENGINE_REASON "$1"
    expect DTBO_WRITE_ALLOWED 0
}

# ---- 1. keymint/resetprop spoof: props green + flash=1, cmdline oplus orange ----
# oh_my_keymint resets ro.boot.verifiedbootstate=green / ro.boot.flash.locked=1,
# but the real bootloader state is only trustworthy in /proc/cmdline.
reset_env
props 'ro.boot.verifiedbootstate=green' 'ro.boot.flash.locked=1' 'vendor.boot.verifiedbootstate=green'
cmdline 'androidboot.serialno=abc oplusboot.verifiedbootstate=orange androidboot.flash.locked='
run_engine "keymint props green/1 + cmdline oplus orange"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 1
expect BL_SOURCE cmdline
expect JAILBREAK 0
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing

# ---- 2. clean real-device shape: cmdline oplusboot.verifiedbootstate=orange only ----
reset_env
cmdline 'androidboot.serialno=abc oplusboot.verifiedbootstate=orange rootwait'
run_engine "oplusboot orange"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline
expect JAILBREAK 0
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing

# ---- 3. cmdline green -> locked, kernel engine (even when props say orange/0) ----
reset_env
props 'ro.boot.verifiedbootstate=orange' 'ro.boot.flash.locked=0'
cmdline 'oplusboot.verifiedbootstate=green'
run_engine "cmdline green + props orange/0"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE green
expect FLASH_LOCKED 1
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline
expect JAILBREAK 0

# ---- 4. property flash.locked=1 (no cmdline vb) -> locked (props fallback) ----
reset_env
props 'ro.boot.flash.locked=1'
run_engine "props flash.locked=1"
expect_kernel bl-locked
expect BL_STATE locked
expect FLASH_LOCKED 1
expect VB_STATE unknown
expect PROPS_SPOOFED 0
expect BL_SOURCE props
expect JAILBREAK 0
expect KERNEL_ENGINE missing

# ---- 5. properties missing + cmdline orange -> dtbo ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
run_engine "props missing, cmdline orange"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect BL_SOURCE cmdline
expect PROPS_SPOOFED 0

# ---- 6. no information at all -> unknown, never writes dtbo ----
reset_env
run_engine "no BL info"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE unknown
expect FLASH_LOCKED unknown
expect PROPS_SPOOFED 0
expect BL_SOURCE none
expect JAILBREAK 0

# ---- 7. jailbreak wins over orange / green; BL is not guessed from JAILBREAK ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
KSU_LATE_LOAD=1 run_engine "KSU_LATE_LOAD + orange"
expect_kernel jailbreak
expect JAILBREAK 1
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline
reset_env
cmdline 'androidboot.verifiedbootstate=green'
KSU_RUNTIME_MODE=late-load run_engine "late-load + green"
expect_kernel jailbreak
expect JAILBREAK 1
expect BL_STATE locked
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline
reset_env
cmdline 'androidboot.verifiedbootstate=green'
run_engine "BL locked without jailbreak"
expect_kernel bl-locked
expect JAILBREAK 0
expect BL_SOURCE cmdline
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
KSU_LATE_LOAD=0 KSU_RUNTIME_MODE=normal run_engine "KSU vars off"
expect_dtbo
expect JAILBREAK 0
expect BL_SOURCE cmdline

# ---- 8. policy=kernel: cvchg installed (even not yet running) yields; no dtbo race ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
run_engine "cvchg installed, policy=kernel -> kernel/cvchg-present"
expect_kernel cvchg-present
expect CVCHG_STATE installed
expect KERNEL_ENGINE cvchg
expect JAILBREAK 0
expect BL_STATE unlocked
expect VB_STATE orange
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/ko"
run_engine "cvchg installed (bin/ko), policy=kernel -> kernel"
expect_kernel cvchg-present
expect CVCHG_STATE installed
expect KERNEL_ENGINE cvchg
# installed + controller lock -> kernel too
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin" "$ACE6_CVCHG_MODULE_DIR/logs/.cvchg.lock"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
run_engine "cvchg installed + controller lock, policy=kernel -> kernel"
expect_kernel cvchg-present
expect CVCHG_STATE installed
expect KERNEL_ENGINE cvchg

# ---- 9. cvchg running (sysfs exists) -> kernel/cvchg-present ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_SYSFS"
run_engine "cvchg running"
expect_kernel cvchg-present
expect CVCHG_STATE running
expect KERNEL_ENGINE cvchg
expect BL_SOURCE cmdline

# cvchg running wins over installed as CVCHG_STATE, but reason is still cvchg-present
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
run_engine "cvchg running + installed"
expect CVCHG_STATE running
expect_kernel cvchg-present

# ---- 9b. cvchg disabled / pending-removal must NOT count as kernel engine ----
# 模块目录带 disable 标记（已禁用但还没卸载）：不再算 installed，避免永久让位。
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
: > "$ACE6_CVCHG_MODULE_DIR/disable"
run_engine "cvchg disable marker + bin/cvchg"
expect_dtbo
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing
expect JAILBREAK 0
expect BL_STATE unlocked
expect BL_SOURCE cmdline

# remove 标记（待移除）同样不算 installed
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/ko"
: > "$ACE6_CVCHG_MODULE_DIR/remove"
run_engine "cvchg remove marker + bin/ko"
expect_dtbo
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing

# 只有标记、没有 bin（残留目录）：missing
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR"
: > "$ACE6_CVCHG_MODULE_DIR/disable"
run_engine "cvchg disable marker only"
expect_dtbo
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing

# sysfs 仍存在（内核模块已加载）：即使有 disable 标记也判 running
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin" "$ACE6_CVCHG_SYSFS"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
: > "$ACE6_CVCHG_MODULE_DIR/disable"
run_engine "cvchg disable marker + sysfs running"
expect_kernel cvchg-present
expect CVCHG_STATE running
expect KERNEL_ENGINE cvchg

# disable 标记不能压过 BL 锁定：仍按 bl-locked 判
reset_env
cmdline 'androidboot.verifiedbootstate=green'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
: > "$ACE6_CVCHG_MODULE_DIR/disable"
run_engine "cvchg disable marker + BL locked"
expect_kernel bl-locked
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing
expect BL_STATE locked
expect FLASH_LOCKED 1

# ---- 10. BL locked beats cvchg; cvchg missing keeps KERNEL_ENGINE=missing ----
reset_env
props 'ro.boot.flash.locked=1'
mkdir -p "$ACE6_CVCHG_SYSFS"
run_engine "BL locked + cvchg running"
expect_kernel bl-locked
expect CVCHG_STATE running
expect KERNEL_ENGINE cvchg
expect BL_SOURCE props
expect FLASH_LOCKED 1
reset_env
cmdline 'androidboot.verifiedbootstate=green'
run_engine "BL locked + cvchg missing"
expect_kernel bl-locked
expect CVCHG_STATE missing
expect KERNEL_ENGINE missing
expect DTBO_WRITE_ALLOWED 0
expect BL_SOURCE cmdline
expect FLASH_LOCKED 1

# ---- 11. cmdline authority and conflicts ----
# cmdline orange + cmdline flash.locked=1 -> conflict: never unlock
reset_env
cmdline 'oplusboot.verifiedbootstate=orange androidboot.flash.locked=1'
run_engine "cmdline orange + cmdline flash=1"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE orange
expect FLASH_LOCKED unknown
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline

# cmdline orange + cmdline vbmeta=locked -> conflict
reset_env
cmdline 'oplusboot.verifiedbootstate=orange androidboot.vbmeta.device_state=locked'
run_engine "cmdline orange + cmdline vbmeta locked"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE orange
expect FLASH_LOCKED unknown
expect BL_SOURCE cmdline

# oplusboot green wins over androidboot orange
reset_env
cmdline 'oplusboot.verifiedbootstate=green androidboot.verifiedbootstate=orange'
run_engine "cmdline oplus green + androidboot orange"
expect_kernel bl-locked
expect VB_STATE green
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# oplusboot orange + androidboot green -> green (locked)
reset_env
cmdline 'oplusboot.verifiedbootstate=orange androidboot.verifiedbootstate=green'
run_engine "cmdline oplus orange + androidboot green"
expect_kernel bl-locked
expect VB_STATE green
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# oplusboot orange + androidboot yellow -> conflict
reset_env
cmdline 'oplusboot.verifiedbootstate=orange androidboot.verifiedbootstate=yellow'
run_engine "cmdline oplus orange + androidboot yellow"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE unknown
expect FLASH_LOCKED unknown
expect BL_SOURCE cmdline

# props orange vs cmdline green -> locked (cmdline authoritative)
reset_env
props 'ro.boot.verifiedbootstate=orange'
cmdline 'androidboot.verifiedbootstate=green'
run_engine "prop orange vs cmdline green"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE green
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# props orange vs cmdline yellow -> cmdline yellow is authoritative -> unknown
reset_env
props 'ro.boot.verifiedbootstate=orange'
cmdline 'androidboot.verifiedbootstate=yellow'
run_engine "prop orange vs cmdline yellow"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE yellow
expect FLASH_LOCKED unknown
expect BL_SOURCE cmdline

# cmdline orange + props orange (no locked evidence) -> unlocked, no spoof flag
reset_env
props 'ro.boot.verifiedbootstate=orange'
cmdline 'oplusboot.verifiedbootstate=orange'
run_engine "cmdline orange + props orange"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline

# cmdline orange + props flash=1 only -> unlocked, spoof flag set, effective flash=0
reset_env
props 'ro.boot.flash.locked=1'
cmdline 'oplusboot.verifiedbootstate=orange'
run_engine "cmdline orange + props flash=1 only"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 1
expect BL_SOURCE cmdline

# cmdline orange + props vbmeta=locked -> unlocked, spoof flag set
reset_env
props 'ro.boot.vbmeta.device_state=locked'
cmdline 'oplusboot.verifiedbootstate=orange'
run_engine "cmdline orange + props vbmeta locked"
expect_dtbo
expect PROPS_SPOOFED 1
expect BL_SOURCE cmdline

# cmdline vb=orange + cmdline vbmeta=unlocked -> unlocked
reset_env
cmdline 'oplusboot.verifiedbootstate=orange androidboot.vbmeta.device_state=unlocked'
run_engine "cmdline orange + cmdline vbmeta unlocked"
expect_dtbo
expect BL_STATE unlocked
expect BL_SOURCE cmdline

# ---- 12. no cmdline vb: fall back to property logic (old rules retained) ----
# cmdline exists but has no vb; props green/1 -> locked
reset_env
props 'ro.boot.verifiedbootstate=green' 'ro.boot.flash.locked=1'
cmdline 'androidboot.serialno=abc'
run_engine "no cmdline vb + props green/1"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE green
expect FLASH_LOCKED 1
expect PROPS_SPOOFED 0
expect BL_SOURCE props

# no cmdline + props orange/flash=0 -> unlocked
reset_env
props 'ro.boot.verifiedbootstate=orange' 'ro.boot.flash.locked=0'
run_engine "no cmdline + props orange + flash=0"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect PROPS_SPOOFED 0
expect BL_SOURCE props

# props orange only -> unlocked
reset_env
props 'ro.boot.verifiedbootstate=orange'
run_engine "prop orange only"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect FLASH_LOCKED 0
expect BL_SOURCE props

# props flash.locked=0 + no vb -> unlocked
reset_env
props 'ro.boot.flash.locked=0'
run_engine "props flash.locked=0, no vb"
expect_dtbo
expect BL_STATE unlocked
expect FLASH_LOCKED 0
expect VB_STATE unknown
expect BL_SOURCE props

# props flash.locked=0 + vb green -> locked (locked evidence wins)
reset_env
props 'ro.boot.flash.locked=0' 'ro.boot.verifiedbootstate=green'
run_engine "props flash.locked=0 + vb green"
expect_kernel bl-locked
expect BL_STATE locked
expect FLASH_LOCKED 1
expect VB_STATE green
expect BL_SOURCE props

# props vb yellow -> unknown (not locked evidence, but not unlock)
reset_env
props 'ro.boot.verifiedbootstate=yellow'
run_engine "props vb yellow only"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE yellow
expect FLASH_LOCKED unknown
expect BL_SOURCE props

# props vb red -> unknown
reset_env
props 'ro.boot.verifiedbootstate=red'
run_engine "props vb red only"
expect_kernel bl-unknown
expect BL_STATE unknown
expect VB_STATE red
expect FLASH_LOCKED unknown
expect BL_SOURCE props

# garbage flash.locked value makes effective FLASH_LOCKED=unknown, must not unlock
reset_env
props 'ro.boot.flash.locked=true'
run_engine "garbage flash.locked"
expect_kernel bl-unknown
expect FLASH_LOCKED unknown
expect BL_SOURCE props

# cmdline unreadable + no props -> unknown (no unlock guess)
reset_env
export ACE6_CMDLINE_FILE="$T/missing-cmdline"
run_engine "cmdline unreadable"
expect_kernel bl-unknown
expect BL_STATE unknown
expect FLASH_LOCKED unknown
expect BL_SOURCE none
export ACE6_CMDLINE_FILE="$T/cmdline"

# ---- 13. no cmdline vb: cmdline flash.locked / vbmeta still authoritative ----
# cmdline flash.locked=0 only -> unlocked (cmdline flash=0 is explicit unlock evidence)
reset_env
cmdline 'androidboot.flash.locked=0'
run_engine "cmdline flash.locked=0 only"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE unknown
expect FLASH_LOCKED 0
expect BL_SOURCE cmdline

# cmdline flash.locked=1 only -> locked
reset_env
cmdline 'androidboot.flash.locked=1'
run_engine "cmdline flash.locked=1 only"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE unknown
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# cmdline vbmeta=locked only -> locked
reset_env
cmdline 'androidboot.vbmeta.device_state=locked'
run_engine "cmdline vbmeta locked only"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE unknown
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# cmdline flash.locked=0 + vbmeta locked -> locked
reset_env
cmdline 'androidboot.flash.locked=0 androidboot.vbmeta.device_state=locked'
run_engine "cmdline flash.locked=0 + vbmeta locked"
expect_kernel bl-locked
expect BL_STATE locked
expect FLASH_LOCKED 1
expect BL_SOURCE cmdline

# cmdline flash.locked=1 + props orange -> locked (cmdline flash authoritative)
reset_env
props 'ro.boot.verifiedbootstate=orange'
cmdline 'androidboot.flash.locked=1'
run_engine "cmdline flash=1 + props orange"
expect_kernel bl-locked
expect BL_STATE locked
expect VB_STATE orange
expect FLASH_LOCKED 1
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline

# cmdline flash.locked=0 + props flash=1 -> props locked evidence still locks
reset_env
props 'ro.boot.flash.locked=1'
cmdline 'androidboot.flash.locked=0'
run_engine "cmdline flash=0 + props flash=1"
expect_kernel bl-locked
expect BL_STATE locked
expect FLASH_LOCKED 1
expect BL_SOURCE props

# quoted cmdline value is stripped
reset_env
cmdline 'androidboot.verifiedbootstate="orange"'
run_engine "quoted cmdline orange"
expect_dtbo
expect BL_STATE unlocked
expect VB_STATE orange
expect BL_SOURCE cmdline

# ---- 14. DTBO_WRITE_ALLOWED is 1 only for dtbo (checked in every scenario above) ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
run_engine "explicit dtbo allowed"
expect DTBO_WRITE_ALLOWED 1
expect ENGINE dtbo
expect PROPS_SPOOFED 0
expect BL_SOURCE cmdline

# ---- 15. engine-status.sh: KEY=VALUE output, exit 0, no files written ----
reset_env
cmdline 'oplusboot.verifiedbootstate=orange'
before=$(ls -A "$T" | wc -l | tr -d ' ')
OUT=$(sh "$MOD/bin/engine-status.sh" 2>&1)
rc=$?
[ "$rc" = 0 ] && ok || bad "engine-status exit rc=$rc"
after=$(ls -A "$T" | wc -l | tr -d ' ')
[ "$before" = "$after" ] && ok || bad "engine-status wrote files in temp dir"
for key in ENGINE ENGINE_REASON BL_STATE VB_STATE FLASH_LOCKED JAILBREAK CVCHG_STATE KERNEL_ENGINE DTBO_WRITE_ALLOWED PROPS_SPOOFED BL_SOURCE ENGINE_POLICY; do
    printf '%s\n' "$OUT" | grep -q "^$key=" && ok || bad "engine-status missing $key"
done
n=$(printf '%s\n' "$OUT" | grep -c '^[A-Z_]*=')
[ "$n" = 12 ] && ok || bad "engine-status expected 12 keys, got $n"
SCENARIO="engine-status orange"
expect_dtbo
expect BL_SOURCE cmdline
expect PROPS_SPOOFED 0

# run from inside bin/ without a directory component (SELF_DIR fallback)
OUT=$(cd "$MOD/bin" && sh engine-status.sh 2>&1)
rc=$?
[ "$rc" = 0 ] && ok || bad "engine-status from bin rc=$rc"
printf '%s\n' "$OUT" | grep -qx 'ENGINE=dtbo' && ok || bad "engine-status from bin not dtbo"
printf '%s\n' "$OUT" | grep -qx 'PROPS_SPOOFED=0' && ok || bad "engine-status from bin spoofed flag"

# engine-status reflects non-dtbo gating too
reset_env
cmdline 'androidboot.verifiedbootstate=green'
OUT=$(sh "$MOD/bin/engine-status.sh" 2>&1)
printf '%s\n' "$OUT" | grep -qx 'ENGINE=kernel' && ok || bad "engine-status green not kernel"
printf '%s\n' "$OUT" | grep -qx 'ENGINE_REASON=bl-locked' && ok || bad "engine-status green reason"
printf '%s\n' "$OUT" | grep -qx 'DTBO_WRITE_ALLOWED=0' && ok || bad "engine-status green allowed"

# engine-status keymint scenario
reset_env
props 'ro.boot.verifiedbootstate=green' 'ro.boot.flash.locked=1'
cmdline 'oplusboot.verifiedbootstate=orange'
OUT=$(sh "$MOD/bin/engine-status.sh" 2>&1)
printf '%s\n' "$OUT" | grep -qx 'ENGINE=dtbo' && ok || bad "engine-status keymint not dtbo"
printf '%s\n' "$OUT" | grep -qx 'BL_STATE=unlocked' && ok || bad "engine-status keymint not unlocked"
printf '%s\n' "$OUT" | grep -qx 'PROPS_SPOOFED=1' && ok || bad "engine-status keymint spoofed flag"
printf '%s\n' "$OUT" | grep -qx 'BL_SOURCE=cmdline' && ok || bad "engine-status keymint source"
printf '%s\n' "$OUT" | grep -qx 'FLASH_LOCKED=0' && ok || bad "engine-status keymint effective flash"
printf '%s\n' "$OUT" | grep -qx 'VB_STATE=orange' && ok || bad "engine-status keymint vb"

# ---- policy=dtbo (default): partition first; engine yields on its side ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_SYSFS"
ACE6_ENGINE_POLICY=dtbo run_engine "policy=dtbo + cvchg running -> dtbo"
expect_dtbo
expect CVCHG_STATE running
expect KERNEL_ENGINE cvchg
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
ACE6_ENGINE_POLICY=dtbo run_engine "policy=dtbo + cvchg installed -> dtbo"
expect_dtbo
expect CVCHG_STATE installed
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_SYSFS"
ACE6_ENGINE_POLICY=dtbo KSU_LATE_LOAD=1 run_engine "policy=dtbo + jailbreak -> kernel"
expect_kernel jailbreak
reset_env
cmdline 'androidboot.verifiedbootstate=green'
mkdir -p "$ACE6_CVCHG_SYSFS"
ACE6_ENGINE_POLICY=dtbo run_engine "policy=dtbo + BL locked -> kernel"
expect_kernel bl-locked
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
ACE6_ENGINE_POLICY=dtbo run_engine "policy=dtbo + no cvchg -> dtbo"
expect_dtbo
# file override
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_SYSFS"
printf 'kernel\n' > "$T/policy"; ACE6_ENGINE_POLICY= ACE6_ENGINE_POLICY_FILE="$T/policy" run_engine "policy file=kernel -> kernel"
expect_kernel cvchg-present
# ---- embedded engine (full unified package): engine/ inside ChargeKit module ----
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
EMB="$T/ck-mod/engine"; mkdir -p "$EMB/bin"; : > "$EMB/bin/cvchg"
ACE6_EMBEDDED_ENGINE_DIR="$EMB" run_engine "embedded engine (coexist default) -> kernel"
expect_kernel cvchg-present
expect CVCHG_STATE installed
expect KERNEL_ENGINE cvchg
# embedded engine + external cvchg disabled -> embedded still counts
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"; : > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"; : > "$ACE6_CVCHG_MODULE_DIR/disable"
ACE6_EMBEDDED_ENGINE_DIR="$EMB" run_engine "embedded engine + external cvchg disabled -> kernel"
expect_kernel cvchg-present
expect CVCHG_STATE installed
# embedded engine under policy=dtbo -> dtbo (engine yields by policy)
ACE6_EMBEDDED_ENGINE_DIR="$EMB" ACE6_ENGINE_POLICY=dtbo run_engine "embedded engine + policy=dtbo -> dtbo"
expect_dtbo
expect CVCHG_STATE installed
# no embedded, no external -> missing/dtbo
rm -rf "$EMB"
ACE6_ENGINE_POLICY=coexist run_engine "no engine anywhere -> dtbo"
expect_dtbo
expect CVCHG_STATE missing

# policy file "engine" (helper writes engine) is accepted as pure engine
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
printf 'engine\n' > "$T/policy"; ACE6_ENGINE_POLICY= ACE6_ENGINE_POLICY_FILE="$T/policy" run_engine "policy file=engine + no cvchg -> kernel/engine-missing"
expect ENGINE kernel
expect ENGINE_REASON engine-missing
# invalid value defaults to coexist: no cvchg -> dtbo; cvchg running -> kernel
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
printf 'bogus\n' > "$T/policy"; ACE6_ENGINE_POLICY= ACE6_ENGINE_POLICY_FILE="$T/policy" run_engine "policy file bogus + no cvchg -> dtbo"
expect_dtbo
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_SYSFS"
ACE6_ENGINE_POLICY= ACE6_ENGINE_POLICY_FILE="$T/policy" run_engine "policy file bogus + cvchg running -> kernel"
expect_kernel cvchg-present
# pure engine policy: no cvchg still stays kernel (does not fall back to dtbo)
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
ACE6_ENGINE_POLICY=kernel run_engine "pure engine policy + no cvchg -> kernel/engine-missing"
expect ENGINE kernel
expect ENGINE_REASON engine-missing
expect KERNEL_ENGINE missing
expect DTBO_WRITE_ALLOWED 0
# alias engine same as kernel
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
ACE6_ENGINE_POLICY=engine run_engine "pure engine alias + no cvchg -> kernel"
expect ENGINE kernel
expect ENGINE_REASON engine-missing
# policy=coexist: 引擎在（installed）即让位，dtbo 静态项由 coexist-apply.sh 负责
reset_env
cmdline 'androidboot.verifiedbootstate=orange'
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"
: > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
ACE6_ENGINE_POLICY=coexist run_engine "policy=coexist + cvchg installed -> kernel"
expect_kernel cvchg-present

# ---- engine-policy helper: auto recommendation / set / status ----
PT="$T/policy-mod"; mkdir -p "$PT/lib" "$PT/bin" "$T/proto-vot"
cp "$MOD/lib/env.sh" "$PT/lib/env.sh"
cp "$MOD/bin/protocol-detect.sh" "$MOD/bin/engine-policy.sh" "$PT/bin/"
: > "$T/proto-vot/WIRED_ICL"
rm -rf "$ACE6_CVCHG_MODULE_DIR/bin" "$ACE6_CVCHG_SYSFS"
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" ACE6_VOTABLE_DIR="$T/proto-vot" ACE6_OPLUS_CHG_DIR="$T/proto-sys" CVCHG_STATE=missing MODDIR="$PT" sh "$PT/bin/engine-policy.sh" status 2>/dev/null | grep -q 'recommend=dtbo' && ok || bad "policy helper: no cvchg -> recommend dtbo"
rm -rf "$ACE6_CVCHG_MODULE_DIR/bin" "$ACE6_CVCHG_SYSFS"; mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"; : > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
: > "$T/proto-vot/UFCS_CURR"
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" ACE6_VOTABLE_DIR="$T/proto-vot" ACE6_OPLUS_CHG_DIR="$T/proto-sys" ACE6_CVCHG_MODULE_DIR="$ACE6_CVCHG_MODULE_DIR" ACE6_CVCHG_SYSFS="$ACE6_CVCHG_SYSFS" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy" 2>/dev/null)" = "coexist" ] && ok || bad "policy helper auto with cvchg+ufcs should write coexist"
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" set kernel >/dev/null 2>&1
[ "$(cat "$PT/engine_policy" 2>/dev/null)" = "engine" ] && ok || bad "policy helper set kernel should write engine"
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" set bad >/dev/null 2>&1 && bad "policy helper accepted bad mode" || ok
# no cvchg + auto -> dtbo
rm -rf "$ACE6_CVCHG_MODULE_DIR/bin"
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" ACE6_VOTABLE_DIR="$T/proto-vot" ACE6_OPLUS_CHG_DIR="$T/proto-sys" ACE6_CVCHG_MODULE_DIR="$ACE6_CVCHG_MODULE_DIR" ACE6_CVCHG_SYSFS="$ACE6_CVCHG_SYSFS" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy" 2>/dev/null)" = "dtbo" ] && ok || bad "policy helper auto without cvchg should write dtbo"
# jailbreak / BL locked -> pure engine even with cvchg
mkdir -p "$ACE6_CVCHG_MODULE_DIR/bin"; : > "$ACE6_CVCHG_MODULE_DIR/bin/cvchg"
cmdline 'androidboot.verifiedbootstate=green'
ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" ACE6_VOTABLE_DIR="$T/proto-vot" ACE6_OPLUS_CHG_DIR="$T/proto-sys" ACE6_CMDLINE_FILE="$T/cmdline" ACE6_CVCHG_MODULE_DIR="$ACE6_CVCHG_MODULE_DIR" ACE6_CVCHG_SYSFS="$ACE6_CVCHG_SYSFS" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy" 2>/dev/null)" = "engine" ] && ok || bad "policy helper auto BL locked -> engine"
cmdline 'androidboot.verifiedbootstate=orange androidboot.flash.locked=0'
KSU_LATE_LOAD=1 ACE6_ENGINE_POLICY_FILE="$PT/engine_policy" ACE6_VOTABLE_DIR="$T/proto-vot" ACE6_OPLUS_CHG_DIR="$T/proto-sys" ACE6_CMDLINE_FILE="$T/cmdline" ACE6_CVCHG_MODULE_DIR="$ACE6_CVCHG_MODULE_DIR" ACE6_CVCHG_SYSFS="$ACE6_CVCHG_SYSFS" MODDIR="$PT" sh "$PT/bin/engine-policy.sh" auto >/dev/null 2>&1
[ "$(cat "$PT/engine_policy" 2>/dev/null)" = "engine" ] && ok || bad "policy helper auto jailbreak -> engine"
unset KSU_LATE_LOAD

echo "engine gate host simulation: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
