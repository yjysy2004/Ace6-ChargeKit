#!/system/bin/sh
# Ace6 ChargeKit unthrottle watchdog: restarts the runtime if it dies unexpectedly.
MODDIR=${0%/*}
ROOTMOD=${MODDIR%/*}
RETRY=${ACE6_WATCHDOG_RETRY:-3}
while true; do
    [ -d "$MODDIR" ] || exit 0
    [ -f "$ROOTMOD/remove" ] || [ -f "$ROOTMOD/disable" ] && exit 0
    sh "$MODDIR/service.sh"
    rc=$?
    [ "$rc" = "0" ] && exit 0
    echo "$(date '+%m-%d %H:%M:%S') watchdog: unthrottle 退出 rc=$rc，${RETRY} 秒后重启" >> "$MODDIR/run.log" 2>/dev/null
    sleep "$RETRY"
done
