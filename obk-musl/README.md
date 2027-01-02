# obk v1.0.3 musl static build

`.github/workflows/obk-musl.yml` 在 GitHub Actions 用 zig 0.13.0 把 SkyBlue997/oplus-battery-kit `v1.0.3`（`5caa46b`）的 `src/*.c` 编成 `aarch64-linux-musl` 静态 `obk`，替换本仓库 `src/module/bin/obk` 的 glibc-static 临时构建（约 840KB → 约 150KB）。

上游 battery-kit 无 LICENSE 文件；本仓库仅按其源码重建原项目二进制并保留署名。
