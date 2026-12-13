# device.toml 字段参考

> 一台机器的全部事实都在这里。字段定义与校验在
> `crates/skyward-config/src/lib.rs`（`DeviceConfig::parse`），本文按代码写。
>
> 校验失败会让**构建/CI 直接停止**，报错信息里带着段名，例如
> `[wlan] probe: … is not a plain HTTP address`。

## 0. 哪些段是必填的

| 段 | 必填 | 说明 |
| --- | --- | --- |
| `[device]` | **是** | 只有 `codename` 是必填字段 |
| `[display]` | 否 | 缺省全 0；至少要给 `width`/`height`/`density`，否则页面画不出来 |
| `[modules]` | 否 | `sources` 有默认值 |
| `[touch]` | 否 | 直出型触摸留空 |
| `[partitions]` | 否 | |
| `[firmware]` | 否 | 整盘挂 modem 拿固件时才要 |
| `[[service]]` | 否 | 可多段 |
| `[haptics]` | 否 | 没有马达或驱动不支持就省略 |
| `[logd]` | 否 | 仅当原厂 recovery 的 logd 缺库 |
| `[libraries]` | 否 | 仅当密钥程序缺库 |
| `[[owners]]` | 否 | 可多段 |
| `[wipe]` / `[backup]` | 否 | 有默认空 |
| `[wlan]` | 否 | 不联网就省略 |
| `[update]` | 否 | 省略则没有在线更新 |
| `[stock]` | 否 | **省略就无法打包**（`skyward-pack stock` 需要它） |

## 1. `[device]`

| 字段 | 类型 | 必填 | 含义 |
| --- | --- | --- | --- |
| `codename` | string | **是** | 机型代号，与文件名、分区路径一致 |
| `brand` | string | 否 | 默认空 |
| `model` | string | 否 | 显示名，README 表格与 release 用它 |
| `ab` | bool | 否 | 默认 `true`；非 A/B 机型必须写 `false` |
| `soc` | `{hans,hant,en}` | 否 | SoC 营销名，三语 |
| `os_version_prop` | string | 否 | 默认 `ro.mi.os.version.incremental` |

## 2. `[display]`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `width` / `height` | u32 | 面板像素（原厂默认分辨率的宽高） |
| `density` | u32 | DPI |
| `diagonal` | f32 | 英寸，可选，用于 About 页 |
| `corner_radius` | u32 | 圆角半径（像素），取自原厂 framework 的 `rounded_corner_radius` |

圆角只影响页面滑入时的圆角效果，填错不致命；宽高密度填错会让页面布局崩。

## 3. `[modules]`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `sources` | string[] | 内核模块所在分区，**按搜索顺序**。默认值见代码 `default_module_sources` |
| `load` | string[] | 开机加载的模块（如触摸驱动）。依赖从 `modules.dep` 取，先加载 |

校验：`sources` 的项必须是分区名（非空、不含 `/`）。

典型值：`["vendor_boot", "vendor_dlkm", "vendor"]`；13+ 机型加 `"system_dlkm"`。

## 4. `[touch]`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `writes` | `[{path,value}]` | 输入设备出现后写入（驱动启动控制器的最后一步） |

raw-frame 型面板常用
`{ path = "/sys/class/touch/touch_dev/enable_touch_raw", value = "0" }`；
直出型留空。

校验：`path` 必须绝对、无 `..`、不含空白。

## 5. `[[owners]]`

把节点按 init 的 `chown`/`chmod` 交给某个账号（recovery 不跑 init 的启动动作）。

| 字段 | 类型 | 必填 | 含义 |
| --- | --- | --- | --- |
| `user` / `group` | string | **是** | 账号名，不含空白 |
| `mode` | u32（八进制） | **是** | 如 `0o664`；必须 ≤ `0o7777` |
| `paths` | string[] | **是** | 至少一项；绝对路径、指向文件 |

常见用途：触摸节点、`/dev/xiaomi-touch`、**`/dev/tee0`**（默认 `root:root 0600`，
密钥程序以 system 跑会打不开）。

## 6. `[[service]]`

recovery 里长跑的手机自带程序（触摸处理、CPU 调频脚本、密钥服务）。

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `path` | string | **必填**，原厂程序路径 |
| `args` | string[] | 传给它的参数 |
| `libraries` | string[] | `LD_LIBRARY_PATH` 目录，按序 |
| `oneshot` | bool | 跑完结束、不再拉起，且必须正常退出 |
| `ready_property` | string | 它就绪后设置的属性；后一个程序会等 |
| `ready_service` | string | 它注册到服务目录的名字，用于确认就绪 |
| `registers` | string[] | 除上面之外还注册的服务 |
| `ready_hardware_service` | string | 注册到硬件服务目录（HIDL 那一套） |
| `when` | `{property,value}` | 只在系统属性等于该值时运行（同机型多硬件版本） |
| `user` / `groups` | string / string[] | 以哪个账号跑；给了 `user` 就**必须**给 `groups` |
| `capabilities` | string[] | init 大写能力名（见 `CAPABILITIES` 表），会给 root 之外的能力 |

校验要点：给了 `ready_service` 就不能同时有 `registers`；账号名不含空白；
`capabilities` 必须是 init 认识的名字（`SYS_NICE`、`NET_ADMIN`…）。

## 7. `[wlan]`

| 字段 | 类型 | 必填 | 校验/含义 |
| --- | --- | --- | --- |
| `modules` | string[] | 是 | 驱动模块，依赖先加载 |
| `writes` | `[{path,value}]` | 否 | 如 `/sys/kernel/cnss/fs_ready=1` |
| `firmware` | `[{name,path,partition,optional}]` | 否 | 见下 |
| `interface` | string | 是 | 如 `wlan0` |
| `supplicant` | string | 是 | 原厂 `wpa_supplicant` 路径 |
| `libraries` | string[] | 否 | supplicant 的库目录，按序 |
| `service` | string | 是 | 它注册的服务名 |
| `probe` | string | 是 | **必须 `http://`**（非 https） |

`firmware` 项：

| 字段 | 含义 |
| --- | --- |
| `name` | 驱动向固件加载器要的名字（从加载器根算起，不能带 `/` 开头） |
| `path` | 文件位置：给了 `partition` 就从该分区根算起 |
| `partition` | 可选；recovery 没挂的分区，读时临时只读挂上（分区名，不含 `/`） |
| `optional` | 缺了也继续（如尚未写入的 `wlan_mac.bin`） |

## 8. `[firmware]` / `[partitions]`

| 段 | 字段 | 含义 |
| --- | --- | --- |
| `[firmware]` | `partition` | 装 modem 固件的分区（如 `modem`），按手机自己的表挂载 |
| `[partitions]` | `mounted` | 手机自己会挂、但原厂 recovery 不挂的分区（如 `persist`）；挂载点以手机 fstab 为准，只有 fstab 指向 recovery 自己的 `/` 或 `/system` 时改挂 `/mnt/<名>` |

## 9. `[haptics]`

| 字段 | 类型 | 必填 | 含义 |
| --- | --- | --- | --- |
| `click` | i16 | 否 | 驱动内置波形编号（保留 waveform 的机型） |
| `resonance` | string | 二选一 | **绝对路径**，驱动报共振频率的文件（单位 0.1 Hz）；有 force-feedback 设备的机型 |
| `sysfs` | string | 二选一 | **绝对路径**，振动器在 leds 类里的目录（有 `brightness`/`max_brightness`/`activate`）；没有 force-feedback 设备的机型 |
| `strength` | `{lightest,strongest}` | **是** | 见下 |
| `scale_samples` | bool | 否 | 驱动只认两档强度时，把强度做进采样 |

`strength` 校验：`0 < lightest < strongest ≤ 1`。两个都填 1 会被拒。

`resonance` 与 `sysfs` 至少给一个，路径都必须是绝对路径。`sysfs` 的机型没有采样可放：一次点击就是一段脉宽（写 `duration`、`brightness`、`activate`，驱动自己停），`strength` 是写进 `brightness` 的比例。

## 10. `[logd]` / `[libraries]`

| 段 | 字段 | 含义 |
| --- | --- | --- |
| `[logd]` | `libraries` | 原厂 recovery 的 logd 缺的库（绝对路径指向文件） |
| `[libraries]` | `paths` | 密钥程序缺的库（从手机分区取，放到 recovery 库目录） |

## 11. `[backup]` / `[wipe]`

| 段 | 字段 | 含义 |
| --- | --- | --- |
| `[backup]` | `efs` | 备份的分区名（`modemst1`/`modemst2`/`fsg`/`fsc`/`persist`），不含 `/` |
| `[backup]` | `data_skipped` | data 下**不备份**的目录（相对 `/data`，可从顶层算起，`*` 匹配任一名字）。**必须含 `extm`** |
| `[wipe]` | `logs` | 清日志时清空的目录（`/data` 下的绝对路径） |

`data_skipped` 校验：路径从 `/data` 顶层算起、不含 `..`、非空。

## 12. `[update]` / `[stock]`

| 段 | 字段 | 校验 |
| --- | --- | --- |
| `[update]` | `server` | 更新服务器地址 |
| `[stock]` | `version` | 非空，如 `OS4.0.4.0.XPACNXM` |
| `[stock]` | `package` | **必须 `https://`**，文件名以 `.zip` 结尾且**包含 `version`** |
| `[stock]` | `recovery` | **64 位小写十六进制** SHA-256 |

`package` 里必须含版本号这条很容易踩：换个版本忘了改 package 会被拒。

## 13. 校验速查（最容易踩的六条）

1. 所有路径必须**绝对**（从 `/` 起）、**不含 `..`**。
2. 分区名不能带 `/`，也不能带 `by-name/` 前缀。
3. `[[owners]].mode` 写成八进制且 ≤ `0o7777`。
4. `[[service]]` 给了 `user` 就必须给 `groups`。
5. `[wlan].probe` 必须是 `http://`；`[stock].package` 必须是 `https://`。
6. `[haptics].strength` 必须 `0 < lightest < strongest ≤ 1`。

### 13.1 从 begonia 学到的一条：**段缺失通常是合法的**

不要为了「看起来完整」给每台机都填 `[stock]`、`[wlan]`、`[touch]`：

- 没有原厂包可下（或原厂 recovery 不便于当底）→ 不写 `[stock]`，打包工具的
  `stock` 步骤会输出 `stock=none` 并以 0 退出，CI 用 `if: steps.stock.outputs.stock != 'none'`
  跳过那一步；
- 没有 WLAN 芯片 / 不做 WLAN → 不写 `[wlan]`；
- 触摸由通用输入层识别（不用设备专用驱动）→ 不写 `[touch]`。

同理，`[partitions].mounted` 只列**真的需要提前挂上**的分区，`[backup].efs` 只列
EFS 关键的那几个（begonia 的实测清单是 `nvram`/`nvdata`/`nvcfg`/`persist`），
不是「vendor 下所有目录」。

## 14. 写完怎么验

```sh
# 解析全部机型（含跨机型一致性检查）
cargo test -p skyward-config

# 看这台机的配置被读成什么（在电脑上也行）
cargo run -p skyward-pack -- stock --config devices/<codename>.toml
```

**改完配置后怎样让它生效**：`adb shell setprop ctl.restart recovery` 最快，但**不是所有机型都安全**。
在 MTK 上（begonia 实测）热重启服务会让 `mtp.gs0` 与 adbd 的端点重新绑定，USB 有时会整个消失，
只能靠长按电源恢复。稳妥的顺序是：

1. 电脑上重打包镜像（`skyward-pack recovery ...`）；
2. `fastboot flash recovery` + `fastboot reboot recovery`；
3. 只有临时改一两个 `setprop` 之类的小实验，才用 `ctl.restart recovery`。

（见 NEW-DEVICE-PLAN.md 6.4），但**收敛后一定要回写仓库**。
