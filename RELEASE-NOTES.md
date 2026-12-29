# Ace6 ChargeKit v1.0.2-ace6.6

一加 Ace 6（PLQ110）充电模块，基于：

- `SkyBlue997/oplus-battery-kit` v1.0.2
- `benbaobaoshigemi/oplus-charge-unthrottle` v2.1（fkhorae 增强版）

## 默认配置

- **PD/QC 27W**：`pd-iclmax-ma=3000`、`qc-iclmax-ma=3000`、`input-power-mw` PD/QC=27000、CPA 协议表 PD/QC=27W。
- **UFCS 120W / PPS 6.5A**：UFCS 上限 10.95A，CP 输入上限 10.95A，PPS 6.5A；不改满电电压和温控。
- **`SCREEN_RELAX=1`**：默认剥离亮屏/系统策略票；设为 0 恢复原厂开屏限流。
- **`THERMAL_RELAX=0`**：默认原厂温控；设为 1 才启用可调温度上限，默认 45/50°C，最高 48/53°C。
- `chg_boost`（150W/13.7A）已移除；`rm_lcf`、`ddrc`、`lock_votes`、`fake_temp`、`cv_daemon`、`batt_therm` 默认关闭。

## 文件

- `Ace6-ChargeKit-v1.0.2-ace6.6.zip`：KernelSU/FinaSU 模块
- `Ace6-ChargeKit-v1.0.2-ace6.6.zip.sha256`：校验文件

## 安装前

1. 备份原厂 dtbo 到电脑，确认有回刷路径；
2. 卸载旧版 `oplus-battery-kit` 或独立 `unthrottle`，避免重复强制 voter；
3. 确认模块 ID 为 `ace6_charge_kit`，机型为 PLQ110；
4. 9V/3A 充电器，`cool_down=0` 附近验证 PD/QC 27W。

## 警告

**实验性构建，尚未真机刷入验证。** 写 dtbo 有变砖风险；提高充电功率会增加发热和电池负荷。刷入即代表自行承担风险。详见仓库 README 与 NOTICE。
