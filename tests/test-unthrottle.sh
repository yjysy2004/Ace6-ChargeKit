#!/bin/sh
# Host simulation tests for Ace6 ChargeKit unthrottle state/ownership/config.
# Uses ONLY temporary directories; never touches /proc/oplus-votable or /sys.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT HUP INT TERM

export MODDIR="$T/mod"
export ACE6_VT="$T/vt"
export ACE6_STATE_DIR="$T/state"
export ACE6_SYS="$T/sys"
export ACE6_LOG="$T/run.log"
export ACE6_BOOT_ID="testboot1"
mkdir -p "$ACE6_VT" "$ACE6_STATE_DIR" "$ACE6_SYS/class/power_supply/usb" "$ACE6_SYS/class/power_supply/battery" "$MODDIR/unthrottle"

# shellcheck disable=SC1090
. "$ROOT/src/module/unthrottle/common.sh"
CONF="$T/config.conf"
STATE_DIR="$ACE6_STATE_DIR"
VOTERS="$STATE_DIR/voters.conf"
LOCK_DIR="$STATE_DIR/runtime.lock"
HORAE_STATE="$STATE_DIR/horae.state"
LEGACY_STATE="$MODDIR/.forced"

pass=0
fail=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }
assert_eq() { if [ "$1" = "$2" ]; then ok; else bad "${3:-assert}: expected [$2], got [$1]"; fi; }
assert_file() { if [ -f "$1" ]; then ok; else bad "${2:-file}: missing $1"; fi; }
assert_no_file() { if [ -f "$1" ]; then bad "${2:-file}: should not exist $1"; else ok; fi; }

mkv() { # voter orig_active orig_val
    mkdir -p "$ACE6_VT/$1"
    printf '%s\n' "${2:-0}" > "$ACE6_VT/$1/force_active"
    printf '%s\n' "${3:-0}" > "$ACE6_VT/$1/force_val"
    printf '%s\n' "X: MAX_VOTER: en=1 v=5000" > "$ACE6_VT/$1/status"
}
fa() { cat "$ACE6_VT/$1/force_active" 2>/dev/null; }
fv() { cat "$ACE6_VT/$1/force_val" 2>/dev/null; }

# ---- temp_c: valid / -1 / missing / junk / out-of-range ----
printf '41300' > "$T/t_ok";    assert_eq "$(temp_c "$T/t_ok")" 41 "temp valid"
printf -- '-1' > "$T/t_neg";   assert_eq "$(temp_c "$T/t_neg")" 999 "temp -1"
printf 'abc' > "$T/t_bad";     assert_eq "$(temp_c "$T/t_bad")" 999 "temp junk"
printf '999999' > "$T/t_hi";   assert_eq "$(temp_c "$T/t_hi")" 999 "temp out of range"
assert_eq "$(temp_c "$T/missing")" 999 "temp missing"

# ---- voter ownership ----
state_init
mkv TEST_CURR 0 123
set_voter TEST_CURR 5000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "claim new voter rc"
assert_eq "$(fa TEST_CURR)" 1 "claim active"
assert_eq "$(fv TEST_CURR)" 5000 "claim value"
voter_owned TEST_CURR; assert_eq "$?" 0 "claim owned"
assert_eq "$(voter_field TEST_CURR 5)" 123 "claim orig val saved"
release_voter TEST_CURR >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "release rc"
assert_eq "$(fa TEST_CURR)" 0 "release active"
assert_eq "$(fv TEST_CURR)" 123 "release restores orig val"
voter_owned TEST_CURR; assert_eq "$?" 1 "release drops ownership"

# system-owned voter must not be taken over
mkv SYS_CURR 1 777
set_voter SYS_CURR 5000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "system-owned conflict rc"
assert_eq "$(fa SYS_CURR)" 1 "system-owned active preserved"
assert_eq "$(fv SYS_CURR)" 777 "system-owned value preserved"
voter_owned SYS_CURR; assert_eq "$?" 1 "system-owned not owned"

# owned value changed externally -> release must not clear/restore
mkv EXT_CURR 0 10
set_voter EXT_CURR 5000 0 "" >/dev/null 2>&1
printf '6000\n' > "$ACE6_VT/EXT_CURR/force_val"
set_voter EXT_CURR 4000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "external change conflict rc"
assert_eq "$(fv EXT_CURR)" 6000 "external change value preserved"
voter_owned EXT_CURR; assert_eq "$?" 1 "external change drops ownership"
unforce_all >/dev/null 2>&1
assert_eq "$(fa EXT_CURR)" 1 "unforce_all does not clear external forced active"
assert_eq "$(fv EXT_CURR)" 6000 "unforce_all does not clear external value"

# old-boot ownership records must not clear current system values
mkv OLD_CURR 1 5000
printf 'OLD_CURR|%s|oldboot|0|0|5000|1\n' "$OWNER_ID" >> "$VOTERS"
unforce_all >/dev/null 2>&1
assert_eq "$(fa OLD_CURR)" 1 "old-boot active preserved"
assert_eq "$(fv OLD_CURR)" 5000 "old-boot value preserved"
grep -q '^OLD_CURR|' "$VOTERS" && bad "old-boot record should be dropped" || ok

# same-boot owned voter can be released by unforce_all
mkv ALL_CURR 0 22
set_voter ALL_CURR 3333 0 "" >/dev/null 2>&1
unforce_all >/dev/null 2>&1
assert_eq "$(fa ALL_CURR)" 0 "unforce_all releases own active"
assert_eq "$(fv ALL_CURR)" 22 "unforce_all restores own orig"

# repeated release is safe (engine switch / watchdog restart may release twice)
mkv RPT_CURR 0 77
set_voter RPT_CURR 8888 0 "" >/dev/null 2>&1
unforce_all >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "first unforce_all rc"
assert_eq "$(fa RPT_CURR)" 0 "first release active"
assert_eq "$(fv RPT_CURR)" 77 "first release restores orig"
unforce_all >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "second unforce_all rc"
assert_eq "$(fa RPT_CURR)" 0 "second release keeps active 0"
assert_eq "$(fv RPT_CURR)" 77 "second release keeps orig"
voter_owned RPT_CURR; assert_eq "$?" 1 "second release keeps ownership dropped"

# ---- lock ----
acquire_lock >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "acquire lock"
[ -f "$LOCK_DIR/pid" ] && ok || bad "lock pid file missing"
acquire_lock >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "duplicate lock rejected"
release_lock
acquire_lock >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "reacquire lock"
release_lock
mkdir -p "$LOCK_DIR"; printf '999999\n' > "$LOCK_DIR/pid"; printf 'oldboot\n' > "$LOCK_DIR/boot"
acquire_lock >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "stale lock cleaned"
assert_eq "$(cat "$LOCK_DIR/pid" 2>/dev/null)" "$$" "new pid in lock"
release_lock

# ---- legacy .forced is archived, not unforced ----
printf 'COOL_DOWN\nVOOC_CURR\n' > "$LEGACY_STATE"
migrate_legacy >/dev/null 2>&1
assert_no_file "$LEGACY_STATE" "legacy file moved"
ls "$STATE_DIR/archive"/legacy-forced-* >/dev/null 2>&1 && ok || bad "legacy archive missing"

# ---- config validation / last-valid fallback ----
write_cfg() {
    cat > "$CONF" <<'CFG'
ENABLE=1
SCREEN_RELAX=1
THERMAL_RELAX=0
STOP_HORAE=1
HORAE_RESTART_DELAY=60
POLL_SEC=1
BATT_TEMP_LIMIT=45
USB_TEMP_LIMIT=50
MAX_BATT_TEMP_LIMIT=48
MAX_USB_TEMP_LIMIT=53
TEMP_HYSTERESIS=3
LIFT_COOL_DOWN="USER_VOTER"
LIFT_VOOC_CURR="HIDL_VOTER USER_VOTER SLOW_CHG_VOTER"
LIFT_PPS_CURR="HIDL_VOTER LED_ON_VOTER"
LIFT_UFCS_CURR="HIDL_VOTER"
LIFT_WIRED_ICL="HIDL_VOTER COOL_DOWN_VOTER STRATEGY_VOTER USER_VOTER"
LIFT_WIRED_FCC="LED_ON_VOTER USER_VOTER"
LIFT_VOOC_DISABLE="SHELL_TEMP_VOTER"
NEUTRAL_COOL_DOWN=0
CAP_VOOC_CURR=0
CAP_PPS_CURR=0
CAP_UFCS_CURR=0
CFG
}
CFG_BAD=0
config_defaults
write_cfg
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "valid config load"
assert_eq "$POLL_SEC" 1 "valid POLL"
assert_eq "$LIFT_VOOC_CURR" "HIDL_VOTER USER_VOTER SLOW_CHG_VOTER" "quoted lift list"
assert_file "$CONFIG_VALID" "config.valid snapshot"

sed -i 's/^POLL_SEC=.*/POLL_SEC=0/' "$CONF"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "invalid POLL rejected"
assert_eq "$POLL_SEC" 1 "invalid config keeps previous POLL"

sed -i 's/^POLL_SEC=.*/POLL_SEC=7/; s/^BATT_TEMP_LIMIT=.*/BATT_TEMP_LIMIT=46/' "$CONF"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "second valid load"
assert_eq "$POLL_SEC" 7 "valid change applied"
assert_eq "$BATT_TEMP_LIMIT" 46 "valid temp change applied"
sed -i 's/^ENABLE=.*/ENABLE=yes/' "$CONF"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "invalid ENABLE rejected"
assert_eq "$ENABLE" 1 "invalid ENABLE keeps previous"
assert_eq "$BATT_TEMP_LIMIT" 46 "invalid config keeps last valid snapshot"

# malformed line rejected
printf 'BROKEN LINE\n' >> "$CONF"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "malformed config rejected"

# ---- safe defaults / missing config / partial config ----
config_defaults
assert_eq "$SCREEN_RELAX" 0 "config_defaults SCREEN_RELAX safe"
assert_eq "$STOP_HORAE" 0 "config_defaults STOP_HORAE safe"
cp "$CONF" "$T/cfg.bak" 2>/dev/null || true; cp "$CONFIG_VALID" "$T/valid.bak" 2>/dev/null || true
printf 'ENABLE=1\nPOLL_SEC=1\n' > "$CONF"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "partial config accepted"
assert_eq "$SCREEN_RELAX" 0 "partial config SCREEN_RELAX default off"
assert_eq "$STOP_HORAE" 0 "partial config STOP_HORAE default off"
rm -f "$CONF" "$CONFIG_VALID"
load_config >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "missing config rejected"
assert_eq "$ENABLE" 0 "missing config disables intervention"
cp "$T/cfg.bak" "$CONF" 2>/dev/null || true; cp "$T/valid.bak" "$CONFIG_VALID" 2>/dev/null || true

# ---- force_active/force_val unavailable must not be guessed ----
mkdir -p "$ACE6_VT/BAD_FA"; printf 'junk\n' > "$ACE6_VT/BAD_FA/force_active"; printf '100\n' > "$ACE6_VT/BAD_FA/force_val"
set_voter BAD_FA 5000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "junk force_active rejected"
assert_eq "$(cat "$ACE6_VT/BAD_FA/force_active")" junk "junk force_active untouched"
voter_owned BAD_FA; assert_eq "$?" 1 "junk force_active not owned"
mkdir -p "$ACE6_VT/BAD_FV"; printf '0\n' > "$ACE6_VT/BAD_FV/force_active"; rm -f "$ACE6_VT/BAD_FV/force_val"
set_voter BAD_FV 5000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "missing force_val rejected"
assert_eq "$(cat "$ACE6_VT/BAD_FV/force_active")" 0 "missing force_val not activated"
# release keeps ownership if force_active becomes unreadable
mkv REL_CURR 0 50
set_voter REL_CURR 4000 0 "" >/dev/null 2>&1
printf 'junk\n' > "$ACE6_VT/REL_CURR/force_active"
release_voter REL_CURR >/dev/null 2>&1; rc=$?
assert_eq "$rc" 2 "release with unreadable active returns 2"
voter_owned REL_CURR; assert_eq "$?" 0 "ownership retained on unreadable active"
printf '1\n' > "$ACE6_VT/REL_CURR/force_active"
release_voter REL_CURR >/dev/null 2>&1
# unparsable /status must not acquire
mkdir -p "$ACE6_VT/BAD_STATUS"; printf '0\n' > "$ACE6_VT/BAD_STATUS/force_active"; printf '100\n' > "$ACE6_VT/BAD_STATUS/force_val"
printf 'NO EFFECTIVE LINE\n' > "$ACE6_VT/BAD_STATUS/status"
assert_eq "$(elect BAD_STATUS '')" "invalid 0 0 none" "elect invalid type"
# ui-config get returns effective safe defaults for missing keys
UD2="$T/ui2"; mkdir -p "$UD2"
cp "$ROOT/src/module/unthrottle/ui-config.sh" "$UD2/ui-config.sh"
cp "$ROOT/src/module/unthrottle/common.sh" "$UD2/common.sh"
printf 'ENABLE=1\n' > "$UD2/config.conf"
gout=$(ACE6_CONF="$UD2/config.conf" sh "$UD2/ui-config.sh" get 2>/dev/null)
echo "$gout" | grep -qx 'ENABLE=1' && ok || bad "ui get ENABLE"
echo "$gout" | grep -qx 'SCREEN_RELAX=0' && ok || bad "ui get SCREEN_RELAX default 0"
echo "$gout" | grep -qx 'STOP_HORAE=0' && ok || bad "ui get STOP_HORAE default 0"

# ---- uninstall stops running service (fake service with TERM trap) ----
US="$T/umod2"; UST2="$T/ustate2"; UVT2="$T/uvt2"
mkdir -p "$US/unthrottle" "$UST2/runtime.lock" "$UVT2/OWN_CURR"
cp "$ROOT/src/module/unthrottle/common.sh" "$US/unthrottle/common.sh"
cp "$ROOT/src/module/unthrottle/uninstall.sh" "$US/unthrottle/uninstall.sh"
printf '1\n' > "$UVT2/OWN_CURR/force_active"; printf '500\n' > "$UVT2/OWN_CURR/force_val"
printf 'OWN_CURR|%s|uboot1|0|10|500|1\n' "$OWNER_ID" > "$UST2/voters.conf"
cat > "$US/unthrottle/service.sh" <<'ST'
#!/bin/sh
trap 'echo term > "$TERM_MARK"; exit 0' TERM INT HUP
while true; do sleep 0.2 2>/dev/null || sleep 1; done
ST
TERM_MARK="$T/term_mark"; export TERM_MARK; rm -f "$TERM_MARK"
sh "$US/unthrottle/service.sh" & spid=$!
printf '%s\n' "$spid" > "$UST2/runtime.lock/pid"; printf 'uboot1\n' > "$UST2/runtime.lock/boot"
ACE6_VT="$UVT2" ACE6_STATE_DIR="$UST2" ACE6_LOG="$T/ulog2" ACE6_BOOT_ID=uboot1 sh "$US/unthrottle/uninstall.sh" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "uninstall with service rc"
[ -f "$TERM_MARK" ] && ok || bad "uninstall did not TERM service"
kill -0 "$spid" 2>/dev/null && bad "service still alive after uninstall" || ok
wait "$spid" 2>/dev/null
assert_eq "$(cat "$UVT2/OWN_CURR/force_active" 2>/dev/null)" 0 "uninstall after service released owner"
[ ! -d "$UST2/runtime.lock" ] && ok || bad "uninstall left runtime.lock"

# ---- ui-config atomic multi-key ----
UD="$T/ui"; mkdir -p "$UD"
cp "$ROOT/src/module/unthrottle/ui-config.sh" "$UD/ui-config.sh"
cp "$CONF" "$UD/config.conf" 2>/dev/null || write_cfg
printf 'ENABLE=1\nPOLL_SEC=1\nBATT_TEMP_LIMIT=45\nUSB_TEMP_LIMIT=50\n' > "$UD/config.conf"
ACE6_CONF="$UD/config.conf" sh "$UD/ui-config.sh" set BATT_TEMP_LIMIT 46 USB_TEMP_LIMIT 51 > "$T/ui.out" 2> "$T/ui.err"; rc=$?
assert_eq "$rc" 0 "ui multi set rc"
grep -qx 'BATT_TEMP_LIMIT=46' "$UD/config.conf" && ok || bad "ui BATT not updated"
grep -qx 'USB_TEMP_LIMIT=51' "$UD/config.conf" && ok || bad "ui USB not updated"
grep -q 'BATT_TEMP_LIMIT=46' "$T/ui.out" && grep -q 'USB_TEMP_LIMIT=51' "$T/ui.out" && ok || bad "ui output missing"
before=$(cat "$UD/config.conf")
ACE6_CONF="$UD/config.conf" sh "$UD/ui-config.sh" set BATT_TEMP_LIMIT 47 USB_TEMP_LIMIT 99 >/dev/null 2>&1; rc=$?
assert_eq "$rc" 2 "invalid second key rejected"
after=$(cat "$UD/config.conf")
assert_eq "$after" "$before" "failed multi-key leaves config unchanged"
ACE6_CONF="$UD/config.conf" sh "$UD/ui-config.sh" set THERMAL_RELAX 1 >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "single toggle rc"
grep -qx 'THERMAL_RELAX=1' "$UD/config.conf" && ok || bad "toggle not saved"

# ---- elect ----
mkdir -p "$ACE6_VT/PPS_CURR"
cat > "$ACE6_VT/PPS_CURR/status" <<'ST'
PPS_CURR: MAX_VOTER: en=1 v=6500
PPS_CURR: STEP_VOTER: en=1 v=5000
PPS_CURR: LED_ON_VOTER: en=1 v=4500
PPS_CURR: effective=STEP_VOTER type=Min v=5000
ST
assert_eq "$(elect PPS_CURR 'HIDL_VOTER LED_ON_VOTER')" "Min 1 2 5000" "elect lift"
assert_eq "$(elect PPS_CURR '')" "Min 0 3 4500" "elect all"


# ---- uninstall: own voter release + guarded legacy v1.0 only ----
U="$T/umod"; UVT="$T/uvt"; UST="$T/ustate"
mkdir -p "$U/unthrottle" "$UVT/OWN_CURR" "$UVT/COOL_DOWN" "$UVT/VOOC_CURR" "$UST"
cp "$ROOT/src/module/unthrottle/common.sh" "$U/unthrottle/common.sh"
cp "$ROOT/src/module/unthrottle/uninstall.sh" "$U/unthrottle/uninstall.sh"
printf '1\n' > "$UVT/OWN_CURR/force_active"; printf '500\n' > "$UVT/OWN_CURR/force_val"
printf '1\n' > "$UVT/COOL_DOWN/force_active"; printf '123\n' > "$UVT/COOL_DOWN/force_val"
printf '1\n' > "$UVT/VOOC_CURR/force_active"; printf '7500\n' > "$UVT/VOOC_CURR/force_val"
printf 'OWN_CURR|%s|testboot1|0|10|500|1\n' "$OWNER_ID" > "$UST/voters.conf"
printf 'COOL_DOWN\nVOOC_CURR\n' > "$U/unthrottle/.forced"
ACE6_VT="$UVT" ACE6_STATE_DIR="$UST" ACE6_LOG="$T/ulog" ACE6_BOOT_ID=testboot1 sh "$U/unthrottle/uninstall.sh" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "uninstall rc"
assert_eq "$(cat "$UVT/OWN_CURR/force_active" 2>/dev/null)" 0 "uninstall releases own active"
assert_eq "$(cat "$UVT/OWN_CURR/force_val" 2>/dev/null)" 10 "uninstall restores own orig val"
grep -q '^OWN_CURR|' "$UST/voters.conf" 2>/dev/null && bad "uninstall should drop own record" || ok
assert_eq "$(cat "$UVT/COOL_DOWN/force_active" 2>/dev/null)" 1 "uninstall does not blindly clear COOL_DOWN"
assert_eq "$(cat "$UVT/COOL_DOWN/force_val" 2>/dev/null)" 123 "uninstall leaves COOL_DOWN val"
assert_eq "$(cat "$UVT/VOOC_CURR/force_active" 2>/dev/null)" 0 "uninstall clears known v1.0 VOOC active"
assert_eq "$(cat "$UVT/VOOC_CURR/force_val" 2>/dev/null)" 7500 "uninstall keeps VOOC force_val"
grep -q '可确认的 v1.0 遗留' "$T/ulog" && ok || bad "uninstall legacy log missing"


# ---- L2: system-forced conflict log is deduplicated ----
mkv SYS2_CURR 1 999
set_voter SYS2_CURR 5000 0 "" >/dev/null 2>&1
set_voter SYS2_CURR 5000 0 "" >/dev/null 2>&1
cnt=$(grep -c 'SYS2_CURR 已被其他程序强制' "$LOG" 2>/dev/null)
assert_eq "$cnt" 1 "conflict log deduplicated"
assert_eq "$(cat "$ACE6_VT/SYS2_CURR/force_val" 2>/dev/null)" 999 "system-forced val preserved (2)"

# ---- M1: state_add failure rolls back force immediately ----
rm -f "$VOTERS"; mkdir "$VOTERS"
mkv SFAIL 0 100
set_voter SFAIL 5000 0 "" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 2 "state_add failure rc"
assert_eq "$(fa SFAIL)" 0 "state_add failure rolled back active"
assert_eq "$(fv SFAIL)" 100 "state_add failure restored orig val"
voter_owned SFAIL; assert_eq "$?" 1 "state_add failure no ownership"
grep -q '所有权记录写入失败' "$LOG" && ok || bad "state_add failure log missing"
rmdir "$VOTERS"; cp -f /dev/null "$VOTERS"

# ---- ui-config write failure ----
ACE6_CONF="$T/no-such-dir/config.conf" sh "$UD/ui-config.sh" set BATT_TEMP_LIMIT 46 >/dev/null 2>&1; rc=$?
assert_eq "$rc" 1 "ui-config unwritable target rc"
[ ! -e "$T/no-such-dir/config.conf" ] && ok || bad "unwritable target should not be created"

echo "unthrottle host simulation: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
