use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use skyward_config::{ramdisk, DeviceConfig};
#[cfg(target_os = "android")]
use skyward_programs::secure::Started;
use skyward_sys::{bcb, Power};
use skyward_vab::SnapshotState;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
mod alias;
mod backup;
#[cfg(target_os = "android")]
mod decrypt;
#[cfg(target_os = "android")]
mod filework;
#[cfg(target_os = "android")]
mod haptics;
#[cfg(target_os = "android")]
mod input;
#[cfg(target_os = "android")]
mod keys;
#[cfg(target_os = "android")]
mod merge;
#[cfg(target_os = "android")]
mod partwork;
#[cfg(target_os = "android")]
mod pty;
#[cfg(target_os = "android")]
mod readings;
#[cfg(target_os = "android")]
mod relabel;
#[cfg(any(target_os = "android", test))]
mod reset;
#[cfg(target_os = "android")]
mod secure;
#[cfg(target_os = "android")]
mod services;
#[cfg(target_os = "android")]
mod settings;
#[cfg(target_os = "android")]
mod systems;
#[cfg(target_os = "android")]
mod ui;
#[cfg(target_os = "android")]
mod updates;
#[cfg(any(target_os = "android", test))]
mod waveform;
#[cfg(target_os = "android")]
mod wipe;
#[cfg(target_os = "android")]
mod wlan;

#[derive(Parser)]
#[command(name = "skyward", version, about = "Skyward recovery")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print what the About page shows, plus a partition summary.
    Info {
        /// Device configuration, e.g. devices/nezha.toml.
        #[arg(long)]
        config: String,
    },
    /// Print the suffix of the slot the phone runs from and, where the
    /// phone's boot control runs, what it holds of each slot.
    Slot,
    /// List modules in dependency load order from a source directory.
    Modules {
        #[arg(long, default_value = "/vendor/lib/modules")]
        source: String,
    },
    /// Load kernel modules and their dependencies from the configured
    /// sources; with no names, the configuration's own list.
    Load {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        names: Vec<String>,
    },
    /// Run as the recovery service (what init starts as /system/bin/recovery).
    Recovery,
    /// Reboot through init: system, recovery, fastboot, bootloader, edl, or
    /// off.
    Reboot { target: String },
    /// Print the bootloader control block in misc.
    Bcb,
    /// Print the logical partition metadata in super.
    Lp {
        /// The super partition, or an image of its start.
        #[arg(long = "super", default_value = "/dev/block/by-name/super")]
        super_dev: PathBuf,
        /// Metadata slot: 0 for _a, 1 for _b. Defaults to the booted slot.
        #[arg(long)]
        slot: Option<u32>,
    },
    /// Tell what a package or image is, the way the installer reads it.
    Identify { file: PathBuf },
    /// Discard all a block device holds and write zeros over its start, as
    /// a factory reset erases the data partition.
    #[cfg(target_os = "android")]
    Discard { device: PathBuf },
    /// Make a filesystem on a block device, f2fs or ext4, as a factory
    /// reset makes /metadata afresh.
    #[cfg(target_os = "android")]
    Mkfs { device: PathBuf, filesystem: String },
    /// Map the booted slot's partitions from super and mount them read-only.
    Mount,
    /// Unmount what `mount` mounted and remove its device-mapper devices.
    Umount,
    /// Print where an update stands: its state, the slot it came from, each
    /// snapshot as libsnapshot keeps it and as the kernel maps it, and the
    /// kernel's snapshot targets.
    Update,
    /// Merge the update into the slot the phone runs from, starting the
    /// merge where it has not begun, and follow it to its end.
    #[cfg(target_os = "android")]
    Merge,
    /// Keep the configuration's programs that this phone runs, and those
    /// its partitions name for its keys, going until stopped.
    #[cfg(target_os = "android")]
    Services {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
    },
    /// Print what the installed system's partitions say to do to use the
    /// phone's keys, in order, and do none of it. A build of the hardware
    /// the phone's init names as the phone starts is named first where it
    /// has no name yet.
    #[cfg(target_os = "android")]
    Keys,
    /// List the display connectors, their modes, CRTCs and planes.
    #[cfg(target_os = "android")]
    Kms {
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Play the vibration motor's click once, or the ticks of the screen
    /// going off by the power key, saying how strongly and for how long.
    #[cfg(target_os = "android")]
    Haptic {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        /// Where on the strength slider, from 0 at its left end to 1 at its
        /// right.
        #[arg(long, default_value_t = skyward_ui::app::SLIDER_START)]
        position: f32,
        /// Play the ticks of the screen going off instead of the click.
        #[arg(long)]
        ticks: bool,
    },
    /// Save what the panel shows, as raw RGBA files cap-000.rgba onwards.
    #[cfg(target_os = "android")]
    Capture {
        out: PathBuf,
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Pause between captures, in milliseconds.
        #[arg(long, default_value_t = 100)]
        interval: u64,
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Set the system clock from the RTC and the offset Android keeps on
    /// persist, as the recovery does when it starts, and print the time in
    /// China, whose zone the clock keeps until the installed system's is
    /// known or another is chosen.
    #[cfg(target_os = "android")]
    Clock,
    /// Say whether a service has registered with the phone's service
    /// directory, such as android.hardware.security.keymint.IKeyMintDevice/default.
    #[cfg(target_os = "android")]
    Service { name: String },
    /// Report the phone's key service and, given a key directory Android
    /// wrote, unwrap the key it holds and say how long it is.
    #[cfg(target_os = "android")]
    Keymint {
        #[arg(long, default_value = "/metadata/vold/metadata_encryption/key")]
        key: PathBuf,
        /// Report instead what the key service keeps under this name, such
        /// as profile_key_name_decrypt_999.
        #[arg(long)]
        alias: Option<String>,
    },
    /// Say what the phone's credential service answers, which takes no
    /// credential and changes nothing; with `--enroll`, also write a
    /// password of the program's own at that slot and check it back both
    /// ways, which no credential of any user is touched by.
    #[cfg(target_os = "android")]
    Gatekeeper {
        #[arg(long)]
        enroll: Option<u32>,
    },
    /// Print the encryption policy a folder of the data partition is under.
    #[cfg(target_os = "android")]
    Fspol {
        path: PathBuf,
    },
    /// Open the data partition first, so the folder's key is in this
    /// program's keyring, then list or read what `path` is.
    #[cfg(target_os = "android")]
    Peek {
        path: PathBuf,
        /// The screen lock's credential, where the user's own files are to
        /// be opened before what `path` is is read.
        #[arg(long)]
        credential: Option<String>,
    },
    /// Say what the phone's weaver says of itself, which reads no slot and
    /// changes nothing.
    #[cfg(target_os = "android")]
    Weaver,
    /// Bring the phone's WLAN up the way the Wi-Fi page does, print how it
    /// stands for a few seconds, and end. A diagnostic: it needs the device
    /// configuration that names the WLAN.
    #[cfg(target_os = "android")]
    Wlan {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: std::path::PathBuf,
        /// How long to watch after asking the WLAN on, in seconds.
        #[arg(long, default_value_t = 12)]
        seconds: u64,
        /// After the WLAN is on, ask it to scan and print what it found.
        #[arg(long)]
        scan: bool,
    },
    /// Open the data partition with the key the phone keeps for it, check
    /// it and mount it writable as the phone does, and open each user's
    /// files that open; the owner's shared storage then shows at /sdcard.
    #[cfg(target_os = "android")]
    Data {
        /// What a user would type at their screen lock, where one is set.
        /// A wrong one is counted against that user by the phone's secure
        /// world, the same as a wrong try on the screen itself.
        #[arg(long)]
        credential: Option<String>,
        /// Close the data partition instead, as a factory reset does before
        /// it erases it: every other program holding it ends first.
        #[arg(long, conflicts_with = "credential")]
        close: bool,
    },
    /// Drive the panel and touchscreen with the recovery UI.
    #[cfg(target_os = "android")]
    Ui {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: std::path::PathBuf,
        #[arg(long, default_value = "/skyward/MiSansVF.ttf")]
        font: std::path::PathBuf,
        /// The terminal's monospaced typeface.
        #[arg(long, default_value = "/skyward/KirkMono-Regular.ttf")]
        mono: std::path::PathBuf,
        /// Open on the unlock page instead of the home page.
        #[arg(long)]
        unlock: bool,
        /// After each frame, also write it as raw RGBA to this file.
        #[arg(long)]
        dump: Option<std::path::PathBuf>,
    },
}

fn main() -> Result<()> {
    // init starts the recovery service by path with no arguments.
    let started_as = std::env::args_os().next().unwrap_or_default();
    let name = Path::new(&started_as).file_name().unwrap_or_default();
    if name == "recovery" {
        return recovery();
    }
    // Install scripts run the commands linked to this binary by their names.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = skyward_install::commands::run(name, &args) {
        std::process::exit(code);
    }
    match Cli::parse().cmd {
        Cmd::Info { config } => info(&config),
        Cmd::Slot => slot(),
        Cmd::Modules { source } => modules(&source),
        Cmd::Load { config, names } => {
            let cfg = DeviceConfig::load(&config)?;
            let names = if names.is_empty() { cfg.modules.load.clone() } else { names };
            for path in load_modules(&cfg, &names)? {
                println!("{}", path.display());
            }
            Ok(())
        }
        Cmd::Recovery => recovery(),
        Cmd::Reboot { target } => {
            let p = Power::parse(&target).ok_or_else(|| anyhow!("unknown target {target:?}"))?;
            skyward_sys::power(p)
        }
        Cmd::Bcb => {
            let b = bcb::read(&bcb::misc())?;
            println!("command = {:?}", b.command);
            println!("args    = {:?}", b.args);
            println!("request = {:?}", b.request());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Discard { device } => skyward_block::erase::discard(&device),
        #[cfg(target_os = "android")]
        Cmd::Mkfs { device, filesystem } => skyward_block::erase::make(&device, &filesystem, &[], false),
        Cmd::Lp { super_dev, slot } => lp(&super_dev, slot),
        Cmd::Update => update(),
        #[cfg(target_os = "android")]
        Cmd::Merge => {
            let slot = booted_slot()?;
            let start = skyward_vab::standing(slot)? == skyward_vab::Standing::Waiting;
            let end = merge::run(slot, start, &mut |m| println!("{m:?}"))?;
            println!("ended {end:?}");
            Ok(())
        }
        Cmd::Identify { file } => identify(&file),
        Cmd::Mount => {
            let mounts = skyward_vab::mount_partitions(booted_slot()?)?;
            for d in &mounts.damaged {
                println!("damaged: {d}");
            }
            for m in &mounts.partitions {
                println!("{:<14} {:<16} {:<18} {}", m.partition, m.device.display(), m.mount_point.display(), m.filesystem);
            }
            Ok(())
        }
        Cmd::Umount => skyward_vab::unmount_partitions(booted_slot()?),
        #[cfg(target_os = "android")]
        Cmd::Services { config } => {
            let slot = booted_slot()?;
            let props = skyward_info::installed_props(slot)?;
            let cfg = DeviceConfig::load(&config)?;
            let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
            let libraries = secure::libraries()?;
            services::start(&services, libraries.as_deref())?;
            keys::start(&keys::found(slot, libraries.as_deref())?.steps?, &module_folders(&cfg)?)?;
            loop {
                std::thread::park();
            }
        }
        #[cfg(target_os = "android")]
        Cmd::Keys => {
            for line in keys::describe(&keys::found(booted_slot()?, secure::libraries()?.as_deref())?.steps?) {
                println!("{line}");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Kms { card } => {
            print!("{}", skyward_ui::surface::kms::report(&card)?);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Haptic { config, position, ticks } => {
            let haptics = DeviceConfig::load(&config)?.haptics.context("the configuration describes no vibration motor")?;
            haptics::probe(&haptics, position, ticks)
        }
        #[cfg(target_os = "android")]
        Cmd::Capture { out, count, interval, card } => {
            std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            for i in 0..count {
                let t0 = std::time::Instant::now();
                let c = skyward_ui::surface::kms::capture(&card)?;
                let path = out.join(format!("cap-{i:03}.rgba"));
                std::fs::write(&path, &c.data).with_context(|| format!("write {}", path.display()))?;
                println!("{} {}x{} in {} ms", path.display(), c.w, c.h, t0.elapsed().as_millis());
                std::thread::sleep(std::time::Duration::from_millis(interval));
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Clock => {
            let ms = skyward_sys::clock::set_from_rtc()?;
            let china = skyward_ui::app::listed(skyward_ui::app::FIRST_ZONE).context("the first zone is one listed")?;
            println!("{}", skyward_ui::fmt::datetime(skyward_ui::Lang::En, (ms / 1000) as i64, skyward_ui::fmt::rules(china)));
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Service { name } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let described = if skyward_binder::service::declared(&binder, &name)? { "described" } else { "not described" };
            let running = match skyward_binder::service::find(&binder, &name)? {
                Some(_) => "registered",
                None => "not registered",
            };
            println!("{name} is {described} and {running}");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Keymint { key, alias } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let hardware = skyward_binder::driver::Binder::hardware()?;
            let service = match skyward_crypto::Service::open(&binder) {
                Ok(service) => service,
                Err(newer) => skyward_crypto::Service::open_hardware(&hardware).map_err(|older| older.context(format!("the newer key service did not answer: {newer:#}")))?,
            };
            let hw = service.hardware()?;
            println!("keymint {} version {} at security level {} by {}", hw.name, hw.version, hw.security_level, hw.author);
            if let Some(alias) = alias {
                let held = skyward_crypto::keystore2::key_blob(Path::new(skyward_crypto::keystore2::DATABASE), &alias)?;
                println!("{alias} is a key of {} bytes", held.len());
                for (tag, value) in service.authorizations(&held, &[])? {
                    println!("  tag {tag} = {value} ({value:#x})");
                }
                match service.usable(&held, &[]) {
                    Ok(()) => println!("the key service unwraps it and will use it"),
                    Err(e) => println!("the key service will not use it: {e:#}"),
                }
                return Ok(());
            }
            let stored = skyward_crypto::keystore::StoredKey::load(&key)?;
            for (tag, value) in stored.authorizations(&service)? {
                println!("  tag {tag} = {value}");
            }
            let raw = stored.unwrap(skyward_crypto::keystore::Unwrap::Hardware(&service))?;
            println!("{} holds a key of {} bytes", key.display(), raw.len());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Gatekeeper { enroll } => {
            let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
            let gatekeeper = skyward_crypto::gatekeeper::Gatekeeper::open(&binder, &hardware)?;
            println!("the credential service answers for {}", gatekeeper.serves()?);
            match gatekeeper.version() {
                Ok(Some(version)) => println!("it serves version {version} of that interface"),
                Ok(None) => println!("it numbers its version in its own name"),
                Err(e) => println!("it will not say which version it serves: {e:#}"),
            }
            // A credential belonging to no one, which the secure world
            // cannot recognise and counts against nobody. What comes back
            // says whether the service takes a check at all, apart from
            // whether it recognises what it is given.
            match gatekeeper.verify(NOBODY, &[], &[]) {
                Ok(_) => println!("it took a credential belonging to no one"),
                Err(e) => println!("asked about a credential belonging to no one it says: {e:#}"),
            }
            if let Some(slot) = enroll {
                // A password of the program's own: the calls it goes
                // through are the ones a screen lock's own go through, and
                // no slot that holds one is touched.
                match gatekeeper.rehearse(slot, b"a password of the program's own") {
                    Ok(report) => print!("{report}"),
                    Err(e) => println!("a password of the program's own at slot {slot} was not taken: {e:#}"),
                }
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Fspol { path } => {
            use std::os::fd::AsRawFd;
            let dir = std::fs::File::open(&path).with_context(|| format!("open {}", path.display()))?;
            // The query the recovery's own fscrypt code makes: the size of
            // the policy first, then the policy itself, twenty-four bytes.
            const GET_POLICY: u32 = 0xc009_6616;
            const POLICY_BYTES: usize = 24;
            let mut buf = [0u8; 8 + POLICY_BYTES];
            buf[..8].copy_from_slice(&(POLICY_BYTES as u64).to_ne_bytes());
            let made = unsafe { libc::ioctl(dir.as_raw_fd(), GET_POLICY as libc::Ioctl, buf.as_mut_ptr()) };
            if made != 0 {
                println!("{}: {}", path.display(), std::io::Error::last_os_error());
                return Ok(());
            }
            let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
            println!("{}: version {}, contents {} files {}, flags {} body {}", path.display(), buf[8], buf[9], buf[10], buf[11], hex(&buf[8..32]));
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Peek { path, credential } => {
            // Open the data partition the way the page does, so the folder's
            // key is in this program's own keyring before anything is read.
            match crate::decrypt::with_data_keys(skyward_crypto::data::open_without_credential) {
                Ok(opening) => {
                    if let (Some(credential), Some(user)) = (&credential, opening.closed.iter().find(|c| !c.made_up).map(|c| c.user)) {
                        let done = crate::decrypt::with_key_service(|service| skyward_crypto::data::unlock(service, &opening.closed, user, credential.as_bytes()));
                        match done {
                            Ok(still) => println!("the user's own files: {} still closed", still.len()),
                            Err(why) => println!("the user's own files: {why}"),
                        }
                    }
                }
                Err(why) => println!("the data partition: {why}"),
            }
            match std::fs::read(&path) {
                Ok(raw) if raw.len() <= 768 => {
                    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
                    println!("{}: {} bytes\n{hex}", path.display(), raw.len());
                }
                Ok(raw) => println!("{}: {} bytes, first {:02x?}", path.display(), raw.len(), &raw[..raw.len().min(48)]),
                Err(e) if e.kind() == std::io::ErrorKind::IsADirectory || path.is_dir() => match std::fs::read_dir(&path) {
                    Ok(entries) => {
                        println!("{}: a folder", path.display());
                        for entry in entries.flatten() {
                            println!("  {:?}", entry.file_name());
                        }
                    }
                    Err(e) => println!("{}: {e}", path.display()),
                },
                Err(e) => println!("{}: {e}", path.display()),
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Wlan { config, seconds, scan } => {
            let cfg = DeviceConfig::load(&config)?;
            let w = cfg.wlan.clone().context("the configuration names no WLAN")?;
            let modules: Vec<std::path::PathBuf> = cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect::<Result<Vec<_>>>()?;
            let libraries = crate::secure::libraries().ok().flatten();
            let servers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let worker = wlan::Worker::start(w.clone(), modules, libraries, servers)?;
            worker.send(wlan::Command::On);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
            let mut last = String::new();
            let mut scanned = false;
            while std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let said = worker.told();
                let state = said.wlan;
                let traffic = said.traffic;
                if let Some(state) = state {
                    let text = format!("{:?}", state.power);
                    if text != last {
                        println!("power: {text}");
                        last = text;
                    }
                    if scan && state.power == skyward_net::wlan::Power::On && !scanned {
                        println!("asking for a scan");
                        worker.send(wlan::Command::Scan);
                        scanned = true;
                    }
                    if !state.networks.is_empty() {
                        println!("networks: {}", state.networks.len());
                        for n in &state.networks {
                            println!("  {} ({})", n.name.replace('\0', "?"), n.signal);
                        }
                    }
                }
                if let Some(t) = traffic { let _ = t; }
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Weaver => {
            let binder = skyward_binder::driver::Binder::open()?;
            let c = skyward_crypto::weaver::Weaver::open(&binder)?.config()?;
            println!("the weaver has {} slots, keeps keys of {} bytes and values of {} bytes", c.slots, c.key_bytes, c.value_bytes);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { close: true, .. } => {
            wipe::release_data()?;
            println!("the data partition is closed");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { credential, close: false } => {
            use skyward_crypto::data;
            let binder = skyward_binder::driver::Binder::open()?;
            // A partition the phone's table has encrypted in no way opens
            // with no key service.
            let hardware = skyward_binder::driver::Binder::hardware()?;
            let service = match data::keyed()? {
                true => Some(match skyward_crypto::Service::open(&binder) {
                    Ok(service) => service,
                    Err(newer) => skyward_crypto::Service::open_hardware(&hardware).map_err(|older| older.context(format!("the newer key service did not answer: {newer:#}")))?,
                }),
                false => None,
            };
            let opening = data::open_without_credential(service.as_ref())?;
            match &opening.mounted {
                Some(mounted) => {
                    if let Some(checked) = &mounted.checked {
                        print!("{}", checked.said);
                        println!("the check of {} ended with {}", mounted.mapped.display(), checked.status);
                    }
                    println!("{} holds {} at {}", mounted.mapped.display(), mounted.filesystem, data::MOUNT);
                }
                None => println!("{} is mounted already", data::MOUNT),
            }
            if let Some(name) = opening.shared {
                let named: String = name.iter().map(|b| format!("{b:02x}")).collect();
                println!("the key for the files that belong to no one user is named {named}, as {}/unencrypted/ref records", data::MOUNT);
            }
            let mut closed = opening.closed;
            let asked = closed.iter().find(|c| !c.made_up).map(|c| c.user);
            if let (Some(credential), Some(user), Some(service)) = (&credential, asked, &service) {
                closed = data::unlock(service, &closed, user, credential.as_bytes())?;
            }
            for c in &closed {
                match &c.why {
                    Some(why) => println!("user {}'s own files stay closed: {why}", c.user),
                    None => println!("user {}'s own files stay closed", c.user),
                }
            }
            if closed.is_empty() {
                println!("every user's own files can be read");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Ui { config, font, mono, unlock, dump } => {
            let cfg = DeviceConfig::load(&config)?;
            let start = if unlock { skyward_ui::app::Screen::Decrypt } else { skyward_ui::app::Screen::Home };
            // The programs the recovery service started for the phone's
            // keys are read from the partitions again, as it read them;
            // where they do not show, it started none.
            let mut programs = cfg.services.clone();
            match booted_slot().and_then(|slot| keys::found(slot, secure::libraries()?.as_deref())?.steps) {
                Ok(steps) => programs.extend(keys::programs(&steps)),
                Err(e) => eprintln!("the programs of the phone's keys are not known: {e:#}"),
            }
            mount_settings_place(&cfg)?;
            let kept = settings::read(ui::settings_place(&cfg))?;
            skyward_sys::usb::set_adb(kept.adb());
            ui::run(&cfg, &programs, &font, &mono, kept, bcb::Request::default(), start, dump.as_deref())
        }
    }
}

fn booted_slot() -> Result<skyward_vab::Slot> {
    skyward_vab::current_slot()?.context("not an A/B device")
}

fn lp(super_dev: &Path, slot: Option<u32>) -> Result<()> {
    let slot = match slot {
        Some(n) => n,
        None => booted_slot()?.number(),
    };
    let md = skyward_lp::read(super_dev, slot)?;
    let g = md.geometry;
    println!("slot {slot}: version {}.{}, flags {:#x}", md.major_version, md.minor_version, md.header_flags);
    println!(
        "geometry: {} metadata slots of {} bytes, logical block {} bytes",
        g.metadata_slot_count, g.metadata_max_size, g.logical_block_size
    );
    for d in &md.damaged {
        println!("damaged: {d}");
    }
    for d in &md.block_devices {
        println!(
            "device {}: first sector {}, {} bytes, alignment {} offset {}",
            d.partition_name, d.first_logical_sector, d.size, d.alignment, d.alignment_offset
        );
    }
    for gr in &md.groups {
        println!("group {}: max {} bytes", gr.name, gr.maximum_size);
    }
    for p in &md.partitions {
        println!(
            "partition {} group {} attributes {:#x}, {} bytes",
            p.name, md.groups[p.group].name, p.attributes, p.bytes()
        );
        let mut start = 0;
        for e in &p.extents {
            let end = start + e.sectors() - 1;
            match *e {
                skyward_lp::Extent::Linear { device, sector, .. } => {
                    println!("  {start} .. {end} linear {} {sector}", md.block_devices[device].partition_name)
                }
                skyward_lp::Extent::Zero { .. } => println!("  {start} .. {end} zero"),
            }
            start = end + 1;
        }
    }
    Ok(())
}

/// The folders of the module sources the configuration lists, in the
/// order a module is looked for in them.
fn module_folders(cfg: &DeviceConfig) -> Result<Vec<PathBuf>> {
    cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect()
}

/// Load `names` from the module sources the configuration lists.
fn load_modules(cfg: &DeviceConfig, names: &[String]) -> Result<Vec<PathBuf>> {
    skyward_modules::load(&module_folders(cfg)?, names)
}

/// Start the recovery's own logd where it needs libraries of the installed
/// system, make the phone's firmware reachable to its drivers, mount the
/// partitions its own programs and drivers use where it mounts them, load
/// the configured kernel modules, hand the files the phone's init hands
/// over as it boots to their accounts, and start the phone's own programs,
/// read from the partitions just mounted: on the 13 Ultra, the touchscreen
/// driver and the touch processing. Of the programs the configuration
/// names, only those this phone's build of the hardware runs are started.
/// The programs that use the phone's keys come after them, as `found`
/// among the phone's partitions: where what the partitions say could not
/// be made out, the phone's devices are up before that is said.
#[cfg(target_os = "android")]
fn bring_up(cfg: &DeviceConfig, slot: Option<skyward_vab::Slot>, found: Result<keys::Found>) -> Result<()> {
    let nodes = skyward_sys::ueventd::apply()?;
    // A recovery mounts none of the driver its neighbors are reached
    // through: the nodes the phone's own init makes are made here, before
    // any program that talks over them starts.
    if let Err(e) = skyward_binder::driver::ensure() {
        skyward_sys::kmsg(&format!("the driver's nodes were not made: {e:#}"))?;
    }
    skyward_sys::kmsg(&format!("{nodes} device nodes given the owner their phone describes"))?;
    // The phone's own table says where its partitions go, and they are
    // mounted before the installed system's properties are read: a phone
    // whose partitions are mapped out of super has them there, and a phone
    // that is not A/B has nothing else to read them from.
    let mut mounted: Vec<(String, PathBuf)> = Vec::new();
    for name in &cfg.partitions.mounted {
        let at = skyward_block::fstab::mount(name)?;
        skyward_sys::kmsg(&format!("{name} is mounted on {}", at.display()))?;
        // The installed system is named where its own programs look for it,
        // beside the recovery's own /system rather than over it.
        if name == "system" {
            alias::link(alias::SYSTEM, &at)?;
            skyward_sys::kmsg(&format!("{name} is also named at {}", alias::SYSTEM))?;
        }
        mounted.push((name.clone(), at));
    }
    // The recovery's own description of how a program finds its libraries
    // looks for the installed system at /system_root, where the recovery it
    // was built for mounts it: a phone's own hardware services are linked
    // against the libraries there, and the ones this side mounts it at are
    // not looked in.
    if let Some((_, at)) = mounted.iter().find(|(name, _)| name == "system") {
        let root = Path::new("/system_root");
        std::fs::create_dir_all(root).with_context(|| format!("make {}", root.display()))?;
        if let Err(e) = skyward_block::mount::bind(at, root) {
            skyward_sys::kmsg(&format!("the installed system is not shown at {}: {e:#}", root.display()))?;
        } else {
            skyward_sys::kmsg(&format!("the installed system is also shown at {}", root.display()))?;
        }
    }
    let props = match slot {
        Some(slot) => skyward_info::installed_props(slot)?,
        None => skyward_info::installed_props_at(&mounted)?,
    };
    // A phone that is not A/B has its keys read from the partitions mounted
    // here, by the names its own table gives them: what a slot's partitions
    // hold on a phone that has two of each.
    let found = match &slot {
        Some(_) => found,
        None => secure::libraries().and_then(|libraries| keys::found_at(&mounted, libraries.as_deref())),
    };
    adopt_installed_version(&props)?;
    // Without logd the phone's own programs still run, and only what they
    // log is lost, so why it did not start goes to the kernel log.
    if let Some(logd) = &cfg.logd
        && let Err(e) = start_logd(logd)
    {
        skyward_sys::kmsg(&format!("logd not started: {e:#}"))?;
    }
    let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
    // The drivers ask for their firmware by name, and the kernel looks only
    // in folders of its own unless told to pass on what it does not find
    // there to ueventd, which looks in the recovery's firmware folders.
    match std::fs::write(FIRMWARE_FALLBACK, "1") {
        Ok(()) => {}
        // A kernel that keeps no such switch asks no firmware of ueventd, and
        // the recovery still comes up without it.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            skyward_sys::kmsg(&format!("no firmware switch to fall back on: {e}"))?;
        }
        Err(e) => return Err(e).with_context(|| format!("write 1 to {FIRMWARE_FALLBACK}")),
    }
    if let Some(firmware) = &cfg.firmware {
        mount_firmware(&firmware.partition)?;
    }
    for path in load_modules(cfg, &cfg.modules.load)? {
        skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
    }
    if !cfg.owners.is_empty() {
        let handed = hand_over(&cfg.owners)?;
        skyward_sys::kmsg(&format!("{handed} of the phone's own files handed to the accounts its init gives them"))?;
    }
    // The programs that use the phone's keys are linked against libraries
    // the recovery's own folder does not hold, so these are in place before
    // any of them starts.
    if let Some(libraries) = &cfg.libraries {
        place_libraries(libraries)?;
    }
    // What the phone describes is known wherever its partitions could be
    // read at all; what they say of its keys may still not be.
    let (described, found) = match found {
        Ok(found) => (found.described, found.steps),
        Err(e) => (Vec::new(), Err(e)),
    };
    // What either service directory has to know of, it has to know before
    // anything registers with it, so both are told of the configuration's
    // programs and of those that use the phone's keys together.
    let key_programs = found.as_deref().map(keys::programs).unwrap_or_default();
    let programs = || services.iter().map(|p| &p.service).chain(&key_programs);
    let hardware: Vec<String> = programs().filter_map(|s| s.ready_hardware_service.clone()).collect();
    if !hardware.is_empty() {
        secure::prepare_hardware_directory(&hardware)?;
        skyward_sys::kmsg("the directory for the phone's hardware services can run")?;
    }
    // A program that registers with the service directory needs the
    // directory to know the phone describes what it registers, and so does
    // the secure element service where the recovery serves it. The WLAN's
    // supplicant registers whenever the WLAN is turned on, and the
    // directory can no longer start again by then: the key service
    // registers with it below, and nothing would register that again.
    let mut registering: Vec<String> = programs().flat_map(|s| s.ready_service.iter().chain(&s.registers).cloned()).collect();
    if found.as_deref().is_ok_and(keys::serves_elements) {
        registering.push(skyward_omapi::SERVICE.to_string());
    }
    registering.extend(cfg.wlan.iter().map(|w| w.service.clone()));
    // A program may register more than the recovery waits for, as the
    // WLAN's supplicant registers its maker's own service beside
    // Android's, and ends where the directory turns one of them away. So
    // the directory is told of all the phone describes, as the phone's
    // own is.
    let mut told = registering.clone();
    told.extend(described.into_iter().filter(|name| !registering.contains(name)));
    if !told.is_empty() {
        secure::publish_descriptions(&told)?;
        skyward_sys::kmsg(&format!("the service directory is told of {} of the phone's own services", told.len()))?;
    }
    let libraries = secure::libraries()?;
    if let Some(dir) = &libraries {
        skyward_sys::kmsg(&format!("the phone's own libraries are at {}", dir.display()))?;
    }
    services::start(&services, libraries.as_deref())?;
    let steps = found.context("make out from the phone's partitions how its keys are used")?;
    for line in keys::describe(&steps) {
        skyward_sys::kmsg(&format!("for the phone's keys: {}", line.replace("\n  ", ", ")))?;
    }
    keys::start(&steps, &module_folders(cfg)?)?;
    agree_on_the_notes_key(&registering)
}

/// How long a file handed over may take to be there once the modules are
/// loaded: a driver makes its files as it takes its device up, and ueventd
/// makes the device's node once the kernel has told it of the device,
/// either of which may come after the load of the module returns.
#[cfg(target_os = "android")]
const FILES_MADE: std::time::Duration = std::time::Duration::from_secs(5);

/// Give each file the phone's own init hands over as it boots to the
/// account it names, with the mode it gives, as its chown and chmod lines
/// do. The files are the ones the modules just loaded make, which the
/// phone's own programs open as those accounts; one not there yet is
/// waited for.
#[cfg(target_os = "android")]
fn hand_over(owners: &[skyward_config::Owners]) -> Result<usize> {
    use skyward_sys::ueventd;
    use std::os::unix::fs::PermissionsExt;
    let known = ueventd::accounts(&ueventd::PASSWD_FILES.iter().chain(&ueventd::GROUP_FILES).copied().collect::<Vec<_>>());
    let id = |name: &str| ueventd::account(&known, name).with_context(|| format!("the phone has no account named {name}"));
    let mut handed = 0;
    for run in owners {
        let (uid, gid) = (id(&run.user)?, id(&run.group)?);
        for path in &run.paths {
            skyward_sys::wait_file(Path::new(path), FILES_MADE).context("wait for a file the modules just loaded make")?;
            std::os::unix::fs::chown(path, Some(uid), Some(gid)).with_context(|| format!("give {path} to {}:{}", run.user, run.group))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(run.mode))
                .with_context(|| format!("give {path} the mode {:o}", run.mode))?;
            handed += 1;
        }
    }
    Ok(handed)
}

/// The folder the recovery's own programs load their libraries from.
#[cfg(target_os = "android")]
const RECOVERY_LIBRARIES: &str = "/system/lib64";

/// How long logd may take to say it is ready once started.
#[cfg(target_os = "android")]
const LOGD_READY: std::time::Duration = std::time::Duration::from_secs(5);

/// Give the recovery's own logd the libraries of the installed system it
/// loads, and start it at once rather than on init's next try, so that it
/// keeps what the phone's own programs log from their start. Each library
/// is copied beside the recovery's own under a name of its own and then
/// renamed into place, so a logd an earlier run of the recovery service
/// started keeps the copy it has open.
#[cfg(target_os = "android")]
fn start_logd(logd: &skyward_config::Logd) -> Result<()> {
    for library in &logd.libraries {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    // init starts its log as an account of its own, which a recovery's
    // users do not carry, and hands it the three sockets it takes its
    // messages on: the log is started here, with the sockets made as init
    // makes them and handed over the same way.
    // init runs a logd of the phone's own when its services class starts.
    // A kernel without the cpu cgroup the service asks its scheduling for
    // stops it as fast as it comes up, and init restarts it every few
    // seconds: each start binds the log's three sockets over whichever are
    // there, so a logd this side started loses the paths programs read it
    // through. Stop the phone's service first, and wait for the last start
    // of it to be gone, before making the sockets and starting this side's.
    let _ = skyward_sys::set_prop("ctl.stop", "logd");
    let resting = std::time::Instant::now();
    loop {
        let state = skyward_sys::prop("init.svc.logd");
        if !matches!(state.as_deref(), Some("running") | Some("restarting") | Some("stopping")) {
            break;
        }
        if resting.elapsed() > LOGD_READY {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::create_dir_all("/dev/socket").with_context(|| "make /dev/socket")?;
    if !Path::new("/dev/event-log-tags").exists() {
        std::fs::write("/dev/event-log-tags", "# content owned by logd\n").with_context(|| "make /dev/event-log-tags")?;
    }
    let sockets = log_sockets()?;
    let mut child = std::process::Command::new("/system/bin/logd");
    child.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    for (name, socket) in &sockets {
        child.env(format!("ANDROID_SOCKET_{name}"), socket.as_raw_fd().to_string());
    }
    let fds: Vec<libc::c_int> = sockets.iter().map(|(_, socket)| socket.as_raw_fd()).collect();
    // Safety: only the flags of the sockets are touched between the fork
    // and the exec, and they stay open through it as init's do.
    unsafe {
        child.pre_exec(move || {
            for fd in &fds {
                if libc::fcntl(*fd, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let started = child.spawn().context("start logd")?;
    let pid = started.id();
    // It runs on its own from here, and the sockets say when it takes them.
    std::mem::forget(started);
    let beginning = std::time::Instant::now();
    while !Path::new("/dev/socket/logdr").exists() {
        if beginning.elapsed() > LOGD_READY {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    skyward_sys::kmsg(&format!("logd runs as pid {pid} with {} libraries of the installed system", logd.libraries.len()))
}

/// The three sockets init makes for its log, bound where the programs of
/// the phone look for them: the log listens for messages on one, reads them
/// back on another, and takes commands on the third.
fn log_sockets() -> Result<Vec<(String, std::os::fd::OwnedFd)>> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut made = Vec::new();
    for (name, kind) in [("logd", libc::SOCK_STREAM), ("logdr", libc::SOCK_SEQPACKET), ("logdw", libc::SOCK_DGRAM)] {
        let fd = unsafe { libc::socket(libc::AF_UNIX, kind | libc::SOCK_CLOEXEC, 0) };
        if fd < 0 {
            anyhow::bail!("make the {name} socket: {}", std::io::Error::last_os_error());
        }
        let path = format!("/dev/socket/{name}");
        let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        address.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let bytes = path.as_bytes();
        let room = address.sun_path.len() - 1;
        if bytes.len() > room {
            anyhow::bail!("{path} is longer than a socket's name may be");
        }
        for (at, byte) in bytes.iter().enumerate() {
            address.sun_path[at] = *byte as libc::c_char;
        }
        let length = (std::mem::size_of::<libc::sa_family_t>() + bytes.len() + 1) as libc::socklen_t;
        let _ = std::fs::remove_file(&path);
        if unsafe { libc::bind(fd, std::ptr::addr_of!(address).cast(), length) } < 0 {
            let why = std::io::Error::last_os_error();
            unsafe { libc::close(fd) };
            anyhow::bail!("bind {path}: {why}");
        }
        made.push((name.to_string(), unsafe { OwnedFd::from_raw_fd(fd) }));
    }
    Ok(made)
}

/// Put the libraries the phone keeps where a recovery's loader does not
/// look beside the recovery's own, and say how many are there: the programs
/// that use the phone's keys are linked against them, and on a phone whose
/// partitions were built against no bundle of libraries that the recovery
/// carries, nothing else puts them within reach.
#[cfg(target_os = "android")]
fn place_libraries(libraries: &skyward_config::Libraries) -> Result<()> {
    for library in &libraries.paths {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    skyward_sys::kmsg(&format!("{} of the phone's own libraries put beside the recovery's", libraries.paths.len()))
}

/// Have the parts of the secure world that keep keys agree on the key they
/// sign their notes with, where the phone has any that do. Android's key
/// service has them agree as the phone starts; until they have, the
/// credential service cannot write a note the key service will take, and
/// the keys the phone guards behind a screen lock stay unusable.
#[cfg(target_os = "android")]
fn agree_on_the_notes_key(registered: &[String]) -> Result<()> {
    let interface = format!("{}/", skyward_crypto::sharedsecret::INTERFACE);
    let names: Vec<String> = registered.iter().filter(|n| n.starts_with(&interface)).cloned().collect();
    if names.is_empty() {
        return Ok(());
    }
    let binder = skyward_binder::driver::Binder::open()?;
    let agreed = skyward_crypto::sharedsecret::agree(&binder, &names)?;
    skyward_sys::kmsg(&format!("{agreed} of the secure world agreed on the key it signs its notes with"))
}

/// A slot of the credential service that belongs to no user, which the
/// phone numbers its own from nothing upwards.
#[cfg(target_os = "android")]
const NOBODY: u32 = u32::MAX;

/// The switch that has the kernel pass the firmware requests it cannot
/// answer itself on to ueventd.
#[cfg(target_os = "android")]
const FIRMWARE_FALLBACK: &str = "/proc/sys/kernel/firmware_config/force_sysfs_fallback";

/// Where the firmware partition is shown as well: the recovery's own
/// ueventd looks in the image folder inside it.
#[cfg(target_os = "android")]
const FIRMWARE_SHOWN: &str = "/firmware";

/// Mount the partition holding the firmware images where and as the
/// phone's own table mounts it, which is where the loaders of the secure
/// world's apps look for theirs, and show it where the recovery's ueventd
/// looks for the rest. Both stay when the recovery service starts again.
#[cfg(target_os = "android")]
fn mount_firmware(partition: &str) -> Result<()> {
    let shown = Path::new(FIRMWARE_SHOWN);
    if skyward_block::mount::is_mount_point(shown)? {
        return Ok(());
    }
    let at = skyward_block::fstab::mount(partition)?;
    std::fs::create_dir_all(shown).with_context(|| format!("make {}", shown.display()))?;
    skyward_block::mount::bind(&at, shown)?;
    skyward_sys::kmsg(&format!("{partition} is mounted on {}, shown at {}", at.display(), shown.display()))
}

/// What the phone's own secure services read to tell the secure world which
/// build is running: the system's version and patch level, and the vendor
/// partition's patch level. A recovery image carries its own, older build's
/// values; the secure world then sees keys the installed system made as
/// made under a build it does not know, and refuses them. The recovery's
/// property files leave these out so that they can be set here instead.
#[cfg(target_os = "android")]
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];

/// Set each of [`BUILD_VERSION`] to the installed system's value. An earlier
/// run of the recovery service may have set it already, and init sets such
/// a property only once.
#[cfg(target_os = "android")]
fn adopt_installed_version(props: &std::collections::HashMap<String, String>) -> Result<()> {
    for name in BUILD_VERSION {
        // A phone whose partitions are not mapped out of super, or whose
        // system partition is not mounted, says none of these: the recovery
        // still has to come up, so a value the installed system does not
        // give is told of and passed over.
        let Some(value) = props.get(name) else {
            skyward_sys::kmsg(&format!("the installed system says no {name}"))?;
            continue;
        };
        if skyward_sys::prop(name).as_ref() != Some(value) {
            skyward_sys::set_prop(name, value)?;
        }
        skyward_sys::kmsg(&format!("{name} is the installed system's {value}"))?;
    }
    Ok(())
}

/// Mount the partitions the configuration lists before the settings are
/// read, on a phone that keeps them on a partition of its own. The settings
/// are read first, so that adb's switch is known before the port comes up,
/// and the partitions are brought up later: until then the configured
/// folder holds no file to read, the pages would start from the defaults,
/// and the keeper would write those over what was kept. On the phones that
/// keep their settings on /metadata there is nothing to do here, as that is
/// mounted on demand. Only the partitions the configuration names are
/// mounted, and only when it names a settings folder at all.
#[cfg(target_os = "android")]
fn mount_settings_place(cfg: &DeviceConfig) -> Result<()> {
    if cfg.settings.is_none() {
        return Ok(());
    }
    // fastbootd rewrites super, which it cannot do while the slot's
    // partitions are mounted: there the settings are left unread, and the
    // pages write nothing during that work, so what was kept is not lost.
    let work = bcb::read(&bcb::misc()).ok().map(|message| message.request().work);
    if matches!(work, Some(bcb::Work::Fastboot | bcb::Work::WipeAb { .. } | bcb::Work::UnshareBlocks)) {
        return Ok(());
    }
    for name in &cfg.partitions.mounted {
        let at = skyward_block::fstab::mount(name)?;
        skyward_sys::kmsg(&format!("{name} is mounted on {} for the settings", at.display()))?;
    }
    Ok(())
}

/// The recovery service. Its own folder is made and its log kept there from
/// the start. The settings kept are read next, for whether adb is on, and
/// where it is adb comes up before anything else, so a failure later on
/// can be inspected; file transfer joins the port once the screen starts.
/// Then the boot request in misc is read. A request whose work
/// goes on stays in misc until the work is done; any other is cleared at
/// once, so that any reboot from here boots the system. Failures go to the
/// kernel log and still end the process, which init then starts again.
fn recovery() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let run = || -> Result<()> {
        // Open to the programs the recovery runs as other users, the
        // supplicant among them, whatever the umask.
        std::fs::create_dir_all(skyward_sys::RUN).with_context(|| format!("make {}", skyward_sys::RUN))?;
        std::fs::set_permissions(skyward_sys::RUN, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("open {} to the recovery's other users", skyward_sys::RUN))?;
        skyward_sys::keep_log(Path::new(skyward_sys::LOG))?;
        let root = Path::new("/");
        let cfg = DeviceConfig::load(root.join(ramdisk::CONFIG))?;
        // adb is on unless its switch was turned off: with no settings kept,
        // or none that can be read, a computer can still look into the
        // phone. Turned off, adbd is never started, as init starts it only
        // for a port that offers adb. A phone that keeps its settings off
        // /metadata keeps them where its configuration says, and what that
        // lives on is mounted first: it is not up yet this early in the start.
        #[cfg(target_os = "android")]
        mount_settings_place(&cfg)?;
        #[cfg(target_os = "android")]
        let kept = settings::read(ui::settings_place(&cfg))?;
        #[cfg(target_os = "android")]
        skyward_sys::usb::set_adb(kept.adb());
        let rest = skyward_sys::usb::resting();
        // A recovery that ended with a function of its own in the port took
        // the port with it; going through "none" takes that function off.
        if skyward_sys::prop("sys.usb.state").is_some_and(|s| s != rest) {
            skyward_sys::usb::set("none", std::time::Duration::from_secs(5))?;
        }
        if rest != "none" {
            skyward_sys::set_prop("sys.usb.config", rest)?;
        }
        let misc = bcb::misc();
        let message = bcb::read(&misc)?;
        let request = message.request();
        if !request.work.lasts() {
            bcb::clear(&misc)?;
        }
        skyward_sys::kmsg(&format!(
            "{} {} recovery up, misc command {:?} args {:?}, asking for {:?}",
            cfg.device.codename,
            skyward_info::VERSION,
            message.command,
            message.args,
            request.work
        ))?;
        if !request.unknown.is_empty() {
            skyward_sys::kmsg(&format!("misc arguments this recovery does not know: {:?}", request.unknown))?;
        }
        if request.work == bcb::Work::Exit {
            return skyward_sys::power(if request.shutdown_after { Power::Off } else { Power::System });
        }
        // An update the system asked for starts counting its starts in misc,
        // as Android's own recovery counts them, so that one a restart cuts
        // off is taken up again as a retry; one that follows the kernel
        // stopping is not started at all.
        #[cfg(target_os = "android")]
        if let bcb::Work::Update(update) = &request.work
            && update.retry == 0
            && !ui::panicked()
        {
            bcb::write(&misc, &message.with_retry(1))?;
        }
        // The kernel starts the clock from the RTC, days after 1970 on these
        // phones; the screen and the files written still work without the
        // real time, so a failure goes to the kernel log. The WLAN sets it
        // again from the first network that reaches the internet.
        #[cfg(target_os = "android")]
        match skyward_sys::clock::set_from_rtc() {
            Ok(ms) => skyward_sys::kmsg(&format!("clock set to {} ms from the RTC and persist", ms))?,
            Err(e) => skyward_sys::kmsg(&format!("clock not set: {e:#}"))?,
        }
        // The kernel starts every core at its top frequency, and keeps idle
        // ones from powering down, until the phone's own system boots and
        // changes that; left so, the phone drains its battery with the
        // screen off. The recovery works either way, so a failure goes to
        // the kernel log.
        #[cfg(target_os = "android")]
        match skyward_sys::cpu::run_as_system() {
            Ok(done) => skyward_sys::kmsg(&format!("the CPUs run as the system runs them: {}", done.join(", ")))?,
            Err(e) => skyward_sys::kmsg(&format!("the CPUs run as the kernel started them: {e:#}"))?,
        }
        #[cfg(target_os = "android")]
        {
            use skyward_ui::app::Screen;
            // fastbootd rewrites super, which it cannot do while the slot's
            // partitions are mapped and mounted, so fastboot runs without
            // them and without what runs from them. So does work on whole
            // partitions the system asks for, as in Android's own recovery:
            // erasing them, which may take super with them, and undoing
            // shared blocks, which writes to the slot's own.
            let mut programs = cfg.services.clone();
            if !matches!(request.work, bcb::Work::Fastboot | bcb::Work::WipeAb { .. } | bcb::Work::UnshareBlocks) {
                programs.extend(prepare(&cfg, skyward_vab::current_slot()?)?);
            }
            let root = Path::new("/");
            ui::run(&cfg, &programs, &root.join(ramdisk::FONT), &root.join(ramdisk::MONO), kept, request, Screen::Home, None)
        }
        #[cfg(not(target_os = "android"))]
        {
            anyhow::bail!("the recovery service runs only on Android")
        }
    };
    run().inspect_err(|e| {
        let _ = skyward_sys::kmsg(&format!("recovery failed: {e:#}"));
    })
}

/// Map and mount the slot's partitions from super, then bring up what runs
/// from them, and give the programs the partitions name for the phone's
/// keys, which the recovery keeps running from then on. Recovery has to
/// stay usable when super cannot be mounted, as after it is wiped, so the
/// reason goes to the kernel log instead.
#[cfg(target_os = "android")]
fn prepare(cfg: &DeviceConfig, slot: Option<skyward_vab::Slot>) -> Result<Vec<skyward_config::Service>> {
    // A phone that is not A/B has no super to map: its partitions are the
    // phone's own, mounted where its table puts them, and it is brought up
    // all the same. A phone whose super cannot be mounted, as after it is
    // wiped, is told why and brought up no further, as before.
    let (mounted, found) = match slot {
        Some(slot) => match skyward_vab::mount_partitions(slot) {
            Ok(mounts) => {
                for d in &mounts.damaged {
                    skyward_sys::kmsg(&format!("super: {d}"))?;
                }
                for m in &mounts.partitions {
                    skyward_sys::kmsg(&format!("mounted {} on {} ({})", m.partition, m.mount_point.display(), m.filesystem))?;
                }
                let found = secure::libraries().and_then(|libraries| keys::found(slot, libraries.as_deref()));
                (true, found)
            }
            Err(e) => {
                skyward_sys::kmsg(&format!("partitions not mounted: {e:#}"))?;
                (false, Err(e))
            }
        },
        None => {
            skyward_sys::kmsg("not an A/B phone: its own partitions are used as its table has them")?;
            (true, Err(anyhow!("the phone has no slot, and how its keys are used is read from the slot's partitions")))
        }
    };
    let steps = found.as_ref().ok().and_then(|found| found.steps.as_deref().ok());
    let programs = steps.map(keys::programs).unwrap_or_default();
    // Without them the screen still shows and the keys still work, so this
    // reason goes to the kernel log as well.
    if mounted
        && let Err(e) = bring_up(cfg, slot, found)
    {
        skyward_sys::kmsg(&format!("devices not brought up: {e:#}"))?;
    }
    Ok(programs)
}

fn info(config: &str) -> Result<()> {
    let cfg = DeviceConfig::load(config)?;
    let i = skyward_info::collect(&cfg)?;
    println!("model         = {} ({})", i.model, i.codename);
    println!("soc           = {:?}", i.soc);
    println!("cpu           = {:?}", i.cpu);
    println!("ram           = {:?} KiB", i.ram_kib);
    println!("panel         = {:?}", i.panel);
    println!("screen        = {:?} in", i.screen);
    println!("os_version    = {:?}", i.os_version);
    println!("android       = {:?}", i.android);
    println!("patch         = {:?}", i.security_patch);
    println!("kernel        = {:?}", i.kernel);
    println!("storage       = {:?}", i.storage);
    println!("battery       = {:?}", i.battery);
    println!("boot          = {:?}", i.boot);
    println!("recovery      = {}", skyward_info::VERSION);
    match i.slot {
        Some(s) => println!("current_slot  = {}", s.suffix()),
        None => println!("current_slot  = (not A/B)"),
    }
    let snap = i.snapshot;
    println!("snapshot      = {snap:?}");
    match snap {
        SnapshotState::None => {}
        SnapshotState::Unknown => println!("  -> /metadata is not mounted; dynamic-partition writes stay refused"),
        _ => println!("  -> dynamic-partition writes are refused while a snapshot is outstanding"),
    }
    let parts = skyward_block::list_by_name(skyward_block::BY_NAME)?;
    println!("partitions    = {} under {}", parts.len(), skyward_block::BY_NAME);
    Ok(())
}

fn identify(path: &Path) -> Result<()> {
    use skyward_install::package::{self, Package};
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    match package::identify(std::io::BufReader::new(file))? {
        Package::Update(u) => {
            println!("an A/B update to {}", u.version().unwrap_or("an unnamed version"));
            println!("payload.bin at byte {}, {} bytes", u.payload_offset, u.payload_size);
            for key in ["ota-type", "pre-device", "post-build", "post-timestamp", "post-security-patch-level", "pre-build"] {
                if let Some(v) = u.metadata.get(key) {
                    println!("{key:<26} {v}");
                }
            }
            if u.wipes() {
                println!("all user data is erased once it is in, after the user agrees");
            }
        }
        Package::Image(image) => {
            let how = if image.layout.sparse { ", in the sparse format" } else { "" };
            println!("an image of {:?}, {} bytes in its partition{how}", image.kind, image.layout.size);
            #[cfg(target_os = "android")]
            {
                use skyward_install::image::{named, targets};
                let name = path.file_name().and_then(|name| name.to_str()).map(named);
                let logical = skyward_vab::slot_names(booted_slot()?)?;
                for target in targets(image.kind, name, Path::new(skyward_block::BY_NAME), &logical)? {
                    println!("for {}, {:?}", target.name, target.place);
                }
            }
        }
        Package::Script => println!("a zip that installs itself with a script"),
        Package::System(c) => {
            println!("the system {} {} ({}), to install beside the installed one", c.manifest.name, c.manifest.version, c.manifest.id);
            println!("a boot image of {} bytes, a root image of {} bytes ({}), starting {}", c.boot, c.root, c.manifest.filesystem, c.manifest.init);
            println!("its root takes at least {} bytes", c.least());
            if c.init_boot {
                println!("it brings its own init_boot image");
            }
        }
        Package::Unknown => println!("nothing this recovery installs"),
    }
    Ok(())
}

fn slot() -> Result<()> {
    match skyward_vab::current_slot()? {
        Some(s) => println!("{}", s.suffix()),
        None => println!("(not A/B)"),
    }
    #[cfg(target_os = "android")]
    {
        use skyward_vab::boot::BootControl;
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let opened = BootControl::open(&binder, &hardware);
        match opened {
            Ok(control) => {
                let slots = control.slots()?;
                println!("next {}", slots.active.suffix());
                for slot in [skyward_vab::Slot::A, skyward_vab::Slot::B] {
                    let k = slot.number() as usize;
                    println!("{} bootable {} successful {}", slot.suffix(), slots.bootable[k], slots.successful[k]);
                }
                println!("update {:?}", control.merge_status()?);
            }
            Err(e) => println!("{e:#}"),
        }
    }
    Ok(())
}

fn update() -> Result<()> {
    let slot = booted_slot()?;
    println!("standing {:?}", skyward_vab::standing(slot)?);
    for kind in ["snapshot", "snapshot-merge", "user"] {
        println!("target {kind} {:?}", skyward_block::dm::target_version(kind)?);
    }
    let Some(snaps) = skyward_vab::snapshots::Snapshots::lock(false)? else {
        println!("no update was ever applied");
        return Ok(());
    };
    let u = snaps.update()?;
    println!("state {:?} phase {:?} failure {:?}", snaps.state()?, u.merge_phase, u.merge_failure_code);
    println!("snapuserd {} userspace {} allocated {} total {} metadata {}", u.using_snapuserd, u.userspace_snapshots, u.sectors_allocated, u.total_sectors, u.metadata_sectors);
    println!("from {:?}, {:?} for {}, built {:?}", snaps.source()?, snaps.side(slot)?, slot.suffix(), u.source_build_fingerprint);
    println!("needed {}", snaps.needed(slot)?);
    for name in snaps.list()? {
        let s = snaps.status(&name)?;
        println!(
            "{name}: {:?} device {} snapshot {} cow {} + {} allocated {} metadata {} snapuserd {} old {}",
            s.part_state()?,
            s.device_size,
            s.snapshot_size,
            s.cow_partition_size,
            s.cow_file_size,
            s.sectors_allocated,
            s.metadata_sectors,
            s.using_snapuserd,
            s.old_partition_size
        );
        for dev in [name.clone(), format!("{name}-base"), format!("{name}-cow"), format!("{name}-cow-img")] {
            if skyward_block::dm::status(&dev)?.is_some() {
                for line in skyward_block::dm::table_status(&dev)? {
                    println!("  {dev}: {} {}+{} {}", line.kind, line.start, line.sectors, line.text);
                }
            }
        }
    }
    Ok(())
}

fn modules(source: &str) -> Result<()> {
    let graph = skyward_modules::parse_dep(source)?;
    let order = graph.load_order(&[]);
    println!("{} modules in dependency order", order.len());
    for m in &order {
        println!("  {m}");
    }
    Ok(())
}
