# 公共函数，由 service.sh / action.sh / uninstall.sh / ui-config.sh 引用
# 所有路径都可用 ACE6_* 环境变量覆盖，便于 Host 模拟测试（真机保持默认）
MODDIR=${MODDIR:-${0%/*}}
VT=${ACE6_VT:-/proc/oplus-votable}
SYS=${ACE6_SYS:-/sys}
STATE_DIR=${ACE6_STATE_DIR:-$MODDIR/state}
VOTERS=$STATE_DIR/voters.conf
OWNER_FILE=$STATE_DIR/owner.conf
LOCK_DIR=$STATE_DIR/runtime.lock
HORAE_STATE=$STATE_DIR/horae.state
CONFLICTS=$STATE_DIR/conflicts.conf
CONFIG_VALID=$STATE_DIR/config.valid
LEGACY_STATE=$MODDIR/.forced
LOG=${ACE6_LOG:-$MODDIR/run.log}
OWNER_ID=ace6_charge_kit
BOOT_ID=${ACE6_BOOT_ID:-$(cat /proc/sys/kernel/random/boot_id 2>/dev/null || echo unknown)}
CFG_BAD=${CFG_BAD:-0}

log() {
    echo "$(date '+%m-%d %H:%M:%S') $*" >> "$LOG"
    if [ "$(wc -l < "$LOG" 2>/dev/null || echo 0)" -gt 600 ]; then
        tail -n 300 "$LOG" > "$LOG.tmp" 2>/dev/null && mv "$LOG.tmp" "$LOG" 2>/dev/null
    fi
}

# 按类型查找温度传感器节点
zone_of() {
    for z in "$SYS"/class/thermal/thermal_zone*; do
        [ -e "$z/type" ] || continue
        [ "$(cat "$z/type" 2>/dev/null)" = "$1" ] && { echo "$z/temp"; return 0; }
    done
    return 1
}

# 读温度，输出整数摄氏度；缺失/非整数/负值/超范围一律输出 999 并返回非 0。
# PLQ110 的 battery / usb_therm 节点是正整数 m°C；-1 等错误哨兵不能落成 0°C。
temp_c() {
    f=$1
    [ -n "$f" ] && [ -r "$f" ] || { echo 999; return 1; }
    t=$(cat "$f" 2>/dev/null) || { echo 999; return 1; }
    case "$t" in ''|*[!0-9]*) echo 999; return 1 ;; esac
    [ "$t" -ge 0 ] && [ "$t" -le 100000 ] || { echo 999; return 1; }
    echo $((t / 1000))
    return 0
}

# ===== 配置：白名单/类型/范围校验；非法配置拒绝加载，保留上一有效值 =====
strip_quotes() {
    v=$1
    case "$v" in
        \"*\") v=${v#\"}; v=${v%\"} ;;
        \'*\') v=${v#\'}; v=${v%\'} ;;
    esac
    printf '%s' "$v"
}

config_defaults() {
    ENABLE=1
    SCREEN_RELAX=0
    THERMAL_RELAX=0
    STOP_HORAE=0
    HORAE_RESTART_DELAY=60
    POLL_SEC=1
    BATT_TEMP_LIMIT=45
    USB_TEMP_LIMIT=50
    MAX_BATT_TEMP_LIMIT=48
    MAX_USB_TEMP_LIMIT=53
    TEMP_HYSTERESIS=3
    LIFT_COOL_DOWN="USER_VOTER"
    LIFT_VOOC_CURR="HIDL_VOTER USER_VOTER SLOW_CHG_VOTER"
    LIFT_PPS_CURR="HIDL_VOTER LED_ON_VOTER"
    LIFT_UFCS_CURR="HIDL_VOTER"
    LIFT_WIRED_ICL="HIDL_VOTER COOL_DOWN_VOTER STRATEGY_VOTER USER_VOTER"
    LIFT_WIRED_FCC="LED_ON_VOTER USER_VOTER"
    LIFT_VOOC_DISABLE="SHELL_TEMP_VOTER"
    NEUTRAL_COOL_DOWN=0
    CAP_VOOC_CURR=0
    CAP_PPS_CURR=0
    CAP_UFCS_CURR=0
}

config_validate() {
    f=$1
    [ -r "$f" ] || return 1
    while IFS= read -r line || [ -n "$line" ]; do
        line=$(printf '%s' "$line" | tr -d '\r')
        case "$line" in ''|'#'*) continue ;; esac
        case "$line" in *=*) ;; *) return 2 ;; esac
        key=${line%%=*}
        raw=${line#*=}
        val=$(strip_quotes "$raw")
        case "$key" in
            ENABLE|SCREEN_RELAX|THERMAL_RELAX|STOP_HORAE)
                case "$val" in 0|1) ;; *) return 2 ;; esac ;;
            POLL_SEC)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 1 ] && [ "$val" -le 60 ]; } 2>/dev/null || return 2 ;;
            HORAE_RESTART_DELAY)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 0 ] && [ "$val" -le 600 ]; } 2>/dev/null || return 2 ;;
            BATT_TEMP_LIMIT|MAX_BATT_TEMP_LIMIT)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 35 ] && [ "$val" -le 48 ]; } 2>/dev/null || return 2 ;;
            USB_TEMP_LIMIT|MAX_USB_TEMP_LIMIT)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 35 ] && [ "$val" -le 53 ]; } 2>/dev/null || return 2 ;;
            TEMP_HYSTERESIS)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 0 ] && [ "$val" -le 10 ]; } 2>/dev/null || return 2 ;;
            NEUTRAL_COOL_DOWN|CAP_VOOC_CURR|CAP_PPS_CURR|CAP_UFCS_CURR)
                case "$val" in ''|*[!0-9]*) return 2 ;; esac
                { [ "$val" -ge 0 ] && [ "$val" -le 15000 ]; } 2>/dev/null || return 2 ;;
            LIFT_COOL_DOWN|LIFT_VOOC_CURR|LIFT_PPS_CURR|LIFT_UFCS_CURR|LIFT_WIRED_ICL|LIFT_WIRED_FCC|LIFT_VOOC_DISABLE)
                case "$val" in *[!A-Za-z0-9_\ ]*) return 2 ;; esac ;;
            *)
                # 未知键忽略（便于未来字段兼容），不使用 eval/source
                : ;;
        esac
    done < "$f"
    return 0
}

config_apply() {
    f=$1
    config_defaults
    while IFS= read -r line || [ -n "$line" ]; do
        line=$(printf '%s' "$line" | tr -d '\r')
        case "$line" in ''|'#'*) continue ;; esac
        key=${line%%=*}
        raw=${line#*=}
        val=$(strip_quotes "$raw")
        case "$key" in
            ENABLE) ENABLE=$val ;;
            SCREEN_RELAX) SCREEN_RELAX=$val ;;
            THERMAL_RELAX) THERMAL_RELAX=$val ;;
            STOP_HORAE) STOP_HORAE=$val ;;
            HORAE_RESTART_DELAY) HORAE_RESTART_DELAY=$val ;;
            POLL_SEC) POLL_SEC=$val ;;
            BATT_TEMP_LIMIT) BATT_TEMP_LIMIT=$val ;;
            USB_TEMP_LIMIT) USB_TEMP_LIMIT=$val ;;
            MAX_BATT_TEMP_LIMIT) MAX_BATT_TEMP_LIMIT=$val ;;
            MAX_USB_TEMP_LIMIT) MAX_USB_TEMP_LIMIT=$val ;;
            TEMP_HYSTERESIS) TEMP_HYSTERESIS=$val ;;
            LIFT_COOL_DOWN) LIFT_COOL_DOWN=$val ;;
            LIFT_VOOC_CURR) LIFT_VOOC_CURR=$val ;;
            LIFT_PPS_CURR) LIFT_PPS_CURR=$val ;;
            LIFT_UFCS_CURR) LIFT_UFCS_CURR=$val ;;
            LIFT_WIRED_ICL) LIFT_WIRED_ICL=$val ;;
            LIFT_WIRED_FCC) LIFT_WIRED_FCC=$val ;;
            LIFT_VOOC_DISABLE) LIFT_VOOC_DISABLE=$val ;;
            NEUTRAL_COOL_DOWN) NEUTRAL_COOL_DOWN=$val ;;
            CAP_VOOC_CURR) CAP_VOOC_CURR=$val ;;
            CAP_PPS_CURR) CAP_PPS_CURR=$val ;;
            CAP_UFCS_CURR) CAP_UFCS_CURR=$val ;;
        esac
    done < "$f"
}

# 成功则更新全局变量并保存 config.valid；失败保留当前值，并尝试读上一有效快照
load_config() {
    [ -n "${CONF:-}" ] || { config_defaults; return 1; }
    if [ -r "$CONF" ] && config_validate "$CONF"; then
        config_apply "$CONF"
        CFG_BAD=0
        if [ -d "$STATE_DIR" ]; then
            if [ ! -f "$CONFIG_VALID" ] || ! cmp -s "$CONF" "$CONFIG_VALID" 2>/dev/null; then
                cfg_tmp=$STATE_DIR/config.valid.tmp.$$
                if cp -f "$CONF" "$cfg_tmp" 2>/dev/null && mv -f "$cfg_tmp" "$CONFIG_VALID" 2>/dev/null; then :; else rm -f "$cfg_tmp" 2>/dev/null; fi
            fi
        fi
        return 0
    fi
    if [ "$CFG_BAD" != 1 ]; then log "unthrottle 配置非法或缺失，拒绝加载，使用上一有效配置/安全默认值"; fi
    CFG_BAD=1
    if [ -r "$CONFIG_VALID" ] && config_validate "$CONFIG_VALID"; then
        config_apply "$CONFIG_VALID"
    else
        # 没有任何有效配置/快照：回到安全默认并停止干预，避免沿用旧值继续强制 voter
        config_defaults
        ENABLE=0
    fi
    return 1
}

# ===== 所有权状态 =====
state_init() {
    mkdir -p "$STATE_DIR" 2>/dev/null || return 1
    if [ ! -f "$VOTERS" ]; then
        cp -f /dev/null "$VOTERS" 2>/dev/null || return 1
    fi
    [ -w "$VOTERS" ] || return 1
    probe="$STATE_DIR/.write_probe.$$"
    cp -f /dev/null "$probe" 2>/dev/null || return 1
    rm -f "$probe" 2>/dev/null
    return 0
}

voter_owned() {
    [ -f "$VOTERS" ] || return 1
    grep -q "^$1|$OWNER_ID|$BOOT_ID|" "$VOTERS" 2>/dev/null
}

voter_field() {
    awk -F'|' -v v="$1" -v n="$2" '$1==v { print $n; exit }' "$VOTERS" 2>/dev/null
}

owned_voters() {
    [ -f "$VOTERS" ] || return 0
    awk -F'|' -v o="$OWNER_ID" -v b="$BOOT_ID" '$2==o && $3==b { print $1 }' "$VOTERS" 2>/dev/null
}

state_drop() {
    [ -f "$VOTERS" ] || return 0
    st_tmp=$VOTERS.tmp.$$
    grep -v "^$1|" "$VOTERS" > "$st_tmp" 2>/dev/null
    grc=$?
    # grep -v 返回 1 表示没有剩余行（合法，文件变空）；返回 >1 才是读取错误
    if [ "$grc" -le 1 ] && mv -f "$st_tmp" "$VOTERS" 2>/dev/null; then
        return 0
    fi
    rm -f "$st_tmp" 2>/dev/null
    return 1
}

# 冲突日志去重：同一 voter 同一状态只记录一次，避免每个轮询周期刷日志
conflict_once() {
    v=$1; sig=$2; msg=$3
    [ -d "$STATE_DIR" ] || return 0
    cur=$(grep "^$v|" "$CONFLICTS" 2>/dev/null | tail -n 1)
    if [ "$cur" = "$v|$sig" ]; then return 0; fi
    log "$msg"
    ctmp=$CONFLICTS.tmp.$$
    { grep -v "^$v|" "$CONFLICTS" 2>/dev/null; printf '%s|%s\n' "$v" "$sig"; } > "$ctmp" 2>/dev/null && mv -f "$ctmp" "$CONFLICTS" 2>/dev/null || rm -f "$ctmp" 2>/dev/null
}

clear_conflict() {
    [ -f "$CONFLICTS" ] || return 0
    grep -q "^$1|" "$CONFLICTS" 2>/dev/null || return 0
    ctmp=$CONFLICTS.tmp.$$
    grep -v "^$1|" "$CONFLICTS" > "$ctmp" 2>/dev/null
    crc=$?
    if [ "$crc" -le 1 ] && mv -f "$ctmp" "$CONFLICTS" 2>/dev/null; then :; else rm -f "$ctmp" 2>/dev/null; fi
}

state_add() {
    # state_add <voter> <orig_active> <orig_val> <written_val>；失败返回非 0
    [ -d "$STATE_DIR" ] || mkdir -p "$STATE_DIR" 2>/dev/null || return 1
    printf '%s|%s|%s|%s|%s|%s|%s\n' "$1" "$OWNER_ID" "$BOOT_ID" "${2:-0}" "${3:-0}" "$4" "$(date +%s)" >> "$VOTERS" 2>/dev/null || return 1
    return 0
}

state_update() {
    # state_update <voter> <written_val>
    [ -f "$VOTERS" ] || return 1
    st_tmp=$VOTERS.tmp.$$
    awk -F'|' -v OFS='|' -v v="$1" -v w="$2" -v t="$(date +%s)" '$1==v { $6=w; $7=t } { print }' "$VOTERS" > "$st_tmp" 2>/dev/null && mv -f "$st_tmp" "$VOTERS" 2>/dev/null || { rm -f "$st_tmp" 2>/dev/null; return 1; }
}

# 尝试把 voter 设为 res：只接管 force_active=0 的 voter；已属于本模块才更新；冲突则拒绝。
# 返回 0 成功；1 冲突/拒绝；2 写入/校验失败。
set_voter() {
    v=$1; res=$2; lifted=${3:-0}; lift=${4:-}
    case "$res" in ''|*[!0-9-]*) log "$v 目标值非法（$res），放弃"; return 2 ;; esac
    if [ ! -e "$VT/$v/force_active" ]; then
        log "$v force_active 缺失，放弃接管"
        return 1
    fi
    fa=$(cat "$VT/$v/force_active" 2>/dev/null)
    fv=$(cat "$VT/$v/force_val" 2>/dev/null)
    case "$fa" in 0|1) ;; *) conflict_once "$v" "fa unreadable" "$v 无法读取 force_active（${fa:-空}），放弃接管"; return 1 ;; esac
    case "$fv" in ''|*[!0-9-]*) conflict_once "$v" "fv unreadable" "$v 无法读取 force_val（${fv:-空}），放弃接管"; return 1 ;; esac

    if voter_owned "$v"; then
        w=$(voter_field "$v" 6)
        if [ "$fa" != "1" ]; then
            # 系统已释放：移除所有权记录，下面按未接管重新申请
            state_drop "$v"
        elif [ "$fv" != "$w" ]; then
            conflict_once "$v" "owned fv=${fv:-?} w=$w" "$v 所有权冲突：当前 force_val=${fv:-?} 非本模块写入($w)，放弃接管"
            state_drop "$v" || log "$v 所有权记录移除失败"
            return 1
        else
            orig_owned=$(voter_field "$v" 5)
            [ "$fv" = "$res" ] && { clear_conflict "$v"; return 0; }
            if ! echo "$res" > "$VT/$v/force_val" 2>/dev/null; then log "$v 写 force_val 失败"; return 2; fi
            if ! echo 1 > "$VT/$v/force_active" 2>/dev/null; then log "$v 写 force_active 失败"; return 2; fi
            nfv=$(cat "$VT/$v/force_val" 2>/dev/null)
            if [ "$nfv" != "$res" ]; then
                log "$v 更新后校验失败（得到 ${nfv:-?}），尝试回滚到原写入值 $w"
                if echo "$w" > "$VT/$v/force_val" 2>/dev/null && [ "$(cat "$VT/$v/force_val" 2>/dev/null)" = "$w" ]; then
                    log "$v 已回滚到 $w，保留所有权待重试"
                    return 2
                fi
                echo 0 > "$VT/$v/force_active" 2>/dev/null
                state_drop "$v" || log "$v 所有权记录移除失败"
                return 2
            fi
            if ! state_update "$v" "$res"; then
                log "$v 所有权记录更新失败，回滚强制值"
                echo 0 > "$VT/$v/force_active" 2>/dev/null
                echo "${orig_owned:-0}" > "$VT/$v/force_val" 2>/dev/null
                state_drop "$v" || log "$v 所有权记录移除失败"
                return 2
            fi
            clear_conflict "$v"
            log "$v = $res（更新，剔除 $lifted 票）"
            return 0
        fi
    fi

    if [ "$fa" = "1" ]; then
        conflict_once "$v" "sys fa=$fa fv=${fv:-?}" "$v 已被其他程序强制（force_val=${fv:-?}），拒绝接管"
        return 1
    fi

    orig_val=${fv:-0}
    if ! echo "$res" > "$VT/$v/force_val" 2>/dev/null; then log "$v 写 force_val 失败"; return 2; fi
    if ! echo 1 > "$VT/$v/force_active" 2>/dev/null; then
        log "$v 写 force_active 失败，交还系统"
        echo "$orig_val" > "$VT/$v/force_val" 2>/dev/null
        return 2
    fi
    nfv=$(cat "$VT/$v/force_val" 2>/dev/null)
    if [ "$nfv" != "$res" ]; then
        log "$v 接管后校验失败（得到 ${nfv:-?}），撤销强制"
        echo 0 > "$VT/$v/force_active" 2>/dev/null
        echo "$orig_val" > "$VT/$v/force_val" 2>/dev/null
        return 2
    fi
    if ! state_add "$v" "0" "$orig_val" "$res"; then
        log "$v 所有权记录写入失败，立即撤销强制"
        echo 0 > "$VT/$v/force_active" 2>/dev/null
        echo "$orig_val" > "$VT/$v/force_val" 2>/dev/null
        state_drop "$v" || true
        return 2
    fi
    clear_conflict "$v"
    log "$v = $res（接管，剔除 $lifted 票）"
    return 0
}

# 只释放本模块拥有的 voter；若 force_val 已被外部修改则放弃所有权且不清零。
release_voter() {
    v=$1; reason=${2:-释放}
    voter_owned "$v" || return 0
    w=$(voter_field "$v" 6)
    orig=$(voter_field "$v" 5)
    if [ -e "$VT/$v/force_active" ]; then
        fa=$(cat "$VT/$v/force_active" 2>/dev/null)
        case "$fa" in 0|1) ;; *) log "$v 无法读取 force_active，保留所有权待重试"; return 2 ;; esac
    else
        fa=""
    fi
    fv=$(cat "$VT/$v/force_val" 2>/dev/null)
    case "$fv" in ''|*[!0-9-]*) fv="" ;; esac
    if [ "$fa" = "1" ] && [ "$fv" != "$w" ]; then
        conflict_once "$v" "release fv=${fv:-?} w=$w" "$v 强制值已被外部修改（当前 ${fv:-?}，原写入 $w），不清理，仅放弃所有权"
        state_drop "$v" || log "$v 所有权记录移除失败"
        return 1
    fi
    if [ "$fa" = "1" ]; then
        if ! echo 0 > "$VT/$v/force_active" 2>/dev/null; then
            log "$v 释放 force_active 失败，保留所有权待重试"
            return 2
        fi
        cur=$(cat "$VT/$v/force_val" 2>/dev/null)
        if [ "$cur" = "$w" ]; then
            case "$orig" in ''|*[!0-9-]*) orig=0 ;; esac
            echo "$orig" > "$VT/$v/force_val" 2>/dev/null || true
        fi
    fi
    clear_conflict "$v"
    state_drop "$v" || log "$v 所有权记录移除失败"
    return 0
}

# 兼容旧调用名
unforce() { release_voter "$1" "${2:-释放}"; }

unforce_all() {
    [ -f "$VOTERS" ] || return 0
    list=$(awk -F'|' -v o="$OWNER_ID" '$2==o { print $1 "|" $3 }' "$VOTERS" 2>/dev/null)
    [ -n "$list" ] || return 0
    for item in $list; do
        v=${item%%\|*}; b=${item#*\|}
        if [ "$b" != "$BOOT_ID" ]; then
            log "$v 属于上次启动（boot ${b:-?}），不清理系统值，仅移除记录"
            state_drop "$v"
            continue
        fi
        release_voter "$v" "释放" || true
    done
    return 0
}

# ===== 旧版 .forced 迁移：无法证明当前 force 归属，只归档，不清系统值 =====
migrate_legacy() {
    [ -f "$LEGACY_STATE" ] || return 0
    if [ ! -s "$LEGACY_STATE" ]; then
        rm -f "$LEGACY_STATE" 2>/dev/null
        return 0
    fi
    mkdir -p "$STATE_DIR/archive" 2>/dev/null
    dest="$STATE_DIR/archive/legacy-forced-$(date +%s).txt"
    if mv -f "$LEGACY_STATE" "$dest" 2>/dev/null; then
        log "发现旧版 .forced，无法确认系统 force 归属，未清除；已归档 $dest"
    else
        log "发现旧版 .forced，归档失败；未清除任何系统 force 值"
    fi
}

# ===== 服务锁 & horae 所有权 =====
acquire_lock() {
    mkdir -p "$STATE_DIR" 2>/dev/null || return 1
    if mkdir "$LOCK_DIR" 2>/dev/null; then :; else
        lpid=$(cat "$LOCK_DIR/pid" 2>/dev/null)
        lboot=$(cat "$LOCK_DIR/boot" 2>/dev/null)
        if [ "$lboot" = "$BOOT_ID" ] && [ -n "$lpid" ] && [ -d "/proc/$lpid" ]; then
            log "已有 unthrottle 实例运行（pid=$lpid），本实例退出"
            return 1
        fi
        log "清理遗留 runtime.lock（pid=${lpid:-?} boot=${lboot:-?}）"
        rm -rf "$LOCK_DIR"
        mkdir "$LOCK_DIR" 2>/dev/null || { log "无法创建 runtime.lock"; return 1; }
    fi
    printf '%s\n' "$$" > "$LOCK_DIR/pid" 2>/dev/null
    printf '%s\n' "$BOOT_ID" > "$LOCK_DIR/boot" 2>/dev/null
    printf '%s\n' "$(date +%s)" > "$LOCK_DIR/started" 2>/dev/null
    printf 'owner=%s\nboot_id=%s\npid=%s\nstarted=%s\n' "$OWNER_ID" "$BOOT_ID" "$$" "$(date +%s)" > "$OWNER_FILE" 2>/dev/null
    return 0
}

release_lock() {
    [ -d "$LOCK_DIR" ] || return 0
    [ "$(cat "$LOCK_DIR/pid" 2>/dev/null)" = "$$" ] && rm -rf "$LOCK_DIR"
    return 0
}

# 停止 horae 并验证；只记录本模块实际停掉的服务
stop_horae() {
    [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ] || return 0
    stop horae 2>/dev/null || true
    i=0
    while [ "$i" -lt 3 ]; do
        sleep 1
        [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ] || break
        i=$((i + 1))
    done
    if [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ]; then
        log "停止 horae 失败（仍为 running）"
        return 1
    fi
    printf 'boot_id=%s\npid=%s\n' "$BOOT_ID" "$$" > "$HORAE_STATE" 2>/dev/null
    return 0
}

# 恢复 horae 并重试/验证；成功清除状态文件
start_horae() {
    i=0
    while [ "$i" -lt 3 ]; do
        start horae 2>/dev/null || true
        sleep 1
        [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ] && break
        i=$((i + 1))
    done
    if [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ]; then
        rm -f "$HORAE_STATE" 2>/dev/null
        return 0
    fi
    log "恢复 horae 失败（仍非 running），保留状态待重试"
    return 1
}

recover_horae() {
    [ -f "$HORAE_STATE" ] || return 0
    hboot=$(sed -n 's/^boot_id=//p' "$HORAE_STATE" 2>/dev/null | head -n 1)
    if [ "$hboot" = "$BOOT_ID" ]; then
        log "发现上次停止 horae 的记录，尝试恢复"
        start_horae || true
    else
        rm -f "$HORAE_STATE" 2>/dev/null
    fi
}

# 读取投票项的全部投票，剔除 lift 列表中的投票者，按原规则重新选举。
# 输出：<类型> <被剔除的有效票数> <保留的有效票数> <结果|none>
elect() {
    awk -v lift=" $2 " '
        /effective=/ {
            if (match($0, /type=[A-Za-z_]+/)) type = substr($0, RSTART + 5, RLENGTH - 5)
            next
        }
        {
            name = $2; sub(/\[C\]/, "", name); sub(/:$/, "", name)
            en = $3; sub(/^en=/, "", en)
            val = $4; sub(/^v=/, "", val)
            if (en != "1") next
            if (index(lift, " " name " ")) { lifted++; next }
            kept++
            if (kept == 1) { mn = val; mx = val }
            if (val + 0 < mn + 0) mn = val
            if (val + 0 > mx + 0) mx = val
        }
        END {
            if (type != "Min" && type != "Max" && type != "Set_any") {
                printf "invalid 0 0 none\n"
                exit
            }
            res = "none"
            if (type == "Set_any") res = (kept > 0) ? 1 : 0
            else if (kept > 0) res = (type == "Max") ? mx : mn
            printf "%s %d %d %s\n", type, lifted, kept, res
        }' "$VT/$1/status" 2>/dev/null
}
