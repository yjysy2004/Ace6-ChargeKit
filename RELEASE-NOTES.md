# v1.6.0-ace6.65（统一 cvchg 模块 + 引擎 UI 并入导航 + coexist 默认可写）

- 模块 ID 统一为 cvchg；旧 ace6_charge_kit 自动迁移并标记下次启动移除。
- 默认 coexist 明确显示并允许静态配置写入；引擎三页并入顶部导航（引擎/调参/诊断），隐藏引擎自带底栏。
- 修复安装后引擎/脚本权限；全套测试/形式化/CI 通过。

---

# v1.5.1-ace6.64（修复完整版安装后引擎/脚本无可执行权限）

- 修复 `finish_install` 把 engine/bin/cvchg、pdqc-watch.sh、bin/cvchg、各脚本设成 0644 导致内置引擎不启动；显式恢复 0755。
- 完整版与 Lite 重编；真机反馈修复版。

---

# v1.5.0-ace6.63（完整版统一包：内置 GPL 引擎）

- 完整版内置 GPL 引擎（Rust + 5 KMI ko + 曲线/温控/诊断 UI），WebUI 增加「引擎」入口；独立纯引擎继续保留并自动让位。
- 三模式默认 coexist；完整版 service 按模式拉起内置引擎；构建缺引擎二进制会失败；新增统一包结构测试。真机未验收。

---

# v1.4.17-ace6.62（整体查 bug 修复）

- 修复 mksh 下 unforce_all 不释放；引擎让位缺 installed 标记；coexist 写死机型；文案与文档同步；新增 mksh CI。三包重编；真机未验收。

---

# v1.4.16-ace6.61（审计 P1/P2 收尾）

- 引擎接管撤销运行时修改（fake_temp/lock_votes/proto/cv_daemon）；策略 engine 别名修复；文档/CI 收尾；三包重编；真机未验收。

---

# v1.4.15-ace6.60（分区优先全量静态 + 内核辅助；PD/QC 动态读取原厂）

- BL 解锁+root 默认 coexist（全量静态规则优先，内核仅动态辅助）；临时越狱/BL 未解锁用纯引擎；无 cvchg 用纯 dtbo。
- PD/QC 内核钩子所有机型默认开、目标动态读原厂 SPEC_VOTER（<3000→3000，3000..5000 保持，>5000 夹到 5000，缺失→3000）。
- 三包重编；真机未验收。

---

# v1.4.14-ace6.59（内核 PD/QC 27W 优先，dtbo 仅必要回退）

- coexist 下内核钩子可用时不写 dtbo PD/QC；不可用/关闭时才回退静态项。三包重编；真机未验收。

---

# v1.4.13-ace6.58（engine-policy 智能模式助手）

- 新增 engine-policy.sh status/auto/set；按协议识别与 cvchg 状态推荐/切换模式；默认 coexist。三包重编；真机未验收。

---

# v1.4.12-ace6.57（三模式 + 默认 coexist + 协议识别）

- 纯引擎/纯 dtbo/引擎+dtbo 三模式；默认 coexist；协议识别脚本；coexist 自动写必要静态项；纯引擎未装 cvchg 保持内核模式。三包重编；真机未验收。

---

# v1.4.11-ace6.56（coexist 可用）

- engine_policy=coexist：引擎动态 + 最小 dtbo 规则（仅 PD/QC 27W）+ coexist-apply.sh；kernel 模式自动还原不误伤 coexist。三包重编；真机未验收。

---

# v1.4.10-ace6.55（内核优先模式允许 WebUI 还原 dtbo）

- ENGINE_POLICY 输出 + 12 键；policy=kernel 且 BL 解锁/非越狱时允许 WebUI 还原 dtbo；三包重编；真机未验收。

---

# v1.4.9-ace6.54（分区优先默认 + engine_policy 开关）

- 默认分区优先：全功能走 dtbo，引擎让位；`engine_policy=kernel` 切内核优先（模块存在即让位，自动尝试还原 dtbo）。
- 修复审计 P0 test-service 挂起与 dtbo 残留/cap 风险；三包重编；真机未验收。

---

# v1.4.8-ace6.53（引擎未运行时 dtbo 回退）

- 全功能 ChargeKit：cvchg `installed` 但未运行（无 sysfs、无控制器锁）→ 回退 dtbo；只有运行中才让位内核。engine 门禁 377 项通过。
- obk v1.0.3 musl、ddrc 合并保持；三包同批；真机未验收。

---

# v1.4.6-ace6.51（合并 battery-kit v1.0.3 + 整体重编）

- 合并 battery-kit v1.0.3：`obk` 静态构建、`common.rule` ddrc 改进（默认关）；PLQ110 规则不变。
- 全功能/Lite/纯 GPL 引擎（5 KMI）同批构建；Host 测试全过；真机未验收。

---

# v1.4.5-ace6.50（整体重编：全功能 + Lite + 纯 GPL 引擎）

- 三包同批构建：ChargeKit 全功能、Lite、GPL 引擎（cvchg fork，5 KMI）；发布页同时提供。
- Lite 检测 cvchg/引擎并拒绝同装；纯引擎保留给越狱/临时 root（行为同原版 cvchg + Ace6 PD/QC 27W）。
- Ace6 dtbo 参数不变；versionCode 54；真机未验证。

---

# v1.4.4-ace6.49（切页降载 + 左右滑动）

- WebUI 切页先切 DOM、下一帧后再加载数据；进功能页不再强制重读引擎；系统页/恒压日志缓存（15s/10s）与命令合并，减少 root shell 命令风暴。
- 监控/功能/恒压/系统/关于五页支持左右滑动切页（左滑下一页、右滑上一页、首尾不循环）；只认明显水平滑动，排除控件/输入/日志/图表/横向滚动区与屏幕边缘返回手势区；纵向滚动与点击标签不变。
- Lite 同版更新（v1.4.4-lite-ace6.49）；Ace6 参数/门禁规则不变；versionCode 53；真机未验证。

---

# v1.4.3-ace6.48（门禁可视化：让“点不动”看得见）

- 功能页开关被引擎门禁禁用时：灰阶+不透明度、每行「门禁禁用」标签、整行弱化；不再看起来像可点的绿色开关。
- 功能页顶部常显 `#features-gate`：写明内核引擎/cvchg/BL 原因，并提示“点不动是门禁生效，不是页面卡死”。
- `#apply` 旁提示优先显示引擎门禁；恒压页 `#cv-warn` 也显示门禁原因；渲染功能/运行时列表后重新套用门禁。
- 保留 v1.4.2 性能优化；Ace6 参数/门禁规则不变；版本 v1.4.3-ace6.48（versionCode 51）；真机未验证。

---

# v1.4.2-ace6.47（WebUI 再次降载）

- 首屏不再后台自动跑 dmesg/prof list；功能页标题/计数首次进入功能页才加载，首屏标题显示 `PLQ110 · Ace6 充电模块`。
- 监控轮询 2s→4s；PPS dmesg 仍每 5 轮一次（约 20s），点刷新会立即补一次；tick 单飞/非监控页停轮询保持。
- 引擎门禁、恒压保存保护、还原指引、11 键显示、Ace6 参数全部不变；版本 v1.4.2-ace6.47（versionCode 50）；真机未验证。

---

# v1.4.1-ace6.46（ChargeKit WebUI 性能修复）

- 首屏从约 12 次 root exec 降到 2 次（引擎门禁 + 首帧监控）；其他页首次进入才加载；首屏后 120ms 后台补 dmesg 与标题。
- 每轮轮询从 3 次 exec + 4 次 dmesg 降到 1 次 exec；dmesg 每 5 轮一次；tick 单飞；非监控页停止轮询；刷新只刷当前页。
- 指标/信息/横幅/刻度改为复用节点最小更新；PPS 缓存保留。
- Ace6 参数/规则不变；双引擎门禁与审计修复保留；模拟 harness 126/126，check/engine 372/service 66/unthrottle 107/dtbo 19/pps 2 通过；真机未验。
- 版本 v1.4.1-ace6.46（versionCode 49）。

---

# v1.4.0-ace6.45（审计修复 + 三仓库致谢/许可 + 参数参考）

- **P1 修复**：cvchg 禁用/待移除识别；一次性温控默认迁移；运行中引擎重检并释放所有权/停 cv_daemon；启动等待 300 秒上限；恒压读取失败保护；内核引擎模式恢复原厂 dtbo 指引 + 11 键完整显示。
- **测试/CI**：`profiles.sha256` 纳入 check；修掉恒真断言；新增 cvchg 标记、迁移、运行期切换、超时、UI 配置失败等回归。Host：engine 372、service 66、unthrottle 107、dtbo 19、pps 2，check 全过。
- **参数/Ace6**：Ace6 规则参数完全不动（PD/QC 27W、UFCS 120W/10.95A、PPS 10.95A/0x78）；其他机型不写规则；新增 battery-kit 8 机型参数参考表（不参与运行期）。
- **致谢/许可**：README/NOTICE/About/安装器/module.prop 补齐第三仓库 aapplle/op13-cvchg（GPL-2.0-only，外部引擎/参考数据，未并入代码）及 fkhorae；加 `docs/licenses/GPL-2.0.txt`；模块 ZIP 带 NOTICE 与许可文件；前两上游无 LICENSE 的风险明确说明。
- 版本 v1.4.0-ace6.45（versionCode 48）；真机未验证。

---

# v1.3.2-ace6.44（撤回 Ace6 PPS 55W 误改，恢复原设定）

- 撤回 v1.3.1 对 Ace6 的 PPS 55W 改动：恢复 `ufcs120_pps65` 的完整 UFCS/PPS 规则、PPS 10.95A/120W 标签与当前全部参数（PD/QC 27W、UFCS 120W、PPS 10.95A）。
- Ace 6 的现有参数不动；双引擎门禁/WebUI 与 v1.3.0 相同。
- 多机型策略：当前运行期只支持 PLQ110；其他机型不加规则、维持原厂；将来扩展也只允许 QC/PD 与 PPS 55W，其余原厂。
- v1.3.1 的错误 Release 已删除；本版为恢复后的正式记录。Host 测试与 CI 通过；真机未验证。

---

# v1.3.0-ace6.42（双引擎环境门禁）

- **BL / 越狱 / cvchg 只读检测**：`/proc/cmdline` 的 verifiedbootstate 优先于 `getprop`（`oh_my_keymint` 等 resetprop 伪装不会误伤）；`PROPS_SPOOFED`/`BL_SOURCE` 记录伪装与来源；任何冲突/未知都不写 dtbo。
- **AUTO 引擎**：越狱临时 root、BL 锁定或未知、检测到外部 cvchg → `ENGINE=kernel`（ChargeKit 不写 dtbo、不启动 unthrottle/cv_daemon，由 cvchg 接管）；BL 明确解锁且无 cvchg → `ENGINE=dtbo`（原流程）。
- **硬门禁**：安装、开机服务、unthrottle、WebUI 的「应用并重启」「还原为原厂」、功能/运行时开关、恒压保存、unthrottle 写操作全部被同一引擎门禁覆盖；内核引擎模式下安装仍完成但不写 dtbo。
- **WebUI**：引擎状态行/横幅（读取失败也保守禁用）；cvchg 缺失提示；`bin/engine-status.sh` 11 键只读状态。
- 单测：`test-engine` 342 项；`test-service` 35 项；`test-unthrottle` 100 项；`test-dtbo` 19 项；`test-pps` 2 项（真机 SKIP）；`check.sh` 全过。真机未验证。
- 版本 v1.3.0-ace6.42（versionCode 45）。

---

# v1.2.3-ace6.41（安装更新跳过重复 DTBO 写入）

- 安装阶段先查 `prof list` 的 `pending`：dtbo 实际内容已与当前配置一致时跳过 `prof apply`，只更新模块/配置并打印“跳过写入”，不再每次更新都重刷分区；有差异或分区不可读时仍正常应用。
- 开机 `service.sh` 仍只做读取/检测与状态刷新，不写 dtbo；WebUI「应用并重启」仍是手动触发。
- 不改充电策略、默认值、UI 和配置格式；版本 v1.2.3-ace6.41（versionCode 44）。

---

# v1.2.2-ace6.40（UI 自适应 + 安全兜底与 DTBO 校验）

- UI：同步 Kernel Center 风格自适应（`clamp` 流式布局、窄屏 380 收紧、触控热区、`:focus-visible`、长 pre 滚动、取景弹层模糊）；功能开关显示说明与“默认关”标签，高危开关与 unthrottle 三个解限开关开启前二次确认；`ENABLE=0` 提示。
- 2S/串联：监控指标、电池信息、横幅、曲线提示统一标注；图表按实际像素设置 viewBox；About 显示模块版本 + obk 版本；伪装温度改按 °C 输入（20–60°C）。
- 安全：`config_defaults` 改为 SCREEN_RELAX=0/STOP_HORAE=0；配置缺失/损坏且无有效快照时 `ENABLE=0`；`ui-config get` 返回有效默认值；`force_active/force_val` 读取失败不猜测；更新校验失败回滚原值；`elect` 非法类型不接管。
- 卸载/服务：卸载先停运行中服务再释放所有权；`watchdog.sh` 异常退出每 3 秒重试（正常退出不重启）；`action.sh` 识别锁残留；`dtbo-guard.sh` 拒绝路径穿越、校验备份与清单绑定并支持 `refresh`；WebUI 应用成功后刷新清单。
- 测试：check.sh、test-unthrottle 100、test-service 23、test-dtbo 19、test-pps 2 全部通过；真机仍未验证。

---

# v1.2.1-ace6.39（文案/性能修正）

- 电池侧电压/功率/关机电压统一按 2S 换算；“电池电压（原始读数，未×2）”改为“电池组电压（2S，原始读数×2）”，值也乘以 2；电流为串联电流、容量为串联 mAh，不翻倍并已注明。
- COUI 性能：去掉页签 backdrop-filter 模糊与页面入场动画，减少 WebView 滚动掉帧。
- 不改充电策略/保护/DTBO/voter/配置格式；版本 v1.2.1-ace6.39（versionCode 42）。

---

# v1.2.0-ace6.38（COUI 新界面）

- WebUI 改为 COUI / ColorOS 风格：浅色卡片、绿色强调、圆角层叠、深色自适应、移动端优先；保留监控/功能/恒压/系统/关于五页与全部原功能/ID。
- 不改变充电策略、协议、温度/IBAT 保护、DTBO 规则、voter 所有权和配置格式。
- 版本 v1.2.0-ace6.38（versionCode 41）；仅 UI/打包版本变更。

---

# Ace6 充电模块 v1.1.26-ace6.37（DTBO 校验/配置迁移/2S 标注）

- DTBO 备份生成 SHA256 清单；还原前校验备份，还原后校验备份与 obk 状态；缺失/失败拒绝自动还原；卸载显示 DTBO 状态。
- 配置 schema 2 迁移/损坏回退安全默认/迁移日志；2S 功率标为估算并显示原始电压。真机仍未验证。

# Ace6 充电模块 v1.1.25-ace6.36（PPS 10.95A 软件入口）

- PPS 软件电流入口 6500→10950mA；PPS 协议标签 85W→120W；UFCS/PD/QC 不变；高温/IBAT/高低压回退仍 6500；11V 由出厂 DTSI+驱动 clamp。
- WebUI 增加 PPS/APDO 诊断与 voter 冲突字段；DTBO SHA/配置版本/2S 功率仍在待办，真机未验证。

# Ace6 充电模块 v1.1.24-ace6.35（安全优化与协议审计）

- 默认 SCREEN_RELAX/THERMAL_RELAX/STOP_HORAE=0；旧默认配置升级一次性迁移；不改任何 UFCS/PPS/PD/QC/CP 电流参数。
- WebUI 增加电池/尾插温度、限流来源、温控状态、CP 输入（输出节点未公开则标待核实）与运行状态/异常日志面板；DTBO 卸载提示。
- Host 测试 + CI；真机协议/DTBO/持续功率/温度测试待做。

# Ace6 充电模块 v1.1.23-ace6.34（审计修复版）

- 修 M1 状态写入失败回滚、M2 环境刷新失败跳过、M3 horae 恢复重试、L1 传感器异常日志去重、L2 冲突日志去重、L3 customize 保留失败提示、L4 service 级测试与 device-check getprop 兜底。
- Host 77 项 + service 模拟 21 项 + 静态检查 + 构建；真机待验证。

# Ace6 充电模块 v1.1.22-ace6.33（第一阶段可靠性修复）

- voter 所有权记录与冲突拒绝；温度异常保护；锁/遗留状态归档；配置白名单与原子保存；卸载不再无条件清系统 voter。
- 升级保留旧配置/state/.forced 与 /data/obk 备份；顶层卸载保留备份；service 环境不匹配/过期时跳过；
- Host 模拟测试 70 项 + 静态检查（含 rules/bin/obk 指纹）+ 构建；真机行为待验证。

# Ace6 充电模块 v1.1.21-ace6.32（温控兜底修复）

- `THERMAL_RELAX=0` 时不再把温度上限置 999：关闭温控解限也按最高可设档 48/53°C 兜底。
- `COOL_DOWN`/`COOL_DOWN_VOTER` 只在 `THERMAL_RELAX=1` 时剥离；`SCREEN_RELAX=1` 不再误剥温控票。
- 启动时清理上次遗留的 `.forced`；保留 PPS 输入/握手显示修复。
- Host 检查通过；真机超温兜底待装机复测。

# Ace6 充电模块 v1.1.20-ace6.31（PPS 输入/握手读取修复）

- PPS/电荷泵下 `WIRED` 日志的 `ibus` 字段不是 mA（当前 6/9），旧逻辑会算出 0.05W；<100 视为噪声；PPS 输入改用 USB VBUS × 电池侧串联电流估算并标注“PPS 估算”。
- `协议/握手` 优先读 `/sys/class/oplus_chg/common/adapter_power`（当前 55000mW=55W），没有再回退 `cpa_power`。
- 当前 PPS 协商为 55W（11V×5A 档），实际电池侧约 40–45W；68W（11V×6.2A）未协商到，受 adapter_power/STEP_VOTER/LED_ON_VOTER 等限制；本次不默认改充电上限。
- 其余沿用 v1.1.19-ace6.30。

# Ace6 充电模块 v1.1.19-ace6.30（UFCS 输入隐藏、限流合并）

- **UFCS 也不读取输入**：实测 UFCS 下 USB/WIRED 只有 0.1W 噪声（8.92V×0.01A），不是实际输入。现在只有 PD/QC/PPS 读输入；UFCS/VOOC/SVOOC 隐藏输入/输入功率图，曲线区提示“UFCS/私有直充：输入功率不读取；请查看电池功率”。
- **移除 `OPLUS 快充会话` 行**：协议/握手行已显示 `UFCS-oplus` 等，会话信息冗余。
- **两个限流合并为一行 `限流`**：有 OPLUS 快充会话（`limit_ma>0`）时用快充限流，否则用 USB 输入限流（PD/QC/PPS 的 `input_current_limit`）；例如 UFCS 下显示 `3500 mA（快充 · 运行时强制：取剩余票最小值）`。
- 2S 双电芯、握手/`-oplus`、越狱/机型拦截、字段精简保留。
- 仓库发布模拟通过（run `52657764425`）后转正式。
