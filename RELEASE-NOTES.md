# Ace6 充电模块 v1.1.11-ace6.22（单机型清理）

- 只保留 **一加 Ace 6 / PLQ110**：删除 PJZ110、PKJ110、PKR110、PLK110、PLP110、RMX5010、RMX5200 的规则文件。
- `devices.map` 仅保留 `PLQ110`、`OP6113L1`、`OP6113L1CN`、`ktm`、`ossi`；`cv.conf` 删除其他机型行。
- 继承 v1.1.10：协议/握手按协议区分（PD/QC USB 档位；UFCS/PPS/VOOC/SVOOC 协议功率）、`-oplus` 私有标识、输入/电池功率拆分、字段精简、中文状态。
- 仓库发布模拟通过（run `52543732570`）后转正式。
