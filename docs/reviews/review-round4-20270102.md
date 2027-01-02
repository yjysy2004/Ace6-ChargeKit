# ChargeKit v1.4.8（1170230）交叉审计报告

- 审计对象：`/root/ck2` HEAD `1170230`（`v1.4.8-ace6.53`）
- 审计方式：只读代码与测试；未修改 `/root/ck2`；实验与临时快照均在 `/tmp`
- 审计日期：2027-01-02（CST）
- 重点：`engine_select` fallback、`KERNEL_ENGINE=cvchg`+`ENGINE=dtbo` 组合、unthrottle 5s 让位、obk v1.0.3 musl 与 common.rule 合并、测试覆盖、与既有设计一致性

## 0. 结论摘要

**不建议直接按 v1.4.8 发布。** 有 1 个 CI 阻断回归和 1 个 fallback 引入的 dtbo 残留/还原死锁问题；其余为让位清理、残留锁、ddrc 语义、文档与验证资产失配。

| 级别 | 编号 | 问题 | 状态 |
|---|---|---|---|
| P0 | P0-1 | `tests/test-service.sh` 仍断言旧门禁（`installed` 即让位），在 v1.4.8 上挂起并连锁失败 23 项；CI 会跑它 | 已复现 |
| P0 | P0-2 | `installed` 无锁回退 dtbo 允许“先写 dtbo、后启引擎”；引擎接管后 dtbo 残留、WebUI 禁止还原、卸载不还原，且 cvchg 会从 DT 读到被改写的参数 | 代码链路已确认，影响条件性 |
| P1 | P1-1 | 让位只释放 unthrottle voter/停 `cv_daemon`，不撤销 obk 的 `fake_temp`/`lock_votes`/`proto` 关闭/UFCS 认证等运行时修改 | 代码已确认 |
| P1 | P1-2 | `.cvchg.lock` 只查存在性，不校验 pid 存活；残留锁导致 ChargeKit 永久让位 | 已实验复现 |
| P1 | P1-3 | `common.rule` ddrc 的 `witness`/`verify` 与升级语义存在误报/部分写入风险，PLQ110 未真机验证 | 规则语义分析，待真机确认 |
| P1 | P1-4 | `installed` 无锁组合在安装器/WebUI 无提示，`KERNEL_ENGINE=cvchg` 与 `ENGINE=dtbo` 并存易误读 | 代码已确认 |
| P1 | P1-5 | 形式化模型仍 pin 在 `ff0c00a`，对 HEAD 1170230 直接断言失败；`test-engine-pdqc.sh` 内嵌模型仍是旧门禁 | 已复现 |
| P2 | P2-1 | 5s 重检窗口、引擎停止后不自动恢复、`disable`+锁边缘场景 | 代码分析 |
| P2 | P2-2 | 测试缺口与测试卫生（reset_env 不清锁、test-lite 不在 CI、obk musl dtbo 回归缺失） | 代码/CI 已确认 |
| P2 | P2-3 | obk musl 构建 workflow 未 pin 上游 commit，可复现性弱 | 代码已确认 |
| P2 | P2-4 | 文档残留（README 多处、cvchg-vs-chargekit、audit、formal-model） | 已确认 |
| P2 | P2-5 | Lite 与全功能对 `installed` 无锁行为不一致，与“不要同时运行”表述存在张力 | 代码已确认 |

## 1. 本地执行结果（2027-01-02，只读）

| 命令 | 结果 |
|---|---|
| `sh tests/test-engine.sh` | `377 passed, 0 failed` |
| `sh tests/test-unthrottle.sh` | `107 passed, 0 failed` |
| `bash tests/check.sh` | `ALL CHECKS PASSED`（`obk prof list` 经 qemu rc=0；`profiles.sha256` 全 OK） |
| `sh tests/test-service.sh` | **挂起**；`timeout 120` 后 `43 passed, 23 failed`（根因见 P0-1） |
| `sh tests/test-dtbo.sh` | `19 passed, 0 failed` |
| `sh tests/test-pps.sh` | `2 passed`（真机 PPS/11V 用例 SKIPPED） |
| `sh tests/test-engine-pdqc.sh` | `ALL ENGINE PDQC INVARIANT CHECKS PASSED`（模型是旧门禁，见 P1-5） |
| `sh tests/test-lite.sh` | `22 passed, 0 failed`（**CI 未调用**） |
| `CK2_COMMIT=1170230 python3 -c 'model_engine_gate.run(snapshot_root())'` | **AssertionError E0**：`installed_cvchg` 期望 `ENGINE=kernel`，实际 `dtbo` |

## 2. P0 发现

### P0-1 `tests/test-service.sh` 旧断言与 v1.4.8 门禁冲突，CI 阻断

**证据**

- `tests/test-service.sh:169-176` 仍写：
  - 注释 `cvchg installed -> engine=kernel/cvchg-present, still exits before touching voters`
  - 只建 `$T/cvchg/bin/cvchg`，**不建** `logs/.cvchg.lock`
  - 直接前台运行 `sh "$SVC/unthrottle/service.sh"` 并期望 `exit 0`、不获取 runtime.lock、不写 voter、日志含 `内核引擎=cvchg`
- 但 v1.4.8 的 `src/module/lib/env.sh:281-287`：`installed` 且无锁 → `ENGINE=dtbo`、`DTBO_WRITE_ALLOWED=1`
- `src/module/unthrottle/service.sh:29-47` 只在 `ENGINE != dtbo` 时退出；此时它会继续走到 `COOL_DOWN` 等待并进入主循环（不退出）
- CI 会执行它：`.github/workflows/ci.yml:28-29`（`Service simulation tests ... run: sh tests/test-service.sh`）
- 测试脚本对后台/前台运行没有超时保护；测试挂起后，`timeout 120` 结束脚本，trap 清理临时目录，后续用例连锁失败（`cannot create ... Directory nonexistent`）

**复现**

```sh
cd /root/ck2
timeout 120 sh tests/test-service.sh 2>&1 | tail -30
# 输出末尾：service simulation: 43 passed, 23 failed
# 卡住位置：tests/test-service.sh:172 的 unthrottle/service.sh 进程
```

**影响**

- `README.md:21` 声称“Host 模拟测试 + service 级 + ... 与 CI 通过”，`release-notes/v1.4.8-ace6.53.md:4` 声称“Host 测试通过（engine 377）”，但实际 `test-service.sh` 不通过，CI 的 `Build and check` job 会失败或长时间挂起。
- 仅 `test-engine.sh` 覆盖了 fallback 的纯函数层；service 级门禁回归被漏掉，说明本次提交只更新了 `tests/test-engine.sh` 和 `tests/test-lite.sh`（`git show 1170230 --stat` 只有这两处测试改动）。

**修复建议**

1. 把 `tests/test-service.sh:169-176` 改成 **installed + `logs/.cvchg.lock`（目录）→ kernel 退出**：
   ```sh
   mkdir -p "$T/cvchg/bin" "$T/cvchg/logs/.cvchg.lock"
   : > "$T/cvchg/bin/cvchg"
   ```
   再断言 `exit 0`、不拿锁、不写 voter、日志含 `内核引擎=cvchg`。
2. 新增 **installed 无锁 → 不应退出** 的用例：给 `$VT/COOL_DOWN` 或后台启动后等待锁/主循环，断言未写 `引擎门禁` 日志且进入运行时；测试结束要 kill 后台进程。
3. 在 `tests/test-service.sh:203-226` 的 runtime switch 用例里同时覆盖 `installed + 锁` 出现（目前只覆盖 `mkdir -p "$T/no-cvchg-sys"` 的 sysfs 出现）。
4. CI 里给 `test-service.sh` 加超时（如 `timeout 180`），避免挂起拖满 job。

### P0-2 fallback 允许“先写 dtbo、后启引擎”：dtbo 残留 + WebUI 还原死锁 + cvchg 读被改写的 DT

**证据链**

1. **fallback 写入条件**：`src/module/lib/env.sh:281-290`，`CVCHG_STATE=installed` 且无 `logs/.cvchg.lock` 时 `ENGINE=dtbo`、`ENGINE_REASON=bl-unlocked`、`DTBO_WRITE_ALLOWED=1`。
2. **安装器会真的写 dtbo**：`src/module/customize.sh:157-195` 只对 `ENGINE != dtbo` 走内核分支；`installed` 无锁时落入 dtbo 路径（`customize.sh:197-206` 环境校验、`337-402` 推荐/逐项选择、`405-429` `obk prof apply`）。安装器没有提示“cvchg 已安装但未运行，之后启动会冲突”。
3. **开机 fallback 会启动 unthrottle**：`src/module/service.sh:48-57` 只在 `ENGINE != dtbo` 退出；fallback 时继续执行 `156-162` 的运行时修改和 `208-217` 的 `cv_daemon`/`watchdog`/unthrottle。
4. **让位不还原 dtbo**：`src/module/unthrottle/service.sh:197-207` 每 5s 重检，`ENGINE != dtbo` 时 `release_all` + `stop_cv_daemon_if_enabled` + `exit 0`；没有调用 `obk prof revert`，也没有提示 dtbo 已改。
5. **引擎接管后 WebUI 禁止还原**：`src/module/webroot/app.js:658-661`（`engineAllowsWrite()` 要求 `ENGINE=dtbo && DTBO_WRITE_ALLOWED=1`）；`app.js:1549-1553`、`1559-1562`、`1577-1580` 的 `doRevert()` 在 `!engineAllowsWrite()` 时直接 `refuseEngineAction('无法还原 dtbo','revert')`；`app.js:864-865` 还原按钮被禁用；`app.js:731` 提示“dtbo 还原、功能开关、运行时解限与恒压保存同样已禁用”。
6. **卸载不还原 dtbo**：`src/module/uninstall.sh:4-6`、`9-11` 明确“卸载不会自动还原 DTBO；请先在 WebUI 点还原或用 obk-restore.zip”。在 cvchg 已运行的情况下，这条指引与第 5 条矛盾（WebUI 不让还原）。
7. **cvchg 会读被改写的 DT**：
   - cvchg 的 DT 根：`engine/src/rust/sys.rs:94`（`/sys/firmware/devicetree/base`、`/proc/device-tree`），即当前运行内核已加载的 DT（由 dtbo 分区在开机时加载）。
   - cvchg 把 DT 的 `*ufcs*/oplus,curr_max_ma`、`*pps*/oplus,curr_max_ma` 作为上限兜底：`engine/src/rust/device.rs:258-259`、`311-325`；探针范围 `device.rs:1130-1146`（UFCS `2000..=15000`、PPS `2000..=10000`）。
   - ChargeKit 的 PLQ110 规则写入：`src/module/profiles/PLQ110.rule:24`（UFCS `oplus,curr_max_ma=<10950>`）、`120`（PPS `oplus,curr_max_ma=<10950>`）。**UFCS 10950 落在 cvchg 的 DT 探针范围内**，当硬件读值不可用/超限时会成为 cvchg 的 `ufcs_cap_max`（原厂基线通常更低，如 9100）；PPS 10950 超出 10000 探针上限会被忽略（回退 5000），但 `oplus,pps_charge` 的其它策略表/`oplus,curr_max_ma` 仍被改写。
   - 若用户开启 `batt_therm`，`PLQ110.rule:226-248` 会改 `*_strategy_batt_high_temp`、`temp_range` tail、`ufcs_high_temp` 等；cvchg 的 `over_high_temp` 从 DT `temp_range` tail 读取（`device.rs:337`，受 `MAX_SAFE_TEMP_01C=495` 约束，`device.rs:23`），仍可能改变其温控/降额边界。
   - 已有文档承认“隐形坑”：`docs/cvchg-vs-chargekit.md:95`（ChargeKit 写过的 dtbo 规则不会因让位/卸载自动还原，改走 cvchg 前必须先还原）；但 v1.4.8 的 fallback 让“先写 dtbo、后启引擎”成为默认路径之一。

**典型触发场景**

1. 用户已装 `cvchg` 模块，但 ko 未加载/控制器未启动（例如刚装模块未重启、KMI 不匹配、控制器暂时退出）→ `installed` 无锁。
2. 用户安装/使用 ChargeKit，选推荐配置 → 写入 dtbo（PD/QC 27W + UFCS/PPS 策略表）。
3. 重启后 cvchg 控制器启动（建 `.cvchg.lock`）并加载 ko → ChargeKit 开机时若晚于它则直接让位；若 ChargeKit 先启动则 unthrottle 5s 后让位。
4. 此时 dtbo 分区仍是 ChargeKit 改写内容，内核 DT 已加载这些规则；cvchg 在运行中按被改写的 DT 标定，WebUI 又拒绝还原 dtbo，卸载也不还原。

**影响**

- 不是“双写 voter”那种直接冲突（unthrottle 让位会释放自己的 voter），而是**静态 DT 参数与内核引擎的叠加**：cvchg 的自标定以原厂 DT 为前提，残留规则会改变其上限/温控表输入（至少 UFCS cap 兜底，条件性；batt_therm 开启时更多）。
- 用户失去 WebUI 还原路径，只能手动 `obk prof revert`/fastboot/救砖备份；与 `docs/cvchg-vs-chargekit.md:95` 的“切换前先还原”要求形成操作死锁。
- 与“引擎运行后仍优先内核，避免双写 voter”的目标只解决了一半：voter 让位了，分区级残留没处理。

**修复建议（按保守程度排序）**

1. **最保守**：恢复“`installed` 即让位”的门禁，或在 `installed` 无锁时默认只安装不写 dtbo；只有用户明确选择“仅安装/不写 dtbo”才允许。若坚持 fallback，至少要求安装器/WebUI 对 `CVCHG_STATE=installed && ENGINE=dtbo` 做显式确认。
2. **让位时自动还原 dtbo 分区**：在 `unthrottle/service.sh:197-207` 检测到引擎切换时，先做 `dtbo-guard.sh pre-revert` 校验，再 `obk prof revert`，记录日志并提示“当前 boot 已加载的 DT 规则需重启后才彻底消失”；失败时至少写日志并保留手动还原入口。注意：当前 boot 内已加载的 DT 不会因写分区而立即改变，必须配合提示/重启。
3. **WebUI 在内核引擎模式放开“还原 dtbo”**：`doRevert()` 只写分区、不启动 unthrottle；至少把它作为独立安全操作（带 `dtbo-guard` SHA 校验），不要和“功能开关/运行时写入”一起禁用；否则卸载指引自相矛盾。
4. **安装器提示**：`customize.sh:160` 增加 `ENGINE=dtbo && CVCHG_STATE=installed` 分支，明确“cvchg 已安装但未运行；本次会写 dtbo；启动 cvchg 前需先还原 dtbo”，推荐配置默认“仅安装”。
5. 真机验证：在 Ace 6 上验证 cvchg `recon` 在“ChargeKit 已写 dtbo”和“dtbo 已还原”两种情况下的 `UFCS_CAP_MAX`/`PPS_CAP_MAX`/`OVER_HIGH` 差异，确认影响面。

## 3. P1 发现

### P1-1 让位不撤销 obk 运行时修改（`fake_temp`/`lock_votes`/`proto` 关闭/UFCS 认证）

**证据**

- `src/module/service.sh:150-162`：fallback 走 dtbo 时，开机按配置执行 `batt proto <p> off`、`batt lockvotes on`、`batt faketemp on`；`143-145` 下发 UFCS 认证。
- `src/module/unthrottle/service.sh:85-99` 只有 `stop_cv_daemon_if_enabled()`；`197-207` 让位只 `release_all`（unthrottle 自己 `voters.conf` 拥有的 voter + horae）并停 `cv_daemon`。
- `src/module/webroot/app.js:1024-1026` 显示这些是 obk 命令（`batt faketemp/lockvotes/proto`），不属于 unthrottle 的 `voters.conf` 所有权。
- 默认 `lock_votes`/`fake_temp`/`batt_therm` 是关（`README.md:81-83`），但用户主动开启后，v1.4.8 的 fallback 会先应用它们，随后 cvchg 接管时不会撤销。

**影响**

- `fake_temp=1` 会把温度上报固定并锁权限；cvchg 的温控/降额读取同一温度节点时可能读到假值，温控闭环失效。
- `lock_votes=1` 会锁系统充电限流（写 voter force）；它不是 unthrottle 的所有权，`release_all` 不会清，可能与 cvchg 的 voter 写入叠加/争用。
- `proto_*=off` 会让 cvchg 失去协议握手能力；`rm_lcf`/`cv_daemon` 已部分处理（`stop_cv_daemon_if_enabled`），但 `rm_lcf` 是 dtbo 分区项，同样残留。

**修复建议**

- 记录本模块应用的运行时修改（在 `/data/obk` 或 unthrottle state 中保存原始值/应用标记）；让位时按记录撤销 `faketemp off`/`lockvotes off`/`proto on`，并确认撤销成功；`rm_lcf` 等 dtbo 项按 P0-2 处理。
- 若撤销不可靠（例如 fake_temp 锁死权限），至少在让位日志/WebUI 中明确列出“仍生效的运行时修改”，提示重启前处理。
- 测试：用 stub obk 记录调用，新增“fallback 后引擎出现 → faketemp/lockvotes 被撤销”的 service 级用例。

### P1-2 `.cvchg.lock` 只查存在性：残留锁导致永久让位

**证据**

- `src/module/lib/env.sh:281-282` 只做 `[ -e ".../logs/.cvchg.lock" ]`，不读 pid、不查进程。
- cvchg 的锁是原子 `mkdir` 目录 + 写 `pid`：`engine/src/legacy-shell/cvchg.sh:219-245`；Rust 侧 `engine/src/rust/sys.rs:409`（`logs/.cvchg.lock`）、`service.rs:660`（`pid` 文件）、`service.rs:678-680`（`clean_stale_cvchg_lock`）、`service.rs:1406`（卸载清理）。
- 实验：建 `logs/.cvchg.lock/pid=12345`（进程不存在）后 `engine_env` → `ENGINE=kernel`、`ENGINE_REASON=cvchg-present`、`DTBO_WRITE_ALLOWED=0`。

**影响**

- 控制器被 SIGKILL/崩溃/断电后锁目录可能残留（正常退出由 Drop/cleanup 清理）；ChargeKit 只查存在性会永久让位：不写 dtbo、不启动 unthrottle，用户以为 cvchg 在接管，实际可能两套都不加速。
- 安全方向是保守的（不会双写），但与 v1.4.8“未运行就回退 dtbo”的设计目标相反；cvchg 自己再次启动时会 `clean_stale_cvchg_lock`，但用户不重启/不启动 cvchg 时无退出路径。

**修复建议**

- 在 `cvchg_detect`/`engine_select` 对锁目录增加 pid 校验：读 `logs/.cvchg.lock/pid`；若 pid 非空且 `/proc/$pid/cmdline` 含 `cvchg` 且 `kill -0` 成功 → 视为运行；pid 明确已死 → 视为 stale，按未运行处理（回退 dtbo）并写日志；pid 缺失/不可读（刚创建窗口）→ 保守视为运行。
- 与 cvchg 的 reclaim 逻辑（`cvchg.sh:224-245`）保持一致，避免 ChargeKit 比 cvchg 更宽松/更严格。
- `tests/test-engine.sh` 补 stale lock（死 pid）→ dtbo、活 pid → kernel、无 pid → 保守 kernel 的用例；`reset_env` 清 `logs/`（见 P2-2）。

### P1-3 `common.rule` ddrc 合并的 witness/verify/升级语义风险

**证据**

- `src/module/profiles/common.rule:44-63`（ddrc 段）：
  - 旧版段首无参数 `witness` 改为 `witness deep_spec,count_step == <0 0 0>`（`common.rule:55`）。
  - 新增 `each ddrc_strategy*/strategy_ratio_range_* : strategy_temp_* = <0 $uv $uv 0>`（`58`）。
  - 新增 `each oplus_spec,term_volt = <$uv $uv-1 $uv-2>`（`61`）。
  - `verify` 仍只校验 `deep_spec,count_step` 与 `deep_spec,term_coeff`（`62-63`），不校验 `term_volt` 和 `ddrc_strategy_1`。
- 上游说明：`docs/upstream-merge-status-20270102.md:7-8`（obk 1.0.3 支持 `witness 属性 == 值`、`$uv-1`）、`:12-13`（PLQ110 上 ddrc 默认关；真机 dtbo 应用/还原仍待验收）；`release-notes/v1.4.8-ace6.53.md:4` 真机未验收。
- 默认值：`common.rule:47` `default off`；`service.sh:122-132`、`customize.sh:329-334` 的 `.ace6_defaults_v1` 一次性迁移也设 `ddrc=0`。

**风险点（按规则语义推断，需 obk 源码/真机确认）**

1. **witness 可能恒真**：`witness` 的定义是“原厂内容不可能满足的断言；成立即说明分区被改过”（`common.rule:14-15`）。若 PLQ110 原厂 `deep_spec,count_step` 本来就是 `<0 0 0>`，则未开启 ddrc 时 witness 也成立 → 被误判为“已改过/active”。需要核对 PLQ110 原厂值。
2. **旧版升级后“显示已解除但未完全解除”**：旧版 ddrc 已把 `deep_spec,count_step` 写成 `<0 0 0>`；升级到新规则后 witness 成立（active），但 `oplus_spec,term_volt` 与 `ddrc_strategy_1` 是新增项、旧版没写。如果 active 判定只看 witness（按规则语义），prof list 会显示已应用/已解除，但 `term_volt` 未改，驱动仍按旧截止电压 → 降容未真正解除。需在真机或 obk 源码确认 active 是否还校验 set 值。
3. **`each oplus_spec,term_volt = <$uv $uv-1 $uv-2>` 的路径/取值未验证**：`$uv` 来自 `read $uv = deep_spec,uv_thr`（`common.rule:51`）；若属性缺失或值很小，`$uv-1/$uv-2` 可能写出异常值。注释说“三级不能写成相同的值：差值为 0 时驱动会套用默认差值，第三级会比地板低 150mV”（`common.rule:59-60`），但 PLQ110 是否存在该节点、写入 `<$uv $uv-1 $uv-2>` 后驱动行为是否正确，未真机验证。
4. **verify 不覆盖新写入项**：`term_volt`/`ddrc_strategy_1` 写入失败或节点不存在时，`verify` 仍可通过，用户看不到部分写入。
5. **升级/还原语义**：`prof revert` 依赖备份 SHA 校验（`dtbo-guard.sh`），但新规则写入的节点更多；旧备份是否包含这些节点、还原后状态是否一致，需真机逐字节验证（`docs/upstream-merge-status-20270102.md:13` 已列为待验收）。

**修复建议**

- 真机读取 PLQ110 原厂 `deep_spec,count_step`、`deep_spec,uv_thr`、`oplus_spec,term_volt`、`ddrc_strategy*`，确认 witness 不会恒真；把结果写进 `docs/upstream-merge-status-20270102.md`。
- 给 `term_volt`/双电量计增加 `verify` 或在 witness 中纳入能区分“新规则已完整应用”的断言；或提供一次性重新应用逻辑，处理“旧 ddrc 用户升级后只差新字段”的情况。
- 真机验证前保持 ddrc 默认 off（已满足），并在 WebUI 开启确认文案中注明“PLQ110 真机未验收”。

### P1-4 `installed` 无锁组合在安装器/WebUI 无提示，`KERNEL_ENGINE` 语义混淆

**证据**

- `customize.sh:160-195` 只处理 `ENGINE != dtbo`；`installed` 无锁走 dtbo 路径，不显示 `CVCHG_STATE=installed` 的警告（`engine.env` 仍写入 `KERNEL_ENGINE=cvchg`，`customize.sh:158`）。
- `webroot/app.js:702-714`：`ENGINE=kernel` 才显示 cvchg 状态；`ENGINE=dtbo` 只显示“DTBO 引擎 · 可写/不可写”。`engineCvchgMissing()`（`app.js:663-667`）只在 kernel 分支使用；`installed` 无锁时 WebUI 不会告诉用户“cvchg 已安装但未运行”。
- `env.sh:268-271`：`KERNEL_ENGINE=cvchg` 对 `running|installed` 都设置；`env.sh:281-290` 又可能同时 `ENGINE=dtbo`。
- `README.md:253` 只写 `KERNEL_ENGINE=cvchg（cvchg running/installed）`，未说明它不等于“引擎在运行”；`README.md:34`、`:147`、`:248` 仍是“检测到 cvchg（installed 或 running）→ 让位”的旧描述。
- `docs/cvchg-vs-chargekit.md:90`、`:94`、`:97` 同样是旧门禁；`:97` 说“installed 但 ko 没加载 → 两套都不加速”，与 v1.4.8 的 fallback 行为相反。

**影响**

- 用户看到“DTBO 引擎 · 可写”，不知道 cvchg 已安装；按旧文档理解会以为“装了 cvchg 就自动让位”，实际会写 dtbo 并叠加。
- 排障/外部脚本若用 `KERNEL_ENGINE=cvchg` 判断“内核引擎已接管”，会误判；`engine.env` 在 fallback 开机时不会更新（`service.sh:49-57` 只在非 dtbo 分支写），可能保留旧值。

**修复建议**

- WebUI：在 `ENGINE=dtbo && CVCHG_STATE=installed` 时增加横幅/状态行“cvchg 已安装但未运行；启动后将接管，使用前请先还原 dtbo”；安装器同样提示并二次确认。
- 变量语义：增加 `CVCHG_RUNNING=0/1` 或把 `KERNEL_ENGINE` 的 `installed` 值与 `running` 区分（如 `installed-not-running`）；至少更新 README 表格说明 `KERNEL_ENGINE=cvchg` 只表示“已安装/运行”，是否接管看 `ENGINE`。
- `service.sh` fallback 分支也写 `engine.env`（包含 `ENGINE=dtbo`、`CVCHG_STATE=installed`、`KERNEL_ENGINE=cvchg`），避免旧文件误导。

### P1-5 形式化模型与验证资产未随 v1.4.8 更新

**证据**

- `docs/formal-model/snapshot.py:18`：`COMMIT = "ff0c00a"`（旧 commit）。
- `docs/formal-model/verify_all.py:26`：`git rev-parse --short ff0c00a`；`:32` 打印 `target commit: ff0c00a`。
- `docs/formal-model/model_engine_gate.py:83-94` 的 `expected_full` 仍是 `cv != missing → kernel/cvchg-present`，没有 `installed+锁` 状态。
- 对 HEAD 运行直接失败：
  ```
  CK2_COMMIT=1170230 python3 -c 'import model_engine_gate, snapshot; model_engine_gate.run(snapshot.snapshot_root())'
  # AssertionError: env src/module bl=unlocked jb=False cv=installed_cvchg:
  #   ENGINE='dtbo' expected 'kernel'
  ```
- `tests/test-engine-pdqc.sh:153-174` 内嵌的“engine selection”模型也是旧规则：`elif cv: eng,reason='kernel','cvchg-present'`；`:168-171` 的 Lite 模型 `lite_install = (bl=='unlocked' and not jb)` 忽略 cvchg（实际 Lite 会拒绝 cvchg，`src/lite/lib/env.sh:277-279`）。它只是纯模型自检，不与实际 `env.sh` 对照，所以“0 violations”不代表实现正确。
- `docs/audit-and-formal-verification-20270102.md:38` 用“377 项测试通过”支持新门禁，但没有对应形式化模型覆盖；`:40` 仍写“全功能 ChargeKit 在检测到引擎时让位”。

**修复建议**

- 更新 `snapshot.py` 默认 pin 到 `1170230`（或让 verify_all 默认 HEAD 并记录 commit）；`expected_full` 增加 `installed` 无锁/有锁两个状态；`run_env_harness`、`run_service_gate_harness`、`run_unthrottle_gate_harness` 增加锁 fixture。
- 更新 `tests/test-engine-pdqc.sh` 内嵌模型（full 的 installed 分支、Lite 拒绝 cvchg），或改为调用实际 `env.sh` 的 harness。
- 在修复 P0-1 后再宣称“形式化/审核通过”；否则 v1.4.8 的证据链不完整。

## 4. P2 发现

### P2-1 5s 重检的窗口/恢复/边缘场景

- `src/module/unthrottle/service.sh:137-139`：`ENGINE_RECHECK_SEC` 默认 5；主循环 `:197-207` 在每次循环开头检查。循环内有 `sleep 1`/`sleep 3`（`245-248`、`269`、`296`、`305`），最坏约 5+3=8s 才让位；`COOL_DOWN` 等待（`:50-57`，最多 120s）和 boot 等待（`:13-20`，最多 300s）期间不重检，但这两段尚未写 voter（`COOL_DOWN` 等待在 `acquire_lock`/主循环之前），安全。
- 让位后 `exit 0`，`watchdog.sh:11` 见 rc=0 直接退出；**引擎停止后 ChargeKit 不会自动恢复 unthrottle**，直到重启（或手动拉起）。这是可接受的设计，但应在 README/日志中说明，避免用户以为“引擎停掉就自动回 dtbo”。
- 边缘：`disable`/`remove` 标记存在且 `sysfs` 不存在时 `cvchg_detect` 判 `missing`（`env.sh:247-248`），即使 `logs/.cvchg.lock` 还在（控制器同 boot 内未停），`engine_select` 也不会让位 → 可能双写。建议锁检查独立于 `disable/remove`，或对“disable + 活锁”写警告/让位。
- 边缘：`CVCHG_STATE=installed` 且锁目录存在但 `bin/cvchg` 被删（只剩 logs）→ `CVCHG_STATE=missing`，不让位；真实模块目录通常不会只剩 logs，风险低。

### P2-2 测试缺口与测试卫生

- `tests/test-engine.sh:38-44` 的 `reset_env` 只删 `bin/`、sysfs、`disable`、`remove`，**不删 `logs/.cvchg.lock`**。场景 8（`:202-209`）创建锁目录后，后续 `reset_env` 仍保留它；当前用例因删了 `bin/` 或加了 `disable` 才没有误判（`CVCHG_STATE=missing`）。一旦新增“reset 后仅建 bin”的 dtbo 用例，就会因残留锁误判 kernel。建议 `reset_env` 加 `rm -rf "$ACE6_CVCHG_MODULE_DIR/logs"`。
- 缺行为测试：stale lock（死 pid）；service 级 `installed` 无锁 → 继续 dtbo 路径；unthrottle 运行中 `installed+锁` 出现 → 5s 让位（目前 `test-service.sh:203-226` 只测 sysfs 出现）；让位后 dtbo 未还原（应作为预期/缺陷断言）；obk musl 的 dtbo `apply/selftest/revert` 回归；`test-lite.sh` 未在 `.github/workflows/ci.yml` 中调用（CI 步骤到 `test-engine-pdqc.sh` 为止，`:28-38`），且 `test-lite.sh` 硬编码版本号（`v1.4.8-lite-ace6.53`），每次发版要改。
- `tests/check.sh:356-381` 只对 `obk` 做 `prof list` 解析；`dtbo selftest/apply/restore` 未在 qemu/真机回归（`check.sh` 没调用 selftest）。musl 静态构建的 ioctl/文件 I/O 差异需要至少 selftest 回归。

### P2-3 obk musl 构建可复现性

- `.github/workflows/obk-musl.yml:27` 用 `git clone --depth 1 --branch v1.0.3`，**未 pin commit**；`:29` 只打印 `git rev-parse --short HEAD`，不校验等于 `5caa46b`（`obk-musl/README.md:3-5`、`docs/upstream-merge-status-20270102.md:5` 声称基于 `5caa46b`）。
- 产物仅上传 Actions artifact（`:40-47`，retention 14 天），需要人工下载替换 `src/module/bin/obk`；没有自动提交/校验流程。当前二进制已核对：`ELF 64-bit LSB executable, ARM aarch64, statically linked, stripped`，大小 155024 字节，sha256 `450378ce...` 与 `tests/profiles.sha256` 一致；`obk prof list` 在 qemu 下 rc=0。
- 建议：workflow 里校验 `git rev-parse` 等于固定 commit（或直接 `git clone` + `git checkout <sha>`），把 `sha256` 写入 `docs/upstream-merge-status-20270102.md`；保留 artifact 或发布到 Release 以便复现；补 `dtbo selftest` 回归。

### P2-4 文档残留清单

- `README.md:28`：仍写“`obk` 用上游 v1.0.3 源码以 aarch64-linux-gnu-gcc 静态构建（当前 840KB，glibc-static；上游 musl 145KB）”——实际已是 musl 静态 155024 字节（`docs/upstream-merge-status-20270102.md:7`、`release-notes/v1.4.7-ace6.52.md`）。**明确 stale**。
- `README.md:34`：“ChargeKit 全功能版检测到 `/data/adb/modules/cvchg` 会让位”——旧描述，应为“运行中（sysfs 或 installed+锁）才让位”。
- `README.md:147`：“全功能版会检测它并让位”——同上。
- `README.md:248` 表格第 4 行：“检测到 cvchg（installed 或 running）→ kernel/cvchg-present；装了 cvchg 就让它接管”——旧描述。
- `README.md:253`：建议补充 `KERNEL_ENGINE=cvchg` 与 `ENGINE=dtbo` 可并存。
- `README.md:21` 声称“CI 通过”，与 P0-1 不符。
- `docs/cvchg-vs-chargekit.md:12`、`:16`、`:39`、`:65`、`:90`、`:94`、`:97`、`:105`：仍是“检测到 cvchg 就让位/两套都不加速”的旧门禁；`:97` 与 v1.4.8 直接相反。
- `docs/audit-and-formal-verification-20270102.md:38`、`:40`：未记录 dtbo 残留/还原缺口与“installed 无锁回退”的限制；`:38` 引用 377 项测试但未提 `test-service.sh`。
- `release-notes/v1.4.8-ace6.53.md:4`：“Host 测试通过（engine 377）”只覆盖 `test-engine.sh`，未提 `test-service.sh` 失败；建议改为准确描述或修复后更新。

### P2-5 Lite 与全功能的行为不一致（设计一致性）

- 全功能：`installed` 无锁 → dtbo（`src/module/lib/env.sh:281-290`）。
- Lite：`installed` 即 `cvchg-present` → `DTBO_WRITE_ALLOWED=0`，安装器直接拒绝（`src/lite/lib/env.sh:277-279`；`src/lite/customize.sh:160-179`），unthrottle 启动即退出（`src/lite/unthrottle/service.sh:30-31`）。
- Lite 的 `module.prop`/README 说“不含 cvchg 支持”（`src/lite/module.prop:6`），但代码实际检测并拒绝；`tests/test-engine-pdqc.sh:168-171` 的 Lite 模型仍写“Lite does not check cvchg”，与实际不符。
- 设计上“Lite 禁止与引擎同装”可以自洽，但需要与全功能 fallback 明确区分并写进文档；否则用户会问“为什么全功能能在装了 cvchg 未运行时用 dtbo，Lite 却拒绝安装”。建议在 README 门禁表增加“cvchg 已安装未运行”一行，分别列全功能/Lite 行为。

### P2-6 其他

- `service.sh` fallback 分支不写 `engine.env`（只在 `:49-57` 非 dtbo 分支写）；安装器无论分支都写（`customize.sh:158`）。排障/脚本可能读到旧 `ENGINE=kernel`，建议统一。
- `unthrottle/service.sh:31` 日志会打印 `内核引擎=cvchg（cvchg=installed）` 而继续 dtbo；日志读者可能误以为已让位。建议日志明确“installed 未运行，按 dtbo 继续”。
- `engine_select` 的锁路径拼接使用 `${ACE6_CVCHG_MODULE_DIR:-...}/logs/.cvchg.lock`（`env.sh:282`），若覆盖目录带尾斜杠会生成 `//logs`，POSIX 下通常可用；低风险，可不改。
- `README.md:388` 列了 `test-service.sh` 的用途，但 CI 失败，见 P0-1。

## 5. 任务重点逐条回答

1. **fallback 条件是否安全、是否双写/残留 dtbo 冲突**：条件本身（`installed` 且无锁 → dtbo）在“引擎未运行”时安全，但引入 P0-2 的残留/还原死锁；若 `installed` 无锁后引擎启动，unthrottle 会 5s 内让位（不双写 voter），但 dtbo 静态规则残留并影响 cvchg 的 DT 校准（UFCS cap 等）。`disable`+活锁边缘见 P2-1。
2. **`KERNEL_ENGINE=cvchg` + `ENGINE=dtbo` 组合副作用**：service/customize/unthrottle 的控制流都只看 `ENGINE`/`DTBO_WRITE_ALLOWED`，不会误挡；但安装器/WebUI 不提示 cvchg 已安装（P1-4），`engine.env`/日志语义易混（P2-6），文档多处仍写 installed 让位（P2-4）。
3. **unthrottle 5s 让位是否足够**：voter 释放/停 `cv_daemon` 在约 5–8s 内完成，`COOL_DOWN`/boot 等待期间未写 voter；但**不还原 dtbo**、**不撤销 obk 运行时修改**（P0-2/P1-1），引擎停止后不自动恢复（P2-1）。dtbo 静态规则必须另行还原（且当前 boot 内已加载的 DT 需重启才消失）。
4. **obk musl + common.rule 合并**：二进制格式/哈希/`prof list` 解析通过；`ddrc` 默认 off、`PLQ110.rule` 未变；风险在 `witness`/`verify`/`term_volt`/双电量计与升级语义（P1-3），以及 musl 构建来源 pin 与 dtbo 写/还原回归（P2-3）；PLQ110 真机 dtbo 应用/还原未验收（文档已承认）。
5. **回归测试是否覆盖 fallback 与 obk 升级**：`test-engine.sh` 覆盖了 installed 无锁/有锁/running 的纯函数场景；但 `test-service.sh` 旧断言导致失败（P0-1），`test-unthrottle.sh` 无引擎重检行为用例，`test-lite.sh` 不在 CI，`reset_env` 不清锁，obk musl 只测 `prof list`；形式化模型仍是旧门禁（P1-5）。
6. **与“纯 GPL 引擎保留给越狱”和“dtbo 优先”设计的一致性**：fallback 更符合“dtbo 优先（引擎未运行就用 dtbo）”，但与既有“装了 cvchg 就让它接管/不要同时运行 unthrottle 与 cvchg”的文档和 Lite 的拒绝策略不一致（P2-4/P2-5）；需要明确产品决策：要么恢复 installed 即让位，要么把 fallback 作为显式选项并补齐提示/还原/清理。

## 6. 建议修复顺序与验收

**发布前必修（P0）**

1. 修 `tests/test-service.sh:169-176` 并补 installed 无锁/有锁用例；给 CI 的 `test-service.sh` 加超时（`.github/workflows/ci.yml:28-29`）；重跑 `test-service.sh`、`test-engine.sh`、`check.sh`。
2. 对 fallback 做设计决策并落地：至少（a）安装器/WebUI 对 `installed` 无锁提示；（b）让位时自动还原 dtbo 或放开 WebUI 还原；（c）文档明确“先写 dtbo 后启引擎必须先还原”。补对应测试/真机验证。

**发布前建议修（P1）**

3. 让位时撤销 `fake_temp`/`lock_votes`/`proto` 等运行时修改，或明确记录并提示（P1-1）。
4. `.cvchg.lock` 增加 pid 存活校验，补 stale lock 测试（P1-2）。
5. PLQ110 真机核对 ddrc 原厂值/新规则写入/还原；补 `verify` 或升级重应用逻辑（P1-3）。
6. 更新 README/cvchg-vs-chargekit/formal-model/test-engine-pdqc 模型（P1-4/P1-5/P2-4）。

**后续（P2）**

7. 修 `reset_env` 清 `logs/`；CI 加 `test-lite.sh`；补 obk musl `dtbo selftest` 回归；workflow pin commit（P2-2/P2-3）。
8. 明确引擎停止后的恢复策略与 `disable`+锁边缘（P2-1）；统一 Lite/全功能文案（P2-5）。

**验收清单（建议真机/CI 都做）**

- [ ] `sh tests/test-service.sh` 通过（含 installed 无锁/有锁、runtime switch、gate release）。
- [ ] `sh tests/test-engine.sh` 通过（含 stale lock、活 pid、无 pid、installed 无锁）。
- [ ] `bash tests/check.sh`、`sh tests/test-unthrottle.sh`、`sh tests/test-lite.sh` 通过。
- [ ] `CK2_COMMIT=1170230 python3 docs/formal-model/verify_all.py` 通过（模型更新后）。
- [ ] 真机：`installed` 无锁 → 安装器写 dtbo → 重启 → 启动 cvchg → 确认 unthrottle 让位、dtbo 还原（或明确提示）、`cvchg recon` 的 UFCS/PPS cap 与 dtbo 原厂一致。
- [ ] 真机：开启 `fake_temp`/`lock_votes` 后切引擎，确认运行时修改被撤销或明确提示。
- [ ] 真机：PLQ110 开启 ddrc 后 `obk prof apply`/`revert` 逐字节校验，确认 `term_volt`/双电量计生效且还原干净。

## 7. 附录：关键实验输出

**A. stale lock（死 pid）仍判 kernel**

```sh
# 临时目录建 bin/cvchg + logs/.cvchg.lock/pid=12345（进程不存在）
ACE6_CMDLINE_FILE=... ACE6_CVCHG_MODULE_DIR=... ACE6_CVCHG_SYSFS=... \
  sh -c '. src/module/lib/env.sh; engine_env'
# ENGINE=kernel
# ENGINE_REASON=cvchg-present
# CVCHG_STATE=installed
# KERNEL_ENGINE=cvchg
# DTBO_WRITE_ALLOWED=0
```

**B. installed 无锁 → dtbo，但 KERNEL_ENGINE 仍是 cvchg**

```sh
# 同一实验去掉 logs/ 后
# ENGINE=dtbo
# ENGINE_REASON=bl-unlocked
# CVCHG_STATE=installed
# KERNEL_ENGINE=cvchg
# DTBO_WRITE_ALLOWED=1
```

**C. 形式化模型对 HEAD 失败**

```text
CK2_COMMIT=1170230 python3 -c 'import model_engine_gate, snapshot; model_engine_gate.run(snapshot.snapshot_root())'
AssertionError: env src/module bl=unlocked jb=False cv=installed_cvchg:
  ENGINE='dtbo' expected 'kernel'
```

**D. test-service 失败**

```text
timeout 120 sh tests/test-service.sh
...
FAIL: runtime switch: no lock
FAIL: runtime switch: PPS not claimed
...
service simulation: 43 passed, 23 failed
```

**E. obk 二进制校验**

```text
src/module/bin/obk: ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, stripped
sha256: 450378ce1875316d272deab18ba3a00682f811c1898faead277b856289c1eda8
sha256sum -c tests/profiles.sha256 → all OK
qemu-aarch64-static obk --profiles ... --json prof list → rc=0
```

---

审计结论：**v1.4.8 的 fallback 方向（引擎未运行就用 dtbo）本身合理，但当前实现缺三样东西：让位时的 dtbo 残留/还原闭环、运行时修改撤销、以及同步更新 service 级测试与文档/形式化模型。先修 P0-1、P0-2，再处理 P1，才适合发布。**
