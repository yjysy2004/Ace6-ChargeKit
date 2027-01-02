// SPDX-License-Identifier: GPL-2.0-only
// First-class fast-charging protocol strategy (`FastProto::Pps` / `FastProto::Ufcs` / `FastProto::Svooc`).
// Owns every protocol-specific rule: current actuator channel, VBUS thresholds, polling cadence,
// graded FAILSAFE pullback, overvolt pullback floor, and dual-branch PPS VBUS-floor stall guard.

use crate::control::thresholds::EffThresholds;
use crate::units::{BusMa, CellMa, CellMv, CellSeries};

/// 11V-bus direct-charge CP VBUS valid operating band (6.5V..10.4V).
const CP_VBUS_VALID_MIN_MV: i64 = 6500;
const CP_VBUS_VALID_MAX_MV: i64 = 10_400;

/// True when `vbus_mv` sits inside the active 11V direct-charge operating band (6.5V..10.4V).
pub(crate) const fn is_cp_vbus_in_11v_band(vbus_mv: i64) -> bool {
    vbus_mv >= CP_VBUS_VALID_MIN_MV && vbus_mv < CP_VBUS_VALID_MAX_MV
}

/// OEM `oplus_third_pps_target_voltage_check` dual-branch (`bb0==0` & `bb0!=0`) parameters:
/// - `bb0 == 0`: `vbus_min = vbat * batt_num * ratio`, fixed `200 mA` tol, `ABNORMAL_CURR = 100 mA`.
/// - `bb0 != 0`: `vbus_min = vbat * batt_num * ratio + 100 mV`, `[0xbf9]` toggles `100/200 mA` tol,
///   `ABNORMAL_CURR = 300 mA`.
/// - `req_vbus < vbus_min` trips `IBAT_OVER_VOTER` unrecoverable exit on the 6th tick (`old_cnt >= 5`,
///   `3.0 s` at `500 ms` `oplus_pps_monitor_work`).
///
/// `PPS_VBUS_FLOOR_MARGIN_MV = 160 mV` covers BOTH branches cleanly; `1500 ms` hold beats 6th-tick exit.
pub(crate) const PPS_STOP_BRAKE_CELL_MA: i64 = 250;
pub(crate) const PPS_KERNEL_DEADBAND_CELL_MA: i64 = 200;
pub(crate) const PPS_FLOOR_RELIEF_OFFSET_CELL_MA: i64 = 100;
pub(crate) const PPS_VBUS_FLOOR_MARGIN_MV: i64 = 160;
pub(crate) const PPS_VBUS_FLOOR_DROP_RESET_MV: i64 = 30;
pub(crate) const PPS_VBUS_FLOOR_HOLD_MS: u64 = 1500;

/// Hardware current-control channel for an active fast-charging protocol.
/// Decouples `HwReconciler` from protocol-specific branching (`Votable` vs kernel module param).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurrentActuator {
    /// `/proc/oplus-votable/<node>/force_{val,active}` (`UFCS_CURR` / `PPS_CURR`).
    Votable(&'static str),
    /// `/sys/module/cvchg/parameters/<param>` (`svooc_ibus_ma`, 0=passthrough, 300..=12700 mA).
    KernelParam(&'static str),
}

impl CurrentActuator {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Votable(n) | Self::KernelParam(n) => n,
        }
    }
}

/// Hardware execution strategy for on-demand adapter Timer Reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerResetStrategy {
    /// Disabled (e.g. PPS — never pulse PPS).
    None,
    /// Brief `mmi_chg=0 -> 1` pulse (UFCS only).
    MmiPulse,
    /// Clean AP-VOOCPHY soft exit & re-handshake via `VOOC_DISABLE=1 -> 0` (AP SVOOC only).
    VoocDisableCycle,
}

/// Graded FAILSAFE pullback request (eliminates tick-1 cliff slam to `910 mA` floor).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FailsafeCutReq {
    pub(crate) cur_target: i64,
    pub(crate) ibat_ibus: i64,
    pub(crate) discharging: bool,
    pub(crate) derate_floor_ma: i64,
    pub(crate) min_bus_ma: i64,
    pub(crate) r_bus_mohm: i64,
    pub(crate) hits_so_far: i64,
    /// True when the current tick is eligible to advance FAILSAFE step-down (Tick 1, fresh >= 500ms,
    /// stale fallback window reached, or instant overvoltage), keeping step-down and hit counting in sync.
    pub(crate) allow_step_cut: bool,
}

/// Supported direct high-voltage fast-charging protocols managed by `cvchg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FastProto {
    Pps,
    Ufcs,
    Svooc,
}

impl FastProto {
    pub(crate) const fn from_chgtype(chgtype: i64) -> Option<Self> {
        match chgtype {
            8 => Some(Self::Pps),
            14 => Some(Self::Svooc),
            15 => Some(Self::Ufcs),
            _ => None,
        }
    }

    pub(crate) const fn chgtype(self) -> i64 {
        match self {
            Self::Pps => 8,
            Self::Svooc => 14,
            Self::Ufcs => 15,
        }
    }

    /// Votable node hosting OEM safety voters (`BTB_TEMP_OVER`, `BAD_SUBBOARD`, `OCPB`, etc.).
    pub(crate) const fn votable_node(self) -> &'static str {
        match self {
            Self::Pps => "PPS_CURR",
            Self::Svooc => "VOOC_CURR",
            Self::Ufcs => "UFCS_CURR",
        }
    }

    /// Authoritative current write channel used by `HwReconciler`.
    pub(crate) const fn current_actuator(self) -> CurrentActuator {
        match self {
            Self::Pps => CurrentActuator::Votable("PPS_CURR"),
            Self::Ufcs => CurrentActuator::Votable("UFCS_CURR"),
            Self::Svooc => CurrentActuator::KernelParam("svooc_ibus_ma"),
        }
    }

    /// Fine control step granularity (mA) for continuous physics CC-CV regulation.
    pub(crate) const fn fine_step_ma(self) -> i64 {
        match self {
            Self::Ufcs => 50,
            Self::Svooc => 100,
            Self::Pps => 25,
        }
    }

    /// Minimum regulated bus current (mA) during normal CC-CV regulation (`500 mA` on UFCS PR=1
    /// matching `ufcs_pr_set_pdo`, `300 mA` otherwise).
    pub(crate) const fn min_regulated_bus_ma(self, has_ufcs_pr: bool) -> i64 {
        match self {
            Self::Ufcs if has_ufcs_pr => 500,
            _ => 300,
        }
    }

    /// Minimum bus current (mA) representable while remaining `Active`.
    /// For SVOOC `svooc_ibus_ma`, `0` means passthrough release and `1..299` returns `-EINVAL`,
    /// so any target below `300` (e.g. `KernelSafety` hard-stop `0`) must release to stock.
    pub(crate) const fn min_active_bus_ma(self) -> i64 {
        match self {
            Self::Svooc => 300,
            Self::Pps | Self::Ufcs => 0,
        }
    }

    /// Hardware execution strategy for on-demand adapter Timer Reset.
    pub(crate) const fn timer_reset_strategy(self) -> TimerResetStrategy {
        match self {
            Self::Ufcs => TimerResetStrategy::MmiPulse,
            Self::Svooc => TimerResetStrategy::VoocDisableCycle,
            Self::Pps => TimerResetStrategy::None,
        }
    }

    /// Protocols supporting on-demand Timer Reset (UFCS via `mmi_chg`, AP SVOOC via `VOOC_DISABLE`).
    /// Never PPS.
    pub(crate) const fn supports_timer_reset(self) -> bool {
        !matches!(self.timer_reset_strategy(), TimerResetStrategy::None)
    }

    /// Unique per-protocol bitmask for `SessionMemory::tr_latched_mask`.
    pub(crate) const fn tr_latch_bit(self) -> u8 {
        match self {
            Self::Pps => 1 << 0,
            Self::Ufcs => 1 << 1,
            Self::Svooc => 1 << 2,
        }
    }

    /// Competing fast-charge protocols to isolate during Timer Reset and detect as CPA crosstalk.
    /// Single source of truth for both isolation (`*_DISABLE=1`) and poll/grace crosstalk checks.
    pub(crate) const fn tr_isolate_protos(self) -> &'static [Self] {
        match self {
            Self::Ufcs => &[Self::Svooc],
            Self::Svooc => &[Self::Ufcs, Self::Pps],
            Self::Pps => &[],
        }
    }

    /// Returns true if `chgtype` belongs to any competing protocol in `tr_isolate_protos()`.
    pub(crate) const fn is_tr_crosstalk(self, chgtype: i64) -> bool {
        let comps = self.tr_isolate_protos();
        let mut i = 0;
        while i < comps.len() {
            if comps[i].chgtype() == chgtype {
                return true;
            }
            i += 1;
        }
        false
    }

    /// Minimum VBUS (mV) required to confirm post-reset high-voltage renegotiation.
    pub(crate) const fn tr_renegotiate_min_vbus_mv(self) -> i64 {
        match self {
            Self::Svooc => 7000,
            Self::Ufcs | Self::Pps => self.high_v_mv(),
        }
    }

    /// Protocol disable votable node corresponding to this protocol.
    pub(crate) const fn disable_node(self) -> &'static str {
        match self {
            Self::Ufcs => "UFCS_DISABLE",
            Self::Svooc => "VOOC_DISABLE",
            Self::Pps => "PPS_DISABLE",
        }
    }

    /// Protocol-aware control loop polling cadence (ms), aligned to OEM `oplus_ufcs_current_work`
    /// (`200/500 ms`), `oplus_pps_monitor_work` (`500 ms`), and AP VOOCPHY (`500 ms`).
    pub(crate) const fn cv_poll_ms(self, vbat_mv: i64, eff: &EffThresholds) -> u64 {
        match self {
            Self::Svooc => {
                if vbat_mv >= eff.warn {
                    500
                } else {
                    1000
                }
            }
            Self::Pps | Self::Ufcs => {
                if vbat_mv >= eff.stop {
                    200
                } else if vbat_mv >= eff.warn {
                    500
                } else {
                    1000
                }
            }
        }
    }

    pub(crate) const fn high_v_mv(self) -> i64 {
        match self {
            Self::Pps => 5500,
            Self::Ufcs | Self::Svooc => 6500,
        }
    }

    pub(crate) const fn is_bus_drop_vbus(self, vbus_mv: i64, saw_high_v: bool) -> bool {
        match self {
            Self::Pps => vbus_mv < 5500,
            Self::Ufcs | Self::Svooc => vbus_mv < 6000 && saw_high_v,
        }
    }

    /// Initial ramp floor (mA) on fresh ENGAGE.
    pub(crate) fn initial_ramp_floor(
        self,
        eff: &EffThresholds,
        vbat: CellMv,
        ibat_ibus: BusMa,
        soc: i64,
    ) -> i64 {
        if vbat.0 >= eff.stop {
            return ibat_ibus.0.max(300);
        }
        if soc >= 85 {
            return ibat_ibus.0.max(1200);
        }
        match self {
            Self::Pps if vbat.0 >= eff.setpoint - 250 || soc >= 75 => {
                (ibat_ibus.0 + 500).clamp(1200, 2000)
            }
            Self::Pps => 1500,
            Self::Ufcs | Self::Svooc => 2000,
        }
    }

    /// Graded live FAILSAFE step-down target when `vbat >= cfg.failsafe`:
    /// - Tick 1 (`hits_so_far == 0`): physics-graded pullback (`max(35% base, 45 mV / R_bus)`),
    ///   never cliff-slamming to `910 mA` on a single transient spike (fixes GH #21 & PLC110 R4).
    /// - Tick 2+ (`hits_so_far >= 1`): aggressive pullback (`min(50% base, derate_floor_ma)`) whenever
    ///   `allow_step_cut` is true (synchronized with hit counting so stale ticks never count without cutting).
    pub(crate) fn failsafe_cut_target(self, req: FailsafeCutReq) -> i64 {
        let min_bus = req.min_bus_ma.max(300);
        let base = if !req.discharging && req.ibat_ibus > 0 {
            req.cur_target.min(req.ibat_ibus)
        } else {
            req.cur_target
        }
        .max(min_bus);

        if req.hits_so_far == 0 {
            let r_bus = req.r_bus_mohm.max(30);
            let di_ohms = (45 * 1000) / r_bus;
            let di_pct = (base * 35 / 100).max(self.fine_step_ma());
            let di = di_ohms.max(di_pct);
            let cut = base.saturating_sub(di).max(req.derate_floor_ma.max(min_bus));
            return req.cur_target.min(cut).max(min_bus);
        }

        if !req.allow_step_cut {
            return req.cur_target;
        }
        let half = (base / 2).max(min_bus);
        let floor_cut = req.derate_floor_ma.max(min_bus);
        let cut = half.min(floor_cut);
        req.cur_target.min(cut).max(min_bus)
    }

    /// Protocol-specific extra pullback cap for `HARD_RED` and `EMERG`.
    pub(crate) fn overvolt_pullback(
        self,
        next_curr: i64,
        discharging: bool,
        ibat_ibus: BusMa,
        last_written: BusMa,
        apply_pps_extra: bool,
    ) -> i64 {
        match self {
            Self::Pps if apply_pps_extra && !discharging && ibat_ibus.0 > 550 => {
                next_curr.min(ibat_ibus.0 - 250)
            }
            Self::Ufcs if last_written.0 >= 350 => next_curr.min(last_written.0 - 50),
            Self::Svooc if last_written.0 >= 400 => next_curr.min(last_written.0 - 100),
            _ => next_curr,
        }
    }
}

/// Anti-windup floor (bus mA) when third-party PPS VBUS is pinned on OEM `vbus_min = 2*vbat (+100mV)`.
/// Prevents downward CV/mild-EMERG cuts from winding `target` down to `200/300 mA` while the charger
/// physically cannot step VBUS lower (root fix for Issue #17 PKR110 300 mA deadlock).
pub(crate) fn pps_floor_stall_min_target(
    proto: FastProto,
    series: CellSeries,
    v_high_ok: bool,
    discharging: bool,
    vbat: CellMv,
    vbus_mv: i64,
    ibat_ibus: BusMa,
) -> Option<i64> {
    if proto != FastProto::Pps || !v_high_ok || discharging || ibat_ibus.0 <= 300 {
        return None;
    }
    let vbus_near_floor = is_cp_vbus_in_11v_band(vbus_mv)
        && vbus_mv <= vbat.0.saturating_mul(2) + PPS_VBUS_FLOOR_MARGIN_MV;
    if !vbus_near_floor {
        return None;
    }
    let deadband_bus = series
        .cell_to_bus(CellMa(PPS_KERNEL_DEADBAND_CELL_MA), v_high_ok)
        .0;
    let floor = (ibat_ibus.0 - deadband_bus).max(300);
    Some(floor)
}

/// Decoupled observation for `PpsVbusFloorGuard::evaluate` (breaks `proto ↔ pid` cycle).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PpsFloorObs {
    pub(crate) proto: FastProto,
    pub(crate) series: CellSeries,
    pub(crate) vbat: CellMv,
    pub(crate) vbus_mv: i64,
    pub(crate) ibat_ibus: BusMa,
    pub(crate) target: BusMa,
    pub(crate) discharging: bool,
    pub(crate) v_high_ok: bool,
    pub(crate) eff_setpoint: i64,
    pub(crate) gauge_fresh: bool,
    pub(crate) gauge_seen_fresh: bool,
    pub(crate) gauge_stale: bool,
    pub(crate) gauge_dv_mv: i64,
}

/// PPS-only VBUS-floor deadlock relief guard covering both OEM `bb0==0` (`2*vbat`, `±200 mA`) and
/// `bb0!=0` (`2*vbat + 100 mV`, `[0xbf9]` `±100/±200 mA`) branches.
/// Detects when `oplus_third_pps_target_voltage_check` is stuck refusing `-40 mV` drops at `vbus_min`
/// while `ibat_cell - target_cell > deadband` (which would trip 6th-tick `IBAT_OVER_VOTER` exit),
/// and issues a single bounded realignment into the kernel deadband (`ibat_cell - 100 mA`) without raising VBUS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PpsVbusFloorGuard {
    pub(crate) armed: bool,
    pub(crate) elapsed_ms: u64,
    pub(crate) anchor_vbus_mv: i64,
}

impl PpsVbusFloorGuard {
    pub(crate) fn clear(&mut self) {
        self.armed = false;
        self.elapsed_ms = 0;
        self.anchor_vbus_mv = 0;
    }

    pub(crate) fn evaluate(
        &mut self,
        obs: PpsFloorObs,
        dt_ms: i64,
        vbus_hold_raise: bool,
        ov_soft_cap: Option<BusMa>,
    ) -> Option<BusMa> {
        let vbat = obs.vbat.0;
        let rising_to_sp = obs.gauge_fresh
            && obs.gauge_dv_mv >= 8
            && vbat + obs.gauge_dv_mv >= obs.eff_setpoint;
        let deadband_bus = obs
            .series
            .cell_to_bus(CellMa(PPS_KERNEL_DEADBAND_CELL_MA), obs.v_high_ok)
            .0;
        let vbus_near_floor = is_cp_vbus_in_11v_band(obs.vbus_mv)
            && obs.vbus_mv <= vbat.saturating_mul(2) + PPS_VBUS_FLOOR_MARGIN_MV;
        let qualifying = obs.proto == FastProto::Pps
            && obs.v_high_ok
            && !obs.discharging
            && obs.gauge_seen_fresh
            && !obs.gauge_stale
            && !vbus_hold_raise
            && vbat <= obs.eff_setpoint - 5
            && !rising_to_sp
            && vbus_near_floor
            && obs.ibat_ibus.0 - obs.target.0 > deadband_bus;
        if !qualifying {
            self.clear();
            return None;
        }

        if !self.armed {
            self.armed = true;
            self.elapsed_ms = 0;
            self.anchor_vbus_mv = obs.vbus_mv;
            return None;
        }
        if self.anchor_vbus_mv - obs.vbus_mv >= PPS_VBUS_FLOOR_DROP_RESET_MV {
            // Kernel is actively stepping VBUS down; re-anchor and keep waiting.
            self.elapsed_ms = 0;
            self.anchor_vbus_mv = obs.vbus_mv;
            return None;
        }
        self.anchor_vbus_mv = self.anchor_vbus_mv.max(obs.vbus_mv);
        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms.max(1) as u64);
        if self.elapsed_ms < PPS_VBUS_FLOOR_HOLD_MS {
            return None;
        }

        let offset_bus = obs
            .series
            .cell_to_bus(CellMa(PPS_FLOOR_RELIEF_OFFSET_CELL_MA), obs.v_high_ok)
            .0;
        let mut relief = (obs.ibat_ibus.0 - offset_bus).max(300);
        if let Some(sc) = ov_soft_cap {
            relief = relief.min(sc.0);
        }
        self.clear();
        (relief > obs.target.0).then_some(BusMa(relief))
    }
}
