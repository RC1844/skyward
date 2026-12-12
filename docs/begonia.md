# begonia（Redmi Note 8 Pro / MT6785）适配计划与进度

> 状态：**进行中**。打包链已通并逐字节校验；显示/振动/背光的平台代码已落地编译，等真机验证。
> 依据：[NEW-DEVICE-PLAN.md](NEW-DEVICE-PLAN.md) 的流程，加上社区已有适配作为蓝本：
> 社区 TWRP/SHRP 树（`twrp_redmi_begonia`、`twrp_redmi_begonia_ZyCromerZ`、
> `twrp_device_redmi_begonia_BitsAndBytes`）、社区 Skyward MTK 移植
> （`Simlalsy/skyward-dandelion`，基线 0.5.2）及其工程记录。
>
> 适配方式：设备事实全部重新采集；平台能力在 0.5.2 上按社区蓝本重写，**不搬运**
> 任何旧的 begonia 工作树；旧工作树只当「已知坑清单」。

## 1. 进度一览

| # | 工作包 | 状态 | 证据 |
| --- | --- | --- | --- |
| A | 引导镜像 v0–v2 与 gzip ramdisk、打包器 | ✅ 完成 | 提交 `6958cc1`；§4 的逐字段校验 |
| B | 显示（fbdev 后端 + 背光 leds 回落） | 🟡 后端已验、观感待确认 | 提交 `44eb4e3`/`5b220c6`；fb0 选中、帧已进可见窗口 |
| C | 触摸与唤醒 | ⬜ 待真机 | 内建 NVT 驱动直出，0.5.2 现成能力 |
| D | 振动（vibrator sysfs 后端） | 🟡 代码完、待真机 | `crates/skyward/src/haptics.rs`；sysfs 语义已实测（§5） |
| E | SD 卡（`Place::Card` + utf8 挂载） | 🟡 挂载与中文已验 | 提交 `54132f1`/`b91a9e2`；`/mnt/card` 列出 `.八字`、`文档` |
| F | MTP（内核 `mtp.gs` 端口） | 🟡 代码完、待真机 | 提交 `048f8c9`；内核 `usb_f_mtp` 已加载，`/dev/mtp_usb` 待建 |
| G | 非 A/B 与 MTK 分区（启动路径、fstab 扫描、BCB、metadata 容错） | 🟡 启动路径已通 | 提交 `b61eeeb`/`82056ad`；挂载页仍会报 not an A/B phone |
| H | 密钥链与解密（keymaster 4.0 HIDL / fscrypt v1） | ⬜ stretch | 不在本轮验收内 |
| I | `devices/begonia.toml` | ✅ 完成 | `cargo test -p skyward-config` 29 项通过 |
| J | 镜像产物与静态校验 | ✅ 完成 | §4，`target/begonia/skyward-begonia.img` |
| K | 真机验证（P3 清单） | 🟡 进行中（已刷一次镜像） | 见 §5，A-only/挂载/属性/显示/SD 中文已 ✅ |
| L | 文档 / CI / 按子系统提交 | 🟡 大部分完成 | 提交 `a012b08`；README 双语表、DEVICE-CONFIG、NEW-DEVICE-PLAN、CI 放行无 `[stock]` 机型 |

## 2. 这台机的事实（每条注明出处）

| 事实 | 值 | 出处 |
| --- | --- | --- |
| 身份 | `begonia` / Redmi Note 8 Pro / Redmi | `ro.product.device` |
| 版本 | Android 11 / `V12.5.6.0.RGGCNXM` | `ro.build.version.release` / `incremental` |
| 内核 | 4.14.186，非 GKI | `/proc/version` |
| A/B | 否（`slot_suffix` 空，无 boot control） | `getprop` |
| 引导头 | **v2**，page 2048，kernel 14,402,320，ramdisk 16,971,578（gzip），dtbo 88,269，dtb 165,266 | 解开原厂 `recovery.img` |
| 分区 | 独立 `recovery` 分区；`misc` 与 `para` **都存在** | `ls /dev/block/by-name` |
| 文件系统支持 | `vfat/msdos/sdfat/exfat/iso9660`；`CONFIG_NLS_UTF8=y`；`CONFIG_RD_GZIP=y` | `/proc/filesystems`、`/proc/config.gz` |
| 显示 | 无 `/dev/dri`；`/dev/graphics/fb0` = 1088×7104 virtual、stride 4352、32bpp、模式 1080×2340 | `adb` |
| 背光 | **无** `/sys/class/backlight`；走 `/sys/class/leds/lcd-backlight`（max 2047） | `adb` |
| 触摸 | `NVTCapacitiveTouchScreen` 在 `event2`，驱动内建（`/sys/module` 无触摸模块） | `adb` |
| 振动 | `/sys/class/leds/vibrator`（MT6360 LRA，max 2047，无 FF 设备）：`duration` 只写、`activate` 启动并由驱动自动清除、`brightness` 幅度 | `adb` 实测 |
| 密钥栈 | Keymaster 4.0 **HIDL**(beanpod) + Gatekeeper 1.0 HIDL + Microtrust teei | 原厂 ramdisk 的 `init.recovery.mt6785.rc` |
| 加密 | `/data` ext4 `fileencryption=aes-256-xts:aes-256-cts:v1`，无 `metadata_encryption` | 原厂 `recovery.fstab` |
| TEE 节点 | `/dev/teei_client|config|fp` 已是 `system:system 0660` | `ls -lZ` |
| fstab | `/vendor/etc/fstab.mt6785`（另有 `fstab.emmc`、`fstab.enableswap`） | `ls /vendor/etc` |
| MTP 拷贝 / 存储交接 | ⬜ 待验 | 内核 `mtp.gs` 与 SIGUSR1 让出均已实现 |
| 链接 | ramdisk 有 `system/bin/linker64` 与 `libc++.so` | 解开原厂 ramdisk |
| 原厂 recovery 摘要 | SHA-256 `822b64fa7dd66f56f0e814fce499e52b61f9e7af69563620ffb81b35ed058bc4` | 本地文件 |

## 3. 工作包明细

### A. 引导镜像与打包（✅ 已提交 `6958cc1`）

- `skyward-bootimg/src/image.rs`：`BootImage` 按 header 布局 v0/v1/v2；
  自行按 page 排布 kernel / ramdisk / second / recovery_dtbo / dtb，
  写回时重算 `recovery_dtbo_offset` 与旧式 SHA-1 摘要
  （`sha1(每段) + LE 长度`，缺段补 0 长度）。
- `skyward-bootimg/src/ramdisk.rs`：`Compression { Lz4Legacy, Gzip }`，
  decode 按魔数识别，encode 保持原格式（gzip 用 `flate2`，写在进程内、无时间戳）。
- `skyward-pack`：`list/repack/recovery` 全部走通；`skyward-programs` 与
  `rust-fs-*` 挪到 `cfg(unix)`，Windows 主机可编。
- 测试：v2 合成镜像 round-trip、页对齐、dtbo/dtb 位置、摘要规则、截断拒绝、v4 不回归。

### B. 显示（🟡 待真机）

- 新增 `crates/skyward-ui/src/display.rs`：`fb::FbSurface`（`FBIOGET_*`、
  mmap、按 `red.offset > blue.offset` 判 BGR、按 `stride` 写行、双缓冲 `FBIOPAN_DISPLAY`、
  blank 三态）+ `pub enum Display { Kms, Fb }`，`Display::open()` 先试 `/dev/dri/card0`，
  失败回退 `/dev/graphics/fb0`，两者皆无时把两条错误一起报出来。
- `crates/skyward/src/ui.rs`：`surface` 改为 `Display`；背光在原路径之外
  支持 `/sys/class/leds/lcd-backlight`（无 `/sys/class/backlight` 时）。
- 验收：满屏 1080×2340、无重影、息屏/亮屏正常、背光滑杆有效。

### C. 触摸

- 内建 NVT 驱动直出坐标，0.5.2 的 evdev 输入即可；`app/input.rs` 的
  「手指落下即唤醒」保留。等真机确认命中位置与唤醒。

### D. 振动（🟡 待真机）

- `skyward-config`：`Haptics.resonance` 变 `Option`，新增 `Haptics.sysfs`；
  校验「二者至少一个、路径绝对、强度区间不变」。
- `crates/skyward/src/haptics.rs`：`Backend { Evdev, Sysfs }`；sysfs 侧写
  `duration`（只写文件）、`brightness = share × max`、`activate = 1`，驱动自己停。
- 真机已确认的 sysfs 语义见 §5；**脉宽与强度尚未标定**。

### E. SD 卡（🟡 代码完、待真机）

- `skyward-block/src/card.rs`：按 `/sys/block/*/device/type == SD` 找卡（本机 `mmcblk0`，
  手机的 UFS 存储报另一种 kind，被略过；`mmcblk0boot0/1` 不是卡上的文件），
  与 USB 盘共用 `usb::drive_at` 的磁盘/分区扫描；空卡槽是 0 扇区磁盘，不当作卡。
- `skyward-ui`：`Place::Card` 与 `Removable`（原 `UsbDrive` 类型改名），
  文件管理、从卡安装、备份到卡、从卡恢复、设置里记住去向；
  `[card]`、`[place] card`、`[install] choose_on_card`、`[install.title] from_card`、
  `[installing]/[flash]/[backup.job]` 的「别拔卡」提示、`[choose]` 的空状态，
  15 个语言文件同步（zh-Hans/zh-Hant/ja/de/es/fr/ru 已翻译，其余暂用英文）。
- `skyward/src/ui.rs`：每秒查一次卡，见到就挂到 `/mnt/card`（只读，
  `vfat` 用 `utf8`、`exfat/ntfs3` 用 `iocharset=utf8`），备份/删除时临时改为可写。
- 待真机：中文名显示、从卡安装、备份到卡；以及「卡上 LFN 是否本来就坏了」的取证。

### F. MTP（🟡 会话与列举已通、拷贝待验）

- 社区结论：主机对 FunctionFS 的 MTP 只发 `SendObjectInfo`、从不开始数据阶段，
  应改绑内核自带的 `mtp.gs`（`usb_f_mtp`）：驱动在内核里搬文件，用户空间只解析容器。
- 读的是**字节流不是包**：`read()` 返回最多 16 KiB（`BULK`），一条命令与它数据阶段的**开头**
  可能在同一批里到；命令之后剩下的字节要留给数据阶段（`set_pending`），再按头部长度续读。
  这是照社区实现（`Simlalsy/skyward-dandelion` 的 `crates/skyward-mtp/src/kernel.rs`）对齐的。
- ioctl 号（`linux/usb/f_mtp.h` 的 `_IOW` 展开）：`MTP_RECEIVE_FILE = 0x40204D01`、
  `MTP_SEND_EVENT = 0x40104D03`、`MTP_SEND_FILE_WITH_HEADER = 0x40204D04`；
  `mtp_file_range` 32 字节（`fd`、`offset`、`length`、`command`、`transaction`）。
- 响应与数据集直接 `write()` 回节点；事件走 `MTP_SEND_EVENT`（`mtp_event` 16 字节）。
- `mtp.rc`：两个 function 都建，`sys.usb.mtp.ready` 时绑 `mtp.gs0`、
  `sys.usb.ffs.mtp.ready` 时绑 `ffs.mtp`；端口去 `none` 时 `stop adbd`，绑定时再起，
  adb 才不会因端点失效掉线。
- 存储交接：`offer()` 通过端口打开时拿到的那根 wake 管道通知线程，不再需要 `SIGUSR1`。
- 已验：Windows「此电脑」出现 `Redmi Note 8 Pro` → `内部存储设备`（= SD 卡），
  列出 `.八字`/`Alarms`/`DCIM` 等，中文名正常；`OpenSession`/`GetDeviceInfo`/
  `GetStorageIDs`/`GetObjectHandles` 全通。
- **待验**：拷入 `SendObjectInfo`/`SendObject` 与拷出 `GetObject`（本轮协议刚对齐社区，
  下一步就是这两条），以及 MTP 服务期间开始安装/备份时存储能让回来。
- 踩坑记录：启动流程里重复调 `file_transfer(true)` 会命中 `unreachable!`，服务崩溃循环
- **本轮卡点（2026-12-13 01:2x）**：Windows 在 `GetObjectPropsSupported (0x9801)` 连问 9 个格式后**不再发任何命令**，
  12 秒后让出 function；其后从未出现 `GetStorageIDs (0x1004)`/`GetObjectHandles (0x1007)`。
  已排除：属性列表内容（空列表同样卡）、应答码（回 `OPERATION_NOT_SUPPORTED` 同样卡）、数据集走 ioctl（反而发不出去）。
  已确认可用：`OpenSession`/`GetDeviceInfo`（393 字节）`/SetDevicePropValue`（读到 107 字节数据）`/GetDevicePropDesc (0x1014)`。
  下一步方向：抓一次 Windows 侧 WPD 的 MTP 报文（USB 抓包或 ETW），或对照 AOSP `MtpServer` 在 props burst 之后期待的交互。
  → init 重启整机；改完先 `setprop ctl.stop recovery` 后手动跑二进制看 stderr 再部署。


  ramdisk 里的正式路径记为「待一次刷机确认」。

### G. 非 A/B 与 MTK 分区（🟡 部分）

- `skyward-block/src/fstab.rs`：不再写死 `fstab.qcom`，按
  `androidboot.hardware=` 选 `fstab.<hw>` 并读全部 `fstab*`；带单元测试。
- 待做：`Slot::None` 的完整退化、BCB 的 `misc`/`para` 双探测、`/metadata` 非文件系统容错。

### H. 密钥链与解密（⬜ stretch，不阻塞本轮）

- 顺序：`secure.rs` 键服务按 AIDL→HIDL 发现、boot control 可选、`hwservicemanager`
  先于任何 HIDL 服务、`teei_daemon` 再先于 keymaster/gatekeeper；
  Keymaster 4.0 HIDL 后端；fscrypt v1（与 vold 一致：双重 SHA512 取前 8 字节、
  `struct fscrypt_key` 72 字节、session keyring、三前缀）；`keystore2` alias 按 BLOB 绑。
- 风险：社区 TWRP 树明说「不能解密 /data」，不承诺打通。

### I. `devices/begonia.toml`（✅）

- 全部字段带出处注释；`[haptics].sysfs`；`[partitions].mounted = ["system","vendor","persist"]`（挂载点以 fstab 为准，system 旁挂到 `/mnt/system`）；
  `[backup].efs` 只留身份与校准类：`nvram`/`nvdata`/`nvcfg`/`persist`（bootloader、tee、modem 镜像、协处理器、dtbo 属固件，原厂包里有，不进备份）；
  `data_skipped` 含 `extm`（上游 #103）。
- 无 `[wlan]`（conninfra 不在 recovery 内核）、无 `[touch]`（直出）、
  无 `[stock]`（MIUI 12.5 是 block-based 包，不含 recovery 镜像）——理由都写在注释里。

### J. 产物与静态校验（✅）

见 §4。

### K. 真机验证（⬜）

见 §5 的清单；不刷机，只 `adb push` 二进制与配置，必要时用 configfs 模拟 init 的动作。

### L. 文档 / CI / 提交

- 本文；`devices/begonia.toml` 的注释即设备事实文档。
- 待做：README 双语机型表、`docs/DEVICE-CONFIG.md` 新字段、`NEW-DEVICE-PLAN` 状态表、
  CI 对无 `[stock]` 机型输出 `stock=none` 并跳过（不打红矩阵）。

## 4. 打包与静态校验记录

```
# 原厂基座
stock = F:\Work\Rom\backup\recovery-STOCK-MIUI.img   (67,108,864 B, v2, page 2048)
sha256 822b64fa7dd66f56f0e814fce499e52b61f9e7af69563620ffb81b35ed058bc4

# 1) 只重建 ramdisk，验证布局与摘要
skyward-pack repack <stock> target\begonia\repack.img
  -> 31,571,968 B；dtbo 偏移重算到 31,315,968（= ramdisk 末尾按页对齐）
  -> header 摘要 4537f32399bef93ef1b02a8db0b5a08afb401434，与独立按
     「每段 SHA-1 + 每段 LE u32 长度」算出的值一致；尾部 12 字节为 0

# 2) 完整镜像
skyward-pack recovery --stock <stock> \
  --binary target\aarch64-linux-android\release\skyward \
  --system-init target\system-init\aarch64-linux-android\release\system-init \
  --config devices\begonia.toml --font resources\fonts\MiSansVF.ttf \
  --mono resources\fonts\KirkMono-Regular.ttf \
  --mono-license resources\fonts\KirkMono-OFL.txt \
  --out target\begonia\skyward-begonia.img
  -> 67,108,864 B（正好一个分区）
  -> page 2048；kernel 14,402,320；gzip ramdisk 36,070,612
  -> dtbo 88,269 @50,472,960；dtb 165,266；摘要校验通过
  -> AVBf footer，vbmeta @50,728,960（未签名，rollback 0，继承原厂）
  -> 镜像 SHA-256 b2bf400a7a7f3ac63828170cececfe34d664a31f0b9d0efdcd472358d787791e
  -> ramdisk 内：system/bin/recovery 10,552,904；skyward/system-init 1,098,840；
     skyward/device.toml 6,149；MiSansVF.ttf 20,093,424；skyward-mtp.rc

# 3) 别名软链（真机验证）
  -> /system_installed -> /mnt/system（log: `system is also named at /system_installed`；`/system_installed/system/build.prop` 可读）
  -> /sdcard -> /mnt/card（`ls /sdcard` 列出卡上的 Alarms/Android/DCIM…）

# 4) 静态复核（不刷机时能做到的最强验证）
  -> ramdisk：原厂 898 条一条不少；只有 `prop.default` 与 `system/bin/recovery` 变了；
     新增 13 条（5 个命令软链、system-init、device.toml、三份字体相关、mtp.rc、task_profiles.json）
  -> 镜像里的 `skyward/device.toml` 与仓内 `devices/begonia.toml` 逐字节相同
  -> 镜像里的 `system/bin/recovery` 与 `target/aarch64-linux-android/release/skyward` 逐字节相同；
     `skyward/system-init` 同理
  -> AVB：vbmeta 算法 NONE、rollback 0；HASH 描述符 name=recovery、算法 sha256、覆盖 50,728,960 字节；
     按描述符重算 sha256(salt+image) 与其中的摘要一致（bootloader 就是这样核的）
  -> zip：`target/skyward-begonia-V12.5.6.0.RGGCNXM.zip`（50,319,558 B）
```

## 5. 真机验证记录

> **2026-12-12 08:00 首次刷机验证（fastboot flash recovery，镜像 `c025b8bd…`）**
> 新镜像启动成功：`begonia 0.5.2 recovery up`，A-only 启动路径走通。

| 项目 | 结果 | 证据 |
| --- | --- | --- |
| A-only 启动 | ✅ | `not an A/B phone: its own partitions are used as its table has them` |
| 分区挂载 | ✅ | `system is mounted on /mnt/system`、`vendor is mounted on /vendor`、`persist is mounted on /mnt/vendor/persist` |
| 已安装系统属性 | ✅ | `ro.build.version.release is the installed system's 11`、`security_patch 2022-04-01` |
| 显示后端选择 | ✅ | `display /dev/graphics/fb0: 1080x2340 … 4352 bytes a row, 32 bits a pixel … red first` |
| 画面进到可见窗口 | ✅（修复后） | 原先帧写在第二块缓冲、面板窗口在 0 行 → 黑屏；改成写到驱动当前窗口后，帧缓冲第 0 段约 10 MB 非零、每一带都有内容 |
| SD 卡挂载 | ✅ | `card mmcblk0p1 shown at /mnt/card as vfat` |
| SD 卡中文名 | ✅ | `ls /mnt/card` 直接列出 `.八字`、`文档`、`AOA - 심쿵해 (怦然心动 )` |
| 卡在重进服务后仍在 | ✅ | `card is shown still at /mnt/card`（不再 EBUSY） |
| MTP | 🟡 | 内核 function 被绑定过；但 `offer_storage` 要求 /data 已打开，而解密未做 → 没有可提供的存储；另 MTP 线程遇到 ECANCELED 会退出 |
| 触摸 | ✅ | 向 `/dev/input/event2` 注入一次按下/抬起（`sendevent`），页面随即切换（帧差 53,717/104,986 采样） |
| 振动 | ✅ | `/tmp/skyward haptic --position 0.8` → “played the click at 0.811 of the full strength, 30 ms long”；`brightness` 1659 = 0.811×2047，`activate` 由驱动自行回 0 |
| 通道顺序 | ✅（修复后） | 先按红在低字节写：蓝色强调 `#3482FF` 出来是橙色 `#ff8234`；驱动报 red@0/blue@16 但面板按蓝先扫，改成蓝先写后强调色完全对 |
| MTP 切换 | ✅（修复后） | 切 `mtp,adb` 后 adb 会掉：stock 的 init 只为 `sys.usb.config=adb` 起 adbd，切走时没停，端点随旧 function 失效；改为 none 时 `stop adbd`、绑定时再起 |
| MTP 存储 | 🟡 代码就绪 | /data 未打开时提供 `/mnt/card`，打开后切回内部存储（`daf2b49`） |
| 黑屏根因 | ✅ 已定位并修复 | `FBIOBLANK(POWERDOWN)` 把 MTK primary display 置 `State=Sleep`，之后 `UNBLANK` 不恢复 → 背光亮、内容全黑；`/proc/mtkfb` 可读 `State`；改为 fbdev 永不 blank（`fc94eb0`） |
| 熄屏/唤醒 | ✅（修复后） | 电源键关屏：背光 0、`State=Alive`；再按一次：背光 205、画面完整保留（白卡带 396-830 / 864-1628 / 1662-2274） |
| 唤醒 | ✅（修复后） | 熄屏 90 s 后注入一次触摸，背光 0→205、画面恢复；电源键同样能点亮（注入 `KEY_POWER` 到 event1 已验证） |
| 备份（boot set） | ✅ | `/mnt/card/Skyward/backups/20261212-154000`：boot 64 MiB `3726e14a…`、dtbo 32 MiB、vbmeta 8 MiB、recovery 64 MiB `ea0eb283…`（= 镜像 SHA-256），与分区实测一致 |
| 备份（EFS/数据类） | ✅ | `20261212-154614`：nvram/nvdata/nvcfg/persist 压缩后共约 1.9 MB（原 230 MiB）；LZ4 解压后长度与 SHA-256 逐项对上（`706a240a…`/`63790460…`/`d512f0fb…`/`73c5ee7b…`） |
| 恢复 | ✅ | 从 `20261212-154000` 恢复 boot set：日志 `restored boot/dtbo/vbmeta/recovery`、`backup restored, all but []`；恢复后四个分区 SHA-256 与恢复前逐项一致（`3726e14a…`/`12686773…`/`ea87f1f7…`/`ea0eb283…`） |
| 重启/开机自启 | ✅ | 恢复后从 `fastboot reboot recovery` 冷启动：`begonia 0.5.2 recovery up`（7.09 s）、`State=Alive`、背光 205、`/mnt/system`+`/vendor`+`/mnt/vendor/persist`+`/mnt/card` 全挂上；跑的是备份里那版镜像（md5 `b1dd6c2b…`），说明恢复写回的镜像可引导 |
| 开机重建软链 | ✅ | 换上当前构建后：日志 `system is also named at /system_installed`，`/system_installed -> /mnt/system`、`/sdcard -> /mnt/card`，`ls /sdcard` 列出卡上的 Alarms/Android/Audiobooks |
| 安装（脚本 zip） | ✅ | Magisk_29.0.zip 安装完成：`install: Ran { wipe_cache: false }`，`boot` 分区由 `3726e14a…` 变为 `9c414f55…`（Magisk 改写 ramdisk）|
| 刷写镜像（raw `.img`） | ✅ | 安装页选 `TWRP_begonia_3.7.0_MIUI12.5.img` → 目标 `recovery`：写完后 `recovery` 分区 SHA-256 = `0873660ae58f9c17…`，与卡上文件逐字节一致；随后把 Skyward 写回 |

> 踩坑：`/system/bin/recovery <子命令>` 会按 argv[0] 当成「启动 recovery 服务」，
> 结果是第二个实例抢 fb/input 并 panic，机器从 USB 掉了。跑 CLI 要先把二进制放成
> `/tmp/skyward`，再 `/tmp/skyward haptic …`。


## 6. 继承自社区的关键结论

1. **MTP**：主机对 FunctionFS 的 MTP 只发 `SendObjectInfo`、从不开始数据阶段；
   应改绑内核自带 `mtp.gs`（`usb_f_mtp`），由内核搬数据，用户空间只解析容器。
2. **显示**：MTK 4.14 内核无 DRM，`/dev/dri/card0` 不存在（dandelion 上那是 GPU），
   必须走 fbdev；fb0 的 `yres_virtual` 常是整数倍，按 `yres` 步进 pan。
3. **bootimg v2**：布局要自己排（含 dtbo/dtb），摘要要按段重算，否则 bootloader 可能拒。
4. **gzip ramdisk**：这类机的内核常只带 `CONFIG_RD_GZIP`，ramdisk 要保持 gzip。
5. **链接**：dandelion 的原厂 ramdisk 没有 `linker64`，必须静态链接；
   **begonia 有 `linker64`，不需要静态**（已核对原厂 ramdisk）。
6. **A-only**：`Slot::None`、BCB 容错、`/metadata` 挂载失败不阻断。
7. **解密**：`pKMblob` 是 keystore2 `km_compat` 的 8 字节标记；FBE v1 加钥要与
   vold 完全一致（描述符、payload、keyring、三前缀）。属于 stretch。

## 7. 后续顺序

1. 真机点亮 → 推新二进制 + 新配置 → 显示/背光 → 触摸/唤醒 → 振动标定。
2. SD 卡（先取证卡上 LFN，再实现 `Place::Card`）。
3. MTP 内核端口 + `SEND_OBJECT_INFO` 修复。
4. A-only 收尾（Slot::None、BCB `para`、`/metadata` 容错）。
5. 备份/恢复/清除/终端复测（确认 `extm` 跳过）。
6. 文档、CI、按子系统提交；出 zip。
7. 视时间做解密（stretch）。
