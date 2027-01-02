// SPDX-License-Identifier: GPL-2.0-only
// Pure, deterministic Mode A1 shutdown-voltage unlock policy & decision engine.
// Mechanically enforced zero-I/O invariant by `src/build.sh` (`pure_files` gate).

use crate::units::CellMv;

/// Minimum single-cell voltage headroom (mV) above target/vendor shutdown threshold
/// required before raising or releasing `GAUGE_SHUTDOWN_VOLTAGE` (prevents 10s UV shutdown).
pub const UV_LOW_VBAT_GUARD_MARGIN_MV: i64 = 50;

/// Absolute lower bound for Mode A1 shutdown voltage (covers 2450 mV Si-C cells).
pub const UV_MIN_FLOOR_MV: i64 = 2450;

/// Lower floor permitted on early Si-C models whose DT `deep_spec,uv_thr` is conservatively 3000 mV.
pub const UV_EARLY_SILICON_FLOOR_MV: i64 = 2800;

/// Absolute upper bound for Mode A1 slider ceiling (mV).
pub const UV_MAX_CEIL_MV: i64 = 3300;

/// Compact cacheable DT DDRC probe summary (zero static per-SKU lookup tables).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DtDdrcSummary {
    pub has_ddrc: bool,
    pub uv_thr_mv: Option<CellMv>,
    pub fresh_vbat0_mv: Option<CellMv>,
    pub fresh_vbat1_mv: Option<CellMv>,
    /// Cached `ddrc_dir` path relative to `dt_root` (enables O(1) fallback evaluation without DT walks).
    pub ddrc_rel: String,
}

impl DtDdrcSummary {
    pub fn to_cache_line(&self) -> String {
        if !self.has_ddrc {
            return "has_ddrc=0\n".to_string();
        }
        format!(
            "has_ddrc=1 uv_thr={} fresh_v0={} fresh_v1={} ddrc_rel={}\n",
            self.uv_thr_mv.map(|v| v.0).unwrap_or(0),
            self.fresh_vbat0_mv.map(|v| v.0).unwrap_or(0),
            self.fresh_vbat1_mv.map(|v| v.0).unwrap_or(0),
            sanitize_single_line(&self.ddrc_rel),
        )
    }

    pub fn from_cache_line(raw: &str) -> Option<Self> {
        let mut seen_flag = false;
        let mut has_ddrc = false;
        let mut uv_thr = None;
        let mut fresh_v0 = None;
        let mut fresh_v1 = None;
        let mut ddrc_rel = String::new();

        for tok in raw.split_whitespace() {
            let Some((k, v)) = tok.split_once('=') else {
                continue;
            };
            if k == "ddrc_rel" {
                ddrc_rel = sanitize_single_line(v);
                continue;
            }
            let Ok(n) = v.parse::<i64>() else {
                continue;
            };
            match k {
                "has_ddrc" => {
                    seen_flag = true;
                    has_ddrc = n == 1;
                }
                "uv_thr" if (2000..=4000).contains(&n) => uv_thr = Some(CellMv(n)),
                "fresh_v0" if (2000..=3600).contains(&n) => fresh_v0 = Some(CellMv(n)),
                "fresh_v1" if (2400..=3600).contains(&n) => fresh_v1 = Some(CellMv(n)),
                _ => {}
            }
        }
        if !seen_flag {
            return None;
        }
        if !has_ddrc {
            return Some(Self::default());
        }
        if fresh_v0.is_none() || fresh_v1.is_none() {
            return None;
        }
        Some(Self {
            has_ddrc: true,
            uv_thr_mv: uv_thr,
            fresh_vbat0_mv: fresh_v0,
            fresh_vbat1_mv: fresh_v1,
            ddrc_rel,
        })
    }
}

/// Runtime DT-derived Mode A1 safe voltage bounds for the active silicon-carbon cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UvPolicy {
    pub uv_thr: CellMv,
    pub fresh_vbat0: CellMv,
    pub fresh_vbat1: CellMv,
    pub min_mv: CellMv,
    pub max_mv: CellMv,
    pub default_target: CellMv,
}

impl UvPolicy {
    /// Resolve effective shutdown target voltage from configured `UV_TARGET_MV` (`0` = auto).
    pub const fn resolve_target(self, configured_target_mv: i64) -> CellMv {
        if configured_target_mv == 0 {
            self.default_target
        } else {
            CellMv(configured_target_mv)
        }
    }

    pub const fn contains_mv(self, mv: CellMv) -> bool {
        mv.0 >= self.min_mv.0 && mv.0 <= self.max_mv.0
    }
}

/// Derive Mode A1 voltage policy purely from live DTBO `ddrc_strategy` metadata.
///
/// Verified against all 47 audited OPlus silicon-carbon SKUs (`uv_thr` -> `min_mv`):
/// - `2450 -> 2450`, `2500 -> 2500`, `2750 -> 2750`, `2800 -> 2800`, `3000 -> 2800`.
///
/// Auto `default_target` stays conservatively anchored to `uv_thr` (`<= fresh_v1`),
/// never dropping below DT-declared `deep_spec,uv_thr` without an explicit user target.
pub fn derive_uv_policy(summary: &DtDdrcSummary) -> Option<UvPolicy> {
    if !summary.has_ddrc {
        return None;
    }
    let fresh_v0 = summary.fresh_vbat0_mv?.0;
    let fresh_v1 = summary.fresh_vbat1_mv?.0;
    if !(2000..=3600).contains(&fresh_v0) || !(2400..=3600).contains(&fresh_v1) {
        return None;
    }
    let uv_thr = summary.uv_thr_mv.map(|v| v.0).unwrap_or(fresh_v0);
    if !(2000..=3600).contains(&uv_thr) {
        return None;
    }

    // Only permit the 2800mV early silicon-carbon floor when DT `uv_thr <= 3000`;
    // any future cell declaring `uv_thr > 3000` stays conservatively anchored to `uv_thr`.
    let min_mv = if uv_thr <= 3000 {
        uv_thr
            .min(UV_EARLY_SILICON_FLOOR_MV)
            .clamp(UV_MIN_FLOOR_MV, UV_EARLY_SILICON_FLOOR_MV)
    } else {
        uv_thr.clamp(UV_MIN_FLOOR_MV, UV_MAX_CEIL_MV)
    };
    let max_mv = fresh_v1
        .max(fresh_v0)
        .max(min_mv + 100)
        .clamp(min_mv, UV_MAX_CEIL_MV);
    let default_target = uv_thr.clamp(min_mv, max_mv);

    Some(UvPolicy {
        uv_thr: CellMv(uv_thr),
        fresh_vbat0: CellMv(fresh_v0),
        fresh_vbat1: CellMv(fresh_v1),
        min_mv: CellMv(min_mv),
        max_mv: CellMv(max_mv),
        default_target: CellMv(default_target),
    })
}

/// External standalone battery-unlock module conflict detection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UvConflict {
    #[default]
    None,
    Uvctl,
    Uv2800,
}

impl UvConflict {
    pub const fn as_str(self) -> &'static str {
        match self {
            UvConflict::None => "none",
            UvConflict::Uvctl => "uvctl",
            UvConflict::Uv2800 => "uv2800",
        }
    }
}

/// Fail-closed reason why Mode A1 is unavailable on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvUnsupportedReason {
    NoVotable,
    NoDdrcTable,
}

impl UvUnsupportedReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            UvUnsupportedReason::NoVotable => "no_votable",
            UvUnsupportedReason::NoDdrcTable => "no_ddrc_table",
        }
    }
}

/// Mutually exclusive capability state for Mode A1 shutdown voltage unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvCapState {
    Ready(UvPolicy),
    Conflict(UvConflict),
    Unsupported(UvUnsupportedReason),
}

impl UvCapState {
    pub const fn is_ready(self) -> bool {
        matches!(self, UvCapState::Ready(_))
    }

    pub const fn conflict(self) -> UvConflict {
        match self {
            UvCapState::Conflict(c) => c,
            _ => UvConflict::None,
        }
    }

    pub const fn policy(self) -> Option<UvPolicy> {
        match self {
            UvCapState::Ready(p) => Some(p),
            _ => None,
        }
    }

    pub const fn reason_str(self) -> &'static str {
        match self {
            UvCapState::Ready(_) => "none",
            UvCapState::Conflict(UvConflict::Uvctl) => "conflict_uvctl",
            UvCapState::Conflict(UvConflict::Uv2800) => "conflict_uv2800",
            UvCapState::Conflict(UvConflict::None) => "none",
            UvCapState::Unsupported(r) => r.as_str(),
        }
    }
}

/// User configuration slice for Mode A1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UvConfig {
    pub enable: bool,
    /// `0` = auto (`UvPolicy::default_target`), otherwise explicit target in mV.
    pub target_mv: i64,
    pub no_super_ps: bool,
}

/// Parsed fields from a single read of `/proc/oplus-votable/GAUGE_SHUTDOWN_VOLTAGE/status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UvStatusFields {
    pub effective_val: Option<i64>,
    pub deep_count_val: Option<i64>,
    pub spec_val: Option<i64>,
    /// Maximum vote among ALL enabled (`en=1`) non-`DEBUG_FORCE_CLIENT` voters in `[2000, 4500]` mV.
    pub max_vendor_val: Option<i64>,
}

/// Pure single-pass parser for `GAUGE_SHUTDOWN_VOLTAGE/status` (handles both real kernel
/// tab-separated format and comma-separated mock format, ignoring disabled voters `en=0`
/// and aggregating all active non-forced vendor voters for `Max`-votable accuracy).
pub fn parse_shutdown_status(content: &str) -> UvStatusFields {
    let mut out = UvStatusFields::default();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.split("effective=").nth(1) {
            for tok in rest.split(|c: char| c.is_ascii_whitespace() || c == ',') {
                if let Some(v) = tok.strip_prefix("v=") {
                    if let Ok(n) = v.parse::<i64>() {
                        out.effective_val = Some(n);
                    }
                }
            }
            continue;
        }
        let Some((_, after_vot)) = line.split_once(':') else {
            continue;
        };
        let Some((client_raw, body)) = after_vot.trim().split_once(':') else {
            continue;
        };
        let client = client_raw.trim();
        if client.is_empty() || client == "DEBUG_FORCE_CLIENT" {
            continue;
        }
        let mut enabled = false;
        let mut val: Option<i64> = None;
        for tok in body.split(|c: char| c.is_ascii_whitespace() || c == ',') {
            if tok == "en=1" {
                enabled = true;
            } else if let Some(v) = tok.strip_prefix("v=") {
                if let Ok(n) = v.parse::<i64>() {
                    val = Some(n);
                }
            }
        }
        if enabled {
            if let Some(n) = val {
                if (2000..=4500).contains(&n) {
                    out.max_vendor_val = Some(out.max_vendor_val.map_or(n, |cur| cur.max(n)));
                }
                if client == "DEEP_COUNT_VOTER" {
                    out.deep_count_val = Some(n);
                } else if client == "SPEC_VOTER" {
                    out.spec_val = Some(n);
                }
            }
        }
    }
    out
}

/// Single-snapshot observation of `GAUGE_SHUTDOWN_VOLTAGE`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UvVotableSnap {
    pub exists: bool,
    pub force_active: bool,
    pub force_val: i64,
    pub status: UvStatusFields,
}

impl UvVotableSnap {
    /// Vendor's live non-forced shutdown threshold (`Max` across all enabled non-force voters).
    pub fn vendor_shutdown_mv(&self) -> Option<CellMv> {
        self.status
            .max_vendor_val
            .or_else(|| {
                (!self.force_active)
                    .then_some(self.status.effective_val)
                    .flatten()
                    .filter(|&v| (2000..=4500).contains(&v))
            })
            .map(CellMv)
    }
}

/// Strictly verify an Android `/system/bin/service call` stdout/stderr payload.
///
/// Android `service call` exits with code 0 even when the remote Binder throws
/// `SecurityException` (whose UTF-16LE ASCII preview prints as `'S.e.c.u.r.i.t.y.E.x.c.e.p.t.i.o.n.'`,
/// which defeats naive `!contains("Exception")` checks). Checking that the very first 32-bit
/// hex word in the returned `Parcel(...)` equals `00000000` (`EX_NONE`) prevents false positives.
pub fn is_binder_parcel_ok(output: &str) -> bool {
    let Some(idx) = output.find("Parcel(") else {
        return false;
    };
    let prefix = &output[..idx];
    if prefix.contains("Transaction too large") || prefix.contains("Error:") {
        return false;
    }
    let rest = &output[idx + "Parcel(".len()..];
    let body = rest.split(')').next().unwrap_or(rest);
    for tok in body.split_whitespace() {
        if tok.starts_with('\'') {
            return false;
        }
        if tok.starts_with("0x") || tok.starts_with("0X") {
            if tok.ends_with(':') {
                continue;
            }
            return false;
        }
        if tok.len() == 8 && tok.bytes().all(|b| b.is_ascii_hexdigit()) {
            return tok == "00000000";
        }
        return false;
    }
    false
}

/// All external runtime observations injected into `decide_uv_hw`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UvObs {
    pub gauge_shutdown: UvVotableSnap,
    pub target_shutdown_exists: bool,
    pub target_shutdown_forced: bool,
    pub vbat_now: Option<CellMv>,
    pub vbat_uv: Option<CellMv>,
    pub orig_vbat0_dt: Option<CellMv>,
    pub policy_applied: bool,
}

/// Declarative desired hardware state reconciled idempotently by `uv_unlock::mod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesiredUvHw {
    /// Do not touch any shutdown votable or device policy (conflict, unsupported, or already clean).
    NoOp,
    /// Release Mode A1 shutdown votables and optionally restore `oplusdevicepolicy`.
    Disabled {
        clear_shutdown_votables: bool,
        restore_super_ps: bool,
    },
    /// Assert Mode A1 pure-userspace shutdown voltage override (zero chip write, zero `.ko`).
    ActiveA1 {
        target_mv: CellMv,
        no_super_ps: bool,
    },
}

/// Structured pure decision rejection reasons mapped directly to WebUI error codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvDecisionError {
    ConflictModule(UvConflict),
    Unsupported(UvUnsupportedReason),
    TargetOutOfRange {
        target: CellMv,
        min: CellMv,
        max: CellMv,
    },
    LowVoltage {
        vbat_now: CellMv,
        target_mv: CellMv,
        need_mv: CellMv,
    },
    VoltageUnavailable {
        target_mv: CellMv,
    },
}

impl UvDecisionError {
    pub const fn code(self) -> &'static str {
        match self {
            UvDecisionError::ConflictModule(_) => "uv_conflict_module",
            UvDecisionError::Unsupported(_) => "uv_unsupported_device",
            UvDecisionError::TargetOutOfRange { .. } => "uv_target_out_of_range",
            UvDecisionError::LowVoltage { .. } => "uv_low_voltage",
            UvDecisionError::VoltageUnavailable { .. } => "uv_voltage_unavailable",
        }
    }

    pub fn detail(self) -> String {
        match self {
            UvDecisionError::ConflictModule(c) => c.as_str().to_string(),
            UvDecisionError::Unsupported(r) => r.as_str().to_string(),
            UvDecisionError::TargetOutOfRange { target, min, max } => {
                format!("{}..{} (got {})", min.0, max.0, target.0)
            }
            UvDecisionError::LowVoltage {
                vbat_now,
                target_mv,
                need_mv,
            } => format!(
                "vbat={}mV<need={}mV(restore={}mV)",
                vbat_now.0, need_mv.0, target_mv.0
            ),
            UvDecisionError::VoltageUnavailable { target_mv } => {
                format!("vbat_unavailable(need>{}mV)", target_mv.0 + UV_LOW_VBAT_GUARD_MARGIN_MV)
            }
        }
    }
}

/// Pure decision function mapping `(capability, config, snapshot, allow_low_volt)` -> `DesiredUvHw`.
pub fn decide_uv_hw(
    cap: UvCapState,
    cfg: UvConfig,
    obs: &UvObs,
    allow_low_volt: bool,
) -> Result<DesiredUvHw, UvDecisionError> {
    let pol = match cap {
        UvCapState::Conflict(c) => {
            return if cfg.enable {
                Err(UvDecisionError::ConflictModule(c))
            } else {
                Ok(DesiredUvHw::NoOp)
            };
        }
        UvCapState::Unsupported(r) => {
            return if cfg.enable {
                Err(UvDecisionError::Unsupported(r))
            } else {
                Ok(DesiredUvHw::NoOp)
            };
        }
        UvCapState::Ready(p) => p,
    };

    if cfg.enable {
        let target = pol.resolve_target(cfg.target_mv);
        if !pol.contains_mv(target) {
            return Err(UvDecisionError::TargetOutOfRange {
                target,
                min: pol.min_mv,
                max: pol.max_mv,
            });
        }
        // Guard against raising an active shutdown threshold above current battery voltage (fail-closed if unreadable).
        if !allow_low_volt
            && obs.gauge_shutdown.force_active
            && target.0 > obs.gauge_shutdown.force_val
        {
            match obs.vbat_now {
                Some(vnow) => {
                    let need = CellMv(target.0 + UV_LOW_VBAT_GUARD_MARGIN_MV);
                    if vnow.0 < need.0 {
                        return Err(UvDecisionError::LowVoltage {
                            vbat_now: vnow,
                            target_mv: target,
                            need_mv: need,
                        });
                    }
                }
                None => {
                    return Err(UvDecisionError::VoltageUnavailable { target_mv: target });
                }
            }
        }
        return Ok(DesiredUvHw::ActiveA1 {
            target_mv: target,
            no_super_ps: cfg.no_super_ps,
        });
    }

    // Disabled branch
    let any_shutdown_forced = obs.gauge_shutdown.force_active || obs.target_shutdown_forced;
    if !any_shutdown_forced && !obs.policy_applied {
        return Ok(DesiredUvHw::NoOp);
    }

    if !allow_low_volt && obs.gauge_shutdown.force_active {
        let restore_thr = obs
            .gauge_shutdown
            .vendor_shutdown_mv()
            .or(obs.orig_vbat0_dt)
            .unwrap_or(pol.fresh_vbat0);
        if restore_thr.0 > obs.gauge_shutdown.force_val {
            match obs.vbat_now {
                Some(vnow) => {
                    let need = CellMv(restore_thr.0 + UV_LOW_VBAT_GUARD_MARGIN_MV);
                    if vnow.0 < need.0 {
                        return Err(UvDecisionError::LowVoltage {
                            vbat_now: vnow,
                            target_mv: restore_thr,
                            need_mv: need,
                        });
                    }
                }
                None => {
                    return Err(UvDecisionError::VoltageUnavailable {
                        target_mv: restore_thr,
                    });
                }
            }
        }
    }

    Ok(DesiredUvHw::Disabled {
        clear_shutdown_votables: any_shutdown_forced,
        restore_super_ps: obs.policy_applied,
    })
}

/// Original state of `/data/system/oplus_devicepolicy_data_customize.xml` before mutation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PolicyOrigState {
    #[default]
    None,
    Absent,
    Existed,
}

impl PolicyOrigState {
    pub const fn as_str(self) -> &'static str {
        match self {
            PolicyOrigState::None => "none",
            PolicyOrigState::Absent => "absent",
            PolicyOrigState::Existed => "existed",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "absent" => PolicyOrigState::Absent,
            "existed" => PolicyOrigState::Existed,
            _ => PolicyOrigState::None,
        }
    }
}

/// Minimal persisted state for `oplusdevicepolicy` restoration (`logs/.uv_policy_state`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UvPolicyState {
    pub orig: PolicyOrigState,
    pub applied: bool,
    pub last_warn: String,
}

impl UvPolicyState {
    pub fn is_clean(&self) -> bool {
        !self.applied && self.orig == PolicyOrigState::None && self.last_warn.is_empty()
    }

    pub fn parse_str(text: &str) -> Self {
        let mut st = Self::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim();
                match k.trim() {
                    "POLICY_ORIG" => st.orig = PolicyOrigState::from_str_loose(v),
                    "POLICY_APPLIED" => st.applied = v == "1",
                    "POLICY_WARN" => st.last_warn = sanitize_single_line(v),
                    _ => {}
                }
            }
        }
        st
    }

    pub fn serialize(&self) -> String {
        format!(
            "POLICY_ORIG={}\nPOLICY_APPLIED={}\nPOLICY_WARN={}\n",
            self.orig.as_str(),
            u8::from(self.applied),
            sanitize_single_line(&self.last_warn),
        )
    }
}

fn sanitize_single_line(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\n' && c != '\r' && !c.is_control())
        .take(120)
        .collect()
}
