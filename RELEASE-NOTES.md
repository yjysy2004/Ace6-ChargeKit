# Ace6 充电模块 v1.1.6-ace6.17（握手功率按档位显示）

- 新增 **握手功率**：按 `voltage_max`、`current_max`（并受 `input_current_limit` 约束）估算，实测 Redmi 120W 头 PD 档为 **9V/3A → 27W**；`cpa_power` 不再冒充握手功率。
- 保留 **CPA 上报功率** 单独一行（实测 18W），并保留 **输入功率/输入电压电流/输入限流/电池功率**。
- 复现：插拔 Redmi K70 Pro 120W 头后，dmesg `SourceCap[1]` 9V/3A、`max_pdo_current=3000`、`PD_PDO_ICL_VOTER=3000`，USB 8.64V×2.98A≈25.7W，但 `cpa_power=18000`。
- 含 v1.1.5 修复：R2 v1.0.4 去 `ace6_health` 后识别修复、输入限流显示修复。
- 仓库发布模拟通过（run `52535341786`）后转正式。
