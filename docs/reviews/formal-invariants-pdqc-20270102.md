# ChargeKit PD/QC 27W + 引擎门禁：形式化 / 穷举验证报告（`ff0c00a`）

- 验证对象：`/root/ck2` 提交 **`ff0c00a`**（`fix(engine): fix PD/QC audit P0/P1: ...`）。
  它包含 `8c5a33f` 的原始功能与 `10716d9` 的 `ko_abi 11` / 精确 token 修正，并新增本轮审计修复。
  验证快照固定 `ff0c00a`；运行 `verify_all.py` 时仓库 `HEAD` 已前进到 `5859567`
  （`fix(engine): fix service.sh model detection fallback`，仅修本报告 §5.2 的 DT fallback 死分支）。
  `5859567` 未纳入本轮穷举；快照与结论均针对 `ff0c00a`。
- 验证时间：2027-01-02（CST）。
- 只读声明：仓库未修改；所有检查针对 `git archive ff0c00a` 解出的临时快照执行。
- 模型与脚本：`/root/formal-model/`；完整输出：`/root/formal-model/results/verify-all.txt`。
- 本次结果：**60 checks，41.2 秒，0 个硬不变量失败**。
  其中钩子 25 checks、看守/启动 19 checks、引擎门禁 16 checks。
- 工具：Python 3.13（标准库）、`dash`、Android `/system/bin/sh`（mksh R59，关键用例）；
  未用 TLA+/Alloy，未联网、未安装依赖。

> 标注约定：“**已验证**”=脚本断言/穷举/真实脚本运行支撑；“**假设/未覆盖**”=代码无法保证或本轮未建模；
> “**反例/边界**”=实际运行或构造出的反例或精度边界。

---

## 0. 相对 `8c5a33f` / `10716d9` 的差异（本报告全部按 `ff0c00a` 验证）

| 变更 | 对验证结论的影响 |
|---|---|
| `pdqc-watch.sh` 重写：读 OPLUS `battery_log_head/battery_log_content`、等待 `PARAM`+`CTLLOCK`（≤120×1s）、2 次连续 PD/QC 才抬升、离开立即 0、PID 文件单实例、`cleanup` + `trap 'cleanup; exit 0'`、`PDQC_PARAM/PDQC_BATT_DIR/PDQC_SLEEP` 测试覆盖 | 已验证；**10716d9 的“trap 写 0 但不退出”已修复**；旧的通用 `power_supply/charge_type` 读取已不在代码中 |
| setter 改 `kstrtoint(val, 10, &v)`，只收 `0` 或 `800..5000`（拒绝 1..799） | 已验证；**前导零八进制坑已消除**（`03000→3000`、`0800→800`）；cap 状态域缩为 `{0}∪[800,5000]` |
| `pdqc_cap_ma` 加入 Rust `clear_kernel_hooks_opts` | 静态已验证（Rust 运行期未执行） |
| Lite 增加 `cvchg_detect`/`cvchg-present` 门禁 | 已验证；**10716d9 的“Lite 与 cvchg 同装无门禁”已修复** |
| `build-engine.sh` 移除上游二进制兜底，强制 `ENGINE_RUST_BIN`+`ENGINE_KO_DIR`；打包 LICENSE/NOTICE/GPL | 静态已验证；实际构建未执行（需 CI 二进制） |
| 引擎 `customize.sh` 升级保留 `pdqc_27w` | 静态已验证 |
| 模型/报告目标 | 快照从 `10716d9` 切到 `ff0c00a`；旧反例（trap 不退出、Lite 同装、八进制）已从“反例”改为“修复已验证” |

**仍需对外说清的事项**（详见 §5/§6）：

1. 机型识别的 `/proc/device-tree/model` fallback 仍是**死分支**（`_model` 至少两个空格）。
2. PID 文件单实例有 **PID 复用/陈旧 PID** 反例：pidfile 指向任意存活 PID 时新看守直接退出 0，无人看守。
3. `pdqc_cap_ma` 的并发双读仍可能产生**一次**旧 cap 抬升（H10b）；钩子本身仍不重新 clamp cap≤5000。
4. `battery_log_head/content` 的**真实格式/列顺序/更新节拍**、`charge_type` 枚举、WIRED_ICL 的 Min 安全 voter 均需真机/驱动源码确认。
5. 看守等待控制器锁 120s 超时后**直接退出**，`service.sh` 不重启看守；功能可能静默停用（安全侧仍由 3s 时效兜底）。

---

## 1. 范围

1. **PD/QC 27W 内核钩子**：`engine/src/cvchg.c` — `pdqc_cap_ma` setter/getter、`vote_pre()` 的 PD/QC 块；
   `engine/src/rust/sys.rs` 的 `clear_kernel_hooks_opts` / `EXPECTED_KO_ABI`。
2. **看守与启动**：`engine/产物/cvchg/bin/pdqc-watch.sh`、`engine/产物/cvchg/service.sh`、
   `engine/产物/cvchg/customize.sh`（保留 marker）、`module.prop`（ID `cvchg`）、`build-engine.sh`。
3. **引擎选择门禁**：`src/module/lib/env.sh`、`src/module/customize.sh`、`src/module/service.sh`、
   `src/module/unthrottle/service.sh`、`src/lite/*`（Lite 覆盖）、`src/module/bin/engine-status.sh`、
   `src/module/webroot/app.js`（仅静态核对写入入口；JS 未穷举）。

不在范围：Rust 充电控制算法、`obk` 二进制、`full_hook`/`svooc`/温度等既有机制（只核对不误伤 SPEC_VOTER/WIRED_ICL）。

---

## 2. 方法

- **穷举模型**：枚举状态/输入组合并对每个组合断言不变量（Python）。
- **真实脚本 harness**：对快照中的 `pdqc-watch.sh`、`service.sh`、`env.sh`、`customize.sh`、
  `unthrottle/service.sh` 只做隔离替换后用 `dash` 和 Android mksh 执行，校验行为与模型一致。
- **源码契约**：正则/块断言关键门禁、只改哪些寄存器、唯一写者、门禁对 `prof apply`/`obk` 的支配。

宿主隔离替换（不改变控制流；详见 `/root/formal-model/README.md`）：

- 新看守已支持 `PDQC_PARAM`、`PDQC_BATT_DIR`、`PDQC_SLEEP` 覆盖；harness 另把**等待循环**的
  `sleep 1` 替换为 `sleep 0.01`（仅加速 120 次超时测试；主循环用 `PDQC_SLEEP`）。
- 引擎 `service.sh`：`export PATH="/system/bin:..."` 换成假 bin 优先（宿主真实 `/system/bin/getprop` 会读空属性）；
  `/proc/device-tree/model` 换成临时文件。
- `customize.sh`：`/data/obk`、`/data/adb/modules/ace6_charge_kit`、dtbo 分区路径、`/sdcard/dtbo_stock.img`
  换临时路径；`ui_print`/`abort`/`set_perm*` 为记录桩；`bin/obk` 为记录桩。
- 引擎状态用仓库自带 `ACE6_CMDLINE_FILE`、`ACE6_GETPROP`、`ACE6_CVCHG_MODULE_DIR`、`ACE6_CVCHG_SYSFS` 注入。

---

## 3. 系统模型

### 3.1 内核钩子

状态：`cap = pdqc_cap_ma`，初值 0；`upd = pdqc_cap_updated`，初值 0。
每次 `vote(votable, client, en, val)`：

- `age = (jiffies − upd) mod 2^64`
- `en_bit = regs[2] & 1`
- `cur = (int)(u32)regs[3]`
- `gate = (cap>0) ∧ (age<3·HZ) ∧ (en_bit=1) ∧ (client="SPEC_VOTER") ∧ (votable="WIRED_ICL")`
- 若 `gate ∧ 800≤cur ∧ cur<cap`：`regs[3]:=cap`；否则不改任何寄存器。

setter（`ff0c00a`）：`kstrtoint(val, 10, &v)`；接受 `v=0` 或 `800≤v≤5000`；`1..799`、`<0`、`>5000` 均 `-EINVAL`
且不更新 `cap/upd`；成功则 `WRITE_ONCE(cap,v); WRITE_ONCE(upd,jiffies)`。初始状态 `(0,0)`。
`pdqc_cap_ma` 列入 Rust `clear_kernel_hooks_opts`（清理时写 0）。

### 3.2 看守与启动（`ff0c00a`）

- 环境量：`MODDIR`（默认 `/data/adb/modules/cvchg`）、`PARAM=${PDQC_PARAM:-/sys/module/cvchg/parameters/pdqc_cap_ma}`、
  `TARGET=${1:-3000}`、`SLEEP=${PDQC_SLEEP:-0.25}`、`PIDFILE=$MODDIR/pdqc-watch.pid`、
  `CTLLOCK=$MODDIR/logs/.cvchg.lock`。
- TARGET 校验：全数字且数值 `800..5000` 保留原串，否则 3000。
- 单实例：若 `PIDFILE` 存在且 `old` 非空且 `kill -0 old` 成功 → 直接 `exit 0`（不写 0）；
  否则写 `$$` 到 `PIDFILE`。
- 等待 ko/控制器：`while { [ ! -e PARAM ] || [ ! -d CTLLOCK ]; } && [ -d MODDIR ] && [ ! -f disable ] && [ ! -f remove ] && [ waited -lt 120 ]; do sleep 1; waited++; done`；
  条件仍不满足 → `cleanup`（写 0 + 删 PIDFILE）并 `exit 0`。
- `read_charge_type`：依次尝试 `$PDQC_BATT_DIR`（若非空）、`/sys/class/oplus_chg/battery`、
  `/sys/devices/virtual/oplus_chg/battery`；要求 `battery_log_head` 与 `battery_log_content` 可读；
  对 head 去 `\r` 后按逗号拆行，`grep -nx 'charge_type'` 取精确列名所在行号 `idx`；
  对 content 首行去 `\r` 后 `cut -d, -f$idx`；结果必须为非空纯数字，否则继续/失败。返回首个合法值。
- 主循环条件：`[ -d MODDIR ] && [ -e PARAM ] && [ -d CTLLOCK ]`；循环内 `disable/remove` 存在则 `break`。
  `ct` 为 6/7/11/12：`ok++`，若 `ok≥2` 写 TARGET，否则写 0；其他：`ok=0` 写 0。每轮 `sleep "$SLEEP"`。
- 退出：`cleanup` 写 0 并删 `PIDFILE`；trap `INT TERM HUP` 执行 `cleanup; exit 0`。
- `service.sh`（`ff0c00a` 未改）：Ace6 精确 token（`PLQ110`/`OP6113L1`/`OP6113L1CN`/`ktm`/`ossi`）
  或 marker `pdqc_27w` 白名单覆盖；仅当可执行且 `_pdqc=1` 时后台启动 `pdqc-watch.sh 3000`，随后 `exec bin/cvchg service`。
  `_model` 为 `"$vendor $device $model"`，`[ -n "$_model" ]` 恒真，DT fallback 永不执行。

### 3.3 引擎门禁（`ff0c00a`）

- `BL_STATE ∈ {unlocked, locked, unknown}`；`JAILBREAK ∈ {0,1}`；
  `CVCHG_STATE ∈ {running, installed, missing}`：
  `/sys/module/cvchg` 存在 → running（优先）；否则 `$MODDIR/disable|remove` → missing；
  否则 `bin/cvchg` 或 `bin/ko` → installed；否则 missing。
- 全功能：`jailbreak→kernel/jailbreak`；`BL=locked→kernel/bl-locked`；`BL≠unlocked→kernel/bl-unknown`；
  `CVCHG_STATE≠missing→kernel/cvchg-present`；否则 `dtbo/bl-unlocked`。`allow=(ENGINE=dtbo)`；
  `KERNEL_ENGINE=cvchg ⇔ CVCHG_STATE∈{installed,running}`。
- Lite（`ff0c00a`）：`ENGINE:=dtbo` 恒定、`KERNEL_ENGINE:=missing`，但**调用 `cvchg_detect`**：
  `jailbreak→jailbreak/allow=0`；`BL=locked→bl-locked/0`；`BL≠unlocked→bl-unknown/0`；
  `CVCHG_STATE≠missing→cvchg-present/0`；否则 `bl-unlocked/1`。

---

## 4. 不变量与验证结果

### 4.1 内核钩子（`model_pdqc_hook.py`，25 checks）

| ID | 不变量（公式） | 结果 |
|---|---|---|
| H1 | `cap=0 ⇒ out=cur` | **已验证** |
| H2 | `¬gate ⇒ out=cur`（en≠1、名称不符、age≥3·HZ、cap≤0） | **已验证** |
| H3 | `out∈{cur,cap}`，触发时 `out=cap` | **已验证** |
| H4 | `out ≥ cur`（有符号；永不降） | **已验证** |
| H5 | 触发仅当 `800≤cur<cap`；`out=cap≤5000`；`out≤max(cur,cap)` | **已验证** |
| H6 | `cur<800 ⇒ out=cur`；`cur≥cap ⇒ out=cur` | **已验证** |
| H7 | setter 接受恰好 `{0}∪[800,5000]`；`1..799`、`<0`、`>5000` 拒绝且不改 `(cap,upd)`；闭包保持 `cap∈{0}∪[800,5000]` | **已验证** |
| H8 | `cap/upd` 只有 `pdqc_cap_set` 写；初始 0；`vote_pre` 只读 | **已验证** |
| H9 | jiffies 无符号回绕：`elapsed<2^63` 时 `age<3·HZ ⇔ elapsed<3·HZ` | **已验证** |
| H10 | 并发非原子双读任意组合仍满足 H3/H4/H5；`cap_obs=0 ⇒ 恒等` | **已验证** |
| H10b | **边界反例**：`old=(3000,upd_old)`、`new=(0,upd_new)`；钩子读到 `cap_obs=3000, upd_obs=new` 时可再抬一次（如 cur=2999→3000，仅一次） | **已验证存在** |
| H11 | 只改 `regs[3]`，不改 `regs[0..2]`；`SPEC_VOTER` 代码只在 PD/QC 块（`MODULE_PARM_DESC` 除外）；full/svooc 块不匹配 | **已验证** |
| H11a | `kstrtoint(val,10)`：所有 shell 合法 TARGET（含前导零）解析为十进制 800..5000 并被 setter 接受 | **已验证** |
| H11b | 八进制坑已消除：`03000→3000`、`0800→800`（`10716d9` 为八进制/拒绝） | **已验证** |
| ABI | `CVCHG_KO_ABI=11` = Rust `EXPECTED_KO_ABI=11` | **已验证** |
| Cleanup | `pdqc_cap_ma` 在 Rust `clear_kernel_hooks_opts` 清理列表 | 静态**已验证**；运行期未执行 |

源码位置：`cvchg.c` param 151–182、setter 158–170、PD/QC 目标 258–275、`vote_pre` 341–362、
ABI 97；`rust/sys.rs` 20、1398 附近的清理列表。

### 4.2 看守与启动（`model_watcher.py`，19 checks）

| ID | 不变量/断言 | 结果 |
|---|---|---|
| W1 | TARGET 仅全数字 800..5000 保留原串，否则 3000；非零写入 ∈ [800,5000]；内核按十进制解析 | 模型 + dash 23 候选 + mksh 9 候选：**已验证** |
| W2 | 去空白后精确 `ct∈{6,7,11,12}`；连续 2 次 PD/QC 才写 TARGET；任一非 PD/QC 立即 `ok=0` 写 0 | 模型 + 实际序列（dash/mksh）：**已验证** |
| W2b | 非 PD/QC/空/`06`/`6 7`/`N/A` 等均不保持 TARGET | 模型 + 实跑：**已验证** |
| W3 | Ace6 启用 = `" $_model "` 含精确 token `PLQ110/OP6113L1/OP6113L1CN/ktm/ossi`；DT fallback 永不改变结果 | 模型 + 12 类实跑：**已验证** |
| W4 | marker 白名单 `{0,off,OFF,false,FALSE}→关`、`{1,on,ON,true,TRUE}→开`；其他保持机型默认 | 15,840 组模型 + 18 marker × 12 类实跑：**已验证** |
| W5 | 仅可执行且 `_pdqc=1` 时启动 `pdqc-watch.sh 3000`，后台启动早于 `exec cvchg service` | 216 次 service 实跑 + 非可执行 10 次：**已验证** |
| W-DYN1 | 实际新看守：合法 TARGET 经 debounce 写入；非法/越界→3000；TERM 清理 | dash/mksh：**已验证** |
| W-DYN2 | 实际新看守：2 次 debounce；6/7/11/12 保持 3000；8/9/4/0/13/14/`Fast`/空/`06`/`6 7` 立即 0 | dash/mksh：**已验证** |
| W-DYN3 | `battery_log_head` 逗号列解析出精确 `charge_type` 列，再取 `battery_log_content` 对应字段；CR 处理；缺头/缺字段/列名带空格→0 | 实际脚本：**已验证** |
| W-DYN4 | 等待 `PARAM` 与 `CTLLOCK` 同时存在才工作；无序超时 120×0.01s 退出 0、删 PIDFILE；等待期间 `disable` 立即退出 | 实际脚本（dash/mksh）：**已验证** |
| W-DYN5 | `CTLLOCK`/`PARAM`/`MODDIR` 消失或 `disable/remove` 均触发退出、写 0、删 PIDFILE；`INT/TERM/HUP` trap **现在 exit 0** | 实际脚本：**已验证** |
| W-PID | 单实例生效；死 PID 的陈旧 pidfile 会被覆盖；**反例**：pidfile 指向无关存活 PID 时新看守退出 0、无人看守 | 实际脚本：**已验证反例** |
| W-FALLBACK | **反例**：getprop 三项全空 + `/proc/device-tree/model=PLQ110` 不启动看守 | 实际 service：**已验证反例** |
| W-SRC | 新看守的等待/解析/debounce/trap/PID 结构、默认值、`PARAM/SLEEP/PIDFILE/CTLLOCK` 覆盖；引擎 `id=cvchg`、无 `updateJson`；服务精确 token + marker 白名单 | 源码契约：**已验证** |

位置：`engine/产物/cvchg/bin/pdqc-watch.sh` 1–81；`service.sh` 16–35；`engine/产物/cvchg/module.prop`。

### 4.3 引擎门禁（`model_engine_gate.py`，16 checks）

| ID | 不变量/断言 | 结果 |
|---|---|---|
| E1 | 全功能 `allow=1 ⇔ ENGINE=dtbo ⇔ BL=unlocked ∧ ¬JAILBREAK ∧ CVCHG_STATE=missing` | 18 状态模型 + 84 次 `env.sh`（7 种 cvchg 形态）：**已验证** |
| E2 | `ENGINE=kernel ⇒ allow=0` | **已验证** |
| E3 | `KERNEL_ENGINE=cvchg ⇔ CVCHG_STATE∈{installed,running}` | **已验证** |
| E4 | 优先级 `jailbreak > bl-locked > bl-unknown > cvchg-present > bl-unlocked` | **已验证** |
| E5 | Lite（ff0c00a）：`allow=1 ⇔ BL=unlocked ∧ ¬JAILBREAK ∧ CVCHG_STATE=missing`；`ENGINE=dtbo`、`KERNEL_ENGINE=missing` 恒定；`CVCHG_STATE` 真实检测 | 模型 + 84 次 env：**已验证** |
| E6/E7-FIX | Lite 检测到 cvchg 后 `ENGINE_REASON=cvchg-present`、`allow=0`；customize 拒绝安装（“Lite 安装取消”并提及 cvchg）；service/unthrottle 门禁拦住 | 实际脚本：**已验证（修复）** |
| E-SVC | 全功能/Lite `service.sh`：被门禁状态在**任何 `obk` 调用前退出 0**；放行状态才进入 `obk` | 36 次实跑：**已验证** |
| E-UT | 全功能/Lite `unthrottle/service.sh`：被门禁只记录并退出，不碰 voter；放行状态才走到 `COOL_DOWN` 等待 | 36 次实跑：**已验证** |
| E-CUST | 全功能/Lite `customize.sh`：**任何状态都无 `prof apply`**；全功能被门禁时完成安装但输出“dtbo 未改动”；Lite 被门禁时 `abort_clean` 退出 1 且无 `installed`；放行状态越过门禁后因宿主无 dtbo 分区中止 | 36 次实跑：**已验证** |
| E-S1..S5 | 门禁支配 `prof apply`/`obk`；`abort_clean` exit 1；Lite 检查 `DTBO_WRITE_ALLOWED`；unthrottle 运行期重检存在 | 静态：**已验证** |
| E-S6 | `cvchg_detect` running > disable/remove > bin/cvchg|bin/ko 优先级；路径 `/data/adb/modules/cvchg`、`/sys/module/cvchg` | `env.sh` 实跑：**已验证** |
| E-S7 | Lite `env.sh` 调用 `cvchg_detect()`，`cvchg-present` 分支 `ENGINE_REASON=cvchg-present`、`DTBO_WRITE_ALLOWED=0`、`KERNEL_ENGINE=missing` | 静态：**已验证** |
| E-S8 | WebUI `engineAllowsWrite()` 要求 `ENGINE==='dtbo' ∧ DTBO_WRITE_ALLOWED==='1'`；读取失败/未知不放开；`prof apply`/`prof revert` 前强制重读 | 静态：**已验证（未穷举 JS）** |
| E-S9 | `build-engine.sh` 移除上游二进制兜底；强制 `ENGINE_RUST_BIN`+`ENGINE_KO_DIR`；打包 LICENSE/NOTICE/GPL 文本 | 静态：**已验证**；实际构建未执行 |
| E-S10 | 引擎 `customize.sh` 升级保留 `pdqc_27w` | 静态：**已验证** |

位置：`src/module/lib/env.sh` 136–294；`src/lite/lib/env.sh` 239–283；`src/lite/customize.sh` 155–181、391；
`src/module/customize.sh` 155–195、416；`src/module/service.sh` 40–58；`src/lite/service.sh` 40–53；
`src/module/unthrottle/service.sh` 22–50、137–205；`src/lite/unthrottle/service.sh` 22–50、197–205；
`src/module/lib/ui.sh` 86–97；`src/module/webroot/app.js` 599–660、900–930、1259–1285、1539–1577；
`build-engine.sh` 全文件；`engine/产物/cvchg/customize.sh` 35–40。

---

## 5. 反例、边界与缺口（`ff0c00a` 实测/构造）

### 5.1 PID 复用/陈旧 PID 导致看守空转（W-PID）

`pdqc-watch.sh` 用 `PIDFILE` + `kill -0 old` 做单实例。若 `pdqc-watch.pid` 残留且其中 PID 被系统复用给
**无关存活进程**，新看守会判断“上一实例还活着”并直接 `exit 0`，不写 `pidfile`、不写 0、不监视。
实测：把 Python 进程 PID 写入 pidfile → 新看守 rc=0、param 保持 0、pidfile 仍在；没有看守在跑。
- 风险：若旧看守已死而 pidfile 残留且 PID 撞上任意进程，PD/QC 27W 功能静默失效；安全侧仍因无人刷新
  而在 ≤3s 后回到恒等，但用户以为“正常启动”。死 PID 的 pidfile 会被覆盖（实测）。
- 建议：pidfile 内存活判定加 `/proc/$old/cmdline` 校验（必须包含 `pdqc-watch`）或记录启动时间/使用锁目录
  （`flock` 在 `/data` 不可用，注意 Android `/data` 限制）；清理陈旧 pidfile 时优先校验 cmdline。

### 5.2 设备树 fallback 死分支（W-FALLBACK）

`_model="$(getprop A) $(getprop B) $(getprop C)"` 至少两个空格，`[ -n "$_model" ]` 恒真，
`/proc/device-tree/model` fallback 永不执行。实测三项 getprop 全空 + DT model=PLQ110 → 不启动。
- 影响：只有 DT model、getprop 属性不可用的机器默认关闭（安全但功能不生效）；getprop 属性可能被 root
  `resetprop` 伪造（信任边界）。注：`ff0c00a` 之后的 `5859567` 已修此 fallback（验证时已观察到，未纳入本轮快照验证）。
- 建议：`_model` 去空白后再判空，或逐属性/DT model 收集 token。

### 5.3 并发双读（H10b）

钩子先读 `cap` 再读 `updated`；两个 `READ_ONCE` 不是一致快照，setter 两个 `WRITE_ONCE` 也不是原子对。
构造：watcher 写 `cap=0` 后写 `upd=new`，钩子读到旧 `cap=3000` + 新 `upd`，在 <3s 内可再抬一次
（cur=2999→3000）。安全上界（≤5000、只升不降、仅 WIRED_ICL）仍成立；但“cap 写 0 后这一拍必须恒等”
不成立。建议需要严格即时关断时先读 `updated` 再复读 `cap`，或加内存屏障/seqlock；否则在文档说明尾窗。

### 5.4 钩子不重新 clamp cap（H-OBS1）

正常 setter 闭包把 `cap` 限在 `{0}∪[800,5000]`；但 `vote_pre` 只检查 `cap>0`，若内核内存被破坏或
非法模块绕过 setter 写入 >5000，钩子可能写出 >5000。属防御深度缺失；建议钩子内加
`pdqc_cap ≤ PDQC_CAP_MAX_MA`（或 `cap<800 && cap!=0` 视为无效）。

### 5.5 marker 非法值不是“关闭”

marker 只认白名单词；空文件、`False`、`enable`、`2`、`yes` 等**不覆盖**机型默认。Ace6 上写
`False` 或文件被截空仍启用；非 Ace6 仍关闭。建议严格校验/拒绝非法值，或在 README 明确大小写与可接受词。

### 5.6 等待控制器锁超时不重启

新看守等待 `PARAM`+`CTLLOCK` 最多 120×1s；超时 `cleanup` 退出 0。`service.sh` 以 `&` 启动后 `exec cvchg service`，
不监督看守；若控制器 120s 内没建锁或之后锁消失，看守退出后无人重启。安全侧 3s 时效兜底，
但 27W 抬升会静默停止。`CTLLOCK` 由 Rust 控制器管理（`sys.rs` 有 `logs/.cvchg.lock` 路径；`service.rs` 退出时清理），
其创建/销毁时机未在本轮真机验证。
- 另：`read_charge_type` 的 `head` 与 `content` 是两次独立读取，若 header/content 更新不同步，
  列索引可能对应到别的字段；若该字段恰好为 6/7/11/12 会误判（实际 header 通常静态；属未覆盖假设）。
- 建议：等待锁超时后重试/由 service 监督；记录退出原因；研究 `battery_log_head/content` 的原子性。

### 5.7 单实例的启动竞态（分析，未动态复现）

两个看守几乎同时启动时都可能看到“无 PIDFILE 或旧 PID 已死”，各自写 `$$` 到 pidfile 并同时运行；
最后写入者占 pidfile，另一个成为无 pidfile 的幽灵看守。二者都遵循相同 PD/QC/3s 规则，
非零写入值都在 [800,5000]；不会越界，但不保证单实例。建议使用原子锁目录（`mkdir`）而非 pidfile。

### 5.8 精度/边界提示

- TARGET 前导零现在按十进制被内核接受（`03000` 实际 3000）；保留原串写入，无歧义。
- `debounce` 使进入 PD/QC 后约 `2×SLEEP`（默认 0.5s）才抬升；离开 PD/QC 在一个轮询周期内写 0。
- `sleep "$SLEEP"` 若被子进程/调度延迟 >3s，内核按过期处理（恒等，fail-safe）；正常 0.25s 节拍余量充足。
- 若 `PDQC_SLEEP` 被外部覆盖为极大值（测试覆盖环境变量；生产 `service.sh` 不设置），可能持续到期。
- 4 项 drain 模式（无 PDE）下 `read_charge_type` 失败返回空 → 写 0（fail-safe）。

---

## 6. 假设与无法由代码保证的事项（未覆盖/需真机确认）

### 6.1 看守被杀/调度停顿与 3s 窗口

- 3s 时效是唯一兜底：看守被杀、等待超时退出、调度冻结 ≥3s 后，钩子按恒等处理。
- 被杀后旧 TARGET 仍可在**最后写入后 3s 内**生效；若这 3s 内 `charge_type` 变为 DCP/PPS，仍可能按旧 PD/QC
  目标抬升（另加一个轮询周期的读取滞后）。`ff0c00a` 的 trap 已能正常写 0 并退出，但 SIGKILL 无法捕获；
  单实例 PID 复用反例（5.1）也会造成无人看守。
- 未覆盖：真实 Android 调度延迟、休眠/冻结、`sleep` 行为、系统关机时信号顺序。

### 6.2 `charge_type` 枚举来源与 `battery_log` 格式

- 代码假设 `6=PD, 7=PD_DRP, 11=QC2, 12=QC3`；枚举由 OPLUS 驱动定义，代码/测试没有验证；若 PPS 等其他模式
  也上报 6/7/11/12，或枚举值变化，会在非 PD/QC 模式抬升。
- 新看守依赖 `battery_log_head` 第一行逗号分隔列名精确等于 `charge_type`，`battery_log_content` 第一行
  对应字段是纯数字；真实节点路径（`/sys/class/oplus_chg/battery` 或 `/sys/devices/virtual/oplus_chg/battery`）
  与格式未在本轮真机验证。格式不符时 `read_charge_type` 返回空 → 写 0（fail-safe，但功能不生效）。
- 另：`head`/`content` 分两次读取、仅取首行；更新不同步/多行/CRLF（CR 已处理）等边界未覆盖。
- 建议：真机采样各协议/充电状态的 battery_log 与 `charge_type`；必要时在 setter/钩子加第二判据（协议票/PD 状态）。

### 6.3 `WIRED_ICL` 是否总有安全 voter

- 钩子只改 `WIRED_ICL` 的 `SPEC_VOTER` 票；注释假设 `WIRED_ICL` 按 Min 聚合，`COOL_DOWN`、`HIDL` 等既有
  voter 原样保留（`ff0c00a` 注释已改为“具体安全票由厂商栈决定，不删除任何既有 voter”）。若聚合类型不是 Min、
  安全票缺失或不参与，3000mA 可能绕过温控/限流。代码无法验证，需驱动/DT 源码与真机。
- 未验证 `vote()` 的 `(votable, client, en, val)` ABI 在目标 KMI 6.1/6.18 的稳定性；kprobe 注册失败按未接管
  （安全，功能失效）；`kname_eq` 只比较含 NUL 的固定长度，指针合法性与字符串 NUL 结尾是假设（有极小越界读可能）。
- 既有 `full_hook`/`svooc_full_hook` 对 PPS/UFCS/VOOC 的影响不在本轮范围；只验证它们不碰 `SPEC_VOTER/WIRED_ICL`。

### 6.4 `SPEC_VOTER` 客户端名与字符串

- 精确要求客户端字符串为 `SPEC_VOTER`、votable 为 `WIRED_ICL`（NUL 结尾）；改名/变体会不命中（fail-safe）。
- 客户端指针由 kprobe 命中 `vote()` 传入；`kaddr_valid` 只检查内核地址范围，不证明字符串合法/可读长度。
- 建议真机确认 KMI 下 kprobe 命中与字段值；保留 `vote_kp_ok`/调试日志观测。

### 6.5 param 权限与唯一写者

- `module_param_cb(..., 0644)`：任何 root 进程/模块可写 0、800..5000 并刷新 freshness，**绕过看守的
  charge_type 白名单**；这是 root 信任边界，代码无法阻止。`root` 也可直接 `obk prof apply` 绕过所有门禁。
- 看守运行于 root；SELinux/权限拒绝时 `echo ... > PARAM 2>/dev/null` 静默失败，无日志、无重试；
  `service.sh` 不检查看守启动成功。`pdqc_cap_ma` 被非法写 >5000 时钩子不 re-clamp（5.4）。
- 建议：钩子防御式上限；param 改 0600/0200（root 仍可写，仅减少非预期写者）；看守写失败记录；
  文档明确 root 信任边界。

### 6.6 `service.sh` 机型识别

- `ff0c00a` 保持 `10716d9` 的精确 token 匹配（`" $_model "` 与 `" TOKEN "`），修掉了 `8c5a33f` 的子串误开；
  但 DT fallback 死分支仍在（5.2）。
- getprop 值可被 resetprop 伪造（root）；非 Ace6 的 marker=1 可强制开；marker 非法值保持默认（5.5）。
- 未验证真实 Ace6 三个 getprop 的值；harness 用 fake 值覆盖 12 类，不等于真机采集。

### 6.7 多实例/超时/生命周期

- `ff0c00a` 已有 pidfile 单实例 + trap 退出 + 120s 等待上限；仍无 supervisor/restart（5.6），
  PID 复用（5.1）与同时启动竞态（5.7）未用锁目录消除。
- 多实例若同时存在且 TARGET 不同，cap 可在合法值间切换；上界仍 ≤5000、只升不降。
- `service.sh` 启动看守后 `exec cvchg service`；若 `cvchg` 二进制缺失但 ko 已加载，看守仍会等待/运行，
  由 PD/QC 与 3s 时效约束；若 ko 未加载，PARAM 缺失 → 等待/超时退出。未真机验证模块安装/加载时序。

### 6.8 引擎门禁的假设与未覆盖

- **模块 ID/路径硬编码**：全功能检测 `/data/adb/modules/cvchg` 与 `/sys/module/cvchg`；引擎 ID `cvchg`。
  若模块改名/换路径且未加载，全功能可能当 missing 并写 dtbo；若 sysfs 名不同则检测不到。
- **disable/remove 语义**：running 优先于 disable/remove（保守让位）；未加载且有 disable/remove 判 missing。
  依赖 KernelSU/Magisk 对标记文件与加载时序的行为。
- **运行期让位窗口**：全功能启动后若 boot 内才加载 cvchg，`unthrottle` 每 `ENGINE_RECHECK_SEC`（默认 5s）重检，
  最多约 5s 内双方同时操作 voter，随后释放退出；只静态确认重检存在，未动态测时序；环境变量可调大。
- **全功能 service 只做一次门禁**：启动后不重检；unthrottle 负责重检；`cv_daemon` 等停止时序由 unthrottle 的
  `stop_cv_daemon_if_enabled` 处理，未全覆盖。
- **WebUI**：`engineAllowsWrite()` 每次写前重读、未知 fail-closed，静态核对通过；JS 未穷举/竞态模型。
- **`obk` 二进制**：模型依据脚本/UI 中唯一 `prof apply`/`prof revert` 断言“被门禁状态无 dtbo 写路径”；
  `obk` 内部是否隐式写 dtbo/备份未逆向；root shell 可直接 `obk prof apply` 绕过。
- **引擎模块自身无互斥检查**：引擎 `customize.sh`/service 不检测 ChargeKit；互斥依赖全功能让位、Lite 拒绝与
  文档；全功能/Lite 同 ID `ace6_charge_kit` 由模块管理器替换（平台行为，非脚本检查）；与 `cvchg` 不同 ID 可同装
  （但 Lite 现拒绝，全功能让位）。
- **`build-engine.sh`**：静态确认移除上游兜底与 GPL 打包；未实际运行构建（需 CI 产出的 fork 二进制，不联网）。
- **Rust `clear_kernel_hooks_opts`**：静态确认加入 `pdqc_cap_ma`；Rust 运行期执行未验证。
- **BL 检测/kernel_env**：`env.sh` 实跑用 representative fixtures（unlocked/locked/unknown）；完整 cmdline/属性
  冲突规则与 `kernel_env` 未在门禁模型穷举（属既有逻辑）；`bl_detect` 的属性伪造/冲突按代码保守 unknown。

### 6.9 内核/平台层一般假设

- 未在真机加载 `cvchg.ko`，未编译内核；钩子语义来自 C 源码 + 静态契约，不是内核实际执行验证。
  `kprobe` 注册、arm64 内存序、jiffies 宽度/HZ 配置、`kstrtoint` 精确边界（空白/`+`/`0x`/超长）均为假设。
- `kstrtoint(val,10)` 对前导零按十进制（模型与内核文档一致），未在本机内核上执行验证。
- 未验证 Android mksh 与 dash 在极端输入（超长 TARGET、非 ASCII、信号时序）上的差异；已用 mksh R59 跑关键用例。
- 未验证 SELinux、模块安装器脚本环境、PATH/权限、`/data/adb/modules` 挂载可见性、`post-fs-data` 与 `service` 时序。
- `ui.sh` 的 `abort` 真实安装器行为未执行；harness 用 `abort` 桩验证 `abort_clean` 的控制流（先 `abort` 后 `exit 1`/删模块目录）。
- 32 位 jiffies 或超长 uptime 的极端区间未建模（H9 只证 elapsed<2^63）。

---

## 7. 覆盖边界（模型未做的事）

| 未覆盖项 | 说明 |
|---|---|
| 真机内核执行、kprobe、内存序、HZ 实值 | 无设备/内核构建；源码语义 + 契约 |
| OPLUS `battery_log_head/content` 真实格式与更新时序 | 用 fixture 测解析逻辑；真实节点未采集 |
| WIRED_ICL 安全票/Min 聚合 | 无 vendor 驱动源码/DT |
| `obk` 二进制其他 dtbo 写路径 | 未逆向；仅覆盖脚本/UI 显式调用 |
| WebUI JS 全状态/竞态 | 静态条件核对；`exclusive`/TTL 未建模 |
| unthrottle 5s 运行期重检时序 | 仅静态确认；动态停在门禁启动 |
| 真实 `prof apply` 写盘 | harness 无 dtbo 分区，放行状态停在中止点；只证门禁未放行时不会调用 |
| 等待 120s 超时后的真机时序 | harness 把等待 sleep 加速为 0.01s；超时逻辑本身实测 |
| 多看守同时启动竞态 | 仅代码层分析；未做并发模型检查 |
| `build-engine.sh` 实际构建 | 需 CI 产物，不联网 |
| Rust `clear_kernel_hooks_opts` 运行期 | 只静态核对列表 |
| 平台模块管理器行为 | 同 ID/disable/remove 依赖 Magisk/KernelSU |

---

## 8. 复现命令与输出

```sh
cd /root/formal-model
python3 verify_all.py
```

完整输出：`/root/formal-model/results/verify-all.txt`。关键输出：

```text
ChargeKit formal verification
target commit: ff0c00a (resolved: ff0c00a); repo HEAD now: ff0c00a
...
PASS H1-H6: exhaustive hook model over 691488 combinations: 0 violations
PASS H7a: setter accepts exactly {0} U [800,5000] (rejects 1..799, <0, >5000) ...
PASS H7b: rejected values (1..799, <0, >5000) leave cap/updated unchanged ...
PASS H10b: stale-pair interleaving can raise once using the old cap after cap was set to 0 ...
PASS H11a: kstrtoint(val, 10): every shell-valid watcher target ... parses to its decimal value ...
PASS H11b: octal pitfall removed: e.g. '03000' -> 3000 (not 1536); '0800' -> 800 ...
PASS H-SRC16: pdqc_cap_ma is in Rust clear_kernel_hooks_opts cleanup list
...
PASS W1: TARGET 合法化 ... kernel parses these as decimal (base 10)
PASS W2: debounce: non-PD/QC sample always resets counter and writes 0; TARGET only after 2 ...
PASS W4: marker override only for whitelisted tokens ... (15840 combinations)
PASS W-DYN1: actual ff0c00a pdqc-watch.sh (dash full target matrix, mksh subset) ...
PASS W-DYN2: actual watcher: 2-sample debounce, stays 3000 for 6/7/11/12, clears to 0 immediately ...
PASS W-DYN3: battery_log_head comma-column parse ...
PASS W-DYN4: wait loop: blocks until PARAM and CTLLOCK both exist; 120s timeout exits 0 ...
PASS W-DYN5: loop exits on CTLLOCK/PARAM/MODDIR disappearance or disable/remove ... TERM/INT/HUP trap now exits 0 ...
PASS W-PID: single instance works; stale dead PID overwritten; COUNTEREXAMPLE: PIDFILE pointing at an unrelated live PID ...
PASS W5: service harness: 12 model classes x 18 markers = 216 runs ... (mksh subset 24 runs)
PASS W-FALLBACK: counterexample: all getprop empty + /proc/device-tree/model=PLQ110 does not start watcher ...
...
PASS E1-E6: pure model over 18 states: full allow iff ...; Lite allow iff unlocked+no-jb+no-cvchg ...
PASS E0: actual env.sh (full & lite): 84 state runs match the state model
PASS E-SVC ... (full & lite, 36 state runs)
PASS E-UT ... (full & lite, 36 state runs)
PASS E-CUST ... (full & lite, 36 state runs)
PASS E7-FIX: Lite+cvchg coexistence now refused (ff0c00a) ...
PASS E-S9: ff0c00a build-engine.sh: upstream binary fallback removed ...
PASS E-S10: ff0c00a engine customize.sh preserves pdqc_27w marker on upgrade
...
TOTAL: 60 checks, 41.2s
```

单独模型：

```sh
cd /root/formal-model
python3 model_pdqc_hook.py     # 25 checks
python3 model_watcher.py       # 19 checks
python3 model_engine_gate.py   # 16 checks
```

快照默认 `/root/ck2 @ ff0c00a`；可用 `CK2_DIR`/`CK2_COMMIT`/`CK2_SNAPSHOT` 覆盖；仓库未改。
若后续提交再前进，脚本会仍验证 `ff0c00a`；需对新提交验证时同步更新硬编码断言的常量/结构。

---

## 9. 建议（按优先级）

1. **PID 文件健壮性**：`kill -0` 前校验 `/proc/$pid/cmdline` 含 `pdqc-watch.sh`，或改用原子锁目录
   （注意 `/data` 不支持 `flock(2)`，可用 `mkdir` lock）；避免 PID 复用让新看守空转。
2. **DT model fallback 修复**：对 `_model` 去空白后判空，或逐属性/DT 收集 token。
3. **等待锁超时后的可恢复性**：看守超时退出后由 service 监督/重启，或把等待上限与重启策略交给
   supervisor；记录退出原因；避免 27W 静默停用。
4. **`battery_log` 真机校验**：采集各协议/模式的 `battery_log_head/content` 与 `charge_type`，确认列名/位置/
   更新节拍；若 header/content 可能不一致，考虑单次读取快照或校验列结构后再解析。
5. **钩子防御深度**：`vote_pre` 内 clamp `pdqc_cap ≤ 5000`（并拒绝 `1..799`），并考虑一致读消除 H10b 单次尾窗。
6. **marker 非法值**：严格校验；非法/空文件建议按 0（fail-safe）或至少日志告警；文档列明大小写白名单。
7. **文档/信任边界**：明确任何 root 可写 `pdqc_cap_ma`、可绕过看守 `charge_type` 白名单、可直接 `obk prof apply`；
   把 `charge_type` 枚举、`WIRED_ICL` Min 安全票、`battery_log` 格式、cvchg 安装路径/ID、等待锁超时作为真机验证项；
   更新 README 的“Lite 禁止与引擎同装”为“ff0c00a 起已由代码拒绝”（现已实现）。
8. **测试**：把本模型或关键检查纳入 CI；现有 `tests/test-engine-pdqc.sh` 已加 watcher 行为用例，但仍建议覆盖
   PID 复用、fallback 死分支、并发双读、marker 非法值、`battery_log` 多格式/缺字段等边界。

---

## 附录：关键源码摘录（`ff0c00a`）

内核钩子（`cvchg.c` 350–361）：

```c
if (pdqc_cap > 0 && pdqc_age < PDQC_CAP_FRESH_JIFFIES &&
    ((u32)regs->regs[2] & 1u) &&
    kname_eq(client, "SPEC_VOTER", 11) &&
    vote_target_wired_votable(votable)) {
        int cur = (int)(u32)regs->regs[3];
        if (cur >= PDQC_TRANSIENT_MAX_MA && cur < pdqc_cap) {
                regs->regs[3] = (unsigned long)pdqc_cap;
        }
}
```

setter（`cvchg.c` 158–170）：

```c
int v = 0, ret = kstrtoint(val, 10, &v);
if (ret) return ret;
if (v != 0 && (v < PDQC_TRANSIENT_MAX_MA || v > PDQC_CAP_MAX_MA))
        return -EINVAL;
WRITE_ONCE(pdqc_cap_ma, v);
WRITE_ONCE(pdqc_cap_updated, jiffies);
```

看守关键结构（`pdqc-watch.sh` 1–81）：`PARAM=${PDQC_PARAM:-...}`、`SLEEP=${PDQC_SLEEP:-0.25}`、
`PIDFILE`/`CTLLOCK`、`trap 'cleanup; exit 0' INT TERM HUP`、单实例 `kill -0`、等待 `PARAM`+`CTLLOCK`
（`waited -lt 120`）、`battery_log_head/content` 列解析、`ok≥2` debounce、退出 `cleanup`。

引擎选择（`env.sh` 260–294；Lite 在 `src/lite/lib/env.sh` 259–283）：全功能/ Lite 均按
`jailbreak > bl-locked > bl-unknown > cvchg-present > bl-unlocked`；Lite `ENGINE=dtbo`，
`allow=1` 当且仅当 `unlocked ∧ ¬jailbreak ∧ cvchg missing`。

---

*报告由 formal-proof 子代理生成；仓库只读；模型与完整日志见 `/root/formal-model/`。*
