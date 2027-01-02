#!/system/bin/sh
MODDIR=${0%/*}
# 删除模块只清理运行时状态。
# dtbo 是分区级修改，与模块挂载无关，卸载不会自动还原。
# 需要还原请在卸载前到 WebUI 点「还原为原厂」，或用 obk-restore.zip 回刷备份。
# 原厂快照、救砖备份和用户运行时配置备份 /data/obk/unthrottle-config.conf 特意保留，重装时还要用到。
# 先撤销 unthrottle 的运行时强制（只释放本模块确认拥有的 voter；不动 DTBO）。
[ -f "$MODDIR/unthrottle/uninstall.sh" ] && sh "$MODDIR/unthrottle/uninstall.sh" 2>/dev/null
# 内置 GPL 引擎：停服务、卸载 ko、恢复节点（engine/uninstall.sh 自行定位 engine 目录）。
if [ -f "$MODDIR/engine/uninstall.sh" ]; then
    sh "$MODDIR/engine/uninstall.sh" 2>/dev/null || true
fi

# 卸载前明确提示 DTBO 残留风险（不自动还原，保留原厂快照/救砖备份/用户配置）
echo "Ace6 ChargeKit: DTBO 是分区级修改，卸载模块不会自动还原 DTBO；请先在 WebUI 点「还原为原厂」，或用 obk-restore.zip / fastboot 恢复。原厂快照、救砖备份和 /data/obk/unthrottle-config.conf 已保留。"
if [ -f "$MODDIR/bin/dtbo-guard.sh" ]; then
    sh "$MODDIR/bin/dtbo-guard.sh" status 2>&1 || true
fi
mkdir -p /data/obk 2>/dev/null
printf '%s\n' "Ace6 ChargeKit 已卸载；模块不自动还原 DTBO。请先在 WebUI「还原为原厂」或用 obk-restore.zip 恢复；原厂快照与救砖备份保留在 /data/obk。" > /data/obk/DTBO-UNINSTALL-REMINDER.txt 2>/dev/null

# 只清理临时日志/daemon 状态，不删除备份与配置
rm -f /data/obk/service.log /data/obk/daemon.log /data/obk/daemon.pid /data/obk/last.out
