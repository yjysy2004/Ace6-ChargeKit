// SPDX-License-Identifier: GPL-2.0-only
// WebUI status snapshot builder (`cmd_status`) and phase/high-temp helpers.

use std::path::Path;

use crate::config::{load_config_and_policy, Config};
use crate::control::{
    effective_temp_bounds_with_svooc, parse_pps_unlock_stat, parse_svooc_stat, parse_warm_stat,
    pps_55w_unlock_active, read_effective_temp_bounds,
};
use crate::device::{DevicePolicy, PlatformCaps};
use crate::power::{cap_for_proto, ProtoCapReq};
use crate::sys::{
    find_module_pids_fast, ht_hold_is_active, parse_i64_strict, parse_kernel_bool,
    parse_u64_strict, plc_bypass_status, plc_force_buck_active, read_battery_log, read_full,
    read_num_val, read_real_fcc, read_trimmed, shell_temp_inject_active, SysEnv, MODULE_VERSION,
};
use crate::units::{CellMa, CellMv};

use super::csv::{list_csv_files_sorted, read_csv_text, validate_csv_name};

fn read_log_phase_flags(log_file: &Path) -> (bool, bool) {
    let mut term = false;
    let mut ht = false;
    if let Some(content) = read_full(log_file) {
        for line in content.lines() {
            if line.contains("start cvchg")
                || line.contains("STARTUP_CLEANUP")
                || line.contains("STOP_AND_CLEAR")
                || (line.contains("cvchg ") && line.contains(" start"))
            {
                term = false;
                ht = false;
            }
            if line.contains("HIGH_TEMP_RELEASE")
                || line.contains("HIGH_TEMP_HOLD")
                || line.contains("HIGH_TEMP_BOOT_HOLD")
            {
                ht = true;
            }
            if line.contains("HIGH_TEMP_RESUME") || line.contains("ENGAGE ") {
                ht = false;
            }
            if line.contains("DONE_FULL_RESUME") {
                term = false;
            }
            if line.contains("TERMINATE ") {
                term = true;
            }
        }
    }
    (term, ht)
}

/// Prefer lightweight `.state` file to check controller high-temp phase (avoids scanning
/// up to 512 KB `cvchg.log` on `set_conf` / `reset_conf`), falling back to log scan only if `.state` is absent.
pub(crate) fn read_ht_active_fast(env: &SysEnv, ctl_pid: u32) -> bool {
    if ctl_pid == 0 {
        return false;
    }
    if let Some(st_text) = read_full(&env.state_file()) {
        for line in st_text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "PHASE" {
                    return v.trim() == "high_temp";
                }
            }
        }
        return false;
    }
    read_log_phase_flags(&env.log_file()).1
}

fn read_module_version(env: &SysEnv) -> String {
    if let Some(content) = read_full(&env.prop_file()) {
        for line in content.lines() {
            if let Some(v) = line.strip_prefix("version=") {
                let t = v.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
    }
    MODULE_VERSION.to_string()
}

pub(super) fn ht_hold_status(
    env: &SysEnv,
    cfg: &Config,
    policy: &DevicePolicy,
    temp: Option<i64>,
    chgtype: Option<i64>,
    ctl_pid: u32,
    ht_active: bool,
) -> bool {
    let batt_fallback = if temp.is_none() || chgtype.is_none() {
        read_battery_log(env)
    } else {
        None
    };
    let t = temp.or_else(|| batt_fallback.as_ref().map(|b| b.batt_temp));
    let ct = chgtype
        .or_else(|| batt_fallback.as_ref().map(|b| b.charge_type))
        .filter(|&c| c > 0);
    let tb = read_effective_temp_bounds(env, cfg, policy, ct);
    if let Some(tv) = t {
        if tv >= tb.engage_max.0 {
            return true;
        }
        if tv <= tb.engage_resume.0 {
            return false;
        }
        if ht_hold_is_active(env, Some(tv), tb.engage_max.0, tb.engage_resume.0) {
            return true;
        }
        return ctl_pid != 0 && ht_active;
    }
    if ht_hold_is_active(env, None, tb.engage_max.0, tb.engage_resume.0) {
        return true;
    }
    ctl_pid != 0 && ht_active
}

pub fn cmd_status(env: &SysEnv) -> String {
    let mod_ver = read_module_version(env);
    let (cfg, policy) = load_config_and_policy(env);
    let night_active = cfg.night_thermal_enable == 1
        && crate::config::is_night_window(
            crate::sys::local_hhmm_if_locked(),
            cfg.night_thermal_start,
            cfg.night_thermal_end,
        );
    let eff_thermal_target = cfg.effective_thermal_target(night_active);
    let device_model = policy.model.clone();
    let mod_dis = u8::from(env.mod_dir.join("disable").is_file());
    let pids = find_module_pids_fast(env);

    let proc_modules = read_full(&env.proc_modules);
    let hook_ld = u8::from(
        proc_modules
            .as_deref()
            .is_some_and(|s| s.lines().any(|l| l.starts_with("cvchg "))),
    );
    let ko_last_err = read_trimmed(&env.ko_last_err_file()).unwrap_or_default();
    let read_hook = |name: &str| -> u8 {
        u8::from(parse_kernel_bool(
            &read_trimmed(&env.cvchg_param_dir.join(name)).unwrap_or_default(),
        ))
    };
    let hook_full = read_hook("full_hook");
    let hook_ladder = crate::control::LadderMode::from_kernel_str(
        &read_trimmed(&env.cvchg_param_dir.join("ladder_hook")).unwrap_or_default(),
    )
    .as_u8();
    let hook_warm = read_hook("warm_hook");
    let hook_pdo = read_hook("pdo_hook");
    let hook_pps_unlock = read_hook("pps_unlock_55w");
    let hook_svooc_full = read_hook("svooc_full_hook");
    let hook_svooc_warm = read_hook("svooc_warm_hook");
    let svooc_ibus_ma = read_num_val(&env.cvchg_param_dir.join("svooc_ibus_ma"));
    let svooc_init_cap_ma = read_num_val(&env.cvchg_param_dir.join("svooc_init_cap_ma"));
    let puc_stat = read_trimmed(&env.cvchg_param_dir.join("puc_stat")).unwrap_or_default();
    let full_stat = read_trimmed(&env.cvchg_param_dir.join("full_stat")).unwrap_or_default();
    let warm_stat = read_trimmed(&env.cvchg_param_dir.join("warm_stat")).unwrap_or_default();
    let pdo_stat = read_trimmed(&env.cvchg_param_dir.join("pdo_stat")).unwrap_or_default();
    let svooc_stat = read_trimmed(&env.cvchg_param_dir.join("svooc_stat")).unwrap_or_default();
    let tfg_stat = read_trimmed(&env.cvchg_param_dir.join("tfg_stat")).unwrap_or_default();
    let pps_unlock_stat =
        read_trimmed(&env.cvchg_param_dir.join("pps_unlock_stat")).unwrap_or_default();

    let mut puc_patched: u64 = 0;
    let mut puc_skipped: u64 = 0;
    {
        let parts: Vec<&str> = puc_stat.split_whitespace().collect();
        if parts.len() >= 2 {
            puc_patched = parse_u64_strict(parts[1]).unwrap_or(0);
        }
        if parts.len() >= 7 {
            puc_skipped = parse_u64_strict(parts[6]).unwrap_or(0);
        }
    }

    let batt_opt = read_battery_log(env);
    let batt_log_ok = u8::from(batt_opt.is_some());
    let (
        vbat_mv,
        ibat_raw,
        ui_soc,
        batt_soc,
        batt_temp,
        shell_temp,
        online,
        chgtype,
        vbus_mv,
        batt_rm,
        batt_fcc,
        batt_soh,
        batt_cycle,
    ) = match &batt_opt {
        Some(b) => (
            b.vbat_mv,
            b.ibat_raw,
            b.ui_soc,
            b.batt_soc,
            b.batt_temp,
            b.shell_temp,
            b.wired_online,
            b.charge_type,
            b.wired_vbus_mv,
            b.batt_rm,
            b.batt_fcc,
            b.batt_soh,
            b.chg_cycle,
        ),
        None => (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, None),
    };
    let batt_rm = if batt_rm > 0 {
        batt_rm
    } else {
        read_trimmed(&env.batt_dir.join("battery_rm"))
            .and_then(|s| parse_i64_strict(&s))
            .filter(|&v| v >= 0)
            .unwrap_or(batt_rm)
    };
    let batt_fcc = if batt_fcc > 0 {
        batt_fcc
    } else {
        read_trimmed(&env.batt_dir.join("battery_fcc"))
            .and_then(|s| parse_i64_strict(&s))
            .filter(|&v| v > 0)
            .or_else(|| {
                read_trimmed(&env.ps_batt_dir.join("charge_full"))
                    .and_then(|s| parse_i64_strict(&s))
                    .map(|raw| if raw > 20_000 { raw / 1000 } else { raw })
                    .filter(|&v| (500..=20_000).contains(&v))
            })
            .unwrap_or(batt_fcc)
    };
    let (batt_real_fcc, batt_real_fcc_src) = read_real_fcc(env, (batt_fcc > 0).then_some(batt_fcc));
    let batt_fcc = if batt_fcc > 0 {
        batt_fcc
    } else {
        batt_real_fcc.filter(|&v| v > 0).unwrap_or(0)
    };
    let batt_real_fcc_str = batt_real_fcc.map_or_else(String::new, |v| v.to_string());
    let batt_cycle_opt = read_trimmed(&env.batt_dir.join("battery_cc"))
        .and_then(|s| parse_i64_strict(&s))
        .filter(|&v| v >= 0)
        .or(batt_cycle)
        .or_else(|| {
            read_trimmed(&env.ps_batt_dir.join("cycle_count"))
                .and_then(|s| parse_i64_strict(&s))
                .filter(|&v| v >= 0)
        });
    let batt_cycle_str = batt_cycle_opt.map_or_else(String::new, |v| v.to_string());
    let deep_dischg_counts = read_trimmed(&env.common_dir().join("deep_dischg_counts"))
        .and_then(|s| parse_i64_strict(&s))
        .filter(|&v| v >= 0);
    let deep_dischg_str = deep_dischg_counts.map_or_else(String::new, |v| v.to_string());

    let adp_pw = read_num_val(&env.adp_file);
    let cpa_pw = read_num_val(&env.cpa_file);
    let pps_unlock_active = pps_55w_unlock_active(
        chgtype,
        &cfg,
        &policy,
        hook_ld == 1,
        parse_pps_unlock_stat(&pps_unlock_stat),
    );
    let dyn_cap = cap_for_proto(
        env,
        ProtoCapReq {
            chgtype,
            adp_mw: adp_pw,
            cpa_mw: cpa_pw,
            ufcs_cap_max: cfg.ufcs_cap_max,
            pps_cap_max: cfg.pps_cap_max,
            svooc_cap_max: cfg.svooc_cap_max,
            adapter_imax: 0,
            ufcs_base_max: 0,
            pps_55w_unlock_active: pps_unlock_active,
        },
    )
    .map(|p| p.cap_ma)
    .unwrap_or(0);

    let mut st_loaded = false;
    let mut st_phase = String::new();
    let mut st_engaged = false;
    let mut st_cv_only = false;
    let mut st_drop_count: i64 = 0;
    let mut st_proto_replug_mask: u8 = 0;
    let mut active_csv = String::new();
    let mut dyn_ceil = String::new();
    let mut th_pred = String::new();
    let mut last_target: i64 = 0;
    let mut timer_count: i64 = 0;
    let mut term_active = false;
    let mut ht_active = false;
    let mut last_note = String::new();

    if pids.ctl_pid != 0 {
        if let Some(st_text) = read_full(&env.state_file()) {
            st_loaded = true;
            let mut st_ceiling_ma = String::new();
            let mut st_thermal_pred = String::new();
            for line in st_text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim();
                    match k.trim() {
                        "PHASE" => st_phase = v.to_string(),
                        "ENGAGED" => st_engaged = v == "1",
                        "CV_ONLY" => st_cv_only = v == "1",
                        "TARGET_MA" => {
                            if let Some(n) = parse_u64_strict(v) {
                                last_target = n as i64;
                            }
                        }
                        "CEILING_MA" => st_ceiling_ma = v.to_string(),
                        "THERMAL_PRED" => st_thermal_pred = v.to_string(),
                        "TIMER_COUNT" => {
                            if let Some(n) = parse_u64_strict(v) {
                                timer_count = n as i64;
                            }
                        }
                        "DROP_COUNT" => {
                            if let Some(n) = parse_u64_strict(v) {
                                st_drop_count = n as i64;
                            }
                        }
                        "PROTO_REPLUG_MASK" => {
                            if let Some(n) = parse_u64_strict(v) {
                                st_proto_replug_mask = n as u8;
                            }
                        }
                        "CSV_FILE"
                            if !v.contains('/') && !v.contains('\\') && validate_csv_name(v) =>
                        {
                            active_csv = v.to_string();
                        }
                        _ => {}
                    }
                }
            }
            if let Some(th_line) = read_trimmed(&env.thermal_file()) {
                let parts: Vec<&str> = th_line.split_whitespace().collect();
                if parts.len() >= 4 {
                    if parse_i64_strict(parts[1]).is_some() {
                        th_pred = parts[1].to_string();
                    }
                    if parse_u64_strict(parts[3]).is_some() {
                        dyn_ceil = parts[3].to_string();
                    }
                }
            }
            if dyn_ceil.is_empty() {
                if let Some(c) = parse_u64_strict(&st_ceiling_ma) {
                    if c > 0 {
                        dyn_ceil = st_ceiling_ma;
                    }
                }
            }
            if th_pred.is_empty() {
                if let Some(p) = parse_i64_strict(&st_thermal_pred) {
                    if st_engaged || p != 0 {
                        th_pred = st_thermal_pred;
                    }
                }
            }
            if st_phase == "high_temp" {
                ht_active = true;
            }
            if st_phase == "done_full" {
                term_active = true;
            }
        } else {
            if let Some(th_line) = read_trimmed(&env.thermal_file()) {
                let parts: Vec<&str> = th_line.split_whitespace().collect();
                if parts.len() >= 4 {
                    if parse_i64_strict(parts[1]).is_some() {
                        th_pred = parts[1].to_string();
                    }
                    if parse_u64_strict(parts[3]).is_some() {
                        dyn_ceil = parts[3].to_string();
                    }
                }
            }
            if let Some((_, p, _, _)) = list_csv_files_sorted(&env.log_dir, true).first() {
                if let Some(txt) = read_csv_text(p) {
                    for (idx, line) in txt.lines().enumerate() {
                        if idx == 0 {
                            continue;
                        }
                        let cols: Vec<&str> = line.trim_end_matches('\r').split(',').collect();
                        if cols.len() >= 9 {
                            if let Some(t) = parse_u64_strict(cols[7].trim()) {
                                last_target = t as i64;
                            }
                            last_note = cols[8].trim().to_string();
                            if last_note == "TIMER_DONE" {
                                timer_count += 1;
                            }
                        }
                    }
                }
            }
            let (ta, ha) = read_log_phase_flags(&env.log_file());
            term_active = ta;
            ht_active = ha;
        }
    }

    let ibat_abs = ibat_raw.unsigned_abs() as i64;
    let pack_mw = if vbat_mv > 0 && vbat_mv < 10_000 && ibat_abs < 100_000 {
        policy
            .cell_series
            .pack_mw(CellMv(vbat_mv), CellMa(ibat_abs))
    } else {
        0
    };

    let read_vot = |node: &str, field: &str| -> String {
        read_trimmed(&env.vot_dir.join(node).join(field)).unwrap_or_else(|| "0".to_string())
    };
    let ufcs_dis_act = read_vot("UFCS_DISABLE", "force_active");
    let ufcs_dis_val = read_vot("UFCS_DISABLE", "force_val");
    let vooc_dis_act = read_vot("VOOC_DISABLE", "force_active");
    let vooc_dis_val = read_vot("VOOC_DISABLE", "force_val");
    let pps_dis_act = read_vot("PPS_DISABLE", "force_active");
    let pps_dis_val = read_vot("PPS_DISABLE", "force_val");

    let caps = PlatformCaps::probe(env);
    let active_ct = (chgtype > 0).then_some(chgtype);
    let svooc_active_policy = chgtype == 14
        && cfg.vooc_enable == 1
        && cfg.svooc_cv_enable == 1
        && (caps.has_ap_voocphy || caps.supports_adsp_vooc_assist());

    let ht_hold = ht_hold_status(
        env,
        &cfg,
        &policy,
        batt_opt.as_ref().map(|b| b.batt_temp),
        active_ct,
        pids.ctl_pid,
        ht_active,
    );
    let (plc_active, plc_status) = plc_bypass_status(env);

    let proto_managed = chgtype == 8 || chgtype == 15 || svooc_active_policy;
    let ctl_phase: String = if pids.svc_pid == 0 && pids.ctl_pid == 0 {
        "stopped".into()
    } else if pids.wait_pid != 0 && pids.ctl_pid == 0 {
        "waiting_plug".into()
    } else if pids.ctl_pid != 0 {
        if st_loaded {
            match st_phase.as_str() {
                "failsafe" => "failsafe".into(),
                "failsafe_latched" => "failsafe_latched".into(),
                "high_temp" => "high_temp".into(),
                "low_temp" => "low_temp".into(),
                "bypass" => "bypass".into(),
                "done_full" => "terminated".into(),
                "drop_latched" => "drop_latched".into(),
                "cv_only" => "cv_only".into(),
                "adsp_assist" => "adsp_assist".into(),
                "engaged" => {
                    if st_cv_only {
                        "cv_only".into()
                    } else {
                        "engaged".into()
                    }
                }
                "hard_red" | "emerg" | "bus_drop" | "terminated" | "unsupported" | "no_cap" => {
                    st_phase.clone()
                }
                _ => {
                    if ht_hold {
                        "high_temp".into()
                    } else if plc_active {
                        "bypass".into()
                    } else if proto_managed {
                        if dyn_cap > 0 {
                            classify_idle_phase(online, chgtype, vbus_mv).into()
                        } else {
                            "no_cap".into()
                        }
                    } else {
                        "unsupported".into()
                    }
                }
            }
        } else {
            let mut ph = if last_note.starts_with("FAILSAFE") {
                "failsafe".to_string()
            } else if ht_active || ht_hold {
                "high_temp".to_string()
            } else if plc_active {
                "bypass".to_string()
            } else if last_note.starts_with("HARD_RED") {
                "hard_red".to_string()
            } else if last_note.starts_with("EMERG") {
                "emerg".to_string()
            } else if last_note.starts_with("CV_ONLY") {
                "cv_only".to_string()
            } else if last_note.starts_with("BUS_DROP") {
                "bus_drop".to_string()
            } else if proto_managed {
                if dyn_cap > 0 {
                    "engaged".to_string()
                } else {
                    "no_cap".to_string()
                }
            } else {
                "unsupported".to_string()
            };
            if term_active {
                ph = "terminated".to_string();
            }
            ph
        }
    } else {
        "boot_delay".into()
    };

    let sh_inj_ok = u8::from(caps.has_shell_back_tz);
    let sh_inj_act = u8::from(shell_temp_inject_active(env));
    let sh_gate_temp = if svooc_active_policy {
        crate::control::SHELL_GATE_SVOOC_ON_01C
    } else {
        crate::control::SHELL_GATE_ON_01C
    };
    let is_hot_dcp_preneg = online == 1
        && chgtype == 4
        && batt_temp >= 410
        && vbus_mv < 6000
        && ui_soc < 100
        && (cfg.ufcs_enable == 1 || cfg.pps_enable == 1 || cfg.vooc_enable == 1);
    let sh_inj_state = if sh_inj_ok == 0 {
        "unavailable"
    } else if cfg.shell_temp_inject == 0 {
        "off"
    } else if sh_inj_act == 1 {
        "active"
    } else if ht_hold {
        "ht_restored"
    } else if plc_active {
        "bypass_restored"
    } else if online != 1 {
        "unplugged"
    } else if proto_managed || is_hot_dcp_preneg {
        "standby"
    } else {
        "idle_proto"
    };
    let plc_buck_ok = u8::from(
        caps.has_plc_force_buck
            && env.vot_dir.join("PLC_FORCE_BUCK/force_active").exists()
            && env.vot_dir.join("PLC_FORCE_BUCK/force_val").exists(),
    );
    let plc_buck_act = u8::from(plc_force_buck_active(env));

    let ws_parsed = parse_warm_stat(&warm_stat);
    let svs_parsed = parse_svooc_stat(&svooc_stat);
    let policy_warm_target = if svooc_active_policy {
        svs_parsed
            .as_ref()
            .and_then(crate::control::SvoocStat::captured_warm_target)
            .unwrap_or_else(|| crate::units::Temp01C(policy.warm_target_temp.0.min(495)))
    } else {
        ws_parsed
            .as_ref()
            .and_then(|w| w.captured_target_temp(None))
            .unwrap_or(policy.warm_target_temp)
    };
    let policy_over_high = if svooc_active_policy {
        svs_parsed
            .as_ref()
            .and_then(crate::control::SvoocStat::captured_warm_hi)
            .unwrap_or_else(|| crate::units::Temp01C(policy.over_high_temp.0.min(500)))
    } else {
        ws_parsed
            .as_ref()
            .and_then(|w| w.captured_over_high_temp((chgtype > 0).then_some(chgtype)))
            .unwrap_or_else(|| policy.over_high_temp_for_proto(chgtype))
    };
    // Unified safe temperature ceiling (`495` = 49.5°C across all devices & protocols).
    let policy_engage_max = effective_temp_bounds_with_svooc(
        &Config::default_for(&policy),
        &policy,
        ws_parsed.as_ref(),
        None,
        None,
    )
    .engage_max;
    let pps_validate_max = Config::pps_no_ladder_validate_max(&policy);

    let mut out = String::with_capacity(2400);
    out.push_str("RESULT=ok\n");
    out.push_str(&format!("MOD_VERSION={}\n", mod_ver));
    out.push_str(&format!("DEVICE_MODEL={}\n", device_model));
    out.push_str(&format!("CELL_SERIES={}\n", policy.cell_series.as_u8()));
    out.push_str(&format!("SOC_VENDOR={}\n", policy.soc_vendor.as_str()));
    out.push_str(&format!("KMI_KEY={}\n", policy.kmi_key));
    out.push_str(&format!("PROFILE_MATCH={}\n", policy.profile_label));
    out.push_str(&format!("BATT_LOG_OK={}\n", batt_log_ok));
    out.push_str(&format!("MOD_DISABLED={}\n", mod_dis));
    out.push_str(&format!("SVC_PID={}\n", pids.svc_pid));
    out.push_str(&format!("ZW_PID={}\n", pids.ctl_pid));
    out.push_str(&format!("CW_PID={}\n", pids.wait_pid));
    out.push_str(&format!("CTL_PHASE={}\n", ctl_phase));
    out.push_str(&format!("ACTIVE_CSV={}\n", active_csv));
    out.push_str(&format!("ADV_SIG={}\n", crate::adv_info::session_adv_sig(env)));
    out.push_str(&format!("HT_HOLD={}\n", u8::from(ht_hold)));
    out.push_str(&format!("PLC_BYPASS={}\n", u8::from(plc_active)));
    out.push_str(&format!("PLC_STATUS={}\n", plc_status));
    out.push_str(&format!("HOOK_LOADED={}\n", hook_ld));
    out.push_str(&format!("KO_LAST_ERR={}\n", ko_last_err));
    out.push_str(&format!("FULL_HOOK={}\n", hook_full));
    out.push_str(&format!("LADDER_HOOK={}\n", hook_ladder));
    out.push_str(&format!("WARM_HOOK={}\n", hook_warm));
    out.push_str(&format!("PDO_HOOK={}\n", hook_pdo));
    out.push_str(&format!("PPS_UNLOCK_55W={}\n", hook_pps_unlock));
    out.push_str(&format!("SVOOC_FULL_HOOK={}\n", hook_svooc_full));
    out.push_str(&format!("SVOOC_WARM_HOOK={}\n", hook_svooc_warm));
    out.push_str(&format!("SVOOC_IBUS_MA={}\n", svooc_ibus_ma));
    out.push_str(&format!("SVOOC_INIT_CAP_MA={}\n", svooc_init_cap_ma));
    out.push_str(&format!("PUC_STAT={}\n", puc_stat));
    out.push_str(&format!("FULL_STAT={}\n", full_stat));
    out.push_str(&format!("WARM_STAT={}\n", warm_stat));
    out.push_str(&format!("PDO_STAT={}\n", pdo_stat));
    out.push_str(&format!("SVOOC_STAT={}\n", svooc_stat));
    out.push_str(&format!("TFG_STAT={}\n", tfg_stat));
    out.push_str(&format!("PPS_UNLOCK_STAT={}\n", pps_unlock_stat));
    out.push_str(&format!("PUC_PATCHED={}\n", puc_patched));
    out.push_str(&format!("PUC_SKIPPED={}\n", puc_skipped));
    out.push_str(&format!("VBAT_MV={}\n", vbat_mv));
    out.push_str(&format!("IBAT_MA={}\n", ibat_raw));
    out.push_str(&format!("PACK_MW={}\n", pack_mw));
    out.push_str(&format!("UI_SOC={}\n", ui_soc));
    out.push_str(&format!("BATT_SOC={}\n", batt_soc));
    out.push_str(&format!("BATT_TEMP={}\n", batt_temp));
    out.push_str(&format!("SHELL_TEMP={}\n", shell_temp));
    out.push_str(&format!("WIRED_ONLINE={}\n", online));
    out.push_str(&format!("CHARGE_TYPE={}\n", chgtype));
    out.push_str(&format!("VBUS_MV={}\n", vbus_mv));
    out.push_str(&format!("BATT_RM={}\n", batt_rm));
    out.push_str(&format!("BATT_FCC={}\n", batt_fcc));
    out.push_str(&format!("BATT_REAL_FCC={}\n", batt_real_fcc_str));
    out.push_str(&format!("BATT_REAL_FCC_SRC={}\n", batt_real_fcc_src));
    out.push_str(&format!("BATT_SOH={}\n", batt_soh));
    out.push_str(&format!("BATT_CYCLE={}\n", batt_cycle_str));
    out.push_str(&format!("DEEP_DISCHG_COUNTS={}\n", deep_dischg_str));
    out.push_str(&format!("ADAPTER_POWER={}\n", adp_pw));
    out.push_str(&format!("DYN_CAP={}\n", dyn_cap));
    out.push_str(&format!("DYN_CEILING={}\n", dyn_ceil));
    out.push_str(&format!("THERMAL_PRED={}\n", th_pred));
    out.push_str(&format!("NIGHT_ACTIVE={}\n", u8::from(night_active)));
    out.push_str(&format!("EFF_THERMAL_TARGET={}\n", eff_thermal_target));
    out.push_str(&format!("UFCS_DIS_ACTIVE={}\n", ufcs_dis_act));
    out.push_str(&format!("UFCS_DIS_VAL={}\n", ufcs_dis_val));
    out.push_str(&format!("VOOC_DIS_ACTIVE={}\n", vooc_dis_act));
    out.push_str(&format!("VOOC_DIS_VAL={}\n", vooc_dis_val));
    out.push_str(&format!("PPS_DIS_ACTIVE={}\n", pps_dis_act));
    out.push_str(&format!("PPS_DIS_VAL={}\n", pps_dis_val));
    out.push_str(&format!("LAST_TARGET_MA={}\n", last_target));
    out.push_str(&format!("TIMER_COUNT={}\n", timer_count));
    out.push_str(&format!("DROP_COUNT={}\n", st_drop_count));
    out.push_str(&format!("PROTO_REPLUG_MASK={}\n", st_proto_replug_mask));
    out.push_str(&format!("SHELL_INJECT_NODE_OK={}\n", sh_inj_ok));
    out.push_str(&format!("SHELL_INJECT_ACTIVE={}\n", sh_inj_act));
    out.push_str(&format!("SHELL_INJECT_STATE={}\n", sh_inj_state));
    out.push_str(&format!("SHELL_INJECT_GATE_TEMP={}\n", sh_gate_temp));
    out.push_str(&format!("PLC_FORCE_BUCK_NODE_OK={}\n", plc_buck_ok));
    out.push_str(&format!("PLC_FORCE_BUCK_ACTIVE={}\n", plc_buck_act));
    out.push_str(&cfg.emit_cfg_kv());
    out.push_str(&format!("POLICY_FV_DEFAULT={}\n", policy.fv_default.0));
    out.push_str(&format!(
        "POLICY_PPS_CLAMP_MV={}\n",
        policy.pps_no_ladder_clamp.0
    ));
    out.push_str(&format!("POLICY_PPS_VALIDATE_MAX_MV={}\n", pps_validate_max));
    out.push_str(&format!("POLICY_UFCS_CAP_MAX={}\n", policy.ufcs_cap_max.0));
    out.push_str(&format!("POLICY_UFCS_MAX_W={}\n", policy.ufcs_max_w()));
    out.push_str(&format!("POLICY_SVOOC_MAX_W={}\n", policy.vooc_max_w));
    out.push_str(&format!(
        "POLICY_UFCS_LT_SVOOC={}\n",
        u8::from(policy.ufcs_below_svooc())
    ));
    out.push_str(&format!("POLICY_PPS_CAP_MAX={}\n", policy.pps_cap_max.0));
    out.push_str(&format!(
        "POLICY_PPS_55W_UNLOCKABLE={}\n",
        u8::from(policy.pps_55w_unlockable)
    ));
    out.push_str(&format!(
        "POLICY_PPS_CP_MAX_MA={}\n",
        policy.pps_cp_max_ma.unwrap_or(0)
    ));
    out.push_str(&format!(
        "POLICY_PPS_IBAT_TARGET_MA={}\n",
        policy.pps_ibat_over_target_ma()
    ));
    out.push_str(&format!(
        "POLICY_SVOOC_CAP_MAX={}\n",
        policy.svooc_cap_max().0
    ));
    out.push_str(&format!("POLICY_WARM_TARGET={}\n", policy_warm_target.0));
    out.push_str(&format!("POLICY_OVER_HIGH={}\n", policy_over_high.0));
    out.push_str(&format!(
        "POLICY_ENGAGE_MAX_TEMP={}\n",
        policy_engage_max.0
    ));
    out.push_str("POLICY_TERM_CURR_SCOPE=bus_11v\n");
    out.push_str(&format!("CAPS_UFCS={}\n", u8::from(caps.has_ufcs_curr)));
    out.push_str(&format!("CAPS_UFCS_PR={}\n", u8::from(caps.has_ufcs_pr)));
    out.push_str(&format!("CAPS_PPS={}\n", u8::from(caps.has_pps_curr)));
    out.push_str(&format!("CAPS_VOOC_CURR={}\n", u8::from(caps.has_vooc_curr)));
    out.push_str(&format!(
        "CAPS_AP_VOOCPHY={}\n",
        u8::from(caps.has_ap_voocphy)
    ));
    out.push_str(&format!(
        "CAPS_ADSP_VOOC_ASSIST={}\n",
        u8::from(caps.supports_adsp_vooc_assist())
    ));
    out.push_str(&format!(
        "CAPS_UFCS_DISABLE={}\n",
        u8::from(caps.has_ufcs_disable)
    ));
    out.push_str(&format!(
        "CAPS_VOOC_DISABLE={}\n",
        u8::from(caps.has_vooc_disable)
    ));
    out.push_str(&format!(
        "CAPS_PPS_DISABLE={}\n",
        u8::from(caps.has_pps_disable)
    ));
    out.push_str(&format!("CAPS_SHELL_INJECT={}\n", sh_inj_ok));
    out.push_str(&format!("CAPS_PLC_BUCK={}\n", plc_buck_ok));
    out.push_str(&crate::uv_unlock::emit_status_kv(
        env,
        crate::uv_unlock::UvStatusCtx {
            cfg: cfg.uv_config(),
            cell_series: policy.cell_series,
            pre_uv_policy: policy.uv_policy,
            proc_modules: proc_modules.as_deref(),
            blog_vbat_mv: batt_opt.as_ref().map(|b| b.vbat_mv),
            batt_temp_01c: batt_opt.as_ref().map(|b| b.batt_temp),
            batt_cycle: batt_cycle_opt,
            deep_dischg_counts,
        },
    ));
    out
}

/// Distinguish active 5V OEM trickle (e.g. high-SOC/cold UFCS where OEM declined HV CP)
/// from generic `idle` so WebUI never misleads users with "待机" while charging on 5V.
pub(crate) fn classify_idle_phase(online: i64, chgtype: i64, vbus_mv: i64) -> &'static str {
    let waiting_hv = online == 1
        && vbus_mv > 0
        && crate::control::FastProto::from_chgtype(chgtype)
            .is_some_and(|p| vbus_mv <= p.high_v_mv());
    if waiting_hv {
        "waiting_hv"
    } else {
        "idle"
    }
}
