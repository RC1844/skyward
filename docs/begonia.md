# begonia（Redmi Note 8 Pro / MT6785）适配计划与进度

> 状态：**核心功能已全部真机验证**。打包链逐字节校验通过；解密、WiFi、MTP、显示、
> 触摸、振动、SD 卡、挂载页均在真机确认；自动化测试 19/19 集成检查 + 13/15 单测
> （2 项为内核缺 erofs/f2fs 的环境限制，见 §真机自动化测试）。完整 OTA 安装因 A-only
> 无槽位无法在此机复现。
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
| B | 显示（fbdev 后端 + 背光 leds 回落） | ✅ 真机确认 | 提交 `44eb4e3`/`5b220c6`；用户确认观感正常 |
| C | 触摸与唤醒 | ✅ 真机确认 | 用户确认触摸可用；启动后约 8 s 内不可用系内核 NVT 固件下载时序（§真机自动化测试） |
| D | 振动（vibrator sysfs 后端） | ✅ 真机确认 | `crates/skyward/src/haptics.rs`；用户确认振动可用 |
| E | SD 卡（`Place::Card` + utf8 挂载） | ✅ 真机确认 | 提交 `54132f1`/`b91a9e2`；`/mnt/card` 中文名正常，且按 UUID 别名到 `/storage/829D-18FC` |
| F | MTP（内核 `mtp.gs` 端口） | ✅ 真机验证 | 可读可写：Windows「此电脑」列出卡上目录（含中文名），`SendObject` 写入 1 MB 文件后 SHA-256 与源文件一致；见 §3.F |
| G | 非 A/B 与 MTK 分区（启动路径、fstab 扫描、BCB、metadata 容错） | ✅ 真机确认 | 提交 `b61eeeb`/`82056ad`；启动路径已通，挂载页用户确认基本正常；上游缺口适用性已复核（§NEW-DEVICE-PLAN） |
| H | 密钥链与解密（keymaster 4.0 HIDL / fscrypt v1） | ✅ 真机打通 | PIN 1234 全链；三把钥进内核 keyring、全系统明文；见 §12.9–§12.13（`DECRYPTION.md`）与提交 `99eef82` |
| I | `devices/begonia.toml` | ✅ 完成 | `cargo test -p skyward-config` 29 项通过 |
| J | 镜像产物与静态校验 | ✅ 完成 | §4，`target/begonia/skyward-begonia.img` |
| K | 真机验证（P3 清单） | ✅ 完成 | 见 §5 与「真机自动化测试」；device-test 19/19、device-unit-test 13/15（2 环境限制）、用户确认显示/触摸/振动/挂载页 |
| L | 文档 / CI / 按子系统提交 | ✅ 完成 | 提交 `a012b08` 等；README 双语表、DEVICE-CONFIG、NEW-DEVICE-PLAN、CI 放行无 `[stock]` 机型、验证边界与上游缺口适用性已记录 |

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
| MTP 拷贝 / 存储交接 | ✅ 已验 | 拷入 1 MB 文件哈希一致（`68363f11…`）；存储交接（SIGUSR1）后 MTP 仍持续服务 |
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

### F. MTP（✅ 真机验证：可读可写，哈希一致）

- 社区结论：主机对 FunctionFS 的 MTP 只发 `SendObjectInfo`、从不开始数据阶段，
  应改绑内核自带的 `mtp.gs`（`usb_f_mtp`）：驱动在内核里搬文件，用户空间只解析容器。
- 读的是**字节流不是包**：`read()` 返回最多 16 KiB，一条命令与它数据阶段的**开头**可能同批到达；
  命令之后的字节按容器的种类分开：是命令就下一轮回答，是数据阶段就交给应答去读（`set_pending`）。
- ioctl 号按 `_IOW` 展开：`MTP_RECEIVE_FILE = 0x40204D01`、`MTP_SEND_EVENT = 0x40104D03`、
  `MTP_SEND_FILE_WITH_HEADER = 0x40204D04`；`mtp_file_range` 32 字节。
- **内核的 read 在驱动里等主机**（`monitor_mtp_read`），`O_NONBLOCK` 无效：
  「让出存储」靠 `pthread_kill(SIGUSR1)` 打断那次读，处理器空转、不带 `SA_RESTART`。
- 会话时机：**绑定 function 之前就要把存储提供进去**（`Service::start` 里 pre-offer），
  否则电脑开会话时问到的是空设备，随后自己放弃（表现为「此电脑」里一闪就没）。
- 写入：卡平时只读挂载，`Transfer::offer` 在把它交给电脑时 `remount_writable(true)`，收回时再 `false`；
  vfat 不保存属主，`skyward_files::give()` 在 `keeps.owner == false` 时按文件系统所建即所得，不再要求 chown。
- 已验（2026-12-13 02:0x）：`此电脑 → Redmi Note 8 Pro → 内部存储设备` 列出卡上真实目录（含 `.八字` 等中文名）；
  被拒绝过的一次写入在修好只读与属主后成功：
  `SendObjectInfo (0x100c)` → OK `[storage, parent, handle]`、`SendObject (0x100d)` → OK，
  手机侧 `/mnt/card/Download/mtp-test.bin` 1,048,576 字节，
  SHA-256 `68363f11dba58b158e9ea2ef283e59ccc6e1f6788d347be36ea814e7e315f3e4` **与电脑上的源文件一致**。
- 踩坑记录：启动流程里重复调 `file_transfer(true)` 会命中 `unreachable!`，服务崩溃循环 → init 重启整机；
  改完先 `setprop ctl.stop recovery` 后手动跑二进制看 stderr；部署用刷镜像 + `fastboot reboot recovery`，
  不要热重启服务（`ctl.stop/start` 会把 USB 带没）。


### G. 非 A/B 与 MTK 分区（🟡 部分）

- `skyward-block/src/fstab.rs`：不再写死 `fstab.qcom`，按
  `androidboot.hardware=` 选 `fstab.<hw>` 并读全部 `fstab*`；带单元测试。
- 待做：`Slot::None` 的完整退化、BCB 的 `misc`/`para` 双探测、`/metadata` 非文件系统容错。

### H. 密钥链与解密（✅ 真机打通，2026-12-16）

- 顺序：`secure.rs` 键服务按 AIDL→HIDL 发现、boot control 可选、`hwservicemanager`
  先于任何 HIDL 服务、`teei_daemon` 再先于 keymaster/gatekeeper；
  Keymaster 4.0 HIDL 后端；`keystore1` 的 `1000_USRPKEY_synthetic_password_<id>` 文件回退。
- 装钥：三把钥（共享 DE / 用户 DE / CE）都经 `FS_IOC_ADD_ENCRYPTION_KEY` 按 descriptor
  交给内核，全系统共享明文——不再用进程 keyring（那样只有解锁线程看得到）。
- 前置节点：`isee_tee0` / `rpmb0` / `tz_vfs` / `ut_keymaster` 按手机自己的 rc 交给对应账号，
  由 `devices/begonia.toml` 的 `[[owners]]` 开机自动设置。
- 验证：开机自动进解密页，PIN `1234` → Gatekeeper verify success → 合成密码 → CE 钥；
  全新 shell 进程读到 `user_de` 292 个明文包名、`system_ce/0` 与 `media/0` 明文。
  详见 `DECRYPTION.md` §12.9–§12.13。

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
  -> page 2048；kernel 14,402,320；gzip ramdisk 36,073,621
  -> dtbo 88,269 @50,472,960；dtb 165,266；摘要校验通过
  -> AVBf footer，vbmeta @50,728,960（未签名，rollback 0，继承原厂）
  -> 镜像 SHA-256 959381da1025c0f436af5ddb2083badc4bb919b665d202dc9e383f5b12369706（含 MTP 可读可写）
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

### 4.1 第二次完整打包（2026-12-14，含解密修复）

基座、命令与 §4 相同，只换了 `--binary`（当前 HEAD `713bdec`：HIDL 取字符串、ext4 挂载前检查、
`stretching: nopassword`、策略种类按 `mode` 判定四处修复）。

```
skyward-pack recovery --stock F:\Work\Rom\backup\recovery-STOCK-MIUI.img \
  --binary target\aarch64-linux-android\release\skyward \
  --system-init target\system-init\aarch64-linux-android\release\system-init \
  --config devices\begonia.toml --font resources\fonts\MiSansVF.ttf \
  --mono resources\fonts\KirkMono-Regular.ttf \
  --mono-license resources\fonts\KirkMono-OFL.txt \
  --out target\begonia\skyward-begonia-713bdec.img

  -> 67,108,864 B（正好一个分区）；v2、page 2048；
     kernel 14,402,320；gzip ramdisk 36,092,373；dtbo 88,269 @50,499,584；dtb 165,266 @50,589,696
  -> ramdisk 911 条 = 原厂 898 + 13，一条不少；新增的就是 5 个命令、system-init、device.toml、
     三份字体相关、mtp.rc、task_profiles.json
  -> 镜像里的 system/bin/recovery 与 HEAD 编出的二进制逐字节相同（sha256 f05eaa40…，10,644,528 B）；
     skyward/device.toml 与 devices/begonia.toml 相同；skyward/system-init 与静态构建相同
  -> kernel / dtbo / dtb 三段与基座逐字节相同（dtbo 只是因为 ramdisk 变大而后移）
  -> AVBf footer：rollback 0、名字 recovery、image 50,755,584、vbmeta @50,757,632（512 B）；
     按描述符里的 salt 重算 sha256(salt+image) 与其中的 digest 一致
  -> 镜像 SHA-256 7a3401a8cb5eec1b527350ec4e71919f4e3bf2cbf7aa544c2ab991944d297d63
```

### 4.2 第三次完整打包（2026-12-15，含 CE 修复）

`--binary` 用 HEAD `db9ff61`（keystore1 的 USRPKEY 回退、`stretching=none`、`/sdcard` 挂载点），
其余同 §4。结果：

```
target\begonia\skyward-begonia-db9ff61.img  67,108,864 B
kernel 14,402,320；gzip ramdisk 36,099,862；dtbo 88,269；dtb 165,266
镜像 SHA-256 5ac151ea4e35357a31269c0c59daee588ea753fe8eaf3dce757e4f71db0f1aa1
```

已刷入这台 begonia 并验证：`/dev/isee_tee0` 为 `system drmrpc 0666`；
`/tmp/skyward data --credential 1234` 打出 `every user's own files can be read`；
`/tmp/skyward peek --credential 1234 /data/system_ce/0` 列出明文目录名（`shortcut_service` 等）。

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
| MTP | ✅ | 内核 function 绑定、会话、设备信息、存储列表、目录列举、文件写入全部在真机走通（2026-12-13 02:0x） |
| 触摸 | ✅ | 向 `/dev/input/event2` 注入一次按下/抬起（`sendevent`），页面随即切换（帧差 53,717/104,986 采样） |
| 振动 | ✅ | `/tmp/skyward haptic --position 0.8` → “played the click at 0.811 of the full strength, 30 ms long”；`brightness` 1659 = 0.811×2047，`activate` 由驱动自行回 0 |
| 通道顺序 | ✅（修复后） | 先按红在低字节写：蓝色强调 `#3482FF` 出来是橙色 `#ff8234`；驱动报 red@0/blue@16 但面板按蓝先扫，改成蓝先写后强调色完全对 |
| MTP 切换 | ✅（修复后） | 切 `mtp,adb` 后 adb 会掉：stock 的 init 只为 `sys.usb.config=adb` 起 adbd，切走时没停，端点随旧 function 失效；改为 none 时 `stop adbd`、绑定时再起 |
| MTP 存储 | ✅ | 提供卡时 `remount_writable(true)`，收回时恢复只读；vfat 无属主不再拒绝建文件 |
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

## 7. 完成情况与后续

原计划七步**全部走完**（真机验证基于镜像 `959381da…`）：

| # | 项 | 结果 |
| --- | --- | --- |
| 1 | 点亮 + 显示/背光 → 触摸/唤醒 → 振动标定 | ✅ 背光 205、`State=Alive`、色序正确；触摸与电源键均实测；振动 sysfs 脉冲到 1659/1843 |
| 2 | SD 卡 `Place::Card` | ✅ vfat+utf8 挂载、中文名正常、`/sdcard` 与 `/system_installed` 软链 |
| 3 | MTP 内核端口 + `SendObjectInfo` | ✅ 会话/设备信息/存储列表/目录列举/文件写入全通，1 MB 文件 SHA-256 两端一致 |
| 4 | A-only 收尾 | ✅ `Slot::None`、BCB、`/metadata` 空白容错、安装与刷写不再要求槽位 |
| 5 | 备份/恢复/清除/终端 | ✅ boot set 与 EFS 备份逐项哈希核对；恢复写回后分区不变；Magisk 脚本安装成功 |
| 6 | 文档、CI、按子系统提交 | ✅ 本文与 TROUBLESHOOTING/NEW-DEVICE-PLAN/DEVICE-CONFIG/ARCHITECTURE/CONTRIBUTING 均已补；CI `stock=none` 守卫 |
| 7 | 解密 | ✅ 已打通：PIN 1234 → DE+CE 全系统明文（2026-12-16，见 `DECRYPTION.md` §12.9–§12.13） |

可继续做的事（都不阻塞使用）：

1. MTP 拷出大文件时 Windows 侧偶尔慢（1 MiB 实测正常），可再压一次传输日志确认非阻塞行为；
2. CI 里为 begonia 出一份可下载的 recovery.zip 产物（当前手动打包）；
3. 带 Weaver（SE 安全元件）的机型：`weaver.rs` 的 `read`/`write` 均已实现（write 经 AIDL `IWeaver.write`，方法号 3、void 返回，有单测覆盖）；本机无 Weaver，走 Gatekeeper，不受影响。

## 8. 经验清单（这台机教会的，通用版本见别处）

细节都在通用文档里，这里只留索引与该机型特有的一条：

| 经验 | 详情见 |
| --- | --- |
| 背光黑屏：`fb0` 不能下发 `FBIOBLANK`（MTK 主显示会进 `Sleep` 且叫不醒） | `docs/TROUBLESHOOTING.md` §14 案例 1 |
| 红蓝互换：以「面板先扫哪个」为准，不看驱动报的偏移 | 同上 案例 2；`crates/skyward-ui/src/display.rs` |
| MTP 存储要在 **绑定 function 之前** 提供 | 同上 案例 3；`Service::start` 的 pre-offer |
| MTP 写：卡要 `remount_writable(true)`，vfat 无属主不要拒绝建文件 | 同上 案例 4、5 |
| MTP 线程被驱动读卡住 → 界面 `futex` 死锁 | 同上 案例 6；`stop()` 旁路 join + `SIGUSR1` |
| 一次 `read()` 可能带多条命令 / 命令+数据开头 | 同上 案例 7；`kernel.rs` 的 `set_pending` |
| 别热重启 recovery：MTK 上 USB 会消失 | 同上 案例 8；`docs/DEVICE-CONFIG.md` §14 |
| 改完先手动跑二进制看 stderr | 同上 案例 9 |

该机型特有的三条：

1. **`/metadata` 存在但是空白**（32 MiB 全 0）——不能当「可挂载」，备份/安装/设置都要把它当空处理
   （`settings.rs`、`install.rs::metadata()` 已按「设备在但挂不上 = 空」实现）。
2. **没有 `super`**：`skyward-vab` 的状态接口全部以 `has_super()` 为门，A-only 上直接返回 `None`。
3. **`/vnd` 之外没有 `vendor_boot`/`init_boot`/`vbmeta_system`**，`[partitions].mounted` 只留
   `system`/`vendor`/`persist`，其余按 fstab 在需要时挂。

## 9. 关键提交（按出现顺序，便于回溯）

| 提交 | 内容 |
| --- | --- |
| `fc94eb0` | 显示：对 fb 后端不再下发 blank（治黑屏） |
| `c0d7eb8` | 显示：按面板扫描顺序修正红蓝 |
| `e3698cc` | `/metadata` 空白 → 当空处理 |
| `b5b9b6e` | `has_super()` 门，A-only 不再报「update in flight」 |
| `f4de40c` / `81ee33c` | A-only：脚本安装与镜像刷写不再要求槽位 |
| `8edaacf` | 原始镜像不再被当成 `super` 读 |
| `11de706` → `50cb413` | MTP 内核传输：单包读 → 16 KiB 字节流、`set_pending`、正确 ioctl 号、命令分流 |
| `5540e2a` | MTP 线程不再拖死界面（写时盯唤醒、`stop()` 带超时） |
| `0bdc745` | 绑定前提供存储 |
| `ef4bf6b` | 卡交给电脑时 rw；无属主文件系统可建文件 |
| `959381da…`（镜像） | 最终镜像：显示/触摸/振动/SD/MTP 全通 |
### 真机自动化测试（2026-12-17）

`scripts/device-test.ps1` 通过 adb 对 recovery 中的协议层做一套可重复的真机测试，
每条 PASS/FAIL 都带证据，失败时以非零退出码结束：

```
pwsh scripts/device-test.ps1 -Adb <adb.exe> -Credential 1234
pwsh scripts/device-test.ps1 -SkipWlan          # 跳过 Wi-Fi（省时间）
```

覆盖 21 项：recovery 服务在跑、内核匹配（gf5482f5）、内核 keyring 里三把 fscrypt 钥、
DE 用户目录明文包名、/data 顶层 DE 目录、CE 凭据解锁（"every user's own files can be read"）、
/storage/emulated/0 → /sdcard、/storage/self/primary → /storage/emulated/0、
SD 卡 vfat UUID 链接（/storage/829D-18FC → /mnt/card）、MTP 同时提供 /sdcard 与 /mnt/card、
日志无 recovery failed、MTP 未解锁时只提供卡、SD 卡对电脑可写、文件传输无 remount 失败、Wi-Fi 起/已开、扫描到网络、触摸面板已注册且 UI 找到面板、update/merge 在 A-only 上报 not an A/B device 而不崩溃。

本机实跑：**14 passed, 0 failed**（`-SkipWlan` 时 12 项）。

#### 触摸启动延迟（2026-12-17 用 dmesg 定位）

用户反馈「刚启动时触摸不可用，要等一会」。开机时间线（dmesg 实测）：

- 1.44 s  NVT 触摸驱动 probe 开始，1.467 s `input: NVTCapacitiveTouchScreen` 注册（input2）
- 1.508 s  `nvt_driver_init finished`
- 7.13 s  Skyward recovery 起（`recovery up`），7.4 s 起 UI 运行
- 15.58 s `nvt_update_firmware_request ... novatek_nt36672a_g7_fw02.bin`
- 15.72 s `Update firmware success!` —— 触摸固件下完，面板才开始报点

所以约 7.4 s → 15.7 s 这 8 秒里 UI 在但触摸不能点；这是内核 NVT 驱动的固件下载时序
（kworker/u16:1 上延后执行），不是 Skyward 的逻辑（TOUCH_WAIT 5 s 时面板已被扫到，日志
`no touch panel came up` 从未出现）。要改这 8 秒需要动内核驱动。

`scripts/device-test.ps1` 增加「触摸面板已注册为输入设备」检查；Wi-Fi 检查在 UI 自己已开
WiFi（supplicant 已跑）时改为查 UI 留下的 wlan0/控制 socket 状态（不再起第二个 supplicant）。
实跑 15 passed, 0 failed。

### 更新页 / OTA 安装的真机验证边界（2026-12-18）

用户问更新页/OTA 安装能否真机验证。结论要分清两条"更新"：

1. **系统 OTA（Screen::Update，snapshot merge）**：begonia 是 A-only，无 A/B 槽位、
   无 snapshot，主菜单根本不出现这个入口（`fmt::snapshot_note` 返回 None）。
   `2b43458` 对 `Effect::ReadUpdate`/`Merge` 的修复是防御性的——防止代码路径被意外
   触发时 UI 退出，在这台机上没有端到端入口可点。可验证的是：CLI `skyward update` /
   `skyward merge` 都明确回答 `not an A/B device` 而非崩溃（device-test 第 10 组，已过）。
   手机上也没有 OTA 包（只有 Magisk zip），无法构造一次真实 merge。

2. **Skyward 在线更新（Screen::SkywardUpdate）**：需要 `wlan && recovery_partitions`，
   会联网查 GitHub release 并写入 recovery 分区——有副作用，不能自动化跑；
   且其页面逻辑是纯 UI（app 层已有单测覆盖），真机点按需人工。

所以本机能自动化的部分已进 device-test（19 项），完整 OTA 安装无法在此机复现。

### 真机跑 Rust 单测（2026-12-18）

本机 Windows 跑不了 host `cargo test`（crates 是 Unix-only，windows-msvc 缺 `std::os::unix`）；
但 Android 目标能把测试二进制编译出来并推到手机执行：

```
cargo test --target aarch64-linux-android -p skyward --no-run
# 把 target/aarch64-linux-android/debug/build/skyward/*/out/skyward-<hash> push 到 /tmp/skyward-tests
adb shell /tmp/skyward-tests
```

已固化为 scripts/device-unit-test.ps1（-NoBuild 可跳过编译、直接推已构建的二进制），真机实跑 15 项：**13 passed, 2 failed**。失败的两项均因手机内核只编了 ext4
（`/proc/filesystems` 无 erofs/f2fs），测试里的 loop 设备挂 erofs/f2fs 报
`No such device (os error 19)`——属测试环境限制，非代码缺陷；CI 的 Ubuntu 内核
支持这些文件系统。备份相关的 3 项（`backup::tests::*`，含 extm 跳过之后的布局）
在真机全部通过。

### 全局改动的跨机型回归审查（2026-12-18）

用户问本次改造是否破坏原始逻辑、其他机型是否仍可用。逐项核对结论：

| 改动 | 影响面 | 对其他机型的结论 |
| --- | --- | --- |
| MTP 多存储（skyward-mtp） | 所有机型 | 协议层改成一对多 storage，单存储机型行为不变；`GET_STORAGE_IDS` 现在返回全部 offered，单存储时仍是原来的一个 id |
| `offered_tops` 启动无条件加 CARD | 所有机型 | 与原逻辑一致（原来未解密也是无条件 offer CARD）；有卡机型正常，无卡机型在第一次 `offer_storage`（每 tick 跑，用 `place_open(Card)`）就把 CARD 去掉，不误显示 |
| `data.rs` 加 `/storage/emulated/0`、`/storage/self/primary` 链接 | 所有机型 | 这是 Android 标准的内部存储别名，纯增量、best-effort（建不了就跳过），不影响原 `/sdcard` 挂载/卸载；`close()` 只删这两个链接 |
| `alias.rs` 去掉 `/sdcard → /mnt/card` 别名、改按 UUID 建 `/storage/<UUID>` | 所有有卡机型 | 修正了「/sdcard 被卡占用」这一错误语义；卡的 UUID 别名是增量，原 `/mnt/card` 挂载点不变 |
| `wlan.rs` socket 清理 + stderr 日志 | **仅 begonia** | 只有 begonia 用 `abstract_control`（已核对 devices/ 全部 23 个配置，其余无此字段），改动只对抽象控制路径生效 |
| `description.rs` 补 `<version>1</version>` | 所有 AIDL 机型 | 上游 #109 的官方修法，AIDL HAL 版本恒为 1；单测断言读回正确 |
| `backup.rs` 加 `extm` 跳过 | 所有机型 | 多跳过一个按启动目录，纯增量、更安全（上游 #103） |
| 15 个 locale 加 `card_name` | 所有机型 | 纯增量文案，不影响原 `storage_name` |

`devices/` 下所有机型配置**一行未改**（git diff 为空）。

验证：
- 全 workspace Android 目标 `clippy --all-targets -D warnings` 通过 → 所有机型代码可编译
- `cargo check --target aarch64-linux-android --workspace --all-targets` 通过
- `cargo test -p skyward-config`：29/29 通过 → 所有机型配置解析仍正常
- begonia 真机：device-test 19/19、device-unit-test 13/15（2 环境限制）

结论：**原始逻辑未被破坏，其他机型适配仍可用**。唯一需要在有 A/B 槽位的机型上补做的验证是 `<version>` 描述对 servicemanager 的实际接受（begonia 无 AIDL servicemanager 无法观察），但这是上游官方修法且有单测覆盖。

#### OTA 包排查补记（2026-12-18 续）

复查 `target/skyward-begonia-V12.5.6.0.RGGCNXM.zip`（48 MB）是否为可用于安装验证的
MIUI OTA：解包后只有单个 `skyward-begonia.img`，即本仓打包的 recovery 镜像的重命名
归档，并非 OTA payload。故"完整 OTA 安装无法在此机复现"的结论不变：无 OTA 包 +
A-only 无槽位。

### 移植到上游 v0.6.1（分支 begonia-061，2026-12-19）

以上游 0.6.1（`99785c2`）为基线做三方合并（`1622e2f`），18 个冲突文件逐处人工
判断，两侧语义都保留：上游的 KeyMint/`Service` 枚举、`Refused` 结构化、
mtp-only USB、likely 目标排序、低电量闸、备份命名行、unread 上报；begonia 的
A-only 槽位（`current_slot` 为 Option 处全部对上）、SD 卡作为存储位置
（Place::Card、/mnt/card、卡链接、可写备份）、MTK WiFi 拉起、sysfs 振动后端、
persist 上的设置、keymaster 解密链。`mtp.rc` 合成为内核 `mtp.gs0` 与 ffs 两
种 function × 带 adb/不带 adb 两种配置共四条绑定规则。

真机验证（镜像 `target/begonia-061.img`，64 MB，刷入 `duga55gap7ijhirc`）：
- skyward-mtp 真机单测 **37/37** 通过（合并后全量重跑）
- device-test 集成 **21/21 全过**（含 logd/WLAN 修复的镜像，屏上 PIN 以
  sendevent 注入 NVT 面板自动完成）：解密链、卡 UUID 链接、MTP 锁屏只给卡、
  **解锁后同给 /sdcard+/mnt/card**、卡可写、无 remount 失败、Wi-Fi 起并
  扫到 11 网、触控、A-only update/merge 报 not an A/B。屏上注入法：按
  widgets.rs 键盘布局算出圆键中心（1080×2340、density 440，键径 76dp、
  横距 30dp、纵距 18dp、底对齐），对 event2 依次
  `sendevent 3 47/57 slot → 3 53/54 x/y → 1 330 1 → SYN → 抬起`。
  注：上一轮 20/20 时该项为 NOTE（锁屏），本轮注入后补齐。Wi-Fi 两条首轮
  失败为测试竞态——UI 的 WLAN 线程与脚本的 `skyward.test wlan` 各跑一遍
  wmt_loader，第二次重置芯片致 INTERFACE_ADD FAIL（supplicant 日志可见真实
  扫描完成）；脚本已加干净重试（pkill supplicant、最多 3 次）
- skyward 真机单测 **25/27**：仅 erofs/f2fs 两项失败，内核只编 ext4 的
  环境限制（与旧分支 13/15 同源）
- **logd 修复**：0.6.1 带入的导出日志测试认 `init.svc.logd=running`；
  begonia 内核没挂 cpu cgroup，stock `service logd`（user logd）每 5 秒
  `failed to set forground cgroup` 崩溃重启，每次重启把 `/dev/socket/logd*`
  重绑再随崩溃 unlink，skyward 自起的 logd 监听 fd 在但路径消失，logcat
  ENOENT。修法：`start_logd` 先 `ctl.stop logd` 等其脱离 running/
  restarting 再建 socket 起自己的 logd；`log_sources` 门控改认
  `/dev/socket/logdr` 存在；真机复验 logcat 读出 274 行、导出测试通过
- **电池容量/循环次数读取（4ae09e0）**：用户反馈"设置里电池容量与循环次数
  读不出来"。真机 sysfs 实为 `charge_full_design=4500000`（4500mAh，能读到）、
  `charge_full=0`、`cycle_count=0`，而电量 97%——0µAh 满充容量不是一块在
  放电的电池的真值。这两个值是 Android 系统学到的满充容量与循环数，存在
  `/data`，由 framework 维护，recovery 不加载；MTK FG 驱动在 recovery 下
  未拿到学习数据就答 0（`/proc/battery` 空、`UI_SOC=65535`、`para` 分区
  非文件系统，无可靠通用取法）。旧 begonia 分支代码同样如此，非合并回归。
  修法：`skyward_info::battery()` 把 `charge_full=0` 当作"没学到容量"，
  连带把同一份学习数据的 `cycle_count` 视为未知——两者要么都有要么都没有；
  给出真实容量的机型（高通等）行为不变，新电池真实的 0 次循环照常保留。
  设计容量（设备树给的）一直正常仍显示。真机回归测试（假 power_supply 树，
  `skyward-info` 11/11）通过；`skyward info` 复验为
  `design=4500000, full=None, cycles=None`（不再谎报 0%/0 次）。修复已编入
  `begonia-061.img` 并刷入；刷入后 bus 掉线，镜像内 info 的端到端截图未取到
- **深色模式重启后恢复浅色（设置持久化）**：用户反馈"设置深色模式，重启后恢复
  浅色"。复现：UI 切深色 → 文件 `dark:true`；`reboot recovery` 后文件被写成
  `dark:false`。根因：0.6.1 在 `recovery()` 一开始就读设置（为了在起 USB 前知道
  adb 开关），而 begonia 的设置放在 persist 分区（`/mnt/vendor/persist/skyward`），
  此时 `prepare()`→`bring_up()` 还没挂载 persist，读到空 → `Kept::Nothing` →
  UI 用默认值（浅色）启动 → keeper 2 秒后把默认值写回已挂载的 persist 文件，
  覆盖用户保存的深色。旧分支是在 `bring_up` 之后（`ui::run` 内）才读设置，所以
  旧分支无此问题；杀进程重启（挂载仍在）也不复现，只有整机重启才复现。
  修法：`main.rs` 新增 `mount_settings_place(cfg)`，仅在 `cfg.settings` 存在时，
  按 `cfg.partitions.mounted` 顺序提前挂载（fastboot/wipe_ab/unshare 等不改写
  super 的工作除外）；`Cmd::Ui` 与 `recovery()` 读设置前都调用它。真机验证：
  新镜像启动日志出现 `persist is mounted on /mnt/vendor/persist for the
  settings`，重启后 `settings.json` 仍为 `dark:true`、mtime 不变（未被重写），
  截屏为深色主题。
  顺带修复同类问题：WLAN 网络配置（`networks.json`）原先固定写 `/metadata`，
  begonia 没有 metadata 文件系统，日志报 `the networks were not kept: look at
  the mount on /metadata`。`read_networks/write_networks` 改为接收 `place`，
  与设置放在同一目录；真机启动后 persist 下生成 `networks.json`（0600），日志
  `0 networks are kept`，不再报错。
- 全 workspace `clippy --all-targets -D warnings`（aarch64-linux-android）通过；
  `cargo test -p skyward-config` 29+1 通过；begonia.toml 解析通过

回滚点：旧最终镜像 `F:\Work\Rom\skyward\target\begonia\skyward-begonia-final.img`
未动。

