#!/system/bin/sh
# coexist 模式：在引擎运行的同时，仅把 PD/QC 27W 静态项写入 dtbo（不写 UFCS/PPS/温控/深放）。
# 用法：sh coalesce...   apply | revert | status
# 前提：/data/adb/modules/ace6_charge_kit/engine_policy = coexist；BL unlocked、非越狱。
MODDIR=${MODDIR:-/data/adb/modules/ace6_charge_kit}
OBK="$MODDIR/bin/obk"
PROF="$MODDIR/profiles_coexist"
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
        "$OBK" --profiles "$PROF" --root "$DATA" --device PLQ110_E prof apply
        rc=$?
        [ "$rc" = 0 ] && echo "coexist: PD/QC 27W 已写入 dtbo（重启后内核才看到；引擎动态控制不受影响）"
        exit "$rc"
        ;;
    revert)
        "$OBK" --profiles "$MODDIR/profiles" --root "$DATA" --device PLQ110 prof revert
        rc=$?
        [ "$rc" = 0 ] && echo "coexist: dtbo 已还原为原厂（重启后生效）"
        exit "$rc"
        ;;
    status)
        "$OBK" --profiles "$PROF" --root "$DATA" --device PLQ110_E prof list
        ;;
    *) echo "用法: $0 apply|revert|status"; exit 2 ;;
esac
