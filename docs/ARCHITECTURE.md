# Skyward 仓库结构分析

> 本文分析仓库中每个 crate 与文件夹的职责、依赖分层与关键数据流。
> 分析基于代码实际内容（crate 文档注释、模块声明、CI 流程），非文档转述。

## 仓库定位

Skyward 是用 Rust 从零编写的 Android recovery（GPL-3.0），面向小米/Redmi 机型
（22 台，4 台已真机验证，18 台 🚧 施工中）。架构是**双端单仓**：手机端是
recovery 服务本体，电脑端是打包与预览工具，二者共享同一套 crate。

## Crate 分层（按依赖方向，共 23 个）

### L0 基础层 —— 被所有人依赖，自己不依赖内部 crate

| Crate             | 作用                                                                                                                                                                                                      |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `skyward-bootimg` | boot image 的读写：header 解析 + cpio ramdisk 编解码（`crates/skyward-bootimg/src/`）。打包和镜像操作的地基。                                                                                             |
| `skyward-config`  | 机型事实的唯一入口：`DeviceConfig` 解析 `devices/*.toml` 并做数十条强校验（路径绝对性、SHA-256 格式、haptics 强度范围等）；还定义 ramdisk 内文件路径常量（`skyward/device.toml`、字体、5 个命令软链名）。 |
| `skyward-sys`     | 系统原语薄封装：属性读写（`__system_property_get`）、misc/BCB、时钟、CPU 调频、ueventd 设备节点、USB 控制、后台 worker。桌面端有 stub（如 `prop()` 返回 `None`）。                                        |
| `skyward-binder`  | 与 Android 通信的地基：binder 驱动（主/硬件两个节点）、HIDL 消息、parcel 编解码、servicemanager 查询与注册。                                                                                              |

### L1 块与分区层

| Crate             | 作用                                                                                                            |
| ----------------- | --------------------------------------------------------------------------------------------------------------- |
| `skyward-block`   | 块设备操作：fstab 挂载、擦除（discard）、device-mapper、loop 设备、fsck、USB 块设备探测、分区面积（双系统用）。 |
| `skyward-lp`      | super 分区的逻辑分区 metadata 解析（`skyward_lp::read`），zerocopy 零拷贝结构，512B 扇区假设。                  |
| `skyward-vab`     | A/B 槽位 + OTA 快照合并：libsnapshot 协议（prost 编解码）、槽位状态、merge 流程——Android 动态分区更新的核心。   |
| `skyward-modules` | 内核模块加载，按 libmodprobe 的语义：依赖、软依赖、`modules.options`、命令行参数、别名、blocklist。             |

### L2 手机端功能层（几乎全部 `#[cfg(target_os = "android")]`）

| Crate                 | 作用                                                                                                                                                                                             |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `skyward`             | **主 crate 与服务编排**：CLI 分发（`recovery`/`ui`/`data`/`keys`/`keymint`…以及以 argv[0] 分发的 7za/zstd/unzip 等命令），recovery 启动全流程（读 misc → 挂 super → bring_up → 密钥服务 → UI）。 |
| `skyward-ui`          | 整个 UI：逐像素 canvas、字体、子像素渲染、15 语言、页面/组件/终端/主题/动效；呈现后端 KMS（`surface.rs`：connector/mode/CRTC/plane、SPR 色彩校正）。                                             |
| `skyward-crypto`      | **解密核心**：keymint（KeyMint HAL）、keystore/keystore2、gatekeeper、weaver、sharedsecret、fscrypt、locksettings——data 分区全盘加密与用户文件解密的全部密钥链路。                               |
| `skyward-programs`    | 从手机自己的分区读出 init 脚本与服务描述（`skyward keys` 的数据源）——密钥程序怎么启动由手机分区决定，不写死。                                                                                    |
| `skyward-files`       | 文件管理器语义：复制/移动/删除，保留 owner、权限、时间、xattr、SELinux label。                                                                                                                   |
| `skyward-net`         | wpa_supplicant 控制接口（扫描/连接/事件）、HTTPS 下载、GitHub release 检查（Skyward 自身在线更新）。                                                                                             |
| `skyward-mtp`         | MTP 协议应答层：设备属性、存储、文件读写重命名——电脑传文件的协议实现。两条传输后端：内核 `f_mtp`（`kernel.rs`，经 `/dev/mtp_usb`，驱动自己搬文件）与 functionfs（`usb.rs`，字节都过本进程），由 `link.rs` 统一。 |
| `skyward-omapi`       | **反向服务**：Skyward 自己实现 secure element（OMAPI）服务，供手机里的程序通过服务目录使用。                                                                                                     |
| `skyward-backup`      | 备份归档：data 文件带全部元数据打包/恢复，EFS 分区备份。                                                                                                                                         |
| `skyward-systems`     | **双系统**：第二系统装在 data 分区 area 文件里，安装/切换/卸载；切换只改写 boot+init_boot。                                                                                                      |
| `skyward-system-init` | 第二系统的第一程序（**静态二进制**）：加载主系统首阶段的驱动、找到 data 里的 rootfs、挂载、交接；失败则进 recovery。                                                                             |
| `skyward-info`        | About 页数据收集：SoC、CPU、RAM、电池、槽位、快照状态等。                                                                                                                                        |

### L3 电脑端工具

| Crate             | 作用                                                                                                                                                                                                                                                                                             |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `skyward-pack`    | **打包链核心**：`stock` 从小米 OTA 服务器只读提取 recovery 分区并核对 SHA-256；`recovery` 把它作为 ramdisk 基座，替换 recovery 二进制、加命令软链、嵌入 device.toml/字体、改写 prop.default（去 build 版本行 + 放开 adb）、追加 AVB footer；`described` 提取 init 脚本与服务描述（配置研究用）。 |
| `skyward-preview` | 无手机审查 UI：整页 + 状态变体 + 触摸动画绘制成 PNG，`--lang` 检查翻译溢出。                                                                                                                                                                                                                     |

## 文件夹

| 路径               | 作用                                                                                                                                                                          |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `devices/`         | 22 个机型 TOML，全部机型事实的唯一存放处（解析校验强制执行）。                                                                                                                |
| `resources/fonts/` | MiSansVF.ttf（UI 字体）+ KirkMono-Regular.ttf（终端等宽，OFL 许可随每个镜像分发）。                                                                                           |
| `crates/`          | 23 个 crate（见上表）。                                                                                                                                                       |
| `assets/`          | README 截图（hero/home/settings-dark/time-zone）。                                                                                                                            |
| `slides/`          | README 引用的功能说明图（en + zh-CN 两套，`out/` 为渲染产物）。                                                                                                               |
| `.github/`         | CI：`build.yml` 六个 job（tag 版本校验 → lint/test → tools → devices 矩阵 → recovery 打包 → release 发布）；`actions/setup` 装 NDK r29 + cargo-ndk。                          |
| `docs/`            | 文档（NEW-DEVICE-PLAN.md 新机适配预方案、本文）。                                                                                                                             |
| `target/`          | 构建产物（gitignore）。                                                                                                                                                       |
| 根目录             | `Cargo.toml`（workspace + release profile + `unused_dependencies="deny"`）、`rust-toolchain.toml`（Rust 1.100.0 锁定）、双语 README、`CONTRIBUTING.md`（仓库约束）、LICENSE。 |

## 五条关键数据流

1. **打包链**（电脑）：`devices/x.toml [stock]` → `skyward-pack stock`（下载 OTA 包 → 提取 recovery → SHA-256 校验）→ `skyward-pack recovery`（ramdisk 替换 + AVB footer）→ zip → fastboot 刷入
2. **启动链**（手机）：bootloader → recovery 分区 → init 起 `/system/bin/recovery` → 读 misc BCB 请求 → 挂载 super 槽位分区 → `bring_up`（logd/固件分区/内核模块/owners/密钥库）→ `keys` 从分区读密钥程序描述 → `ui::run`
3. **解密链**：解锁页 → `skyward-crypto`：keymint 开密钥服务 → unwrap vold key → fscrypt 挂载 data → gatekeeper/weaver 验证锁屏凭据 → 用户文件解密
4. **双系统链**：安装包 zip（system.toml + boot.img + rootfs.img）→ `skyward-systems` 写入 data area 文件 → 静态 `system-init` 写 init_boot → 切换只改 boot/init_boot，vendor/super 不动

还有一条横切的数据流，适配新机时最先碰到：

5. **显示链**：`display.rs` 两套后端——`Kms`（DRM，高通常见）与 `Fb`（fbdev，MTK 常见）。
   `Fb` 只在驱动报告的那一帧上画（`yoffset` 决定写哪帧），`FBIOBLANK` 一律不下发：
   部分 MTK 驱动把 `POWERDOWN` 当睡眠，`UNBLANK` 叫不醒（begonia 实测）。
   颜色通道是否互换由 `var.red.offset`/`var.blue.offset` 反推，但**以面板实际扫描顺序为准**，
   两个方向都要在日志里留证据。

## 结构上的三个关键设计

- **机型与代码彻底分离**：所有机型差异只在 device.toml，crate 代码不含任何机型分支（除 SoC 代际无关的通用逻辑）。这也是新机适配只需写一个 toml 的原因。
- **双端 cfg 模式**：手机 crate 全部 `#[cfg(target_os="android")]`，桌面端只编译 config/bootimg/pack/preview 等无 Unix 依赖的 crate——`skyward-preview` 正是靠这个在无手机环境审查整个 UI。
- **依赖严格单向**：L0→L1→L2→L3 金字塔，无循环依赖；`skyward` 主 crate 是唯一的功能编排者，其余 crate 各自单一职责。

