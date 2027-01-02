# GPL 引擎 + PD/QC 27W：交叉审核、修复与形式化验证（2027-01-02）

## 1. 审核与形式化产物

- 独立交叉审核报告：[review-gpl-engine-pdqc-20270102.md](reviews/review-gpl-engine-pdqc-20270102.md)（task-5，审查基线 `10716d9` 与修复建议；P0/P1 的最终状态见本文 §2）。
- 形式化/穷举验证报告：[formal-invariants-pdqc-20270102.md](reviews/formal-invariants-pdqc-20270102.md)（task-6，快照 `ff0c00a`，60 checks，0 个硬不变量失败）。
- 可运行模型：[formal-model/README.md](formal-model/README.md)（`python3 verify_all.py`；Python 3 + dash + Android mksh，无外部依赖）。
- 最终代码提交：`5859567` / `60b1d51`（在 `ff0c00a` 基础上修 DT model fallback 死分支与看守 PID 复用）。

## 2. 审核发现与修复状态

| 编号 | 审核发现 | 修复/状态 |
|---|---|---|
| P0-1 | 看守在 ko 加载前启动、见不到 `pdqc_cap_ma` 就直接退出 | **已修**：看守先等待 `pdqc_cap_ma` 与控制器锁 `logs/.cvchg.lock`（最多 120s），再进入循环 |
| P0-2 | 看守读通用 `power_supply/battery/charge_type`（Ace 6 是 `Fast`/`N/A` 字符串），永远匹配不到 6/7/11/12 | **已修**：改从 OPLUS `battery_log_head/battery_log_content` 解析 `charge_type` 列；行为测试覆盖 6/7/11/12、8、`Fast` |
| P1-1 | 新增参数未 bump `ko_abi`，旧 ko 会被判 AlreadyCurrent | **已修**：`CVCHG_KO_ABI`/`EXPECTED_KO_ABI` 10→11，Rust/C 一致并加断言 |
| P1-2 | `pdqc_cap_ma` 脱离引擎生命周期/FAILSAFE/卸载清理 | **已修**：加入 `clear_kernel_hooks_opts`；看守随控制器锁消失/disable/remove 退出写 0；PID 文件清理 |
| P1-3 | PD/QC 模式切换存在约 1 秒误抬窗 | **已修（缩小）**：轮询 0.25s、进入需连续 2 次确认、离开立即写 0；仍残留 ≤约 0.25s 采样窗（见 §3） |
| P1-4 | Lite 与引擎互斥只有文档、无代码门禁 | **已修**：Lite `engine_select` 检测 cvchg 并拒绝安装/停止服务；Lite UI 显示“检测到内核引擎” |
| P1-5 | `build-engine.sh` 上游二进制兜底会产出“fork 版本 + 无 pdqc 的 ko”坏包 | **已修**：移除兜底，缺 `ENGINE_RUST_BIN`/`ENGINE_KO_DIR` 直接报错；发布包必须来自 fork 构建 |
| P1-6 | Ace 6 默认开启但未真机验收 | **保留默认开启（实验性）**：README/release notes 明示未真机验收；可用 `/data/adb/modules/cvchg/pdqc_27w=0` 关闭 |
| P2 | trap 不退出、pidfile/PID 复用、`kstrtoint(base=0)`、接受 1..799、DT fallback 死分支、注释措辞、GPL 二进制/源码包不完整、升级丢失 marker、workflow 权限 | **已修**：`trap cleanup; exit 0`；PID 进程身份校验；base 10 且仅接受 0/800..5000；`_model` 非空才用 getprop 否则回退 DT；说明改为“既有 voter 原样保留”；二进制包附 LICENSE/NOTICE/GPL 文本；源码 ZIP 附 build-engine/workflow/test；安装保留 `pdqc_27w`；workflow `contents: read` |

## 3. 形式化结论与残余假设

**已验证（模型/真实脚本）**：
- 钩子状态空间 691,488 组穷举：`cap=0` 恒等、只改 `WIRED_ICL` 的 `SPEC_VOTER`、只升不降、输出∈{cur,cap}、≥800 才抬、只改 `regs[3]`、不改其他 voter；setter 闭包、jiffies 回绕、十进制解析。
- 看守（dash 全量 + mksh）：目标矩阵、battery_log 列解析、等待 PARAM+CTLLOCK、2 次 debounce、离开立即 0、退出/信号写 0、单实例、disable/remove、120s 超时。
- 门禁（18 状态 + 实际脚本）：全功能 BL/越狱/cvchg 门禁；Lite 已拒绝 cvchg 同装；安装/运行/unthrottle 在门禁状态不进入 `obk`/不写节点。

**未覆盖/假设（不可由本轮模型保证，需真机）**：
- 真机内核/kprobe/ABI、`WIRED_ICL` 的 Min 聚合与厂商安全票、`charge_type` 枚举语义、`battery_log` 真实格式/时序、SELinux/其他 root 写者、suspend 时 jiffies 行为、内核 3s 新鲜度与看守调度停顿。
- 残余边界：H10b 并发双读可在 cap 由 3000→0 的瞬间多抬一次；H-OBS1 钩子自身不重新 clamp（依赖 setter）；marker 非法值保持机型默认；6.1 KMI 本次构建 runner 卡在依赖安装，发布包暂未含 6.1 ko（缺省降级纯用户态）；Ace 6 PD/QC 27W 尚无真机验收。
- 下一步真机清单见审核报告 §7：冷启动 `ko_abi=11`/`pdqc_cap_ma`、`WIRED_ICL/status` 前后、PD↔SVOOC/UFCS/PPS/QC/拔插切换、息屏 >5 分钟、disable/rmmod/卸载/软重启。

## 4. 内核与分区共存（下一步统合方向）

**已实现（2027-01-02，v1.4.11）**：`coexist` 可用——引擎动态控制 + dtbo 仅 PD/QC 27W 最小静态规则（`profiles/PLQ110.rule`）；助手 `bin/coexist-apply.sh apply|revert|status`；WebUI 在 coexist/kernel 且可写时允许还原 dtbo；`kernel` 模式自动还原不误伤 coexist。

**已实现（2027-01-02，v1.4.10）**：`ENGINE_POLICY` 进入引擎状态（WebUI 12 键）；`policy=kernel` 且 BL unlocked/非越狱时 WebUI 允许“还原为原厂 dtbo”（切内核优先后清静态规则，重启生效）。

**已实现（2027-01-02，v1.4.9）**：默认分区优先（`engine_policy=dtbo`）：ChargeKit 走 dtbo，引擎启动时自行让位；`engine_policy=kernel` 时内核优先（cvchg 模块存在即让位，启动时自动尝试还原 dtbo；`coexist` 预留）。`installed` 未运行回退已被策略开关取代；审计发现的 test-service 挂起、运行中切换残留与 DT 上限风险按此处理。

- 当前：GPL 引擎（cvchg fork）负责内核侧动态控制；ChargeKit dtbo 负责静态分区参数；全功能 ChargeKit 在检测到引擎时让位，避免双写 voter。
- 下一阶段可按分工共存：
  1. dtbo 只保留静态/低风险项（例如 Ace 6 PD/QC 27W 的 `pd-iclmax/qc-iclmax/input-power-mw`，以及 `soc_smooth` 等非控制项）；
  2. 内核引擎负责动态项（闭环 CV、PI 温控、旁路让渡、Mode A1、T_FG、诊断/曲线）；
  3. 显式所有权表：引擎接管的协议（UFCS/SVOOC/PPS）ChargeKit 不启动 unthrottle；PD/QC 可由 dtbo 或内核钩子其一负责（两者同值不冲突）；
  4. 统一安装器/UI 与回滚路径，避免两个 ZIP 的手工切换。
- 本轮先把“架构审计 + 形式化 + 安全可发布基线”做扎实；统合合并仍按上述分工推进，不需要在 dtbo 与内核之间做二选一的长期绑定。

## 5. 当前形态（v1.4.15-ace6.60，HEAD `8a9b903`）

- 三种模式：`coexist`（默认；BL 解锁 + 永久 root：分区优先写**全量静态规则**，内核只做动态辅助，内核不稳定时静态功能仍在）、`dtbo`（纯分区）、`engine`/`kernel`（纯引擎，临时越狱/BL 未解锁用；未装 cvchg 也保持内核模式并提示）。
- `engine-policy.sh`：`auto` 按“越狱/BL 未解锁→引擎；BL 解锁+root→有 cvchg 则 coexist，无则 dtbo”推荐并切换。
- PD/QC 27W 内核钩子：所有机型默认开启、目标 `auto` 读取 `WIRED_ICL` 原厂 `SPEC_VOTER`（<3000→3000，3000–5000 保持，>5000→5000，缺失→3000）；`pdqc_27w=0` 关闭。
- 形式化模型更新到 HEAD。再核结果：**61 checks，0 硬不变量失败、0 counterexample**；覆盖默认全机型开启、动态目标模型、三模式选择与引擎让位行为。真机验收按 master 要求暂缓（Ace 6 不参与评估）。

## 6. 第 4 轮审计剩余项处理（v1.4.16，2027-01-02）

- P1-1 让位不撤销运行时修改：**已修**。`unthrottle/service.sh` 在引擎门禁/运行中切换让位时调用 `undo_runtime_changes`（停 cv_daemon、`faketemp off`、`lockvotes off`、关闭的协议恢复 on，仅撤销当前处于生效/开启态的项）；`test-service.sh` 新增 6 项断言。
- P1-2 stale `.cvchg.lock`：**已不再作为门禁输入**（coexist 默认对 `installed` 即让位、engine 策略恒内核；锁只由 cvchg 自身 `clean_stale_cvchg_lock` 清理）；当前风险是“已安装但引擎起不来仍让位”，已由 coexist 分区静态规则兜底静态功能。`cvchg_detect` 仍按 sysfs/模块文件判 running/installed。
- P1-3 ddrc witness/verify：**保留风险**（规则语义未变、默认关闭），记录在 `docs/upstream-merge-status-20270102.md` §5；未做真机逐字节验证。
- P1-4 installed/无锁提示与 `KERNEL_ENGINE` 语义：**部分修**。`service.sh` 的 dtbo 路径也写 `engine.env`；README 补充 `KERNEL_ENGINE` 不等于运行中；WebUI 在 dtbo + cvchg 已安装时显示 `cvchg 已安装（策略=…）`；coexist 文案更新为“分区全量静态规则 + 内核动态辅助”。
- P1-5 形式化模型：**已修**，模型默认快照为 HEAD、61 checks / 0 counterexample；内嵌模型改为三模式并含 Lite 拒绝 cvchg。
- P2-2：`reset_env` 清理 `logs/`；`test-lite.sh` 加入 CI 与 `acceptance-sim.yml`；P2-3：`obk-musl.yml` 固定上游 commit `5caa46b3193937c75fe63d57421aca2149229b54`；P2-4 文档已按三模式更新。
- 修复的额外缺陷：`engine_policy` 文件写 `engine` 时 `engine_policy_read` 未识别（回退 coexist）；`undo_runtime_changes` 中 `$_O` 带空格被引号包成单命令导致撤销不执行——均已修并测试。

## 7. 完整版统一包（v1.5.0-ace6.63）

- 完整版 ZIP 已内置 GPL 引擎（`engine/` 子目录：Rust `cvchg`、5 KMI `ko`、`pdqc-watch.sh`、曲线/温控/诊断 WebUI），不再是「dtbo 完整版 + 另装 cvchg」两包。见 `docs/unified-full-package-20270102.md`。
- `env.sh` 识别内置引擎（`<模块>/engine/bin/cvchg`）与独立 cvchg 模块；ChargeKit 侧 `service.sh` 按模式写静态规则后拉起内置引擎；`uninstall.sh`/`post-fs-data.sh` 接入引擎清理；独立 cvchg 服务检测到内置引擎时让位。
- 新增 `tests/test-unified-package.sh`（占位引擎二进制验证 ZIP 结构、UI 入口、转发脚本、清理钩子与缺引擎失败）；`engine-build.yml` 产出完整版+Lite+独立引擎三套 ZIP。
