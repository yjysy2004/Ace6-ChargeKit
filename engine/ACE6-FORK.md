# Ace6 ChargeKit GPL 引擎（cvchg fork）

本目录是 **[aapplle/op13-cvchg](https://github.com/aapplle/op13-cvchg)** 最新预发布版 **`v2.6.0-beta.1`**（`versionCode=158`，`ko_abi=11`，上游提交 `4af2796`）的 GPL-2.0-only 整合 fork。

- 上游许可：GPL-2.0-only（见 `LICENSE`，Copyright (C) 2025-2026 aapplle；保留上游全部版权与许可声明）。
- 本仓库自 2027-01-02 起整体按 **GPL-2.0-only** 发布；`engine/` 为独立的 GPL 引擎源码，ChargeKit 的 dtbo 模块与它可以分开安装、按门禁二选一。
- 为什么收编：多机型、运行时读设备树/机型自动标定、最新连续 CC/CV 算法（统一最小值仲裁、`ActuatorPacer` 原厂节拍、闭环温控等）都来自 cvchg；ChargeKit 原有 dtbo 路线继续保留，两者由 ChargeKit 的 `cvchg_detect` 门禁协调。

## 本 fork 相对上游的改动

1. 整合层：
   - `产物/cvchg/module.prop`：名称/描述/Ace6 整合署名；版本 `v2.6.0-beta.1-ace6.1`（`versionCode=1581`）；移除上游 `updateJson`（避免被上游更新通道覆盖）；模块 ID 仍为 `cvchg`，ChargeKit 全功能版会自动识别 `/data/adb/modules/cvchg` 并让位。
   - `Cargo.toml`、`Cargo.lock`、`src/rust/sys.rs` 的模块版本同步为 `2.6.0-beta.1-ace6.1` / `v2.6.0-beta.1-ace6.1`。
   - 新增根仓库 `LICENSE`（GPL-2.0-only）、本说明与 `NOTICE.md` 收编署名。
2. Ace 6 PD/QC 27W（`pdqc_27w`，本仓库独有参数接进引擎内核模块）：
   - `src/cvchg.c` 新增 `pdqc_cap_ma`（默认 0；允许 0 或 800–5000，其他值 `-EINVAL`；按十进制解析）与 `pdqc_debug` 模块参数；`vote` kprobe 新增 `WIRED_ICL` / `SPEC_VOTER` 抬升：当 `pdqc_cap_ma>0`、`en=1`、原值 `>=800mA` 且小于目标时，把 `SPEC_VOTER` 原值改为目标 mA。
   - 看守存活保护：每次写入 `pdqc_cap_ma` 记录 `jiffies`；若超过 3 秒没有刷新，钩子按无效处理（失败安全），避免看守异常退出时残留抬升；写入超出 `0..5000` 的值直接 `-EINVAL`。
   - **只升不降、只改 SPEC_VOTER**：`COOL_DOWN_VOTER`、`BTB_TEMP_OVER_VOTER`、`HIDL_VOTER`、`STRATEGY_VOTER` 等安全/策略 voter 原样保留，由 `WIRED_ICL` 的 Min 投票继续裁决；`BOOST/BUCK` 的 500mA 过渡票（<800mA）不抬升。
   - 新增 `bin/pdqc-watch.sh` 与 `service.sh` 启动逻辑：等待 fork ko 参数与控制器锁（`logs/.cvchg.lock`）出现后再工作；从 OPLUS `battery_log_head/battery_log_content` 解析 `charge_type`（不是通用 power_supply 字符串节点），仅当 PD(6)/PD_DRP(7)/QC2(11)/QC3(12) 连续 2 次确认时写 `pdqc_cap_ma=3000`，离开 PD/QC 立即写 0；单实例 PID 文件、校验 PID 进程身份（防 PID 复用/陈旧 pidfile 阻塞）、模块 `disable/remove` 或控制器锁消失时退出并写 0；**默认只对 Ace 6（PLQ110/OP6113L1/ktm/ossi）开启**，其他机型默认关闭，可用 `/data/adb/modules/cvchg/pdqc_27w`（`1`/`0`）覆盖，升级安装会保留该文件。
   - `pdqc_cap_ma` 已加入 Rust `clear_kernel_hooks_opts` 清理清单；FAILSAFE/释放/卸载路径会清 0。
   - 目标 3000mA 等价于 Ace 6 原厂 DT 的 `pd-iclmax-ma/qc-iclmax-ma=2000` + `input-power-mw[PD/QC]=18000` → 我们的 `pdqc_27w`：`3000` + `27000`（原厂快照解码值已核对）。
3. 未改动：`src/rust/control/*`、`uv_unlock/*`、`abi/`、`tools/`、`产物/cvchg/webroot/**`、`customize.sh`、`post-fs-data.sh`、`uninstall.sh`；上游 `v2.6.0-beta.1` 的控制算法与安全逻辑保持原样。

## 运行能力（继承上游 v2.6.0-beta.1）

- 多机型：欧加系 Qualcomm / MediaTek（`oplus_chg_v2` + `/proc/oplus-votable`）；**运行时读取设备树/机型与 sysfs 自动标定**，不依赖静态机型表。
- 5 世代 GKI KMI 内核模块：`6.6-android15-8-4k`、`6.12-android16-5-4k`、`6.12-android16-6-4k` 为正式；`6.1-android14-11-4k`、`6.18-android17-5-4k` 为实验性；按 `osrelease` 自动路由，缺失时降级纯用户态。
- 不写分区、不改 dtbo、不替换 `oplus_chg_v2.ko`；支持伪回锁、越狱临时 root、KernelSU / APatch / Magisk / Kitsune。
- 充电控制：UFCS/SVOOC/PPS 连续 CC/CV、统一最小值仲裁、原厂节拍、30s 滑窗 PI 温控、旁路（PLC）让渡、Mode A1 关机电压解容、`PPS_55W_UNLOCK`、`T_FG` 保护、4 协议握手详情、CSV 曲线、脱敏诊断包、`updateJson`（本 fork 已移除）。

## 与 ChargeKit 的关系

- 同时安装本引擎（ID `cvchg`）时：**ChargeKit 全功能版**检测到 `/data/adb/modules/cvchg` → `ENGINE=kernel`、不写 dtbo、不启动 unthrottle/cv_daemon，由本引擎接管；**ChargeKit Lite** 不检测 cvchg，禁止与本引擎同装。
- 切换前先把 ChargeKit 写过的 dtbo 还原为原厂，再卸载/停用 ChargeKit；只保留一个引擎。
- 本引擎默认参数不等于 ChargeKit 的 Ace 6 参数（本引擎 PD/QC 交还原厂、PPS 默认 5000mA 等）；要我们那套 PD/QC 27W、UFCS 120W、PPS 10.95A 时请留在 ChargeKit dtbo 路线，或等后续在引擎上做 Ace 6 参数适配。

## 二进制与构建

本 fork 的发布引擎 ZIP 由本仓库源码构建：`.github/workflows/engine-build.yml` 构建 Rust `bin/cvchg`（aarch64-musl）与 5 个 KMI `bin/ko/*.ko`；CI 以 `ENGINE_RUST_BIN` + `ENGINE_KO_DIR` 交给 `build-engine.sh` 打包。由于 PD/QC 27W 是内核钩子，**必须使用本 fork 构建的 `cvchg.ko`**，不能用上游 `v2.6.0-beta.1` 的 ko（上游没有 `pdqc_cap_ma`）。`build-engine.sh` 因此已移除上游二进制兜底：缺少 `ENGINE_RUST_BIN`/`ENGINE_KO_DIR` 会直接报错。发布 ZIP 内附 `LICENSE`、`NOTICE.md`、`licenses/GPL-2.0.txt`；源码 ZIP 含 `engine/`、根 `build-engine.sh`、`.github/workflows/engine-build.yml` 与不变量测试。上游不把二进制入库，本仓库也不提交可执行二进制；源码在 `engine/src/`、`engine/abi/` 等目录完整保留，满足 GPL 对应源码要求。

上游仓库：<https://github.com/aapplle/op13-cvchg>（GPL-2.0-only）
