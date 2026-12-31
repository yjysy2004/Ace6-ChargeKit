#!/system/bin/sh
MODDIR=${0%/*}
. "$MODDIR/common.sh"

# 只撤销本模块确认拥有的 voter；值被外部改过时不清零
unforce_all

# 兼容 v1.0：只清理能确认的旧版遗留。旧版 .forced 记录 + VOOC_CURR=7500 是已知特征；
# 不再无条件写 COOL_DOWN/VOOC_CURR 的 force_active/force_val。
if [ -s "$LEGACY_STATE" ]; then
    if grep -qx 'VOOC_CURR' "$LEGACY_STATE" 2>/dev/null && ! voter_owned VOOC_CURR; then
        fa=$(cat "$VT/VOOC_CURR/force_active" 2>/dev/null)
        fv=$(cat "$VT/VOOC_CURR/force_val" 2>/dev/null)
        if [ "$fa" = "1" ] && [ "$fv" = "7500" ]; then
            echo 0 > "$VT/VOOC_CURR/force_active" 2>/dev/null
            log "卸载：清理可确认的 v1.0 遗留 VOOC_CURR=7500（不改 force_val）"
        fi
    fi
    log "卸载：发现旧版 .forced，未无条件清除 COOL_DOWN 等未知归属的 voter"
fi

# 只恢复本模块记录停止的 horae；不根据单次 getprop 假定其他服务状态
if [ -f "$HORAE_STATE" ]; then
    recover_horae || true
fi
release_lock
