# Ace6 ChargeKit GPL 引擎 v2.6.0-beta.1-ace6.1（cvchg fork）

上游基线：aapplle/op13-cvchg `v2.6.0-beta.1`（commit `4af2796`，GPL-2.0-only，`versionCode=158`，`ko_abi=10`）。
本 fork 由 `Ace6-ChargeKit` 仓库 `engine/` 源码构建（Rust 静态 `bin/cvchg`；当前发布包含 6.6/6.12-5/6.12-6/6.18 四个 KMI `ko`，6.1 因 runner 依赖安装阻塞未编出，缺省降级纯用户态），模块 ID 仍为 `cvchg`，许可 GPL-2.0-only。

## 继承上游 v2.6.0-beta.1

- 多机型：欧加系 Qualcomm / MediaTek（`oplus_chg_v2` + `/proc/oplus-votable`）；运行时读取设备树/机型与 sysfs 自动标定，不依赖静态机型表。
- 5 世代 GKI KMI：`6.6-android15-8-4k`、`6.12-android16-5-4k`、`6.12-android16-6-4k` 为正式；`6.1-android14-11-4k`、`6.18-android17-5-4k` 为实验性；按 `osrelease` 自动路由，缺失时降级纯用户态。
- 不写分区、不改 dtbo、不替换 `oplus_chg_v2.ko`；支持伪回锁、越狱临时 root、KernelSU / APatch / Magisk / Kitsune。
- UFCS/SVOOC/PPS 连续 CC/CV、统一最小值仲裁、原厂节拍、30s 滑窗 PI 温控、旁路（PLC）让渡、Mode A1 关机电压解容、`PPS_55W_UNLOCK`、`T_FG` 保护、4 协议握手详情、CSV 曲线、脱敏诊断包。

## 本 fork 新增/修改

- **Ace 6 PD/QC 27W（`pdqc_27w`）接进内核模块**：
  - 新增 `pdqc_cap_ma` 模块参数（0 = 关，800–5000 mA）与 `pdqc_debug`；`vote` kprobe 对 `WIRED_ICL` 的 `SPEC_VOTER` 抬升（原厂快照：`pd/qc-iclmax=2000`、`input-power-mw[PD/QC]=18000` → 目标 3000mA/27000mW）。
  - 只抬 `SPEC_VOTER` 且只升不降；`COOL_DOWN_VOTER`、`BTB_TEMP_OVER_VOTER`、`HIDL_VOTER` 等安全/策略票保持，由 `WIRED_ICL` 的 Min 投票继续裁决；BOOST/BUCK 过渡期 500mA 不抬升。
  - 看守 `bin/pdqc-watch.sh` 等待 ko 参数与控制器锁出现后工作，从 OPLUS `battery_log_head/content` 解析 `charge_type`；仅 PD(6)/PD_DRP(7)/QC2(11)/QC3(12) 连续 2 次确认时写 3000，离开立即写 0；0.25s 轮询、单实例 PID（校验进程身份）、模块 disable/remove 或控制器停止时退出写 0；内核 3 秒未刷新自动失效；`service.sh` 的机型识别回退已修。
  - 默认只对 Ace 6（PLQ110/OP6113L1/ktm/ossi）开启，其他机型默认关闭；`/data/adb/modules/cvchg/pdqc_27w`（1/0）可覆盖，升级安装保留该文件；`pdqc_cap_ma` 已加入引擎清理清单。
  - **`ko_abi` 升至 11**：新增参数与钩子契约变更，确保旧 ko（ko_abi=10）会被热替换为 fork 构建的 ko。
- 模块版本 `v2.6.0-beta.1-ace6.1`（`versionCode=1581`）；移除上游 `updateJson`；名称/描述/署名更新；根仓库整体 GPL-2.0-only。
- 未改上游 `src/rust/control/*`、`uv_unlock/*` 控制算法与安全逻辑；Rust 版本常量同步为 `v2.6.0-beta.1-ace6.1`。

## 升级与验证提示

- **必须使用本 fork 构建的 `cvchg.ko`**（含 `pdqc_cap_ma`，ko_abi=11），不能用上游 v2.6.0-beta.1 的 ko；`build-engine.sh` 已移除上游二进制兜底；刷入后完整重启。
- 检查：`cat /sys/module/cvchg/parameters/ko_abi` 应为 `11`；`cat /sys/module/cvchg/parameters/pdqc_cap_ma` 在 PD/QC 充电时应为 `3000`，其他协议应回到 `0`。
- 与 ChargeKit 关系：同时装 ChargeKit 全功能版时，ChargeKit 检测到 `/data/adb/modules/cvchg` 会进入 kernel 模式并让位；**ChargeKit Lite 禁止与本引擎同装**；切换前先还原 dtbo。
- 本 fork 未在真机验收 PD/QC 27W 的持续功率/温控/多协议切换；需要实机验证后再扩大默认开启机型。
