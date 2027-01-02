#!/system/bin/sh
# Ace6 ChargeKit unthrottle runtime
# 只通过 /proc/oplus-votable 的 force_active/force_val 接管；所有权记录在 state/。
MODDIR=${0%/*}
ROOTMOD=${MODDIR%/*}
CONF=$MODDIR/config.conf
. "$MODDIR/common.sh"

# 引擎切换时撤销本模块（obk）做过的运行时修改：恒压守护、温度伪装、限流锁定、协议关闭。
# 这些不属于 unthrottle 的 voters.conf 所有权，release_all 不会清；不撤销会与 cvchg 的
# 温控/voter/协议握手叠加。不可用/失败只记日志，不影响退出。
OBK="$ROOTMOD/bin/obk"
PROF="$ROOTMOD/profiles"
OBK_DATA=/data/obk
undo_runtime_changes() {
    [ -x "$OBK" ] || return 0
    [ -d "$PROF" ] || return 0
    _obk() { "$OBK" --profiles "$PROF" --root "$OBK_DATA" "$@"; }
    # 恒压守护
    _cv=$(_obk cfg get cv_daemon 2>/dev/null)
    if [ "$_cv" = "1" ]; then
        if _obk daemon stop >/dev/null 2>&1; then
            log "引擎切换：已停止恒压守护（cv_daemon=1）"
        else
            log "引擎切换：恒压守护停止失败（cv_daemon=1），请重启设备或手动处理"
        fi
    fi
    # 温度伪装
    case "$(_obk batt faketemp 2>/dev/null)" in
        on|1)
            if _obk batt faketemp off >/dev/null 2>&1; then
                log "引擎切换：已关闭温度伪装（fake_temp）"
            else
                log "引擎切换：温度伪装关闭失败，请重启设备"
            fi
            ;;
    esac
    # 限流锁定
    _lv=$(_obk cfg get lock_votes 2>/dev/null)
    if [ "$_lv" = "1" ]; then
        if _obk batt lockvotes off >/dev/null 2>&1; then
            log "引擎切换：已交还系统充电限流（lock_votes=0）"
        else
            log "引擎切换：系统充电限流交还失败，请重启设备"
        fi
    fi
    # 协议关闭
    for _p in pps ufcs svooc; do
        if [ "$(_obk batt proto "$_p" 2>/dev/null)" = "off" ]; then
            if _obk batt proto "$_p" on >/dev/null 2>&1; then
                log "引擎切换：已恢复协议 $_p"
            else
                log "引擎切换：协议 $_p 恢复失败，请重启设备"
            fi
        fi
    done
}

# 等待开机完成：最多 BOOT_WAIT_MAX×5 秒；超时写日志并 exit 0（watchdog 见 0 停止），
# 不无限挂起。正常开机 boot_completed 很快置 1。
BOOT_WAIT_MAX=60
boot_wait=0
while [ "$(getprop sys.boot_completed)" != "1" ] && [ "$boot_wait" -lt "$BOOT_WAIT_MAX" ]; do
    boot_wait=$((boot_wait + 1))
    sleep 5
done
if [ "$(getprop sys.boot_completed)" != "1" ]; then
    log "等待 sys.boot_completed 超时（${BOOT_WAIT_MAX}×5 秒），放弃启动，不写 voter"
    exit 0
fi

# 引擎门禁：只有 dtbo 引擎才接管 voter。越狱临时 root / BL 锁定或未知 / 检测到 cvchg 时
# 不写 voter，直接 exit 0（watchdog 见 rc=0 会停止，不再拉起）。详见 README「双引擎与环境门禁」。
if [ ! -f "$ROOTMOD/lib/env.sh" ]; then
    log "引擎门禁：缺少 $ROOTMOD/lib/env.sh，无法确认引擎；不写 voter，退出"
    exit 0
fi
. "$ROOTMOD/lib/env.sh"
engine_select
if [ "$ENGINE" != "dtbo" ]; then
    log "引擎门禁：原因=$(engine_reason_cn)，引擎=${ENGINE}，内核引擎=${KERNEL_ENGINE}（cvchg=${CVCHG_STATE}）；本模块不写 voter，退出"
    # 同 boot 引擎变化/异常退出后重启：先释放本模块在本 boot 拥有的强制（含由本模块停止的 horae），
    # 避免残留强制值压过新内核引擎。只有能拿到运行锁才动 voter；锁被在跑实例持有时不碰，
    # 由该实例的周期重检自行让位后释放。
    if [ -s "$STATE_DIR/voters.conf" ] || [ -f "$STATE_DIR/horae.state" ]; then
        if acquire_lock; then
            state_init >/dev/null 2>&1 || true
            unforce_all
            recover_horae
            release_lock
            log "引擎门禁：已释放本 boot 遗留所有权（非 dtbo 引擎），并恢复由本模块停止的 horae"
        else
            log "引擎门禁：另一实例持有运行锁，跳过遗留所有权释放（由该实例重检引擎后释放）"
        fi
    fi
    undo_runtime_changes
    exit 0
fi

n=0
while [ ! -d "$VT/COOL_DOWN" ] && [ "$n" -lt 60 ]; do
    sleep 2
    n=$((n + 1))
done
if [ ! -d "$VT/COOL_DOWN" ]; then
    log "未发现 $VT/COOL_DOWN，当前内核/充电栈不支持 voter 剥离，退出"
    exit 0
fi

BATT_Z=$(zone_of battery)
USB_Z=$(zone_of usb_therm)

mkdir -p "$STATE_DIR" 2>/dev/null
if ! acquire_lock; then
    exit 0
fi
state_init || { log "无法初始化状态目录 $STATE_DIR"; release_lock; exit 1; }

active=0          # 当前是否在干预
tripped=0         # 是否处于温度保护/传感器异常状态
warned=0          # 是否已记录接近上限
sensor_bad=0      # 温度传感器是否异常
horae_stopped=0   # horae 是否由本模块停止
unplug=0          # 连续检测到未充电的次数
unplug_t=0        # 拔线时刻（秒）

retry_horae() {
    if [ "$horae_stopped" = "1" ] || [ -f "$HORAE_STATE" ]; then
        if start_horae; then
            horae_stopped=0
            log "horae 恢复重试成功"
        fi
    fi
}

# 兼容旧名
stop_cv_daemon_if_enabled() { undo_runtime_changes; }

release_all() {
    unforce_all
    h_ok=1
    if [ "$horae_stopped" = "1" ] || [ -f "$HORAE_STATE" ]; then
        if start_horae; then
            horae_stopped=0
        else
            h_ok=0
        fi
    fi
    if [ "$active" = "1" ]; then
        if [ "$h_ok" = "1" ]; then
            log "全部复原：${1:-释放}"
        else
            log "已释放强制但 horae 尚未恢复：${1:-释放}（将重试）"
        fi
    fi
    active=0
}

trap 'release_all "进程退出"; release_lock; exit 0' TERM INT HUP
trap 'rc=$?; trap - EXIT; release_lock; exit $rc' EXIT

# 启动时：旧版 .forced 只归档（无法证明归属）；本模块同 boot 遗留所有权按当前值安全释放；旧 boot 只丢记录
migrate_legacy
if [ -s "$VOTERS" ]; then
    log "启动：检查遗留所有权状态"
    unforce_all
fi
recover_horae

CFG_BAD=0
config_defaults
load_config || true
log "启动 v2.2 battery=${BATT_Z:-缺失} usb=${USB_Z:-缺失} boot=${BOOT_ID}"

# 运行中引擎重检（默认每 5 秒）：同 boot 内加载 cvchg 等引擎变化时让位，见主循环。
ENGINE_RECHECK_SEC=${ACE6_ENGINE_RECHECK_SEC:-5}
eng_last=$(date +%s)

# 处理单个投票项；set_voter 负责所有权申请/更新/冲突拒绝
apply() {
    v=$1; lift=$2; cap=$3; neutral=$4
    if [ ! -d "$VT/$v" ]; then
        voter_owned "$v" && release_voter "$v" "节点消失"
        return
    fi

    if [ -z "$lift" ] && [ "${cap:-0}" -le 0 ] 2>/dev/null; then
        voter_owned "$v" && release_voter "$v" "无需接管"
        return
    fi

    set -- $(elect "$v" "$lift")
    type=$1; lifted=$2; kept=$3; res=$4
    case "$type" in
        Min|Max|Set_any) ;;
        *)
            if voter_owned "$v"; then release_voter "$v" "状态不可解析"; fi
            return
            ;;
    esac

    # 开关型（Set_any，如关快充）里有电池温度/过流等需立即生效的安全票，
    # 只在确实出现策略票时才接管，平时交还系统
    if [ "$type" = "Set_any" ] && [ "$lifted" = "0" ]; then
        voter_owned "$v" && release_voter "$v" "仅保留安全票"
        return
    fi

    # 电流/档位类：即使当前没有策略票也保持接管：force_active 期间系统新投的票不会触发回调，
    # 锁屏/亮屏瞬间系统投的限流票就到不了 ADSP，避免「先降再爬回」的功率下冲。
    # 保留的投票（BCC/STEP 等）每个周期重新选举并更新。
    if [ "$res" = "none" ]; then
        if [ -n "$neutral" ]; then
            res=$neutral
        else
            voter_owned "$v" && release_voter "$v" "无有效票"
            return
        fi
    fi

    if [ "${cap:-0}" -gt 0 ] 2>/dev/null && [ "$type" = "Min" ] && [ "$res" -gt "$cap" ]; then
        res=$cap
    fi

    set_voter "$v" "$res" "$lifted" "$lift"
}

while true; do
    if [ ! -d "$MODDIR" ]; then
        release_all "模块目录已移除"
        exit 0
    fi
    # 周期性重检引擎：ENGINE != dtbo 时记录原因并释放本 boot 已拥有的强制/horae，
    # 必要时停 cv_daemon，然后 exit 0（watchdog 见 0 停止；重复 release 安全）。
    now=$(date +%s)
    if [ $((now - eng_last)) -ge "$ENGINE_RECHECK_SEC" ]; then
        eng_last=$now
        engine_select
        if [ "$ENGINE" != "dtbo" ]; then
            log "引擎切换：原因=$(engine_reason_cn)，引擎=${ENGINE}，内核引擎=${KERNEL_ENGINE}（cvchg=${CVCHG_STATE}）；释放本 boot 已拥有的强制并退出"
            release_all "引擎切换"
            undo_runtime_changes
            exit 0
        fi
    fi
    load_config || true
    POLL=${POLL_SEC:-1}

    if [ -f "$ROOTMOD/disable" ] || [ -f "$ROOTMOD/remove" ] || [ -f "$MODDIR/disable" ] || [ "$ENABLE" != "1" ]; then
        release_all "模块禁用"
        tripped=0
        sensor_bad=0
        warned=0
        sleep 5
        continue
    fi

    online=$(cat "$SYS/class/power_supply/usb/online" 2>/dev/null)
    status=$(cat "$SYS/class/power_supply/battery/status" 2>/dev/null)
    if [ "$online" != "1" ] && [ "$status" != "Charging" ]; then
        # 快充握手/重协商时会短暂掉线，连续 3 次（约 3 秒）才算拔线
        unplug=$((unplug + 1))
        if [ "$unplug" -ge 3 ] || [ "$active" != "1" ]; then
            # 强制值立即撤回（下次可能插别的充电器/线，必须从系统正确状态开始）
            if [ "$active" = "1" ]; then
                unforce_all
                active=0
                unplug_t=$(date +%s)
                log "拔线：已撤回全部强制，horae ${HORAE_RESTART_DELAY:-60} 秒后恢复"
            fi
            # horae 延迟恢复，短时间拔插不来回启停；只恢复本模块记录停止的服务
            if [ "$horae_stopped" = "1" ] || [ -f "$HORAE_STATE" ]; then
                [ "$unplug_t" = "0" ] && unplug_t=$(date +%s)
                if [ $(( $(date +%s) - unplug_t )) -ge "${HORAE_RESTART_DELAY:-60}" ]; then
                    if start_horae; then
                        horae_stopped=0
                        log "拔线已满 ${HORAE_RESTART_DELAY:-60} 秒，已恢复 horae"
                    fi
                fi
            fi
            tripped=0
            warned=0
            sleep 3
        else
            sleep 1
        fi
        continue
    fi
    unplug=0

    bt=$(temp_c "$BATT_Z")
    ut=$(temp_c "$USB_Z")

    # 传感器异常：停止解限并交还系统；缺失/负值/乱码不能当成 0°C 继续运行
    if [ "$bt" = "999" ] || [ "$ut" = "999" ]; then
        if [ "$sensor_bad" != "1" ]; then
            log "温度传感器异常（电池=${bt} 尾插=${ut}），停止解限并交还系统"
            sensor_bad=1
            tripped=1
            active=1
            release_all "温度传感器异常：电池 ${bt} 尾插 ${ut}"
        else
            # 已经释放过：保持状态，只重试未恢复的 horae，不重复 release/日志
            tripped=1
            retry_horae
        fi
        sleep "$POLL"
        continue
    fi
    if [ "$sensor_bad" = "1" ]; then
        log "温度传感器恢复（电池 ${bt}°C 尾插 ${ut}°C）"
        sensor_bad=0
    fi

    tr=${THERMAL_RELAX:-0}; sr=${SCREEN_RELAX:-1}
    bl=${BATT_TEMP_LIMIT:-45}; ul=${USB_TEMP_LIMIT:-50}; hy=${TEMP_HYSTERESIS:-3}
    max_bl=${MAX_BATT_TEMP_LIMIT:-48}; max_ul=${MAX_USB_TEMP_LIMIT:-53}
    if [ "$tr" = "1" ]; then
        # 温控解限：使用可调上限（最高锁定 48/53，battery-kit 档）
        [ "$bl" -gt "$max_bl" ] && bl=$max_bl
        [ "$ul" -gt "$max_ul" ] && ul=$max_ul
    else
        # 关闭温控解限：仍保留温度安全兜底，阈值取配置能设置到的最高档（48/53），不再等于关闭兜底
        bl=$max_bl; ul=$max_ul
    fi

    if [ "$tripped" = "1" ]; then
        # tripped 期间若 horae 还没恢复成功，每个周期都重试，避免遗漏
        retry_horae
        if [ "$bt" -lt $((bl - hy)) ] && [ "$ut" -lt $((ul - hy)) ]; then
            tripped=0
            log "温度回落（电池 ${bt}°C 尾插 ${ut}°C），重新接管"
        else
            sleep "$POLL"
            continue
        fi
    fi

    if [ "$bt" -ge "$bl" ] || [ "$ut" -ge "$ul" ]; then
        tripped=1
        active=1
        release_all "温度兜底触发：电池 ${bt}°C/${bl} 尾插 ${ut}°C/${ul}"
        sleep "$POLL"
        continue
    fi

    if [ "$bt" -ge $((bl - 2)) ] || [ "$ut" -ge $((ul - 2)) ]; then
        if [ "$warned" = "0" ]; then
            log "温度接近上限：电池 ${bt}°C/${bl} 尾插 ${ut}°C/${ul}"
            warned=1
        fi
    else
        warned=0
    fi

    active=1

    if [ "$tr" = "1" ] && [ "$STOP_HORAE" = "1" ]; then
        if [ "$horae_stopped" != "1" ] && [ "$(getprop init.svc.horae 2>/dev/null)" = "running" ]; then
            if stop_horae; then
                horae_stopped=1
                log "已停止 horae"
            else
                log "停止 horae 未确认，保留系统状态"
            fi
        fi
    elif [ "$horae_stopped" = "1" ] || [ -f "$HORAE_STATE" ]; then
        if start_horae; then
            horae_stopped=0
            log "已恢复 horae（温控解限关闭）"
        fi
    fi

    # COOL_DOWN 属于温控票：只有 THERMAL_RELAX=1 才剥离；SCREEN_RELAX 只管亮屏/策略限流
    if [ "$tr" = "1" ]; then
        apply COOL_DOWN    "$LIFT_COOL_DOWN"    0                 "$NEUTRAL_COOL_DOWN"
    else
        voter_owned COOL_DOWN && release_voter COOL_DOWN "温控解限关闭"
    fi

    # SCREEN_RELAX=0 时不剥离开屏/系统策略票，保留原厂亮屏限流
    if [ "$sr" = "1" ]; then
        vooc_lift="$LIFT_VOOC_CURR"
        pps_lift="$LIFT_PPS_CURR"
        ufcs_lift="$LIFT_UFCS_CURR"
        fcc_lift="$LIFT_WIRED_FCC"
        dis_lift="$LIFT_VOOC_DISABLE"
        icl_lift="$LIFT_WIRED_ICL"
    else
        vooc_lift=""; pps_lift=""; ufcs_lift=""; fcc_lift=""; dis_lift=""
        icl_lift=""
    fi
    if [ "$tr" = "1" ]; then
        case " $icl_lift " in *" COOL_DOWN_VOTER "*) : ;; *) icl_lift="${icl_lift:+$icl_lift }COOL_DOWN_VOTER" ;; esac
    else
        # 关闭温控解限：COOL_DOWN_VOTER 继续按原厂温控参与 ICL 选举（即使 SCREEN_RELAX=1）
        icl_lift=$(printf '%s\n' "$icl_lift" | sed 's/COOL_DOWN_VOTER//g')
    fi
    if [ "$tr" = "1" ]; then
        case " $ufcs_lift " in *" COOL_DOWN_VOTER "*) : ;; *) ufcs_lift="${ufcs_lift:+$ufcs_lift }COOL_DOWN_VOTER" ;; esac
    else
        ufcs_lift=$(printf '%s\n' "$ufcs_lift" | sed 's/COOL_DOWN_VOTER//g')
    fi

    apply VOOC_CURR    "$vooc_lift"    "$CAP_VOOC_CURR"  ""
    apply PPS_CURR     "$pps_lift"     "$CAP_PPS_CURR"   ""
    apply UFCS_CURR    "$ufcs_lift"    "$CAP_UFCS_CURR"  ""
    apply WIRED_ICL    "$icl_lift"     0                 ""
    apply WIRED_FCC    "$fcc_lift"     0                 ""
    apply VOOC_DISABLE "$dis_lift"     0                 ""

    sleep "$POLL"
done
