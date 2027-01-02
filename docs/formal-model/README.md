# ChargeKit PD/QC 27W 形式化/穷举验证模型

验证对象：`/root/ck2` 提交 **`ff0c00a`**（在 `8c5a33f`/`10716d9` 之上完成 PD/QC 审计修复：
watcher 改读 OPLUS `battery_log`、等待 ko 参数 + 控制器 lock、debounce、PID 单实例、trap exit、
setter 十进制 + 只收 0/800..5000、Lite 检测 cvchg、`clear_kernel_hooks_opts` 清理、移除上游二进制兜底）。
仓库只读：脚本用 `git archive ff0c00a` 把快照解到私有临时目录后执行，不改工作区。

完整报告：`/root/formal-invariants-pdqc.md`

> 说明：`verify_all.py` 默认固定快照 `ff0c00a`。运行本次验证时仓库 HEAD 已前进到 `5859567`
> （仅修 `service.sh` 的 `/proc/device-tree/model` fallback）；`results/verify-all.txt` 会记录
> `repo HEAD now: 5859567`，但快照仍是 `ff0c00a`。模型如需验证新提交可设 `CK2_COMMIT=...`。

## 工具

- Python 3.13（仅标准库）
- `dash`（全量）与 Android `/system/bin/sh`（mksh R59，关键用例）
- 未使用 TLA+/Alloy；未联网、未安装任何依赖

## 一键运行

```sh
cd /root/formal-model
python3 verify_all.py
```

或单独运行：

```sh
python3 model_pdqc_hook.py       # 25 checks: 钩子 + setter（base 10 / 0或800..5000）+ 并发/回绕
python3 model_watcher.py         # 19 checks: 新 watcher（battery_log / 等待 / debounce / PID / trap）+ service 启动
python3 model_engine_gate.py     # 16 checks: 全功能/Lite/引擎门禁（Lite 已检测 cvchg）+ build-engine/布局
```

默认快照：`CK2_DIR=/root/ck2`、`CK2_COMMIT=ff0c00a`；可覆盖。
最近一次完整输出：`results/verify-all.txt`（**60 checks，41.2 秒，0 个硬不变量失败**）。

## 文件

| 文件 | 内容 |
|---|---|
| `snapshot.py` | 只读快照（`git archive` 到临时目录） |
| `model_pdqc_hook.py` | `engine/src/cvchg.c` 的 PD/QC 钩子穷举模型 + 源码契约 |
| `model_watcher.py` | 新 `pdqc-watch.sh` 的纯模型/真实 shell 测试 + `service.sh` 启动测试 |
| `model_engine_gate.py` | 全功能/Lite 门禁、`env.sh`/`customize.sh`/`service.sh`/`unthrottle` 实测 + 静态契约 |
| `verify_all.py` | 汇总运行、计数 counterexample |
| `results/verify-all.txt` | 最近一次完整输出 |

## 真实脚本测试的隔离替换（不改变控制流）

- `pdqc-watch.sh`：使用脚本自带的 `PDQC_PARAM`/`PDQC_BATT_DIR`/`PDQC_SLEEP` 覆盖；harness 另把**等待循环**的
  `sleep 1` 换成 `sleep 0.01` 仅加速 120 次超时测试（主循环用 `PDQC_SLEEP`）。
- 引擎 `service.sh`：`export PATH="/system/bin:..."` 换成假 bin 优先（宿主真实 `/system/bin/getprop` 读空属性）；
  `/proc/device-tree/model` 换成临时文件。
- `customize.sh`：`/data/obk`、`/data/adb/modules/ace6_charge_kit`、dtbo 分区、`/sdcard/dtbo_stock.img`
  换临时路径；`ui_print`/`abort`/`set_perm*` 为桩；`bin/obk` 为记录桩。
- 引擎状态通过 `ACE6_CMDLINE_FILE`/`ACE6_GETPROP`/`ACE6_CVCHG_*` 注入。

## 已验证 vs 未覆盖

已验证：钩子 691,488 状态；setter 域 `{0}∪[800,5000]`；jiffies 回绕；新 watcher 的 battery_log 解析、
等待 `PARAM`+`CTLLOCK`、2 次 debounce、离开立即 0、循环退出、trap exit、PID 单实例（含 PID 复用反例）、
TARGET 矩阵（dash/mksh）；service 12 模型类×18 marker；全功能/Lite 门禁（env 84 + service/unthrottle/
customize 各 36 状态）；Lite 拒绝 cvchg；`build-engine` 移除上游兜底；引擎保留 marker。

未覆盖（详见报告 §6-§7）：真机内核/kprobe ABI、驱动 Min 聚合与安全票、`charge_type` 枚举、真实
`battery_log` 格式/更新时序、SELinux/权限/其他 root 写者、`obk` 内部写盘、WebUI JS 穷举、unthrottle 5s
运行期时序、平台模块管理器、构建实际执行、Rust 清理运行期。

当前已确认的反例/边界：PID 复用使新看守空转；DT model fallback 死分支（`ff0c00a`；`5859567` 已修）；
并发双读一次旧 cap；`marker` 非法值保持默认；等待锁超时无重启；钩子不 re-clamp。
