#!/system/bin/sh
# Read-only compatibility probe for OnePlus Ace 6 (PLQ110).
# Run on the device; does not write any node or partition.
MOD=/data/adb/modules/ace6_charge_kit

echo "== device =="
getprop ro.product.vendor.name
getprop ro.product.name
getprop ro.build.display.id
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
