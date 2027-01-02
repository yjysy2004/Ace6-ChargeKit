# 上游合并状态（2027-01-02 更新）

## 1. SkyBlue997/oplus-battery-kit

- 本地克隆：`/root/upstream-bk`（HEAD `5caa46b v1.0.3 补全各机型的深放降容规则`）；本仓库基线已从 v1.0.2 升到 v1.0.3。
- **已合并**：
  - `src/module/bin/obk`：用上游 **v1.0.3 源码**（`src/*.c`）经 `.github/workflows/obk-musl.yml`（zig 0.13.0）构建为 `aarch64-linux-musl` 静态二进制（152KB；SHA-256 `450378ce…`）。`obk 1.0.3` 能解析 `witness 属性 == 值` 与 `$uv-1/$uv+10`。
  - `src/module/profiles/common.rule`：并入 v1.0.3 的 `ddrc` 增强（`witness deep_spec,count_step == <0 0 0>`、双电量计 `ddrc_strategy*/...`、`each oplus_spec,term_volt = <$uv $uv-1 $uv-2>`），同时**保持我们的保守自定义**：`rm_lcf`/`ddrc`/`lock_votes` 默认关闭，去掉上游 `hm_gki` 段，`PLQ110.rule` 参数不变。
  - `tests/profiles.sha256` 已更新；Host 全套测试、`obk prof list` 规则解析通过。
- **未合并/保留**：
  - 上游其他机型规则（PJZ110/PKR110/RMX5010/RMX5200）的深放改动不纳入我们单机型运行期；仅作参考。
  - 上游 `ddrc` 默认 `on` 与部分机型 2.8V 低于官方的风险不照搬；PLQ110 上仍默认关，需用户主动开启。
  - Actions 已用 zig 重建 musl 版并替换 glibc-static 版；Host 测试与规则解析通过，PLQ110 真机 dtbo 应用/还原仍待验收。
- 许可证：上游仍无 LICENSE；保持署名与“若作者异议会调整/下架”。

## 2. benbaobaoshigemi/oplus-charge-unthrottle

- `/root/upstream-ut` HEAD `6b7d9dd` = v2.1，与我们的基线一致，无新提交需要合并；我们的 unthrottle 改动（所有权、温度保护、锁、门禁等）保留。
- 许可证：仍无 LICENSE；保持署名。

## 3. 已合并/已保留的本地改动

- `engine/`：aapplle/op13-cvchg v2.6.0-beta.1（GPL-2.0-only）完整收编 + PD/QC 27W 内核钩子；纯引擎保留给越狱/临时 root，5 KMI。
- ChargeKit：全功能 + Lite + 纯引擎同页发布；Lite 检测 cvchg/引擎并拒绝同装。
- 审核/形式化：`docs/audit-and-formal-verification-20270102.md`、`docs/reviews/`、`docs/formal-model/`。

## 4. 下一步

1. 在 Actions 用 zig 重建 musl 版 `obk v1.0.3` 并回归（替换当前 glibc-static 840KB 版）；PLQ110 真机 dtbo 应用/还原逐字节验证。
2. dtbo 优先 + 内核互补共存的统合实现与审核（见审核文档 §4）。
3. 真机验收：PD/QC 27W、引擎/分区共存、越狱纯引擎路径。

## 5. ddrc 合并的已知风险（P1-3，保持默认关闭）

- `common.rule` 的 `ddrc` 段沿用上游 v1.0.3 语义：`witness deep_spec,count_step == <0 0 0>`、`each ddrc_strategy*/...`、`each oplus_spec,term_volt = <$uv $uv-1 $uv-2>`；`verify` 仍只检查 `deep_spec,count_step` 与 `deep_spec,term_coeff`，不覆盖 `term_volt` / `ddrc_strategy_1`。
- 风险：① 若 PLQ110 原厂 `count_step` 恰为 `<0 0 0>`，`witness` 可能误判已改动；② 旧版 ddrc 用户升级后只差新字段时，`prof list` 可能显示已解除但 `term_volt` 未写；③ `term_volt` 节点是否存在/取值是否安全未真机验证。`verify` 无法简单加 `node &oplus_spec` 强制校验（无该节点的机型会 apply 失败），故未改规则。
- 缓解：`ddrc` 默认关闭（`common.rule` `default off`，`.ace6_defaults_v1` 迁移同样设 0）；文档与 WebUI 均提示未真机验收；决定开启前先读取原厂节点并备份。真机验收（PLQ110）仍待做，且按要求 Ace 6 不参与当前评估。
