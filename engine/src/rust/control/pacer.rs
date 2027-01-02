// SPDX-License-Identifier: GPL-2.0-only
// OEM-disassembly-aligned protocol quantization and actuation pacer (pure zero-I/O).
//
// Verified against 15-model OPlus `oplus_chg_v2.ko` / `ufcs_class.ko` disassembly:
// - UFCS PR=0 (`UFCS_CURR`): takes raw mA directly (no `curr_table` quantization); `+50 mA` step, `200 ms` cadence.
// - UFCS PR=1 (`UFCS_CURR`): `ufcs_pr_set_pdo` clamps floor `>= 500 mA`; wire `ufcs_class.ko` uses `10 mA` unit, `200 ms` cadence.
// - Third-party PPS (`PPS_CURR`): `oplus_pps_curr_vote_callback` passes raw `1 mA` directly (with `50 mA` PD APDO
//   wire / `25 mA` fine CV step); `500 ms` upward dwell aligns to `oplus_pps_monitor_work`, while downward/urgent cuts bypass dwell immediately.
// - Non-ADSP AP-SVOOC (`svooc_ibus_ma`): `100 mA` bus steps (`ASK_CURRENT_LEVEL`), `500 ms` cadence, with cap-bounded
//   boundary cliff hysteresis (prevents `598 -> 500 mA` truncation cliffs without ever exceeding thermal/safety caps).
// - ADSP/SOCCP SVOOC (`VOOC_CURR`): `oplus_vooc_curr_vote_callback` performs CEILING (round-UP, `w19 < entry + 1`) lookup
//   and skips `7300` (`7001..7500 -> 7500`). Snap DOWN to exact DT-selected table entries (`type=2` or `type=3`) to guarantee
//   zero upward overshoot, paced at `2000 ms` initial / `6000 ms` steady AP slot (`VoocMonitorThread` timer[0] = `6000 ms`),
//   with immediate bypass on any downward safety/thermal/T_FG cut.

use crate::control::proto::FastProto;
use crate::units::CellSeries;

/// Binary-verified `svooc_2_0_curr_table` (`oplus,vooc_curr_table_type = <2>`, 2S ADSP/SOCCP).
/// Disassembly of `PLK110 0x18b230..0x18b338` and `PJD110 0x44c44..0x44d4c` confirms `7300` is absent
/// (`7001..7500` rounds UP to `7500`).
pub(crate) const VOOC_TYPE2_CURR_TABLE: &[i64] = &[
    1500, 2000, 2500, 3000, 3500, 4000, 4500, 5000, 5500, 6000, 6300, 6500, 7000, 7500, 8000,
    8500, 9000, 9500, 10000, 10500, 11000, 11500, 12000, 12500,
];

/// Binary-verified `cp_curr_table / 2` (`oplus,vooc_curr_table_type = <3>`, 1S).
/// Disassembly of `PLK110 0x18b0d8..0x18b1dc`.
pub(crate) const VOOC_TYPE3_CURR_TABLE: &[i64] = &[
    1000, 1200, 1500, 1700, 2000, 2200, 2500, 2700, 3000, 3200, 3500, 3700, 4000, 4500, 5000,
    5500, 6000, 6300, 6500, 7000, 7500, 8000, 8500, 9000, 9500, 10000,
];

/// Non-ADSP SVOOC 100 mA truncation cliff hysteresis margin (mA) and time-bounded hold window (ms).
/// Using wall-clock duration (`1200 ms`) instead of raw `commit()` tick count rides through a full
/// `1000 ms` frozen gauge frame at `500 ms` polling without coupling `ActuatorPacer` to `GaugeTracker`.
const SVOOC_CLIFF_MARGIN_MA: i64 = 25;
const SVOOC_CLIFF_MAX_HOLD_MS: u64 = 1200;

/// Select the binary-verified `VOOC_CURR` threshold table from runtime DT `oplus,vooc_curr_table_type`
/// with topology fallback (`1S -> type 3`, `2S -> type 2`). Zero model-name hardcoding.
const fn vooc_curr_table_for(table_type: Option<u32>, series: CellSeries) -> &'static [i64] {
    match table_type {
        Some(2) => VOOC_TYPE2_CURR_TABLE,
        Some(3) => VOOC_TYPE3_CURR_TABLE,
        _ => match series {
            CellSeries::S1 => VOOC_TYPE3_CURR_TABLE,
            CellSeries::S2 => VOOC_TYPE2_CURR_TABLE,
        },
    }
}

/// Ceiling-safe floor quantization for ADSP/SOCCP `VOOC_CURR`:
/// snaps DOWN to the largest exact table entry `<= min(desired_ma, cap_ma)` so kernel
/// `oplus_vooc_curr_vote_callback` (`w19 < entry + 1`) NEVER rounds UP above the intended limit.
/// `cap_ma = None` means unbounded; `cap_ma = Some(0)` means hard-stop `0 mA`.
pub(crate) fn quantize_vooc_curr_ceiling_safe(
    desired_ma: i64,
    cap_ma: Option<i64>,
    table_type: Option<u32>,
    series: CellSeries,
) -> i64 {
    let cap_opt = cap_ma.map(|c| c.max(0));
    let mut target = desired_ma.max(0);
    if let Some(cap) = cap_opt {
        target = target.min(cap);
    }
    if target == 0 {
        return 0;
    }
    let table = vooc_curr_table_for(table_type, series);
    let mut best = 0i64;
    for &entry in table {
        if entry <= target {
            best = entry;
        } else {
            break;
        }
    }
    if best > 0 {
        best
    } else if let Some(cap) = cap_opt {
        table[0].min(cap)
    } else {
        table[0]
    }
}

/// Runtime-probed actuator quantization & pacing profile (zero model-name branching).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActuatorProfile {
    /// UFCS PR=0 (`UFCS_CURR` raw mA, 50 mA step, 200 ms upward cadence).
    UfcsLegacy,
    /// UFCS PR=1 (`ufcs_pr_set_pdo` >= 500 mA floor, 10 mA wire unit, 200 ms upward cadence).
    UfcsPr,
    /// Third-party PPS (`PPS_CURR` accepts raw 1 mA directly per `oplus_pps_curr_vote_callback`,
    /// with 50 mA PD APDO wire granularity; `500 ms` upward dwell aligns to `oplus_pps_monitor_work`).
    ThirdPps,
    /// Non-ADSP AP-SVOOC (`svooc_ibus_ma` 100 mA bus step, 500 ms cadence + cliff hysteresis).
    NonAdspSvooc,
    /// Qualcomm ADSP/SOCCP SVOOC (`VOOC_CURR` exact-table ceiling-safe floor, 2s first / 6s steady AP slot).
    CoprocSvooc {
        table_type: Option<u32>,
        series: CellSeries,
    },
}

impl ActuatorProfile {
    pub(crate) const fn for_active(proto: FastProto, has_ufcs_pr: bool) -> Self {
        match proto {
            FastProto::Ufcs if has_ufcs_pr => Self::UfcsPr,
            FastProto::Ufcs => Self::UfcsLegacy,
            FastProto::Pps => Self::ThirdPps,
            FastProto::Svooc => Self::NonAdspSvooc,
        }
    }

    pub(crate) const fn for_coproc_svooc(table_type: Option<u32>, series: CellSeries) -> Self {
        Self::CoprocSvooc { table_type, series }
    }

    /// Fine quantum step size (mA) at typical CV operating points (used for quantization-aware deadband).
    pub(crate) const fn step_ma(self) -> i64 {
        match self {
            Self::UfcsLegacy | Self::ThirdPps => 50,
            Self::UfcsPr => 10,
            Self::NonAdspSvooc => 100,
            Self::CoprocSvooc { .. } => 500,
        }
    }

    /// Minimum upward write dwell (ms) between consecutive upward target changes.
    /// Downward cuts, safety limits, and initial writes bypass this dwell immediately.
    pub(crate) const fn upward_dwell_ms(self, writes_done: u32) -> u64 {
        match self {
            Self::UfcsLegacy | Self::UfcsPr => 200,
            Self::ThirdPps => 500,
            Self::NonAdspSvooc => 500,
            Self::CoprocSvooc { .. } => {
                if writes_done <= 1 {
                    2000
                } else {
                    6000
                }
            }
        }
    }

    /// Quantize a raw bus-current request into a hardware-exact command `<= hard_cap_ma`.
    /// `hard_cap_ma = None` means unbounded; `Some(0)` strictly enforces hard-stop `0 mA`.
    pub(crate) fn quantize(self, raw_ma: i64, in_cv_zone: bool, hard_cap_ma: Option<i64>) -> i64 {
        let cap_opt = hard_cap_ma.map(|c| c.max(0));
        let mut ma = raw_ma.max(0);
        if let Some(cap) = cap_opt {
            if ma > cap {
                ma = cap;
            }
        }
        if ma == 0 {
            return 0;
        }
        match self {
            Self::ThirdPps => ma,
            Self::UfcsLegacy | Self::NonAdspSvooc => {
                let step = self.step_ma();
                let mut min_u = if in_cv_zone { 300 } else { 500 };
                if let Some(cap) = cap_opt {
                    if min_u > cap {
                        min_u = (cap / step) * step;
                    }
                }
                let q = (ma / step) * step;
                q.max(min_u)
            }
            Self::UfcsPr => {
                // `ufcs_pr_set_pdo` hard-clamps >= 500 mA; wire `ufcs_class.ko` uses 10 mA step.
                // Respect hard_cap_ma < 500 only when safety/cap explicitly forces lower.
                let step = self.step_ma();
                let mut min_u = 500;
                if let Some(cap) = cap_opt {
                    if min_u > cap {
                        min_u = (cap / step) * step;
                    }
                }
                let q = (ma / step) * step;
                q.max(min_u)
            }
            Self::CoprocSvooc { table_type, series } => {
                quantize_vooc_curr_ceiling_safe(ma, cap_opt, table_type, series)
            }
        }
    }
}

/// Typed per-tick input for `ActuatorPacer::commit`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PacerInput {
    pub(crate) raw_ma: i64,
    /// Hard safety/thermal/protocol ceiling (`None` = unbounded, `Some(0)` = hard-stop `0 mA`).
    /// Boundary hysteresis NEVER exceeds this.
    pub(crate) hard_cap_ma: Option<i64>,
    pub(crate) in_cv_zone: bool,
    /// True on emergency/overvolt/CP/safety cuts or forced writes: bypasses both cliff hysteresis and dwell.
    pub(crate) urgent_cut: bool,
    pub(crate) now_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PacerDecision {
    pub(crate) committed_ma: i64,
    pub(crate) changed: bool,
    /// True when a quantized upward step (`q > prev`) was held solely by the protocol upward dwell
    /// window; callers should keep internal `target` aligned to `committed_ma` so steps cannot
    /// wind up across held ticks and burst when the dwell expires.
    pub(crate) dwell_held: bool,
}

/// Pure stateful per-session actuator quantizer & write pacer (owned by `ActiveSession` / `AdspAssistSession`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActuatorPacer {
    profile: ActuatorProfile,
    committed_ma: Option<i64>,
    last_write_ms: Option<u64>,
    writes_done: u32,
    cliff_hold_since_ms: Option<u64>,
}

impl ActuatorPacer {
    pub(crate) const fn new(profile: ActuatorProfile) -> Self {
        Self {
            profile,
            committed_ma: None,
            last_write_ms: None,
            writes_done: 0,
            cliff_hold_since_ms: None,
        }
    }

    pub(crate) const fn committed_ma(&self) -> Option<i64> {
        self.committed_ma
    }

    pub(crate) const fn profile(&self) -> ActuatorProfile {
        self.profile
    }

    /// Clear pacing dwell & cliff state (e.g. immediately after `TIMER_RESET`) so next target writes at once.
    pub(crate) fn reset_timing(&mut self) {
        self.last_write_ms = None;
        self.cliff_hold_since_ms = None;
    }

    /// Quantize and pace `inp.raw_ma`, updating internal committed command state.
    pub(crate) fn commit(&mut self, inp: PacerInput) -> PacerDecision {
        let mut q = self
            .profile
            .quantize(inp.raw_ma, inp.in_cv_zone, inp.hard_cap_ma);

        // 1. Cap-bounded boundary cliff hysteresis for Non-ADSP 100 mA SVOOC (`598 -> 500 mA` fix).
        //    Time-bounded (`1200 ms`) so 500 ms polling on a 1000 ms frozen frame cannot exhaust hold early.
        //    Never fires on urgent cuts and never allows committed_ma > hard_cap_ma.
        if matches!(self.profile, ActuatorProfile::NonAdspSvooc) {
            if let Some(prev) = self.committed_ma {
                let cap_ok = !inp.hard_cap_ma.is_some_and(|cap| prev > cap.max(0));
                let near_cliff = !inp.urgent_cut
                    && prev > 0
                    && q < prev
                    && inp.raw_ma < prev
                    && (prev - inp.raw_ma) <= SVOOC_CLIFF_MARGIN_MA
                    && cap_ok;
                if near_cliff {
                    let since = *self.cliff_hold_since_ms.get_or_insert(inp.now_ms);
                    if inp.now_ms.saturating_sub(since) < SVOOC_CLIFF_MAX_HOLD_MS {
                        q = prev;
                    } else {
                        self.cliff_hold_since_ms = None;
                    }
                } else {
                    self.cliff_hold_since_ms = None;
                }
            }
        } else {
            self.cliff_hold_since_ms = None;
        }

        // 2. First write, urgent cut, or ANY downward drop commits immediately.
        let Some(prev) = self.committed_ma else {
            self.committed_ma = Some(q);
            self.last_write_ms = Some(inp.now_ms);
            self.writes_done = self.writes_done.saturating_add(1);
            return PacerDecision {
                committed_ma: q,
                changed: true,
                dwell_held: false,
            };
        };

        if q == prev {
            return PacerDecision {
                committed_ma: prev,
                changed: false,
                dwell_held: false,
            };
        }

        if inp.urgent_cut || q < prev {
            self.committed_ma = Some(q);
            self.last_write_ms = Some(inp.now_ms);
            self.writes_done = self.writes_done.saturating_add(1);
            return PacerDecision {
                committed_ma: q,
                changed: true,
                dwell_held: false,
            };
        }

        // 3. Upward change: enforce protocol-aligned dwell window unless timing was reset.
        let dwell_ms = self.profile.upward_dwell_ms(self.writes_done);
        let dwell_ok = match self.last_write_ms {
            None => true,
            Some(last_ms) => inp.now_ms.saturating_sub(last_ms) >= dwell_ms,
        };
        if dwell_ok {
            self.committed_ma = Some(q);
            self.last_write_ms = Some(inp.now_ms);
            self.writes_done = self.writes_done.saturating_add(1);
            PacerDecision {
                committed_ma: q,
                changed: true,
                dwell_held: false,
            }
        } else {
            PacerDecision {
                committed_ma: prev,
                changed: false,
                dwell_held: true,
            }
        }
    }
}
