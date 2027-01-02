// SPDX-License-Identifier: GPL-2.0-only
// WebUI backend CLI, status export, CSV metadata & phase classification tests.

use std::fs;

use super::uv_unlock::{uv_be_i32s, uv_be_rows, uv_be_u32s};
use super::{configure_mock_hw, make_temp_env, PJD110_HW, PKG110_HW, PLG110_HW};
use crate::config::load_config_and_policy;
use crate::device::run_recon;
use crate::sys::read_battery_log;
use crate::units::BusMa;
use crate::webui::{classify_idle_phase, dispatch_webui, read_ht_active_fast};

#[test]
fn test_webui_end_to_end_all_commands() {
    let (base, env) = make_temp_env("webui");
    let blog = read_battery_log(&env).unwrap();
    assert_eq!(blog.vbat_mv, 4420);
    assert_eq!(blog.ibat_ma, 6800);
    assert!(!blog.discharging);
    assert_eq!(blog.charge_type, 15);
    assert_eq!(blog.batt_fcc, 5900);

    // status
    let (rc, out) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc, 0);
    assert!(out.contains("RESULT=ok\n"));
    assert!(out.contains("DYN_CAP=9100\n"));
    assert!(out.contains("PACK_MW=60112\n"));
    assert!(out.contains("CFG_FULL_HOOK_ENABLE=1\n"));
    assert!(out.contains("PDO_STAT=1 456 24 0 10880 1 0 0 0\n"));

    // nodes & diag & logs
    let (rc, nodes) = dispatch_webui(&env, &["nodes".into()]);
    assert_eq!(rc, 0);
    assert!(nodes.contains("MMI=1\n"));
    assert!(nodes.contains("FAV=UFCS_CURR|0|0\n"));

    let (rc, logs) = dispatch_webui(&env, &["logs".into(), "50".into()]);
    assert_eq!(rc, 0);
    assert!(logs.contains("(暂无日志)"));

    // set_conf (protocol + bypass buck atomically synced under conf_lock)
    let (rc, out) = dispatch_webui(
        &env,
        &[
            "set_conf".into(),
            "THERMAL_TARGET=440".into(),
            "PPS_ENABLE=0".into(),
            "BYPASS_FORCE_BUCK=1".into(),
        ],
    );
    assert_eq!(rc, 0);
    assert!(out.contains("RESULT=ok\n"));
    assert!(out.contains("REPLUG_REQUIRED=1\n"));
    assert_eq!(
        fs::read_to_string(env.vot_dir.join("PPS_DISABLE/force_val"))
            .unwrap()
            .trim(),
        "1"
    );
    assert_eq!(
        fs::read_to_string(env.vot_dir.join("PLC_FORCE_BUCK/force_active"))
            .unwrap()
            .trim(),
        "1"
    );

    // set_hook rejects direct enable (=1), allows emergency disable (=0) & reset (=1)
    let (rc, out) = dispatch_webui(&env, &["set_hook".into(), "full".into(), "1".into()]);
    assert_eq!(rc, 1);
    assert!(out.contains("CODE=use_set_conf"));
    let (rc, _) = dispatch_webui(&env, &["set_hook".into(), "full".into(), "0".into()]);
    assert_eq!(rc, 0);

    // Write a 200-row CSV and verify diag, csv_read downsampling, export, csv_delete
    let csv_name = "cvchg-run-1735000000.csv";
    let mut csv_buf =
        String::from("epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n");
    for i in 0..200 {
        let ts = 1735000000 + i * 5;
        let soc = 20 + (i * 60 / 200);
        let vbat = 4200 + i;
        let ibat = 8000 - i * 20;
        let note = if i == 100 {
            "CV_ONLY"
        } else if i == 110 {
            "LOW_TEMP_RELEASE"
        } else if i == 120 {
            "PPS_MOS_WD"
        } else {
            "adj=1 err=20 int=5"
        };
        csv_buf.push_str(&format!(
            "{}.000000000,{},{},{},{},10800,15,{},{}\n",
            ts,
            soc,
            vbat,
            ibat,
            380 + (i / 10),
            ibat,
            note
        ));
    }
    fs::write(env.log_dir.join(csv_name), &csv_buf).unwrap();

    let (rc, diag) = dispatch_webui(&env, &["diag".into()]);
    assert_eq!(rc, 0);
    assert!(diag.contains(&format!("CSV={}|200\n", csv_name)));

    let (rc, out) = dispatch_webui(&env, &["csv_read".into(), csv_name.into()]);
    assert_eq!(rc, 0);
    assert!(out.contains("ROWS=200\n"));
    assert!(out.contains("CV_ONLY_SOC=50\n"));
    assert!(out.contains("PROTECT_HITS=2\n"), "{}", out);
    let body = out.split("---BEGIN---\n").nth(1).unwrap();
    assert_eq!(body.lines().count(), 160);

    let (rc, exp) = dispatch_webui(&env, &["export".into(), "csv".into(), csv_name.into()]);
    assert_eq!(rc, 0);
    assert!(exp.contains("RESULT=ok\n"));
    assert!(env.export_dir.join(csv_name).is_file());

    let (rc, out) = dispatch_webui(&env, &["csv_delete".into(), csv_name.into()]);
    assert_eq!(rc, 0);
    assert!(out.contains("RESULT=ok\n"));
    assert!(!env.log_dir.join(csv_name).exists());

    // Write a 1-row unengaged CSV and a 3-row valid CSV; csv_prune_empty only deletes the 1-row file
    let empty_csv = "cvchg-run-1735000001.csv";
    let valid_csv = "cvchg-run-1735000002.csv";
    fs::write(
        env.log_dir.join(empty_csv),
        "epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n1735000001.0,init,,,,,,,,start\n",
    )
    .unwrap();
    fs::write(
        env.log_dir.join(valid_csv),
        "epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n1735000002.0,init,,,,,,,,start\n1735000007.0,50,4200,3000,360,9000,15,3000,\n1735000012.0,50,4205,3000,361,9000,15,3000,\n",
    )
    .unwrap();
    let (rc, out) = dispatch_webui(&env, &["csv_prune_empty".into()]);
    assert_eq!(rc, 0);
    assert!(out.contains("DELETED=1\n"));
    assert!(!env.log_dir.join(empty_csv).exists());
    assert!(env.log_dir.join(valid_csv).is_file());
    let _ = fs::remove_file(env.log_dir.join(valid_csv));

    // reset_conf restores defaults & releases protocol disables
    let (rc, out) = dispatch_webui(&env, &["reset_conf".into()]);
    assert_eq!(rc, 0);
    assert!(out.contains("RESULT=ok\n"));
    assert_eq!(
        fs::read_to_string(env.vot_dir.join("PPS_DISABLE/force_active"))
            .unwrap()
            .trim(),
        "0"
    );

    // clear_forces & unknown_cmd
    let (rc, _) = dispatch_webui(&env, &["clear_forces".into()]);
    assert_eq!(rc, 0);
    let (rc, out) = dispatch_webui(&env, &["nonexistent".into()]);
    assert_eq!(rc, 1);
    assert!(out.contains("CODE=unknown_cmd"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_phase4_status_policy_caps_mt6993_3a_and_trimmed() {
    let (base, env) = make_temp_env("p4_policy_caps");

    // 1. MT6993 (PLG110, OVER_HIGH=500, 1S, 4550mV) with 15-col warm_stat
    configure_mock_hw(&env, PLG110_HW);
    fs::write(
        env.cvchg_param_dir.join("warm_stat"),
        "1 1 1 440 1 1 1 440 50 2 0 495 500 495 500\n",
    )
    .unwrap();
    // Lower user ENGAGE_MAX_TEMP to 460 -> POLICY_ENGAGE_MAX_TEMP must still expose device/kernel ceiling 495
    let (rc_set, set_out) = dispatch_webui(
        &env,
        &[
            "set_conf".into(),
            "ENGAGE_MAX_TEMP=460".into(),
            "ENGAGE_RESUME_TEMP=440".into(),
            "FULL_HOOK_MAX_TEMP=460".into(),
        ],
    );
    assert_eq!(rc_set, 0, "{}", set_out);
    let (rc, st) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc, 0);
    assert!(st.contains("POLICY_FV_DEFAULT=4550\n"));
    assert!(st.contains("POLICY_WARM_TARGET=495\n"));
    assert!(st.contains("POLICY_OVER_HIGH=500\n"));
    assert!(st.contains("POLICY_ENGAGE_MAX_TEMP=495\n"));
    assert!(st.contains("POLICY_TERM_CURR_SCOPE=bus_11v\n"));
    assert!(st.contains("CFG_ENGAGE_MAX_TEMP=460\n"));

    // 2. 3A low-FV device (PJD110: 4470mV, PPS clamp=4450, validate_max=4460, pps_cap=3000)
    configure_mock_hw(&env, PJD110_HW);
    let _ = fs::remove_file(&env.conf_path);
    fs::write(
        env.cvchg_param_dir.join("warm_stat"),
        "1 1 1 440 1 0 0 0 20 2 0\n",
    )
    .unwrap();
    let (rc2, st2) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc2, 0);
    assert!(st2.contains("POLICY_FV_DEFAULT=4470\n"));
    assert!(st2.contains("POLICY_PPS_CLAMP_MV=4450\n"));
    assert!(st2.contains("POLICY_PPS_VALIDATE_MAX_MV=4460\n"));
    assert!(st2.contains("POLICY_PPS_CAP_MAX=3000\n"));
    assert!(st2.contains("POLICY_WARM_TARGET=495\n"));
    assert!(st2.contains("POLICY_OVER_HIGH=510\n"));
    assert!(st2.contains("POLICY_ENGAGE_MAX_TEMP=495\n"));

    // 3. Trimmed device missing PPS_CURR, VOOC_DISABLE, shell_back, PLC_FORCE_BUCK
    fs::remove_dir_all(env.vot_dir.join("PPS_CURR")).unwrap();
    fs::remove_dir_all(env.vot_dir.join("VOOC_DISABLE")).unwrap();
    fs::remove_dir_all(env.vot_dir.join("PLC_FORCE_BUCK")).unwrap();
    fs::remove_dir_all(env.thermal_root.join("thermal_zone42")).unwrap();
    let _ = fs::remove_file(env.shell_back_cache_file());
    let (rc3, st3) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc3, 0);
    assert!(st3.contains("CAPS_UFCS=1\n"));
    assert!(st3.contains("CAPS_PPS=0\n"));
    assert!(st3.contains("CAPS_UFCS_DISABLE=1\n"));
    assert!(st3.contains("CAPS_VOOC_DISABLE=0\n"));
    assert!(st3.contains("CAPS_PPS_DISABLE=1\n"));
    assert!(st3.contains("CAPS_SHELL_INJECT=0\n"));
    assert!(st3.contains("CAPS_PLC_BUCK=0\n"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_phase4_state_ht_fast_path_and_cell_series_webui() {
    let (base, env) = make_temp_env("p4_state_cs");

    // 1. read_ht_active_fast prefers .state over cvchg.log
    fs::write(env.log_file(), "[12:00:00] HIGH_TEMP_HOLD temp=500\n").unwrap();
    fs::write(env.state_file(), "PHASE=engaged\nENGAGED=1\n").unwrap();
    assert!(!read_ht_active_fast(&env, 99999));

    fs::write(env.log_file(), "[12:00:00] ENGAGE type=15\n").unwrap();
    fs::write(env.state_file(), "PHASE=high_temp\nENGAGED=0\n").unwrap();
    assert!(read_ht_active_fast(&env, 99999));
    assert!(!read_ht_active_fast(&env, 0));

    // Missing .state falls back to cvchg.log
    fs::remove_file(env.state_file()).unwrap();
    fs::write(env.log_file(), "[12:00:00] HIGH_TEMP_RELEASE temp=500\n").unwrap();
    assert!(read_ht_active_fast(&env, 99999));

    // 2. CELL_SERIES read/write via webui set_conf
    let (rc_set1, out1) = dispatch_webui(&env, &["set_conf".into(), "CELL_SERIES=1".into()]);
    assert_eq!(rc_set1, 0, "{}", out1);
    let (rc_st1, st1) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc_st1, 0);
    assert!(st1.contains("CELL_SERIES=1\n"));
    assert!(st1.contains("CFG_CELL_SERIES=1\n"));

    let (rc_bad, out_bad) = dispatch_webui(&env, &["set_conf".into(), "CELL_SERIES=3".into()]);
    assert_ne!(rc_bad, 0);
    assert!(out_bad.contains("CODE=invalid_value\n"));

    let (rc_set0, _) = dispatch_webui(&env, &["set_conf".into(), "CELL_SERIES=0".into()]);
    assert_eq!(rc_set0, 0);
    let (rc_st0, st0) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc_st0, 0);
    assert!(st0.contains("CELL_SERIES=2\n"));
    assert!(st0.contains("CFG_CELL_SERIES=0\n"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_phase4_csv_series_metadata_and_prune_cache_reuse() {
    use std::os::unix::fs::MetadataExt;
    let (base, env) = make_temp_env("p4_csv_meta_cache");

    // Host is PJZ110 (2S). Write a 1S session CSV with `start series=1S` and a legacy CSV without `series=`.
    let csv_1s = "\
epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n\
1700000000,init,,,,,,,start series=1S\n\
1700000001,50,4000,-5000,350,10000,15,2500,adj=0 err=0 int=0\n\
1700000061,51,4000,-5000,352,10000,15,2500,adj=0 err=0 int=0\n";
    fs::write(env.log_dir.join("cvchg-run-1700000000.csv"), csv_1s).unwrap();

    let csv_legacy = "\
epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n\
1700001000,init,,,,,,,,start\n\
1700001001,50,4000,-5000,350,10000,15,5000,adj=0 err=0 int=0\n\
1700001061,51,4000,-5000,352,10000,15,5000,adj=0 err=0 int=0\n";
    fs::write(env.log_dir.join("cvchg-run-1700001000.csv"), csv_legacy).unwrap();

    // 1S CSV computes 1S power (4V * 5A = 20.0W, 60s => 0.33Wh) even on a 2S host
    let (rc1, out1) = dispatch_webui(&env, &["csv_read".into(), "cvchg-run-1700000000.csv".into()]);
    assert_eq!(rc1, 0, "{}", out1);
    assert!(out1.contains("CELL_SERIES=1\n"), "{}", out1);
    assert!(out1.contains("PEAK_W=20.0\n"), "{}", out1);
    assert!(out1.contains("CHARGE_WH=0.33\n"), "{}", out1);

    // Legacy CSV without `series=` falls back to host 2S policy (2 * 4V * 5A = 40.0W, 60s => 0.67Wh)
    let (rc2, out2) = dispatch_webui(&env, &["csv_read".into(), "cvchg-run-1700001000.csv".into()]);
    assert_eq!(rc2, 0, "{}", out2);
    assert!(out2.contains("CELL_SERIES=2\n"), "{}", out2);
    assert!(out2.contains("PEAK_W=40.0\n"), "{}", out2);
    assert!(out2.contains("CHARGE_WH=0.67\n"), "{}", out2);

    // cmd_csv_prune_empty reuses .csv_rows.cache for .csv.gz without forking gzip -dc:
    // Create two non-gzip dummy .csv.gz files; if gzip -dc were invoked, count_csv_rows would return 0
    // and delete BOTH. With cache hit (`rows=50` vs `rows=1`), only the cached 1-row file is deleted!
    let gz_keep = env.log_dir.join("cvchg-run-1700002000.csv.gz");
    let gz_drop = env.log_dir.join("cvchg-run-1700003000.csv.gz");
    fs::write(&gz_keep, b"not_valid_gzip_keep").unwrap();
    fs::write(&gz_drop, b"not_valid_gzip_drop").unwrap();
    let m_keep = fs::metadata(&gz_keep).unwrap();
    let m_drop = fs::metadata(&gz_drop).unwrap();
    let cache_body = format!(
        "cvchg-run-1700002000.csv.gz|{}|{}|50\ncvchg-run-1700003000.csv.gz|{}|{}|1\n",
        m_keep.len(),
        m_keep.mtime(),
        m_drop.len(),
        m_drop.mtime()
    );
    fs::write(env.csv_cache_file(), cache_body).unwrap();

    let (rc_pr, out_pr) = dispatch_webui(&env, &["csv_prune_empty".into()]);
    assert_eq!(rc_pr, 0, "{}", out_pr);
    assert!(out_pr.contains("DELETED=1\n"), "{}", out_pr);
    assert!(gz_keep.is_file(), "cached 50-row gz must be kept without gzip -dc");
    assert!(!gz_drop.exists(), "cached 1-row gz must be pruned");
    let updated_cache = fs::read_to_string(env.csv_cache_file()).unwrap();
    assert!(updated_cache.contains("cvchg-run-1700002000.csv.gz|"));
    assert!(!updated_cache.contains("cvchg-run-1700003000.csv.gz|"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_svooc_default_on_vooc_toggle_and_reset_conf_init_cap_sync() {
    use crate::sys::read_trimmed;

    let (base, env) = make_temp_env("svooc_default_reset_sync");
    configure_mock_hw(&env, PKG110_HW);
    let vooc_dt = env.dt_root.join("soc/oplus,vooc");
    fs::create_dir_all(&vooc_dt).unwrap();
    fs::write(vooc_dt.join("oplus,voocphy_support"), 3u32.to_be_bytes()).unwrap();
    let init_param = env.cvchg_param_dir.join("svooc_init_cap_ma");
    fs::write(&init_param, "0\n").unwrap();

    // 1. Default config enables SVOOC_CV_ENABLE=1
    let (cfg0, pol0) = load_config_and_policy(&env);
    assert_eq!(cfg0.svooc_cv_enable, 1);
    assert_eq!(pol0.svooc_cap_max(), BusMa(7300));

    // 2. Disabling VOOC_ENABLE=0 succeeds cleanly (no svooc_cv_needs_vooc rejection) & zeroes svooc_init_cap_ma
    let (rc0, out0) = dispatch_webui(&env, &["set_conf".into(), "VOOC_ENABLE=0".into()]);
    assert_eq!(rc0, 0, "VOOC_ENABLE=0 must succeed with default SVOOC_CV_ENABLE=1: {}", out0);
    assert_eq!(read_trimmed(&init_param).as_deref(), Some("0"));

    // 3. Re-enabling VOOC_ENABLE=1 restores pre-armed 7300mA
    let (rc1, out1) = dispatch_webui(&env, &["set_conf".into(), "VOOC_ENABLE=1".into()]);
    assert_eq!(rc1, 0, "{}", out1);
    assert_eq!(read_trimmed(&init_param).as_deref(), Some("7300"));

    // 4. reset_conf with ctl_pid==0 and !ht_hold must re-sync svooc_init_cap_ma back to policy 7300mA
    fs::write(&init_param, "5000\n").unwrap();
    let (rc_r, out_r) = dispatch_webui(&env, &["reset_conf".into()]);
    assert_eq!(rc_r, 0, "{}", out_r);
    assert_eq!(
        read_trimmed(&init_param).as_deref(),
        Some("7300"),
        "reset_conf must re-arm svooc_init_cap_ma to default policy when not in HT hold"
    );

    // 5. reset_conf during high-temp hold must leave svooc_init_cap_ma cleared at 0
    fs::write(
        &env.content_file,
        ",498,480,4350,4348,-4000,55,55,1,14,0,4000,9200,55,1,4500,6000,3000,1,98,3800,5900\n",
    )
    .unwrap();
    let (rc_ht, out_ht) = dispatch_webui(&env, &["reset_conf".into()]);
    assert_eq!(rc_ht, 0, "{}", out_ht);
    assert!(out_ht.contains("DEFERRED_HIGH_TEMP=1\n"), "{}", out_ht);
    assert_eq!(read_trimmed(&init_param).as_deref(), Some("0"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_batt_cycle_export_and_waiting_hv_phase_label() {
    let (base, env) = make_temp_env("batt_cycle_waiting_hv");

    // 1. battery_log chg_cycle parsing (including 0 cycles vs missing column)
    fs::write(
        &env.head_file,
        ",batt_temp,shell_temp,vbat_mv,ibat_ma,batt_soc,ui_soc,wired_online,charge_type,wired_vbus_mv,chg_cycle,batt_rm,batt_fcc,batt_soh\n",
    )
    .unwrap();
    fs::write(
        &env.content_file,
        ",380,380,4340,300,90,90,0,0,14,685,4390,4830,90\n",
    )
    .unwrap();
    let blog = read_battery_log(&env).expect("battery_log with chg_cycle");
    assert_eq!(blog.chg_cycle, Some(685));
    let (rc1, st1) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc1, 0);
    assert!(st1.contains("BATT_CYCLE=685\n"), "{}", st1);
    let recon1 = run_recon(&env);
    assert!(recon1.contains("blog_cycle=685\n"), "{}", recon1);

    // 2. Fallback to ps_batt_dir/cycle_count when battery_log omits chg_cycle
    fs::write(
        &env.head_file,
        ",batt_temp,shell_temp,vbat_mv,ibat_ma,batt_soc,ui_soc,wired_online,charge_type,wired_vbus_mv,batt_rm,batt_fcc,batt_soh\n",
    )
    .unwrap();
    fs::write(
        &env.content_file,
        ",380,380,4340,300,90,90,0,0,14,4390,4830,90\n",
    )
    .unwrap();
    fs::create_dir_all(&env.ps_batt_dir).unwrap();
    fs::write(env.ps_batt_dir.join("cycle_count"), "412\n").unwrap();
    let blog_no_col = read_battery_log(&env).expect("battery_log without chg_cycle");
    assert_eq!(blog_no_col.chg_cycle, None);
    let (rc2, st2) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc2, 0);
    assert!(st2.contains("BATT_CYCLE=412\n"), "{}", st2);
    let recon2 = run_recon(&env);
    assert!(recon2.contains("ps_battery_cycle_count=412\n"), "{}", recon2);
    assert!(recon2.contains("blog_cycle=NA\n"), "{}", recon2);

    // 2b. battery_cc takes priority over battery_log chg_cycle (guards against fake 0 on wireless-debug dev units)
    fs::write(
        &env.head_file,
        ",batt_temp,shell_temp,vbat_mv,ibat_ma,batt_soc,ui_soc,wired_online,charge_type,wired_vbus_mv,chg_cycle,batt_rm,batt_fcc,batt_soh\n",
    )
    .unwrap();
    fs::write(
        &env.content_file,
        ",380,380,4340,300,90,90,0,0,14,0,4390,4830,90\n",
    )
    .unwrap();
    fs::write(env.batt_dir.join("battery_cc"), "344\n").unwrap();
    let (rc2b, st2b) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc2b, 0);
    assert!(st2b.contains("BATT_CYCLE=344\n"), "{}", st2b);

    // 3. Issue #10 PLK110 5V UFCS trickle phase classification (waiting_hv vs idle)
    assert_eq!(classify_idle_phase(1, 15, 5189), "waiting_hv");
    assert_eq!(classify_idle_phase(1, 8, 5050), "waiting_hv");
    assert_eq!(classify_idle_phase(1, 14, 5200), "waiting_hv");
    assert_eq!(classify_idle_phase(1, 15, 9200), "idle");
    assert_eq!(classify_idle_phase(1, 8, 8600), "idle");
    assert_eq!(classify_idle_phase(0, 15, 5189), "idle");
    assert_eq!(classify_idle_phase(1, 4, 5189), "idle");

    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_active_csv_exported_in_live_status() {
    let (base, env) = make_temp_env("active_csv_status");
    // No running controller -> ACTIVE_CSV must be empty
    let (rc0, st0) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc0, 0);
    assert!(st0.contains("ACTIVE_CSV=\n"), "{}", st0);

    // Invalid filename in state.txt must be ignored (path traversal guard)
    fs::write(
        env.state_file(),
        "PHASE=engaged\nCSV_FILE=../evil.csv\n",
    )
    .unwrap();
    let (rc1, st1) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc1, 0);
    assert!(st1.contains("ACTIVE_CSV=\n"), "{}", st1);

    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_real_fcc_and_overview_battery_metrics_in_status() {
    use crate::sys::{parse_bs_update_fcc_from_dmesg, read_real_fcc};
    use crate::webui::cmd_status;

    // 1. Pure dmesg bs_update_data parser picks latest valid fcc > 500
    let sample_dm = "\
[  12.345] oplus_chg: bs_update_data soc=80 fcc=5810 rm=4640\n\
[  45.678] oplus_chg: bs_update_data soc=81 fcc=5920 rm=4790\n\
[  46.000] oplus_chg: bs_update_data soc=81 fcc=120 rm=0\n";
    assert_eq!(parse_bs_update_fcc_from_dmesg(sample_dm), Some(5920));
    assert_eq!(parse_bs_update_fcc_from_dmesg("no fcc here"), None);

    // 2. oplus_mms/gauge/{item_id=7, data} read + item_id restore + 60s cache + display fallback
    let (base, env) = make_temp_env("real_fcc_overview");
    fs::create_dir_all(&env.oplus_mms_gauge_dir).unwrap();
    fs::write(env.oplus_mms_gauge_dir.join("item_id"), "3\n").unwrap();
    fs::write(env.oplus_mms_gauge_dir.join("data"), "6010\n").unwrap();

    let (v1, s1) = read_real_fcc(&env, Some(5900));
    assert_eq!((v1, s1), (Some(6010), "mms"));
    assert_eq!(
        fs::read_to_string(env.oplus_mms_gauge_dir.join("item_id"))
            .unwrap()
            .trim(),
        "3",
        "must restore original item_id"
    );

    // Remove source files -> 60s cache must still serve 6010 (mms)
    fs::remove_dir_all(&env.oplus_mms_gauge_dir).unwrap();
    let (v2, s2) = read_real_fcc(&env, Some(5900));
    assert_eq!((v2, s2), (Some(6010), "mms"));

    // Clear cache -> falls back to display FCC
    let _ = fs::remove_file(env.fcc_cache_file());
    let (v3, s3) = read_real_fcc(&env, Some(5880));
    assert_eq!((v3, s3), (Some(5880), "display"));

    // 3. cmd_status emits BATT_REAL_FCC, BATT_REAL_FCC_SRC, DEEP_DISCHG_COUNTS, UV_ORIG_VBAT1_MV
    let _ = fs::remove_file(env.fcc_cache_file());
    fs::create_dir_all(&env.oplus_mms_gauge_dir).unwrap();
    fs::write(env.oplus_mms_gauge_dir.join("item_id"), "0\n").unwrap();
    fs::write(env.oplus_mms_gauge_dir.join("data"), "5940\n").unwrap();
    fs::write(env.common_dir().join("deep_dischg_counts"), "1758\n").unwrap();
    fs::write(env.common_dir().join("deep_dischg_count_cali"), "0\n").unwrap();
    fs::write(env.batt_dir.join("battery_cc"), "344\n").unwrap();
    fs::write(env.ps_batt_dir.join("temp"), "250\n").unwrap();
    let gauge_dt = env.dt_root.join("soc/oplus,mms_gauge");
    let ddrc = gauge_dt.join("ddrc_strategy");
    fs::create_dir_all(ddrc.join("strategy_ratio_range_min")).unwrap();
    fs::create_dir_all(ddrc.join("strategy_ratio_range_mid")).unwrap();
    fs::write(gauge_dt.join("deep_spec,uv_thr"), uv_be_u32s(&[2800])).unwrap();
    fs::write(ddrc.join("oplus,ratio_range"), uv_be_u32s(&[20, 30, 50, 70, 90])).unwrap();
    fs::write(ddrc.join("oplus,temp_range"), uv_be_i32s(&[-50, 100, 350])).unwrap();
    fs::write(
        ddrc.join("strategy_ratio_range_min/strategy_temp_normal"),
        uv_be_rows(&[(0, 3000, 3060, 0)]),
    )
    .unwrap();
    fs::write(
        ddrc.join("strategy_ratio_range_mid/strategy_temp_normal"),
        uv_be_rows(&[(0, 3200, 3250, 0)]),
    )
    .unwrap();
    fs::write(
        ddrc.join("strategy_ratio_range_mid/strategy_temp_warm"),
        uv_be_rows(&[(0, 3200, 3250, 0)]),
    )
    .unwrap();
    fs::create_dir_all(env.vot_dir.join("GAUGE_SHUTDOWN_VOLTAGE")).unwrap();
    let _ = fs::remove_file(env.dt_ddrc_cache_file());

    let st = cmd_status(&env);
    assert!(st.contains("BATT_REAL_FCC=5940\n"), "{}", st);
    assert!(st.contains("BATT_REAL_FCC_SRC=mms\n"), "{}", st);
    assert!(st.contains("BATT_CYCLE=344\n"), "{}", st);
    assert!(st.contains("DEEP_DISCHG_COUNTS=1758\n"), "{}", st);
    assert!(st.contains("UV_ORIG_VBAT0_MV=3200\n"), "{}", st);
    assert!(st.contains("UV_ORIG_VBAT1_MV=3250\n"), "{}", st);

    // DRY_RUN=1 must NOT write oplus_mms/gauge/item_id; falls back to display FCC.
    let _ = fs::remove_file(env.fcc_cache_file());
    fs::write(env.oplus_mms_gauge_dir.join("item_id"), "3\n").unwrap();
    let mut dry_env = env.clone();
    dry_env.dry_run = true;
    let (dry_fcc, dry_src) = read_real_fcc(&dry_env, Some(5900));
    assert_eq!(dry_fcc, Some(5900));
    assert_eq!(dry_src, "display");
    assert_eq!(
        crate::sys::read_trimmed(&env.oplus_mms_gauge_dir.join("item_id")).as_deref(),
        Some("3")
    );

    let _ = fs::remove_dir_all(&base);
}
