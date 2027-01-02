// SPDX-License-Identifier: GPL-2.0-only
// Pure, deterministic charging state machine (`ControlEngine::step_tick`).
// Models all operating modes as a mutually exclusive algebraic state machine (`ChargePhase`)
// and outputs a declarative `DesiredHw` snapshot reconciled idempotently by the thin I/O shell.

use crate::config::Config;
use crate::control::arbiter::{ArbiterReq, MinArbiter, MinVotes, OvervoltCutReq, VoteSource};
use crate::control::contract::{
    ControlOut, CsvRowData, DesiredHooks, DesiredHw, StartupObs, StateSnapshot, StockCsvSample,
    StockCsvTracker, ThermalSnapshot, TickEvent, TickObs, TickOutput,
};
use crate::control::pacer::{ActuatorPacer, ActuatorProfile, PacerInput};
use crate::control::pid::{
    CvInput, DynamicsObs, GaugeTracker, HwTripObs, VoltageCvVoter, CP_VBUS_CUT_MIN_INTERVAL_MS,
    CP_VBUS_CUT_PCT, CP_VBUS_FAST_POLL_MARGIN_MV, GAUGE_STALE_TIMEOUT_MS, HW_TRIP_DERATE_PCT,
    LOW_TEMP_HOLD_01C, LOW_TEMP_RESUME_01C,
};
use crate::control::proto::{
    is_cp_vbus_in_11v_band, pps_floor_stall_min_target, FailsafeCutReq, FastProto,
    TimerResetStrategy,
};
use crate::control::thermal::{
    update_cool_mode, TfgGuardState, ThermalInput, ThermalState,
};
use crate::control::thresholds::{
    compute_eff_thresholds_full, desired_ladder_mode, effective_temp_bounds_with_svooc,
    pps_55w_unlock_active as eval_pps_55w_unlock_active, should_conservative_engage,
    timer_reset_floor, EffThresholds, FullTermOutcome, FullTermSample, FullTermTracker,
    KernelSafetyShadowTracker, LadderMode, PpsUnlockStat, SampleGate, SustainedPeakTracker,
    SvoocStat, TempBounds, TrThrottleObs, TrThrottleTracker, TrVerify, TrVerifyOutcome, WarmStat,
};
use crate::device::{DevicePolicy, PlatformCaps, SocVendor};
use crate::power::{cap_for_proto_req, cap_sample_is_placeholder, CapSanityObs, ProtoCapReq};
use crate::sys::{is_valid_cell_vbat_mv, BatteryLog, MODULE_VERSION};
use crate::units::{BusMa, CellMa, CellMv, Temp01C};

pub(crate) const FAILSAFE_MAX_TRIPS: u8 = 2;
const FAILSAFE_RECOVER_DERATE_PCT: i64 = 80;
/// Adaptive session CV voltage backoff (mV) applied after a 1st FAILSAFE recovery
/// to widen headroom below `failsafe` on marginal/aging cells without affecting healthy sessions.
const FAILSAFE_RECOVER_SETPOINT_BACKOFF_MV: i64 = 20;
/// Quiescent high-SOC FAILSAFE_HOLD recovery:
/// 1) When `CHG_DISABLE=1` holds zero-current rest (`ibat <= 50mA`) below `warn_zone - 60mV`
///    (`setpoint - 120mV`, e.g. 4440mV OP13 / 4350mV PJD110) for >= 5s, allow derated re-engage;
/// 2) If resting OCV at very high SOC (e.g. >=92%) stays above `calm_vbat_max` but remains safely
///    below `stop_zone - 30mV` at zero current for >= 30s, hand over cleanly to stock (`FailsafeBreaker`)
///    so `CHG_DISABLE=1` can never permanently deadlock late-CV charging.
const FAILSAFE_CALM_RECOVER_MARGIN_MV: i64 = 60;
const FAILSAFE_CALM_RECOVER_MS: u64 = 5000;
const FAILSAFE_HIGH_SOC_HANDOVER_MS: u64 = 30_000;
const FAILSAFE_CALM_MAX_IBAT_MA: i64 = 50;
/// SOC threshold at which `oplus_vooc_fastchg_work` enables its monotonic `pre_ret_info` ratchet.
pub(crate) const ADSP_VOOC_RATCHET_SOC: i64 = 76;
/// Short-window debounce (ms) riding through single-tick `cpa_power=0` / placeholder cap glitches
/// while `Active` / `AdspVoocAssist` stays on the same high-voltage protocol, and single-tick
/// `vbus=29 mV` glitches in `AdspVoocAssist` (aligned with `try_bus_drop`'s 3500 ms debounce).
const ACTIVE_CAP_INVALID_DEBOUNCE_MS: u64 = 3500;
const ADSP_LOW_VBUS_DEBOUNCE_MS: u64 = 3500;
/// QCOM coprocessor `PPSMonitorThread` `timer[1]` MOS watchdog guard threshold (ms):
/// release cleanly to stock just ahead of firmware's `3000 ms` `MOS_TIMEOUT`.
pub(crate) const QCOM_PPS_MOS_WD_GUARD_MS: u64 = 2600;

pub(crate) fn compute_failsafe_derate_cap(
    trip_ibus: i64,
    target_current: i64,
    derate_floor_ma: i64,
    cap_current: i64,
    prev_ovp_cap: Option<BusMa>,
) -> BusMa {
    let base = if trip_ibus > 0 { trip_ibus } else { target_current };
    let mut next = (base * FAILSAFE_RECOVER_DERATE_PCT / 100).max(derate_floor_ma.max(500));
    if cap_current > 0 {
        next = next.min(cap_current);
    }
    if let Some(prev) = prev_ovp_cap {
        next = next.min(prev.0);
    }
    BusMa(next.max(300))
}

pub(crate) fn post_timer_reset_target(
    prev_target: BusMa,
    post_ibus: BusMa,
    discharging: bool,
    ramp_coarse_ma: i64,
    cap_current: BusMa,
    ceiling: BusMa,
) -> BusMa {
    let reclamp = if !discharging && post_ibus.0 > 0 {
        let boost = if ramp_coarse_ma == 0 {
            100
        } else {
            ramp_coarse_ma.max(500)
        };
        (post_ibus.0 + boost).max(2000)
    } else {
        2000
    };
    let mut t = prev_target.0.min(reclamp);
    if cap_current.0 > 0 {
        t = t.min(cap_current.0);
    }
    if ceiling.0 > 0 {
        t = t.min(ceiling.0);
    }
    let floor = if cap_current.0 > 0 { 500.min(cap_current.0) } else { 500 };
    BusMa(t.max(floor).max(0))
}

const fn is_ht_hold_active(
    ht_hold_exists: bool,
    temp: Option<i64>,
    max_t: i64,
    res_t: i64,
) -> bool {
    match temp {
        Some(tv) => tv >= max_t || (ht_hold_exists && tv > res_t),
        None => ht_hold_exists,
    }
}

// ============================================================================
// Internal Active-Tick Contexts
// ============================================================================

/// Named hook eligibility gates derived once per tick from current phase, protocol & battery state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HookGates {
    warm: bool,
    svooc_warm: bool,
    shell_eligible: bool,
    is_svooc: bool,
}

/// Shared per-tick immutable context for `step_active` sub-checks.
#[derive(Clone, Copy)]
struct ActiveTickCtx {
    proto: FastProto,
    v_high: bool,
    eff_cap: i64,
    ibat_ibus: BusMa,
    ceiling: BusMa,
    tfg_protect: Option<BusMa>,
    kernel_safety: Option<BusMa>,
}

/// Unified emergency / protection cut variants handled by `commit_cut_decision()`.
#[derive(Clone, Copy)]
enum CutKind {
    Emerg { exceed_mv: i64, step_pct: i64 },
    HardRed,
    HwTrip,
    CpHeadroom,
}

/// Unified parameters for all emergency/overvolt/CP/HW-trip current cuts.
struct CutRequest {
    kind: CutKind,
    cut_target: BusMa,
    eff_cap: i64,
    ceiling: BusMa,
    tfg_protect: Option<BusMa>,
    kernel_safety: Option<BusMa>,
    count_episode: bool,
    csv_tag: &'static str,
    log_prefix: String,
}

// ============================================================================
// Mutually Exclusive Algebraic State Machine
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoldState {
    FailsafeLatch {
        calm_since_ms: u64,
        rest_since_ms: u64,
    },
    FailsafeBreaker,
    HighTemp,
    LowTemp,
    PlcBypass { clear_hits: u8, timeout_hits: u8 },
    DoneFull,
    DropLatched,
}

/// State that exists ONLY during active fast-charge control (dropped automatically on exit).
#[derive(Clone, Debug)]
pub(crate) struct ActiveSession {
    pub(crate) proto: FastProto,
    pub(crate) pacer: ActuatorPacer,
    pub(crate) target: BusMa,
    pub(crate) ceiling: BusMa,
    pub(crate) last_written: BusMa,
    pub(crate) last_win_voter: Option<VoteSource>,
    pub(crate) cv: VoltageCvVoter,
    pub(crate) gauge: GaugeTracker,
    pub(crate) full_term: FullTermTracker,
    pub(crate) peak_tracker: SustainedPeakTracker,
    pub(crate) safety_shadow: KernelSafetyShadowTracker,
    pub(crate) saw_high_v: bool,
    pub(crate) tr_throttle: TrThrottleTracker,
    pub(crate) renegotiate_until_ms: u64,
    pub(crate) drop_lo_since_ms: u64,
    pub(crate) gate_log_ms: u64,
    pub(crate) last_timer_reset_ms: u64,
    /// Active post-`TIMER_RESET` recovery/hold verifier (auto-dropped on any exit or protocol switch).
    pub(crate) tr_verify: Option<TrVerify>,
    pub(crate) failsafe_hits: i64,
    pub(crate) failsafe_gate: SampleGate,
    pub(crate) failsafe_trip_ibus: i64,
    pub(crate) overvolt_gate: SampleGate,
    pub(crate) overvolt_level: u8,
    pub(crate) last_hard_red_ep_seq: u64,
    pub(crate) zero_ibat_hits: i64,
    pub(crate) pps_zero_ibat_since_ms: u64,
    pub(crate) cap_invalid_since_ms: u64,
    pub(crate) ladder_dead: bool,
}

impl ActiveSession {
    fn new(proto: FastProto, has_ufcs_pr: bool, now_ms: u64) -> Self {
        let mut cv = VoltageCvVoter::default();
        cv.reset_for_proto_switch(now_ms);
        let mut gauge = GaugeTracker::default();
        gauge.reset();
        gauge.engage_ms = now_ms;
        Self {
            proto,
            pacer: ActuatorPacer::new(ActuatorProfile::for_active(proto, has_ufcs_pr)),
            target: BusMa(0),
            ceiling: BusMa(0),
            last_written: BusMa(-1),
            last_win_voter: None,
            cv,
            gauge,
            full_term: FullTermTracker::default(),
            peak_tracker: SustainedPeakTracker::default(),
            safety_shadow: KernelSafetyShadowTracker::default(),
            saw_high_v: false,
            tr_throttle: TrThrottleTracker::default(),
            renegotiate_until_ms: 0,
            drop_lo_since_ms: 0,
            gate_log_ms: 0,
            last_timer_reset_ms: now_ms,
            tr_verify: None,
            failsafe_hits: 0,
            failsafe_gate: SampleGate::default(),
            failsafe_trip_ibus: 0,
            overvolt_gate: SampleGate::default(),
            overvolt_level: 0,
            last_hard_red_ep_seq: 0,
            zero_ibat_hits: 0,
            pps_zero_ibat_since_ms: 0,
            cap_invalid_since_ms: 0,
            ladder_dead: false,
        }
    }
}

/// AP-side thermal/T_FG/warm-hook assist state for Qualcomm ADSP/SOCCP SVOOC (no PID, no voltage-curve hooks).
#[derive(Clone, Debug)]
pub(crate) struct AdspAssistSession {
    pub(crate) vooc_curr_ma: BusMa,
    pub(crate) ceiling: BusMa,
    pub(crate) pacer: ActuatorPacer,
    pub(crate) safety_shadow: KernelSafetyShadowTracker,
    pub(crate) low_vbus_since_ms: u64,
    pub(crate) cap_invalid_since_ms: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum ChargePhase {
    Idle,
    Hold(HoldState),
    Active(Box<ActiveSession>),
    AdspVoocAssist(Box<AdspAssistSession>),
}

/// Hysteresis battery-temperature gate for `shell_back/emul_temp` injection (0.1°C).
/// UFCS/PPS: arms at >=37.0°C and releases at <=35.0°C (preserves real skin temp during cold charging).
/// SVOOC (`SVOOC_CV_ENABLE=1`): arms at >=33.0°C (above kernel 32.1°C `oplus_comm_check_shell_temp`
/// cutoff, ahead of OEM 38.0°C SVOOC shell derate) and releases at <=31.5°C.
pub(crate) const SHELL_GATE_ON_01C: i64 = 370;
pub(crate) const SHELL_GATE_OFF_01C: i64 = 350;
pub(crate) const SHELL_GATE_SVOOC_ON_01C: i64 = 330;
pub(crate) const SHELL_GATE_SVOOC_OFF_01C: i64 = 315;

/// Plug-in session memory surviving across `Active -> Hold/Idle -> Active`.
#[derive(Clone, Debug, Default)]
pub(crate) struct SessionMemory {
    pub(crate) thermal: ThermalState,
    pub(crate) tfg_guard: TfgGuardState,
    pub(crate) csv_tail: StockCsvTracker,
    pub(crate) shell_gate_active: bool,
    pub(crate) cool_mode_active: bool,
    pub(crate) night_active: bool,
    pub(crate) dropped_to_5v: bool,
    pub(crate) drop_count: i64,
    pub(crate) last_drop_ms: u64,
    pub(crate) drop_soc_ref: i64,
    pub(crate) drop_temp_ref: i64,
    pub(crate) timer_reset_count: i64,
    /// Per-protocol bitmask (`FastProto::tr_latch_bit()`) disabling on-demand Timer Reset
    /// after a failed reset or relapse without cross-contaminating other protocols.
    pub(crate) tr_latched_mask: u8,
    pub(crate) proto_lost_hits: i64,
    pub(crate) failsafe_trip_count: u8,
    pub(crate) ovp_cap_ma: Option<BusMa>,
    pub(crate) ovp_backoff_mv: i64,
    pub(crate) conservative_cell: bool,
}

impl SessionMemory {
    pub(crate) const fn is_tr_latched(&self, proto: FastProto) -> bool {
        (self.tr_latched_mask & proto.tr_latch_bit()) != 0
    }

    pub(crate) fn latch_tr(&mut self, proto: FastProto) {
        self.tr_latched_mask |= proto.tr_latch_bit();
    }
}

pub(crate) struct ControlEngine {
    pub(crate) cfg: Config,
    pub(crate) policy: DevicePolicy,
    pub(crate) caps: PlatformCaps,
    pub(crate) eff: EffThresholds,
    pub(crate) phase: ChargePhase,
    pub(crate) session: SessionMemory,
    pub(crate) batt: BatteryLog,
    boot_proto: (u8, u8, u8),
    cell_series_cfg_last: u8,
    proto_safety_logged: bool,
    tick: u64,
    cap_current: i64,
    cap_valid: bool,
    cap_logged: i64,
    fetch_fail: i64,
    pub(crate) last_chgtype: i64,
    ladder_health_ms: u64,
    init_temp: Option<i64>,
    pub(crate) write_fail: bool,
    pub(crate) preserve_chg_disable: bool,
    pub(crate) clean_unplug_exit: bool,
}

impl ControlEngine {
    pub(crate) fn new(
        mut cfg: Config,
        policy: DevicePolicy,
        caps: PlatformCaps,
        cvchg_loaded: bool,
    ) -> (Self, Vec<String>) {
        let mut logs = Vec::new();
        if let Some(w) = cfg.above_device_fv_warning(&policy) {
            logs.push(w);
        }
        let proto_safety_logged = if !cfg.enforce_protocol_safety() {
            logs.push("ALL_PROTOCOLS_DISABLED fail-closed -> PPS_ENABLE=1".to_string());
            true
        } else {
            false
        };
        let eff = compute_eff_thresholds_full(
            &cfg,
            15,
            cvchg_loaded && cfg.ladder_hook_enable == 1,
            policy.pps_no_ladder_clamp.0,
        );
        let boot_proto = (cfg.ufcs_enable, cfg.vooc_enable, cfg.pps_enable);
        let cell_series_cfg_last = cfg.cell_series;
        let engine = Self {
            cfg,
            policy,
            caps,
            eff,
            phase: ChargePhase::Idle,
            session: SessionMemory::default(),
            batt: BatteryLog::default(),
            boot_proto,
            cell_series_cfg_last,
            proto_safety_logged,
            tick: 0,
            cap_current: 0,
            cap_valid: false,
            cap_logged: 0,
            fetch_fail: 0,
            last_chgtype: 0,
            ladder_health_ms: 0,
            init_temp: None,
            write_fail: false,
            preserve_chg_disable: false,
            clean_unplug_exit: false,
        };
        (engine, logs)
    }

    // ---- Queries & Snapshots ----

    pub(crate) fn active(&self) -> Option<&ActiveSession> {
        match &self.phase {
            ChargePhase::Active(a) => Some(a),
            _ => None,
        }
    }

    fn active_mut(&mut self) -> Option<&mut ActiveSession> {
        match &mut self.phase {
            ChargePhase::Active(a) => Some(a),
            _ => None,
        }
    }

    /// Invalidate cached hardware target after I/O clears the active current node during Timer Reset.
    pub(super) fn mark_tr_hw_cleared(&mut self) {
        if let Some(a) = self.active_mut() {
            a.last_written = BusMa(-1);
        }
    }

    /// Record a transient I/O abort at the start of Timer Reset without releasing `Active`.
    pub(super) fn abort_tr_io(&mut self, now_ms: u64) {
        if let Some(a) = self.active_mut() {
            a.last_timer_reset_ms = now_ms;
            a.cv.last_ms = now_ms;
        }
        self.session.thermal.reset_window(self.batt.batt_temp, now_ms);
    }

    pub(crate) fn is_engaged(&self) -> bool {
        matches!(self.phase, ChargePhase::Active(_))
    }

    pub(crate) fn is_adsp_assist(&self) -> bool {
        matches!(self.phase, ChargePhase::AdspVoocAssist(_))
    }

    pub(crate) fn is_failsafe_latched(&self) -> bool {
        matches!(self.phase, ChargePhase::Hold(HoldState::FailsafeLatch { .. }))
    }

    pub(crate) fn is_high_temp_hold(&self) -> bool {
        matches!(self.phase, ChargePhase::Hold(HoldState::HighTemp))
    }

    pub(crate) fn target_ma(&self) -> i64 {
        match &self.phase {
            ChargePhase::Active(a) => a.target.0,
            ChargePhase::AdspVoocAssist(adsp) => adsp.vooc_curr_ma.0,
            _ => 0,
        }
    }

    /// Read-only CV-zone telemetry indicator (`vbat >= stop` or `soc >= soc_cv_only`).
    /// Informational for WebUI/state.txt and termination/quantum floor; NEVER locks upward regulation.
    const fn is_in_cv_zone(&self) -> bool {
        self.batt.vbat_mv >= self.eff.stop || self.batt.ui_soc >= self.cfg.soc_cv_only
    }

    pub(crate) fn phase_name(&self) -> &'static str {
        match &self.phase {
            ChargePhase::Hold(HoldState::FailsafeLatch { .. }) => "failsafe",
            ChargePhase::Hold(HoldState::FailsafeBreaker) => "failsafe_latched",
            ChargePhase::Hold(HoldState::HighTemp) => "high_temp",
            ChargePhase::Hold(HoldState::LowTemp) => "low_temp",
            ChargePhase::Hold(HoldState::PlcBypass { .. }) => "bypass",
            ChargePhase::Hold(HoldState::DoneFull) => "done_full",
            ChargePhase::Hold(HoldState::DropLatched) => "drop_latched",
            ChargePhase::Active(_) if self.is_in_cv_zone() => "cv_only",
            ChargePhase::Active(_) => "engaged",
            ChargePhase::AdspVoocAssist(_) => "adsp_assist",
            ChargePhase::Idle if self.session.failsafe_trip_count >= FAILSAFE_MAX_TRIPS => {
                "failsafe_latched"
            }
            ChargePhase::Idle
                if self.session.drop_count > 0
                    && self.session.drop_count >= self.cfg.max_reengage =>
            {
                "drop_latched"
            }
            ChargePhase::Idle => "idle",
        }
    }

    pub(crate) fn state_snapshot(&self) -> StateSnapshot {
        let in_cv = self.is_in_cv_zone();
        let (engaged, in_cv_zone, target_ma, ceiling_ma, thermal_pred) = match &self.phase {
            ChargePhase::Active(a) => (
                true,
                in_cv,
                a.target.0,
                if a.ceiling.0 > 0 { a.ceiling.0 } else { self.session.thermal.ceil },
                if self.session.thermal.init { self.session.thermal.pred } else { self.batt.batt_temp },
            ),
            ChargePhase::AdspVoocAssist(adsp) => (
                false,
                false,
                adsp.vooc_curr_ma.0,
                if adsp.ceiling.0 > 0 {
                    adsp.ceiling.0
                } else {
                    adsp.vooc_curr_ma.0
                },
                if self.session.thermal.init { self.session.thermal.pred } else { self.batt.batt_temp },
            ),
            _ => (false, false, 0, 0, 0),
        };
        let mask = u8::from(self.cfg.ufcs_enable != self.boot_proto.0)
            | (u8::from(self.cfg.vooc_enable != self.boot_proto.1) << 1)
            | (u8::from(self.cfg.pps_enable != self.boot_proto.2) << 2);
        StateSnapshot {
            phase: self.phase_name(),
            engaged,
            in_cv_zone,
            target_ma,
            ceiling_ma,
            thermal_pred,
            timer_count: self.session.timer_reset_count,
            drop_count: self.session.drop_count,
            proto_replug_mask: mask,
        }
    }

    pub(super) fn thermal_snapshot(&self) -> ThermalSnapshot {
        ThermalSnapshot {
            temp01: self.batt.batt_temp,
            pred: if self.session.thermal.init { self.session.thermal.pred } else { self.batt.batt_temp },
            ith_cur: self.session.thermal.ith_cur,
            ceil: self.session.thermal.ceil,
        }
    }

    pub(crate) fn needs_health_check(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.ladder_health_ms) >= 60_000
    }

    pub(crate) fn mark_write_fail(&mut self) {
        self.write_fail = true;
    }

    pub(crate) fn latch_tr_unavailable(&mut self, proto: FastProto) {
        self.session.latch_tr(proto);
        if let Some(a) = self.active_mut() {
            if a.proto == proto {
                a.tr_verify = None;
            }
        }
    }

    pub(crate) fn on_clear_chg_disable_failed(&mut self) {
        self.enter_phase(
            ChargePhase::Hold(HoldState::FailsafeLatch {
                calm_since_ms: 0,
                rest_since_ms: 0,
            }),
            false,
        );
        self.write_fail = true;
    }

    pub(crate) fn v_high_ok(&self) -> bool {
        let th = FastProto::from_chgtype(self.batt.charge_type)
            .map_or(5000, FastProto::high_v_mv);
        self.batt.wired_vbus_mv > th
    }

    pub(crate) fn ibat_ibus(&self) -> BusMa {
        self.policy
            .cell_series
            .cell_to_bus(CellMa(self.batt.ibat_ma), self.v_high_ok())
    }

    pub(crate) fn effective_cap_ma(&self) -> i64 {
        match self.session.ovp_cap_ma {
            Some(ovp) if self.cap_current > 0 => self.cap_current.min(ovp.0),
            Some(ovp) => ovp.0,
            None => self.cap_current,
        }
    }

    pub(crate) fn temp_bounds(
        &self,
        warm_stat: Option<&WarmStat>,
        svooc_stat: Option<&SvoocStat>,
    ) -> TempBounds {
        let proto = FastProto::from_chgtype(self.batt.charge_type).map(FastProto::chgtype);
        effective_temp_bounds_with_svooc(&self.cfg, &self.policy, warm_stat, svooc_stat, proto)
    }

    /// Authoritative protocol eligibility gate: UFCS/PPS require votable support;
    /// SVOOC(14) additionally requires `VOOC_ENABLE=1`, `SVOOC_CV_ENABLE=1` (enabled by default;
    /// `0` acts as a manual conf-only bypass escape hatch), AP VOOCPHY hardware (DT 2/3, or runtime
    /// `ap_seen > 0` when DT is absent — never when DT=1 ADSP), loaded `cvchg.ko`, and verified
    /// kernel `svooc_stat` hooks.
    pub(crate) fn proto_eligible(
        &self,
        proto: FastProto,
        cvchg_loaded: bool,
        svooc_stat: Option<&SvoocStat>,
    ) -> bool {
        match proto {
            FastProto::Ufcs => self.caps.has_ufcs_curr,
            FastProto::Pps => self.caps.has_pps_curr,
            FastProto::Svooc => {
                let ap_ok = self.caps.has_ap_voocphy
                    || (!self.caps.ap_voocphy_known_adsp
                        && svooc_stat.is_some_and(|s| s.hooks_ready() && s.ap_seen > 0));
                self.cfg.vooc_enable == 1
                    && self.cfg.svooc_cv_enable == 1
                    && ap_ok
                    && cvchg_loaded
                    && svooc_stat.is_some_and(SvoocStat::hooks_ready)
            }
        }
    }

    /// Unified OEM safety ceiling combining `*_CURR/status` safety voters and SVOOC slave-CP fault latch.
    fn effective_kernel_safety(proto: FastProto, obs: &TickObs) -> Option<BusMa> {
        let vot_ks = obs
            .kernel_safety
            .vote
            .as_ref()
            .map(|v| BusMa(v.limit.0.max(0)));
        let cp_ks = if proto == FastProto::Svooc {
            obs.svooc_stat.as_ref().and_then(SvoocStat::cp_fault_cap_ma)
        } else {
            None
        };
        match (vot_ks, cp_ks) {
            (Some(v), Some(c)) => Some(BusMa(v.0.min(c.0))),
            (Some(v), None) => Some(v),
            (None, Some(c)) => Some(c),
            (None, None) => None,
        }
    }

    pub(crate) fn refresh_eff(&mut self, cvchg_loaded: bool) {
        let ct = FastProto::from_chgtype(self.batt.charge_type).map_or(15, FastProto::chgtype);
        let ladder_avail = cvchg_loaded
            && self.cfg.ladder_hook_enable == 1
            && !self.active().is_some_and(|a| a.ladder_dead);
        let base = compute_eff_thresholds_full(
            &self.cfg,
            ct,
            ladder_avail,
            self.policy.pps_no_ladder_clamp.0,
        );
        self.eff = base.with_backoff(self.session.ovp_backoff_mv);
    }

    fn hook_gates(
        &self,
        tb: TempBounds,
        cvchg_loaded: bool,
        svooc_stat: Option<&SvoocStat>,
        svooc_hard_stopped: bool,
    ) -> HookGates {
        let cur_proto = FastProto::from_chgtype(self.batt.charge_type);
        let is_svooc = cur_proto == Some(FastProto::Svooc);
        let is_ufcs_or_pps = matches!(cur_proto, Some(FastProto::Ufcs | FastProto::Pps));
        let is_preneg = self.batt.wired_online == 1 && self.batt.charge_type == 0;
        // Hot cold-plug (>= 41.0°C, < 100% SOC): stock 44°C WARM blocks fast-charge handshake while
        // the charger briefly stays on BC1.2 DCP(4) 5V; pre-arm WARM hooks so handshake can proceed,
        // while keeping normal-temp 5V DCP / 18W PD(6) / post-100% 5V trickle strictly untouched.
        let is_hv_fast = cur_proto.is_some() && self.v_high_ok();
        let is_hot_dcp_preneg = self.batt.wired_online == 1
            && self.batt.charge_type == 4
            && self.batt.batt_temp >= 410
            && self.batt.wired_vbus_mv < 6000;
        let post_full_5v_trickle = self.batt.ui_soc >= 100 && !is_hv_fast;
        let adsp_svooc_ready = self.cfg.vooc_enable == 1
            && self.cfg.svooc_cv_enable == 1
            && self.caps.supports_adsp_vooc_assist();
        let online_not_held = self.batt.wired_online == 1
            && !matches!(self.phase, ChargePhase::Hold(_))
            && !post_full_5v_trickle;
        let temp_ok_warm = self.batt.batt_temp >= LOW_TEMP_HOLD_01C
            && self.batt.batt_temp < tb.engage_max.0
            && self.batt.batt_temp < tb.full_hook_max.0;

        let warm =
            online_not_held && (is_ufcs_or_pps || is_preneg || is_hot_dcp_preneg) && temp_ok_warm;
        let svooc_warm = online_not_held
            && !svooc_hard_stopped
            && (is_svooc || is_preneg || is_hot_dcp_preneg)
            && (self.proto_eligible(FastProto::Svooc, cvchg_loaded, svooc_stat)
                || (adsp_svooc_ready && cvchg_loaded))
            && temp_ok_warm;
        let adsp_shell = adsp_svooc_ready
            && (is_svooc || is_hot_dcp_preneg)
            && online_not_held
            && self.batt.batt_temp >= LOW_TEMP_HOLD_01C
            && self.batt.batt_temp < tb.engage_max.0;
        let shell_eligible = self.cfg.shell_temp_inject == 1
            && self.caps.has_shell_back_tz
            && (warm || svooc_warm || adsp_shell);
        HookGates {
            warm,
            svooc_warm,
            shell_eligible,
            is_svooc,
        }
    }

    fn update_shell_gate(&mut self, obs: &TickObs) {
        let tb = self.temp_bounds(obs.warm_stat.as_ref(), obs.svooc_stat.as_ref());
        let svooc_hard_stopped = self.active().is_some_and(|a| {
            a.proto == FastProto::Svooc && a.target.0 < a.proto.min_active_bus_ma()
        });
        let gates = self.hook_gates(
            tb,
            obs.cvchg_loaded,
            obs.svooc_stat.as_ref(),
            svooc_hard_stopped,
        );
        if !gates.shell_eligible {
            self.session.shell_gate_active = false;
            return;
        }
        let (on_t, off_t) = if gates.is_svooc {
            (SHELL_GATE_SVOOC_ON_01C, SHELL_GATE_SVOOC_OFF_01C)
        } else {
            (SHELL_GATE_ON_01C, SHELL_GATE_OFF_01C)
        };
        if self.batt.batt_temp >= on_t {
            self.session.shell_gate_active = true;
        } else if self.batt.batt_temp <= off_t {
            self.session.shell_gate_active = false;
        }
    }

    /// Derive the complete declarative desired hardware state directly from `self.phase` (pure `&self`).
    pub(crate) fn desired_hw(
        &self,
        warm_stat: Option<&WarmStat>,
        svooc_stat: Option<&SvoocStat>,
        pps_unlock_stat: Option<&PpsUnlockStat>,
        cvchg_loaded: bool,
        force_write: bool,
    ) -> DesiredHw {
        let tb = self.temp_bounds(warm_stat, svooc_stat);
        let ht = self.is_high_temp_hold();
        let fs = self.is_failsafe_latched();
        let eff_cap = self.effective_cap_ma();

        let (control, svooc_hard_stopped) = match &self.phase {
            ChargePhase::Active(a) => {
                let mut q_cap = (eff_cap > 0).then_some(eff_cap);
                if a.last_win_voter == Some(VoteSource::KernelSafety) {
                    let ks_cap = a.target.0.max(0);
                    q_cap = Some(q_cap.map_or(ks_cap, |c| c.min(ks_cap)));
                }
                let in_cv = self.is_in_cv_zone();
                let bus_ma = a.pacer.committed_ma().unwrap_or_else(|| {
                    a.pacer.profile().quantize(a.target.0, in_cv, q_cap)
                });
                // Fail-closed semantic guard for SVOOC: `svooc_ibus_ma=0` means passthrough release
                // and `1..299` returns `-EINVAL`. When safety arbitration drives SVOOC below its
                // representable minimum (e.g. OEM hard-stop `v == 0` or `v < 300`), release to stock
                // so OEM `VOOC_CURR` / `VOOC_DISABLE` protection executes unimpeded.
                if a.target.0 < a.proto.min_active_bus_ma() || bus_ma < a.proto.min_active_bus_ma()
                {
                    (
                        ControlOut::Released {
                            clear_proto_disables: ht,
                        },
                        true,
                    )
                } else {
                    (
                        ControlOut::Active {
                            proto: a.proto,
                            bus_ma,
                            force_write,
                        },
                        false,
                    )
                }
            }
            ChargePhase::AdspVoocAssist(adsp) => (
                ControlOut::AdspAssist {
                    vooc_curr_ma: adsp.vooc_curr_ma.0,
                },
                false,
            ),
            _ => (
                ControlOut::Released {
                    clear_proto_disables: ht,
                },
                false,
            ),
        };

        let active_proto = self.active().map(|a| a.proto);
        let temp_ok_for_hooks =
            self.batt.batt_temp >= LOW_TEMP_HOLD_01C && self.batt.batt_temp < tb.full_hook_max.0;
        let allow_ufcs_pps = matches!(active_proto, Some(FastProto::Ufcs | FastProto::Pps))
            && temp_ok_for_hooks
            && self.caps.supports_proto(self.batt.charge_type);
        let allow_svooc = active_proto == Some(FastProto::Svooc)
            && !svooc_hard_stopped
            && temp_ok_for_hooks
            && self.proto_eligible(FastProto::Svooc, cvchg_loaded, svooc_stat);

        let gates = self.hook_gates(tb, cvchg_loaded, svooc_stat, svooc_hard_stopped);
        let ladder_dead = self.active().is_some_and(|a| a.ladder_dead);
        let ladder_mode = if allow_ufcs_pps
            && cvchg_loaded
            && self.cfg.ladder_hook_enable == 1
            && !ladder_dead
        {
            desired_ladder_mode(
                self.eff.setpoint_mv(),
                &self.policy,
                self.batt.charge_type,
                self.caps.has_ufcs_pr,
                self.batt.batt_temp,
            )
        } else {
            LadderMode::Off
        };

        let shell_inject_val = (gates.shell_eligible && self.session.shell_gate_active)
            .then_some(self.cfg.shell_temp_inject_val);

        let temp_for_init = if self.batt.vbat_mv == 0 {
            self.init_temp
        } else {
            Some(self.batt.batt_temp)
        };
        let exiting = self.clean_unplug_exit || self.write_fail || self.fetch_fail >= 3;
        let svooc_init_temp_ok = !exiting
            && match temp_for_init {
                None => true,
                Some(t) => {
                    t >= LOW_TEMP_HOLD_01C && t < tb.engage_max.0 && t < tb.full_hook_max.0
                }
            };
        let svooc_init_cap_ma = if cvchg_loaded
            && !matches!(self.phase, ChargePhase::Hold(_))
            && !svooc_hard_stopped
            && svooc_init_temp_ok
        {
            crate::power::desired_svooc_init_cap_ma(
                self.cfg.svooc_cv_enable,
                self.cfg.vooc_enable,
                self.caps.has_ap_voocphy,
                self.cfg.svooc_cap_max,
                self.policy.svooc_cap_max().0,
            )
        } else {
            0
        };

        let pps_unlock_canary = pps_unlock_stat.is_some_and(|st| st.canary);
        let pps_unlock_55w = cvchg_loaded
            && !pps_unlock_canary
            && self.batt.charge_type == FastProto::Pps.chgtype()
            && self.caps.has_pps_curr
            && self.policy.pps_55w_unlockable
            && self.cfg.pps_enable == 1
            && self.cfg.pps_55w_unlock == 1
            && (allow_ufcs_pps || (gates.warm && !exiting));
        let pps_ibat_target_ma = if pps_unlock_55w {
            self.policy.pps_ibat_over_target_ma()
        } else {
            0
        };

        DesiredHw {
            control,
            chg_disable: fs,
            apply_proto_switches: !ht,
            ht_hold: ht,
            fv_target: self.cfg.fv_target,
            gauge_rate: self.cfg.gauge_rate,
            hooks: DesiredHooks {
                full: allow_ufcs_pps && self.cfg.full_hook_enable == 1,
                ladder: ladder_mode,
                ladder_mv: self.eff.ladder_mv,
                warm: gates.warm,
                pdo: allow_ufcs_pps && self.batt.charge_type == 15,
                pps_unlock_55w,
                pps_unlock_canary,
                pps_ibat_target_ma,
                svooc_full: allow_svooc && self.cfg.full_hook_enable == 1,
                svooc_warm: gates.svooc_warm,
                svooc_init_cap_ma,
                shell_inject_val,
            },
        }
    }

    // ---- Internal Helpers ----

    fn log(ev: &mut Vec<TickEvent>, msg: String) {
        ev.push(TickEvent::Log(msg));
    }

    fn csv(&self, ev: &mut Vec<TickEvent>, note: &str) {
        ev.push(TickEvent::Csv(CsvRowData {
            soc: self.batt.ui_soc,
            vbat_mv: self.batt.vbat_mv,
            ibat_ma: self.batt.ibat_ma,
            temp01: self.batt.batt_temp,
            vbus_mv: self.batt.wired_vbus_mv,
            chgtype: self.batt.charge_type,
            target_ma: self.target_ma(),
            note: note.to_string(),
        }));
    }

    fn maybe_emit_stock_tail_csv(&mut self, obs: &TickObs, ev: &mut Vec<TickEvent>) {
        if self.fetch_fail > 0 || obs.batt.is_none() {
            return;
        }
        let phase = self.phase_name();
        let ui_soc = self.batt.ui_soc;
        let is_controlling = matches!(
            self.phase,
            ChargePhase::Active(_) | ChargePhase::AdspVoocAssist(_)
        );
        if is_controlling {
            self.session.csv_tail.quiet_since_ms = None;
            self.session.csv_tail.quiesced = false;
        }
        if ev.iter().any(|e| matches!(e, TickEvent::Csv(_))) {
            self.session
                .csv_tail
                .observe_emitted(obs.now_ms, ui_soc, phase);
            return;
        }
        if is_controlling {
            return;
        }
        let online = self.batt.wired_online == 1 || obs.usb_online == Some(true);
        if !online {
            return;
        }
        if self.session.csv_tail.step_tail(StockCsvSample {
            now_ms: obs.now_ms,
            ui_soc,
            ibat_ma: self.batt.ibat_ma,
            discharging: self.batt.discharging,
            phase,
        }) {
            self.csv(ev, "stock_tail");
        }
    }

    fn finish_tick(
        &mut self,
        obs: &TickObs,
        mut events: Vec<TickEvent>,
        sleep_ms: u64,
        force_write: bool,
    ) -> TickOutput {
        self.maybe_emit_stock_tail_csv(obs, &mut events);
        self.update_shell_gate(obs);
        let has_timer_reset = events
            .iter()
            .any(|e| matches!(e, TickEvent::TimerReset(_)));
        let eff_cap = self.effective_cap_ma();
        let in_cv = self.is_in_cv_zone();
        if !has_timer_reset {
            if let ChargePhase::Active(a) = &mut self.phase {
                let mut hard_cap = (eff_cap > 0).then_some(eff_cap);
                if a.ceiling.0 > 0 {
                    hard_cap = Some(hard_cap.map_or(a.ceiling.0, |c| c.min(a.ceiling.0)));
                }
                if a.last_win_voter == Some(VoteSource::KernelSafety) {
                    let ks_cap = a.target.0.max(0);
                    hard_cap = Some(hard_cap.map_or(ks_cap, |c| c.min(ks_cap)));
                }
                let urgent_cut = force_write
                    || matches!(
                        a.last_win_voter,
                        Some(
                            VoteSource::KernelSafety
                                | VoteSource::Failsafe
                                | VoteSource::CpHeadroom
                                | VoteSource::OverVoltCut
                        )
                    );
                let pd = a.pacer.commit(PacerInput {
                    raw_ma: a.target.0,
                    hard_cap_ma: hard_cap,
                    in_cv_zone: in_cv,
                    urgent_cut,
                    now_ms: obs.now_ms,
                });
                if pd.dwell_held {
                    a.target = BusMa(pd.committed_ma);
                }
            }
        }
        let hw = self.desired_hw(
            obs.warm_stat.as_ref(),
            obs.svooc_stat.as_ref(),
            obs.pps_unlock_stat.as_ref(),
            obs.cvchg_loaded,
            force_write,
        );
        if !has_timer_reset {
            if let (ChargePhase::Active(a), ControlOut::Active { bus_ma, .. }) =
                (&mut self.phase, &hw.control)
            {
                if force_write || a.last_written.0 < 0 || *bus_ma != a.last_written.0 {
                    a.last_written = BusMa(*bus_ma);
                }
            }
        }
        TickOutput {
            hw,
            events,
            sleep_ms,
            exit_code: None,
        }
    }

    fn enter_phase(&mut self, next: ChargePhase, keep_thermal: bool) {
        self.phase = next;
        self.write_fail = false;
        self.last_chgtype = 0;
        self.session.thermal.hist.clear();
        self.session.thermal.hist_last_ms = 0;
        self.session.thermal.pred = 0;
        if keep_thermal {
            self.session.dropped_to_5v = true;
        } else {
            self.session.thermal.clear_all();
            self.session.tfg_guard.reset();
            self.session.dropped_to_5v = false;
        }
    }

    fn note_win_voter(&mut self, ev: &mut Vec<TickEvent>, voter: VoteSource, tgt: BusMa, wrote: bool) {
        let changed = self.active_mut().is_some_and(|a| {
            let c = a.last_win_voter != Some(voter);
            a.last_win_voter = Some(voter);
            c
        });
        if changed && wrote {
            let ceil = self.active().map_or(0, |a| a.ceiling.0);
            Self::log(
                ev,
                format!("ARBITER win={} target={}mA cap={} ceiling={}", voter.as_str(), tgt.0, self.cap_current, ceil),
            );
        }
    }

    fn adjust_thermal_for_target_change(&mut self, eff_tgt: i64, ev: &mut Vec<TickEvent>) {
        let Some(prev_tgt) = self.session.thermal.last_target else {
            return;
        };
        if !self.session.thermal.init || self.batt.discharging {
            return;
        }
        let target_dropped = eff_tgt < prev_tgt;
        let target_raised = eff_tgt > prev_tgt;
        let eff_cap = self.effective_cap_ma();
        let floor = self.cfg.derate_floor_ma;
        let ibus = self.ibat_ibus();
        let temp = self.batt.batt_temp;
        let in_cv = self.is_in_cv_zone();
        let Some(last_target) = self.active().map(|a| a.target.0) else {
            return;
        };

        // Target dropped: immediately anchor unused headroom to live current (protecting screen-on
        // or heavy background-load shunt dips so we never slash to an instantaneous load valley).
        if target_dropped {
            if temp >= eff_tgt {
                let anchor_ma = if ibus.0 <= 0
                    || (self.batt.led_on && ibus.0 < last_target)
                    || ibus.0 < last_target / 2
                {
                    last_target
                } else {
                    ibus.0.min(last_target)
                };
                if let Some(prev_ith) =
                    self.session
                        .thermal
                        .anchor_for_drop(crate::control::thermal::ThermalAnchorReq {
                            temp: Temp01C(temp),
                            target: Temp01C(eff_tgt),
                            live_ma: BusMa(anchor_ma),
                            floor: BusMa(floor),
                            cap: BusMa(eff_cap),
                            min_temp_margin: 0,
                            min_drop_ma: 1,
                        })
                {
                    Self::log(
                        ev,
                        format!(
                            "THERMAL_ANCHOR {}->{}mA (t={} >= tgt={} prev_tgt={})",
                            prev_ith, self.session.thermal.ith_cur, temp, eff_tgt, prev_tgt
                        ),
                    );
                }
            }
            return;
        }

        // Steady CV without a target drop: only trim genuinely stale headroom once strictly past
        // the +0.2°C deadband, and anchor strictly to `last_target` (never instantaneous `ibus`)
        // so screen-off background load dips can never cause an irreversible collapse.
        if !target_raised && in_cv && temp >= eff_tgt + 2 {
            if let Some(prev_ith) =
                self.session
                    .thermal
                    .anchor_for_drop(crate::control::thermal::ThermalAnchorReq {
                        temp: Temp01C(temp),
                        target: Temp01C(eff_tgt),
                        live_ma: BusMa(last_target),
                        floor: BusMa(floor),
                        cap: BusMa(eff_cap),
                        min_temp_margin: 2,
                        min_drop_ma: 300,
                    })
            {
                Self::log(
                    ev,
                    format!(
                        "THERMAL_ANCHOR {}->{}mA (stale CV headroom t={} >= tgt={}+2)",
                        prev_ith, self.session.thermal.ith_cur, temp, eff_tgt
                    ),
                );
            }
        }
    }

    fn run_thermal(&mut self, now_ms: u64) -> BusMa {
        let v_high = self.v_high_ok();
        let ibus = self.ibat_ibus();
        let (lock_raise, bypass) = self.active().map_or((false, false), |a| {
            let shunt_active = self.batt.led_on
                || self.batt.discharging
                || (v_high && self.batt.vbat_mv < self.eff.warn - 80 && ibus.0 < a.target.0 / 2);
            // Orthogonal lock_raise: only lock thermal ceiling while an OV/drop calm window is active;
            // normal CV & night->day transitions recover smoothly without any `pending_thermal_recover` hack.
            (
                a.cv.calm_active(now_ms),
                shunt_active && a.last_win_voter == Some(VoteSource::Thermal),
            )
        });
        self.session.thermal.step(ThermalInput {
            temp: Temp01C(self.batt.batt_temp),
            cap: BusMa(self.effective_cap_ma()),
            floor: BusMa(self.cfg.derate_floor_ma),
            target: Temp01C(self.cfg.effective_thermal_target(self.session.night_active)),
            now_ms,
            lock_raise,
            discharging: self.batt.discharging,
            v_high_ok: v_high,
            ibat_ibus: ibus,
            bypass_anti_windup: bypass,
        })
    }

    fn step_tfg_guard(
        &mut self,
        obs: &TickObs,
        ev: &mut Vec<TickEvent>,
        cap_ma: i64,
        floor_ma: i64,
    ) -> Option<BusMa> {
        let was_tfg = self.session.tfg_guard.active;
        let tfg_protect = self.session.tfg_guard.step(
            obs.tfg_stat,
            BusMa(cap_ma),
            BusMa(floor_ma),
            obs.now_ms,
        );
        if !was_tfg && self.session.tfg_guard.active {
            Self::log(
                ev,
                format!(
                    "TFG_PROTECT on tfg={} pred={} ceil={}mA (OEM TFG_VOTER 80.0C intact)",
                    self.session.tfg_guard.last_temp,
                    self.session.tfg_guard.pred_temp,
                    tfg_protect.map_or(cap_ma, |c| c.0)
                ),
            );
            self.csv(ev, "TFG_PROTECT");
        } else if was_tfg && !self.session.tfg_guard.active {
            Self::log(
                ev,
                format!(
                    "TFG_PROTECT cleared tfg={}",
                    self.session.tfg_guard.last_temp
                ),
            );
        }
        tfg_protect
    }

    fn pps_55w_unlock_active(&self, obs: &TickObs) -> bool {
        eval_pps_55w_unlock_active(
            self.batt.charge_type,
            &self.cfg,
            &self.policy,
            obs.cvchg_loaded,
            obs.pps_unlock_stat,
        )
    }

    fn update_cap(&mut self, ev: &mut Vec<TickEvent>, obs: &TickObs) {
        let (adapter_imax, ufcs_base_max) = if self.batt.charge_type == 15 {
            (obs.adapter_imax, obs.ufcs_base_max)
        } else {
            (0, 0)
        };
        let pps_55w_unlock_active = self.pps_55w_unlock_active(obs);
        let v_high = self.v_high_ok();
        let ibat_ibus = self.ibat_ibus();
        let engaged = self.is_engaged() || self.is_adsp_assist();
        let is_placeholder = cap_sample_is_placeholder(CapSanityObs {
            chgtype: self.batt.charge_type,
            v_high_ok: v_high,
            discharging: self.batt.discharging,
            engaged,
            vbus_mv: self.batt.wired_vbus_mv,
            ibat_ibus_ma: ibat_ibus.0,
            adp_mw: obs.adapter_power,
            cpa_mw: obs.cpa_power,
            adapter_imax,
            pps_55w_unlock_active,
        });
        let cap_opt = if is_placeholder {
            None
        } else {
            cap_for_proto_req(ProtoCapReq {
                chgtype: self.batt.charge_type,
                adp_mw: obs.adapter_power,
                cpa_mw: obs.cpa_power,
                ufcs_cap_max: self.cfg.ufcs_cap_max,
                pps_cap_max: self.cfg.pps_cap_max,
                svooc_cap_max: self.cfg.svooc_cap_max,
                adapter_imax,
                ufcs_base_max,
                pps_55w_unlock_active,
            })
        };
        match cap_opt {
            Some(pc) => {
                if let ChargePhase::Active(a) = &mut self.phase {
                    a.cap_invalid_since_ms = 0;
                } else if let ChargePhase::AdspVoocAssist(adsp) = &mut self.phase {
                    adsp.cap_invalid_since_ms = 0;
                }
                let prev_cap = self.cap_current;
                self.cap_current = pc.cap_ma;
                // When protocol cap rises mid-session (e.g. runtime 55W PPS unlock activating on tick 2
                // or hot-raising PPS_CAP_MAX) while thermal PI was un-derated at the previous cap ceiling,
                // lift `thermal.ith_cur` with the new cap so warming `slope60 > 0` cannot pin charging at 3A,
                // strictly gated against the active (day/night) effective thermal target.
                let eff_thermal_tgt = self.cfg.effective_thermal_target(self.session.night_active);
                if prev_cap > 0
                    && self.cap_current > prev_cap
                    && self.session.thermal.init
                    && self.session.thermal.ith_cur >= prev_cap
                    && self.batt.batt_temp < eff_thermal_tgt - 5
                {
                    self.session.thermal.ith_cur = self.cap_current;
                    self.session.thermal.ceil = self.cap_current;
                }
                if self.cap_current != self.cap_logged {
                    Self::log(
                        ev,
                        format!(
                            "CAP proto={} power={} mW -> {} mA (ufcs_cap={} pps_cap={} svooc_cap={}{})",
                            self.batt.charge_type,
                            pc.power_mw,
                            self.cap_current,
                            self.cfg.ufcs_cap_max,
                            self.cfg.pps_cap_max,
                            self.cfg.svooc_cap_max,
                            if pps_55w_unlock_active { " pps55w=1" } else { "" }
                        ),
                    );
                    self.cap_logged = self.cap_current;
                }
                self.cap_valid = true;
            }
            None => {
                // Short-window debounce while remaining on the same HV fast-charge protocol:
                // hold the prior valid cap across transient `cpa_power=0` / placeholder glitches
                // (< 3500 ms) instead of instantly destroying `ActiveSession` / `AdspAssistSession`.
                let same_ct = self.batt.charge_type;
                let online = self.batt.wired_online == 1;
                let hold_prior = self.cap_current > 0
                    && online
                    && match &mut self.phase {
                        ChargePhase::Active(a) if a.proto.chgtype() == same_ct && v_high => {
                            if a.cap_invalid_since_ms == 0 {
                                a.cap_invalid_since_ms = obs.now_ms;
                            }
                            obs.now_ms.saturating_sub(a.cap_invalid_since_ms)
                                < ACTIVE_CAP_INVALID_DEBOUNCE_MS
                        }
                        ChargePhase::AdspVoocAssist(adsp)
                            if same_ct == FastProto::Svooc.chgtype() && self.cap_current >= 500 =>
                        {
                            if adsp.cap_invalid_since_ms == 0 {
                                adsp.cap_invalid_since_ms = obs.now_ms;
                            }
                            obs.now_ms.saturating_sub(adsp.cap_invalid_since_ms)
                                < ACTIVE_CAP_INVALID_DEBOUNCE_MS
                        }
                        _ => false,
                    };
                if hold_prior {
                    self.cap_valid = true;
                } else {
                    self.cap_current = 0;
                    self.cap_valid = false;
                }
            }
        }
    }

    fn compute_initial_target(
        &mut self,
        proto: FastProto,
        now_ms: u64,
        ks_limit: Option<BusMa>,
    ) -> (BusMa, BusMa) {
        let ceil = self.run_thermal(now_ms);
        let ibus = self.ibat_ibus();
        let min_reg = proto.min_regulated_bus_ma(self.caps.has_ufcs_pr);
        let mut tgt = if self.v_high_ok() && !self.batt.discharging && ibus.0 > 0 {
            ibus.0
        } else {
            0
        };
        tgt = tgt.max(proto.initial_ramp_floor(
            &self.eff,
            CellMv(self.batt.vbat_mv),
            ibus,
            self.batt.ui_soc,
        ));
        if tgt < min_reg && self.batt.vbat_mv < self.eff.setpoint {
            tgt = min_reg;
        }
        if let Some(ks) = ks_limit {
            tgt = tgt.min(ks.0.max(0));
        }
        (BusMa(tgt.min(self.effective_cap_ma()).min(ceil.0).max(0)), ceil)
    }

    // ---- Public Lifecycle Entry Points ----

    pub(crate) fn apply_ladder_health(&mut self, puc_stat: &str, ladder_hook_on: bool) -> Vec<TickEvent> {
        let mut ev = Vec::new();
        let parts: Vec<&str> = puc_stat.split_whitespace().collect();
        if parts.len() < 4 {
            return ev;
        }
        if parts[2] == "1" && parts[3] == "0" {
            if let Some(a) = self.active_mut() {
                a.ladder_dead = false;
            }
            return ev;
        }
        if !ladder_hook_on {
            return ev;
        }
        let (reason, tag) = if parts[2] == "0" {
            ("kprobe_ok=0", "LADDER_NOHOOK")
        } else if parts[3] == "1" {
            ("poisoned=1", "LADDER_DEAD")
        } else {
            return ev;
        };
        Self::log(&mut ev, format!("LADDER_HOOK_DEAD {} puc_stat=[{}] -> off", reason, puc_stat));
        self.csv(&mut ev, tag);
        if let Some(a) = self.active_mut() {
            a.ladder_dead = true;
        }
        ev
    }

    pub(crate) fn apply_config_update(
        &mut self,
        cfg: Config,
        new_policy: DevicePolicy,
        now_ms: u64,
        cvchg_loaded: bool,
    ) -> Vec<TickEvent> {
        let mut ev = Vec::new();
        let series_changed = cfg.cell_series != self.cell_series_cfg_last
            || new_policy.cell_series != self.policy.cell_series;
        self.cfg = cfg;
        if series_changed {
            self.cell_series_cfg_last = self.cfg.cell_series;
            self.policy = new_policy;
            let (vbat, ibat, series, v_high) = (
                self.batt.vbat_mv,
                self.batt.ibat_ma,
                self.policy.cell_series,
                self.v_high_ok(),
            );
            if let Some(a) = self.active_mut() {
                a.peak_tracker.reset();
                if vbat > 0 {
                    a.gauge.resync_baseline_sample(CellMv(vbat), CellMa(ibat), series, v_high, now_ms);
                }
            }
            Self::log(
                &mut ev,
                format!(
                    "CELL_SERIES hot-reloaded cfg={} -> {} (source={})",
                    self.cfg.cell_series,
                    self.policy.cell_series.as_str(),
                    self.policy.cell_series_source
                ),
            );
        }
        if let Some(w) = self.cfg.above_device_fv_warning(&self.policy) {
            Self::log(&mut ev, w);
        }
        if !self.cfg.enforce_protocol_safety() {
            if !self.proto_safety_logged {
                Self::log(&mut ev, "ALL_PROTOCOLS_DISABLED fail-closed -> PPS_ENABLE=1".to_string());
                self.proto_safety_logged = true;
            }
        } else {
            self.proto_safety_logged = false;
        }
        self.refresh_eff(cvchg_loaded);
        ev
    }

    pub(crate) fn init_session(&mut self, obs: &StartupObs) -> (DesiredHw, Vec<TickEvent>) {
        let mut ev = Vec::new();
        let tb = self.temp_bounds(obs.warm_stat.as_ref(), obs.svooc_stat.as_ref());
        Self::log(
            &mut ev,
            format!(
                "cvchg {} (Rust / {} {} soc={} kmi={} profile={}) start DRY_RUN={} thermal_tgt={} night={}/{:04}-{:04}->{} floor={} setpoint={} pps_sp={} pps_clamp={} fv={} red={} failsafe={} hold={} max_temp={} resume_temp={} cv_soc={} ufcs={} vooc={} pps={} pps55w={}/{} svooc_cv={}(ap={}) bypass_buck={} ladder={}/+{}mv full_hook={} ufcs_cap={} pps_cap={} svooc_cap={} div={}",
                MODULE_VERSION, self.policy.model, self.policy.cell_series.as_str(),
                self.policy.soc_vendor.as_str(), self.policy.kmi_key, self.policy.profile_label,
                u8::from(obs.dry_run), self.cfg.thermal_target, self.cfg.night_thermal_enable,
                self.cfg.night_thermal_start, self.cfg.night_thermal_end,
                self.cfg.night_thermal_target, self.cfg.derate_floor_ma,
                self.cfg.setpoint, self.cfg.pps_setpoint, self.policy.pps_no_ladder_clamp.0,
                self.cfg.fv_target, self.cfg.hard_red, self.cfg.failsafe,
                self.cfg.failsafe_hold_ticks, tb.engage_max.0, tb.engage_resume.0,
                self.cfg.soc_cv_only, self.cfg.ufcs_enable,
                self.cfg.vooc_enable, self.cfg.pps_enable, self.cfg.pps_55w_unlock,
                u8::from(self.policy.pps_55w_unlockable), self.cfg.svooc_cv_enable,
                u8::from(self.caps.has_ap_voocphy), self.cfg.bypass_force_buck,
                self.cfg.ladder_hook_enable, self.cfg.ladder_mv_margin, self.cfg.full_hook_enable,
                self.cfg.ufcs_cap_max, self.cfg.pps_cap_max, self.cfg.svooc_cap_max, self.cfg.votable_div
            ),
        );
        Self::log(&mut ev, "STARTUP_CLEANUP stale forces".to_string());

        let ht_active =
            is_ht_hold_active(obs.ht_hold_exists, obs.init_temp, tb.engage_max.0, tb.engage_resume.0);
        if ht_active {
            self.enter_phase(ChargePhase::Hold(HoldState::HighTemp), false);
            Self::log(
                &mut ev,
                format!(
                    "STARTUP_HIGH_TEMP_HOLD temp={} max={} resume={} -> stock (protocol switches deferred)",
                    obs.init_temp.map_or_else(|| "NA".into(), |v| v.to_string()),
                    tb.engage_max.0, tb.engage_resume.0
                ),
            );
        } else {
            let next = if obs.plc_on {
                Self::log(
                    &mut ev,
                    format!(
                        "STARTUP_PLC_BYPASS_HOLD status={} -> defer engage to stock",
                        if obs.plc_status.is_empty() { "NA" } else { &obs.plc_status }
                    ),
                );
                ChargePhase::Hold(HoldState::PlcBypass { clear_hits: 0, timeout_hits: 0 })
            } else {
                ChargePhase::Idle
            };
            self.enter_phase(next, false);
            Self::log(
                &mut ev,
                if obs.ht_hold_exists {
                    format!(
                        "HIGH_TEMP_RESUME_STARTUP temp={} <= {} ufcs={} vooc={} pps={}",
                        obs.init_temp.map_or_else(|| "NA".into(), |v| v.to_string()),
                        tb.engage_resume.0, self.cfg.ufcs_enable, self.cfg.vooc_enable, self.cfg.pps_enable
                    )
                } else {
                    format!(
                        "PROTO_SWITCHES ufcs={} vooc={} pps={} bypass_buck={} (replug required after proto change)",
                        self.cfg.ufcs_enable, self.cfg.vooc_enable, self.cfg.pps_enable, self.cfg.bypass_force_buck
                    )
                },
            );
        }
        self.init_temp = obs.init_temp;
        self.ladder_health_ms = obs.now_ms;
        self.session.last_drop_ms = obs.now_ms;
        self.session.shell_gate_active = false;
        let hw = self.desired_hw(
            obs.warm_stat.as_ref(),
            obs.svooc_stat.as_ref(),
            None,
            obs.cvchg_loaded,
            false,
        );
        (hw, ev)
    }

    pub(crate) fn finish_timer_reset(
        &mut self,
        post_batt: Option<BatteryLog>,
        post_now_ms: u64,
        renego_ok: bool,
        pulse_ms: u64,
        poll: u32,
        cvchg_loaded: bool,
    ) -> Vec<TickEvent> {
        let mut ev = Vec::new();
        if let Some(b) = post_batt {
            self.batt = b;
            self.refresh_eff(cvchg_loaded);
        }
        self.session.timer_reset_count += 1;
        self.session.thermal.reset_window(self.batt.batt_temp, post_now_ms);
        let (v_high, post_ibus, eff_cap) = (self.v_high_ok(), self.ibat_ibus(), BusMa(self.effective_cap_ma()));
        let (series, ramp, eff) = (self.policy.cell_series, self.cfg.ramp_coarse_ma, self.eff);
        let (vbat, ibat, dis, onl, ct) = (
            CellMv(self.batt.vbat_mv),
            CellMa(self.batt.ibat_ma),
            self.batt.discharging,
            self.batt.wired_online,
            self.batt.charge_type,
        );
        let mut tr_failed_release: Option<FastProto> = None;
        let mut svooc_failed_stay_active = false;
        let mut tr_armed_req: Option<(i64, i64, i64)> = None;
        if let Some(a) = self.active_mut() {
            let proto = a.proto;
            let pre_peak = a.peak_tracker.peak_ibus;
            let hit_competing = proto.is_tr_crosstalk(ct);
            let strat = proto.timer_reset_strategy();
            let still_hv_svooc = strat == TimerResetStrategy::VoocDisableCycle
                && !renego_ok
                && onl == 1
                && ct == proto.chgtype()
                && v_high;
            let ufcs_ramping_target = strat == TimerResetStrategy::MmiPulse
                && !renego_ok
                && onl == 1
                && ct == proto.chgtype();
            a.saw_high_v = renego_ok || still_hv_svooc;
            a.renegotiate_until_ms = if ufcs_ramping_target {
                post_now_ms.saturating_add(8000)
            } else {
                0
            };
            a.last_timer_reset_ms = post_now_ms;
            a.last_written = BusMa(-1);
            a.peak_tracker.reset();
            a.tr_throttle.reset();
            a.gauge.resync_baseline_sample(vbat, ibat, series, v_high, post_now_ms);
            a.cv.reset_after_timer_reset(&eff, vbat, post_now_ms);
            a.pacer.reset_timing();
            a.failsafe_hits = 0;
            a.failsafe_gate.reset();
            a.failsafe_trip_ibus = 0;
            a.overvolt_gate.reset();
            a.overvolt_level = 0;
            a.last_hard_red_ep_seq = 0;
            a.target = post_timer_reset_target(a.target, post_ibus, dis, ramp, eff_cap, a.ceiling);

            let arm_verify = renego_ok || ufcs_ramping_target;
            if proto.supports_timer_reset() && arm_verify {
                if pre_peak.0 >= timer_reset_floor(eff_cap).0 {
                    let v = TrVerify::new(pre_peak, post_now_ms);
                    tr_armed_req = Some((proto.chgtype(), pre_peak.0, v.req_ibus_ma()));
                    a.tr_verify = Some(v);
                } else {
                    a.tr_verify = None;
                }
            } else {
                a.tr_verify = None;
                if strat == TimerResetStrategy::VoocDisableCycle {
                    if still_hv_svooc {
                        svooc_failed_stay_active = true;
                    } else {
                        tr_failed_release = Some(FastProto::Svooc);
                    }
                } else if strat == TimerResetStrategy::MmiPulse && !hit_competing {
                    // UFCS fell back to QC/PD/DCP/offline after hiccup or timeout:
                    // release to stock & latch UFCS TR immediately (never hang 8s or arm TrVerify).
                    tr_failed_release = Some(FastProto::Ufcs);
                }
            }
        }
        let ramp_tag = if renego_ok && self.batt.wired_vbus_mv < 8000 { " (ramping)" } else { "" };
        Self::log(
            &mut ev,
            format!(
                "TIMER_RESET done pulse={:.3}s poll={}s renego={} count={} vbus={} ibat={} post_tgt={} type={}{}",
                pulse_ms as f64 / 1000.0, poll, u8::from(renego_ok), self.session.timer_reset_count,
                self.batt.wired_vbus_mv, self.batt.ibat_ma, self.target_ma(), ct, ramp_tag
            ),
        );
        self.csv(&mut ev, "TIMER_DONE");
        if let Some((proto_ct, peak, req)) = tr_armed_req {
            Self::log(
                &mut ev,
                format!(
                    "TR_VERIFY armed proto={} pre_peak={} req>={}mA (40s rec / 60s hold)",
                    proto_ct, peak, req
                ),
            );
        }
        if svooc_failed_stay_active {
            // Stage 2 timed out while still in high-voltage SVOOC: latch TR off without clearing `thermal.ith_cur`.
            self.session.latch_tr(FastProto::Svooc);
            Self::log(
                &mut ev,
                "TR_LATCH proto=14 reason=exit_timeout_stay_active -> keep Active & thermal".to_string(),
            );
        } else if let Some(failed_proto) = tr_failed_release {
            self.session.latch_tr(failed_proto);
            Self::log(
                &mut ev,
                format!(
                    "TR_LATCH proto={} reason=renego_failed -> release to stock",
                    failed_proto.chgtype()
                ),
            );
            self.enter_phase(ChargePhase::Idle, false);
        }
        self.session
            .csv_tail
            .observe_emitted(post_now_ms, self.batt.ui_soc, self.phase_name());
        ev
    }

    // ========================================================================
    // Core Deterministic Tick Pipeline
    // ========================================================================

    pub(crate) fn step_tick(&mut self, obs: &TickObs) -> TickOutput {
        let mut ev = Vec::new();
        self.tick += 1;
        let tlog = self.tick <= 5 || self.tick % 10 == 0;
        let usb_str = match obs.usb_online {
            Some(true) => "1",
            Some(false) => "0",
            None => "NA",
        };
        if tlog {
            Self::log(&mut ev, format!("TICK {} phase=loop_enter online={}", self.tick, usb_str));
        }

        if let Some(early) = self.step_ingest(obs, tlog, &mut ev) {
            return early;
        }
        if self.batt.wired_online != 1 {
            // True unplug (`usb_online != Some(true)`) ALWAYS exits cleanly via `step_offline`.
            // When `CHG_DISABLE=1` pulls `wired_online` to 0 while USB remains connected
            // (`usb_online == Some(true)`), keep running `step_failsafe` recovery timers
            // (`low_vbat` / `5s calm_ocv` / `30s high_soc_rest -> FailsafeBreaker`) so charging
            // never deadlocks indefinitely in `FAILSAFE_HOLD`.
            if self.is_failsafe_latched()
                && obs.usb_online == Some(true)
                && is_valid_cell_vbat_mv(self.batt.vbat_mv)
            {
                if let Some(early) = self.step_failsafe(obs, &mut ev) {
                    return early;
                }
            }
            return self.step_offline(obs, usb_str, ev);
        }
        if let Some(early) = self.step_failsafe(obs, &mut ev) {
            return early;
        }
        let tb = self.temp_bounds(obs.warm_stat.as_ref(), obs.svooc_stat.as_ref());
        if let Some(early) = self.step_holds(obs, tb, &mut ev) {
            return early;
        }
        if let Some(early) = self.step_engage_gates(obs, &mut ev) {
            return early;
        }
        self.step_active(obs, tb, ev)
    }

    fn step_ingest(&mut self, obs: &TickObs, tlog: bool, ev: &mut Vec<TickEvent>) -> Option<TickOutput> {
        let valid = obs.batt.as_ref().filter(|b| {
            is_valid_cell_vbat_mv(b.vbat_mv)
                && (-200..=800).contains(&b.batt_temp)
                && (0..=100).contains(&b.ui_soc)
                && (b.wired_online == 0 || b.wired_online == 1)
        });
        let Some(b) = valid else {
            self.fetch_fail += 1;
            Self::log(ev, format!("FETCH_FAIL x{}", self.fetch_fail));
            if self.fetch_fail >= 3 {
                return Some(self.exit_fatal(obs, ev, "FETCH_FAIL x3"));
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
        };
        self.fetch_fail = 0;
        self.batt = *b;
        if tlog {
            Self::log(
                ev,
                format!(
                    "TICK {} phase=fetched type={} temp={} soc={} ibat={} vbat={}",
                    self.tick, b.charge_type, b.batt_temp, b.ui_soc, b.ibat_ma, b.vbat_mv
                ),
            );
        }

        let eff_night = self.cfg.night_thermal_enable == 1 && obs.night_active;
        if eff_night != self.session.night_active {
            self.session.night_active = eff_night;
            Self::log(
                ev,
                format!(
                    "NIGHT_THERMAL active={} eff_tgt={}",
                    u8::from(eff_night),
                    self.cfg.effective_thermal_target(eff_night)
                ),
            );
        }
        self.update_cap(ev, obs);
        self.refresh_eff(obs.cvchg_loaded);
        if self.write_fail {
            return Some(self.exit_fatal(obs, ev, "WRITE_FAIL"));
        }

        let now = obs.now_ms;
        let v_high = self.v_high_ok();
        let (series, vbat, ibat) = (self.policy.cell_series, CellMv(b.vbat_mv), CellMa(b.ibat_ma));
        let (has_gu, sup, rate, onl) = (
            self.caps.has_gauge_update,
            self.caps.supports_proto(b.charge_type),
            self.cfg.gauge_rate,
            b.wired_online == 1,
        );
        if let Some(a) = self.active_mut() {
            a.gauge.update_sample(vbat, ibat, series, v_high, now);
            if has_gu
                && onl
                && sup
                && a.gauge.slow_mode
                && (a.gauge.engage_ms == 0 || now.saturating_sub(a.gauge.engage_ms) >= 6000)
                && (a.gauge.rearm_ms == 0 || now.saturating_sub(a.gauge.rearm_ms) >= 15_000)
            {
                ev.push(TickEvent::RearmGauge(rate));
                a.gauge.rearm_ms = now;
                Self::log(
                    ev,
                    format!(
                        "GAUGE_REARM age={}ms dt={}ms slow=1 -> GAUGE_UPDATE={}",
                        now.saturating_sub(a.gauge.change_ms), a.gauge.dt_ms, rate
                    ),
                );
            }
        }

        if now.saturating_sub(self.ladder_health_ms) >= 60_000 {
            self.ladder_health_ms = now;
            if let Some(ref hs) = obs.health {
                Self::log(
                    ev,
                    format!(
                        "HEALTH tick hook_on={} full_on={} warm_on={} pdo_on={} pps55_on={} sv_full={} sv_warm={} sv_init={} sh_inj={} plc={} type={} temp={} soc={} puc_stat=[{}] warm_stat=[{}] pdo_stat=[{}] svooc_stat=[{}] pps_unlock_stat=[{}]",
                        hs.ladder_mode.as_u8(), u8::from(hs.full_hook_on), u8::from(hs.warm_hook_on),
                        u8::from(hs.pdo_hook_on), u8::from(hs.pps_unlock_on),
                        u8::from(hs.svooc_full_on), u8::from(hs.svooc_warm_on),
                        hs.svooc_init_cap_ma, u8::from(hs.shell_inject_on),
                        u8::from(matches!(self.phase, ChargePhase::Hold(HoldState::PlcBypass { .. }))),
                        b.charge_type, b.batt_temp, b.ui_soc,
                        hs.puc_stat.as_deref().unwrap_or(""),
                        hs.warm_stat_raw.as_deref().unwrap_or(""),
                        hs.pdo_stat.as_deref().unwrap_or(""),
                        hs.svooc_stat_raw.as_deref().unwrap_or(""),
                        hs.pps_unlock_stat_raw.as_deref().unwrap_or("")
                    ),
                );
                if let Some(ref ps) = hs.puc_stat {
                    ev.extend(self.apply_ladder_health(ps, hs.ladder_mode.is_active()));
                }
            }
        }
        None
    }

    fn exit_fatal(&mut self, obs: &TickObs, ev: &mut Vec<TickEvent>, reason: &str) -> TickOutput {
        self.session.shell_gate_active = false;
        if self.is_failsafe_latched() && obs.usb_online == Some(true) {
            Self::log(ev, format!("{} (failsafe_latched=1 online=1) -> release keep_chg_disable & exit", reason));
            self.preserve_chg_disable = true;
            self.enter_phase(
                ChargePhase::Hold(HoldState::FailsafeLatch {
                    calm_since_ms: 0,
                    rest_since_ms: 0,
                }),
                false,
            );
        } else {
            Self::log(ev, format!("{} -> release all & exit", reason));
            self.enter_phase(ChargePhase::Idle, false);
        }
        let hw = self.desired_hw(
            obs.warm_stat.as_ref(),
            obs.svooc_stat.as_ref(),
            obs.pps_unlock_stat.as_ref(),
            obs.cvchg_loaded,
            false,
        );
        TickOutput {
            hw,
            events: std::mem::take(ev),
            sleep_ms: 0,
            exit_code: Some(1),
        }
    }

    fn step_offline(&mut self, obs: &TickObs, usb_str: &str, mut ev: Vec<TickEvent>) -> TickOutput {
        if obs.usb_online != Some(true) {
            self.clean_unplug_exit = true;
            self.session.shell_gate_active = false;
            if self.is_engaged() || self.is_adsp_assist() {
                self.enter_phase(ChargePhase::Idle, false);
            }
            Self::log(&mut ev, format!("unplugged (usb_online={}), exit", usb_str));
            return TickOutput {
                hw: self.desired_hw(
                    obs.warm_stat.as_ref(),
                    obs.svooc_stat.as_ref(),
                    obs.pps_unlock_stat.as_ref(),
                    obs.cvchg_loaded,
                    false,
                ),
                events: ev,
                sleep_ms: 0,
                exit_code: Some(0),
            };
        }
        if self.is_failsafe_latched() {
            self.csv(&mut ev, "FAILSAFE_HOLD");
            return self.finish_tick(obs, ev, 1000, false);
        }
        if obs.plc_on {
            if !matches!(self.phase, ChargePhase::Hold(HoldState::PlcBypass { .. })) {
                Self::log(
                    &mut ev,
                    format!(
                        "PLC_BYPASS_HOLD status={} online=0 type={} -> release to stock",
                        if obs.plc_status.is_empty() { "NA" } else { &obs.plc_status },
                        self.batt.charge_type
                    ),
                );
                self.csv(&mut ev, "PLC_BYPASS");
                self.enter_phase(ChargePhase::Hold(HoldState::PlcBypass { clear_hits: 0, timeout_hits: 0 }), false);
            }
            return self.finish_tick(obs, ev, 2000, false);
        }
        if self.is_engaged() || self.is_adsp_assist() {
            self.enter_phase(ChargePhase::Idle, false);
            self.session.proto_lost_hits += 1;
            Self::log(
                &mut ev,
                format!(
                    "PROTO_LOST type={} vbat={} ibat={} usb_online=1 hits={} -> wait re-negotiate (not exit)",
                    self.batt.charge_type, self.batt.vbat_mv, self.batt.ibat_ma, self.session.proto_lost_hits
                ),
            );
            self.csv(&mut ev, "PROTO_LOST");
        }
        self.finish_tick(obs, ev, 2000, false)
    }

    fn step_failsafe(&mut self, obs: &TickObs, ev: &mut Vec<TickEvent>) -> Option<TickOutput> {
        let now = obs.now_ms;
        if let ChargePhase::Hold(HoldState::FailsafeLatch {
            mut calm_since_ms,
            mut rest_since_ms,
        }) = self.phase
        {
            let quiescent = self.batt.discharging || self.batt.ibat_ma <= FAILSAFE_CALM_MAX_IBAT_MA;
            let calm_vbat_max = (self.cfg.warn_zone - FAILSAFE_CALM_RECOVER_MARGIN_MV)
                .max(self.cfg.failsafe_recover_mv);
            let rest_vbat_max = (self.cfg.stop_zone - 30).max(calm_vbat_max);
            let calm_ready = if quiescent && self.batt.vbat_mv <= calm_vbat_max {
                if calm_since_ms == 0 {
                    calm_since_ms = now;
                    false
                } else {
                    now.saturating_sub(calm_since_ms) >= FAILSAFE_CALM_RECOVER_MS
                }
            } else {
                calm_since_ms = 0;
                false
            };
            let rest_handover = if quiescent && self.batt.vbat_mv <= rest_vbat_max {
                if rest_since_ms == 0 {
                    rest_since_ms = now;
                    false
                } else {
                    now.saturating_sub(rest_since_ms) >= FAILSAFE_HIGH_SOC_HANDOVER_MS
                }
            } else {
                rest_since_ms = 0;
                false
            };
            self.phase = ChargePhase::Hold(HoldState::FailsafeLatch {
                calm_since_ms,
                rest_since_ms,
            });

            if self.batt.vbat_mv < self.cfg.failsafe_recover_mv || calm_ready || rest_handover {
                let breaker = rest_handover || self.session.failsafe_trip_count >= FAILSAFE_MAX_TRIPS;
                let recover_tag = if self.batt.vbat_mv < self.cfg.failsafe_recover_mv {
                    "low_vbat"
                } else if calm_ready {
                    "calm_ocv"
                } else {
                    "high_soc_rest"
                };
                Self::log(
                    ev,
                    format!(
                        "FAILSAFE recover ({}) vbat={} ibat={} trip={}/{} next_cap={}mA -> {}",
                        recover_tag,
                        self.batt.vbat_mv,
                        self.batt.ibat_ma,
                        self.session.failsafe_trip_count,
                        FAILSAFE_MAX_TRIPS,
                        self.session.ovp_cap_ma.map_or(0, |c| c.0),
                        if breaker { "handover to stock (breaker)" } else { "release & re-engage with derated cap" }
                    ),
                );
                self.csv(ev, "FAILSAFE_RECOVER");
                if breaker {
                    Self::log(
                        ev,
                        format!(
                            "FAILSAFE_BREAKER trips={} (reason={}) -> stock handover until unplug",
                            self.session.failsafe_trip_count, recover_tag
                        ),
                    );
                    self.csv(ev, "FAILSAFE_BREAKER");
                    self.enter_phase(ChargePhase::Hold(HoldState::FailsafeBreaker), false);
                } else {
                    self.enter_phase(ChargePhase::Idle, false);
                }
                return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
            }
            self.csv(ev, "FAILSAFE_HOLD");
            return Some(self.finish_tick(obs, std::mem::take(ev), 1000, false));
        }

        if self.batt.vbat_mv < self.cfg.failsafe {
            if let Some(a) = self.active_mut() {
                a.failsafe_hits = 0;
                a.failsafe_gate.reset();
                a.failsafe_trip_ibus = 0;
            }
            return None;
        }

        let (ibus, eff_cap) = (self.ibat_ibus().0, self.effective_cap_ma());
        let (fs_mv, hold_ticks, floor, g_rate) = (
            self.cfg.failsafe,
            self.cfg.failsafe_hold_ticks,
            self.cfg.derate_floor_ma,
            self.cfg.gauge_rate,
        );
        let (dis, vbat) = (self.batt.discharging, self.batt.vbat_mv);
        let (series, v_high, has_ufcs_pr, cool_mode) = (
            self.policy.cell_series,
            self.v_high_ok(),
            self.caps.has_ufcs_pr,
            self.session.cool_mode_active,
        );

        let active_proto = self.active().map(|a| a.proto)?;
        let ks_limit = Self::effective_kernel_safety(active_proto, obs);
        let a = self.active_mut()?;
        if a.failsafe_hits == 0 {
            a.failsafe_trip_ibus = if !dis && ibus > 0 { ibus } else { a.target.0 };
        }
        let r_bus = a.cv.dcir.r_bus_mohm(series, v_high, cool_mode);
        let fs_instant = (fs_mv + 25).min(4610);
        let stale_fb = (g_rate as u64).saturating_mul(3).max(GAUGE_STALE_TIMEOUT_MS);
        let cur_seq = a.gauge.sample_seq;
        let due_step = a.failsafe_gate.allow(
            cur_seq,
            now,
            500,
            stale_fb,
            vbat >= fs_instant || a.failsafe_hits == 0,
        );
        if !due_step {
            // Frozen repeat frame inside fallback window: honor any tighter hard ceiling
            // (`KernelSafety` / `Cap`), but NEVER re-cut, count hits, inflate `ov_episodes`,
            // or repeatedly push `post_cut_calm_until_ms` forward.
            let dec = MinArbiter::arbitrate(ArbiterReq {
                votes: MinVotes {
                    kernel_safety: ks_limit,
                    failsafe: Some(a.target),
                    cap: (eff_cap > 0).then_some(BusMa(eff_cap)),
                    ..MinVotes::default()
                },
                adjust: 0,
                wants_write: false,
                force_write: false,
                last_written: a.last_written,
            });
            a.target = dec.target;
            a.last_win_voter = Some(dec.win_voter);
            return Some(self.finish_tick(obs, std::mem::take(ev), 500, false));
        }

        let seq_changed =
            a.failsafe_hits == 0 || vbat >= fs_instant || cur_seq != a.failsafe_gate.last_seq;
        a.failsafe_gate.mark(cur_seq, now);
        let raw_cut = a.proto.failsafe_cut_target(FailsafeCutReq {
            cur_target: a.target.0,
            ibat_ibus: ibus,
            discharging: dis,
            derate_floor_ma: floor,
            min_bus_ma: a.proto.min_regulated_bus_ma(has_ufcs_pr),
            r_bus_mohm: r_bus,
            hits_so_far: a.failsafe_hits,
            allow_step_cut: true,
        });
        let dec = MinArbiter::arbitrate(ArbiterReq {
            votes: MinVotes {
                kernel_safety: ks_limit,
                failsafe: Some(BusMa(raw_cut)),
                cap: (eff_cap > 0).then_some(BusMa(eff_cap)),
                ..MinVotes::default()
            },
            adjust: -1,
            wants_write: true,
            force_write: true,
            last_written: a.last_written,
        });
        let new_tgt = dec.target.0;
        a.target = BusMa(new_tgt);
        a.last_win_voter = Some(dec.win_voter);
        a.cv.record_protection_cut(a.target, seq_changed, now);

        if vbat >= fs_instant {
            a.failsafe_hits = hold_ticks;
        } else {
            a.failsafe_hits += 1;
        }
        let (hits, fresh, trip_ibus) = (a.failsafe_hits, a.gauge.fresh, a.failsafe_trip_ibus);

        Self::log(ev, format!("FAILSAFE vbat={} hits={}/{} fresh={} target={}", vbat, hits, hold_ticks, u8::from(fresh), new_tgt));
        self.csv(ev, "FAILSAFE");
        if hits >= hold_ticks {
            self.session.failsafe_trip_count = self.session.failsafe_trip_count.saturating_add(1);
            let next_cap = compute_failsafe_derate_cap(trip_ibus, new_tgt, floor, self.cap_current, self.session.ovp_cap_ma);
            self.session.ovp_cap_ma = Some(next_cap);
            self.session.ovp_backoff_mv = FAILSAFE_RECOVER_SETPOINT_BACKOFF_MV;
            self.session.conservative_cell = true;
            self.enter_phase(
                ChargePhase::Hold(HoldState::FailsafeLatch {
                    calm_since_ms: 0,
                    rest_since_ms: 0,
                }),
                false,
            );
            Self::log(
                ev,
                format!(
                    "FAILSAFE latch {} >= {} (trip={}/{} next_cap={}mA backoff=-{}mV) -> CHG_DISABLE (control forces released, CHG_DISABLE kept)",
                    hits, hold_ticks, self.session.failsafe_trip_count, FAILSAFE_MAX_TRIPS, next_cap.0, self.session.ovp_backoff_mv
                ),
            );
            return Some(self.finish_tick(obs, std::mem::take(ev), 500, false));
        }
        Some(self.finish_tick(obs, std::mem::take(ev), 500, true))
    }

    fn step_holds(&mut self, obs: &TickObs, tb: TempBounds, ev: &mut Vec<TickEvent>) -> Option<TickOutput> {
        let temp = self.batt.batt_temp;

        // 1. High-temp hold (>= engage_max -> resume <= engage_resume)
        if temp >= tb.engage_max.0 {
            let in_ht = self.is_high_temp_hold();
            let was_controlling = self.is_engaged() || self.is_adsp_assist();
            if let Some(a) = self.active() {
                Self::log(ev, format!("HIGH_TEMP_RELEASE temp={} >= {} (proto={}) -> stock", temp, tb.engage_max.0, a.proto.chgtype()));
                self.csv(ev, "HIGH_TEMP_RELEASE");
            } else if self.is_adsp_assist() {
                Self::log(ev, format!("HIGH_TEMP_RELEASE temp={} >= {} (adsp_vooc_assist) -> stock", temp, tb.engage_max.0));
                self.csv(ev, "HIGH_TEMP_RELEASE");
            }
            if !in_ht || !obs.ht_hold_exists {
                if !was_controlling {
                    let tag = if in_ht { " (re-hold)" } else { "" };
                    Self::log(ev, format!("HIGH_TEMP_HOLD temp={} >= {} -> wait <= {}{}", temp, tb.engage_max.0, tb.engage_resume.0, tag));
                    self.csv(ev, "HIGH_TEMP_HOLD");
                }
                self.enter_phase(ChargePhase::Hold(HoldState::HighTemp), false);
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
        } else if self.is_high_temp_hold() {
            if temp <= tb.engage_resume.0 {
                self.phase = ChargePhase::Idle;
                Self::log(
                    ev,
                    format!(
                        "HIGH_TEMP_RESUME temp={} <= {} ufcs={} vooc={} pps={}",
                        temp, tb.engage_resume.0, self.cfg.ufcs_enable, self.cfg.vooc_enable, self.cfg.pps_enable
                    ),
                );
            } else {
                return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
            }
        }

        // 2. Low-temp hold (< 15.0C -> resume >= 17.0C)
        if temp < LOW_TEMP_HOLD_01C {
            let in_lt = matches!(self.phase, ChargePhase::Hold(HoldState::LowTemp));
            let was_controlling = self.is_engaged() || self.is_adsp_assist();
            if let Some(a) = self.active() {
                Self::log(ev, format!("LOW_TEMP_RELEASE temp={} < {} (proto={}) -> stock", temp, LOW_TEMP_HOLD_01C, a.proto.chgtype()));
                self.csv(ev, "LOW_TEMP_RELEASE");
            } else if self.is_adsp_assist() {
                Self::log(ev, format!("LOW_TEMP_RELEASE temp={} < {} (adsp_vooc_assist) -> stock", temp, LOW_TEMP_HOLD_01C));
                self.csv(ev, "LOW_TEMP_RELEASE");
            }
            if !in_lt {
                if !was_controlling {
                    Self::log(ev, format!("LOW_TEMP_HOLD temp={} < {} -> wait >= {}", temp, LOW_TEMP_HOLD_01C, LOW_TEMP_RESUME_01C));
                    self.csv(ev, "LOW_TEMP_HOLD");
                }
                self.enter_phase(ChargePhase::Hold(HoldState::LowTemp), false);
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
        } else if matches!(self.phase, ChargePhase::Hold(HoldState::LowTemp)) {
            if temp >= LOW_TEMP_RESUME_01C {
                self.phase = ChargePhase::Idle;
                Self::log(ev, format!("LOW_TEMP_RESUME temp={} >= {} -> re-allow engage", temp, LOW_TEMP_RESUME_01C));
                self.csv(ev, "LOW_TEMP_RESUME");
            } else {
                return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
            }
        }

        // 3. ColorOS PLC bypass hold & debounced resume
        if obs.plc_on {
            if !matches!(self.phase, ChargePhase::Hold(HoldState::PlcBypass { .. })) {
                Self::log(
                    ev,
                    format!(
                        "PLC_BYPASS_HOLD status={} type={} soc={} temp={} vbat={} -> release to stock",
                        if obs.plc_status.is_empty() { "NA" } else { &obs.plc_status },
                        self.batt.charge_type, self.batt.ui_soc, temp, self.batt.vbat_mv
                    ),
                );
                self.csv(ev, "PLC_BYPASS");
                self.enter_phase(ChargePhase::Hold(HoldState::PlcBypass { clear_hits: 0, timeout_hits: 0 }), false);
            } else if let ChargePhase::Hold(HoldState::PlcBypass { clear_hits, timeout_hits }) = &mut self.phase {
                *clear_hits = 0;
                *timeout_hits = 0;
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
        } else if let ChargePhase::Hold(HoldState::PlcBypass { clear_hits, timeout_hits }) = &mut self.phase {
            let (ready, msg) = if obs.plc_status == "5" {
                *clear_hits = 0;
                *timeout_hits = timeout_hits.saturating_add(1);
                (*timeout_hits >= 4, "PLC_BYPASS_RESUME status=5(timeout_expired) -> re-allow engage".to_string())
            } else {
                *timeout_hits = 0;
                *clear_hits = clear_hits.saturating_add(1);
                (
                    *clear_hits >= 2,
                    format!("PLC_BYPASS_RESUME status={} -> re-allow engage", if obs.plc_status.is_empty() { "NA" } else { &obs.plc_status }),
                )
            };
            if !ready {
                return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
            }
            self.phase = ChargePhase::Idle;
            Self::log(ev, msg);
            self.csv(ev, "PLC_RESUME");
        }
        None
    }

    fn step_engage_gates(
        &mut self,
        obs: &TickObs,
        ev: &mut Vec<TickEvent>,
    ) -> Option<TickOutput> {
        let now = obs.now_ms;

        // DoneFull auto-resume
        if matches!(self.phase, ChargePhase::Hold(HoldState::DoneFull)) {
            let res_soc = self.cfg.term_soc - 5;
            if self.batt.ui_soc < res_soc {
                self.phase = ChargePhase::Idle;
                Self::log(ev, format!("DONE_FULL_RESUME soc={} < {} (TERM_SOC={}) -> re-allow engage", self.batt.ui_soc, res_soc, self.cfg.term_soc));
            } else {
                return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
            }
        }

        // Post-TIMER_RESET renegotiation grace window
        let renego_ready = FastProto::from_chgtype(self.batt.charge_type).is_some_and(|p| {
            self.proto_eligible(p, obs.cvchg_loaded, obs.svooc_stat.as_ref()) && self.cap_valid
        });
        let grace_expired_proto = {
            let mut expired_proto = None;
            if let ChargePhase::Active(a) = &mut self.phase {
                if a.renegotiate_until_ms != 0 {
                    let hit_competing = a.proto.is_tr_crosstalk(self.batt.charge_type);
                    if hit_competing {
                        a.renegotiate_until_ms = 0;
                    } else if now >= a.renegotiate_until_ms {
                        a.renegotiate_until_ms = 0;
                        // Exit `Active` cleanly if still stuck at 5V / ineligible when grace expires,
                        // preventing an indefinite `saw_high_v=false` deadlock (both UFCS & SVOOC).
                        let v_ok = FastProto::from_chgtype(self.batt.charge_type)
                            .is_some_and(|p| self.batt.wired_vbus_mv > p.high_v_mv());
                        if !renego_ready || !v_ok {
                            expired_proto = Some(a.proto);
                        }
                    } else if !renego_ready {
                        return Some(self.finish_tick(obs, std::mem::take(ev), 1000, false));
                    }
                }
            }
            expired_proto
        };
        if let Some(expired_proto) = grace_expired_proto {
            self.session.latch_tr(expired_proto);
            Self::log(
                ev,
                format!(
                    "TIMER_RESET_GRACE_EXPIRED type={} vbus={} ibat={} -> release to stock & latch TR",
                    self.batt.charge_type, self.batt.wired_vbus_mv, self.batt.ibat_ma
                ),
            );
            self.csv(ev, "TR_GRACE_EXIT");
            self.enter_phase(ChargePhase::Idle, false);
            return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
        }

        // Direct protocol switch (drops old ActiveSession automatically while preserving
        // cell-level session OVP memory: `ovp_cap_ma`, `ovp_backoff_mv`, and `conservative_cell`
        // survive transient 15->2/4->15 blips and FAILSAFE 15->4->15 recoveries until unplug).
        if self.last_chgtype == 0 {
            self.last_chgtype = self.batt.charge_type;
        } else if self.batt.charge_type != self.last_chgtype {
            let (prev, next) = (self.last_chgtype, self.batt.charge_type);
            Self::log(ev, format!("PROTO_SWITCH {} -> {}; old CURR cleared & protocol state reset", prev, next));
            self.last_chgtype = next;
            if self.is_engaged() {
                if let Some(np) = FastProto::from_chgtype(next).filter(|&p| {
                    self.proto_eligible(p, obs.cvchg_loaded, obs.svooc_stat.as_ref())
                        && self.cap_valid
                }) {
                    let ks_limit = Self::effective_kernel_safety(np, obs);
                    let mut fresh = ActiveSession::new(np, self.caps.has_ufcs_pr, now);
                    if self.session.conservative_cell {
                        fresh.cv.dcir.high_r_mode = true;
                        fresh.cv.dcir.pinned_conservative = true;
                    }
                    fresh.gauge.resync_baseline_sample(
                        CellMv(self.batt.vbat_mv), CellMa(self.batt.ibat_ma), self.policy.cell_series, self.v_high_ok(), now,
                    );
                    self.phase = ChargePhase::Active(Box::new(fresh));
                    self.refresh_eff(obs.cvchg_loaded);
                    let (tgt, ceil) = self.compute_initial_target(np, now, ks_limit);
                    if let Some(a) = self.active_mut() {
                        a.target = tgt;
                        a.ceiling = ceil;
                    }
                }
            }
        }

        // drop_count recovery / 5-min decay
        if self.session.drop_count > 0 {
            if self.session.drop_temp_ref - self.batt.batt_temp >= 30 || self.batt.ui_soc - self.session.drop_soc_ref >= 10 {
                Self::log(
                    ev,
                    format!(
                        "DROP_RECOVERY reset drop_count={}->0 (temp {}->{}, soc {}->{})",
                        self.session.drop_count, self.session.drop_temp_ref, self.batt.batt_temp, self.session.drop_soc_ref, self.batt.ui_soc
                    ),
                );
                self.session.drop_count = 0;
                self.session.drop_soc_ref = self.batt.ui_soc;
                self.session.drop_temp_ref = self.batt.batt_temp;
                self.session.last_drop_ms = now;
                if matches!(self.phase, ChargePhase::Hold(HoldState::DropLatched)) {
                    self.phase = ChargePhase::Idle;
                }
            } else if now.saturating_sub(self.session.last_drop_ms) >= 300_000 {
                self.session.drop_count -= 1;
                self.session.last_drop_ms = now;
                if matches!(self.phase, ChargePhase::Hold(HoldState::DropLatched))
                    && self.session.drop_count < self.cfg.max_reengage
                {
                    self.phase = ChargePhase::Idle;
                }
                Self::log(ev, format!("DROP_DECAY drop_count={} (no drop for 5min)", self.session.drop_count));
            }
        } else {
            self.session.drop_soc_ref = self.batt.ui_soc;
            self.session.drop_temp_ref = self.batt.batt_temp;
        }

        // Supported protocol & cap validity filters
        let proto = FastProto::from_chgtype(self.batt.charge_type)
            .filter(|&p| self.proto_eligible(p, obs.cvchg_loaded, obs.svooc_stat.as_ref()));
        let Some(proto) = proto else {
            if self.batt.charge_type == FastProto::Svooc.chgtype()
                && self.cfg.vooc_enable == 1
                && self.cfg.svooc_cv_enable == 1
                && self.caps.supports_adsp_vooc_assist()
            {
                return Some(self.step_adsp_vooc_assist(obs, std::mem::take(ev)));
            }
            if self.is_engaged() || self.is_adsp_assist() {
                let was_adsp = self.is_adsp_assist();
                Self::log(ev, format!("unsupported protocol type={} -> release", self.batt.charge_type));
                self.enter_phase(ChargePhase::Idle, false);
                if was_adsp {
                    self.csv(ev, "ADSP_RELEASE");
                }
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
        };
        if self.is_adsp_assist() {
            self.enter_phase(ChargePhase::Idle, false);
        }
        if !self.cap_valid {
            if self.is_engaged() {
                Self::log(ev, "cap invalid -> release".to_string());
                self.enter_phase(ChargePhase::Idle, false);
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 1000, false));
        }

        if self.is_engaged() {
            return None;
        }

        // Pre-engage session circuit-breaker / high-VBUS / drop-limit gates
        if self.session.failsafe_trip_count >= FAILSAFE_MAX_TRIPS {
            if !matches!(self.phase, ChargePhase::Hold(HoldState::FailsafeBreaker)) {
                Self::log(ev, format!("FAILSAFE_BREAKER trips={} >= {} -> stock handover until unplug", self.session.failsafe_trip_count, FAILSAFE_MAX_TRIPS));
                self.csv(ev, "FAILSAFE_BREAKER");
                self.phase = ChargePhase::Hold(HoldState::FailsafeBreaker);
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
        }
        if !self.v_high_ok() {
            return Some(self.finish_tick(obs, std::mem::take(ev), 2000, false));
        }
        if self.session.drop_count > 0 && self.session.drop_count >= self.cfg.max_reengage {
            if !matches!(self.phase, ChargePhase::Hold(HoldState::DropLatched)) {
                Self::log(ev, format!("drop limit reached {} >= {}, no engage", self.session.drop_count, self.cfg.max_reengage));
                self.phase = ChargePhase::Hold(HoldState::DropLatched);
            }
            return Some(self.finish_tick(obs, std::mem::take(ev), 5000, false));
        }

        // ENGAGE transition
        let mut active = ActiveSession::new(proto, self.caps.has_ufcs_pr, now);
        if self.session.conservative_cell {
            active.cv.dcir.high_r_mode = true;
            active.cv.dcir.pinned_conservative = true;
        }
        active.gauge.resync_baseline_sample(
            CellMv(self.batt.vbat_mv), CellMa(self.batt.ibat_ma), self.policy.cell_series, self.v_high_ok(), now,
        );
        active.gauge.seen_fresh = !should_conservative_engage(
            &self.eff, self.batt.vbat_mv, self.batt.ibat_ma, self.batt.ui_soc, self.batt.discharging,
        );
        self.phase = ChargePhase::Active(Box::new(active));
        self.session.csv_tail.arm();

        let ks_limit = Self::effective_kernel_safety(proto, obs);
        let (init_tgt, init_ceil) = self.compute_initial_target(proto, now, ks_limit);
        let eff_cap = self.effective_cap_ma();
        if let Some(a) = self.active_mut() {
            a.target = init_tgt;
            a.ceiling = init_ceil;
        }

        if self.session.dropped_to_5v {
            self.session.dropped_to_5v = false;
            self.session.thermal.reset_window(self.batt.batt_temp, now);
            Self::log(
                ev,
                format!(
                    "RE-ENGAGE drop={} max={} type={} soc={} vbat={} ith={} target={}",
                    self.session.drop_count, self.cfg.max_reengage, proto.chgtype(),
                    self.batt.ui_soc, self.batt.vbat_mv, self.session.thermal.ith_cur, init_tgt.0
                ),
            );
            self.csv(ev, "REENGAGE");
        } else {
            Self::log(
                ev,
                format!(
                    "ENGAGE type={} soc={} vbat={} ibat={} cap={} sp={} cv={} target={}{}",
                    proto.chgtype(), self.batt.ui_soc, self.batt.vbat_mv, self.batt.ibat_ma,
                    eff_cap, self.eff.setpoint, u8::from(self.is_in_cv_zone()), init_tgt.0,
                    if self.session.ovp_cap_ma.is_some() { " (ovp_derated)" } else { "" }
                ),
            );
        }
        None
    }

    fn step_active(&mut self, obs: &TickObs, tb: TempBounds, mut ev: Vec<TickEvent>) -> TickOutput {
        let now = obs.now_ms;
        let v_high = self.v_high_ok();
        let ibat_ibus = self.ibat_ibus();
        let eff_cap = self.effective_cap_ma();

        let kernel_safety = {
            let a = self.active_mut().expect("active");
            for line in a.safety_shadow.observe(a.proto.chgtype(), &obs.kernel_safety, a.target) {
                Self::log(&mut ev, line);
            }
            Self::effective_kernel_safety(a.proto, obs)
        };

        let in_cv = self.is_in_cv_zone();
        self.session.cool_mode_active =
            update_cool_mode(self.session.cool_mode_active, self.batt.batt_temp);

        // Active housekeeping & UFCS/SVOOC Timer Reset check
        let (proto, target_now, tr_reason, pps_wd_trip) = {
            let ChargePhase::Active(a) = &mut self.phase else { unreachable!() };
            if in_cv && self.batt.ibat_ma <= 10 {
                a.zero_ibat_hits += 1;
                if a.zero_ibat_hits >= 10 {
                    Self::log(&mut ev, format!("CV_ZERO ibat={} vbat={} target={}", self.batt.ibat_ma, self.batt.vbat_mv, a.target.0));
                    a.zero_ibat_hits = 0;
                }
            } else {
                a.zero_ibat_hits = 0;
            }
            // QCOM coprocessor PPS 3000ms MOS watchdog guard (SOC_VENDOR == Qcom, zero model hardcoding)
            let has_coproc_pps = self.policy.soc_vendor == SocVendor::Qcom
                && (self.policy.soccp_support || self.caps.ap_voocphy_known_adsp);
            let zero_chg_curr =
                (!self.batt.discharging && self.batt.ibat_ma <= 50)
                    || (!self.batt.led_on && self.batt.discharging && self.batt.ibat_ma <= 350);
            let pps_wd = if has_coproc_pps
                && a.proto == FastProto::Pps
                && v_high
                && a.saw_high_v
                && zero_chg_curr
                && self.batt.ui_soc < 98
            {
                if a.pps_zero_ibat_since_ms == 0 {
                    a.pps_zero_ibat_since_ms = now;
                    false
                } else {
                    now.saturating_sub(a.pps_zero_ibat_since_ms) >= QCOM_PPS_MOS_WD_GUARD_MS
                }
            } else {
                a.pps_zero_ibat_since_ms = 0;
                false
            };
            let supports_tr = a.proto.supports_timer_reset();
            if supports_tr && !self.batt.discharging && v_high {
                a.peak_tracker.observe(ibat_ibus, now);
            }
            let hw_fault_active = (a.proto == FastProto::Svooc
                && obs.svooc_stat.as_ref().is_some_and(|s| s.cp_fault > 0))
                || obs
                    .kernel_safety
                    .vote
                    .as_ref()
                    .is_some_and(|v| v.voter != "CABLE_MAX_VOTER");
            let vphy_gate_ok = a.proto != FastProto::Svooc
                || obs.svooc_stat.is_some_and(|s| s.vphy_warm_act)
                || self.batt.batt_temp < 430;
            let tr_latched = self.session.is_tr_latched(a.proto);
            let mut tr = None;
            let tr_ok = self.cfg.timer_reset_enable == 1
                && supports_tr
                && !tr_latched
                && !hw_fault_active
                && vphy_gate_ok
                && !self.batt.discharging
                && v_high
                && self.batt.vbat_mv <= self.eff.setpoint - self.cfg.timer_reset_vbat_margin
                && self.batt.ui_soc < self.cfg.timer_reset_soc
                && self.session.timer_reset_count < self.cfg.timer_reset_max
                && self.batt.batt_temp < tb.engage_max.0 - 20
                && (self.session.thermal.drop_ms == 0 || now.saturating_sub(self.session.thermal.drop_ms) >= 30_000);
            let elapsed = now.saturating_sub(a.last_timer_reset_ms);
            let min_ms = ((self.cfg.timer_reset_interval as u64) * 850).max(30_000);
            if tr_ok && elapsed >= 10_800_000 {
                tr = Some("timeout180m");
            } else if a.tr_throttle.step(TrThrottleObs {
                now_ms: now,
                eligible: tr_ok && elapsed >= min_ms,
                v_high,
                discharging: self.batt.discharging,
                cap: BusMa(eff_cap),
                target: a.target,
                ceiling: a.ceiling,
                peak_ibus: a.peak_tracker.peak_ibus,
                cur_ibus: ibat_ibus,
            }) {
                tr = Some("adapter_throttle");
            }
            if v_high {
                a.saw_high_v = true;
            }
            (a.proto, a.target, tr, pps_wd)
        };
        if pps_wd_trip {
            Self::log(
                &mut ev,
                format!(
                    "PPS_MOS_WD_GUARD vbus={} ibat={} soc={} -> release before 3s coproc MOS_TIMEOUT",
                    self.batt.wired_vbus_mv, self.batt.ibat_ma, self.batt.ui_soc
                ),
            );
            self.enter_phase(ChargePhase::Idle, true);
            self.csv(&mut ev, "PPS_MOS_WD");
            return self.finish_tick(obs, ev, 2000, false);
        }
        if let Some(reason) = tr_reason {
            ev.push(TickEvent::TimerReset(reason));
            return self.finish_tick(obs, ev, 0, false);
        }

        // Thermal ceiling, read-only T_FG soft-derate guard & HARD_RED check
        let eff_thermal_tgt = self.cfg.effective_thermal_target(self.session.night_active);
        self.adjust_thermal_for_target_change(eff_thermal_tgt, &mut ev);
        let ceiling = self.run_thermal(now);
        let tfg_protect = self.step_tfg_guard(obs, &mut ev, eff_cap, self.cfg.derate_floor_ma);
        let eff_thermal_ceil = match tfg_protect {
            Some(tc) => BusMa(ceiling.0.min(tc.0)),
            None => ceiling,
        };
        if let Some(a) = self.active_mut() {
            a.ceiling = eff_thermal_ceil;
        }
        if self.batt.vbat_mv >= self.eff.hard_red {
            return self.step_overvolt(obs, ev, ibat_ibus, kernel_safety, tfg_protect, true);
        }

        // Full-charge termination (runs before BUS_DROP so SOC=100 cutoff emits TERMINATE)
        let tail_max_ibus_ma = if proto == FastProto::Ufcs && self.caps.has_ufcs_pr {
            FullTermTracker::TAIL_MAX_IBUS_UFCS_PR_MA
        } else {
            FullTermTracker::TAIL_MAX_IBUS_MA
        };
        let term = {
            let ChargePhase::Active(a) = &mut self.phase else { unreachable!() };
            let sample_seq = a.gauge.sample_seq;
            a.full_term.step(
                &self.cfg,
                &self.eff,
                FullTermSample {
                    in_cv_zone: in_cv,
                    ui_soc: self.batt.ui_soc,
                    discharging: self.batt.discharging,
                    vbat: CellMv(self.batt.vbat_mv),
                    ibat_ibus,
                    sample_seq,
                    tail_max_ibus_ma,
                    now_ms: now,
                },
            )
        };
        match term {
            FullTermOutcome::Primary => {
                Self::log(&mut ev, format!("TERMINATE soc={} ibat={} ibat_ibus={} term_curr={} -> release to stock", self.batt.ui_soc, self.batt.ibat_ma, ibat_ibus.0, self.cfg.term_curr));
                self.enter_phase(ChargePhase::Hold(HoldState::DoneFull), false);
                self.csv(&mut ev, "TERMINATE");
                return self.finish_tick(obs, ev, 0, false);
            }
            FullTermOutcome::TailFallback { duration_ms } => {
                Self::log(&mut ev, format!("TERMINATE_TAIL soc={} vbat={} ibat_ibus={} dur={}ms -> gentle handover to stock buck", self.batt.ui_soc, self.batt.vbat_mv, ibat_ibus.0, duration_ms));
                self.enter_phase(ChargePhase::Hold(HoldState::DoneFull), false);
                self.csv(&mut ev, "TERMINATE_TAIL");
                return self.finish_tick(obs, ev, 0, false);
            }
            FullTermOutcome::None => {}
        }

        // Debounced BUS_DROP (>= 3500ms at 5V after saw_high_v, regardless of current level)
        if let Some(out) = self.try_bus_drop(obs, proto, target_now, &mut ev) {
            return out;
        }

        // Pre-clamp `a.target` against hard upper bounds before EMERG / VoltageCvVoter
        let mut bound = ceiling;
        let mut bound_voter = VoteSource::Thermal;
        if let Some(tc) = tfg_protect.filter(|tc| tc.0 <= bound.0) {
            bound = tc;
            bound_voter = VoteSource::TfgProtect;
        }
        if let Some(ks) = kernel_safety.filter(|ks| ks.0 <= bound.0) {
            bound = ks;
            bound_voter = VoteSource::KernelSafety;
        }
        if self.active().expect("active").target.0 > bound.0 {
            if let Some(a) = self.active_mut() {
                a.target = bound;
            }
            self.note_win_voter(&mut ev, bound_voter, bound, true);
            if bound_voter == VoteSource::Thermal {
                Self::log(
                    &mut ev,
                    format!(
                        "THERMAL t={} pred={} tgt={} ith={} ceiling={} target={}",
                        self.batt.batt_temp, self.session.thermal.pred,
                        self.cfg.effective_thermal_target(self.session.night_active),
                        self.session.thermal.ith_cur, ceiling.0, bound.0
                    ),
                );
            }
        }

        // EMERG over-volt_max step-down
        let dt_ms = {
            let a = self.active_mut().expect("active");
            let dt = now.saturating_sub(a.cv.last_ms).max(1) as i64;
            a.cv.last_ms = now;
            dt
        };
        if self.batt.vbat_mv > self.eff.volt_max {
            return self.step_overvolt(obs, ev, ibat_ibus, kernel_safety, tfg_protect, false);
        }
        if let Some(a) = self.active_mut() {
            a.overvolt_level = 0;
        }

        // Universal 11V open-circuit spike collapse & CP VBUS headroom protection
        let ctx = ActiveTickCtx {
            proto,
            v_high,
            eff_cap,
            ibat_ibus,
            ceiling,
            tfg_protect,
            kernel_safety,
        };
        if let Some(out) = self.try_cp_protection(obs, &ctx, &mut ev) {
            return out;
        }
        let (vbus_warn, _) = self.policy.cp_vbus_headroom_bounds();

        // Continuous non-latching physics VoltageCvVoter + unconditional MinArbiter
        let (error, cool_mode, series, vbat, has_ufcs_pr) = (
            self.eff.setpoint - self.batt.vbat_mv,
            self.session.cool_mode_active,
            self.policy.cell_series,
            CellMv(self.batt.vbat_mv),
            self.caps.has_ufcs_pr,
        );
        let (out, pre_target, new_hr, r_mohm, dv, di, integral, trip_armed) = {
            let ChargePhase::Active(a) = &mut self.phase else { unreachable!() };
            let (was_hr, pre_target) = (a.cv.dcir.high_r_mode, a.target.0);
            a.cv.observe_dynamics(DynamicsObs {
                eff: &self.eff,
                gauge: &a.gauge,
                series,
                vbat,
                v_high_ok: v_high,
                discharging: self.batt.discharging,
                led_on: self.batt.led_on,
                now_ms: now,
            });
            let pacer_step = a.pacer.profile().step_ma();
            let out = a.cv.step(&CvInput {
                cfg: &self.cfg,
                eff: &self.eff,
                gauge: &a.gauge,
                proto,
                has_ufcs_pr,
                pacer_step_ma: pacer_step,
                series,
                vbat,
                vbus_mv: self.batt.wired_vbus_mv,
                vbus_warn_mv: vbus_warn,
                ibat_ibus,
                soc: self.batt.ui_soc,
                discharging: self.batt.discharging,
                v_high_ok: v_high,
                led_on: self.batt.led_on,
                cap: BusMa(eff_cap),
                tfg_protect,
                thermal_ceil: ceiling,
                kernel_safety,
                now_ms: now,
                dt_ms,
                target: a.target,
                last_written: a.last_written,
                cool_mode,
            });
            a.target = out.target_current;
            (
                out,
                pre_target,
                !was_hr && a.cv.dcir.high_r_mode,
                a.cv.dcir.last_r_mohm,
                a.gauge.dv_mv,
                a.gauge.di_ma,
                a.cv.integral_mvs,
                a.cv.hw_trip.is_armed(),
            )
        };

        if new_hr {
            Self::log(&mut ev, format!("HIGH_R_MODE r_mohm={} vbat={} dv={} di_cell={} temp={} -> conservative ramp", r_mohm, self.batt.vbat_mv, dv, di, self.batt.batt_temp));
            self.csv(&mut ev, "HIGH_R_MODE");
        }
        if out.pps_floor_relief {
            Self::log(
                &mut ev,
                format!(
                    "PPS_FLOOR_RELIEF vbat={} vbus={} ibat_ibus={} target={} -> {}mA (deadband align)",
                    self.batt.vbat_mv,
                    self.batt.wired_vbus_mv,
                    ibat_ibus.0,
                    pre_target,
                    out.target_current.0
                ),
            );
        }
        self.note_win_voter(&mut ev, out.win_voter, out.target_current, out.should_write);
        self.csv(&mut ev, &format!("adj={} err={} int={}", out.adjust, error, integral));

        self.step_tr_verify(now, &ctx, &mut ev);

        let mut sleep_ms = proto.cv_poll_ms(self.batt.vbat_mv, &self.eff);
        if trip_armed
            || (v_high
                && !self.batt.discharging
                && ibat_ibus.0 >= 500
                && is_cp_vbus_in_11v_band(self.batt.wired_vbus_mv)
                && self.batt.wired_vbus_mv >= vbus_warn - CP_VBUS_FAST_POLL_MARGIN_MV)
        {
            sleep_ms = sleep_ms.min(500);
        }
        self.finish_tick(obs, ev, sleep_ms, out.force_write)
    }

    /// Unified post-`TIMER_RESET` verification (UFCS + AP-SVOOC): runs AFTER all protection cuts
    /// & `pid.step()` so same-tick `CP_HEADROOM`/`HW_TRIP`/`EMERG`/`HARD_RED` and PID raise limiters
    /// cannot falsely latch. Brief `!v_high`/`discharging` samples during the initial 8s CP startup
    /// grace window are ignored instead of prematurely cancelling verification.
    fn step_tr_verify(&mut self, now: u64, ctx: &ActiveTickCtx, ev: &mut Vec<TickEvent>) {
        if !ctx.proto.supports_timer_reset() {
            return;
        }
        let Some(mut v) = self.active_mut().and_then(|a| a.tr_verify.take()) else {
            return;
        };
        let req = v.req_ibus_ma();
        let eff_thermal_ceil = match ctx.tfg_protect {
            Some(tc) => BusMa(ctx.ceiling.0.min(tc.0)),
            None => ctx.ceiling,
        };
        let (vbus_warn, _) = self.policy.cp_vbus_headroom_bounds();
        let (cur_tgt, soft_cap_ma, calm_active, trip_armed, high_r_mode, gauge_slow_mode) = self
            .active()
            .map(|a| {
                (
                    a.target.0,
                    a.cv.ov_soft_cap.map(|c| c.0),
                    a.cv.calm_active(now),
                    a.cv.hw_trip.is_armed(),
                    a.cv.dcir.high_r_mode,
                    a.gauge.slow_mode,
                )
            })
            .unwrap_or((0, None, false, false, false, false));
        let vbus_hold_raise = trip_armed
            || (ctx.v_high
                && !self.batt.discharging
                && ctx.ibat_ibus.0 >= 500
                && is_cp_vbus_in_11v_band(self.batt.wired_vbus_mv)
                && self.batt.wired_vbus_mv >= vbus_warn);
        let raise_limited_below_req = cur_tgt < req
            && (calm_active || vbus_hold_raise || self.batt.vbat_mv >= self.eff.warn);
        let in_startup_grace = v.in_startup_grace(now);
        let own_limited = (!in_startup_grace && (!ctx.v_high || self.batt.discharging))
            || self.batt.vbat_mv >= self.eff.stop
            || ctx.eff_cap < req
            || eff_thermal_ceil.0 < req
            || soft_cap_ma.is_some_and(|c| c < req)
            || ctx.kernel_safety.is_some_and(|k| k.0 < req)
            || ctx.tfg_protect.is_some_and(|t| t.0 < req)
            || raise_limited_below_req;
        // Pause the 40s failure countdown ONLY when controller slow-ramp mode is active
        // (`RAMP_COARSE_MA=0/<300`, `high_r_mode`, `cool_mode`, or `gauge.slow_mode`), `cur_tgt < req`,
        // AND live current tracks `cur_tgt` within 250 mA (proving the adapter is following our slow
        // ramp rather than refusing current under high-SOC `lead_headroom`). Hard-capped at 180s.
        let slow_ramp_mode = self.cfg.ramp_coarse_ma == 0
            || self.cfg.ramp_coarse_ma < 300
            || high_r_mode
            || self.session.cool_mode_active
            || gauge_slow_mode;
        let slow_ramp_pause = slow_ramp_mode
            && cur_tgt < req
            && !self.batt.discharging
            && ctx.v_high
            && ctx.ibat_ibus.0 >= cur_tgt.saturating_sub(TrVerify::SLOW_RAMP_TRACK_MARGIN_MA);
        let proto_ct = ctx.proto.chgtype();
        match v.step(now, ctx.ibat_ibus, own_limited, slow_ramp_pause) {
            TrVerifyOutcome::Pending => {
                if let Some(a) = self.active_mut() {
                    a.tr_verify = Some(v);
                }
            }
            TrVerifyOutcome::Passed => {
                Self::log(
                    ev,
                    format!(
                        "TR_VERIFY ok proto={} ibus={} req>={}mA (60s sustained)",
                        proto_ct, ctx.ibat_ibus.0, req
                    ),
                );
            }
            TrVerifyOutcome::Cancelled => {
                Self::log(
                    ev,
                    format!(
                        "TR_VERIFY cancelled (own_limit) proto={} ibus={} tgt={} ceil={} cap={} soft_cap={} vbat={} warn={} stop={} calm={} vh={}",
                        proto_ct,
                        ctx.ibat_ibus.0,
                        cur_tgt,
                        eff_thermal_ceil.0,
                        ctx.eff_cap,
                        soft_cap_ma.unwrap_or(-1),
                        self.batt.vbat_mv,
                        self.eff.warn,
                        self.eff.stop,
                        u8::from(calm_active),
                        u8::from(vbus_hold_raise)
                    ),
                );
            }
            TrVerifyOutcome::LatchFailed(why) => {
                self.session.latch_tr(ctx.proto);
                Self::log(
                    ev,
                    format!(
                        "TR_LATCH proto={} reason={} ibus={} req>={}mA",
                        proto_ct, why, ctx.ibat_ibus.0, req
                    ),
                );
                self.csv(ev, "TR_LATCH");
            }
        }
    }

    fn try_bus_drop(
        &mut self,
        obs: &TickObs,
        proto: FastProto,
        target_now: BusMa,
        ev: &mut Vec<TickEvent>,
    ) -> Option<TickOutput> {
        let now = obs.now_ms;
        let drop_now = {
            let ChargePhase::Active(a) = &mut self.phase else { unreachable!() };
            if a.renegotiate_until_ms == 0 || now >= a.renegotiate_until_ms {
                a.renegotiate_until_ms = 0;
                // Once HV direct-charge (`saw_high_v`) has established, sustained >=3.5s at 5V
                // indicates CP shutoff / 5V Buck fallback regardless of target current level
                // (fixes low-current CV 5V hangs such as PJX110 600 mA and PLC110 R2 1423 mA),
                // while 3.5s debounce still rides through 1-2s SOC=1%/10% transient VBUS dips.
                if proto.is_bus_drop_vbus(self.batt.wired_vbus_mv, a.saw_high_v) {
                    if a.drop_lo_since_ms == 0 {
                        a.drop_lo_since_ms = now;
                        false
                    } else {
                        now.saturating_sub(a.drop_lo_since_ms) >= 3500
                    }
                } else {
                    a.drop_lo_since_ms = 0;
                    false
                }
            } else {
                a.drop_lo_since_ms = 0;
                if a.gate_log_ms == 0 || now.saturating_sub(a.gate_log_ms) >= 60_000 {
                    a.gate_log_ms = now;
                    Self::log(
                        ev,
                        format!(
                            "DROP_GATE closed now={} until={} vbus={}",
                            now, a.renegotiate_until_ms, self.batt.wired_vbus_mv
                        ),
                    );
                }
                false
            }
        };
        if !drop_now || self.session.dropped_to_5v {
            return None;
        }
        // High-SOC (>=95%) sustained 5V fallback is a clean tail handover to stock 5V Buck
        // (DoneFull) and must NOT count toward fault `drop_count` / `DropLatched`.
        if self.batt.ui_soc >= 95 {
            Self::log(
                ev,
                format!(
                    "TERMINATE_TAIL (high_soc_5v) type={} soc={} temp={} vbus={} target={} -> clean handover to stock buck (no drop_count)",
                    proto.chgtype(),
                    self.batt.ui_soc,
                    self.batt.batt_temp,
                    self.batt.wired_vbus_mv,
                    target_now.0
                ),
            );
            self.enter_phase(ChargePhase::Hold(HoldState::DoneFull), false);
            self.csv(ev, "TERMINATE_TAIL");
            return Some(self.finish_tick(obs, std::mem::take(ev), 0, false));
        }
        if let Some(a) = self.active() {
            if a.cv.ov_episodes > 0 {
                if let Some(sc) = a.cv.ov_soft_cap {
                    self.session.ovp_cap_ma = Some(
                        self.session
                            .ovp_cap_ma
                            .map_or(sc, |prev| BusMa(prev.0.min(sc.0))),
                    );
                }
            }
        }
        self.session.drop_count += 1;
        self.session.last_drop_ms = now;
        self.session.drop_soc_ref = self.batt.ui_soc;
        self.session.drop_temp_ref = self.batt.batt_temp;
        Self::log(
            ev,
            format!(
                "BUS_DROP high->5V at type={} soc={} temp={} vbus={} target={} count={} -> RELEASE_ALL(keep_thermal)",
                proto.chgtype(),
                self.batt.ui_soc,
                self.batt.batt_temp,
                self.batt.wired_vbus_mv,
                target_now.0,
                self.session.drop_count
            ),
        );
        self.csv(ev, "BUS_DROP");
        self.enter_phase(ChargePhase::Idle, true);
        Some(self.finish_tick(obs, std::mem::take(ev), 2000, false))
    }

    fn try_cp_protection(
        &mut self,
        obs: &TickObs,
        ctx: &ActiveTickCtx,
        ev: &mut Vec<TickEvent>,
    ) -> Option<TickOutput> {
        let now = obs.now_ms;
        let hw_trip_ev = {
            let ChargePhase::Active(a) = &mut self.phase else { unreachable!() };
            if a.renegotiate_until_ms == 0 {
                a.cv.hw_trip.observe(HwTripObs {
                    vbus_mv: self.batt.wired_vbus_mv,
                    vbat_mv: self.batt.vbat_mv,
                    ibat_ibus: ctx.ibat_ibus,
                    discharging: self.batt.discharging,
                    v_high_ok: ctx.v_high,
                    saw_high_v: a.saw_high_v,
                    now_ms: now,
                })
            } else {
                None
            }
        };
        if let Some(trip) = hw_trip_ev {
            let target_cur = self.active().expect("active").target;
            let base = if target_cur.0 > 0 {
                trip.pre_ibus.0.min(target_cur.0)
            } else {
                trip.pre_ibus.0
            };
            let min_keep = self
                .cfg
                .derate_floor_ma
                .clamp(300, ctx.eff_cap.max(300))
                .max(500)
                .min(ctx.eff_cap.max(300));
            let raw_cut = (base * HW_TRIP_DERATE_PCT / 100).max(min_keep);
            return Some(self.commit_cut_decision(
                obs,
                std::mem::take(ev),
                CutRequest {
                    kind: CutKind::HwTrip,
                    cut_target: BusMa(raw_cut.max(300)),
                    eff_cap: ctx.eff_cap,
                    ceiling: ctx.ceiling,
                    tfg_protect: ctx.tfg_protect,
                    kernel_safety: ctx.kernel_safety,
                    count_episode: true,
                    csv_tag: "HW_TRIP",
                    log_prefix: format!(
                        "HW_TRIP_DERATE pre_ibus={}mA pre_vbus={}mV spike_vbus={}mV",
                        trip.pre_ibus.0, trip.pre_vbus_mv, trip.spike_vbus_mv
                    ),
                },
            ));
        }

        let (_, vbus_soft_max) = self.policy.cp_vbus_headroom_bounds();
        if ctx.v_high
            && !self.batt.discharging
            && ctx.ibat_ibus.0 >= 500
            && is_cp_vbus_in_11v_band(self.batt.wired_vbus_mv)
            && self.batt.wired_vbus_mv >= vbus_soft_max
        {
            let (cooldown_ok, target_cur) = {
                let a = self.active().expect("active");
                (
                    now.saturating_sub(a.cv.last_vbus_cut_ms) >= CP_VBUS_CUT_MIN_INTERVAL_MS,
                    a.target,
                )
            };
            if cooldown_ok {
                let base = ctx.ibat_ibus.0.min(target_cur.0).max(300);
                let min_step = match ctx.proto {
                    FastProto::Ufcs => 50,
                    FastProto::Svooc | FastProto::Pps => 100,
                };
                let min_keep = self
                    .cfg
                    .derate_floor_ma
                    .clamp(300, ctx.eff_cap.max(300))
                    .max(500)
                    .min(ctx.eff_cap.max(300));
                let raw_cut = (base * (100 - CP_VBUS_CUT_PCT) / 100)
                    .min(base - min_step)
                    .max(min_keep);
                return Some(self.commit_cut_decision(
                    obs,
                    std::mem::take(ev),
                    CutRequest {
                        kind: CutKind::CpHeadroom,
                        cut_target: BusMa(raw_cut.max(300)),
                        eff_cap: ctx.eff_cap,
                        ceiling: ctx.ceiling,
                        tfg_protect: ctx.tfg_protect,
                        kernel_safety: ctx.kernel_safety,
                        count_episode: false,
                        csv_tag: "CP_HEADROOM",
                        log_prefix: format!(
                            "CP_HEADROOM vbus={} >= {} vbat={} ibat={}",
                            self.batt.wired_vbus_mv,
                            vbus_soft_max,
                            self.batt.vbat_mv,
                            self.batt.ibat_ma
                        ),
                    },
                ));
            }
        }
        None
    }

    /// Unified unconditional `MinArbiter` arbitration, recovering `ov_soft_cap`/calm window & logging
    /// pipeline for all emergency/protection cuts (`EMERG`, `HARD_RED`, `HW_TRIP_DERATE`, `CP_HEADROOM`).
    fn commit_cut_decision(
        &mut self,
        obs: &TickObs,
        mut ev: Vec<TickEvent>,
        req: CutRequest,
    ) -> TickOutput {
        let now = obs.now_ms;
        let (last_wr, proto_min) = {
            let a = self.active().expect("active");
            (a.last_written, a.proto.min_active_bus_ma())
        };
        let (cp_headroom, overvolt_cut) = match req.kind {
            CutKind::CpHeadroom => (Some(req.cut_target), None),
            CutKind::Emerg { .. } | CutKind::HardRed | CutKind::HwTrip => {
                (None, Some(req.cut_target))
            }
        };
        let dec = MinArbiter::arbitrate(ArbiterReq {
            votes: MinVotes {
                kernel_safety: req.kernel_safety,
                failsafe: None,
                cp_headroom,
                tfg_protect: req.tfg_protect,
                thermal: Some(BusMa(req.ceiling.0.max(0))),
                overvolt_cut,
                voltage_cv: None,
                cap: (req.eff_cap > 0).then_some(BusMa(req.eff_cap)),
            },
            adjust: -1,
            wants_write: true,
            force_write: true,
            last_written: last_wr,
        });
        let new_tgt = if dec.win_voter == VoteSource::KernelSafety {
            BusMa(dec.target.0.max(0))
        } else {
            let mut ma = dec.target.0.max(proto_min);
            if req.eff_cap > 0 {
                ma = ma.min(req.eff_cap);
            }
            BusMa(ma)
        };
        let (episodes, soft_cap) = {
            let a = self.active_mut().expect("active");
            a.target = new_tgt;
            a.cv.record_protection_cut(new_tgt, req.count_episode, now);
            if matches!(req.kind, CutKind::CpHeadroom) {
                a.cv.last_vbus_cut_ms = now;
            }
            (
                a.cv.ov_episodes,
                a.cv.ov_soft_cap.map_or(new_tgt.0, |c| c.0),
            )
        };
        if matches!(req.kind, CutKind::HwTrip) && episodes >= 2 {
            let cap_lock = BusMa(soft_cap);
            self.session.ovp_cap_ma = Some(
                self.session
                    .ovp_cap_ma
                    .map_or(cap_lock, |p| BusMa(p.0.min(cap_lock.0))),
            );
            self.session.conservative_cell = true;
        }
        // Cancel post-TR verifier immediately on any own emergency/protection cut.
        if let Some(v) = self.active_mut().and_then(|a| a.tr_verify.take()) {
            Self::log(
                &mut ev,
                format!(
                    "TR_VERIFY cancelled (cut={} tgt={} req>={}mA)",
                    req.csv_tag,
                    new_tgt.0,
                    v.req_ibus_ma()
                ),
            );
        }
        self.note_win_voter(&mut ev, dec.win_voter, new_tgt, true);
        let log_line = match req.kind {
            CutKind::Emerg { exceed_mv, step_pct } => format!(
                "{} exceed={} mV step={} percent -> {} win={}",
                req.log_prefix, exceed_mv, step_pct, new_tgt.0, dec.win_voter.as_str()
            ),
            CutKind::HardRed => format!(
                "{} -> target={} win={} ep={} calm=4.5s",
                req.log_prefix, new_tgt.0, dec.win_voter.as_str(), episodes
            ),
            CutKind::HwTrip => format!(
                "{} -> target={}mA win={} ep={} calm=4.5s",
                req.log_prefix, new_tgt.0, dec.win_voter.as_str(), episodes
            ),
            CutKind::CpHeadroom => format!(
                "{} -> target={}mA win={}",
                req.log_prefix, new_tgt.0, dec.win_voter.as_str()
            ),
        };
        Self::log(&mut ev, log_line);
        self.csv(&mut ev, req.csv_tag);
        self.finish_tick(obs, ev, 500, true)
    }

    /// AP-side thermal-ceiling, T_FG soft-derate & 49.5°C warm assist for Qualcomm ADSP SVOOC flagships.
    /// Leaves ADSP firmware's internal battery voltage curve & full-charge termination untouched;
    /// drives `VOOC_CURR` via `ThermalState` + `TfgGuardState` (with anti-windup anchored near live
    /// `ibat_ibus` and non-increasing ratchet protection at `SOC >= 76%`), sets `COOL_DOWN=0`, enables
    /// `svooc_warm_hook` (49.5°C) + gated `shell_back` injection, and releases cleanly to stock at
    /// `>= 49.5°C`, 5V drop, or `KernelSafety` hard-stop.
    fn step_adsp_vooc_assist(
        &mut self,
        obs: &TickObs,
        mut ev: Vec<TickEvent>,
    ) -> TickOutput {
        let now = obs.now_ms;
        let temp = self.batt.batt_temp;

        let eff_cap = self.effective_cap_ma();
        let v_high = self.v_high_ok();
        let cap_ok = self.cap_valid && self.cap_current >= 500 && eff_cap >= 500;
        if !cap_ok {
            if self.is_adsp_assist() {
                Self::log(
                    &mut ev,
                    format!(
                        "ADSP_VOOC_ASSIST release (vbus={} cap_valid={} cap={} eff_cap={})",
                        self.batt.wired_vbus_mv, self.cap_valid, self.cap_current, eff_cap
                    ),
                );
                self.enter_phase(ChargePhase::Idle, false);
                self.csv(&mut ev, "ADSP_RELEASE");
            }
            return self.finish_tick(obs, ev, 2000, false);
        }
        if !v_high {
            // While already in `AdspVoocAssist` on `ct == 14`, debounce transient single-tick VBUS
            // dips (e.g. RMX5200 SOC=1% `vbus=29 mV`) for `ADSP_LOW_VBUS_DEBOUNCE_MS` (3.5s) before
            // tearing down `pacer`/`thermal`/`safety_shadow`. Protocol switch or unplug releases at once.
            if let ChargePhase::AdspVoocAssist(adsp) = &mut self.phase {
                if adsp.low_vbus_since_ms == 0 {
                    adsp.low_vbus_since_ms = now;
                }
                if now.saturating_sub(adsp.low_vbus_since_ms) < ADSP_LOW_VBUS_DEBOUNCE_MS {
                    return self.finish_tick(obs, ev, 1000, false);
                }
                Self::log(
                    &mut ev,
                    format!(
                        "ADSP_VOOC_ASSIST release (vbus={} cap_valid={} cap={} eff_cap={})",
                        self.batt.wired_vbus_mv, self.cap_valid, self.cap_current, eff_cap
                    ),
                );
                self.enter_phase(ChargePhase::Idle, false);
                self.csv(&mut ev, "ADSP_RELEASE");
            }
            return self.finish_tick(obs, ev, 2000, false);
        } else if let ChargePhase::AdspVoocAssist(adsp) = &mut self.phase {
            adsp.low_vbus_since_ms = 0;
        }

        let ks_limit = Self::effective_kernel_safety(FastProto::Svooc, obs);
        if ks_limit.is_some_and(|v| v.0 < 500) {
            if self.is_adsp_assist() {
                Self::log(
                    &mut ev,
                    format!(
                        "ADSP_VOOC_ASSIST safety release (VOOC_CURR safety={:?})",
                        ks_limit
                    ),
                );
                self.enter_phase(ChargePhase::Idle, false);
                self.csv(&mut ev, "ADSP_RELEASE");
            }
            return self.finish_tick(obs, ev, 2000, false);
        }

        let entering = !self.is_adsp_assist();
        if entering {
            let pacer = ActuatorPacer::new(ActuatorProfile::for_coproc_svooc(
                self.policy.vooc_curr_table_type,
                self.policy.cell_series,
            ));
            self.enter_phase(
                ChargePhase::AdspVoocAssist(Box::new(AdspAssistSession {
                    vooc_curr_ma: BusMa(0),
                    ceiling: BusMa(0),
                    pacer,
                    safety_shadow: KernelSafetyShadowTracker::default(),
                    low_vbus_since_ms: 0,
                    cap_invalid_since_ms: 0,
                })),
                false,
            );
            self.session.csv_tail.arm();
        }

        let cap = eff_cap;
        let ibat_ibus = self.ibat_ibus();
        let lo = 500.min(cap.max(0));
        let floor = self.cfg.derate_floor_ma.clamp(lo, cap.max(lo));
        let eff_tgt = self.cfg.effective_thermal_target(self.session.night_active);
        if !self.batt.discharging {
            self.session.thermal.anchor_headroom(
                Temp01C(temp),
                Temp01C(eff_tgt),
                ibat_ibus,
                BusMa(floor),
                BusMa(cap),
            );
        }
        // At SOC >= 76%, stock `oplus_vooc_fastchg_work` enforces a monotonic `pre_ret_info` ratchet
        // (lower-only), so set `lock_raise = true` to suppress useless upward ceiling creep.
        let thermal_ceil = self.session.thermal.step(ThermalInput {
            temp: Temp01C(temp),
            cap: BusMa(cap),
            floor: BusMa(floor),
            target: Temp01C(eff_tgt),
            now_ms: now,
            lock_raise: self.batt.ui_soc >= ADSP_VOOC_RATCHET_SOC,
            discharging: self.batt.discharging,
            v_high_ok: true,
            ibat_ibus,
            bypass_anti_windup: false,
        });
        let tfg_protect = self.step_tfg_guard(obs, &mut ev, cap, floor);
        let eff_ceil = tfg_protect.map_or(thermal_ceil, |tc| BusMa(thermal_ceil.0.min(tc.0)));
        let raw_dec = MinArbiter::arbitrate(ArbiterReq {
            votes: MinVotes {
                kernel_safety: ks_limit,
                tfg_protect,
                thermal: Some(thermal_ceil),
                cap: Some(BusMa(cap)),
                ..MinVotes::default()
            },
            adjust: 0,
            wants_write: true,
            force_write: entering,
            last_written: BusMa(0),
        });
        let hard_cap = ks_limit.map_or(cap, |ks| cap.min(ks.0)).max(0);
        let vooc_ma = if let ChargePhase::AdspVoocAssist(adsp) = &mut self.phase {
            let prev = adsp.pacer.committed_ma().unwrap_or(i64::MAX);
            let urgent_cut = ks_limit.is_some() || raw_dec.target.0 < prev;
            let raw_ma = if hard_cap < 500 {
                raw_dec.target.0.clamp(0, hard_cap)
            } else {
                raw_dec.target.0.clamp(500, hard_cap)
            };
            let pd = adsp.pacer.commit(PacerInput {
                raw_ma,
                hard_cap_ma: Some(hard_cap),
                in_cv_zone: false,
                urgent_cut,
                now_ms: now,
            });
            if !entering {
                for line in adsp
                    .safety_shadow
                    .observe(14, &obs.kernel_safety, BusMa(pd.committed_ma))
                {
                    Self::log(&mut ev, line);
                }
            }
            adsp.vooc_curr_ma = BusMa(pd.committed_ma);
            adsp.ceiling = eff_ceil;
            pd.committed_ma
        } else {
            0
        };
        if entering {
            Self::log(
                &mut ev,
                format!(
                    "ADSP_VOOC_ASSIST on temp={} tgt={} soc={} cap={} vooc_curr={}mA",
                    temp, eff_tgt, self.batt.ui_soc, cap, vooc_ma
                ),
            );
        }
        self.csv(&mut ev, &format!("adsp_assist ceil={}", eff_ceil.0));
        self.finish_tick(obs, ev, 1000, false)
    }

    fn step_overvolt(
        &mut self,
        obs: &TickObs,
        ev: Vec<TickEvent>,
        ibat_ibus: BusMa,
        kernel_safety: Option<BusMa>,
        tfg_protect: Option<BusMa>,
        is_hard_red: bool,
    ) -> TickOutput {
        let now = obs.now_ms;
        let eff_cap = self.effective_cap_ma();
        let (series, v_high, has_ufcs_pr, cool_mode) = (
            self.policy.cell_series,
            self.v_high_ok(),
            self.caps.has_ufcs_pr,
            self.session.cool_mode_active,
        );
        let level: u8 = if is_hard_red { 2 } else { 1 };
        let stale_fb = (self.cfg.gauge_rate as u64)
            .saturating_mul(3)
            .max(GAUGE_STALE_TIMEOUT_MS);
        let (allow_cut, count_episode, proto, ceiling, target, last_wr, r_bus) = {
            let a = self.active_mut().expect("active");
            let cur_seq = a.gauge.sample_seq;
            let escalated = level > a.overvolt_level;
            let allow = a
                .overvolt_gate
                .allow(cur_seq, now, 450, stale_fb, escalated);
            let cep = is_hard_red && allow && cur_seq != a.last_hard_red_ep_seq;
            if allow {
                a.overvolt_gate.mark(cur_seq, now);
                a.overvolt_level = level;
                if cep {
                    a.last_hard_red_ep_seq = cur_seq;
                }
            }
            (
                allow,
                cep,
                a.proto,
                a.ceiling,
                a.target,
                a.last_written,
                a.cv.dcir.r_bus_mohm(series, v_high, cool_mode),
            )
        };
        if !allow_cut {
            // Frozen repeat overvoltage frame inside fallback window: honor tighter hard bounds
            // without slashing repeatedly, inflating `ov_episodes`, or extending `calm_window`.
            let dec = MinArbiter::arbitrate(ArbiterReq {
                votes: MinVotes {
                    kernel_safety,
                    tfg_protect,
                    thermal: Some(BusMa(ceiling.0.max(0))),
                    overvolt_cut: Some(target),
                    cap: (eff_cap > 0).then_some(BusMa(eff_cap)),
                    ..MinVotes::default()
                },
                adjust: 0,
                wants_write: false,
                force_write: false,
                last_written: last_wr,
            });
            if let Some(a) = self.active_mut() {
                a.target = dec.target;
                a.last_win_voter = Some(dec.win_voter);
            }
            return self.finish_tick(obs, ev, 500, false);
        }
        let exceed_vmax = (self.batt.vbat_mv - self.eff.volt_max).max(1);
        let exceed_sp = (self.batt.vbat_mv - self.eff.setpoint).max(1);
        let pps_stall_floor = pps_floor_stall_min_target(
            proto,
            series,
            v_high,
            self.batt.discharging,
            CellMv(self.batt.vbat_mv),
            self.batt.wired_vbus_mv,
            ibat_ibus,
        );
        let cut_req = OvervoltCutReq {
            proto,
            discharging: self.batt.discharging,
            ibat_ibus,
            target,
            last_written: last_wr,
            r_bus_mohm: r_bus,
            exceed_sp_mv: exceed_sp,
            min_bus_ma: proto.min_regulated_bus_ma(has_ufcs_pr),
            pps_stall_floor,
        };
        let (kind, cut_target, csv_tag, log_prefix) = if is_hard_red {
            (
                CutKind::HardRed,
                MinArbiter::build_hard_red_cut(cut_req),
                "HARD_RED",
                format!(
                    "HARD_RED vbat={} red={} ibat={}",
                    self.batt.vbat_mv, self.eff.hard_red, self.batt.ibat_ma
                ),
            )
        } else {
            let (step_pct, cut_target) = MinArbiter::build_emerg_cut(cut_req, exceed_vmax);
            (
                CutKind::Emerg {
                    exceed_mv: exceed_vmax,
                    step_pct,
                },
                cut_target,
                "EMERG",
                format!("EMERG vbat={} vmax={}", self.batt.vbat_mv, self.eff.volt_max),
            )
        };
        self.commit_cut_decision(
            obs,
            ev,
            CutRequest {
                kind,
                cut_target,
                eff_cap,
                ceiling,
                tfg_protect,
                kernel_safety,
                count_episode,
                csv_tag,
                log_prefix,
            },
        )
    }
}
