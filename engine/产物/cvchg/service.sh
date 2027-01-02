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
# ChargeKit 默认 engine_policy=dtbo（分区优先）；此时若 ChargeKit 可用 dtbo（BL 已解锁、非越狱），
# 引擎在启动阶段让位：不启动看守、不加载 ko/不控制节点。纯引擎（无 ChargeKit/被禁用）或
# ChargeKit 处于 kernel 优先（jailbreak/BL 锁定/policy=kernel|coexist）时正常启动。
_ck_dir="${ACE6_CHARGEKIT_DIR:-/data/adb/modules/ace6_charge_kit}"
if [ -f "$_ck_dir/lib/env.sh" ] && [ ! -f "$_ck_dir/disable" ] && [ ! -f "$_ck_dir/remove" ]; then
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
# 默认只对 Ace 6（PLQ110/OP6113L1/ktm/ossi）开启；写入 $MODDIR/pdqc_27w 0 可关闭，1 可强制开启。
# 其他机型默认关闭，避免未验证机型被抬高 PD/QC 输入限流。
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
