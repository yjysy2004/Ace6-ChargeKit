# 独立审查：Ace6 ChargeKit GPL 引擎 fork 与 PD/QC 27W 内核钩子

审查时间：2027-01-02 14:35 CST（结论按最新提交 `10716d9` 口径；14:40 复核 10716d9 后 watcher/service 仍未改动）
审查人：engine-audit（只读，未修改 /root/ck2）

## 0. 审查基线

- **当前审核基线：`10716d93c1f45eed968999a29afbe9bf8bbee0e0`**（bump ko_abi 10→11、Ace6 型号精确匹配、补 ABI 断言）。
  - 10716d9 自身只改：`engine/src/cvchg.c`（`CVCHG_KO_ABI` 10→11）、`engine/src/rust/sys.rs`（`EXPECTED_KO_ABI` 10→11）、`engine/src/rust/tests/{control,service}.rs`、`engine/产物/cvchg/service.sh`（型号 token 精确匹配）、`engine/ACE6-FORK.md`、`tests/test-engine-pdqc.sh`。
  - `/data/adb/modules/cvchg/pdqc_27w` 覆盖、`bin/pdqc-watch.sh`、3 秒 `jiffies` 时效、`pdqc_cap_ma` 参数与钩子本身都来自前面的 `01afb59` / `8c5a33f`，**10716d9 没有改动 watcher 和 service.sh 的启动顺序**。
- 前一提交：`8c5a33f21b0c28ce5e1cf5d9f988c13791a9253f`（bound PD/QC hook param + watcher liveness timeout; add invariant test + CI; fix CI pack）。
  - `engine/` 整体由 `01afb59` 引入；`8c5a33f` 只改了 `engine/src/cvchg.c`、`engine/ACE6-FORK.md`、`.github/workflows/{ci,engine-build}.yml` 与新增 `tests/test-engine-pdqc.sh`。本报告覆盖 `01afb59` 引入的 `engine/` 内容，并在每项标注「10716d9 是否已修」。
- 工作区未提交改动（审查时）：`build-engine.sh`（sha256 用相对路径）、`engine/产物/cvchg/README.md` 头部、`release-notes/engine-v2.6.0-beta.1-ace6.1.md`；均与本报告的 P0/P1 无关。
- **截至 10716d9：P0 仍 2 项（P0-1、P0-2），P1 仍 5 项（P1-2～P1-6）；P1-1（ko_abi 未 bump）已在 10716d9 修复，不计入当前阻断。**
- 对照物：
  - 上游 cvchg `v2.6.0-beta.1`（commit `4af2796`）：`/root/cvchg-src/`。
  - 真实驱动：`/root/oplus-src/oplus_chg_wired.c`、`/root/oplus-src/oplus_chg.h`。
  - Ace6 原厂 DT 快照：`/root/ck-backup-20270101-211658/obk/stock/12211e5f654dc176.snap`。
  - ChargeKit 全功能 / Lite：`src/module/`、`src/lite/`、`docs/`、`README.md`、`build-engine.sh`、`.github/workflows/engine-build.yml`。
  - 公开真机节点 dump：一加 Ace 6（OP6113L1/PLQ110）`Eikeitsu/QSC-Battery` issue #18（见 §6 证据）。
- 已运行：`sh tests/test-engine-pdqc.sh`（8c5a33f 与 10716d9 均 EXIT=0）；`bash tests/check.sh`（EXIT=0）。这两套测试都**抓不到**下面两个 P0。

## 1. 结论

**以 10716d9 为准：未发现「钩子算术/投票语义」级别的内核错误，但发现 2 项 P0、5 项 P1，因此仍不建议合入/发布当前形态。** PD/QC 27W 在正常冷启动下有两道独立的失效，任何一道成立功能都等于没开：

1. **P0-1 watcher 在 ko 加载之前启动，见不到 `/sys/module/cvchg/parameters/pdqc_cap_ma` 就直接退出**，之后没有任何进程会再把它拉起来。
2. **P0-2 watcher 读的是 `/sys/class/power_supply/battery/charge_type`，这个节点在 Ace6 上是字符串（实测 `Fast` / `N/A`），不是 OPLUS 枚举 6/7/11/12**，就算 watcher 活着也永远匹配不到，只会一直写 0。

除此之外，钩子还脱离了引擎守护进程的生命周期与配置/FAILSAFE 控制（P1-2）、模式切换存在约 1 秒的误抬窗口（P1-3）、Lite 与引擎的互斥只有文档没有代码门禁（P1-4）、`build-engine.sh` 的默认兜底路径和当前本地 `dist/` 产物会产出「fork 版本号 + 上游 ko（无 pdqc 参数）」的坏包（P1-5）、Ace6 默认开启但当前功能未经验证（P1-6）。ko_abi 已在 10716d9 修好（C 与 Rust 均为 11，并加了断言），但必须确认该提交进入发布包，且旧 abi=10 ko 会被热替换。

**钩子本身的核心算术是成立的、方向可救**：只改 `WIRED_ICL` 的 `SPEC_VOTER` 的 val、只升不降、跳过 500mA 升降压瞬态；`WIRED_ICL` 是 `VOTE_MIN`，其他 voter 原样保留，所以不会用抬升覆盖 `COOL_DOWN/HIDL/STRATEGY/MAX` 等限制。Ace6 原厂 DT 解码也证实原厂 `pd/qc-iclmax-ma=2000`、`input-power-mw[PD/QC]=18000`，目标 3000mA 在 9V 下正是 27W，且 Ace6 DT 无 `pdqc-12v-support`。**最稳的修法是把 `pdqc_cap_ma` 的写入并进 Rust 守护进程**（它已经在读 battery_log 的 `charge_type`、已有生命周期与清理逻辑），删掉独立 shell watcher；若保留 watcher，至少先修 P0-1/P0-2 和 P1-2/P1-3。

## 2. 既有不变量逐条对照

| # | 既有不变量（证据） | 新代码是否保持 | 说明 |
|---|---|---|---|
| 1 | 内核钩子默认 inert；只由 Rust 守护进程在 ENGAGE/运行期公开参数开启；释放、FAILSAFE、卸载路径由 `clear_kernel_hooks_opts` 统一清零（`engine/src/rust/sys.rs:1386-1410`，`service.rs:649-652,1363,1373`） | **破坏** | `pdqc_cap_ma` 不在清理清单里，由 service.sh 另起的 shell watcher 独立控制；引擎停止/FAILSAFE/禁用都不会关掉它（P1-2） |
| 2 | 钩子或参数契约变化必须 bump `CVCHG_KO_ABI` 与 `EXPECTED_KO_ABI`，热替换依赖它（`src/cvchg.c:95-97`，`src/rust/sys.rs:18-20`，`service.rs:1058-1105`） | **8c5a33f 破坏；10716d9 已修** | 新增 `pdqc_cap_ma` 后仍为 10；驻留的上游 ko（abi=10）会被判为 AlreadyCurrent，不再替换（P1-1） |
| 3 | 只修改白名单 votable/client 的投票寄存器，保留其他 voter（`cvchg.c:246-256,296-331`；`wired.c:2970` 创建 `WIRED_ICL` 为 `VOTE_MIN`） | **保持** | 只动 `regs[3]`，且限 `SPEC_VOTER` + `WIRED_ICL`；`regs[0..2]` 不改；new 测试也断言了这一点 |
| 4 | BOOST/BUCK 过渡期的 500mA 票与卸载后的 500mA 票不抬升（`wired.c:1057,1123,1395,1460,1956`） | **保持（Ace6 上覆盖完整）** | 条件 `cur >= 800 && cur < cap`；Ace6 驱动里 `SPEC_VOTER` 的 500mA 票恰为 BOOST/BUCK/放开三种；但阈值 800 是 Ace6 经验值，其他机型瞬态电流若落在 800–2000 就会被抬（P2） |
| 5 | 协议类型用 OPLUS 内部枚举 `OPLUS_CHG_USB_TYPE_*`（`oplus_chg.h:259-274`），引擎从 battery_log 的 `charge_type` 列读取（`engine/src/rust/sys.rs:1702`） | **破坏** | watcher 读的是通用 power_supply `charge_type` 字符串节点（P0-2） |
| 6 | PD/QC 默认交还原厂（引擎 README/docs；control 只接管 UFCS/PPS/SVOOC） | **部分破坏** | 新钩子改的正是原厂 PD/QC 路径，但由独立 watcher 控制，不随引擎状态/配置/FAILSAFE 走（P1-2） |
| 7 | 所有 ICL 投票按 Min 生效；`WIRED_ICL` 上有 COOL_DOWN/STRATEGY/USB_ENHANCE/COMMON_POWER_CHECK/MAX/USER/HIDL/PD_PDO_ICL 等（`wired.c:849,1534-1543,1608,1845,2046,1911-1920`） | **保持** | 抬升 SPEC 不删其他 voter；但 `BTB_TEMP_OVER_VOTER` 并未出现在给到的 `wired.c` 里，`BATT_TEMP_VOTER` 投在 `output_suspend`（`wired.c:2056`），所以「安全票一定压在 WIRED_ICL 上」不是硬保证，注释措辞应收紧（P2） |
| 8 | ChargeKit 全功能检测到 cvchg（`/sys/module/cvchg` 或 `/data/adb/modules/cvchg/bin/{cvchg,ko}`）就 `ENGINE=kernel` 让位（`src/module/lib/env.sh:242-290`，`service.sh:40-57`，`unthrottle/service.sh:22-47,195-207`） | **保持** | fork 仍为 `id=cvchg`、`bin/cvchg`、`bin/ko`，门禁仍能识别；`disable/remove` 标记仍判 missing |
| 9 | Lite 只走 dtbo、不检测 cvchg、只做 BL/越狱门禁（`src/lite/lib/env.sh:260-280`，`customize.sh:156-177`，`service.sh:49-53`） | **保持原样（风险）** | 文档写「Lite 禁止与引擎同装」，代码没有 cvchg 检测；现在引擎是本仓库自己发布的，误同装概率变高（P1-4） |
| 10 | ChargeKit 只在 `ENGINE=dtbo` 时写 dtbo / 启动 unthrottle / 改环境（`src/module/service.sh:40-57`，`unthrottle/service.sh:22-47,195-207`） | **保持** | — |
| 11 | 模块 ID 保持 `cvchg` 以便升级与 ChargeKit 检测；移除上游 `updateJson` 防上游自动更新覆盖 fork（`engine/产物/cvchg/module.prop`；`tests/test-engine-pdqc.sh:36-37`） | **保持** | 版本 `v2.6.0-beta.1-ace6.1` / `versionCode=1581`，名称/作者/描述已更新；Rust 内没有硬编码更新检查 |

## 3. P0（阻断：功能必然失效；两项在 10716d9 仍存在）

### P0-1 冷启动时 watcher 在模块加载前退出，且不会重启

- 证据：
  - `engine/产物/cvchg/service.sh:19-33` 在脚本里只判断模型后直接以 `&` 拉起 watcher；第 35 行才 `exec "$MODDIR/bin/cvchg" service`。
  - `engine/产物/cvchg/bin/pdqc-watch.sh:14` 的循环条件是 `while [ -d "$MODDIR" ] && [ -e "$PARAM" ]; do`，`PARAM=/sys/module/cvchg/parameters/pdqc_cap_ma`（`:6`）。启动瞬间参数节点不存在 → 循环体一次都不执行 → 第 22 行 `echo 0`（失败）→ 退出。
  - ko 只在 Rust 服务里加载：`engine/src/rust/service.rs:949-954` 先等 `sys.boot_completed`，`:976-1002` 还有开机稳定等待（uptime<60 时最多约 25×1s + 5s），之后才到 `:1103-1104` / `:1091` 执行 `insmod`；`post-fs-data` 路径 `:1359-1370` 只清状态，不 insmod；`engine/产物/cvchg/post-fs-data.sh` 与 `customize.sh` 也没有 insmod。
  - 没有任何机制在 ko 加载后重新拉起 watcher；`classify_module_argv`（`engine/src/rust/sys.rs:989-1044`）只识别 `cvchg` 的 `service/run/wait`，watcher 不在托管范围内。
- 影响：正常冷启动下 PD/QC 27W **完全不会生效**；只有在「软重启/模块已驻留」或「`ko` 先被别的进程加载」的情况下 watcher 才可能活下来。ko 热替换（rmmod+insmod）同样会让 watcher 因参数消失而退出，之后不再恢复。
- 修复建议：把 watcher 的启动/停止/重启交给 Rust 服务在 `insmod` 成功回调之后做（或 watcher 自身对参数做有上限的等待，并在模块目录/disable 出现时退出，由服务监管重启）；同时把 watcher 纳入 `classify_module_argv`/`kill_module_procs`。新增 host 测试：参数启动时不存在、稍后出现，watcher 必须存活并开始刷新；参数消失/模块禁用后必须退出。

### P0-2 watcher 读错 `charge_type` 节点/格式，6/7/11/12 永远匹配不到

- 证据：
  - `engine/产物/cvchg/bin/pdqc-watch.sh:15-18` 读取 `/sys/class/power_supply/battery/charge_type`，按 `6|7|11|12` 匹配。
  - 6/7/11/12 是 OPLUS 内部 `OPLUS_CHG_USB_TYPE_*` 枚举：`oplus_chg.h:259-274`（`PD=6, PD_DRP=7, QC2=11, QC3=12`）；引擎自己读的是 battery_log CSV 的 `charge_type` 列（`engine/src/rust/sys.rs:1702`，`engine/src/rust/device.rs` 也用同一字段）。
  - `/sys/class/power_supply/battery/charge_type` 是 Linux power_supply 的通用属性，ABI 规定为字符串（`Standard/Fast/Trickle/...`，见 kernel ABI 文档 `sysfs-class-power`）；公开的 Ace6 真机 dump 在 PD 9V 充电时读到的是 `charge_type = Fast`，拔线时 `N/A`（见 §6 证据链接）。
  - 因此 `ct` 是 `Fast`/`N/A`/空，命中 `*` 分支，watcher 每秒只会写 0；即使生命周期修好，功能仍不会开启。用 `Fast` 做映射也不可行，因为它不能区分 PD/QC 与 UFCS/SVOOC/PPS。
- 修复建议（按可靠性排序）：
  1. 把 pdqc 参数写入并入 Rust 守护进程：复用 `read_battery_log` 的 `charge_type`，按引擎现有状态机（含 ENGAGE/释放/FAILSAFE）刷新/清零 `pdqc_cap_ma`；可同时删除 shell watcher 与 service.sh 的启动逻辑。
  2. 若保留 shell watcher：从 battery_log 的 `charge_type` 列取 OPLUS 枚举（或经真机验证过的 OPLUS 节点，如部分机型的 `/sys/class/power_supply/usb/real_type`——Ace6 上未确认，勿未经实测直接用）；对 `charge_type` 做「稳定两次采样才开、切走立即关」的去抖。
- 测试：在 host 测试里模拟真实 Ace6 的字符串值（`Fast`/`N/A`）和整数枚举两种输入，断言只有在 OPLUS 枚举 6/7/11/12 时才写 3000；当前测试只用 Python 状态模型假设了正确输入，所以漏掉了这个 P0。

## 4. P1（安全/生命周期/互斥/发布；除 P1-1 外，其余在 10716d9 均仍存在）

### P1-1 新增模块参数没有 bump ko_abi（仅 8c5a33f 有；10716d9 已修，当前不阻断）

- 证据：8c5a33f 时 `engine/src/cvchg.c:97` 为 `#define CVCHG_KO_ABI 10`，`engine/src/rust/sys.rs:20` 为 `EXPECTED_KO_ABI = 10`，与上游 `v2.6.0-beta.1` 完全相同（`/root/cvchg-src/src/cvchg.c:96`、`/root/cvchg-src/src/rust/sys.rs:20`）；`engine/ACE6-FORK.md:3` 当时也写 `ko_abi=10`。
- 影响：从上游 cvchg 或旧版 fork 软重启/热升级到本 fork 时，驻留的旧 ko（abi=10、无 `pdqc_cap_ma`）会被 `plan_ko_load` 判为 `AlreadyCurrent`（`service.rs:1058-1077`），不执行 rmmod+insmod；Rust 侧继续运行，但 `pdqc_cap_ma` 根本不存在，watcher 无参数可写（而且按 P0-1 已退出），27W 静默失效。
- 状态：`10716d9` 已把两端改为 11，`tests/control.rs:6847`、`tests/service.rs:835` 与 `ACE6-FORK.md` 同步；`tests/test-engine-pdqc.sh:38-41` 新增了 C/Rust ABI 一致且 ≥11 的断言。**该项在 8c5a33f 是缺陷，在 10716d9 已修复**，合入时需带上 10716d9 并确保旧 ko（10）会被热替换。
- 另外：`ACE6-FORK.md:17` 说「范围 0..5000」，而 `MODULE_PARM_DESC`（`cvchg.c:182`）写「0 = off; 800..5000」；实际 `pdqc_cap_set`（`:164`）接受 1..799（只是永远不生效）。文档与校验不一致，建议要么拒绝 1..799，要么把描述写清楚。

### P1-2 钩子脱离引擎守护进程的生命周期、配置与 FAILSAFE

- 证据：
  - `engine/产物/cvchg/service.sh:16-34` 的启动只依赖机型与 `pdqc_27w` 文件，不读取 `cvchg.conf`、不看引擎运行状态/FAILSAFE、不看 `disable`/`remove` 标记。
  - `engine/产物/cvchg/bin/pdqc-watch.sh:14-19` 只看「模块目录存在 + 参数存在 + charge_type」。引擎被禁用（`/data/adb/modules/cvchg/disable`）但未重启、或守护进程异常退出/进入 FAILSAFE/被停止时，watcher 仍会每秒写 3000，钩子继续生效。
  - `engine/src/rust/sys.rs:1386-1410` 的 `clear_kernel_hooks_opts` 清单是 `full_hook/ladder_hook/warm_hook/pdo_hook/svooc_*/pps_*`，**没有 `pdqc_cap_ma`**；`service_clear_hooks`（`service.rs:649-652`）、`run_post_fs_data`（`:1359-1369`）、`run_uninstall`（`:1371-1395`）因此都不会清它。
  - `sys.rs:989-1044` 的进程分类只认 `cvchg` 的 `service/run/wait`，watcher 既不会被 `kill_module_procs` 杀掉，也不会被统计；`run_uninstall` 能停掉 watcher 只靠「rmmod 让参数消失 / 模块目录被移除」这两个副作用（`:1371-1395`，`:2051-2125`）。
- 影响：
  - 上游「引擎写入的每个内核参数都由守护进程在退出/让位/FAILSAFE 时清掉」的不变量被打破；用户禁用模块、停止/异常退出控制器后 27W 仍可能继续，直到重启或 3 秒新鲜度过期（只要 watcher 活着，新鲜度永远会被刷新，不会过期）。
  - 卸载时若 `rmmod` 失败，watcher 会一直持续写参数直到模块目录被管理器删除；在这之前钩子仍是活的。
- 修复建议：将 `pdqc_cap_ma` 纳入 `clear_kernel_hooks_opts` 与引擎自身的状态机；watcher（若保留）必须检查 `disable`/`remove` 并随守护进程停止，且由服务托管；把 watcher 加入 `classify_module_argv`（例如 `wait`/新角色）以便卸载/停止时真正杀掉。

### P1-3 模式切换窗口：charge_type 离开 PD/QC 后最多约 1 秒内仍会抬升非 PD/QC 模式

- 证据：
  - watcher 轮询 `sleep 1`（`pdqc-watch.sh:20`），每拍先读 charge_type 再写参数；内核侧只校验「cap>0 + 年龄<3s + en + SPEC_VOTER + WIRED_ICL」（`cvchg.c:350-357`），**内核不知道当前协议**。
  - 驱动把 SVOOC 映射到 `OPLUS_WIRED_CHG_MODE_DCP`（`wired.c:720-722`，`current_set` 的 switch），DCP 模式 `icl_ma = input_power_mw[DCP]*1000/vbus_set_mv`（`wired.c:775-776`）；Ace6 原厂 DT 解码 `input_power_mw = (2500,2500,7500,10000,15000,18000,18000)`，DCP=10000mW，5V 下为 2000mA。若 PD→SVOOC/DCP 切换发生在 watcher 两拍之间，新模式的 `oplus_wired_current_set` 投出的 `SPEC_VOTER=2000` 会被钩子当成 PD/QC 抬到 3000（5V 10W→15W）；PD→PPS（charge_type=8）窗口同理存在（PPS 映射到 PD 模式，`wired.c:711-716`）。
  - 3 秒新鲜度是防 watcher 死亡的，watcher 活着时会持续刷新时间戳，对模式切换窗口不起作用。
- 影响：违反「只在 PD/QC 抬升」的显式契约；最坏是协议切换瞬间把非目标协议的 ICL 预算抬到 3A，是否真正过流取决于其他 voter/硬件，但属于不必要的风险。
- 修复建议：把轮询降到 200–250ms 并对模式切换做「切走立即写 0、新协议连续两次确认才开」；更彻底的是把逻辑放进 Rust（见 P0-2 方案 1），让更新与 `charge_type` 读取同源、同线程；并在真机上专门测 PD↔SVOOC/UFCS/PPS 与拔插切换，抓 `pdqc_cap_ma` 与 `WIRED_ICL/status`。

### P1-4 Lite 与引擎的互斥仍然只有文档，没有代码门禁

- 证据：
  - `src/lite/lib/env.sh:260-280` 把 `CVCHG_STATE=missing`、`KERNEL_ENGINE=missing` 硬编码，`ENGINE=dtbo`（只要 BL 解锁且非越狱）。
  - `src/lite/customize.sh:156-177` 只按 BL/越狱拒绝安装，不查 `/sys/module/cvchg` 或 `/data/adb/modules/cvchg`。
  - `src/lite/service.sh:49-53` 只按 `ENGINE != dtbo || DTBO_WRITE_ALLOWED != 1` 跳过；cvchg 存在时不会跳过。
  - 文档明确说禁止同装：`README.md:30`、`docs/cvchg-vs-chargekit.md:12,90,96`（「Lite 不检测 cvchg，会继续写 dtbo 并启动 unthrottle 抢 voter；禁止同装」）。
  - `tests/test-engine-pdqc.sh:84-103` 的状态模型把 `lite_install` 定义为 `bl=='unlocked' and not jb`，完全不看 `cv`，等于把「Lite 不检测 cvchg」固化进测试。
- 影响：全功能 ChargeKit 的互斥仍然成立（已验证）；但 Lite 用户如果同时装本仓库引擎，Lite 仍会写 dtbo（pdqc_27w/ufcs120_pps65）并运行 unthrottle 强制投票，和引擎的内核钩子/强制控制互相覆盖。本次把引擎纳入本仓库发布后，这条路径更容易发生。
- 修复建议：Lite `customize.sh` 与 `service.sh` 在检测到 `/sys/module/cvchg` 或 `/data/adb/modules/cvchg`（不含 disable/remove）时拒绝安装/跳过并提示；或者在 Lite 安装说明里把引擎检测做成显式警告。测试应断言 Lite 在 cvchg 存在时拒绝/不写 dtbo。

### P1-5 `build-engine.sh` 默认兜底路径与当前 `dist/` 会产出「fork 版本号 + 上游二进制」的坏包

- 证据：
  - `build-engine.sh:28-37`：没有 `ENGINE_RUST_BIN`/`ENGINE_KO_DIR` 时下载上游 `cvchg-universal-v2.6.0-beta.1.zip`，`unzip` 后直接用 `$MOD/.` 覆盖 metadata/scripts；`bin/cvchg` 和 `bin/ko` 仍是上游的（没有 `pdqc_cap_ma` 的 ko），但 `module.prop` 是 fork 的 `v2.6.0-beta.1-ace6.1`，`service.sh` 会去启动 watcher。
  - 当前本地 `dist/Ace6-ChargeKit-Engine-v2.6.0-beta.1-ace6.1.zip` 正是这种混合体：`module.prop` 声称 fork 版本，`service.sh` 是 474 字节上游版（没有 watcher 启动），zip 里没有 `bin/pdqc-watch.sh`（`unzip -l ... | grep -c pdqc` 为 0），`bin/cvchg`/`bin/ko` 时间戳为 2026-12-31；对应 `-source.zip` 里的 `engine/src/cvchg.c` 也没有 `pdqc_cap_ma`（本地 dist 是 14:06 构建，早于 01afb59/8c5a33f）。
  - CI 路径本身正确：`.github/workflows/engine-build.yml:271-287` 用 `ENGINE_RUST_BIN`/`ENGINE_KO_DIR` 走 fork 二进制并校验 `module.prop`/`bin/ko/6.6...`/`bin/cvchg`；`8c5a33f` 对 `ENGINE_ZIP` 的 `-source.zip` 过滤修复也是对的。
- 影响：任何人直接 `bash build-engine.sh` 或直接发布本地 `dist/` 都会得到一个「看起来是 fork、实际没有 pdqc 钩子」的包，正是 P0-1/P0-2 之外最难排查的静默失效。
- 修复建议：兜底路径要么直接拒绝（要求显式 `ALLOW_UPSTREAM_BINS=1`），要么在包内明确标记 `pdqc_27w` 不可用并把 service.sh 的 watcher 段去掉；发布前用 CI 重新构建并校验 zip 内 `bin/pdqc-watch.sh`、ko 含 `pdqc_cap_ma`（例如 `modinfo`/strings 检查）与源码一致；清掉/归档当前陈旧 `dist/`。

### P1-6（建议按安全策略处理）Ace6 默认开启，但功能当前无法在真机验证

- 证据：`service.sh:19-33` 对匹配 `PLQ110/OP6113L1/OP6113L1CN/ktm/ossi` 的机型默认 `_pdqc=1`（10716d9 把原来的宽泛 `*PLQ110*` 等改成按 token 精确匹配，修掉了误匹配问题）；`ACE6-FORK.md:19`、`README.md:29` 写默认只对 Ace6 开启；`release-notes/engine-v2.6.0-beta.1-ace6.1.md` 自己写「本 fork 未在真机验收 PD/QC 27W 的持续功率/温控/多协议切换」。
- 影响：默认开启 + 未验收 + 当前两条 P0 导致「以为开着其实没开」，用户也无从感知。模型门禁本身没问题，问题在发布策略。
- 建议：修好 P0/P1 并完成真机验证前，把 Ace6 默认也设为 off（或至少在 WebUI/日志里显示 `pdqc_cap_ma` 实际状态与看守存活），验证通过后再改默认 on。

## 5. P2（可靠性/参数/测试/许可与打包细节）

1. **watcher 信号处理不会退出**：`pdqc-watch.sh:12` `trap 'echo 0 > "$PARAM"...' INT TERM HUP` 只写 0，没有 `exit 0`；mksh 捕获 TERM/HUP 后会继续循环，进程泄漏、后续照样写 3000。且没有 `EXIT` trap。应改成 `trap 'echo 0 > "$PARAM" 2>/dev/null; exit 0' INT TERM HUP` 并补 `EXIT`。
2. **无单实例锁、无日志、无 disable 检查**：`service.sh:33` 每次执行都可能多起一个 watcher（模块管理器重跑 `service.sh`、用户手动执行等），多个 watcher 同写同值、退出时互相写 0；`pdqc-watch.sh` 没有任何日志，参数不存在/节点读不到时静默失败，无法排障。建议 `flock` 或 pidfile + 检查 `$MODDIR/disable|remove` + 写 `$LOG_DIR/pdqc.log`。
3. **`pdqc_27w` 覆盖文件升级不会保留**：`engine/产物/cvchg/customize.sh:28-37` 只保留 `cvchg.conf`、`devicepolicy.orig.xml` 和 `logs/`；用户为关掉 Ace6 27W 而写下的 `pdqc_27w=0` 在模块升级后会丢失，重新变回默认开启。应把它加入保留清单（或放进 `cvchg.conf`）。
4. **参数范围/解析**：`cvchg.c:158-175` 接受 1..799（永远不生效）且 `kstrtoint(val, 0, ...)` 会按 base 0 解析八进制/十六进制（`echo 03000` 得 1536）；`pdqc_cap_get` 只返回 `pdqc_cap_ma`，看守死后仍显示 3000，容易误判。建议拒绝 1..799、用 `kstrtoint(val, 10, ...)`，getter 可附带新鲜度或在文档注明。
5. **12V PD / 非 Ace6 强制开启**：`charge_type=6/7` 不区分 PD 9V 与 PD12V；Ace6 原厂 DT 没有 `pdqc-12v-support`（快照里搜不到该属性，`input_power_mw` 只有 7 项），所以 Ace6 上不触发；但 `pdqc_27w=1` 可以在任意机型强制开，若其他机型 `oplus,pdqc12v-support` 为真，`WIRED_ICL` 3000mA×12V=36W，而不是文档声称的 27W。建议内核/看守侧加 vbus/12V 门控，或把强制开启限制在已验证机型/电压 9V。
6. **3 秒新鲜度与休眠**：看守依赖用户态每 1s 刷新。如果目标内核在 suspend-to-idle 时 `jiffies` 仍前进而用户态被冻结，息屏充电超过 3s 后钩子会自动失效（回落到原厂 18W），这是一个需要真机确认的行为；若 jiffies 冻结则无此问题。建议在真机息屏充电 5 分钟后读 `pdqc_cap_ma` 与 `WIRED_ICL/status` 验证。
7. **27W 是「SPEC 票上限」，不等于实测 27W**：`WIRED_ICL` 是 Min，HIDL/STRATEGY/USER/MAX/PD_PDO_ICL/COOL_DOWN 等票低于 3000 时有效电流仍被压低（`wired.c:849,1534-1543,1608,1845,2046`）；建议文档写清「把 SPEC_VOTER 从 2000 抬到 3000」，并附真机 `cat /proc/oplus-votable/WIRED_ICL/status` 的前后对比。同理，注释里把 `BTB_TEMP_OVER_VOTER` 列为 WIRED_ICL 上的既有安全票，在给到的 `oplus_chg_wired.c` 中没有该名字（`BATT_TEMP_VOTER` 在 `output_suspend`，`wired.c:2056`），措辞应改成「不删除任何既有 voter；具体安全票由厂商栈决定」。
8. **测试强度不足**：`tests/test-engine-pdqc.sh` 主要是 `grep` 源码字符串 + 用 Python 重写条件做状态模型（`:43-82`），没有执行 `pdqc-watch.sh`/`service.sh` 的行为，因此漏掉 P0-1（启动时序）、P0-2（节点格式）、trap、锁、disable、`charge_type` 来源；`:32` 的 `grep -q 'charge_type=6|7|11|12' "$WATCH" || true` 是无效断言；`:84-103` 把 Lite 不检测 cvchg 固化进模型。建议至少加：watcher 在参数暂缺后出现的存活测试、真实字符串 `Fast`/`N/A` 输入测试、信号退出测试、双实例测试、disable 测试；C 侧若要测条件，可把条件抽成可在 host 编译的小函数或至少做 `cpp` 预处理后的源检查。
9. **GPL 打包与对应源码**：
   - 二进制引擎 zip 没有附带 GPL 许可文本：`build-engine.sh:38-49` 只把 `ACE6-FORK.md` 复制成 `README-ACE6.md`；对比 ChargeKit 的 `build.sh:20-22` 会放入 `NOTICE.md` 与 `licenses/GPL-2.0.txt`。GPLv2 要求在分发目标代码时附带许可副本与源码获取方式，建议把根 `LICENSE`、`NOTICE.md`（及 `GPL-2.0.txt`）放进 stage，并在 `README-ACE6.md` 写源码 ZIP 与仓库地址。
   - 引擎源码 zip（`build-engine.sh:54-62`）只收 `engine/` + 根 `LICENSE/NOTICE/licenses`，**没有收根 `build-engine.sh`、`.github/workflows/engine-build.yml`、`tests/test-engine-pdqc.sh`**。KMI 矩阵的 kernel 仓库/branch、`cfi_norm`、`tm_size`、`init_off/exit_off`、`override_symvers` 等「控制编译」的信息只在 workflow 里；GPLv2 §3(a) 的 complete corresponding source 建议把这两个构建脚本一起收进去（实际工作流：`.github/workflows/engine-build.yml:271-287`）。
   - `README.md`/`NOTICE.md` 写「`engine/` 的 `src/`、`abi/`、`产物/cvchg/` 等保留上游原样，仅改 `module.prop` 等整合层」，实际修改了 `src/cvchg.c`、`src/rust/sys.rs`、Rust 测试、`产物/cvchg/service.sh` 并新增了 `bin/pdqc-watch.sh`。GPLv2 §2(a) 要求修改文件有显著变更声明；`ACE6-FORK.md` 有清单，但最好在各修改文件头补「Modified by … 2027-01-02」并修正 README/NOTICE 表述。
   - 根仓库宣称「整体按 GPL-2.0-only 发布」的同时保留了无 LICENSE 的 battery-kit/`obk` 二进制与 charge-unthrottle 脚本；`NOTICE.md` 已声明不为其重新授权，但这两者本身仍处于「未获明示许可」状态，属既有法律风险，建议不要让「整体 GPL」的措辞造成误解（对外文件里保留 NOTICE 的例外条）。
   - `engine/产物/cvchg/README.md` 仍写「当前版本：v2.4.3（versionCode=153）」（HEAD 版第 3 行；工作区已加 2 行头部后在第 5 行），与 fork 的 `v2.6.0-beta.1-ace6.1` 不一致（上游遗留；工作区已有未提交的头部说明，但版本行仍错）。
10. **`engine-build.yml` 细节**：`workflow_dispatch` 手动触发，无 tag/push 自动构建；`permissions: contents: write` 对只上传 artifact 的流程没有必要（最小权限建议 `read`）；发布前必须手动 dispatch 并校验包内 `pdqc_cap_ma` 与 ko_abi=11，否则容易发布 P1-5 那类陈旧包。

## 6. 已核对的正向点（不是全是问题）

1. **钩子算术与 voter 语义**：`cvchg.c:341-362` 仅在 `pdqc_cap>0 && 年龄<3s && en && SPEC_VOTER && WIRED_ICL` 时，把 `regs->regs[3]` 从 `cur`（要求 `800 <= cur < cap`）改为 `cap`；不改 `regs[0..2]`，不降值，不碰其他 client/votable。`WIRED_ICL` 是 `create_votable("WIRED_ICL", VOTE_MIN, ...)`（`wired.c:2970-2971`），所以其他 voter 天然保留；`BOOST/BUCK` 的 500mA 票（`wired.c:1057,1123,1395,1460`）与卸载 500mA 票（`wired.c:1956`）都会被 `<800` 跳过；PD 正常票 `SPEC_VOTER=2000`（`wired.c:775-820`，Ace6 DT `pd-iclmax=2000` + `input_power=18000`）会被抬到 3000。
2. **Ace6 原厂 DT 解码核对**（`/root/ck-backup-20270101-211658/obk/stock/12211e5f654dc176.snap:447-476`）：
   - `pd-iclmax-ma`/`qc-iclmax-ma` base64 `AAAH0A==` → `2000`；
   - `input-power-mw` `AAAJxAAACcQAAB1MAAAnEAAAOpgAAEZQAABGUA==` → `(2500, 2500, 7500, 10000, 15000, 18000, 18000)`（7 项，PD/QC=18000mW，VOOC=15000mW）；
   - 快照内无 `oplus,pdqc12v-support` → Ace6 不走 PD12V 模式。
   - 因此 `3000mA @ 9V = 27W` 与 ChargeKit dtbo 规则（`src/module/profiles/PLQ110.rule:9-13`）的 `pd/qc-iclmax=3000 + input-power 27000` 等价，`ACE6-FORK.md:20` 的目标值核对属实。ChargeKit 规则的 7 项 `input-power-mw` 与 DT 实际长度一致，不存在截断问题。
3. **参数/超时实现细节**：`pdqc_cap_set` 用 `kstrtoint` + 边界 0..5000，`WRITE_ONCE(pdqc_cap_ma)` 后写时间戳；`pdqc_cap_get` 用 `int_str`（缓冲区 PAGE_SIZE，安全）；`#include <linux/jiffies.h>`、无睡眠读取；kprobe 里 `jiffies - updated` 无锁读取是可接受的 fail-safe 设计；3 秒过期方向正确（看守死后回落到原厂 2000mA）。
4. **ABI/版本/渠道**：10716d9 后 `CVCHG_KO_ABI=11` 与 `EXPECTED_KO_ABI=11` 一致并有测试断言；`id=cvchg` 保留、`updateJson` 移除、`versionCode=1581` 高于上游 158、Rust `MODULE_VERSION` 同步；CI 新增 test 步骤且 `sh tests/test-engine-pdqc.sh` 可跑通（EXIT=0）；`engine-build.yml` 的 `ENGINE_ZIP` 过滤修复有效。
5. **模型门禁**：10716d9 把 `*PLQ110*` 等宽泛匹配改为 `" $_model "` token 匹配（`service.sh:23-25`），修掉了 `*ktm*`/`*ossi*` 误匹配非 Ace6 机型的问题；默认匹配不到时 `_pdqc=0`（fail-safe off）。
6. **ChargeKit 全功能互斥**：`cvchg_detect`/`engine_select`/`service.sh`/`unthrottle` 仍能识别 fork 的 `id=cvchg`/`bin/cvchg`/`bin/ko`/`/sys/module/cvchg` 并让位；卸载/禁用标记仍按 missing 处理，没有把已禁用引擎当可用引擎而永久让位的问题。
7. **GPL 归属**：`engine/LICENSE` 与根 `LICENSE` 均为 GPL-2.0；`NOTICE.md`、`engine/ACE6-FORK.md`、`docs/cvchg-vs-chargekit.md` 注明了上游 aapplle/op13-cvchg `v2.6.0-beta.1`（commit `4af2796`）与 GPL-2.0-only；源文件保留了 SPDX/版权头；`engine/` 收录了完整 Rust/C 源码、abi symvers、构建脚本 `src/build.sh` 与 `tools/gen_symvers.py`，不存在只发二进制不发源码的问题（只是源码 zip 少收根打包/workflow，见 P2-9）。

## 7. 合入条件与验证清单

**必须修完才能合入/发布：**
1. P0-1：watcher 启动时序（或并入 Rust 守护进程）。
2. P0-2：`charge_type` 来源改为 OPLUS 枚举（battery_log 或经验证的 OPLUS 节点），不要用通用 `battery/sysfs charge_type`。
3. P1-1：带上 10716d9 的 ko_abi=11 修复并确认旧 ko 热替换。
4. P1-2：`pdqc_cap_ma` 纳入守护进程生命周期/清理与 FAILSAFE/禁用/卸载；watcher 受托管或被删除。
5. P1-3：处理模式切换窗口（降轮询/去抖，或并入 Rust 用同一 `charge_type` 源）。
6. P1-4：Lite 检测 cvchg 并拒绝/跳过。
7. P1-5：`build-engine.sh` 默认兜底不得产出「fork 版本号+上游 ko」；重建并校验 `dist/`。
8. P1-6：真机验证通过前建议默认关闭（或至少给出清晰指示与可见状态）。

**P2 建议在本轮或紧随其后修**：trap 退出、单实例锁/日志/disable、`pdqc_27w` 保留、参数范围/解析、12V 与非 Ace6 强制开启门控、休眠/jiffies 验证、文档措辞（SPEC 票 vs 实测 27W、BTB_TEMP_OVER、版本行）、GPL 二进制包许可文本与源码 zip 补根构建脚本、修改文件变更声明、workflow 权限。

**补充测试建议：**
- Host：把 watcher 的 `PARAM`/`MODDIR`/charge_type 路径做成可覆盖（环境变量），启动时参数不存在→稍后创建，断言 watcher 存活并写入 3000；输入 `Fast`/`N/A` 断言写 0；输入 6/7/11/12 断言写 3000；TERM 后进程退出且写入 0；重复启动只保留一个实例；`disable` 文件存在时退出；Lite 检测到 cvchg 时拒绝。
- C 侧：在 host 上把条件抽成可编译函数做真值表测试，或至少对预处理后的 `vote_pre` 做符号级断言（当前纯文本 grep 无法防止实现漂移）。

**真机验证清单（Ace6/PLQ110，必须做，不能用 Host 结果代替）：**
1. 冷启动后 `uname -r` 对应 KMI 的 ko 加载，`cat /sys/module/cvchg/parameters/ko_abi` = 11，`cat /sys/module/cvchg/parameters/pdqc_cap_ma` 在 PD/QC 9V 充电时为 3000、其他协议为 0；同时确认 watcher 进程存活。
2. PD 9V 充电时对比 `cat /proc/oplus-votable/WIRED_ICL/status` 中 `SPEC_VOTER` 原值与抬升后的值，以及实际 `usb/input_current_limit`、IBAT/VBUS 功率、温升；确认 27W 是否真正落地（受 HIDL/STRATEGY 等其他 voter 限制时记录）。
3. PD ↔ SVOOC/UFCS/PPS/QC/拔插切换各 10 次，抓 `pdqc_cap_ma` 与 `WIRED_ICL/status`，确认没有在非 PD/QC 模式出现 3000 抬升。
4. 息屏充电 ≥5 分钟，确认 27W 不因 3s 新鲜度过期掉回；若掉回，验证 suspend 时 jiffies 行为并调整方案（如由内核态/常驻服务刷新或放宽过期）。
5. `disable` 模块、停止/重启服务、`rmmod`、卸载、软重启（旧 ko abi=10 驻留）各一次，确认钩子被清/被替换、无残留抬升。
6. 与 ChargeKit 全功能同装验证让位；与 Lite 同装验证拒绝/跳过；切换前还原 dtbo 的提示路径验证。
7. 高温/低温、COOL_DOWN/限流、充电器 18W 档（非 27W 协议）下确认安全 voter 生效且无过流。

## 8. 证据索引（可复现）

- 关键代码：`engine/src/cvchg.c:151-186`（参数）、`:258-274`（白名单/目标）、`:341-362`（钩子）；`engine/产物/cvchg/service.sh:16-35`；`engine/产物/cvchg/bin/pdqc-watch.sh:1-22`；`engine/src/rust/service.rs:946-954,976-1002,1058-1105,1359-1390`；`engine/src/rust/sys.rs:989-1044,1386-1410,1702`。
- 真实驱动：`/root/oplus-src/oplus_chg_wired.c:668-867`（current_set/ICL 计算/SPEC/BOOST/BUCK）、`:1351-1516`（PD/QD config BOOST/BUCK）、`:1854-1976`（拔插/500mA）、`:2740-2825`（ICL callback）、`:2970-2971`（WIRED_ICL VOTE_MIN）；`/root/oplus-src/oplus_chg.h:259-274`（OPLUS USB type 枚举）。
- Ace6 原厂 DT 解码：`python3` 解 `base64`：`AAAH0A==`→2000，`AAAJxAAACcQAAB1MAAAnEAAAOpgAAEZQAABGUA==`→(2500,2500,7500,10000,15000,18000,18000)；快照文件 `/root/ck-backup-20270101-211658/obk/stock/12211e5f654dc176.snap:447-476`；无 `pdqc12v`。
- 真机 `/sys/class/power_supply/battery/charge_type` 为字符串的证据：一加 Ace 6 的公开诊断 dump，`https://github.com/Eikeitsu/QSC-Battery/issues/18`（多段显示 `charge_type = Fast`、`N/A`；同页 `dumpsys battery` 显示 PD 9V 充电 `Charger voltage: 9049`、`Max charging current: 2000000`）；Linux power_supply ABI 的 `charge_type` 字符串定义见 `https://docs.kernel.org/7.3/admin-guide/abi-testing.html`（`sysfs-class-power` 节）。
- 测试运行：审查时 `sh tests/test-engine-pdqc.sh` EXIT=0；`bash tests/check.sh` EXIT=0。两者均无法发现 P0-1/P0-2。
- 当前本地 dist 包检查：`unzip -l dist/Ace6-ChargeKit-Engine-v2.6.0-beta.1-ace6.1.zip` 无 `pdqc-watch`、`service.sh` 为上游 474 字节版；`unzip -p ...-source.zip .../engine/src/cvchg.c | grep pdqc_cap_ma` 无结果；二进制/ko 时间戳 2026-12-31。
- 仓库快照：审查时 `git rev-parse HEAD` = `10716d93c1f45eed968999a29afbe9bf8bbee0e0`；`git status --short` 有未提交的 `build-engine.sh`（sha256 路径修复）、`engine/产物/cvchg/README.md` 头部、`release-notes/engine-v2.6.0-beta.1-ace6.1.md`。本报告未修改 `/root/ck2` 任何文件。
