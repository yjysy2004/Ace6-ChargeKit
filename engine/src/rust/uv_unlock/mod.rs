// SPDX-License-Identifier: GPL-2.0-only
// Thin declarative I/O shell for Mode A1 shutdown-voltage unlock.
// Pure userspace `/proc/oplus-votable/{GAUGE,TARGET}_SHUTDOWN_VOLTAGE` override + optional
// `oplusdevicepolicy` super-power-saving suppression; zero `.ko`, zero gauge chip writes,
// fail-closed conflict guard against standalone `uvctl` / `uv2800` modules.

pub mod dt;
pub mod policy;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::sys::{
    chmod_mode, find_cmd, parse_i64_strict, read_battery_log, read_full, read_trimmed,
    write_atomic, write_atomic_bytes, write_raw_line, DirLock, SysEnv,
};
use crate::units::{CellMv, CellSeries};

pub use policy::{
    derive_uv_policy, is_binder_parcel_ok, DesiredUvHw, DtDdrcSummary, PolicyOrigState, UvCapState,
    UvConfig, UvConflict, UvDecisionError, UvObs, UvPolicy, UvPolicyState, UvUnsupportedReason,
    UvVotableSnap,
};

pub const VOT_GAUGE_SHUTDOWN: &str = "GAUGE_SHUTDOWN_VOLTAGE";
pub const VOT_TARGET_SHUTDOWN: &str = "TARGET_SHUTDOWN_VOLTAGE";
pub const POLICY_KEY: &str = "oplus_diable_super_power_saving_mode";

/// Outcome of reconciling Mode A1 hardware state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UvApplyOutcome {
    pub desired: DesiredUvHw,
    pub policy_warn: Option<String>,
}

/// Structured error returned by WebUI `set_conf` / `reset_conf` reconciliation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UvApplyError {
    pub code: &'static str,
    pub detail: String,
}

impl From<UvDecisionError> for UvApplyError {
    fn from(e: UvDecisionError) -> Self {
        Self {
            code: e.code(),
            detail: e.detail(),
        }
    }
}

fn module_dir_is_active(modules_root: &Path, self_mod_dir: &Path, name: &str) -> bool {
    let dir = modules_root.join(name);
    if !dir.is_dir() || dir == self_mod_dir {
        return false;
    }
    !dir.join("disable").exists() && !dir.join("remove").exists()
}

/// Detect whether standalone `uvctl` or legacy `uv2800` is loaded or active, reusing an optional
/// pre-read `/proc/modules` snapshot (avoids duplicate procfs reads). Fail-closed: when active,
/// `cvchg` refuses to overwrite or clear shutdown votables.
pub fn detect_conflict(env: &SysEnv, proc_modules_text: Option<&str>) -> UvConflict {
    let owned;
    let mods_opt = match proc_modules_text {
        Some(s) => Some(s),
        None => {
            owned = read_full(&env.proc_modules);
            owned.as_deref()
        }
    };
    if let Some(mods) = mods_opt {
        for line in mods.lines() {
            if line.starts_with("uvctl ") {
                return UvConflict::Uvctl;
            }
            if line.starts_with("uv2800 ") {
                return UvConflict::Uv2800;
            }
        }
    }
    if module_dir_is_active(&env.modules_root, &env.mod_dir, "uvctl") {
        return UvConflict::Uvctl;
    }
    if module_dir_is_active(&env.modules_root, &env.mod_dir, "uv2800") {
        return UvConflict::Uv2800;
    }
    UvConflict::None
}

/// Cached DTBO `ddrc_strategy` summary probe (zero recursive DT walks on hot WebUI polls).
/// Never writes a negative cache (`has_ddrc=0`) when `batt_dir` is not ready yet or when
/// multiple `<battery_type>` DT children exist while `battery_type` sysfs is absent.
pub fn probe_ddrc_summary(env: &SysEnv) -> DtDdrcSummary {
    let cache = env.dt_ddrc_cache_file();
    if let Some(raw) = read_trimmed(&cache) {
        if let Some(parsed) = DtDdrcSummary::from_cache_line(&raw) {
            return parsed;
        }
    }
    if !env.dt_root.is_dir() {
        return DtDdrcSummary::default();
    }
    let batt_ready = env.batt_dir.is_dir();
    let btype = read_trimmed(&env.batt_dir.join("battery_type"));
    match dt::probe_dt_spec(&env.dt_root, btype.as_deref()) {
        Ok(spec) => {
            let ddrc_rel = spec
                .ddrc_dir
                .strip_prefix(&env.dt_root)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let summary = DtDdrcSummary {
                has_ddrc: true,
                uv_thr_mv: spec.uv_thr_mv,
                fresh_vbat0_mv: Some(spec.fresh_vbat0_mv),
                fresh_vbat1_mv: Some(spec.fresh_vbat1_mv),
                ddrc_rel,
            };
            let _ = write_atomic(&cache, &summary.to_cache_line(), 0o644, false);
            summary
        }
        Err(err) => {
            let summary = DtDdrcSummary::default();
            if batt_ready && !err.is_transient() {
                let _ = write_atomic(&cache, &summary.to_cache_line(), 0o644, false);
            }
            summary
        }
    }
}

/// Runtime DT-derived Mode A1 voltage policy (cached in `logs/.dt_ddrc`).
pub fn probe_uv_policy(env: &SysEnv) -> Option<UvPolicy> {
    derive_uv_policy(&probe_ddrc_summary(env))
}

/// Resolve full Mode A1 capability state (`Conflict` > `NoVotable` > `NoDdrcTable` > `Ready`),
/// reusing an optional pre-probed `UvPolicy` and single-read `/proc/modules` snapshot.
pub fn resolve_uv_cap(
    env: &SysEnv,
    pre_uv_policy: Option<Option<UvPolicy>>,
    proc_modules_text: Option<&str>,
) -> UvCapState {
    let conflict = detect_conflict(env, proc_modules_text);
    if conflict != UvConflict::None {
        return UvCapState::Conflict(conflict);
    }
    if !env.vot_dir.join(VOT_GAUGE_SHUTDOWN).is_dir() {
        return UvCapState::Unsupported(UvUnsupportedReason::NoVotable);
    }
    let uv_pol = match pre_uv_policy {
        Some(p) => p,
        None => probe_uv_policy(env),
    };
    match uv_pol {
        Some(pol) => UvCapState::Ready(pol),
        None => UvCapState::Unsupported(UvUnsupportedReason::NoDdrcTable),
    }
}

fn load_policy_state(env: &SysEnv) -> UvPolicyState {
    read_full(&env.uv_policy_state_file())
        .map(|s| UvPolicyState::parse_str(&s))
        .unwrap_or_default()
}

fn save_policy_state(env: &SysEnv, st: &UvPolicyState) {
    let path = env.uv_policy_state_file();
    if st.is_clean() {
        let _ = fs::remove_file(&path);
    } else {
        let _ = write_atomic(&path, &st.serialize(), 0o644, true);
    }
}

/// Read single-cell live battery voltage in mV (`power_supply/battery/voltage_now` with strict
/// single-cell `<= 4700mV` / 2S-pack disambiguation -> `battery_log.vbat_mv` fallback).
pub fn read_live_vbat_mv(
    env: &SysEnv,
    cell_series: CellSeries,
    cached_blog_vbat: Option<i64>,
) -> Option<CellMv> {
    if let Some(raw) = read_trimmed(&env.ps_batt_dir.join("voltage_now"))
        .and_then(|s| parse_i64_strict(&s))
        .filter(|&v| v > 0)
    {
        let mv = if raw > 20_000 { raw / 1000 } else { raw };
        // Single-cell Li-ion/Si-C voltage is strictly <= 4700mV; a reading in 4701..=9400mV on 2S
        // is pack voltage (e.g. deep-discharged 2550mV/cell = 5100mV pack) and must be halved.
        let cell_mv = if mv <= 4700 {
            Some(mv)
        } else if cell_series == CellSeries::S2 && mv <= 9400 {
            Some(mv / 2)
        } else {
            None
        };
        if let Some(v) = cell_mv.filter(|&v| (2000..=4700).contains(&v)) {
            return Some(CellMv(v));
        }
    }
    cached_blog_vbat
        .or_else(|| read_battery_log(env).map(|b| b.vbat_mv))
        .filter(|&v| (2000..=4700).contains(&v))
        .map(CellMv)
}

/// Single-pass read of `/proc/oplus-votable/GAUGE_SHUTDOWN_VOLTAGE`.
pub fn read_shutdown_votable(env: &SysEnv) -> UvVotableSnap {
    let dir = env.vot_dir.join(VOT_GAUGE_SHUTDOWN);
    if !dir.is_dir() {
        return UvVotableSnap::default();
    }
    let force_active = read_trimmed(&dir.join("force_active")).as_deref() == Some("1");
    let force_val = read_trimmed(&dir.join("force_val"))
        .and_then(|s| parse_i64_strict(&s))
        .unwrap_or(0);
    let status = read_full(&dir.join("status"))
        .map(|text| policy::parse_shutdown_status(&text))
        .unwrap_or_default();
    UvVotableSnap {
        exists: true,
        force_active,
        force_val,
        status,
    }
}

fn eval_live_ddrc_cached_dir(
    env: &SysEnv,
    pre_counts: Option<i64>,
    pre_cc: Option<i64>,
    pre_temp_01c: Option<i64>,
) -> Option<dt::DdrcEval> {
    if !env.dt_root.is_dir() {
        return None;
    }
    let summary = probe_ddrc_summary(env);
    if !summary.has_ddrc || summary.ddrc_rel.is_empty() {
        return None;
    }
    let ddrc_dir = env.dt_root.join(&summary.ddrc_rel);
    if !ddrc_dir.is_dir() {
        return None;
    }
    let common = env.common_dir();
    let counts = pre_counts.or_else(|| {
        read_trimmed(&common.join("deep_dischg_counts")).and_then(|s| parse_i64_strict(&s))
    })?;
    let cc = pre_cc.or_else(|| {
        read_trimmed(&env.batt_dir.join("battery_cc")).and_then(|s| parse_i64_strict(&s))
    })?;
    let cali = read_trimmed(&common.join("deep_dischg_count_cali"))
        .and_then(|s| parse_i64_strict(&s))
        .unwrap_or(0);
    let temp_01c = pre_temp_01c
        .or_else(|| read_trimmed(&env.ps_batt_dir.join("temp")).and_then(|s| parse_i64_strict(&s)));
    dt::eval_ddrc_dir_fast(
        &ddrc_dir,
        dt::DdrcEvalInput {
            counts,
            cc,
            cali,
            temp_01c,
        },
    )
    .ok()
}

fn eval_live_ddrc_with_spec(env: &SysEnv, spec: &dt::DtDdrcSpec) -> Option<dt::DdrcEval> {
    let common = env.common_dir();
    let counts = read_trimmed(&common.join("deep_dischg_counts"))
        .and_then(|s| parse_i64_strict(&s))?;
    let cc = read_trimmed(&env.batt_dir.join("battery_cc"))
        .and_then(|s| parse_i64_strict(&s))?;
    let cali = read_trimmed(&common.join("deep_dischg_count_cali"))
        .and_then(|s| parse_i64_strict(&s))
        .unwrap_or(0);
    let temp_01c = read_trimmed(&env.ps_batt_dir.join("temp")).and_then(|s| parse_i64_strict(&s));
    dt::eval_ddrc_with_spec(
        spec,
        dt::DdrcEvalInput {
            counts,
            cc,
            cali,
            temp_01c,
        },
    )
    .ok()
}

/// Collect a coherent single-pass observation snapshot for `decide_uv_hw`.
/// Skips DT DDRC fallback entirely when `cap` is not `Ready` (zero DT scans on unsupported/conflict devices).
/// Pass `pre_ddrc_vbat0: Some(...)` when the caller already evaluated DDRC in the same tick to uphold single-read.
pub fn read_uv_obs(
    env: &SysEnv,
    cap: UvCapState,
    cell_series: CellSeries,
    policy_state: &UvPolicyState,
    cached_blog_vbat: Option<i64>,
    pre_ddrc_vbat0: Option<Option<CellMv>>,
) -> UvObs {
    let gauge_shutdown = read_shutdown_votable(env);
    let target_dir = env.vot_dir.join(VOT_TARGET_SHUTDOWN);
    let target_shutdown_exists = target_dir.is_dir();
    let target_shutdown_forced = target_shutdown_exists
        && read_trimmed(&target_dir.join("force_active")).as_deref() == Some("1");
    let vbat_now = read_live_vbat_mv(env, cell_series, cached_blog_vbat);
    let vbat_uv = read_trimmed(&env.batt_dir.join("vbat_uv"))
        .and_then(|s| parse_i64_strict(&s))
        .filter(|&v| (2000..=5000).contains(&v))
        .map(CellMv);
    // O(1) cached-dir fallback only when device is Ready and vendor status voters are absent.
    let orig_vbat0_dt = if cap.is_ready() && gauge_shutdown.vendor_shutdown_mv().is_none() {
        match pre_ddrc_vbat0 {
            Some(v) => v,
            None => eval_live_ddrc_cached_dir(env, None, None, None).map(|ev| ev.vbat0_mv),
        }
    } else {
        None
    };
    UvObs {
        gauge_shutdown,
        target_shutdown_exists,
        target_shutdown_forced,
        vbat_now,
        vbat_uv,
        orig_vbat0_dt,
        policy_applied: policy_state.applied,
    }
}

fn write_force_active(path: &Path, val: &str) -> Result<(), String> {
    chmod_mode(path, 0o644);
    let res = write_raw_line(path, val).map_err(|e| format!("write {} failed: {}", path.display(), e));
    chmod_mode(path, 0o444);
    res
}

/// Idempotently force a shutdown votable (`force_val` first, then `force_active=1`, readback check).
fn force_set_shutdown_votable(env: &SysEnv, node: &str, mv: CellMv) -> Result<bool, String> {
    if env.dry_run {
        return Ok(true);
    }
    let dir = env.vot_dir.join(node);
    if !dir.is_dir() {
        return Ok(false);
    }
    let fv_path = dir.join("force_val");
    let fa_path = dir.join("force_active");
    if !fv_path.exists() || !fa_path.exists() {
        return Err(format!("missing force_val/force_active in {}", dir.display()));
    }

    let want_val = mv.0.to_string();
    let cur_act = read_trimmed(&fa_path).unwrap_or_default();
    let cur_val = read_trimmed(&fv_path).unwrap_or_default();
    if cur_act == "1" && cur_val == want_val {
        chmod_mode(&fa_path, 0o444);
        return Ok(true);
    }

    chmod_mode(&fv_path, 0o644);
    let wv = write_raw_line(&fv_path, &want_val)
        .map_err(|e| format!("write {} failed: {}", fv_path.display(), e));
    chmod_mode(&fv_path, 0o444);
    wv?;

    write_force_active(&fa_path, "1")?;

    let rb_act = read_trimmed(&fa_path).unwrap_or_default();
    let rb_val = read_trimmed(&fv_path).unwrap_or_default();
    if rb_act != "1" || rb_val != want_val {
        return Err(format!(
            "{} readback mismatch: active={} val={} (want 1/{})",
            node, rb_act, rb_val, want_val
        ));
    }
    Ok(true)
}

/// Idempotently release a shutdown votable back to vendor voters (`force_active=0`, `force_val=0`).
fn force_clear_shutdown_votable(env: &SysEnv, node: &str) -> Result<bool, String> {
    if env.dry_run {
        return Ok(true);
    }
    let dir = env.vot_dir.join(node);
    if !dir.is_dir() {
        return Ok(false);
    }
    let fv_path = dir.join("force_val");
    let fa_path = dir.join("force_active");
    if !fa_path.exists() {
        return Ok(false);
    }

    let cur_act = read_trimmed(&fa_path).unwrap_or_default();
    let cur_val = read_trimmed(&fv_path).unwrap_or_default();
    if cur_act == "0" && (cur_val.is_empty() || cur_val == "0") {
        chmod_mode(&fa_path, 0o444);
        return Ok(true);
    }

    write_force_active(&fa_path, "0")?;
    if fv_path.exists() {
        chmod_mode(&fv_path, 0o644);
        let _ = write_raw_line(&fv_path, "0");
        chmod_mode(&fv_path, 0o444);
    }
    let rb_act = read_trimmed(&fa_path).unwrap_or_default();
    if rb_act != "0" {
        return Err(format!("{} clear readback mismatch: active={}", node, rb_act));
    }
    Ok(true)
}

fn apply_super_ps_policy(
    env: &SysEnv,
    state: &mut UvPolicyState,
    max_wait_secs: u64,
    stop_flag: Option<&AtomicBool>,
) -> Result<(), String> {
    if env.dry_run {
        state.applied = true;
        state.last_warn.clear();
        return Ok(());
    }

    let su = find_cmd("su");
    let probe_cmd = format!("service call oplusdevicepolicy 4 s16 {} i32 1", POLICY_KEY);
    let attempts = max_wait_secs.max(1);
    let mut ready = false;
    for i in 0..attempts {
        if stop_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err("interrupted".to_string());
        }
        if let Ok(o) = Command::new(&su)
            .args(["1000", "-c", &probe_cmd])
            .output()
        {
            let txt = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            if o.status.success() && is_binder_parcel_ok(&txt) {
                ready = true;
                break;
            }
            if txt.contains("Transaction too large") {
                return Err("oplusdevicepolicy Transaction too large".to_string());
            }
        }
        if i + 1 < attempts {
            thread::sleep(Duration::from_secs(1));
        }
    }
    if !ready {
        return Err("oplusdevicepolicy_unavailable".to_string());
    }

    let mut next_orig = state.orig;
    if !state.applied {
        if env.policy_xml.is_file() {
            let data = fs::read(&env.policy_xml)
                .map_err(|e| format!("read original policy xml failed: {}", e))?;
            let bak = env.uv_policy_backup_file();
            write_atomic_bytes(&bak, &data, 0o600, true)
                .map_err(|e| format!("backup policy xml failed: {}", e))?;
            next_orig = PolicyOrigState::Existed;
        } else {
            next_orig = PolicyOrigState::Absent;
        }
    }

    let set_cmd = format!(
        "service call oplusdevicepolicy 1 s16 {} s16 true i32 1",
        POLICY_KEY
    );
    let out = Command::new(&su)
        .args(["1000", "-c", &set_cmd])
        .output()
        .map_err(|e| format!("oplusdevicepolicy exec failed: {}", e))?;
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() && is_binder_parcel_ok(&txt) {
        state.orig = next_orig;
        state.applied = true;
        state.last_warn.clear();
        Ok(())
    } else {
        Err("oplusdevicepolicy_set_failed".to_string())
    }
}

fn restore_super_ps_policy(env: &SysEnv, state: &mut UvPolicyState) {
    if env.dry_run {
        state.applied = false;
        state.orig = PolicyOrigState::None;
        state.last_warn.clear();
        return;
    }
    // 1. Clear runtime policy in system_server FIRST so it does not rewrite XML afterwards.
    let su = find_cmd("su");
    let cmd = format!(
        "service call oplusdevicepolicy 1 s16 {} s16 false i32 1",
        POLICY_KEY
    );
    let _ = Command::new(&su)
        .args(["1000", "-c", &cmd])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    thread::sleep(Duration::from_millis(200));

    // 2. Restore original XML or remove newly-created XML cleanly.
    match state.orig {
        PolicyOrigState::Existed => {
            let bak = env.uv_policy_backup_file();
            if bak.is_file() {
                if let Ok(data) = fs::read(&bak) {
                    if write_atomic_bytes(&env.policy_xml, &data, 0o600, true).is_ok() {
                        let _ = Command::new(find_cmd("chown"))
                            .args(["system:system", &env.policy_xml.to_string_lossy()])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        let _ = Command::new(find_cmd("restorecon"))
                            .arg(&env.policy_xml)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        let _ = fs::remove_file(&bak);
                    }
                }
            }
        }
        PolicyOrigState::Absent => {
            let _ = fs::remove_file(&env.policy_xml);
        }
        PolicyOrigState::None => {}
    }
    state.applied = false;
    state.orig = PolicyOrigState::None;
    state.last_warn.clear();
}

fn reconcile_desired(
    env: &SysEnv,
    desired: DesiredUvHw,
    state: &mut UvPolicyState,
    policy_wait_secs: u64,
    stop_flag: Option<&AtomicBool>,
) -> Result<Option<String>, UvApplyError> {
    match desired {
        DesiredUvHw::NoOp => Ok(None),
        DesiredUvHw::Disabled {
            clear_shutdown_votables,
            restore_super_ps,
        } => {
            if clear_shutdown_votables {
                if let Err(e) = force_clear_shutdown_votable(env, VOT_GAUGE_SHUTDOWN) {
                    return Err(UvApplyError {
                        code: "write_failed",
                        detail: e,
                    });
                }
                let _ = force_clear_shutdown_votable(env, VOT_TARGET_SHUTDOWN);
            }
            if restore_super_ps {
                restore_super_ps_policy(env, state);
            } else {
                state.last_warn.clear();
            }
            save_policy_state(env, state);
            Ok(None)
        }
        DesiredUvHw::ActiveA1 {
            target_mv,
            no_super_ps,
        } => {
            match force_set_shutdown_votable(env, VOT_GAUGE_SHUTDOWN, target_mv) {
                Ok(true) => {}
                Ok(false) => {
                    return Err(UvApplyError {
                        code: "uv_unsupported_device",
                        detail: "no_votable".to_string(),
                    });
                }
                Err(e) => {
                    return Err(UvApplyError {
                        code: "write_failed",
                        detail: e,
                    });
                }
            }
            let _ = force_set_shutdown_votable(env, VOT_TARGET_SHUTDOWN, target_mv);

            let mut warn = None;
            if no_super_ps {
                if !state.applied {
                    if let Err(e) = apply_super_ps_policy(env, state, policy_wait_secs, stop_flag) {
                        state.last_warn = e.clone();
                        warn = Some(e);
                    }
                }
            } else if state.applied || !state.last_warn.is_empty() {
                if state.applied {
                    restore_super_ps_policy(env, state);
                } else {
                    state.last_warn.clear();
                }
            }
            save_policy_state(env, state);
            Ok(warn)
        }
    }
}

/// Strongly-typed request parameters for Mode A1 hardware reconciliation.
#[derive(Clone, Copy)]
pub struct UvReconcileReq<'a> {
    pub cfg: UvConfig,
    pub cell_series: CellSeries,
    pub allow_low_volt: bool,
    pub policy_wait_secs: u64,
    pub stop_flag: Option<&'a AtomicBool>,
}

/// Reconcile Mode A1 hardware state assuming caller ALREADY holds `logs/.uv.lock`
/// (eliminates TOCTOU between validation, hardware reconciliation, and `cvchg.conf` writes).
pub fn reconcile_from_conf_unlocked(
    env: &SysEnv,
    req: UvReconcileReq<'_>,
) -> Result<UvApplyOutcome, UvApplyError> {
    let cap = resolve_uv_cap(env, None, None);
    let mut state = load_policy_state(env);
    let obs = read_uv_obs(env, cap, req.cell_series, &state, None, None);
    let desired = policy::decide_uv_hw(cap, req.cfg, &obs, req.allow_low_volt)?;
    let policy_warn =
        reconcile_desired(env, desired, &mut state, req.policy_wait_secs, req.stop_flag)?;
    Ok(UvApplyOutcome {
        desired,
        policy_warn,
    })
}

/// Reconcile Mode A1 hardware state under `logs/.uv.lock`.
pub fn reconcile_from_conf(
    env: &SysEnv,
    req: UvReconcileReq<'_>,
) -> Result<UvApplyOutcome, UvApplyError> {
    let _lock = DirLock::acquire(env.uv_lock_dir(), 40).ok_or_else(|| UvApplyError {
        code: "lock_busy",
        detail: "uv_lock".to_string(),
    })?;
    reconcile_from_conf_unlocked(env, req)
}

/// Boot-time Mode A1 sync called by `service.rs` once drivers stabilize (before `cvchg wait`).
/// Never fails boot; returns a concise human-readable log summary.
pub fn sync_on_boot(
    env: &SysEnv,
    cfg: UvConfig,
    cell_series: CellSeries,
    stop_flag: &AtomicBool,
) -> String {
    let req = UvReconcileReq {
        cfg,
        cell_series,
        allow_low_volt: false,
        policy_wait_secs: 10,
        stop_flag: Some(stop_flag),
    };
    match reconcile_from_conf(env, req) {
        Ok(out) => match out.desired {
            DesiredUvHw::NoOp => {
                if cfg.enable {
                    "noop".to_string()
                } else {
                    "disabled".to_string()
                }
            }
            DesiredUvHw::Disabled { .. } => "restored".to_string(),
            DesiredUvHw::ActiveA1 {
                target_mv,
                no_super_ps,
            } => {
                if let Some(w) = out.policy_warn {
                    format!(
                        "a1 active target={}mV no_super_ps={} (policy_warn={})",
                        target_mv.0,
                        u8::from(no_super_ps),
                        w
                    )
                } else {
                    format!(
                        "a1 active target={}mV no_super_ps={}",
                        target_mv.0,
                        u8::from(no_super_ps)
                    )
                }
            }
        },
        Err(e) => format!("skipped({}:{})", e.code, e.detail),
    }
}

/// Zero-residue cleanup invoked during `cvchg uninstall`.
/// Respects conflict guard so uninstalling `cvchg` never clears an active standalone `uvctl`.
pub fn cleanup_on_uninstall(env: &SysEnv) -> String {
    let _lock = DirLock::acquire(env.uv_lock_dir(), 20);
    let conflict = detect_conflict(env, None);
    let mut state = load_policy_state(env);
    let mut cleared = false;

    if conflict == UvConflict::None {
        if force_clear_shutdown_votable(env, VOT_GAUGE_SHUTDOWN).unwrap_or(false) {
            cleared = true;
        }
        let _ = force_clear_shutdown_votable(env, VOT_TARGET_SHUTDOWN);
        if state.applied || state.orig != PolicyOrigState::None {
            restore_super_ps_policy(env, &mut state);
        }
    }

    let _ = fs::remove_file(env.uv_policy_state_file());
    let _ = fs::remove_file(env.uv_policy_backup_file());
    let _ = fs::remove_file(env.dt_ddrc_cache_file());
    format!(
        "conflict={} vot_cleared={}",
        conflict.as_str(),
        u8::from(cleared)
    )
}

/// Context passed from `webui/status.rs` to reuse already-read snapshots (single-read invariant).
pub struct UvStatusCtx<'a> {
    pub cfg: UvConfig,
    pub cell_series: CellSeries,
    pub pre_uv_policy: Option<UvPolicy>,
    pub proc_modules: Option<&'a str>,
    pub blog_vbat_mv: Option<i64>,
    pub batt_temp_01c: Option<i64>,
    pub batt_cycle: Option<i64>,
    pub deep_dischg_counts: Option<i64>,
}

/// Emit Mode A1 status keys for `webui status` (strictly `KEY=VALUE` protocol).
pub fn emit_status_kv(env: &SysEnv, ctx: UvStatusCtx<'_>) -> String {
    let cap = resolve_uv_cap(env, Some(ctx.pre_uv_policy), ctx.proc_modules);
    let state = load_policy_state(env);
    let pol = cap.policy();
    let ddrc_eval = if pol.is_some() || ctx.pre_uv_policy.is_some() {
        eval_live_ddrc_cached_dir(env, ctx.deep_dischg_counts, ctx.batt_cycle, ctx.batt_temp_01c)
    } else {
        None
    };
    let obs = read_uv_obs(
        env,
        cap,
        ctx.cell_series,
        &state,
        ctx.blog_vbat_mv,
        Some(ddrc_eval.as_ref().map(|ev| ev.vbat0_mv)),
    );

    let supported = u8::from(cap.is_ready());
    let active = u8::from(cap.is_ready() && obs.gauge_shutdown.force_active);
    let target_eff = match (ctx.cfg.enable, pol) {
        (true, Some(p)) => p.resolve_target(ctx.cfg.target_mv).0,
        _ => 0,
    };
    let eff_sd = if obs.gauge_shutdown.force_active && obs.gauge_shutdown.force_val > 0 {
        obs.gauge_shutdown.force_val
    } else {
        obs.gauge_shutdown
            .status
            .effective_val
            .or_else(|| obs.vbat_uv.map(|v| v.0))
            .unwrap_or(0)
    };
    let orig_v0 = ddrc_eval
        .as_ref()
        .map(|ev| ev.vbat0_mv)
        .or_else(|| obs.gauge_shutdown.vendor_shutdown_mv())
        .or(obs.orig_vbat0_dt)
        .or_else(|| pol.map(|p| p.fresh_vbat0))
        .map(|v| v.0)
        .unwrap_or(0);
    let orig_v1 = ddrc_eval.as_ref().map(|ev| ev.vbat1_mv.0).unwrap_or(0);

    let mut out = String::with_capacity(512);
    out.push_str(&format!("UV_SUPPORTED={}\n", supported));
    out.push_str(&format!("UV_UNSUPPORTED_REASON={}\n", cap.reason_str()));
    out.push_str(&format!("UV_CONFLICT={}\n", cap.conflict().as_str()));
    out.push_str(&format!(
        "UV_UV_THR_MV={}\n",
        pol.map(|p| p.uv_thr.0).unwrap_or(0)
    ));
    out.push_str(&format!(
        "UV_FRESH_V0_MV={}\n",
        pol.map(|p| p.fresh_vbat0.0).unwrap_or(0)
    ));
    out.push_str(&format!(
        "UV_FRESH_V1_MV={}\n",
        pol.map(|p| p.fresh_vbat1.0).unwrap_or(0)
    ));
    out.push_str(&format!(
        "UV_MIN_MV={}\n",
        pol.map(|p| p.min_mv.0).unwrap_or(0)
    ));
    out.push_str(&format!(
        "UV_MAX_MV={}\n",
        pol.map(|p| p.max_mv.0).unwrap_or(0)
    ));
    out.push_str(&format!(
        "UV_DEFAULT_TARGET_MV={}\n",
        pol.map(|p| p.default_target.0).unwrap_or(0)
    ));
    out.push_str(&format!("UV_ACTIVE={}\n", active));
    out.push_str(&format!("UV_TARGET_EFF_MV={}\n", target_eff));
    out.push_str(&format!("UV_EFF_SHUTDOWN_MV={}\n", eff_sd));
    out.push_str(&format!("UV_ORIG_VBAT0_MV={}\n", orig_v0));
    out.push_str(&format!("UV_ORIG_VBAT1_MV={}\n", orig_v1));
    out.push_str(&format!(
        "UV_VBAT_UV_MV={}\n",
        obs.vbat_uv.map(|v| v.0).unwrap_or(0)
    ));
    out.push_str(&format!("UV_POLICY_APPLIED={}\n", u8::from(state.applied)));
    out.push_str(&format!("UV_POLICY_WARN={}\n", state.last_warn));
    out
}

/// Emit sanitized read-only `[UV_SHUTDOWN]` diagnostic section for `cvchg recon` and `bundle`.
pub fn emit_recon_section(env: &SysEnv, cell_series: CellSeries) -> String {
    let cap = resolve_uv_cap(env, None, None);
    let state = load_policy_state(env);
    let obs = read_uv_obs(env, cap, cell_series, &state, None, None);
    let btype = read_trimmed(&env.batt_dir.join("battery_type")).unwrap_or_else(|| "NA".into());

    let mut out = String::with_capacity(512);
    out.push_str("[UV_SHUTDOWN]\n");
    out.push_str(&format!(
        "uv_supported={} reason={} conflict={}\n",
        u8::from(cap.is_ready()),
        cap.reason_str(),
        cap.conflict().as_str()
    ));
    if let Some(p) = cap.policy() {
        out.push_str(&format!(
            "uv_range={}..{} default={} uv_thr={} fresh_v0={} fresh_v1={}\n",
            p.min_mv.0, p.max_mv.0, p.default_target.0, p.uv_thr.0, p.fresh_vbat0.0, p.fresh_vbat1.0
        ));
    }
    out.push_str(&format!(
        "battery_type={} vbat_uv={:?} vbat_now={:?} policy_applied={}\n",
        btype,
        obs.vbat_uv.map(|v| v.0),
        obs.vbat_now.map(|v| v.0),
        u8::from(state.applied)
    ));
    out.push_str(&format!(
        "gauge_shutdown: exists={} force={}/{} eff={:?} deep={:?} spec={:?}\n",
        u8::from(obs.gauge_shutdown.exists),
        u8::from(obs.gauge_shutdown.force_active),
        obs.gauge_shutdown.force_val,
        obs.gauge_shutdown.status.effective_val,
        obs.gauge_shutdown.status.deep_count_val,
        obs.gauge_shutdown.status.spec_val
    ));
    out.push_str(&format!(
        "target_shutdown_exists={}\n",
        u8::from(obs.target_shutdown_exists)
    ));
    if let Ok(spec) = dt::probe_dt_spec(
        &env.dt_root,
        (btype != "NA").then_some(btype.as_str()),
    ) {
        out.push_str(&format!(
            "dt_ddrc={} batt_node={} top_level={} dual={} temp_bands={} v0_span={}..{}\n",
            spec.ddrc_dir.display(),
            spec.batt_node,
            u8::from(spec.is_top_level),
            u8::from(spec.dual_ddrc),
            spec.temp_range.len() + 1,
            spec.table_min_v0_mv.0,
            spec.table_max_v0_mv.0
        ));
        if let Some(ev) = eval_live_ddrc_with_spec(env, &spec) {
            out.push_str(&format!(
                "ddrc_eval: node={} ratio={} region={}({}) temp={}({}) -> orig_v0={} orig_v1={}\n",
                ev.batt_node,
                ev.ratio,
                ev.region,
                ev.region_name,
                ev.temp_idx,
                ev.temp_name,
                ev.vbat0_mv.0,
                ev.vbat1_mv.0
            ));
        }
    } else {
        out.push_str("dt_ddrc=MISSING\n");
    }
    out.push('\n');
    out
}
