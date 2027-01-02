#!/system/bin/sh
# 引擎模式助手：status | auto | set <dtbo|engine|kernel|coexist>
# 推荐规则（2027-01-02）：
#   临时越狱 或 BL 未解锁（不能写分区）→ 纯引擎（engine）
#   BL 已解锁 + 永久 root（非越狱）：有 cvchg → coexist（分区优先，全量静态规则 + 内核动态辅助）
#                                  无 cvchg → 纯 dtbo
# 只改 engine_policy 文件，不写 dtbo；切换后需重启生效。
MODDIR=${MODDIR:-/data/adb/modules/ace6_charge_kit}
POLICY_FILE=${ACE6_ENGINE_POLICY_FILE:-$MODDIR/engine_policy}
. "$MODDIR/lib/env.sh"
cvchg_detect
bl_detect
if jailbreak_mode; then JAILBREAK=1; else JAILBREAK=0; fi
PROTO="$(sh "$MODDIR/bin/protocol-detect.sh" 2>/dev/null)"
REC=coexist
if [ "$JAILBREAK" = "1" ] || [ "$BL_STATE" != "unlocked" ]; then
    REC=engine
elif [ "$CVCHG_STATE" = "missing" ]; then
    REC=dtbo
else
    case "$PROTO" in
        *recommend=engine*) REC=engine ;;
        *)                  REC=coexist ;;
    esac
fi
CUR="$(unset ACE6_ENGINE_POLICY; ACE6_ENGINE_POLICY_FILE="$POLICY_FILE" engine_policy_read)"
echo_mode=""
case "${1:-status}" in
    status)
        echo "engine_policy=${CUR}"
        echo "cvchg=${CVCHG_STATE:-unknown}"
        echo "bl=${BL_STATE:-unknown} jailbreak=${JAILBREAK:-unknown}"
        echo "protocol=${PROTO:-unknown}"
        echo "recommend=${REC}"
        ;;
    set)
        case "${2:-}" in
            dtbo|coexist) echo_mode="$2" ;;
            engine|kernel) echo_mode="engine" ;;
            *) echo "用法: $0 set <dtbo|engine|kernel|coexist>"; exit 2 ;;
        esac
        printf '%s\n' "$echo_mode" > "$POLICY_FILE"
        echo "engine_policy=${echo_mode} 已写入；请重启使模式生效"
        if [ "$echo_mode" = "engine" ]; then
            echo "提示：纯引擎模式不写 dtbo；若之前写过，启动时会自动尝试还原为原厂"
        elif [ "$echo_mode" = "coexist" ]; then
            echo "提示：coexist 分区优先，写全量静态规则（按配置）；内核只做动态辅助；启动时自动处理"
        fi
        ;;
    auto)
        printf '%s\n' "$REC" > "$POLICY_FILE"
        echo "engine_policy=${REC}（自动推荐）已写入；请重启"
        echo "cvchg=${CVCHG_STATE:-unknown} bl=${BL_STATE:-unknown} jailbreak=${JAILBREAK:-unknown}"
        ;;
    *)
        echo "用法: $0 status|auto|set <dtbo|engine|kernel|coexist>"; exit 2 ;;
esac
