// SPDX-License-Identifier: GPL-2.0-only
// Pure zero-I/O observation inputs, declarative desired-hardware outputs, and tail-CSV tracker
// shared between the charging control engine and the thin declarative I/O shell (`control/mod.rs`).

use crate::control::proto::FastProto;
use crate::control::thresholds::{
    KernelSafetyParseResult, LadderMode, PpsUnlockStat, SvoocStat, TfgStat, WarmStat,
};
use crate::sys::BatteryLog;

/// Low-frequency CSV tail sampling cadence (ms) after leaving `Active` / `AdspVoocAssist`
/// while an already-engaged charging session remains online (`Idle` or `Hold(*)`).
pub(crate) const STOCK_CSV_INTERVAL_MS: u64 = 10_000;
/// Sustained near-zero charging current threshold (mA) for full-charge / bypass tail quiesce.
pub(crate) const STOCK_CSV_QUIET_MAX_IBAT_MA: i64 = 50;
/// Hysteresis charging current threshold (mA) to un-quiesce tail CSV logging if charging resumes.
pub(crate) const STOCK_CSV_RESUME_IBAT_MA: i64 = 150;
/// Duration (ms) of sustained full-charge (`ui_soc >= 100`) or `bypass` quiescence before
/// stopping periodic `stock_tail` rows (prevents overnight idle bloat & chart compression).
pub(crate) const STOCK_CSV_QUIET_STOP_MS: u64 = 60_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct StartupObs {
    pub(crate) now_ms: u64,
    pub(crate) dry_run: bool,
    pub(crate) cvchg_loaded: bool,
    pub(crate) init_temp: Option<i64>,
    pub(crate) ht_hold_exists: bool,
    pub(crate) plc_on: bool,
    pub(crate) plc_status: String,
    pub(crate) warm_stat: Option<WarmStat>,
    pub(crate) svooc_stat: Option<SvoocStat>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct HealthSample {
    pub(crate) puc_stat: Option<String>,
    pub(crate) warm_stat_raw: Option<String>,
    pub(crate) pdo_stat: Option<String>,
    pub(crate) svooc_stat_raw: Option<String>,
    pub(crate) pps_unlock_stat_raw: Option<String>,
    pub(crate) ladder_mode: LadderMode,
    pub(crate) full_hook_on: bool,
    pub(crate) warm_hook_on: bool,
    pub(crate) pdo_hook_on: bool,
    pub(crate) pps_unlock_on: bool,
    pub(crate) svooc_full_on: bool,
    pub(crate) svooc_warm_on: bool,
    pub(crate) svooc_init_cap_ma: i64,
    pub(crate) shell_inject_on: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct TickObs {
    pub(crate) now_ms: u64,
    pub(crate) usb_online: Option<bool>,
    pub(crate) batt: Option<BatteryLog>,
    pub(crate) adapter_power: i64,
    pub(crate) cpa_power: i64,
    pub(crate) adapter_imax: i64,
    pub(crate) ufcs_base_max: i64,
    pub(crate) warm_stat: Option<WarmStat>,
    pub(crate) svooc_stat: Option<SvoocStat>,
    pub(crate) tfg_stat: Option<TfgStat>,
    pub(crate) pps_unlock_stat: Option<PpsUnlockStat>,
    pub(crate) cvchg_loaded: bool,
    pub(crate) plc_on: bool,
    pub(crate) plc_status: String,
    pub(crate) ht_hold_exists: bool,
    pub(crate) kernel_safety: KernelSafetyParseResult,
    pub(crate) health: Option<HealthSample>,
    /// Pre-evaluated night thermal window flag (computed by shell from locked local wall-clock).
    pub(crate) night_active: bool,
}

impl Default for TickObs {
    fn default() -> Self {
        Self {
            now_ms: 0,
            usb_online: Some(true),
            batt: None,
            adapter_power: 0,
            cpa_power: 0,
            adapter_imax: 0,
            ufcs_base_max: 0,
            warm_stat: None,
            svooc_stat: None,
            tfg_stat: None,
            pps_unlock_stat: None,
            cvchg_loaded: true,
            plc_on: false,
            plc_status: String::new(),
            ht_hold_exists: false,
            kernel_safety: KernelSafetyParseResult::default(),
            health: None,
            night_active: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CsvRowData {
    pub(crate) soc: i64,
    pub(crate) vbat_mv: i64,
    pub(crate) ibat_ma: i64,
    pub(crate) temp01: i64,
    pub(crate) vbus_mv: i64,
    pub(crate) chgtype: i64,
    pub(crate) target_ma: i64,
    pub(crate) note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlOut {
    Released {
        clear_proto_disables: bool,
    },
    Active {
        proto: FastProto,
        bus_ma: i64,
        force_write: bool,
    },
    /// ADSP/SOCCP SVOOC AP-side thermal/warm assist: drives only `VOOC_CURR` + `COOL_DOWN=0`
    /// (with optional `svooc_warm_hook` 49.5°C & `shell_back` injection; never touches `FV_MAX`,
    /// `GAUGE_UPDATE`, or `full`/`ladder`/`pdo`/`svooc_full`).
    AdspAssist {
        vooc_curr_ma: i64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DesiredHooks {
    pub(crate) full: bool,
    pub(crate) ladder: LadderMode,
    pub(crate) ladder_mv: i64,
    pub(crate) warm: bool,
    pub(crate) pdo: bool,
    pub(crate) pps_unlock_55w: bool,
    pub(crate) pps_unlock_canary: bool,
    pub(crate) pps_ibat_target_ma: i64,
    pub(crate) svooc_full: bool,
    pub(crate) svooc_warm: bool,
    /// Pre-armed first-handshake SVOOC unlock cap (`svooc_init_cap_ma`, 0 = off).
    pub(crate) svooc_init_cap_ma: i64,
    pub(crate) shell_inject_val: Option<i64>,
}

impl DesiredHooks {
    #[cfg(test)]
    pub(crate) const fn any_kernel_hook(self) -> bool {
        self.full
            || self.ladder.is_active()
            || self.warm
            || self.pdo
            || self.pps_unlock_55w
            || self.svooc_full
            || self.svooc_warm
            || self.svooc_init_cap_ma > 0
    }
}

/// Declarative desired hardware actuator state, reconciled idempotently by the I/O shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DesiredHw {
    pub(crate) control: ControlOut,
    pub(crate) chg_disable: bool,
    pub(crate) apply_proto_switches: bool,
    pub(crate) ht_hold: bool,
    pub(crate) fv_target: i64,
    pub(crate) gauge_rate: i64,
    pub(crate) hooks: DesiredHooks,
}

/// Rare edge-triggered side effects alongside declarative `DesiredHw`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TickEvent {
    Log(String),
    Csv(CsvRowData),
    RearmGauge(i64),
    TimerReset(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TickOutput {
    pub(crate) hw: DesiredHw,
    pub(crate) events: Vec<TickEvent>,
    pub(crate) sleep_ms: u64,
    pub(crate) exit_code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StateSnapshot {
    pub(crate) phase: &'static str,
    pub(crate) engaged: bool,
    pub(crate) in_cv_zone: bool,
    pub(crate) target_ma: i64,
    pub(crate) ceiling_ma: i64,
    pub(crate) thermal_pred: i64,
    pub(crate) timer_count: i64,
    pub(crate) drop_count: i64,
    pub(crate) proto_replug_mask: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ThermalSnapshot {
    pub(crate) temp01: i64,
    pub(crate) pred: i64,
    pub(crate) ith_cur: i64,
    pub(crate) ceil: i64,
}

/// Typed sample passed to `StockCsvTracker` on non-active ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StockCsvSample {
    pub(crate) now_ms: u64,
    pub(crate) ui_soc: i64,
    pub(crate) ibat_ma: i64,
    pub(crate) discharging: bool,
    pub(crate) phase: &'static str,
}

/// Pure session-scoped tracker that keeps CSV curves continuous at low frequency after
/// leaving `Active` / `AdspVoocAssist`, avoiding duplicate rows, preventing overnight
/// zero-current idle bloat, and never polluting unengaged 5V/PD/DCP sessions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StockCsvTracker {
    pub(crate) armed: bool,
    pub(crate) has_emitted: bool,
    pub(crate) last_csv_ms: u64,
    pub(crate) last_soc: Option<i64>,
    pub(crate) last_phase: Option<&'static str>,
    pub(crate) quiet_since_ms: Option<u64>,
    pub(crate) quiesced: bool,
}

impl StockCsvTracker {
    pub(crate) fn arm(&mut self) {
        self.armed = true;
        self.quiet_since_ms = None;
        self.quiesced = false;
    }

    pub(crate) fn observe_emitted(&mut self, now_ms: u64, ui_soc: i64, phase: &'static str) {
        if self.last_phase != Some(phase) {
            self.quiet_since_ms = None;
            self.quiesced = false;
        }
        self.has_emitted = true;
        self.last_csv_ms = now_ms;
        self.last_soc = Some(ui_soc);
        self.last_phase = Some(phase);
    }

    /// Evaluate whether a non-active `stock_tail` row should be emitted for `s`, updating
    /// full-charge / bypass quiescence state deterministically on virtual `s.now_ms`.
    pub(crate) fn step_tail(&mut self, s: StockCsvSample) -> bool {
        if !self.armed {
            return false;
        }
        let phase_changed = self.last_phase != Some(s.phase);
        let soc_changed = self.last_soc != Some(s.ui_soc);
        let is_bypass = s.phase == "bypass";
        let quiet_zone = s.ui_soc >= 100 || is_bypass;
        let quiet_curr = s.discharging || s.ibat_ma <= STOCK_CSV_QUIET_MAX_IBAT_MA;
        let active_resume = !s.discharging && s.ibat_ma >= STOCK_CSV_RESUME_IBAT_MA;

        if self.quiesced {
            let wake = phase_changed
                || active_resume
                || (!is_bypass && s.ui_soc < 100)
                || (is_bypass && soc_changed);
            if !wake {
                return false;
            }
            self.quiesced = false;
            self.quiet_since_ms = None;
        }

        if phase_changed {
            self.quiet_since_ms = None;
        }

        if quiet_zone && quiet_curr {
            match self.quiet_since_ms {
                None => self.quiet_since_ms = Some(s.now_ms),
                Some(since) => {
                    if s.now_ms.saturating_sub(since) >= STOCK_CSV_QUIET_STOP_MS {
                        self.quiesced = true;
                        if phase_changed || soc_changed {
                            self.observe_emitted(s.now_ms, s.ui_soc, s.phase);
                            return true;
                        }
                        return false;
                    }
                }
            }
        } else {
            self.quiet_since_ms = None;
        }

        let due = !self.has_emitted
            || s.now_ms.saturating_sub(self.last_csv_ms) >= STOCK_CSV_INTERVAL_MS
            || soc_changed
            || phase_changed;
        if due {
            self.observe_emitted(s.now_ms, s.ui_soc, s.phase);
        }
        due
    }
}
