# Ace6 充电模块 v1.1.18-ace6.29（UFCS 输入暂保留）

- **UFCS 暂不移除输入**：`UFCS` 和 `UFCS-oplus` 优先读 OPLUS `WIRED[ibus vbus]`，读不到回退 USB 节点；明天实测后再决定是否保留/调整。
- **VOOC/SVOOC 仍不读取输入**：曲线区显示“私有 VOOC/SVOOC 直充：输入功率不读取；请查看电池功率”，输入功率图隐藏/切回电池功率。
- PD/QC/PPS 保持 WIRED/USB；2S 双电芯、握手/`-oplus`、越狱/机型拦截保留。
- 仓库发布模拟通过（run `52559198668`）后转正式。
