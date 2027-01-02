# 完整版统一包（内置 GPL 引擎）v1.5.0-ace6.63

## 背景

此前发布页把「ChargeKit 完整版（dtbo）」与「GPL 引擎（独立 cvchg 模块）」分开发布，完整版里没有引擎，曲线/温控/解码/诊断等引擎 UI 要另刷 cvchg 才有——这不符合「完整版要包含全部功能」的预期。v1.5.0 起改为**完整版单一模块包内置 GPL 引擎**。

## 包结构（完整版 ZIP）

```
module.prop                 # id=ace6_charge_kit，版本 v1.5.0-ace6.63
customize.sh / service.sh    # 一键安装；按 engine_policy 处理三模式
post-fs-data.sh             # 转发 engine 的陈旧状态清理
uninstall.sh                # 先撤 unthrottle，再调 engine/uninstall.sh
bin/obk                     # dtbo 规则引擎
bin/cvchg                   # 转发脚本 -> engine/bin/cvchg（CLI/WebUI 共用）
engine/                     # 内置 GPL 引擎（cvchg v2.6.0-beta.1-ace6.1 fork）
  bin/cvchg                 # Rust 静态二进制
  bin/ko/*.ko               # 5 个 KMI（6.6 / 6.12-5 / 6.12-6 / 6.1 / 6.18）
  bin/pdqc-watch.sh webui.sh
  service.sh post-fs-data.sh uninstall.sh cvchg.conf README.md module.prop
  webroot/                  # 引擎自带 WebUI（保留在 engine/ 内）
webroot/                    # ChargeKit WebUI
  index.html app.js app.css
  engine/                   # 引擎 WebUI（index.html、style.css、js/*）
profiles/ unthrottle/ lib/ META-INF/ LICENSE NOTICE.md licenses/GPL-2.0.txt
```

- 完整版启动流程：`service.sh` 按 `engine_policy` 选择模式；`coexist` 写全量静态规则，`kernel/engine` 视情况还原 dtbo；随后 `exec engine/service.sh` 拉起内置引擎（带 `ACE6_EMBEDDED_ENGINE=1`）。`dtbo` 纯分区模式不拉起引擎。
- 引擎自身仍是自包含目录：`MODDIR=<模块>/engine`，配置 `engine/cvchg.conf`、日志 `engine/logs/`、ko 在 `engine/bin/ko/`；`bin/cvchg` 转发脚本让引擎 WebUI 的 `MODDIR/bin/cvchg webui` 调用可用。
- 内置引擎 WebUI 不再是单独页面：构建脚本 `scripts/embed-engine-ui.py` 把引擎 DOM 注入主界面 `#view-engine > #engine-root`（ChargeKit 导航新增「引擎」标签，内含引擎总览/调参/诊断三页），引擎 CSS 全部加 `#engine-root` 前缀隔离，引擎 `toast` 重命名 `cvToast` 避免与 ChargeKit 冲突；`DEFAULT_MODULE_DIR` 改写为 `/data/adb/modules/ace6_charge_kit`。引擎 `webroot/index.html` 不再随包发布。
- **不再单独发布纯引擎 ZIP**：完整版自动识别越狱/临时 root / BL 未解锁（不写 dtbo，直接走内置引擎）；若系统里仍残留旧的独立 cvchg 模块，内置/独立引擎有互斥让位逻辑避免双引擎（日志 `engine-yield.log`），建议卸载旧 cvchg。历史 v1.4.x 发布页的独立引擎包仅配套旧版完整版（旧完整版不含引擎），新用户无需下载。
- 构建：`ENGINE_RUST_BIN=<cvchg> ENGINE_KO_DIR=<5 ko 目录> bash build.sh`（缺引擎二进制会报错，防止再产出「无引擎的完整版」）；`SKIP_ENGINE=1` 仅用于 CI 打包结构测试。`engine-build.yml` 的 pack job 产出完整版 + Lite 两套 ZIP（不再产出/发布独立引擎包；Rust/ko artifact 仅作为完整版输入）。

## 数据兼容

- 升级完整版：`customize.sh` 保留旧 `engine/cvchg.conf`、`engine/pdqc_27w`、`engine/devicepolicy.orig.xml` 和 `engine/logs/`（清理锁与瞬态），并可从旧独立 `/data/adb/modules/cvchg` 迁移同名配置；检测到独立 cvchg 模块时提示卸载以免重复。
- 引擎配置文件位置从独立模块的 `cvchg.conf` 变为完整包内 `engine/cvchg.conf`；迁移逻辑已覆盖升级路径。

## 验证

- `tests/test-unified-package.sh`：用占位引擎二进制验证统一 ZIP 结构（engine/bin/cvchg、5 ko、engine/service.sh、webroot/engine UI、bin/cvchg 转发、root post-fs-data、uninstall 清理）、`SKIP_ENGINE=1` 仅开发用、缺引擎二进制时构建必须失败；CI 与验收模拟均运行。
- 全套 Host 测试（dash 与 Android mksh，PATH sh→mksh）：engine 440、service 74、unthrottle 107、dtbo 19、pps 2、lite 22、modes 15、engine-pdqc、unified package；形式化 61 checks。
- 真机仍按 master 要求暂缓（Ace 6 不参与评估）；统一包的实际开机启动顺序、引擎 UI 在 KernelSU WebView 中的显示与双引擎互斥仍需真机复核。
