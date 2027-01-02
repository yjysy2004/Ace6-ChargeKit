// SPDX-License-Identifier: GPL-2.0-only
// Continuous non-latching physics CC-CV voltage regulator core (`VoltageCvVoter`):
// - `GaugeTracker`: fuel-gauge freshness & single-tick IBUS delta tracker (sole freshness authority)
// - `DcirMonitor`: hardened continuous single-cell DCIR estimator (0A glitch filter, ±35mΩ clamp, bidirectional clear)
// - `HwTripDetector`: universal 11V open-circuit rail spike -> collapse detector
// - `VoltageCvVoter`: unified Ohm's-law CC-CV voter with quantization-aware deadband, predictive `v_pred`
//   braking, time-bounded post-cut/drop calm window (4.0–4.5s), and deadlock-free recovering soft cap.
//   Eliminates legacy `CV_ONLY`, `IR_DROP_HOLD`, `freeze_raise`, and permanent `SoftRatchet::locked`.

use crate::config::Config;
use crate::control::arbiter::{ArbiterReq, MinArbiter, MinVotes, VoteSource};
use crate::control::proto::{
    is_cp_vbus_in_11v_band, pps_floor_stall_min_target, FastProto, PpsFloorObs, PpsVbusFloorGuard,
    PPS_STOP_BRAKE_CELL_MA,
};
use crate::control::thresholds::{ibat_to_ibus_ma, EffThresholds, SampleGate};
use crate::units::{BusMa, CellMa, CellMv, CellSeries};

const INTEGRAL_CLAMP_MVS: i64 = 120;
/// Unchanged fuel-gauge timeout (ms) before flagging `stale` (widened to 3.5s so flat steady CV
/// does not falsely lock out control while genuinely hung gauges are still detected).
pub(crate) const GAUGE_STALE_TIMEOUT_MS: u64 = 3500;
/// Bounded steady-state stale probe cadence & consecutive limit (below `eff.warn` only) so flat
/// constant readings can break deadlock with 1-2 minimal fine steps without blindly driving a
/// truly hung fuel gauge into overvoltage.
const STALE_PROBE_INTERVAL_MS: u64 = 4000;
const STALE_PROBE_MAX_STEPS: u8 = 2;
pub(crate) const LOW_TEMP_HOLD_01C: i64 = 150;
pub(crate) const LOW_TEMP_RESUME_01C: i64 = 170;

const HIGH_R_MOHM_THRESH: i64 = 100;
pub(crate) const HIGH_R_CLEAR_MOHM: i64 = 80;
const HIGH_R_MIN_DI_MA: i64 = 500;
pub(crate) const HIGH_R_MIN_CELL_IBAT_MA: i64 = 200;
const HIGH_R_MIN_VBAT_MV: i64 = 4200;
const HIGH_R_MAX_DT_MS: u64 = 2500;
const HIGH_R_HIT_WINDOW_MS: u64 = 15_000;
const HIGH_R_CONSEC_HITS: u8 = 2;
pub(crate) const HIGH_R_COARSE_CAP_MA: i64 = 150;

const WIDE_R_MIN_ANCHOR_IBAT_MA: i64 = 300;
pub(crate) const WIDE_R_MIN_DI_MA: i64 = 1500;
const WIDE_R_MIN_SPAN_MS: u64 = 2000;
const WIDE_R_MAX_SPAN_MS: u64 = 15_000;
const WIDE_R_MIN_VBAT_MV: i64 = 4250;
pub(crate) const WIDE_R_MOHM_THRESH: i64 = 90;

/// Time-bounded calm windows replacing permanent `IR_DROP_HOLD` and `freeze_raise`.
pub(crate) const POST_DROP_CALM_MS: u64 = 4000;
pub(crate) const POST_CUT_CALM_MS: u64 = 4500;

/// Anti-shunt lead caps preventing load-shunt windup near warn/high-SOC.
const COARSE_NEAR_WARN_MARGIN_MV: i64 = 120;
const COARSE_HIGH_SOC_THRESH: i64 = 65;
const MAX_LEAD_1S_MA: i64 = 350;
const MAX_LEAD_2S_MA: i64 = 600;

/// 11V-bus direct-charge CP VBUS headroom guardrails.
const CP_VBUS_WARN_MV: i64 = 9780;
#[cfg(test)]
const CP_VBUS_SOFT_MAX_MV: i64 = 9850;
pub(super) const CP_VBUS_FAST_POLL_MARGIN_MV: i64 = 180;
const CP_VBUS_RECOVER_HYST_MV: i64 = 120;
pub(super) const CP_VBUS_CUT_MIN_INTERVAL_MS: u64 = 1000;
pub(super) const CP_VBUS_CUT_PCT: i64 = 4;

/// Universal hardware-trip collapse detector thresholds (11V open-circuit rail spike -> collapse).
const HW_TRIP_SPIKE_MIN_MV: i64 = 10_450;
const HW_TRIP_SPIKE_MAX_MV: i64 = 12_500;
const HW_TRIP_COLLAPSE_WINDOW_MS: u64 = 4500;
const HW_TRIP_MIN_PRE_IBUS_MA: i64 = 1500;
pub(super) const HW_TRIP_DERATE_PCT: i64 = 85;

#[cfg(test)]
pub(crate) const fn cp_vbus_headroom_bounds() -> (i64, i64) {
    (CP_VBUS_WARN_MV, CP_VBUS_SOFT_MAX_MV)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HwTripObs {
    pub(crate) vbus_mv: i64,
    pub(crate) vbat_mv: i64,
    pub(crate) ibat_ibus: BusMa,
    pub(crate) discharging: bool,
    pub(crate) v_high_ok: bool,
    pub(crate) saw_high_v: bool,
    pub(crate) now_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HwTripEvent {
    pub(crate) pre_ibus: BusMa,
    pub(crate) pre_vbus_mv: i64,
    pub(crate) spike_vbus_mv: i64,
}

/// Protocol-agnostic hardware CP/adapter trip collapse detector.
/// Captures the verified 11V open-circuit rail spike (`10.45..=12.50V`) followed within 4.5s
/// by VBUS collapse or current/voltage crash during active high-load charging.
#[derive(Clone, Debug, Default)]
pub(crate) struct HwTripDetector {
    last_good_vbus_mv: i64,
    last_good_vbat_mv: i64,
    last_good_ibus_ma: i64,
    last_good_ms: u64,
    spike_ms: u64,
    spike_vbus_mv: i64,
    pre_ibus_ma: i64,
    pre_vbus_mv: i64,
    pre_vbat_mv: i64,
}

impl HwTripDetector {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) const fn is_armed(&self) -> bool {
        self.spike_ms > 0
    }

    pub(crate) fn observe(&mut self, obs: HwTripObs) -> Option<HwTripEvent> {
        if self.spike_ms > 0 {
            let elapsed = obs.now_ms.saturating_sub(self.spike_ms);
            if elapsed > HW_TRIP_COLLAPSE_WINDOW_MS {
                self.spike_ms = 0;
            } else {
                let vbus_collapsed = obs.vbus_mv < 6500;
                let curr_crashed = obs.discharging
                    || obs.ibat_ibus.0 <= (self.pre_ibus_ma * 60 / 100)
                    || (self.pre_vbat_mv - obs.vbat_mv >= 120);
                if vbus_collapsed || curr_crashed {
                    let ev = HwTripEvent {
                        pre_ibus: BusMa(self.pre_ibus_ma),
                        pre_vbus_mv: self.pre_vbus_mv,
                        spike_vbus_mv: self.spike_vbus_mv,
                    };
                    self.spike_ms = 0;
                    return Some(ev);
                }
            }
        }

        if obs.saw_high_v
            && obs.vbus_mv >= HW_TRIP_SPIKE_MIN_MV
            && obs.vbus_mv <= HW_TRIP_SPIKE_MAX_MV
            && self.last_good_ms > 0
            && obs.now_ms.saturating_sub(self.last_good_ms) <= 3000
            && self.last_good_ibus_ma >= HW_TRIP_MIN_PRE_IBUS_MA
        {
            if self.spike_ms == 0 {
                self.spike_ms = obs.now_ms;
                self.spike_vbus_mv = obs.vbus_mv;
                self.pre_ibus_ma = self.last_good_ibus_ma;
                self.pre_vbus_mv = self.last_good_vbus_mv;
                self.pre_vbat_mv = self.last_good_vbat_mv;
            } else {
                self.spike_vbus_mv = self.spike_vbus_mv.max(obs.vbus_mv);
            }
            return None;
        }

        if obs.v_high_ok
            && !obs.discharging
            && obs.ibat_ibus.0 >= HW_TRIP_MIN_PRE_IBUS_MA
            && is_cp_vbus_in_11v_band(obs.vbus_mv)
        {
            self.last_good_vbus_mv = obs.vbus_mv;
            self.last_good_vbat_mv = obs.vbat_mv;
            self.last_good_ibus_ma = obs.ibat_ibus.0;
            self.last_good_ms = obs.now_ms;
        }
        None
    }
}

/// Fuel-gauge freshness, monotonic observation frame sequence (`sample_seq`), and single-tick IBUS delta tracker.
#[derive(Clone, Debug, Default)]
pub(crate) struct GaugeTracker {
    pub(crate) last_vbat: i64,
    pub(crate) last_ibat: i64,
    pub(crate) prev_ibat: i64,
    pub(crate) last_ibus: BusMa,
    pub(crate) change_ms: u64,
    pub(crate) sample_seq: u64,
    pub(crate) dv_mv: i64,
    pub(crate) di_ma: i64,
    pub(crate) di_ibus: i64,
    pub(crate) has_ibus_sample: bool,
    pub(crate) dt_ms: u64,
    pub(crate) fresh: bool,
    pub(crate) seen_fresh: bool,
    pub(crate) stale: bool,
    pub(crate) slow_mode: bool,
    pub(crate) rearm_ms: u64,
    pub(crate) engage_ms: u64,
}

impl GaugeTracker {
    pub(crate) fn reset(&mut self) {
        *self = Self {
            last_ibat: -1,
            prev_ibat: -1,
            dt_ms: 1000,
            ..Self::default()
        };
    }

    pub(crate) fn resync_baseline_sample(
        &mut self,
        vbat: CellMv,
        ibat: CellMa,
        series: CellSeries,
        v_high_ok: bool,
        now_t: u64,
    ) {
        self.last_vbat = vbat.0;
        self.last_ibat = ibat.0;
        self.prev_ibat = ibat.0;
        self.last_ibus = series.cell_to_bus(ibat, v_high_ok);
        self.has_ibus_sample = true;
        self.change_ms = now_t;
        self.sample_seq = self.sample_seq.wrapping_add(1).max(1);
        self.dv_mv = 0;
        self.di_ma = 0;
        self.di_ibus = 0;
        self.dt_ms = 1000;
        self.fresh = false;
        self.stale = false;
    }

    pub(crate) fn update_sample(
        &mut self,
        vbat: CellMv,
        ibat: CellMa,
        series: CellSeries,
        v_high_ok: bool,
        now_t: u64,
    ) {
        let cur_ibus = series.cell_to_bus(ibat, v_high_ok);
        if self.change_ms == 0 {
            self.resync_baseline_sample(vbat, ibat, series, v_high_ok, now_t);
            self.seen_fresh = false;
            self.slow_mode = false;
            return;
        }
        if vbat.0 != self.last_vbat || ibat.0 != self.last_ibat {
            let dt = now_t.saturating_sub(self.change_ms).clamp(100, 60_000);
            self.dv_mv = vbat.0 - self.last_vbat;
            self.di_ma = ibat.0 - self.last_ibat;
            self.di_ibus = cur_ibus.0 - self.last_ibus.0;
            self.dt_ms = dt;
            self.prev_ibat = self.last_ibat;
            self.last_vbat = vbat.0;
            self.last_ibat = ibat.0;
            self.last_ibus = cur_ibus;
            self.has_ibus_sample = true;
            self.change_ms = now_t;
            self.sample_seq = self.sample_seq.wrapping_add(1).max(1);
            self.fresh = true;
            self.seen_fresh = true;
            self.stale = false;
            if self.engage_ms == 0 || now_t.saturating_sub(self.engage_ms) >= 6000 {
                if dt >= 3500 {
                    self.slow_mode = true;
                } else if dt <= 2200 {
                    self.slow_mode = false;
                }
            }
        } else {
            self.fresh = false;
            self.stale = now_t.saturating_sub(self.change_ms) >= GAUGE_STALE_TIMEOUT_MS;
        }
    }

    pub(crate) const fn effective_di_ibus(&self, series: CellSeries, v_high_ok: bool) -> i64 {
        if self.has_ibus_sample {
            self.di_ibus
        } else {
            ibat_to_ibus_ma(self.di_ma, series.as_u8(), v_high_ok)
        }
    }
}

/// Hardened continuous single-cell DCIR estimator (short-impulse + monotonic wide-window ramp).
/// - Rejects transient 0A / `< 200 mA` drop glitches (eliminates PKG110 `753 -> 0 mA` false `HIGH_R_MODE`).
/// - Step-clamps outliers `±35 mΩ` before EWMA smoothing.
/// - Clears `high_r_mode` bidirectionally after 3 consecutive warm samples `<= 80 mΩ` (unless pinned).
#[derive(Clone, Debug, Default)]
pub(crate) struct DcirMonitor {
    pub(crate) high_r_mode: bool,
    pub(crate) pinned_conservative: bool,
    pub(crate) hits: u8,
    pub(crate) last_hit_ms: u64,
    pub(crate) last_r_mohm: i64,
    pub(crate) r_est_mohm: i64,
    low_r_clear_hits: u8,
    last_impulse_obs_ms: u64,
    wide_anchor: (i64, i64, u64),
    last_wide_obs_ms: u64,
}

impl DcirMonitor {
    pub(crate) fn reset_windows(&mut self) {
        self.last_hit_ms = 0;
        self.last_impulse_obs_ms = 0;
        self.wide_anchor = (0, 0, 0);
        self.last_wide_obs_ms = 0;
    }

    fn record_r_sample(&mut self, r_mohm: i64) {
        self.last_r_mohm = r_mohm;
        if (15..=350).contains(&r_mohm) {
            if self.r_est_mohm == 0 {
                self.r_est_mohm = r_mohm;
            } else {
                let clamped = r_mohm.clamp(self.r_est_mohm - 35, self.r_est_mohm + 35);
                self.r_est_mohm = (self.r_est_mohm * 3 + clamped) / 4;
            }
            if !self.pinned_conservative && self.high_r_mode {
                if self.r_est_mohm <= HIGH_R_CLEAR_MOHM && r_mohm <= HIGH_R_CLEAR_MOHM {
                    self.low_r_clear_hits = self.low_r_clear_hits.saturating_add(1);
                    if self.low_r_clear_hits >= 3 {
                        self.high_r_mode = false;
                        self.hits = 0;
                        self.low_r_clear_hits = 0;
                    }
                } else {
                    self.low_r_clear_hits = 0;
                }
            }
        }
    }

    pub(crate) const fn effective_r_mohm(&self, cool_mode: bool) -> i64 {
        let floor = if self.pinned_conservative || cool_mode || self.high_r_mode {
            95
        } else {
            45
        };
        if self.r_est_mohm > floor {
            self.r_est_mohm
        } else {
            floor
        }
    }

    /// Bus-referred effective resistance (`mV` single-cell change per `1000 mA` bus current).
    /// Accounts for 1S 2:1 CP doubling (`k_cp = 2` on 1S HV, `1` on 2S or 5V buck).
    pub(crate) const fn r_bus_mohm(&self, series: CellSeries, v_high_ok: bool, cool_mode: bool) -> i64 {
        let cp_mult = match (series, v_high_ok) {
            (CellSeries::S1, true) => 2,
            _ => 1,
        };
        self.effective_r_mohm(cool_mode) * cp_mult
    }

    pub(crate) fn observe(&mut self, g: &GaugeTracker, vbat: CellMv, v_high_ok: bool, discharging: bool) {
        if !g.fresh || discharging {
            return;
        }
        let cur_ib = g.last_ibat;
        let prev_ib = if g.prev_ibat >= 0 {
            g.prev_ibat
        } else {
            cur_ib - g.di_ma
        };
        let curr_endpoints_valid =
            cur_ib >= HIGH_R_MIN_CELL_IBAT_MA && prev_ib >= HIGH_R_MIN_CELL_IBAT_MA;

        if v_high_ok
            && curr_endpoints_valid
            && vbat.0 >= HIGH_R_MIN_VBAT_MV
            && g.change_ms != self.last_impulse_obs_ms
            && g.dt_ms <= HIGH_R_MAX_DT_MS
            && g.di_ma.abs() >= HIGH_R_MIN_DI_MA
            && g.dv_mv.signum() == g.di_ma.signum()
            && g.dv_mv != 0
        {
            self.last_impulse_obs_ms = g.change_ms;
            let r = (g.dv_mv.abs() * 1000) / g.di_ma.abs();
            self.record_r_sample(r);
            if r >= HIGH_R_MOHM_THRESH {
                let in_win = self.hits > 0
                    && self.last_hit_ms > 0
                    && g.change_ms.saturating_sub(self.last_hit_ms) <= HIGH_R_HIT_WINDOW_MS;
                self.hits = if in_win { self.hits.saturating_add(1) } else { 1 };
                self.last_hit_ms = g.change_ms;
                if self.hits >= HIGH_R_CONSEC_HITS {
                    self.high_r_mode = true;
                    self.low_r_clear_hits = 0;
                }
            } else if r < HIGH_R_CLEAR_MOHM {
                self.hits = 0;
                self.last_hit_ms = 0;
            }
        }

        if g.change_ms != self.last_wide_obs_ms {
            self.last_wide_obs_ms = g.change_ms;
            let (av, ai, at) = self.wide_anchor;
            if !v_high_ok || cur_ib < WIDE_R_MIN_ANCHOR_IBAT_MA {
                self.wide_anchor = (0, 0, 0);
            } else if at == 0
                || g.di_ma < 0
                || cur_ib < ai
                || g.change_ms.saturating_sub(at) > WIDE_R_MAX_SPAN_MS
            {
                self.wide_anchor = (vbat.0, cur_ib, g.change_ms);
            } else {
                let (di, dv, span) = (cur_ib - ai, vbat.0 - av, g.change_ms.saturating_sub(at));
                if di >= WIDE_R_MIN_DI_MA
                    && span >= WIDE_R_MIN_SPAN_MS
                    && vbat.0 >= WIDE_R_MIN_VBAT_MV
                    && dv > 0
                {
                    let r = (dv * 1000) / di;
                    self.record_r_sample(r);
                    if r >= WIDE_R_MOHM_THRESH {
                        self.high_r_mode = true;
                        self.low_r_clear_hits = 0;
                    }
                    self.wide_anchor = (vbat.0, cur_ib, g.change_ms);
                }
            }
        }
    }
}

/// Strongly typed per-tick observation for `VoltageCvVoter::observe_dynamics`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DynamicsObs<'a> {
    pub(crate) eff: &'a EffThresholds,
    pub(crate) gauge: &'a GaugeTracker,
    pub(crate) series: CellSeries,
    pub(crate) vbat: CellMv,
    pub(crate) v_high_ok: bool,
    pub(crate) discharging: bool,
    pub(crate) led_on: bool,
    pub(crate) now_ms: u64,
}

/// Strongly typed per-tick input for `VoltageCvVoter::step`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CvInput<'a> {
    pub(crate) cfg: &'a Config,
    pub(crate) eff: &'a EffThresholds,
    pub(crate) gauge: &'a GaugeTracker,
    pub(crate) proto: FastProto,
    pub(crate) has_ufcs_pr: bool,
    pub(crate) pacer_step_ma: i64,
    pub(crate) series: CellSeries,
    pub(crate) vbat: CellMv,
    pub(crate) vbus_mv: i64,
    /// DT-driven CP VBUS headroom warning threshold (mV); 0 defaults to `CP_VBUS_WARN_MV`.
    pub(crate) vbus_warn_mv: i64,
    pub(crate) ibat_ibus: BusMa,
    pub(crate) soc: i64,
    pub(crate) discharging: bool,
    pub(crate) v_high_ok: bool,
    pub(crate) led_on: bool,
    pub(crate) cap: BusMa,
    pub(crate) tfg_protect: Option<BusMa>,
    pub(crate) thermal_ceil: BusMa,
    pub(crate) kernel_safety: Option<BusMa>,
    pub(crate) now_ms: u64,
    pub(crate) dt_ms: i64,
    pub(crate) target: BusMa,
    pub(crate) last_written: BusMa,
    pub(crate) cool_mode: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CvOutput {
    pub(crate) adjust: i64,
    pub(crate) should_write: bool,
    pub(crate) force_write: bool,
    pub(crate) target_current: BusMa,
    pub(crate) win_voter: VoteSource,
    pub(crate) pps_floor_relief: bool,
}

/// Continuous non-latching physics CC-CV voter.
/// Never locks upward recovery by SOC (`CV_ONLY`), IR drop (`IR_DROP_HOLD`), `freeze_raise`,
/// or permanent `SoftRatchet::locked`; bounds transient calm windows to `4.0–4.5s` and recovers
/// `ov_soft_cap` smoothly whenever voltage sits below `setpoint - eff_dv_dead`.
#[derive(Clone, Debug, Default)]
pub(crate) struct VoltageCvVoter {
    pub(crate) integral_mvs: i64,
    pub(crate) last_error: i64,
    pub(crate) last_ms: u64,
    pub(crate) last_raise_ms: u64,
    pub(crate) down_gate: SampleGate,
    neg_int_seq: u64,
    stale_probe_seq: u64,
    stale_probe_steps: u8,
    last_stale_probe_ms: u64,
    pub(crate) post_cut_calm_until_ms: u64,
    /// Recovering soft ceiling armed by overvolt/CP/HW-trip cuts (never permanently locked).
    pub(crate) ov_soft_cap: Option<BusMa>,
    pub(crate) ov_episodes: u8,
    pub(crate) last_vbus_cut_ms: u64,
    pub(crate) dcir: DcirMonitor,
    pub(crate) hw_trip: HwTripDetector,
    pub(crate) pps_floor: PpsVbusFloorGuard,
}

impl VoltageCvVoter {
    pub(crate) fn reset_for_proto_switch(&mut self, now_t: u64) {
        *self = Self {
            last_ms: now_t,
            ..Self::default()
        };
    }

    pub(crate) fn reset_after_timer_reset(&mut self, eff: &EffThresholds, vbat: CellMv, now_t: u64) {
        self.integral_mvs = 0;
        self.last_error = eff.setpoint - vbat.0;
        self.last_ms = now_t;
        self.last_raise_ms = 0;
        self.down_gate.reset();
        self.neg_int_seq = 0;
        self.stale_probe_seq = 0;
        self.stale_probe_steps = 0;
        self.last_stale_probe_ms = 0;
        self.post_cut_calm_until_ms = 0;
        self.ov_soft_cap = None;
        self.last_vbus_cut_ms = 0;
        self.dcir.reset_windows();
        self.hw_trip.reset();
        self.pps_floor.clear();
    }

    pub(crate) const fn calm_active(&self, now_ms: u64) -> bool {
        self.post_cut_calm_until_ms > 0 && now_ms < self.post_cut_calm_until_ms
    }

    pub(crate) fn arm_calm_window(&mut self, now_ms: u64, duration_ms: u64) {
        let until = now_ms.saturating_add(duration_ms);
        if until > self.post_cut_calm_until_ms {
            self.post_cut_calm_until_ms = until;
        }
    }

    /// Record any overvoltage / FAILSAFE / HW-trip / CP-headroom cut:
    /// clears upward integral, arms bounded 4.5s calm window, and lowers recovering `ov_soft_cap`.
    pub(crate) fn record_protection_cut(&mut self, cut_target: BusMa, count_episode: bool, now_ms: u64) {
        self.integral_mvs = 0;
        self.pps_floor.clear();
        self.arm_calm_window(now_ms, POST_CUT_CALM_MS);
        self.ov_soft_cap = Some(
            self.ov_soft_cap
                .map_or(cut_target, |prev| BusMa(prev.0.min(cut_target.0))),
        );
        if count_episode {
            self.ov_episodes = self.ov_episodes.saturating_add(1);
        }
    }

    /// Quantization-aware upward deadband (mV) preventing discrete step limit cycles.
    pub(crate) const fn eff_upward_deadband_mv(&self, step_ma: i64, r_bus_mohm: i64) -> i64 {
        let step_dv = (step_ma * r_bus_mohm) / 1000;
        let capped = if step_dv > 35 { 35 } else { step_dv };
        let raw = capped + 6;
        if raw < 8 { 8 } else { raw }
    }

    /// Observe gauge/DCIR dynamics once per tick before `step()`.
    pub(crate) fn observe_dynamics(&mut self, obs: DynamicsObs<'_>) {
        if self.post_cut_calm_until_ms > 0 && obs.now_ms >= self.post_cut_calm_until_ms {
            self.post_cut_calm_until_ms = 0;
        }
        let di_ibus = obs.gauge.effective_di_ibus(obs.series, obs.v_high_ok);
        if obs.vbat.0 < obs.eff.warn
            && (!obs.v_high_ok
                || (!obs.led_on
                    && obs.gauge.fresh
                    && obs.gauge.dv_mv <= -60
                    && di_ibus <= -400))
        {
            self.arm_calm_window(obs.now_ms, POST_DROP_CALM_MS);
        }
        self.dcir
            .observe(obs.gauge, obs.vbat, obs.v_high_ok, obs.discharging);
    }

    fn step_ov_soft_cap_recovery(
        &mut self,
        inp: &CvInput<'_>,
        v_pred: i64,
        eff_dv_dead: i64,
        r_bus: i64,
        vbus_recover_blocked: bool,
    ) {
        let Some(cur_sc) = self.ov_soft_cap else {
            return;
        };
        if self.calm_active(inp.now_ms)
            || vbus_recover_blocked
            || !inp.v_high_ok
            || inp.discharging
            || !inp.gauge.fresh
            || v_pred > inp.eff.setpoint - eff_dv_dead
        {
            return;
        }
        let fine_step = inp.proto.fine_step_ma();
        let dv_room = (inp.eff.setpoint - eff_dv_dead - v_pred).max(1);
        let lift = if v_pred < inp.eff.warn {
            (inp.cap.0 * 6 / 100).clamp(150, 450)
        } else {
            ((dv_room * 1000) / r_bus).clamp(fine_step, 250)
        };
        let next = cur_sc.0.saturating_add(lift);
        if inp.cap.0 <= 0 || next >= inp.cap.0 {
            self.ov_soft_cap = None;
        } else {
            self.ov_soft_cap = Some(BusMa(next));
        }
    }

    fn compute_voltage_cv_vote(&mut self, inp: &CvInput<'_>) -> (BusMa, i64, bool, bool, bool) {
        let dt_ms = inp.dt_ms.max(1);
        let now = inp.now_ms;
        let (vbat, target, eff, g) = (inp.vbat.0, inp.target.0, inp.eff, inp.gauge);
        let r_bus = self.dcir.r_bus_mohm(inp.series, inp.v_high_ok, inp.cool_mode);
        let fine_step = inp.proto.fine_step_ma();
        let min_reg = inp.proto.min_regulated_bus_ma(inp.has_ufcs_pr);
        let step_ma = if inp.pacer_step_ma > 0 {
            inp.pacer_step_ma
        } else {
            fine_step
        };
        let eff_dv_dead = self.eff_upward_deadband_mv(step_ma, r_bus);
        let v_pred = vbat
            + if g.fresh && g.dv_mv > 0 {
                (g.dv_mv * 7 / 10).min(80)
            } else {
                0
            };
        let surge_brake = g.fresh
            && ((g.dv_mv >= 12 && vbat + g.dv_mv >= eff.setpoint)
                || (vbat >= eff.warn - 60 && g.dv_mv >= 20 && vbat + g.dv_mv >= eff.warn));

        let vbus_warn = if inp.vbus_warn_mv > 0 {
            inp.vbus_warn_mv
        } else {
            CP_VBUS_WARN_MV
        };
        let vbus_in_band = inp.v_high_ok
            && !inp.discharging
            && inp.ibat_ibus.0 >= 500
            && is_cp_vbus_in_11v_band(inp.vbus_mv);
        let vbus_hold_raise =
            self.hw_trip.is_armed() || (vbus_in_band && inp.vbus_mv >= vbus_warn);
        let vbus_near_warn =
            vbus_in_band && inp.vbus_mv >= vbus_warn - CP_VBUS_FAST_POLL_MARGIN_MV;
        let vbus_recover_blocked = self.hw_trip.is_armed()
            || (vbus_in_band && inp.vbus_mv >= vbus_warn - CP_VBUS_RECOVER_HYST_MV);

        // Smooth deadlock-free recovery of post-cut soft ceiling
        self.step_ov_soft_cap_recovery(inp, v_pred, eff_dv_dead, r_bus, vbus_recover_blocked);

        // Reset bounded stale-probe budget whenever a genuinely new gauge frame arrives.
        if g.sample_seq != self.stale_probe_seq {
            self.stale_probe_seq = g.sample_seq;
            self.stale_probe_steps = 0;
            self.last_stale_probe_ms = 0;
        }

        // Bounded anti-windup error integral (mV*s)
        let error = eff.setpoint - vbat;
        self.last_error = error;
        let calm = self.calm_active(now);
        if error > eff_dv_dead
            && !calm
            && !vbus_hold_raise
            && inp.v_high_ok
            && !inp.discharging
            && !g.stale
            && (inp.cap.0 <= 0 || target < inp.cap.0)
        {
            self.integral_mvs += (error - eff_dv_dead) * dt_ms / 1000;
        } else if error < 0 {
            if self.integral_mvs > 0 {
                self.integral_mvs /= 4;
            }
            // Never repeatedly decrement negative integral on frozen repeat ticks (would bypass
            // `jitter_only` at `setpoint + 1mV` after 4s of 200ms ticks).
            if g.fresh || g.sample_seq != self.neg_int_seq {
                self.neg_int_seq = g.sample_seq;
                self.integral_mvs += (error * dt_ms / 1000).min(-1);
            }
        } else {
            self.integral_mvs = self.integral_mvs * 3 / 4;
        }
        self.integral_mvs = self.integral_mvs.clamp(-INTEGRAL_CLAMP_MVS, INTEGRAL_CLAMP_MVS);

        // ---- 1. Physics downward regulation (over-setpoint OR predictive stop-zone brake) ----
        let predictive_over = vbat >= eff.stop
            && g.fresh
            && g.dv_mv >= 8
            && vbat + g.dv_mv > eff.setpoint;
        if vbat > eff.setpoint || predictive_over {
            self.pps_floor.clear();
            let over_mv = if vbat > eff.setpoint {
                vbat - eff.setpoint
            } else {
                (vbat + g.dv_mv) - eff.setpoint
            };
            // Unified sample_seq pacing: cuts immediately on fresh frames (>=200ms), suppresses
            // frozen-frame repeat cuts until bounded safety fallback (>= max(3*gauge_rate, 3500ms)).
            let stale_down_ms =
                (inp.cfg.gauge_rate as u64).saturating_mul(3).max(GAUGE_STALE_TIMEOUT_MS);
            let down_pace_ok = self.down_gate.allow(g.sample_seq, now, 200, stale_down_ms, false);
            let jitter_only = vbat == eff.setpoint + 1 && !g.fresh && self.integral_mvs > -20;
            if down_pace_ok && !jitter_only {
                let base = if !inp.discharging && inp.ibat_ibus.0 > 0 && over_mv >= 2 {
                    target.min(inp.ibat_ibus.0)
                } else {
                    target
                }
                .max(min_reg);
                let mut di = ((over_mv + (-self.integral_mvs / 8).max(0)) * 1000) / r_bus;
                let max_dn = (base * 5 / 100).max(fine_step);
                di = di.clamp(fine_step, max_dn);
                let mut next = base.saturating_sub(di).max(min_reg);

                // Predictive PPS stop-zone brake keeps single-tick fast rise safely below setpoint
                if predictive_over && inp.proto == FastProto::Pps && !inp.discharging && inp.ibat_ibus.0 >= 300 {
                    let brake_bus = inp
                        .series
                        .cell_to_bus(CellMa(PPS_STOP_BRAKE_CELL_MA), inp.v_high_ok)
                        .0;
                    next = next.min((inp.ibat_ibus.0 - brake_bus).max(500));
                }

                // PPS VBUS-floor stall anti-windup (Issue #17 PKR110): never wind down to 200/300mA
                // while PPS VBUS is pinned on `2*vbat (+100mV)`.
                if let Some(stall_floor) = pps_floor_stall_min_target(
                    inp.proto,
                    inp.series,
                    inp.v_high_ok,
                    inp.discharging,
                    inp.vbat,
                    inp.vbus_mv,
                    inp.ibat_ibus,
                ) {
                    next = next.max(stall_floor);
                }

                if next < target {
                    self.down_gate.mark(g.sample_seq, now);
                    return (BusMa(next), -1, true, false, false);
                }
            }
            return (BusMa(target.max(0)), 0, inp.last_written.0 < 0, inp.last_written.0 < 0, false);
        }

        // ---- 2. Unified anti-shunt PPS excess virtual-target trim (replaces legacy PpsEnv) ----
        // - Zone 1 (< warn - 60): never trims screen-on gaming shunts (climbs freely to 55W cap).
        // - Zone 2 [warn - 60, warn): screen-on freezes without slashing unless a sudden load-dump
        //   surge (`dv >= +25mV`) projects straight into `eff.warn`; screen-off trims near `warn-30`.
        // - Zone 3 (>= warn): trims excess virtual lead regardless of `led_on` so GPU load-exit
        //   never surges into `FAILSAFE`.
        if inp.proto == FastProto::Pps
            && inp.v_high_ok
            && !inp.discharging
            && inp.ibat_ibus.0 >= 300
        {
            let trim_lead = if vbat >= eff.stop {
                Some(150)
            } else if vbat >= eff.warn {
                Some(250)
            } else if (!inp.led_on
                && (vbat >= eff.warn - 30
                    || (g.fresh
                        && (g.dv_mv >= 20 || (g.dv_mv >= 12 && vbat + g.dv_mv >= eff.warn)))))
                || (vbat >= eff.warn - 60
                    && inp.led_on
                    && g.fresh
                    && g.dv_mv >= 25
                    && vbat + g.dv_mv >= eff.warn)
            {
                Some(500)
            } else {
                None
            };
            if let Some(lead) = trim_lead {
                let bound = (inp.ibat_ibus.0 + lead).max(500);
                if target > bound + 100 || (vbat >= eff.warn && target > bound) {
                    self.pps_floor.clear();
                    return (BusMa(bound), 0, true, false, false);
                }
            }
        }

        // ---- 3. PPS VBUS-floor stall deadband realignment (Issue #17 dual-branch guard) ----
        // Checked before normal upward steps so a pinned 2*vbat (+100mV) floor jumps directly into
        // the kernel deadband (`ibat - 100mA`) at 1.5s, beating OEM's 6th-tick (3.0s) IBAT_OVER exit.
        if let Some(relief) = self.pps_floor.evaluate(
            PpsFloorObs {
                proto: inp.proto,
                series: inp.series,
                vbat: inp.vbat,
                vbus_mv: inp.vbus_mv,
                ibat_ibus: inp.ibat_ibus,
                target: inp.target,
                discharging: inp.discharging,
                v_high_ok: inp.v_high_ok,
                eff_setpoint: eff.setpoint,
                gauge_fresh: g.fresh,
                gauge_seen_fresh: g.seen_fresh,
                gauge_stale: g.stale,
                gauge_dv_mv: g.dv_mv,
            },
            dt_ms,
            vbus_hold_raise,
            self.ov_soft_cap,
        ) {
            return (relief, 0, true, false, true);
        }

        // ---- 4. Continuous physics upward regulation (CC -> Approach -> CV, ZERO CV_ONLY lock!) ----
        let trickle_ma = if inp.proto == FastProto::Ufcs && inp.has_ufcs_pr {
            550
        } else {
            350
        };
        let in_final_trickle = inp.soc >= 98
            && !inp.discharging
            && inp.ibat_ibus.0 <= trickle_ma
            && vbat >= eff.setpoint - 15;

        let max_lead_ma = if inp.proto == FastProto::Pps {
            if g.slow_mode && vbat >= eff.warn {
                100
            } else if vbat >= eff.stop {
                150
            } else if vbat >= eff.warn {
                250
            } else if vbat >= eff.setpoint - 220 || inp.soc >= 75 || inp.cool_mode || self.dcir.high_r_mode {
                500
            } else {
                800
            }
        } else if inp.series == CellSeries::S1 && inp.v_high_ok {
            MAX_LEAD_1S_MA
        } else {
            MAX_LEAD_2S_MA
        };
        let screen_on_open_cc = inp.led_on
            && vbat < eff.warn - 60
            && inp.soc < 80
            && !self.dcir.high_r_mode
            && !inp.cool_mode;
        let low_curr_undervolt_exempt =
            inp.proto != FastProto::Pps && target <= 1200 && v_pred <= eff.setpoint - 30;
        let apply_lead_cap = !screen_on_open_cc
            && !low_curr_undervolt_exempt
            && (inp.proto == FastProto::Pps
                || vbat >= eff.warn - COARSE_NEAR_WARN_MARGIN_MV
                || inp.soc >= COARSE_HIGH_SOC_THRESH);
        let lead_headroom = if apply_lead_cap && !inp.discharging && inp.ibat_ibus.0 > 0 {
            Some((inp.ibat_ibus.0 + max_lead_ma - target).max(0))
        } else {
            None
        };

        // Bounded steady-state stale probe: if flat constant readings below `eff.warn` tripped
        // `g.stale`, allow at most `STALE_PROBE_MAX_STEPS` (2) single fine-step nudges spaced
        // >= 4s apart. A live gauge responds immediately and resets the counter; a truly hung
        // fuel gauge stops climbing after 2 minimal probes and never drives into overvoltage.
        let stale_probe_ok = g.stale
            && vbat < eff.warn
            && self.stale_probe_steps < STALE_PROBE_MAX_STEPS
            && now.saturating_sub(g.change_ms) >= STALE_PROBE_INTERVAL_MS
            && (self.last_stale_probe_ms == 0
                || now.saturating_sub(self.last_stale_probe_ms) >= STALE_PROBE_INTERVAL_MS);

        let can_raise = inp.v_high_ok
            && !inp.discharging
            && g.seen_fresh
            && (!g.stale || stale_probe_ok)
            && !vbus_hold_raise
            && !calm
            && !surge_brake
            && !in_final_trickle
            && v_pred < eff.setpoint - eff_dv_dead
            && lead_headroom != Some(0);

        if can_raise {
            let step_plan = if g.stale {
                Some((fine_step, true))
            } else {
                let dv_room = (eff.setpoint - eff_dv_dead) - v_pred;
                let deep_cc = inp.cfg.ramp_coarse_ma > 0
                    && v_pred < eff.warn - 80
                    && (inp.soc < 75 || (inp.led_on && inp.soc < 80))
                    && !self.dcir.high_r_mode
                    && !inp.cool_mode
                    && !g.slow_mode
                    && self.ov_soft_cap.is_none();

                let (fresh_ok, min_interval_ms, dv_budget, max_step) = if deep_cc {
                    let cc_max = if inp.proto == FastProto::Pps {
                        (inp.cfg.ramp_coarse_ma * 2).min(1000).max(fine_step)
                    } else {
                        inp.cfg.ramp_coarse_ma.max(fine_step)
                    };
                    let iv = if inp.proto == FastProto::Pps { 1000 } else { 0 };
                    (true, iv, (dv_room * 55 / 100).clamp(15, 75), cc_max)
                } else if v_pred >= eff.stop || inp.soc >= 85 {
                    let cap_s = if v_pred >= eff.stop || inp.soc >= 90 {
                        100.max(fine_step)
                    } else {
                        150.max(fine_step)
                    };
                    (g.fresh, 1500, (dv_room * 25 / 100).clamp(4, 12), cap_s)
                } else if v_pred >= eff.warn
                    || self.dcir.high_r_mode
                    || inp.cool_mode
                    || vbus_near_warn
                    || g.slow_mode
                {
                    let cap_s = if self.dcir.high_r_mode
                        || inp.cool_mode
                        || vbus_near_warn
                        || g.slow_mode
                    {
                        HIGH_R_COARSE_CAP_MA
                    } else {
                        250
                    };
                    (g.fresh, 1000, (dv_room * 30 / 100).clamp(6, 20), cap_s)
                } else {
                    (g.fresh, 500, (dv_room * 40 / 100).clamp(10, 35), 300)
                };

                let interval_ok = self.last_raise_ms == 0
                    || now.saturating_sub(self.last_raise_ms) >= min_interval_ms;

                if fresh_ok && interval_ok {
                    Some((
                        ((dv_budget * 1000) / r_bus).clamp(fine_step, max_step.max(fine_step)),
                        false,
                    ))
                } else {
                    None
                }
            };

            if let Some((mut step, is_stale_probe)) = step_plan {
                if let Some(lh) = lead_headroom {
                    step = step.min(lh);
                }
                if step >= fine_step || (step > 0 && target < min_reg) {
                    let mut next = target.saturating_add(step).max(min_reg);
                    if let Some(sc) = self.ov_soft_cap {
                        next = next.min(sc.0.max(target));
                    }
                    if next > target {
                        self.last_raise_ms = now;
                        if is_stale_probe {
                            self.last_stale_probe_ms = now;
                            self.stale_probe_steps = self.stale_probe_steps.saturating_add(1);
                        }
                        if !self.pps_floor.armed || inp.ibat_ibus.0 - next <= 100 {
                            self.pps_floor.clear();
                        }
                        return (BusMa(next), 1, true, false, false);
                    }
                }
            }
        }

        // ---- 5. Initial write or floor recovery if below minimum regulated bus current ----
        if target < min_reg && vbat < eff.setpoint && !inp.discharging {
            return (BusMa(min_reg), 0, true, inp.last_written.0 < 0, false);
        }
        if inp.last_written.0 < 0 {
            return (BusMa(target.max(0)), 0, true, true, false);
        }
        (BusMa(target.max(0)), 0, false, false, false)
    }

    pub(crate) fn step(&mut self, inp: &CvInput<'_>) -> CvOutput {
        let (cv_target, adjust, wants_write, force_write, raw_floor_relief) =
            self.compute_voltage_cv_vote(inp);
        let dec = MinArbiter::arbitrate(ArbiterReq {
            votes: MinVotes {
                kernel_safety: inp.kernel_safety,
                failsafe: None,
                cp_headroom: None,
                tfg_protect: inp.tfg_protect,
                thermal: Some(inp.thermal_ceil),
                overvolt_cut: None,
                voltage_cv: Some(cv_target),
                cap: Some(inp.cap),
            },
            adjust,
            wants_write,
            force_write,
            last_written: inp.last_written,
        });
        CvOutput {
            adjust: dec.adjust,
            should_write: dec.should_write,
            force_write: dec.force_write,
            target_current: dec.target,
            win_voter: dec.win_voter,
            pps_floor_relief: raw_floor_relief && dec.target.0 > inp.target.0,
        }
    }
}
