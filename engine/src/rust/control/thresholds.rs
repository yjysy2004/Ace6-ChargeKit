// SPDX-License-Identifier: GPL-2.0-only
// Effective voltage/temp thresholds, warm_stat 15-col parser, KernelSafetyVote parser,
// relative Timer Reset / full-charge termination trackers & ladder_hook gating.

use std::collections::VecDeque;

use crate::config::Config;
use crate::control::proto::FastProto;
use crate::device::DevicePolicy;
use crate::sys::{
    parse_i64_strict, parse_votable_status_line, BatteryLog, VotableStatusLine,
};
use crate::units::{BusMa, CellMa, CellMv, CellSeries, Temp01C};

/// Reference OP13 baseline third-party PPS DT last level is 4500mV; without ladder_hook clamp safely to 4480mV.
#[cfg(test)]
pub(crate) const PPS_SAFE_CLAMP_NO_LADDER_MV: i64 = 4480;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EffThresholds {
    pub(crate) setpoint: i64,
    pub(crate) warn: i64,
    pub(crate) stop: i64,
    pub(crate) volt_max: i64,
    pub(crate) hard_red: i64,
    pub(crate) ladder_mv: i64,
}

impl EffThresholds {
    pub(crate) const fn setpoint_mv(&self) -> CellMv {
        CellMv(self.setpoint)
    }

    /// Apply a session-scoped protective voltage backoff (e.g. 20mV after a 1st FAILSAFE recovery)
    /// while preserving strict monotonic threshold ordering (`warn < stop < setpoint <= volt_max < hard_red`).
    pub(crate) const fn with_backoff(self, backoff_mv: i64) -> Self {
        if backoff_mv <= 0 {
            return self;
        }
        let sp = if self.setpoint - backoff_mv < 4300 {
            4300
        } else {
            self.setpoint - backoff_mv
        };
        let delta = self.setpoint - sp;
        let warn = if self.warn - delta < 4200 { 4200 } else { self.warn - delta };
        let stop_raw = self.stop - delta;
        let stop = if stop_raw <= warn { warn + 1 } else { stop_raw };
        let vmax = if self.volt_max - delta < sp { sp } else { self.volt_max - delta };
        let hred_raw = self.hard_red - delta;
        let hred = if hred_raw <= vmax { vmax + 1 } else { hred_raw };
        Self {
            setpoint: sp,
            warn,
            stop,
            volt_max: vmax,
            hard_red: hred,
            ladder_mv: self.ladder_mv,
        }
    }
}

pub(crate) fn compute_eff_thresholds_full(
    cfg: &Config,
    chgtype: i64,
    ladder_available: bool,
    pps_no_ladder_clamp_mv: i64,
) -> EffThresholds {
    let (sp, warn, stop, vmax, hred) = if chgtype == 8 {
        let mut sp = cfg.pps_setpoint.min(cfg.setpoint);
        if !ladder_available && sp > pps_no_ladder_clamp_mv {
            sp = pps_no_ladder_clamp_mv;
        }
        let warn = (sp - 55).min(cfg.warn_zone).max(4200);
        let stop = (sp - 20).min(cfg.stop_zone).max(warn + 1);
        let vmax = (sp + 5).min(cfg.volt_max);
        let hred = (sp + 10).min(cfg.hard_red);
        (sp, warn, stop, vmax, hred)
    } else {
        (
            cfg.setpoint,
            cfg.warn_zone,
            cfg.stop_zone,
            cfg.volt_max,
            cfg.hard_red,
        )
    };

    let mut ladder_mv = sp + cfg.ladder_mv_margin;
    let fs_guard = cfg.failsafe - 5;
    if ladder_mv > fs_guard {
        ladder_mv = if fs_guard >= sp { fs_guard } else { sp };
    }
    ladder_mv = ladder_mv.clamp(4400, 4590);

    EffThresholds {
        setpoint: sp,
        warn,
        stop,
        volt_max: vmax,
        hard_red: hred,
        ladder_mv,
    }
}

#[cfg(test)]
pub(crate) fn compute_eff_thresholds_with_ladder(
    cfg: &Config,
    chgtype: i64,
    ladder_available: bool,
) -> EffThresholds {
    compute_eff_thresholds_full(cfg, chgtype, ladder_available, PPS_SAFE_CLAMP_NO_LADDER_MV)
}

#[cfg(test)]
pub(crate) fn compute_eff_thresholds(cfg: &Config, chgtype: i64) -> EffThresholds {
    compute_eff_thresholds_with_ladder(cfg, chgtype, true)
}

/// Kernel `ladder_hook` operating mode (`0`=off, `1`=last-row only, `2`=full-table for UFCS PR).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LadderMode {
    #[default]
    Off,
    LastRow,
    AllRows,
}

impl LadderMode {
    pub(crate) const fn as_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::LastRow => 1,
            Self::AllRows => 2,
        }
    }

    pub(crate) const fn as_param(self) -> &'static str {
        match self {
            Self::Off => "0",
            Self::LastRow => "1",
            Self::AllRows => "2",
        }
    }

    pub(crate) const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub(crate) fn from_kernel_str(raw: &str) -> Self {
        match raw.trim() {
            "2" => Self::AllRows,
            "1" | "Y" | "y" => Self::LastRow,
            _ => Self::Off,
        }
    }
}

/// Minimum cell temperature (0.1°C) for UFCS PR full-table `ladder_hook=2` un-stepping.
/// Below 20.0°C (15–20°C cold zone), fall back to `LastRow` so OEM cold-cell intermediate
/// voltage limits remain protective; >= 20.0°C (including 21–25°C fan-cooled sessions) unlocks
/// full-table `vbat_target_by_ibus` clamping.
pub(crate) const UFCS_PR_FULL_TABLE_MIN_TEMP_01C: i64 = 200;

/// Returns true when the active protocol's effective setpoint exceeds the device's stock
/// no-ladder safe clamp (eliminates the legacy `>= 4500mV` hardcode that blocked 12 low-FV SKUs).
/// SVOOC(14) bypasses `puc_strategy` (`ladder_hook`) because un-stepping is handled directly via `svooc_ibus_ma`.
pub(crate) const fn need_ladder_hook(eff_setpoint: CellMv, policy: &DevicePolicy, chgtype: i64) -> bool {
    if matches!(FastProto::from_chgtype(chgtype), Some(FastProto::Svooc)) {
        return false;
    }
    eff_setpoint.0 > policy.no_ladder_clamp_for_proto(chgtype).0
}

/// Protocol- & architecture-aware `ladder_hook` mode selector.
/// - PPS(8): never uses `AllRows` (always at most `LastRow`).
/// - UFCS(15) on legacy / ADSP-UFCS devices (`!has_ufcs_pr`): identical to `need_ladder_hook` (`LastRow`).
/// - UFCS(15) on OPLUS UFCS Power-Ready devices (`has_ufcs_pr`): enables `AllRows (2)` whenever
///   `eff_setpoint > 4000` and `batt_temp >= 20.0°C` so `ufcs_pr_run` does not clamp `vbat` via
///   intermediate curve rows (`vbat_target_by_ibus`), falling back to `LastRow` in cold 15–20°C.
pub(crate) const fn desired_ladder_mode(
    eff_setpoint: CellMv,
    policy: &DevicePolicy,
    chgtype: i64,
    has_ufcs_pr: bool,
    batt_temp_01c: i64,
) -> LadderMode {
    match FastProto::from_chgtype(chgtype) {
        Some(FastProto::Ufcs) if has_ufcs_pr => {
            if eff_setpoint.0 > 4000 && batt_temp_01c >= UFCS_PR_FULL_TABLE_MIN_TEMP_01C {
                LadderMode::AllRows
            } else if need_ladder_hook(eff_setpoint, policy, chgtype) {
                LadderMode::LastRow
            } else {
                LadderMode::Off
            }
        }
        Some(FastProto::Ufcs | FastProto::Pps) => {
            if need_ladder_hook(eff_setpoint, policy, chgtype) {
                LadderMode::LastRow
            } else {
                LadderMode::Off
            }
        }
        _ => LadderMode::Off,
    }
}

/// Convert cell-side charging current (`ibat_ma`, or its single-frame delta) into the
/// 11V bus-current (IBUS) scale used by `UFCS_CURR` / `PPS_CURR` votables.
pub(crate) const fn ibat_to_ibus_ma(ibat_ma: i64, cell_series: u8, v_high_ok: bool) -> i64 {
    let series = match CellSeries::from_u8(cell_series) {
        Some(s) => s,
        None => CellSeries::S2,
    };
    series.cell_to_bus(CellMa(ibat_ma), v_high_ok).0
}

/// Parsed kernel `/sys/module/cvchg/parameters/warm_stat` (15-col extended or legacy 11-col).
/// Format: `u_ok u_cap u_act u_orig p_ok p_cap p_act p_orig calls patched skipped [u_tgt u_hi p_tgt p_hi]`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WarmStat {
    pub(crate) u_ok: bool,
    pub(crate) u_cap: bool,
    pub(crate) u_act: bool,
    pub(crate) u_orig: Temp01C,
    pub(crate) p_ok: bool,
    pub(crate) p_cap: bool,
    pub(crate) p_act: bool,
    pub(crate) p_orig: Temp01C,
    pub(crate) calls: i64,
    pub(crate) patched: i64,
    pub(crate) skipped: i64,
    pub(crate) u_tgt: Temp01C,
    pub(crate) u_hi: Temp01C,
    pub(crate) p_tgt: Temp01C,
    pub(crate) p_hi: Temp01C,
}

impl WarmStat {
    /// Return kernel-authoritative captured `warm_hook` target temperature if present in 15-col `warm_stat`.
    /// Returns `None` on legacy 11-col `warm_stat` (where `u_tgt`/`p_tgt` are 0) or before capture.
    pub(crate) fn captured_target_temp(&self, chgtype: Option<i64>) -> Option<Temp01C> {
        let valid_t = |cap: bool, t: Temp01C| -> Option<Temp01C> {
            if cap && (400..=550).contains(&t.0) {
                Some(t)
            } else {
                None
            }
        };
        let u = valid_t(self.u_cap, self.u_tgt);
        let p = valid_t(self.p_cap, self.p_tgt);
        match chgtype {
            Some(15) => u.or(p),
            Some(8) => p.or(u),
            _ => match (u, p) {
                (Some(a), Some(b)) => Some(Temp01C(a.0.min(b.0))),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
        }
    }

    /// Return kernel-authoritative captured stock OVER_HIGH temperature if present in 15-col `warm_stat`.
    /// Returns `None` on legacy 11-col `warm_stat` (where `u_hi`/`p_hi` are 0) or before capture.
    pub(crate) fn captured_over_high_temp(&self, chgtype: Option<i64>) -> Option<Temp01C> {
        let valid_hi = |cap: bool, t: Temp01C| -> Option<Temp01C> {
            if cap && (450..=580).contains(&t.0) {
                Some(t)
            } else {
                None
            }
        };
        let u = valid_hi(self.u_cap, self.u_hi);
        let p = valid_hi(self.p_cap, self.p_hi);
        match chgtype {
            Some(15) => u.or(p),
            Some(8) => p.or(u),
            _ => match (u, p) {
                (Some(a), Some(b)) => Some(Temp01C(a.0.min(b.0))),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
        }
    }
}

pub(crate) fn parse_warm_stat(raw: &str) -> Option<WarmStat> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 11 {
        return None;
    }
    let num = |i: usize| -> Option<i64> { parse_i64_strict(parts.get(i).copied()?) };
    let (u_tgt, u_hi, p_tgt, p_hi) = if parts.len() >= 15 {
        (num(11)?, num(12)?, num(13)?, num(14)?)
    } else {
        (0, 0, 0, 0)
    };
    Some(WarmStat {
        u_ok: num(0)? != 0,
        u_cap: num(1)? != 0,
        u_act: num(2)? != 0,
        u_orig: Temp01C(num(3)?),
        p_ok: num(4)? != 0,
        p_cap: num(5)? != 0,
        p_act: num(6)? != 0,
        p_orig: Temp01C(num(7)?),
        calls: num(8)?,
        patched: num(9)?,
        skipped: num(10)?,
        u_tgt: Temp01C(u_tgt),
        u_hi: Temp01C(u_hi),
        p_tgt: Temp01C(p_tgt),
        p_hi: Temp01C(p_hi),
    })
}

/// Parsed kernel `/sys/module/cvchg/parameters/svooc_stat` (18-col ABI=7, or legacy 19/16/13-col).
/// ABI=7 format: `curr_ok full_ok warm_ok ap_seen req_lvl cp_fault curr_patched full_blocked warm_cap warm_act warm_orig warm_tgt warm_hi pcc_bypass vphy_warm_act txbuff_ok init_orig init_sent`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SvoocStat {
    pub(crate) curr_ok: bool,
    pub(crate) full_ok: bool,
    pub(crate) warm_ok: bool,
    pub(crate) ap_seen: i64,
    pub(crate) req_lvl: i64,
    pub(crate) cp_fault: i64,
    pub(crate) curr_patched: i64,
    pub(crate) full_blocked: i64,
    pub(crate) warm_cap: bool,
    pub(crate) warm_act: bool,
    pub(crate) warm_orig: Temp01C,
    pub(crate) warm_tgt: Temp01C,
    pub(crate) warm_hi: Temp01C,
    /// True when kernel suppressed `pcc_support` on a PCC-enabled SKU.
    pub(crate) pcc_bypass: bool,
    /// True when `oplus_voocphy` side 44.0°C WARM slot (`WARM_SLOT_VPHY`) is also active.
    pub(crate) vphy_warm_act: bool,
    /// True when `oplus_voocphy_set_txbuff` first-handshake unlock probe is registered.
    pub(crate) txbuff_ok: bool,
    /// Original 7-bit `ASK_CURRENT_LEVEL` current level seen at initial handshake (0 if none).
    pub(crate) init_orig: i64,
    /// True when `svooc_txbuff_pre` raised the first `ASK_CURRENT_LEVEL` ceiling this session.
    pub(crate) init_sent: bool,
}

impl SvoocStat {
    /// Minimum required kernel hooks for safe AP-VOOCPHY SVOOC takeover.
    pub(crate) const fn hooks_ready(&self) -> bool {
        self.curr_ok && self.full_ok
    }

    /// Slave-CP / IBUS fault hardware clamp (30 -> 3000 mA IBUS), if latched by kernel.
    pub(crate) const fn cp_fault_cap_ma(&self) -> Option<BusMa> {
        if self.cp_fault > 0 {
            Some(BusMa(self.cp_fault * 100))
        } else {
            None
        }
    }

    /// Kernel-authoritative SVOOC WARM target temperature (typically 495 = 49.5°C below 50.0°C vooc_high_temp).
    pub(crate) const fn captured_warm_target(&self) -> Option<Temp01C> {
        if self.warm_cap && self.warm_tgt.0 >= 400 && self.warm_tgt.0 <= 550 {
            Some(self.warm_tgt)
        } else {
            None
        }
    }

    /// Kernel-authoritative SVOOC `vooc_high_temp` ceiling (typically 500 = 50.0°C).
    pub(crate) const fn captured_warm_hi(&self) -> Option<Temp01C> {
        if self.warm_cap && self.warm_hi.0 >= 450 && self.warm_hi.0 <= 580 {
            Some(self.warm_hi)
        } else {
            None
        }
    }
}

pub(crate) fn parse_svooc_stat(raw: &str) -> Option<SvoocStat> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 13 {
        return None;
    }
    let num = |i: usize| -> Option<i64> { parse_i64_strict(parts.get(i).copied()?) };
    // ABI=7 uses 18 cols (dropped unused ap_fast); remain tolerant of legacy 19/16/13-col layouts.
    let (pcc_bypass, vphy_warm_act, txbuff_ok, init_orig, init_sent) = if parts.len() >= 19 {
        (
            num(14)? != 0,
            num(15)? != 0,
            num(16)? != 0,
            num(17)?,
            num(18)? != 0,
        )
    } else if parts.len() == 18 {
        (
            num(13)? != 0,
            num(14)? != 0,
            num(15)? != 0,
            num(16)?,
            num(17)? != 0,
        )
    } else if parts.len() >= 16 {
        (num(14)? != 0, num(15)? != 0, false, 0, false)
    } else {
        (false, false, false, 0, false)
    };
    Some(SvoocStat {
        curr_ok: num(0)? != 0,
        full_ok: num(1)? != 0,
        warm_ok: num(2)? != 0,
        ap_seen: num(3)?,
        req_lvl: num(4)?,
        cp_fault: num(5)?,
        curr_patched: num(6)?,
        full_blocked: num(7)?,
        warm_cap: num(8)? != 0,
        warm_act: num(9)? != 0,
        warm_orig: Temp01C(num(10)?),
        warm_tgt: Temp01C(num(11)?),
        warm_hi: Temp01C(num(12)?),
        pcc_bypass,
        vphy_warm_act,
        txbuff_ok,
        init_orig,
        init_sent,
    })
}

/// Read-only battery protection-board fuel-gauge die temperature (`T_FG`) reported by `cvchg.ko`.
/// Format: `ok temp01 seq` (`temp01` in 0.1°C, e.g. `750` = 75.0°C; OEM `TFG_VOTER` hard-cuts at 80.0°C).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TfgStat {
    pub(crate) ok: bool,
    pub(crate) temp_01c: Temp01C,
    pub(crate) seq: u32,
}

pub(crate) fn parse_tfg_stat(raw: &str) -> Option<TfgStat> {
    let mut it = raw.split_whitespace();
    let ok = parse_i64_strict(it.next()?)? != 0;
    let temp = parse_i64_strict(it.next()?)?;
    let seq = parse_i64_strict(it.next()?)?;
    if !(-400..=1500).contains(&temp) || seq < 0 {
        return None;
    }
    Some(TfgStat {
        ok,
        temp_01c: Temp01C(temp),
        seq: seq as u32,
    })
}

/// Parsed kernel `/sys/module/cvchg/parameters/pps_unlock_stat` (8-col ABI>=10).
/// Format: `scan_ok captured active orig_ma cur_ma target_ma canary patched`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PpsUnlockStat {
    pub(crate) scan_ok: bool,
    pub(crate) captured: bool,
    pub(crate) active: bool,
    pub(crate) orig_ma: i64,
    pub(crate) cur_ma: i64,
    pub(crate) target_ma: i64,
    pub(crate) canary: bool,
    pub(crate) patched: i64,
}

impl PpsUnlockStat {
    /// True when kernel OCP alignment is verified active (or stock threshold already >= target),
    /// live `cur_ma` meets the target, and runtime canary has not tripped. Fail-closed otherwise.
    pub(crate) const fn is_ready_for_target(&self, want_target_ma: i64) -> bool {
        want_target_ma > 0
            && self.scan_ok
            && self.captured
            && !self.canary
            && self.cur_ma >= want_target_ma
            && (self.active || self.orig_ma >= want_target_ma)
    }
}

/// Single source of truth for whether runtime 55W PPS unlock is verified active for this tick/status.
/// Fail-closed whenever `PPS_ENABLE=0`, `PPS_55W_UNLOCK=0`, SKU is not unlockable, `cvchg.ko` is absent,
/// or kernel `pps_unlock_stat` has not verified active OCP alignment without canary trip.
pub(crate) fn pps_55w_unlock_active(
    chgtype: i64,
    cfg: &Config,
    policy: &DevicePolicy,
    cvchg_loaded: bool,
    stat: Option<PpsUnlockStat>,
) -> bool {
    chgtype == FastProto::Pps.chgtype()
        && cfg.pps_enable == 1
        && cfg.pps_55w_unlock == 1
        && policy.pps_55w_unlockable
        && cvchg_loaded
        && stat.is_some_and(|st| st.is_ready_for_target(policy.pps_ibat_over_target_ma()))
}

pub(crate) fn parse_pps_unlock_stat(raw: &str) -> Option<PpsUnlockStat> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 8 {
        return None;
    }
    let num = |i: usize| -> Option<i64> { parse_i64_strict(parts.get(i).copied()?) };
    Some(PpsUnlockStat {
        scan_ok: num(0)? != 0,
        captured: num(1)? != 0,
        active: num(2)? != 0,
        orig_ma: num(3)?,
        cur_ma: num(4)?,
        target_ma: num(5)?,
        canary: num(6)? != 0,
        patched: num(7)?,
    })
}

/// Unified high-temperature handover & hook ceiling bounds (single source of truth across
/// `control/`, `service.rs`, and `webui.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TempBounds {
    pub(crate) engage_max: Temp01C,
    pub(crate) engage_resume: Temp01C,
    pub(crate) full_hook_max: Temp01C,
}

pub(crate) fn effective_temp_bounds_with_svooc(
    cfg: &Config,
    policy: &DevicePolicy,
    warm_stat: Option<&WarmStat>,
    svooc_stat: Option<&SvoocStat>,
    chgtype: Option<i64>,
) -> TempBounds {
    let is_svooc = chgtype.and_then(FastProto::from_chgtype) == Some(FastProto::Svooc)
        || (chgtype.is_none() && svooc_stat.is_some_and(|s| s.warm_act));
    let warm_or_policy = if is_svooc {
        svooc_stat
            .and_then(SvoocStat::captured_warm_target)
            .unwrap_or_else(|| policy.default_engage_max_temp_01c())
    } else {
        warm_stat
            .and_then(|w| w.captured_target_temp(chgtype))
            .unwrap_or_else(|| policy.default_engage_max_temp_01c())
    };
    let engage_max = cfg
        .engage_max_temp
        .min(warm_or_policy.0)
        .clamp(350, crate::device::MAX_SAFE_TEMP_01C);
    let full_hook_max = cfg.full_hook_max_temp.min(engage_max).max(300);
    let engage_resume = cfg.engage_resume_temp.min(engage_max - 10).max(300);
    TempBounds {
        engage_max: Temp01C(engage_max),
        engage_resume: Temp01C(engage_resume),
        full_hook_max: Temp01C(full_hook_max),
    }
}

#[cfg(test)]
pub(crate) fn effective_temp_bounds_for_proto(
    cfg: &Config,
    policy: &DevicePolicy,
    warm_stat: Option<&WarmStat>,
    chgtype: Option<i64>,
) -> TempBounds {
    effective_temp_bounds_with_svooc(cfg, policy, warm_stat, None, chgtype)
}

#[cfg(test)]
pub(crate) fn effective_temp_bounds(
    cfg: &Config,
    policy: &DevicePolicy,
    warm_stat: Option<&WarmStat>,
) -> TempBounds {
    effective_temp_bounds_for_proto(cfg, policy, warm_stat, None)
}

/// Active OEM hardware/connector safety vote extracted from `*_CURR/status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KernelSafetyVote {
    pub(crate) voter: String,
    pub(crate) limit: BusMa,
    pub(crate) hard_stop: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KernelSafetyParseResult {
    pub(crate) vote: Option<KernelSafetyVote>,
    pub(crate) malformed_lines: usize,
    pub(crate) node_missing: bool,
}

fn is_kernel_safety_voter(client: &str) -> bool {
    matches!(
        client,
        "BTB_TEMP_OVER_VOTER"
            | "USBTEMP_VOTER"
            | "VERITY_VOTER"
            | "CABLE_MAX_VOTER"
            | "BAD_SUBBOARD_VOTER"
            | "IBUS_OVER_VOTER"
            | "IBAT_OVER_VOTER"
            | "PPS_IBAT_ABNOR_VOTER"
            | "VBUS_ADJ_RETRY_VOTER"
            | "SVOOC_CURR_OCP_VOTER"
            | "DUAL_CELLS_PROTECTION_VOTER"
    ) || client.contains("SUB_BTB")
        || client.contains("OCPB")
}

/// Parse OEM hardware/connector thermal safety voters from `<UFCS|PPS|VOOC>_CURR/status`.
/// - Skips `effective=` summary lines, `DEBUG_FORCE_CLIENT`, `ADAPTER_IMAX_VOTER`,
///   `BASE_MAX_VOTER`, and `PR_ADAPTER_LIMIT_VOTER` (handled by `sys.rs::parse_ufcs_cap_voters`
///   & `device.rs`). `PR_VOTER` is intentionally NOT treated as a safety fault voter: in OEM
///   `.ko` (`ufcs_pr_handle_rising`), it votes a sticky rising-plateau `adapter_ibus` on
///   `UFCS_CURR` that never clears mid-session (PDO hard-stop uses `UFCS_DISABLE`, not `UFCS_CURR`).
/// - Ignores non-safety voters (`COOL_DOWN`, `SKIN`, `STEP`, `STRATEGY`, etc.) and `en=0` votes.
/// - Treats `en=1 && v == 0` as a hard stop (`limit = BusMa(0)`, `hard_stop = true`).
/// - Fails open on malformed lines (counts `malformed_lines` without freezing charging).
pub(crate) fn parse_kernel_safety_votes(content: &str) -> KernelSafetyParseResult {
    let mut res = KernelSafetyParseResult::default();
    let mut best: Option<KernelSafetyVote> = None;

    for raw in content.lines() {
        match parse_votable_status_line(raw) {
            VotableStatusLine::Empty | VotableStatusLine::Summary => {}
            VotableStatusLine::Malformed => {
                res.malformed_lines += 1;
            }
            VotableStatusLine::Vote {
                client,
                enabled,
                val,
            } => {
                if client == "DEBUG_FORCE_CLIENT"
                    || client == "ADAPTER_IMAX_VOTER"
                    || client == "BASE_MAX_VOTER"
                    || client == "PR_ADAPTER_LIMIT_VOTER"
                {
                    continue;
                }
                if !is_kernel_safety_voter(client) {
                    continue;
                }
                if !enabled {
                    continue;
                }
                if val < 0 {
                    res.malformed_lines += 1;
                    continue;
                }
                let cand = KernelSafetyVote {
                    voter: client.to_string(),
                    limit: BusMa(val),
                    hard_stop: val == 0,
                };
                let replace = match &best {
                    None => true,
                    Some(cur) => cand.limit.0 < cur.limit.0,
                };
                if replace {
                    best = Some(cand);
                }
            }
        }
    }

    res.vote = best;
    res
}

/// Atomic single-read snapshot of `<UFCS|PPS|VOOC>_CURR/status` voters for one tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProtoStatusVotes {
    pub(crate) adapter_imax: i64,
    pub(crate) ufcs_base_max: i64,
    pub(crate) kernel_safety: KernelSafetyParseResult,
}

/// Deduplicates active `KERNEL_SAFETY_ACTIVE` and one-shot parse-malformed warning logs.
#[derive(Clone, Debug, Default)]
pub(crate) struct KernelSafetyShadowTracker {
    last_sig: String,
    malformed_warned: bool,
    missing_warned: bool,
}

impl KernelSafetyShadowTracker {
    /// Observe one OEM safety voter sample; returns deduplicated log lines to emit.
    pub(crate) fn observe(
        &mut self,
        chgtype: i64,
        res: &KernelSafetyParseResult,
        active_target: BusMa,
    ) -> Vec<String> {
        let mut logs = Vec::new();
        if res.node_missing {
            if !self.missing_warned {
                self.missing_warned = true;
                logs.push(format!(
                    "KERNEL_SAFETY_ACTIVE WARN status node missing proto={} (fail-open)",
                    chgtype
                ));
            }
            return logs;
        }
        self.missing_warned = false;

        if res.malformed_lines > 0 && !self.malformed_warned {
            self.malformed_warned = true;
            logs.push(format!(
                "KERNEL_SAFETY_ACTIVE WARN malformed_lines={} proto={} (fail-open)",
                res.malformed_lines, chgtype
            ));
        }

        match &res.vote {
            Some(v) => {
                let sig = format!("{}|{}|{}|{}", chgtype, v.voter, v.limit.0, v.hard_stop);
                if sig != self.last_sig {
                    self.last_sig = sig;
                    logs.push(format!(
                        "KERNEL_SAFETY_ACTIVE proto={} voter={} limit={}mA hard_stop={} cur_target={}mA",
                        chgtype,
                        v.voter,
                        v.limit.0,
                        u8::from(v.hard_stop),
                        active_target.0
                    ));
                }
            }
            None => {
                if !self.last_sig.is_empty() {
                    self.last_sig.clear();
                    logs.push(format!(
                        "KERNEL_SAFETY_ACTIVE proto={} cleared (no active OEM safety voter)",
                        chgtype
                    ));
                }
            }
        }
        logs
    }
}

/// Approved relative Timer Reset entry floor (`(cap * 55 / 100).clamp(4500, 5800)`).
/// Covers 80W/100W/120W/150W adapters while blocking 33W/44W false triggers.
pub(crate) const fn timer_reset_floor(cap: BusMa) -> BusMa {
    let raw = cap.0 * 55 / 100;
    let clamped = if raw < 4500 {
        4500
    } else if raw > 5800 {
        5800
    } else {
        raw
    };
    BusMa(clamped)
}

/// Approved relative Timer Reset drop threshold from sustained peak:
/// `(adapter_peak_ibus * 12 / 100).clamp(900, 1200)`.
pub(crate) const fn timer_reset_peak_drop_req(adapter_peak_ibus: BusMa) -> i64 {
    let raw = adapter_peak_ibus.0 * 12 / 100;
    if raw < 900 {
        900
    } else if raw > 1200 {
        1200
    } else {
        raw
    }
}

/// Evaluate single-tick adapter throttle condition for on-demand UFCS / AP-SVOOC Timer Reset.
/// Removes the legacy `peak >= target - 800` deadlock (which broke 120W GT7 Pro cap=10909 / peak~9100).
pub(crate) const fn eval_timer_reset_throttle(
    cap: BusMa,
    target: BusMa,
    ceiling: BusMa,
    adapter_peak_ibus: BusMa,
    cur_ibus: BusMa,
) -> bool {
    let floor = timer_reset_floor(cap).0;
    let peak_drop = timer_reset_peak_drop_req(adapter_peak_ibus);
    target.0 >= floor
        && ceiling.0 >= floor
        && adapter_peak_ibus.0 >= floor
        && cur_ibus.0 >= 2000
        && target.0 - cur_ibus.0 >= 1000
        && adapter_peak_ibus.0 - cur_ibus.0 >= peak_drop
}

/// Grace window (ms) after a transient current dip (`cur_ibus < 2000 mA` or `!v_high`, e.g. OEM
/// temp-range switch re-handshake at 22°C/25°C) during which `TrThrottleTracker` suppresses
/// `adapter_throttle` hits so mid-recovery ramps never falsely fire `TIMER_RESET`.
pub(crate) const TR_DIP_RECOVERY_GRACE_MS: u64 = 15_000;
/// Single-tick upward bus-current rise (mA) indicating active post-dip recovery ramp rather than
/// a settled throttled plateau.
pub(crate) const TR_RECOVERY_RISE_MA: i64 = 150;

/// Strongly typed single-tick observation for `TrThrottleTracker::step`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TrThrottleObs {
    pub(crate) now_ms: u64,
    pub(crate) eligible: bool,
    pub(crate) v_high: bool,
    pub(crate) discharging: bool,
    pub(crate) cap: BusMa,
    pub(crate) target: BusMa,
    pub(crate) ceiling: BusMa,
    pub(crate) peak_ibus: BusMa,
    pub(crate) cur_ibus: BusMa,
}

/// Pure stateful debouncer for `adapter_throttle` `TIMER_RESET` detection (owned by `ActiveSession`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrThrottleTracker {
    pub(crate) hits: i64,
    pub(crate) dip_until_ms: u64,
    pub(crate) last_ibus: Option<BusMa>,
}

impl TrThrottleTracker {
    pub(crate) fn reset(&mut self) {
        self.hits = 0;
        self.dip_until_ms = 0;
        self.last_ibus = None;
    }

    /// Observe one active tick; returns `true` once `>= 3` settled throttle ticks occur outside
    /// post-dip recovery grace and active upward ramping.
    pub(crate) fn step(&mut self, obs: TrThrottleObs) -> bool {
        let prev = self.last_ibus;
        self.last_ibus = Some(obs.cur_ibus);

        if !obs.v_high || obs.discharging || obs.cur_ibus.0 < 2000 {
            self.dip_until_ms = obs.now_ms.saturating_add(TR_DIP_RECOVERY_GRACE_MS);
            self.hits = 0;
            return false;
        }
        if !obs.eligible {
            self.hits = 0;
            return false;
        }
        if self.dip_until_ms != 0 && obs.now_ms < self.dip_until_ms {
            self.hits = 0;
            return false;
        }
        if prev.is_some_and(|p| obs.cur_ibus.0 - p.0 >= TR_RECOVERY_RISE_MA) {
            self.hits = 0;
            return false;
        }
        if eval_timer_reset_throttle(obs.cap, obs.target, obs.ceiling, obs.peak_ibus, obs.cur_ibus) {
            self.hits += 1;
            self.hits >= 3
        } else {
            self.hits = 0;
            false
        }
    }
}

/// Minimum continuous duration a bus current level must be sustained before updating
/// `SustainedPeakTracker::peak_ibus` (20s). Rejects 7–15s startup/replug bursts (e.g. 120W
/// adapters bursting 10.8A for ~7–15s before settling onto an 8.8–9.0A steady plateau)
/// while accurately latching genuine 100W/120W sustained plateaus (~150–180s before throttle).
pub(crate) const SUSTAINED_PEAK_WINDOW_MS: u64 = 20_000;

/// Unified polling cadence (ms) for post-`TIMER_RESET` renegotiation loops (UFCS & AP-SVOOC).
/// `250 ms` captures sub-second adapter handshake hiccups (~680 ms offline dips) that `1000 ms` missed.
pub(crate) const TR_POLL_STEP_MS: u64 = 250;

/// Outcome of one post-`TIMER_RESET` poll frame evaluated by `TimerResetPollTracker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrPollBreak {
    Continue,
    /// Confirmed physical cable unplug (`usb_online == Some(false)` x2, or missing node x3).
    Unplug,
    /// Repeated handshake hiccup (`>= 2` `wired_online` 1->0 drop edges) or sustained
    /// `wired_online == 0` (`>= 3000 ms`) even while `usb_online == Some(true)`. Breaking early
    /// releases temporary `*_DISABLE=1` so kernel `state_keep` can switch to backup fast-charge.
    Hiccup,
    /// Stable fallback onto a lower non-target protocol (`PD=6 / QC2=11 / QC3=12`) sustained
    /// for `>= 1250 ms` (debounced so brief C-to-C PD->UFCS/PPS handshakes are never aborted).
    FallbackProto,
}

/// Strongly typed per-frame input for `TimerResetPollTracker::step`.
/// `wired_online: None` represents a transient `fetch_valid_batt()` failure (advances unplug /
/// continuous-offline timeout checks without falsely counting a hardware `1 -> 0` drop edge).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TrPollObs {
    pub(crate) usb_online: Option<bool>,
    pub(crate) wired_online: Option<i64>,
    pub(crate) charge_type: i64,
    pub(crate) check_fallback_proto: bool,
    pub(crate) now_ms: u64,
}

/// Pure per-stage post-`TIMER_RESET` early-break tracker shared by UFCS (`MmiPulse`) and
/// AP-SVOOC (`VoocDisableCycle` Stage 2 & Stage 3).
/// Each stage MUST construct a fresh instance so SVOOC Stage 2's intentional `VOOC_DISABLE=1`
/// drop edge never carries over into Stage 3 renegotiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TimerResetPollTracker {
    prev_wired_online: Option<i64>,
    drop_edges: u8,
    offline_since_ms: Option<u64>,
    unplug_hits: u8,
    missing_usb_offline_hits: u8,
    fallback_since_ms: Option<u64>,
}

impl TimerResetPollTracker {
    pub(crate) const HICCUP_EDGES: u8 = 2;
    pub(crate) const CONTINUOUS_OFFLINE_MS: u64 = 3_000;
    pub(crate) const FALLBACK_DEBOUNCE_MS: u64 = 1_250;

    pub(crate) const fn new(initial_wired_online: i64) -> Self {
        Self {
            prev_wired_online: Some(initial_wired_online),
            drop_edges: 0,
            offline_since_ms: None,
            unplug_hits: 0,
            missing_usb_offline_hits: 0,
            fallback_since_ms: None,
        }
    }

    pub(crate) fn step(&mut self, obs: TrPollObs) -> TrPollBreak {
        match obs.wired_online {
            None | Some(0) => {
                self.fallback_since_ms = None;
                let observed_zero = obs.wired_online == Some(0);
                if observed_zero {
                    if self.prev_wired_online != Some(0) {
                        self.drop_edges = self.drop_edges.saturating_add(1);
                    }
                    self.prev_wired_online = Some(0);
                }

                match obs.usb_online {
                    Some(false) => {
                        self.unplug_hits = self.unplug_hits.saturating_add(1);
                        self.missing_usb_offline_hits = 0;
                        if self.unplug_hits >= 2 {
                            return TrPollBreak::Unplug;
                        }
                    }
                    None => {
                        self.missing_usb_offline_hits =
                            self.missing_usb_offline_hits.saturating_add(1);
                        self.unplug_hits = 0;
                        if self.missing_usb_offline_hits >= 3 {
                            return TrPollBreak::Unplug;
                        }
                    }
                    Some(true) => {
                        self.unplug_hits = 0;
                        self.missing_usb_offline_hits = 0;
                    }
                }

                if observed_zero && self.drop_edges >= Self::HICCUP_EDGES {
                    return TrPollBreak::Hiccup;
                }
                let since = *self.offline_since_ms.get_or_insert(obs.now_ms);
                if obs.now_ms.saturating_sub(since) >= Self::CONTINUOUS_OFFLINE_MS {
                    return TrPollBreak::Hiccup;
                }
                TrPollBreak::Continue
            }
            Some(onl) => {
                self.prev_wired_online = Some(onl);
                self.offline_since_ms = None;
                self.unplug_hits = 0;
                self.missing_usb_offline_hits = 0;

                if obs.check_fallback_proto && matches!(obs.charge_type, 6 | 11 | 12) {
                    let since = *self.fallback_since_ms.get_or_insert(obs.now_ms);
                    if obs.now_ms.saturating_sub(since) >= Self::FALLBACK_DEBOUNCE_MS {
                        return TrPollBreak::FallbackProto;
                    }
                } else {
                    self.fallback_since_ms = None;
                }
                TrPollBreak::Continue
            }
        }
    }
}

/// Minimum sustained low-VBUS (`< 6000 mV`) duration when `charge_type` stays `14`
/// without `vooc_online_keep: 1 -> 0` confirmation (covers 3.0s `oplus_vooc_check_charger_out_work` + 500ms margin).
pub(crate) const SVOOC_EXIT_LOW_VBUS_FALLBACK_MS: u64 = 3_500;

/// Pure stateful tracker for Stage 2 of AP-SVOOC `VOOC_DISABLE` soft exit.
/// - Classic path: `wired_online == 1 && charge_type != 14 && vbus < 6000 mV`.
/// - `vooc_online_keep` soft-exit path (`oplus_vooc_check_charger_out_work`): `charge_type == 14`,
///   `vbus < 6000 mV`, `vooc_started == Some(false)`, `vooc_charging == Some(false)`, and
///   `vooc_online_keep` observed `true -> false`.
/// - Fallback path (missing `vooc_*` columns or variants that never toggle `vooc_online_keep`):
///   `vbus < 6000 mV` with `vooc_started != Some(true)` and `vooc_charging != Some(true)`
///   sustained for `>= fallback_ms` (timer starts only after VOOC is inactive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SvoocSoftExitTracker {
    saw_online_keep_true: bool,
    low_vbus_since_ms: Option<u64>,
    fallback_ms: u64,
}

impl SvoocSoftExitTracker {
    pub(crate) const fn new(initial_online_keep: Option<bool>, fallback_ms: u64) -> Self {
        Self {
            saw_online_keep_true: matches!(initial_online_keep, Some(true)),
            low_vbus_since_ms: None,
            fallback_ms,
        }
    }

    pub(crate) fn step(&mut self, b: &BatteryLog, now_ms: u64) -> bool {
        if b.vooc_online_keep == Some(true) {
            self.saw_online_keep_true = true;
        }
        if b.wired_online != 1 || b.wired_vbus_mv >= 6000 {
            self.low_vbus_since_ms = None;
            return false;
        }
        if b.charge_type != FastProto::Svooc.chgtype() {
            return true;
        }
        if self.saw_online_keep_true
            && matches!(
                (b.vooc_started, b.vooc_charging, b.vooc_online_keep),
                (Some(false), Some(false), Some(false))
            )
        {
            return true;
        }
        let vooc_inactive =
            !matches!(b.vooc_started, Some(true)) && !matches!(b.vooc_charging, Some(true));
        if vooc_inactive {
            let since = *self.low_vbus_since_ms.get_or_insert(now_ms);
            now_ms.saturating_sub(since) >= self.fallback_ms
        } else {
            self.low_vbus_since_ms = None;
            false
        }
    }
}

/// Time-window sustained peak tracker: updates `peak_ibus` only with the minimum bus current
/// continuously held across at least `SUSTAINED_PEAK_WINDOW_MS` (20s), rejecting both single-tick
/// glitches and 7–15s post-plug/post-reset bursts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SustainedPeakTracker {
    pub(crate) window: VecDeque<(u64, BusMa)>,
    pub(crate) peak_ibus: BusMa,
}

impl SustainedPeakTracker {
    pub(crate) fn reset(&mut self) {
        self.window.clear();
        self.peak_ibus = BusMa(0);
    }

    pub(crate) fn observe(&mut self, cur_ibus: BusMa, now_ms: u64) -> BusMa {
        if let Some(&(last_ts, _)) = self.window.back() {
            if now_ms < last_ts {
                self.window.clear();
            }
        }
        self.window.push_back((now_ms, cur_ibus));
        while self.window.len() > 1 {
            let next_ts = self.window[1].0;
            if now_ms.saturating_sub(next_ts) >= SUSTAINED_PEAK_WINDOW_MS {
                self.window.pop_front();
            } else {
                break;
            }
        }
        if let Some(&(oldest_ts, _)) = self.window.front() {
            if self.window.len() >= 2
                && now_ms.saturating_sub(oldest_ts) >= SUSTAINED_PEAK_WINDOW_MS
            {
                let sustained_min = self
                    .window
                    .iter()
                    .map(|&(_, ma)| ma.0)
                    .min()
                    .unwrap_or(0);
                if sustained_min > self.peak_ibus.0 {
                    self.peak_ibus = BusMa(sustained_min);
                }
            }
        }
        self.peak_ibus
    }
}

/// Outcome of one post-`TIMER_RESET` (UFCS / AP-SVOOC) gain & relapse verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrVerifyOutcome {
    Pending,
    /// Sustained `>= 90% * pre_peak_ibus` for `HOLD_OK_MS` (60s) -> reset confirmed effective.
    Passed,
    /// Controller's own limits (thermal/CV/cap/discharge/safety) intervened -> cancel without latching.
    Cancelled,
    /// Failed to recover within 40s or relapsed within 60s -> latch session TR off.
    LatchFailed(&'static str),
}

/// Unified post-`TIMER_RESET` gain & relapse verifier shared by UFCS and AP-SVOOC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrVerify {
    pub(crate) pre_peak_ibus: BusMa,
    pub(crate) started_ms: u64,
    /// Cumulative recovery elapsed time (ms) while NOT paused for controller-limited slow ramp.
    pub(crate) active_recovery_ms: u64,
    pub(crate) last_step_ms: u64,
    pub(crate) recovered_at_ms: Option<u64>,
    pub(crate) relapse_hits: u8,
}

impl TrVerify {
    /// Post-reset charge-pump / renegotiation startup grace window during which brief
    /// `!v_high` or `discharging` samples (e.g. UFCS `mmi_chg=0->1` CP startup) do not cancel verification.
    pub(crate) const STARTUP_GRACE_MS: u64 = 8_000;
    pub(crate) const RECOVERY_TIMEOUT_MS: u64 = 40_000;
    /// Hard total ceiling (ms) during slow-ramp pause so `TrVerify` can never remain `Pending` indefinitely.
    pub(crate) const MAX_RECOVERY_TOTAL_MS: u64 = 180_000;
    /// Live current must track `cur_tgt` within this margin (mA) to qualify for slow-ramp pause;
    /// ensures a genuinely throttled adapter under high-SOC `lead_headroom` still trips `no_recovery_40s`.
    pub(crate) const SLOW_RAMP_TRACK_MARGIN_MA: i64 = 250;
    pub(crate) const HOLD_OK_MS: u64 = 60_000;
    pub(crate) const RELAPSE_DEBOUNCE_TICKS: u8 = 3;

    pub(crate) const fn new(pre_peak_ibus: BusMa, started_ms: u64) -> Self {
        Self {
            pre_peak_ibus,
            started_ms,
            active_recovery_ms: 0,
            last_step_ms: started_ms,
            recovered_at_ms: None,
            relapse_hits: 0,
        }
    }

    pub(crate) const fn req_ibus_ma(self) -> i64 {
        self.pre_peak_ibus.0 * 90 / 100
    }

    pub(crate) const fn in_startup_grace(self, now_ms: u64) -> bool {
        self.recovered_at_ms.is_none()
            && now_ms.saturating_sub(self.started_ms) < Self::STARTUP_GRACE_MS
    }

    pub(crate) fn step(
        &mut self,
        now_ms: u64,
        cur_ibus: BusMa,
        own_limited: bool,
        slow_ramp_pause: bool,
    ) -> TrVerifyOutcome {
        let dt = now_ms.saturating_sub(self.last_step_ms);
        if now_ms > self.last_step_ms {
            self.last_step_ms = now_ms;
        }
        if own_limited {
            return TrVerifyOutcome::Cancelled;
        }
        let req = self.req_ibus_ma();
        match self.recovered_at_ms {
            None => {
                if cur_ibus.0 >= req {
                    self.recovered_at_ms = Some(now_ms);
                    self.relapse_hits = 0;
                    TrVerifyOutcome::Pending
                } else {
                    if !slow_ramp_pause {
                        self.active_recovery_ms = self.active_recovery_ms.saturating_add(dt);
                    }
                    if self.active_recovery_ms >= Self::RECOVERY_TIMEOUT_MS {
                        TrVerifyOutcome::LatchFailed("no_recovery_40s")
                    } else if now_ms.saturating_sub(self.started_ms) >= Self::MAX_RECOVERY_TOTAL_MS
                    {
                        TrVerifyOutcome::Cancelled
                    } else {
                        TrVerifyOutcome::Pending
                    }
                }
            }
            Some(rec_ms) => {
                if cur_ibus.0 >= req {
                    self.relapse_hits = 0;
                    if now_ms.saturating_sub(rec_ms) >= Self::HOLD_OK_MS {
                        TrVerifyOutcome::Passed
                    } else {
                        TrVerifyOutcome::Pending
                    }
                } else {
                    self.relapse_hits = self.relapse_hits.saturating_add(1);
                    if self.relapse_hits >= Self::RELAPSE_DEBOUNCE_TICKS {
                        TrVerifyOutcome::LatchFailed("relapse_under_60s")
                    } else {
                        TrVerifyOutcome::Pending
                    }
                }
            }
        }
    }
}

/// Unified observation-frame deduplication & pacing gate shared by CV downward regulation,
/// overvoltage cuts (`EMERG`/`HARD_RED`), `FAILSAFE` hit counting, and full-charge termination.
/// Guarantees that a single frozen fuel-gauge frame never triggers rapid multi-cutting or false
/// hit inflation, while still permitting immediate action on severity escalation or after a
/// bounded safety fallback timeout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SampleGate {
    pub(crate) last_seq: u64,
    pub(crate) last_act_ms: u64,
}

impl SampleGate {
    pub(crate) fn reset(&mut self) {
        self.last_seq = 0;
        self.last_act_ms = 0;
    }

    pub(crate) const fn allow(
        &self,
        seq: u64,
        now_ms: u64,
        min_fresh_ms: u64,
        stale_fallback_ms: u64,
        first_or_escalated: bool,
    ) -> bool {
        if self.last_act_ms == 0 || first_or_escalated {
            return true;
        }
        let elapsed = now_ms.saturating_sub(self.last_act_ms);
        if seq != self.last_seq && elapsed >= min_fresh_ms {
            return true;
        }
        stale_fallback_ms > 0 && elapsed >= stale_fallback_ms
    }

    pub(crate) fn mark(&mut self, seq: u64, now_ms: u64) {
        self.last_seq = seq;
        self.last_act_ms = now_ms;
    }
}

/// Outcome of dual-condition gentle full-charge termination evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FullTermOutcome {
    None,
    /// Primary cutoff: `ui_soc >= term_soc && !discharging && ibat_ibus <= term_curr` for `term_count` ticks.
    Primary,
    /// Fallback anti-hang tail handover: `in_cv_zone && ui_soc >= 98 && !discharging && vbat >= setpoint - 15 && ibat_ibus <= tail_max_ibus_ma` (`350 mA` default, `550 mA` on UFCS PR=1) for >=30s.
    TailFallback { duration_ms: u64 },
}

/// Strongly typed single-tick sample for `FullTermTracker::step`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FullTermSample {
    pub(crate) in_cv_zone: bool,
    pub(crate) ui_soc: i64,
    pub(crate) discharging: bool,
    pub(crate) vbat: CellMv,
    pub(crate) ibat_ibus: BusMa,
    pub(crate) sample_seq: u64,
    pub(crate) tail_max_ibus_ma: i64,
    pub(crate) now_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FullTermTracker {
    pub(crate) primary_hits: i64,
    pub(crate) primary_gate: SampleGate,
    pub(crate) tail_since_ms: u64,
}

impl FullTermTracker {
    pub(crate) const PRIMARY_FRESH_MIN_STEP_MS: u64 = 500;
    pub(crate) const TAIL_HOLD_MS: u64 = 30_000;
    pub(crate) const TAIL_MAX_IBUS_MA: i64 = 350;
    /// UFCS PR=1 (`ufcs_pr_set_pdo`) clamps bus current at `>= 500 mA`, so allow tail handover
    /// up to `550 mA` when `has_ufcs_pr` is active.
    pub(crate) const TAIL_MAX_IBUS_UFCS_PR_MA: i64 = 550;
    pub(crate) const TAIL_MIN_SOC: i64 = 98;
    pub(crate) const TAIL_VBAT_MARGIN_MV: i64 = 15;

    pub(crate) fn step(
        &mut self,
        cfg: &Config,
        eff: &EffThresholds,
        s: FullTermSample,
    ) -> FullTermOutcome {
        // 1. Primary termination (Scheme A: unified 11V bus-equivalent current `ibat_ibus <= cfg.term_curr`),
        //    deduplicated via `SampleGate` across distinct fuel-gauge frames (or full `gauge_rate` cadence
        //    for flat steady trickle readings) so 200ms CV ticks cannot fire `TERM_COUNT=3` on one 1s frame.
        if s.ui_soc >= cfg.term_soc && !s.discharging && s.ibat_ibus.0 <= cfg.term_curr {
            let stale_step_ms = (cfg.gauge_rate as u64).saturating_sub(100).max(800);
            if self.primary_gate.allow(
                s.sample_seq,
                s.now_ms,
                Self::PRIMARY_FRESH_MIN_STEP_MS,
                stale_step_ms,
                self.primary_hits == 0,
            ) {
                self.primary_hits += 1;
                self.primary_gate.mark(s.sample_seq, s.now_ms);
                if self.primary_hits >= cfg.term_count {
                    return FullTermOutcome::Primary;
                }
            }
        } else {
            self.primary_hits = 0;
            self.primary_gate.reset();
        }

        // 2. Fallback anti-hang tail handover to stock 5V Buck trickle
        let tail_max = if s.tail_max_ibus_ma > 0 {
            s.tail_max_ibus_ma
        } else {
            Self::TAIL_MAX_IBUS_MA
        };
        if s.in_cv_zone
            && s.ui_soc >= Self::TAIL_MIN_SOC
            && !s.discharging
            && s.vbat.0 >= eff.setpoint - Self::TAIL_VBAT_MARGIN_MV
            && s.ibat_ibus.0 <= tail_max
        {
            if self.tail_since_ms == 0 {
                self.tail_since_ms = s.now_ms;
            } else {
                let dur = s.now_ms.saturating_sub(self.tail_since_ms);
                if dur >= Self::TAIL_HOLD_MS {
                    return FullTermOutcome::TailFallback { duration_ms: dur };
                }
            }
        } else {
            self.tail_since_ms = 0;
        }

        FullTermOutcome::None
    }
}

/// High-risk ENGAGE gate: clear gauge freshness when starting at high voltage/SOC or zero/negative current.
pub(crate) fn should_conservative_engage(
    eff: &EffThresholds,
    vbat_mv: i64,
    ibat_ma: i64,
    soc: i64,
    discharging: bool,
) -> bool {
    ibat_ma <= 0 || discharging || vbat_mv >= eff.setpoint - 220 || soc >= 75
}
