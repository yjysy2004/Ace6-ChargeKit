# 上游合并状态（2027-01-02）

## 1. SkyBlue997/oplus-battery-kit

- 本地克隆：`/root/upstream-bk`（HEAD `5caa46b v1.0.3 补全各机型的深放降容规则`）；我们当前基线为 `v1.0.2`。
- v1.0.3 相对 v1.0.2 的改动：
  - `module/profiles/common.rule`：`ddrc` 段新增 `witness deep_spec,count_step == <0 0 0>`、`each ddrc_strategy*/...`（双电量计）、`each oplus_spec,term_volt = <$uv $uv-1 $uv-2>`；`witness` 支持带参数。
  - `src/profile.c/.h`：解析 `witness 属性 == 值`、`$变量+N/-N` 表达式、witness 判定改动。
  - 其他机型规则（PJZ110/PKR110/RMX5010/RMX5200）与 README/测试说明；**PLQ110.rule 没有改动**。
  - `module/module.prop` / `restore/module.prop` 版本号。
- **未合并原因（阻塞）**：我们的模块内置 `bin/obk` 是 `v1.0.2` 预编译二进制，不识别 `witness prop ==` 与 `$uv-1` 语法；直接把 v1.0.3 的 `common.rule` 并入会导致规则解析失败/拒绝加载。且我们有意把 `rm_lcf`/`ddrc` 默认关闭（上游 v1.0.3 `ddrc` 默认 `on`，且 PKR110/PKU110/RMX5010 会把截止电压降到 2.8V，低于官方下限），不能整段照搬。
- **后续合并步骤**：在 GitHub Actions 用上游 v1.0.3 的 `src/` 构建新的 `obk`（host + arm64），跑上游测试；先只把 `ddrc` 的 `each` 两行 + `witness` 语义带进我们的 common.rule，保持 `ddrc` 默认 off 和我们的自定义字段/安全校验；对 PLQ110 做 dtbo 应用/还原逐字节验证后再发布。当前发布（v1.4.5）仍使用经验证的 v1.0.2 `obk` 与现有规则。
- 许可证：上游仍无 LICENSE 文件；保持现有署名与“若作者异议会调整/下架”说明。

## 2. benbaobaoshigemi/oplus-charge-unthrottle

- 本地克隆：`/root/upstream-ut`（HEAD `6b7d9dd OPlus 充电解限（fkhorae 增强版）v2.1`）。
- 上游 HEAD 仍是我们基于的 v2.1，**没有新提交需要合并**；我们的 unthrottle 改动（所有权、温度保护、锁、门禁等）已在 `src/module/unthrottle/` 保留。
- 许可证：上游仍无 LICENSE 文件；保持署名。

## 3. 已合并/已保留的本地改动

- `engine/`：aapplle/op13-cvchg v2.6.0-beta.1（GPL-2.0-only）完整收编 + 我们的 PD/QC 27W 内核钩子；纯引擎保留给越狱/临时 root。
- ChargeKit：v1.4.5-ace6.50（全功能 + Lite）与纯引擎同批发布；Lite 检测 cvchg/引擎并拒绝同装。
- 审核与形式化：`docs/audit-and-formal-verification-20270102.md`、`docs/reviews/`、`docs/formal-model/`。

## 4. 下一步

1. 构建/验证 `obk v1.0.3`，按 §1 的安全子集合并 `ddrc` 改进（含 PLQ110 逐项验证/还原验证）。
2. dtbo 优先 + 内核互补共存的统合实现与审核（见审核文档 §4）。
3. 真机验收：PD/QC 27W、引擎/分区共存、越狱纯引擎路径。
