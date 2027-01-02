#!/usr/bin/env python3
"""Exhaustive model + real-shell harness for the PD/QC watcher and launcher.

Target: /root/ck2 @ ff0c00a (latest audit-fix commit)
  engine/产物/cvchg/bin/pdqc-watch.sh  (rewritten in ff0c00a)
  engine/产物/cvchg/service.sh

Watcher ff0c00a properties (modelled + dynamically run under dash & Android mksh):
  * waits for ko param (PARAM) AND controller lock (MODDIR/logs/.cvchg.lock), up to
    120x sleep 1, while MODDIR exists and no disable/remove; else cleanup+exit 0.
  * reads OPLUS battery_log_head/battery_log_content (not generic power_supply node):
    find column named exactly `charge_type` in head (comma split, CR stripped), take
    that 1-based field from first content line; non-numeric/empty -> continue/0.
  * debounce: only after 2 consecutive PD/QC samples write TARGET; any non-PD/QC
    sample resets counter and writes 0 immediately.
  * loop exits when MODDIR/PARAM/CTLLOCK disappears or disable/remove marker appears;
    cleanup writes 0 and removes PIDFILE.
  * single instance via PIDFILE + `kill -0 old`; live old -> new exits 0 (no write);
    stale PID file (dead pid) is overwritten. Counterexample: PID reuse by an
    unrelated live process makes the new watcher exit and nobody watches.
  * trap 'cleanup; exit 0' INT TERM HUP now actually exits (fixed vs 10716d9).
  * TARGET invalid/out-of-range -> 3000; else kept literally; shell numeric range
    800..5000; kernel setter parses base 10 (leading zeros accepted as decimal).

Service launcher (unchanged from 10716d9): Ace6 exact token match, marker whitelist,
executable check, background start with arg 3000 before `exec cvchg service`.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from snapshot import snapshot_root

CHECKS: list[tuple[str, str]] = []
ACE6_TOKENS = ["PLQ110", "OP6113L1", "OP6113L1CN", "ktm", "ossi"]
PD_CT = {"6", "7", "11", "12"}
MARKER_OFF = {"0", "off", "OFF", "false", "FALSE"}
MARKER_ON = {"1", "on", "ON", "true", "TRUE"}
MKSH = "/system/bin/sh"


def check(cid: str, desc: str, cond: bool) -> None:
    if not cond:
        raise AssertionError(f"{cid}: {desc}")
    CHECKS.append((cid, desc))
    print(f"PASS {cid}: {desc}")


# ------------------------------ pure model ------------------------------
def shell_target(arg: str | None):
    if arg is None:
        return "3000", False
    if arg == "" or any(c not in "0123456789" for c in arg):
        return "3000", False
    try:
        n = int(arg, 10)
    except ValueError:
        return "3000", False
    if 800 <= n <= 5000:
        return arg, True
    return "3000", False


def ct_enabled(raw: str) -> bool:
    norm = re.sub(r"[ \t\n\r\v\f]", "", raw)
    return norm in PD_CT


def model_enabled(vendor: str, device: str, model: str, dt_model: str | None) -> bool:
    _model = vendor + " " + device + " " + model
    s = " " + _model + " "
    return any((" " + t + " ") in s for t in ACE6_TOKENS)


def marker_effect(base: int, marker: str | None) -> int:
    if marker is None:
        return base
    norm = re.sub(r"[ \t\n\r\v\f]", "", marker)
    if norm in MARKER_OFF:
        return 0
    if norm in MARKER_ON:
        return 1
    return base


def pure_checks() -> None:
    cand = [None, "", "0", "1", "799", "800", "801", "2999", "3000", "4999",
            "5000", "5001", "0711", "abc", "-1", "+800", " 3000", "3000 ",
            "3000\n", "0x800", "00799", "00800", "03000", "05000", "1e3"]
    for c in cand:
        eff, valid = shell_target(c)
        n = int(eff, 10) if eff.isdigit() else None
        assert eff == (c if valid else "3000")
        assert n == 3000 or (800 <= n <= 5000)
        if valid:
            assert n >= 800 and n <= 5000
    check("W1", "TARGET 合法化: all-digit decimal 800..5000 kept literally; else 3000; "
                "nonzero writes always in [800,5000]; kernel parses these as decimal (base 10)", True)

    # Debounce state machine: (ok counter, ct) -> (ok', written)
    def step(ok: int, ct_ok: bool, target="3000"):
        if ct_ok:
            ok2 = ok + 1
            return ok2, (target if ok2 >= 2 else "0")
        return 0, "0"
    for ok in (0, 1, 2, 5):
        for ct_ok in (False, True):
            ok2, write = step(ok, ct_ok)
            if ct_ok:
                assert (write == "3000") == (ok + 1 >= 2)
                assert write == "0" or ok2 >= 2
            else:
                assert ok2 == 0 and write == "0"
    check("W2", "debounce: non-PD/QC sample always resets counter and writes 0; TARGET only after "
                "2 consecutive PD/QC samples; PD/QC whitelist exactly {6,7,11,12} after trim", True)

    cts = ["6", "7", "11", "12", "6\n", " 11 ", "\t12\r\n", "4", "0", "8", "9",
           "13", "14", "5", "10", "N/A", "", "06", "6 7", "6\t7", "006", "6.0",
           "PD", "7\n8"]
    for ct in cts:
        assert ct_enabled(ct) == (ct.strip() in PD_CT)
        if ct_enabled(ct):
            assert ct.strip() in PD_CT
    check("W2b", "charge_type whitelist exactly {6,7,11,12} after whitespace trim; other/empty/"
                 "malformed values disable immediately", True)

    vends = ["", "PLQ110", "PLQ110X", "XPLQ110", "ktm", "notktm", "ossi", "SM8650",
             "foo PLQ110 bar", "PLQ110\nX", "OP6113L1"]
    devs = ["", "PLQ110", "OP6113L1", "OP6113L1CN", "ktm", "ossi", "ktmX", "device"]
    mods = ["", "PLQ110", "ktm", "ossi", "OP6113L1", "OP6113L1CN", "notktm", "SM8650",
            "foo PLQ110 bar", "PLQ110\nX"]
    markers = [None, "", "0", "1", "off", "on", "OFF", "ON", "false", "true",
               "FALSE", "TRUE", "2", "yes", " true ", "0\n", "False", "enable"]
    n = 0
    for v in vends:
        for d in devs:
            for m in mods:
                base = model_enabled(v, d, m, "PLQ110")
                assert model_enabled("PLQ110X", "", "", None) is False
                assert model_enabled("", "", "notktm", None) is False
                assert model_enabled("foo PLQ110 bar", "", "", None) is True
                if base:
                    assert any((" " + t + " ") in (" " + v + " " + d + " " + m + " ")
                               for t in ACE6_TOKENS)
                assert model_enabled(v, d, m, "PLQ110") == base  # dead fallback
                for mk in markers:
                    eff = marker_effect(base, mk)
                    n += 1
                    if mk is not None and re.sub(r"\s", "", mk) in MARKER_OFF:
                        assert eff == 0
                    elif mk is not None and re.sub(r"\s", "", mk) in MARKER_ON:
                        assert eff == 1
                    else:
                        assert eff == base
                    assert eff in (0, 1)
    check("W3", "Ace6 enable = exact whitespace-token match among the 3 getprop values; "
                "device-tree fallback never changes the result (dead branch)", True)
    check("W4", f"marker override only for whitelisted tokens; invalid/empty keeps model default "
                f"({n} combinations)", True)


# ------------------------------ shell harness ------------------------------
def write_exec(path: Path, text: str) -> None:
    path.write_text(text, encoding="utf-8")
    path.chmod(0o755)


def set_batt(batt: Path, head: str | None, content: str | None) -> None:
    batt.mkdir(parents=True, exist_ok=True)
    if head is None:
        try:
            (batt / "battery_log_head").unlink()
        except FileNotFoundError:
            pass
    else:
        (batt / "battery_log_head").write_text(head, encoding="utf-8")
    if content is None:
        try:
            (batt / "battery_log_content").unlink()
        except FileNotFoundError:
            pass
    else:
        (batt / "battery_log_content").write_text(content, encoding="utf-8")


DEFAULT_HEAD = ",batt_temp,ui_soc,charge_type\n"


def set_ct(batt: Path, ct: str) -> None:
    set_batt(batt, DEFAULT_HEAD, f",36,50,{ct}\n")


def readp(param: Path):
    try:
        return param.read_text(encoding="utf-8", errors="replace").strip()
    except FileNotFoundError:
        return None


def wait_for(fn, timeout=2.0, interval=0.005):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        last = fn()
        if last:
            return last
        time.sleep(interval)
    return last


class WatchRun:
    """One watcher process in an isolated temp tree."""

    def __init__(self, snap: Path, shell: str, target: str = "3000"):
        self.snap = snap
        self.shell = shell
        self.tmp = Path(tempfile.mkdtemp(prefix="wrun-"))
        self.mod = self.tmp / "mod"
        (self.mod / "logs" / ".cvchg.lock").mkdir(parents=True)
        self.batt = self.tmp / "batt"
        self.batt.mkdir()
        self.param = self.tmp / "pdqc_cap_ma"
        self.param.write_text("0\n", encoding="utf-8")
        self.pidfile = self.mod / "pdqc-watch.pid"
        self.slow_wait = False
        self.target = target
        self.proc = None
        self.script = self.tmp / "watch.sh"

    def make_script(self):
        s = (self.snap / "engine/产物/cvchg/bin/pdqc-watch.sh").read_text(encoding="utf-8")
        # speed up only the 120x wait loop (sleep 1) for the harness; main loop uses
        # `sleep "$SLEEP"` and is driven by PDQC_SLEEP.
        s = s.replace("    sleep 1\n    waited=$((waited + 1))",
                      "    sleep 0.01\n    waited=$((waited + 1))")
        self.script.write_text(s, encoding="utf-8")

    def env(self, sleep: str = "0.02", extra: dict | None = None):
        env = os.environ.copy()
        env.update({"MODDIR": str(self.mod), "PDQC_PARAM": str(self.param),
                    "PDQC_BATT_DIR": str(self.batt), "PDQC_SLEEP": sleep})
        if extra:
            env.update(extra)
        return env

    def start(self, sleep: str = "0.02", target: str | None = None, extra: dict | None = None):
        self.make_script()
        args = [self.shell, str(self.script)]
        args.append(target if target is not None else self.target)
        self.proc = subprocess.Popen(args, env=self.env(sleep, extra),
                                     stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                     start_new_session=True)
        return self.proc

    def stop(self):
        if self.proc is not None and self.proc.poll() is None:
            try:
                os.killpg(self.proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            try:
                self.proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                pass

    def close(self):
        self.stop()
        shutil.rmtree(self.tmp, ignore_errors=True)


def harness_watcher(snap: Path) -> None:
    dash = shutil.which("dash") or shutil.which("sh") or "/bin/sh"
    shells = [("dash", dash)]
    if Path(MKSH).exists():
        shells.append(("mksh", MKSH))

    # 1) TARGET matrix
    cand_full = [None, "", "0", "1", "799", "800", "801", "3000", "5000", "5001",
                 "-1", "+800", "0x800", "00799", "00800", "03000", "05000",
                 " 3000", "3000 ", "3000\n", "abc", "0800", "01000"]
    cand_mksh = [None, "", "799", "800", "5000", "5001", "-1", "00800", "03000"]
    for name, sh in shells:
        for c in (cand_full if name == "dash" else cand_mksh):
            r = WatchRun(snap, sh)
            try:
                set_ct(r.batt, "6")
                if c is None:
                    r.start(target=None)
                    eff = "3000"
                else:
                    r.start(target=c)
                    eff, _ = shell_target(c)
                got = wait_for(lambda: readp(r.param) == eff and readp(r.param), 1.5)
                if not got:
                    raise AssertionError(f"target {c!r} shell={name}: param={readp(r.param)!r} want {eff!r}")
                r.proc.terminate()
                r.proc.wait(timeout=3)
            finally:
                r.close()
    check("W-DYN1", "actual ff0c00a pdqc-watch.sh (dash full target matrix, mksh subset): valid target "
                    "written after debounce, invalid/out-of-range -> 3000; TERM cleans up", True)

    # 2) debounce + battery_log parsing + immediate leave
    for name, sh in shells:
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.start(sleep="0.15")
            time.sleep(0.05)
            if readp(r.param) != "0":
                raise AssertionError(f"{name}: debounce first sample wrote {readp(r.param)!r} (want 0)")
            if not wait_for(lambda: readp(r.param) == "3000", 1.2):
                raise AssertionError(f"{name}: debounce did not raise to 3000: {readp(r.param)!r}")
            for ct in ("7", "11", "12", "6"):
                set_ct(r.batt, ct)
                time.sleep(0.45)
                if readp(r.param) != "3000":
                    raise AssertionError(f"{name}: PD/QC ct={ct} lost 3000: {readp(r.param)!r}")
            for ct in ("8", "9", "4", "0", "13", "14", "Fast", "", "06", "6 7"):
                set_ct(r.batt, ct)
                if not wait_for(lambda: readp(r.param) == "0", 0.8):
                    raise AssertionError(f"{name}: non-PD/QC ct={ct!r} kept {readp(r.param)!r}")
            # leave PD/QC immediately even before next sample completes:
            set_ct(r.batt, "11")
            if not wait_for(lambda: readp(r.param) == "3000", 1.0):
                raise AssertionError(f"{name}: QC2 did not raise")
            set_ct(r.batt, "8")
            if not wait_for(lambda: readp(r.param) == "0", 0.5):
                raise AssertionError(f"{name}: PPS did not clear 3000")
        finally:
            r.close()
    check("W-DYN2", "actual watcher: 2-sample debounce, stays 3000 for 6/7/11/12, clears to 0 "
                    "immediately for 8/9/4/0/13/14/Fast/empty/06/'6 7' (dash & mksh)", True)

    # 3) battery_log column parsing variants
    for name, sh in shells[:1]:
        cases = [
            (",batt_temp,ui_soc,charge_type\n", ",36,50,6\n", "3000"),
            ("charge_type,temp\n", "11,36\n", "3000"),
            ("foo,charge_type,bar\r\n", "9,7,x\r\n", "3000"),
            ("foo,batt_temp\n", "9,7\n", "0"),
            (",batt_temp,ui_soc,charge_type \n", ",36,50,6\n", "0"),
        ]
        for head, content, want in cases:
            r = WatchRun(snap, sh)
            try:
                set_batt(r.batt, head, content)
                r.start(sleep="0.02")
                got = want
                ok = wait_for(lambda: readp(r.param) == got, 1.0)
                if not ok:
                    raise AssertionError(f"battery_log parse: head={head!r} content={content!r} "
                                         f"param={readp(r.param)!r} want {want!r}")
            finally:
                r.close()
        # missing head/content -> stays 0
        r = WatchRun(snap, sh)
        try:
            set_batt(r.batt, None, None)
            r.start(sleep="0.02")
            time.sleep(0.4)
            if readp(r.param) != "0":
                raise AssertionError(f"missing battery_log raised: {readp(r.param)!r}")
        finally:
            r.close()
    check("W-DYN3", "battery_log_head comma-column parse: exact `charge_type` column index used for "
                    "battery_log_content; CR stripped; missing header/field or spaced name -> 0", True)

    # 4) wait for PARAM + CTLLOCK + timeout / disable
    for name, sh in shells:
        # no param yet; create lock+param later
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.param.unlink()  # no ko param yet
            r.start(sleep="0.02")
            time.sleep(0.15)
            if r.proc.poll() is not None:
                raise AssertionError(f"{name}: watcher exited while waiting for PARAM")
            r.param.write_text("0\n", encoding="utf-8")
            if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                raise AssertionError(f"{name}: did not raise after PARAM+lock appeared: {readp(r.param)!r}")
        finally:
            r.close()
        # param present, lock missing
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            shutil.rmtree(r.mod / "logs" / ".cvchg.lock")
            r.start(sleep="0.02")
            time.sleep(0.15)
            if r.proc.poll() is not None:
                raise AssertionError(f"{name}: watcher exited while waiting for controller lock")
            (r.mod / "logs" / ".cvchg.lock").mkdir()
            if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                raise AssertionError(f"{name}: did not raise after lock appeared: {readp(r.param)!r}")
        finally:
            r.close()
        # timeout: no lock, no param; wait loop is sped up to 120*0.01s
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.param.unlink()
            shutil.rmtree(r.mod / "logs" / ".cvchg.lock")
            r.start(sleep="0.02")
            rc = r.proc.wait(timeout=3)
            if rc != 0:
                raise AssertionError(f"{name}: wait timeout exit rc={rc}")
            if r.pidfile.exists():
                raise AssertionError(f"{name}: pidfile not removed on wait timeout")
        finally:
            r.close()
        # disable marker during wait: exits promptly
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.param.unlink()
            r.start(sleep="0.02")
            time.sleep(0.05)
            (r.mod / "disable").write_text("", encoding="utf-8")
            rc = r.proc.wait(timeout=2)
            if rc != 0:
                raise AssertionError(f"{name}: disable during wait rc={rc}")
        finally:
            r.close()
    check("W-DYN4", "wait loop: blocks until PARAM and CTLLOCK both exist; 120s timeout exits 0 with "
                    "pidfile removed; disable marker exits during wait (dash & mksh)", True)

    # 5) loop exits: CTLLOCK removed, disable marker, PARAM removed, MODDIR removed; trap exit
    for name, sh in shells:
        for mode in ("lock", "disable", "remove", "param", "moddir"):
            r = WatchRun(snap, sh)
            try:
                set_ct(r.batt, "6")
                r.start(sleep="0.02")
                if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                    raise AssertionError(f"{name}/{mode}: initial raise failed")
                if mode == "lock":
                    shutil.rmtree(r.mod / "logs" / ".cvchg.lock")
                elif mode == "disable":
                    (r.mod / "disable").write_text("", encoding="utf-8")
                elif mode == "remove":
                    (r.mod / "remove").write_text("", encoding="utf-8")
                elif mode == "param":
                    r.param.unlink()
                elif mode == "moddir":
                    shutil.rmtree(r.mod)
                rc = r.proc.wait(timeout=2)
                if rc != 0:
                    raise AssertionError(f"{name}/{mode}: exit rc={rc}")
                if mode != "moddir" and r.pidfile.exists():
                    raise AssertionError(f"{name}/{mode}: pidfile not removed")
                if mode == "moddir":
                    if readp(r.param) != "0":
                        raise AssertionError(f"{name}/{mode}: param not cleared: {readp(r.param)!r}")
                else:
                    # fake-filesystem note: for `param` mode cleanup recreates the file as 0
                    if readp(r.param) not in ("0", "", None):
                        raise AssertionError(f"{name}/{mode}: param not cleared: {readp(r.param)!r}")
            finally:
                r.close()
        # trap TERM/INT/HUP: cleanup + exit 0 (fixed in ff0c00a)
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            r = WatchRun(snap, sh)
            try:
                set_ct(r.batt, "6")
                r.start(sleep="0.02")
                if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                    raise AssertionError(f"{name}/{sig.name}: initial raise failed")
                os.kill(r.proc.pid, sig)
                rc = r.proc.wait(timeout=3)
                if rc != 0 or readp(r.param) != "0" or r.pidfile.exists():
                    raise AssertionError(f"{name}/{sig.name}: rc={rc} param={readp(r.param)!r} "
                                         f"pidfile={r.pidfile.exists()}")
            finally:
                r.close()
    check("W-DYN5", "loop exits on CTLLOCK/PARAM/MODDIR disappearance or disable/remove, cleanup writes 0 "
                    "and removes pidfile; TERM/INT/HUP trap now exits 0 (fixed vs 10716d9); dash & mksh", True)

    # 6) single instance + PID-reuse counterexample + stale pidfile
    for name, sh in shells:
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.start(sleep="0.02")
            if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                raise AssertionError(f"{name}: first watcher did not raise")
            p1 = r.proc
            # second instance should exit 0 and leave the first one owning the job
            r2 = WatchRun(snap, sh)
            try:
                # point r2 at r's mod/param/batt
                r2.mod = r.mod; r2.batt = r.batt; r2.param = r.param
                r2.pidfile = r.pidfile
                r2.start(sleep="0.02")
                rc2 = r2.proc.wait(timeout=2)
                if rc2 != 0:
                    raise AssertionError(f"{name}: second instance rc={rc2}")
                time.sleep(0.2)
                if p1.poll() is not None or readp(r.param) != "3000":
                    raise AssertionError(f"{name}: first instance disturbed: alive={p1.poll() is None} "
                                         f"param={readp(r.param)!r}")
            finally:
                r2.stop(); shutil.rmtree(r2.tmp, ignore_errors=True)
            # TERM first -> cleanup
            p1.terminate(); p1.wait(timeout=3)
            if readp(r.param) != "0" or r.pidfile.exists():
                raise AssertionError(f"{name}: cleanup after TERM failed")
        finally:
            r.close()

        # PID reuse: pidfile points to an unrelated live process (this Python process)
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.pidfile.write_text(str(os.getpid()) + "\n", encoding="utf-8")
            r.start(sleep="0.02")
            rc = r.proc.wait(timeout=2)
            time.sleep(0.2)
            if rc != 0 or readp(r.param) != "0":
                raise AssertionError(f"{name}: stale live pid unexpectedly did not block: rc={rc} "
                                     f"param={readp(r.param)!r}")
            if not r.pidfile.exists():
                raise AssertionError(f"{name}: pidfile unexpectedly removed")
        finally:
            r.close()
        # stale dead pid: overwritten and watcher runs
        r = WatchRun(snap, sh)
        try:
            set_ct(r.batt, "6")
            r.pidfile.write_text("999999\n", encoding="utf-8")
            r.start(sleep="0.02")
            if not wait_for(lambda: readp(r.param) == "3000", 1.5):
                raise AssertionError(f"{name}: dead-pid pidfile blocked watcher: {readp(r.param)!r}")
        finally:
            r.close()
    check("W-PID", "single instance works; stale dead PID overwritten; COUNTEREXAMPLE: PIDFILE pointing "
                  "at an unrelated live PID makes the new watcher exit 0 without watching (PID reuse / "
                  "stale pidfile risk)", True)


def service_harness(snap: Path, shell: str, model_name: str, vendor: str, device: str,
                    model: str, dt_model: str | None, marker: str | None,
                    watch_exec: bool, timeout: float = 10):
    tmp = Path(tempfile.mkdtemp(prefix="svc-"))
    try:
        mod = tmp / "mod"
        (mod / "bin").mkdir(parents=True)
        fakebin = tmp / "bin"
        fakebin.mkdir()
        props = tmp / "props"
        props.write_text("\n".join(x for x in [
            f"ro.product.vendor.name={vendor}" if vendor else None,
            f"ro.product.device={device}" if device else None,
            f"ro.product.model={model}" if model else None,
        ] if x) + ("\n" if any([vendor, device, model]) else ""), encoding="utf-8")
        write_exec(fakebin / "getprop",
                   "#!/bin/sh\n"
                   "[ -n \"${FAKE_PROPS:-}\" ] || exit 0\n"
                   "awk -v k=\"$1\" 'index($0, k \"=\") == 1 { print substr($0, length(k) + 2); exit }' \"$FAKE_PROPS\" 2>/dev/null\n")
        rec = tmp / "rec"
        rec.write_text("", encoding="utf-8")
        write_exec(mod / "bin" / "pdqc-watch.sh",
                   "#!/bin/sh\nprintf 'watch:%s\\n' \"$1\" >> \"$REC\"\n")
        write_exec(mod / "bin" / "cvchg",
                   "#!/bin/sh\nprintf 'cvchg:%s\\n' \"$*\" >> \"$REC\"\n")
        s = (snap / "engine/产物/cvchg/service.sh").read_text(encoding="utf-8")
        s = s.replace('export PATH="/system/bin:/vendor/bin:/data/adb/ksu/bin:/data/adb/magisk:$PATH"',
                      'export PATH="$FAKE_BIN:$PATH"')
        s = s.replace("/proc/device-tree/model", str(tmp / "dt-model"))
        (mod / "service.sh").write_text(s, encoding="utf-8")
        if dt_model is not None:
            (tmp / "dt-model").write_text(dt_model, encoding="utf-8")
        if marker is not None:
            (mod / "pdqc_27w").write_text(marker, encoding="utf-8")
        (mod / "bin" / "pdqc-watch.sh").chmod(0o755 if watch_exec else 0o644)
        env = os.environ.copy()
        env.update({"PATH": str(fakebin) + ":" + env.get("PATH", ""),
                    "FAKE_BIN": str(fakebin), "FAKE_PROPS": str(props),
                    "REC": str(rec), "MODDIR": str(mod)})
        r = subprocess.run([shell, str(mod / "service.sh")], env=env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                           timeout=timeout)
        deadline = time.time() + 1.0
        lines: list[str] = []
        while time.time() < deadline:
            lines = rec.read_text(errors="replace").splitlines()
            if any(x.startswith("watch:") for x in lines) or \
               any(x.startswith("cvchg:") for x in lines):
                # give the background watcher a moment to record
                time.sleep(0.05)
                lines = rec.read_text(errors="replace").splitlines()
                break
            time.sleep(0.02)
        return lines, r.returncode, r.stderr.decode(errors="replace")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def harness_service(snap: Path) -> None:
    # static contracts
    svc = (snap / "engine/产物/cvchg/service.sh").read_text(encoding="utf-8")
    watch = (snap / "engine/产物/cvchg/bin/pdqc-watch.sh").read_text(encoding="utf-8")
    check("W-SRC1", "ff0c00a watcher: PARAM/SLEEP/PIDFILE/CTLLOCK, waits for PARAM+lock (120x), "
                    "battery_log charge_type parse, 2-sample debounce, cleanup+trap exit, default 3000",
          watch.count("$PARAM") >= 4 and 'PARAM=${PDQC_PARAM:-' in watch and
          'SLEEP=${PDQC_SLEEP:-0.25}' in watch and
          'PIDFILE="$MODDIR/pdqc-watch.pid"' in watch and
          'CTLLOCK="$MODDIR/logs/.cvchg.lock"' in watch and
          'while [ -d "$MODDIR" ] && [ -e "$PARAM" ] && [ -d "$CTLLOCK" ]; do' in watch and
          "trap 'cleanup; exit 0' INT TERM HUP" in watch and
          'TARGET=${1:-3000}' in watch and
          'battery_log_head' in watch and 'battery_log_content' in watch and
          'ok=$((ok + 1))' in watch and '[ "$ok" -ge 2 ]' in watch and
          'case "$ct" in' in watch and '6|7|11|12)' in watch and
          '[ "$waited" -lt 120 ]' in watch)
    check("W-SRC2", "service starts executable watcher with 3000 in background before exec cvchg",
          '[ -x "$MODDIR/bin/pdqc-watch.sh" ]' in svc and
          '"$MODDIR/bin/pdqc-watch.sh" 3000 >/dev/null 2>&1 &' in svc and
          svc.find("pdqc-watch.sh\" 3000") < svc.find('exec "$MODDIR/bin/cvchg" service'))
    check("W-SRC3", "engine module ID is cvchg and no updateJson",
          (snap / "engine/产物/cvchg/module.prop").read_text().find("id=cvchg") >= 0 and
          "\nupdateJson=" not in (snap / "engine/产物/cvchg/module.prop").read_text())
    check("W-SRC4", "service model token match is exact (ff0c00a) and marker tokens are the "
                    "documented whitelist",
          'case " $_model " in' in svc and
          '*" PLQ110 "*|*" OP6113L1 "*|*" OP6113L1CN "*|*" ktm "*|*" ossi "*)' in svc and
          "0|off|OFF|false|FALSE) _pdqc=0" in svc and
          "1|on|ON|true|TRUE)    _pdqc=1" in svc)

    classes = [
        ("vendor=PLQ110", "PLQ110", "", "", None),
        ("device=OP6113L1", "", "OP6113L1", "", None),
        ("model=ktm", "", "", "ktm", None),
        ("model=ossi", "", "", "ossi", None),
        ("model=OP6113L1CN", "", "", "OP6113L1CN", None),
        ("vendor=PLQ110X", "PLQ110X", "", "", None),
        ("vendor=XPLQ110", "XPLQ110", "", "", None),
        ("model=notktm", "", "", "notktm", None),
        ("prop=foo PLQ110 bar", "", "", "foo PLQ110 bar", None),
        ("non-Ace6 SM8650", "", "", "SM8650", None),
        ("empty props + dt PLQ110", "", "", "", "PLQ110"),
        ("empty props + dt absent", "", "", "", None),
    ]
    markers = [None, "", "0", "1", "off", "on", "OFF", "ON", "false", "true",
               "FALSE", "TRUE", "2", "yes", " true ", "0\n", "False", "enable"]
    mismatches = 0
    n = 0
    # Full cross product under dash (or /bin/sh): 12 x 18 = 216 runs.
    shell = shutil.which("dash") or "/bin/sh"
    for cname, v, d, m, dtm in classes:
        base = model_enabled(v, d, m, dtm)
        for mk in markers:
            eff = marker_effect(base, mk)
            lines, rc, err = service_harness(snap, shell, cname, v, d, m, dtm, mk, True)
            calls = [x for x in lines if x.startswith("watch:")]
            want = ["watch:3000"] if eff == 1 else []
            n += 1
            if calls != want:
                mismatches += 1
                raise AssertionError(
                    f"service model={cname} marker={mk!r}: watch_calls={calls} want={want} "
                    f"rc={rc} lines={lines} err={err[:200]}")
            if "cvchg:service" not in lines:
                raise AssertionError(f"service did not exec cvchg service: {lines}")
    check("W5", f"service harness: 12 model classes x 18 markers = {n} runs match token+marker "
                f"model; watcher called only when effective == 1, always with 3000, then "
                f"exec cvchg service", mismatches == 0)

    # Executable bit: never starts watcher if not executable; cvchg still execs.
    for cname, v, d, m, dtm in classes[:5]:
        for mk in (None, "1"):
            lines, rc, err = service_harness(snap, shell, cname, v, d, m, dtm, mk, False)
            if any(x.startswith("watch:") for x in lines) or "cvchg:service" not in lines:
                raise AssertionError(f"non-exec watcher launched or cvchg missing: {lines}")
    check("W5b", "watcher is never started when bin/pdqc-watch.sh is not executable; "
                 "cvchg service still execs", True)

    # Fallback counterexample: empty props + DT model PLQ110 does NOT enable.
    lines, _, _ = service_harness(snap, shell, "fallback", "", "", "", "PLQ110", None, True)
    watch_calls = [x for x in lines if x.startswith("watch:")]
    check("W-FALLBACK", "counterexample: all getprop empty + /proc/device-tree/model=PLQ110 "
                        "does not start watcher because `_model` is two spaces (dead fallback)",
          watch_calls == [])

    # mksh key subset.
    if Path(MKSH).exists():
        for cname, v, d, m, dtm in classes[:6]:
            for mk in (None, "0", "1", " invalid "):
                base = model_enabled(v, d, m, dtm)
                eff = marker_effect(base, mk)
                lines, rc, _ = service_harness(snap, MKSH, cname, v, d, m, dtm, mk, True)
                calls = [x for x in lines if x.startswith("watch:")]
                want = ["watch:3000"] if eff == 1 else []
                if calls != want or "cvchg:service" not in lines:
                    raise AssertionError(f"mksh service mismatch {cname}/{mk!r}: {lines}")
        check("W5c", "Android mksh subset (6 model classes x 4 markers) matches the model", True)


def run(snapshot: Path | None = None) -> list[tuple[str, str]]:
    pure_checks()
    snap = snapshot or snapshot_root()
    harness_watcher(snap)
    harness_service(snap)
    return CHECKS


if __name__ == "__main__":
    run(snapshot_root())
    print(f"\nWatcher/service model OK ({len(CHECKS)} checks)")
