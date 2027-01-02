# NOTICE / 改版来源与许可说明

**本仓库自 2027-01-02 起整体按 GPL-2.0-only 发布**（根 `LICENSE`）。`engine/` 收编 `aapplle/op13-cvchg v2.6.0-beta.1`（GPL-2.0-only）；`battery-kit` / `charge-unthrottle` 上游仍无 LICENSE，保留原样与署名。

**本仓库是改版（二次适配），不是原创项目。** 本项目基于/包含以下来源；版权归各原作者所有，未获得上游作者背书。

## 1. SkyBlue997/oplus-battery-kit v1.0.3

https://github.com/SkyBlue997/oplus-battery-kit

- 提供 dtbo 规则引擎、安装/AVB 处理、原厂快照与救砖备份、WebUI、`obk` 工具与规则结构。
- 本仓库 `src/module/bin/obk` 现基于 battery-kit **v1.0.3** 源码（`src/*.c`，无 LICENSE 文件）用 zig 0.13.0 构建为 `aarch64-linux-musl` 静态二进制（152KB；SHA-256 `450378ce…`）；`profiles/auth_ufcs.bin`、`avb_key*.bin`、`nodes.conf` 等仍来自该上游。`common.rule` 已并入 v1.0.3 的 `ddrc` 改进（保持 `ddrc` 默认关闭），其余自定义保持；详见 `docs/upstream-merge-status-20270102.md`。
- 截至 2027-01-01 核对：该上游仓库 **没有 LICENSE 文件**。因此本项目未取得明示再分发许可；所有权利仍归原作者。本仓库只做了 PLQ110 适配、开关与修复。若原作者要求，会配合下架/调整。

## 2. benbaobaoshigemi/oplus-charge-unthrottle v2.1（fkhorae 增强）

https://github.com/benbaobaoshigemi/oplus-charge-unthrottle

- 提供 `/proc/oplus-votable` 运行时投票剥离的思路与初始实现；本仓库 `src/module/unthrottle/` 是在其基础上改写/扩展的版本。
- 该项目基于社区作者 **「石板上回荡的」的 fkhorae v1.0**。
- 截至 2027-01-01 核对：该上游仓库 **没有 LICENSE 文件**；权利归原作者。

## 3. aapplle/op13-cvchg（GPL-2.0-only，GPL 引擎 fork + 参考数据）

https://github.com/aapplle/op13-cvchg

- **GPL 引擎 fork（2027-01-02 起）**：`engine/` 收编该仓库 `v2.6.0-beta.1`（commit `4af2796`）的 GPL-2.0-only 源码与模块模板；上游版权/SPDX 保留，本 fork 在 `module.prop`、`Cargo.toml`/`sys.rs`、`src/cvchg.c`、`service.sh`、`customize.sh`、`README.md` 修改，并新增 `ACE6-FORK.md`、`bin/pdqc-watch.sh`，详见 [engine/ACE6-FORK.md](engine/ACE6-FORK.md)。Copyright (C) 2025-2026 aapplle；许可全文见 `engine/LICENSE`、根 `LICENSE`、`docs/licenses/GPL-2.0.txt`。引擎模块以独立 ZIP 发布，模块 ID 仍为 `cvchg`；ChargeKit dtbo 模块本身不内嵌 cvchg。
- **参考数据**：`docs/device-matrix-cvchg-v2.4.2-reference.md` 收录了该仓库 `v2.4.2` 的 59-SKU `BUILTIN_PROFILES` 表（commit `52838e6`，`src/rust/device.rs`）。该数据按 **GPL-2.0-only** 使用，Copyright (C) 2025-2026 aapplle；许可全文见 `docs/licenses/GPL-2.0.txt`。本仓库只对其做了整理/排版，并在表头注明来源、未逐机验证、非运行时数据库；不改变其许可。
- 上游 v2.4.3 已移除静态表；现行 HEAD 为 DT/sysfs 自标定。

最新版本对照（2027-01-02）：[docs/cvchg-vs-chargekit.md](docs/cvchg-vs-chargekit.md)，对照 cvchg 最新正式 `v2.5.0` / 预发布 `v2.6.0-beta.1` 与本仓库 `v1.4.4`（全功能 + Lite）；cvchg 同时已收编为 `engine/` GPL 引擎。

## 4. 其他参考

- OnePlusOSS 内核与设备树：`OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8750`（`oneplus/sm8750_b_16.0.0_ace_6`），仅作协议/充电实现参考，未包含其内核源码。
- 设备与内核实验记录另见 Ace6-Kernel-Lab 仓库文档。

## 许可状态

- 本仓库自 2027-01-02 起整体按 **GPL-2.0-only** 发布（根 `LICENSE`）；`engine/` 收编的 cvchg 为 GPL-2.0-only 衍生，保留上游版权、许可和源码。
- 第 1、2 项上游（`battery-kit`、`charge-unthrottle`）没有 LICENSE 文件，其代码/二进制仍按原样保留并署名；各自权利归原作者。如果上游作者对本改版或再分发有异议，本项目会配合调整或下架。
- 本仓库的 GPL-2.0-only 许可覆盖我们自己的代码与 `engine/` 的 GPL 衍生；不表示可以为无许可证的第三方内容重新授权。

This repository is an unofficial personal adaptation for OnePlus Ace 6 (PLQ110).
It is not endorsed by or affiliated with OnePlus, OPPO, or the upstream authors.
At the time of writing, oplus-battery-kit and oplus-charge-unthrottle had no LICENSE file.
This repository is released under GPL-2.0-only. A GPL-2.0-only fork of aapplle/op13-cvchg v2.6.0-beta.1 is included under engine/;
the upstream battery-kit and charge-unthrottle code remain without a LICENSE file and are retained with attribution as-is.
See NOTICE.md and engine/ACE6-FORK.md.
