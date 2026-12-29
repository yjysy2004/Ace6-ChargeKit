# Ace6 充电模块 v1.1.10-ace6.21（握手功率按协议区分）

- **握手功率修正**：
  - `PD` / `QC`：按 USB PDO（`voltage_max/current_max`）和输入限流估算；
  - `UFCS` / `PPS` / `VOOC` / `SVOOC`：按 OPLUS 协议功率（`cpa_power`）；VOOC/UFCS 的 USB 侧只有约 10V/2A，不能用 USB 算。
- 协议标识：`UFCS-oplus`、`VOOC-oplus`、`SVOOC-oplus` 为 OPPO 私有/定制；`UFCS/PPS/PD/QC/DCP` 为通用。
- 合并显示例如：`PD · 9V/3.0A · 27.0W`、`SVOOC-oplus · 120.0W`。
- 进一步精简：输入功率 + 输入电压/电流合并为一行“输入”；去掉与充电状态重复的“充电器”行；保留 v1.1.8/v1.1.9 的中文状态、单位修复、输入/电池功率拆分。
- 仓库发布模拟通过（run `52541962563`）后转正式。
