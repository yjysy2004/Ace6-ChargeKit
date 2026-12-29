# Ace6 充电模块 v1.1.16-ace6.27（私有协议输入读 WIRED）

- 输入功率优先读 OPLUS `WIRED[online ibus(mA) vbus(mV)]` 遥测（dmesg），SVOOC/VOOC/UFCS 也能显示实际输入；PD/QC/PPS 在 WIRED 不可用时回退 USB `voltage_now/current_now`。
- 实测 72%：WIRED 1.98A×4.79V≈9.5W（USB 侧只有 7.5W）；高功率 41.76W 时 USB 仅 0.1W，WIRED 是正确来源。
- 未充电时仍隐藏输入，默认电池功率曲线；2S 双电芯功率/电压/关机电压修正保留。
- 仓库发布模拟通过（run `52554365949`）后转正式。
