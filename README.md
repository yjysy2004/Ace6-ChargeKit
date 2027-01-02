# Ace6 ChargeKit

> **改版声明：本仓库不是原创项目。** 它是
> [SkyBlue997/oplus-battery-kit](https://github.com/SkyBlue997/oplus-battery-kit) v1.0.3
> 和
> [benbaobaoshigemi/oplus-charge-unthrottle](https://github.com/benbaobaoshigemi/oplus-charge-unthrottle)
> v2.1（基于「石板上回荡的」的 fkhorae v1.0）的 **PLQ110 改版 / 二次适配**。
> 核心 dtbo 规则引擎、安装/AVB/备份流程、WebUI 和 `obk` 二进制来自 battery-kit；
> 运行时 voter 剥离来自 unthrottle。作者只做了合并、PLQ110 规则、UI 开关、双引擎门禁和修复，
> **不是这些上游代码或思路的原作者**，也未获得上游作者背书。
> **GPL-2.0-only 仓库（2027-01-02 起）**：本仓库整体按 GPL-2.0-only 发布（见 [LICENSE](LICENSE)）。
> 另收编 [aapplle/op13-cvchg](https://github.com/aapplle/op13-cvchg) `v2.6.0-beta.1`（GPL-2.0-only）为 GPL 引擎（`engine/`）；**完整版已内置该引擎（同一 ZIP，含全部曲线/温控/诊断/解码功能与 5 KMI ko）；完整版会自动识别越狱/临时 root 与 BL 状态，不再单独发布/需要纯引擎包**；
> 具体许可见 [NOTICE.md](NOTICE.md)，fork 说明见 [engine/ACE6-FORK.md](engine/ACE6-FORK.md)。

一加 Ace 6（PLQ110）充电模块：**PD/QC 27W + UFCS 120W + PPS 10.95A + 运行时策略票剥离**。

- 作者：`yjysy2004`
- 许可证：**GPL-2.0-only**（见 [LICENSE](LICENSE)；2027-01-02 起）
- 版本：`v1.6.0-ace6.65`（模块统一为 `cvchg`，旧 `ace6_charge_kit` 安装后自动迁移/移除；引擎三页并入顶部导航「引擎/调参/诊断」；默认 coexist 下静态配置可写；修复引擎执行权限）
- 适用机型：PLQ110（一加 Ace 6）
- 状态：**v1.6.0-ace6.65（完整版，模块 ID `cvchg`，内置 GPL 引擎）与 v1.6.0-lite-ace6.65（Lite，纯 dtbo）**，同一 Release 页；**不再单独发布纯引擎 ZIP**（完整版已包含全部引擎功能并自动识别越狱/临时 root/BL；历史 v1.4.x 页的引擎包仅配套旧版完整版，新用户不用下）。第一阶段可靠性修复：`.forced` 改为带 owner/boot_id/原始值的 `unthrottle/state/voters.conf`，拒绝接管系统已强制的 voter、外部改值时不清理；`temp_c` 拒绝负数/乱码/超范围，传感器异常释放全部强制；运行时锁防重复实例；旧版 `.forced` 只归档；配置白名单校验、非法配置保留上一有效值、WebUI 温度保存原子写入；卸载不再无条件清系统 voter 或恢复非本模块停止的 horae；覆盖升级保留旧 unthrottle 配置/state/`.forced` 并备份到 `/data/obk`；环境不匹配/过期时跳过服务。保留 v1.1.21 的温控兜底修复（关闭温控解限仍按 48/53°C 兜底、COOL_DOWN 只随 THERMAL_RELAX 剥离）。**Host 模拟测试 + service 级 + PPS 静态/解析 + DTBO guard 测试与 CI 通过；v1.1.26 增加 DTBO SHA 校验/配置迁移；2S 功率仍为估算；真机 PPS/APDO/11V/持续功率/DTBO 待验证**）。刷前备份原厂 dtbo。

> 本仓库不是原创协议实现：前两个社区项目提供代码基础，`op13-cvchg` 为外部内核引擎/参考数据；本仓库做 PLQ110 适配与集成。
> 首页先写清楚借鉴了谁，再写本仓库改了什么。

## 上游合并状态

- battery-kit v1.0.3 已合并：`obk` 用上游 v1.0.3 源码以 aarch64-linux-gnu-gcc 静态构建（当前 840KB，glibc-static；上游 musl 145KB）；`common.rule` 并入 `ddrc` 的 witness/双电量计/term_volt 增强，保持 `ddrc` 默认关闭与我们自定义项；`PLQ110.rule` 未变；charge-unthrottle HEAD 仍是 v2.1。详见 [docs/upstream-merge-status-20270102.md](docs/upstream-merge-status-20270102.md)。

## GPL 引擎模块（v2.6.0-beta.1-ace6.1，cvchg fork）

- `engine/` 收编了 [aapplle/op13-cvchg](https://github.com/aapplle/op13-cvchg) `v2.6.0-beta.1`（GPL-2.0-only）源码，提供**多机型 + 运行时读取设备树/机型自动标定 + 最新连续 CC/CV 算法 + 曲线/温控/诊断/解码 UI**；完整版 ZIP 已把它内置在 `engine/` 子目录；**v1.6.0 起统一模块 ID 为 `cvchg`**（模块名「Ace6 充电引擎（ChargeKit 完整版）」，目录 `/data/adb/modules/cvchg`），不再要求另装 cvchg 模块；越狱/临时 root 也刷同一完整版，安装器与服务自动识别并切换到内置引擎（不写 dtbo）。旧版 `ace6_charge_kit` 安装后会在下次启动自动标记移除并迁移配置。
- **互补融合**：本 fork 把 `pdqc_27w`（PD/QC 27W）接进引擎内核模块：看守从 OPLUS `battery_log` 读 `charge_type`，等待 ko 参数+控制器锁后工作，随引擎停止/禁用/卸载清 0；目标值由 `auto` 动态读取 `WIRED_ICL` 原厂 `SPEC_VOTER`——**原厂 <3000 才升到 3000，原厂 3000–5000 保持原厂（只升不降），>5000 上限 5000，读不到回退 3000**；只抬 `SPEC_VOTER`、跳过 500mA 升降压瞬态，其他既有 voter 仍由 Min 生效；所有机型默认开启（`/data/adb/modules/cvchg/pdqc_27w` 0 关闭 / 1 强制）。
- 默认三模式：`coexist`（BL 解锁 + 永久 root：分区优先写全量静态规则，内核只做动态辅助）、`dtbo`（纯分区）、`engine`（纯引擎，临时越狱/BL 未解锁用）。Lite 禁止与引擎同装；切换模式见 `engine_policy`。
- 引擎发布 ZIP 由本仓库源码构建（Rust `bin/cvchg` + 5 个 KMI `ko`）；`engine/src`、`engine/abi` 完整保留；详见 [engine/ACE6-FORK.md](engine/ACE6-FORK.md)。
- 审核/形式化/真机：[交叉审核与修复状态](docs/audit-and-formal-verification-20270102.md)、[真机验收清单](docs/device-acceptance-20270102.md)、[形式化报告](docs/reviews/formal-invariants-pdqc-20270102.md)、[可运行模型](docs/formal-model/README.md)。

## 借鉴与致谢

本项目大量沿用、改写自以下开源项目：

- **[SkyBlue997/oplus-battery-kit](https://github.com/SkyBlue997/oplus-battery-kit) v1.0.3**
  - 提供 dtbo 规则引擎、安装/AVB 处理、原厂快照与救砖备份、WebUI、`obk` 工具。
  - 本仓库沿用其 `bin/obk`、规则格式、`profiles/` 结构和大部分启动脚本。
- **[benbaobaoshigemi/oplus-charge-unthrottle](https://github.com/benbaobaoshigemi/oplus-charge-unthrottle) v2.1（fkhorae 增强版）**
  - 提供 `/proc/oplus-votable` 运行时投票剥离的实现；本仓库把它的脚本改写/扩展后放进 `src/module/unthrottle/`。
  - 该项目基于酷安/社区作者 **「石板上回荡的」的 fkhorae v1.0** 改写。
- **[aapplle/op13-cvchg](https://github.com/aapplle/op13-cvchg)（GPL-2.0-only，GPL 引擎 fork + 参考数据）**
  - **已收编为 GPL 引擎**：`engine/` 是上游 `v2.6.0-beta.1` 的 GPL-2.0-only 整合 fork；`src/`、`abi/`、`产物/cvchg/` 等源码保留上游原样，仅改 `module.prop` 等整合层。ChargeKit dtbo 模块本身不内嵌 cvchg 代码，两者通过门禁协调、分开安装。
  - 参考数据：`docs/device-matrix-cvchg-v2.4.2-reference.md` 收录其 `v2.4.2` 的 59-SKU 历史表（GPL-2.0-only，版权归 aapplle）；保留来源、许可全文（`docs/licenses/GPL-2.0.txt`）与“仅参考、非运行时”说明。
  - **最新深度对比**：[docs/cvchg-vs-chargekit.md](docs/cvchg-vs-chargekit.md)（2027-01-02 版；对照 cvchg `v2.5.0` / `v2.6.0-beta.1` 与本仓库 `v1.4.4-ace6.49` / Lite；含架构、功能矩阵、Ace 6 参数、互斥切换、安全与验证状态）。
- 另外感谢一加/OPPO 开源内核与设备树，以及 `OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8750` 提供的协议/充电实现参考。

**许可说明（2027-01-02 起）：** 本仓库整体按 **GPL-2.0-only** 发布（根 [LICENSE](LICENSE)）；`engine/` 为 aapplle/op13-cvchg `v2.6.0-beta.1` 的 GPL-2.0-only 衍生。`oplus-battery-kit` 与 `oplus-charge-unthrottle` 上游仍**没有 LICENSE 文件**（版权归原作者；其代码/二进制按原样保留并署名，若原作者要求会配合下架/调整）。详见 [NOTICE.md](NOTICE.md)。

## 本仓库改了什么

- 重命名为 `Ace6 ChargeKit`；历史模块 ID `ace6_charge_kit`，**v1.6.0 起统一模块 ID 为 `cvchg`**（Lite 仍为 `ace6_charge_kit`），作者：`yjysy2004`。
- 在 PLQ110 规则中新增、并在默认配置中启用：
  - `pdqc_27w`：PD/QC 输入上限 3A（9V 下约 27W）；
  - `ufcs120_pps65`：UFCS 上限 10.95A（11V 下约 120W），PPS 软件上限 10.95A（v1.1.25；实际受 APDO/CP/CPA/温控限制），PPS 协议标签 120W，CP 输入上限 10.95A。
- **删除**了 battery-kit 上游的 `chg_boost`（UFCS 150W/14.6A、PPS 6.5A、CP 13.7A）档，避免误开和字段冲突。
- 把 battery-kit 原本强制开启的 `rm_lcf`（移除 LCF）与 `ddrc`（深放解除）改成可选、默认关闭，保留原厂截止/放电保护。
- 合并 unthrottle 运行时：
  - **v1.1.22 起**：voter 所有权记录到 `unthrottle/state/voters.conf`（owner/boot_id/原值/写入值），只接管 `force_active=0` 的 voter，拒绝系统已强制的项；外部改值不清理；温度异常/缺失即释放全部强制；锁防止重复实例；配置白名单校验 + `config.valid` 上一有效快照；WebUI 温度保存单命令原子替换；
  - `SCREEN_RELAX=0`（v1.1.24 默认）：保留原厂开屏限流；设 1 才去掉亮屏/系统策略票（`HIDL`、`STRATEGY`、`USER`、`LED_ON` 等），且**不再剥离 `COOL_DOWN`/`COOL_DOWN_VOTER`**；
  - `THERMAL_RELAX=0`（默认）：**保持原厂温控**，不剥离 `COOL_DOWN`、不停止 horae；**温度兜底仍然生效，阈值取最高可设档 48/53°C**；
  - `THERMAL_RELAX=1`：剥离温控票并启用可调温度上限，默认 45/50°C，最高 48/53°C（battery-kit 档）；可停 horae；
  - 温度上限超过 48/53 会被 `service.sh` 自动夹住。
- `build.sh` 同时生成模块 ZIP 与完整源码 ZIP（`dist/Ace6-ChargeKit-<version>-source.zip`，git 工作树存在时）。
- 新增 `build.sh`、`tests/check.sh`、`tests/test-unthrottle.sh`（Host 107 项）、`tests/test-engine.sh`（372 项：引擎/BL/越狱/cvchg/keymint）、`tests/test-service.sh`（66 项）、`tests/test-dtbo.sh`（19 项）、`tests/test-pps.sh`（2 项 + 真机 SKIP）、`tests/profiles.sha256`（已纳入 check 校验）、`tests/device-check.sh` 和 GitHub Actions CI（check + 全部 host 测试 + 构建）。

## 默认配置

| 项目 | 默认 | 说明 |
|---|---|---|
| `pdqc_27w` | 开 | PD/QC 3A；`input-power-mw=27000`；CPA 协议表 PD/QC=27W |
| `ufcs120_pps65` | 开 | UFCS 120W 上限、PPS 10.95A、CP 10.95A；不改满电电压/温控 |
| `chg_boost` | 已删除 | 不存在 150W/14.6A / 13.7A CP 路径 |
| `rm_lcf` | 关 | 保留原厂 LCF |
| `ddrc` | 关 | 保留原厂深放截止 |
| `lock_votes` | 关 | 由 unthrottle 负责策略票 |
| `fake_temp` / `cv_daemon` / `batt_therm` | 关 | 不使用温度伪装/恒压守护/温区抬高 |
| `SCREEN_RELAX` | 0 | v1.1.24 默认关闭；设 1 才解除亮屏/策略限流（不剥离 COOL_DOWN） |
| `THERMAL_RELAX` | 0 | 默认原厂温控（不剥 COOL_DOWN/不停 horae）；设 1 才启用可调温度上限/温控剥离 |
| `STOP_HORAE` | 0 | v1.1.24 默认 0，不停止 horae；仅 THERMAL_RELAX=1 且设 1 时生效 |
| unthrottle 温度兜底 | 关闭时 48/53°C；开启时按 BATT/USB 设置（最高 48/53°C） | **始终生效**，不会因关闭温控解限而失效 |

> v1.1.25 起 PPS 协议标签为 120（0x78），软件入口 10.95A；实际请求仍受适配器 APDO、CP 输入、CPA 功率与温度/IBAT 保护限制（11V 上限由出厂 DTSI `target_vbus_mv=11000` + 驱动 clamp 保证）。
> UFCS 三方实际功率还取决于适配器 APDO；普通三方 UFCS 头通常只有 44W。

## v1.2.3-ace6.41 变更摘要

- **安装更新不重复刷分区**：`customize.sh` 在 `prof apply` 前先读 `prof list` 的 `pending`；分区内容已与配置一致时跳过写入（仅更新模块/配置）；分区不可读或确有差异才写。开机服务只读检测，不写 dtbo。
- **UI 自适应同步**：页面/卡片/仪表/状态格/表单按 `clamp()` 流式缩放，窄屏 380 以下收紧；开关点击热区扩大；键盘 `:focus-visible` 轮廓、触摸设备不显示轮廓；`pre`/日志限制高度滚动；移除弹层背景模糊以减轻 WebView 负担。
- **功能说明与确认**：功能页开关显示说明文字与“默认关”标签；`fake_temp`、`lock_votes`、`batt_therm`、`ddrc`、`rm_lcf`、`cv_daemon` 开启前二次确认；unthrottle 的 `SCREEN_RELAX`/`THERMAL_RELAX`/`STOP_HORAE` 开启前二次确认；`ENABLE=0` 时给出提示。
- **2S / 串联标注补齐**：电压/功率/关机电压按 2S 显示并标注估算；电流与容量标注“串联（不×2）”；监控横幅、曲线、电池信息统一；图表按实际像素设置 viewBox，窄屏文字不再被横向压扁。
- **About 版本**：显示模块 `module.prop` 版本，并单独显示 `obk` 版本；许可说明分层：本仓库 GPL-2.0-only；battery-kit/unthrottle 上游无 LICENSE；cvchg 已收编为 GPL 引擎（engine/）。
- **伪装温度**：`fake_temp_milli_c` 按 °C 输入（20–60°C）并换算毫度，避免误填 36 变成 0.036°C。
- **安全/稳定性**：`config_defaults` 与发布默认一致（SCREEN_RELAX=0、STOP_HORAE=0）；配置缺失/损坏且无有效快照时 `ENABLE=0` 停止干预；`ui-config get` 返回有效值；`set_voter`/`release_voter` 对 `force_active/force_val` 读取失败不再猜测，更新校验失败回滚原值；`elect` 无法解析类型时拒绝接管；卸载先 TERM 并等待服务退出，再释放所有权；新增 `unthrottle/watchdog.sh` 在服务异常退出时自动重启；`dtbo-guard.sh` 拒绝 `file=` 路径穿越/子路径、校验实际备份与清单绑定、新增 `refresh`；WebUI/安装应用成功后刷新 SHA256 清单。

## WebUI 性能修复（v1.4.1）

- 首屏只等引擎门禁 + 第一帧监控：旧版约 12 次 root exec，现为 2 次（首屏后 120ms 再补 dmesg 与标题/功能数据）；功能/恒压/运行时解限/关于页首次进入才读。
- 每轮 tick 从 3 次 root exec + 4 次 `dmesg` 降到 1 次 exec；`dmesg` 每 5 轮（约 10 秒）1 次并保留 PPS 缓存；tick 单飞防定时器叠加；只有监控页轮询，切页/隐藏时停表。
- 指标格、电池信息、横幅、刻度改为复用节点只更新变化；`#refresh` 只刷当前页 + 引擎。
- 引擎门禁、恒压读失败保护、还原指引、12 键显示等全部保留；模拟 harness 126/126 断言通过，`check.sh`/全部 host 测试通过；真机 WebView 尚未验收。

## 切页降载与左右滑动（v1.4.4）

- 切页卡顿：`showView` 先切 DOM，再在下一帧后加载数据（`afterPaint`）；进功能页不再强制 `loadEngine(true)`；系统页与恒压日志加 15/10 秒缓存并合并 root shell，减少切页瞬间的命令风暴。
- 左右滑动：监控/功能/恒压/系统/关于五页支持左右滑动（左滑下一页、右滑上一页，首尾不循环）；只认明显水平滑动（≥56px、|dx|>1.5×|dy|、≤800ms），排除按钮/链接/输入/选择/标签/pre/日志/图表/横向滚动区，起点距屏幕边缘 28px 内不接管（留给系统返回手势）；仅 passive 触摸事件，不 preventDefault，纵向滚动与点击标签不变。
- 刷新按钮仍强制重读当前页与引擎；Ace6 参数/门禁规则不变；版本 v1.4.4-ace6.49（versionCode 53）；真机未验证。

## 门禁可视化修复（v1.4.3）

- 反馈：内核引擎/BL 锁定时功能开关“点不动但看起来很绿、不像禁用”。修复：
  - 被门禁禁用的开关改为灰阶 + 降低不透明度；每行插入「门禁禁用」标签，并给整行加 `is-gated` 弱化。
  - 功能页顶部插入 `#features-gate` 常显提示，写明是内核引擎/cvchg/BL 原因，并说明“点不动是门禁生效，不是页面卡死”。
  - `#apply` 附近提示改为「引擎门禁 · … · 已禁用写入」，即使没有待写入项也不再显示“分区内容与设定一致”。
  - 恒压页 `#cv-warn` 也会显示引擎门禁原因；开关渲染后重新套用门禁（避免懒加载后门禁视觉丢失）。
- 版本 v1.4.3-ace6.48（versionCode 51）；Ace6 参数与门禁规则不变；真机未验证。

## WebUI 进一步降载（v1.4.2）

- 针对 v1.4.1 仍反馈卡顿：首屏不再 120ms 后后台跑 `dmesg` 与 `prof list`（标题先显示 `PLQ110 · Ace6 充电模块`，功能页首次进入才读并更新 12 项计数）。
- 监控轮询从 2 秒放宽到 4 秒；PPS dmesg 仍每 5 轮（约 20 秒）一次，且可手动点刷新立即补一次；tick 单飞/非监控页停表保持。
- 其余门禁、恒压失败保护、还原指引、12 键、保存/还原逻辑不变。

## 审计修复摘要（v1.4.0）

- cvchg 模块带 `disable`/`remove` 标记且未加载时不再判 `installed`；已加载（sysfs 存在）仍算 running。
- 旧版 1/0/1 温控默认迁移改为一次性（`/data/obk/.ace6_ut_defaults_v1`），不再每次安装重置用户选择。
- 运行中每 5 秒重检引擎；一旦转为 kernel/未知，立即释放本 boot 的 voter/horae 并退出；`cv_daemon` 同步停止。
- 开机等待加 300 秒上限，超时只记日志退出，不写设备状态。
- 恒压 `cfg get/defaults` 读取失败时保留上次成功值并禁用保存，避免清空用户配置。
- WebUI `#revert` 禁用时给出原厂 dtbo 恢复指引；12 键（含 `PROPS_SPOOFED`/`BL_SOURCE`）全部显示；恢复原厂 dtbo 步骤见本节与 NOTICE/README 上方。
- `tests/profiles.sha256` 纳入 `check.sh` 实际校验；修掉恒真断言；未改 Ace6 规则参数。
- 三仓库致谢/许可已更新：battery-kit、charge-unthrottle（无 LICENSE 文件）；op13-cvchg（GPL-2.0-only；2027-01-02 起收编为 GPL 引擎，源码与许可全文保留）。
- 已知限制：直接以 root 调用 `obk`/`ui-config.sh set` 仍可绕过前端门禁（服务层门禁仍阻止实际强制/写 dtbo）；真机与恢复环境未验收。

## 多机型策略（2027-01-01）

- 当前运行期**只支持 PLQ110（Ace 6）**；Ace 6 的现行参数（PD/QC 27W、UFCS 120W/10.95A、PPS 10.95A、协议与温度策略等）保持当前设定，不再按“PPS 压回 55W”调整。
- 其他机型：当前不写入任何规则，维持原厂。以后扩展多机型时，**只允许 QC/PD 与 PPS 55W 两项通用调整，其余全部维持原厂**（不套用 Ace 6 的 UFCS 120W/PPS 10.95A/策略表/温控等参数）。
- 参考数据（均不参与运行期）：`docs/device-matrix-cvchg-v2.4.2-reference.md`（cvchg 59 SKU，GPL-2.0-only）与 `docs/device-matrix-battery-kit-reference.md`（battery-kit 8 机型/17 设备 ID，上游无 LICENSE）；unthrottle 没有机型表；两上游都没有可直接用的“其他机型 QC/PD + PPS 55W”规则。
- **多机型入口**：ChargeKit dtbo 规则仍只维护 PLQ110；多机型与运行时自动标定由完整版内置的 GPL 引擎（`engine/`，cvchg fork；`engine/ACE6-FORK.md`）承担。BL 解锁 + root 默认 coexist：分区静态规则 + 引擎动态辅助；引擎 UI 已内嵌为 WebUI 主界面顶部导航的「引擎/调参/诊断」三页（曲线/温控/解码，构建时注入同一页面，CSS 作用域 `#engine-root`，隐藏引擎自带底栏）。Lite 仍是纯 dtbo、不含引擎。

## 多环境自动匹配

安装时只读检测内核版本和 dtbo 段数，自动选择环境并校验组合；不匹配就拒绝写入：

| 环境 | 内核 | dtbo | 识别 | 使用规则 |
|---|---|---|---|---|
| 原厂 ROM / 原厂内核 | `6.6.x-android15-8` | 原厂 10 段 | `stock` | `PLQ110` |
| 我们的 R2 内核 | UTS 带 `ace6-r2`、或带 `/proc/ace6_health` 的旧 R2、或带 `bbr3`/`cifs` 标志的 R2 v1.0.4+（UTS 类似原厂） | 原厂 10 段 | `r2` | `PLQ110` |
| uwuAOSP 原厂内核 | `...-uwu` | uwu 12 段 | `uwu` | `PLQ110` |
| 我们的 uwu FinaSU 内核 | `...-uwu` | uwu 12 段 | `uwu` | `PLQ110` |

- uwu 原厂与我方 uwu FinaSU 共用 uwu dtbo 和 OPLUS `oplus_chg_v2` 栈，因此共用同一规则；Root 管理器（BakaSU/FinaSU）不影响充电路径。
- 机型别名：`OP6113L1`、`OP6113L1CN`、`ktm`、`ossi` 均映射到 `PLQ110`。
- 内核与 dtbo 组合不匹配（如 R2 内核 + uwu dtbo）或无法识别时，安装直接中止，不写分区。
- 安装结果写入模块 `env.conf`；`service.sh` 每次开机重新检测并刷新 `env.conf`（不写分区），刷内核后不需要重装模块。
- `SCREEN_RELAX=1` 会剥离开屏/策略票（HIDL/STRATEGY/USER/LED_ON），**不再移除 `COOL_DOWN`/`COOL_DOWN_VOTER`**；`SCREEN_RELAX=0` 保留原厂开屏限流。`THERMAL_RELAX=0` 仍保留 COOL_DOWN、BATT_TEMP 等温度票且不停 horae，并在 48/53°C 仍触发兜底；`THERMAL_RELAX=1` 才剥离 COOL_DOWN/COOL_DOWN_VOTER 并按 `BATT_TEMP_LIMIT`/`USB_TEMP_LIMIT` 兜底。
- 如果 `COOL_DOWN` 已为 0 但 `WIRED_ICL` 仍有 `SPEC_VOTER=2000`，那是规格票，不属于开屏解限范围；需要另查充电器/规格路径。

### 显示字段说明
- **协议 / 握手**：PD/QC 的握手功率按 USB PDO（`voltage_max/current_max`）与输入限流估算；UFCS/PPS/VOOC/SVOOC 按 OPLUS 协议功率（`cpa_power`）。`UFCS-oplus`、`VOOC-oplus`、`SVOOC-oplus` 表示 OPPO 私有/定制协议；`PD`、`QC`、`PPS`、`UFCS`、`DCP` 为通用协议。
- **输入**：USB 输入电压/电流/功率；**电池功率**：电池侧 2S 电压×电流。PPS 下 `WIRED` 日志的 ibus 字段可能是噪声（常见 6/9，不是 mA），输入行改用“USB VBUS × 电池侧串联电流（PPS 估算）”并标注；`协议 / 握手` 优先用 `/sys/class/oplus_chg/common/adapter_power`，没有再用 `cpa_power`。
- **CPA 上报功率** 已不进主界面：它是 OPLUS `wired_type_table` 的静态分类值（PD/QC 固定 18000mW），不代表 PD 合同/实际；PD 9V/3A 时仍可能报 18W。
- Host dry-run 已验证：原厂 dtbo 生效 30/1940/10 处，uwu dtbo 生效 36/2328/12 处；AVB 打包模拟通过。**真机尚未验证。**

## 开关配置

WebUI「功能」页的「开屏与温控解限」卡片提供：总开关 `ENABLE`、开屏 `SCREEN_RELAX`、温控 `THERMAL_RELAX`、停止 horae `STOP_HORAE`，以及电池/尾插温度上限输入。

也可以直接编辑：

安装后编辑：

```text
/data/adb/modules/cvchg/unthrottle/config.conf
```

常用开关：

```sh
ENABLE=1          # 总开关；0=完全不动 voter
SCREEN_RELAX=0    # 0=保留原厂开屏限流（v1.1.24 默认）；1=去亮屏/策略票（不剥 COOL_DOWN）
THERMAL_RELAX=0   # 0=原厂温控（兜底 48/53°C）；1=启用温控解限并按下面上限
BATT_TEMP_LIMIT=45
USB_TEMP_LIMIT=50
```

- `THERMAL_RELAX=1` 时，温度上限最高只能到 `MAX_BATT_TEMP_LIMIT=48` / `MAX_USB_TEMP_LIMIT=53`；`THERMAL_RELAX=0` 时兜底固定用这两个最高档。
- 温度兜底在任何开关状态下都会生效；触发时撤销本模块全部强制并恢复 horae，降到「上限 - 回差」以下才重新接管。
- 配置修改后约 1 秒轮询生效，无需重启；非法配置会被拒绝并保留上一有效值。
- 覆盖升级会保留旧 `unthrottle/config.conf`、`state/`、`.forced`，并备份用户配置到 `/data/obk/unthrottle-config.conf`；旧 `.forced` 只归档不清系统 force。v1.1.24 若旧配置正好是上一版默认组合（SCREEN_RELAX=1/THERMAL_RELAX=0/STOP_HORAE=1），会一次性迁移为全关，其他自定义值保留。
- 拔线、禁用模块、卸载只撤销本模块 `unthrottle/state/voters.conf` 里确认拥有的投票；系统自己强制或已被外部改值的 voter 不会被清零。
- 旧版 `.forced` 升级时归档到 `state/archive/`，不自动清系统 force 值。
- 修改温度或功率上限会显著增加发热与电池负荷，风险自担。

## Lite 版（v1.4.5-lite-ace6.50，同一 Release）

同页另发 `Ace6-ChargeKit-Lite-v1.5.0-lite-ace6.63.zip`，给**已解锁 BL + 永久 root、但不刷本项目内核**的用户：

- **仅 dtbo**：不包含 cvchg / 内核引擎切换，不提供“内核引擎接管”；不绑定内核版本/环境，不检查 stock/R2/uwu 白名单（任意内核只要 PLQ110 + dtbo 可读即可）。
- **保留 BL + 越狱门禁**：BL 明确解锁才写 dtbo；BL 锁定/未知拒绝；保留 `KSU_LATE_LOAD` / `KSU_RUNTIME_MODE` 的越狱/临时 root 检测并拒绝。
- **不要求刷本项目内核**，但需要 root（装模块、写 dtbo、unthrottle）。
- **模块 ID**：完整版为 `cvchg`；Lite 仍为 `ace6_charge_kit`。两者不能同装：Lite 检测到 `/data/adb/modules/cvchg` 会拒绝安装/停止服务；建议只装一个。配置/数据沿用 `/data/obk`。
- 功能与 UI 与 v1.4.4 共用（PD/QC 27W、UFCS 120W/PPS 10.95A、恒压、unthrottle、可视化门禁、左右滑页）；只去掉内核引擎/cvchg 与内核环境绑定。
- **安装时门禁**：BL 未解锁/未知、或越狱/临时 root 命中时 Lite **直接拒绝安装**（不再出现“安装成功但页面弹门禁”）；界面也不再显示 full 版“假回锁/内核引擎/cvchg”字样。
- 风险自担：Lite 不校验内核与 dtbo 是否匹配，也不检查 cvchg 是否运行；装过 cvchg/其他充电内核引擎的机器不要用 Lite，切回全功能版请卸载重装全功能 ZIP。
- 构建：`bash build.sh`（全功能）与 `bash build-lite.sh`（Lite）；测试：`bash tests/check.sh`、`sh tests/test-lite.sh` 等。
- 不包含内核引擎/cvchg 支持；`aapplle/op13-cvchg` 仅作为参数参考致谢，详情见 NOTICE。

## 双引擎与环境门禁（v1.3.0）

ChargeKit 有两条引擎路线，每次安装/开机只走其中一条，**绝不两条同时写**：

- **dtbo 引擎**（本模块）：battery-kit 规则写入 dtbo，开机由 OPLUS 充电模块读取；unthrottle 运行时剥离策略票作为配套。
- **内核引擎**（cvchg，GPL-2.0-only；完整版已内置在 `engine/` 子目录，作为一个模块统一安装）：由 cvchg 在内核侧负责动态控制（曲线、温控、新协议等）。默认 coexist 下分区静态规则优先、内核动态辅助；越狱/临时 root/BL 未解锁时同一完整包自动走内置引擎（不写 dtbo），无需另装纯引擎包。

### 只读检测

- **Bootloader（cmdline 权威，属性可能被 resetprop 伪装）**：读 `/proc/cmdline` 的 `oplusboot.verifiedbootstate=`（优先）、`androidboot.verifiedbootstate=`、`androidboot.flash.locked=`、`androidboot.vbmeta.device_state=`，以及 `getprop ro.boot.verifiedbootstate`、`ro.boot.flash.locked`、`ro.boot.vbmeta.device_state`。`oh_my_keymint` 等模块会把 `ro.boot.verifiedbootstate` / `ro.boot.flash.locked`（以及 `vendor.boot.verifiedbootstate`）resetprop 成 green/1，所以 **cmdline 的 vb 状态优先于属性**：
  - cmdline vb=orange（`oplusboot` 优先于 `androidboot`；且 cmdline 没有 `flash.locked=1`、没有 `vbmeta.device_state=locked`）→ `BL_STATE=unlocked`；**即使属性显示 green/1 也判 unlocked**，并标记 `PROPS_SPOOFED=1`；
  - cmdline vb=green，或 cmdline 无 vb 时 `flash.locked=1` / `vbmeta.device_state=locked` → `BL_STATE=locked`（优先于属性 orange）；
  - cmdline vb=orange 与 cmdline 的 `flash.locked=1` / `vbmeta.device_state=locked` 冲突，或 cmdline vb 为 yellow/red/其他，或 `oplusboot` 与 `androidboot` 均非 green 且不一致 → `BL_STATE=unknown`；任一为 green 优先判 locked（与实现/测试一致）；
  - cmdline 完全没有 vb 信息时才回退属性逻辑（locked 证据优先；属性 orange 或 `flash.locked=0` 才 unlocked；其余 unknown；cmdline 的 `flash.locked=0` 仍可作辅助解锁证据）；
  - 任何冲突/异常/读不到 → `BL_STATE=unknown`，**unknown 绝不写 dtbo**。
  - `PROPS_SPOOFED`：cmdline 判 unlocked 而属性显示 locked/green（`ro.boot.verifiedbootstate=green`、`ro.boot.flash.locked=1` 或 `ro.boot.vbmeta.device_state=locked`）时为 `1`，否则 `0`。
  - `BL_SOURCE`：最终判定走的是 `cmdline`、`props` 还是 `none`（完全没有信息）。
  - `VB_STATE` 输出有效 vb 状态（cmdline vb 优先，没有 cmdline vb 时用属性；冲突为 unknown）；`FLASH_LOCKED` 输出**有效** lock 状态，与 `BL_STATE` 对齐（unlocked=0、locked=1、unknown=unknown），不是原始属性值。属性被伪装的迹象看 `PROPS_SPOOFED`。
- **越狱临时 root**：`KSU_LATE_LOAD=1` 或 `KSU_RUNTIME_MODE=late-load|late_load|jailbreak`（KSU 系 LKM late-load）。`JAILBREAK=1/0` 只看这些标志，不用 BL 状态反推。
- **cvchg**：`/sys/module/cvchg` 存在 → `CVCHG_STATE=running`；内置引擎目录 `<模块>/engine/bin/cvchg` 或 `bin/ko` 存在 → `installed`（独立旧模块 `cvchg-legacy` 仅兼容检测）；否则 `missing`。
  - 测试/排障可用 `ACE6_CMDLINE_FILE`、`ACE6_GETPROP`、`ACE6_CVCHG_MODULE_DIR`、`ACE6_CVCHG_SYSFS` 覆盖数据源；默认值就是真机路径。

### 自动选择（AUTO）规则

按顺序命中第一条（`ENGINE_POLICY` 默认 `coexist`）：

| 顺序 | 条件 | ENGINE | ENGINE_REASON | 说明 |
|---|---|---|---|---|
| 1 | 越狱临时 root | `kernel` | `jailbreak` | 临时 root 下绝不写 dtbo；纯引擎路径 |
| 2 | `BL_STATE=locked` | `kernel` | `bl-locked` | cmdline 显示 green 或 cmdline 锁定证据 |
| 3 | `BL_STATE=unknown` | `kernel` | `bl-unknown` | 读不到/冲突，保守禁写 dtbo |
| 4 | `ENGINE_POLICY=dtbo`（BL 解锁） | `dtbo` | `bl-unlocked` | 纯分区；引擎 service 会读到该策略自行让位 |
| 5 | `ENGINE_POLICY=coexist` 且检测到 cvchg（installed/running） | `kernel` | `cvchg-present` | 引擎动态 + 分区静态规则（coexist 启动服务写全量） |
| 6 | `ENGINE_POLICY=coexist` 且无 cvchg | `dtbo` | `bl-unlocked` | 没有引擎，退回纯 dtbo |
| 7 | `ENGINE_POLICY=kernel/engine`（纯引擎） | `kernel` | `cvchg-present` 或 `engine-missing` | 不论是否检测到 cvchg 都保持内核模式，不写 dtbo |

附带变量：

- `KERNEL_ENGINE=cvchg`（cvchg running/installed）或 `missing`；是否接管看 `ENGINE`（`KERNEL_ENGINE` 只表示模块在不在，不等于正在运行）；
- `DTBO_WRITE_ALLOWED=1` 仅在 `ENGINE=dtbo` 时为 1，否则为 0；
- `JAILBREAK=0/1` 仅表示越狱标志（BL locked 不会让它变成 1）；
- `PROPS_SPOOFED=0/1`：cmdline 判 unlocked 但属性显示 locked/green（keymint/resetprop 伪装）；
- `BL_SOURCE=cmdline|props|none`：本次 BL 判定主要以哪一侧为准。

### ENGINE != dtbo 时的行为

- **安装（customize.sh）**：计算引擎并写入 `/data/obk/engine.env`；不写 dtbo、不做 dtbo 环境校验、不进入「推荐/逐项/仅安装」问答；**安装仍会完成**（`installed` 标记、文件权限、unthrottle 配置与状态保留/迁移照常）。会输出原因、当前引擎、是否检测到 cvchg，以及「ChargeKit 不会写 dtbo」；`cvchg` 缺失时提示先安装 cvchg，不中断安装。
- **开机（service.sh）**：写 `/data/obk/engine.env`，写一行日志说明原因与内核引擎状态；不启动 unthrottle/watchdog/cv_daemon、不改 `module.prop`、不做环境刷新。`coexist` 且 BL 解锁/非越狱时，按配置写全量静态规则（PD/QC 27W、UFCS/PPS、soc_smooth 及用户开启项；重启生效）；`kernel/engine` 且此前写过 dtbo 时自动尝试还原为原厂。之后 `exit 0`。
- **unthrottle（unthrottle/service.sh）**：启动后先检查引擎；`ENGINE != dtbo` 时写一行日志并 `exit 0`，不写任何 voter（watchdog 看到 0 会停止）。
- 引擎判定每次安装/开机都会重新计算：之后若 BL 解锁且没有 cvchg/越狱，开机服务会回到 dtbo 路径；但 `ENGINE != dtbo` 期间完成的安装不会自动补写 dtbo，需要重启后在 WebUI 点应用（或重新安装）。

### 查看引擎状态

只读脚本，不写任何文件，总是 exit 0：

```sh
sh /data/adb/modules/cvchg/bin/engine-status.sh
```

真机 BL 已解锁、无 cvchg 时类似：

```text
ENGINE=dtbo
ENGINE_REASON=bl-unlocked
BL_STATE=unlocked
VB_STATE=orange
FLASH_LOCKED=0
JAILBREAK=0
CVCHG_STATE=missing
KERNEL_ENGINE=missing
DTBO_WRITE_ALLOWED=1
PROPS_SPOOFED=0
BL_SOURCE=cmdline
```

同一台机器装了 `oh_my_keymint` 后（属性被 resetprop 成 `ro.boot.verifiedbootstate=green`、`ro.boot.flash.locked=1`，cmdline 仍是 `oplusboot.verifiedbootstate=orange`）输出会变成：

```text
ENGINE=dtbo
ENGINE_REASON=bl-unlocked
BL_STATE=unlocked
VB_STATE=orange
FLASH_LOCKED=0
PROPS_SPOOFED=1
BL_SOURCE=cmdline
```

判定仍走 dtbo；`PROPS_SPOOFED=1` 只是提示属性被伪装，不影响 `ENGINE`。

安装与开机也会把同一份内容写到 `/data/obk/engine.env`，可直接 `cat`。

### 与 cvchg 的关系与注意

- 机型参考数据：
  - [`docs/device-matrix-cvchg-v2.4.2-reference.md`](docs/device-matrix-cvchg-v2.4.2-reference.md)：cvchg v2.4.2 历史 59 SKU 表（含 PLQ110；GPL-2.0-only 来源、只作参考，不是运行时数据库；现行 cvchg HEAD 已无静态机型表）。
  - [`docs/device-matrix-battery-kit-reference.md`](docs/device-matrix-battery-kit-reference.md)：battery-kit v1.0.2 的 8 机型/17 设备 ID 参数参考（上游无 LICENSE、未验证，不参与运行期）；unthrottle 没有机型表；两上游都没有可直接用的“其他机型 QC/PD + PPS 55W”通用规则。Ace 6 当前参数不变。

- cvchg 引擎本身**不写分区**；完整版已把引擎内置到同一模块的 `engine/` 子目录（开机由 `service.sh` 按模式拉起），GPL 源码在仓库 `engine/`；越狱/临时 root 也用同一完整版（自动识别），不再单独发布纯引擎 ZIP。
- **不要同时运行 ChargeKit 的 unthrottle 与 cvchg**：**引擎策略开关**（2027-01-02 起）：`/data/adb/modules/cvchg/engine_policy`，内容 `dtbo`（纯 dtbo）/ `kernel`（纯引擎，别名 `engine`）/ `coexist`（默认，引擎 + dtbo），改后需重启。
- `dtbo`（纯 dtbo）：全功能走 dtbo；引擎 `service.sh` 读到该策略且 ChargeKit 可写 dtbo 时**自行让位**（不加载 ko、不启动看守），避免双写 voter / DT 上限被引擎当 cap。纯引擎（无 ChargeKit 或 ChargeKit 被禁用）仍正常跑，供越狱/临时 root。
- `kernel` / `engine`（纯引擎）：只要内置/外置引擎在（installed/running）就让位给引擎，ChargeKit 不写 dtbo；未检测到引擎也保持内核模式并提示重刷完整包，不偷偷退回 dtbo。若之前写过 dtbo，启动时会自动尝试还原为原厂（当前 boot 仍用旧 DT，需重启；失败会写日志提示）。
- `coexist`（默认，引擎 + dtbo）：引擎照常运行；分区写**全量静态规则**（按配置：`src/module/profiles/PLQ110.rule` 的 PD/QC 27W、UFCS/PPS、soc_smooth，及用户开启的 rm_lcf/ddrc/batt_therm 等）；内核只做动态辅助（闭环、PI 温控、旁路、Mode A1、诊断）。**分区优先，内核辅助**：BL 已解锁 + 永久 root 时默认 coexist，启动按配置写入全量静态规则（内核不稳定时静态功能仍在）；内核 fork 的 `pdqc_cap_ma`（PD/QC 27W）与动态控制作为辅助叠加。**默认不是纯内核模式**：`ENGINE_POLICY=coexist`；WebUI 显示「共存模式（分区优先）」并允许修改/应用 dtbo 静态项与还原（写 dtbo 后需重启让内核读取新 DT）；`unthrottle` 在 coexist 下不启动。手动 `sh /data/adb/modules/cvchg/bin/coexist-apply.sh apply|revert|status`。需要 BL 已解锁、非越狱。**只有临时越狱或 BL 未解锁（不能写分区）才自动走纯引擎**。
- 协议识别：`bin/protocol-detect.sh` 读 `/proc/oplus-votable` 与 `/sys/class/oplus_chg`，输出 `wired/pdqc/ufcs/pps/svooc/recommend`；coexist 只在检测到有线基础（WIRED_ICL/电池节点）时写静态项；动态协议是否启用由引擎按实际协议/设备树自动决定。**智能阈值**：写入按规则表动态从原厂节点取值/按合理上限提升（如 PD/QC 3A、UFCS/PPS 10.95A）；内核看守的 PD/QC 目标同样读取原厂 SPEC_VOTER 后再决定是否提升，原厂已达标就保持不动。
- 模式助手：`sh /data/adb/modules/cvchg/bin/engine-policy.sh status|auto|set <dtbo|engine|kernel|coexist>`。`auto` 推荐规则：**临时越狱 / BL 未解锁 → 纯引擎（engine，不写 dtbo）**；**BL 已解锁 + 永久 root：有内置引擎 → coexist（分区优先，全量静态规则 + 内核动态辅助）**；仅当引擎缺失时才退到纯 dtbo；写入后重启生效；当前不会在开机时自动改用户的策略文件。
- BL 锁定/越狱时仍由内核引擎接管（ChargeKit 无写权限），Lite 检测 cvchg 即拒绝/停用。想用 ChargeKit unthrottle 就不要再让 cvchg 接管，二选一。
- 临时 root（SukiSU LKM 活载）没有开机自启，这个不在本模块处理范围（暂不处理）；临时 root 下本模块只安装、不写 dtbo、不投票。
- **属性伪装（oh_my_keymint 等）不再误判**：只 resetprop `ro.boot.verifiedbootstate` / `ro.boot.flash.locked` 成 green/1，而 `/proc/cmdline` 仍是 `oplusboot.verifiedbootstate=orange` 时，判 `unlocked` + `PROPS_SPOOFED=1`，继续走 dtbo；只有 cmdline 明确 green/锁定证据才判 `locked`（内核引擎模式）。`vendor.boot.verifiedbootstate` 不参与判定。
- cmdline 与属性都读不到，或 cmdline 内部冲突（orange + `flash.locked=1` 等）才判 `unknown`，同样不写 dtbo。
- 安装时的 BL 检测依赖 `getprop` 与 `/proc/cmdline`；读不到 BL 证据会判 `bl-unknown`：模块照常装好但本次不写 dtbo；若连机型也读不到会在机型校验处中止（同样不写 dtbo）。recovery 环境请确认能读到机型/BL 信息，否则建议在 Android 内安装/应用。

## 工作原理

- **DTBO（静态）**：`pdqc_27w` 与 `ufcs120_pps65` 通过 battery-kit 的规则引擎写入 dtbo 分区，开机由 OPLUS 充电模块读取。此过程需要写 dtbo，属于分区级修改，**不是 NoMount 挂载**。
- **运行时（no system writes）**：unthrottle 通过 `/proc/oplus-votable` 强制投票结果，不写 `/system` 或 `/vendor`；拔线/禁用/卸载可恢复。
- **不改 GKI Image**，也**不重建 `oplus_chg_v2.ko`**；当前方案不需要改内核 Image。

## 电池 2S 换算（v1.2.2）

- 电压、功率、关机电压、曲线电压/功率统一按 2S（×2）显示；电池组电压原始读数也×2；监控横幅同样按 2S 显示并保留单节备注。
- 电流是串联电流（2S 两条电芯同电流），容量是串联 mAh，均不×2；指标格、电池信息与曲线提示均标注“串联/不×2”。
- 图表按实际像素设置 viewBox，窄屏下文字与图形不再横向压扁。

## WebUI 外观（v1.2.0 / v1.2.2 自适应）

WebUI 为 COUI / ColorOS 风格：浅色卡片 + 绿色强调、圆角层叠、深色自适应、移动端优先；保留监控/功能/恒压/系统/关于五页。v1.2.2 同步流式自适应（`clamp` 布局、窄屏收紧、触控热区、`focus-visible`、长 pre 滚动、弹层去模糊）与高风险二次确认；不改变任何充电策略。

## 安装与回滚

安装前必须：

1. 确认 bootloader 已解锁，并有可靠回刷路径；
2. 用 battery-kit 的流程备份原厂 dtbo，并**把备份拷到电脑**；
3. 确认没有同时安装旧版 `oplus-battery-kit` 或独立的 `oplus-charge-unthrottle`；
4. 先在 PLQ110 / R2 环境确认模块 ID 与 dtbo 分区正常。

安装后只读验证：

```sh
cat /sys/class/power_supply/usb/input_current_limit
cat /sys/class/power_supply/usb/voltage_now
cat /sys/class/power_supply/usb/current_now
cat /sys/class/oplus_chg/common/adapter_power
cat /sys/class/power_supply/battery/temp
cat /proc/oplus-votable/WIRED_ICL/status
cat /proc/oplus-votable/COOL_DOWN/status
# 设备侧检查脚本在仓库 tests/device-check.sh，可 adb push 到手机后运行：
# sh /data/local/tmp/device-check.sh
```

回滚：

- 先断开充电器；
- 在 WebUI 点「还原为原厂」，或刷 `obk-restore.zip` / fastboot 回刷原厂 dtbo；
- unthrottle 设 `ENABLE=0` 或直接禁用/卸载模块；
- **卸载模块不会自动还原 dtbo**，必须先还原 dtbo；v1.1.24 起卸载脚本会输出提示并写入 `/data/obk/DTBO-UNINSTALL-REMINDER.txt`，原厂快照/救砖备份/用户配置保留。

## 升级与旧配置

- 首次安装或从上游 `oplus-battery-kit` 升级时，`/data/obk/config` 可能残留 `ddrc=1`、`lock_votes=1`、`chg_boost=1`。
- `v1.0.2-ace6.7` 起会做一次性的 `.ace6_defaults_v1` 迁移：把 `ddrc`、`lock_votes`、`chg_boost`、`rm_lcf` 等改回保守默认，之后不再覆盖用户选择。
- 如果 WebUI 显示“待写入”，先点“应用并重启”；若仍反复出现，检查是否有旧版模块/旧规则在同时写 dtbo。

## 构建

```bash
bash build.sh
bash build-lite.sh
```

输出：`dist/Ace6-ChargeKit-<version>.zip` 与 `.sha256`。

说明：`src/module/bin/obk` 是上游 battery-kit 提供的预编译 aarch64 静态二进制；本仓库不再编译 `obk`，`build.sh` 做模块打包、版本校验和哈希。

## 测试与兼容性

```bash
bash tests/check.sh     # 主机侧：shell 语法、规则解析、默认项、包结构、WebUI 门禁静态断言
sh tests/test-engine.sh # 主机侧：BL/越狱/cvchg 检测与引擎选择（fake getprop + keymint 伪装用例）
sh tests/test-unthrottle.sh # voter 所有权/温度/配置/锁 host 测试
sh tests/test-service.sh    # service 级锁/看门狗/门禁测试
sh tests/test-dtbo.sh       # DTBO 备份 SHA256/还原 guard 测试
sh tests/test-pps.sh        # PPS 静态/解析（真机项 SKIP）
sh tests/device-check.sh    # 设备侧只读兼容性检查（需在手机上运行）
```

CI（`.github/workflows/ci.yml`）在 push / PR / 手动触发时执行：`check.sh`、`test-unthrottle.sh`、`test-engine.sh`、`test-service.sh`、`test-pps.sh`、`test-dtbo.sh`，随后 `build.sh` 并上传产物。

**兼容性现状：**

| 项目 | 状态 |
|---|---|
| PLQ110 规则解析 | 已通过主机侧验证 |
| 模块 zip | 已通过主机侧构建/完整性校验 |
| 真机 dtbo 写入/回滚 | **尚未验证** |
| `SCREEN_RELAX` / `THERMAL_RELAX` 运行时行为 | 逻辑已实现，**待真机验证** |
| 其它 OPLUS 机型 | 当前运行期只支持 PLQ110；其它机型不写规则、维持原厂；以后扩展只允许 QC/PD 与 PPS 55W，其余原厂 |

## 风险与免责声明

- 修改 dtbo 有变砖风险；写坏后手机内备份取不出来，必须提前拷贝到电脑。
- 提高充电功率/温度墙会导致发热、电池加速衰减、鼓包、损坏甚至起火。
- 本仓库与一加/OPPO 无关联，未获认可或授权；本仓库整体按 GPL-2.0-only 发布；`battery-kit`、`charge-unthrottle` 上游没有 LICENSE（版权归原作者），`cvchg` 为 GPL-2.0-only 并已收编为 `engine/` 引擎。
- 本仓库按“现状”提供，不附带任何担保；使用风险自担。

## 目录

```text
.
├── README.md
├── NOTICE.md
├── build.sh
├── tests/
│   ├── check.sh
│   └── device-check.sh
├── .github/workflows/ci.yml
└── src/module/          # 模块实际内容
    ├── module.prop
    ├── customize.sh / service.sh / uninstall.sh
    ├── bin/obk
    ├── profiles/
    ├── unthrottle/
    └── webroot/
```

## 发布方式

- ChargeKit 单独发布模块 ZIP（`v*` Release，如 [v1.3.2-ace6.44](https://github.com/yjysy2004/Ace6-ChargeKit/releases/tag/v1.3.2-ace6.44)），并与 Kernel Center 一起出现在统一内核 Release 页。
- **AnyKernel3 不内嵌模块**（FinaSU 的 AK3 校验拒绝含 `module.prop` 的 ZIP）；刷完内核重启后，在 FinaSU 管理器 → 模块 分别安装 Kernel Center 与 ChargeKit，再重启一次。
- 历史 Release 保留作回退记录；`v1.3.1-ace6.43`（误把 Ace6 PPS 压回 55W）已删除，由 `v1.3.2-ace6.44` 取代。
