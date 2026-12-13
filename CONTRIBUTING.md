# Skyward 仓库约束

本文件写给在 `skyward` 仓库里工作的人（人或 agent）。规则来自代码、CI 与文档中
**已经成立**的事实，不是愿望清单；违反其中任何一条都会破坏构建、CI 或已发布
镜像的可信度。

## 1. 构建与工具链

- 工具链由 `rust-toolchain.toml` 锁定：**Rust 1.100.0**，组件 `clippy`，
  目标 `aarch64-linux-android`。不要升级、降级或绕过它；CI 用同一版本。
- 手机目标构建需要 **Android NDK r29 + cargo-ndk**：
  `cargo ndk -t arm64-v8a --platform 30 ...`。打包工具（`skyward-pack`）跑在
  电脑上（`cargo build --release -p skyward-pack`）。
- 第二系统启动程序必须在无动态库环境下运行，构建为静态程序：
  `RUSTFLAGS="-C target-feature=+crt-static" cargo ndk ... -p skyward-system-init --target-dir target/system-init`。
  `--target-dir` 与普通构建分开，避免相互覆盖。
- 桌面端（Windows 等）**只能**检查/构建不依赖 Unix 的 crate（如
  `skyward-pack`、`skyward-config`、`skyward-preview`）。依赖 `libc`/`rustix`
  Unix API 的 crate（`skyward-block`、`skyward-lp`、`rsproperties` 等）在
  Windows 上无法编译——这是既成事实，不要试图"修好"它们，也不要在 Windows 上
  跑 `cargo check --workspace`。CI 的桌面 lane 在 ubuntu 上运行。
- 手机目标构建在本机 Windows 上目前**不可用**：NDK/cargo-ndk 未安装，且部分
  C 依赖（如 liblzma-sys 的 x86 asm）在交叉编译时失败。需要手机目标验证时，
  走 GitHub Actions（`workflow_dispatch` 指定 device）或 Linux 环境。
- 发布流程：push 到任意分支触发 lint+test+全机型构建；`vX.Y.Z` tag 触发发布。
  tag 名必须与 `Cargo.toml` 的 workspace 版本一致，否则 CI 直接失败。

## 2. 工作区与 crate

- 23 个 crate 组成一个 workspace（`Cargo.toml` 的 members）。新增 crate 必须
  加入 members；workspace 级 lint `unused_dependencies = "deny"` **强制生效**：
  加了依赖却没人用，构建直接失败。删除无人使用的依赖同样是被强制的。
- release profile：`opt-level="z"`、LTO 关闭（跨 crate 的 LTO 在二进制层做）、
  `codegen-units=1`、`panic="abort"`、`strip=true`；`skyward-ui` 单独
  `opt-level=3`（它逐帧画每个像素）。不要改动这套 profile 的意图。
- 主 crate `crates/skyward` 的模块几乎全部 `#[cfg(target_os = "android")]`。
  桌面编译时这些模块不存在——在它们里面写的代码不会被桌面检查覆盖，务必用
  Android 目标做检查。
- 依赖分层严格单向：L0（bootimg/config/sys/binder）→ L1（block/lp/vab/modules）
  → L2（手机端功能 crate）→ L3（pack/preview 等电脑端工具）。crate 只能依赖
  更低层，禁止反向与循环依赖；`skyward` 主 crate 是唯一的功能编排者，其余
  crate 各自单一职责。新增 crate 先确定它属于哪一层。
- `#[cfg(target_os = "android")]` 的模块不只在主 crate：**所有**手机端 crate
  的这类模块在桌面检查中都不存在。改到任何 crate 的手机代码时，必须用 Android
  目标检查，不能只靠桌面 `cargo check`/`clippy` 声称验证过。

## 3. 设备配置（devices/<codename>.toml）

- 机型事实**只**写在 `devices/<codename>.toml`，不写死在 crate 代码里——
  机型差异一律进配置，`skyward keys`/`skyward-info` 从分区运行时读取事实，
  而不是在代码里分支。结构由 `skyward_config::DeviceConfig` 定义，解析后
  有大量校验（见 `DeviceConfig::parse`）：路径必须绝对且不含 `..`、partition
  名不得带 `by-name/` 前缀、stock 包必须是 HTTPS 且文件名含版本、recovery
  必须是 64 位小写十六进制 SHA-256、haptics 强度必须 0<lightest<strongest≤1、
  wlan probe 必须是 `http://`（非 HTTPS）等。写新配置前先读这些校验。
- 机型分两类：README 表格中**已真机测试**，和标记 🚧 **施工中**（配置按原厂
  固件构建、未经真机验证）。新机型从 🚧 开始，只有真机验证通过后才移入正式表。
- 每个机型的 `[stock]`（version/package/recovery SHA-256）是打包链的地基：
  `skyward-pack stock` 从小米服务器只读取出 recovery 分区并核对 SHA-256；
  recovery 镜像构建在其上。**没有 `[stock]` 的机型无法打包。**
- 打包链固定顺序：`skyward-pack stock`（提取+校验）→ `skyward-pack recovery`
  （ramdisk 替换 recovery 二进制、5 个命令软链、嵌入 device.toml/字体、
  改写 prop.default、追加 AVB footer）。跳过 stock 校验直接打包等于放弃
  镜像可信度；CI 里每台机型独立构建（matrix），互不阻塞。
- 配置中的每个字段都要有出处（init 脚本、rc 文件、modules.load、实测），
  像现有配置注释那样写明来源；凭猜测填的字段会在真机上以难查的方式失败。

## 4. 翻译（crates/skyward-ui/locales）

- `en.toml` 是参照文件，每条文字上方注释说明显示位置。**所有语言文件必须
  与 en.toml 键完全一致**，缺键或花括号内名称不一致，构建直接停止。
- 改翻译后必须跑 `skyward-preview --lang <code>` 检查溢出
  （`cut short in` / `set at 80% in` / `past the edge in` / `overlap in`）。

## 5. 提交与 CI

- CI（`.github/workflows/build.yml`）六个 job：tag 版本校验（tag 与
  Cargo.toml 版本不一致直接失败）→ check（桌面 clippy + test + 手机目标
  clippy）→ tools（skyward、skyward-pack、静态 system-init）→ devices
  （每台机型一个 matrix job）→ recovery 打包 → release（tag 时发布，
  每个 zip 以机型命名上传，缺 zip 停止发布）。本地能跑多少跑多少，
  但**提交前必须理解**这六步都会跑。
- 新增机型 = 新增 `devices/<codename>.toml` = CI 自动多一个 matrix job，
  无需改 workflow；`workflow_dispatch` 传 device 可只构一台。
- README.md 与 README.zh-CN.md 同步维护（机型表、功能描述、构建命令）。
  slides/en 与 slides/zh-CN/out 是文档配图，两语言都要有。
- 不要顺手 `git add .`：未跟踪文件不代表可提交，提交前逐文件确认。
- `docs/` 是仓库文档（架构分析、新机适配方案等），与 README、`slides/` 同为
  文档体系的一部分；新增文档时检查与 `CONTRIBUTING.md` 的交叉引用是否一致。

## 6. 手机侧约定

- recovery 服务以 `/system/bin/recovery` 被 init 启动；安装脚本用的
  7za/avbctl/resetprop/unzip/zstd 是指向同一二进制的符号链接（argv[0] 分发）。
- 手机程序读 `/skyward/device.toml`（ramdisk 内配置副本）。改配置后必须重新
  打包镜像才生效。
- `on_the_phone` 前缀的测试需要真机 + adb 连接，不要在无手机时声称验证过它们。

## 7. 在真机上迭代（别把手机刷成砖的经验）

- **改完先在本机跑一遍**：`setprop ctl.stop recovery; /system/bin/recovery 2>&1 | tail -20`。
  `panic` 只出现在 stderr 里，kmsg 看不到；begonia 一轮崩溃循环就是靠这条一眼找到的
  （`unreachable!` 命中后 init 反复重启服务，最后整机重启）。
- **部署用刷镜像**：`fastboot flash recovery <img>` + `fastboot reboot recovery`。
  `setprop ctl.stop/start recovery` 在高通上通常没事，但 MTK 机型上端点重绑会让 USB
  整个消失，只能长按电源恢复。
- **以哈希为准**：备份/恢复/刷写/MTP 传文件都要两端 `sha256sum` 对上，不要用「看起来成功」结账。
- **卡死先看 wchan**：`cat /proc/$(pidof recovery)/task/*/wchan`——`do_sys_poll` 正常，
  `futex_wait` 说明有 `join`/锁没解开，`monitor_mtp_read` 说明 MTP 线程等在驱动读里。
- 细节排障见 [TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) §14，新机流程见
  [NEW-DEVICE-PLAN.md](docs/NEW-DEVICE-PLAN.md) §6.7。

