// SPDX-License-Identifier: GPL-2.0-only
// Native big-endian Device Tree (`ddrc_strategy`) parser for OPlus silicon-carbon cells.
// Supports 4-band and 6-band temperature layouts, `<battery_type>` child precedence
// (ignoring top-level decoy tables), `ddrc_strategy_0/1`, 1x/10x ratio scales,
// `status = "disabled"` overlay filtering, and 16 structural anti-poison invariants.

use std::fs;
use std::path::{Path, PathBuf};

use crate::device::{dt_node_enabled, dt_path_enabled};
use crate::units::CellMv;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DdrcRow {
    pub cycle_thr: u32,
    pub vbat0_mv: u32, // shutdown voltage vote
    pub vbat1_mv: u32, // gauge termination voltage
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DtProbeError {
    /// Transient early-boot ambiguity: multiple `<battery_type>` DT children exist while
    /// `battery_type` sysfs is not ready yet. Callers must NOT negative-cache this error.
    AmbiguousBatteryType,
    Permanent(String),
}

impl DtProbeError {
    pub fn is_transient(&self) -> bool {
        matches!(self, DtProbeError::AmbiguousBatteryType)
    }
}

impl std::fmt::Display for DtProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DtProbeError::AmbiguousBatteryType => {
                f.write_str("ambiguous multiple battery_type nodes without battery_type sysfs")
            }
            DtProbeError::Permanent(msg) => f.write_str(msg),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtDdrcSpec {
    pub ddrc_dir: PathBuf,
    pub batt_node: String,
    pub is_top_level: bool,
    pub uv_thr_mv: Option<CellMv>,
    pub ratio_range: Vec<u32>,
    pub temp_range: Vec<i32>, // len 3 => 4 bands, len 5 => 6 bands
    pub fresh_vbat0_mv: CellMv,
    pub fresh_vbat1_mv: CellMv,
    pub table_min_v0_mv: CellMv,
    pub table_max_v0_mv: CellMv,
    pub dual_ddrc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DdrcEvalInput {
    pub counts: i64,
    pub cc: i64,
    pub cali: i64,
    pub temp_01c: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdrcEval {
    pub batt_node: String,
    pub ratio: i64,
    pub region: usize,
    pub region_name: &'static str,
    pub temp_idx: usize,
    pub temp_name: &'static str,
    pub vbat0_mv: CellMv,
    pub vbat1_mv: CellMv,
}

const RATIO_DIRS: [&str; 6] = [
    "strategy_ratio_range_min",
    "strategy_ratio_range_low",
    "strategy_ratio_range_mid_low",
    "strategy_ratio_range_mid",
    "strategy_ratio_range_mid_high",
    "strategy_ratio_range_high",
];

const TEMP_NAMES_4: [&str; 4] = [
    "strategy_temp_cold",
    "strategy_temp_cool",
    "strategy_temp_normal",
    "strategy_temp_warm",
];

const TEMP_NAMES_6: [&str; 6] = [
    "strategy_temp_0",
    "strategy_temp_1",
    "strategy_temp_2",
    "strategy_temp_3",
    "strategy_temp_4",
    "strategy_temp_5",
];

pub fn parse_be_u32_vec(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.is_empty() || bytes.len() % 4 != 0 || bytes.len() > 8192 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        out.push(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(out)
}

pub fn parse_be_i32_vec(bytes: &[u8]) -> Option<Vec<i32>> {
    if bytes.is_empty() || bytes.len() % 4 != 0 || bytes.len() > 8192 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        out.push(i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(out)
}

fn read_be_u32_vec(path: &Path) -> Option<Vec<u32>> {
    let bytes = fs::read(path).ok()?;
    parse_be_u32_vec(&bytes)
}

fn read_be_i32_vec(path: &Path) -> Option<Vec<i32>> {
    let bytes = fs::read(path).ok()?;
    parse_be_i32_vec(&bytes)
}

/// Parse and structurally validate a 16-byte-per-row DDRC strategy table.
/// Enforces: non-empty, 16B aligned, 1..=8 rows, first cycle_thr == 0,
/// monotonically non-decreasing cycle_thr, and all voltages in `[2000, 5000]` mV.
pub fn parse_ddrc_table(bytes: &[u8]) -> Result<Vec<DdrcRow>, String> {
    if bytes.is_empty() {
        return Err("empty".to_string());
    }
    if bytes.len() % 16 != 0 {
        return Err(format!("size={}", bytes.len()));
    }
    let rows = bytes.len() / 16;
    if !(1..=8).contains(&rows) {
        return Err(format!("rows={}", rows));
    }

    let mut out = Vec::with_capacity(rows);
    let mut prev_f0: Option<u32> = None;
    for (i, chunk) in bytes.chunks_exact(16).enumerate() {
        let f0 = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let v0 = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        let v1 = u32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);

        if !(2000..=5000).contains(&v0) || !(2000..=5000).contains(&v1) {
            return Err(format!("volt_range(v0={},v1={})", v0, v1));
        }
        if i == 0 {
            if f0 != 0 {
                return Err(format!("f0_base({})", f0));
            }
        } else if let Some(prev) = prev_f0 {
            if f0 < prev {
                return Err(format!("f0_order({}<{})", f0, prev));
            }
        }
        prev_f0 = Some(f0);
        out.push(DdrcRow {
            cycle_thr: f0,
            vbat0_mv: v0,
            vbat1_mv: v1,
        });
    }
    Ok(out)
}

fn dir_has_ddrc_descendant(dir: &Path) -> bool {
    if !dt_node_enabled(dir) {
        return false;
    }
    for sub in ["ddrc_strategy", "ddrc_strategy_0"] {
        let p = dir.join(sub);
        if p.is_dir() && dt_node_enabled(&p) {
            return true;
        }
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for ent in entries.flatten() {
        if !ent.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let child = ent.path();
        if !dt_node_enabled(&child) {
            continue;
        }
        for sub in ["ddrc_strategy", "ddrc_strategy_0"] {
            let p = child.join(sub);
            if p.is_dir() && dt_node_enabled(&p) {
                return true;
            }
        }
    }
    false
}

fn find_mms_gauge_recursive(dir: &Path, max_depth: usize) -> Option<PathBuf> {
    if !dt_node_enabled(dir) {
        return None;
    }
    if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
        if name.contains("mms_gauge") && dir_has_ddrc_descendant(dir) {
            return Some(dir.to_path_buf());
        }
    }
    if max_depth == 0 {
        return None;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return None;
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for p in dirs {
        if let Some(found) = find_mms_gauge_recursive(&p, max_depth - 1) {
            return Some(found);
        }
    }
    None
}

/// Locate an enabled `oplus,mms_gauge` Device Tree node with a `ddrc_strategy` descendant
/// under `dt_root` (Qualcomm & MediaTek).
pub fn locate_mms_gauge_dt_dir(dt_root: &Path) -> Option<PathBuf> {
    if !dt_root.is_dir() {
        return None;
    }
    for rel in [
        "soc/oplus,mms_gauge",
        "oplus,mms_gauge",
        "soc/oplus_chg/oplus,mms_gauge",
    ] {
        let cand = dt_root.join(rel);
        if cand.is_dir()
            && dt_node_enabled(&cand)
            && dt_path_enabled(dt_root, &cand)
            && dir_has_ddrc_descendant(&cand)
        {
            return Some(cand);
        }
    }
    find_mms_gauge_recursive(dt_root, 4)
}

fn is_safe_dt_child_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// Locate the authoritative `ddrc_strategy` directory under `mms_gauge_dt`.
///
/// Precedence (mirrors OEM `oplus_get_node_by_type` = `of_get_child_by_name` + parent fallback):
/// 1. `<mms_gauge>/<battery_type>/ddrc_strategy` (or `ddrc_strategy_0`) when `battery_type` matches;
///    avoids hitting top-level tables when a matching battery child exists.
/// 2. When `battery_type` is known but has no matching child, fall back to top-level
///    `<mms_gauge>/ddrc_strategy[_0]` if present (e.g. `RMX5200` mixed parent v2 + child v1 DTBO).
/// 3. If enabled battery child directories with `ddrc_strategy` exist:
///    - If `battery_type` is known (and no top-level fallback exists), fail closed (never guess).
///    - If `battery_type` is absent and >1 children exist, fail closed (`AmbiguousBatteryType`).
/// 4. Otherwise (no `<battery_type>` child), use `<mms_gauge>/ddrc_strategy`
///    (or `ddrc_strategy_0`).
pub fn locate_ddrc_dir(
    mms_gauge_dt: &Path,
    battery_type: Option<&str>,
) -> Result<(PathBuf, String, bool, bool), DtProbeError> {
    if !mms_gauge_dt.is_dir() || !dt_node_enabled(mms_gauge_dt) {
        return Err(DtProbeError::Permanent(format!(
            "mms_gauge DT dir missing or disabled: {}",
            mms_gauge_dt.display()
        )));
    }
    let bt = match battery_type.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(raw) => {
            if !is_safe_dt_child_name(raw) {
                return Err(DtProbeError::Permanent(format!(
                    "invalid battery_type path segment: {}",
                    raw
                )));
            }
            Some(raw)
        }
        None => None,
    };

    // 1. Exact battery_type child (mirrors `of_get_child_by_name(mms_gauge, battery_type)`),
    //    then parent `<mms_gauge>/ddrc_strategy[_0]` fallback (mirrors `oplus_get_node_by_type`
    //    returning parent node when child is absent, e.g. RMX5200 mixed parent v2 + child v1 DTBO).
    if let Some(b) = bt {
        let bdir = mms_gauge_dt.join(b);
        if bdir.is_dir() && dt_node_enabled(&bdir) {
            for sub_name in ["ddrc_strategy", "ddrc_strategy_0"] {
                let cand = bdir.join(sub_name);
                if cand.is_dir() && dt_node_enabled(&cand) {
                    let dual = bdir.join("ddrc_strategy_1").is_dir()
                        && dt_node_enabled(&bdir.join("ddrc_strategy_1"));
                    return Ok((cand, b.to_string(), false, dual));
                }
            }
        }
        if let Some((top, dual)) = find_top_level_ddrc(mms_gauge_dt) {
            return Ok((top, b.to_string(), true, dual));
        }
    }

    // 2. Scan enabled child directories for `<child>/ddrc_strategy[_0]`
    let mut child_candidates: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(mms_gauge_dt) {
        for ent in entries.flatten() {
            if !ent.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let p = ent.path();
            if !dt_node_enabled(&p) {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.starts_with("ddrc_strategy") {
                continue;
            }
            for sub_name in ["ddrc_strategy", "ddrc_strategy_0"] {
                let sub = p.join(sub_name);
                if sub.is_dir() && dt_node_enabled(&sub) {
                    child_candidates.push((name.clone(), sub));
                    break;
                }
            }
        }
    }
    child_candidates.sort_by(|a, b| a.0.cmp(&b.0));

    if !child_candidates.is_empty() {
        if let Some(b) = bt {
            let first = &child_candidates[0];
            if first.0 != b {
                return Err(DtProbeError::Permanent(format!(
                    "battery_type={} mismatches child node={}",
                    b, first.0
                )));
            }
        } else if child_candidates.len() > 1 {
            return Err(DtProbeError::AmbiguousBatteryType);
        }
        let (cname, cpath) = &child_candidates[0];
        let d1 = mms_gauge_dt.join(cname).join("ddrc_strategy_1");
        let dual = d1.is_dir() && dt_node_enabled(&d1);
        return Ok((cpath.clone(), cname.clone(), false, dual));
    }

    // 3. Top-level `<mms_gauge>/ddrc_strategy[_0]` fallback
    if let Some((top, dual)) = find_top_level_ddrc(mms_gauge_dt) {
        return Ok((top, bt.unwrap_or("default").to_string(), true, dual));
    }

    Err(DtProbeError::Permanent(format!(
        "no ddrc_strategy found under {}",
        mms_gauge_dt.display()
    )))
}

fn find_top_level_ddrc(mms_gauge_dt: &Path) -> Option<(PathBuf, bool)> {
    for sub_name in ["ddrc_strategy", "ddrc_strategy_0"] {
        let top = mms_gauge_dt.join(sub_name);
        if top.is_dir() && dt_node_enabled(&top) {
            let d1 = mms_gauge_dt.join("ddrc_strategy_1");
            let dual = d1.is_dir() && dt_node_enabled(&d1);
            return Some((top, dual));
        }
    }
    None
}

fn read_uv_thr_for_node(mms_gauge_dt: &Path, ddrc_dir: &Path) -> Option<CellMv> {
    let mut dirs = Vec::new();
    if let Some(parent) = ddrc_dir.parent() {
        dirs.push(parent.to_path_buf());
    }
    if !dirs.iter().any(|d| d == mms_gauge_dt) {
        dirs.push(mms_gauge_dt.to_path_buf());
    }
    for d in dirs {
        if let Some(vals) = read_be_u32_vec(&d.join("deep_spec,uv_thr")) {
            if let Some(&v) = vals.first() {
                if (2000..=4000).contains(&v) {
                    return Some(CellMv(v as i64));
                }
            }
        }
    }
    None
}

fn read_validated_ranges(ddrc_dir: &Path) -> Result<(Vec<u32>, Vec<i32>), String> {
    let ratio_range = read_be_u32_vec(&ddrc_dir.join("oplus,ratio_range"))
        .ok_or_else(|| "missing oplus,ratio_range".to_string())?;
    if ratio_range.len() != 5 {
        return Err(format!("ratio_range len={} (expected 5)", ratio_range.len()));
    }
    if ratio_range.windows(2).any(|w| w[0] > w[1]) {
        return Err(format!("non-monotonic ratio_range: {:?}", ratio_range));
    }

    let temp_range = read_be_i32_vec(&ddrc_dir.join("oplus,temp_range"))
        .ok_or_else(|| "missing oplus,temp_range".to_string())?;
    if temp_range.len() != 3 && temp_range.len() != 5 {
        return Err(format!(
            "temp_range len={} (expected 3 or 5)",
            temp_range.len()
        ));
    }
    if temp_range.windows(2).any(|w| w[0] > w[1]) {
        return Err(format!("non-monotonic temp_range: {:?}", temp_range));
    }
    Ok((ratio_range, temp_range))
}

/// Probe full DT DDRC metadata including fresh 0-cycle baseline voltages and min/max bounds.
pub fn probe_dt_spec(dt_root: &Path, battery_type: Option<&str>) -> Result<DtDdrcSpec, DtProbeError> {
    let mms_gauge_dt = locate_mms_gauge_dt_dir(dt_root).ok_or_else(|| {
        DtProbeError::Permanent(format!("mms_gauge DT dir missing under {}", dt_root.display()))
    })?;
    let (ddrc_dir, batt_node, is_top_level, dual_ddrc) =
        locate_ddrc_dir(&mms_gauge_dt, battery_type)?;

    let (ratio_range, temp_range) =
        read_validated_ranges(&ddrc_dir).map_err(DtProbeError::Permanent)?;

    let temp_names: &[&str] = if temp_range.len() == 5 {
        &TEMP_NAMES_6
    } else {
        &TEMP_NAMES_4
    };
    let room_temp_name = if temp_range.len() == 5 {
        "strategy_temp_4" // 20~35°C in 6-band layout [-100, 0, 100, 200, 350]
    } else {
        "strategy_temp_normal" // 10~35°C in 4-band layout [-50, 100, 350]
    };

    let min_dir = ddrc_dir.join(RATIO_DIRS[0]);
    let fresh_bytes = fs::read(min_dir.join(room_temp_name)).map_err(|_| {
        DtProbeError::Permanent(format!("missing fresh table {}/{}", RATIO_DIRS[0], room_temp_name))
    })?;
    let fresh_rows = parse_ddrc_table(&fresh_bytes).map_err(DtProbeError::Permanent)?;

    // Some tables have a 15-cycle break-in row at f0=0 slightly above f0=15 (e.g. OP13: 3100 -> 3000/3060).
    // Take the lowest baseline among rows with cycle_thr <= 15 as the true fresh 0-cycle baseline.
    let mut fresh_v0 = fresh_rows[0].vbat0_mv;
    let mut fresh_v1 = fresh_rows[0].vbat1_mv;
    for r in &fresh_rows {
        if r.cycle_thr <= 15 {
            fresh_v0 = fresh_v0.min(r.vbat0_mv);
            fresh_v1 = fresh_v1.min(r.vbat1_mv);
        }
    }

    let mut tmin_v0 = i64::MAX;
    let mut tmax_v0 = i64::MIN;
    for rdir in &RATIO_DIRS {
        let pdir = ddrc_dir.join(rdir);
        if !pdir.is_dir() {
            continue;
        }
        for tname in temp_names {
            if let Ok(b) = fs::read(pdir.join(tname)) {
                if let Ok(rows) = parse_ddrc_table(&b) {
                    for r in rows {
                        tmin_v0 = tmin_v0.min(r.vbat0_mv as i64);
                        tmax_v0 = tmax_v0.max(r.vbat0_mv as i64);
                    }
                }
            }
        }
    }
    if tmin_v0 == i64::MAX {
        tmin_v0 = fresh_v0 as i64;
        tmax_v0 = fresh_v0 as i64;
    }

    let uv_thr_mv = read_uv_thr_for_node(&mms_gauge_dt, &ddrc_dir);

    Ok(DtDdrcSpec {
        ddrc_dir,
        batt_node,
        is_top_level,
        uv_thr_mv,
        ratio_range,
        temp_range,
        fresh_vbat0_mv: CellMv(fresh_v0 as i64),
        fresh_vbat1_mv: CellMv(fresh_v1 as i64),
        table_min_v0_mv: CellMv(tmin_v0),
        table_max_v0_mv: CellMv(tmax_v0),
        dual_ddrc,
    })
}

/// Fast O(1) DDRC evaluation from a cached `ddrc_dir` (reads only range metadata + 1 table file,
/// avoiding recursive DT scans and 36-table full sweeps on hot status paths).
pub fn eval_ddrc_dir_fast(ddrc_dir: &Path, input: DdrcEvalInput) -> Result<DdrcEval, String> {
    let (ratio_range, temp_range) = read_validated_ranges(ddrc_dir)?;
    eval_ddrc_core(ddrc_dir, "cached", &ratio_range, &temp_range, input)
}

/// Evaluate a pre-probed `DtDdrcSpec` using exact `oplus_chg_v2` driver semantics.
pub fn eval_ddrc_with_spec(spec: &DtDdrcSpec, input: DdrcEvalInput) -> Result<DdrcEval, String> {
    eval_ddrc_core(
        &spec.ddrc_dir,
        &spec.batt_node,
        &spec.ratio_range,
        &spec.temp_range,
        input,
    )
}

fn eval_ddrc_core(
    ddrc_dir: &Path,
    batt_node: &str,
    ratio_range: &[u32],
    temp_range: &[i32],
    input: DdrcEvalInput,
) -> Result<DdrcEval, String> {
    if !(0..=1_000_000).contains(&input.counts) {
        return Err(format!("counts out of range: {}", input.counts));
    }
    if !(0..=1_000_000).contains(&input.cc) {
        return Err(format!("cc out of range: {}", input.cc));
    }
    if !(0..=10_000).contains(&input.cali) {
        return Err(format!("count_cali out of range: {}", input.cali));
    }

    let scale = if ratio_range.last().copied().unwrap_or(90) <= 15 {
        1i64
    } else {
        10i64
    };
    let ratio = if input.cc > 0 && input.cc < 5000 {
        (scale * input.counts) / input.cc
    } else {
        scale * input.counts
    };

    // b.hs (>=): ascend region for each threshold met
    let mut region = 0usize;
    for (i, &thr) in ratio_range.iter().enumerate() {
        if ratio >= thr as i64 {
            region = i + 1;
        }
    }
    let region = region.min(RATIO_DIRS.len() - 1);
    let region_name = RATIO_DIRS[region];

    // b.le (<=): first threshold >= temp selects band; missing temp falls back to room-temp band
    let temp_names: &[&str] = if temp_range.len() == 5 {
        &TEMP_NAMES_6
    } else {
        &TEMP_NAMES_4
    };
    let mut temp_idx = if temp_range.len() == 5 { 4 } else { 2 };
    if let Some(t) = input.temp_01c {
        temp_idx = temp_names.len() - 1;
        for (j, &thr) in temp_range.iter().enumerate() {
            if t <= thr as i64 {
                temp_idx = j;
                break;
            }
        }
    }
    let temp_name = temp_names[temp_idx];

    let table_path = ddrc_dir.join(region_name).join(temp_name);
    let bytes = fs::read(&table_path)
        .map_err(|_| format!("missing table {}/{}", region_name, temp_name))?;
    let rows = parse_ddrc_table(&bytes)?;

    let mut chosen = rows[0];
    for r in &rows {
        let thr = (r.cycle_thr as i64 - input.cali).max(0);
        if thr <= input.cc {
            chosen = *r;
        }
    }

    let v0 = chosen.vbat0_mv as i64;
    let v1 = chosen.vbat1_mv as i64;
    if !(2000..=3600).contains(&v0) {
        return Err(format!("result vbat0={} out of [2000,3600]", v0));
    }
    if !(2400..=3600).contains(&v1) {
        return Err(format!("result vbat1={} out of [2400,3600]", v1));
    }

    Ok(DdrcEval {
        batt_node: batt_node.to_string(),
        ratio,
        region,
        region_name,
        temp_idx,
        temp_name,
        vbat0_mv: CellMv(v0),
        vbat1_mv: CellMv(v1),
    })
}
