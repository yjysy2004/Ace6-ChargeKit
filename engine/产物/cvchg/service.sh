#!/system/bin/sh
# Boot daemon wrapper -> Rust static binary `bin/cvchg service`
case "$0" in
    */*) _sdir=${0%/*} ;;
    *)   _sdir=. ;;
esac
MODDIR=$(cd "$_sdir" 2>/dev/null && pwd)
[ -n "$MODDIR" ] || MODDIR=/data/adb/modules/cvchg
MODDIR=${MODDIR%/}
[ -n "$MODDIR" ] || MODDIR=/
export PATH="/system/bin:/vendor/bin:/data/adb/ksu/bin:/data/adb/magisk:$PATH"
export MODDIR
export LOG_DIR="$MODDIR/logs"
export CONF="$MODDIR/cvchg.conf"

# Ace6 ChargeKit：PD/QC 27W（WIRED_ICL SPEC_VOTER 抬升）。
# 默认只对 Ace 6（PLQ110/OP6113L1/ktm/ossi）开启；写入 $MODDIR/pdqc_27w 0 可关闭，1 可强制开启。
# 其他机型默认关闭，避免未验证机型被抬高 PD/QC 输入限流。
if [ -x "$MODDIR/bin/pdqc-watch.sh" ]; then
    _pdqc=0
    _model=""
    for _p in ro.product.vendor.name ro.product.device ro.product.model; do
        _v="$(getprop "$_p" 2>/dev/null)"
        [ -n "$_v" ] && _model="$_model $_v"
    done
    if [ -z "$_model" ]; then
        _model="$(cat /proc/device-tree/model 2>/dev/null | tr -d '\000')"
    fi
    case " $_model " in
        *" PLQ110 "*|*" OP6113L1 "*|*" OP6113L1CN "*|*" ktm "*|*" ossi "*) _pdqc=1 ;;
    esac
    if [ -f "$MODDIR/pdqc_27w" ]; then
        case "$(cat "$MODDIR/pdqc_27w" 2>/dev/null | tr -d '[:space:]')" in
            0|off|OFF|false|FALSE) _pdqc=0 ;;
            1|on|ON|true|TRUE)    _pdqc=1 ;;
        esac
    fi
    if [ "$_pdqc" = "1" ]; then
        "$MODDIR/bin/pdqc-watch.sh" 3000 >/dev/null 2>&1 &
    fi
fi

exec "$MODDIR/bin/cvchg" service
