# Ace6 充电模块 v1.1.4-ace6.15（PD/QC 显示修复）

- 新增 WebUI 只读字段：**协议**（PD/QC/UFCS/PPS/VOOC/SVOOC）、**输入限流**、**实时功率**；`USB_DCP` + 高握手功率识别为 `SVOOC / VOOC`。
- **握手功率**与实时功率分开；握手是协议档位/合约，不代表实际输出；VOOC/UFCS 满电仍可握手 120W，PD/QC 满电可能降到 18W。
- `OPLUS 快充会话` 优先显示 UFCS/PPS/VOOC/SVOOC；VOOC 120W 握手不再显示“无”；PD/QC 显示“无（PD/QC 走普通会话）”，不再让 PD/QC 看起来没快充。
- PD/QC 27W 的 3A 输入上限仍由 `pdqc_27w` 控制，页面输入限流会显示 3000 mA。
- 仓库发布模拟通过（见 Actions）后转正式。
