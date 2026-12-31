#!/system/bin/sh
# Read-only compatibility probe for OnePlus Ace 6 (PLQ110).
# Run on the device; does not write any node or partition.
MOD=/data/adb/modules/ace6_charge_kit
gprop() {
    if command -v getprop >/dev/null 2>&1; then getprop "$@"
    elif [ -x /system/bin/getprop ]; then /system/bin/getprop "$@"
    else echo; fi
}

echo "== device =="
gprop ro.product.vendor.name
gprop ro.product.name
gprop ro.build.display.id
uname -a

echo "== module =="
if [ -f "$MOD/module.prop" ]; then
    grep -E '^(id|name|author|version)=' "$MOD/module.prop"
else
    echo "module not installed at $MOD"
fi
if [ -f "$MOD/unthrottle/config.conf" ]; then
    grep -E '^(ENABLE|SCREEN_RELAX|THERMAL_RELAX|BATT_TEMP_LIMIT|USB_TEMP_LIMIT|MAX_)' \
        "$MOD/unthrottle/config.conf"
fi

echo "== votables =="
for v in WIRED_ICL COOL_DOWN PPS_CURR UFCS_CURR VOOC_CURR WIRED_FCC; do
    if [ -r "/proc/oplus-votable/$v/status" ]; then
        echo "--- $v"
        sed -n '1,40p' "/proc/oplus-votable/$v/status"
    else
        echo "missing /proc/oplus-votable/$v/status"
    fi
done

echo "== unthrottle state (read-only) =="
for p in "$MOD/unthrottle/.forced" "$MOD/unthrottle/state/voters.conf" "$MOD/unthrottle/state/owner.conf" "$MOD/unthrottle/state/horae.state" "$MOD/unthrottle/state/runtime.lock/pid" "$MOD/unthrottle/state/config.valid"; do
    if [ -r "$p" ]; then echo "--- $p"; sed -n '1,20p' "$p"; else echo "missing $p"; fi
done
for z in /sys/class/thermal/thermal_zone*; do
    [ -r "$z/type" ] || continue
    t=$(cat "$z/type" 2>/dev/null)
    case "$t" in battery|usb_therm|shell*|btb*|cpu-1-0-1|cpu-1-1-1)
        printf '%-24s %s\n' "$t" "$(cat "$z/temp" 2>/dev/null)" ;;
    esac
done

echo "== power_supply =="
for p in \
    /sys/class/power_supply/usb/online \
    /sys/class/power_supply/usb/type \
    /sys/class/power_supply/usb/voltage_now \
    /sys/class/power_supply/usb/current_now \
    /sys/class/power_supply/usb/input_current_limit \
    /sys/class/power_supply/battery/status \
    /sys/class/power_supply/battery/capacity \
    /sys/class/power_supply/battery/temp \
    /sys/class/oplus_chg/common/protocol_type \
    /sys/class/oplus_chg/common/adapter_power \
    /sys/class/oplus_chg/common/cpa_power \
    /sys/class/oplus_chg/battery/cool_down; do
    [ -r "$p" ] && printf '%-58s %s\n' "$p" "$(cat "$p" 2>/dev/null)"
done
echo "== done =="
