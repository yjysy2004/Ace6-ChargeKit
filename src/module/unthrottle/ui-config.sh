#!/system/bin/sh
# Restricted atomic reader/writer for unthrottle/config.conf, used by the WebUI.
# Usage: ui-config.sh get | set <key> <value> [<key2> <value2> ...]
CONF="${ACE6_CONF:-${0%/*}/config.conf}"

getval() {
    sed -n "s/^$1=//p" "$CONF" 2>/dev/null | tail -n 1
}

validate_pair() {
    k=$1; v=$2
    case "$k" in
    ENABLE|SCREEN_RELAX|THERMAL_RELAX|STOP_HORAE)
        case "$v" in 0|1) ;; *) echo "invalid $k=$v" >&2; return 1 ;; esac ;;
    BATT_TEMP_LIMIT)
        case "$v" in ''|*[!0-9]*) echo "invalid $k=$v" >&2; return 1 ;; esac
        { [ "$v" -ge 35 ] && [ "$v" -le 48 ]; } 2>/dev/null || { echo "$k must be 35..48" >&2; return 1; } ;;
    USB_TEMP_LIMIT)
        case "$v" in ''|*[!0-9]*) echo "invalid $k=$v" >&2; return 1 ;; esac
        { [ "$v" -ge 35 ] && [ "$v" -le 53 ]; } 2>/dev/null || { echo "$k must be 35..53" >&2; return 1; } ;;
    *)
        echo "unsupported key: $k" >&2; return 1 ;;
    esac
    return 0
}

case "$1" in
validate)
    . "${0%/*}/common.sh" 2>/dev/null || { echo "invalid (cannot load validator)" >&2; exit 1; }
    if [ -r "$CONF" ] && config_validate "$CONF"; then echo ok; exit 0; fi
    echo invalid >&2; exit 1
    ;;
get)
    for k in ENABLE SCREEN_RELAX THERMAL_RELAX STOP_HORAE BATT_TEMP_LIMIT USB_TEMP_LIMIT; do
        printf '%s=%s\n' "$k" "$(getval "$k")"
    done
    ;;
set)
    shift
    if [ $# -lt 2 ] || [ $(( $# % 2 )) -ne 0 ]; then
        echo "usage: $0 set <key> <value> [<key2> <value2> ...]" >&2
        exit 2
    fi
    case "$CONF" in
        */*) cdir=${CONF%/*}; [ -d "$cdir" ] || { echo "config directory missing: $cdir" >&2; exit 1; } ;;
    esac
    tmp="$CONF.tmp.$$"
    out="$CONF.out.$$"
    trap 'rc=$?; trap - EXIT; rm -f "$tmp" "$out" 2>/dev/null; exit $rc' EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    if [ -f "$CONF" ]; then cp -f "$CONF" "$tmp" 2>/dev/null || { echo "cannot copy config" >&2; exit 1; }
    else cp -f /dev/null "$tmp" 2>/dev/null || { echo "cannot create temp config" >&2; exit 1; }; fi
    cp -f /dev/null "$out" 2>/dev/null || { echo "cannot create output temp" >&2; exit 1; }
    while [ $# -ge 2 ]; do
        k=$1; v=$2; shift 2
        validate_pair "$k" "$v" || exit 2
        if grep -q "^$k=" "$tmp" 2>/dev/null; then
            sed -i "s/^$k=.*/$k=$v/" "$tmp" 2>/dev/null || { echo "sed failed" >&2; exit 1; }
        else
            printf '%s=%s\n' "$k" "$v" >> "$tmp" || exit 1
        fi
        grep -qx "$k=$v" "$tmp" 2>/dev/null || { echo "verify failed: $k" >&2; exit 1; }
        printf '%s=%s\n' "$k" "$v" >> "$out"
    done
    # 完整写入后才原子替换；替换前再次确认文件可读且关键行都在
    [ -s "$tmp" ] || { echo "empty temp config" >&2; exit 1; }
    mv -f "$tmp" "$CONF" 2>/dev/null || { echo "atomic replace failed" >&2; exit 1; }
    chmod 0644 "$CONF" 2>/dev/null || true
    cat "$out"
    rm -f "$out" 2>/dev/null
    ;;
*)
    echo "usage: $0 get | set <key> <value> [<key2> <value2> ...]" >&2
    exit 2
    ;;
esac
