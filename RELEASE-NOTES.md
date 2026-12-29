# Ace6 充电模块 v1.1.3-ace6.14（正式版）

- 删除手动 `hm_gki`（非官方内核调度模式）；四个支持环境自动匹配，保持原厂 `HMBIRD_OGKI`。
- 保留 `SCREEN_RELAX=1` 开屏 `COOL_DOWN` 解限、`THERMAL_RELAX=0` 原厂温控。
- 默认：PD/QC 27W、UFCS 120W、PPS 6.5A、CP 10.95A；`chg_boost` 已移除。
- 完整历史见 `release-notes/`；刷前备份 dtbo，真机充电曲线未验收。
