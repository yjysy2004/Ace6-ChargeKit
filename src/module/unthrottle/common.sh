# 公共函数，由 service.sh / action.sh / uninstall.sh 引用
VT=/proc/oplus-votable
STATE=$MODDIR/.forced      # 本模块强制过的投票项（只撤销这些，不碰系统自己的 force）
LOG=$MODDIR/run.log

log() {
    echo "$(date '+%m-%d %H:%M:%S') $*" >> "$LOG"
    if [ "$(wc -l < "$LOG")" -gt 600 ]; then
        tail -n 300 "$LOG" > "$LOG.tmp" && mv "$LOG.tmp" "$LOG"
    fi
}

# 按类型查找温度传感器节点
zone_of() {
    for z in /sys/class/thermal/thermal_zone*; do
        [ "$(cat "$z/type" 2>/dev/null)" = "$1" ] && { echo "$z/temp"; return 0; }
    done
    return 1
}

# 读温度，输出整数摄氏度；读不到输出 999（视为超温，触发兜底）
temp_c() {
    t=$(cat "$1" 2>/dev/null)
    case "$t" in ''|*[!0-9-]*) echo 999; return ;; esac
    echo $((t / 1000))
}

is_forced_by_us() { grep -qx "$1" "$STATE" 2>/dev/null; }

unforce() {
    v=$1
    echo 0 > "$VT/$v/force_active" 2>/dev/null
    echo 0 > "$VT/$v/force_val" 2>/dev/null
    if [ -f "$STATE" ]; then
        grep -vx "$v" "$STATE" > "$STATE.tmp"; mv "$STATE.tmp" "$STATE"
    fi
}

unforce_all() {
    [ -f "$STATE" ] || return 0
    for v in $(cat "$STATE"); do
        echo 0 > "$VT/$v/force_active" 2>/dev/null
        echo 0 > "$VT/$v/force_val" 2>/dev/null
    done
    : > "$STATE"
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
            res = "none"
            if (type == "Set_any") res = (kept > 0) ? 1 : 0
            else if (kept > 0) res = (type == "Max") ? mx : mn
            printf "%s %d %d %s\n", type, lifted, kept, res
        }' "$VT/$1/status" 2>/dev/null
}
