# 适配新机方案

> 目标：为一台新的小米/Redmi 机型做出可刷入、可验证的 Skyward recovery。
> 覆盖 Android 11–17、高通与联发科（MTK）。
>
> **适配的优先级是：先读懂这台机的 Android，再谈怎么改。** 因为决定适配
> 方案的不是机型名字，而是它的 Android 版本与分区/引导布局——同一台机器
> 换个系统版本，recovery 该放哪、密钥怎么解、模块从哪加载都可能完全不同。
> 第 1 节就是这件事；第 2 节起才是动作。
>
> 配套：[DECRYPTION.md](DECRYPTION.md)（Android 解密链路详解）、
> [DEVICE-CONFIG.md](DEVICE-CONFIG.md)（device.toml 字段参考）、
> [TROUBLESHOOTING.md](TROUBLESHOOTING.md)（故障排查与救砖）、
> [ARCHITECTURE.md](ARCHITECTURE.md)（仓库结构）、
> [CONTRIBUTING.md](../CONTRIBUTING.md)（仓库约束）。
>
> 正在按本文适配的机型记录：[begonia](begonia.md)（Redmi Note 8 Pro，MTK + legacy v2）。

## 0. 一眼看全

### 0.1 仓库现状

| Android | 高通 | MTK |
| --- | --- | --- |
| 16（OS3.0.x） | ✅ 13 台 | ⚠️ 两台社区实机（非本仓） |
| 17（OS4.0.x） | ✅ 9 台 | ❌ |
| 14 / 15 | ⚠️ 无机型 | ❌ |
| 11 / 12 / 13 | ⚠️ 无机型 | 🚧 一台在仓内适配（`begonia`，见 [begonia.md](begonia.md)） |

仓库 22 台全部高通（8 Gen 2 / 8 Gen 3 / 8 Elite / 8 Elite Gen 5）。另有一台联发科机型在仓内适配：
Redmi Note 8 Pro（`begonia`，MT6785，Android 11，header v2、gzip ramdisk、fbdev 显示），
进度与已核实的事实见 [begonia.md](begonia.md)。MTK 另有两台社区实机移植尚未并入上游：
[#108](https://github.com/kirklin/skyward/issues/108) 红米 9A `dandelion`（MT6765、A-only）、
[#109](https://github.com/kirklin/skyward/issues/109) REDMI Note 15 Pro 5G `lapis`（MT6878、无 recovery 分区、**解密已通**）。

### 0.2 流程

```
1. 读懂这台机的 Android（版本画像 → 引导/分区/内核/加密/HAL）
        │
2. 在设备上核实（三要素 + 事实清单）
        │
3. 平台差异（高通 / MTK / 无 recovery 分区）
        │
4. 子系统差异（显示/触摸/WLAN/震动/解密/备份/双系统）
        │
5. 填配置 → 打包 → 真机（第 6 节）
```

社区资源（第 5 节）是**提速手段**，不改变这个顺序：先懂 Android，再用社区
资料验证你的判断。

## 1. 先读懂这台机的 Android

### 1.1 版本画像表

| Android | 引导镜像 | 分区 | GKI 内核 | 加密（详见 DECRYPTION.md） | 密钥栈 |
| --- | --- | --- | --- | --- | --- |
| **11** | header **v3**；**`vendor_boot` 引入**（vendor ramdisk 分片） | 动态分区；**virtual A/B 引入** | 5.4 | 元数据加密强制 + fscrypt **v2** 默认 + 硬件封装密钥引入 | Keymaster HIDL 为主 |
| 12 | v3；boot = GKI kernel + generic ramdisk | vAB 常用 | 5.10 | 同上 | **Keymaster 改名 KeyMint，AIDL** |
| **13** | header **v4**；**`init_boot` 引入**（generic ramdisk 移出 boot）；vendor_boot v4 可放独立 recovery ramdisk | **`system_dlkm` 引入** | 5.15 | 同上 | KeyMint 推进 |
| 14 | v4 | 同上 | 6.1 | 文件名加密首选 **AES-HCTR2** | 同上 |
| 15 | v4 | 同上 | 6.6 | 新增 `dusize_4k` | 同上 |
| 16 | v4 | 同上 | 6.12 | 同上 | 同上 |
| 17 | v4 | 同上 | — | Weaver 加 `warmUp()` | 同上 |

> 内核版本可在设备的 `/proc/version` 或仓库测试数据里对上：
> `5.15.x-android13-8…`、`6.12.x-android16-6…`（`skyward-modules` 的
> `version_dirs` 就是按这类后缀找模块目录的）。

### 1.2 引导与镜像布局：决定 recovery 放哪

这是**最先要弄清的一件事**，比机型本身重要。

| header | 时代 | 布局 | recovery 通常在哪 |
| --- | --- | --- | --- |
| **v2**（legacy） | 老设备、部分 MTK | page 2048 + kernel + ramdisk + second + dtb + `recovery_dtbo` | **独立 `recovery` 分区** |
| **v3** | Android 11+（GKI） | boot = kernel + generic ramdisk；`vendor_boot` 里放 vendor ramdisk **分片** | `vendor_boot` 的 recovery 分片，或独立分区 |
| **v4** | Android 13+ | `init_boot` 拿走 generic ramdisk；boot 只剩 GKI kernel | `vendor_boot` 的 recovery 分片（v4 支持独立 recovery ramdisk） |

三种现实形态：

1. **独立 recovery 分区**：A-only 老机、部分 MTK（`dandelion`）。
   → `fastboot flash recovery`，`skyward-pack recovery` 以 stock recovery 为底。
2. **`vendor_boot` 的 recovery 分片**：Android 11+ 的 GKI 机（`lapis`）。
   `vendor_boot_a` 里 `分片 0 platform` / `分片 1 recovery`（lz4 legacy），
   正常开机只解 platform 分片。
   → 打包走 `skyward-pack fragment` + vendor_boot 拆装（3.3 节）。
3. **recovery-as-boot**：没有独立 recovery 分区，recovery 与 boot 合一。
   → 需先确认，不能盲套前两种。

**由此推出的适配结论**：

| 观察 | 说明 |
| --- | --- |
| boot 头是 v2 | `skyward-bootimg` 原本只认 v3/v4，需要支持 legacy 头 |
| 有 `init_boot` | generic ramdisk 在那里，改它等于改所有系统；别动，除非做双系统 |
| 有 `vendor_boot` | stock recovery 从它的 recovery 分片取，不是从 OTA 的 recovery 分区 |
| 原厂 `system/bin/recovery` 在 platform 分片 | ramdisk 写入必须允许**新建**，不能只替换 |

### 1.3 分区方案

- **A/B**：`ro.boot.slot_suffix`。A/B 才有双系统、槽位相关逻辑；非 A/B 会在
  代码里报 `not an A/B phone`（功能按实际裁剪，但基础 recovery 可用）。
- **动态分区**：Android 10+ 的 `super`，逻辑分区（system/vendor/product/odm…）。
  vendor 侧刷写前要按镜像大小调整逻辑分区（与 fastbootd 同）。
- **virtual A/B**：Android 11+，OTA 走快照合并（`merge` 流程）。
- **`system_dlkm` / `vendor_dlkm`**：13+ 的模块分区；`[modules].sources` 要按
  实机列。
- **可能没有 `odm`**：MTK 常见（内容并入 vendor），此时密钥链不能要求三件套齐。
- **`misc` 可能叫 `para`**：MTK 的分区命名差异。

### 1.4 内核与模块

- **GKI**：11 起内核与 vendor 分离；模块放 `vendor_boot`（recovery 要用的）
  和 `vendor_dlkm`（12/5.10 就是这样分的）；13+ 另有 `system_dlkm`（GKI 模块，
  Google 签名，可独立更新）。
- **模块目录带版本后缀**：`5.15`、`5.15-gki`、`5.15.1_16k`……Skyward 的
  `version_dirs` 负责从 `/proc/version` 推出该看哪个目录。
- **16 KB 页**：15+ 有设备用 16K 页，模块目录带 `_16k`。

### 1.5 加密栈

看 [DECRYPTION.md](DECRYPTION.md)。这里只需记住三条：

1. 加密是**三层**（元数据整盘 / DE / CE），前两层开机即开。
2. **磁盘格式由 fstab 决定**（`metadata_encryption=`、`fileencryption=` 的
   flags），一旦出厂固定，OTA 不改。
3. **密钥栈看探测**，不看版本：`dandelion` 是 Android 16 却只有 Keymaster 4.0
   HIDL、没有 Weaver。

### 1.6 HAL 形态

- Android 12 起主流是 **AIDL**（HIDL 逐步退场），但厂商可以继续带 HIDL。
- 对解密有影响的具体三个：`keymint`（或 `keymaster`）、`gatekeeper`、`weaver`。
- 对 WLAN 有影响的是 `wpa_supplicant` 的注册方式（服务目录）。
- Skyward 不在代码里写死这些，而是**从手机分区读描述**
  （`skyward-programs`，`skyward keys` 打印）——所以你读 Android 的目的是
  **知道该去哪读**，而不是背服务名。

### 1.7 一张推论表

| 你读到的 Android 事实 | 适配方案里的对应动作 |
| --- | --- |
| header v2 / v3 / v4 | 决定用 `skyward-pack recovery` 还是 `fragment`（第 3.3 节） |
| 有独立 recovery 分区 | `[stock]` 取 OTA 的 recovery 分区 |
| 有 `vendor_boot` | `[stock]` 取 recovery 分片；打包需 vendor_boot 拆装 |
| A/B | 双系统可做；备份/更新走槽位 |
| virtual A/B | 未合并完成时不刷 super |
| 有 `odm` | `keys.rs` 三件套齐；无则要「有几个读几个」 |
| `misc` / `para` | 平台条件判断 |
| GKI 5.4/5.10/5.15/6.1/6.6/6.12 | 决定模块目录名与 `[modules].sources` |
| 16 KB 页 | 模块目录带 `_16k`；显示/加密对齐注意 |
| KeyMint AIDL | 现有实现可用 |
| Keymaster HIDL | `keymaster.rs` 已实现（open/hardware/ephemeral_storage_key/authorizations/gcm_decrypt），begonia 真机通过 |
| 有 Weaver | 凭据走 SE 路径；`weaver.rs` 已有 `read` 与 `write`（AIDL `IWeaver.write` = 方法 3，void 返回只读 status），带单元测试 |
| 无 Weaver | 凭据走 Gatekeeper 路径，`gatekeeper.rs` 已实现并真机通过 |
| fscrypt v1（老内核） | 已实现：优先 `FS_IOC_ADD_ENCRYPTION_KEY` 按 descriptor 交给内核（全系统明文），仅极老内核回退 keyring；begonia 真机通过，详见 `DECRYPTION.md` §12.12–§12.13 |
| 无加密 / 只 FBE | 不能假定「必有元数据加密」 |

## 2. 在设备上核实

读懂版本画像后，到真机上把「这台到底是不是那样」确认一遍。

### 2.1 三要素

| 要素 | 判据 | 决定 |
| --- | --- | --- |
| A/B | `ro.boot.slot_suffix` | 双系统与槽位功能 |
| 有无独立 recovery 分区 | `ls /dev/block/by-name/ \| grep recovery` | 打包路径（1.2 节） |
| boot 头版本 | 解包 stock 镜像看 header | 是否需要 legacy 支持 |

### 2.2 事实清单（每项注明来源）

1. **身份**：codename、model、`os_version_prop`、SoC 营销名（三语）
2. **版本**：`ro.build.version.release`、`/proc/version`
3. **显示**：分辨率/density/圆角；`ls /dev/dri`（确认是不是显示控制器）；
   `/dev/graphics/fb0`；背光两路径
4. **触摸**：`getevent -l`；init 脚本找 touch_report/touchsensor；判 raw-frame/直出
5. **WLAN**：modules.load 驱动族；`cnss2` 还是 `conninfra`
6. **震动**：haptics 节点与模式
7. **密钥**：`skyward keys`；TEE 节点权限（`/dev/tee0` 常 0600）
8. **分区布局**：`misc`/`para`；`/metadata` 来源（`md_udc`？）；有无 `odm`；
   fstab 文件名（`fstab.qcom` / `fstab.mt6878` / …）
9. **备份范围**：EFS 分区 + data 里 secure world 目录；**含 `extm`**
10. **stock 基线**：OTA recovery 分区 SHA-256（无则取 vendor_boot 分片）

## 3. 平台差异

### 3.1 高通（已覆盖，照抄结构）

| 子系统 | 参考实现 |
| --- | --- |
| 触摸 | FTS SPI（`fts_touch_spi`，raw-frame + touch_report）；Goodix（`goodix_core` + `xiaomi_touch`）；Synaptics（`synaptics_tcm2`，直出） |
| WLAN | `qca_cld3_kiwi_v2` / `qca_cld3_peach_v2` + `rfkill`；`/sys/kernel/cnss/fs_ready=1`；vendor 固件 + persist MAC；`/vendor/bin/hw/wpa_supplicant` |
| 震动 | `qcom-hv-haptics`：`lra_frequency_hz`；waveform（`click = 0`）或采样合成（`scale_samples = true`） |
| 显示 | KMS（`/dev/dri/card0`），SDE quadpipe/dualpipe + SPR |
| CPU | `/vendor/bin/init.kernel.post_boot.sh` |

### 3.2 联发科 MTK

| | [#108](https://github.com/kirklin/skyward/issues/108) `dandelion` | [#109](https://github.com/kirklin/skyward/issues/109) `lapis` |
| --- | --- | --- |
| 机型 | 红米 9A（MT6765） | REDMI Note 15 Pro 5G（MT6878） |
| 版本 | crDroid 16（A16） | A16，OS3.0.307.0.WPPCNXM |
| 布局 | A-only，独立 recovery，**header v2** | **无 recovery 分区**，vendor_boot 分片，v4 |
| 密钥 | 仅 Keymaster 4.0 HIDL（beanpod TEE），无 Weaver | 同倾向；`/dev/tee0` 需 `[[owners]]` |
| 解密 | ❌ pKMblob 需 keystore2 | ✅ 已通（22.6 s） |
| 未成 | 解密 | Wi-Fi（无 cnss2）、格式化 data、`si_haptic` 振动 |

平台差异清单：

| 差异 | 表现 | 改动 |
| --- | --- | --- |
| bootimg legacy v2 | 只接受 v3/v4 | 支持 page 2048 + dtb + recovery_dtbo |
| 显示 | `/dev/dri/card0` 是 PowerVR GPU；面板走 `mtkfb` | fbdev：`/dev/graphics/fb0` + `FBIOBLANK`/`FBIOPAN_DISPLAY` + BGR 交换 |
| 按键 | Keymaster 4.0 HIDL（begin 16 / update 17 / finish 18 / abort 19） | `IKeymasterDevice` 后端 |
| 加密 | FBE v1：内核 4.19 无 `FS_IOC_ADD_ENCRYPTION_KEY` | keyring 加钥（三前缀 + `struct fscrypt_key`） |
| 分区名 | `misc` → `para`；`/metadata` 源 `md_udc` | 平台判断 |
| fstab | `fstab.mt6878` 而非 `fstab.qcom` | 按 `ro.hardware` 追加 |
| 背光 | `/sys/class/leds/lcd-backlight` | 双路径探测 |
| 无 odm | 密钥链整条跳过 | 「有几个读几个」 |
| 无 recovery 分区 | ramdisk 在 vendor_boot 分片 | 见 3.3 |
| 原厂 recovery 在 platform 分片 | 只替换会丢 | 允许新建 |
| 振动 | `si_haptic` 不支持 | 适配或省掉 `[haptics]` |
| Wi-Fi | Gen4M/conninfra 无 cnss2 | 需改 `lk`，暂不可行 |

### 3.3 无 recovery 分区的机型

```
vendor_boot_a  64 MB
  分片 0  platform  29.8 MB
  分片 1  recovery  13.87 MB   646 条目
```

- 正常开机只解 `platform` → 装进 recovery 分片**不影响正常开机**。
- 原厂 recovery 在 platform 分片，recovery 模式两个都解、recovery 在后覆盖
  → 写入必须允许新建。
- 打包需要：`skyward-pack fragment` + vendor_boot 拆装（重排分片表、重算
  `vendor_ramdisk_size`、页对齐、改 AVB footer、逐字节自检）。

## 4. 子系统差异

### 4.1 显示

| 平台 | 方案 |
| --- | --- |
| 高通现代内核 | KMS（已实现） |
| MTK（mtkfb） | fbdev；**不能只看 card0 是否存在** |
| 通用 | 几何从 device.toml；圆角取原厂 framework 资源 |

背光双路径；fbdev 要 `FBIOBLANK`/`FBIOPAN_DISPLAY` + BGR 交换。

### 4.2 触摸

先判型：**raw-frame**（touch_report 服务 + owners + writes）vs **直出**
（owners 空）。高通三族见 3.1；MTK 两台实机都是直出。owners 宁可多抄，
别忘 `/dev/tee0` 这类非触摸节点。

### 4.3 WLAN

高通按 3.1；MTK 的 `lapis` 无 cnss2 → 先省掉 `[wlan]`。配置校验强制：
probe 必须 http、固件名不得含 `../`。

### 4.4 震动

高通两模式 + 真机标定；MTK `si_haptic` 不支持 → 省掉 `[haptics]`。

### 4.5 解密

见 [DECRYPTION.md](DECRYPTION.md)。适配时先答四问：
`metadata_encryption` 有没有、`fileencryption` 的 flags（`v1`/`v2`/`wrappedkey_v0`）、
`keydirectory` 在哪个分区、key 目录里有哪些文件。四种加密组合都要能开。

### 4.6 备份 / 清除

- EFS + data 里 secure world 目录照同代抄，实测增删。
- **必补 `extm`**：按启动（per-boot）目录不备份，否则 ~80% 报 `ENOKEY`
  （[#103](https://github.com/kirklin/skyward/issues/103)）。当前 22 台全没跳过。

### 4.7 双系统（仅 A/B）

A/B + super 动态分区；第二系统装 data area 文件，切换只改 boot/init_boot；
system-init 静态二进制（构建命令见 CONTRIBUTING.md 第 1 节）。

### 4.8 安装器

平台无关（zip/payload/sparse + AVB）；MTK 只需确认 `fastboot flash` 目标名。

### 4.9 MTP

两条后端，按内核形态选（`crates/skyward-mtp/src/link.rs`）：

| 内核 | 后端 | 特征 |
| --- | --- | --- |
| 自带 `f_mtp`（MTK 常见，`/config/usb_gadget/g1/functions/mtp.gs0`） | `kernel.rs`，经 `/dev/mtp_usb` | 驱动自己搬文件；用户空间只解析容器，文件内容走 ioctl |
| 无 | `usb.rs`（functionfs，自己写描述符） | 每个字节都过本进程的端点 |

在 MTK 上要按内核 `f_mtp` 的真实语义写，别照协议文档想当然（begonia 实测）：

- **读是字节流不是包**：一次 `read()` 最多 16 KiB，可能带回「一条命令 + 它数据阶段的开头」，
  也可能带回两条命令。命令之后的字节要按容器 `kind` 分流：`COMMAND` 排队下一轮回答，
  `DATA` 交给应答（`set_pending`）当数据阶段读。
- **ioctl 号**（`linux/usb/f_mtp.h` 的 `_IOW` 展开）：`MTP_RECEIVE_FILE = 0x40204D01`、
  `MTP_SEND_EVENT = 0x40104D03`、`MTP_SEND_FILE_WITH_HEADER = 0x40204D04`；
  `struct mtp_file_range` 32 字节。响应与数据集直接 `write()` 回节点——数据集**不要**改走
  `MTP_SEND_FILE_WITH_HEADER`（内核会自己加头，反而不发）。
- **`read()` 会在驱动里等主机**（wchan 显示 `monitor_mtp_read`），`O_NONBLOCK` 无效。
  要给 MTP 线程发消息（例如让出存储），只能 `pthread_kill(tid, SIGUSR1)` 打断那次读，
  处理器空转且**不带** `SA_RESTART`。
- **先在绑定前提供存储**：电脑在 function 绑定的瞬间就会话并问「有什么」，空存储会被立刻放弃。
- **写要 writable**：存储若平时只读挂载，交给电脑时 `remount_writable(true)`，收回时恢复；
  目标文件系统不保存属主（vfat）时不要因为「没有可 chown 的属主」拒绝建文件。
- `mtp.rc` 里 `sys.usb.config=none` 分支**不要** `stop adbd`：端点重绑期间 adbd 会跟着掉，
  adb 会消失几十秒。

## 5. 社区资源与快速通道（提速用，不替代第 1 节）

### 5.1 来源可信度

| 来源 | 可信度 | 用法 |
| --- | --- | --- |
| 真机 adb/fastboot 实测 | ★★★ | 最终判据 |
| 官方 OTA 完整包 / 线刷包 | ★★★ | `[stock]` 首选 / 备用 |
| vendor dump（`adb pull /vendor /odm`） | ★★★ | 直接进事实清单 |
| 内核源码（厂商/LineageOS 公开） | ★★★ | 驱动行为细节 |
| 同机型 LineageOS/TWRP 树、twrpdtgen | ★★ | 交叉核对 |
| XDA / 酷安 / 柚坛 | ★★ | 线索与排错 |

### 5.2 与仓库机型对应的社区树

| 机型 | codename | 社区树 | 平台 |
| --- | --- | --- | --- |
| 小米 14 | `houji` | `lolipuru/android_device_xiaomi_houji`（lineage-23.1） | SM8650 |
| 小米 15 | `dada` | `lolipuru/device_xiaomi_dada`（lineage-23.0） | SM8750 |
| 小米 15 Pro | `haotian` | `xiaomi-haotian-devs/android_device_xiaomi_sm8750-common` | SM8750 |
| REDMI K90 Ultra | `warsaw` | `lrqtech/android_device_xiaomi_warsaw_lineage24` | SM8750 系 |

用途：拿 `BoardConfig.mk`/`recovery.fstab`/`proprietary-files.txt` 对照现有
device.toml，给 22 台配置做体检。

### 5.3 三大 recovery 项目与平台组织

- TWRP 官方：约 85 机型，**无 14/15/17 系列**（旗舰靠社区）。
- OrangeFox（R12.0 支持 A13–A16）、Pitch Black（MTK 覆盖好）。
- 组织：`xiaomi-8550`（72 仓）、`xiaomi-haotian-devs`、`Xiaomi-SM8650`。

### 5.4 MTK 参考树

`mytiantian001/…zircon_twrp`（天玑 7200-Ultra，中文 README）、
`…pearl_twrp`（8200-Ultra）、`Advnirr/twrp_device_xiaomi_degas`（天玑 8300）、
`chkndrp/…sm6225ad-recovery`（OFRP+TWRP+PBRP 三合一）、
[bkerler/mtkclient](https://github.com/bkerler/mtkclient)（BROM 读写）。

### 5.5 中文社区与固件源

柚坛 Wiki（《为新设备编写 Recovery device tree》）、酷安、MIUI 社区；
固件：XiaomiROM.com、mirom.ezbox.idv.tw、mifirm.net、zfirm.me。
线刷包 `.tgz` 含 `recovery.img`，可作 `[stock]` 备用来源。

### 5.6 TWRP 快速通道

| 路径 | 输入 | 工具 | 产出 |
| --- | --- | --- | --- |
| **A. 仓库自带**（首选） | stock recovery 镜像 | `skyward-pack list/cat` | ramdisk 事实直读 |
| B. twrpdtgen | stock recovery / boot | [twrpdtgen](https://github.com/twrpdtgen/twrpdtgen) | AOSP 设备树骨架 |
| C. 社区现成树 | — | 同平台树 | 交叉核对 |

路径 A：

```sh
target/release/skyward-pack list --image target/stock/<codename>/recovery.img
target/release/skyward-pack cat  --image target/stock/<codename>/recovery.img fstab.qcom
```

ramdisk 里值得读的：`fstab.*`（分区表）、`default.prop`/`prop.default`（属性）、
`init.rc`（服务）、`ueventd.rc`（节点权限 → `[[owners]]`）、
`init.qcom.*.sh`（→ `[[service]]`）。丢弃：`sepolicy`、`*_contexts`、`verity_key`。

路径 B 注意：BoardConfig 的内核参数只用来**校验** `skyward-pack` 的解析；
`PLATFORM_SECURITY_PATCH := 2099-12-31` 是反回滚 hack（不抄）、
`TW_THEME` 等界面 flags 与 Skyward 无关（只把 `TW_INPUT_BLACKLIST` 当线索）。

### 5.7 设备树 → device.toml

| 设备树 | → device.toml |
| --- | --- |
| `BOARD_KERNEL_CMDLINE` | 平台判定 → 后端/模块来源 |
| AB / 动态分区 | `[device].ab` |
| `recovery.fstab` | `[backup].efs`、`[partitions].mounted` |
| `recovery/root/*.rc`、`*.sh` | `[[service]]`、`[[owners]]` |
| `default.prop` | `os_version_prop`、`[stock]` |
| `graphics.cpp` | `[display]` |
| `input.cpp` | `[touch]`、`[[owners]]` |
| `Device.cpp` | `[haptics]` |
| `proprietary-files.txt` | `[wlan].libraries`、`[[service]].libraries` |
| `device.mk` / `modules` | `[modules].sources`、`load` |

### 5.8 Skyward 自身分叉

| 分叉 | 机型 | codename | 在本仓 |
| --- | --- | --- | --- |
| `pubglite55/skyward-for-nuwa` | 小米 13 Pro | `nuwa` | ✅ |
| `wjljh/skyward-for-warsaw` | REDMI K90 Ultra | `warsaw` | ✅ |
| `FurryXinkong/skyward-dada` | 小米 15 | `dada` | ✅ 四件套 |
| `346540/skyward-nezha` | 小米 17 Ultra | `nezha` | ✅ |
| `Nekoinfp/skyward-for-xuannyuan` | 小米 15 Ultra | `xuanyuan` | ✅ |
| `Remoparrot/skyward-onyx` | Redmi Turbo 4 Pro | `onyx` | ❌ 含补丁+文档 |
| `Remoparrot/skyward-vermeer` | Redmi K70 | `vermeer` | ❌ |
| `SorasakiHinaHusband/Skyward-piano` | 小米 Pad 8 Pro | `piano` | ❌ 平板 |
| `SeimoDev/…nabu_skyward` | 小米 Pad 5 | `nabu` | ❌ 平板 |
| `6ewjso6-gif/skywardMIX2s` | MIX 2S | `polaris` | ❌ A-only 实证 |
| `Simlalsy/skyward-dandelion` | 红米 9A | `dandelion` | ❌ MTK + legacy v2 |
| `ibukifuuko-arch/skyward-lapis` | REDMI Note 15 Pro 5G | `lapis` | ❌ MTK + vendor_boot |

抄分叉前先核对它基于的上游版本（`piano`/`nabu` 基于 0.3.1）。

## 6. 执行流程

### 6.1 P0 信息收集

即第 2 节：三要素 + 事实清单，每项注明来源。

### 6.2 P1 配置初稿

按 `skyward_config::DeviceConfig` 字段写，同 SoC 代 + 同触摸方案抄结构：
`[device]`/`[display]`/`[modules]`/`[touch]`/`[[owners]]`/`[[service]]`/
`[wlan]`/`[update]`/`[stock]`/`[haptics]`/`[backup]`/`[wipe]`，
可选 `[firmware]`/`[partitions]`/`[logd]`/`[libraries]`。
写完过 `cargo test -p skyward-config`。

### 6.3 P2 stock 与打包

> **动手前先搭安全网**：确认能进 fastboot、准备同版本线刷包、记下当前版本号、
> 了解 anti-rollback 风险。救砖手段见
> [TROUBLESHOOTING.md](TROUBLESHOOTING.md) 第 1、2 节。

```sh
target/release/skyward-pack stock --config devices/<codename>.toml \
  --out target/stock/<codename>/recovery.img

target/release/skyward-pack recovery \
  --stock target/stock/<codename>/recovery.img \
  --binary target/aarch64-linux-android/release/skyward \
  --system-init target/system-init/aarch64-linux-android/release/system-init \
  --config devices/<codename>.toml \
  --font resources/fonts/MiSansVF.ttf \
  --mono resources/fonts/KirkMono-Regular.ttf \
  --mono-license resources/fonts/KirkMono-OFL.txt \
  --out target/skyward-<codename>.img
```

无 recovery 分区的机型走 `skyward-pack fragment` + vendor_boot 拆装（3.3）。

### 6.4 调试迭代：在 recovery 里用 adb，不反复刷写

打包时 `skyward-pack` 已写进 `prop.default`：`ro.secure=0`、`ro.adb.secure=0`、
`ro.debuggable=1`。所以 **recovery 一进去就是免授权 root shell**。

**为什么能免刷写**：recovery 的 rootfs 是内核解开的 initramfs（tmpfs）。
`/system/bin/recovery`、`/skyward/device.toml`、字体都在里面，**运行时可写**。
改完重启服务就生效，不必重新打包刷机。

#### 1. 让同一个 binary 也能跑 CLI

`main()` 按 `argv[0]` 的 basename 分发：叫 `recovery` 就跑 recovery 服务，
叫别的就走 CLI（`7za`/`avbctl`… 是安装脚本人命令，其余走子命令）。

```sh
adb shell ln -sf /system/bin/recovery /system/bin/skyward
```

#### 2. 现场能用的子命令

| 子命令 | 用途 |
| --- | --- |
| `skyward info --config /skyward/device.toml` | About 数据 + 分区摘要 |
| `skyward keys` | 打印分区里说的密钥程序，**只打印不执行** |
| `skyward service <name>` | 某服务是否已注册（如 keymint） |
| `skyward keymint` | 与 keymint 交互 |
| `skyward kms` | 列 connector/mode/CRTC/plane —— 判显示后端（KMS 还是 fbdev） |
| `skyward slot` / `bcb` / `lp` | 槽位、misc 里的 BCB、super 逻辑分区元数据 |
| `skyward update` / `merge` | 快照状态 / 合并进度 |
| `skyward identify <file>` | 认包、认镜像 |
| `skyward capture` | 把当前画面存成 raw RGBA |
| `skyward haptic` | 试震动强度 |
| `skyward modules` / `load` | 模块依赖顺序 / 加载 |
| `skyward mount` / `umount` | 挂 super 里的逻辑分区 |

这些正是「先读懂 Android」和「真机核实」的现场工具：不用改配置、不用刷机，
就能确认显示后端、密钥栈、槽位状态、包类型对不对。

#### 3. 改配置，不刷机

```sh
adb push devices/<codename>.toml /skyward/device.toml
adb shell setprop ctl.restart recovery   # init 的 ctl.* 属性机制
adb shell getprop init.svc.recovery      # 期望 running
```

原厂若把 recovery 定义成 `oneshot`/`disabled`，用 `ctl.start` 而不是 `ctl.restart`。

#### 4. 换 binary，不刷机

（需 NDK 构建产物；Windows 本地没有 NDK，从 CI 取 `tools/` 或 Linux 构建）

```sh
adb shell setprop ctl.stop recovery        # 先停，否则覆盖会 ETXTBSY
adb push skyward /system/bin/recovery.new
adb shell mv /system/bin/recovery.new /system/bin/recovery
adb shell chmod 755 /system/bin/recovery
adb shell setprop ctl.start recovery
```

#### 5. 看日志

```sh
adb shell dmesg | grep -i skyward   # Skyward 自己走 kmsg
adb shell dmesg                     # 内核/驱动
```

没有 logd 时不要指望 `logcat`。

#### 6. 其它 adb 手段

- `adb push/pull` 任意文件（root）
- `adb shell` 现场看：`ls /dev/block/by-name`、`getevent -l`、
  `ls /sys/class/touch/touch_dev`、`cat /proc/version`
- `adb sideload` 装包；MTP 传文件
- `adb reboot recovery|bootloader`

#### 7. 边界（什么时候仍然必须刷）

| 改动 | 能否只重启服务 |
| --- | --- |
| `device.toml` | ✅ 能 |
| `skyward` 二进制 | ✅ 能（先 stop） |
| 字体 / `task_profiles.json` / MTP rc | ✅ 能 |
| `prop.default`、`init.rc` | ⚠️ 能改但语义在 init 阶段，重启服务不一定够 |
| 换 ramdisk 基座 / AVB footer / 分区布局 | ❌ 必须重打包刷入 |
| 内核、vendor 分区里的库 | ❌ 属原厂镜像 |

**tmpfs 的改动重启即失**——收敛后必须回写 `devices/<codename>.toml`
并重打包，否则下次刷机全部作废。

#### 8. 推荐迭代环

```
真机 adb ──► 改 toml / 换 binary ──► ctl.restart ──► 看界面与 dmesg
   ▲                                                    │
   └──── 收敛后：回写 devices/ ──► 重打包 ──► 刷一次 ◄──┘
```

### 6.5 P3 首次真机验证（风险从低到高）

1. 启动与显示（fbdev 机型先验后端；背光）
2. 触摸（PIN）+ 触摸唤醒
3. WLAN（MTK 可能跳过）
4. 震动（`si_haptic` 跳过）
5. **解密**（先 `skyward keys` 认不认服务；分层见 DECRYPTION.md）
6. 安装（zip / payload.bin）
7. 备份/恢复（先确认 `extm` 已跳过）、清除、终端、MTP
8. 双系统（仅 A/B）

失败 → 回 P0/P1 → 重打包 → 复测。机型差异一律进 device.toml。

### 6.6 P4 收尾

README 两语言机型表（🚧 → 正式）；平台增强项按 CONTRIBUTING.md 第 2 节
分层接入；跑 `cargo test --workspace` + 两个 clippy lane。

### 6.7 部署纪律与验证方法（begonia 一轮踩出来的）

**部署**（顺序重要）：

1. 电脑重打包：`skyward-pack recovery --stock … --binary … --config devices/<codename>.toml …`；
2. `fastboot flash recovery <img>` + `fastboot reboot recovery`；
3. **不要**用 `setprop ctl.stop/start recovery` 反复热重启：MTK 上端点重绑会让 USB 整个消失，
   只能长按电源恢复；确实要临时验证，先把镜像刷好，再用 `ctl.restart` 改 `setprop` 之类的小东西；
4. 改完**先手动跑一遍**再部署：`setprop ctl.stop recovery; /system/bin/recovery 2>&1 | tail`
   ——panic 只出现在 stderr，kmsg 里看不到（begonia 就是这样发现 `unreachable!` 崩溃循环的）。

**验证**：

| 手段 | 用途 |
| --- | --- |
| `cat /proc/$(pidof recovery)/task/*/wchan` | 卡死定位：`do_sys_poll` 正常；`futex_wait` = join/锁；`monitor_mtp_read` = MTP 线程等在驱动里 |
| `/skyward/run/recovery.log` + 代码里的 `kmsg` | 事实来源；传输层问题就加「收到/写出多少字节」的日志再刷一版 |
| 两端 `sha256sum` 对比 | 备份/恢复/刷写/MTP 传文件都以哈希为准，不看「看起来成功」 |
| `/proc/mtkfb` 的 `State=` | 显示是否真在出帧（`Alive` vs `Sleep`） |
| `sendevent` 注入 + 帧缓冲前后对比 | 触摸/按键链路是否打通（不用手点） |

**一条元经验**：遇到「某功能在社区那边是好的」时，**先把社区的源码取下来逐段对照**，
比按协议文档猜快一个数量级——begonia 的 MTP 卡了两个小时，读一遍社区 `kernel.rs`
（字节流、ioctl 号、`set_pending`）之后一次就修到能读写。

## 7. 上游缺口（issue 实测）

| 问题 | 影响面 | 修法 | 状态 |
| --- | --- | --- | --- |
| [#103](https://github.com/kirklin/skyward/issues/103) 备份 ~80% 报 `ENOKEY`：`/data/extm`（per-boot）未跳过 | **所有小米机型** | `data_skipped = ["extm"]`，建议进共享列表 | **已修**：`backup.rs` 的共享 `DATA_SKIPPED` 列表加入 `extm`（2026-12-18），各机型配置里的 `data_skipped` 可继续保留 |
| [#109](https://github.com/kirklin/skyward/issues/109) VINTF 写 `<hal>` 缺 `<version>`，servicemanager 视其不存在 | **全部机型** | `description.rs::offering()` 补 `<version>` | **已修**（2026-12-18）：`offering()` 对每个 AIDL hal 写 `<version>1</version>`；单测断言读回 version=1 |
| [#70](https://github.com/kirklin/skyward/issues/70) 无 `metadata_encryption=` 时打不开 `/data` | 关闭加密的 ROM | 无标记时跳过 dm-crypt 直接挂裸分区 | 0.5.2 已见裸分区分支，**需复核** |
| [#108](https://github.com/kirklin/skyward/issues/108) `pKMblob` 送 TEE 只得 `INVALID_KEY_BLOB` | 用 keystore2 容器的设备 | 起 keystore2 走 `IKeystoreService` | 待修 |
| [#109](https://github.com/kirklin/skyward/issues/109) `libbinder.so` 是 system 副本时应 SYST，上游填 RECO → SIGABRT | 用 system 副本的设备 | `[device]` 加字段（默认 reco）或运行时读 | 待设计 |
| [#109](https://github.com/kirklin/skyward/issues/109) 元数据加密判定：只有 `keydirectory=` + `latemount` | 部分 MTK | 判据改为「key 目录真有 `encrypted_key`」 | 待设计 |
| [#109](https://github.com/kirklin/skyward/issues/109) 子进程 stderr 进 `null`，密钥失败无日志 | 全部机型 | 写 `/skyward/run/<程序>.log` | 建议采纳 |
| [#109](https://github.com/kirklin/skyward/issues/109) `keys.rs` 要三件套齐；`relabel.rs` 因缺 odm 报错 | 无 odm 机型 | 「有几个读几个」 | 待修 |

优先级：`#103` → `#109` `<version>` → `#70` → 其余。

## 8. 风险与对策

| 风险 | 对策 |
| --- | --- |
| **改在 RAM 里的配置忘了写回仓库** | 收敛后回写 `devices/` 并重打包，否则下次刷机全丢 |
| 不读 Android 就直接抄配置 | 先走第 1 节；版本/布局不同则方案不同 |
| 社区/TWRP 结论与真机不符 | 真机验证后才进 device.toml，冲突以真机为准 |
| 分叉与上游版本漂移 | 抄前核对它基于的上游版本 |
| 以 TWRP 能否解密判断 Skyward | 路径不同，见 DECRYPTION.md |
| 按 Android 版本假设 KeyMint | `dandelion` 是 A16 却只有 Keymaster 4.0 |
| twrpdtgen 生成树与真机不符 | 只当骨架；分区以 OTA payload + 真机为准 |
| stock 版本与真机不一致 | SHA-256 拦下；失效换线刷包/镜像站 |
| 备份 ~80% 报 ENOKEY | `data_skipped` 补 `extm` |
| 无版本 `<hal>` 服务不可见 | 修 `offering()` |
| data 未加密打不开 | 修 #70（需复核） |
| MTK 显示 card0 是 GPU | 用 fbdev |
| MTK 无 fastboot 通道 | mtkclient（BROM） |
| MTK Wi-Fi / `si_haptic` | 先省掉对应配置段 |
| 无 recovery 分区直接打包失败 | `fragment` + vendor_boot 拆装 |
| 非 A/B 双系统不可用 | 已有 `polaris`/`dandelion` 实证 |
| TEE 节点 0600 静默失败 | `[[owners]]` + stderr 转日志 |
| 触摸 owners 不全 | `getevent`/`ls -l` 补全 |
| wlan_mac.bin 缺失 | `optional = true` |
| haptics 强度不适配 | 真机标定 |
| Windows 本地无法全量验证 | CI 或 Linux |
| 机型事实写进 crate | 违反仓库约束 |

## 9. 交付物

- `devices/<codename>.toml`（含出处注释；`data_skipped` 必含 `extm`）
- `target/skyward-<codename>.img` + zip（CI 出）
- README 两语言机型表更新
- 真机验证记录（每项通过/失败 + 日志片段）
- 平台增强项接线记录（fbdev / keymaster HIDL / bootimg legacy / vendor_boot 分片）
- 上游缺口修复 PR（按 7 节优先级）
- 社区事实核对清单
- 若公开分叉：`skyward-dada` 四件套（配置 + 镜像 + 脚本 + 回滚包）

### begonia（2026-12-18）对 §7 上游缺口的适用性复核

真机逐项核对，以下缺口对 begonia 不适用（不是待办）：

- **#70 无 `metadata_encryption=` 打不开 /data**：begonia 的 fstab 只有
  `fileencryption=aes-256-xts:aes-256-cts:v1`，无 `metadata_encryption=` / `keydirectory=`，
  本来就不走 metadata dm-crypt。0.5.2 的裸分区分支已通，DE/CE 全链真机验证。
- **#108 `pKMblob` keystore2 INVALID_KEY_BLOB**：begonia 是 keystore1 + Keymaster 4.0，
  PIN 1234 全链已通，不送 keystore2 容器，不受影响。
- **#109 `libbinder.so` system 副本 RECO→SIGABRT**：begonia 的 /system/lib64 与
  /vendor/lib64 均无 libbinder.so，不存在该副本场景。
- **#109 元数据加密判定 keydirectory+latemount**：begonia 无 metadata 加密。
- **#109 `keys.rs` 三件套 / `relabel.rs` 缺 odm 报错**：begonia 无 odm 分区；
  `relabel.rs::rule_files` 先查 `bases` 是否含该分区，odm 不在其中即跳过，不会报错。
  解密与 relabel 真机均正常。

真正修过的两条（#103 extm、#109 VINTF `<version>`）见上表状态列与提交
`5ccdcac`、`24324b0`。
