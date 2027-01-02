#!/system/bin/sh
# 引擎模式助手：status | auto | set <dtbo|engine|kernel|coexist>
#   - status：显示当前策略 + 协议识别 + 推荐模式
#   - auto  ：按 cvchg 是否安装、协议识别 recommend 自动选择并写入 engine_policy
#   - set   ：手动指定并写入（kernel 别名统一写 engine；coexist 为默认）
# 只改 engine_policy 文件，不写 dtbo；切换后需重启生效。
MODDIR=${MODDIR:-/data/adb/modules/ace6_charge_kit}
POLICY_FILE=${ACE6_ENGINE_POLICY_FILE:-$MODDIR/engine_policy}
. "$MODDIR/lib/env.sh"
cvchg_detect
PROTO="$(sh "$MODDIR/bin/protocol-detect.sh" 2>/dev/null)"
REC=coexist
if [ "$CVCHG_STATE" = "missing" ]; then
    REC=dtbo
else
    case "$PROTO" in
        *recommend=engine*) REC=engine ;;
        *recommend=dtbo*)   REC=dtbo ;;
        *)                  REC=coexist ;;
    esac
fi
CUR="$(ACE6_ENGINE_POLICY= ACE6_ENGINE_POLICY_FILE="$POLICY_FILE" engine_policy_read)"
echo_mode=""
case "${1:-status}" in
    status)
        echo "engine_policy=${CUR}"
        echo "cvchg=${CVCHG_STATE:-unknown}"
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
            echo "提示：coexist 仅写必要 PD/QC 27W 静态项；启动时会自动处理，也可运行 coexist-apply.sh apply"
        fi
        ;;
    auto)
        printf '%s\n' "$REC" > "$POLICY_FILE"
        echo "engine_policy=${REC}（自动推荐）已写入；请重启"
        echo "cvchg=${CVCHG_STATE:-unknown} protocol=${PROTO:-unknown}"
        ;;
    *)
        echo "用法: $0 status|auto|set <dtbo|engine|kernel|coexist>"; exit 2 ;;
esac
