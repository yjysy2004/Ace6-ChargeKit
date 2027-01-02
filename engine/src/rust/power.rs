// SPDX-License-Identifier: GPL-2.0-only
// Power-to-current cap calculation for UFCS(15), PPS(8), and SVOOC(14).
// Architecture inspired by mingzun09/op13-cvchg (GPL-2.0-only).

use crate::sys::{
    read_ufcs_cap_voters, SysEnv, PPS_CAP_MAX_LIMIT, SVOOC_CAP_MAX_LIMIT, UFCS_CAP_MAX_LIMIT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtoCap {
    pub max_cap_ma: i64,
    pub power_mw: i64,
    pub cap_ma: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProtoCapReq {
    pub chgtype: i64,
    pub adp_mw: i64,
    pub cpa_mw: i64,
    pub ufcs_cap_max: i64,
    pub pps_cap_max: i64,
    pub svooc_cap_max: i64,
    pub adapter_imax: i64,
    pub ufcs_base_max: i64,
    /// True only when a 33W-DTBO PPS-unlockable SKU has `PPS_55W_UNLOCK=1` AND kernel
    /// `pps_unlock_stat` confirms the 55W cell OCP alignment is active (fail-closed).
    pub pps_55w_unlock_active: bool,
}

/// Runtime telemetry snapshot used to detect transient kernel placeholder power/cap readings
/// (e.g. `cpa_power=10000 mW` 5V/2A placeholder during UFCS/SVOOC/PPS reconnect) without
/// delaying legitimate mid-session adapter thermal derates (e.g. 100W -> 45W / 9.1A -> 5.0A).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CapSanityObs {
    pub chgtype: i64,
    pub v_high_ok: bool,
    pub discharging: bool,
    pub engaged: bool,
    pub vbus_mv: i64,
    pub ibat_ibus_ma: i64,
    pub adp_mw: i64,
    pub cpa_mw: i64,
    pub adapter_imax: i64,
    pub pps_55w_unlock_active: bool,
}

/// Returns `true` when `adp_mw` / `cpa_mw` / `adapter_imax` is a transient un-synced kernel
/// placeholder rather than a genuine fast-charging power limit:
/// 1) Under active HV direct charge (`chgtype ∈ {8,14,15} && v_high_ok`), effective reported power
///    `<= 10_000 mW` is unconditionally a 5V/2A placeholder (never a real 11V direct-charge cap),
///    blocking both `Idle -> ENGAGE` (e.g. PLC110 909 mA lock) and mid-session spikes.
/// 2) Physical contradiction guard:
///    - Before `ENGAGE` (`!engaged`): rejects `reported_mw < measured_mw * 75%` (`measured_mw >= 15W`)
///      or UFCS `adapter_imax < ibat_ibus * 70%` (`ibat_ibus >= 1500 mA`).
///    - While `Active` (`engaged`): only rejects extreme placeholders (`reported_mw <= 15W &&
///      measured_mw >= 25W`, or UFCS `adapter_imax <= 1000 mA && ibat_ibus >= 1500 mA`) so real
///      mid-session adapter thermal derates take effect immediately even while `force_active=1`
///      still holds live current.
pub fn cap_sample_is_placeholder(obs: CapSanityObs) -> bool {
    if !matches!(obs.chgtype, 8 | 14 | 15) || !obs.v_high_ok {
        return false;
    }
    if obs.adp_mw <= 0 || obs.cpa_mw <= 0 {
        return false;
    }
    let reported_mw = if obs.chgtype == 8 && obs.pps_55w_unlock_active {
        obs.adp_mw.min(55_000)
    } else {
        obs.adp_mw.min(obs.cpa_mw)
    };
    if reported_mw <= 10_000 {
        return true;
    }
    if obs.discharging || obs.vbus_mv <= 0 || obs.ibat_ibus_ma <= 0 {
        return false;
    }
    let measured_mw = obs.vbus_mv.saturating_mul(obs.ibat_ibus_ma) / 1000;
    if !obs.engaged {
        if measured_mw >= 15_000 && reported_mw < measured_mw * 75 / 100 {
            return true;
        }
        if obs.chgtype == 15
            && obs.adapter_imax > 0
            && obs.ibat_ibus_ma >= 1500
            && obs.adapter_imax < obs.ibat_ibus_ma * 70 / 100
        {
            return true;
        }
    } else {
        if reported_mw <= 15_000 && measured_mw >= 25_000 {
            return true;
        }
        if obs.chgtype == 15
            && obs.adapter_imax > 0
            && obs.adapter_imax <= 1000
            && obs.ibat_ibus_ma >= 1500
        {
            return true;
        }
    }
    false
}

/// Strictly monotonic 11V-bus current lookup table from adapter power (mW).
pub fn cap_from_power(mw: i64) -> i64 {
    if mw <= 0 {
        return 0;
    }
    let w = (mw + 500) / 1000;
    match w {
        18 => 1636,
        20 => 1818,
        25 => 2272,
        30 => 2727,
        33 => 3000,
        40 => 3636,
        44 => 4000,
        45 => 4090,
        50 => 4545,
        55 => 5000,
        65 => 5909,
        67 => 6090,
        75 => 6818,
        80 => 7300,
        88 => 8000,
        100 => 9100,
        120 => 10909,
        150 => 13636,
        _ => mw / 11,
    }
}

pub fn proto_max_cap_full(
    chgtype: i64,
    ufcs_cap_max: i64,
    pps_cap_max: i64,
    svooc_cap_max: i64,
) -> i64 {
    let mut m = if ufcs_cap_max > 0 {
        ufcs_cap_max
    } else {
        UFCS_CAP_MAX_LIMIT
    };
    match chgtype {
        8 => {
            let pps_m = if pps_cap_max > 0 {
                pps_cap_max
            } else {
                m.min(PPS_CAP_MAX_LIMIT)
            };
            m = pps_m.min(PPS_CAP_MAX_LIMIT);
        }
        15 => {
            m = m.min(UFCS_CAP_MAX_LIMIT);
        }
        14 => {
            let sv_m = if svooc_cap_max > 0 {
                svooc_cap_max
            } else {
                m
            };
            m = sv_m.min(SVOOC_CAP_MAX_LIMIT);
        }
        _ => {}
    }
    m
}

/// Desired kernel `svooc_init_cap_ma` (0 = disabled; 300..=12700 mA quantized to 100 mA wire steps).
/// Single source of truth shared by `service.rs`, `webui.rs`, and `control/engine.rs`.
pub const fn desired_svooc_init_cap_ma(
    svooc_cv_enable: u8,
    vooc_enable: u8,
    has_ap_voocphy: bool,
    svooc_cap_max: i64,
    policy_svooc_cap_ma: i64,
) -> i64 {
    if svooc_cv_enable == 1 && vooc_enable == 1 && has_ap_voocphy {
        let raw = if svooc_cap_max > 0 {
            svooc_cap_max
        } else {
            policy_svooc_cap_ma
        };
        let clamped = if raw > SVOOC_CAP_MAX_LIMIT {
            SVOOC_CAP_MAX_LIMIT
        } else {
            raw
        };
        if clamped >= 300 {
            (clamped / 100) * 100
        } else {
            0
        }
    } else {
        0
    }
}

/// Compute effective 11V-bus current cap for the active protocol (UFCS/PPS/SVOOC).
/// Guardrail for UFCS(15): clamps by ADAPTER_IMAX_VOTER (<=100W: any positive vote;
/// above 100W: votes >9100 mA to avoid stale 100W DT caps pinning native 120W/150W devices),
/// BASE_MAX_VOTER (pure PDO max current truth without DTBO truncation, protecting against
/// adapters/power banks that over-report adapter_power/ADAPTER_IMAX),
/// and hard-caps at UFCS_CAP_MAX_LIMIT (13700 mA).
/// Guardrail for PPS(8): uses `pps_cap_max` (decoupled from device profile & low-UFCS `ufcs_cap_max`),
/// hard-caps at `PPS_CAP_MAX_LIMIT` (6000 mA; falling back to `ufcs_cap_max.min(6000)` only when `pps_cap_max <= 0`).
/// Guardrail for SVOOC(14): uses `svooc_cap_max` (decoupled from low-UFCS `ufcs_cap_max`),
/// hard-caps at SVOOC_CAP_MAX_LIMIT (12700 mA), and quantizes to 100 mA wire steps.
pub fn cap_for_proto_req(req: ProtoCapReq) -> Option<ProtoCap> {
    let max_cap_ma = proto_max_cap_full(
        req.chgtype,
        req.ufcs_cap_max,
        req.pps_cap_max,
        req.svooc_cap_max,
    );
    if req.adp_mw <= 0 || req.cpa_mw <= 0 {
        return None;
    }
    let power_mw = if req.chgtype == 8 && req.pps_55w_unlock_active {
        // 33W-DTBO SKU with verified runtime 55W OCP alignment: `cpa_mw` is DTBO-capped at 33000 mW
        // while `adp_mw` reflects real USB-PD APDO capability (55000 mW on 5A charger+cable,
        // 33000 mW on 3A charger/cable). Clamp at 55000 mW (5000 mA) to stay inside 55W OCP envelope.
        req.adp_mw.min(55_000)
    } else {
        req.adp_mw.min(req.cpa_mw)
    };
    let mut cap = cap_from_power(power_mw);
    if cap > max_cap_ma {
        cap = max_cap_ma;
    }
    if req.chgtype == 15 {
        if power_mw <= 100_000 {
            if req.adapter_imax > 0 && cap > req.adapter_imax {
                cap = req.adapter_imax;
            }
        } else if req.adapter_imax > 9100 && cap > req.adapter_imax {
            cap = req.adapter_imax;
        }
        if req.ufcs_base_max > 0 && cap > req.ufcs_base_max {
            cap = req.ufcs_base_max;
        }
        if cap > UFCS_CAP_MAX_LIMIT {
            cap = UFCS_CAP_MAX_LIMIT;
        }
    } else if req.chgtype == 14 {
        if cap > SVOOC_CAP_MAX_LIMIT {
            cap = SVOOC_CAP_MAX_LIMIT;
        }
        if cap >= 300 {
            cap = (cap / 100) * 100;
        }
    }
    if cap > 0 {
        Some(ProtoCap {
            max_cap_ma,
            power_mw,
            cap_ma: cap,
        })
    } else {
        None
    }
}

#[cfg(test)]
pub fn cap_for_proto_with_imax(
    chgtype: i64,
    adp_mw: i64,
    cpa_mw: i64,
    ufcs_cap_max: i64,
    pps_cap_max: i64,
    adapter_imax: i64,
) -> Option<ProtoCap> {
    cap_for_proto_req(ProtoCapReq {
        chgtype,
        adp_mw,
        cpa_mw,
        ufcs_cap_max,
        pps_cap_max,
        svooc_cap_max: 0,
        adapter_imax,
        ufcs_base_max: 0,
        pps_55w_unlock_active: false,
    })
}

pub fn cap_for_proto(env: &SysEnv, mut req: ProtoCapReq) -> Option<ProtoCap> {
    if req.chgtype == 15 {
        let (adapter_imax, ufcs_base_max) = read_ufcs_cap_voters(env);
        req.adapter_imax = adapter_imax;
        req.ufcs_base_max = ufcs_base_max;
    }
    cap_for_proto_req(req)
}
