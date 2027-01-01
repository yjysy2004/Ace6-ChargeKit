#!/system/bin/sh
MODDIR=${0%/*}
. "$MODDIR/common.sh"

# 卸载前先停掉正在运行的服务（只终止锁里确认属于本模块的服务进程）
stop_service() {
    # 终止锁内服务与本模块 watchdog/service（按 cmdline 精确匹配，避免误杀）
    killed_any=0
    if [ -d "$LOCK_DIR" ]; then
        lpid=$(cat "$LOCK_DIR/pid" 2>/dev/null)
        lboot=$(cat "$LOCK_DIR/boot" 2>/dev/null)
        case "$lpid" in ''|*[!0-9]*) lpid="" ;; esac
        if [ -n "$lpid" ] && [ "$lboot" = "$BOOT_ID" ] && [ -d "/proc/$lpid" ]; then
            cmd=$(tr '\0' ' ' < "/proc/$lpid/cmdline" 2>/dev/null)
            case "$cmd" in
                *"$MODDIR/service.sh"*|*"$MODDIR/watchdog.sh"*) kill -TERM "$lpid" 2>/dev/null && killed_any=1 ;;
                *) log "卸载：锁内 pid $lpid 不是本模块服务（$cmd），不终止" ;;
            esac
        fi
    fi
    for pd in /proc/[0-9]*; do
        [ -r "$pd/cmdline" ] || continue
        p=${pd#/proc/}
        [ "$p" = "$$" ] && continue
        c=$(tr '\0' ' ' < "$pd/cmdline" 2>/dev/null)
        case "$c" in
            *"$MODDIR/service.sh"*|*"$MODDIR/watchdog.sh"*)
                kill -TERM "$p" 2>/dev/null && killed_any=1 ;;
        esac
    done
    if [ "$killed_any" = 1 ]; then
        i=0
        while [ "$i" -lt 25 ]; do
            live=0
            for pd in /proc/[0-9]*; do
                [ -r "$pd/cmdline" ] || continue
                c=$(tr '\0' ' ' < "$pd/cmdline" 2>/dev/null)
                case "$c" in *"$MODDIR/service.sh"*|*"$MODDIR/watchdog.sh"*) live=1 ;; esac
            done
            [ "$live" = 0 ] && break
            sleep 0.2 2>/dev/null || sleep 1
            i=$((i + 1))
        done
        for pd in /proc/[0-9]*; do
            [ -r "$pd/cmdline" ] || continue
            p=${pd#/proc/}
            [ "$p" = "$$" ] && continue
            c=$(tr '\0' ' ' < "$pd/cmdline" 2>/dev/null)
            case "$c" in
                *"$MODDIR/service.sh"*|*"$MODDIR/watchdog.sh"*)
                    log "卸载：进程 $p 未响应 TERM，强制结束"
                    kill -KILL "$p" 2>/dev/null || true ;;
            esac
        done
    fi
    [ -d "$LOCK_DIR" ] && { rm -rf "$LOCK_DIR" 2>/dev/null; }
    return 0
}
stop_service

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
