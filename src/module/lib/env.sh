#!/system/bin/sh
# Ace6 ChargeKit: read-only environment detection.
# No device writes. Used by customize.sh and tests.

kernel_env() {
    k="${1:-$(uname -r 2>/dev/null)}"
    case "$k" in
        *ace6-r2*) echo r2 ;;
        *uwu*) echo uwu ;;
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
