#!/system/bin/sh
# ============================================================================
#  oplus battery kit - 开机
#    1) 刷新深放计数，让新的策略表立即重算
#    2) 按配置恢复运行时开关
#    3) 检查 dtbo 分区里的内容与配置是否一致
#    4) 结果写回 module.prop，可在管理器里直接看到
#    5) 按需拉起恒压涓流守护
# ============================================================================

MODDIR=${0%/*}
OBK="$MODDIR/bin/obk"
PROF="$MODDIR/profiles"
DATA=/data/obk
LOG="$DATA/service.log"

# 安装流程没有走完（中途取消或失败）就什么都不做
[ -f "$MODDIR/installed" ] || exit 0

mkdir -p "$DATA"
log() { echo "[$(date '+%F %T')] $*" >> "$LOG"; }

# 等待开机完成：最多 BOOT_WAIT_MAX×5 秒；超时写日志并 exit 0，不永久挂起。
# 正常开机 boot_completed 很快置 1。
BOOT_WAIT_MAX=60
boot_wait=0
while [ "$(getprop sys.boot_completed)" != "1" ] && [ "$boot_wait" -lt "$BOOT_WAIT_MAX" ]; do
    boot_wait=$((boot_wait + 1))
    sleep 5
done
if [ "$(getprop sys.boot_completed)" != "1" ]; then
    log "等待 sys.boot_completed 超时（${BOOT_WAIT_MAX}×5 秒），放弃本次开机启动（不写 dtbo、不启动任何服务）"
    exit 0
fi
sleep 8

[ -f "$LOG" ] && [ "$(stat -c %s "$LOG" 2>/dev/null || echo 0)" -gt 262144 ] && : > "$LOG"
log "Ace6 ChargeKit  https://github.com/yjysy2004/Ace6-ChargeKit  (based on oplus-battery-kit / oplus-charge-unthrottle)"

# 引擎门禁（只读检测）：越狱临时 root / BL 状态 / cvchg。
# 非 dtbo 引擎时不写 dtbo、不启动 unthrottle/watchdog/cv_daemon、不改 module.prop，也不做环境刷新；
# 此时内核引擎 cvchg 自行运行。详见 README「双引擎与环境门禁」。
if [ ! -f "$MODDIR/lib/env.sh" ]; then
    log "引擎门禁：缺少 lib/env.sh，无法确认引擎；为安全不写 dtbo、不启动任何服务，跳过"
    exit 0
fi
. "$MODDIR/lib/env.sh"
engine_select
if [ "$ENGINE" != "dtbo" ]; then
    engine_env > "$DATA/engine.env" 2>/dev/null || true
    if [ "$KERNEL_ENGINE" = "cvchg" ]; then
        if [ "$ENGINE_POLICY" = "coexist" ]; then
            log "引擎门禁：原因=$(engine_reason_cn)，策略=coexist，内核引擎=cvchg（${CVCHG_STATE}）；不启动 unthrottle/守护，由 cvchg 负责动态控制；分区静态规则按 coexist 处理"
        else
            log "引擎门禁：原因=$(engine_reason_cn)，策略=${ENGINE_POLICY}，内核引擎=cvchg（${CVCHG_STATE}）；不启动 unthrottle/守护，不写 dtbo，由 cvchg 负责动态控制"
        fi
    else
        log "引擎门禁：原因=$(engine_reason_cn)，策略=${ENGINE_POLICY}，内核引擎=cvchg 缺失（未检测到）；不启动 unthrottle/守护，跳过服务；请先安装 cvchg"
    fi
    # 默认 coexist（引擎 + dtbo）：分区优先，按配置写全量静态规则；引擎只做动态辅助。
    # 已写入则跳过；当前 boot 仍用旧 DT，需重启后内核才看到新值。失败只记日志，不阻塞引擎。
    if [ "$ENGINE_POLICY" = "coexist" ] && [ "$KERNEL_ENGINE" = "cvchg" ] && [ "$BL_STATE" = "unlocked" ] && [ "$JAILBREAK" = "0" ] && [ -x "$OBK" ] && [ -d "$PROF" ]; then
        # 分区优先（2027-01-02 master 定）：coexist 写**全量静态规则**（按配置：PD/QC 27W、UFCS/PPS、
        # soc_smooth，及用户开启的 rm_lcf/ddrc/batt_therm 等）；内核只做动态辅助（闭环、PI 温控、
        # 旁路、Mode A1、诊断），内核不稳定时静态功能仍在。
        if sh "$MODDIR/bin/protocol-detect.sh" 2>/dev/null | grep -q 'wired=1'; then
            if ! "$OBK" --profiles "$PROF" --root "$DATA" prof list 2>/dev/null | grep -q '已写入 dtbo'; then
                log "coexist：尝试写入全量静态规则（按当前配置）"
                if "$OBK" --profiles "$PROF" --root "$DATA" prof apply >>"$LOG" 2>&1; then
                    log "coexist：全量静态规则已写入；重启后生效（当前 boot 仍用旧 DT）；内核只辅助动态控制"
                else
                    log "coexist：静态规则写入失败（可能缺快照/节点不匹配）；可用 bin/coexist-apply.sh 手动处理"
                fi
            fi
        else
            log "coexist：协议识别未发现 WIRED_ICL/PD-QC，跳过静态项"
        fi
    fi
    # 纯引擎（kernel）且本模块此前写过 dtbo：引擎会读 DT 里的 UFCS/PPS 上限，静态规则可能变成它的 cap。
    # 自动把 dtbo 还原为原厂（当前 boot 仍用旧 DT，需重启才让内核看到原厂值）；失败则提示手动还原。
    if [ "$ENGINE_POLICY" = "kernel" ] && [ "$BL_STATE" = "unlocked" ] && [ "$JAILBREAK" = "0" ] && [ -x "$OBK" ]; then
        if "$OBK" --profiles "$PROF" --root "$DATA" prof list 2>/dev/null | grep -q '已写入 dtbo'; then
            log "引擎门禁：内核优先且 dtbo 仍为本模块修改版，尝试还原为原厂（当前 boot 仍用旧 DT，重启后生效）"
            if sh "$MODDIR/bin/dtbo-guard.sh" pre-revert >/dev/null 2>&1 && "$OBK" --profiles "$PROF" --root "$DATA" prof revert >>"$LOG" 2>&1; then
                log "引擎门禁：dtbo 还原已执行；请重启让内核读取原厂 DT"
            else
                log "引擎门禁：dtbo 还原失败或缺少备份；请手动从 WebUI/fastboot 还原后再让引擎接管"
            fi
        fi
    fi
    # 完整包内置 GPL 引擎：由本服务拉起（不再依赖独立 cvchg 模块）。
    _eng_dir="${ACE6_EMBEDDED_ENGINE_DIR:-$MODDIR/engine}"
    if [ -x "$_eng_dir/bin/cvchg" ] && [ -f "$_eng_dir/service.sh" ]; then
        log "引擎服务：启动内置 GPL 引擎（$_eng_dir，模式=${ENGINE_POLICY}）"
        export ACE6_CHARGEKIT_DIR="$MODDIR"
        export ACE6_EMBEDDED_ENGINE=1
        export ACE6_EMBEDDED_ENGINE_DIR="$_eng_dir"
        exec sh "$_eng_dir/service.sh"
    fi
    if [ "$KERNEL_ENGINE" = "cvchg" ]; then
        log "引擎门禁：检测到 cvchg 但内置引擎缺失（$_eng_dir）；请重新刷入完整包（引擎已并入完整包）"
    fi
    exit 0
fi
engine_env > "$DATA/engine.env" 2>/dev/null || true

chmod 0755 "$OBK" 2>/dev/null
O="$OBK --profiles $PROF --root $DATA"
[ -x "$OBK" ] || { log "obk 不可执行"; exit 1; }

# 开机刷新环境：刷了不同 kernel/dtbo 后不必重装模块；只更新 env.conf，不写分区。
if [ -f "$MODDIR/lib/env.sh" ]; then
    KERNEL_REL="$(uname -r 2>/dev/null)"
    KERNEL_ENV="$(kernel_env "$KERNEL_REL")"
    SLOT="$(getprop ro.boot.slot_suffix 2>/dev/null)"
    PART="/dev/block/bootdevice/by-name/dtbo${SLOT}"
    ENTRIES="$($OBK --profiles "$PROF" --root "$DATA" --dtbo "$PART" dtbo list 2>/dev/null | awk '/^条目 /{print $2; exit}')"
    if [ -n "$ENTRIES" ]; then
        DTBO_ENV="$(dtbo_env "$ENTRIES")"
        NEW_ENV="$(match_env "$KERNEL_ENV" "$DTBO_ENV")"
        case "$NEW_ENV" in
            stock|r2|uwu|mismatch)
                OLD_MODEL="$(sed -n 's/^MODEL=//p' "$MODDIR/env.conf" 2>/dev/null | head -n 1)"
                OLD_RULE="$(sed -n 's/^RULE=//p' "$MODDIR/env.conf" 2>/dev/null | head -n 1)"
                MODEL="$(getprop ro.product.vendor.name 2>/dev/null)"
                [ -n "$MODEL" ] || MODEL="$OLD_MODEL"
                RULE="${OLD_RULE:-PLQ110}"
                printf 'ENV=%s\nKERNEL=%s\nKERNEL_ENV=%s\nDTBO_ENV=%s\nDTBO_ENTRIES=%s\nMODEL=%s\nRULE=%s\n' \
                    "$NEW_ENV" "$KERNEL_REL" "$KERNEL_ENV" "$DTBO_ENV" "$ENTRIES" "$MODEL" "$RULE" \
                    > "$MODDIR/env.conf" 2>/dev/null
                log "环境刷新: ${NEW_ENV} 内核=${KERNEL_REL} dtbo=${ENTRIES} 段 规则=${RULE}"
                [ "$NEW_ENV" = "mismatch" ] && log "警告: 当前内核与 dtbo 不匹配；未修改 dtbo，请核对 boot 与 dtbo 版本"
                ;;
            *)
                log "无法识别当前内核/dtbo 环境（NEW_ENV=${NEW_ENV:-空}）；跳过模块服务，避免用过期环境检测继续操作"
                exit 0
                ;;
        esac
    else
        log "无法读取 dtbo 段数（${PART:-未知}），环境未刷新；跳过模块服务，不继续使用旧 env.conf"
        exit 0
    fi
fi

RULE="$(sed -n 's/^RULE=//p' "$MODDIR/env.conf" 2>/dev/null | head -n 1)"
if [ -n "$RULE" ] && [ "$RULE" != "PLQ110" ]; then
    log "检测到非 PLQ110 规则 (${RULE})，跳过模块服务"
    exit 0
fi
[ -n "$RULE" ] && O="$O --device $RULE"
ENV="$(sed -n 's/^ENV=//p' "$MODDIR/env.conf" 2>/dev/null | head -n 1)"
case "${ENV:-}" in
    stock|r2|uwu) ;;
    mismatch)
        log "内核与 dtbo 不匹配（ENV=mismatch）；跳过本模块全部充电/dtbo 干预，请先恢复匹配的 boot/dtbo"
        exit 0
        ;;
    *)
        log "环境未识别（ENV=${ENV:-空}）；跳过本模块服务，避免使用过期环境检测"
        exit 0
        ;;
esac
log "环境: ${ENV} 规则: ${RULE:-自动}"

get()   { $O cfg get "$1" 2>/dev/null; }
on()    { [ "$(get "$1")" = "1" ]; }
# 默认开启的开关：没有设置过也算开
defon() { v="$(get "$1")"; [ -z "$v" ] || [ "$v" = "1" ]; }

# 一次性迁移：上游 battery-kit 留下的 ddrc/lock_votes/chg_boost 不代表本模块默认
if [ ! -f "$DATA/.ace6_defaults_v1" ]; then
    if $O cfg set ddrc=0 lock_votes=0 chg_boost=0 rm_lcf=0 fake_temp=0 cv_daemon=0 \
               batt_therm=0 pdqc_27w=1 ufcs120_pps65=1 soc_smooth=1 \
               proto_pps=1 proto_ufcs=1 proto_svooc=1 >/dev/null 2>&1; then
        : > "$DATA/.ace6_defaults_v1"
        log "已迁移旧配置到 Ace6 默认值"
    else
        log "旧配置默认值迁移失败，保留原配置，下次开机重试"
    fi
fi

# --- 1. 深放计数刷新与协议认证 ---------------------------------------------
# 还原为原厂之后，这两项默认动作也一并停掉
if on reverted; then
    log "当前为原厂状态"
else
    if $O batt refresh >/dev/null 2>&1; then log "深放计数已刷新"
    else log "深放计数节点不可用"; fi

    # UFCS 协议认证数据，载荷缺失或开关关闭时跳过
    if defon auth_ufcs && [ -f "$PROF/auth_ufcs.bin" ]; then
        $O batt auth ufcs >/dev/null 2>&1 && log "ufcs 认证已下发" || log "ufcs 认证下发失败"
    fi
fi

# --- 2. 运行时开关 ---------------------------------------------------------
# 协议开机即为允许状态，只需要处理被关掉的
for p in pps ufcs svooc; do
    defon "proto_$p" && continue
    if $O batt proto "$p" off >/dev/null 2>&1; then log "协议 $p 已关闭"
    else log "协议 $p 关闭失败"; fi
done

if on lock_votes; then
    $O batt lockvotes on >/dev/null 2>&1 && log "系统充电限流已解除并锁定"
fi

if on fake_temp; then
    $O batt faketemp on >/dev/null 2>&1 && log "温度伪装已开启"
fi

# --- 3. dtbo 内容 ----------------------------------------------------------
LIST="$($O --json prof list 2>/dev/null)"
PEND="$(echo "$LIST" | grep -o '"pending":true' | wc -l | tr -d ' ')"
ACTIVE="$(echo "$LIST" | grep -o '"active":true' | wc -l | tr -d ' ')"
STATUS=""
if [ "${PEND:-0}" -gt 0 ]; then
    case "$LIST" in
        *'"stock":true'*)
            if [ -f "$DATA/dtbo.md5" ]; then
                STATUS="系统更新后 dtbo 已变回官方内容，请在 WebUI 点应用 | "
            else
                STATUS="功能尚未写入 dtbo，请在 WebUI 点应用 | "
            fi ;;
        *)  STATUS="有 ${PEND} 项改动未写入，请在 WebUI 点应用 | " ;;
    esac
fi

# --- 4. 生效判定 -----------------------------------------------------------
BATT="$($O --json batt status 2>/dev/null)"
num() { echo "$BATT" | sed -n "s/.*\"$1\": *\(-\{0,1\}[0-9]*\).*/\1/p" | head -n 1; }
UV="$(num vbat_uv)"; FCC="$(num fcc)"; CC="$(num cycle_count)"

if [ -n "$UV" ] && [ "$UV" -gt 0 ] 2>/dev/null; then
    if on reverted; then
        STATUS="已还原为原厂"
    elif echo "$LIST" | tr '{' '\n' | grep '"id":"ddrc"' | grep -q '"active":true'; then
        if [ "$UV" -le 2800 ]; then STATUS="${STATUS}降容策略已解除"
        else STATUS="${STATUS}未生效(截止 ${UV}mV)，断开充电器后重启"; fi
    else
        STATUS="${STATUS}官方参数"
    fi
    STATUS="$STATUS  截止=${UV}mV FCC=${FCC:-?}mAh 循环=${CC:-?} 生效段=${ACTIVE:-0}"
else
    STATUS="${STATUS}读不到电池节点，可能非该充电框架机型"
fi
log "$STATUS"

# --- 5. module.prop --------------------------------------------------------
# 管理器列表里那行描述是最常被看到的位置，顺带带上项目地址
[ -f "$MODDIR/module.prop.bak" ] && cp -f "$MODDIR/module.prop.bak" "$MODDIR/module.prop"
sed -i "s#^description=.*#description=${STATUS}  |  github.com/yjysy2004/Ace6-ChargeKit#" \
    "$MODDIR/module.prop"

# --- 6. 恒压守护 -----------------------------------------------------------
if on cv_daemon; then
    if $O daemon start >/dev/null 2>&1; then log "恒压涓流守护已启动"
    else log "恒压涓流守护启动失败"; fi
fi

# --- 7. unthrottle 运行时（NoMount 侧） ------------------------------------
# 不写 system/vendor；只通过 /proc/oplus-votable 剥离系统策略票。
if [ -f "$MODDIR/unthrottle/service.sh" ]; then
    log "启动 unthrottle 运行时投票剥离（看门狗）"
    exec sh "$MODDIR/unthrottle/watchdog.sh"
fi
