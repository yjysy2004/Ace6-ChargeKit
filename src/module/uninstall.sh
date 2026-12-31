#!/system/bin/sh
MODDIR=${0%/*}
# 删除模块只清理运行时状态。
# dtbo 是分区级修改，与模块挂载无关，卸载不会自动还原。
# 需要还原请在卸载前到 WebUI 点「还原为原厂」，或用 obk-restore.zip 回刷备份。
# 原厂快照、救砖备份和用户运行时配置备份 /data/obk/unthrottle-config.conf 特意保留，重装时还要用到。
# 先撤销 unthrottle 的运行时强制（只释放本模块确认拥有的 voter；不动 DTBO）。
[ -f "$MODDIR/unthrottle/uninstall.sh" ] && sh "$MODDIR/unthrottle/uninstall.sh" 2>/dev/null

# 只清理临时日志/daemon 状态，不删除备份与配置
rm -f /data/obk/service.log /data/obk/daemon.log /data/obk/daemon.pid /data/obk/last.out
