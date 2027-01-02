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

# 与 Ace6 ChargeKit 的策略协同（2027-01-02）：
# ChargeKit 选择纯 dtbo（engine_policy=dtbo）且已完整安装、可写 dtbo（BL 已解锁、非越狱）时，
# 引擎在启动阶段让位：不启动看守、不加载 ko/不控制节点。纯引擎（无 ChargeKit/未完成安装/被禁用）
# 或其他策略（coexist/kernel/engine）时正常启动。
_ck_dir="${ACE6_CHARGEKIT_DIR:-/data/adb/modules/ace6_charge_kit}"
# 完整包已内置引擎时，独立 cvchg 模块不要再启动第二套（避免双引擎）。完整包内启动的实例
# 会带 ACE6_EMBEDDED_ENGINE=1，不触发此让位。
if [ "${ACE6_EMBEDDED_ENGINE:-0}" != "1" ] && [ -f "$_ck_dir/installed" ] && [ -x "$_ck_dir/engine/bin/cvchg" ]; then
    mkdir -p "$LOG_DIR" 2>/dev/null
    echo "[$(date '+%F %T')] engine: standalone module yields to ChargeKit embedded engine" >> "$LOG_DIR/engine-yield.log" 2>/dev/null
    exit 0
fi
if [ -f "$_ck_dir/lib/env.sh" ] && [ -f "$_ck_dir/installed" ] && [ ! -f "$_ck_dir/disable" ] && [ ! -f "$_ck_dir/remove" ]; then
    _ck_pf="${ACE6_ENGINE_POLICY_FILE:-$_ck_dir/engine_policy}"
    _ck_pol="coexist"
    if [ -f "$_ck_pf" ]; then
        _ck_v="$(head -n 1 "$_ck_pf" 2>/dev/null | tr -d '[:space:]')"
        case "$_ck_v" in dtbo|kernel|engine|coexist|engine+dtbo) _ck_pol="$_ck_v" ;; esac
    fi
    if [ "$_ck_pol" = "dtbo" ]; then
        if ( ACE6_ENGINE_POLICY=dtbo; . "$_ck_dir/lib/env.sh"; engine_select >/dev/null 2>&1; [ "$ENGINE" = "dtbo" ] ); then
            mkdir -p "$LOG_DIR" 2>/dev/null
            echo "[$(date '+%F %T')] engine: yield to ChargeKit dtbo (engine_policy=dtbo, ChargeKit eligible)" >> "$LOG_DIR/engine-yield.log" 2>/dev/null
            exit 0
        fi
    fi
fi

# Ace6 ChargeKit：PD/QC 27W（WIRED_ICL SPEC_VOTER 抬升）。
# 所有机型默认开启；目标值由看守动态读取原厂 SPEC_VOTER（<3000 才升到 3000，只升不降，上限 5000）。
# 写入 $MODDIR/pdqc_27w 0 可关闭，1 可强制开启。
if [ -x "$MODDIR/bin/pdqc-watch.sh" ]; then
    # 2027-01-02：所有机型默认开启 PD/QC 提升，但目标值由看守动态读取原厂 SPEC_VOTER：
    # 原厂 <3000 才升到 3000；原厂 ≥3000 保持原厂（只升不降，上限 5000）。Ace 6 原厂 2000→3000。
    _pdqc=1
    _model=""
    for _p in ro.product.vendor.name ro.product.device ro.product.model; do
        _v="$(getprop "$_p" 2>/dev/null)"
        [ -n "$_v" ] && _model="$_model $_v"
    done
    if [ -z "$_model" ]; then
        _model="$(cat /proc/device-tree/model 2>/dev/null | tr -d '\000')"
    fi
    if [ -f "$MODDIR/pdqc_27w" ]; then
        case "$(cat "$MODDIR/pdqc_27w" 2>/dev/null | tr -d '[:space:]')" in
            0|off|OFF|false|FALSE) _pdqc=0 ;;
            1|on|ON|true|TRUE)    _pdqc=1 ;;
        esac
    fi
    if [ "$_pdqc" = "1" ]; then
        "$MODDIR/bin/pdqc-watch.sh" auto >/dev/null 2>&1 &
    fi
fi

exec "$MODDIR/bin/cvchg" service
