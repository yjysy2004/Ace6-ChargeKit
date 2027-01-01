#!/system/bin/sh
# 管理器里点「执行」时显示当前状态（只读）
MODDIR=${0%/*}
CONF=$MODDIR/config.conf
. "$MODDIR/common.sh"
config_defaults
load_config || true

B=$SYS/class/power_supply/battery
echo "电量 $(cat $B/capacity 2>/dev/null)%  状态 $(cat $B/status 2>/dev/null)  电流 $(cat $B/current_now 2>/dev/null) mA"
b=$(temp_c "$(zone_of battery)"); u=$(temp_c "$(zone_of usb_therm)")
[ "$b" = "999" ] && b="读取失败"
[ "$u" = "999" ] && u="读取失败"
echo "电池 ${b}°C / 上限 ${BATT_TEMP_LIMIT}°C（关闭温控解限时兜底取 ${MAX_BATT_TEMP_LIMIT}°C）"
echo "尾插 ${u}°C / 上限 ${USB_TEMP_LIMIT}°C（关闭温控解限时兜底取 ${MAX_USB_TEMP_LIMIT}°C）"
echo "horae: $(getprop init.svc.horae 2>/dev/null)"
if [ -d "$LOCK_DIR" ]; then
    lpid=$(cat "$LOCK_DIR/pid" 2>/dev/null)
    lboot=$(cat "$LOCK_DIR/boot" 2>/dev/null)
    if [ "$lboot" = "$BOOT_ID" ] && [ -n "$lpid" ] && [ -d "/proc/$lpid" ]; then
        lcmd=$(tr '\0' ' ' < "/proc/$lpid/cmdline" 2>/dev/null)
        case "$lcmd" in
            *unthrottle/service.sh*) echo "unthrottle 实例: pid=$lpid boot=$lboot（运行中）" ;;
            *) echo "unthrottle 实例: 锁内 pid=$lpid 非服务进程（${lcmd:-未知}）" ;;
        esac
    else
        echo "unthrottle 实例: 锁残留（pid=${lpid:-?} boot=${lboot:-?}，未见对应服务进程）"
    fi
else
    echo "unthrottle 实例: 未运行/无锁"
fi
echo
echo "== 本模块拥有的投票项（state/voters.conf）=="
owned=$(owned_voters)
if [ -n "$owned" ]; then
    for v in $owned; do
        echo "$v = $(cat $VT/$v/force_val 2>/dev/null)（原 force_val=$(voter_field "$v" 5)）"
        grep 'en=1' "$VT/$v/status" 2>/dev/null | sed 's/^[^:]*: /    /'
    done
else
    echo "（无）"
fi
if [ -s "$VOTERS" ]; then
    echo "== 其他/旧启动所有权记录（不清理）=="
    grep -v "|${OWNER_ID}|${BOOT_ID}|" "$VOTERS" 2>/dev/null | head -n 10
fi
if [ -s "$CONFLICTS" ]; then
    echo
    echo "== 外部冲突记录（不清理外部值）=="
    cat "$CONFLICTS" 2>/dev/null
fi
echo
echo "== PPS / APDO（只读日志，无记录即 UNKNOWN）=="
dmesg 2>/dev/null | grep -E 'pdo|adapter max_curr|final max_curr|set PPS power|Itarget=|req_vol=' | tail -n 12
echo "ppschg_ing=$(cat "$SYS/class/oplus_chg/battery/ppschg_ing" 2>/dev/null) ppschg_power=$(cat "$SYS/class/oplus_chg/battery/ppschg_power" 2>/dev/null)"
echo
echo "== 最近日志 =="
tail -n 15 "$LOG" 2>/dev/null
