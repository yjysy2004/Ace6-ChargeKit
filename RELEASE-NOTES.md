# Ace6 充电模块 v1.1.12-ace6.23（机型与越狱模式拦截）

- **非 PLQ110 拒绝刷入**：安装时通过 `devices.map` 校验机型；只有 `PLQ110/OP6113L1/OP6113L1CN/ktm/ossi` 映射到 PLQ110 才继续，其他机型在备份/写 dtbo 前中止。
- **KSU 越狱模式拒绝刷入**：检测 `KSU_LATE_LOAD=1`（KernelSU-Next LKM late-load / 临时 root）或 `KSU_RUNTIME_MODE=late-load`；安装时直接中止，`service.sh` 开机也会跳过并记录日志。
- 机型/越狱识别抽成 `lib/env.sh` 的 `rule_for_model` / `jailbreak_mode`，补了单元测试；`service.sh` 额外拦截非 PLQ110 规则。
- 保留 v1.1.11 的单机型清理，以及 v1.1.10 及以前的显示/协议/握手修复。
- 仓库发布模拟通过（run `52546167960`）后转正式。
