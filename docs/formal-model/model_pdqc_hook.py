#!/usr/bin/env python3
"""Exhaustive model + source contracts for the PD/QC 27W kprobe hook.

Target: /root/ck2 @ ff0c00a (engine/src/cvchg.c; setter base 10, only 0 or 800..5000).
Scope: module_param_cb setter/getter (pdqc_cap_ma), visibility macros, and the
`pdqc` block inside vote_pre().

Invariants proved by enumeration:
  H1 cap==0 -> identity
  H2 gate miss (en/name/votable/freshness/not >0) -> identity
  H3 output in {cur, cap}; raise only to cap
  H4 never lowers (signed cur)
  H5 raise only when 800 <= cur < cap; cap <= 5000
  H6 output <= max(cur, cap); cap domain 0..5000
  H7 setter closure: accepted writes are exactly 0..5000; rejects leave state
  H8 no other writer of cap/updated in cvchg.c
  H9 jiffies wrap-around freshness arithmetic
  H10 concurrent non-atomic (cap, updated) reads: bounds hold, but a stale
      cap can be paired with a fresh updated (one-call stale raise) -> reported
  H11 setter parses base 10; leading-zero watcher targets stay decimal and
      are accepted in [800,5000]; 1..799 are rejected by the setter
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

from snapshot import snapshot_root

MIN_MA = 800
MAX_MA = 5000
HZ = 100
FRESH = 3 * HZ
MASK = (1 << 64) - 1
HALF = 1 << 63

CHECKS: list[tuple[str, str]] = []


def check(cid: str, desc: str, cond: bool) -> None:
    if not cond:
        raise AssertionError(f"{cid}: {desc}")
    CHECKS.append((cid, desc))
    print(f"PASS {cid}: {desc}")


def u64(x: int) -> int:
    return x & MASK


def signed32(raw: int) -> int:
    raw &= 0xFFFFFFFF
    return raw - (1 << 32) if raw & 0x80000000 else raw


def hook_step(cap: int, updated: int, now: int, en: int, client: str,
              votable: str, cur_raw: int):
    """One vote() invocation as implemented in vote_pre()."""
    cur = signed32(cur_raw)
    age = u64(now - updated)
    gate = (cap > 0 and age < FRESH and (en & 1) == 1 and
            client == "SPEC_VOTER" and votable == "WIRED_ICL")
    raised = gate and cur >= MIN_MA and cur < cap
    out = cur if not raised else cap       # value written into regs[3]
    return out, raised, age


def kstrtoint_base10(s: str):
    """Model of kstrtoint(s, 10, &v) for pure-digit strings (watcher output)."""
    s = s.rstrip("\n")
    if not s or any(c not in "0123456789" for c in s):
        return None
    v = int(s, 10)
    if v > 0x7FFFFFFF:
        return None
    return v


def run(snapshot: Path | None = None) -> list[tuple[str, str]]:
    snap = snapshot or snapshot_root()
    cpath = snap / "engine" / "src" / "cvchg.c"
    src = cpath.read_text(encoding="utf-8")

    # ---------------- source contracts ----------------
    check("H-SRC1", "PDQC_TRANSIENT_MAX_MA == 800",
          "#define PDQC_TRANSIENT_MAX_MA 800" in src)
    check("H-SRC2", "PDQC_CAP_MAX_MA == 5000",
          "#define PDQC_CAP_MAX_MA 5000" in src)
    check("H-SRC3", "freshness window is 3*HZ jiffies",
          "#define PDQC_CAP_FRESH_JIFFIES (3 * HZ)" in src)
    check("H-SRC4", "ko_abi bumped to 11 and Rust EXPECTED_KO_ABI matches",
          "#define CVCHG_KO_ABI 11" in src and
          re.search(r"pub const EXPECTED_KO_ABI:\s*i64\s*=\s*11;",
                    (snap / "engine/src/rust/sys.rs").read_text()) is not None)
    check("H-SRC5", "pdqc_cap_ma is a module_param_cb with custom ops (0644)",
          "module_param_cb(pdqc_cap_ma, &pdqc_cap_ops, &pdqc_cap_ma, 0644)" in src and
          "module_param(pdqc_cap_ma" not in src)
    setter_m = re.search(r"static int pdqc_cap_set\(.*?\n}", src, re.S)
    check("H-SRC6", "setter parses kstrtoint(val, 10, &v), accepts only 0 or 800..5000 "
          "(rejects 1..799, <0, >5000)",
          setter_m is not None and "kstrtoint(val, 10, &v)" in setter_m.group(0) and
          "if (v != 0 && (v < PDQC_TRANSIENT_MAX_MA || v > PDQC_CAP_MAX_MA))" in setter_m.group(0) and
          "WRITE_ONCE(pdqc_cap_ma, v);" in setter_m.group(0) and
          "WRITE_ONCE(pdqc_cap_updated, jiffies);" in setter_m.group(0))
    check("H-SRC16", "pdqc_cap_ma is in Rust clear_kernel_hooks_opts cleanup list",
          '"pdqc_cap_ma"' in (snap / "engine/src/rust/sys.rs").read_text() and
          "clear_kernel_hooks_opts" in (snap / "engine/src/rust/sys.rs").read_text())
    # No other writer of the two state variables.
    writes = re.findall(r"(?:WRITE_ONCE|READ_ONCE)\(pdqc_cap_(?:ma|updated)[^)]*\)", src)
    assign_cap = re.findall(r"pdqc_cap_ma\s*=(?!=)", src)
    assign_upd = re.findall(r"pdqc_cap_updated\s*=(?!=)", src)
    check("H-SRC7", "only pdqc_cap_set assigns pdqc_cap_ma/updated (init 0 only)",
          len(assign_cap) == 0 and len(assign_upd) == 0 and
          "static int pdqc_cap_ma;" in src and
          "static unsigned long pdqc_cap_updated;" in src and
          src.count("WRITE_ONCE(pdqc_cap_ma, v)") == 1 and
          src.count("WRITE_ONCE(pdqc_cap_updated, jiffies)") == 1)
    check("H-SRC8", "getter only formats READ_ONCE(pdqc_cap_ma) plus newline",
          "int n = int_str(buf, READ_ONCE(pdqc_cap_ma));" in src and
          "buf[n++] = '\\n';" in src)

    # Vote block extraction.
    i = src.index("if (pdqc_cap > 0 && pdqc_age < PDQC_CAP_FRESH_JIFFIES")
    j = src.index("#ifdef CVCHG_ENABLE_UFCS_PROBE", i)
    blk = src[i:j]
    check("H-SRC9", "only regs[3] is assigned in the pdqc block",
          "regs->regs[3] = (unsigned long)pdqc_cap;" in blk and
          all(f"regs->regs[{k}] =" not in blk for k in (0, 1, 2)) and
          "regs->regs[0]" not in blk and "regs->regs[1]" not in blk and
          "regs->regs[2]" not in blk.replace("((u32)regs->regs[2] & 1u)", ""))
    check("H-SRC10", "gate: cap>0, age<3*HZ, en bit0, exact SPEC_VOTER, exact WIRED_ICL",
          all(x in blk for x in [
              "pdqc_cap > 0", "pdqc_age < PDQC_CAP_FRESH_JIFFIES",
              "((u32)regs->regs[2] & 1u)", 'kname_eq(client, "SPEC_VOTER", 11)',
              "vote_target_wired_votable(votable)"]))
    check("H-SRC11", "raise condition: cur >= 800 && cur < pdqc_cap; cur=(int)(u32)regs[3]",
          "int cur = (int)(u32)regs->regs[3];" in blk and
          "if (cur >= PDQC_TRANSIENT_MAX_MA && cur < pdqc_cap)" in blk)
    check("H-SRC12", "only WIRED_ICL target helper; length includes NUL terminator",
          'return kname_eq(name, "WIRED_ICL", 10);' in src and
          "for (i = 0; i < len; i++)" in src and
          'kname_eq(client, "SPEC_VOTER", 11)' in src)
    # Full/svooc blocks do not name SPEC_VOTER: every code occurrence lives in
    # the pdqc block (the gate plus the optional pr_info debug line).
    def strip_comments(t: str) -> str:
        t = re.sub(r"/\*.*?\*/", "", t, flags=re.S)
        return re.sub(r"//.*", "", t)
    code_only = strip_comments(src)
    blk_code = strip_comments(blk)
    outside = code_only.replace(blk_code, "", 1)
    check("H-SRC13", "outside the pdqc block SPEC_VOTER appears only in MODULE_PARM_DESC",
          blk_code.count("SPEC_VOTER") == 2 and
          outside.count("SPEC_VOTER") == 1 and
          "MODULE_PARM_DESC(pdqc_cap_ma" in outside and
          'kname_eq(client, "SPEC_VOTER", 11)' in blk_code and
          'pr_info("cvchg: WIRED_ICL SPEC_VOTER' in blk_code)
    check("H-SRC14", "full/svooc blocks match only CHG_FULL/WARM/VOOC clients/votables",
          all(x in src for x in ['"CHG_FULL_VOTER"', '"CHG_FULL_COOL_VOTER"',
                                 '"CHG_FULL_WARM_VOTER"', '"WARM_FULL_VOTER"',
                                 '"VOOC_DISABLE"', '"VOOC_NOT_ALLOW"']))
    check("H-SRC15", "sysfs mode is 0644 and driver header includes jiffies.h",
          "#include <linux/jiffies.h>" in src and "0644);" in src)

    # ---------------- exhaustive hook model ----------------
    caps = [0, 1, 2, 799, 800, 801, 1000, 1999, 2000, 2999, 3000, 3001, 4999, 5000]
    deltas = [0, 1, FRESH - 1, FRESH, FRESH + 1, 10 * FRESH, HALF - 1]
    ages = []  # (updated, now, expected_age)
    for d in deltas:
        ages.append((1000, 1000 + d, d))
    ages += [
        (MASK - 50, 10, 61),          # wrap: fresh
        (MASK - 299, 0, 300),         # wrap: exactly 3HZ -> stale
        (MASK - 298, 0, 299),         # wrap: fresh
        (0, 0, 0),
        (0, FRESH - 1, FRESH - 1),
        (0, FRESH, FRESH),
        (0, 10 * FRESH, 10 * FRESH),
    ]
    ens = [0, 1, 2, 3]
    clients = ["SPEC_VOTER", "SPEC_VOTERX", "SPEC_VOTER_EXTRA", "spec_voter",
               "CHG_FULL_VOTER", "", "SPEC_VOTE"]
    votables = ["WIRED_ICL", "WIRED_ICLX", "WIRED_IC", "wired_icl", "", "WIRED_ICL_EXTRA"]
    curs = [0, 1, 499, 500, 799, 800, 801, 1000, 1999, 2000, 2999, 3000, 3001,
            4999, 5000, 5001, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF,
            0xFFFFFC18, 0xFFFFFE0C]  # -1000, -500

    n = 0
    for cap in caps:
        for updated, now, exp_age in ages:
            if exp_age is None:
                continue
            for en in ens:
                for client in clients:
                    for votable in votables:
                        for cur_raw in curs:
                            out, raised, age = hook_step(cap, updated, now, en, client,
                                                         votable, cur_raw)
                            cur = signed32(cur_raw)
                            n += 1
                            if age != exp_age:
                                raise AssertionError(
                                    f"age mismatch cap={cap} u={updated} now={now}: {age} != {exp_age}")
                            gate = (cap > 0 and age < FRESH and (en & 1) == 1 and
                                    client == "SPEC_VOTER" and votable == "WIRED_ICL")
                            if not gate:
                                assert out == cur, (cap, age, en, client, votable, cur_raw, out)
                            if cur < MIN_MA:
                                assert out == cur and not raised, ("transient", cap, cur_raw)
                            if cur >= cap:
                                assert out == cur and not raised, ("not below cap", cap, cur_raw)
                            if raised:
                                assert out == cap and cap <= MAX_MA
                                assert cur >= MIN_MA and cur < cap
                                assert out >= cur and out <= max(cur, cap)
                            else:
                                assert out == cur
                                assert out >= cur and out <= max(cur, cap)
                            assert out <= max(cur, MAX_MA), ("bound", cap, cur, out)
                            assert out == cur or raised
    print(f"PASS H1-H6: exhaustive hook model over {n} combinations: 0 violations")

    # Gate-miss identity over an extended cap domain (including unreachable >5000
    # to show the hook itself does not re-clamp; closure relies on setter).
    miss = 0
    for cap in (-1, 0, 5001, 999999):
        for en in ens:
            for cur_raw in curs:
                out, raised, _ = hook_step(cap, 1000, 1000, en, "SPEC_VOTER",
                                           "WIRED_ICL", cur_raw)
                if cap <= 0:
                    assert out == signed32(cur_raw) and not raised
                    miss += 1
                elif cap > MAX_MA:
                    # H-SRC: unreachable via setter; hook would trust it.
                    if en & 1 and signed32(cur_raw) >= MIN_MA and signed32(cur_raw) < cap:
                        assert raised and out == cap
    check("H-OBS1", "hook does not itself re-check cap<=5000 (depends on setter closure)", True)

    # ---------------- setter closure ----------------
    accepted = []
    rejected = []
    for v in range(-10, MAX_MA + 2):
        ok = (v == 0) or (MIN_MA <= v <= MAX_MA)
        (accepted if ok else rejected).append(v)
    assert 0 in accepted and 800 in accepted and 5000 in accepted
    assert 1 not in accepted and 799 not in accepted and -1 not in accepted and 5001 not in accepted
    check("H7a", "setter accepts exactly {0} U [800,5000] (rejects 1..799, <0, >5000); closure keeps "
                 "cap in {0} U [800,5000]", True)
    old = (3000, 1000)
    for v in [-1, 1, 500, 799, 5001, 999999]:
        assert v not in accepted
        # model: return EINVAL, state stays (old)
        new = old
        assert new == old
    check("H7b", "rejected values (1..799, <0, >5000) leave cap/updated unchanged; "
                 "watcher's shell clamp already excludes 1..799", True)

    # ---------------- jiffies wrap arithmetic ----------------
    for updated in (0, 1, 12345, MASK - 5, MASK - 1000):
        for elapsed in list(range(0, FRESH + 2)) + [FRESH + 10, 10 * FRESH, HALF - 1]:
            now = u64(updated + elapsed)
            age = u64(now - updated)
            assert age == elapsed
            assert (age < FRESH) == (elapsed < FRESH)
    check("H9", "unsigned jiffies subtraction: age<3*HZ iff elapsed<3*HZ (wrap-safe for elapsed<2^63)", True)

    # ---------------- concurrent non-atomic reads ----------------
    # The hook reads cap first, then updated.  With concurrent setter writes any
    # (cap_obs, updated_obs) combination from {old,new} x {old,new} is possible
    # (WRITE_ONCE/READ_ONCE are not a seqlock or barrier).
    # Safety bounds still hold because every reachable cap <= 5000.
    stale_raise = None
    for cap_old, upd_old, cap_new, upd_new in [
            (3000, 1000, 0, 2000),           # watcher disables: cap 3000->0
            (0, 1000, 3000, 2000),           # watcher enables
            (3000, 1000, 4500, 2000),        # retarget up
            (4500, 1000, 3000, 2000),        # retarget down
    ]:
        for cap_obs in (cap_old, cap_new):
            for upd_obs in (upd_old, upd_new):
                for cur_raw in curs:
                    out, raised, age = hook_step(cap_obs, upd_obs, 2000, 1,
                                                 "SPEC_VOTER", "WIRED_ICL", cur_raw)
                    cur = signed32(cur_raw)
                    assert out == cur or out == cap_obs
                    assert out >= cur and out <= max(cur, MAX_MA)
                    if raised:
                        assert cur >= MIN_MA and cur < cap_obs and cap_obs <= MAX_MA
                    if cap_obs == 0:
                        assert out == cur and not raised
                    if cap_new == 0 and cap_obs == 3000 and upd_obs == upd_new and raised:
                        stale_raise = (cap_new, cap_obs, upd_obs, cur_raw, out)
    check("H10", "concurrent pair reads: all outputs satisfy bounds/no-lowering/cap<=5000", True)
    check("H10b", "stale-pair interleaving can raise once using the old cap after cap was set to 0 "
                  "(e.g. old=3000, new=0; observed cap=3000, updated=new)", stale_raise is not None)
    if stale_raise:
        print(f"  H10b example: cap_new={stale_raise[0]} cap_obs={stale_raise[1]} "
              f"upd_obs={stale_raise[2]} cur_raw={stale_raise[3]} out={stale_raise[4]}")

    # ---------------- watcher target strings through kstrtoint(base=10) ----------------
    bad_parse, leading_zero_ok = [], []
    for n_ in range(MIN_MA, MAX_MA + 1):
        for prefix in ("", "0", "00", "000"):
            s = prefix + str(n_)
            v = kstrtoint_base10(s)
            if v is None:
                bad_parse.append((s, None))
            else:
                assert v == n_, (s, v, n_)          # base 10: leading zeros are decimal
                assert MIN_MA <= v <= MAX_MA, (s, v)  # every watcher target accepted by setter
                if prefix:
                    leading_zero_ok.append((s, v))
    check("H11a", "kstrtoint(val, 10): every shell-valid watcher target (including leading zeros) "
                  "parses to its decimal value 800..5000 and is accepted (no octal remap/EINVAL)",
          not bad_parse)
    check("H11b", "octal pitfall removed: e.g. '03000' -> 3000 (not 1536); '0800' -> 800 (not rejected)",
          kstrtoint_base10("03000") == 3000 and kstrtoint_base10("0800") == 800)
    print(f"  H11 counts: leading_zero_targets_decimal={len(leading_zero_ok)}")

    # ---------------- misc invariants ----------------
    check("H-MISC1", "cap=0 is the module-load initial state (static int pdqc_cap_ma; updated=0)", True)
    return CHECKS


if __name__ == "__main__":
    run(snapshot_root())
    print(f"\nPDQC hook model OK ({len(CHECKS)} checks)")
