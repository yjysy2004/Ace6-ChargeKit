#!/system/bin/sh
# Ace6 ChargeKit PD/QC 27W helper for the cvchg GPL engine fork.
# Reads OPLUS battery_log charge_type (NOT the generic power_supply string node),
# waits for the fork ko parameter to appear (cold boot loads ko after boot_completed),
# raises WIRED_ICL SPEC_VOTER only while charge_type is PD/PD_DRP/QC2/QC3.
# Other safety voters are untouched; BOOST/BUCK 500mA transients are skipped in cvchg.c.
MODDIR=${MODDIR:-/data/adb/modules/cvchg}
PARAM=${PDQC_PARAM:-/sys/module/cvchg/parameters/pdqc_cap_ma}
TARGET_RAW=${1:-auto}
SLEEP=${PDQC_SLEEP:-0.25}
PIDFILE="$MODDIR/pdqc-watch.pid"
CTLLOCK="$MODDIR/logs/.cvchg.lock"
VOTABLE_STATUS=${PDQC_VOTABLE_STATUS:-/proc/oplus-votable/WIRED_ICL/status}

# 动态读取原厂 SPEC_VOTER：Ace 6 原厂 2000 → 目标 3000（27W）；其他机型原厂若已 ≥3000
# 则保持原厂值（只升不降），上限 5000。读不到时回退 3000。
if [ "$TARGET_RAW" = "auto" ]; then
    _orig=$(sed -n 's/.*SPEC_VOTER:.*v=\([0-9][0-9]*\).*/\1/p' "$VOTABLE_STATUS" 2>/dev/null | head -n 1)
    case "$_orig" in
        ''|*[!0-9]*) TARGET=3000 ;;
        *)
            TARGET=$_orig
            [ "$TARGET" -lt 3000 ] && TARGET=3000
            [ "$TARGET" -gt 5000 ] && TARGET=5000
            ;;
    esac
else
    TARGET=$TARGET_RAW
    case "$TARGET" in ''|*[!0-9]*) TARGET=3000 ;; esac
    [ "$TARGET" -ge 800 ] && [ "$TARGET" -le 5000 ] || TARGET=3000
fi

cleanup() {
    echo 0 > "$PARAM" 2>/dev/null
    [ -n "$PIDFILE" ] && rm -f "$PIDFILE" 2>/dev/null
}
trap 'cleanup; exit 0' INT TERM HUP

# Single instance: an alive previous watcher owns the job.
# Verify the PID is actually a pdqc-watch process (avoid stale/reused PID blocking startup).
if [ -f "$PIDFILE" ]; then
    old=$(cat "$PIDFILE" 2>/dev/null)
    if [ -n "$old" ] && kill -0 "$old" 2>/dev/null; then
        case "$(tr '\000' ' ' < "/proc/$old/cmdline" 2>/dev/null)" in
            *pdqc-watch.sh*) exit 0 ;;
        esac
    fi
fi
[ -n "$MODDIR" ] && echo $$ > "$PIDFILE" 2>/dev/null

# Cold boot: service.sh starts us before `cvchg service` insmods the ko and starts
# the controller (which creates logs/.cvchg.lock). Wait up to 120s for both.
waited=0
while { [ ! -e "$PARAM" ] || [ ! -d "$CTLLOCK" ]; } && [ -d "$MODDIR" ] \
      && [ ! -f "$MODDIR/disable" ] && [ ! -f "$MODDIR/remove" ] \
      && [ "$waited" -lt 120 ]; do
    sleep 1
    waited=$((waited + 1))
done
if [ ! -e "$PARAM" ] || [ ! -d "$CTLLOCK" ]; then
    cleanup
    exit 0
fi

read_charge_type() {
    for d in "${PDQC_BATT_DIR:-}" /sys/class/oplus_chg/battery /sys/devices/virtual/oplus_chg/battery; do
        [ -n "$d" ] || continue
        [ -r "$d/battery_log_head" ] && [ -r "$d/battery_log_content" ] || continue
        idx=$(head -n 1 "$d/battery_log_head" 2>/dev/null | tr -d '\r' | tr ',' '\n' | grep -nx 'charge_type' 2>/dev/null | head -n 1 | cut -d: -f1)
        [ -n "$idx" ] || continue
        val=$(head -n 1 "$d/battery_log_content" 2>/dev/null | tr -d '\r' | cut -d, -f"$idx")
        case "$val" in ''|*[!0-9]*) continue ;; esac
        echo "$val"
        return 0
    done
    return 1
}

# Debounce: enable only after 2 consecutive PD/QC samples; leave PD/QC immediately (write 0).
ok=0
while [ -d "$MODDIR" ] && [ -e "$PARAM" ] && [ -d "$CTLLOCK" ]; do
    if [ -f "$MODDIR/disable" ] || [ -f "$MODDIR/remove" ]; then
        break
    fi
    ct=$(read_charge_type 2>/dev/null)
    case "$ct" in
        6|7|11|12)
            ok=$((ok + 1))
            if [ "$ok" -ge 2 ]; then
                echo "$TARGET" > "$PARAM" 2>/dev/null
            else
                echo 0 > "$PARAM" 2>/dev/null
            fi
            ;;
        *)
            ok=0
            echo 0 > "$PARAM" 2>/dev/null
            ;;
    esac
    sleep "$SLEEP"
done
cleanup
