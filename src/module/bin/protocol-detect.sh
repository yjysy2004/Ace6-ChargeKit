#!/system/bin/sh
# 轻量协议识别：读 /proc/oplus-votable 与 oplus_chg sysfs，判断当前设备/分区暴露的充电协议能力。
# 输出 key=value（空格分隔）：wired pdqc ufcs pps svooc recommend
# 只读；不写节点/分区。RECOMMEND 仅作提示，最终由 engine_policy 开关决定。
VOT=${ACE6_VOTABLE_DIR:-/proc/oplus-votable}
SYS=${ACE6_OPLUS_CHG_DIR:-/sys/class/oplus_chg}
has() { [ -e "$VOT/$1" ] && { echo 1; return; }; [ -e "$SYS/$2" ] && echo 1 || echo 0; }
wired=$(has WIRED_ICL battery)
ufcs=$(has UFCS_CURR ufcs)
pps=$(has PPS_CURR usb)
svooc=$(has VOOC_CURR battery)
pdqc=$wired
# 依据“有线基础 + 动态协议能力”给建议：有引擎时优先 coexist；只有有线基础时 dtbo 就够；什么都没有则 engine（靠内核/底层）。
if [ "$pdqc" = "1" ] && { [ "$ufcs" = "1" ] || [ "$pps" = "1" ] || [ "$svooc" = "1" ]; }; then
    rec=coexist
elif [ "$pdqc" = "1" ]; then
    rec=dtbo
else
    rec=engine
fi
printf 'wired=%s pdqc=%s ufcs=%s pps=%s svooc=%s recommend=%s\n' "$wired" "$pdqc" "$ufcs" "$pps" "$svooc" "$rec"
