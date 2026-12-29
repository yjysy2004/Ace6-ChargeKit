# Ace6 充电模块 v1.1.3-ace6.14（移除手动 GKI 调度模式正式版）

> 四个支持环境已由安装/开机自动识别，不再需要用户手动选择“非官方内核调度模式”。仓库发布模拟已通过（run `52505415324`，`REHEARSAL_OK`）。

## 改动

- **删除 `hm_gki`（非官方内核调度模式）规则段**：不再修改 `oplus,hmbird/version_type`，不再提供“官方/第三方内核调度模式”弹窗。
- 支持环境继续由 `stock` / `r2` / `uwu` 自动匹配：R2 与 uwu 内核保持原厂 dtbo 的 `HMBIRD_OGKI`；我方 uwu FinaSU 内核也不会被误改成 GKI。
- 安装迁移、README、测试同步移除 `hm_gki`；旧 `/data/obk/config` 里残留的 `hm_gki` 不再生效。
- 其它默认不变：PD/QC 27W、UFCS 120W、PPS 6.5A、CP 10.95A；`SCREEN_RELAX=1`、`THERMAL_RELAX=0`。

---

# Ace6 充电模块 v1.1.2-ace6.13（开屏运行时限流修复正式版）

> 仓库发布模拟已通过（run `52496708677`，`REHEARSAL_OK`）；本版替代 `v1.1.1-ace6.12` 成为正式版。真机充电曲线仍需实机验证，刷前备份 dtbo。

## 修复

- **开屏解限真正作用于运行时限流**：`SCREEN_RELAX=1` 现在会剥 `COOL_DOWN` 的 `USER_VOTER`，并把 `COOL_DOWN_VOTER` 从 `UFCS_CURR` / `WIRED_ICL` 的保留票中移除；`SCREEN_RELAX=0` 才恢复原厂开屏限流。
- `THERMAL_RELAX` 继续独立控制温度上限、horae 和 `BATT_TEMP` 等温控票；`THERMAL_RELAX=0` 不改温度阈值、不停 horae。
- 说明：实际电流还受 `SPEC_VOTER` 等其他票限制；如果 `COOL_DOWN` 已为 0 而 `WIRED_ICL` 仍有 `SPEC_VOTER=2000`，那不属于开屏票，需要另查规格/充电器路径。

---

# Ace6 充电模块 v1.1.1-ace6.12（R2 识别与限流说明修复正式版）

> 仓库发布模拟已通过（run `52495925506`，`REHEARSAL_OK`）；本版替代 `v1.1.0-ace6.11` 成为正式版。真机 dtbo 写入/AVB/充电曲线仍未实机验证，刷前必须备份。

## 修复

- **R2 最新内核识别**：R2 v1.0.2 的 UTS 是 `6.6.118-android15-8-ge10635625ae9-abogki577807702-4k`，不含 `ace6-r2`；旧识别会误判为 stock。现在优先用 R2 专属的 `/proc/ace6_health` 识别 R2，再回退 UTS。
- **开机刷新环境**：`service.sh` 每次开机重新读取 `uname -r`/dtbo 段数并更新 `env.conf`；刷了新内核或 dtbo 后不用重装模块，日志会记录“环境刷新”。
- **限流提示**：`DEBUG_FORCE_CLIENT` 改成“运行时强制：取剩余票最小值”；`SCREEN_RELAX=1` 只剥离开屏/策略票，`THERMAL_RELAX=0` 保留原厂 `COOL_DOWN`/温控票；2000 mA 可能来自 `COOL_DOWN_VOTER`/`SPEC_VOTER`，不是开屏票。
- **功率单位**：`cpa_power` 按 mW 换算为 W（120000 mW → 120 W），不再显示 120000 W。

## 默认行为不变

`SCREEN_RELAX=1`、`THERMAL_RELAX=0`、`BATT_TEMP_LIMIT=45`、`USB_TEMP_LIMIT=50` 保持默认；不默认剥离 COOL_DOWN。

---

# Ace6 充电模块 v1.1.0-ace6.11（多环境自动匹配正式版）

> 仓库发布模拟已通过（run `52481946537`，`REHEARSAL_OK`）；本版替代 `v1.0.2-ace6.10` 成为正式版。真机 dtbo 写入/AVB/充电曲线仍未实机验证，刷前必须备份。

## 本版改动

- **自动匹配四种环境**：按内核版本和 dtbo 段数识别：
  - 原厂 ROM/内核 + 原厂 dtbo（10 段）→ `stock`
  - 我们的 R2 6.6.118 内核 + 原厂 dtbo（10 段）→ `r2`
  - uwuAOSP 6.6.142 原厂内核 + uwu dtbo（12 段）→ `uwu`
  - 我们的 uwu 6.6.142 FinaSU 内核 + uwu dtbo（12 段）→ `uwu`
- uwu 原厂和我方 uwu FinaSU 充电栈相同（OPLUS `oplus_chg_v2` + `/proc/oplus-votable`），共用 `PLQ110` 规则；`uwu` 的 `HMBIRD_OGKI` 保持原样，`hm_gki` 默认关闭。
- 新增机型别名：`OP6113L1`、`OP6113L1CN`、`ktm`、`ossi` → `PLQ110`。
- 内核与 dtbo 不匹配（如 R2 内核 + uwu dtbo）或无法识别时，安装直接拒绝，不写 dtbo。
- 安装时把 `ENV/KERNEL/DTBO_ENTRIES/RULE` 写入模块 `env.conf`，`service.sh` 会按选中的规则运行并记录环境。
- unthrottle 增加 `/proc/oplus-votable/COOL_DOWN` 等待上限（120 秒），不支持 voter 的内核会记录后退出，不再无限等待。

## 已验证 / 未验证

- 已验证（host dry-run）：原厂 dtbo 规则 30/1940/10 处改动，uwu dtbo 36/2328/12 处改动；两次 AVB 打包模拟通过；`OP6113L1`/`ktm` 别名可选到规则；环境矩阵测试通过。
- 仓库发布模拟：静态检查、构建、ZIP 校验、发布包不变量、发布模拟全部通过。
- 尚未验证：真机 dtbo 写入、AVB 启动校验、uwu 上实际充电曲线与 `/proc/oplus-votable` 行为；刷前必须备份 dtbo。

---

# Ace6 充电模块 v1.0.2-ace6.10（正式版）

> **改版声明**：本包是 `SkyBlue997/oplus-battery-kit` v1.0.2 与 `benbaobaoshigemi/oplus-charge-unthrottle` v2.1（fkhorae 增强版）的 PLQ110 改版/二次适配，不是原创项目；核心机制归上游作者。详见仓库 README 与 NOTICE。
一加 Ace 6（PLQ110）充电模块，基于：

- `SkyBlue997/oplus-battery-kit` v1.0.2
- `benbaobaoshigemi/oplus-charge-unthrottle` v2.1（fkhorae 增强版）

## 默认配置

- **PD/QC 27W**：`pd-iclmax-ma=3000`、`qc-iclmax-ma=3000`、`input-power-mw` PD/QC=27000、CPA 协议表 PD/QC=27W。
- **UFCS 120W / PPS 6.5A**：UFCS 上限 10.95A，CP 输入上限 10.95A，PPS 6.5A；不改满电电压和温控。
- **`SCREEN_RELAX=1`**：默认剥离亮屏/系统策略票；设为 0 恢复原厂开屏限流。
- **`THERMAL_RELAX=0`**：默认原厂温控；设为 1 才启用可调温度上限，默认 45/50°C，最高 48/53°C。
- `chg_boost`（150W/13.7A）已移除；`rm_lcf`、`ddrc`、`lock_votes`、`fake_temp`、`cv_daemon`、`batt_therm` 默认关闭。

## 本版修复

- `pdqc_27w` 不再重复写 `protocol_list`，避免和 `ufcs120_pps65` 的 PPS 85 冲突造成 WebUI 一直显示“待写入”。
- 安装推荐配置不再开启 `ddrc`、`lock_votes`、`chg_boost`；默认保留原厂 LCF、深放和温控。
- 首次安装或从旧 battery-kit 升级时，一次性迁移 `/data/obk/config` 中的旧 `ddrc=1`、`lock_votes=1`、`chg_boost=1` 等值到 Ace6 默认；之后尊重用户选择。
- WebUI「功能」页新增「开屏与温控解限」卡片：`ENABLE`、`SCREEN_RELAX`、`THERMAL_RELAX`、`STOP_HORAE` 开关，以及可调的电池/尾插温度上限。
- 「解除系统充电限流」改名为「解除系统充电限流（非开屏开关）」，避免和 `SCREEN_RELAX` 混淆；建议保持关闭。

## 文件

- `Ace6-ChargeKit-v1.0.2-ace6.10.zip`：KernelSU/FinaSU 模块
- `Ace6-ChargeKit-v1.0.2-ace6.10.zip.sha256`：校验文件

## 安装前

1. 备份原厂 dtbo 到电脑，确认有回刷路径；
2. 卸载旧版 `oplus-battery-kit` 或独立 `unthrottle`，避免重复强制 voter；
3. 确认模块 ID 为 `ace6_charge_kit`，机型为 PLQ110；
4. 9V/3A 充电器，`cool_down=0` 附近验证 PD/QC 27W。

## 警告

**正式版已通过仓库 Actions 的构造、静态检查和规则解析。** 写 dtbo 仍有变砖风险；不同系统版本/设备的实机行为仍需自行确认。提高充电功率会增加发热和电池负荷，刷入即代表自行承担风险。详见仓库 README 与 NOTICE。
