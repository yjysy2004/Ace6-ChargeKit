#!/system/bin/sh
# Ace6 ChargeKit PD/QC 27W helper for the cvchg GPL engine fork.
# Raises only WIRED_ICL SPEC_VOTER (via kernel module param) while charge_type is PD/QC.
# Other safety voters are untouched; BOOST/BUCK 500mA transients are skipped in cvchg.c.
MODDIR=${MODDIR:-/data/adb/modules/cvchg}
PARAM=/sys/module/cvchg/parameters/pdqc_cap_ma
TARGET=${1:-3000}

case "$TARGET" in ''|*[!0-9]*) TARGET=3000 ;; esac
[ "$TARGET" -ge 800 ] && [ "$TARGET" -le 5000 ] || TARGET=3000

trap 'echo 0 > "$PARAM" 2>/dev/null' INT TERM HUP

while [ -d "$MODDIR" ] && [ -e "$PARAM" ]; do
    ct="$(cat /sys/class/power_supply/battery/charge_type 2>/dev/null | tr -d '[:space:]')"
    case "$ct" in
        6|7|11|12) echo "$TARGET" > "$PARAM" 2>/dev/null ;;
        *)         echo 0 > "$PARAM" 2>/dev/null ;;
    esac
    sleep 1
done
echo 0 > "$PARAM" 2>/dev/null
