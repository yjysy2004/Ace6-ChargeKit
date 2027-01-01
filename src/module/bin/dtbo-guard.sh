#!/system/bin/sh
# DTBO backup SHA256 / restore guard. Read-only except local manifest/log writes.
# Does NOT write or restore DTBO partition itself; obk performs the actual restore.
DATA=${ACE6_DATA:-/data/obk}
BACKUP_DIR=${ACE6_BACKUP_DIR:-/sdcard/obk_backup}
PART=${ACE6_PART:-}
RESTORE=$DATA/restore.conf
MANIFEST=$DATA/backup.sha256
LOG=$DATA/dtbo-guard.log
log() { echo "$(date '+%Y-%m-%d %H:%M:%S') $*" >> "$LOG" 2>/dev/null; }
sha_of() { sha256sum "$1" 2>/dev/null | awk '{print $1}'; }
backup_file() {
    [ -r "$RESTORE" ] || return 1
    f=$(sed -n 's/^file=//p' "$RESTORE" 2>/dev/null | head -n 1)
    [ -n "$f" ] || return 1
    case "$f" in
        */*|*..*|.*) return 1 ;;
    esac
    for p in "$BACKUP_DIR/$f" "$DATA/stock/$f" "/sdcard/obk_backup/$f" "/storage/emulated/0/obk_backup/$f"; do
        [ -f "$p" ] && { echo "$p"; return 0; }
    done
    return 1
}
verify_manifest() {
    [ -f "$MANIFEST" ] || return 1
    (cd / && sha256sum -c "$MANIFEST" >/dev/null 2>&1)
}
manifest_binds() {
    [ -n "$1" ] && [ -f "$MANIFEST" ] || return 1
    grep -qF "  $1" "$MANIFEST" 2>/dev/null
}
make_manifest() {
    bk=$(backup_file) || return 1
    tmp=$MANIFEST.tmp.$$
    { echo "$(sha_of "$bk")  $bk"; [ -f "$RESTORE" ] && echo "$(sha_of "$RESTORE")  $RESTORE"; } > "$tmp" 2>/dev/null || { rm -f "$tmp"; return 1; }
    for s in "$DATA/stock/"*.snap; do [ -f "$s" ] && echo "$(sha_of "$s")  $s" >> "$tmp"; done
    mv -f "$tmp" "$MANIFEST" 2>/dev/null || { rm -f "$tmp"; return 1; }
    return 0
}
case "$1" in
pre-revert)
    bk=$(backup_file) || { echo "备份镜像缺失：禁止自动还原"; log "pre-revert refuse: backup missing"; exit 1; }
    if [ -f "$MANIFEST" ]; then
        verify_manifest || { echo "备份 SHA256 校验失败：禁止自动还原"; log "pre-revert refuse: sha256 mismatch"; exit 1; }
        manifest_binds "$bk" || { echo "备份文件不在 SHA256 清单中：禁止自动还原"; log "pre-revert refuse: backup not bound to manifest ($bk)"; exit 1; }
    else
        md5rec=$(sed -n 's/^md5=//p' "$RESTORE" 2>/dev/null | head -n 1)
        if [ -n "$md5rec" ]; then
            cur=$(md5sum "$bk" 2>/dev/null | awk '{print $1}')
            [ "$cur" = "$md5rec" ] || { echo "备份 MD5 不一致：禁止自动还原"; log "pre-revert refuse: md5 mismatch"; exit 1; }
        fi
        make_manifest || { echo "无法生成 SHA256 清单：禁止自动还原"; exit 1; }
        echo "已为旧备份补建 SHA256 清单"
    fi
    if [ -n "$PART" ] && [ -r "$PART" ]; then
        h=$(sha_of "$PART"); echo "$(date '+%Y-%m-%d %H:%M:%S') pre-revert partition_sha256=${h:-UNKNOWN}" >> "$LOG" 2>/dev/null
    else
        echo "$(date '+%Y-%m-%d %H:%M:%S') pre-revert partition_sha256=UNKNOWN（分区不可读）" >> "$LOG" 2>/dev/null
    fi
    echo "OK backup=$bk sha256=$(sha_of "$bk")"
    ;;
post-revert)
    bk=$(backup_file) || { echo "还原后备份镜像缺失"; exit 1; }
    verify_manifest || { echo "还原后备份 SHA256 校验失败"; log "post-revert refuse: manifest mismatch"; exit 1; }
    manifest_binds "$bk" || { echo "还原后备份不在 SHA256 清单中"; log "post-revert refuse: backup not bound to manifest ($bk)"; exit 1; }
    if [ -n "$PART" ] && [ -r "$PART" ]; then
        h=$(sha_of "$PART"); bh=$(sha_of "$bk")
        echo "$(date '+%Y-%m-%d %H:%M:%S') post-revert partition_sha256=${h:-UNKNOWN} backup_sha256=$bh exact=$([ "$h" = "$bh" ] && echo yes || echo no)" >> "$LOG" 2>/dev/null
        if [ "$h" = "$bh" ]; then echo "分区 SHA256 与备份一致（exact）"; else echo "分区 SHA256 已记录（与备份不同，可能含 LCF/AVB；需 obk 状态确认 reverted）"; fi
    else
        echo "$(date '+%Y-%m-%d %H:%M:%S') post-revert partition_sha256=UNKNOWN（分区不可读）" >> "$LOG" 2>/dev/null
        echo "分区不可读，已交由 obk 状态确认 reverted"
    fi
    ;;
refresh)
    bk=$(backup_file) || { echo "备份镜像缺失，无法刷新 SHA256 清单"; exit 1; }
    make_manifest || { echo "无法生成 SHA256 清单"; exit 1; }
    echo "已刷新 SHA256 清单：$MANIFEST"
    exit 0
    ;;
status)
    bk=$(backup_file) || { echo "DTBO 备份：缺失"; exit 2; }
    if [ -f "$MANIFEST" ]; then
        if verify_manifest; then echo "DTBO 备份：SHA256 校验通过"; else echo "DTBO 备份：SHA256 校验失败"; exit 1; fi
    else
        echo "DTBO 备份：仅有 MD5 记录，无 SHA256 清单"
    fi
    if [ -r "$DATA/dtbo.md5" ] && [ -r "$RESTORE" ]; then
        cur=$(cat "$DATA/dtbo.md5" 2>/dev/null); stock=$(sed -n 's/^md5=//p' "$RESTORE" 2>/dev/null | head -n 1)
        if [ -n "$cur" ] && [ -n "$stock" ]; then
            if [ "$cur" = "$stock" ]; then echo "DTBO 状态推断：当前 md5 与备份一致（可能已还原/未改）"; else echo "DTBO 状态推断：当前 md5 与备份不同（可能仍处于修改状态；UNKNOWN 请以 obk/还原操作为准）"; fi
        else
            echo "DTBO 状态：UNKNOWN（缺少 dtbo.md5/restore.conf）"
        fi
    else
        echo "DTBO 状态：UNKNOWN（缺少 dtbo.md5/restore.conf）"
    fi
    ;;
*)
    echo "usage: $0 pre-revert | post-revert | status" >&2; exit 2 ;;
esac
