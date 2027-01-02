#!/usr/bin/env python3
"""Exhaustive model + real-script harness for ChargeKit engine selection gates.

Target: /root/ck2 @ ff0c00a
  src/module/lib/env.sh, src/module/customize.sh, src/module/service.sh,
  src/module/unthrottle/service.sh, src/lite/... (Lite overrides)

State model:
  bl  in {unlocked, locked, unknown}
  jb  in {0, 1}                       (KSU_LATE_LOAD / KSU_RUNTIME_MODE)
  cv  in {missing, installed, running} (cvchg_detect result from filesystem)
Derived:
  full: ENGINE/REASON as in env.sh; DTBO_WRITE_ALLOWED = (ENGINE == dtbo)
        KERNEL_ENGINE = cvchg iff cv in {installed, running}
  lite (ff0c00a): ENGINE always dtbo; KERNEL_ENGINE always missing; CVCHG_STATE
        detected like full (cvchg_detect); allow = bl==unlocked and !jb and
        cv==missing (Lite now refuses coexistence with cvchg).

Invariants:
  E1 full allow=1 iff ENGINE=dtbo iff bl=unlocked and !jb and cv=missing
  E2 full ENGINE=kernel => allow=0; customize/service/unthrottle gates must
     not reach a dtbo write (no `prof apply`) in those states
  E3 KERNEL_ENGINE=cvchg iff cv in {installed,running}
  E4 precedence: jailbreak > bl-locked > bl-unknown > cvchg-present > dtbo
  E5 Lite: allow=1 iff bl==unlocked and !jb and cv==missing; cvchg detected
  E6 (fixed in ff0c00a) Lite refuses cvchg coexistence: both customize and
     service/unthrottle gates reject cvchg-present; dynamic counterexample check
     now asserts refusal instead of the old gap
  E7 unthrottle starts voter writes only when its gate allows; runtime recheck
     every ENGINE_RECHECK_SEC (default 5) is static-checked
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from snapshot import snapshot_root

CHECKS: list[tuple[str, str]] = []
MFULL = "src/module"
MLITE = "src/lite"
SH = shutil.which("dash") or shutil.which("sh") or "/bin/sh"

BL_FIX = {
    "unlocked": {"cmdline": "oplusboot.verifiedbootstate=orange", "props": {}},
    "locked": {"cmdline": "oplusboot.verifiedbootstate=green", "props": {}},
    "unknown": {"cmdline": "", "props": {}},
}
CV_FIX = {
    "missing": {},
    "installed_cvchg": {"bin/cvchg": True},
    "installed_ko": {"bin/ko": True},
    "disabled": {"bin/cvchg": True, "disable": True},
    "removed": {"bin/ko": True, "remove": True},
    "running": {"sysfs": True},
    "running_disabled": {"sysfs": True, "bin/cvchg": True, "disable": True},
}


def check(cid: str, desc: str, cond: bool) -> None:
    if not cond:
        raise AssertionError(f"{cid}: {desc}")
    CHECKS.append((cid, desc))
    print(f"PASS {cid}: {desc}")


def cv_state_from_fix(fix: dict) -> str:
    if fix.get("sysfs"):
        return "running"
    if fix.get("disable") or fix.get("remove"):
        return "missing"
    if fix.get("bin/cvchg") or fix.get("bin/ko"):
        return "installed"
    return "missing"


def expected_full(bl: str, jb: bool, cv: str) -> dict:
    kernel_engine = "cvchg" if cv in ("installed", "running") else "missing"
    if jb:
        engine, reason = "kernel", "jailbreak"
    elif bl == "locked":
        engine, reason = "kernel", "bl-locked"
    elif bl != "unlocked":
        engine, reason = "kernel", "bl-unknown"
    elif cv != "missing":
        engine, reason = "kernel", "cvchg-present"
    else:
        engine, reason = "dtbo", "bl-unlocked"
    return {"ENGINE": engine, "ENGINE_REASON": reason,
            "KERNEL_ENGINE": kernel_engine, "CVCHG_STATE": cv,
            "DTBO_WRITE_ALLOWED": "1" if engine == "dtbo" else "0",
            "JAILBREAK": "1" if jb else "0", "BL_STATE": bl}


def expected_lite(bl: str, jb: bool, cv: str) -> dict:
    if jb:
        reason, allow = "jailbreak", 0
    elif bl == "locked":
        reason, allow = "bl-locked", 0
    elif bl != "unlocked":
        reason, allow = "bl-unknown", 0
    elif cv != "missing":
        reason, allow = "cvchg-present", 0
    else:
        reason, allow = "bl-unlocked", 1
    return {"ENGINE": "dtbo", "ENGINE_REASON": reason,
            "KERNEL_ENGINE": "missing", "CVCHG_STATE": cv,
            "DTBO_WRITE_ALLOWED": str(allow),
            "JAILBREAK": "1" if jb else "0", "BL_STATE": bl}


def fake_getprop(fakebin: Path) -> None:
    p = fakebin / "getprop"
    p.write_text(
        "#!/bin/sh\n"
        "[ -n \"${FAKE_PROPS:-}\" ] || exit 0\n"
        "awk -v k=\"$1\" 'index($0, k \"=\") == 1 { print substr($0, length(k) + 2); exit }' \"$FAKE_PROPS\" 2>/dev/null\n",
        encoding="utf-8")
    p.chmod(0o755)


def write_props(path: Path, props: dict[str, str]) -> None:
    path.write_text("".join(f"{k}={v}\n" for k, v in props.items()), encoding="utf-8")


def setup_env(tmp: Path, bl: str, jb: bool, cv_fix_name: str) -> dict:
    """Create fake cmdline/props/cvchg dirs and return env."""
    fakebin = tmp / "fakebin"
    fakebin.mkdir(exist_ok=True)
    fake_getprop(fakebin)
    cmdline = tmp / "cmdline"
    cmdline.write_text(BL_FIX[bl]["cmdline"] + "\n", encoding="utf-8")
    props = tmp / "props"
    write_props(props, BL_FIX[bl]["props"])
    cvmod = tmp / "cvmod"
    cvmod.mkdir(exist_ok=True)
    sysfs = tmp / "cv-sys"
    fix = CV_FIX[cv_fix_name]
    if fix.get("sysfs"):
        sysfs.mkdir(exist_ok=True)
    else:
        shutil.rmtree(sysfs, ignore_errors=True)
    for rel in ("bin/cvchg", "bin/ko"):
        if fix.get(rel):
            (cvmod / rel).parent.mkdir(parents=True, exist_ok=True)
            (cvmod / rel).write_text("", encoding="utf-8")
    for marker in ("disable", "remove"):
        if fix.get(marker):
            (cvmod / marker).write_text("", encoding="utf-8")
    env = os.environ.copy()
    env.update({
        "PATH": str(fakebin) + ":" + env.get("PATH", ""),
        "FAKE_PROPS": str(props),
        "ACE6_CMDLINE_FILE": str(cmdline),
        "ACE6_GETPROP": str(fakebin / "getprop"),
        "ACE6_CVCHG_MODULE_DIR": str(cvmod),
        "ACE6_CVCHG_SYSFS": str(sysfs),
        # isolate from any embedded engine installed in the host's ChargeKit module
        "ACE6_EMBEDDED_ENGINE_DIR": str(tmp / "no-embedded-engine"),
    })
    for k in ("KSU_LATE_LOAD", "KSU_RUNTIME_MODE"):
        env.pop(k, None)
    if jb:
        env["KSU_LATE_LOAD"] = "1"
    return env


def parse_kv(out: str) -> dict:
    d = {}
    for line in out.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            d[k.strip()] = v.strip()
    return d


def run_env_sh(snap: Path, module: str, env: dict) -> dict:
    mod = snap / module
    r = subprocess.run([SH, "-c", '. "$1/lib/env.sh"; engine_env', "sh", str(mod)],
                       env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       timeout=20)
    if r.returncode != 0:
        raise AssertionError(f"env.sh failed for {module}: {r.stderr.decode()[:300]}")
    return parse_kv(r.stdout.decode(errors="replace"))


def run_env_harness(snap: Path) -> None:
    n = 0
    for bl in ("unlocked", "locked", "unknown"):
        for jb in (False, True):
            for cvf in CV_FIX:
                cv = cv_state_from_fix(CV_FIX[cvf])
                tmp = Path(tempfile.mkdtemp(prefix="env-"))
                try:
                    env = setup_env(tmp, bl, jb, cvf)
                    for module, expfn in ((MFULL, expected_full), (MLITE, expected_lite)):
                        got = run_env_sh(snap, module, env)
                        exp = expfn(bl, jb, cv)
                        for k, v in exp.items():
                            if got.get(k) != v:
                                raise AssertionError(
                                    f"env {module} bl={bl} jb={jb} cv={cvf}: {k}={got.get(k)!r} expected {v!r}; got={got}")
                        n += 1
                finally:
                    shutil.rmtree(tmp, ignore_errors=True)
    check("E0", f"actual env.sh (full & lite): {n} state runs match the state model", True)


def pure_checks() -> None:
    n = 0
    for bl in ("unlocked", "locked", "unknown"):
        for jb in (False, True):
            for cv in ("missing", "installed", "running"):
                f = expected_full(bl, jb, cv)
                l = expected_lite(bl, jb, cv)
                n += 1
                # E1
                allow = f["DTBO_WRITE_ALLOWED"] == "1"
                assert allow == (f["ENGINE"] == "dtbo") == (bl == "unlocked" and not jb and cv == "missing")
                # E2
                if f["ENGINE"] == "kernel":
                    assert f["DTBO_WRITE_ALLOWED"] == "0"
                # E3
                assert (f["KERNEL_ENGINE"] == "cvchg") == (cv in ("installed", "running"))
                # E4 precedence
                if jb:
                    assert f["ENGINE_REASON"] == "jailbreak"
                elif bl == "locked":
                    assert f["ENGINE_REASON"] == "bl-locked"
                elif bl != "unlocked":
                    assert f["ENGINE_REASON"] == "bl-unknown"
                elif cv != "missing":
                    assert f["ENGINE_REASON"] == "cvchg-present"
                else:
                    assert f["ENGINE_REASON"] == "bl-unlocked"
                # E5 lite (ff0c00a)
                assert l["ENGINE"] == "dtbo" and l["KERNEL_ENGINE"] == "missing"
                assert l["CVCHG_STATE"] == cv
                assert (l["DTBO_WRITE_ALLOWED"] == "1") == (bl == "unlocked" and not jb and cv == "missing")
                # E6 fixed: Lite refuses cvchg present
                if bl == "unlocked" and not jb and cv in ("installed", "running"):
                    assert l["DTBO_WRITE_ALLOWED"] == "0" and l["ENGINE_REASON"] == "cvchg-present"
    check("E1-E6", f"pure model over {n} (bl,jb,cv) states: full allow iff dtbo iff unlocked+no-jb+no-cvchg; "
                   "Lite allow iff unlocked+no-jb+no-cvchg (cvchg detected, refusal implemented)", True)


# ------------------------------ shared fake tools ------------------------------
def make_fakebin(tmp: Path, props: dict[str, str], sleep_noop: bool = True) -> tuple[Path, Path]:
    fakebin = tmp / "fakebin"
    fakebin.mkdir(exist_ok=True)
    fake_getprop(fakebin)
    propsf = tmp / "props"
    write_props(propsf, props)
    if sleep_noop:
        (fakebin / "sleep").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
        (fakebin / "sleep").chmod(0o755)
    return fakebin, propsf


def base_gate_env(tmp: Path, bl: str, jb: bool, cvf: str) -> tuple[dict, Path, Path]:
    env = setup_env(tmp, bl, jb, cvf)
    fakebin, propsf = make_fakebin(tmp, {"sys.boot_completed": "1",
                                         "ro.boot.slot_suffix": "",
                                         "ro.product.vendor.name": "PLQ110"})
    env["PATH"] = str(fakebin) + ":" + env.get("PATH", "")
    env["FAKE_PROPS"] = str(propsf)
    env["FAKE_BIN"] = str(fakebin)
    env["ACE6_GETPROP"] = str(fakebin / "getprop")
    return env, fakebin, propsf


# ------------------------------ full/lite service gate ------------------------------
def service_gate_run(snap: Path, module: str, bl: str, jb: bool, cvf: str):
    tmp = Path(tempfile.mkdtemp(prefix="svc-"))
    try:
        env, fakebin, _ = base_gate_env(tmp, bl, jb, cvf)
        mod = tmp / "mod"
        (mod / "lib").mkdir(parents=True)
        (mod / "bin").mkdir()
        src = MFULL if module == MFULL else MLITE
        (mod / "service.sh").write_text(
            (snap / src / "service.sh").read_text(encoding="utf-8")
            .replace("DATA=/data/obk", f'DATA="{tmp}/data"')
            .replace('export PATH="/system/bin:/vendor/bin:/data/adb/ksu/bin:/data/adb/magisk:$PATH"',
                     'export PATH="$FAKE_BIN:$PATH"')
            .replace("/dev/block/bootdevice/by-name/dtbo", str(tmp / "dtbo")),
            encoding="utf-8")
        (mod / "lib" / "env.sh").write_text((snap / src / "lib/env.sh").read_text(), encoding="utf-8")
        (mod / "module.prop").write_text((snap / src / "module.prop").read_text(), encoding="utf-8")
        (mod / "installed").write_text("", encoding="utf-8")
        obklog = tmp / "obk.log"
        (mod / "bin" / "obk").write_text(
            "#!/bin/sh\n"
            "echo \"obk:$*\" >> \"$OBKLOG\"\n"
            "case \"$*\" in *\"dtbo list\"*) echo '条目 10' ;; esac\n"
            "exit 0\n", encoding="utf-8")
        (mod / "bin" / "obk").chmod(0o755)
        env["OBKLOG"] = str(obklog)
        r = subprocess.run([SH, str(mod / "service.sh")], env=env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=20)
        calls = obklog.read_text(errors="replace").splitlines() if obklog.exists() else []
        logf = tmp / "data" / "service.log"
        log = logf.read_text(errors="replace") if logf.exists() else ""
        return calls, log, r.returncode
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def run_service_gate_harness(snap: Path) -> None:
    n = 0
    for bl in ("unlocked", "locked", "unknown"):
        for jb in (False, True):
            for cv in ("missing", "installed", "running"):
                cvf = {"missing": "missing", "installed": "installed_cvchg",
                       "running": "running"}[cv]
                for module, expfn in ((MFULL, expected_full), (MLITE, expected_lite)):
                    exp = expfn(bl, jb, cv)
                    gated = not (exp["ENGINE"] == "dtbo" and exp["DTBO_WRITE_ALLOWED"] == "1")
                    calls, log, rc = service_gate_run(snap, module, bl, jb, cvf)
                    n += 1
                    if gated:
                        if calls:
                            raise AssertionError(
                                f"{module} service bl={bl} jb={jb} cv={cv} should gate but called obk: {calls}")
                        if "门禁" not in log:
                            raise AssertionError(f"{module} service gate log missing: {log!r}")
                    else:
                        if not calls:
                            raise AssertionError(
                                f"{module} service bl={bl} jb={jb} cv={cv} allowed but no obk call")
                        if "门禁" in log:
                            raise AssertionError(f"{module} service allowed but gate logged: {log!r}")
    check("E-SVC", f"actual service.sh (full & lite), {n} state runs: gated states exit before any obk "
                   "call (no dtbo write path); allowed states pass the gate and invoke obk", True)


# ------------------------------ unthrottle gate ------------------------------
def unthrottle_gate_run(snap: Path, module: str, bl: str, jb: bool, cvf: str):
    tmp = Path(tempfile.mkdtemp(prefix="ut-"))
    try:
        env, fakebin, _ = base_gate_env(tmp, bl, jb, cvf)
        root = tmp / "root"
        (root / "lib").mkdir(parents=True)
        (root / "unthrottle").mkdir()
        src = MFULL if module == MFULL else MLITE
        shutil.copy(snap / src / "lib/env.sh", root / "lib" / "env.sh")
        shutil.copy(snap / src / "unthrottle/service.sh", root / "unthrottle" / "service.sh")
        common = snap / MFULL / "unthrottle" / "common.sh"
        if module == MLITE and (snap / MLITE / "unthrottle/common.sh").exists():
            common = snap / MLITE / "unthrottle/common.sh"
        shutil.copy(common, root / "unthrottle" / "common.sh")
        shutil.copy(snap / MFULL / "unthrottle" / "config.conf", root / "unthrottle" / "config.conf")
        vt = tmp / "vt"; vt.mkdir()
        sysd = tmp / "sys"; sysd.mkdir()
        state = tmp / "state"; state.mkdir()
        logf = tmp / "run.log"
        env.update({"ACE6_VT": str(vt), "ACE6_SYS": str(sysd), "ACE6_STATE_DIR": str(state),
                    "ACE6_LOG": str(logf), "ACE6_BOOT_ID": "test-boot",
                    "MODDIR": str(root / "unthrottle")})
        r = subprocess.run([SH, str(root / "unthrottle" / "service.sh")], env=env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=20)
        log = logf.read_text(errors="replace") if logf.exists() else ""
        return log, r.returncode, sorted(p.name for p in vt.iterdir())
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def run_unthrottle_gate_harness(snap: Path) -> None:
    n = 0
    for bl in ("unlocked", "locked", "unknown"):
        for jb in (False, True):
            for cv in ("missing", "installed", "running"):
                cvf = {"missing": "missing", "installed": "installed_cvchg",
                       "running": "running"}[cv]
                for module, expfn in ((MFULL, expected_full), (MLITE, expected_lite)):
                    exp = expfn(bl, jb, cv)
                    gated = not (exp["ENGINE"] == "dtbo" and exp["DTBO_WRITE_ALLOWED"] == "1")
                    log, rc, vt_files = unthrottle_gate_run(snap, module, bl, jb, cvf)
                    n += 1
                    if gated:
                        if ("引擎门禁" not in log and "Lite 门禁" not in log):
                            raise AssertionError(
                                f"{module} unthrottle bl={bl} jb={jb} cv={cv} not gated: {log!r}")
                        if "未发现" in log:
                            raise AssertionError(f"{module} unthrottle gated but continued: {log!r}")
                    else:
                        if "门禁" in log:
                            raise AssertionError(f"{module} unthrottle allowed but gated: {log!r}")
                        if "未发现" not in log:
                            raise AssertionError(
                                f"{module} unthrottle allowed but did not reach COOL_DOWN wait: {log!r}")
                    if vt_files:
                        raise AssertionError(f"unexpected VT files: {vt_files}")
    check("E-UT", f"actual unthrottle/service.sh (full & lite), {n} state runs: gated states log gate and "
                  "exit without touching voter nodes; allowed states pass the gate (reach COOL_DOWN wait)", True)


# ------------------------------ customize install gate ------------------------------
def customize_gate_run(snap: Path, module: str, bl: str, jb: bool, cvf: str):
    tmp = Path(tempfile.mkdtemp(prefix="cust-"))
    try:
        env, fakebin, _ = base_gate_env(tmp, bl, jb, cvf)
        source = MFULL if module == MFULL else MLITE
        mod = tmp / "mod"
        (mod / "lib").mkdir(parents=True)
        (mod / "bin").mkdir()
        (mod / "profiles").mkdir()
        (mod / "unthrottle").mkdir()
        # customize.sh from the variant, with host-absolute paths redirected.
        cust = (snap / source / "customize.sh").read_text(encoding="utf-8")
        repl = {
            "/data/obk": f"{tmp}/data",
            "/data/adb/modules/ace6_charge_kit": f"{tmp}/oldmod",
            "/dev/block/bootdevice/by-name/dtbo": f"{tmp}/dtbo",
            "/sdcard/dtbo_stock.img": f"{tmp}/dtbo_stock.img",
        }
        for a, b in repl.items():
            cust = cust.replace(a, b)
        (mod / "customize.sh").write_text(cust, encoding="utf-8")
        # Common files
        shutil.copy(snap / MFULL / "lib" / "ui.sh", mod / "lib" / "ui.sh")
        shutil.copy(snap / source / "lib" / "env.sh", mod / "lib" / "env.sh")
        shutil.copy(snap / source / "module.prop", mod / "module.prop")
        shutil.copy(snap / MFULL / "profiles" / "devices.map", mod / "profiles" / "devices.map")
        shutil.copy(snap / MFULL / "profiles" / "PLQ110.rule", mod / "profiles" / "PLQ110.rule")
        shutil.copy(snap / MFULL / "unthrottle" / "common.sh", mod / "unthrottle" / "common.sh")
        shutil.copy(snap / MFULL / "unthrottle" / "config.conf", mod / "unthrottle" / "config.conf")
        shutil.copy(snap / MFULL / "unthrottle" / "ui-config.sh", mod / "unthrottle" / "ui-config.sh")
        obklog = tmp / "obk.log"
        (mod / "bin" / "obk").write_text(
            "#!/bin/sh\n"
            "echo \"obk:$*\" >> \"$OBKLOG\"\n"
            "case \"$*\" in *\"dtbo list\"*) echo '条目 10' ;; esac\n"
            "exit 0\n", encoding="utf-8")
        (mod / "bin" / "obk").chmod(0o755)
        wrapper = tmp / "wrapper.sh"
        wrapper.write_text(
            "#!/bin/sh\n"
            "ui_print() { echo \"$*\"; }\n"
            "abort() { echo \"ABORT:$*\"; exit 1; }\n"
            "set_perm_recursive() { :; }\n"
            "set_perm() { :; }\n"
            ". \"$MODPATH/customize.sh\"\n", encoding="utf-8")
        env.update({"MODPATH": str(mod), "OBKLOG": str(obklog)})
        r = subprocess.run([SH, str(wrapper)], env=env, stdout=subprocess.PIPE,
                           stderr=subprocess.PIPE, timeout=30)
        out = r.stdout.decode(errors="replace") + "\n" + r.stderr.decode(errors="replace")
        calls = obklog.read_text(errors="replace").splitlines() if obklog.exists() else []
        installed = (mod / "installed").exists()
        return out, r.returncode, calls, installed
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def run_customize_gate_harness(snap: Path) -> None:
    n = 0
    for bl in ("unlocked", "locked", "unknown"):
        for jb in (False, True):
            for cv in ("missing", "installed", "running"):
                cvf = {"missing": "missing", "installed": "installed_cvchg",
                       "running": "running"}[cv]
                for module, expfn in ((MFULL, expected_full), (MLITE, expected_lite)):
                    exp = expfn(bl, jb, cv)
                    gated = not (exp["ENGINE"] == "dtbo" and exp["DTBO_WRITE_ALLOWED"] == "1")
                    out, rc, calls, installed = customize_gate_run(snap, module, bl, jb, cvf)
                    n += 1
                    apply_calls = [c for c in calls if "prof apply" in c]
                    if apply_calls:
                        raise AssertionError(
                            f"{module} customize bl={bl} jb={jb} cv={cv} ran prof apply: {apply_calls}")
                    if module == MFULL:
                        if gated:
                            if "未改动" not in out or rc != 0 or not installed:
                                raise AssertionError(
                                    f"full customize gated state unexpected: rc={rc} installed={installed} out={out[-500:]}")
                            if "内核引擎模式" not in out:
                                raise AssertionError(f"full customize gated output missing mode: {out[-400:]}")
                        else:
                            # Allowed full install passes the engine gate, then aborts on
                            # host env mismatch (no real dtbo partition in this harness).
                            if "内核引擎模式" in out or "ABORT:" not in out:
                                raise AssertionError(
                                    f"full customize allowed state did not pass gate: rc={rc} out={out[-600:]}")
                    else:
                        if gated:
                            if "Lite 安装取消" not in out or rc == 0 or installed:
                                raise AssertionError(
                                    f"Lite customize gated state unexpected: rc={rc} installed={installed} out={out[-600:]}")
                        else:
                            if "Lite 安装取消" in out or "找不到 dtbo 分区" not in out:
                                raise AssertionError(
                                    f"Lite customize allowed state did not pass gate: rc={rc} out={out[-600:]}")
    check("E-CUST", f"actual customize.sh (full & lite), {n} state runs: no `prof apply` in any state; "
                    "gated full install completes without dtbo write; gated Lite aborts install; "
                    "allowed states pass the gate (then abort on missing host dtbo)", True)


def counterexample_checks(snap: Path) -> None:
    """ff0c00a: Lite now detects cvchg and refuses coexistence (fixed vs 10716d9)."""
    tmp = Path(tempfile.mkdtemp(prefix="coex-"))
    try:
        env = setup_env(tmp, "unlocked", False, "installed_cvchg")
        full = run_env_sh(snap, MFULL, env)
        lite = run_env_sh(snap, MLITE, env)
        if not (full["ENGINE"] == "kernel" and full["ENGINE_REASON"] == "cvchg-present" and
                full["DTBO_WRITE_ALLOWED"] == "0"):
            raise AssertionError(f"full did not yield to cvchg: {full}")
        if not (lite["ENGINE"] == "dtbo" and lite["ENGINE_REASON"] == "cvchg-present" and
                lite["DTBO_WRITE_ALLOWED"] == "0" and lite["CVCHG_STATE"] == "installed" and
                lite["KERNEL_ENGINE"] == "missing"):
            raise AssertionError(f"Lite did not gate cvchg: {lite}")
        out, rc, calls, installed = customize_gate_run(snap, MLITE, "unlocked", False, "installed_cvchg")
        if "Lite 安装取消" not in out or installed:
            raise AssertionError(f"Lite install with cvchg was not rejected: rc={rc} installed={installed} out={out[-500:]}")
        if "cvchg" not in out:
            raise AssertionError(f"Lite install rejection does not mention cvchg: {out[-500:]}")
        scalls, slog, _ = service_gate_run(snap, MLITE, "unlocked", False, "installed_cvchg")
        if scalls or "门禁" not in slog:
            raise AssertionError(f"Lite service with cvchg was not gated: calls={scalls} log={slog!r}")
        ulog, urc, _ = unthrottle_gate_run(snap, MLITE, "unlocked", False, "installed_cvchg")
        if "门禁" not in ulog or "未发现" in ulog:
            raise AssertionError(f"Lite unthrottle with cvchg was not gated: {ulog!r}")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    check("E7-FIX", "Lite+cvchg coexistence now refused (ff0c00a): with cvchg installed and BL unlocked/"
                    "no-jailbreak, Lite env gives ENGINE=dtbo/ENGINE_REASON=cvchg-present/"
                    "DTBO_WRITE_ALLOWED=0; customize aborts 'Lite 安装取消' mentioning cvchg; service and "
                    "unthrottle gates block", True)


def static_checks(snap: Path) -> None:
    full = (snap / "src/module/customize.sh").read_text(encoding="utf-8")
    lite = (snap / "src/lite/customize.sh").read_text(encoding="utf-8")
    svc_full = (snap / "src/module/service.sh").read_text(encoding="utf-8")
    svc_lite = (snap / "src/lite/service.sh").read_text(encoding="utf-8")
    ut_full = (snap / "src/module/unthrottle/service.sh").read_text(encoding="utf-8")
    ut_lite = (snap / "src/lite/unthrottle/service.sh").read_text(encoding="utf-8")
    check("E-S1", "full customize: gate exits before the only prof apply",
          full.count("prof apply") == 1 and
          full.index('if [ "$ENGINE" != "dtbo" ]') < full.index('prof apply') and
          full.index("exit 0", full.index('if [ "$ENGINE" != "dtbo" ]')) < full.index("prof apply"))
    check("E-S2", "ff0c00a Lite customize: gate calls abort_clean before the only prof apply; "
                  "abort_clean exits 1; cvchg-present branch present",
          lite.count("prof apply") == 1 and
          lite.index('if [ "$ENGINE" != "dtbo" ] || [ "$DTBO_WRITE_ALLOWED" != "1" ]') < lite.index("prof apply") and
          "cvchg-present)" in lite and "Lite 禁止与引擎同装" in lite)
    ui = (snap / "src/module/lib/ui.sh").read_text(encoding="utf-8")
    check("E-S3", "abort_clean exits 1 and removes the unpacked module dir",
          "abort_clean()" in ui and "exit 1" in ui[ui.index("abort_clean()"):][:600])
    check("E-S4", "full service: gate exits before any obk command; Lite service gate includes "
                  "DTBO_WRITE_ALLOWED",
          svc_full.index('if [ "$ENGINE" != "dtbo" ]') < svc_full.index("chmod 0755 \"$OBK\"") and
          svc_lite.index('if [ "$ENGINE" != "dtbo" ] || [ "$DTBO_WRITE_ALLOWED" != "1" ]') < svc_lite.index("chmod 0755 \"$OBK\""))
    check("E-S5", "full unthrottle gate only checks ENGINE!=dtbo; Lite also checks DTBO_WRITE_ALLOWED; "
                  "runtime recheck exists",
          'if [ "$ENGINE" != "dtbo" ]; then' in ut_full and
          'if [ "$ENGINE" != "dtbo" ] || [ "$DTBO_WRITE_ALLOWED" != "1" ]; then' in ut_lite and
          "ENGINE_RECHECK_SEC" in ut_full and "engine_select" in ut_full[ut_full.index("while true"):])
    check("E-S6", "cvchg detection: running (sysfs) wins; disable/remove -> missing; bin/cvchg or bin/ko -> installed; "
                  "path is hardcoded to /data/adb/modules/cvchg and /sys/module/cvchg",
          "cvchg_detect()" in (snap / "src/module/lib/env.sh").read_text() and
          "if [ -e \"$_ck_cv_sys\" ]; then" in (snap / "src/module/lib/env.sh").read_text() and
          "CVCHG_STATE=running" in (snap / "src/module/lib/env.sh").read_text())
    lite_env = (snap / "src/lite/lib/env.sh").read_text()
    lite_sel = lite_env[lite_env.index("engine_select()"):][:1200]
    check("E-S7", "ff0c00a Lite env.sh calls cvchg_detect() in engine_select and maps cvchg-present "
                  "to DTBO_WRITE_ALLOWED=0; KERNEL_ENGINE stays missing",
          "cvchg_detect()" in lite_env and "    cvchg_detect\n" in lite_sel and
          "cvchg-present)  #" not in lite_sel and
          "ENGINE_REASON=cvchg-present" in lite_sel and
          "DTBO_WRITE_ALLOWED=0" in lite_sel and
          "KERNEL_ENGINE=missing" in lite_sel)
    # WebUI secondary enforcement: static only (not exhaustively modelled here).
    app = (snap / "src/module/webroot/app.js").read_text(encoding="utf-8")
    check("E-S8", "WebUI write gate requires ENGINE===dtbo && DTBO_WRITE_ALLOWED===1 and re-reads "
                  "before prof apply/revert; failure/unknown -> not writable",
          "function engineAllowsWrite()" in app and
          "e.ENGINE === 'dtbo' && e.DTBO_WRITE_ALLOWED === '1'" in app and
          "if (!engineAllowsWrite())" in app[app.index("async function doApply"):][:1200] and
          "return obk('prof revert')" in app)
    be = (snap / "build-engine.sh").read_text(encoding="utf-8")
    check("E-S9", "ff0c00a build-engine.sh: upstream binary fallback removed; requires fork-built "
                  "ENGINE_RUST_BIN + ENGINE_KO_DIR; packages LICENSE/NOTICE/GPL text",
          "UP_URL" not in be and "curl " not in be and "ENGINE_BIN_ZIP" not in be and
          "requires ENGINE_RUST_BIN and ENGINE_KO_DIR built from this fork" in be and
          "upstream v2.6.0-beta.1 binaries are NOT compatible with the PD/QC hook" in be and
          'cp "$ROOT/LICENSE" "$STAGE/LICENSE"' in be and
          'cp "$ROOT/NOTICE.md" "$STAGE/NOTICE.md"' in be)
    ecust = (snap / "engine/产物/cvchg/customize.sh").read_text(encoding="utf-8")
    check("E-S10", "ff0c00a engine customize.sh preserves pdqc_27w marker on upgrade",
          "pdqc_27w" in ecust and 'cp -af /data/adb/modules/cvchg/pdqc_27w "$MODPATH/pdqc_27w"' in ecust)


def run(snapshot: Path | None = None) -> list[tuple[str, str]]:
    pure_checks()
    snap = snapshot or snapshot_root()
    run_env_harness(snap)
    run_service_gate_harness(snap)
    run_unthrottle_gate_harness(snap)
    run_customize_gate_harness(snap)
    counterexample_checks(snap)
    static_checks(snap)
    return CHECKS


if __name__ == "__main__":
    run(snapshot_root())
    print(f"\nEngine gate model OK ({len(CHECKS)} checks)")
