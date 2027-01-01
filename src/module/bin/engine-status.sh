#!/system/bin/sh
# ============================================================================
#  Ace6 ChargeKit - 引擎状态（只读）
#
#  按 KEY=VALUE 输出当前引擎选择与门禁变量，供安装日志、排障与 WebUI 读取。
#  不写任何文件、不改任何系统状态；总是 exit 0。
#
#  用法：sh /data/adb/modules/ace6_charge_kit/bin/engine-status.sh
# ============================================================================

SELF_DIR=${0%/*}
[ "$SELF_DIR" = "$0" ] && SELF_DIR=.
. "$SELF_DIR/../lib/env.sh" || exit 0

engine_select
engine_env
exit 0
