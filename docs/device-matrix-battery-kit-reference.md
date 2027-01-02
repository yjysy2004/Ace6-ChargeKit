# 上游参数表参考：oplus-battery-kit v1.0.2（8 机型 / 17 设备 ID）

> **上游更新（2027-01-02）**：上游已到 `v1.0.3`（`5caa46b`），`PLQ110.rule` 未变；本仓库已把 `obk` 升级为基于 v1.0.3 源码的静态构建，并并入 `common.rule` 的 `ddrc` 增强（`witness prop ==`、双电量计、`$uv-1`；`ddrc` 默认仍关闭）；详见 [upstream-merge-status-20270102.md](upstream-merge-status-20270102.md)。


> **仅供研究/参考，不是运行时数据库，也未获上游明示再分发许可。**
> 来源：[SkyBlue997/oplus-battery-kit](https://github.com/SkyBlue997/oplus-battery-kit) `v1.0.2`（`main @ 4a2b6e5`，2026-12-24），`module/profiles/` 与 `devices.map`。该仓库当前 **没有 LICENSE 文件**；本表是对其公开参数值的整理，版权/权利归原作者；若原作者要求会移除。
> 本仓库运行期仍只支持 PLQ110（Ace 6）；**Ace 6 当前参数保持不变**，本表不参与运行期；其他机型不得照抄。
> 名称/SoC/串联列来自 [cvchg v2.4.2 参考表](device-matrix-cvchg-v2.4.2-reference.md)（仅厂商级；battery-kit 不提供 SoC/串联）。`PKU110→PKR110` 的映射与公开资料冲突，先标为存疑、不采用。
> 详细底稿与逐项证据见输出目录的 `两上游仓库参数表-可并清单-20270101.md`。

## 1. 机型与别名（8 规则 / 17 设备 ID）

| SKU | 名称 | battery-kit 规则 | 别名（battery-kit） | 备注 |
|---|---|---|---|---|
| PJZ110 | OnePlus 13 | `PJZ110.rule` | CPH2649、CPH2649IN、CPH2653、CPH2653EEA、CPH2655 | 使用 `silicon_p_770` |
| PKJ110 | OPPO Find X8 Ultra | `PKJ110.rule` | — |  |
| PKR110 | OnePlus Ace 5 Pro | `PKR110.rule` | PKU110 ⚠ | PKU110 映射存疑（公开资料指向 Find X8 Ultra 卫星版） |
| PLK110 | OnePlus 15 | `PLK110.rule` | CPH2747 |  |
| PLP110 | OPPO Find N6 | `PLP110.rule` | PLP120、CPH2765 |  |
| PLQ110 | OnePlus Ace 6 | `PLQ110.rule` | — | **我们当前唯一运行期机型** |
| RMX5010 | realme GT7 Pro | `RMX5010.rule` | — | 唯一带 `[pdqc]`、`[soc_battery]` 的规则 |
| RMX5200 | realme GT8 Pro | `RMX5200.rule` | — |  |

unthrottle（`benbaobaoshigemi/oplus-charge-unthrottle`）**没有机型表**，只有通用 voter 节点/默认值；其 README 仅声明 PMA110 实机验证。

## 2. chg_boost 目标值（上游解锁目标，不是 stock，也不是当前 Ace 6 值）

| SKU | UFCS cap (mA) | PPS cap (mA) | CP 输入 (mA) | proto 标签（04/03/02/01/05，W） | PPS high_current |
|---|---|---|---|---|---|
| PJZ110 | 14600 | 6500 | — | 150/100/85/18/18 | 6500×6 |
| PKJ110 | 14600 | 6500 | — | 150/100/85/18/18 | 6500×6 |
| PKR110 | 14600 | 9000 | — | 150/100/100/18/18 | 9000×6 |
| PLK110 | 14600 | 6500 | — | 150/120/85/36/36 | 6500×6 |
| PLP110 | 10900 | 6500 | 10900 | 120/120/85/18/18 | 6500×6 |
| PLQ110 | 14600 | 6500 | 13700 | 150/120/85/36/36 | 6500×6 |
| RMX5010 | 14600 | 6500 | 15000 | 150/120/85/36/36 | 6500×6 |
| RMX5200 | 14600 | 6500 | 13700 | 150/120/85/36/36 | 6500×6 |

- 上游 `chg_boost` 是整段解锁：还改满电电压、温控、策略数组等；**不能拆出“其他机型只做 QC/PD + PPS 55W”的现成模板**。
- Ace 6 当前值（不得覆盖）：UFCS 10950、PPS 10950、PD/QC 27W；上游 PLQ110 target（14600/6500/36W、满电 4600/4610）与现值逐项冲突。
- 与 cvchg 参考对照：PPS 55W=5000mA@11V 是多数机型 stock；PKR110 stock 3000mA，唯一“需提升到 55W”的候选，但上游 target 是 9000mA、未给 5000 目标，需实测。
- 上游还提供的满电电压、batt_therm、功能段矩阵、cv.conf、nodes/voter 表见底稿报告；均仅作参考。

## 3. 使用边界

- 当前运行期只支持 PLQ110；**本表不写入任何机型规则**。
- 其他机型当前维持原厂；以后扩展时只允许 **QC/PD 与 PPS 55W**，其余（UFCS、PPS 大电流、满电电压、温控、策略表等）保持原厂。上游没有可直接用的“QC/PD + PPS55”通用规则；QC/PD 的 27W 模板目前只有我们 Ace 6 `pdqc_27w`，未在其他机型验证。
- 如果未来要支持别的机型，需要逐机核对 DT/节点/ABI、实机充电与温控，再决定是否新增规则；不能直接套用这张表。
