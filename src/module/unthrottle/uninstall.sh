#!/system/bin/sh
MODDIR=${0%/*}
. "$MODDIR/common.sh"

# 撤销本模块强制过的投票项
unforce_all

# 兼容 v1.0：v1 强制过这两个，且把 VOOC_CURR 的 force_val 留成了 7500
for v in COOL_DOWN VOOC_CURR; do
    echo 0 > "$VT/$v/force_active" 2>/dev/null
    echo 0 > "$VT/$v/force_val" 2>/dev/null
done

# 只在 horae 原本应启用时才恢复（与系统 horae.rc 的条件一致）
if [ "$(getprop persist.sys.horae.enable)" = "1" ]; then
    start horae 2>/dev/null
fi
