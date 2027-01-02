> **范围说明（2027-01-02）**：master 已明确 Ace 6 不再参与评估；真机验收暂缓，当前以 GitHub Actions 主机模拟（`acceptance-sim.yml`）为准。以下清单保留作备查，其他机型的 PD/QC 目标由看守动态读取原厂 `SPEC_VOTER`（不依赖 Ace 6 数值）。

# 真机验收清单（2027-01-02，v1.4.8 / 引擎 v2.6.0-beta.1-ace6.1）

> 仅执行轻量只读命令；不要求手机解包/编译。刷前先备份 dtbo 与 boot；测试结束按 §6 回滚。

## 0. 前置记录

```sh
uname -r
getprop ro.build.version.incremental
tr ' ' '\n' < /proc/cmdline | grep -E 'verifiedbootstate|flash.locked|vbmeta.device_state'
grep -E '^(id|version|versionCode)=' /data/adb/modules/ace6_charge_kit/module.prop 2>/dev/null
grep -E '^(id|version|versionCode)=' /data/adb/modules/cvchg/module.prop 2>/dev/null
sh /data/adb/modules/ace6_charge_kit/bin/engine-status.sh 2>/dev/null
```

记录：BL 状态（cmdline）、Root 管理器（FinaSU/KSU/APatch/Magisk）、当前内核（stock/uwu/R2）、`engine.env` 的 12 键。

## 1. 纯 dtbo 路径（不装引擎 / 引擎禁用）

1. 备份 dtbo；安装 `Ace6-ChargeKit-v1.4.8-ace6.53.zip`（全功能），重启。
2. WebUI「功能」应用 `PD/QC 27W` + `UFCS 120W/PPS 10.95A`（或确认默认配置），重启。
3. 验证 dtbo 已写入：`obk prof list`（读分区）显示对应段“已写入”；`cat /sys/firmware/devicetree/base/soc/oplus,wired/oplus_spec,pd-iclmax-ma` 等 4 字节大端值应为 3000（原厂 2000）。
4. PD 充电器（9V）充电：`cat /proc/oplus-votable/WIRED_ICL/status`，有效值应达 **3000mA**（若 COOL_DOWN 等票压低则记录）；`dmesg` 无异常。
5. WebUI「还原为原厂」→ `dtbo-guard` 校验 exact，重启后与原厂一致。

## 2. 内置引擎路径（越狱/临时 root、不写分区）

1. 确认 ChargeKit 未写 dtbo（已还原）或未安装 ChargeKit。
2. 安装完整版 `Ace6-ChargeKit-v1.5.0-ace6.63.zip`（内置 GPL 引擎；旧版可装独立引擎包），完整重启。越狱/临时 root 下安装器与服务会自动走内置引擎、不写 dtbo。
3. 验证：
   ```sh
   cat /sys/module/cvchg/parameters/ko_abi            # 11
   cat /sys/module/cvchg/parameters/pdqc_cap_ma      # PD/QC 充电时应为 3000，其余 0
   grep -E 'tv_|charge_type' /sys/class/power_supply/battery/charge_type 2>/dev/null
   head -1 /sys/class/oplus_chg/battery/battery_log_head; head -1 /sys/class/oplus_chg/battery/battery_log_content
   dmesg | grep -iE 'cvchg|hmbird|sched' | tail -30
   ```
4. PD/QC 9V 下 `WIRED_ICL/status` 的 `SPEC_VOTER` 应从 2000 抬到 3000；COOL_DOWN/BTB_TEMP 等既有票仍在且按 Min 生效。
5. 切 UFCS/PPS/SVOOC：`pdqc_cap_ma` 应回 0；cvchg 连续恒压/温控工作；`/data/adb/modules/cvchg/logs/cvchg.log` 无 fatal。
6. 关闭 `pdqc_27w`（`echo 0 > /data/adb/modules/cvchg/pdqc_27w; reboot`），PD/QC 应回原厂 2000mA；删除该文件恢复默认。
7. 卸引擎：管理器卸载 + 重启；确认 `/sys/module/cvchg` 消失、`WIRED_ICL` 无强制残留。

## 3. 引擎已安装但未运行 → dtbo 回退（v1.4.8 新）

模拟：安装引擎 ZIP 后**不重启**，或 `chmod -x /data/adb/modules/cvchg/service.sh` 后重启，使模块目录存在但 ko/控制器未运行。
1. 安装/应用全功能 ChargeKit；`engine-status.sh` 应为 `ENGINE=dtbo`、`CVCHG_STATE=installed`、`DTBO_WRITE_ALLOWED=1`。
2. dtbo 规则可写入；PD/QC 27W 生效（走分区，不依赖 cvchg ko）。
3. 恢复 `chmod +x service.sh` / 重启使引擎运行：ChargeKit 全功能应转为 `ENGINE=kernel` 让位；unthrottle 5s 内释放；若此前写过 dtbo，按 §6 先还原 dtbo 再让引擎接管（避免静态规则与动态控制叠加）。
4. 测试引擎时务必确认 `/data/adb/modules/cvchg/logs/.cvchg.lock` 出现前后 `engine-status.sh` 的变化。

## 4. 引擎运行中 + 全功能 / Lite

- 全功能：检测到 running 后 `ENGINE=kernel`；不写 dtbo、不启动 unthrottle/cv_daemon；WebUI 门禁全灰并显示原因。
- Lite：检测到 cvchg（installed/running）应拒绝安装/停用；安装后若再装引擎，Lite 服务应跳过。
- 不要同时运行 ChargeKit unthrottle 与 cvchg。

## 5. 越狱/临时 root

- 用完整版（内置引擎，自动识别越狱/临时 root 并禁止写 dtbo）；确认引擎 `customize.sh` 不校验 BL、`service.sh` 正常加载 5 KMI；`Engine` 的 PD/QC 27W 是否需关闭：`pdqc_27w=0`（越狱下如不想用内核钩子）。
- 全功能 ChargeKit 在 JAILBREAK=1 时让位；Lite 拒绝安装；记录结果。

## 6. 回滚

1. 先把 dtbo 还原为原厂（ChargeKit WebUI「还原为原厂」，或 fastboot 刷回备份/官方包）。
2. 停用并卸载 cvchg（引擎）与 ChargeKit；重启。
3. 确认 `/sys/module/cvchg` 不存在、`/proc/oplus-votable/WIRED_ICL/status` 无 `force_active=1` 残留、dtbo 与备份 SHA 一致。

## 7. 验收判定

| 项 | 通过标准 |
|---|---|
| dtbo 应用/还原 | `PD/QC` 4 字节值 2000→3000，还原后逐项回原厂 |
| 引擎纯路径 | `ko_abi=11`；PD/QC 时 `pdqc_cap_ma=3000` 且 `SPEC_VOTER` 抬升；非 PD/QC 回 0 |
| 回退 | installed 未运行时 `ENGINE=dtbo` 且可写；运行后让位 |
| 无残留 | 卸载/还原后无 forced voter、无 dtbo 改动、无 ko 残留 |
| 稳定性 | 连续 PD/QC、协议切换、拔插、息屏 >5 分钟无异常/无 watchdog 关闭 |
