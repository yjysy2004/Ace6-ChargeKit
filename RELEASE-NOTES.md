# Ace6 充电模块 v1.1.9-ace6.20（OPPO 私有协议标识）

- 协议显示区分标准与 OPPO 私有/定制：
  - `UFCS-oplus`（OPLUS 认证 UFCS，高功率）、`UFCS`（普通 UFCS）
  - `VOOC-oplus`（经典 VOOC 20–25W 档）、`SVOOC-oplus`（SuperVOOC 40W+）
  - `PD`、`PPS`、`QC`、`DCP` 保持标准/通用标识
- 协议仍与握手档位合并在一行，例如 `SVOOC-oplus · 11V/11.0A · 120.0W`。
- 说明：检测基于 OPLUS 会话/`cpa_power` 分类，`cpa_power` 仍是静态分类值，不代表实际合同；实际看输入功率/限流。
- 仓库发布模拟通过（run `52541418303`）后转正式。
