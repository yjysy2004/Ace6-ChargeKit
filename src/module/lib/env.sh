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
