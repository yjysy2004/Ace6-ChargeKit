#!/bin/sh
# Service-level host simulation: startup/lock, duplicate instance, SIGTERM cleanup,
# horae stop + failed restore retry while tripped. Uses temporary dirs and stubs ONLY.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT HUP INT TERM
SVC="$T/svc"
STATE_DIR="$T/state"
VT="$T/vt"
SYS="$T/sys"
export ACE6_VT="$VT" ACE6_STATE_DIR="$STATE_DIR" ACE6_SYS="$SYS" ACE6_LOG="$T/run.log" ACE6_BOOT_ID="svcboot1"
export MOCK_HORAE="$T/horae"
export MOCK_START_OK="$T/start_ok"
export ACE6_EMBEDDED_ENGINE_DIR="$T/no-embedded-engine"
mkdir -p "$SVC/unthrottle" "$VT" "$SYS/class/power_supply/usb" "$SYS/class/power_supply/battery" "$SYS/class/thermal/thermal_zone1" "$SYS/class/thermal/thermal_zone2" "$T/bin"
mkdir -p "$SVC/lib"
cp "$ROOT/src/module/unthrottle/service.sh" "$SVC/unthrottle/service.sh"
cp "$ROOT/src/module/unthrottle/common.sh" "$SVC/unthrottle/common.sh"
cp "$ROOT/src/module/unthrottle/config.conf" "$SVC/unthrottle/config.conf"
cp "$ROOT/src/module/lib/env.sh" "$SVC/lib/env.sh"
sed -i 's/^THERMAL_RELAX=.*/THERMAL_RELAX=1/; s/^SCREEN_RELAX=.*/SCREEN_RELAX=1/; s/^STOP_HORAE=.*/STOP_HORAE=1/' "$SVC/unthrottle/config.conf"
# engine gate fixture: unlocked BL like the real device (prop + cmdline), no cvchg
printf 'androidboot.verifiedbootstate=orange\n' > "$T/cmdline"
export ACE6_CMDLINE_FILE="$T/cmdline" ACE6_CVCHG_MODULE_DIR="$T/no-cvchg-mod" ACE6_CVCHG_SYSFS="$T/no-cvchg-sys"

cat > "$T/bin/getprop" <<'ST'
#!/bin/sh
case "$1" in
    sys.boot_completed) echo 1 ;;
    init.svc.horae) cat "$MOCK_HORAE" 2>/dev/null || echo stopped ;;
    ro.boot.verifiedbootstate) echo orange ;;
    *) echo ;;
esac
ST
cat > "$T/bin/stop" <<'ST'
#!/bin/sh
[ "$1" = "horae" ] && echo stopped > "$MOCK_HORAE"
ST
cat > "$T/bin/start" <<'ST'
#!/bin/sh
if [ "$1" = "horae" ] && [ -f "$MOCK_START_OK" ]; then echo running > "$MOCK_HORAE"; fi
ST
cat > "$T/bin/sleep" <<'ST'
#!/bin/sh
exec /bin/sleep 0.2
ST
chmod +x "$T/bin/getprop" "$T/bin/stop" "$T/bin/start" "$T/bin/sleep"
export PATH="$T/bin:$PATH"

echo running > "$MOCK_HORAE"
: > "$MOCK_START_OK"
echo 1 > "$SYS/class/power_supply/usb/online"
echo Charging > "$SYS/class/power_supply/battery/status"
echo battery > "$SYS/class/thermal/thermal_zone1/type"; echo 40000 > "$SYS/class/thermal/thermal_zone1/temp"
echo usb_therm > "$SYS/class/thermal/thermal_zone2/type"; echo 30000 > "$SYS/class/thermal/thermal_zone2/temp"

mkv() { # name value statusline
    mkdir -p "$VT/$1"
    printf '0\n' > "$VT/$1/force_active"
    printf '100\n' > "$VT/$1/force_val"
    printf '%s\n' "$3" > "$VT/$1/status"
}
mkv COOL_DOWN 1 'COOL_DOWN: USER_VOTER:	en=1 v=1'
printf 'COOL_DOWN: effective=USER_VOTER type=Min v=1\n' >> "$VT/COOL_DOWN/status"
mkv PPS_CURR 2 'PPS_CURR: MAX_VOTER:	en=1 v=6500'
printf 'PPS_CURR: effective=MAX_VOTER type=Min v=6500\n' >> "$VT/PPS_CURR/status"

pass=0; fail=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }
wait_for() { # condition-string seconds
    n=0
    while [ "$n" -lt "$2" ]; do
        if eval "$1" >/dev/null 2>&1; then return 0; fi
        n=$((n + 1)); /bin/sleep 0.2
    done
    return 1
}
start_svc() {
    sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1 &
    echo $!
}

# ---- startup: lock, ownership, horae stop ----
p1=$(start_svc)
wait_for '[ -f "$STATE_DIR/runtime.lock/pid" ]' 20 && ok || bad "service did not acquire lock"
wait_for '[ -f "$VT/PPS_CURR/force_active" ] && [ "$(cat "$VT/PPS_CURR/force_active")" = 1 ]' 20 && ok || bad "PPS_CURR not claimed"
wait_for '[ -f "$STATE_DIR/horae.state" ] && [ "$(cat "$MOCK_HORAE")" = "stopped" ]' 20 && ok || bad "horae not stopped/state missing"
assert_eq() { if [ "$1" = "$2" ]; then ok; else bad "${3:-assert}: expected [$2], got [$1]"; fi; }

# ---- duplicate instance must exit without stealing/releasing ----
sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "duplicate service exit rc"
wait_for 'grep -q "已有 unthrottle 实例" "$T/run.log"' 10 && ok || bad "duplicate not logged"
pid1=$(cat "$STATE_DIR/runtime.lock/pid" 2>/dev/null)
assert_eq "$pid1" "$p1" "lock still belongs to first instance"
assert_eq "$(cat "$VT/PPS_CURR/force_active")" 1 "duplicate did not release forces"

# ---- SIGTERM: release owned voters + restore horae + lock cleanup ----
kill -TERM "$p1" 2>/dev/null
wait_for '[ ! -d "$STATE_DIR/runtime.lock" ]' 20 && ok || bad "lock not removed on TERM (timeout)"
wait "$p1" 2>/dev/null
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "TERM released PPS force"
assert_eq "$(cat "$VT/PPS_CURR/force_val" 2>/dev/null)" 100 "TERM restored orig val"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "lock not removed on TERM"
[ ! -f "$STATE_DIR/horae.state" ] && ok || bad "horae state not removed on TERM"
assert_eq "$(cat "$MOCK_HORAE" 2>/dev/null)" running "horae restored on TERM"
grep -q '全部复原：进程退出' "$T/run.log" && ok || bad "TERM release log missing"

# ---- M3: horae restore fails 3x, then retries while tripped until success ----
rm -rf "$STATE_DIR"
mkdir -p "$STATE_DIR"
echo running > "$MOCK_HORAE"
rm -f "$MOCK_START_OK"          # make start horae fail
printf '0\n' > "$VT/PPS_CURR/force_active"; printf '100\n' > "$VT/PPS_CURR/force_val"
printf '0\n' > "$VT/COOL_DOWN/force_active"; printf '100\n' > "$VT/COOL_DOWN/force_val"
echo 40000 > "$SYS/class/thermal/thermal_zone1/temp"
p3=$(start_svc)
wait_for '[ -f "$STATE_DIR/horae.state" ] && [ "$(cat "$MOCK_HORAE")" = "stopped" ]' 20 && ok || bad "second run did not stop horae"
echo 46000 > "$SYS/class/thermal/thermal_zone1/temp"   # >= BATT limit 45 -> tripped
wait_for 'grep -q "已释放强制但 horae 尚未恢复" "$T/run.log"' 20 && ok || bad "release-with-pending-horae log missing"
wait_for '[ -f "$STATE_DIR/horae.state" ]' 10 && ok || bad "horae state lost while restore failing"
[ "$(cat "$MOCK_HORAE")" = "stopped" ] && ok || bad "horae should still be stopped while start fails"
: > "$MOCK_START_OK"           # allow retry to succeed
wait_for '[ "$(cat "$MOCK_HORAE" 2>/dev/null)" = "running" ] && [ ! -f "$STATE_DIR/horae.state" ]' 30 && ok || bad "horae retry did not recover"
grep -q 'horae 恢复重试成功' "$T/run.log" && ok || bad "horae retry success log missing"
kill -TERM "$p3" 2>/dev/null
wait_for '[ ! -d "$STATE_DIR/runtime.lock" ]' 20 && ok || bad "p3 lock not removed on TERM (timeout)"
wait "$p3" 2>/dev/null
# ---- watchdog: restarts non-zero exits, stops on clean exit ----
WD="$T/wd"; mkdir -p "$WD/unthrottle"
cp "$ROOT/src/module/unthrottle/watchdog.sh" "$WD/unthrottle/watchdog.sh"
cat > "$WD/unthrottle/service.sh" <<'ST'
#!/bin/sh
n=$(cat "$WD_COUNT" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$WD_COUNT"
[ "$n" -ge 2 ] && exit 0
exit 3
ST
WD_COUNT="$T/wd_count"; export WD_COUNT; rm -f "$WD_COUNT"
ACE6_WATCHDOG_RETRY=0 sh "$WD/unthrottle/watchdog.sh" >/dev/null 2>&1
assert_eq "$(cat "$WD_COUNT" 2>/dev/null)" 2 "watchdog restarted once then stopped on 0"
# watchdog stops when module disabled
cat > "$WD/unthrottle/service.sh" <<'ST'
#!/bin/sh
echo x >> "$WD_COUNT2"; exit 3
ST
WD_COUNT2="$T/wd_count2"; export WD_COUNT2; rm -f "$WD_COUNT2"; : > "$WD/remove"
ACE6_WATCHDOG_RETRY=0 sh "$WD/unthrottle/watchdog.sh" >/dev/null 2>&1
[ ! -f "$WD_COUNT2" ] && ok || bad "watchdog ran while module disabled"
rm -f "$WD/remove"

# ---- engine gate: non-dtbo engine exits 0 before lock/voter/horae handling ----
rm -rf "$STATE_DIR"; mkdir -p "$STATE_DIR"
printf '0\n' > "$VT/PPS_CURR/force_active"
printf '100\n' > "$VT/PPS_CURR/force_val"
printf '0\n' > "$VT/COOL_DOWN/force_active"
printf '100\n' > "$VT/COOL_DOWN/force_val"
echo running > "$MOCK_HORAE"
KSU_LATE_LOAD=1 sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "engine gate jailbreak exit rc"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "engine gate acquired lock under jailbreak"
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "engine gate left PPS force_active untouched"
assert_eq "$(cat "$VT/PPS_CURR/force_val" 2>/dev/null)" 100 "engine gate left PPS force_val untouched"
assert_eq "$(cat "$VT/COOL_DOWN/force_active" 2>/dev/null)" 0 "engine gate left COOL_DOWN force_active untouched"
assert_eq "$(cat "$MOCK_HORAE" 2>/dev/null)" running "engine gate must not stop horae"
grep -q '引擎门禁' "$T/run.log" && ok || bad "engine gate log missing"
grep -q '不写 voter' "$T/run.log" && ok || bad "engine gate log should mention no voter write"

# cvchg installed -> engine=kernel/cvchg-present, still exits before touching voters
mkdir -p "$T/cvchg/bin"
: > "$T/cvchg/bin/cvchg"
ACE6_ENGINE_POLICY=kernel ACE6_CVCHG_MODULE_DIR="$T/cvchg" sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "engine gate cvchg exit rc"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "engine gate acquired lock with cvchg installed"
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "cvchg gate left PPS force_active untouched"
grep -q '内核引擎=cvchg' "$T/run.log" && ok || bad "cvchg gate log should name cvchg kernel engine"

# ---- boot_completed wait timeout: bounded wait, log, exit 0 (no infinite hang) ----
TO="$T/timeout"; mkdir -p "$TO/bin"
cat > "$TO/bin/getprop" <<'ST'
#!/bin/sh
echo
ST
cat > "$TO/bin/sleep" <<'ST'
#!/bin/sh
exit 0
ST
chmod +x "$TO/bin/getprop" "$TO/bin/sleep"
rm -rf "$STATE_DIR"; mkdir -p "$STATE_DIR"
PATH="$TO/bin:$PATH" ACE6_LOG="$TO/run.log" sh "$SVC/unthrottle/service.sh" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "boot wait timeout exit rc"
grep -q '等待 sys.boot_completed 超时' "$TO/run.log" && ok || bad "boot wait timeout log missing"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "boot wait timeout should not acquire lock"

# root service.sh 同样有上限：把 DATA 重定向到临时目录后仿真超时（不写 /data/obk）
RS="$T/rootsvc"; mkdir -p "$RS"
sed "s|^DATA=/data/obk|DATA=$T/rootdata|" "$ROOT/src/module/service.sh" > "$RS/service.sh"
: > "$RS/installed"
PATH="$TO/bin:$PATH" sh "$RS/service.sh" >/dev/null 2>&1; rc=$?
assert_eq "$rc" 0 "root service boot wait timeout exit rc"
grep -q '等待 sys.boot_completed 超时' "$T/rootdata/service.log" && ok || bad "root service boot timeout log missing"

# ---- runtime engine switch: release owned forces/horae, exit 0 (watchdog stops) ----
rm -rf "$STATE_DIR" "$T/no-cvchg-sys"; mkdir -p "$STATE_DIR"
echo 40000 > "$SYS/class/thermal/thermal_zone1/temp"
echo 30000 > "$SYS/class/thermal/thermal_zone2/temp"
printf '0\n' > "$VT/PPS_CURR/force_active"; printf '100\n' > "$VT/PPS_CURR/force_val"
printf '0\n' > "$VT/COOL_DOWN/force_active"; printf '100\n' > "$VT/COOL_DOWN/force_val"
echo running > "$MOCK_HORAE"; : > "$MOCK_START_OK"
ACE6_ENGINE_POLICY=coexist ACE6_ENGINE_RECHECK_SEC=1 sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1 &
p4=$!
wait_for '[ -f "$STATE_DIR/runtime.lock/pid" ]' 20 && ok || bad "runtime switch: no lock"
wait_for '[ "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" = 1 ]' 30 && ok || bad "runtime switch: PPS not claimed"
wait_for '[ -f "$STATE_DIR/horae.state" ]' 30 && ok || bad "runtime switch: horae not stopped"
mkdir -p "$T/no-cvchg-sys"     # /sys/module/cvchg appears while running -> engine becomes kernel
wait_for '! kill -0 "$p4" 2>/dev/null' 60 && ok || bad "runtime switch: service did not exit"
wait "$p4" 2>/dev/null; rc=$?
assert_eq "$rc" 0 "runtime switch exit rc"
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "runtime switch released PPS active"
assert_eq "$(cat "$VT/PPS_CURR/force_val" 2>/dev/null)" 100 "runtime switch restored PPS orig"
[ ! -f "$STATE_DIR/horae.state" ] && ok || bad "runtime switch left horae.state"
assert_eq "$(cat "$MOCK_HORAE" 2>/dev/null)" running "runtime switch restored horae"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "runtime switch left runtime.lock"
grep -q '引擎切换' "$T/run.log" && ok || bad "runtime switch log missing"
grep -q 'cvchg=running' "$T/run.log" && ok || bad "runtime switch log should include cvchg state"
rm -rf "$T/no-cvchg-sys"

# ---- engine gate exit releases same-boot owned forces (crash + reload) ----
rm -rf "$STATE_DIR"; mkdir -p "$STATE_DIR"
echo 40000 > "$SYS/class/thermal/thermal_zone1/temp"
echo 30000 > "$SYS/class/thermal/thermal_zone2/temp"
printf '0\n' > "$VT/PPS_CURR/force_active"; printf '100\n' > "$VT/PPS_CURR/force_val"
printf '0\n' > "$VT/COOL_DOWN/force_active"; printf '100\n' > "$VT/COOL_DOWN/force_val"
echo running > "$MOCK_HORAE"; : > "$MOCK_START_OK"
p5=$(start_svc)
wait_for '[ -f "$STATE_DIR/runtime.lock/pid" ]' 20 && ok || bad "gate release: no lock"
wait_for '[ "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" = 1 ]' 30 && ok || bad "gate release: PPS not claimed"
wait_for '[ -f "$STATE_DIR/horae.state" ]' 30 && ok || bad "gate release: horae not stopped"
kill -9 "$p5" 2>/dev/null; wait "$p5" 2>/dev/null
[ -d "$STATE_DIR/runtime.lock" ] && ok || bad "gate release: expected stale lock after SIGKILL"
KSU_LATE_LOAD=1 sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "gate release exit rc"
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "gate release cleared owned active"
assert_eq "$(cat "$VT/PPS_CURR/force_val" 2>/dev/null)" 100 "gate release restored orig val"
[ ! -d "$STATE_DIR/runtime.lock" ] && ok || bad "gate release left runtime.lock"
[ ! -f "$STATE_DIR/horae.state" ] && ok || bad "gate release left horae.state"
assert_eq "$(cat "$MOCK_HORAE" 2>/dev/null)" running "gate release restored horae"
grep -q '已释放本 boot 遗留所有权' "$T/run.log" && ok || bad "gate release log missing"

# ---- repeated release is safe: second gate release run changes nothing ----
KSU_LATE_LOAD=1 sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "repeated gate release rc"
assert_eq "$(cat "$VT/PPS_CURR/force_active" 2>/dev/null)" 0 "repeated release keeps active 0"
assert_eq "$(cat "$VT/PPS_CURR/force_val" 2>/dev/null)" 100 "repeated release keeps orig val"

# ---- engine takeover undoes obk runtime modifications (P1-1) ----
rm -rf "$SVC/bin" "$SVC/profiles" "$STATE_DIR" "$T/cv-running"
mkdir -p "$SVC/bin" "$SVC/profiles" "$STATE_DIR" "$T/cv-running"
cat > "$SVC/bin/obk" <<'ST'
#!/bin/sh
echo "$*" >> "$OBK_LOG"
case "$*" in
  *"cfg get cv_daemon"*) echo 1 ;;
  *"cfg get lock_votes"*) echo 1 ;;
  *"batt faketemp"*) echo on ;;
  *"batt proto pps"*) echo off ;;
  *"batt proto ufcs"*) echo on ;;
  *"batt proto svooc"*) echo on ;;
esac
exit 0
ST
chmod +x "$SVC/bin/obk"
: > "$T/obk-undo.log"
ACE6_CVCHG_SYSFS="$T/cv-running" OBK_LOG="$T/obk-undo.log" sh "$SVC/unthrottle/service.sh" >> "$T/svc.log" 2>&1; rc=$?
assert_eq "$rc" 0 "undo runtime exit rc"
for call in "daemon stop" "batt faketemp off" "batt lockvotes off" "batt proto pps on"; do
    grep -qF -- "$call" "$T/obk-undo.log" && ok || bad "undo runtime missing obk call: $call"
done
grep -qF 'batt proto ufcs on' "$T/obk-undo.log" && bad "undo runtime turned on already-on proto" || ok
grep -q '已关闭温度伪装' "$T/run.log" && ok || bad "undo runtime log missing faketemp"
grep -q '引擎切换：已恢复协议 pps' "$T/run.log" && ok || bad "undo runtime log missing proto restore"

echo "service simulation: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
