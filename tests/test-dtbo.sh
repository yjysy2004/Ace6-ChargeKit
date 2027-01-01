#!/bin/sh
# Host test for DTBO backup SHA256 manifest / pre & post restore guard.
# Does NOT write any real DTBO partition; uses temp files only.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT HUP INT TERM
export ACE6_DATA="$T/data" ACE6_BACKUP_DIR="$T/backup" ACE6_PART="$T/part"
mkdir -p "$ACE6_DATA/stock" "$ACE6_BACKUP_DIR"
G="$ROOT/src/module/bin/dtbo-guard.sh"
pass=0; fail=0; ok(){ pass=$((pass+1)); }; bad(){ echo "FAIL: $*" >&2; fail=$((fail+1)); }
printf 'STOCK-DTBO-IMAGE' > "$ACE6_BACKUP_DIR/dtbo_test.img"
printf 'STOCK-DTBO-IMAGE' > "$ACE6_PART"
M=$(md5sum "$ACE6_BACKUP_DIR/dtbo_test.img" | awk '{print $1}')
printf 'file=dtbo_test.img\nmd5=%s\nslot=_b\n' "$M" > "$ACE6_DATA/restore.conf"
# 1) old install without manifest: md5 verified, manifest created, pre passes
out=$(sh "$G" pre-revert 2>&1); rc=$?
[ "$rc" = 0 ] && ok || bad "pre-revert old backup rc=$rc: $out"
[ -f "$ACE6_DATA/backup.sha256" ] && ok || bad "manifest not created"
grep -q "$(sha256sum "$ACE6_BACKUP_DIR/dtbo_test.img" | awk '{print $1}')" "$ACE6_DATA/backup.sha256" && ok || bad "manifest lacks backup sha"
# 2) pre with manifest still passes
sh "$G" pre-revert >/dev/null 2>&1 && ok || bad "pre-revert with manifest"
# 3) post-revert: partition same as backup -> exact
out=$(sh "$G" post-revert 2>&1); rc=$?
[ "$rc" = 0 ] && ok || bad "post-revert rc=$rc"
echo "$out" | grep -q 'exact' && ok || bad "post exact hash message"
# 4) corrupt backup -> pre refuses, status reports mismatch
printf 'CORRUPT' > "$ACE6_BACKUP_DIR/dtbo_test.img"
sh "$G" pre-revert >/dev/null 2>&1 && bad "corrupt backup allowed" || ok
sh "$G" status >/dev/null 2>&1 && bad "status accepted corrupt backup" || ok
# 5) restore backup -> status ok, partition differs -> pre/post log non-exact
printf 'STOCK-DTBO-IMAGE' > "$ACE6_BACKUP_DIR/dtbo_test.img"
sh "$G" status >/dev/null 2>&1 && ok || bad "status valid backup"
printf 'MODIFIED-PART' > "$ACE6_PART"
out=$(sh "$G" post-revert 2>&1)
echo "$out" | grep -q 'LCF/AVB' && ok || bad "post non-exact warning missing"
# 5b) refresh manifest binds the actual backup; stale manifest / new backup refuses
printf 'STOCK-DTBO-IMAGE' > "$ACE6_BACKUP_DIR/dtbo_test.img"
sh "$G" refresh >/dev/null 2>&1 && ok || bad "refresh rc"
grep -q "  $ACE6_BACKUP_DIR/dtbo_test.img" "$ACE6_DATA/backup.sha256" && ok || bad "refresh manifest not bound"
printf 'NEW-DTBO-IMAGE' > "$ACE6_BACKUP_DIR/dtbo_new.img"
M2=$(md5sum "$ACE6_BACKUP_DIR/dtbo_new.img" | awk '{print $1}')
printf 'file=dtbo_new.img\nmd5=%s\n' "$M2" > "$ACE6_DATA/restore.conf"
sh "$G" pre-revert >/dev/null 2>&1 && bad "unbound new backup allowed" || ok
sh "$G" refresh >/dev/null 2>&1 && ok || bad "refresh new manifest"
sh "$G" pre-revert >/dev/null 2>&1 && ok || bad "pre-revert after refresh"
# 5c) path traversal in file= must be rejected
printf 'file=../dtbo_test.img\n' > "$ACE6_DATA/restore.conf"
sh "$G" pre-revert >/dev/null 2>&1 && bad "path traversal allowed" || ok
printf 'file=sub/dtbo_test.img\n' > "$ACE6_DATA/restore.conf"
sh "$G" pre-revert >/dev/null 2>&1 && bad "subpath allowed" || ok
printf 'file=dtbo_new.img\nmd5=%s\n' "$M2" > "$ACE6_DATA/restore.conf"

# 6) missing backup -> pre refuses
rm -f "$ACE6_BACKUP_DIR/dtbo_new.img"
sh "$G" pre-revert >/dev/null 2>&1 && bad "missing backup allowed" || ok
# 7) missing restore.conf -> pre refuses
rm -f "$ACE6_DATA/restore.conf"
sh "$G" pre-revert >/dev/null 2>&1 && bad "missing restore.conf allowed" || ok
echo "DTBO guard host simulation: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
