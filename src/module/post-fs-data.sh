#!/system/bin/sh
# 完整包 post-fs-data：清理引擎陈旧状态（engine/post-fs-data.sh 自带 MODDIR 定位）。
case "$0" in */*) _pdir=${0%/*} ;; *) _pdir=. ;; esac
if [ -f "$_pdir/engine/post-fs-data.sh" ]; then
    sh "$_pdir/engine/post-fs-data.sh" 2>/dev/null
fi
exit 0
