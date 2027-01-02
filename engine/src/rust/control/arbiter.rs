// SPDX-License-Identifier: GPL-2.0-only
// Unconditional single-stage Min-Vote arbiter (`MinArbiter`) inspired by Oplus Votable MIN aggregation.
//
// Every constraint producer outputs a pure upper-bound `BusMa`; `MinArbiter::arbitrate` takes the
// unconditional minimum across all active votes with zero privilege bypasses and deterministic
// tie-break attribution:
//   KernelSafety > Failsafe > CpHeadroom > Cap > TfgProtect > Thermal > OverVoltCut > VoltageCv
// Note: `Cap` breaks ties ahead of `TfgProtect`/`Thermal` because non-derating thermal ceilings
// rest at `cap`; any active thermal/T_FG derate is strictly `< cap` and wins by minimum value.

use crate::control::proto::FastProto;
use crate::units::BusMa;

const MAX_STEP_EMERG_PCT: i64 = 12;
const MAX_STEP_HARD_RED_PCT: i64 = 20;

/// Deterministic safety-first tie-break attribution order (highest to lowest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoteSource {
    KernelSafety,
    Failsafe,
    CpHeadroom,
    Cap,
    TfgProtect,
    Thermal,
    OverVoltCut,
    VoltageCv,
}

impl VoteSource {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            VoteSource::KernelSafety => "KERNEL_SAFETY",
            VoteSource::Failsafe => "FAILSAFE",
            VoteSource::CpHeadroom => "CP_HEADROOM",
            VoteSource::Cap => "CAP",
            VoteSource::TfgProtect => "TFG_PROTECT",
            VoteSource::Thermal => "THERMAL",
            VoteSource::OverVoltCut => "OVERVOLT_CUT",
            VoteSource::VoltageCv => "VOLTAGE_CV",
        }
    }
}

/// Unconditional upper-bound votes evaluated by `MinArbiter` (zero privilege bypasses).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MinVotes {
    /// Active OEM hardware/connector safety upper bound (`<PROTO>_CURR/status` & `cp_fault`).
    pub(crate) kernel_safety: Option<BusMa>,
    /// Live `FAILSAFE` pullback ceiling (`vbat >= cfg.failsafe`).
    pub(crate) failsafe: Option<BusMa>,
    /// 11V/10.5V CP bus headroom protection ceiling (`CP_HEADROOM`).
    pub(crate) cp_headroom: Option<BusMa>,
    /// Read-only `T_FG` protection-board soft-derate ceiling (keeps die temp below 80.0°C `TFG_VOTER`).
    pub(crate) tfg_protect: Option<BusMa>,
    /// Velocity-PI thermal ceiling.
    pub(crate) thermal: Option<BusMa>,
    /// Emergency overvoltage / HW-trip cut ceiling (`HARD_RED` / `EMERG` / `HW_TRIP`).
    pub(crate) overvolt_cut: Option<BusMa>,
    /// Continuous voltage / CC-CV regulation target ceiling.
    pub(crate) voltage_cv: Option<BusMa>,
    /// Protocol / adapter / `BASE_MAX_VOTER` / `PR_ADAPTER_LIMIT_VOTER` effective cap.
    pub(crate) cap: Option<BusMa>,
}

/// Typed arbitration input for `MinArbiter::arbitrate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArbiterReq {
    pub(crate) votes: MinVotes,
    pub(crate) adjust: i64,
    pub(crate) wants_write: bool,
    pub(crate) force_write: bool,
    pub(crate) last_written: BusMa,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArbiterDecision {
    pub(crate) target: BusMa,
    pub(crate) adjust: i64,
    pub(crate) should_write: bool,
    pub(crate) force_write: bool,
    pub(crate) win_voter: VoteSource,
}

/// Typed input for physics-based Ohm's-law emergency / hard-red overvoltage current cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OvervoltCutReq {
    pub(crate) proto: FastProto,
    pub(crate) discharging: bool,
    pub(crate) ibat_ibus: BusMa,
    pub(crate) target: BusMa,
    pub(crate) last_written: BusMa,
    /// Bus-referred effective internal resistance (`mV` per `1000 mA` bus current, >= 30 mΩ).
    pub(crate) r_bus_mohm: i64,
    /// Voltage overshoot above `eff.setpoint` (mV, >= 1).
    pub(crate) exceed_sp_mv: i64,
    /// Minimum regulated bus floor for this protocol (`500 mA` UFCS PR=1, `300 mA` otherwise).
    pub(crate) min_bus_ma: i64,
    /// Optional PPS VBUS-floor anti-windup floor (prevents mild <=3mV EMERG from collapsing to 300mA).
    pub(crate) pps_stall_floor: Option<i64>,
}

pub(crate) struct MinArbiter;

impl MinArbiter {
    /// Compute the unconditional minimum across all `Some(...)` votes in `req.votes`
    /// with deterministic tie-break attribution.
    pub(crate) fn arbitrate(req: ArbiterReq) -> ArbiterDecision {
        let ranked = [
            (VoteSource::KernelSafety, req.votes.kernel_safety),
            (VoteSource::Failsafe, req.votes.failsafe),
            (VoteSource::CpHeadroom, req.votes.cp_headroom),
            (VoteSource::Cap, req.votes.cap),
            (VoteSource::TfgProtect, req.votes.tfg_protect),
            (VoteSource::Thermal, req.votes.thermal),
            (VoteSource::OverVoltCut, req.votes.overvolt_cut),
            (VoteSource::VoltageCv, req.votes.voltage_cv),
        ];

        let mut best: Option<(VoteSource, i64)> = None;
        for (src, vote_opt) in ranked {
            let Some(v) = vote_opt else {
                continue;
            };
            let ma = v.0.max(0);
            match best {
                None => best = Some((src, ma)),
                Some((_, cur_min)) if ma < cur_min => best = Some((src, ma)),
                Some(_) => {}
            }
        }

        let (win_voter, min_val) = best.unwrap_or((VoteSource::Cap, 0));
        let force_write = req.force_write || req.last_written.0 < 0;
        let should_write = if force_write {
            true
        } else if min_val != req.last_written.0 {
            req.wants_write || min_val < req.last_written.0
        } else {
            false
        };

        ArbiterDecision {
            target: BusMa(min_val),
            adjust: req.adjust,
            should_write,
            force_write,
            win_voter,
        }
    }

    fn build_physics_cut(
        req: OvervoltCutReq,
        margin_mv: i64,
        min_pct: i64,
        max_pct: i64,
        apply_pps_extra: bool,
        honor_pps_stall_floor: bool,
    ) -> (i64, BusMa) {
        let base = if !req.discharging && req.ibat_ibus.0 > 0 && req.target.0 > req.ibat_ibus.0 {
            req.ibat_ibus.0
        } else {
            req.target.0
        }
        .max(0);
        let r_bus = req.r_bus_mohm.max(30);
        let fine_step = req.proto.fine_step_ma();
        let dv_cut = req.exceed_sp_mv.max(1) + margin_mv;
        let di_ohms = (dv_cut * 1000) / r_bus;
        let min_cut = (base * min_pct / 100).max(fine_step);
        let max_cut = (base * max_pct / 100).max(fine_step);
        let di = di_ohms.clamp(min_cut, max_cut);
        let eff_pct = if base > 0 {
            (di * 100 / base).clamp(1, max_pct)
        } else {
            min_pct
        };

        let mut next = base.saturating_sub(di);
        next = req.proto.overvolt_pullback(
            next,
            req.discharging,
            req.ibat_ibus,
            req.last_written,
            apply_pps_extra,
        );
        if honor_pps_stall_floor {
            if let Some(floor_ma) = req.pps_stall_floor {
                next = next.max(floor_ma);
            }
        }
        if next >= req.target.0 && req.target.0 > 0 {
            next = req.target.0 - fine_step.min(req.target.0);
        }
        let min_bus = req.min_bus_ma.max(300);
        (eff_pct, BusMa(next.max(min_bus)))
    }

    /// Physics-based Ohm's-law overvoltage cut for `HARD_RED` (`vbat >= eff.hard_red`).
    pub(crate) fn build_hard_red_cut(req: OvervoltCutReq) -> BusMa {
        Self::build_physics_cut(req, 20, 8, MAX_STEP_HARD_RED_PCT, true, false).1
    }

    /// Physics-based Ohm's-law overvoltage cut for `EMERG` (`vbat > eff.volt_max`).
    pub(crate) fn build_emerg_cut(req: OvervoltCutReq, exceed_vmax_mv: i64) -> (i64, BusMa) {
        let min_pct = (2 + exceed_vmax_mv / 3).clamp(2, 8);
        let apply_pps_extra = exceed_vmax_mv >= 3;
        let honor_pps_stall_floor = req.proto == FastProto::Pps && exceed_vmax_mv <= 3;
        Self::build_physics_cut(
            req,
            10,
            min_pct,
            MAX_STEP_EMERG_PCT,
            apply_pps_extra,
            honor_pps_stall_floor,
        )
    }
}
