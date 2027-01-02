<!-- SPDX-License-Identifier: GPL-2.0-only -->
<!-- Data derived from aapplle/op13-cvchg v2.4.2 (src/rust/device.rs, commit 52838e6),
     Copyright (C) 2025-2026 aapplle; GPL-2.0-only. Reformatted into markdown table;
     see ../licenses/GPL-2.0.txt. Not runtime data; unverified reference only. -->

# cvchg v2.4.2 机型参考矩阵（59 SKU，含 PLQ110）

> **不是运行时数据库。** 本表仅作调研 / QA 参考，不参与 ChargeKit 运行期查表；ChargeKit 仍是 PLQ110 专用、以本机 DT/sysfs 与规则为准。
> 最新版本与 ChargeKit 的完整对比（2027-01-02，cvchg `v2.5.0`/`v2.6.0-beta.1` 对 `v1.4.4`）：[cvchg-vs-chargekit.md](cvchg-vs-chargekit.md)。
>
> 来源：[aapplle/op13-cvchg v2.4.2](https://github.com/aapplle/op13-cvchg/blob/v2.4.2/src/rust/device.rs#L298-L371)（`src/rust/device.rs:298-371`，commit `52838e6`，GPL-2.0-only）。上游 v2.4.3 起已移除静态 `BUILTIN_PROFILES`，现行 HEAD 为运行期 DT/sysfs 自标定，且不含 PLQ110；如再分发本表请保留来源与 GPL-2.0 许可说明。
>
> 数据状态：旧表全部行标 `cal: true`，但上游文档说明实机基线只有一加 13（PJZ110），故本表在我们这里一律视为 `reference_unverified`。fixture `test_fixture_policy` 与旧表重叠 25 个 SKU 中有 5 个参数冲突（`PJX110`、`PLC110`、`PMB110`、`PMX110`、`PYB110`），不能拿来替换本表。
>
> PLQ110（一加 Ace 6）旧表参考值：Qcom / 2S / FV 4560 / pps_clamp 4480 / fsΔ 15 / UFCS 10950 / PPS 5000 / VOOC 120W / OVER_HIGH 510。注意这是我们**原厂 stock** 基线；Ace 6 当前参数保持不变（含 ChargeKit 的 PPS 10.95A 等，见 README），不要与本表的 stock 值混淆。其他机型当前不写入任何规则；以后扩展时只允许 QC/PD 与 PPS 55W，其余维持原厂。
>
> 完整 59 行审计底稿与 fixture 冲突明细见本次评估输出目录的 `cvchg-机型数据-可并清单-20270101.md`。

## 旧表全表（59 SKU）

| SKU | 名称 | SoC | 串 | FV | PPS clamp | fsΔ | UFCS cap | PPS cap | VOOC W | OVER_HIGH |
|---|---|---|---|---|---|---|---|---|---|---|
| PJZ110 | OnePlus 13 | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| CPH2653 | OnePlus 13 (Global) | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| CPH2655 | OnePlus 13 (NA) | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| PKR110 | OnePlus Ace 5 Pro | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 3000 | 100 | 510 |
| **PLQ110** | **OnePlus Ace 6** | Qcom | 2S | 4560 | 4480 | 15 | 10950 | 5000 | 120 | 510 |
| PKX110 | OnePlus 13T | Qcom | 1S | 4550 | 4480 | 15 | 7300 | 5000 | 80 | 510 |
| PKJ110 | OPPO Find X8 Ultra | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| PKU110 | OPPO Find X8 Ultra Sat | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| PKH110 | OPPO Find N5 | Qcom | 2S | 4520 | 4500 | 20 | 3000 | 5000 | 80 | 510 |
| PKH120 | OPPO Find N5 Sat | Qcom | 2S | 4520 | 4500 | 20 | 3000 | 5000 | 80 | 510 |
| OPD2409 | OPPO Pad 4 Pro | Qcom | 1S | 4485 | 4450 | 20 | 4000 | 5000 | 67 | 510 |
| OPD2413 | OnePlus Pad 2 Pro | Qcom | 1S | 4485 | 4450 | 20 | 4000 | 5000 | 67 | 510 |
| RMX5010 | realme GT7 Pro | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| RMX5090 | realme GT7 Pro Racing | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| RMX6699 | realme GT8 | Qcom | 2S | 4560 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| PKB110 | OPPO Find X8 | Mtk | 1S | 4500 | 4480 | 20 | 4000 | 5000 | 80 | 510 |
| PKC110 | OPPO Find X8 Pro | Mtk | 1S | 4500 | 4480 | 20 | 4000 | 5000 | 80 | 510 |
| PKC130 | OPPO Find X8 Pro Sat | Mtk | 1S | 4500 | 4480 | 20 | 4000 | 5000 | 80 | 510 |
| PKT110 | OPPO Find X8s | Mtk | 1S | 4540 | 4480 | 20 | 7300 | 5000 | 80 | 510 |
| PLB110 | OPPO Find X8s+ | Mtk | 1S | 4540 | 4480 | 20 | 7300 | 5000 | 80 | 510 |
| PLC110 | OnePlus Ace 5 Ultra | Mtk | 2S | 4560 | 4480 | 15 | 9100 | 3000 | 100 | 510 |
| RMX6688 | realme GT7 | Mtk | 1S | 4550 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| OPD2506 | OPPO Pad 5 | Mtk | 1S | 4540 | 4470 | 20 | 6100 | 5000 | 67 | 510 |
| OPD2601 | OPPO Pad 6 | Mtk | 1S | 4540 | 4470 | 20 | 6100 | 5000 | 67 | 510 |
| PMG110 | OPPO K15 Pro+ | Mtk | 1S | 4550 | 4480 | 15 | 9100 | 5000 | 100 | 510 |
| PMH110 | OPPO K15 Pro | Mtk | 1S | 4550 | 4480 | 15 | 7300 | 5000 | 80 | 510 |
| PNA110 | OPPO Find X10 E | Mtk | 1S | 4550 | 4530 | 15 | 7300 | 5000 | 80 | 510 |
| PLK110 | OnePlus 15 | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| CPH2745 | OnePlus 15 (Global) | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| CPH2747 | OnePlus 15 (NA) | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| PLZ110 | OnePlus 15T | Qcom | 1S | 4550 | 4530 | 15 | 9100 | 5000 | 100 | 510 |
| PLP110 | OPPO Find N6 | Qcom | 2S | 4560 | 4500 | 15 | 7300 | 5000 | 80 | 510 |
| PLP120 | OPPO Find N6 Sat | Qcom | 2S | 4560 | 4500 | 15 | 7300 | 5000 | 80 | 510 |
| PMA110 | OPPO Canoe 1S (PMA110) | Qcom | 1S | 4550 | 4530 | 15 | 9100 | 5000 | 100 | 510 |
| PMA120 | OPPO Canoe 1S (PMA120) | Qcom | 1S | 4550 | 4530 | 15 | 9100 | 5000 | 100 | 510 |
| PMS110 | Oplus Canoe 9000 (PMS) | Qcom | 1S | 4560 | 4550 | 15 | 9100 | 5000 | 100 | 510 |
| PYF110 | Oplus Canoe 9000 (PYF) | Qcom | 1S | 4560 | 4550 | 15 | 9100 | 5000 | 100 | 510 |
| OPD2511 | OPPO Pad 5 Pro | Qcom | 1S | 4550 | 4480 | 15 | 6100 | 5000 | 67 | 510 |
| OPD2513 | OnePlus Pad 3 Pro | Qcom | 1S | 4550 | 4480 | 15 | 6100 | 5000 | 67 | 510 |
| RMX5200 | realme GT8 Pro | Qcom | 2S | 4560 | 4480 | 15 | 10900 | 5000 | 120 | 510 |
| PLG110 | OPPO Find X9 Pro | Mtk | 1S | 4550 | 4480 | 15 | 7300 | 5000 | 80 | 500 |
| PLG120 | OPPO Find X9 Pro Sat | Mtk | 1S | 4550 | 4480 | 15 | 7300 | 5000 | 80 | 500 |
| PLJ110 | OPPO Find X9 | Mtk | 1S | 4550 | 4480 | 15 | 7300 | 5000 | 80 | 500 |
| PME110 | OPPO Find X9s Pro | Mtk | 1S | 4550 | 4530 | 15 | 7300 | 5000 | 80 | 500 |
| PMB110 | OnePlus Ace 6 Ultra | Mtk | 2S | 4560 | 4550 | 15 | 10950 | 5000 | 120 | 500 |
| PMW110 | OPPO Find X10 | Mtk | 1S | 4550 | 4530 | 15 | 7300 | 5000 | 80 | 510 |
| PYB110 | Oplus Art 2S (PYB110) | Qcom | 2S | 4560 | 4550 | 15 | 9100 | 5000 | 100 | 510 |
| PMX110 | OPPO Find X10 Pro Max | Mtk | 1S | 4550 | 4530 | 15 | 7300 | 5000 | 80 | 510 |
| PJD110 | OnePlus 12 | Qcom | 2S | 4470 | 4450 | 20 | 3000 | 3000 | 100 | 510 |
| PHY110 | OPPO Find X7 Ultra | Qcom | 2S | 4470 | 4450 | 20 | 3000 | 3000 | 100 | 510 |
| PJX110 | OnePlus Ace 3 Pro | Qcom | 2S | 4540 | 4450 | 20 | 3000 | 3000 | 100 | 510 |
| PKG110 | OnePlus Ace 5 | Qcom | 1S | 4550 | 4480 | 15 | 3000 | 5000 | 80 | 510 |
| RMX3800 | realme GT6 | Qcom | 2S | 4540 | 4450 | 20 | 3000 | 5000 | 120 | 510 |
| RMX3888 | realme GT5 Pro | Qcom | 2S | 4470 | 4450 | 20 | 3000 | 5000 | 100 | 510 |
| OPD2401 | OnePlus Pad Pro | Qcom | 1S | 4500 | 4450 | 20 | 3000 | 3000 | 67 | 510 |
| OPD2404 | OPPO Pad 3 Pro | Qcom | 1S | 4500 | 4450 | 20 | 3000 | 3000 | 67 | 510 |
| PHZ110 | OPPO Find X7 | Mtk | 2S | 4470 | 4450 | 20 | 3000 | 3000 | 100 | 510 |
| RMX5060 | realme Neo7 | Mtk | 1S | 4500 | 4470 | 20 | 4000 | 5000 | 80 | 510 |
| PLF110 | OnePlus Ace 5 Racing | Mtk | 1S | 4550 | 4470 | 15 | 7300 | 3000 | 80 | 510 |

## 建议

- 若以后把 ChargeKit 扩到多机型：按 `model / SoC / series / FV / pps_clamp / fsΔ / UFCS cap / PPS cap / VOOC W / over_high / 来源 / 验证状态` 自建 `device_matrix`；本表只作初值，必须逐机用 DT、vendor 模块和实机充电重新验证后再标 `verified`。
- 不要把本表接进 ChargeKit 的运行时判断；现有机型的 dtbo 规则、节点能力、保护阈值和温控仍需逐机适配。
- 当前运行期只支持 PLQ110；PLQ110 的最终真值以本机实测和 `engine-status.sh`/`/proc`/DT 为准。
