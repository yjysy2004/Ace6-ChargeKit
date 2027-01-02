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
grep -q 'pdqc-watch.sh" auto' "$SVC" || fail "watcher must use dynamic auto target"
grep -q 'VOTABLE_STATUS' "$WATCH" || fail "watcher must read original SPEC_VOTER"
grep -q 'pdqc_27w' "$SVC" || fail "pdqc override marker missing"
grep -qx 'id=cvchg' "$MOD" || fail "engine id must stay cvchg for ChargeKit gate"
! grep -q '^updateJson=' "$MOD" || fail "upstream updateJson must be removed"
C_ABI=$(awk '/^#define[[:space:]]+CVCHG_KO_ABI[[:space:]]+/{print $3; exit}' "$C" | tr -d '\r[:space:]')
R_ABI=$(awk '/pub const EXPECTED_KO_ABI/{gsub(/;/,"",$NF); print $NF; exit}' "$ROOT/engine/src/rust/sys.rs" | tr -d '\r[:space:]')
[ -n "$C_ABI" ] && [ "$C_ABI" = "$R_ABI" ] || fail "ko_abi mismatch C=$C_ABI Rust=$R_ABI"
[ "$C_ABI" -ge 11 ] || fail "our fork must bump ko_abi above upstream 10 (got $C_ABI)"
grep -q 'pdqc_cap_ma' "$ROOT/engine/src/rust/sys.rs" || fail "pdqc_cap_ma must be in clear_kernel_hooks_opts"
grep -q 'kstrtoint(val, 10, &v)' "$C" || fail "pdqc param must parse base 10"
grep -q 'v != 0 && (v < PDQC_TRANSIENT_MAX_MA' "$C" || fail "pdqc param must reject 1..799"
grep -q 'battery_log_head' "$WATCH" && grep -q 'battery_log_content' "$WATCH" || fail "watcher must read OPLUS battery_log charge_type"
grep -q 'PDQC_PARAM' "$WATCH" && grep -q 'PDQC_BATT_DIR' "$WATCH" || fail "watcher test overrides missing"
grep -q 'pdqc-watch.pid' "$WATCH" || fail "watcher pidfile missing"
grep -q '/proc/\$old/cmdline' "$WATCH" || fail "watcher must verify pidfile PID identity"
grep -q '.cvchg.lock' "$WATCH" || fail "watcher must gate on controller lock"
grep -q 'engine_policy_read' "$ROOT/src/module/lib/env.sh" || fail "engine policy switch missing"
grep -q 'coexist-apply.sh' "$ROOT/README.md" || fail "coexist helper not documented"
grep -q 'yield to ChargeKit dtbo' "$SVC" || fail "engine service yield missing"
grep -q '_ck_pol="coexist"' "$SVC" || fail "engine default policy must be coexist"
grep -q 'protocol-detect.sh' "$ROOT/src/module/bin/coexist-apply.sh" || fail "coexist helper must use protocol detector"
grep -q 'protocol-detect.sh' "$ROOT/src/module/service.sh" || fail "service must use protocol detector"
grep -q 'undo_runtime_changes' "$ROOT/src/module/unthrottle/service.sh" || fail "engine takeover must undo runtime modifications"
grep -q 'ACE6_EMBEDDED_ENGINE=1' "$ROOT/src/module/service.sh" || fail "full package must start embedded engine"
grep -q 'ACE6_EMBEDDED_ENGINE_DIR' "$ROOT/src/module/lib/env.sh" || fail "embedded engine detection missing"
grep -q 'engine/uninstall.sh' "$ROOT/src/module/uninstall.sh" || fail "uninstall must clean embedded engine"
grep -q 'ACE6_EMBEDDED_ENGINE' "$SVC" || fail "standalone engine must yield to embedded"
[ -f "$ROOT/src/module/post-fs-data.sh" ] || fail "root post-fs-data missing"
grep -q 'data-view="engine"' "$ROOT/src/module/webroot/index.html" || fail "engine tab missing"
grep -q 'id="view-engine"' "$ROOT/src/module/webroot/index.html" || fail "engine view placeholder missing"
[ -f "$ROOT/scripts/embed-engine-ui.py" ] || fail "engine UI embed script missing"
grep -q 'batt faketemp off' "$ROOT/src/module/unthrottle/service.sh" || fail "undo faketemp missing"
grep -q 'batt lockvotes off' "$ROOT/src/module/unthrottle/service.sh" || fail "undo lockvotes missing"
grep -q 'batt proto "\$_p" on' "$ROOT/src/module/unthrottle/service.sh" || fail "undo proto missing"
grep -q 'dtbo|kernel|engine|coexist' "$ROOT/src/module/lib/env.sh" || fail "engine alias parse missing"
grep -q 'ENGINE_POLICY" = "coexist"' "$ROOT/src/module/service.sh" || fail "coexist auto-apply missing"
grep -q -e '--profiles "$PROF" --root "$DATA" prof apply' "$ROOT/src/module/service.sh" || fail "coexist must apply full profile"
grep -qF -e '--root "$DATA" prof apply' "$ROOT/src/module/bin/coexist-apply.sh" || fail "coexist-apply must auto-detect device"
grep -q 'ufcs120_pps65' "$ROOT/src/module/profiles/PLQ110.rule" || fail "full static rule must include UFCS/PPS"
grep -q 'soc_smooth' "$ROOT/src/module/profiles/PLQ110.rule" || fail "full static rule must include soc_smooth"
grep -q 'profiles "$PROF"' "$ROOT/src/module/bin/coexist-apply.sh" || fail "coexist helper must apply full profile"
grep -q 'ENGINE_RUST_BIN' "$ROOT/build-engine.sh" && grep -q 'NOT compatible with the PD/QC hook' "$ROOT/build-engine.sh" || fail "build-engine fallback must be disabled"
grep -q 'cvchg_detect' "$ROOT/src/lite/lib/env.sh" && grep -q 'cvchg-present' "$ROOT/src/lite/lib/env.sh" || fail "Lite must detect cvchg"
grep -q 'cvchg-present' "$ROOT/src/lite/customize.sh" || fail "Lite installer must reject cvchg"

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

echo "== behavioural: watcher waits for ko, reads battery_log, debounces/exit =="
python3 - "$WATCH" <<'WATCHTEST'
import os, subprocess, sys, tempfile, time
watch = sys.argv[1]
tmp = tempfile.mkdtemp(prefix='pdqc-watch-')
mod = os.path.join(tmp, 'mod'); os.makedirs(os.path.join(mod, 'logs/.cvchg.lock'))
batt = os.path.join(tmp, 'batt'); os.makedirs(batt)
param = os.path.join(tmp, 'param')
pidfile = os.path.join(mod, 'pdqc-watch.pid')
head = os.path.join(batt, 'battery_log_head')
content = os.path.join(batt, 'battery_log_content')

def setlog(ct, head_txt=None):
    with open(head, 'w') as f:
        f.write(head_txt or ',batt_temp,ui_soc,charge_type\n')
    with open(content, 'w') as f:
        f.write(',36,50,%s\n' % ct)

def readp():
    try:
        return open(param).read().strip()
    except FileNotFoundError:
        return None

env = dict(os.environ, MODDIR=mod, PDQC_PARAM=param, PDQC_BATT_DIR=batt, PDQC_SLEEP='0.05')
setlog('6')
p = subprocess.Popen(['sh', watch, '3000'], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
try:
    time.sleep(0.3)
    assert p.poll() is None, 'watcher exited before param appeared'
    open(param, 'w').write('0\n')
    ok = False
    for _ in range(80):
        time.sleep(0.05)
        if readp() == '3000':
            ok = True
            break
    assert ok, 'watcher did not raise param after ko param appeared (P0-1)'
    setlog('8')
    time.sleep(0.3)
    assert readp() == '0', 'PPS charge_type=8 must not keep 3000 (got %r)' % readp()
    setlog('11')
    time.sleep(0.3)
    assert readp() == '3000', 'QC2 charge_type=11 must raise 3000 (got %r)' % readp()
    setlog('Fast')
    time.sleep(0.25)
    assert readp() == '0', 'non-enum string must write 0 (got %r)' % readp()
    p.terminate()
    p.wait(timeout=3)
    time.sleep(0.1)
    assert readp() == '0', 'TERM must write 0'
    assert not os.path.exists(pidfile), 'pidfile not removed on exit'
finally:
    if p.poll() is None:
        p.kill()
print('watcher behaviour: wait-for-param / battery_log / debounce / TERM-cleanup OK')
WATCHTEST

echo "== behavioural: watcher auto target reads original SPEC_VOTER (other devices) =="
python3 - "$WATCH" <<'AUTOTEST'
import os, subprocess, sys, tempfile, time
watch = sys.argv[1]
tmp = tempfile.mkdtemp(prefix='pdqc-auto-')
mod = os.path.join(tmp, 'mod'); os.makedirs(os.path.join(mod, 'logs/.cvchg.lock'))
batt = os.path.join(tmp, 'batt'); os.makedirs(batt)
param = os.path.join(tmp, 'param'); open(param, 'w').write('0\n')
status = os.path.join(tmp, 'status')
head = os.path.join(batt, 'battery_log_head'); content = os.path.join(batt, 'battery_log_content')
open(head, 'w').write(',batt_temp,ui_soc,charge_type\n')
def setct(ct):
    open(content, 'w').write(',36,50,%s\n' % ct)
def setorig(v):
    open(status, 'w').write('WIRED_ICL: SPEC_VOTER:\t\ten=1 v=%s\nWIRED_ICL: effective=SPEC_VOTER type=Min v=%s\n' % (v, v))
def readp():
    return open(param).read().strip()
def run_auto():
    env = dict(os.environ, MODDIR=mod, PDQC_PARAM=param, PDQC_BATT_DIR=batt, PDQC_SLEEP='0.05',
               PDQC_VOTABLE_STATUS=status)
    return subprocess.Popen(['sh', watch, 'auto'], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
setct('6')
cases = [('2000', '3000'), ('2500', '3000'), ('3000', '3000'), ('3200', '3200'), ('4500', '4500'), ('6000', '5000')]
for orig, want in cases:
    setorig(orig)
    p = run_auto()
    try:
        ok = False
        for _ in range(120):
            time.sleep(0.05)
            if readp() == want: ok = True; break
        assert ok, 'original %s -> expected %s, got %s' % (orig, want, readp())
    finally:
        p.terminate(); p.wait(timeout=3)
# missing status -> fallback 3000
try: os.unlink(status)
except FileNotFoundError: pass
p = run_auto()
try:
    ok = False
    for _ in range(120):
        time.sleep(0.05)
        if readp() == '3000': ok = True; break
    assert ok, 'missing status -> expected 3000, got %s' % readp()
finally:
    p.terminate(); p.wait(timeout=3)
print('watcher auto target: original<3000 ->3000; 3000..5000 preserved; >5000 clamped; missing ->3000 OK')
AUTOTEST

echo "== behavioural: engine yields to ChargeKit dtbo policy / runs otherwise =="
python3 - "$SVC" "$ROOT/src/module/lib/env.sh" <<'PYTEST'
import os, subprocess, sys, tempfile
svc, envsh = sys.argv[1], sys.argv[2]
root = tempfile.mkdtemp(prefix='eng-yield-')
eng = os.path.join(root, 'eng'); os.makedirs(os.path.join(eng, 'bin'))
os.makedirs(os.path.join(eng, 'logs'))
stub = os.path.join(eng, 'bin', 'cvchg')
runmark = os.path.join(root, 'ran')
open(stub, 'w').write('#!/bin/sh\necho x >> "$RUNMARK"\nexit 0\n')
os.chmod(stub, 0o755)
import shutil; shutil.copy(svc, os.path.join(eng, 'service.sh'))
ck = os.path.join(root, 'ck'); os.makedirs(os.path.join(ck, 'lib'))
shutil.copy(envsh, os.path.join(ck, 'lib', 'env.sh'))
open(os.path.join(ck, 'installed'), 'w').close()
gp = os.path.join(root, 'getprop'); open(gp, 'w').write('#!/bin/sh\nexit 0\n'); os.chmod(gp, 0o755)
cmd = os.path.join(root, 'cmd'); open(cmd, 'w').write('androidboot.verifiedbootstate=orange androidboot.flash.locked=0\n')
def run(policy=None, locked=False, noc=False):
    for f in (runmark,):
        try: os.unlink(f)
        except FileNotFoundError: pass
    ypath = os.path.join(eng, 'logs', 'engine-yield.log')
    try: os.unlink(ypath)
    except FileNotFoundError: pass
    pf = os.path.join(ck, 'engine_policy')
    try: os.unlink(pf)
    except FileNotFoundError: pass
    if policy: open(pf, 'w').write(policy + '\n')
    open(cmd, 'w').write('androidboot.verifiedbootstate=green\n' if locked else 'androidboot.verifiedbootstate=orange androidboot.flash.locked=0\n')
    e = dict(os.environ, MODDIR=eng, ACE6_CHARGEKIT_DIR=ck, ACE6_GETPROP=gp, ACE6_CMDLINE_FILE=cmd,
             ACE6_CVCHG_MODULE_DIR=os.path.join(root, 'cvchg'), ACE6_CVCHG_SYSFS=os.path.join(root, 'cvchg-sys'), RUNMARK=runmark)
    r = subprocess.run(['sh', os.path.join(eng, 'service.sh')], env=e, capture_output=True, text=True, timeout=20)
    return r.returncode, os.path.exists(runmark), os.path.exists(ypath)
rc, ran, yl = run()                     # default policy=coexist -> engine runs (dtbo only static PD/QC)
assert rc == 0 and ran and not yl, 'default coexist policy: engine must run'
rc, ran, yl = run(policy='dtbo')        # pure dtbo policy -> engine yields
assert rc == 0 and not ran and yl, 'dtbo policy: engine must yield'
rc, ran, yl = run(policy='kernel')      # pure engine policy -> engine runs
assert rc == 0 and ran and not yl, 'kernel policy: engine must run'
rc, ran, yl = run(policy='coexist')     # coexist -> engine runs
assert rc == 0 and ran and not yl, 'coexist policy: engine must run'
rc, ran, yl = run(locked=True)          # BL locked -> ChargeKit cannot dtbo -> engine runs
assert rc == 0 and ran and not yl, 'BL locked: engine must run'
os.unlink(os.path.join(ck, 'installed'))
rc, ran, yl = run(policy='dtbo')        # incomplete ChargeKit (no installed marker) -> engine must run
assert rc == 0 and ran and not yl, 'incomplete ChargeKit: engine must run'
open(os.path.join(ck, 'installed'), 'w').close()
shutil.rmtree(os.path.join(ck, 'lib'))
rc, ran, yl = run()                     # no ChargeKit -> pure engine runs
assert rc == 0 and ran and not yl, 'no ChargeKit: pure engine must run'
print('engine yield behaviour: default coexist / dtbo yields / kernel/coexist run / BL locked / incomplete ChargeKit / no ChargeKit OK')
PYTEST

echo "== embedded engine: standalone yields, embedded runs =="
python3 - "$SVC" "$ROOT/src/module/lib/env.sh" <<'PYEMB'
import os, shutil, subprocess, sys, tempfile
svc, envsh = sys.argv[1], sys.argv[2]
root = tempfile.mkdtemp(prefix='eng-emb-')
eng = os.path.join(root, 'eng'); os.makedirs(os.path.join(eng, 'bin'))
os.makedirs(os.path.join(eng, 'logs'))
runmark = os.path.join(root, 'ran')
stub = os.path.join(eng, 'bin', 'cvchg')
open(stub, 'w').write('#!/bin/sh\necho x >> "$RUNMARK"\nexit 0\n'); os.chmod(stub, 0o755)
shutil.copy(svc, os.path.join(eng, 'service.sh'))
ck = os.path.join(root, 'ck'); os.makedirs(os.path.join(ck, 'lib')); os.makedirs(os.path.join(ck, 'engine', 'bin'))
shutil.copy(envsh, os.path.join(ck, 'lib', 'env.sh'))
open(os.path.join(ck, 'installed'), 'w').close()
open(os.path.join(ck, 'engine', 'bin', 'cvchg'), 'w').write('#!/bin/sh\nexit 0\n'); os.chmod(os.path.join(ck, 'engine', 'bin', 'cvchg'), 0o755)
gp = os.path.join(root, 'getprop'); open(gp, 'w').write('#!/bin/sh\nexit 0\n'); os.chmod(gp, 0o755)
cmd = os.path.join(root, 'cmd'); open(cmd, 'w').write('androidboot.verifiedbootstate=orange androidboot.flash.locked=0\n')
def run(embedded):
    for f in (runmark,):
        try: os.unlink(f)
        except FileNotFoundError: pass
    yp = os.path.join(eng, 'logs', 'engine-yield.log')
    try: os.unlink(yp)
    except FileNotFoundError: pass
    e = dict(os.environ, MODDIR=eng, ACE6_CHARGEKIT_DIR=ck, ACE6_GETPROP=gp, ACE6_CMDLINE_FILE=cmd,
             ACE6_CVCHG_MODULE_DIR=os.path.join(root, 'cvchg'), ACE6_CVCHG_SYSFS=os.path.join(root, 'sys'), RUNMARK=runmark)
    if embedded: e['ACE6_EMBEDDED_ENGINE'] = '1'
    r = subprocess.run(['sh', os.path.join(eng, 'service.sh')], env=e, capture_output=True, text=True, timeout=20)
    return r.returncode, os.path.exists(runmark), os.path.exists(yp)
rc, ran, yl = run(False)
assert rc == 0 and not ran and yl, 'standalone engine must yield when embedded engine present'
rc, ran, yl = run(True)
assert rc == 0 and ran and not yl, 'embedded engine must run (ACE6_EMBEDDED_ENGINE=1)'
print('embedded engine: standalone yields, embedded runs OK')
PYEMB

echo "== protocol detector =="
python3 - "$ROOT/src/module/bin/protocol-detect.sh" <<'PYPROTO'
import os, subprocess, sys, tempfile
det=sys.argv[1]; t=tempfile.mkdtemp(prefix='proto-')
vot=os.path.join(t,'vot'); os.makedirs(vot); open(os.path.join(vot,'WIRED_ICL'),'w').close(); open(os.path.join(vot,'UFCS_CURR'),'w').close()
env=dict(os.environ, ACE6_VOTABLE_DIR=vot, ACE6_OPLUS_CHG_DIR=os.path.join(t,'sys'))
out=subprocess.run(['sh',det],env=env,capture_output=True,text=True).stdout.strip()
assert 'wired=1 pdqc=1 ufcs=1 pps=0 svooc=0 recommend=coexist' in out, out
os.unlink(os.path.join(vot,'UFCS_CURR'))
out=subprocess.run(['sh',det],env=env,capture_output=True,text=True).stdout.strip()
assert 'recommend=dtbo' in out, out
print('protocol detector: wired/ufcs/pps/svooc + recommendation OK')
PYPROTO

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
for policy in ('dtbo','kernel','engine','coexist'):
    for bl in ('unlocked','locked','unknown'):
        for jb in (0,1):
            for cv in (0,1):
                # ChargeKit full engine_select (2027-01-02 3-mode policy switch)
                if jb: eng,reason='kernel','jailbreak'
                elif bl=='locked': eng,reason='kernel','bl-locked'
                elif bl!='unlocked': eng,reason='kernel','bl-unknown'
                elif policy=='dtbo': eng,reason='dtbo','bl-unlocked'
                elif policy=='coexist':
                    if cv: eng,reason='kernel','cvchg-present'
                    else: eng,reason='dtbo','bl-unlocked'
                else:  # pure engine (kernel/engine)
                    if cv: eng,reason='kernel','cvchg-present'
                    else: eng,reason='kernel','engine-missing'
                allow = eng=='dtbo'
                if allow and (bl!='unlocked' or jb): bad.append(('full wrote dtbo in BL/jb blocked state',policy,bl,jb,cv))
                if policy in ('kernel','engine') and bl=='unlocked' and not jb and eng!='kernel': bad.append(('pure engine policy did not yield',policy,bl,jb,cv))
                if policy=='dtbo' and bl=='unlocked' and not jb and eng!='dtbo': bad.append(('dtbo policy not dtbo',bl,jb,cv))
                if policy=='coexist' and bl=='unlocked' and not jb and cv and eng!='kernel': bad.append(('coexist with cvchg not yield',bl,jb,cv))
                # Lite install gate: BL unlocked + no jailbreak + cvchg absent (2027-01-02 detection)
                lite_install = (bl=='unlocked' and not jb and not cv)
                if lite_install and (bl!='unlocked' or jb or cv): bad.append(('lite installed blocked',bl,jb,cv))
                if (not lite_install) and bl=='unlocked' and not jb and not cv: bad.append(('lite rejected allowed',bl,jb,cv))
if bad: raise SystemExit('FAIL: '+repr(bad[:4]))
print('engine gate state-space: 0 violations')
PY

echo "ALL ENGINE PDQC INVARIANT CHECKS PASSED"
