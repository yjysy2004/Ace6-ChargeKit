#!/system/bin/sh
# Restricted reader/writer for unthrottle/config.conf, used by the WebUI.
# Only the keys and value ranges below are accepted.
CONF="${0%/*}/config.conf"

getval() {
    sed -n "s/^$1=//p" "$CONF" 2>/dev/null | tail -n 1
}

case "$1" in
get)
    for k in ENABLE SCREEN_RELAX THERMAL_RELAX STOP_HORAE BATT_TEMP_LIMIT USB_TEMP_LIMIT; do
        printf '%s=%s\n' "$k" "$(getval "$k")"
    done
    ;;
set)
    key="$2"
    val="$3"
    case "$key" in
    ENABLE|SCREEN_RELAX|THERMAL_RELAX|STOP_HORAE)
        case "$val" in 0|1) ;; *) echo "invalid $key=$val" >&2; exit 2 ;; esac
        ;;
    BATT_TEMP_LIMIT)
        case "$val" in ''|*[!0-9]*) echo "invalid $key=$val" >&2; exit 2 ;; esac
        [ "$val" -ge 35 ] && [ "$val" -le 48 ] || { echo "BATT_TEMP_LIMIT must be 35..48" >&2; exit 2; }
        ;;
    USB_TEMP_LIMIT)
        case "$val" in ''|*[!0-9]*) echo "invalid $key=$val" >&2; exit 2 ;; esac
        [ "$val" -ge 35 ] && [ "$val" -le 53 ] || { echo "USB_TEMP_LIMIT must be 35..53" >&2; exit 2; }
        ;;
    *)
        echo "unsupported key: $key" >&2
        exit 2
        ;;
    esac
    if grep -q "^$key=" "$CONF"; then
        sed -i "s/^$key=.*/$key=$val/" "$CONF"
    else
        printf '%s=%s\n' "$key" "$val" >> "$CONF"
    fi
    printf '%s=%s\n' "$key" "$val"
    ;;
*)
    echo "usage: $0 get | set <key> <value>" >&2
    exit 2
    ;;
esac
