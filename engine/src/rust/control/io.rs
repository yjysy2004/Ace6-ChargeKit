// SPDX-License-Identifier: GPL-2.0-only
// Thin sysfs/procfs I/O readers for control-layer kernel parameters and votable snapshots.
// Pure parsers and threshold math remain in zero-I/O `control/thresholds.rs`.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::config::Config;
use crate::control::proto::FastProto;
use crate::control::thresholds::{
    effective_temp_bounds_with_svooc, parse_kernel_safety_votes, parse_svooc_stat, parse_tfg_stat,
    parse_warm_stat, KernelSafetyParseResult, ProtoStatusVotes, SvoocStat, TempBounds, TfgStat,
    WarmStat,
};
use crate::device::DevicePolicy;
use crate::sys::{parse_ufcs_cap_voters, read_full, read_trimmed, SysEnv};

pub(crate) fn read_warm_stat(env: &SysEnv) -> Option<WarmStat> {
    let raw = read_trimmed(&env.cvchg_param_dir.join("warm_stat"))?;
    parse_warm_stat(&raw)
}

pub(crate) fn read_svooc_stat(env: &SysEnv) -> Option<SvoocStat> {
    let raw = read_trimmed(&env.cvchg_param_dir.join("svooc_stat"))?;
    parse_svooc_stat(&raw)
}

pub(crate) fn read_tfg_stat(env: &SysEnv) -> Option<TfgStat> {
    let raw = read_trimmed(&env.cvchg_param_dir.join("tfg_stat"))?;
    parse_tfg_stat(&raw)
}

pub(crate) fn read_effective_temp_bounds(
    env: &SysEnv,
    cfg: &Config,
    policy: &DevicePolicy,
    chgtype: Option<i64>,
) -> TempBounds {
    let ws = read_warm_stat(env);
    let svs = read_svooc_stat(env);
    effective_temp_bounds_with_svooc(cfg, policy, ws.as_ref(), svs.as_ref(), chgtype)
}

/// Read `<UFCS|PPS|VOOC>_CURR/status` once per tick and parse OEM safety voters
/// (plus UFCS `ADAPTER_IMAX_VOTER` & `BASE_MAX_VOTER`) from the same snapshot.
pub(crate) fn read_proto_status_votes(env: &SysEnv, chgtype: i64) -> ProtoStatusVotes {
    let Some(proto) = FastProto::from_chgtype(chgtype) else {
        return ProtoStatusVotes {
            adapter_imax: 0,
            ufcs_base_max: 0,
            kernel_safety: KernelSafetyParseResult {
                vote: None,
                malformed_lines: 0,
                node_missing: true,
            },
        };
    };
    let path = env.vot_dir.join(proto.votable_node()).join("status");
    match read_full(&path) {
        Some(content) => {
            let (adapter_imax, ufcs_base_max) = if proto == FastProto::Ufcs {
                parse_ufcs_cap_voters(&content)
            } else {
                (0, 0)
            };
            ProtoStatusVotes {
                adapter_imax,
                ufcs_base_max,
                kernel_safety: parse_kernel_safety_votes(&content),
            }
        }
        None => ProtoStatusVotes {
            adapter_imax: 0,
            ufcs_base_max: 0,
            kernel_safety: KernelSafetyParseResult {
                vote: None,
                malformed_lines: 0,
                node_missing: true,
            },
        },
    }
}

#[cfg(test)]
pub(crate) fn read_kernel_safety(env: &SysEnv, chgtype: i64) -> KernelSafetyParseResult {
    read_proto_status_votes(env, chgtype).kernel_safety
}

/// File metadata fingerprint `(mtime_sec, mtime_nsec, size)` for zero-cost config hot-reload.
pub(crate) fn file_meta_sig(path: &Path) -> Option<(i64, i64, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.mtime(), m.mtime_nsec(), m.len()))
}
