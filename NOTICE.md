# NOTICE / 改版来源说明

**本仓库是改版（二次适配），不是原创项目。** 它是
SkyBlue997/oplus-battery-kit v1.0.2 与 benbaobaoshigemi/oplus-charge-unthrottle v2.1
（基于「石板上回荡的」fkhorae v1.0）的 PLQ110 改版；核心 dtbo 规则、安装/AVB/备份、
WebUI、`obk` 二进制和运行时 voter 剥离逻辑归上游作者所有。本仓库作者只做了合并、
PLQ110 适配、额外开关和问题修复，未获得上游作者背书。

This repository is an unofficial, personal adaptation for OnePlus Ace 6 (PLQ110).
It is not endorsed by or affiliated with OnePlus, OPPO, or the upstream authors.

It is derived from and/or includes work from:

1. **SkyBlue997/oplus-battery-kit** v1.0.2
   https://github.com/SkyBlue997/oplus-battery-kit
   - dtbo rule engine, installer/AVB handling, stock snapshots and rescue backup,
     WebUI, and the prebuilt `obk` tool (`src/module/bin/obk`).

2. **benbaobaoshigemi/oplus-charge-unthrottle** v2.1 (fkhorae enhanced)
   https://github.com/benbaobaoshigemi/oplus-charge-unthrottle
   - runtime `/proc/oplus-votable` policy-vote stripping
     (`src/module/unthrottle/`).
   - This project itself is based on **fkhorae v1.0 by「石板上回荡的」**.

3. Kernel/device-tree references from
   **OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8750**,
   branch `oneplus/sm8750_b_16.0.0_ace_6`.

At the time of writing, neither upstream project had a LICENSE file in its
repository. All rights to upstream code and binaries remain with their respective
authors. This repository only contains personal PLQ110 adaptations and does not
claim ownership of upstream work. If an upstream author objects to this
adaptation or redistribution, take it down on request.

The `obk` binary in `src/module/bin/obk` is the prebuilt aarch64 static binary
from oplus-battery-kit v1.0.2; it is not rebuilt by this repository.
