#!/system/bin/sh
MODDIR=${0%/*}
ROOTMOD=${MODDIR%/*}
CONF=$MODDIR/config.conf
. "$MODDIR/common.sh"

until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 5; done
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
log "启动 v2.1 battery=$BATT_Z usb=$USB_Z"

active=0          # 当前是否在干预
tripped=0         # 是否处于温度兜底状态
horae_stopped=0   # horae 是否由本模块停止
unplug=0          # 连续检测到未充电的次数
unplug_t=0        # 拔线时刻（秒）

release_all() {
    unforce_all
    if [ "$horae_stopped" = "1" ]; then
        start horae 2>/dev/null
        horae_stopped=0
    fi
    [ "$active" = "1" ] && log "全部复原：$1"
    active=0
}

trap 'release_all "进程退出"; exit 0' TERM INT HUP

# 上次进程若被 SIGKILL/OOM 杀掉，.forced 会留下强制票；新进程先清理，再由本进程重新接管
if [ -s "$STATE" ]; then
    log "清理上次遗留强制项"
    unforce_all
fi

# 处理单个投票项
apply() {
    v=$1; lift=$2; cap=$3; neutral=$4
    [ -d "$VT/$v" ] || return

    if [ -z "$lift" ] && [ "${cap:-0}" -le 0 ] 2>/dev/null; then
        is_forced_by_us "$v" && unforce "$v"
        return
    fi

    set -- $(elect "$v" "$lift")
    type=$1; lifted=$2; kept=$3; res=$4

    # 开关型（Set_any，如关快充）里有电池温度/过流等需立即生效的安全票，
    # 只在确实出现策略票时才接管，平时交还系统
    if [ "$type" = "Set_any" ] && [ "$lifted" = "0" ]; then
        is_forced_by_us "$v" && unforce "$v"
        return
    fi

    # 电流/档位类：即使当前没有策略票也保持强制：force_active 期间系统新投的票不会触发回调，
    # 锁屏/亮屏瞬间系统投的限流票就到不了 ADSP，避免「先降再爬回」的功率下冲。
    # 保留的投票（BCC/STEP 等）每个周期重新选举并更新。
    if [ "$res" = "none" ]; then
        if [ -n "$neutral" ]; then
            res=$neutral
        else
            is_forced_by_us "$v" && unforce "$v"
            return
        fi
    fi

    if [ "${cap:-0}" -gt 0 ] 2>/dev/null && [ "$type" = "Min" ] && [ "$res" -gt "$cap" ]; then
        res=$cap
    fi

    cur_fa=$(cat "$VT/$v/force_active" 2>/dev/null)
    cur_fv=$(cat "$VT/$v/force_val" 2>/dev/null)
    if [ "$cur_fa" != "1" ] || [ "$cur_fv" != "$res" ]; then
        is_forced_by_us "$v" || echo "$v" >> "$STATE"
        echo "$res" > "$VT/$v/force_val"
        # 只有写 force_active 才会触发回调使新值生效
        if echo 1 > "$VT/$v/force_active"; then
            log "$v = $res（剔除 $lifted 票：$lift）"
        else
            log "$v 写入失败，交还系统"
            unforce "$v"
        fi
    fi
}

while true; do
    . "$CONF"
    POLL=${POLL_SEC:-1}

    if [ -f "$ROOTMOD/disable" ] || [ -f "$ROOTMOD/remove" ] || [ -f "$MODDIR/disable" ] || [ "$ENABLE" != "1" ]; then
        release_all "模块禁用"
        tripped=0
        sleep 5
        continue
    fi

    online=$(cat /sys/class/power_supply/usb/online 2>/dev/null)
    status=$(cat /sys/class/power_supply/battery/status 2>/dev/null)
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
            # horae 延迟恢复，短时间拔插不来回启停
            if [ "$horae_stopped" = "1" ] && \
               [ $(( $(date +%s) - unplug_t )) -ge "${HORAE_RESTART_DELAY:-60}" ]; then
                start horae 2>/dev/null
                horae_stopped=0
                log "拔线已满 ${HORAE_RESTART_DELAY:-60} 秒，已恢复 horae"
            fi
            tripped=0
            sleep 3
        else
            sleep 1
        fi
        continue
    fi
    unplug=0

    bt=$(temp_c "$BATT_Z"); ut=$(temp_c "$USB_Z")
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

    active=1

    if [ "$tr" = "1" ] && [ "$STOP_HORAE" = "1" ]; then
        if [ "$(getprop init.svc.horae)" = "running" ]; then
            stop horae 2>/dev/null
            horae_stopped=1
            log "已停止 horae"
        fi
    elif [ "$horae_stopped" = "1" ]; then
        start horae 2>/dev/null
        horae_stopped=0
        log "已恢复 horae（温控解限关闭）"
    fi

    # 开屏解限作用于运行时限流：SCREEN_RELAX=1 剥 HIDL/STRATEGY/USER/LED_ON；
    # COOL_DOWN 属于温控票，只由 THERMAL_RELAX 控制；THERMAL_RELAX 仍单独控制 horae 和 BATT_TEMP 保护。
    # COOL_DOWN 属于温控票：只有 THERMAL_RELAX=1 才剥离；SCREEN_RELAX 只管亮屏/策略限流
    if [ "$tr" = "1" ]; then
        apply COOL_DOWN    "$LIFT_COOL_DOWN"    0                 "$NEUTRAL_COOL_DOWN"
    else
        is_forced_by_us COOL_DOWN && unforce COOL_DOWN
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
