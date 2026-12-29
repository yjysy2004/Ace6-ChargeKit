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
