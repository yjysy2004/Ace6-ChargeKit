#!/system/bin/sh
# 管理器里点「执行」时显示当前状态（只读）
MODDIR=${0%/*}
. "$MODDIR/common.sh"
. "$MODDIR/config.conf"

B=/sys/class/power_supply/battery
echo "电量 $(cat $B/capacity)%  状态 $(cat $B/status)  电流 $(cat $B/current_now) mA"
echo "电池 $(temp_c "$(zone_of battery)")°C / 上限 ${BATT_TEMP_LIMIT}°C"
echo "尾插 $(temp_c "$(zone_of usb_therm)")°C / 上限 ${USB_TEMP_LIMIT}°C"
echo "horae: $(getprop init.svc.horae)"
echo
echo "== 本模块正在强制的投票项 =="
if [ -s "$STATE" ]; then
    for v in $(cat "$STATE"); do
        echo "$v = $(cat $VT/$v/force_val)"
        grep 'en=1' "$VT/$v/status" | sed 's/^[^:]*: /    /'
    done
else
    echo "（无）"
fi
echo
echo "== 最近日志 =="
tail -n 15 "$LOG" 2>/dev/null
