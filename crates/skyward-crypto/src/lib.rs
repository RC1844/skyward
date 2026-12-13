pub mod encryption;
pub mod fscrypt;
pub mod gatekeeper;
pub mod keystore;
pub mod locksettings;
pub mod sharedsecret;
pub mod token;
pub mod user;
pub mod weaver;

#[cfg(target_os = "android")]
pub mod data;
#[cfg(target_os = "android")]
pub mod keymaster;
pub mod keymint;
#[cfg(target_os = "android")]
pub mod keystore2;

#[cfg(target_os = "android")]
impl keystore::Decryptor for keymint::KeyMint<'_> {
    fn gcm_decrypt(&self, key_blob: &[u8], app_id: &[u8], nonce: &[u8], body: &[u8]) -> anyhow::Result<Vec<u8>> {
        // The keys unwrapped this way belong to the phone rather than to
        // any user, so none of them is guarded by a screen lock.
        keymint::KeyMint::gcm_decrypt(self, key_blob, app_id, nonce, body, None)
    }
}
#[cfg(target_os = "android")]
/// The phone's key service, of whichever kind it serves: the newer KeyMint,
/// or the older keymaster that a phone whose firmware predates KeyMint has,
/// as MediaTek's beanpod is on the phones of Android 11 and older.
pub enum Service<'a> {
    New(keymint::KeyMint<'a>),
    Old(keymaster::Keymaster<'a>),
}

#[cfg(target_os = "android")]
impl<'a> Service<'a> {
    /// The service the phone has: the newer where it is there, and the older
    /// where it is not, as a phone of Android 11 and older serves it.
    pub fn open(binder: &'a skyward_binder::driver::Binder) -> anyhow::Result<Service<'a>> {
        match keymint::KeyMint::open(binder) {
            Ok(service) => Ok(Service::New(service)),
            Err(newer) => keymaster::Keymaster::open(binder)
                .map(Service::Old)
                .map_err(|older| older.context(format!("neither key service answered: the newer one {newer:#}"))),
        }
    }

    /// The older key service, which a phone whose firmware predates KeyMint
    /// serves: it is a hardware service, and is reached over the driver the
    /// hardware services talk over, not the one the newer layout uses.
    pub fn open_hardware(binder: &'a skyward_binder::driver::Binder) -> anyhow::Result<Service<'a>> {
        keymaster::Keymaster::open(binder).map(Service::Old)
    }

    /// Turn a key the storage hardware alone can use into the form it takes
    /// for this start of the phone.
    pub fn ephemeral_storage_key(&self, key: &[u8]) -> anyhow::Result<Vec<u8>> {
        match self {
            Service::New(service) => service.ephemeral_storage_key(key),
            Service::Old(service) => service.ephemeral_storage_key(key),
        }
    }

    /// What the secure world says of the key service it runs on.
    pub fn hardware(&self) -> anyhow::Result<Hardware> {
        let (version, security_level, name, author) = match self {
            Service::New(service) => {
                let said = service.hardware()?;
                (said.version, said.security_level, said.name, said.author)
            }
            Service::Old(service) => {
                let said = service.hardware()?;
                (said.version, said.security_level, said.name, said.author)
            }
        };
        Ok(Hardware { version, security_level, name, author })
    }

    /// Whether the secure world can still use the key `key_blob` names.
    pub fn usable(&self, key_blob: &[u8], app_id: &[u8]) -> anyhow::Result<()> {
        match self {
            Service::New(service) => service.usable(key_blob, app_id),
            Service::Old(service) => service.usable(key_blob, app_id),
        }
    }

    /// The parameters a key was made with, as the secure world keeps them.
    pub fn authorizations(&self, key_blob: &[u8], app_id: &[u8]) -> anyhow::Result<Vec<(i32, i64)>> {
        match self {
            Service::New(service) => service.authorizations(key_blob, app_id),
            Service::Old(service) => service.authorizations(key_blob, app_id),
        }
    }

    /// Decrypt `body` with a key the secure world keeps, guarded by `note`
    /// where the key belongs to a user.
    pub fn gcm_decrypt(&self, key_blob: &[u8], app_id: &[u8], nonce: &[u8], body: &[u8], note: Option<&token::Token>) -> anyhow::Result<Vec<u8>> {
        match self {
            Service::New(service) => service.gcm_decrypt(key_blob, app_id, nonce, body, note),
            Service::Old(service) => service.gcm_decrypt(key_blob, app_id, nonce, body, note),
        }
    }
}

#[cfg(target_os = "android")]
impl keystore::Decryptor for keymaster::Keymaster<'_> {
    fn gcm_decrypt(&self, key_blob: &[u8], app_id: &[u8], nonce: &[u8], body: &[u8]) -> anyhow::Result<Vec<u8>> {
        keymaster::Keymaster::gcm_decrypt(self, key_blob, app_id, nonce, body, None)
    }
}

#[cfg(target_os = "android")]
impl keystore::Decryptor for Service<'_> {
    fn gcm_decrypt(&self, key_blob: &[u8], app_id: &[u8], nonce: &[u8], body: &[u8]) -> anyhow::Result<Vec<u8>> {
        Service::gcm_decrypt(self, key_blob, app_id, nonce, body, None)
    }
}
#[cfg(target_os = "android")]
/// What a key service says of itself, of either kind.
pub struct Hardware {
    /// The version of the service's own interface.
    pub version: i32,
    /// How well the key it keeps is guarded: the secure world's own grade.
    pub security_level: i32,
    /// The name the phone's build gives it, and of what made it.
    pub name: String,
    pub author: String,
}