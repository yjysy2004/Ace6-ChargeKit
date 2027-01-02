# NOTICE / 改版来源与许可说明

**本仓库是改版（二次适配），不是原创项目。** 本项目基于/包含以下来源；版权归各原作者所有，未获得上游作者背书。

## 1. SkyBlue997/oplus-battery-kit v1.0.2

https://github.com/SkyBlue997/oplus-battery-kit

- 提供 dtbo 规则引擎、安装/AVB 处理、原厂快照与救砖备份、WebUI、`obk` 工具与规则结构。
- 本仓库 `src/module/bin/obk` 与 battery-kit v1.0.2 release 中的同名二进制逐字节相同（SHA-256 `f735fd6b…`，148,536 字节）；`profiles/auth_ufcs.bin`、`avb_key*.bin`、`nodes.conf` 等也来自该上游。
- 截至 2027-01-01 核对：该上游仓库 **没有 LICENSE 文件**。因此本项目未取得明示再分发许可；所有权利仍归原作者。本仓库只做了 PLQ110 适配、开关与修复。若原作者要求，会配合下架/调整。

## 2. benbaobaoshigemi/oplus-charge-unthrottle v2.1（fkhorae 增强）

https://github.com/benbaobaoshigemi/oplus-charge-unthrottle

- 提供 `/proc/oplus-votable` 运行时投票剥离的思路与初始实现；本仓库 `src/module/unthrottle/` 是在其基础上改写/扩展的版本。
- 该项目基于社区作者 **「石板上回荡的」的 fkhorae v1.0**。
- 截至 2027-01-01 核对：该上游仓库 **没有 LICENSE 文件**；权利归原作者。

## 3. aapplle/op13-cvchg（GPL-2.0-only，外部引擎 + 参考数据）

https://github.com/aapplle/op13-cvchg

- **未并入代码**：本仓库没有复制其 Rust/C/内核模块或二进制；它仅作为**外部可选内核引擎 cvchg** 被检测与让位（`bin/engine-status.sh`、`lib/env.sh` 等为独立 shell 实现）。
- **参考数据**：`docs/device-matrix-cvchg-v2.4.2-reference.md` 收录了该仓库 `v2.4.2` 的 59-SKU `BUILTIN_PROFILES` 表（commit `52838e6`，`src/rust/device.rs`）。该数据按 **GPL-2.0-only** 使用，Copyright (C) 2025-2026 aapplle；许可全文见 `docs/licenses/GPL-2.0.txt`。本仓库只对其做了整理/排版，并在表头注明来源、未逐机验证、非运行时数据库；不改变其许可。
- 上游 v2.4.3 已移除静态表；现行 HEAD 为 DT/sysfs 自标定。

最新版本对照（2027-01-02）：[docs/cvchg-vs-chargekit.md](docs/cvchg-vs-chargekit.md)，对照 cvchg 最新正式 `v2.5.0` / 预发布 `v2.6.0-beta.1` 与本仓库 `v1.4.4`（全功能 + Lite）；仅作事实对比与场景建议，未并入 cvchg 代码。

## 4. 其他参考

- OnePlusOSS 内核与设备树：`OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8750`（`oneplus/sm8750_b_16.0.0_ace_6`），仅作协议/充电实现参考，未包含其内核源码。
- 设备与内核实验记录另见 Ace6-Kernel-Lab 仓库文档。

## 许可状态

- 本仓库自身没有整体 LICENSE；这**不代表**可以复制上面第 1、2 项代码/二进制。
- 第 1、2 项上游没有 LICENSE；第 3 项为 **GPL-2.0-only**，仅其参考数据文件及 `docs/licenses/GPL-2.0.txt` 受该许可约束。
- 如果上游作者对本改版或再分发有异议，请提出，本项目会配合调整或下架。

This repository is an unofficial personal adaptation for OnePlus Ace 6 (PLQ110).
It is not endorsed by or affiliated with OnePlus, OPPO, or the upstream authors.
At the time of writing, oplus-battery-kit and oplus-charge-unthrottle had no LICENSE file.
op13-cvchg is GPL-2.0-only; only its reference table is used here (see docs/licenses/GPL-2.0.txt),
and no cvchg code or kernel module is included in this repository.
