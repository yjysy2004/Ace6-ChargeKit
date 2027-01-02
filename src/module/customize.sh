#!/system/bin/sh
# ============================================================================
#  oplus battery kit - 安装流程
#
#  识别机型 -> 记录原厂值 -> 导出救砖备份 -> 选择功能 -> 应用
#  之后所有功能都可在 WebUI 里勾选并一键应用，无需再刷本包。
# ============================================================================

[ -f "$MODPATH/lib/ui.sh" ] || abort "! 缺少 lib/ui.sh"
. "$MODPATH/lib/ui.sh"
[ -f "$MODPATH/lib/env.sh" ] || abort "! 缺少 lib/env.sh"
. "$MODPATH/lib/env.sh"

OBK="$MODPATH/bin/obk"
PROF="$MODPATH/profiles"
DATA=/data/obk
STOCK_IMG=/sdcard/dtbo_stock.img

chmod 0755 "$OBK" 2>/dev/null
[ -x "$OBK" ] || abort "! bin/obk 不可执行"

O="$OBK --profiles $PROF --root $DATA"
mkdir -p "$DATA"

# 执行 obk 并把输出逐行显示出来，返回它的退出码
show() {
    "$@" > "$DATA/last.out" 2>&1
    SHOW_RC=$?
    while IFS= read -r l; do ui_print "  $l"; done < "$DATA/last.out"
    return $SHOW_RC
}
# 从 JSON 里取某个功能段的布尔字段
sec_flag() { $O --json prof list 2>/dev/null | tr '{' '\n' | sed -n "s/.*\"id\":\"$1\".*\"$2\":\([a-z]*\).*/\1/p"; }
json_flag() { echo "$1" | sed -n "s/.*\"$2\": *\"\{0,1\}\([a-z]*\).*/\1/p" | head -n 1; }

# 升级保留运行时数据：只复制旧模块的 unthrottle 配置、voter 所有权状态与旧 .forced，
# 不改 dtbo。dtbo 引擎与内核引擎两条安装路径都执行，覆盖升级不丢用户设置。
# v1.1.24 旧默认一次性迁移：仅当标记 $DATA/.ace6_ut_defaults_v1 不存在时执行一次。
# 标记存在后不再执行；用户之后主动设成 1/0/1 不会被重置。
# 迁移失败不写标记（下次安装重试）；配置不是旧默认时也写标记（表示已处理）。
migrate_legacy_defaults_once() {
    _mk_marker="$DATA/.ace6_ut_defaults_v1"
    _mk_cfg="$MODPATH/unthrottle/config.conf"
    [ -f "$_mk_marker" ] && return 0
    if [ -f "$_mk_cfg" ] && \
       grep -qx 'SCREEN_RELAX=1' "$_mk_cfg" 2>/dev/null && \
       grep -qx 'THERMAL_RELAX=0' "$_mk_cfg" 2>/dev/null && \
       grep -qx 'STOP_HORAE=1' "$_mk_cfg" 2>/dev/null; then
        if sh "$MODPATH/unthrottle/ui-config.sh" set SCREEN_RELAX 0 THERMAL_RELAX 0 STOP_HORAE 0 >/dev/null 2>&1; then
            ui_print "  已按 v1.1.24 新默认关闭开屏/温控解限（旧默认配置迁移；其他自定义值保留）"
        else
            ui_print "  警告：旧默认配置迁移失败，请安装后在 WebUI 关闭开屏/温控解限"
            return 0
        fi
    fi
    if ! : > "$_mk_marker" 2>/dev/null; then
        ui_print "  警告：旧默认迁移标记写入失败；下次安装会重新确认（配置不会重复重置）"
    fi
    return 0
}

preserve_runtime_data() {
    # ------------------------------------------------- 升级保留运行时数据 ----
    # 只复制旧模块的 unthrottle 配置/所有权状态/旧 .forced，不改 dtbo；用户配置另存 /data/obk 备份。
    # 升级来源：优先当前同 ID 模块（cvchg），否则旧完整版 ace6_charge_kit
    if [ -d /data/adb/modules/cvchg ]; then OLD_MODULE=/data/adb/modules/cvchg; else OLD_MODULE=/data/adb/modules/ace6_charge_kit; fi
    LEGACY_MOD=/data/adb/modules/ace6_charge_kit
    RUNTIME_BACKUP="$DATA/unthrottle-config.conf"
    # 保留安装包内置安全默认，配置损坏/迁移失败时回退
    cp -f "$MODPATH/unthrottle/config.conf" "$MODPATH/unthrottle/config.conf.default" 2>/dev/null || true
    if [ "$OLD_MODULE" != "$MODPATH" ]; then
        if [ -f "$OLD_MODULE/unthrottle/config.conf" ]; then
            cp -f "$OLD_MODULE/unthrottle/config.conf" "$MODPATH/unthrottle/config.conf" 2>/dev/null && ui_print "  已保留旧版 unthrottle 配置"
        elif [ -f "$RUNTIME_BACKUP" ]; then
            cp -f "$RUNTIME_BACKUP" "$MODPATH/unthrottle/config.conf" 2>/dev/null && ui_print "  已从 /data/obk 备份恢复 unthrottle 配置"
        fi
        if [ -d "$OLD_MODULE/unthrottle/state" ]; then
            mkdir -p "$MODPATH/unthrottle/state" 2>/dev/null
            if cp -a "$OLD_MODULE/unthrottle/state/." "$MODPATH/unthrottle/state/" 2>/dev/null; then
                rm -rf "$MODPATH/unthrottle/state/runtime.lock" 2>/dev/null
                ui_print "  已保留旧版 voter 所有权状态（启动时校验）"
            else
                ui_print "  警告：旧版 voter 状态保留失败，请检查旧模块/存储空间"
            fi
        fi
        if [ -f "$OLD_MODULE/unthrottle/.forced" ]; then
            if cp -f "$OLD_MODULE/unthrottle/.forced" "$MODPATH/unthrottle/.forced" 2>/dev/null; then
                ui_print "  已保留旧版 .forced（仅归档，不清系统 force）"
            else
                ui_print "  警告：旧版 .forced 保留失败，请检查旧模块/存储空间"
            fi
        fi
    fi
    # 内置 GPL 引擎数据（完整包 engine/；兼容从独立 cvchg 模块迁移）
    ENG_OLD=""
    if [ -f "$OLD_MODULE/engine/cvchg.conf" ]; then ENG_OLD="$OLD_MODULE/engine"
    elif [ -f "$LEGACY_MOD/engine/cvchg.conf" ]; then ENG_OLD="$LEGACY_MOD/engine"
    elif [ -f /data/adb/modules/cvchg/cvchg.conf ]; then ENG_OLD=/data/adb/modules/cvchg; fi
    if [ -n "$ENG_OLD" ] && [ "$ENG_OLD" != "$MODPATH/engine" ]; then
        mkdir -p "$MODPATH/engine/logs" 2>/dev/null
        if [ -f "$ENG_OLD/cvchg.conf" ]; then
            cp -f "$ENG_OLD/cvchg.conf" "$MODPATH/engine/cvchg.conf" 2>/dev/null && ui_print "  已保留引擎配置: cvchg.conf"
        fi
        if [ -f "$ENG_OLD/pdqc_27w" ]; then
            cp -f "$ENG_OLD/pdqc_27w" "$MODPATH/engine/pdqc_27w" 2>/dev/null && ui_print "  已保留引擎 pdqc_27w 标记"
        fi
        if [ -f "$ENG_OLD/devicepolicy.orig.xml" ]; then
            cp -f "$ENG_OLD/devicepolicy.orig.xml" "$MODPATH/engine/devicepolicy.orig.xml" 2>/dev/null || true
        fi
        if [ -d "$ENG_OLD/logs" ]; then
            if cp -a "$ENG_OLD/logs/." "$MODPATH/engine/logs/" 2>/dev/null; then
                ui_print "  已保留引擎历史日志与充电记录: engine/logs/"
                rm -rf "$MODPATH/engine/logs/.cvchg.lock" \
                       "$MODPATH/engine/logs/.service.lock" \
                       "$MODPATH/engine/logs/.conf.lock" \
                       "$MODPATH/engine/logs/.uv.lock" \
                       "$MODPATH/engine/logs/.fcc.lock" \
                       "$MODPATH/engine/logs"/.*.lock.stale.* 2>/dev/null
                rm -f "$MODPATH/engine/logs/.ht_hold" \
                      "$MODPATH/engine/logs/.thermal" \
                      "$MODPATH/engine/logs/.state" \
                      "$MODPATH/engine/logs/.shell_inject" \
                      "$MODPATH/engine/logs/.wait.pid" \
                      "$MODPATH/engine/logs/.shell_back_tz" \
                      "$MODPATH/engine/logs/.device_model" \
                      "$MODPATH/engine/logs/.soc_vendor" \
                      "$MODPATH/engine/logs/.batt_num" 2>/dev/null
            else
                ui_print "  警告：引擎日志保留失败"
            fi
        fi
    fi

    # v1.1.24 默认关闭开屏/温控解限：一次性迁移（标记存在后不再重跑，见函数说明）
    migrate_legacy_defaults_once
    # 配置版本迁移（schema 2）：校验、损坏回退安全默认、标记幂等；记录迁移结果
    CFG_VER_FILE="$DATA/unthrottle-config.version"
    CFG_VER_WANT=2
    CFG_VER_CUR=$(cat "$CFG_VER_FILE" 2>/dev/null || echo 0)
    CFG_SAFE="$MODPATH/unthrottle/config.conf.default"
    CFG_MIG_LOG="$DATA/config-migration.log"
    if ! sh "$MODPATH/unthrottle/ui-config.sh" validate >/dev/null 2>&1; then
        cp -f "$MODPATH/unthrottle/config.conf" "$DATA/unthrottle-config.invalid-$(date +%Y%m%d-%H%M%S).conf" 2>/dev/null || true
        if [ -f "$CFG_SAFE" ]; then
            cp -f "$CFG_SAFE" "$MODPATH/unthrottle/config.conf" 2>/dev/null
            ui_print "  配置校验失败：已回退安全默认，旧配置另存 /data/obk"
            echo "$(date '+%Y-%m-%d %H:%M:%S') schema=$CFG_VER_WANT from=$CFG_VER_CUR invalid config -> safe default" >> "$CFG_MIG_LOG" 2>/dev/null
        else
            ui_print "  警告：配置校验失败且无安全默认；请安装后检查 unthrottle/config.conf"
            echo "$(date '+%Y-%m-%d %H:%M:%S') schema=$CFG_VER_WANT from=$CFG_VER_CUR invalid config, no default" >> "$CFG_MIG_LOG" 2>/dev/null
        fi
    fi
    if [ "$CFG_VER_CUR" != "$CFG_VER_WANT" ]; then
        if printf '%s\n' "$CFG_VER_WANT" > "$CFG_VER_FILE" 2>/dev/null; then
            ui_print "  配置迁移完成（schema $CFG_VER_CUR -> $CFG_VER_WANT；保留用户设置）"
            echo "$(date '+%Y-%m-%d %H:%M:%S') schema $CFG_VER_CUR -> $CFG_VER_WANT ok" >> "$CFG_MIG_LOG" 2>/dev/null
        else
            ui_print "  警告：配置版本标记写入失败；下次安装会重试，配置保持已校验状态"
            echo "$(date '+%Y-%m-%d %H:%M:%S') schema $CFG_VER_CUR -> $CFG_VER_WANT marker write failed" >> "$CFG_MIG_LOG" 2>/dev/null
        fi
    fi
    if ! cp -f "$MODPATH/unthrottle/config.conf" "$RUNTIME_BACKUP" 2>/dev/null; then
        ui_print "  警告：unthrottle 配置备份到 /data/obk 失败"
    fi
}

# 安装收尾：权限、module.prop 备份与 installed 标记（开机脚本据此确认安装流程走完）。
finish_install() {
    rm -f "$DATA/last.out" "$DATA/apply.out"
    cp -f "$MODPATH/module.prop" "$MODPATH/module.prop.bak" 2>/dev/null
    set_perm_recursive "$MODPATH" 0 0 0755 0644
    set_perm "$OBK" 0 0 0755
    for f in customize.sh service.sh post-fs-data.sh uninstall.sh \
             bin/cvchg bin/engine-status.sh bin/engine-policy.sh bin/coexist-apply.sh \
             bin/protocol-detect.sh bin/dtbo-guard.sh \
             unthrottle/service.sh unthrottle/watchdog.sh unthrottle/action.sh \
             unthrottle/uninstall.sh unthrottle/ui-config.sh \
             engine/service.sh engine/post-fs-data.sh engine/uninstall.sh \
             engine/bin/cvchg engine/bin/pdqc-watch.sh engine/bin/webui.sh; do
        [ -f "$MODPATH/$f" ] && set_perm "$MODPATH/$f" 0 0 0755
    done
    # 旧完整版模块 ID 为 ace6_charge_kit；新统一模块 ID 为 cvchg。安装成功后标记旧模块下次启动移除，避免两套服务。
    if [ -d /data/adb/modules/ace6_charge_kit ] && [ "/data/adb/modules/ace6_charge_kit" != "$MODPATH" ]; then
        : > /data/adb/modules/ace6_charge_kit/remove 2>/dev/null || true
        : > /data/adb/modules/ace6_charge_kit/disable 2>/dev/null || true
        ui_print "  已标记旧模块 ace6_charge_kit 在下次启动移除（配置/数据已迁移到 cvchg）"
    fi
    : > "$MODPATH/installed"      # 开机脚本据此确认安装流程走完了
}

# ------------------------------------------------------------- 机型 -----
MODEL="$(getprop ro.product.vendor.name)"
[ -n "$MODEL" ] || MODEL="$(getprop ro.product.name)"
[ -n "$MODEL" ] || MODEL="$(getprop ro.product.device)"
[ -n "$MODEL" ] || MODEL="$(getprop ro.product.vendor.device)"
SLOT="$(getprop ro.boot.slot_suffix)"
PART="/dev/block/bootdevice/by-name/dtbo${SLOT}"

# 内核类型 + dtbo 段数决定环境；只读，不写分区。
KERNEL_REL="$(uname -r 2>/dev/null)"
KERNEL_ENV="$(kernel_env "$KERNEL_REL")"
ENTRIES=""
if [ -e "$PART" ]; then
    ENTRIES="$($OBK --profiles "$PROF" --root "$DATA" --dtbo "$PART" dtbo list 2>/dev/null | awk '/^条目 /{print $2; exit}')"
fi
DTBO_ENV="$(dtbo_env "$ENTRIES")"

RULE="$(rule_for_model "$MODEL" "$PROF/devices.map")"
[ -n "$RULE" ] || abort_clean "不支持的机型 ${MODEL:-未知}；本模块仅支持一加 Ace 6 (PLQ110)。"
[ -f "$PROF/$RULE.rule" ] || abort_clean "缺少规则文件 $RULE.rule"

# ------------------------------------------------------ 引擎门禁 --------
# 只读检测：越狱临时 root / BL 状态 / cvchg；非 dtbo 引擎绝不写 dtbo。
engine_select
engine_env > "$DATA/engine.env" 2>/dev/null || true

if [ "$ENGINE" != "dtbo" ]; then
    # 非 dtbo 引擎：跳过 dtbo 环境校验、安装方式问答与 dtbo 写入；
    # 仍完成模块安装与升级数据保留（便于后续更新/管理）。
    ui_nl
    ui_print "  Ace6 充电模块 · 内核引擎模式"
    ui_kv "机型"     "${MODEL:-未知}"
    ui_kv "内核"     "${KERNEL_REL:-未知} (${KERNEL_ENV:-unknown})"
    ui_kv "引擎"     "${ENGINE}  ·  ${ENGINE_REASON}（$(engine_reason_cn)）"
    ui_kv "BL 状态"  "${BL_STATE}  ·  vb=${VB_STATE}  ·  flash.locked=${FLASH_LOCKED}"
    ui_kv "cvchg"    "${CVCHG_STATE}"
    ui_nl
    case "$ENGINE_REASON" in
        jailbreak)     ui_print "  原因：越狱临时 root（LKM late-load）下写 dtbo 不安全。" ;;
        bl-locked)     ui_print "  原因：Bootloader 显示已锁定，禁止写 dtbo。" ;;
        bl-unknown)    ui_print "  原因：Bootloader 状态未知（cmdline 冲突/异常，或读不到）；按保守策略禁止写 dtbo。" ;;
        cvchg-present) ui_print "  原因：检测到 cvchg 内核引擎（${CVCHG_STATE}）；按 ${ENGINE_POLICY} 模式处理。" ;;
        *)             ui_print "  原因：${ENGINE_REASON:-未知}。" ;;
    esac
    if [ "$KERNEL_ENGINE" = "cvchg" ]; then
        ui_print "  内核引擎：cvchg 已就绪（${CVCHG_STATE}），动态控制交给它。"
    else
        ui_print "  内核引擎：缺少 cvchg（未检测到安装或运行）。"
        ui_print "  请先安装 cvchg 内核引擎；本模块仍会完成安装。"
    fi
    if [ "$ENGINE_POLICY" = "coexist" ]; then
        ui_print "  coexist：安装时不写 dtbo；开机服务会按配置写入全量静态规则（重启生效），"
        ui_print "  内核只做动态辅助；不会启动 unthrottle 投票剥离。"
    else
        ui_print "  ${ENGINE_POLICY}：不写 dtbo，也不启动 unthrottle 投票剥离。"
    fi
    ui_print "  安装方式选择（推荐/逐项/仅安装）已跳过。"
    ui_print "  引擎状态已写入 $DATA/engine.env"
    ui_nl
    preserve_runtime_data
    finish_install
    ui_br
    if [ "$ENGINE_POLICY" = "coexist" ]; then
        ui_print "  安装完成（coexist：安装时 dtbo 未改动；重启后开机服务写入静态规则）"
    else
        ui_print "  安装完成（${ENGINE_POLICY} 模式；dtbo 未改动）"
    fi
    ui_br
    ui_nl
    exit 0
fi

# ------------------------------------------------------ dtbo 引擎路径 ----
ENV="edition"
if [ "$RULE" = "PLQ110" ]; then
    ENV="$(match_env "$KERNEL_ENV" "$DTBO_ENV")"
    case "$ENV" in
        stock|r2|uwu) ;;
        mismatch) abort_clean "内核 (${KERNEL_REL}) 与 dtbo (${ENTRIES} 条目) 不匹配；请确认 boot 与 dtbo 属于同一版本，拒绝写入。" ;;
        *) abort_clean "无法识别当前环境：内核 ${KERNEL_REL:-未知}，dtbo ${ENTRIES:-未知} 条目。" ;;
    esac
fi

[ -e "$PART" ] || abort_clean "找不到 dtbo 分区"
[ -n "$ENTRIES" ] || abort_clean "读不到 dtbo 段数，拒绝继续"

# 把选中的环境与规则固化，供服务脚本和排障读取。
printf 'ENV=%s\nKERNEL=%s\nKERNEL_ENV=%s\nDTBO_ENV=%s\nDTBO_ENTRIES=%s\nMODEL=%s\nRULE=%s\n' \
    "$ENV" "$KERNEL_REL" "$KERNEL_ENV" "$DTBO_ENV" "$ENTRIES" "$MODEL" "$RULE" \
    > "$MODPATH/env.conf" 2>/dev/null

O="$OBK --profiles $PROF --root $DATA --device $RULE"


# 覆盖升级保留运行时数据（只复制 unthrottle 配置/状态与旧 .forced，不碰 dtbo）
preserve_runtime_data

ui_nl
ui_print "  Ace6 充电模块"
ui_print "  https://github.com/yjysy2004/Ace6-ChargeKit"
ui_nl
ui_print "  改版声明：这是 oplus-battery-kit 与 oplus-charge-unthrottle 的 PLQ110 改版/二次适配，不是原创项目。"
ui_print "  参考 aapplle/op13-cvchg（GPL-2.0-only；仅外部内核引擎/参考数据，未并入代码）。"
ui_print "  核心 dtbo/WebUI/obk 与 runtime 机制归各上游作者，未获上游背书。"
ui_print "  若你是付费获得的，说明被转卖了，请去上面的地址自行获取。"
ui_nl
ui_kv "机型"     "${MODEL:-未知}"
ui_kv "内核"     "${KERNEL_REL:-未知} (${KERNEL_ENV})"
ui_kv "环境"     "${ENV}  ·  dtbo ${DTBO_ENV} (${ENTRIES} 条目)"
ui_kv "规则"     "${RULE:-无}"
ui_kv "系统"     "$(getprop ro.build.version.release)  $(getprop ro.build.display.id)"
ui_kv "分区"     "$PART"
ui_br

# --------------------------------------------------------- 状态探测 -----
show $O avb detect
DET_RC=$?
ui_br
[ "$DET_RC" -eq 11 ] && abort_clean "AVB 状态不满足安装条件，详见上方说明"

DET="$($O --json avb detect 2>/dev/null)"
DIRTY="$(json_flag "$DET" snapshot_dirty)"
if [ "$(json_flag "$DET" bl_locked)" = "true" ]; then
    ack "引导参数显示已锁定。隐藏 root 的工具会伪造这一项；若确实没有解锁，写坏后将无法用 fastboot 恢复。确认已解锁再继续。"
fi

ui_print "  正在校验 DTBO 容器..."
show $O dtbo selftest || abort_clean "DTBO 容器空转往返未通过，拒绝继续"
ui_br

# --------------------------------------------------------- 告知 ---------
ui_nl
ui_print "  本合并包默认只写入 PD/QC 27W 规则；"
ui_print "  LCF 移除、深放解除等选项默认关闭，可在 WebUI 中按需启用。"
ui_nl
ui_br
ui_print "  免责声明"
ui_nl
ui_print "  本模块修改电池管理与充电控制行为，与设备制造商无任何关联，"
ui_print "  未获得其认可或授权。按现状提供，不附带任何担保。"
ui_nl
ui_print "  可能导致:"
ui_print "    电池加速衰减、鼓包、损坏乃至起火"
ui_print "    充电控制异常、过充或过热"
ui_print "    设备无法开机、数据丢失、硬件永久损坏"
ui_print "    制造商保修失效"
ui_nl
ui_print "  在法律允许的最大范围内，作者不对由此产生的任何直接或间接"
ui_print "  损害承担责任。是否使用由你自行决定并承担全部后果。"
ui_nl
ui_print "  完整条款见项目仓库 README 的免责声明一节。"
ack "已阅读并接受上述条款，继续安装？"

# --------------------------------------------------------- 原厂基线 -----
ui_print "  正在记录原厂值..."
BASE_RC=1
if [ "$DIRTY" = "true" ] && [ -f "$STOCK_IMG" ]; then
    ui_print "  使用 $STOCK_IMG 作为原厂基线"
    show $O snap create --stock "$STOCK_IMG"
    BASE_RC=$?
fi
if [ "$BASE_RC" -ne 0 ]; then
    show $O snap create
    BASE_RC=$?
fi
if [ "$BASE_RC" -eq 22 ]; then
    ui_nl
    ui_print "  当前 dtbo 已被改动过，也没有找到可信的原厂备份。"
    ui_print "  可以退出后把官方包里对应版本的 dtbo 改名为 dtbo_stock.img，"
    ui_print "  放到内置存储根目录再重刷。"
    ack "也可以直接继续：以当前内容为基线，以后「还原」只能回到现在的状态，不等于出厂。"
    show $O snap create --allow-dirty
    BASE_RC=$?
fi
[ "$BASE_RC" -eq 0 ] || abort_clean "记录原厂值失败"
ui_br

# ------------------------------------------------- 救砖备份（强制）-----
ui_print "  正在准备救砖备份..."
BK="$($O --quiet backup 2>/dev/null)"
if [ -n "$BK" ] && [ -f "$BK" ]; then
    ui_kv "备份"  "$BK"
    ui_kv "MD5"   "$(cat "$BK.md5" 2>/dev/null || md5sum "$BK" | awk '{print $1}')"
    # v1.1.26：为备份镜像/restore.conf/snapshot 生成 SHA256 清单，供还原前校验
    BH=$(sha256sum "$BK" 2>/dev/null | awk '{print $1}')
    if [ -n "$BH" ]; then
        { printf '%s  %s\n' "$BH" "$BK"; [ -f "$DATA/restore.conf" ] && printf '%s  %s\n' "$(sha256sum "$DATA/restore.conf" 2>/dev/null | awk '{print $1}')" "$DATA/restore.conf"; for s in "$DATA/stock/"*.snap; do [ -f "$s" ] && printf '%s  %s\n' "$(sha256sum "$s" 2>/dev/null | awk '{print $1}')" "$s"; done; } > "$DATA/backup.sha256" 2>/dev/null || true
        ui_kv "SHA256" "$BH"
    else
        ui_print "  警告：备份镜像 SHA256 计算失败；还原前将无法做 SHA256 校验"
    fi
    ui_nl
    ui_print "  这份备份在手机内部，真变砖时取不出来。"
    ack "请先把 ${BK%/*} 整个拷到电脑，然后继续。"
elif $O snap info 2>/dev/null | grep -q dirty; then
    ack "没有原厂内容可以备份。请自行准备好官方 dtbo 再继续。"
else
    abort_clean "导出救砖备份失败，请确认内置存储剩余空间充足"
fi

# ------------------------------------------------- 从旧版本升级 -----
show $O cfg migrate

# 一次性把旧 battery-kit 配置迁到 Ace6 的保守默认；只做一次，之后尊重用户选择
if [ ! -f "$DATA/.ace6_defaults_v1" ]; then
    $O cfg set ddrc=0 lock_votes=0 chg_boost=0 rm_lcf=0 fake_temp=0 cv_daemon=0 \
               batt_therm=0 pdqc_27w=1 ufcs120_pps65=1 soc_smooth=1 \
               proto_pps=1 proto_ufcs=1 proto_svooc=1 >/dev/null 2>&1
    : > "$DATA/.ace6_defaults_v1"
fi

# --------------------------------------------------------- 选择 ---------
ask3 "选择安装方式" \
    "推荐配置（两次按键完成）" \
    "逐项选择（按功能逐个确认）" \
    "仅安装，不改动 dtbo"

apply_needed=0
case "$CHOICE" in
up)
    $O cfg set ddrc=0 soc_smooth=1 chg_boost=0 batt_therm=0 \
               pdqc=0 soc_battery=0 dsi_timing=0 \
               proto_pps=1 proto_ufcs=1 proto_svooc=1 lock_votes=0 \
               fake_temp=0 cv_daemon=0 rm_lcf=0 pdqc_27w=1 ufcs120_pps65=1 >/dev/null
    ui_nl
    ui_print "  推荐配置将启用:"
    ui_print "    PD/QC 27W"
    ui_print "    UFCS 120W 与 PPS 10.95A"
    ui_print "    显示真实电量"
    ui_print "  保持原厂: LCF、深放降容、温控、FCC"
    ui_print "  不启用: 温度墙、温度伪装、恒压守护、系统限流锁定；不改 HMBIRD 调度版本标记"
    ui_nl
    if ask2 "是否同时抬高温度墙？" "抬高到 48/53 摄氏度" "保持原厂"; then
        $O cfg set batt_therm=1 fake_temp=1 >/dev/null
        ui_print "  已同时开启温度伪装（53 度档依赖它）"
    fi
    apply_needed=1
    ;;
down)
    # 取全部非强制、且本机有对应节点的 dtbo 段
    IDS="$($O --json prof list 2>/dev/null | tr '{' '\n' \
           | grep '"runtime":false' | grep '"supported":true' | grep -v '"force":true' \
           | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')"
    TOTAL="$(echo "$IDS" | grep -c .)"
    [ "$TOTAL" -gt 0 ] || ui_print "  读不到功能列表，dtbo 保持原样。"
    IDX=0
    PICKED=0
    for id in $IDS; do
        IDX=$((IDX + 1))
        T="$($O prof show "$id" 2>/dev/null)"
        TITLE="$(echo "$T" | sed -n 's/^标题  *//p')"
        WARNTXT="$(echo "$T" | sed -n 's/^警告  *//p')"
        DEF="$(echo "$T" | sed -n 's/^当前开关  *//p')"
        ui_nl
        ui_print "  [$IDX/$TOTAL] $TITLE"
        [ -n "$WARNTXT" ] && ui_print "        $WARNTXT"
        if ask2 "是否启用？（当前设定 $DEF）" "启用" "不启用"; then
            $O cfg set "$id=1" >/dev/null
            PICKED=$((PICKED + 1))
        else
            $O cfg set "$id=0" >/dev/null
        fi
    done
    if [ "$TOTAL" -gt 0 ]; then
        apply_needed=1
        if [ "$PICKED" -eq 0 ]; then
            ui_nl
            ui_print "  没有启用可选功能，将只写入默认的 PD/QC 27W 规则。"
            ui_print "  想完全不改动 dtbo，请重刷并选择「仅安装」。"
        fi
    fi
    ;;
*)
    ui_nl
    ui_print "  已安装 obk 与 WebUI，dtbo 未改动。"
    ui_print "  重启后在 WebUI 里勾选功能并一键应用。"
    ;;
esac

# --------------------------------------------------------- 应用 ---------
if [ "$apply_needed" -eq 1 ]; then
    # 先看分区实际内容与配置是否已经一致；一致就不再写 dtbo（更新模块时不重复刷分区）
    LIST_JSON="$($O --json prof list 2>/dev/null)"
    PENDING_N="$(printf '%s' "$LIST_JSON" | grep -o '"pending":true' | wc -l | tr -d ' ')"
    if printf '%s' "$LIST_JSON" | grep -q '"sections":' && [ "${PENDING_N:-0}" -eq 0 ]; then
        ui_nl
        ui_print "  dtbo 已是当前配置对应的内容，跳过写入（不重复刷分区）"
        apply_needed=0
    else
        ui_nl
        ui_print "  正在应用，请勿关机..."
        if ! show $O prof apply; then
            ui_nl
            ui_print "  应用未成功，dtbo 保持原样。"
            ui_print "  可在 WebUI 里关掉上面提示的功能后重试。"
            apply_needed=0
        elif [ -f "$MODPATH/bin/dtbo-guard.sh" ]; then
            if sh "$MODPATH/bin/dtbo-guard.sh" refresh >/dev/null 2>&1; then
                ui_print "  已刷新 DTBO 备份 SHA256 清单"
            else
                ui_print "  警告：DTBO 备份 SHA256 清单刷新失败；还原前会再次校验备份"
            fi
        fi
    fi
fi

# --------------------------------------------------------- 收尾 ---------
finish_install

ui_br
ui_print "  安装完成"
ui_nl
if [ "$apply_needed" -eq 1 ]; then
    ui_print "  重启前请拔掉充电器，"
    ui_print "  深放计数刷新只在未充电时有意义。"
    ui_nl
    if [ "$(sec_flag ddrc active)" = "true" ]; then
        ui_print "  重启后自检:"
        ui_print "    cat /sys/class/oplus_chg/battery/vbat_uv"
        ui_print "  读数不高于 2800 表示降容策略已解除"
        ui_nl
    fi
fi
ui_print "  项目地址 https://github.com/yjysy2004/Ace6-ChargeKit"
ui_print "  本模块免费使用，问题反馈与更新请以该地址为准。"
ui_br
ui_nl
