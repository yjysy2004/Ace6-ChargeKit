#!/bin/sh
# PPS host validation: static rule constraints + WebUI dmesg parser fixtures.
# NOTE: APDO/kernel request path and real charger tests are SKIPPED here (device required).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
fail=0; pass=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }

python3 - "$ROOT/src/module/profiles/PLQ110.rule" <<'PY' || fail=1
import re, sys
from pathlib import Path
p = Path(sys.argv[1]); t = p.read_text()
def sec(name):
    m = re.search(r"^\[" + re.escape(name) + r"\]\n(.*?)(?=^\[|\Z)", t, re.M | re.S)
    assert m, "missing section " + name
    return m.group(1)
u = sec("ufcs120_pps65"); pd = sec("pdqc_27w")
def must(x, msg):
    assert x, msg
# Ace6 PPS stays at factory 55W/5A: no PPS node overrides, PPS tag 55W
must("node     &oplus_pps_charge" not in u, "PPS node must not be overridden")
must("pps_" not in u, "PPS override fields must be gone")
must("protocol_list = <0x04 0x78 0x03 0x78 0x02 0x37 0x01 0x1b 0x05 0x1b>" in u, "PPS tag 55W; UFCS/PD/QC pairs unchanged")
must("0x02 0x78" not in u, "PPS 120W tag must be gone")
must("target_vbus" not in u and "pps_max_volt" not in u, "11V cap is factory DTSI/driver; do not invent/override")
# UFCS / PD / QC must be untouched
must("node     &oplus_ufcs_charge" in u and "curr_max_ma = <10950>" in u and "ufcs_strategy_normal_current = <10950>" in u, "UFCS current unchanged")
must("pd-iclmax-ma = <3000>" in pd and "qc-iclmax-ma = <3000>" in pd, "PD/QC current unchanged")
must("input-power-mw = <2500 2500 7500 10000 15000 27000 27000>" in pd, "PD/QC power table unchanged")
must("protocol_list" not in pd, "PD/QC must not override shared protocol_list")
print("PPS 55W / UFCS static constraints: OK")
PY
[ "$fail" -eq 0 ] && ok || bad "PPS static constraints"

# Extract ppsDiag() from app.js and run parser fixtures under Node (no DOM needed)
if command -v node >/dev/null 2>&1; then
node - "$ROOT/src/module/webroot/app.js" <<'JS' || fail=1
const fs = require('fs'), vm = require('vm');
const src = fs.readFileSync(process.argv[2], 'utf8');
const start = src.indexOf('function ppsDiag');
if (start < 0) { console.error('ppsDiag missing'); process.exit(1); }
let i = src.indexOf('{', start), depth = 0, end = -1;
for (; i < src.length; i++) {
  if (src[i] === '{') depth++;
  else if (src[i] === '}') { depth--; if (depth === 0) { end = i + 1; break; } }
}
if (end < 0) { console.error('ppsDiag brace mismatch'); process.exit(1); }
const ctx = {}; vm.createContext(ctx);
vm.runInContext(src.slice(start, end) + ';globalThis.__pps = ppsDiag;', ctx);
const assert = require('assert');
const log1 = [
  'pdo[3]: voltage[3300-5900mV,  max current[3000mA]',
  'pdo[4]: voltage[3300-11000mV,  max current[1800mA]',
  'adapter max_curr = 1800',
  'cp_vin=7461, target_vbus=7900, update_size=200, req_vol=7700',
  'Itarget=1800'
].join('|');
const d1 = ctx.__pps({ pps_log: log1 });
assert.strictEqual(d1.list.length, 2);
assert.strictEqual(d1.chosen.i, 4);
assert.strictEqual(d1.adapter, 1800);
assert.strictEqual(d1.reqVol, 7700);
assert.strictEqual(d1.itarget, 1800);
assert(d1.reqVol <= 11000, 'request voltage must be <= 11000mV');
// APDO where 20V PDO has higher current than 11V PDO: selection is by current among PDOs covering 11V; driver still caps request voltage at 11000.
const log2 = [
  'pdo[4]: voltage[3300-11000mV,  max current[3000mA]',
  'pdo[5]: voltage[3300-20000mV,  max current[5000mA]',
  'adapter max_curr = 5000',
  'req_vol=11000'
].join('|');
const d2 = ctx.__pps({ pps_log: log2 });
assert.strictEqual(d2.chosen.i, 5);
assert.strictEqual(d2.adapter, 5000);
assert.strictEqual(d2.reqVol, 11000);
// No APDO / no request -> parser returns empty; UI is responsible for UNKNOWN.
const d3 = ctx.__pps({ pps_log: '' });
assert.strictEqual(d3.list.length, 0);
assert.strictEqual(d3.chosen, null);
assert.strictEqual(d3.reqVol, null);
console.log('PPS/APDO parser fixtures: OK');
JS
[ "$fail" -eq 0 ] && ok || bad "PPS/APDO parser fixtures"
else
  echo "SKIPPED: node parser fixtures (node not installed)"
fi

echo "SKIPPED: kernel APDO/request-path real-device tests (requires PLQ110 + supported PPS charger)"
echo "SKIPPED: 11V cap real-device boundary test (factory DTSI target_vbus_mv=11000 + driver clamp verified by source audit only)"
echo "PPS host simulation: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
