// SPDX-License-Identifier: GPL-2.0-only
// Modular unit & integration test suite for cvchg (compiled only under `#[cfg(test)]`).

mod control;
mod device;
mod service;
mod uv_unlock;
mod webui;

use std::fs;
use std::path::PathBuf;

use crate::config::{conf_write_default, Config};
use crate::control::{
    CvInput, DynamicsObs, EffThresholds, FastProto, GaugeTracker, VoltageCvVoter, VoteSource,
};
use crate::sys::{SysEnv, SysEnvOverrides, VOT_NODES};
use crate::units::{BusMa, CellMa, CellMv, CellSeries};
#[derive(Clone, Copy, Default)]
struct PidStepContext {
    led_on: bool,
    cool_mode: bool,
    kernel_safety: Option<BusMa>,
}

#[derive(Clone, Copy, Debug)]
struct LegacyPidOut {
    adjust: i64,
    should_write: bool,
    target_current: i64,
    win_voter: VoteSource,
}

trait GaugeTestExt {
    fn update(&mut self, vbat_mv: i64, ibat_ma: i64, now_t: u64);
    fn resync_baseline(&mut self, vbat_mv: i64, ibat_ma: i64, now_t: u64);
}

impl GaugeTestExt for GaugeTracker {
    fn update(&mut self, vbat_mv: i64, ibat_ma: i64, now_t: u64) {
        self.update_sample(CellMv(vbat_mv), CellMa(ibat_ma), CellSeries::S2, true, now_t);
        self.has_ibus_sample = false;
    }
    fn resync_baseline(&mut self, vbat_mv: i64, ibat_ma: i64, now_t: u64) {
        self.resync_baseline_sample(CellMv(vbat_mv), CellMa(ibat_ma), CellSeries::S2, true, now_t);
        self.has_ibus_sample = false;
    }
}

trait PidTestExt {
    #[allow(clippy::too_many_arguments)]
    fn t_step_ctx_raw(
        &mut self,
        cfg: &Config,
        eff: &EffThresholds,
        gauge: &GaugeTracker,
        chgtype: i64,
        cell_series: u8,
        vbat_mv: i64,
        ibat_ibus_ma: i64,
        soc: i64,
        discharging: bool,
        v_high_ok: bool,
        cap_current: i64,
        ceiling: i64,
        now_ms: u64,
        dt_ms: i64,
        target_current: i64,
        last_written_ma: i64,
        ctx: PidStepContext,
    ) -> LegacyPidOut;
    #[allow(clippy::too_many_arguments)]
    fn t_step_ctx(
        &mut self,
        cfg: &Config,
        eff: &EffThresholds,
        gauge: &GaugeTracker,
        chgtype: i64,
        cell_series: u8,
        vbat_mv: i64,
        ibat_ibus_ma: i64,
        soc: i64,
        discharging: bool,
        v_high_ok: bool,
        cap_current: i64,
        ceiling: i64,
        now_ms: u64,
        dt_ms: i64,
        target_current: i64,
        last_written_ma: i64,
        ctx: PidStepContext,
    ) -> LegacyPidOut;
}

impl PidTestExt for VoltageCvVoter {
    #[allow(clippy::too_many_arguments)]
    fn t_step_ctx_raw(
        &mut self,
        cfg: &Config,
        eff: &EffThresholds,
        gauge: &GaugeTracker,
        chgtype: i64,
        cell_series: u8,
        vbat_mv: i64,
        ibat_ibus_ma: i64,
        soc: i64,
        discharging: bool,
        v_high_ok: bool,
        cap_current: i64,
        ceiling: i64,
        now_ms: u64,
        dt_ms: i64,
        target_current: i64,
        last_written_ma: i64,
        ctx: PidStepContext,
    ) -> LegacyPidOut {
        let series = CellSeries::from_u8(cell_series).unwrap_or(CellSeries::S2);
        let proto = FastProto::from_chgtype(chgtype).unwrap_or(FastProto::Ufcs);
        let out = self.step(&CvInput {
            cfg,
            eff,
            gauge,
            proto,
            has_ufcs_pr: false,
            pacer_step_ma: proto.fine_step_ma(),
            series,
            vbat: CellMv(vbat_mv),
            vbus_mv: if v_high_ok {
                (vbat_mv * 2 + 400).max(9000)
            } else {
                5000
            },
            vbus_warn_mv: 0,
            ibat_ibus: BusMa(ibat_ibus_ma),
            soc,
            discharging,
            v_high_ok,
            led_on: ctx.led_on,
            cap: BusMa(cap_current),
            tfg_protect: None,
            thermal_ceil: BusMa(ceiling),
            kernel_safety: ctx.kernel_safety,
            now_ms,
            dt_ms,
            target: BusMa(target_current),
            last_written: BusMa(last_written_ma),
            cool_mode: ctx.cool_mode,
        });
        LegacyPidOut {
            adjust: out.adjust,
            should_write: out.should_write,
            target_current: out.target_current.0,
            win_voter: out.win_voter,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn t_step_ctx(
        &mut self,
        cfg: &Config,
        eff: &EffThresholds,
        gauge: &GaugeTracker,
        chgtype: i64,
        cell_series: u8,
        vbat_mv: i64,
        ibat_ibus_ma: i64,
        soc: i64,
        discharging: bool,
        v_high_ok: bool,
        cap_current: i64,
        ceiling: i64,
        now_ms: u64,
        dt_ms: i64,
        target_current: i64,
        last_written_ma: i64,
        ctx: PidStepContext,
    ) -> LegacyPidOut {
        let series = CellSeries::from_u8(cell_series).unwrap_or(CellSeries::S2);
        self.observe_dynamics(DynamicsObs {
            eff,
            gauge,
            series,
            vbat: CellMv(vbat_mv),
            v_high_ok,
            discharging,
            led_on: ctx.led_on,
            now_ms,
        });
        self.t_step_ctx_raw(
            cfg,
            eff,
            gauge,
            chgtype,
            cell_series,
            vbat_mv,
            ibat_ibus_ma,
            soc,
            discharging,
            v_high_ok,
            cap_current,
            ceiling,
            now_ms,
            dt_ms,
            target_current,
            last_written_ma,
            ctx,
        )
    }
}

fn write_fdt_u32_arr(path: &std::path::Path, vals: &[u32]) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    let mut bytes = Vec::with_capacity(vals.len() * 4);
    for &v in vals {
        bytes.extend_from_slice(&v.to_be_bytes());
    }
    fs::write(path, bytes).unwrap();
}

#[derive(Clone, Copy)]
struct MockHwSpec {
    model: &'static str,
    soc: &'static str,
    series: u32,
    ufcs_sw_vbat: u32,
    pps_sw_vbat: u32,
    pps_nh_vbat: Option<u32>,
    ufcs_cap_ma: u32,
    pps_cap_ma: u32,
    vooc_max_w: u32,
    over_high_temp: u32,
}

fn clear_mock_dt_and_caches(env: &SysEnv) {
    let _ = fs::remove_dir_all(&env.dt_root);
    fs::create_dir_all(&env.dt_root).unwrap();
    for f in [
        env.batt_num_cache_file(),
        env.dt_chg_fv_cache_file(),
        env.soc_vendor_cache_file(),
        env.voocphy_support_cache_file(),
        env.ufcs_pr_cache_file(),
    ] {
        let _ = fs::remove_file(f);
    }
    if let Some(common_dir) = env.adp_file.parent() {
        let _ = fs::remove_file(common_dir.join("device_power"));
    }
    if env.vot_dir.join("UFCS_CURR").is_dir() {
        let _ = fs::write(
            env.vot_dir.join("UFCS_CURR/status"),
            "UFCS_CURR: ADAPTER_IMAX_VOTER: en=1, v=9100\nUFCS_CURR: effective=9100\n",
        );
    }
    if env.vot_dir.join("PPS_CURR").is_dir() {
        let _ = fs::write(
            env.vot_dir.join("PPS_CURR/status"),
            "PPS_CURR: effective=0\n",
        );
    }
}

fn configure_mock_hw(env: &SysEnv, spec: MockHwSpec) {
    clear_mock_dt_and_caches(env);
    fs::write(env.device_model_cache_file(), format!("{}\n", spec.model)).unwrap();
    fs::write(env.soc_vendor_cache_file(), format!("{}\n", spec.soc)).unwrap();
    write_fdt_u32_arr(
        &env.dt_root
            .join("soc/qcom,pmic_glink/qcom,battery_charger/oplus,batt_num"),
        &[spec.series],
    );
    write_fdt_u32_arr(
        &env.dt_root
            .join("soc/oplus,ufcs_charge/oplus,ufcs_full_normal_sw_vbat"),
        &[spec.ufcs_sw_vbat],
    );
    write_fdt_u32_arr(
        &env.dt_root.join("soc/oplus,ufcs_charge/oplus,curr_max_ma"),
        &[spec.ufcs_cap_ma],
    );
    write_fdt_u32_arr(
        &env.dt_root
            .join("soc/oplus,ufcs_charge/ufcs_charge_third_strategy/oplus,temp_range"),
        &[0, 50, 120, 160, 210, 350, 440, spec.over_high_temp],
    );
    write_fdt_u32_arr(
        &env.dt_root
            .join("soc/oplus,pps_charge/oplus,pps_full_normal_sw_vbat_third"),
        &[spec.pps_sw_vbat],
    );
    write_fdt_u32_arr(
        &env.dt_root.join("soc/oplus,pps_charge/oplus,curr_max_ma"),
        &[spec.pps_cap_ma],
    );
    if let Some(nh) = spec.pps_nh_vbat {
        write_fdt_u32_arr(
            &env.dt_root.join(
                "soc/oplus,pps_charge/pps_charge_third_strategy/strategy_soc_range_min/strategy_temp_normal_high",
            ),
            &[11000, nh - 20, 5000, 0, 0, 11000, nh, 1000, 1, 0],
        );
    }
    write_fdt_u32_arr(
        &env.dt_root.join("soc/oplus,vooc/oplus,vooc_power_max_w"),
        &[spec.vooc_max_w],
    );
    if let Some(common_dir) = env.adp_file.parent() {
        fs::write(
            common_dir.join("device_power"),
            format!("{}\n", spec.vooc_max_w * 1000),
        )
        .unwrap();
    }
    if env.vot_dir.join("UFCS_CURR").is_dir() {
        fs::write(
            env.vot_dir.join("UFCS_CURR/status"),
            format!(
                "UFCS_CURR: MAX_VOTER: en=1, v={}\nUFCS_CURR: ADAPTER_IMAX_VOTER: en=1, v=9100\nUFCS_CURR: effective={}\n",
                spec.ufcs_cap_ma,
                spec.ufcs_cap_ma.min(9100)
            ),
        )
        .unwrap();
    }
    if env.vot_dir.join("PPS_CURR").is_dir() {
        fs::write(
            env.vot_dir.join("PPS_CURR/status"),
            format!(
                "PPS_CURR: MAX_VOTER: en=1, v={}\nPPS_CURR: effective={}\n",
                spec.pps_cap_ma, spec.pps_cap_ma
            ),
        )
        .unwrap();
    }
}

const OP13_HW: MockHwSpec = MockHwSpec {
    model: "PJZ110",
    soc: "qcom",
    series: 2,
    ufcs_sw_vbat: 4600,
    pps_sw_vbat: 4500,
    pps_nh_vbat: None,
    ufcs_cap_ma: 9100,
    pps_cap_ma: 5000,
    vooc_max_w: 100,
    over_high_temp: 510,
};

const PJD110_HW: MockHwSpec = MockHwSpec {
    model: "PJD110",
    soc: "qcom",
    series: 2,
    ufcs_sw_vbat: 4470,
    pps_sw_vbat: 4470,
    pps_nh_vbat: Some(4470),
    ufcs_cap_ma: 3000,
    pps_cap_ma: 3000,
    vooc_max_w: 100,
    over_high_temp: 510,
};

const PLG110_HW: MockHwSpec = MockHwSpec {
    model: "PLG110",
    soc: "mt6993",
    series: 1,
    ufcs_sw_vbat: 4550,
    pps_sw_vbat: 4500,
    pps_nh_vbat: Some(4480),
    ufcs_cap_ma: 7300,
    pps_cap_ma: 5000,
    vooc_max_w: 80,
    over_high_temp: 500,
};

const PMB110_HW: MockHwSpec = MockHwSpec {
    model: "PMB110",
    soc: "mt6993",
    series: 2,
    ufcs_sw_vbat: 4570,
    pps_sw_vbat: 4570,
    pps_nh_vbat: Some(4570),
    ufcs_cap_ma: 10950,
    pps_cap_ma: 5000,
    vooc_max_w: 120,
    over_high_temp: 500,
};

const PKG110_HW: MockHwSpec = MockHwSpec {
    model: "PKG110",
    soc: "qcom",
    series: 1,
    ufcs_sw_vbat: 4550,
    pps_sw_vbat: 4500,
    pps_nh_vbat: None,
    ufcs_cap_ma: 3000,
    pps_cap_ma: 5000,
    vooc_max_w: 80,
    over_high_temp: 510,
};

const PKX110_HW: MockHwSpec = MockHwSpec {
    model: "PKX110",
    soc: "qcom",
    series: 1,
    ufcs_sw_vbat: 4550,
    pps_sw_vbat: 4500,
    pps_nh_vbat: None,
    ufcs_cap_ma: 7300,
    pps_cap_ma: 5000,
    vooc_max_w: 80,
    over_high_temp: 510,
};

const PKB110_HW: MockHwSpec = MockHwSpec {
    model: "PKB110",
    soc: "mt6991",
    series: 1,
    ufcs_sw_vbat: 4500,
    pps_sw_vbat: 4500,
    pps_nh_vbat: None,
    ufcs_cap_ma: 4000,
    pps_cap_ma: 5000,
    vooc_max_w: 80,
    over_high_temp: 510,
};

fn make_temp_env(name: &str) -> (PathBuf, SysEnv) {
    let base = std::env::temp_dir().join(format!(
        "cvchg_op13_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    let mod_dir = base.join("mod");
    let log_dir = mod_dir.join("logs");
    let vot_dir = base.join("vot");
    let batt_dir = base.join("batt");
    let common_dir = base.join("common");
    let param_dir = base.join("params");
    let thermal_dir = base.join("thermal");
    let export_dir = base.join("export");
    let ps_batt_dir = base.join("ps_batt");
    let dt_root = base.join("dt");
    let osrelease_file = base.join("osrelease");
    fs::create_dir_all(&log_dir).unwrap();
    fs::create_dir_all(&batt_dir).unwrap();
    fs::create_dir_all(&common_dir).unwrap();
    fs::create_dir_all(&param_dir).unwrap();
    fs::create_dir_all(thermal_dir.join("thermal_zone42")).unwrap();
    fs::create_dir_all(&export_dir).unwrap();
    fs::create_dir_all(&ps_batt_dir).unwrap();
    fs::create_dir_all(&dt_root).unwrap();
    fs::write(ps_batt_dir.join("voltage_max_design"), "9000000\n").unwrap();
    fs::write(
        &osrelease_file,
        "6.6.118-android15-8-gb1422e39c313-abogki552867473-4k\n",
    )
    .unwrap();
    fs::write(log_dir.join(".device_model"), "PJZ110\n").unwrap();

    for &v in VOT_NODES
        .iter()
        .chain(["PLC_FORCE_BUCK", "WIRED_CHARGING_DISABLE"].iter())
    {
        let vd = vot_dir.join(v);
        fs::create_dir_all(&vd).unwrap();
        fs::write(vd.join("force_active"), "0\n").unwrap();
        fs::write(vd.join("force_val"), "0\n").unwrap();
        fs::write(vd.join("status"), format!("{}: effective=0\n", v)).unwrap();
    }
    fs::write(
        vot_dir.join("UFCS_CURR/status"),
        "UFCS_CURR: ADAPTER_IMAX_VOTER: en=1, v=9100\nUFCS_CURR: effective=9100\n",
    )
    .unwrap();
    fs::write(batt_dir.join("mmi_charging_enable"), "1\n").unwrap();
    fs::write(
        batt_dir.join("battery_log_head"),
        ",batt_temp,shell_temp,vbat_mv,vbat_min_mv,ibat_ma,batt_soc,ui_soc,wired_online,charge_type,notify_code,wired_ibus_ma,wired_vbus_mv,smooth_soc,led_on,fv_mv,fcc_ma,wired_icl_ma,mmi_chg,batt_soh,batt_rm,batt_fcc\n",
    )
    .unwrap();
    fs::write(
        batt_dir.join("battery_log_content"),
        ",385,372,4420,4418,-6800,62,64,1,15,0,3400,10800,64,1,4560,6000,3000,1,98,3800,5900\n",
    )
    .unwrap();
    fs::write(common_dir.join("adapter_power"), "100000\n").unwrap();
    fs::write(common_dir.join("cpa_power"), "100000\n").unwrap();
    fs::write(common_dir.join("plc"), "status=2\n").unwrap();
    fs::write(common_dir.join("usb_online"), "1\n").unwrap();
    fs::write(thermal_dir.join("thermal_zone42/type"), "shell_back\n").unwrap();
    fs::write(thermal_dir.join("thermal_zone42/emul_temp"), "0\n").unwrap();
    fs::write(thermal_dir.join("thermal_zone42/temp"), "37200\n").unwrap();
    fs::write(base.join("modules"), "cvchg 45056 0 - Live 0x0\n").unwrap();
    fs::write(param_dir.join("full_hook"), "N\n").unwrap();
    fs::write(param_dir.join("ladder_hook"), "N\n").unwrap();
    fs::write(param_dir.join("warm_hook"), "0\n").unwrap();
    fs::write(param_dir.join("pdo_hook"), "N\n").unwrap();
    fs::write(param_dir.join("puc_stat"), "10 2 1 0 1 888 0 0\n").unwrap();
    fs::write(param_dir.join("full_stat"), "50 3 1\n").unwrap();
    fs::write(param_dir.join("warm_stat"), "1 1 1 440 1 0 0 0 20 2 0\n").unwrap();
    fs::write(param_dir.join("pdo_stat"), "1 456 24 0 10880 1 0 0 0\n").unwrap();
    fs::write(
        mod_dir.join("module.prop"),
        "id=cvchg\nversion=v2.1.0\nversionCode=110\n",
    )
    .unwrap();

    let env = SysEnv {
        conf_path: mod_dir.join("cvchg.conf"),
        mod_dir,
        log_dir,
        vot_dir,
        batt_dir: batt_dir.clone(),
        adp_file: common_dir.join("adapter_power"),
        cpa_file: common_dir.join("cpa_power"),
        mmi_file: batt_dir.join("mmi_charging_enable"),
        head_file: batt_dir.join("battery_log_head"),
        content_file: batt_dir.join("battery_log_content"),
        cvchg_param_dir: param_dir,
        usb_online_file: common_dir.join("usb_online"),
        plc_file: common_dir.join("plc"),
        thermal_root: thermal_dir,
        proc_modules: base.join("modules"),
        export_dir,
        ps_batt_dir,
        oplus_mms_gauge_dir: base.join("oplus_mms_gauge"),
        dt_root,
        osrelease_file,
        policy_xml: base.join("policy.xml"),
        modules_root: base.join("modules_root"),
        dry_run: false,
        env_overrides: SysEnvOverrides::all(),
    };
    configure_mock_hw(&env, OP13_HW);
    assert!(conf_write_default(&env, false));
    (base, env)
}

