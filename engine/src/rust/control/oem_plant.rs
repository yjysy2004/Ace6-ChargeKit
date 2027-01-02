// SPDX-License-Identifier: GPL-2.0-only
// Independent OEM kernel & coprocessor plant models derived strictly from 15-model `.ko` / firmware
// disassembly (`audit2-oem-verify.md`). Compiled ONLY under `#[cfg(test)]`.
//
// Architectural invariant (eliminating same-origin blind spots):
// - NEVER imports quantization tables, step sizes, or timing constants from `control/pacer.rs` or
//   `control/proto.rs`. Every table, debounce counter, and branch rule below is defined independently
//   from binary disassembly truth so controller/plant assumption mismatches are caught immediately.

use crate::units::CellSeries;

/// Direct `.ko` disassembly truth (`PLK110 0x18b088..0x18b590`):
/// `oplus_vooc_curr_vote_callback` `type=2` (`svooc_2_0_curr_table`, 24 entries, NO `7300`!).
pub(crate) const OEM_VOOC_TYPE2_CEILING_TABLE: &[i64] = &[
    1500, 2000, 2500, 3000, 3500, 4000, 4500, 5000, 5500, 6000, 6300, 6500, 7000, 7500, 8000,
    8500, 9000, 9500, 10000, 10500, 11000, 11500, 12000, 12500,
];

/// Direct `.ko` disassembly truth (`PKG110 0x43268`):
/// `oplus_vooc_curr_vote_callback` `type=3` (`cp_curr_table / 2`, 26 entries).
pub(crate) const OEM_VOOC_TYPE3_CEILING_TABLE: &[i64] = &[
    1000, 1200, 1500, 1700, 2000, 2200, 2500, 2700, 3000, 3200, 3500, 3700, 4000, 4500, 5000,
    5500, 6000, 6300, 6500, 7000, 7500, 8000, 8500, 9000, 9500, 10000,
];

/// Verified `.ko` timing & protection constants (15-model `.ko` + 10-model QCOM ADSP/SOCCP).
pub(crate) const OEM_PPS_MONITOR_MS: u64 = 500;
pub(crate) const OEM_UFCS_STEP_MS: u64 = 200;
pub(crate) const OEM_UFCS_STEADY_MS: u64 = 500;
pub(crate) const OEM_UFCS_FLOOR_MA: i64 = 500;
pub(crate) const OEM_COPROC_AP_POLL_MS: u64 = 6000;
pub(crate) const OEM_COPROC_MOS_TIMEOUT_MS: u64 = 3000;
pub(crate) const OEM_AP_BTB_OVER_TICKS: u8 = 8; // BOTH UFCS and PPS across all 15 models
pub(crate) const OEM_AP_VOOCPHY_BTB_OVER_TICKS: u8 = 10;
pub(crate) const OEM_COPROC_OCP2_INIT: u8 = 15; // test == 0 BEFORE decrement => 16th tick!
pub(crate) const OEM_COPROC_OCP3_TICKS: u8 = 10;
pub(crate) const OEM_COPROC_SW_OV2_TICKS: u8 = 6; // cumulative (no reset on non-OV!)
pub(crate) const OEM_PPS_VBUS_MIN_OLD_CNT_TRIP: u8 = 5; // old_cnt >= 5 => 6th tick exit!
pub(crate) const OEM_PPS_IBAT_ABNOR_TICKS: u8 = 4;

/// Mirrors `oplus_vooc_curr_vote_callback` **CEILING (round-UP)** quantization (`w19 < entry + 1`).
/// Example on `type=2`: `2100 -> 2500` (+400mA overshoot!), `7300 -> 7500` (`7300` is skipped!).
pub(crate) fn oem_vooc_curr_ceiling_quantize(req_ma: i64, table_type: u32) -> i64 {
    let tbl = match table_type {
        3 => OEM_VOOC_TYPE3_CEILING_TABLE,
        _ => OEM_VOOC_TYPE2_CEILING_TABLE,
    };
    if req_ma <= 0 {
        return 0;
    }
    for &entry in tbl {
        if req_ma <= entry {
            return entry;
        }
    }
    *tbl.last().unwrap_or(&req_ma)
}

/// Mirrors Non-ADSP AP-VOOCPHY `ASK_CURRENT_LEVEL` 0.1A (100 mA) bus truncation (`598 -> 500 mA`).
pub(crate) const fn oem_ap_voocphy_truncate_100ma(req_ma: i64) -> i64 {
    if req_ma <= 0 {
        0
    } else {
        (req_ma / 100) * 100
    }
}

/// Mirrors `ufcs_class.ko` wire `10 mA` truncation + `500 mA` floor (`oplus_ufcs_current_work` / `ufcs_pr_set_pdo`).
pub(crate) const fn oem_ufcs_wire_quantize(req_ma: i64) -> i64 {
    if req_ma <= 0 {
        0
    } else {
        let clamped = if req_ma < OEM_UFCS_FLOOR_MA {
            OEM_UFCS_FLOOR_MA
        } else {
            req_ma
        };
        (clamped / 10) * 10
    }
}

/// Mirrors `oplus_ufcs_volt_update_check` 6-pair voltage step table indexed by `|I_src - target|` (mA).
pub(crate) const fn oem_ufcs_pr0_volt_step_mv(abs_curr_err_ma: i64) -> i64 {
    if abs_curr_err_ma >= 3000 {
        320
    } else if abs_curr_err_ma >= 2000 {
        240
    } else if abs_curr_err_ma >= 800 {
        160
    } else if abs_curr_err_ma >= 400 {
        80
    } else if abs_curr_err_ma >= 200 {
        40
    } else {
        20
    }
}

/// Distinct OEM branches inside `oplus_third_pps_target_voltage_check` (`[x19+0xbb0]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PpsBranch {
    /// `bb0 == 0`: `vbus_min = vbat * batt_num * ratio` (no `+100mV`), fixed `200mA` upper tol,
    /// `ABNORMAL_CURR = 100mA`, increments `[0x914]` overcurrent counter (`>= 10` trips).
    Bb0Zero,
    /// `bb0 != 0`: `vbus_min = vbat * batt_num * ratio + 100mV`, `[0xbf9]` toggles `100 <-> 200mA`
    /// upper tol, `ABNORMAL_CURR = 300mA`, `[0x914]` never increments (matches OEM driver bug).
    Bb0NonZero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PpsKernelEvent {
    None,
    /// 6th consecutive `req_vbus < vbus_min` (`old_cnt >= 5`) -> unrecoverable `IBAT_OVER_VOTER` exit.
    IbatOverVbusMinUnrecoverable,
    /// 10th `> +500mA` overcurrent tick in `bb0 == 0` branch -> `IBAT_OVER_VOTER`.
    IbatOver500MaExit,
    /// 4th consecutive undercurrent tick -> recoverable `PPS_IBAT_ABNOR_VOTER`.
    IbatAbnorVoted,
}

/// Binary-faithful `oplus_pps_monitor_work` (`500 ms` across ALL models) +
/// `oplus_third_pps_target_voltage_check` dual-branch state machine.
#[derive(Clone, Debug)]
pub(crate) struct OemPpsKernelModel {
    pub(super) branch: PpsBranch,
    pub(super) series: CellSeries,
    pub(super) req_vol_over_mv: i64,
    pub(super) prev_curr_ma: i64,
    pub(super) target_curr_ma: i64,
    pub(super) req_vbus_mv: i64,
    pub(super) bf9_tol_expanded: bool,
    pub(super) vbus_min_old_cnt: u8,
    pub(super) over_500_cnt: u8,
    pub(super) abnor_cnt: u8,
    pub(super) abnor_recover_cnt: u8,
    pub(super) ibat_abnor_active: bool,
    pub(super) exited_unrecoverable: bool,
}

impl OemPpsKernelModel {
    pub(crate) fn new(branch: PpsBranch, series: CellSeries, init_curr_ma: i64, init_vbus_mv: i64) -> Self {
        Self {
            branch,
            series,
            req_vol_over_mv: 11_000,
            prev_curr_ma: init_curr_ma,
            target_curr_ma: init_curr_ma,
            req_vbus_mv: init_vbus_mv,
            bf9_tol_expanded: false,
            vbus_min_old_cnt: 0,
            over_500_cnt: 0,
            abnor_cnt: 0,
            abnor_recover_cnt: 0,
            ibat_abnor_active: false,
            exited_unrecoverable: false,
        }
    }

    /// `oplus_pps_curr_vote_callback` writes raw `1 mA` directly to `[chip+0xa04]`.
    pub(crate) fn vote_pps_curr(&mut self, raw_ma: i64) {
        self.target_curr_ma = raw_ma.max(0);
    }

    /// Advance one `500 ms` `oplus_pps_monitor_work` tick.
    pub(crate) fn step_500ms(&mut self, vbat_mv: i64, ibat_cell_ma: i64) -> PpsKernelEvent {
        if self.exited_unrecoverable {
            return PpsKernelEvent::IbatOverVbusMinUnrecoverable;
        }
        // Mirror `oplus_pps_gauge_update_work` recovery (`J07`): runs independently of monitor
        // stepping/undercurrent early returns; `ibat < 601 mA` resets counter to 0, and voter
        // clears only on the 4th consecutive qualifying check (`old_cnt >= 3` before increment).
        if self.ibat_abnor_active {
            if ibat_cell_ma >= 601 {
                if self.abnor_recover_cnt >= 3 {
                    self.ibat_abnor_active = false;
                    self.abnor_cnt = 0;
                    self.abnor_recover_cnt = 0;
                } else {
                    self.abnor_recover_cnt = self.abnor_recover_cnt.saturating_add(1);
                }
            } else {
                self.abnor_recover_cnt = 0;
            }
        }
        let cp_ratio: i64 = match self.series {
            CellSeries::S1 => 2,
            CellSeries::S2 => 1,
        };
        // 1. Symmetric current stepping: ±500 / ±300 / ±100 / ±50 mA (direct snap if |diff| < 50).
        let diff = self.target_curr_ma - self.prev_curr_ma;
        let steady = diff == 0;
        if !steady {
            let abs_d = diff.abs();
            let step = if abs_d >= 500 {
                500
            } else if abs_d >= 300 {
                300
            } else if abs_d >= 100 {
                100
            } else if abs_d >= 50 {
                50
            } else {
                abs_d
            };
            self.prev_curr_ma += diff.signum() * step;
            return PpsKernelEvent::None;
        }

        // 2. Steady (`prev_curr == target_curr`): execute `oplus_third_pps_target_voltage_check`.
        let base_vbus_min = vbat_mv.saturating_mul(2); // batt_num * ratio == 2 for both 1S(2:1) and 2S(1:1)
        let (vbus_min_mv, upper_tol_cell_ma, abnor_curr_ma) = match self.branch {
            PpsBranch::Bb0Zero => (base_vbus_min, 200, 100),
            PpsBranch::Bb0NonZero => (
                base_vbus_min + 100,
                if self.bf9_tol_expanded { 200 } else { 100 },
                300,
            ),
        };
        let target_cell_ma = self.prev_curr_ma.saturating_mul(cp_ratio);
        let over_ma = ibat_cell_ma - target_cell_ma;

        if over_ma > 500 {
            self.req_vbus_mv -= 100;
            if self.branch == PpsBranch::Bb0Zero {
                self.over_500_cnt = self.over_500_cnt.saturating_add(1);
                if self.over_500_cnt >= 10 {
                    self.exited_unrecoverable = true;
                    return PpsKernelEvent::IbatOver500MaExit;
                }
            }
        } else if over_ma > upper_tol_cell_ma {
            self.req_vbus_mv -= 40;
            self.over_500_cnt = 0;
        } else if over_ma < -abnor_curr_ma {
            self.req_vbus_mv = (self.req_vbus_mv + 40).min(self.req_vol_over_mv - 500);
            self.over_500_cnt = 0;
            self.vbus_min_old_cnt = 0;
            self.abnor_cnt = self.abnor_cnt.saturating_add(1);
            if self.abnor_cnt >= OEM_PPS_IBAT_ABNOR_TICKS && !self.ibat_abnor_active {
                self.ibat_abnor_active = true;
                self.abnor_recover_cnt = 0;
                return PpsKernelEvent::IbatAbnorVoted;
            }
            return PpsKernelEvent::None;
        } else {
            self.over_500_cnt = 0;
            self.vbus_min_old_cnt = 0;
            self.abnor_cnt = 0;
        }

        // Check `req_vbus < vbus_min`: flips `[0xbf9] = 1` on 1st tick, exits on 6th tick (`old_cnt >= 5`).
        if self.req_vbus_mv < vbus_min_mv {
            self.req_vbus_mv = vbus_min_mv;
            self.bf9_tol_expanded = true;
            if self.vbus_min_old_cnt >= OEM_PPS_VBUS_MIN_OLD_CNT_TRIP {
                self.exited_unrecoverable = true;
                return PpsKernelEvent::IbatOverVbusMinUnrecoverable;
            }
            self.vbus_min_old_cnt = self.vbus_min_old_cnt.saturating_add(1);
        } else {
            self.vbus_min_old_cnt = 0;
        }
        PpsKernelEvent::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoprocFault {
    None,
    /// Cumulative 16th-tick OCP #2 (`notify(9)`, NO reset on recovery!).
    Ocp2Trip,
    /// 10-tick OCP #3 (`vbat > 4484 && ibat > 8000`, resets on recovery).
    Ocp3Trip,
    /// Cumulative 6th-tick SW OV secondary (`ov2`, `500 ms` slot, NO reset on non-OV!).
    SwOv2Trip,
    /// `MOS_TIMEOUT` (`3000 ms` without AP `enable_mos` or after `>79°C` BTB flag skipped `timer[2]`).
    MosTimeout,
}

/// Firmware-verified `VOOC OCP #2` margin & floor-guard variant (`N10/N12`):
/// - `Standard300`: RV32 SOCCP (`PLK110/PYB110`) and 6.6 Hexagon ADSP (`PJZ110/PKR110`),
///   `ibat > expect + 300 mA` with no minimum current guard.
/// - `Legacy400Min2000`: legacy Hexagon ADSP (`PJD110`),
///   `ibat > expect + 400 mA && ibat > 2000 mA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoprocOcp2Rule {
    Standard300,
    Legacy400Min2000,
}

/// Binary-faithful QCOM ADSP/SOCCP `VoocMonitorThread` & `PPSMonitorThread` + AP BTB monitor.
/// Specifically preserves the non-resetting cumulative `OCP #2` (16th tick), non-resetting `ov2`
/// (6th tick), `6000 ms` AP slot, ceiling `VOOC_CURR`, `8`-tick AP BTB, and flag-only `>79°C` QCOM BTB.
#[derive(Clone, Debug)]
pub(crate) struct OemCoprocAndBtbModel {
    pub(super) ocp2_rule: CoprocOcp2Rule,
    pub(super) table_type: u32,
    pub(super) sw_ov2_mv: i64,
    pub(super) ap_voted_ma: i64,
    pub(super) active_expect_ma: i64,
    pub(super) pre_curr_ma: Option<i64>,
    pub(super) max_curr_ma: Option<i64>,
    pub(super) last_ap_poll_ms: u64,
    pub(super) ocp2_rem: u8,
    pub(super) ocp3_hits: u8,
    pub(super) ov2_hits: u8,
    pub(super) ap_btb_hits: u8,
    pub(super) coproc_btb_flag: bool,
    pub(super) mos_zero_since_ms: Option<u64>,
}

impl OemCoprocAndBtbModel {
    pub(crate) fn new(ocp2_rule: CoprocOcp2Rule, table_type: u32, sw_ov2_mv: i64) -> Self {
        Self {
            ocp2_rule,
            table_type,
            sw_ov2_mv,
            ap_voted_ma: 0,
            active_expect_ma: 0,
            pre_curr_ma: None,
            max_curr_ma: None,
            last_ap_poll_ms: 0,
            ocp2_rem: OEM_COPROC_OCP2_INIT,
            ocp3_hits: 0,
            ov2_hits: 0,
            ap_btb_hits: 0,
            coproc_btb_flag: false,
            mos_zero_since_ms: None,
        }
    }

    /// `oplus_vooc_curr_vote_callback` writes CEILING-quantized table entry!
    pub(crate) fn vote_vooc_curr(&mut self, raw_ma: i64) -> i64 {
        let q = oem_vooc_curr_ceiling_quantize(raw_ma, self.table_type);
        self.ap_voted_ma = q;
        if self.active_expect_ma == 0 {
            self.active_expect_ma = q;
        }
        q
    }

    /// `VoocMonitorThread` `timer[0]` (`6000 ms`) AP poll + firmware-faithful `N15` `76%/86%` ratchet:
    /// `a2 = min(pre, exp) -> exp; pre = max(a2, floor); if a2 <= floor { max_curr = min(max_curr, floor) }`.
    pub(crate) fn poll_ap_level(&mut self, now_ms: u64, soc: i64) -> i64 {
        if self.last_ap_poll_ms == 0
            || now_ms.saturating_sub(self.last_ap_poll_ms) >= OEM_COPROC_AP_POLL_MS
        {
            self.last_ap_poll_ms = now_ms;
            self.active_expect_ma = self.ap_voted_ma;
        }
        let floor_opt = if soc >= 86 {
            Some(2000)
        } else if soc >= 76 {
            Some(3000)
        } else {
            None
        };
        if let Some(floor) = floor_opt {
            if self.active_expect_ma > 0 {
                let pre = self.pre_curr_ma.unwrap_or(self.active_expect_ma);
                let a2 = pre.min(self.active_expect_ma);
                self.active_expect_ma = a2;
                self.pre_curr_ma = Some(a2.max(floor));
                if a2 <= floor {
                    self.max_curr_ma = Some(self.max_curr_ma.map_or(floor, |m| m.min(floor)));
                }
            }
        }
        match self.max_curr_ma {
            Some(m) if self.active_expect_ma > 0 => self.active_expect_ma.min(m),
            _ => self.active_expect_ma,
        }
    }

    /// `VoocMonitorThread` `1000 ms` current check:
    /// - `OCP #2`: `Standard300` (`expect + 300`, no guard) or `Legacy400Min2000` (`expect + 400 && > 2000 mA`),
    ///   test `== 0` BEFORE decrement, **NEVER resets** when current returns to normal => cumulative 16th-tick trip!
    /// - `OCP #3`: `vbat > 4484 && ibat > 8000` × `10` ticks (resets on recovery).
    pub(crate) fn step_vooc_curr_1s(&mut self, vbat_mv: i64, ibat_ma: i64) -> CoprocFault {
        let ocp2_hit = match self.ocp2_rule {
            CoprocOcp2Rule::Standard300 => {
                self.active_expect_ma > 0 && ibat_ma > self.active_expect_ma + 300
            }
            CoprocOcp2Rule::Legacy400Min2000 => {
                self.active_expect_ma > 0
                    && ibat_ma > 2000
                    && ibat_ma > self.active_expect_ma + 400
            }
        };
        if ocp2_hit {
            if self.ocp2_rem == 0 {
                return CoprocFault::Ocp2Trip;
            }
            self.ocp2_rem -= 1;
        }
        if vbat_mv > 4484 && ibat_ma > 8000 {
            self.ocp3_hits = self.ocp3_hits.saturating_add(1);
            if self.ocp3_hits >= OEM_COPROC_OCP3_TICKS {
                return CoprocFault::Ocp3Trip;
            }
        } else {
            self.ocp3_hits = 0;
        }
        CoprocFault::None
    }

    /// `VoocMonitorThread` `500 ms` SW OV secondary (`ov2`) check:
    /// cumulative 6th-tick trip (**NO reset in non-OV fallthrough branch**!).
    pub(crate) fn step_vooc_ov2_500ms(&mut self, vbat_mv: i64) -> CoprocFault {
        if vbat_mv >= self.sw_ov2_mv {
            self.ov2_hits = self.ov2_hits.saturating_add(1);
            if self.ov2_hits >= OEM_COPROC_SW_OV2_TICKS {
                return CoprocFault::SwOv2Trip;
            }
        }
        CoprocFault::None
    }

    /// AP `BTB_TEMP_OVER_VOTER`: **`8` ticks** for BOTH UFCS and PPS (`10` for AP-VOOCPHY).
    pub(crate) fn step_ap_btb_overtemp(&mut self, btb_01c: i64, is_ap_voocphy: bool) -> bool {
        let limit = if is_ap_voocphy {
            OEM_AP_VOOCPHY_BTB_OVER_TICKS
        } else {
            OEM_AP_BTB_OVER_TICKS
        };
        if btb_01c >= 800 {
            self.ap_btb_hits = self.ap_btb_hits.saturating_add(1);
            self.ap_btb_hits >= limit
        } else {
            self.ap_btb_hits = 0;
            false
        }
    }

    /// QCOM `PPSMonitorThread`: `>79°C` BTB sets flag ONLY (NO 1-tick MOS cut!); MOS cuts only on
    /// `3000 ms` `MOS_TIMEOUT` (`timer[1]`) or next AP `enable_mos`.
    pub(crate) fn step_qcom_pps_monitor(
        &mut self,
        now_ms: u64,
        btb_01c: i64,
        ibat_ma: i64,
        ap_enable_mos_called: bool,
    ) -> CoprocFault {
        if btb_01c > 790 {
            self.coproc_btb_flag = true;
            if ap_enable_mos_called {
                return CoprocFault::MosTimeout;
            }
        }
        if ibat_ma <= 50 {
            let start = *self.mos_zero_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(start) >= OEM_COPROC_MOS_TIMEOUT_MS {
                return CoprocFault::MosTimeout;
            }
        } else {
            self.mos_zero_since_ms = None;
        }
        CoprocFault::None
    }
}
