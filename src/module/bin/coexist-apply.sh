#!/system/bin/sh
# coexist 模式：在引擎运行的同时，按配置把全量静态规则写入 dtbo（PD/QC 27W、UFCS/PPS、soc_smooth 及用户开启项）。
# 用法：sh coexist-apply.sh apply | revert | status
# 前提：/data/adb/modules/ace6_charge_kit/engine_policy = coexist；BL unlocked、非越狱。
# 设备由 obk 运行时自动识别（不写死 --device），非支持机型会由 obk 拒绝。
MODDIR=${MODDIR:-/data/adb/modules/ace6_charge_kit}
OBK="$MODDIR/bin/obk"
PROF="$MODDIR/profiles"
DATA=/data/obk
[ -x "$OBK" ] || { echo "coexist: obk 不存在"; exit 1; }
. "$MODDIR/lib/env.sh"
engine_select
if [ -x "$MODDIR/bin/protocol-detect.sh" ]; then
    _proto="$(sh "$MODDIR/bin/protocol-detect.sh" 2>/dev/null)"
    echo "coexist: 协议识别 ${_proto:-unknown}"
    case "$_proto" in *'wired=0'*)
        echo "coexist: 未检测到有线基础（WIRED_ICL/电池节点），跳过静态项"; exit 4 ;;
    esac
fi
if [ "$ENGINE_POLICY" != "coexist" ]; then
    echo "coexist: 当前 engine_policy=${ENGINE_POLICY:-unknown}，请先设为 coexist 并重启"
    exit 2
fi
if [ "$BL_STATE" != "unlocked" ] || [ "$JAILBREAK" != "0" ]; then
    echo "coexist: 需要 BL 已解锁且非越狱（当前 BL=${BL_STATE:-unknown} JAILBREAK=${JAILBREAK:-unknown}）"
    exit 3
fi
case "${1:-apply}" in
    apply)
        "$OBK" --profiles "$PROF" --root "$DATA" prof apply
        rc=$?
        [ "$rc" = 0 ] && echo "coexist: 全量静态规则已写入 dtbo（按配置；重启后生效；引擎只做动态辅助）"
        exit "$rc"
        ;;
    revert)
        "$OBK" --profiles "$PROF" --root "$DATA" prof revert
        rc=$?
        [ "$rc" = 0 ] && echo "coexist: dtbo 已还原为原厂（重启后生效）"
        exit "$rc"
        ;;
    status)
        "$OBK" --profiles "$PROF" --root "$DATA" prof list
        ;;
    *) echo "用法: $0 apply|revert|status"; exit 2 ;;
esac
