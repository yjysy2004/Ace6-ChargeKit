// SPDX-License-Identifier: GPL-2.0-only
// Device policy, DT probing, KMI routing, units, PlatformCaps & power cap tests.

use std::fs;
use std::path::PathBuf;

use super::{
    clear_mock_dt_and_caches, configure_mock_hw, make_temp_env, write_fdt_u32_arr, MockHwSpec,
    OP13_HW, PJD110_HW, PLG110_HW, PMB110_HW,
};
use crate::config::{
    check_conf_file, conf_write_default, conf_write_default_for_policy, load_config_and_policy,
    render_default_conf_for_policy, Config,
};
use crate::control::{
    compute_eff_thresholds_full, compute_eff_thresholds_with_ladder, ChargePhase, Controller,
    PPS_SAFE_CLAMP_NO_LADDER_MV,
};
use crate::device::{
    check_platform_support, dt_node_enabled, find_elf64_defined_symbols, parse_kmi_key,
    parse_ko_modversions, probe_cell_series_from_dt, probe_cell_series_from_ps, probe_dt_chg_cal,
    probe_ufcs_pr_from_dt, probe_voocphy_support_from_dt, run_recon, select_ko_for_kernel,
    DevicePolicy, DtChgCal, KoSelection, PlatformCaps, ProtoDisableMode, SocVendor,
};
use crate::power::{cap_for_proto_with_imax, cap_from_power};
use crate::service::cgroup_needs_detach;
use crate::sys::{get_device_model, is_valid_cell_vbat_mv};
use crate::units::{BusMa, CellMa, CellMv, CellSeries, Temp01C};
use crate::webui::dispatch_webui;

#[test]
fn test_op13_power_cap_100w_150w_ufcs_and_55w_pps() {
    assert_eq!(cap_from_power(100_000), 9100);
    assert_eq!(cap_from_power(120_000), 10909);
    assert_eq!(cap_from_power(150_000), 13636);
    assert_eq!(cap_from_power(55_000), 5000);

    let ufcs_100 = cap_for_proto_with_imax(15, 100_000, 100_000, 13700, 5000, 9100).unwrap();
    assert_eq!(ufcs_100.cap_ma, 9100);
    // >100W head with stale 9100 DT cap: ignored so 150W isn't pinned at 9100
    let ufcs_150 = cap_for_proto_with_imax(15, 150_000, 150_000, 13700, 5000, 9100).unwrap();
    assert_eq!(ufcs_150.cap_ma, 13636);
    // 55W PPS capped by PPS_CAP_MAX=5000
    let pps = cap_for_proto_with_imax(8, 65_000, 55_000, 13700, 5000, 0).unwrap();
    assert_eq!(pps.cap_ma, 5000);
    // Low-UFCS / high-PPS devices (e.g. PKG110 UFCS_CAP_MAX=3000, Find X8 UFCS_CAP_MAX=4000):
    // PPS_CAP_MAX must NOT be clamped down by UFCS_CAP_MAX
    let pps_pkg = cap_for_proto_with_imax(8, 55_000, 55_000, 3000, 5000, 0).unwrap();
    assert_eq!(pps_pkg.cap_ma, 5000);
    let pps_fx8 = cap_for_proto_with_imax(8, 55_000, 55_000, 4000, 5000, 0).unwrap();
    assert_eq!(pps_fx8.cap_ma, 5000);
    // Explicit PPS_CAP_MAX=3000 still caps PPS; 6000mA decoupled ceiling supports 65W/67W PPS;
    // pps_cap_max<=0 falls back to ufcs_cap_max.min(6000)
    let pps_3k = cap_for_proto_with_imax(8, 55_000, 55_000, 9100, 3000, 0).unwrap();
    assert_eq!(pps_3k.cap_ma, 3000);
    let pps_65w = cap_for_proto_with_imax(8, 65_000, 65_000, 3000, 6000, 0).unwrap();
    assert_eq!(pps_65w.cap_ma, 5909);
    let pps_6k = cap_for_proto_with_imax(8, 100_000, 100_000, 3000, 6000, 0).unwrap();
    assert_eq!(pps_6k.cap_ma, 6000);
    let pps_over = cap_for_proto_with_imax(8, 100_000, 100_000, 9100, 7000, 0).unwrap();
    assert_eq!(pps_over.cap_ma, 6000);
    let pps_fb = cap_for_proto_with_imax(8, 55_000, 55_000, 3000, 0, 0).unwrap();
    assert_eq!(pps_fb.cap_ma, 3000);
}

#[test]
fn test_vbat_sanity_guard_and_op13_pps_no_ko_clamp() {
    assert!(is_valid_cell_vbat_mv(4420));
    assert!(!is_valid_cell_vbat_mv(8840));
    assert!(!is_valid_cell_vbat_mv(4420000));
    assert!(!is_valid_cell_vbat_mv(0));

    let cfg = Config::default(); // PPS_SETPOINT=4550
    let with_ko = compute_eff_thresholds_with_ladder(&cfg, 8, true);
    assert_eq!(with_ko.setpoint, 4550);
    let without_ko = compute_eff_thresholds_with_ladder(&cfg, 8, false);
    assert_eq!(without_ko.setpoint, PPS_SAFE_CLAMP_NO_LADDER_MV);
    assert_eq!(without_ko.setpoint, 4480);
    // UFCS stays untouched at 4560mV
    let ufcs_without_ko = compute_eff_thresholds_with_ladder(&cfg, 15, false);
    assert_eq!(ufcs_without_ko.setpoint, 4560);
}

#[test]
fn test_kmi_key_parsing_all_gki_generations() {
    assert_eq!(
        parse_kmi_key("6.6.118-android15-8-gb1422e39c313-abogki552867473-4k").as_deref(),
        Some("6.6-android15-8-4k")
    );
    assert_eq!(
        parse_kmi_key("6.12.69-android16-6-o-gd49c9d7602d2-4k").as_deref(),
        Some("6.12-android16-6-4k")
    );
    assert_eq!(
        parse_kmi_key("6.12.38-android16-5-ga8f88ad96df3-ab13929693-4k").as_deref(),
        Some("6.12-android16-5-4k")
    );
    assert_eq!(
        parse_kmi_key("6.1.141-android14-11-o-g46428f7c0bc7").as_deref(),
        Some("6.1-android14-11-4k")
    );
    assert_eq!(
        parse_kmi_key("6.18.21-android17-5-gf957accaf563-ab15926176-4k").as_deref(),
        Some("6.18-android17-5-4k")
    );
    assert_eq!(
        parse_kmi_key("6.12.69-android16-6-g12345-16k").as_deref(),
        Some("6.12-android16-6-16k")
    );
    assert_eq!(parse_kmi_key("6.6.118-custom-kernel"), None);
}

#[test]
fn test_multi_kmi_ko_routing_and_cross_major_guard() {
    let (base, env) = make_temp_env("ko_routing");
    let ko_dir = env.mod_dir.join("bin/ko");
    fs::create_dir_all(&ko_dir).unwrap();

    let k66 = ko_dir.join("6.6-android15-8-4k.ko");
    let k612 = ko_dir.join("6.12-android16-6-4k.ko");
    fs::write(&k66, b"dummy66").unwrap();
    fs::write(&k612, b"dummy612").unwrap();

    assert_eq!(
        select_ko_for_kernel(&env.mod_dir, "6.6.118-android15-8-gabc-4k"),
        KoSelection::MatchedKmi {
            path: k66,
            kmi: "6.6-android15-8-4k".into()
        }
    );
    assert_eq!(
        select_ko_for_kernel(&env.mod_dir, "6.12.69-android16-6-gdef-4k"),
        KoSelection::MatchedKmi {
            path: k612,
            kmi: "6.12-android16-6-4k".into()
        }
    );
    assert_eq!(
        select_ko_for_kernel(&env.mod_dir, "6.12.38-android16-5-gxyz-4k"),
        KoSelection::NoneAvailable {
            kmi: Some("6.12-android16-5-4k".into())
        }
    );

    // If real built 6.6 cvchg.ko is present in repo, verify cross-major rejection on 6.12
    let repo_ko = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("产物/cvchg/bin/cvchg.ko");
    if repo_ko.is_file() {
        fs::copy(&repo_ko, env.mod_dir.join("bin/cvchg.ko")).unwrap();
        let sel = select_ko_for_kernel(&env.mod_dir, "6.12.69-android16-5-gdef-4k");
        assert!(
            matches!(
                sel,
                KoSelection::MajorMismatch {
                    ref ko_ver,
                    ref kernel_ver,
                    ..
                } if ko_ver == "6.6" && kernel_ver == "6.12"
            ),
            "expected MajorMismatch, got {:?}",
            sel
        );
        let crcs = parse_ko_modversions(&fs::read(&repo_ko).unwrap());
        assert!(
            crcs.iter().any(|(n, c)| n == "module_layout" && *c != 0),
            "expected module_layout CRC from real cvchg.ko"
        );
        assert!(
            crcs.iter().any(|(n, c)| n == "register_kprobe" && *c != 0),
            "expected register_kprobe CRC from real cvchg.ko"
        );
        let syms = find_elf64_defined_symbols(
            &fs::read(&repo_ko).unwrap(),
            &["init_module", "cleanup_module", "nonexistent_symbol_xyz"],
        );
        assert_eq!(
            syms,
            vec![
                ("init_module", true),
                ("cleanup_module", true),
                ("nonexistent_symbol_xyz", false),
            ]
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_device_topology_fv_calibration_and_platform_gate() {
    let (base, env) = make_temp_env("device_topo");

    // 1. Auto-calibrated 2S OnePlus 13 (purely from DT + sysfs, zero built-in table)
    let d_op13 = DevicePolicy::resolve(&env, 0);
    assert_eq!(d_op13.cell_series, CellSeries::S2);
    assert_eq!(d_op13.cell_series_source, "dt");
    assert_eq!(d_op13.soc_vendor, SocVendor::Qcom);
    assert_eq!(d_op13.kmi_key, "6.6-android15-8-4k");
    assert_eq!(d_op13.fv_default, CellMv(4560));
    assert_eq!(d_op13.pps_no_ladder_clamp, CellMv(4480));
    assert_eq!(d_op13.ufcs_cap_max, BusMa(9100));
    assert_eq!(d_op13.pps_cap_max, BusMa(5000));
    assert_eq!(d_op13.vooc_max_w, 100);
    assert_eq!(d_op13.over_high_temp, Temp01C(510));
    assert!(check_platform_support(&env).is_ok());

    // 2. Unknown 2S Oplus device whose power_supply/battery/voltage_max is live single-cell 4466mV,
    //    but Device Tree `oplus,batt_num` is big-endian 2 -> MUST resolve as 2S via DT!
    clear_mock_dt_and_caches(&env);
    fs::write(env.device_model_cache_file(), "UNKNOWN2S\n").unwrap();
    let _ = fs::remove_file(env.ps_batt_dir.join("voltage_max_design"));
    fs::write(env.ps_batt_dir.join("voltage_max"), "4466000\n").unwrap();
    let dt_chg = env
        .dt_root
        .join("soc/qcom,pmic_glink/qcom,battery_charger");
    fs::create_dir_all(&dt_chg).unwrap();
    fs::write(dt_chg.join("oplus,batt_num"), [0u8, 0, 0, 2]).unwrap();
    assert_eq!(probe_cell_series_from_ps(&env.ps_batt_dir), None);
    assert_eq!(probe_cell_series_from_dt(&env).map(|(n, _)| n), Some(2));
    let d_dt2s = DevicePolicy::resolve(&env, 0);
    assert_eq!(d_dt2s.cell_series, CellSeries::S2);
    assert_eq!(d_dt2s.cell_series_source, "dt");

    // 3. Cross-generation DTBO auto-calibration spot checks (Qcom 6.1/6.6/6.12/6.18 & MTK MT6989–MT6995)
    let matrix: &[(MockHwSpec, i64, i64, i64, i64, i64)] = &[
        (MockHwSpec { model: "PJD110", soc: "qcom", series: 2, ufcs_sw_vbat: 4470, pps_sw_vbat: 4470, pps_nh_vbat: Some(4470), ufcs_cap_ma: 3000, pps_cap_ma: 3000, vooc_max_w: 100, over_high_temp: 530 }, 4470, 4450, 3000, 3000, 530),
        (MockHwSpec { model: "PLZ110", soc: "qcom", series: 1, ufcs_sw_vbat: 4550, pps_sw_vbat: 4550, pps_nh_vbat: Some(4550), ufcs_cap_ma: 9100, pps_cap_ma: 5000, vooc_max_w: 100, over_high_temp: 510 }, 4550, 4530, 9100, 5000, 510),
        (MockHwSpec { model: "PLK110", soc: "qcom", series: 2, ufcs_sw_vbat: 4570, pps_sw_vbat: 4530, pps_nh_vbat: Some(4480), ufcs_cap_ma: 10900, pps_cap_ma: 5000, vooc_max_w: 120, over_high_temp: 510 }, 4560, 4480, 10900, 5000, 510),
        (MockHwSpec { model: "PYB110", soc: "art",  series: 2, ufcs_sw_vbat: 4580, pps_sw_vbat: 4580, pps_nh_vbat: Some(4580), ufcs_cap_ma: 9100, pps_cap_ma: 5000, vooc_max_w: 100, over_high_temp: 510 }, 4560, 4550, 9100, 5000, 510),
        (MockHwSpec { model: "PHZ110", soc: "mt6989", series: 2, ufcs_sw_vbat: 4470, pps_sw_vbat: 4470, pps_nh_vbat: Some(4470), ufcs_cap_ma: 3000, pps_cap_ma: 3000, vooc_max_w: 100, over_high_temp: 510 }, 4470, 4450, 3000, 3000, 510),
        (PLG110_HW, 4550, 4480, 7300, 5000, 500),
        (PMB110_HW, 4560, 4550, 10950, 5000, 500),
        (MockHwSpec { model: "PMX110", soc: "mt6995", series: 1, ufcs_sw_vbat: 4550, pps_sw_vbat: 4550, pps_nh_vbat: Some(4550), ufcs_cap_ma: 7300, pps_cap_ma: 5000, vooc_max_w: 80, over_high_temp: 510 }, 4550, 4530, 7300, 5000, 510),
    ];
    for &(spec, want_fv, want_clamp, want_ufcs, want_pps, want_hi) in matrix {
        configure_mock_hw(&env, spec);
        let pol = DevicePolicy::resolve(&env, 0);
        assert!(pol.is_valid_voltage_hierarchy(), "model={}", spec.model);
        assert_eq!(pol.cell_series.as_u8(), spec.series as u8, "model={}", spec.model);
        assert_eq!(pol.fv_default, CellMv(want_fv), "model={}", spec.model);
        assert_eq!(pol.pps_no_ladder_clamp, CellMv(want_clamp), "model={}", spec.model);
        assert_eq!(pol.ufcs_cap_max, BusMa(want_ufcs), "model={}", spec.model);
        assert_eq!(pol.pps_cap_max, BusMa(want_pps), "model={}", spec.model);
        assert_eq!(pol.over_high_temp, Temp01C(want_hi), "model={}", spec.model);
        assert_eq!(pol.warm_target_temp, Temp01C(495), "model={}", spec.model);
        assert!(Config::default_for(&pol).validate_for(&pol).is_ok(), "model={}", spec.model);
    }

    // 4. Bare 1S Si/C device with DT oplus,batt_num=1 and 4480 mV factory FV (no DT charging nodes)
    clear_mock_dt_and_caches(&env);
    fs::write(env.device_model_cache_file(), "UNKNOWN1S\n").unwrap();
    fs::create_dir_all(&dt_chg).unwrap();
    fs::write(dt_chg.join("oplus,batt_num"), [0u8, 0, 0, 1]).unwrap();
    fs::write(
        &env.content_file,
        ",385,372,4420,4418,-6800,62,64,1,15,0,3400,10800,64,1,4480,6000,3000,1,98,3800,5900\n",
    )
    .unwrap();
    let d_1s = DevicePolicy::resolve(&env, 0);
    assert_eq!(d_1s.cell_series, CellSeries::S1);
    assert_eq!(d_1s.cell_series_source, "dt");
    assert_eq!(d_1s.factory_fv, Some(CellMv(4480)));
    assert_eq!(d_1s.fv_default, CellMv(4480));
    assert_eq!(d_1s.pps_no_ladder_clamp, CellMv(4460));

    let conf_1s = render_default_conf_for_policy(&d_1s);
    assert!(conf_1s.contains("SETPOINT=4480\n"));
    assert!(conf_1s.contains("FAILSAFE=4500\n"));

    // Explicit conf override forces 2S
    let d_ov = DevicePolicy::resolve(&env, 2);
    assert_eq!(d_ov.cell_series, CellSeries::S2);
    assert_eq!(d_ov.cell_series_source, "conf");

    // 5. Recon output & WebUI 1S status power calculation
    let (rc, status_out) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc, 0);
    assert!(status_out.contains("CELL_SERIES=1\n"));
    // 1S power = 1 * 4420 * 6800 / 1000 = 30056 mW
    assert!(status_out.contains("PACK_MW=30056\n"));

    let recon_out = run_recon(&env);
    assert!(recon_out.contains("[IDENTITY]"));
    assert!(recon_out.contains("cell_series=1 (source=dt)"));
    assert!(recon_out.contains("dt_oplus_batt_num=1"));
    assert!(recon_out.contains("[GKI_SYMBOL_CRCS]"));

    // 6. Fail-closed when core votables missing
    fs::remove_dir_all(env.vot_dir.join("FV_MAX")).unwrap();
    assert!(check_platform_support(&env).is_err());

    // 6. Android app cgroup detach detection
    assert!(!cgroup_needs_detach("4:freezer:/\n0::/\n"));
    assert!(cgroup_needs_detach(
        "4:freezer:/\n0::/uid_10321/pid_19200\n"
    ));
    assert!(cgroup_needs_detach("4:freezer:/apps/uid_10321\n0::/\n"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_units_strong_types_and_cell_series_math() {
    assert_eq!(std::mem::size_of::<CellMv>(), std::mem::size_of::<i64>());
    assert_eq!(std::mem::size_of::<CellMa>(), std::mem::size_of::<i64>());
    assert_eq!(std::mem::size_of::<BusMa>(), std::mem::size_of::<i64>());
    assert_eq!(std::mem::size_of::<Temp01C>(), std::mem::size_of::<i64>());

    assert_eq!(CellSeries::from_u8(1), Some(CellSeries::S1));
    assert_eq!(CellSeries::from_u8(2), Some(CellSeries::S2));
    assert_eq!(CellSeries::from_u8(0), None);
    assert_eq!(CellSeries::S1.as_u8(), 1);
    assert_eq!(CellSeries::S2.as_u8(), 2);
    assert_eq!(CellSeries::S1.as_str(), "1S");
    assert_eq!(CellSeries::S2.as_str(), "2S");

    // 1S high-V 2:1 CP halves cell current; 1S 5V buck and all 2S keep 1:1.
    assert_eq!(
        CellSeries::S1.cell_to_bus(CellMa(14600), true),
        BusMa(7300)
    );
    assert_eq!(
        CellSeries::S1.cell_to_bus(CellMa(2100), false),
        BusMa(2100)
    );
    assert_eq!(
        CellSeries::S2.cell_to_bus(CellMa(9100), true),
        BusMa(9100)
    );
    assert_eq!(
        CellSeries::S1.cell_to_bus(CellMa(-900), true),
        BusMa(-450)
    );

    // Pack power: 2S = 60112 mW, 1S = 30056 mW
    assert_eq!(
        CellSeries::S2.pack_mw(CellMv(4420), CellMa(6800)),
        60112
    );
    assert_eq!(
        CellSeries::S1.pack_mw(CellMv(4420), CellMa(6800)),
        30056
    );
}

#[test]
fn test_platform_caps_and_missing_disable_degradation() {
    let (base, env) = make_temp_env("caps");

    let full = PlatformCaps::probe(&env);
    assert!(full.is_supported());
    assert!(full.has_ufcs_curr && full.has_pps_curr);
    assert!(full.has_ufcs_disable && full.has_vooc_disable && full.has_pps_disable);
    assert!(full.has_fv_max && full.has_cool_down && full.has_gauge_update && full.has_chg_disable);
    assert!(full.has_plc_force_buck && full.has_shell_back_tz);
    assert!(full.supports_proto(15));
    assert!(full.supports_proto(8));
    assert!(!full.supports_proto(14));
    assert_eq!(
        full.disable_mode_for("UFCS_DISABLE"),
        ProtoDisableMode::Controllable
    );
    assert_eq!(
        full.disable_mode_for("VOOC_DISABLE"),
        ProtoDisableMode::Controllable
    );
    assert_eq!(
        full.disable_mode_for("PPS_DISABLE"),
        ProtoDisableMode::Controllable
    );

    // Single-protocol trimmed device: PPS-only, missing UFCS_CURR/UFCS_DISABLE/PLC_FORCE_BUCK/shell_back
    fs::remove_dir_all(env.vot_dir.join("UFCS_CURR")).unwrap();
    fs::remove_dir_all(env.vot_dir.join("UFCS_DISABLE")).unwrap();
    fs::remove_dir_all(env.vot_dir.join("PLC_FORCE_BUCK")).unwrap();
    fs::remove_dir_all(env.thermal_root.join("thermal_zone42")).unwrap();
    let _ = fs::remove_file(env.shell_back_cache_file());
    let trimmed = PlatformCaps::probe(&env);
    assert!(trimmed.is_supported());
    assert!(!trimmed.supports_proto(15));
    assert!(trimmed.supports_proto(8));
    assert_eq!(
        trimmed.disable_mode_for("UFCS_DISABLE"),
        ProtoDisableMode::StockOnlySkip
    );
    assert_eq!(
        trimmed.disable_mode_for("PPS_DISABLE"),
        ProtoDisableMode::Controllable
    );
    assert!(!trimmed.has_plc_force_buck);
    assert!(!trimmed.has_shell_back_tz);

    // Fail-closed: missing CHG_DISABLE must reject platform support (required for FAILSAFE latch).
    fs::remove_dir_all(env.vot_dir.join("CHG_DISABLE")).unwrap();
    let no_chg_dis = PlatformCaps::probe(&env);
    assert!(!no_chg_dis.is_supported());
    assert!(check_platform_support(&env).is_err());

    // Restore CHG_DISABLE, remove PPS_CURR as well -> no supported protocol -> unsupported.
    fs::create_dir_all(env.vot_dir.join("CHG_DISABLE")).unwrap();
    fs::remove_dir_all(env.vot_dir.join("PPS_CURR")).unwrap();
    assert!(!PlatformCaps::probe(&env).is_supported());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_device_policy_invariants_and_lookup_boundaries() {
    // 1. SoC vendor classification covers Qualcomm (incl. Snapdragon & Art) and MediaTek
    assert_eq!(SocVendor::from_str_loose("Snapdragon"), SocVendor::Qcom);
    assert_eq!(SocVendor::from_str_loose("art"), SocVendor::Qcom);
    assert_eq!(SocVendor::from_str_loose("canoe"), SocVendor::Qcom);
    assert_eq!(SocVendor::from_str_loose("mt6993"), SocVendor::Mtk);
    assert_eq!(SocVendor::from_str_loose("mt6995"), SocVendor::Mtk);
    assert_eq!(SocVendor::from_str_loose(""), SocVendor::Unknown);

    // 2. Voltage & thermal invariants across full DT FV / PPS / OVER_HIGH sweep
    let (base, env) = make_temp_env("pol_sweep");
    for &(ufcs_sw, pps_sw, pps_nh, oh) in &[
        (4250u32, 4250u32, Some(4250u32), 510u32),
        (4470, 4470, Some(4470), 530),
        (4490, 4490, Some(4470), 510),
        (4550, 4500, Some(4480), 500),
        (4570, 4530, Some(4480), 510),
        (4600, 4500, Some(4475), 510),
        (4650, 4650, None, 500),
    ] {
        configure_mock_hw(
            &env,
            MockHwSpec {
                model: "SWEEP_DEV",
                soc: "qcom",
                series: 1,
                ufcs_sw_vbat: ufcs_sw,
                pps_sw_vbat: pps_sw,
                pps_nh_vbat: pps_nh,
                ufcs_cap_ma: 9100,
                pps_cap_ma: 5000,
                vooc_max_w: 100,
                over_high_temp: oh,
            },
        );
        let pol = DevicePolicy::resolve(&env, 0);
        assert!(pol.is_valid_voltage_hierarchy(), "ufcs_sw={} pps_sw={}", ufcs_sw, pps_sw);
        assert_eq!(pol.over_high_temp, Temp01C(oh as i64));
        assert_eq!(pol.warm_target_temp, Temp01C(495));
        assert_eq!(pol.default_engage_max_temp_01c(), Temp01C(495));
        assert_eq!(pol.default_engage_resume_temp_01c(), Temp01C(475));
        assert!(Config::default_for(&pol).validate_for(&pol).is_ok());
    }

    // 3. DT FV priority immunity: fluctuating battery_log.fv_mv (e.g. 4455mV buck SPEC_VOTER)
    //    must NOT downgrade immutable DT fast-charge FV (4560mV); live MAX_VOTER overrides DT curr_max_ma!
    configure_mock_hw(&env, OP13_HW);
    fs::write(
        &env.content_file,
        ",385,372,4420,4418,-4800,62,64,1,14,0,2400,9200,64,1,4455,6000,3000,1,98,3800,5900\n",
    )
    .unwrap();
    fs::write(
        env.vot_dir.join("PPS_CURR/status"),
        "PPS_CURR: MAX_VOTER: en=1, v=3000\nPPS_CURR: effective=3000\n",
    )
    .unwrap();
    let pol_live = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_live.fv_default, CellMv(4560));
    assert_eq!(pol_live.pps_cap_max, BusMa(3000));
    assert_eq!(pol_live.profile_label, "auto (dt+sysfs)");

    // 4. Bare unknown device without DT/cache/env/factory_fv: returns "UNKNOWN", writes NO dirty cache,
    //    and derives conservative 4450mV policy (never blindly assumes 4560mV).
    clear_mock_dt_and_caches(&env);
    let _ = fs::remove_file(env.device_model_cache_file());
    let _ = fs::remove_file(&env.content_file);
    let _ = fs::remove_file(env.ps_batt_dir.join("voltage_max_design"));
    if std::env::var("CVCHG_DEVICE_MODEL").is_err()
        && !std::path::Path::new("/system/bin/getprop").exists()
    {
        assert_eq!(get_device_model(&env), "UNKNOWN");
        assert!(
            !env.device_model_cache_file().exists(),
            "UNKNOWN fallback must never poison .device_model cache"
        );
    }
    let pol_unk = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_unk.profile_label, "auto (default)");
    assert_eq!(pol_unk.fv_default, CellMv(4450));
    assert_eq!(pol_unk.setpoint, CellMv(4450));
    assert_eq!(pol_unk.pps_setpoint, CellMv(4440));
    assert_eq!(pol_unk.pps_no_ladder_clamp, CellMv(4430));
    assert!(pol_unk.is_valid_voltage_hierarchy());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_op13_pjz110_snapshot_zero_regression() {
    let (base, env) = make_temp_env("op13_snapshot");

    // 1. Policy snapshot for OnePlus 13 (PJZ110)
    let pol = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol.model, "PJZ110");
    assert_eq!(pol.soc_vendor, SocVendor::Qcom);
    assert_eq!(pol.cell_series, CellSeries::S2);
    assert_eq!(pol.cell_series_source, "dt");
    assert_eq!(pol.kmi_key, "6.6-android15-8-4k");
    assert_eq!(pol.profile_label, "auto (dt+sysfs)");
    assert_eq!(pol.fv_default, CellMv(4560));
    assert_eq!(pol.setpoint, CellMv(4560));
    assert_eq!(pol.pps_setpoint, CellMv(4550));
    assert_eq!(pol.pps_no_ladder_clamp, CellMv(4480));
    assert_eq!(pol.ufcs_no_ladder_clamp, CellMv(4480));
    assert_eq!(pol.warn_zone, CellMv(4500));
    assert_eq!(pol.stop_zone, CellMv(4530));
    assert_eq!(pol.volt_max, CellMv(4565));
    assert_eq!(pol.hard_red, CellMv(4570));
    assert_eq!(pol.failsafe, CellMv(4575));
    assert_eq!(pol.failsafe_recover, CellMv(4200));
    assert_eq!(pol.ufcs_cap_max, BusMa(9100));
    assert_eq!(pol.pps_cap_max, BusMa(5000));
    assert_eq!(pol.vooc_max_w, 100);
    assert!(!pol.ufcs_below_svooc());
    assert_eq!(pol.over_high_temp, Temp01C(510));
    assert_eq!(pol.warm_target_temp, Temp01C(495));
    assert_eq!(pol.default_engage_max_temp_01c(), Temp01C(495));
    assert_eq!(pol.default_engage_resume_temp_01c(), Temp01C(475));
    assert!(pol.is_valid_voltage_hierarchy());

    // 2. Config default & validation snapshot for OnePlus 13 (PJZ110)
    let cfg = Config::parse_file(&env.conf_path);
    assert_eq!(cfg, Config::default());
    assert!(cfg.validate().is_ok());
    assert_eq!(
        cfg.emit_cfg_kv(),
        concat!(
            "CFG_THERMAL_TARGET=450\n",
            "CFG_DERATE_FLOOR_MA=910\n",
            "CFG_NIGHT_THERMAL_ENABLE=0\n",
            "CFG_NIGHT_THERMAL_START=2300\n",
            "CFG_NIGHT_THERMAL_END=700\n",
            "CFG_NIGHT_THERMAL_TARGET=380\n",
            "CFG_SHELL_TEMP_INJECT=1\n",
            "CFG_SHELL_TEMP_INJECT_VAL=360\n",
            "CFG_BYPASS_FORCE_BUCK=0\n",
            "CFG_ENGAGE_MAX_TEMP=495\n",
            "CFG_ENGAGE_RESUME_TEMP=475\n",
            "CFG_UFCS_ENABLE=1\n",
            "CFG_VOOC_ENABLE=1\n",
            "CFG_PPS_ENABLE=1\n",
            "CFG_SVOOC_CV_ENABLE=1\n",
            "CFG_FULL_HOOK_ENABLE=1\n",
            "CFG_LADDER_HOOK_ENABLE=1\n",
            "CFG_UFCS_CAP_MAX=9100\n",
            "CFG_PPS_CAP_MAX=5000\n",
            "CFG_PPS_55W_UNLOCK=0\n",
            "CFG_SVOOC_CAP_MAX=9100\n",
            "CFG_SOC_CV_ONLY=85\n",
            "CFG_VBAT_CV_ONLY=4560\n",
            "CFG_SETPOINT=4560\n",
            "CFG_PPS_SETPOINT=4550\n",
            "CFG_VOLT_MAX=4565\n",
            "CFG_WARN_ZONE=4500\n",
            "CFG_STOP_ZONE=4530\n",
            "CFG_HARD_RED=4570\n",
            "CFG_FAILSAFE=4575\n",
            "CFG_FAILSAFE_HOLD_TICKS=3\n",
            "CFG_FAILSAFE_RECOVER_MV=4200\n",
            "CFG_FV_TARGET=4560\n",
            "CFG_TIMER_RESET_ENABLE=1\n",
            "CFG_TIMER_RESET_INTERVAL=180\n",
            "CFG_TIMER_RESET_SOC=80\n",
            "CFG_TIMER_RESET_MAX=8\n",
            "CFG_TIMER_RESET_PULSE_MS=2000\n",
            "CFG_TIMER_RESET_VBAT_MARGIN=25\n",
            "CFG_MAX_REENGAGE=3\n",
            "CFG_KP=2\n",
            "CFG_KI=1\n",
            "CFG_KD=6\n",
            "CFG_TERM_CURR=1100\n",
            "CFG_TERM_SOC=100\n",
            "CFG_TERM_COUNT=3\n",
            "CFG_FULL_HOOK_MAX_TEMP=495\n",
            "CFG_LADDER_MV_MARGIN=15\n",
            "CFG_RAMP_COARSE_MA=500\n",
            "CFG_RAMP_COARSE_BELOW_PCT=100\n",
            "CFG_GAUGE_RATE=1000\n",
            "CFG_VOTABLE_DIV=1\n",
            "CFG_CELL_SERIES=0\n",
            "CFG_UV_UNLOCK_ENABLE=0\n",
            "CFG_UV_TARGET_MV=0\n",
            "CFG_UV_NO_SUPER_PS=1\n",
        )
    );

    let mut bad_fv = cfg.clone();
    bad_fv.fv_target = 4550;
    assert_eq!(bad_fv.validate().unwrap_err().code, "fv_lt_setpoint");

    let mut bad_temp = cfg.clone();
    bad_temp.engage_resume_temp = 500;
    assert_eq!(bad_temp.validate().unwrap_err().code, "invalid_temp_bounds");

    // 3. Exact `webui status` snapshot for OnePlus 13 (PJZ110)
    let (rc, status) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc, 0);
    let expected_prefix = concat!(
        "RESULT=ok\n",
        "MOD_VERSION=v2.1.0\n",
        "DEVICE_MODEL=PJZ110\n",
        "CELL_SERIES=2\n",
        "SOC_VENDOR=qcom\n",
        "KMI_KEY=6.6-android15-8-4k\n",
        "PROFILE_MATCH=auto (dt+sysfs)\n",
        "BATT_LOG_OK=1\n",
        "MOD_DISABLED=0\n",
        "SVC_PID=0\n",
        "ZW_PID=0\n",
        "CW_PID=0\n",
        "CTL_PHASE=stopped\n",
        "ACTIVE_CSV=\n",
        "ADV_SIG=\n",
        "HT_HOLD=0\n",
        "PLC_BYPASS=0\n",
        "PLC_STATUS=2\n",
        "HOOK_LOADED=1\n",
        "KO_LAST_ERR=\n",
        "FULL_HOOK=0\n",
        "LADDER_HOOK=0\n",
        "WARM_HOOK=0\n",
        "PDO_HOOK=0\n",
        "PPS_UNLOCK_55W=0\n",
        "SVOOC_FULL_HOOK=0\n",
        "SVOOC_WARM_HOOK=0\n",
        "SVOOC_IBUS_MA=0\n",
        "SVOOC_INIT_CAP_MA=0\n",
        "PUC_STAT=10 2 1 0 1 888 0 0\n",
        "FULL_STAT=50 3 1\n",
        "WARM_STAT=1 1 1 440 1 0 0 0 20 2 0\n",
        "PDO_STAT=1 456 24 0 10880 1 0 0 0\n",
        "SVOOC_STAT=\n",
        "TFG_STAT=\n",
        "PPS_UNLOCK_STAT=\n",
        "PUC_PATCHED=2\n",
        "PUC_SKIPPED=0\n",
        "VBAT_MV=4420\n",
        "IBAT_MA=-6800\n",
        "PACK_MW=60112\n",
        "UI_SOC=64\n",
        "BATT_SOC=62\n",
        "BATT_TEMP=385\n",
        "SHELL_TEMP=372\n",
        "WIRED_ONLINE=1\n",
        "CHARGE_TYPE=15\n",
        "VBUS_MV=10800\n",
        "BATT_RM=3800\n",
        "BATT_FCC=5900\n",
        "BATT_REAL_FCC=5900\n",
        "BATT_REAL_FCC_SRC=display\n",
        "BATT_SOH=98\n",
        "BATT_CYCLE=\n",
        "DEEP_DISCHG_COUNTS=\n",
        "ADAPTER_POWER=100000\n",
        "DYN_CAP=9100\n",
        "DYN_CEILING=\n",
        "THERMAL_PRED=\n",
        "NIGHT_ACTIVE=0\n",
        "EFF_THERMAL_TARGET=450\n",
        "UFCS_DIS_ACTIVE=0\n",
        "UFCS_DIS_VAL=0\n",
        "VOOC_DIS_ACTIVE=0\n",
        "VOOC_DIS_VAL=0\n",
        "PPS_DIS_ACTIVE=0\n",
        "PPS_DIS_VAL=0\n",
        "LAST_TARGET_MA=0\n",
        "TIMER_COUNT=0\n",
        "DROP_COUNT=0\n",
        "PROTO_REPLUG_MASK=0\n",
        "SHELL_INJECT_NODE_OK=1\n",
        "SHELL_INJECT_ACTIVE=0\n",
        "SHELL_INJECT_STATE=standby\n",
        "SHELL_INJECT_GATE_TEMP=370\n",
        "PLC_FORCE_BUCK_NODE_OK=1\n",
        "PLC_FORCE_BUCK_ACTIVE=0\n",
    );
    let expected_suffix = concat!(
        "POLICY_FV_DEFAULT=4560\n",
        "POLICY_PPS_CLAMP_MV=4480\n",
        "POLICY_PPS_VALIDATE_MAX_MV=4490\n",
        "POLICY_UFCS_CAP_MAX=9100\n",
        "POLICY_UFCS_MAX_W=100\n",
        "POLICY_SVOOC_MAX_W=100\n",
        "POLICY_UFCS_LT_SVOOC=0\n",
        "POLICY_PPS_CAP_MAX=5000\n",
        "POLICY_PPS_55W_UNLOCKABLE=0\n",
        "POLICY_PPS_CP_MAX_MA=0\n",
        "POLICY_PPS_IBAT_TARGET_MA=6400\n",
        "POLICY_SVOOC_CAP_MAX=9100\n",
        "POLICY_WARM_TARGET=495\n",
        "POLICY_OVER_HIGH=510\n",
        "POLICY_ENGAGE_MAX_TEMP=495\n",
        "POLICY_TERM_CURR_SCOPE=bus_11v\n",
        "CAPS_UFCS=1\n",
        "CAPS_UFCS_PR=0\n",
        "CAPS_PPS=1\n",
        "CAPS_VOOC_CURR=0\n",
        "CAPS_AP_VOOCPHY=0\n",
        "CAPS_ADSP_VOOC_ASSIST=0\n",
        "CAPS_UFCS_DISABLE=1\n",
        "CAPS_VOOC_DISABLE=1\n",
        "CAPS_PPS_DISABLE=1\n",
        "CAPS_SHELL_INJECT=1\n",
        "CAPS_PLC_BUCK=1\n",
        "UV_SUPPORTED=0\n",
        "UV_UNSUPPORTED_REASON=no_votable\n",
        "UV_CONFLICT=none\n",
        "UV_UV_THR_MV=0\n",
        "UV_FRESH_V0_MV=0\n",
        "UV_FRESH_V1_MV=0\n",
        "UV_MIN_MV=0\n",
        "UV_MAX_MV=0\n",
        "UV_DEFAULT_TARGET_MV=0\n",
        "UV_ACTIVE=0\n",
        "UV_TARGET_EFF_MV=0\n",
        "UV_EFF_SHUTDOWN_MV=0\n",
        "UV_ORIG_VBAT0_MV=0\n",
        "UV_ORIG_VBAT1_MV=0\n",
        "UV_VBAT_UV_MV=0\n",
        "UV_POLICY_APPLIED=0\n",
        "UV_POLICY_WARN=\n",
    );
    let expected_full = format!("{}{}{}", expected_prefix, cfg.emit_cfg_kv(), expected_suffix);
    assert_eq!(status, expected_full);

    // 4. Unified template & check-conf pass cleanly on OP13
    let raw_conf = fs::read_to_string(&env.conf_path).unwrap();
    assert!(raw_conf.contains("# ---- 智能温控"));
    assert!(raw_conf.contains("FULL_HOOK_ENABLE=1\n"));
    assert!(raw_conf.contains("LADDER_HOOK_ENABLE=1\n"));
    let (chk_rc, chk_out) = check_conf_file(&env);
    assert_eq!(chk_rc, 0, "expected clean OP13 check-conf, got: {}", chk_out);
    assert!(chk_out.contains("check-conf ok: model=PJZ110 series=2S"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_phase1b_seven_virtual_device_simulation_matrix() {
    // --------------------------------------------------------------------
    // Class 1: OnePlus 13 (PJZ110) — 2S / 4560mV / Qcom / 5A PPS / OVER_HIGH=510
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev1_pjz110");
        let (cfg, pol) = load_config_and_policy(&env);
        assert_eq!(pol.cell_series, CellSeries::S2);
        assert_eq!(cfg, Config::default());
        assert_eq!(Config::pps_no_ladder_validate_max(&pol), 4490);
        assert!(cfg.validate_for(&pol).is_ok());

        // Validate tolerance (+10mV => 4490) vs strict sanitize clamp (exact 4480)
        let mut tol_ok = cfg.clone();
        tol_ok.ladder_hook_enable = 0;
        tol_ok.pps_setpoint = 4490;
        assert!(tol_ok.validate_for(&pol).is_ok());
        tol_ok.sanitize_for(&pol);
        assert_eq!(tol_ok.pps_setpoint, 4490);

        let mut tol_over = cfg.clone();
        tol_over.ladder_hook_enable = 0;
        tol_over.pps_setpoint = 4491;
        assert_eq!(
            tol_over.validate_for(&pol).unwrap_err().code,
            "pps_sp_needs_ladder"
        );
        tol_over.sanitize_for(&pol);
        assert_eq!(tol_over.pps_setpoint, 4480);

        let (rc, out) = check_conf_file(&env);
        assert_eq!(rc, 0, "{}", out);
        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 2: OnePlus 12 / Find X7 (PJD110 / PHZ110) — 2S / 4470mV / 3A PPS / pps_clamp=4450
    // --------------------------------------------------------------------
    for (model, soc) in [("PJD110", "qcom"), ("PHZ110", "mt6989")] {
        let (base, env) = make_temp_env(&format!("vdev2_{}", model));
        configure_mock_hw(
            &env,
            MockHwSpec {
                model,
                soc,
                ..PJD110_HW
            },
        );
        let pol = DevicePolicy::resolve(&env, 0);
        assert_eq!(pol.cell_series, CellSeries::S2);
        assert_eq!(pol.fv_default, CellMv(4470));
        assert_eq!(pol.pps_no_ladder_clamp, CellMv(4450));
        assert_eq!(pol.pps_cap_max, BusMa(3000));
        assert_eq!(Config::pps_no_ladder_validate_max(&pol), 4460);

        assert!(conf_write_default_for_policy(&env, &pol, false));
        let rendered = fs::read_to_string(&env.conf_path).unwrap();
        // Unified template: full commented sections + explicit hook switches + calibrated 4470mV
        assert!(rendered.contains("# ---- 智能温控"));
        assert!(rendered.contains("FULL_HOOK_ENABLE=1\n"));
        assert!(rendered.contains("LADDER_HOOK_ENABLE=1\n"));
        assert!(rendered.contains("SETPOINT=4470\n"));
        assert!(rendered.contains("PPS_CAP_MAX=3000\n"));
        assert!(rendered.contains("FAILSAFE=4490\n"));

        let (cfg, _) = load_config_and_policy(&env);
        assert_eq!(cfg.setpoint, 4470);
        assert_eq!(cfg.pps_setpoint, 4460);
        assert_eq!(cfg.pps_cap_max, 3000);
        assert!(cfg.validate_for(&pol).is_ok());
        assert_eq!(check_conf_file(&env).0, 0);

        // PPS_CAP_MAX decoupled from device policy (default stays 3000mA, manual up to 6000mA allowed, >6000 rejected)
        let (rc_cap_ok, out_cap_ok) = dispatch_webui(&env, &["set_conf".into(), "PPS_CAP_MAX=6000".into()]);
        assert_eq!(rc_cap_ok, 0, "manual PPS_CAP_MAX=6000 must be allowed: {}", out_cap_ok);
        let (rc_cap_hi, out_cap_hi) = dispatch_webui(&env, &["set_conf".into(), "PPS_CAP_MAX=6001".into()]);
        assert_eq!(rc_cap_hi, 1);
        assert!(out_cap_hi.contains("DETAIL=PPS_CAP_MAX"));
        let _ = dispatch_webui(&env, &["set_conf".into(), "PPS_CAP_MAX=3000".into()]);

        // Without ladder_hook, out-of-range PPS_SETPOINT rejected & strictly clamped to exact 4450 (not 4460)
        let mut no_lad = cfg.clone();
        no_lad.ladder_hook_enable = 0;
        no_lad.pps_setpoint = 4461;
        assert_eq!(
            no_lad.validate_for(&pol).unwrap_err().code,
            "pps_sp_needs_ladder"
        );
        no_lad.sanitize_for(&pol);
        assert_eq!(no_lad.pps_setpoint, 4450);

        // Migrated OP13 4560mV conf onto 4470mV device MUST trigger CONF_ABOVE_DEVICE_FV & check-conf warn
        let op13_text = render_default_conf_for_policy(&DevicePolicy::op13_baseline());
        fs::write(&env.conf_path, &op13_text).unwrap();
        let (chk_rc, chk_out) = check_conf_file(&env);
        assert_eq!(chk_rc, 1, "expected warn on OP13 conf migrated to {}", model);
        assert!(chk_out.contains("CONF_ABOVE_DEVICE_FV"));

        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 3: OPPO Find X8s (PKT110) — 1S / 4540mV / MTK MT6991 / OVER_HIGH=510
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev3_pkt110");
        configure_mock_hw(
            &env,
            MockHwSpec {
                model: "PKT110",
                soc: "mt6991",
                series: 1,
                ufcs_sw_vbat: 4540,
                pps_sw_vbat: 4500,
                pps_nh_vbat: None,
                ufcs_cap_ma: 7300,
                pps_cap_ma: 5000,
                vooc_max_w: 80,
                over_high_temp: 510,
            },
        );
        let pol = DevicePolicy::resolve(&env, 0);
        assert_eq!(pol.soc_vendor, SocVendor::Mtk);
        assert_eq!(pol.cell_series, CellSeries::S1);
        assert_eq!(pol.fv_default, CellMv(4540));
        assert_eq!(pol.pps_no_ladder_clamp, CellMv(4480));
        assert_eq!(pol.over_high_temp, Temp01C(510));
        assert_eq!(pol.default_engage_max_temp_01c(), Temp01C(495));

        assert!(conf_write_default(&env, false));
        let txt = fs::read_to_string(&env.conf_path).unwrap();
        assert!(txt.contains("PKT110 / 1S"));
        assert!(txt.contains("SETPOINT=4540\n"));
        assert!(txt.contains("PPS_SETPOINT=4530\n"));
        let (cfg, _) = load_config_and_policy(&env);
        assert_eq!(cfg.setpoint, 4540);
        assert_eq!(cfg.engage_max_temp, 495);
        assert_eq!(check_conf_file(&env).0, 0);
        assert_eq!(pol.cell_series.cell_to_bus(CellMa(12000), true), BusMa(6000));
        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 4: OPPO Find X9 Pro (PLG110) — 1S / 4550mV / MTK MT6993 / OVER_HIGH=500
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev4_plg110");
        configure_mock_hw(&env, PLG110_HW);
        let pol = DevicePolicy::resolve(&env, 0);
        assert_eq!(pol.soc_vendor, SocVendor::Mtk);
        assert_eq!(pol.cell_series, CellSeries::S1);
        assert_eq!(pol.over_high_temp, Temp01C(500));
        assert_eq!(pol.warm_target_temp, Temp01C(495));
        assert_eq!(pol.default_engage_max_temp_01c(), Temp01C(495));

        assert!(conf_write_default(&env, false));
        let (cfg, _) = load_config_and_policy(&env);
        assert_eq!(cfg.setpoint, 4550);
        assert_eq!(cfg.engage_max_temp, 495);
        assert_eq!(cfg.engage_resume_temp, 475);
        assert_eq!(cfg.full_hook_max_temp, 495);
        assert_eq!(check_conf_file(&env).0, 0);

        // Setting ENGAGE_MAX_TEMP=500 on MT6993 OVER_HIGH=500 MUST be rejected to prevent 49.5-50.0C conflict
        let (rc_t, out_t) =
            dispatch_webui(&env, &["set_conf".into(), "ENGAGE_MAX_TEMP=500".into()]);
        assert_eq!(rc_t, 1);
        assert!(out_t.contains("CODE=invalid_temp_bounds"));

        let mut over_t = cfg.clone();
        over_t.engage_max_temp = 500;
        over_t.full_hook_max_temp = 500;
        over_t.sanitize_for(&pol);
        assert_eq!(over_t.engage_max_temp, 495);
        assert_eq!(over_t.full_hook_max_temp, 495);

        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 5: OnePlus Ace 6 Ultra (PMB110) — 2S / 4560mV / MTK MT6993 / OVER_HIGH=500 / pps_clamp=4550
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev5_pmb110");
        configure_mock_hw(&env, PMB110_HW);
        let pol = DevicePolicy::resolve(&env, 0);
        assert_eq!(pol.cell_series, CellSeries::S2);
        assert_eq!(pol.over_high_temp, Temp01C(500));
        assert_eq!(pol.pps_no_ladder_clamp, CellMv(4550));
        assert_eq!(Config::pps_no_ladder_validate_max(&pol), 4550);

        assert!(conf_write_default(&env, false));
        // Disabling ladder_hook with PPS_SETPOINT=4550 MUST succeed on PMB110 (not falsely blocked by 4490)
        let (rc_ok, out_ok) = dispatch_webui(
            &env,
            &[
                "set_conf".into(),
                "LADDER_HOOK_ENABLE=0".into(),
                "PPS_SETPOINT=4550".into(),
            ],
        );
        assert_eq!(rc_ok, 0, "PMB110 should allow PPS_SETPOINT=4550 without ladder: {}", out_ok);
        assert_eq!(check_conf_file(&env).0, 0);

        // Above 4550 without ladder MUST still be rejected & clamped to 4550
        let (mut cfg_hi, _) = load_config_and_policy(&env);
        cfg_hi.ladder_hook_enable = 0;
        cfg_hi.pps_setpoint = 4555;
        assert_eq!(
            cfg_hi.validate_for(&pol).unwrap_err().code,
            "pps_sp_needs_ladder"
        );
        cfg_hi.sanitize_for(&pol);
        assert_eq!(cfg_hi.pps_setpoint, 4550);

        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 6: Trimmed heterogeneous Oplus device (PJX110 / UFCS-only, missing optional nodes)
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev6_pjx110_trimmed");
        configure_mock_hw(
            &env,
            MockHwSpec {
                model: "PJX110",
                soc: "qcom",
                series: 2,
                ufcs_sw_vbat: 4540,
                pps_sw_vbat: 4470,
                pps_nh_vbat: None,
                ufcs_cap_ma: 3000,
                pps_cap_ma: 3000,
                vooc_max_w: 100,
                over_high_temp: 510,
            },
        );
        fs::remove_dir_all(env.vot_dir.join("PPS_CURR")).unwrap();
        fs::remove_dir_all(env.vot_dir.join("PPS_DISABLE")).unwrap();
        fs::remove_dir_all(env.vot_dir.join("PLC_FORCE_BUCK")).unwrap();
        fs::remove_dir_all(env.thermal_root.join("thermal_zone42")).unwrap();
        let _ = fs::remove_file(env.shell_back_cache_file());

        let caps = PlatformCaps::probe(&env);
        assert!(caps.is_supported());
        assert!(caps.supports_proto(15));
        assert!(!caps.supports_proto(8));
        assert_eq!(caps.disable_mode_for("PPS_DISABLE"), ProtoDisableMode::StockOnlySkip);
        assert!(!caps.has_plc_force_buck);
        assert!(!caps.has_shell_back_tz);

        assert!(conf_write_default(&env, false));
        let (cfg, pol) = load_config_and_policy(&env);
        assert_eq!(pol.fv_default, CellMv(4540));
        assert_eq!(pol.pps_cap_max, BusMa(3000));
        assert_eq!(cfg.setpoint, 4540);
        assert_eq!(cfg.pps_cap_max, 3000);
        assert_eq!(check_conf_file(&env).0, 0);

        let _ = fs::remove_dir_all(&base);
    }

    // --------------------------------------------------------------------
    // Class 7: Unknown userspace-only device (no .ko, DT batt_num=1, factory_fv=4480 + low-FV/missing-FV edges)
    // --------------------------------------------------------------------
    {
        let (base, env) = make_temp_env("vdev7_unknown_userspace");
        clear_mock_dt_and_caches(&env);
        let _ = fs::remove_file(env.device_model_cache_file());
        let _ = fs::remove_file(env.ps_batt_dir.join("voltage_max_design"));
        fs::write(env.ps_batt_dir.join("voltage_max"), "4466000\n").unwrap();
        let dt_chg = env.dt_root.join("soc/oplus_chg");
        fs::create_dir_all(&dt_chg).unwrap();
        fs::write(dt_chg.join("oplus,batt_num"), [0u8, 0, 0, 1]).unwrap();
        fs::write(
            &env.content_file,
            ",385,372,4420,4418,-6800,62,64,1,8,0,3400,10800,64,1,4480,6000,3000,1,98,3800,5900\n",
        )
        .unwrap();
        // No matching KMI .ko -> pure userspace degradation
        assert!(matches!(
            select_ko_for_kernel(&env.mod_dir, "6.12.38-android16-5-gxyz-4k"),
            KoSelection::NoneAvailable { .. }
        ));

        assert!(conf_write_default(&env, false));
        let (cfg, pol) = load_config_and_policy(&env);
        assert_eq!(pol.cell_series, CellSeries::S1);
        assert_eq!(pol.cell_series_source, "dt");
        assert_eq!(pol.fv_default, CellMv(4480));
        assert_eq!(pol.pps_no_ladder_clamp, CellMv(4460));
        assert_eq!(cfg.setpoint, 4480);
        assert_eq!(cfg.fv_target, 4480);
        assert_eq!(cfg.failsafe, 4500);
        assert!(pol.is_valid_voltage_hierarchy());
        assert_eq!(check_conf_file(&env).0, 0);

        // Without .ko ladder_hook, runtime PPS clamp respects policy 4460mV
        let eff_no_ko = compute_eff_thresholds_full(&cfg, 8, false, pol.pps_no_ladder_clamp.0);
        assert_eq!(eff_no_ko.setpoint, 4460);

        // Low factory_fv (4350mV) verifies relaxed lower bound (4300..4480) => pps_clamp=4330 (not clamped up to 4350)
        fs::write(
            &env.content_file,
            ",385,372,4200,4198,-3000,50,50,1,8,0,1500,10800,50,1,4350,4000,2000,1,98,2500,5000\n",
        )
        .unwrap();
        let pol_low = DevicePolicy::resolve(&env, 0);
        assert_eq!(pol_low.fv_default, CellMv(4350));
        assert_eq!(pol_low.pps_setpoint, CellMv(4340));
        assert_eq!(pol_low.pps_no_ladder_clamp, CellMv(4330));
        assert!(pol_low.is_valid_voltage_hierarchy());

        // Missing config file -> check-conf returns exit code 2
        fs::remove_file(&env.conf_path).unwrap();
        assert_eq!(check_conf_file(&env).0, 2);

        let _ = fs::remove_dir_all(&base);
    }
}

#[test]
fn test_dtbo_ufcs_cap_calibration_platform_gate_svooc_warn_and_idle_target_clear() {
    // 1. Manual UFCS_CAP_MAX=13700 still validates & saves cleanly on auto-calibrated OP13 (default=9100)
    let (base, env) = make_temp_env("dtbo_cap_svooc");
    let pol_op13 = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_op13.ufcs_cap_max, BusMa(9100));
    assert_eq!(pol_op13.vooc_max_w, 100);
    assert!(!pol_op13.ufcs_below_svooc());
    let (rc_oc, out_oc) = dispatch_webui(&env, &["set_conf".into(), "UFCS_CAP_MAX=13700".into()]);
    assert_eq!(rc_oc, 0, "manual 13700mA must still be allowed: {}", out_oc);
    let (rc_too_hi, out_hi) = dispatch_webui(&env, &["set_conf".into(), "UFCS_CAP_MAX=13701".into()]);
    assert_ne!(rc_too_hi, 0);
    assert!(out_hi.contains("DETAIL=UFCS_CAP_MAX"));

    // 2. Low-UFCS device (PJD110: UFCS 33W vs SVOOC 100W) auto-calibrates POLICY_UFCS_LT_SVOOC=1 in webui status
    configure_mock_hw(&env, PJD110_HW);
    let (rc_st, st_op12) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc_st, 0);
    assert!(st_op12.contains("POLICY_UFCS_CAP_MAX=3000\n"), "{}", st_op12);
    assert!(st_op12.contains("POLICY_UFCS_MAX_W=33\n"), "{}", st_op12);
    assert!(st_op12.contains("POLICY_SVOOC_MAX_W=100\n"), "{}", st_op12);
    assert!(st_op12.contains("POLICY_UFCS_LT_SVOOC=1\n"), "{}", st_op12);

    // 3. Unknown Oplus device dynamically derives ufcs_cap_max & vooc_max_w from UFCS_CURR:MAX_VOTER + device_power
    clear_mock_dt_and_caches(&env);
    fs::write(env.device_model_cache_file(), "UNKNOWN_OPLUS_X\n").unwrap();
    fs::write(
        env.vot_dir.join("UFCS_CURR/status"),
        "UFCS_CURR: MAX_VOTER:\t\t\ten=1 v=4000\nUFCS_CURR: effective=MAX_VOTER type=Min v=4000\n",
    )
    .unwrap();
    fs::write(env.adp_file.parent().unwrap().join("device_power"), "80000\n").unwrap();
    let pol_unk = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_unk.ufcs_cap_max, BusMa(4000));
    assert_eq!(pol_unk.vooc_max_w, 80);
    assert_eq!(pol_unk.ufcs_max_w(), 44);
    assert!(pol_unk.ufcs_below_svooc());

    // 4. Non-Oplus device (missing vot_dir) fails check_platform_support cleanly
    let mut non_oplus_env = env.clone();
    non_oplus_env.vot_dir = base.join("nonexistent_vot_dir");
    assert!(check_platform_support(&non_oplus_env).is_err());
    assert!(check_platform_support(&env).is_ok());

    // 5. write_state_file clears TARGET_MA=0 when not engaged (Idle phase automatically drops ActiveSession)
    configure_mock_hw(&env, OP13_HW);
    let mut ctl = Controller::new(env.clone());
    ctl.engine.phase = ChargePhase::Idle;
    ctl.write_state_file();
    let state_txt = fs::read_to_string(env.state_file()).unwrap();
    assert!(state_txt.contains("PHASE=idle\n"), "{}", state_txt);
    assert!(
        state_txt.contains("TARGET_MA=0\n"),
        "idle/BUS_DROP state must not leak stale TARGET_MA: {}",
        state_txt
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_dt_status_filter_vbatt_num_fallback_and_auto_dt_calibration() {
    let (base, env) = make_temp_env("dt_status_and_autocal");
    clear_mock_dt_and_caches(&env);

    // 1. dt_node_enabled honors DT NUL-terminated status values
    let d_absent = base.join("st_absent");
    let d_okay = base.join("st_okay");
    let d_ok = base.join("st_ok");
    let d_empty = base.join("st_empty");
    let d_dis = base.join("st_disabled");
    let d_fail = base.join("st_fail");
    for d in [&d_absent, &d_okay, &d_ok, &d_empty, &d_dis, &d_fail] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(d_okay.join("status"), b"okay\0").unwrap();
    fs::write(d_ok.join("status"), b"ok\0").unwrap();
    fs::write(d_empty.join("status"), b"\0").unwrap();
    fs::write(d_dis.join("status"), b"disabled\0").unwrap();
    fs::write(d_fail.join("status"), b"fail\0").unwrap();
    assert!(dt_node_enabled(&d_absent));
    assert!(dt_node_enabled(&d_okay));
    assert!(dt_node_enabled(&d_ok));
    assert!(dt_node_enabled(&d_empty));
    assert!(!dt_node_enabled(&d_dis));
    assert!(!dt_node_enabled(&d_fail));

    // 2. Disabled overlay nodes are skipped (both fast-path with disabled ancestor & recursive walk)
    //    while enabled nodes and qcom,vbatt_num fallback succeed.
    let dis_glink = env.dt_root.join("soc/qcom,pmic_glink/qcom,battery_charger");
    fs::create_dir_all(&dis_glink).unwrap();
    fs::write(env.dt_root.join("soc/qcom,pmic_glink/status"), b"disabled\0").unwrap();
    fs::write(dis_glink.join("oplus,batt_num"), 2u32.to_be_bytes()).unwrap();

    let dis_vooc = env.dt_root.join("soc/oplus,vooc");
    fs::create_dir_all(&dis_vooc).unwrap();
    fs::write(dis_vooc.join("status"), b"disabled\0").unwrap();
    fs::write(dis_vooc.join("oplus,voocphy_support"), 3u32.to_be_bytes()).unwrap();

    let dis_ufcs = env.dt_root.join("soc/oplus,ufcs_charge");
    fs::create_dir_all(&dis_ufcs).unwrap();
    fs::write(dis_ufcs.join("status"), b"disabled\0").unwrap();
    fs::write(dis_ufcs.join("oplus,support_pr"), b"").unwrap();
    fs::write(
        dis_ufcs.join("oplus,ufcs_full_normal_sw_vbat"),
        4420u32.to_be_bytes(),
    )
    .unwrap();
    fs::write(dis_ufcs.join("oplus,curr_max_ma"), 3000u32.to_be_bytes()).unwrap();

    // All disabled -> probes must ignore them
    assert_eq!(probe_cell_series_from_dt(&env), None);
    assert_eq!(probe_voocphy_support_from_dt(&env), None);
    assert!(!probe_ufcs_pr_from_dt(&env));
    assert_eq!(probe_dt_chg_cal(&env), DtChgCal::default());

    // Add enabled fallback qcom,vbatt_num=1 and enabled charging nodes
    let en_batt = env.dt_root.join("soc/alt_chg_enabled");
    fs::create_dir_all(&en_batt).unwrap();
    fs::write(en_batt.join("status"), b"okay\0").unwrap();
    fs::write(en_batt.join("qcom,vbatt_num"), 1u32.to_be_bytes()).unwrap();

    let en_ufcs = env.dt_root.join("soc/oplus_chg/oplus,ufcs_charge");
    fs::create_dir_all(&en_ufcs).unwrap();
    fs::write(en_ufcs.join("status"), b"okay\0").unwrap();
    fs::write(en_ufcs.join("oplus,support_pr"), b"").unwrap();
    fs::write(
        en_ufcs.join("oplus,ufcs_full_normal_sw_vbat"),
        4570u32.to_be_bytes(),
    )
    .unwrap();
    fs::write(en_ufcs.join("oplus,curr_max_ma"), 10950u32.to_be_bytes()).unwrap();
    write_fdt_u32_arr(
        &en_ufcs.join("ufcs_charge_third_strategy/oplus,temp_range"),
        &[0, 50, 120, 160, 210, 350, 440, 500],
    );

    // PPS node with curr_max_ma=5000 must NOT shadow UFCS curr_max_ma=10950, and provides pps_curr_max_ma & nh curve
    let en_pps = env.dt_root.join("soc/oplus,pps_charge");
    fs::create_dir_all(&en_pps).unwrap();
    fs::write(en_pps.join("status"), b"okay\0").unwrap();
    fs::write(en_pps.join("oplus,curr_max_ma"), 5000u32.to_be_bytes()).unwrap();
    fs::write(
        en_pps.join("oplus,pps_full_normal_sw_vbat_third"),
        4550u32.to_be_bytes(),
    )
    .unwrap();
    write_fdt_u32_arr(
        &en_pps.join("pps_charge_third_strategy/strategy_soc_range_min/strategy_temp_normal_high"),
        &[11000, 4520, 5000, 0, 0, 11000, 4540, 1000, 1, 0],
    );

    let en_vooc = env.dt_root.join("soc/oplus_chg/oplus,vooc_power_max_w");
    write_fdt_u32_arr(&en_vooc, &[120]);

    let (series, series_path) = probe_cell_series_from_dt(&env).expect("qcom,vbatt_num fallback");
    assert_eq!(series, 1);
    assert!(series_path.ends_with("qcom,vbatt_num"));
    assert!(probe_ufcs_pr_from_dt(&env));
    assert_eq!(
        probe_dt_chg_cal(&env),
        DtChgCal {
            ufcs_sw_vbat: Some(4570),
            pps_sw_vbat: Some(4550),
            pps_third_nh_vbat: Some(4540),
            ufcs_curr_max_ma: Some(10950),
            pps_curr_max_ma: Some(5000),
            pps_cp_max_ma: None,
            vooc_max_w: Some(120),
            over_high_temp: Some(500),
            ufcs_over_high_temp: Some(500),
            pps_over_high_temp: None,
            vbus_ov_thr_mv: None,
            vooc_curr_table_type: None,
            soccp_support: false,
        }
    );

    // 3. Zero-profile SKU with NO battery_log FV & NO ps_batt voltage_max_design auto-calibrates purely from DT
    fs::write(env.device_model_cache_file(), "FUTURE_UNLISTED_1S\n").unwrap();
    let _ = fs::remove_file(env.ps_batt_dir.join("voltage_max_design"));
    let _ = fs::remove_file(env.ps_batt_dir.join("constant_charge_voltage_max"));
    let _ = fs::remove_file(&env.content_file);
    let _ = fs::remove_file(env.batt_num_cache_file());
    let _ = fs::remove_file(env.dt_chg_fv_cache_file());

    let pol = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol.profile_label, "auto (dt)");
    assert_eq!(pol.cell_series, CellSeries::S1);
    assert_eq!(pol.cell_series_source, "dt");
    assert_eq!(pol.factory_fv, None);
    assert_eq!(pol.fv_default, CellMv(4560));
    assert_eq!(pol.setpoint, CellMv(4560));
    assert_eq!(pol.pps_setpoint, CellMv(4550));
    assert_eq!(pol.pps_no_ladder_clamp, CellMv(4530)); // min(nh=4540, psw-20=4530)
    assert_eq!(pol.ufcs_cap_max, BusMa(10950));
    assert_eq!(pol.pps_cap_max, BusMa(5000));
    assert_eq!(pol.vooc_max_w, 120);
    assert_eq!(pol.over_high_temp, Temp01C(500));
    assert_eq!(pol.warm_target_temp, Temp01C(495));
    assert!(pol.is_valid_voltage_hierarchy());
    assert!(Config::default_for(&pol).validate_for(&pol).is_ok());

    // Cache file written and round-trips identically even after DT dir cleared; recon exposes all DT fields
    assert!(env.dt_chg_fv_cache_file().is_file());
    let recon = run_recon(&env);
    assert!(recon.contains("dt_ufcs_sw_vbat=4570\n"), "{}", recon);
    assert!(recon.contains("dt_pps_sw_vbat=4550\n"), "{}", recon);
    assert!(recon.contains("dt_pps_third_nh_vbat=4540\n"), "{}", recon);
    assert!(recon.contains("dt_ufcs_curr_max_ma=10950\n"), "{}", recon);
    assert!(recon.contains("dt_pps_curr_max_ma=5000\n"), "{}", recon);
    assert!(recon.contains("dt_vooc_max_w=120\n"), "{}", recon);
    assert!(recon.contains("dt_over_high_temp=500\n"), "{}", recon);

    // 4. Extreme DT bounds clamp safely while preserving voltage hierarchy & config validation
    let _ = fs::remove_file(env.dt_chg_fv_cache_file());
    fs::write(
        en_ufcs.join("oplus,ufcs_full_normal_sw_vbat"),
        4220u32.to_be_bytes(),
    )
    .unwrap();
    fs::write(en_ufcs.join("oplus,curr_max_ma"), 15000u32.to_be_bytes()).unwrap();
    fs::write(en_pps.join("oplus,curr_max_ma"), 10000u32.to_be_bytes()).unwrap();
    fs::write(
        en_pps.join("oplus,pps_full_normal_sw_vbat_third"),
        4650u32.to_be_bytes(),
    )
    .unwrap();
    let pol_edge = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_edge.profile_label, "auto (dt)");
    assert_eq!(pol_edge.fv_default, CellMv(4350));
    assert_eq!(pol_edge.pps_setpoint, CellMv(4340));
    assert_eq!(pol_edge.pps_no_ladder_clamp, CellMv(4340));
    assert_eq!(pol_edge.ufcs_cap_max, BusMa(13700));
    assert_eq!(pol_edge.pps_cap_max, BusMa(6000));
    assert!(pol_edge.is_valid_voltage_hierarchy());
    assert!(Config::default_for(&pol_edge).validate_for(&pol_edge).is_ok());

    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_dt_probing_btype_override_g5_fallback_and_39col_batt_fcc() {
    use crate::device::{probe_cell_series_from_dt, probe_dt_chg_cal, run_recon, DevicePolicy};
    use crate::units::{CellMv, CellSeries, Temp01C};
    use crate::uv_unlock::dt::locate_ddrc_dir;
    use crate::webui::cmd_status;

    let (base, env) = make_temp_env("commit2_dt_uv_fcc");

    // 1. Hyphenated QCOM 6.12+ `pmic-glink` batt_num + `oplus,soccp_support` + `vbus_ov_thr_mv` array
    //    + `vooc_curr_table_type` + asymmetric UFCS(530)/PPS(510) OVER_HIGH + `<battery_type>` override
    clear_mock_dt_and_caches(&env);
    let bc = env.dt_root.join("soc/pmic-glink/qcom,battery_charger");
    write_fdt_u32_arr(&bc.join("oplus,batt_num"), &[2]);
    fs::write(bc.join("oplus,soccp_support"), b"").unwrap();

    let ufcs = env.dt_root.join("soc/oplus,ufcs_charge");
    write_fdt_u32_arr(&ufcs.join("oplus,ufcs_full_normal_sw_vbat"), &[4500]);
    write_fdt_u32_arr(
        &ufcs.join("ufcs_charge_third_strategy/oplus,temp_range"),
        &[0, 120, 440, 530],
    );
    // `<battery_type>` child override beats parent (mirrors `oplus_get_node_by_type`)
    write_fdt_u32_arr(
        &ufcs.join("silicon_p_dodge/oplus,ufcs_full_normal_sw_vbat"),
        &[4560],
    );
    let pps = env.dt_root.join("soc/oplus,pps_charge");
    write_fdt_u32_arr(
        &pps.join("pps_charge_third_strategy/oplus,temp_range"),
        &[0, 120, 440, 510],
    );
    let vooc = env.dt_root.join("soc/oplus,vooc");
    write_fdt_u32_arr(&vooc.join("oplus,vooc_curr_table_type"), &[2]);
    let wired = env.dt_root.join("soc/oplus,wired");
    write_fdt_u32_arr(&wired.join("oplus_spec,vbus_ov_thr_mv"), &[10500, 10500]);
    fs::write(env.batt_dir.join("battery_type"), "silicon_p_dodge\n").unwrap();

    let (series, spath) = probe_cell_series_from_dt(&env).expect("pmic-glink batt_num");
    assert_eq!(series, 2);
    assert!(spath.to_string_lossy().contains("pmic-glink"));

    let cal = probe_dt_chg_cal(&env);
    assert_eq!(
        cal.ufcs_sw_vbat,
        Some(4560),
        "battery_type child must beat parent 4500"
    );
    assert_eq!(cal.ufcs_over_high_temp, Some(530));
    assert_eq!(cal.pps_over_high_temp, Some(510));
    assert_eq!(
        cal.over_high_temp,
        Some(510),
        "overall OVER_HIGH must take conservative min"
    );
    assert_eq!(cal.vbus_ov_thr_mv, Some(10500));
    assert_eq!(cal.vooc_curr_table_type, Some(2));
    assert!(cal.soccp_support);

    let pol = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol.cell_series, CellSeries::S2);
    assert_eq!(pol.fv_default, CellMv(4560));
    assert_eq!(pol.over_high_temp, Temp01C(510));
    assert_eq!(pol.over_high_temp_for_proto(15), Temp01C(530));
    assert_eq!(pol.over_high_temp_for_proto(8), Temp01C(510));
    assert_eq!(pol.over_high_temp_for_proto(14), Temp01C(510));
    assert_eq!(pol.vbus_ov_thr_mv, 10500);
    assert_eq!(pol.cp_vbus_headroom_bounds(), (9280, 9350));
    assert_eq!(pol.vooc_curr_table_type, Some(2));
    assert!(pol.soccp_support);

    // Cache upgrade invalidation: legacy v2.5 cache lacking `vbus_ov=` auto-reprobes
    fs::write(
        env.dt_chg_fv_cache_file(),
        "ufcs_sw=4500 pps_sw=4500 pps_nh=4480 ufcs_ma=9100 pps_ma=5000 pps_cp_ma=13700 vooc_w=100 over_hi=530\n",
    )
    .unwrap();
    let pol_re = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_re.vbus_ov_thr_mv, 10500);
    assert_eq!(pol_re.over_high_temp, Temp01C(510));
    assert!(pol_re.soccp_support);

    let recon = run_recon(&env);
    assert!(recon.contains("dt_ufcs_over_high_temp=530\n"), "{}", recon);
    assert!(recon.contains("dt_pps_over_high_temp=510\n"), "{}", recon);
    assert!(recon.contains("dt_vbus_ov_thr_mv=10500\n"), "{}", recon);
    assert!(
        recon.contains("cp_vbus_headroom_mv=9280/9350\n"),
        "{}",
        recon
    );
    assert!(recon.contains("dt_vooc_curr_table_type=2\n"), "{}", recon);
    assert!(recon.contains("dt_soccp_support=1\n"), "{}", recon);

    // 13V rail still clamps CP headroom to (9780, 9850); depth-6 MTK gauge path works
    clear_mock_dt_and_caches(&env);
    let mtk_gauge = env.dt_root.join("soc/i2c@1100/sub/bus/cw2217@64");
    write_fdt_u32_arr(&mtk_gauge.join("oplus,batt_num"), &[1]);
    write_fdt_u32_arr(
        &env.dt_root.join("soc/oplus,wired/oplus_spec,vbus_ov_thr_mv"),
        &[13000, 13000, 13000],
    );
    let (mtk_series, _) = probe_cell_series_from_dt(&env).expect("depth-6 MTK batt_num");
    assert_eq!(mtk_series, 1);
    let pol_13v = DevicePolicy::resolve(&env, 0);
    assert_eq!(pol_13v.vbus_ov_thr_mv, 13000);
    assert_eq!(pol_13v.cp_vbus_headroom_bounds(), (9780, 9850));

    // 2. G5 parent `ddrc_strategy` fallback (RMX5200 mixed parent v2 + child v1 DTBO)
    let gauge = env.dt_root.join("soc/oplus,mms_gauge");
    fs::create_dir_all(gauge.join("ddrc_strategy")).unwrap();
    fs::create_dir_all(gauge.join("silicon_p_dodge/ddrc_strategy")).unwrap();
    let (fb_dir, fb_node, fb_top, _) =
        locate_ddrc_dir(&gauge, Some("silicon_other")).expect("parent fallback");
    assert!(fb_top);
    assert_eq!(fb_node, "silicon_other");
    assert_eq!(fb_dir, gauge.join("ddrc_strategy"));
    fs::remove_dir_all(gauge.join("ddrc_strategy")).unwrap();
    assert!(
        locate_ddrc_dir(&gauge, Some("silicon_other")).is_err(),
        "must still fail closed when neither child nor parent exists"
    );

    // 3. 39-col battery_log (no batt_rm / batt_fcc cols) falls back cleanly to sysfs battery_fcc/charge_full
    fs::write(
        &env.head_file,
        "vbat_mv,ibat_ma,ui_soc,batt_soc,batt_temp,shell_temp,wired_online,charge_type,wired_vbus_mv,batt_soh\n",
    )
    .unwrap();
    fs::write(
        &env.content_file,
        "4100,-500,80,80,280,275,1,15,8200,98\n",
    )
    .unwrap();
    let _ = fs::remove_file(env.fcc_cache_file());
    fs::write(env.batt_dir.join("battery_rm"), "4390\n").unwrap();
    fs::write(env.batt_dir.join("battery_fcc"), "4830\n").unwrap();
    let st_sysfs = cmd_status(&env);
    assert!(st_sysfs.contains("BATT_RM=4390\n"), "{}", st_sysfs);
    assert!(st_sysfs.contains("BATT_FCC=4830\n"), "{}", st_sysfs);
    assert!(st_sysfs.contains("BATT_REAL_FCC=4830\n"), "{}", st_sysfs);

    // When battery_fcc is absent, falls back to power_supply/battery/charge_full (uAh -> mAh)
    let _ = fs::remove_file(env.batt_dir.join("battery_fcc"));
    let _ = fs::remove_file(env.fcc_cache_file());
    fs::write(env.ps_batt_dir.join("charge_full"), "4790000\n").unwrap();
    let st_ps = cmd_status(&env);
    assert!(st_ps.contains("BATT_FCC=4790\n"), "{}", st_ps);

    let _ = fs::remove_dir_all(&base);
}
