#!/system/bin/sh
# Ace6 ChargeKit: read-only environment detection.
# No device writes. Used by customize.sh and tests.

kernel_env() {
    k="${1:-$(uname -r 2>/dev/null)}"
    h="${2:-}"
    case "$k" in
        *uwu*) echo uwu; return ;;
        *ace6-r2*) echo r2; return ;;
    esac
    # R2 v1.0.2 keeps the stock-like UTS string; /proc/ace6_health is R2-only.
    if [ -z "$h" ]; then
        if [ -e /proc/ace6_health ]; then
            h=1
        elif grep -qw bbr3 /proc/sys/net/ipv4/tcp_available_congestion_control 2>/dev/null || grep -qw cifs /proc/filesystems 2>/dev/null; then
            h=1
        else
            h=0
        fi
    fi
    if [ "$h" = "1" ]; then echo r2; return; fi
    case "$k" in
        *android*) echo stock ;;
        *) echo unknown ;;
    esac
}

dtbo_env() {
    case "${1:-}" in
        10) echo stock ;;
        12) echo uwu ;;
        *) echo unknown ;;
    esac
}

match_env() {
    case "${1:-unknown}:${2:-unknown}" in
        stock:stock) echo stock ;;
        r2:stock) echo r2 ;;
        uwu:uwu) echo uwu ;;
        *) echo mismatch ;;
    esac
}

# 机型代号 -> 规则名；只接受 devices.map 里映射到 PLQ110 的机型。
rule_for_model() {
    model="${1:-}"
    map="${2:-}"
    [ -n "$model" ] && [ -f "$map" ] || { echo ""; return 0; }
    rule="$(awk -F= -v m="$model" '$1 == m { print $2; exit }' "$map" 2>/dev/null)"
    if [ -z "$rule" ]; then
        case "$model" in
            OP6113L1*|PLQ110*|ktm*|ossi*) rule=PLQ110 ;;
        esac
    fi
    echo "$rule"
}

# KSU 系越狱模式（LKM late-load / 临时 root）：KernelSU-Next 会设置 KSU_LATE_LOAD=1。
jailbreak_mode() {
    [ "${KSU_LATE_LOAD:-}" = "1" ] && return 0
    case "${KSU_RUNTIME_MODE:-}" in
        late-load|late_load|jailbreak) return 0 ;;
    esac
    return 1
}

# ---------- 双引擎与环境门禁（v1.3.0 草案） ----------
# 全部只读：只读 getprop / /proc/cmdline / 目录是否存在，不写任何文件。
# 约定：环境变量只用于覆盖数据源（测试/排障），默认值就是生产路径。
#   ACE6_CMDLINE_FILE  覆盖 /proc/cmdline（测试用）
#   ACE6_GETPROP       覆盖 getprop 可执行文件（默认 getprop）
#   ACE6_CVCHG_MODULE_DIR 覆盖 /data/adb/modules/cvchg
#   ACE6_CVCHG_SYSFS   覆盖 /sys/module/cvchg

# 统一归一化：去空白、转小写（属性/命令行值只含 ASCII 时安全）
_ck_norm() {
    printf '%s' "${1:-}" | tr -d '[:space:]' | tr 'A-Z' 'a-z'
}

# 读 getprop 的单个属性；读不到输出空（不报错）
_ck_prop() {
    _ck_pg="${ACE6_GETPROP:-getprop}"
    _ck_norm "$("$_ck_pg" "$1" 2>/dev/null)"
}

# 从 cmdline 文件取单个 key=value 的值；支持空白/换行分隔与两端引号
_ck_cmdline_get() {
    _ck_key="$1"
    _ck_file="$2"
    [ -n "$_ck_file" ] && [ -r "$_ck_file" ] || return 0
    _ck_line=$(tr '\n' ' ' < "$_ck_file" 2>/dev/null)
    for _ck_tok in $_ck_line; do
        case "$_ck_tok" in
            "$_ck_key"=*)
                _ck_val=${_ck_tok#*=}
                case "$_ck_val" in
                    \"*\") _ck_val=${_ck_val#\"}; _ck_val=${_ck_val%\"} ;;
                    \'*\') _ck_val=${_ck_val#\'}; _ck_val=${_ck_val%\'} ;;
                esac
                printf '%s\n' "$_ck_val"
                return 0
                ;;
        esac
    done
    return 0
}

# 只读检测 Bootloader 状态，设置 BL_STATE / VB_STATE / FLASH_LOCKED /
# PROPS_SPOOFED / BL_SOURCE。
#
# 权威顺序（v1.3.0 修正）：/proc/cmdline 的 verifiedbootstate
# （oplusboot.verifiedbootstate 优先于 androidboot.verifiedbootstate）
# 高于 getprop 属性。oh_my_keymint 等模块会把 ro.boot.verifiedbootstate /
# ro.boot.flash.locked resetprop 成 green/1，但 cmdline 不能这样伪装，
# 所以 cmdline 明确给出状态时以 cmdline 为准；只有 cmdline 完全没有
# verifiedbootstate 时才回退到属性逻辑。
#
# 判定：
#   - cmdline vb=green → locked；cmdline 无 vb 时 flash.locked=1 或
#     vbmeta.device_state=locked → locked。
#   - cmdline vb=orange 且 cmdline 没有 flash.locked=1 / vbmeta=locked →
#     unlocked（即使属性显示 green/1；PROPS_SPOOFED=1）。
#   - cmdline vb=orange 与 cmdline 的 flash.locked=1 / vbmeta=locked 冲突 →
#     unknown；cmdline vb 为 yellow/red/其他，或 oplusboot 与 androidboot
#     不一致 → unknown。
#   - cmdline 无 vb：回退属性逻辑（locked 证据优先；属性 orange 或
#     flash.locked=0 才 unlocked；其余 unknown），cmdline 的 flash.locked=0
#     仍可作辅助解锁证据。
#   - 任何冲突/异常/读不到 → unknown，绝不猜 unlocked。
#
# 输出的是“有效状态”：VB_STATE 优先 cmdline 的 vb（没有才用属性）；
# FLASH_LOCKED 与 BL_STATE 对齐（unlocked=0、locked=1、unknown=unknown），
# 不是原始属性值；BL_SOURCE 记录最终判定走的路径（cmdline|props|none）。
bl_detect() {
    _ck_cf="${ACE6_CMDLINE_FILE:-/proc/cmdline}"
    _ck_p_flash=$(_ck_prop ro.boot.flash.locked)
    _ck_p_vb=$(_ck_prop ro.boot.verifiedbootstate)
    _ck_p_dev=$(_ck_prop ro.boot.vbmeta.device_state)
    _ck_c_flash=$(_ck_norm "$(_ck_cmdline_get androidboot.flash.locked "$_ck_cf")")
    _ck_c_vb=$(_ck_norm "$(_ck_cmdline_get androidboot.verifiedbootstate "$_ck_cf")")
    _ck_c_ovb=$(_ck_norm "$(_ck_cmdline_get oplusboot.verifiedbootstate "$_ck_cf")")
    _ck_c_dev=$(_ck_norm "$(_ck_cmdline_get androidboot.vbmeta.device_state "$_ck_cf")")

    # 属性侧 locked 证据（cmdline 回退时使用；也用于 PROPS_SPOOFED）
    _ck_plocked=0
    case "$_ck_p_flash" in 1) _ck_plocked=1 ;; esac
    case "$_ck_p_vb" in green) _ck_plocked=1 ;; esac
    case "$_ck_p_dev" in locked) _ck_plocked=1 ;; esac

    # cmdline verifiedbootstate：oplusboot 优先；两者均非 green 且不一致 → 冲突
    _ck_cmd_vb=""
    if [ "$_ck_c_ovb" = "green" ] || [ "$_ck_c_vb" = "green" ]; then
        _ck_cmd_vb=green
    elif [ -n "$_ck_c_ovb" ] && [ -n "$_ck_c_vb" ] && [ "$_ck_c_ovb" != "$_ck_c_vb" ]; then
        _ck_cmd_vb=conflict
    elif [ -n "$_ck_c_ovb" ]; then
        _ck_cmd_vb="$_ck_c_ovb"
    elif [ -n "$_ck_c_vb" ]; then
        _ck_cmd_vb="$_ck_c_vb"
    fi

    BL_SOURCE=none
    PROPS_SPOOFED=0
    _ck_props_vb="${_ck_p_vb:-unknown}"

    if [ "$_ck_cmd_vb" = "green" ]; then
        # cmdline 明确绿色：锁定（优先于属性 orange）
        BL_STATE=locked
        BL_SOURCE=cmdline
        VB_STATE=green
    elif [ "$_ck_cmd_vb" = "conflict" ]; then
        BL_STATE=unknown
        BL_SOURCE=cmdline
        VB_STATE=unknown
    elif [ -n "$_ck_cmd_vb" ]; then
        # cmdline 明确给出 vb 状态：权威，属性 green/1 视为 resetprop 伪装
        BL_SOURCE=cmdline
        VB_STATE="$_ck_cmd_vb"
        if [ "$_ck_cmd_vb" = "orange" ]; then
            if [ "$_ck_c_flash" = "1" ] || [ "$_ck_c_dev" = "locked" ]; then
                # cmdline 内部冲突：orange 与 locked 证据并存 → 不写 dtbo
                BL_STATE=unknown
            else
                BL_STATE=unlocked
                if [ "$_ck_plocked" = "1" ]; then
                    PROPS_SPOOFED=1
                fi
            fi
        else
            # yellow / red / 其他：不写 dtbo
            BL_STATE=unknown
        fi
    else
        # cmdline 没有 vb：cmdline 的 flash.locked=1 / vbmeta=locked 仍是权威锁定证据
        BL_SOURCE=props
        VB_STATE="$_ck_props_vb"
        if [ "$_ck_c_flash" = "1" ] || [ "$_ck_c_dev" = "locked" ]; then
            BL_STATE=locked
            BL_SOURCE=cmdline
        else
            # 回退属性逻辑（旧规则）：locked 证据优先
            _ck_flash_bad=0
            case "$_ck_p_flash" in ''|0|1) ;; *) _ck_flash_bad=1 ;; esac
            case "$_ck_c_flash" in ''|0|1) ;; *) _ck_flash_bad=1 ;; esac
            if [ "$_ck_plocked" = "1" ]; then
                BL_STATE=locked
            elif [ "$_ck_p_vb" = "orange" ]; then
                BL_STATE=unlocked
            elif [ -z "$_ck_p_vb" ] && [ "$_ck_flash_bad" = "0" ] && \
                 { [ "$_ck_p_flash" = "0" ] || [ "$_ck_c_flash" = "0" ]; }; then
                BL_STATE=unlocked
            else
                BL_STATE=unknown
            fi
            if [ -n "$_ck_p_vb" ] || [ -n "$_ck_p_flash" ] || [ -n "$_ck_p_dev" ]; then
                BL_SOURCE=props
            elif [ "$_ck_c_flash" = "0" ]; then
                BL_SOURCE=cmdline
            else
                BL_SOURCE=none
            fi
        fi
    fi

    # 有效 flash.locked 状态：与 BL_STATE 对齐（原始属性/命令行值可能被伪装或冲突）
    case "$BL_STATE" in
        unlocked) FLASH_LOCKED=0 ;;
        locked)   FLASH_LOCKED=1 ;;
        *)        FLASH_LOCKED=unknown ;;
    esac
    return 0
}

# 只读检测外部内核引擎 cvchg：
#   running   /sys/module/cvchg 存在（内核模块已加载；无法确认是否已接管）
#   installed 模块目录有 bin/cvchg 或 bin/ko，且没有 disable/remove 标记
#   missing   未安装；或模块目录带 disable/remove 标记（已禁用/待移除，不能算可用内核引擎）
# 说明：sysfs 存在优先判 running；disable/remove 标记只影响“未加载”的场景，
# 避免把已禁用/待移除的 cvchg 当成内核引擎，导致 ChargeKit 永久让位且无退出路径。
cvchg_detect() {
    _ck_cv_sys="${ACE6_CVCHG_SYSFS:-/sys/module/cvchg}"
    _ck_cv_mod="${ACE6_CVCHG_MODULE_DIR:-/data/adb/modules/cvchg}"
    _ck_root="${MODDIR:-/data/adb/modules/ace6_charge_kit}"
    _ck_emb="${ACE6_EMBEDDED_ENGINE_DIR:-$_ck_root/engine}"
    _ck_emb_has=0
    if [ -e "$_ck_emb/bin/cvchg" ] || [ -e "$_ck_emb/bin/ko" ]; then
        _ck_emb_has=1
    fi
    if [ -e "$_ck_cv_sys" ]; then
        CVCHG_STATE=running
    elif [ -e "$_ck_cv_mod/bin/cvchg" ] || [ -e "$_ck_cv_mod/bin/ko" ]; then
        if [ -e "$_ck_cv_mod/disable" ] || [ -e "$_ck_cv_mod/remove" ]; then
            if [ "$_ck_emb_has" = "1" ]; then CVCHG_STATE=installed; else CVCHG_STATE=missing; fi
        else
            CVCHG_STATE=installed
        fi
    elif [ "$_ck_emb_has" = "1" ]; then
        CVCHG_STATE=installed
    else
        CVCHG_STATE=missing
    fi
}

# 策略开关：/data/adb/modules/ace6_charge_kit/engine_policy
#   dtbo（纯 dtbo）  分区优先：全功能走 dtbo；引擎 service 启动时检测到本策略会自行让位。
#   engine（纯引擎） 引擎优先：ChargeKit 不写 dtbo；cvchg 模块在（installed/running）就让位；
#                    未装 cvchg 时保持内核模式并提示安装，不偷偷退回 dtbo。别名 kernel。
#   coexist（默认）  引擎 + dtbo：分区优先写全量静态规则，引擎只做动态辅助。
#                    未检测到 cvchg 时自动退回纯 dtbo，保证没有引擎也能用。
# 可用 ACE6_ENGINE_POLICY 或 ACE6_ENGINE_POLICY_FILE 覆盖（测试/临时）。
engine_policy_read() {
    _ep=coexist
    if [ -n "${ACE6_ENGINE_POLICY:-}" ]; then
        _ep="$ACE6_ENGINE_POLICY"
    else
        _epf="${ACE6_ENGINE_POLICY_FILE:-${MODDIR:-/data/adb/modules/ace6_charge_kit}/engine_policy}"
        if [ -f "$_epf" ]; then
            _v="$(head -n 1 "$_epf" 2>/dev/null | tr -d '[:space:]')"
            case "$_v" in dtbo|kernel|engine|coexist|engine+dtbo|both) _ep="$_v" ;; esac
        fi
    fi
    case "$_ep" in
        dtbo) ;;
        kernel|engine) _ep=kernel ;;
        coexist|engine+dtbo|both) _ep=coexist ;;
        *) _ep=coexist ;;
    esac
    echo "$_ep"
}

# 选择引擎并设置全部门禁变量（不写任何文件）。判定顺序：
#   jailbreak → bl-locked → bl-unknown → policy=dtbo → cvchg-present(kernel/coexist) → dtbo
# 设置：ENGINE ENGINE_REASON BL_STATE VB_STATE FLASH_LOCKED PROPS_SPOOFED
#       BL_SOURCE JAILBREAK CVCHG_STATE KERNEL_ENGINE DTBO_WRITE_ALLOWED ENGINE_POLICY
engine_select() {
    bl_detect
    cvchg_detect
    if jailbreak_mode; then
        JAILBREAK=1
    else
        JAILBREAK=0
    fi
    ENGINE_POLICY="$(engine_policy_read)"
    case "$CVCHG_STATE" in
        running|installed) KERNEL_ENGINE=cvchg ;;
        *) KERNEL_ENGINE=missing ;;
    esac
    if [ "$JAILBREAK" = "1" ]; then
        ENGINE=kernel
        ENGINE_REASON=jailbreak
    elif [ "$BL_STATE" = "locked" ]; then
        ENGINE=kernel
        ENGINE_REASON=bl-locked
    elif [ "$BL_STATE" != "unlocked" ]; then
        ENGINE=kernel
        ENGINE_REASON=bl-unknown
    elif [ "$ENGINE_POLICY" = "dtbo" ]; then
        # 纯 dtbo：即使 cvchg 运行也走 dtbo；引擎 service 读到该策略会自行让位。
        ENGINE=dtbo
        ENGINE_REASON=bl-unlocked
    elif [ "$ENGINE_POLICY" = "coexist" ]; then
        # 默认 引擎+dtbo：有 cvchg 就让位给引擎（静态项由 coexist 规则补）；没有引擎则退回纯 dtbo。
        if [ "$CVCHG_STATE" != "missing" ]; then
            ENGINE=kernel
            ENGINE_REASON=cvchg-present
        else
            ENGINE=dtbo
            ENGINE_REASON=bl-unlocked
        fi
    else
        # 纯引擎（kernel/engine）：不论是否检测到 cvchg 都保持内核模式，不写 dtbo。
        ENGINE=kernel
        if [ "$CVCHG_STATE" != "missing" ]; then
            ENGINE_REASON=cvchg-present
        else
            ENGINE_REASON=engine-missing
        fi
    fi
    if [ "$ENGINE" = "dtbo" ]; then
        DTBO_WRITE_ALLOWED=1
    else
        DTBO_WRITE_ALLOWED=0
    fi
    return 0
}

# 引擎原因的固定中文短名（日志/安装提示用）
engine_reason_cn() {
    case "${1:-${ENGINE_REASON:-}}" in
        bl-unlocked) echo "BL 已解锁" ;;
        bl-locked) echo "BL 已锁定" ;;
        bl-unknown) echo "BL 状态未知" ;;
        jailbreak) echo "越狱临时 root（LKM late-load）" ;;
        cvchg-present) echo "检测到 cvchg（内核引擎）" ;;
        engine-missing) echo "纯引擎模式（未检测到 cvchg）" ;;
        *) echo "未识别的引擎原因" ;;
    esac
}

# 按 KEY=VALUE 输出当前引擎状态；未选择过时先重新检测。只读，无副作用（除变量）。
engine_env() {
    engine_select
    printf 'ENGINE=%s\n' "$ENGINE"
    printf 'ENGINE_REASON=%s\n' "$ENGINE_REASON"
    printf 'BL_STATE=%s\n' "$BL_STATE"
    printf 'VB_STATE=%s\n' "$VB_STATE"
    printf 'FLASH_LOCKED=%s\n' "$FLASH_LOCKED"
    printf 'JAILBREAK=%s\n' "$JAILBREAK"
    printf 'CVCHG_STATE=%s\n' "$CVCHG_STATE"
    printf 'KERNEL_ENGINE=%s\n' "$KERNEL_ENGINE"
    printf 'DTBO_WRITE_ALLOWED=%s\n' "$DTBO_WRITE_ALLOWED"
    printf 'PROPS_SPOOFED=%s\n' "$PROPS_SPOOFED"
    printf 'BL_SOURCE=%s\n' "$BL_SOURCE"
    printf 'ENGINE_POLICY=%s\n' "$ENGINE_POLICY"
}
