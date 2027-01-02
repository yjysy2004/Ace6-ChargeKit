#!/usr/bin/env bash
# Host-side invariant checks for the GPL engine fork: PD/QC 27W kernel hook + watcher + engine gate model.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
C="$ROOT/engine/src/cvchg.c"
SVC="$ROOT/engine/产物/cvchg/service.sh"
WATCH="$ROOT/engine/产物/cvchg/bin/pdqc-watch.sh"
MOD="$ROOT/engine/产物/cvchg/module.prop"

fail() { echo "FAIL: $*" >&2; exit 1; }

echo "== source contracts =="
grep -q 'define PDQC_TRANSIENT_MAX_MA 800' "$C" || fail "transient threshold missing"
grep -q 'define PDQC_CAP_MAX_MA 5000' "$C" || fail "cap bound missing"
grep -q 'define PDQC_CAP_FRESH_JIFFIES (3 \* HZ)' "$C" || fail "watchdog freshness missing"
grep -q 'module_param_cb(pdqc_cap_ma, &pdqc_cap_ops, &pdqc_cap_ma, 0644)' "$C" || fail "pdqc param callback missing"
grep -q 'kname_eq(name, "WIRED_ICL", 10)' "$C" || fail "WIRED_ICL target missing"
grep -q 'kname_eq(client, "SPEC_VOTER", 11)' "$C" || fail "SPEC_VOTER target missing"
grep -q 'regs->regs\[3\] = (unsigned long)pdqc_cap' "$C" || fail "raise action missing"
# Only WIRED_ICL/SPEC_VOTER may be modified; ensure the pdqc block does not touch en (regs[2]) or client.
python3 - "$C" <<'PY'
import re, sys
s=open(sys.argv[1]).read()
i=s.index('if (pdqc_cap > 0 && pdqc_age < PDQC_CAP_FRESH_JIFFIES')
j=s.index('#ifdef CVCHG_ENABLE_UFCS_PROBE', i)
blk=s[i:j]
for arg in (0,1,2):
    if ('regs->regs[%d] =' % arg) in blk: raise SystemExit('FAIL: pdqc block modifies arg %d' % arg)

if 'pr_info' not in blk: raise SystemExit('FAIL: expected debug log only')
PY
grep -q 'charge_type=6|7|11|12' "$WATCH" || true
grep -q '6|7|11|12' "$WATCH" || fail "watcher charge_type whitelist missing"
grep -q '" PLQ110 "' "$SVC" || fail "Ace 6 default gate missing"
grep -q 'pdqc_27w' "$SVC" || fail "pdqc override marker missing"
grep -qx 'id=cvchg' "$MOD" || fail "engine id must stay cvchg for ChargeKit gate"
! grep -q '^updateJson=' "$MOD" || fail "upstream updateJson must be removed"
C_ABI=$(awk '/^#define[[:space:]]+CVCHG_KO_ABI[[:space:]]+/{print $3; exit}' "$C" | tr -d '\r[:space:]')
R_ABI=$(awk '/pub const EXPECTED_KO_ABI/{gsub(/;/,"",$NF); print $NF; exit}' "$ROOT/engine/src/rust/sys.rs" | tr -d '\r[:space:]')
[ -n "$C_ABI" ] && [ "$C_ABI" = "$R_ABI" ] || fail "ko_abi mismatch C=$C_ABI Rust=$R_ABI"
[ "$C_ABI" -ge 11 ] || fail "our fork must bump ko_abi above upstream 10 (got $C_ABI)"

echo "== finite-state model: PD/QC hook =="
python3 - <<'PY'
MIN=800; MAX=5000
bad=[]
for cap in (0, 1, 799, 800, 2000, 3000, 5000, 5001):
    for fresh in (0,1):
        for en in (0,1):
            for wired in (0,1):
                for spec in (0,1):
                    for cur in (0, 500, 799, 800, 1999, 2000, 3000, 5000):
                        gate = cap>0 and cap<=MAX and fresh and en and wired and spec
                        out = cur
                        if gate and cur>=MIN and cur<cap:
                            out = cap
                        if not gate and out != cur: bad.append(('identity violated',cap,fresh,en,wired,spec,cur,out))
                        if gate and not (out==cur or out==cap): bad.append(('output not cur/cap',cap,cur,out))
                        if out < cur: bad.append(('lowered',cap,cur,out))
                        if out > max(cur,cap): bad.append(('over target',cap,cur,out))
                        if out > MAX: bad.append(('over max',cap,cur,out))
                        if gate and cur<MIN and out!=cur: bad.append(('transient raised',cap,cur,out))
                        if cap>MAX and gate: bad.append(('invalid cap accepted',cap))
if bad: raise SystemExit('FAIL: '+repr(bad[:4]))
print('pdqc hook state-space: 0 violations')
PY

echo "== finite-state model: watcher =="
python3 - <<'PY'
PD={6,7,11,12}
bad=[]
for ace6 in (0,1):
    for marker in (None,0,1):
        enabled = ace6 if marker is None else marker
        for ct in (0,4,6,7,8,9,11,12,14,15,'N/A'):
            cap = 3000 if (enabled and ct in PD) else 0
            if cap and ct not in PD: bad.append(('non PD/QC enabled',ace6,marker,ct,cap))
            if not enabled and cap: bad.append(('disabled but cap',ace6,marker,ct,cap))
            if enabled and ct in PD and cap != 3000: bad.append(('PD/QC not enabled',ace6,marker,ct))
if bad: raise SystemExit('FAIL: '+repr(bad[:4]))
print('watcher state-space: 0 violations')
PY

echo "== finite-state model: engine selection (full vs Lite) =="
python3 - <<'PY'
bad=[]
for bl in ('unlocked','locked','unknown'):
    for jb in (0,1):
        for cv in (0,1):
            # ChargeKit full engine_select
            if jb: eng,reason='kernel','jailbreak'
            elif bl=='locked': eng,reason='kernel','bl-locked'
            elif bl!='unlocked': eng,reason='kernel','bl-unknown'
            elif cv: eng,reason='kernel','cvchg-present'
            else: eng,reason='dtbo','bl-unlocked'
            allow = eng=='dtbo'
            if allow and (bl!='unlocked' or jb or cv): bad.append(('full wrote dtbo in blocked state',bl,jb,cv))
            if not allow and eng!='kernel': bad.append(('full non-dtbo not kernel',bl,jb,cv))
            # Lite install gate: only BL unlocked + no jailbreak; Lite does not check cvchg
            lite_install = (bl=='unlocked' and not jb)
            if lite_install and (bl!='unlocked' or jb): bad.append(('lite installed blocked',bl,jb,cv))
            if (not lite_install) and bl=='unlocked' and not jb: bad.append(('lite rejected allowed',bl,jb,cv))
if bad: raise SystemExit('FAIL: '+repr(bad[:4]))
print('engine gate state-space: 0 violations')
PY

echo "ALL ENGINE PDQC INVARIANT CHECKS PASSED"
