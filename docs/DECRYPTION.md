# Android 11–17 的解密链路

> 本文讲的是 **Android 自己怎么加密、怎么解密 data 分区**，以及这条链路在
> Android 11–17 上的变化。第 9 节才把它对到 Skyward 的实现。
>
> 事实来源：AOSP 官方文档（[文件级加密][aosp-fbe]、[元数据加密][aosp-meta]、
> [硬件封装密钥][aosp-hw]、[Weaver][aosp-weaver]）、AOSP 源码
> （`system/vold`、`LockSettingsService`、`SyntheticPasswordManager`），
> 以及 Skyward 的 `crates/skyward-crypto`。

[aosp-fbe]: https://source.android.google.cn/docs/security/features/encryption/file-based
[aosp-meta]: https://source.android.google.cn/docs/security/features/encryption/metadata
[aosp-hw]: https://source.android.google.cn/docs/security/features/encryption/hw-wrapped-keys
[aosp-weaver]: https://source.android.google.cn/docs/security/features/authentication/weaver

## 0. 先记住三件事

1. **加密有三层，不是一层。** 元数据加密（整盘）→ FBE 的设备加密（DE）→
   FBE 的凭据加密（CE）。前两层开机即开，第三层要用户凭据。
2. **密钥不在设备里以明文存在。** 每一把磁盘上的密钥都被 Keystore 密钥
   （在 TEE/SE 里）再用 AES-256-GCM 包一层；解开它要求"可信系统已启动"。
3. **用户凭据不直接当密钥。** 凭据经 scrypt 拉伸后，去解开一把随机生成的
   **合成密码（synthetic password）**，再由合成密码派生出 FBE 的 CE 密钥。

## 1. 版本演进时间线

| 版本 | 变化 | 对解密链路的意义 |
| --- | --- | --- |
| 9 | 引入**元数据加密**（可合并存储上强制） | 目录布局/文件大小/权限也被加密，需额外一层 dm |
| 10 | 发布即 10+ 的设备**必须**用 FBE | FDE 退役 |
| 10 | 元数据加密用 `dm-crypt`（供应商自己实现，内容被加密两次） | 老路径 |
| **11** | 元数据加密**在内部存储上强制**；改用 **`dm-default-key`**（blk-crypto，不重复加密） | 新的 dm 目标与 dm 表格式 |
| **11** | fscrypt **v2** 成为默认（按 `ro.product.first_api_level` 判定） | 密钥派生改用 HKDF-SHA512；密钥标识变成 16 字节 |
| **11** | 引入**硬件封装密钥**（`wrappedkey_v0`） | 原始密钥不再进系统内存 |
| 11 | `fileencryption` 新增 `flags` 参数（`v1`/`v2`/`inlinecrypt_optimized`/`emmc_optimized`/`wrappedkey_v0`） | 磁盘格式由此确定，**OTA 不可改** |
| 11 | init 的 `mkdir` 支持 `encryption=<action>` | 目录用哪把密钥由 init 脚本声明 |
| 14 | **AES-HCTR2** 成为有加速指令设备的首选文件名加密 | `aes-256-hctr2` |
| 15 | 新增 `dusize_4k` flag（强制 4096 字节加密单元） | 大页 f2fs 设备 |
| 17 | Weaver `warmUp()`（用户开始输入时预热安全硬件）；无 SE 也**强烈建议**实现 Weaver | 解锁延迟/体验 |
| 任意 | 磁盘上的 `fileencryption` 格式**不能靠 OTA 改** | 换格式 = 清数据 |

> 注意：`Android 11` 是分水岭。11 之前和之后的元数据加密实现（dm-crypt vs
> dm-default-key）、FBE 策略版本（v1 vs v2）都不同，**不能混着读**。

## 2. 密钥层级总览

```
硬件信任根（TEE / SE，受启动时验证保护）
   │
   ├── KeyMint/Keymaster 密钥（永不出安全世界）
   │      ├─ 包住「存储密钥」：密钥目录里的 keymaster_key_blob
   │      └─ 包住「Keystore 密钥」：包住每把 FBE 密钥
   │
存储密钥（storage key）
   ├─ 元数据加密密钥 → dm-default-key → /data 块设备
   └─ FBE class key（系统 DE / 用户 DE / 用户 CE）
          └─ fscrypt 在核心里派生：key identifier + 文件名密钥 + 内容密钥
```

关键点：

- **两套包裹是叠加的。** 用硬件封装密钥时，磁盘上的密钥被包两次：一次用
  硬件的长期密钥（离开设备就解不开、重启也解不开），一次用 Android 标准的
  Keystore 包裹（把"能不能解"绑定到启动时验证状态和用户凭据）。
- **只有内部存储的 CE 密钥绑用户凭据**，其余 FBE 密钥只绑 Keystore（TEE）。
  这就是"开机不问密码也能开 DE"的原因。

## 3. 第一层：元数据加密（整盘）

### 3.1 它解决什么

FBE 只加密文件内容与文件名；**目录结构、文件大小、权限、时间戳**不在
fscrypt 保护范围内。元数据加密用一个开机即可用的密钥把这些也加密。

需要一块独立的 **metadata 分区**（建议 16 MB）存放保护该密钥的 Keymaster blob。

### 3.2 配置长什么样

```fstab
# /metadata：放 keymaster blob
/dev/block/bootdevice/by-name/metadata  /metadata  ext4  noatime,nosuid,nodev,discard  wait,check,formattable

# /data：keydirectory 指过去，metadata_encryption 选算法
/dev/block/by-name/userdata  /data  f2fs  noatime,nosuid,nodev,discard,inlinecrypt \
  latemount,wait,check,fileencryption=aes-256-xts:aes-256-cts:inlinecrypt_optimized,\
keydirectory=/metadata/vold/metadata_encryption,quota,formattable
```

| 字段 | 含义 |
| --- | --- |
| `keydirectory=` | 元数据密钥目录，默认 `/metadata/vold/metadata_encryption` |
| `metadata_encryption=` | 算法，默认 `aes-256-xts`；可 `adiantum`；可加 `:wrappedkey_v0` |

启动顺序（Android 11+）：`on early-fs: start vold` → `wait_for_keymaster` →
`mount_all --late`。**vold 必须在挂 `/data` 之前起来**，这是元数据加密特有的。

### 3.3 密钥目录与算法

`<keydirectory>/key/` 里通常有：

| 文件 | 作用 |
| --- | --- |
| `version` | 布局版本 |
| `encrypted_key` | 真正的密钥，AES-GCM 密文（12 字节 nonce + 16 字节 tag） |
| `keymaster_key_blob` | 包住密钥的 TEE blob |
| `secdiscardable` | 参与 `APPLICATION_ID`；抹掉它就永远解不开 |
| `stretching` | 只有很老的 Android 会写；见即拒绝 |

算法映射（手机说法 → 内核说法）：

| fstab / 属性 | dm 目标用的 cipher |
| --- | --- |
| `aes-256-xts` | `aes-xts-plain64` |
| `adiantum` | `xchacha12,aes-adiantum-plain64` |

成功时 dm 表长这样（AOSP 官方示例）：

```
userdata: 0-4194304: default-key, aes-xts-plain64 - 0 252:2 0 3 \
          allow_discards sector_size:4096 iv_large_sectors
```

`dm-default-key` 的关键优势：它**不会**把文件内容加密两次（dm-crypt 时代会，
因为 FBE 又加了一次）。

## 4. 第二层：FBE

### 4.1 存储类别（哪块数据用哪把钥匙）

| 类别 | 是否要凭据 | 目录（内部存储） |
| --- | --- | --- |
| 未加密 | 否 | `/data/apex`(部分)、`/data/lost+found`、`/data/preloads`、`/data/unencrypted`，以及"子目录用别的钥匙"的那些目录（如 `/data/user`） |
| 系统 DE | 否 | `/data/app`、`/data/misc`、`/data/system`、`/data/vendor` 等 |
| **按启动**（per-boot） | 否（每次开机重新生成） | `/data/per_boot`；**厂商会加自己的**，如小米的 `/data/extm`（用 `per_boot_ref` 键） |
| 用户 DE | 否 | `/data/misc_de/<u>`、`/data/system_de/<u>`、`/data/user_de/<u>`、`/data/vendor_de/<u>` |
| **用户 CE** | **是** | `/data/data`(= `/data/user/0`)、`/data/media/<u>`、`/data/misc_ce/<u>`、`/data/system_ce/<u>`、`/data/user/<u>`、`/data/vendor_ce/<u>` |

> 这就是为什么"没解锁也能读出 app 目录、但读不出照片和微信"。

### 4.2 密钥存在哪

| 密钥 | 存放位置 | 该位置自己属于哪类 |
| --- | --- | --- |
| 系统 DE | `/data/unencrypted` | 未加密 |
| 用户 DE | `/data/misc/vold/user_keys/de/<u>` | 系统 DE |
| **用户 CE** | `/data/misc/vold/user_keys/ce/<u>` | 系统 DE |

注意 CE 密钥**存在 DE 里**——所以必须先开 DE，才谈得上开 CE。

### 4.3 包裹方式（谁包住这些密钥）

除内部存储的 CE 密钥外，每把 FBE 密钥都由**它自己的一把 Keystore 密钥**
以 AES-256-GCM 加密（这把 Keystore 密钥在 TEE 里，不出安全世界）。
`APPLICATION_ID` 用 `secdiscardable` 的 SHA-512——所以删掉
`secdiscardable` 等于安全删除。

内部存储的 **CE 密钥**再加一层：用**从合成密码派生**的 AES-256-GCM 密钥包住
（见第 5 节）。

### 4.4 fscrypt v1 vs v2

| | v1 | v2 |
| --- | --- | --- |
| 引入 | 早 | Android 11 起默认（发布即 11+ 的设备） |
| 加钥方式 | keyring（`add_key`），带 `fscrypt:`/`ext4:`/`f2fs:` 前缀 | ioctl `FS_IOC_ADD_ENCRYPTION_KEY` |
| 密钥标识 | 由密钥内容派生的描述符 | 16 字节标识符 |
| 实际加密密钥 | 直接用 | 用 **HKDF-SHA512** 从用户空间给的密钥派生 |
| 状态 | **已废弃**，CDD 要求 11+ 设备仅 v2 | 现行 |

配套 flags：

| flag | 作用 |
| --- | --- |
| `inlinecrypt_optimized` | 内嵌加密硬件专用：每把 CE/DE 只派生**一个**内容密钥（而非每文件一个），IV 生成相应调整 |
| `emmc_optimized` | 同上，另把 IV 限为 32 位（仅 JEDEC eMMC 5.2 硬件，UFS 禁用） |
| `wrappedkey_v0` | 用硬件封装密钥（必须与 `inlinecrypt` 挂载选项及上面两者之一合用） |
| `dusize_4k` | 强制 4096 字节加密单元（Android 15+，大页 f2fs） |

## 5. 第三层：用户凭据 → 合成密码 → CE 密钥

这是整条链路最深的地方，也是 Android 11–17 改动最多的地方。

### 5.1 合成密码（SP）

每个用户一把**随机生成、不可变、高熵**的合成密码，由 `LockSettingsService`
（system_server）管理。它保护两样东西：用户的 CE 密钥、以及 Keystore 里
的认证绑定密钥。

凭据（PIN/图案/密码，统称 **LSKF**）不直接当密钥，而是：

```
LSKF ──scrypt(约 25 ms / 约 2 MiB)──► stretched LSKF
```

> scrypt 那一步本身**不提供多少安全性**（PIN 太短）。真正的保护来自
> 后面的速率限制：SE（Weaver）或 TEE（Gatekeeper）强制。

### 5.2 两条路：有 SE 用 Weaver，没 SE 用 Gatekeeper

#### 路线 A：有安全元件 → Weaver

> Weaver HAL 在 **Android 8.1** 引入，接管 Gatekeeper 的"LSKF 验证"职责；
> Gatekeeper 仍负责签发 `HardwareAuthToken`。

1. 把 stretched LSKF 映射成 SE 里某个**槽**的密钥（`weaverKey`）；
   槽里存着高熵随机值（`weaverSecret`）。
2. 合成密码被**加密两次**：
   - 第一次：用「stretched LSKF + weaverSecret」派生的软件密钥；
   - 第二次：用一把**不做认证绑定**的 Keystore 密钥。
3. 猜错的表现是 Weaver 的**速率限制**（由 SE 的 TA 强制），
   且 `read()` 在超时期间一律失败。

Weaver 接口（固定大小槽数组）：

| 方法 | 作用 |
| --- | --- |
| `getConfig()` | 槽数、密钥长度、值长度 |
| `write(slot, key, value)` | 原子覆盖、旧数据永久不可恢复（安全删除） |
| `read(slot, key)` | 仅当速率限制未生效**且** key 匹配时返回 value |
| `warmUp()` | Android 17+，用户开始输入时预热硬件 |

Weaver 取代 Gatekeeper 的原因（官方对比）：安全删除容易、为 SE 优化、
错误码清晰、**改 LSKF 可原子完成**（Gatekeeper 路径下改锁屏中途失败可能丢数据）。

#### 路线 B：没有 SE → Gatekeeper

1. stretched LSKF 直接当 **Gatekeeper 密码**去 `verify()`。
2. 合成密码同样加密两次：
   - 第一次：用「stretched LSKF + `secdiscardable` 哈希」派生的软件密钥；
   - 第二次：用一把**绑定到 Gatekeeper 注册**的 Keystore 密钥。
3. 猜错的表现是 Gatekeeper 的**TEE 强制速率限制**。

两条路的共同点：**最后一次解密必须拿到"凭据已验证"的凭证**——
这就是 `HardwareAuthToken`（Skyward 里叫 Token/note），它要作为授权参数
传给 KeyMint，否则 TEE 拒绝解密。

### 5.3 改锁屏时发生了什么

`LockSettingsService` 会删掉与旧 LSKF 绑定的所有信息。在有 Weaver 或
可抗回滚的 Keystore 密钥的设备上，这是**安全删除**——旧凭据再也解不开旧数据。
所以换代（如 PIN 改密码）不会留下后门。

## 6. 解锁时序（一次开机到能用）

```
Bootloader（启动时验证通过）
  │
  ├─ init: early-fs → 起 vold
  ├─ wait_for_keymaster（KeyMint 必须就绪）
  ├─ vold: <keydirectory>/key → Keystore 解开存储密钥
  │        → dm-default-key 建 userdata → 挂 /data
  ├─ vold: 系统 DE key（/data/unencrypted）→ 加钥
  │        → /data/app、/data/system 等可读
  ├─ vold: 各用户 DE key（user_keys/de/<u>）→ 加钥
  │
  │   ── 到这里：Alarm、电话、无障碍可用；照片/微信不可读 ──
  │
  └─ 用户输入 LSKF
        ├─ scrypt 拉伸
        ├─ Weaver.read 或 Gatekeeper.verify → 得到凭证
        ├─ 解双层包裹 → 合成密码
        ├─ keystore2: 取 CE 密钥 blob → KeyMint 解密（带 HardwareAuthToken）
        └─ CE key 加钥 → /data/user/<u>、/data/media/<u> 可读
```

## 7. 硬件封装密钥（Android 11+，`wrappedkey_v0`）

传统上原始密钥必须进系统内存（内嵌加密引擎也要软件参与文件名加密等）。
硬件封装密钥把这一点改掉：

- **临时封装**：每次开机用随机密钥包一次。传给内核的都是这种形态——
  内存里被偷走也没用，换个开机或换台机器都解不开。
- **长期封装**：硬件内置唯一永久密钥包住，用来存在磁盘上（设备外永远解不开）。

硬件必须提供两个接口：

| 接口 | 作用 |
| --- | --- |
| `keyslot_program` | 派生 `inline_encryption_key` 并直接编程进内嵌加密引擎的密钥槽（内容加密不碰软件） |
| `derive_sw_secret` | 返回 `sw_secret` 给软件，用于文件名加密、派生密钥标识等 |

KDF 用 NIST SP 800-108 计数器模式 + AES-256-CMAC 作 PRF（与
`vts_kernel_encryption_test` 一致才可测通）。

KeyMint 侧：`TAG_STORAGE_KEY` + `convertStorageKeyToEphemeral`
（Keymaster 时代叫 `exportKey`）。

启用方式：`fileencryption=::inlinecrypt_optimized+wrappedkey_v0`、
`metadata_encryption=:wrappedkey_v0`。**只能用于内部存储**，不能用于可合并存储。

## 8. Android 11–17 差异对照（决定读到什么磁盘格式）

| 项 | Android 11 | 12 | 13 | 14 | 15 | 16 | 17 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 元数据加密 | 内部存储**强制**，`dm-default-key` | 同 | 同 | 同 | 同 | 同 | 同 |
| fscrypt 策略 | **v2 默认** | v2 | v2 | v2 | v2 | v2 | v2 |
| 文件名加密 | `aes-256-cts` | 同 | 同 | **`aes-256-hctr2` 首选** | 同 | 同 | 同 |
| 硬件封装密钥 | 引入 | 可 | 可 | 内核接口改为 `blk_crypto_profile` | 同 | 同 | 同 |
| `dusize_4k` | — | — | — | — | **新增** | 可 | 可 |
| Weaver | 有（SE 或 TEE） | 有 | 有（此后用 AIDL） | 有 | 有 | 有 | 有 + `warmUp()`，无 SE 也建议实现 |
| KeyMint | 过渡期 | **KeyMaster 改名 KeyMint，AIDL** | 版本推进 | 版本推进 | 版本推进 | 版本推进 | 版本推进 |

**必须记住的两条**：

1. 版本新≠栈新。厂商可以把老 HAL（Keymaster HIDL、无 Weaver）带进很新的
   Android 版本（Skyward 的 `dandelion` 是 Android 16，却只有 Keymaster 4.0
   HIDL、没有 Weaver）。
2. `fileencryption`/`metadata_encryption` 的取值是**磁盘格式**，一旦设备出厂
   就固定，OTA 不会改。所以实际格式要看 fstab，不是看系统版本。

## 9. 这条链路在 Skyward 里的对应

| AOSP 概念 | Skyward 实现 |
| --- | --- |
| `/data` 的 fstab 条目、`metadata_encryption`/`fileencryption` | `encryption.rs`（`Encryption::of` / `whole` / `files`） |
| `<keydirectory>/key/`、`version`/`encrypted_key`/`keymaster_key_blob`/`secdiscardable` | `keystore.rs`（`StoredKey::load`、`Unwrap::Hardware`/`Secret`） |
| `APPLICATION_ID` = secdiscardable 哈希 | `keystore.rs::hash_with_prefix`（前缀 `Android secdiscardable SHA512`） |
| `dm-default-key` 建 userdata | `encryption.rs::target` → `skyward_block::dm::create` |
| `convertStorageKeyToEphemeral` | `keymint.rs::ephemeral_storage_key`（`CONVERT_STORAGE_KEY`，遇 `KEY_REQUIRES_UPGRADE` 先升级） |
| fscrypt v2 加钥（`FS_IOC_ADD_ENCRYPTION_KEY`） | `fscrypt.rs::add_key`（`0xc0506617`，16 字节标识） |
| `/data/unencrypted/{key,ref,mode}` | `data.rs::open_shared`（加钥后校验 `/data/unencrypted/ref`） |
| 各用户 DE/CE 密钥目录 | `data.rs::open_users`、`open_user_files` |
| LSKF → scrypt 拉伸 | `user.rs::Lock::stretched`（读 `.pwd`：类型 + 三个 log 参数 + salt + 注册值） |
| 合成密码 blob（v3）+ SP800 派生 | `user.rs`（`LATEST = 3`、`BY_CREDENTIAL`、`file_secret`） |
| Weaver 路径（`weaverKey`/`weaverSecret`） | `user.rs::weaver_key`/`weaver_protector_secret` + `weaver.rs`（`read(slot, key)`） |
| Gatekeeper 路径（`verify` + `HardwareAuthToken`） | `gatekeeper.rs::verify`（`100000 + uid` 槽）→ `token.rs` |
| `HardwareAuthToken` 传给 KeyMint | `keymint.rs::gcm_decrypt(..., note)` |
| keystore2 数据库取 blob | `keystore2.rs`（`/data/misc/keystore/persistent.sqlite`） |
| 当前 protector（`sp-handle`） | `locksettings.rs`（`/data/system/locksettings.db`） |

Skyward 的原生栈是 AIDL（`keymint.IKeyMintDevice`、`weaver.IWeaver`、
`gatekeeper.IGatekeeper`），另备 `gatekeeper@1.0::IGatekeeper` 的 HIDL 路径。
**Keymaster HIDL 与 FBE v1 不在现有实现里**——这是 Android 11–13 老设备和
MTK 机型的缺口。

## 10. 对适配的含义（怎么用这份理解）

### 10.1 先确定磁盘格式（四问）

1. `metadata_encryption=` 有没有？
2. `fileencryption=` 有没有？flags 是 `v1` 还是 `v2`？有 `wrappedkey_v0` 吗？
3. `keydirectory=` 在哪个分区（`/metadata` 还是别处）？
4. key 目录里有哪些文件（尤其有没有 `stretching`、`keymaster_key_blob`）？

四种组合（都不开 / 只元数据 / 只 FBE / 两者）都要能开，别只测最常见的那种。

### 10.2 再确定凭据通道

- 有 Weaver：`/data/system_de/<u>/spblob/<id>.weaver` 存在；
  需要 `weaver.IWeaver`（AIDL，Android 13 前可能只有 HIDL）。
- 无 Weaver：`<id>.secdis` 存在；需要 `gatekeeper.IGatekeeper` + 速率限制。
- 两者都可能需要 `HardwareAuthToken` 才能让 KeyMint 解 CE blob。

### 10.3 常见失败点（与哪一层对应）

| 现象 | 层 | 原因 |
| --- | --- | --- |
| dm 目标建不起来 | 元数据 | cipher 不认识 / 存储密钥解不开 / 硬件封装密钥但 KeyMint 不支持 |
| `/data` 挂上但文件名是乱码 | FBE-DE | 系统 DE 密钥没加进去（`/data/unencrypted`） |
| `/data/user/0` 全是 Base64 文件名 | FBE-CE | 正常的"未解锁"状态，不是故障 |
| CE 解不开且报凭据相关 | 凭据 | 拉伸参数读错 / 用错了 Weaver 或 Gatekeeper 路径 / 缺 Token |
| `INVALID_KEY_BLOB` | 容器 | blob 不是 TEE 原生的（如 keystore2 的 `pKMblob`），需走 `IKeystoreService` |
| 改动锁屏后旧数据没了 | 设计 | 安全删除（Weaver/抗回滚 Keystore）是预期行为 |

### 10.4 一个容易忽略的点

**按启动（per-boot）类目录不进备份。** `/data/per_boot` 每次开机重新生成，
厂商还会加自己的（小米 `/data/extm` 用 `per_boot_ref`）。它们的密钥从不加载，
所以备份时读到就是 `ENOKEY`——这是 Skyward issue #103 的根因。

## 11. begonia 实测（Android 11 / MTK / FBE v1）与 TWRP 11 的参考实现

这一节是拿真机只读探测得到的**事实**，以及对照 `TeamWin/android_bootable_recovery`
`android-11` 分支与 begonia 的 TWRP 设备树（`BitsAndBytes-dev/twrp_device_redmi_begonia`，分支 `11`）
得到的实现路线。解密在 Skyward 里还没实现，这里是实现的依据。

### 11.1 磁盘上的事实（只读探测）

| 事实 | 值 |
| --- | --- |
| fstab 的 userdata 行 | `fileencryption=aes-256-xts:aes-256-cts:**v1**`，**没有** `metadata_encryption` → 无整盘加密，只有 FBE v1 |
| DE 钥目录 | `/data/unencrypted/key/`：`keymaster_key_blob` 416 B、`keymaster_key_blob_upgraded` 416 B、`encrypted_key` 92 B、`secdiscardable` 16 KiB、`stretching` = **`nopassword`**、`version` = `1` |
| blob 头 | `00 01 00 00 00 10 …` —— **原生 keymaster blob**，不是 keystore2 的 `pKMblob\0` 标记 |
| 锁屏凭据 | `stretching` = `nopassword` → 这台机**没有锁屏密码**，CE 不需要用户输入 |
| Keymaster | `/vendor/bin/hw/android.hardware.keymaster@4.0-service.beanpod`（HIDL **4.0**，MTK beanpod），rc 在 `/vendor/etc/init/` |
| Gatekeeper | `/vendor/bin/hw/android.hardware.gatekeeper@1.0-service`（HIDL 1.0）；**无 weaver** |
| 服务目录 | 装好的系统里有 `/mnt/system/system/bin/{hwservicemanager,servicemanager,gatekeeperd}`，`/vendor/bin/vndservicemanager` |
| early loader / manifest | `/mnt/system/system/apex/com.android.runtime/bin/linker64`、`/mnt/system/system/etc/vintf/manifest.xml` |

### 11.2 TWRP 11 的做法（要照着实现的部分）

begonia 的 TWRP 设备树（分支 `11`）里写的是：

```make
TW_INCLUDE_CRYPTO := true
TW_INCLUDE_CRYPTO_FBE := true
TW_USE_FSCRYPT_POLICY := 1     # = FBE v1，与 fstab 的 :v1 一致
```

实现代码是 AOSP vold 的 vendored 版本，关键点：

1. **KM4 设备枚举与 HMAC 密钥协商**：`Keymaster::Keymaster()` 用
   `KmDevice::enumerateAvailableDevices()`，并**先** `KmDevice::performHmacKeyAgreement(devices)`；
   StrongBox 的实例被跳过（`securityLevel != STRONGBOX`）。这一步给 fscrypt v1 的
   **文件名加密**提供 KDF 密钥，漏了它 v1 只能读内容、读不了文件名。
2. **DE 钥**（`crypto/fscrypt/KeyStorage.cpp`）：读 `version`（必须是 `1`）、`secdiscardable`、
   `stretching`、`keymaster_key_blob`；用 keymaster 的 `exportWrappedStorageKey` /
   `convertStorageKeyToEphemeral` 得到本启动的存储钥，再交给 `libfscrypt`。
   `pKMblob`（`kPkmBlob = "pKMblob\0"` 八字节）只是 blob 的一种前缀，本机不是这种。
3. **装钥与策略**（`crypto/fscrypt/FsCrypt.cpp`）：用 `android::fscrypt` 的库
   （`fscrypt::create_and_install_user_keys`、`GetEntryForMountPoint(...)->fs_mgr_flags`），
   策略标志里有 `FSCRYPT_POLICY_FLAG_IV_INO_LBLK_32` 的分支；v1/v2 由
   **`fstab` 的 `fileencryption` 后缀**决定，不靠猜。
4. **CE**：`Weaver1.cpp`（本机无 weaver，不走）、`HashPassword.cpp`（scrypt 拉伸）、
   `keystore_auth.cpp`（凭据 → keymaster `gcm_decrypt`）。
   `stretching=nopassword` 时用空凭据的合成密码路径，不需要 Gatekeeper 验证。

### 11.3 落到 Skyward 的改动（按依赖顺序）

| 顺序 | 改动 | 验收 |
| --- | --- | --- |
| 1 | `keys::found` 去掉槽位依赖：`installed_props` / `mounted_partitions` 改为接受 `&[Mounted]`，A-only 用 fstab 已挂的 `system`/`vendor` | 日志出现 `for the phone's keys: …`，含 keymaster@4.0 与 gatekeeper@1.0 |
| 2 | `secure::prepare_hardware_directory` 起 `hwservicemanager` + 两个 HAL | `getprop init.svc.hwservicemanager` = running，两个服务 running |
| 3 | 新增 HIDL 传输（`skyward-binder::hidl` 已有布局）：`IBase::getInterfaceVersion` → `getHardwareFeatures` | 返回 `isSecure=true`、版本 4.0 |
| 4 | KM4 的 **HMAC 密钥协商** + `convertStorageKeyToEphemeral`（读 416 B blob） | 得到 16/32 字节存储钥；`KEY_REQUIRES_UPGRADE` 按现有 AIDL 逻辑处理 |
| 5 | fscrypt **v1** 装钥（同一 `FS_IOC_ADD_ENCRYPTION_KEY`，raw 模式） | `/data/unencrypted/ref` 的哈希与 `secdiscardable` 对上 |
| 6 | `nopassword` 的合成密码 → CE 钥 | `/data/user/0` 出现明文文件名（不再是 Base64 名） |

**风险**：全程只读加钥、不回写分区；任一步失败即回到「未解密」，UI 与其它功能不受影响。
### 11.4 进度（2026-12-13 下午，真机逐步验证）

| 步骤 | 状态 | 证据 |
| --- | --- | --- |
| A-only 的 keys 发现 | ✅ | 日志不再报 `the phone has no slot`；改为 `system_ext is on no partition of this phone`（本机 system_ext 是 system 里的符号链接，跳过它继续） |
| 设置位置可配 | ✅ | `[settings] path = "/mnt/vendor/persist/skyward"`；实测文件落在 `/mnt/vendor/persist/skyward/settings.json`（那里本来就有 TWRP 留下的 `TWRP/`） |
| binderfs | ✅ | `ensure()` 挂 binderfs 并建 `binder`/`hwbinder`/`vndbinder`；实测 `/dev/binder → /dev/binderfs/binder`、`/dev/hwbinder → …` |
| 起服务目录 | ✅ | 描述照写、不再因「服务目录不在」中止；日志 `the service directory is told of 3 of the phone's own services` |
| Keymaster HIDL 4.0 的发现 | ✅ | `secure::steps` 现在接受 `android.hardware.keymaster@4.0::IKeymasterDevice/default`（VINTF 实测如此），A-only 不再因缺 boot control 中止 |
| fscrypt v1 装钥 | ✅ | 三把钥（共享 DE / 用户 DE / CE）经 `FS_IOC_ADD_ENCRYPTION_KEY` 进内核 keyring，全系统明文；见 §12.12/§12.13 |
| nopassword 的 CE | ✅ | `stretching=none`（CE）与 `nopassword`（DE）均按“未拉伸”接受；PIN 1234 走 Gatekeeper → 合成密码 → CE 钥，见 §12.9 |

> 上表是 12-13 的进度快照；后面 §12.5–§12.13 记录了这两项如何在真机上打通。
> 早期卡点（`hwservicemanager` 由 init 内建 rc 起、不在装好系统的脚本里）已按提供
> recovery 自己的服务描述解决，HIDL 服务与两个 crypto HAL 均正常注册。
（它需要的 `libbinder`/`libcutils` 等要按 `[libraries]`/bundle 的方式给它），此后
`hwservicemanager`（HIDL）与两个 crypto HAL 才有地方注册。
## 12. 社区已实现解密（`Simlalsy/skyward-dandelion`，2026-12-13 核对）

dandelion 是**同一颗 MTK/beanpod 路线**的机器（Helio G25 + keymaster@4.0 HIDL），它的解密已经跑通。
与上游相比，它多出两个文件，正是我们缺的两块：

| 文件 | 大小 | 作用 |
| --- | --- | --- |
| `crates/skyward-crypto/src/keymaster.rs` | 16.7 KB | **keymaster@4.0 over HIDL** 的客户端：`Keymaster::open(&Binder)`、`hardware()`、`ephemeral_storage_key(blob)`、`authorizations(blob, app_id)`、`gcm_decrypt(blob, app_id, nonce, body, token)`、`usable(blob, app_id)` |
| `crates/skyward-crypto/src/refused.rs` | — | keymaster 的拒绝码（`-38` 之类）与错误映射 |
| `crates/skyward-crypto/src/fscrypt.rs` | 14.6 KB（我们 5.8 KB） | **FBE v1**：`add_key(mount, raw, wrapped)` 先看策略版本、`add_key_legacy`/`add_key_v1` 用 **logon keyring**、`descriptor_v1(raw, first_half)` 取 md5/前八字节、`prepare()`、`name_by_first_half()` |

要点（从它的注释与实现读到）：

1. **wire 格式不是 C++ 那套**：`KeyParameter` 是 32 字节（tag、union 判别、8 字节值、偏移 16 处的 16 字节 blob 帧），
   `HardwareAuthToken` 56 字节、末尾是 mac 帧；这两个尺寸是**对着真机量出来的**，错一个字节调用就不通。
2. **v1 装钥走 session keyring**：`add_key_v1` 把钥以 logon key 放进 §session keyring§，名字由 `descriptor_v1` 决定
   （`name_by_first_half` 决定取 md5 的前半还是后半），不是 v2 的 `FS_IOC_ADD_ENCRYPTION_KEY`。
3. 它们的算法选择是**看挂载点上的策略**：`policy_is_v1(mount)`，unsupported 时退回 v1。
4. 它们的 steps 放在 `crates/skyward/src/secure.rs`（我们的在 `crates/skyward-programs/src/secure.rs`），
   两边的 key 服务发现逻辑已经一致：`offered(KEYMINT).or_else(offered(KEYMASTER))`，HIDL 用
   `Ready::HardwareService`。

### 12.1 移植清单（下一步直接照做）

1. 把 `keymaster.rs`、`refused.rs` 拷进 `crates/skyward-crypto/src/`，`lib.rs` 加 `pub mod`；
   它的依赖只有 `skyward_binder::driver::{Binder, Handle}`、`skyward_binder::hidl::{Answer, Message}`、
   `crate::token::Token` —— 我们都有。
2. 用它的 `fscrypt.rs` 替换我们的（保留我们的调用方名字：`add_key`），补 v1 分支与 `descriptor_v1`。
3. 在 `crates/skyward/src/keys.rs` 与 `crates/skyward/src/decrypt.rs`（我们这边是 `crates/skyward/src/`）
   按 `Kind::Hidl` 选择 `keymaster::Keymaster`，`Kind::Aidl` 走现有 `keymint`。
4. 验收仍是那三步：`convertStorageKeyToEphemeral` 出 16 字节 → 读 `/data/unencrypted/ref` 与 `secdiscardable` 对上
   → `stretching=nopassword` 的 CE 解锁能列出 `/data/user/0` 的明文名。
### 12.2 真机验证命令（已备好，跑一次即可）

`/tmp/skyward`（与 `/system/bin/recovery` 同一个二进制，CLI 要这个名字）自带三条探针：

```sh
# 1) key 服务是否可达：打印它自己的版本、厂商与安全等级
/tmp/skyward keymint

# 2) 用磁盘上那份 416 字节的 blob 试一次解包（不给 alias 时读 /data/unencrypted/key）
/tmp/skyward keymint --key /data/unencrypted/key/keymaster_key_blob_upgraded

# 3) 整条链：拿存储钥 → fscrypt v1 装钥 → 校验 /data/unencrypted/ref
/tmp/skyward data
```

`skyward data` 走到 `data::keyed()` → `Service::open`（自动选 KeyMint/keymaster）→
`data::open_shared`（`/data/unencrypted/key` + `ref` 对得上）→ 各用户 DE/CE。
它打印的就是验收：`/data/unencrypted/ref` 与算出的名字一致即第一步成立；
`scretching=nopassword` 的机器随后应能在 `/data/user/0` 列出明文文件名。

前置条件（本轮已具备）：`hwservicemanager.ready=true`、`teei_daemon` 在跑、keymaster 服务在跑
（当前以 root 启动，见提交 `87e67c1`；改回 `system` 需要先把它要用的 `/mnt/vendor/persist/fdsd`
之类的目录交给 `system`）。
### 12.3 探针实测与发现的最后一个接口错误

真机跑 `/tmp/skyward keymint`（先 `cp /system/bin/recovery /tmp/skyward`）得到：

```
Error: neither key service answered: the newer one look up android.hardware.security.keymint.IKeyMintDevice/default: the other side is gone
Caused by: 0: look up android.hardware.keymaster@4.0::IKeymasterDevice/default
           1: the other side is gone
```

而此时 `pidof hwservicemanager`=385、`pidof android.hardware.keymaster@4.0-service.beanpod`=402 都在跑，
`hwservicemanager.ready=true`。`the other side is gone` 是 binder 的 `DEAD_REPLY`。

**根因**：HIDL 的服务目录是 **`hwservicemanager`，它在 `/dev/hwbinder` 上**；
`crates/skyward-binder/src/driver.rs` 里本来就有 `Binder::hardware()`（打开 `/dev/hwbinder`），
但 `skyward_crypto::Service::open(&binder)` 把调用方给的那个 **AIDL `/dev/binder`** 直接传给了
`keymaster::Keymaster::open`，于是 HIDL 查找发到了错的驱动上。

**改法**（下一处代码改动，很小）：给 `Service` 加一个从硬件驱动打开的构造
（`Service::open_hardware(&Binder) -> Result<Service>`，内部 `keymaster::Keymaster::open(binder)`），
`Service::open` 先试 AIDL 的 `keymint`，失败后由调用方保留一个 `Binder::hardware()` 的局部变量再调它
（`Keymaster<'a>` 借那个 Binder，所以两者都要活到用完）。
调用点：`crates/skyward/src/decrypt.rs`（两处）、`crates/skyward/src/main.rs`（`Cmd::Keymint` 与 `Cmd::Data`）。
### 12.4 只剩一环：HIDL 句柄（下一步的补丁已写好）

钥的路径已经钉死，**不需要 `convertStorageKeyToEphemeral`**：

```
/data/unencrypted/mode      = aes-256-xts:aes-256-cts:v1   ← 没有 wrappedkey_v0
/data/unencrypted/key/encrypted_key = 92 B                  ← 被 KM 钥包住的存储钥
/data/unencrypted/key/keymaster_key_blob = 416 B            ← 那把 KM 钥
```

即：DE 钥 = `gcm_decrypt(keymaster_key_blob, APP_ID, nonce, encrypted_key)`，之后走 `fscrypt` v1 的
session keyring 装钥。社区实现里 `ephemeral_storage_key` 对 v4.0 非 wrapped 机器就是**原样返回**，
与本机 `mode` 一致，所以我们的 `data.rs::hardware_key()` 已经是正确形状。

现在唯一失败的是**取 HIDL 句柄**：`hidl::find(&hardware, "android.hardware.keymaster@4.0::IKeymasterDevice", "default")`
返回 `the other side is gone`（binder `DEAD_REPLY`），而此时 `hwservicemanager`(385) 与 `beanpod`(402)
都在运行。DSH 侧要做的自检（一次编译即可定位）：

```rust
// crates/skyward-binder/src/hidl.rs，find 里第一步
let directory = binder.directory()?;              // 现在是哪一个驱动、handle 几
let _ = kmsg(&format!("hidl: directory is {} handle {}", node, directory.handle())); // 需要时加
// 用 android.hidl.base@1.0::IBase 的 getInterfaceVersion 探一次 handle 0
```

- 若自检也 `DEAD_REPLY`：`Binder::hardware()` 打开的节点与 init 用的不是同一个。
  固定成 `/dev/binderfs/hwbinder`（`driver::ensure()` 建的那个），不要走 `/dev/hwbinder` 符号链接；
- 若自检成功、只有 `get()` 失败：对照 `android.hidl.manager@1.2::IServiceManager` 的方法表
  （`get` 是 1，参数 `hidl_string` 名字 + `i32 -1` 版本），检查 `hidl::find` 里写的调用号与参数顺序；
- 另外确认 `hwservicemanager` 是**我们自己起的那个**（`init.svc.hwservicemanager` 不是 init 的，
  而是 Skyward 起的进程），它和客户端必须打开同一个 binderfs 实例。

这一步通了之后，`/tmp/skyward keymint` 应打印 `keymaster … version 4 …`，`/tmp/skyward data` 应打印
`/data/unencrypted/ref` 与算出的名字一致，随后 `stretching=nopassword` 的 CE 就能在 `/data/user/0`
列出明文文件名。

### 12.5 这一环通了（2026-12-14，同一台 begonia 上逐步验证）

先说结论：`/tmp/skyward data` 现在能把 DE 钥解出来、装进内核，`/data/unencrypted/ref` 与算出的名字一致：

```
/data is mounted already
the key for the files that belong to no one user is named 0180ac5cd279255d0000000000000000, as /data/unencrypted/ref records
user 0's own files stay closed
```

第一行是因为 `/data` 早被恢复服务自己挂上了（干净的一轮会先打印检查结果与挂载点）；第二行就是验收——
名字对上了才会打印，对不上是错误；第三行是**本机的实情**：号主 0 设了图案锁，CE 要等那个图案（见本节末）。

**§12.4 的 `DEAD_REPLY` 是旧二进制造成的**：`/tmp/skyward` 是 12-13 22:06 的，早于 `b7203a6`
（12-14 06:06）那次「HIDL 走硬件驱动」的改动。换成当前 HEAD 编出的二进制后，句柄一次就拿到，
keymaster@4.0 直接作答：

```
keymint BeanpodwareKeymasterDevice version 4 at security level 1 by Beanpod
```

驱动这一环也确实无需再动：`/dev/hwbinder` 就是 `/dev/binderfs/hwbinder` 的符号链接（`driver::ensure()`
建的），`hwservicemanager`(385)、`beanpod`(402)、`gatekeeper`(408) 与探针的 fd 都指向同一个 binderfs 节点；
`/sys/kernel/debug/binder/state` 里 handle 0 指向的 context manager node 属于 385，活着。

此后逐环暴露出来四处，都已改：

| # | 现象 | 根因 | 改法 |
| --- | --- | --- | --- |
| 1 | `read the key service's name`：`the reply holds 168 bytes, 3773322508 more were read at 12` | HIDL 的 `getHardwareInfo` 回复里字符串**不是** AIDL 那种“长度 + UTF-16 内联”，而是「16 字节帧对象 + 它指向的字节对象」，两个都是 40 字节的 binder 地址 | `hidl::Answer::string()`：连读两个地址，去掉结尾 NUL 后按 UTF-8 取 |
| 2 | `/dev/…/userdata holds ext4, which the recovery does not check before writing to it` | 本机 userdata 是 **ext4**（fstab `fileencryption=aes-256-xts:aes-256-cts:v1`），而 `fsck::check()` 只认 f2fs | 加 `e2fsck -p`（preen，与 f2fs 的 `-a` 对位） |
| 3 | `…/key was written by an Android too old for Skyward to read` | FBE 的 key 目录里有 `stretching` 文件，内容是 `nopassword`；Android 10+ 给每把钥都写这个，只有 9 及更早才写 scrypt 参数 | 文件在但内容为 `nopassword` 时照常读，其余仍按“太旧”拒 |
| 4 | `the key in /data/unencrypted/key is not the one /data/unencrypted/ref names` | 「v1 还是 v2」原先看**挂载点上的策略**：FBE 分区的顶层自己**没有策略**（`FS_IOC_GET_ENCRYPTION_POLICY_EX` 返回 `ENODATA`），于是判成 v2；而本机内核对 v2 装钥是**成功**的（返回 16 字节 identifier），`unsupported` 回落永远不会触发，名字自然对不上 | 种类改由手机自己写的 `mode` 决定（`…:v1` → 描述符 + 会话 keyring），新增 `fscrypt::Files::of(mode)` |

四处都改完之后，同一轮里：

```
key 64 bytes
whole 0180ac5cd279255d        ← 与 /data/unencrypted/ref 的 8 字节一致
first 24ff9374fcb45566        ← 只取前一半的算法，不是本机的用法
recorded 0180ac5cd279255d0000000000000000
name     0180ac5cd279255d0000000000000000
```

userdata 也被检查过并挂上：

```
/dev/block/platform/bootdevice/by-name/userdata /data ext4 rw,seclabel,nosuid,nodev,noatime,noauto_da_alloc,inlinecrypt,…
```

这一步顺带证明**keymaster 的 GCM 解密在真机上是通的**：`app id` 由 16 KB 的 `secdiscardable` 按
`Android secdiscardable SHA512` 前缀哈希而来，解出来的 64 字节又对上 `ref`；也就是说
`Begin/Update/Finish`、32 字节的 `KeyParameter`、56 字节的 `HardwareAuthToken` 这些此前从未走到过的
布局，一次全对。

**还剩的最后一格：号主 0 的 CE。** `/data/system_de/0/spblob/549ba2b9bfdf9eb3.pwd` 的 `kind=1`（图案），
所以不带凭据时 `data` 只到 DE。给上真图案即可（`/tmp/skyward data --credential <图案>`，或刷入新镜像后
在解密页上画）；**输错会被安全世界计数**，不要试猜。本机 `/data/user/0` 目前是空的（没装过应用数据），
能拿来验的是 `/data/misc/vold/user_keys/ce/` 下那两级乱码名变成 `0/current`。

### 12.6 CE 这一段：真机试了 5 次，还没过（2026-12-14 晚）

解密页上画图案 → `gatekeeper@1.0::IGatekeeper::verify` → 每次都回 `-1`：

```
user 0's own files are asked to open with 4 characters entered
what was entered did not open the user's files: the secure world does not recognise that credential
  (it answered -1, and 0 bytes of note came with it)
```

一共试了 5 次（3 次按“再哈希成 gatekeeper 密码”，2 次连“拉伸值本身”一起试），**全部 `-1`**。
每次日志都记到 `4 characters entered`，说明页面确实收下了 4 个点，不是控件漏笔。

**一个关键的对照**：拿 `uid = 0xFFFFFFFF`、空 handle、空密码去问同一个服务，回的也是 `-1`。也就是说
`-1` 是这枚 TEE 的**通用拒绝**，它不区分“这个槽没注册”“handle 不对”“密码不对”。所以“槽号对不对”
“图案对不对”“拉伸值对不对”三件事，从外面分辨不出来。

**这不是抄错了**：`F:\Work\Rom\skyward _redmi_begonia`（社区那版，能跑）的 `data.rs` 里这一段与我们**逐字相同**
——`TYPED_SLOT + user`、`lock.enrolled`、`gatekeeper_password(stretched)`（`user-gk-authentication` 再哈希一次）。
但**那台机没有锁屏**（`/data/unencrypted/key/stretching = nopassword` 只说明 DE 钥不需要用户输入，
不等于没有锁屏——我们一开始就是在这里误判的），所以它的 CE 走的是 `stretched_without_credential()` 那条路，
**带凭据的这条路在两个实现里都还没在真机上走通过**。

**下一步要先分清是哪一半错**，而不是继续烧尝试次数（TEE 第 5 次之后会开始计时锁定，逐次加长）：

1. 在**装好的系统**的锁屏上输一次同一个图案——成功即证明图案对（也就把锅交回我们这边）；
   失败则是图案记错了，跟代码无关。
2. 图案确认无误后，才有意义去试槽号（`100000+uid` 之外的可能）或拉伸参数的另一种读法，每次一次尝试。

### 12.7 认识停下来的一步：这枚 Gatekeeper 现在对什么都回 -1（2026-12-14 夜）

试槽号和拉伸之前，先做了一次**不碰任何用户凭据**的探针：在 `999999` 这个谁也不用的槽上
**自己注册**一个密码再验回来（`/tmp/skyward gatekeeper --enroll 999999`）。结论比预期重要：

| 调用 | 形状 | 回应 |
| --- | --- | --- |
| `enroll(uid, handle, current, desired)` | 4 个参数 | 事务被接受，**回答 `-1`，handle 0 字节** |
| `enroll(uid, challenge, handle, current, desired)` | 多一个 u64 | **`EINVAL`**（HIDL 编解码当场拒绝，参数个数不对） |
| `verify(uid, challenge, handle, password)` | 4 个参数 | 事务被接受，回答 `-1`（我们一直在用的形状） |
| `verify(uid, handle, password)` | 3 个参数 | **`EINVAL`** |

也就是说：

1. **我们两个调用的参数形状是对的**——错的形状会被编解码层当场 `EINVAL` 退回，而我们的没被退。
2. 在这个前提下，**服务对所有请求一律回 `-1`**：空 handle、空密码、谁也不用的槽、4 字节与 32 字节的
   新密码、以 root 问、以 `1000`（system）问，全是 `-1`。
3. 所以之前那 5 次“图案不对”**不构成证据**：那可能是“服务此刻什么都没答应”，而不是“密码不符”。

最可能的原因是 **TEE 侧的速率限制**：`gatekeeper` 的 TEE 实现在失败若干次后进入冷却，冷却期间连
`enroll` 也一并拒绝（AOSP 的升级曲线从 30 秒起、按次翻倍，TEE 各家可以更长）。**在它能给出一个
成功回应之前，再画图案都是白花次数**。

同一轮里还核对了两件事：

- **回复确实是“拒绝”而不是我们读错**：把 enroll 回复里那 24 字节抓下来是
  `ff ff ff ff 00 00 00 00` + 16 个 0 —— 也就是 `{code = -1, timeout = 0, 空 payload}`，一个字段不差。
- **换调用者身份没有用**：先用 root 打开 `/dev/binder`（只有 root 能开），再 `setuid(1000)` 以 system
  身份发同一个请求，回应一模一样。

要等到的信号很明确：`/tmp/skyward gatekeeper --enroll 999999` 打出
`Flat: the enrollment answered 0, writing NN bytes` 并按写回校验为 `0`——那时 TEE 又开始答话了，
再画一次才有意义。

### 12.8 根因：`/dev/isee_tee0` 在 recovery 里只给了 root（2026-12-14 深夜）

§12.7 的“速率限制”猜错了。真正的原因是权限：

- 手机自己的 `vendor/etc/init/microtrust_begonia.rc`（`on fs` 段）写着
  `chown system drmrpc /dev/isee_tee0` 和 `chmod 0666 /dev/isee_tee0`；
- Skyward 的 recovery 没有跑这段脚本，节点是内核建的 `root:root 0600`；
- `gatekeeper@1.0-service` 是以 `system` 身份跑的。它打不开这个节点，`libTEECommon` 的
  `TEEC_InitializeContext` 就失败，于是 `enroll`/`verify` 一律返回 `-1`——这与图案无关。

证据链很短：把节点 `chown system:system` + `chmod 0660` 之后，**同一个服务、同一份二进制**，
在空闲槽（999998）上立刻变成：

```
the enrollment answered 0, writing 58 bytes
checked back as written: 0
checked back hashed: -1
```

（最后一行是因为探针自己用原始密码注册、又拿哈希后的值去验，当然不匹配；它正好证明
`verify` 的 4 字段形状对了——`uid, u64 challenge, handle, password`；`enroll` 是
`uid` + 3 段 bytes，**没有** challenge，多一个就 `EINVAL`。）

**所以前面那 5 次 `-1` 全部作废**：不是图案错，也不是槽号错，更不是拉伸值约定错，
是服务根本到不了硬件。

修复：

1. `devices/begonia.toml` 的 `[[owners]]` 补上 `/dev/isee_tee0`（`system:drmrpc 0666`），
   并照手机自己的 rc 一并补上 `/dev/tz_vfs`（`system:system 0660`）和
   `/dev/ut_keymaster`（`system:drmrpc 0600`）。
2. `gatekeeper` 探针改成只演练真正用到的两种形状（见上）；“两种约定都试”的兜底删掉——
   框架的 gatekeeper 密码只有一种形状（`user-gk-authentication` 再哈希），一次错误只花一次尝试。

在**当前这台已经手动 chown 过的 recovery** 上，不用重刷：`/tmp/skyward gatekeeper --enroll 999999`
已经能回 0。请在解密页再画一次图案；`/data/misc/vold/user_keys/ce/` 应该从乱码名变成 `0/current`。
新镜像（含 `[[owners]]` 修复）打包后才经得起重启。




### 12.9 CE 打通：PIN → 合成密码 → CE 钥 → 明文目录（2026-12-15）

节点权限修好（§12.8）之后，同一条链继续往下走，又暴露了三处，全部在真机上验证并改掉：

1. **合成密码的 Keymaster 钥在 keystore1，不在 keystore2 的 SQLite 里。**
   `crates/skyward-crypto/src/keystore2.rs` 原来只读 `/data/misc/keystore/persistent.sqlite`，
   那是 Android 12+ 的 keystore2 数据库。本机（SDK 30）是 keystore1，钥匙落在
   `/data/misc/keystore/user_0/1000_USRPKEY_synthetic_password_<id>` 这样的文件里
   （`<uid>_USRPKEY_<alias>`，同目录还有 `USRCERT` 与 `.chr_USRPKEY_` 特征缓存）。
   文件格式：**40 字节头 + Keymaster blob**；头的第 36..40 字节是 4 字节大端长度，之后就是
   `01 00 00 00 10…` 开头的 Keymaster blob（与 `/data/unencrypted/key/keymaster_key_blob` 同形）。
   `key_blob()` 现在在 `persistent.sqlite` 不存在时回退到这个文件。
2. **CE 钥目录的 `stretching` 写的是 `none`**（DE 钥目录是 `nopassword`）。
   两者都表示"未拉伸"；现在都接受，只有真正的 scrypt 参数仍按"太旧"拒绝。
3. **`/sdcard` 挂载点不在**：ramdisk 里原本有个空 `/sdcard`，插拔卡时 `alias::unlink`
   把链接删掉后它也没了，`show_owner_storage` 的 bind 就 `ENOENT`。
   现在挂载点不在时先 `create_dir`。

跑通的验收（`/tmp/skyward data --credential 1234`，PIN 锁 `kind=3`）：

```
/data is mounted already
the key for the files that belong to no one user is named bf82d7abe52d1b610000000000000000, as /data/unencrypted/ref records
every user's own files can be read
```

随后 `/data/system_ce/0` 列出明文名（`shortcut_service`、`snapshots`、`usagestats`、`people`…），
`/data/media/0` 与 `/sdcard` 同一批明文名。整条链是：

```
PIN 1234 → scrypt → gatekeeper verify(槽 100000+uid，密码=user-gk-authentication 哈希)
  → synthetic_password_<id> 的 Keymaster blob（keystore1 文件，1000_USRPKEY_…）
  → gcm_decrypt（带 HardwareAuthToken）→ open_inner → synthetic password
  → file_secret → CE encrypted_key 的 gcm_decrypt → CE 原始钥（64 B）
  → add_key（FBE v1，descriptor 95bea89763be4d21…）→ CE 目录明文
```

另加了两个诊断命令：`skyward fspol <dir>`（打印目录的 fscrypt 策略与描述符）、
`skyward peek [--credential <pin>] <path>`（先开 data/CE，再列或读文件）。它们只读，不写盘。

### 12.10 解锁又失败：TEE 的 RPMB 节点也没拿对（2026-12-15 晚）

在 UI 里输 1234 失败，日志是 `the secure world does not recognise that credential (it answered -1,
and 0 bytes of note came with it)`——和上次一模一样的 `-1`。这次不是密码问题，TEE 日志直说了：

```
gatekeep| [inner_gatekeeper.cc:81/teei_gatekeeper_enroll] ... uid 999997.
SST_S   | [sst_mtk67xx.cc:574/rpmb_write_retry] <err> [rpmb-e]send rpmb write cmd to vfs failed,errno 0xffffffff.
SST_S   | [sst_mtk67xx.cc:1506/dispatch] <err> send rpmb ioctl soter get cnt failed.
gatekeep| ...sst_l1_write <err> sst write failed errno 0x80.
gatekeep| ...RpmbWrite failed / MarkPositionAsUsed failed / AllocPosForNewUid failed.
```

原因同 §12.8：手机自己的 `microtrust_begonia.rc` 在 `on fs` 里写着
`chmod 0660 /dev/rpmb0; chown system system /dev/rpmb0`，而 recovery 里节点是 `root:root 0600`。
**teei_daemon 是以 root 跑的**（所以它的日志到 7.5 s 就能看到"rpmb key matched"），但它在启动时要打开
`/dev/rpmb0` 给自己的 SST 用；打开失败时它把 RPMB 路径标成坏的，之后 TEE 里所有要写 SST/RPMB 的
gatekeeper 操作（包括 verify）就一直返回内部错误 → 对外就是 `-1`。

注意**不是** `chown` 立刻就能救：错过的状态在 daemon 启动那一刻就定了。在 shell 里 `chown` 后
再 enroll 还是 `-1`；**得重起 teei_daemon**（重启 recovery 最干净）。重起后：

- `teei_daemon` 的 fd 多了一个 `/dev/rpmb0`（fd 7），TEE 日志里 `SST_S | rpmb key matched` 之后不再报错；
- `gatekeeper --enroll` 在空闲槽上：`the enrollment answered 0, writing 58 bytes`；
- `data --credential 1234` 整个走通：`every user's own files can be read`；
- TEE 日志里两次 verify 都 `success`：`[inner_gatekeeper.cc:340/teei_gatekeeper_verify] ... success`。

修法：`devices/begonia.toml` 的 `[[owners]]` 再补 `/dev/rpmb0`（`system:system 0660`），
其余同 §12.8。**所以这台机器的完整节点表是：** `/dev/isee_tee0`（gatekeeper 的 TEE 入口）、
`/dev/tz_vfs`（TEE 读写文件的 VFS）、`/dev/ut_keymaster`、`/dev/rpmb0`（TEE 的 SST/RPMB），
外加 `teei_client` / `teei_config` / `teei_fp`。

重启后新镜像 `db9ff61` **没带** `/dev/rpmb0` 这条，所以重启后要先 `chown system:system /dev/rpmb0`
再**重启一次**（或刷下一个把这条补上的镜像），否则又是 §12.10 的局面。这次实测就是：
重启 → `chown` → 重启 → 一次成功。

**刷入 `b5918c9` 后的验证（2026-12-15 14:50，全新一次启动）：**

```
/dev/isee_tee0    crw-rw-rw- system drmrpc
/dev/rpmb0        crw-rw---- system system
/dev/tz_vfs       crw-rw---- system system
/dev/ut_keymaster crw------- system drmrpc
```

`dmesg` 里 TEE 只有 `SST_S | rpmb key matched`，没有一条 `sst write failed` / `soter get cnt failed`；
`gatekeeper --enroll` 成功；`data --credential 1234` 得 `every user's own files can be read`；
TEE 日志两次 `teei_gatekeeper_verify … success`。

> 注意 `data` 命令的"不带凭据"那一次仍然会报 `user 0's own files stay closed`——那是对的：它只开 DE，
> 不会替你输 PIN。解密页/带 `--credential` 的那一次才是 CE。

### 12.11 界面上也通了：开机即进解密页 + 解锁线程补装 DE 钥（2026-12-16）

前面 adb 带口令全程可用，但界面上一直找不到输入框、日志里没有 `characters entered`。两个原因：

1. **加密机型开机停在主页**：`recovery()` 以 `Screen::Home` 起 UI，用户得自己在主页找解密页再点进去
   才会触发 Open。现在读手机自己的 fstab（`data::keyed()`，开机早期即可用），data 加密就直接以
   `Screen::Decrypt` 起，并在 `begin()` 里启动 Open，键盘随锁类型直接出现；未加密机型不变。
2. **Open 与 Unlock 分在两个工作线程**：Open 把 FBE v1 钥加进自己线程的 keyring，Unlock 换了个线程，
   keyring 为空，于是 `/data/misc/keystore/user_0` 显示成乱码名，`older_key()` 找不到
   `synthetic_password_<id>`。修法是在 Unlock 里先跑一次幂等的 `open_without_credential` 把钥装进来
   （已挂载就跳过挂载），与命令行单进程里先 open 后 unlock 完全一样。

全链在手机上验证（提交 `cf0760b` + `f1dff5f`）：
```
[    7.92] the data partition is encrypted: open on the decrypt page
[    8.00] opening the encrypted data partition as the pages come up
[    8.44] the users whose own files are still closed: [0]
[ 3652.11] user 0's own files are asked to open with 4 characters entered
[ 3652.45] the users whose own files are still closed: []
```
TEE 两次 `teei_gatekeeper_verify … success`；`peek --credential 1234` 里 `/data/system_ce/0`、
`/data/media/0` 列明文目录。**这是第一次由用户在解密页上输入 PIN 走通全链。**

### 12.12 密码前的解密：钥要交给内核，不是进程 keyring（2026-12-16）

社区版能明文的 `/data/user_de/0`，我们这版一直乱码。差异在 v1 装钥方式：

- 我们把 v1 钥用 `SYS_add_key` 放进进程的 logon keyring——只有加钥的那个进程能看到明文，
  新的 shell、文件管理器、UI 的其他线程看到的还是乱码；
- 社区用 `FS_IOC_ADD_ENCRYPTION_KEY`（BY_DESCRIPTOR=1）把钥交给**内核**，全系统共享。

改成后者：`fscrypt::add_key_under(mount, raw, descriptor, wrapped)` 按八字节 descriptor 用 ioctl
装钥；共享 DE 钥用 `/data/unencrypted/ref` 里的 descriptor，用户 DE 钥用各 `de/<u>/ref` 里的，
没有 ref 就用 `descriptor_v1(raw, wrapped)`，装前都对 ref 校验一遍再放进去。

刷入 `ee6a66a`，**开机后不输密码**，全新 shell 进程里：

```
/data/user_de/0: android, android.aosp.overlay, android.ext.services, …（明文）
/data/system_de/0: accounts_de.db, spblob, …（明文）
```

与社区版一致。密码后的 CE 仍未改（走 keyring，只在解锁进程可读，UI 同进程已验证明文）。

### 12.13 全自动解密 + CE 也交给内核（2026-12-16）

用户全权授权自动驾驶：不再等屏幕输入，通过 adb 带口令完成 DE+CE，并从全新进程验收。

前一步（§12.12）把 DE 钥交给内核后，CE 钥仍留在进程 keyring，只有解锁进程看得到明文。
改成 CE 也用 `add_key_under`（descriptor = `descriptor_v1(raw, wrapped)`，本机 wrapped=false），
于是三把钥都在内核 keyring：

```
._fscrypt bf82d7abe52d1b61   共享 DE（/data/unencrypted/ref）
._fscrypt 13a6c06ffb87f6c5   用户 0 DE
._fscrypt 95bea89763be4d21   用户 0 CE
```

全自动流程（提交 `99eef82`）：开机自动进解密页 → adb 推 `skyward` →
`skyward data --credential 1234` → `every user's own files can be read`。
从**全新 shell 进程**验收：

```
user_de 明文包名 292；system_ce/0 9 项（accounts_ce.db 头 = SQLite format 3）；media/0 20 项
```

至此所有 FBE 钥都由内核持有、全系统可见，与社区版一致且 CE 也覆盖。

### 12.14 begonia 的 WiFi：内核版本墙已破除，驱动全部加载成功（2026-12-16 晚）

之前以为 begonia 在 recovery 里开不了 WiFi 是因为内核没有 MTK 驱动——错了。认真复查：

- 驱动**在 vendor 分区**：`/vendor/lib/modules/{wmt_drv,wmt_chrdev_wifi,bt_drv,gps_drv,fmradio_drv,wlan_drv_gen4m}.ko`；
- 系统里 WiFi 正常：`wlan0`/`wlan1`/`p2p0` 在，三个驱动 Live，wificond running；
- **版本墙**：模块 vermagic = `4.14.186-gf5482f58b813`，而打包一直用的备份 stock
  recovery 内核 = `4.14.186-g7c18952d3c68`（OTA 后 boot 更新了、recovery 没更新），
  `MODVERSIONS=y` 直接拒：`wmt_drv: disagrees about version of symbol module_layout` + Exec format error；
  `CONFIG_MODULE_FORCE_LOAD` 关闭，`-f` 也没用。

破解（不切 recovery 拿到真内核）：`/product/bin/su`（Magisk）在**系统下**给 root，`dd`
boot 分区并分块 pull；解出其内核正是 `gf5482f58b813`，与模块匹配。给 `skyward-pack recovery`
加可选 `--kernel`，只用它的内核，ramdisk/分区大小/AVB footer/rollback 仍从 stock 取。

刷入匹配内核的 recovery（`4dc46ce-wifi.img`）后真机验证：

```
uname -r  → 4.14.186-gf5482f58b813
insmod wmt_drv.ko / bt_drv / gps_drv / fmradio_drv / wmt_chrdev_wifi / wlan_drv_gen4m
  → 6 个全部 rc=0（之前全部 Exec format error）
cat /proc/modules → wlan_drv_gen4m 2084864 0 Live, wmt_chrdev_wifi, wmt_drv ... 全 Live
```

**剩余缺口**：wlan0 仍未出现。MTK 芯片要先跑用户态 `wmt_loader` → `wmt_launcher -p
/vendor/firmware/ -o 1` → 置 `vendor.connsys.driver.ready=yes` → `wlan_assistant`，
驱动才 probe 出 wlan0。实测 `wmt_loader` 能跑（dmesg 见 `chipid(0x6785)`、ready=yes），
但 Skyward 的 wlan worker 抢先 insmod（顺序错），且 `wlan_assistant` 访问 `/dev/wmtWifi`
被 SELinux 拒（su 上下文）。要把这条 MTK 前置链做进 Skyward：`[wlan]` 增加可选的
驱动前置命令/服务，让加载顺序与手机自己的 `init_connectivity.rc` 一致，并以正确的
上下文启动 wlan_assistant。**内核与模块这一层已经彻底打通**，剩下是用户态初始化顺序。

#### 12.14 续：MTK 前置链真机实测进展（2026-12-16 深夜）

按手机 `init_connectivity.rc` 顺序在 recovery 里实测（内核已匹配 gf5482f5）：

**已成功**：
- `insmod wmt_drv` → `/dev/wmtdetect` 出现；
- `wmt_loader`（前台）→ `rc=0`、`vendor.connsys.driver.ready=yes`；
- `wmt_launcher -p /vendor/firmware/ -o 1` → `mtk_wmtd` daemon 起来；
- dmesg 见 `mtk_wcn_soc_sw_init`（coex 配置全读）、`WMT_UTC_SYNC_CMD OK`、
  `mtk_wcn_wmt_func_ctrl:OPID(3) type(9) ok`——**WMT 芯片初始化成功**；
- 6 个驱动模块全部 insmod 成功、Live。

**卡点**：wlan0 仍未出现，根因是 supplicant 启动方式不兼容：
- 手机自己的 `/vendor/etc/init/android.hardware.wifi.supplicant-service.rc` 用
  `-O/data/vendor/wifi/wpa/sockets -dd -g@android:wpa_wlan0`（**HIDL 模式**），
  而 Skyward 的 `wlan.rs::start_supplicant` 用 `-D nl80211 -c <conf>`（标准文件模式），
  MTK 的 supplicant 不认后者；
- supplicant 还缺库 `android.hardware.wifi.supplicant@1.0.so`，它在本机位于
  `/mnt/system/system/apex/com.android.vndk.current/lib64/`（APEX 未挂在 /apex），
  已把该路径写进 begonia.toml 的 `[wlan].libraries`；
- `wlan_assistant` 要读 `/data/vendor/nvramwifi`、`/data/vendor/macwifi`（persist 里的
  NVRAM/MAC），recovery 未放置，可能因此不打开 WiFi func（dmesg 里 `w:0`）。

**剩余工作（明确的）**：
1. `wlan.rs` 增加一种 HIDL 模式的 supplicant 启动参数（`-O <socket目录> -g@android:wpa_<iface>`），
   由配置开关选择；
2. `[wlan]` 增加"驱动前置命令"支持：按顺序跑 `wmt_loader`（oneshot，等 ready=yes）、
   后台起 `wmt_launcher`/`wlan_assistant`，且放在加载 wlan 驱动之前；
3. 放置 NVRAM/MAC 文件到 `/data/vendor/`（从 persist 读取，复用 firmware 机制）；
4. 全程 adb 连接不稳（大文件/长时间命令频繁掉线），验证需分小步做。

内核与驱动层（之前以为不可能的部分）已彻底打通；剩下是 MTK 用户态 supplicant 模式与
前置链的工程化，属明确但较大的改造。

#### 12.14 续二：第一段完成——抽象 socket 支持，第二段卡点确认（2026-12-16 深夜）

**第一段（已完成，提交 fa2e858 + 本提交）**：
- `skyward-net::Control` 加 `open_abstract(name)`，用 `SocketAddr::from_abstract_name` +
  `connect_addr` 连抽象 namespace socket（给控制连接自己起抽象本地名）；
- `skyward-config::Wlan` 加 `abstract_control: Option<String>`；
- `wlan.rs`：设置后以 `-O<dir> -dd -g@<name>` 启动 supplicant，`Control` 按名字连；
  注意 `-g`/`-O` 必须和值连写成一个参数，否则 wpa_supplicant 打印 usage 退出。
- android 目标 clippy / build 全过。

**真机验证确认第二段卡点**（不是第一段的问题）：
- 库路径修好后 supplicant 不再 `CANNOT LINK`，但 `exit=255`；
- 带 `-i wlan0 -c<conf> -g@... -O<dir>` 时 EXIT=0（daemonize），但进程随即消失、
  抽象 socket 无、`wlan0` 不出现；
- 根因：`wpa_supplicant` 要有 wlan0 接口才能常驻，而 MTK 芯片的 wlan0 要先打开
  WiFi func（`w:0` → `w:1`），由 `wlan_assistant` + NVRAM（`/data/vendor/nvramwifi`、
  `macwifi`，由 `nvram_daemon` 从 NVRAM 分区生成）完成——**这段还没做**。

**所以**：抽象 socket 这段基础设施已经就位且验证编译/设计正确；真正让 wlan0 出现
要先做第二段：放置 NVRAM/MAC 文件、让 wlan_assistant 打开 WiFi func、驱动 probe 出
wlan0，然后 supplicant 才能常驻并由第一段的 Control 控制。

#### 12.14 续三：NVRAM 链打通，wlan_assistant 成功写 NVRAM（2026-12-16 深夜）

第二段进展（真机）：
- nvdata 分区在 recovery 未挂载：`mount -t ext4 -o ro /dev/block/by-name/nvdata /mnt/vendor/nvdata`；
- WiFi NVRAM 在 `/mnt/vendor/nvdata/APCFG/APRDEB/WIFI`（2050 B，`01 00 0a 00 …`）；
- 复制到 `/data/vendor/nvramwifi`、置 `vendor.mtk.nvram.ready=yes` 后启动 `wlan_assistant`，
  dmesg 第一次出现完整 NVRAM 写入：
  `WIFI_open major 483` → `WIFI_write WR-BUF:NVRAM length 2060` →
  `wlanNvramBufHandler length 2048`——**NVRAM 加载成功**（此前 assistant 因找不到文件直接退出）。
  报 `wlanNvramUpdateOnTestMode invalid` 后 write 仍完成，疑似非致命。

仍未通：wlan0 不出现。func 状态日志 `func(9) already on`，`w:0`（WiFi func 未开）；
`wmt_launcher -o 1` 未打开 WiFi func。Skyward 的 wlan worker 会周期性重试并抢先
insmod（日志 `the WLAN did not come up: ... no wlan0`），与手工调试互相干扰。
下一步需要在驱动层确认打开 WiFi func 的确切 ioctl（`/dev/wmtWifi` 的
`WMT_WIFI_ON` 一类），并让 Skyward 的 worker 按唯一顺序执行，避免竞争。

#### 12.14 续四：wpa_supplicant exit=255 零输出，交接点（2026-12-16 深夜）

第二段已打通到 NVRAM 写入成功（见续三），但 supplicant 无法常驻：
- 手机 rc 的参数 `-O/data/vendor/wifi/wpa/sockets -dd -g@android:wpa_wlan0`
  （无 -i/-c）在本机 `exit=255` 且零输出；
- 加 `-i wlan0 -c<conf> -g@... -O<dir>` 同样 `exit=255` 零输出；
- 带 `-i -c -Dnl80211` 且 -g 用分离参数时打印 usage（参数须连写，见 ac25073）；
- 库路径已修（`/mnt/system/system/apex/com.android.vndk.current/lib64`，不再 CANNOT LINK）；
- 排除：无残留 socket、无锁、wmt/NVRAM 均就绪、`vendor.connsys.driver.ready=yes`、
  `vendor.mtk.nvram.ready=yes`、6 个驱动 Live。

推测：MTK 版 wpa_supplicant 依赖 init 通过 `ANDROID_SOCKET_wpa_wlan0` 传入的
socket fd（手机 rc 里 `socket wpa_wlan0 dgram 660 wifi wifi`），或在
`wpa_supplicant_init` 阶段因 HIDL service 注册/抽象 socket 绑定失败而静默 exit(255)。
这不是 Skyward 第一段 Control 的问题——那段已编译/设计验证。

**已固化且可用的成果**（都在提交里）：
1. 内核匹配：`skyward-pack recovery --kernel`（69d7605），recovery 内核 gf5482f5，
   6 个 MTK 驱动 insmod 全部成功；
2. 抽象 socket：`Control::open_abstract` + `[wlan].abstract_control`（fa2e858/ac25073）；
3. NVRAM：begonia.toml 已含 [wlan] 表、库路径、supplicant 参数；
4. 详细复现步骤与 dmesg 证据都在 §12.14 及续。

**未做/交接**：让 MTK supplicant 常驻并打开 WiFi func（w:0→w:1）→ wlan0 probe。
需要在设备上用能拿到 init socket fd 的方式起 supplicant（Skyward services 机制已支持
ANDROID_SOCKET_，见 services.rs），或找到 exit=255 的确切原因（可能需要 vendor 的
libwpa_client 符号或 strace，本机无 strace）。

#### 12.14 续五：exit=255 排除 socket 传递，是 supplicant 自身静默失败（2026-12-16 深夜）

按 ANDROID_SOCKET 方向排查，得到决定性排除证据：
- supplicant 的 interpreter `/system/bin/linker64` 存在，库在
  `/mnt/system/system/apex/com.android.vndk.current/lib64/android.hardware.wifi.supplicant@1.0.so`；
- 用 `/system/bin/linker64` 显式加载 + 正确 LD_LIBRARY_PATH，CANNOT LINK 消失；
- 但前台纯全局模式 `-O<dir> -dd -g@android:wpa_wlan0` 仍 `exit=255`，**零输出、无日志**；
- 去掉 -O、把 -g 换文件路径、加 -i lo 等组合，用 `timeout|head` 时都 EXIT=0——
  说明链接没问题，是 wpa_supplicant 运行时静默 exit(255)；
- LD_DEBUG=libs 也无输出——进程在写日志前就退出。

结论：exit=255 不是缺 ANDROID_SOCKET fd 或库，而是这个 MTK supplicant 在 recovery
环境里 `wpa_supplicant_init` 阶段静默失败（最可能是它要注册 HIDL service
`android.hardware.wifi.supplicant@1.0::ISupplicant`，而 recovery 的 hwservicemanager
没有它、或 SELinux/权限问题）。本机无 strace，无法进一步定位 errno。

**services/ANDROID_SOCKET 方案评价**：Skyward 的 services.rs 已支持带 socket fd 启动
程序，但既然纯 `-g` 模式也在建 socket 前就 exit=255，补 socket fd 不会解决这个失败。
对症方案应转为：让 recovery 的 hwservicemanager 提供 supplicant 需要的 HIDL 接口，
或换用不依赖 HIDL 注册的 wpa_supplicant 二进制。这超出当前代码范围。

到此 MTK WiFi 停在：内核✅ 驱动✅ WMT✅ NVRAM✅ supplicant 常驻❌（vendor 黑盒 exit255）。

#### 12.14 续六：exit=255 根因查明并修复——必须交 ANDROID_SOCKET fd（2026-12-17）

在 `/mnt/system/system/bin/strace`（手机 system 分区自带）抓到 exit=255 的确切原因：

```
socket(AF_UNIX, SOCK_DGRAM) = 3
setgid(1010); setuid(1010)
writev(... "Global control interface '@andro..." ...)
writev(... "Failed to open Android control socket ...")
exit_group(-1)  → 255
```

`-g@android:wpa_wlan0` 走的是 AOSP 的 `android_get_control_socket()`：它读
`ANDROID_SOCKET_wpa_wlan0` 环境变量拿到 fd，**不会自己 bind 抽象 socket**。手机 init 用
`socket wpa_wlan0 dgram 660 wifi wifi` 创建并传 fd；recovery 里没人传，于是失败退出。

修复（提交 `f863a80`）：`wlan.rs` 在抽象控制模式下
1. 创建 `AF_UNIX/SOCK_DGRAM` 并 bind 到 `/dev/socket/wpa_wlan0`；
2. 以 `ANDROID_SOCKET_wpa_wlan0=<fd>` 传环境变量；
3. `pre_exec` 里 `fcntl(fd, F_SETFD, 0)` 清 CLOEXEC 让 fd 穿过 exec；
4. 以 `-O<dir> -dd -g@android:wpa_wlan0` 启动 supplicant。

真机验证：用一个带同样逻辑的独立小工具（`target/wpa-test.c`）测试——supplicant **不再 exit=255，
常驻运行**（`/dev/socket/wpa_wlan0` 建立、`getsockname` 成功、bind / binder 正常）。无
`Failed to open Android control socket`、无 `Failed to initialize`。

**剩余（下一段）**：wlan0 仍不出现。驱动已绑定 `/sys/bus/platform/drivers/wlan/18000000.wifi`，
模块全 Live，WMT ready=yes，NVRAM 已由 wlan_assistant 写入（WR-BUF:NVRAM length 2060），
supplicant 已常驻，但 driver probe 没有创建 wlan0——WiFi func 未打开（MTK 私有
func-control/ioctl 序列）。需在 MTK 驱动层确认打开 wifi func 的调用。

### 12.15 MTK WiFi 全部打通（2026-12-17）

从内核到 supplicant 的所有环节在 begonia 上跑通，`skyward wlan` 诊断显示 Starting → On，
wlan0/wlan1/p2p0 出现。完整链条（每步都有真机证据）：

1. **内核匹配**：模块 vermagic gf5482f5，打包用 `--kernel` 换内核，recovery 内核同版；
2. **驱动**：6 个 MTK 模块 insmod 全成功；
3. **芯片前置链**（新增 `[wlan].setup`，按手机 init 顺序）：
   - `wmt_loader`（oneshot，等 vendor.connsys.driver.ready=yes）：下载固件、识别 chipid；
   - `wmt_launcher -p /vendor/firmware/ -o 1`（daemon）：保持芯片供电；
   - shell 步骤：挂 nvdata、复制 APCFG/APRDEB/WIFI 到 /data/vendor/nvramwifi、
     setprop vendor.mtk.nvram.ready、启动 wlan_assistant（写 NVRAM 到驱动，dmesg WR-BUF:NVRAM）；
4. **func on**：`writes = [{path="/dev/wmtWifi", value="1"}]` —— 反汇编
   libwifi-hal.so 的 wifi_change_driver_state 发现就是 `open("/dev/wmtWifi", O_WRONLY)`
   后写字符串 "1"。dmesg 出现 `wmt_func_wifi_on`、`w:2`，驱动 register_netdev 出 wlan0；
5. **supplicant**：`-g@android:wpa_wlan0` 走 android_get_control_socket，必须把 init 的
   socket fd 通过 `ANDROID_SOCKET_wpa_wlan0` 交接（strace 确认缺它就 exit 255）；
   socket 是文件 `/dev/socket/wpa_wlan0`（冒号后的名字），Control 连它而非抽象地址。

提交：`69d7605`(--kernel)、`fa2e858`/`ac25073`/`f863a80`(socket 交接)、
`36676b4`/`4d41689`([wlan].setup)、`3e342d2`(socket 路径修正 + wlan 诊断命令)。

最终镜像 `target/begonia/skyward-begonia-3e342d2-wifi-final.img`
SHA-256 c635f1c095356ae4bb9dc98b65650dc75cd8610988547f21cdfb1e893e969a01。

诊断命令 `skyward wlan --seconds N` 直接跑 UI 同样的 bring-up 并打印 power 状态，
不用触摸屏幕即可验收 WiFi。

### 12.16 扫描修好：supplicant 要先添加接口（2026-12-17）

WiFi 起来后（power: On）但扫描列表为空。诊断发现：

- 全局控制 socket（/dev/socket/wpa_wlan0）上 `INTERFACES` 返回空——supplicant 没有任何接口；
- `SCAN` 在全局 socket 上回 `UNKNOWN COMMAND`（它是接口级命令）；
- strace 显示 `INTERFACE_ADD wlan0` 之后 supplicant 在 `/skyward/run/supplicant/sockets/wlan0`
  创建了**接口控制 socket**，接口命令要发到那里。

修复（提交 7cac73c）：`start()` 里启动 supplicant 后，先用全局 socket 发
`INTERFACE_ADD <interface>`，再打开接口控制 socket `/skyward/run/supplicant/sockets/<if>`
作为 control/monitor。`skyward wlan --scan` 真机验证：Starting → On → 扫描出 7 个真实网络
（HXGJ-8、919、ChinaNet-MwDD…）。

镜像 `target/begonia/skyward-begonia-7cac73c-wifi-scan.img`
SHA-256 7206c0a8eac02dcdddecb04d22ce640d0cde81030fa9cb4d6e223949c0099798。

### 12.17 MTP：同时提供内部存储与 SD 卡（2026-12-17）

用户反馈：MTP 只有内部存储，解密后还应有 SD 卡；未解密时应只显示 SD 卡。

原因：`skyward-mtp` 的 responder 只支持**一个** storage（`offered: Option<Storage>`，
固定 `STORAGE_ID`），`ui.rs::offered_top` 也只能返回一个路径，所以解密后只有 `/sdcard`。

改法（提交 a241203）：
- `Storage` 加 `card: bool`，两个 storage id：`0x00010001`（内部存储）与 `0x00010002`（SD 卡）；
- `Responder` 持有 `offered: Vec<Storage>` 与 `stores: Vec<Store>`，每个 Store 有独立
  handle 基数（SD 卡 `0x1000_0000`），对象 handle 不冲突，对象属性里的 STORAGE_ID
  按所属存储给出；
- `GET_STORAGE_IDS` 返回全部 storage；`GET_STORAGE_INFO`/`GET_OBJECT_HANDLES` 按 id 找；
  `object_prop_list` 支持通配符时跨全部 store；
- `ui.rs`：`offered_tops()` 解密后 → `[/sdcard, /mnt/card]`；未解密 → `[/mnt/card]`；
  擦除/安装期间撤下全部存储。

真机验证（a241203 镜像，MTP 日志）：
```
[ 12.0] mtp: the computer is offered ["/mnt/card"]              ← 未解锁：仅 SD 卡
[ 35.1] mtp: the computer is offered ["/sdcard", "/mnt/card"]   ← 解锁后：内部存储 + SD 卡
```
新增单元测试 `a_card_beside_the_internal_storage_has_its_own_id_and_handles`：
两个 storage id、各自 handle 不冲突、对象属性 storage id 正确。

### 12.18 MTP 名称与 Android 标准挂载点（2026-12-17）

用户反馈：MTP 的 SD 卡名称错误、recovery 内部存储与 SD 卡的挂载点错误。

- **MTP 名称**：多存储改动后两个 storage 都用了内部存储的 `storage_name`（"内部存储设备"），
  电脑上两项同名。现给 SD 卡单独的本地化名称 `card_name`（"SD 卡" / "SD card" …），
  写入全部 15 个 locale 的 `[transfer]`；`fmt::card_name(lang)` 供 `ui.rs` 按 card 区分。
- **挂载点**：按 Android 标准：
  - 内部共享存储仍是 `/sdcard`（`/data/media/0` bind），并新增
    `/storage/emulated/0 -> /sdcard`、`/storage/self/primary -> /storage/emulated/0`；
  - SD 卡不再占用 `/sdcard`：用 vfat UUID（`toybox blkid`，`probe::uuid()`）命名为
    `/storage/<UUID>` → `/mnt/card`（本机 `829D-18FC`）；拔卡/关闭时清掉链接。
- 未解锁：`/sdcard` 为空目录（不再是卡）；只有 `/storage/829D-18FC -> /mnt/card`。

真机验证（aed294d 镜像）：
```
未解锁: /storage/829D-18FC -> /mnt/card；/sdcard 空
解锁后: /storage/emulated/0 -> /sdcard；/storage/self/primary -> /storage/emulated/0
Windows: "SD 卡" 与 "内部存储设备" 两个存储，各自独立
```

### 12.19 Wi-Fi 第二次起不来：接口控制 socket 残留（2026-12-18，b46f660）

现象：一次 `skyward wlan` 诊断（On → 扫描 → 退出时 Off）成功跑完后，再跑就
`power: Failed("wpa_supplicant did not take wlan0: FAIL")`，Wi-Fi 起不来。

根因：supplicant 在 INTERFACE_ADD 时于 `-O` 目录建接口控制 socket
（`/skyward/run/supplicant/sockets/wlan0`），上一次的残留会挡住下一次的 bind →
wpa_supplicant 对 INTERFACE_ADD 回 FAIL。非抽象分支本来就有“开跑前删旧 socket”，
抽象控制（MTK）分支漏了。修复：`start_supplicant` 抽象分支 spawn 前把
`sockets/<iface>` 删掉（存在才删）。

真机验证（b46f660）：连续 4 次 On/Off 周期都 power: On + 扫到网络；手工在
`sockets/wlan0` 放一个残留文件也能被清掉并正常起来。
`skyward wlan` 的 supplicant stderr 改写到 `/skyward/run/wpa_supplicant.log`
（该 supplicant 的 debug 输出不走 stderr，文件为空，留作以后）。

### 12.20 MTP 多存储改造的代码审查与修复（2026-12-18）

两个独立审查（含 subagent）对 a241203 的多存储改造做了逐行审查，发现并修复如下：

**已修（真机/单测验证）：**
1. **[critical] `object_handles` 通配符 id + 具体 parent handle 必然失败**：
   改造后对 id=0/0xFFFFFFFF 遍历全部 store，把同一个 parent handle 发给每个 store，
   别的 store 不认识该 handle → INVALID_PARENT_OBJECT。修复：parent 是具体 handle 时
   用 `store_of(parent)` 只查拥有它的 store。
2. **[critical] `wanted` 过滤跨 store 污染**：`retain` 作用在累积 handles 上却用当前
   store 的名字判断，前序 store 的 handle 被当作空名丢弃。修复：只对本次 store 的
   found 过滤。
3. **[major] `fd()` 只监听第一个 store 的 inotify**：SD 卡上的文件变化不唤醒服务线程。
   修复：Responder 持有一个 epoll，纳入所有 store 的 inotify fd，`fd()` 返回它。
4. **[major] `copy_object` 跨存储复制不返回新 handle**：违反 MTP CopyObject 规范。
   修复：总是 add 到目标 store 并返回 made handle。
5. **[major] `send_object_info` 空数据询问硬编码 STORAGE_ID**：card-only 电话被答复
   内部存储 id。修复：从 cmd 参数取 id 并按 storage_id 逻辑解析。
6. **[major] `storage_named` 丢失 offered 非空守卫**：无 storage 时通配符 id 仍返回 OK。
   修复：恢复 `!offered.is_empty()` 前置。
7. **[major] `offer()` 对所有 after id 发 STORE_ADDED**：已存在的 storage 被重复通知。
   修复：只对 before 中没有的 id 发 STORE_ADDED。
8. **[high, 跨机型] `Transfer::start` 把 offered 填满导致 SD 卡永不 remount writable**：
   原逻辑 start 时 offered 留空，第一次 offer 检测到 had→has 跃迁才 remount；改造后
   start 就填了 CARD，跃迁永远不发生，卡全程只读。修复：start 时 offered 留空（但
   service 已 offer tops，电脑仍从第一刻看到存储），remount 交给第一次 offer_storage
   的跃迁。真机验证：冷启动卡 ro → 开启传输后 rw，写探针 WRITABLE。

**未改（评估为可接受/minor）：**
- `store_of` 依赖 stores 按 base 升序：当前所有调用方（ui.rs）都是 internal 在前、card
  在后，且 handle 用 base 区分；违反顺序只会报 INVALID_OBJECT_HANDLE 而非读错文件。
- wildcard id 的 move 目标解析为第一个 storage：跨存储移动被拒是安全行为，客户端罕见。
- `close()` 无条件删 /storage 链接：FBE 机型不建这些链接，影响有限。

**验证：** mtp 单测 36/36（含新增 3 项回归测试：card-only 探针、通配符+具体 parent、
多 store fd 唤醒）；device-test 19/19；真机端到端确认卡可写。

#### 审查补充（2026-12-18 续）

- `close()` 原来无条件删 /storage 的两个链接，改为只删**指向自己建的 target**
  （/storage/self/primary→/storage/emulated/0、/storage/emulated/0→/sdcard）的链接，
  不再误删别的组件建的链接。
- device-test 补两项回归，防止「卡全程只读」的高危 bug 再现：写探针确认卡 rw、
  日志无 `file transfer did not start`。测试从 19 → **21 项**。
- 最终镜像 `skyward-begonia-final.img` 已刷入，md5 `1a0c296f…` 与本地 release 一致，
  21/21 全过。
