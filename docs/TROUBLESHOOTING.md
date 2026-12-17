# 故障排查与救砖

> 按「症状 → 先看什么 → 通常是什么」组织。所有条目都对应仓库代码或社区
> issue 里的实证，不是猜的。解密相关的深入排查在
> [DECRYPTION.md](DECRYPTION.md) 第 6 节。

## 0. 先跑这五条

```sh
adb devices                          # 有没有连上
adb shell getprop init.svc.recovery  # 服务在不在跑（running/stopped/restarting）
adb shell dmesg | grep -i skyward    # Skyward 自己的日志都走 kmsg
adb shell ls /dev/block/by-name      # 分区名对不对（misc 还是 para）
adb shell ln -sf /system/bin/recovery /system/bin/skyward \
  && adb shell skyward keys          # 密钥程序认不认得出来（只打印不执行）
```

前三条能定位 80% 的问题：连不上 / 服务没起 / 起来但报错。

## 1. 刷之前先搭好安全网

刷机的风险不是"刷坏分区"，而是"进不去 fastboot 之后没有恢复手段"。动手前确认：

| 准备 | 怎么确认 |
| --- | --- |
| 能进 fastboot | `adb reboot bootloader` 后 `fastboot devices` 有回显 |
| 能进 EDL/9008（高通） | 了解按键组合；或 `adb reboot edl`（Skyward 支持，见 `skyward reboot edl`） |
| 有原厂线刷包 | 从 XiaomiROM.com / mirom 等取**与当前版本相同**的包，留着救砖 |
| 记下当前版本号 | `getprop ro.mi.os.version.incremental`，救砖要刷回同版本或更高 |
| 知道 anti-rollback 风险 | **不要**随便刷低版本线刷包，某些机型会直接变砖 |

> 解锁 bootloader 会清空数据，这一步要在动手之前完成，并做好数据备份。

## 2. 救砖

按「还能进什么」分三档：

| 还能进 | 手段 |
| --- | --- |
| **系统** | 什么都不用做，改配置重启服务即可（NEW-DEVICE-PLAN.md 6.4） |
| **fastboot** | `fastboot flash recovery <原厂 recovery.img>`；要回到原厂系统就刷线刷包里的 boot/vbmeta |
| **recovery（Skyward 或原厂）** | 卡刷原厂完整包 |
| **什么都进不去** | 高通：EDL（9008）用官方工具刷线刷包；MTK：BROM + [mtkclient](https://github.com/bkerler/mtkclient) |

几条实战注意：

- **刷回原厂 recovery 后仍可能"刷了但进不去"**：某些机型的 bootloader 会在正常开机时
  把 recovery 覆盖回原厂（因为签名/AVB 不符）。这时要同时处理 vbmeta 校验
  （原厂线刷包里的 `vbmeta.img`）。
- **A/B 机型**：确认刷的是当前槽位（`fastboot getvar current-slot`）；
  刷错槽位只是"没生效"，不是砖。
- **不要用 `fastboot flash boot` 去试 recovery**：把 recovery 镜像刷进 boot 分区
  会在下次正常开机时黑屏。
- 小米的 EDL 需要授权账号（部分机型）；社区手段不保证可用，别把它当唯一退路。

## 3. 启动类

| 症状 | 先看 | 通常是 |
| --- | --- | --- |
| 刷完重启直接进系统，没有 recovery | `adb reboot recovery` 再试；`fastboot getvar current-slot` | 刷错槽位 / 被系统覆盖回原厂 / recovery-as-boot 机型刷错分区 |
| 卡在厂商 logo | `dmesg`（如果能进）或串口 | 内核/ramdisk 与分区不匹配（比如把 vendor_boot 的内容刷进了 boot） |
| 黑屏但能 adb | `adb shell` 能进就说明 init 与服务都起来了 | 显示后端选错（见 4） |
| 服务反复退出 | `dmesg \| grep -i skyward`；`getprop init.svc.recovery` | 见下三条 |
| 服务退出且报 `no input device takes force-feedback effects` | — | **`[haptics]` 与马达驱动不匹配**：先整段删掉 `[haptics]` 验证（issue #66 实证） |
| 服务退出、无任何输出 | `dmesg`；密钥/触摸程序是否缺库 | 缺库（如 `libvndksupport.so`，issue #64）→ 用 `[libraries]` 补 |
| 服务起但界面卡在锁屏 | `skyward keys` | 解密链路问题（见 7） |

> 服务反复退出的通用手法：**先删可疑段**（`[haptics]`、`[wlan]`、`[[service]]`），
> 一次只删一个，确认是哪个段导致的。这是最快定位法。

## 4. 显示

| 症状 | 原因 | 处理 |
| --- | --- | --- |
| 全黑 | 后端选错：MTK 上 `/dev/dri/card0` 可能是 **PowerVR GPU**，不是显示控制器 | 用 fbdev（`/dev/graphics/fb0`）；`skyward kms` 列一下 connector 确认 |
| 有画面但颜色反（红蓝互换） | fbdev 需要 BGR 交换 | 后端里做 BGR 交换 |
| 画面偏色 / 红色变蓝 | SPR 子像素渲染参数与该面板不符 | KMS 后端的 SPR 配置（见 `surface.rs`） |
| 无背光 | 背光不在 `/sys/class/backlight` | MTK 常在 `/sys/class/leds/lcd-backlight`，需双路径 |
| 画面只显示一部分 / 花屏 | 分辨率或 stride 不对 | 校验 `[display]` 宽高与面板实际；`skyward capture` 存屏对照 |
| 页面圆角怪 | `corner_radius` 填错 | 从原厂 framework 资源取真实值 |

## 5. 触摸

| 症状 | 先看 | 通常是 |
| --- | --- | --- |
| 完全无触摸 | `adb shell getevent -l` 有没有事件 | 输入设备没起 → `[modules].load` 缺触摸驱动 |
| 有事件但界面无反应 | `getevent` 里的设备名 | 事件被别的输入设备抢了（`TW_INPUT_BLACKLIST` 的线索思路） |
| 坐标错位 | `getevent` 的绝对值范围 | `[display]` 宽高与面板不符 |
| raw-frame 型机型无触摸 | 触摸服务有没有在跑（`[[service]]` touch_report/touchsensor） | owners 清单不全 → 服务打不开节点，静默失败 |
| 触摸起了但"点了没反应" | `dmesg` | 触摸节点权限不对（`[[owners]]` 的 user/group/mode） |
| 触摸唤醒（双击/单击）无效 | — | 触摸服务未起或驱动未配置唤醒 |

## 6. WLAN

| 症状 | 先看 | 通常是 |
| --- | --- | --- |
| `wlan0` 不存在 | `ls /sys/class/net`；`dmesg \| grep -i cnss` | 驱动没加载（`[modules].modules`）/ 没写 `fs_ready` |
| 驱动加载失败 | `dmesg` | 固件找不到 → `[wlan].firmware` 的 name/path 与驱动要的不一致 |
| `wlan0` 有但不扫描 | `adb shell skyward service android.hardware.wifi.supplicant.ISupplicant/default` | supplicant 没注册（缺库、服务名不对） |
| 连上但不通网 | `[wlan].probe` | probe 必须 `http://`（配置校验会拦 `https`）；门户网络会拦 204 |
| MTK 机型完全没有 wlan | — | `lapis` 实测：Gen4M/conninfra 无 cnss2，需改 `lk` → 先省掉 `[wlan]` |

## 7. 解密

完整链路与失败模式见 [DECRYPTION.md](DECRYPTION.md) 第 6 节。这里只给入口：

```sh
adb shell skyward keys                    # 认不认得出密钥程序
adb shell skyward service android.hardware.security.keymint.IKeyMintDevice/default
adb shell ls -l /dev/tee0                 # 常见 root:root 0600 → 需 [[owners]]
adb shell dmesg | grep -iE 'keymint|gatekeeper|weaver|skyward'
```

三条最常见的根因：

1. **`/dev/tee0` 权限**：密钥程序以 system 跑却打不开 `0600` 的节点 →
   `[[owners]]` 放开（issue #109 实证）。
2. **缺库**：密钥程序起不来，表现为"退出 255、三个流都没有内容"→ `[libraries]`。
3. **密钥容器不认**：`pKMblob` 是 keystore2 容器，直接喂 TEE 只会
   `INVALID_KEY_BLOB` → 需 `IKeystoreService`（尚未实现，issue #108）。

## 8. 安装

| 症状 | 原因 |
| --- | --- |
| "认不出这个包" | 用 `skyward identify <file>` 看它当作什么；zip/payload/sparse 判据见 `skyward-install` |
| 写入失败、提示分区不存在 | 逻辑分区名不对（super 里没有）/ 该分区在两个槽位都要有 |
| AVB 校验不过 | 需要 `avbctl` 关验证（安装脚本里可用），或 off-by-one 的 rollback index |
| 刷完起不来 | 检查是不是把 vendor 侧镜像刷进了 boot；super 未合并完成时不要刷 super |

## 9. 备份 / 清除

| 症状 | 原因 | 处理 |
| --- | --- | --- |
| 备份到 ~80% 报 `ENOKEY (os error 126)` | `/data/extm` 是按启动（per-boot）目录，密钥从不加载 | `extm` 已进共享跳过列表（2026-12-18 起不需配置；`[backup].data_skipped = ["extm"]` 仍可保留）（issue #103） |
| 备份一开始就失败，提示未整盘加密 | data 未加密的机型 | 见 issue #70（0.5.2 已有裸分区分支，需复核） |
| 格式化 data 失败 | `/metadata` 在 recovery 里是只读（部分 MTK） | 暂不可行（`lapis` 实证） |
| 清除后开机卡 | 清掉了 secure world 需要的目录 | 检查 `[wipe].logs` 是否误伤 |

## 10. 双系统

| 症状 | 原因 |
| --- | --- |
| 报 `not an A/B phone` | 非 A/B 机型不支持 |
| 切换后进不去 | `init_boot` 里的 system-init 没写对，或 data area 文件损坏 |
| 装第二系统时空间不足 | data 剩余空间不够 rootfs |

## 11. adb / MTP

| 症状 | 原因 |
| --- | --- |
| `adb devices` 空的 | 数据线/驱动；`ro.adb.secure=0` 已由打包写入，一般不需要授权弹窗 |
| `adb: device unauthorized` | 说明 `prop.default` 没生效（镜像不是 Skyward 打的） |
| 推送文件报 `Text file busy` | 目标是正在运行的程序 → 先 `setprop ctl.stop recovery` |
| MTP 看不到设备 | MTP 的 rc 与 USB 功能没起（`system/etc/init/skyward-mtp.rc`）；重启服务 |
| MTP 可见但传不了 | 目标目录权限；或用 `adb push` 绕过 |
| MTP 在「此电脑」里**一闪就没** | 电脑开 MTP 会话时存储还没提供（空设备）→ 见 §14 案例 3 |
| MTP 能看不能写 | 存储只读挂载，或目标文件系统不保存属主 → 见 §14 案例 4、5 |
| 开文件传输后**界面卡死**、触摸无响应 | MTP 线程阻塞在内核读里，UI 在 `join` 它 → 见 §14 案例 6 |
| 切 `mtp,adb` 后 adb 掉线几十秒 | 端点重新绑定期间 adbd 掉；`mtp.rc` 里的 `none` 分支不要 `stop adbd` |

## 12. 报问题时该给什么

按这个清单给，别人能一次看懂：

1. 机型 + codename + 系统版本（`getprop ro.mi.os.version.incremental`）
2. 镜像来源（CI 构建 / 自己打的 / 哪个分叉），以及 `devices/<codename>.toml`
3. `dmesg | grep -i skyward` 的相关行（**完整报错行，不要截断**）
4. `getprop init.svc.recovery`
5. 复现步骤：改了哪一段配置 / 刷了什么包
6. 如果涉及解密：`skyward keys` 的输出、`ls -l /dev/tee0`、fstab 里 `/data` 那一行

## 13. 一个通用原则

**一次只改一个变量。** 显示不对就别同时动触摸；解密失败就别同时换密钥栈。
Skyward 的配置是分段的，删段/加段是最高效的二分法。配合
`adb shell setprop ctl.restart recovery` 可以几十秒一轮——**但先看 §14 案例 8**：
在 MTK 机型上热重启服务会把 USB 带没，稳妥做法是刷镜像 + `fastboot reboot recovery`。

## 14. 实战案例：begonia（MT6785 / Android 11，Redmi Note 8 Pro）

一次完整适配里真踩到的东西，症状 → 根因 → 处理，按遇到顺序：

| # | 症状 | 根因 | 处理 |
| --- | --- | --- | --- |
| 1 | 背光亮、屏幕全黑 | 给 `fb0` 发 `FBIOBLANK(POWERDOWN)` 后 MTK 主显示进 `State=Sleep`，`UNBLANK` 叫不醒 | 对 fb 后端**从不下发 blank**，只记状态；`/proc/mtkfb` 里确认是 `State=Alive` |
| 2 | 强调色红蓝互换（`#3482FF` 显示成橙色） | 驱动报 `red.offset=0`、`blue.offset=16`，但面板实际先扫蓝 | `swap = var.red.offset <= var.blue.offset`（反着来），并在日志里打印红蓝偏移 |
| 3 | MTP 在「此电脑」里一闪就没，日志里 `let the function go` | 电脑在 function 绑定的瞬间开会话并问「有什么」，而存储要等 UI 循环跑起来才提供 | `Service::start` 里**先 offer 存储再 set ready**（pre-offer），设备才稳定出现 |
| 4 | `SendObjectInfo` 报 `Read-only file system` | 卡平时只读挂载（页面只读它） | 交给电脑时 `remount_writable(true)`，收回时 `false` |
| 5 | `0x100c answered 0x2002: … keeps no owners` | vfat 不保存属主，`make_file` 要求 chown | `keeps.owner == false` 时按文件系统所建即所得 |
| 6 | 开文件传输后界面完全无响应（触摸、按键都死） | 内核 `read()` 等在 `monitor_mtp_read` 里（`O_NONBLOCK` 无效），UI 关传输时 `join` 那个线程 → 主线程卡在 futex | 写节点时同时盯唤醒管道；`stop()` 用旁路线程 join + 超时；让出存储靠 `pthread_kill(SIGUSR1)` |
| 7 | 电脑只发命令不收数据 / 只读不可写 | 一次 `read()` 可能带回**多条命令**或「命令+数据开头」，被当成数据吞掉；数据集裸写与 ioctl 两条路要分清 | 按容器 kind 分流（命令排队、数据交给应答）；数据集按社区做法裸写容器 |
| 8 | 热重启服务后 USB 整个消失，只能长按电源 | `ctl.stop/start recovery` 期间 gadget 端点重绑，`mtp.gs0`+adbd 一起掉 | 别热重启：重打包 → `fastboot flash recovery` → `fastboot reboot recovery` |
| 9 | 崩溃循环（`recovery up` 计数疯长，随后整机重启） | 启动流程里重复调 `file_transfer(true)`，命中 `unreachable!` | 改完先手动跑：`setprop ctl.stop recovery` 后直接执行二进制，stderr 里能直接看到 panic |

排障时两条最省时间的命令：

```sh
# 线程到底卡在哪（do_sys_poll = 正常在事件循环；futex_wait = 有 join/锁没解开）
cat /proc/$(pidof recovery)/task/*/wchan

# 需要看某一线程的名字与状态
for t in /proc/$(pidof recovery)/task/*; do echo "$t $(cat $t/comm) $(cat $t/wchan)"; done
```

