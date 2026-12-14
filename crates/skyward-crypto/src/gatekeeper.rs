//! Having the phone's secure world check a credential. The secure world
//! keeps what it needs to recognise each credential, counts the wrong
//! answers, and holds off further tries once there have been too many; none
//! of that can be worked around from outside. What it hands back for a
//! right answer is the note the key service wants before it will use a key
//! the credential guards.
//!
//! A phone has one of two kinds of credential service: the newer kind,
//! registered with the service directory, or the older kind, a hardware
//! service reached over the other driver. The newer kind is taken where the
//! phone describes one, as Android's own gatekeeperd takes it.

// The calls and answers serve the phone's own driver and the host tests.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use crate::token::Token;
use anyhow::{bail, Context, Result};
use skyward_binder::hidl::{Answer, Message};
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::status;

/// The newer kind, as it registers with the service directory.
pub const SERVICE: &str = "android.hardware.gatekeeper.IGatekeeper/default";
const INTERFACE: &str = "android.hardware.gatekeeper.IGatekeeper";

/// The older kind, a hardware service.
pub const HARDWARE_SERVICE: &str = "android.hardware.gatekeeper@1.0::IGatekeeper";
const INSTANCE: &str = "default";

/// The method that checks a credential, as each kind numbers its methods.
const VERIFY: u32 = 4;
const HARDWARE_VERIFY: u32 = 2;
/// The method that writes a credential, as the older kind numbers it.
const HARDWARE_ENROLL: u32 = 1;

/// How the older kind answers.
const RIGHT: i32 = 0;
const RIGHT_BUT_RENEW: i32 = 1;
const HOLDING_OFF: i32 = -2;

/// The newer kind's own error for a try made while it holds off further
/// ones. It does not say for how long.
const RETRY_TIMEOUT: i32 = -2;

/// How long the older kind's answer itself is: what it says, how long the
/// caller must wait, and the frame for the note.
const ANSWER_BYTES: usize = 24;

/// Where the note's frame says how long the note is.
const NOTE_LENGTH: std::ops::Range<usize> = 16..20;

/// The call that has the newer kind check `password` against what it
/// recognises in `slot`. Nothing asked for the note, so it answers no
/// challenge.
fn ask(slot: u32, enrolled: &[u8], password: &[u8]) -> Parcel {
    let mut call = Parcel::call(INTERFACE);
    call.i32(slot as i32);
    call.i64(0);
    call.blob(enrolled);
    call.blob(password);
    call
}

/// What the newer kind answered: the note it wrote for a right answer.
fn note(read: &mut Reader) -> Result<Token> {
    if let Err(e) = status::ok(read) {
        return Err(match status::refused_with(&e) {
            Some(RETRY_TIMEOUT) => e.context("the phone is holding off further tries"),
            Some(_) => e.context("the secure world does not recognise that credential"),
            None => e.context("have the secure world check the credential"),
        });
    }
    let end = read.structure().context("read what the secure world said about the credential")?;
    // Whether the credential is to be enrolled again, and how long to wait,
    // which a right answer leaves at nothing.
    read.i32().context("read how the secure world took the credential")?;
    read.i32().context("read how long the secure world asks to wait")?;
    let note = written(read).context("read the note the secure world wrote")?;
    read.go(end)?;
    Ok(note)
}

/// A note as the newer kind hands it over: a structure of its own, with
/// the time it was written a structure inside it.
fn written(read: &mut Reader) -> Result<Token> {
    let end = read.structure()?;
    let challenge = read.i64()?;
    let user = read.i64()?;
    let authenticator = read.i64()?;
    let kind = read.i32()?;
    let at = read.structure()?;
    let when = read.i64()?;
    read.go(at)?;
    let mac = read.blob()?;
    read.go(end)?;
    if mac.is_empty() {
        bail!("the secure world took the credential but wrote no note for the key service");
    }
    Ok(Token { challenge, user, authenticator, kind, when, mac })
}

/// The call that has the older kind check `password` against `slot`.
fn ask_hardware(slot: u32, enrolled: &[u8], password: &[u8]) -> Message {
    let mut call = Message::call(HARDWARE_SERVICE);
    call.u32(slot);
    call.u64(0);
    call.bytes(enrolled);
    call.bytes(password);
    call
}

/// The call that has the older kind write `desired` at `slot`, the phone
/// holding nothing there before it: the handle it holds now and the
/// password that goes with it are given empty, which is how a slot it has
/// never seen is filled.
fn ask_hardware_enroll(slot: u32, desired: &[u8]) -> Message {
    let mut call = Message::call(HARDWARE_SERVICE);
    call.u32(slot);
    call.bytes(&[]);
    call.bytes(&[]);
    call.bytes(desired);
    call
}

/// What the older kind answered to a check, without reading the note.
fn hardware_code(read: &mut Answer) -> Result<i32> {
    read.status().context("have the secure world check the credential")?;
    let answer = read.pointed().context("read what the secure world said about the credential")?;
    if answer.len() < ANSWER_BYTES {
        bail!("the secure world answered {} bytes about the credential", answer.len());
    }
    Ok(i32::from_le_bytes(answer[0..4].try_into().expect("four bytes")))
}

/// What the older kind answered: the note it wrote for a right answer.
fn hardware_note(read: &mut Answer) -> Result<Token> {
    read.status().context("have the secure world check the credential")?;
    let answer = read.pointed().context("read what the secure world said about the credential")?;
    if answer.len() < ANSWER_BYTES {
        bail!("the secure world answered {} bytes about the credential", answer.len());
    }
    let said = i32::from_le_bytes(answer[0..4].try_into().expect("four bytes"));
    let wait = i32::from_le_bytes(answer[4..8].try_into().expect("four bytes"));
    let length = u32::from_le_bytes(answer[NOTE_LENGTH].try_into().expect("four bytes"));
    match said {
        RIGHT | RIGHT_BUT_RENEW => {}
        HOLDING_OFF => bail!("the phone is holding off further tries for another {} seconds", (wait + 999) / 1000),
        // What the secure world said is in the message: a refusal it makes
        // of a credential it does not hold is a different thing from one it
        // makes of a credential that did not match, and only its own code
        // tells the two apart.
        other => bail!("the secure world does not recognise that credential (it answered {other}, and {length} bytes of note came with it)"),
    }
    if length == 0 {
        bail!("the secure world took the credential but wrote no note for the key service");
    }
    let note = read.pointed().context("read the note the secure world wrote")?;
    Token::of(note)
}

#[cfg(target_os = "android")]
/// The ways the older kind's calls have been laid out: the numbers of them
/// a version took before the runs of bytes, one of which is the challenge a
/// check may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The uid alone before the runs.
    Flat,
    /// The uid and a challenge before the runs.
    Challenge,
}

impl Shape {
    pub const ALL: [Shape; 2] = [Shape::Flat, Shape::Challenge];

    /// The uid, and the challenge where this shape has one.
    fn write_uid(self, call: &mut Message, slot: u32) {
        call.u32(slot);
        if self == Shape::Challenge {
            call.u64(0);
        }
    }
}

/// The code an answer carries and the run of bytes in it: what the older
/// kind writes as a 24-byte answer, whether to an enrollment or a check.
fn answer(bytes: &[u8]) -> Result<(i32, Vec<u8>)> {
    let mut read = Answer::new(bytes);
    read.status().context("whether the call was taken")?;
    let answered = read.pointed().context("what the call came to")?;
    if answered.len() < ANSWER_BYTES {
        bail!("the secure world answered {} bytes, and one of its answers is {ANSWER_BYTES}", answered.len());
    }
    let code = i32::from_le_bytes(answered[0..4].try_into().expect("four bytes"));
    let length = u32::from_le_bytes(answered[NOTE_LENGTH].try_into().expect("four bytes"));
    let held = match length {
        0 => Vec::new(),
        _ => read.pointed().context("the run of bytes the answer carries")?.to_vec(),
    };
    Ok((code, held))
}

/// What the older kind answered to an enrollment of a program's own, and to
/// the checks of it: the codes it gave for what was written and for the
/// same bytes hashed the way the framework hashes them.
#[derive(Debug)]
pub struct Rehearsed {
    /// The handle it wrote for the enrollment.
    pub handle: Vec<u8>,
    /// The code it answered to the bytes as they were written.
    pub written: i32,
    /// The code it answered to those bytes hashed for the secure world.
    pub hashed: i32,
}

/// What the older kind answered to a check of `password` against `handle`
/// at `slot`, as a code rather than an error.
#[cfg(target_os = "android")]
fn back(device: &skyward_binder::driver::Handle, slot: u32, handle: &[u8], password: &[u8]) -> Result<i32> {
    let reply = device.transact(HARDWARE_VERIFY, &ask_hardware(slot, handle, password)).context("check the password back")?;
    hardware_code(&mut Answer::new(reply.bytes()))
}

/// The phone's credential service, as this program talks to it.
#[cfg(target_os = "android")]
pub enum Gatekeeper<'a> {
    Newer(skyward_binder::driver::Handle<'a>),
    Older(skyward_binder::driver::Handle<'a>),
}

#[cfg(target_os = "android")]
impl<'a> Gatekeeper<'a> {
    /// Reach the running credential service: the newer kind through
    /// `binder` where the phone describes one, the older kind through
    /// `hardware` otherwise. Say so where it is not running.
    pub fn open(binder: &'a skyward_binder::driver::Binder, hardware: &'a skyward_binder::driver::Binder) -> Result<Gatekeeper<'a>> {
        use skyward_binder::{hidl, service};
        let not_running = |name: &str| format!("{name} is not running; the phone's credential service has to be started first");
        // A recovery may run with no directory of the newer kind at all: one
        // whose own init mounted none of the driver never had one, and a
        // phone whose credential service is of the older kind does not need
        // it. A directory that is not there describes nothing, which leaves
        // the older kind to be reached over the other driver.
        let newer = match service::declared(binder, SERVICE) {
            Ok(described) => described,
            Err(e) if skyward_binder::driver::unreached(&e) => false,
            Err(e) => return Err(e),
        };
        if newer {
            let device = service::find(binder, SERVICE)?.with_context(|| not_running(SERVICE))?;
            return Ok(Gatekeeper::Newer(device));
        }
        let device = hidl::find(hardware, HARDWARE_SERVICE, INSTANCE)?.with_context(|| not_running(HARDWARE_SERVICE))?;
        Ok(Gatekeeper::Older(device))
    }

    /// What the service says it serves. This changes nothing and takes no
    /// credential, so it is what to call to see that the service answers.
    pub fn serves(&self) -> Result<String> {
        match self {
            Gatekeeper::Newer(device) => skyward_binder::service::interface(device),
            Gatekeeper::Older(device) => skyward_binder::hidl::describes(device),
        }
    }

    /// Report, line by line, what the older kind answers to its own
    /// enrollment and to a check of it with the arguments laid out each way
    /// the call may be laid out: four numbers of arguments have been seen
    /// in the versions of what serves them, and the shapes are told apart
    /// at a slot the phone holds nothing at, so no credential of any user
    /// is touched and no try of theirs is spent.
    pub fn rehearse(&self, slot: u32, password: &[u8]) -> Result<String> {
        let Gatekeeper::Older(device) = self else {
            bail!("only the older kind's calls are rehearsed here, and this phone serves the newer kind")
        };
        let mut report = String::new();
        for shape in Shape::ALL {
            let mut call = Message::call(HARDWARE_SERVICE);
            shape.write_uid(&mut call, slot);
            call.bytes(&[]);
            call.bytes(&[]);
            call.bytes(password);
            let reply = match device.transact(HARDWARE_ENROLL, &call) {
                Ok(reply) => reply,
                Err(e) => {
                    report.push_str(&format!("{shape:?}: the enrollment was not answered: {e:#}\n"));
                    continue;
                }
            };
            let (code, handle) = match answer(reply.bytes()) {
                Ok((code, held)) => (code, held),
                Err(e) => {
                    report.push_str(&format!("{shape:?}: the enrollment was not answered: {e:#}\n"));
                    continue;
                }
            };
            report.push_str(&format!("{shape:?}: the enrollment answered {code}, writing {} bytes\n", handle.len()));
            if code != 0 {
                continue;
            }
            let mut once = |with: &[u8]| -> Result<i32> {
                let mut call = Message::call(HARDWARE_SERVICE);
                shape.write_uid(&mut call, slot);
                call.bytes(&handle);
                call.bytes(with);
                let reply = device.transact(HARDWARE_VERIFY, &call).context("check the password back")?;
                Ok(answer(reply.bytes())?.0)
            };
            let written = match once(password) {
                Ok(code) => code,
                Err(e) => {
                    report.push_str(&format!("{shape:?}: the check was not answered: {e:#}\n"));
                    continue;
                }
            };
            let hashed = match once(&crate::user::gatekeeper_password(password)) {
                Ok(code) => code,
                Err(e) => {
                    report.push_str(&format!("{shape:?}: the check was not answered: {e:#}\n"));
                    continue;
                }
            };
            report.push_str(&format!("{shape:?}: checked back as written {written}, hashed {hashed}\n"));
        }
        Ok(report)
    }

    /// Which version of its interface the newer kind serves, which it
    /// answers only once it has taken the call as one for that interface.
    /// The older kind numbers its version in its own name, and has none to
    /// answer.
    pub fn version(&self) -> Result<Option<i32>> {
        match self {
            Gatekeeper::Newer(device) => skyward_binder::service::version(device, INTERFACE).map(Some),
            Gatekeeper::Older(_) => Ok(None),
        }
    }

    /// Have the secure world check `password` against what it recognises
    /// in `slot`, and give back the note it writes for a right answer.
    /// `enrolled` is what the phone recorded when that slot was enrolled.
    /// A phone keeps more than one slot for a user: one for what they
    /// type and one for the secret behind it.
    ///
    /// A wrong answer is counted against the slot by the secure world, so
    /// this is not something to call twice over on a guess.
    pub fn verify(&self, slot: u32, enrolled: &[u8], password: &[u8]) -> Result<Token> {
        let what = "have the secure world check the credential";
        match self {
            Gatekeeper::Newer(device) => {
                let reply = device.transact(VERIFY, &ask(slot, enrolled, password)).context(what)?;
                note(&mut reply.read())
            }
            Gatekeeper::Older(device) => {
                let reply = device.transact(HARDWARE_VERIFY, &ask_hardware(slot, enrolled, password)).context(what)?;
                hardware_note(&mut Answer::new(reply.bytes()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A structure as the other side writes it: that it is there, how long
    /// it is, then its fields.
    fn structure(p: &mut Parcel, fields: impl FnOnce(&mut Parcel)) {
        p.i32(1);
        let at = p.here();
        p.i32(0);
        fields(p);
        let size = (p.here() - at) as i32;
        p.fill(at, size);
    }

    /// A note as the newer kind writes it, in a reply that went through.
    fn answered(mac: &[u8]) -> Vec<u8> {
        let mut p = Parcel::default();
        p.i32(0);
        structure(&mut p, |p| {
            p.i32(0);
            p.i32(0);
            structure(p, |p| {
                p.i64(0);
                p.i64(0x253c_22c3_acbb_a741);
                p.i64(9);
                p.i32(1);
                structure(p, |p| p.i64(1_700_000_000));
                p.blob(mac);
            });
        });
        p.bytes().to_vec()
    }

    fn refused(code: i32) -> Vec<u8> {
        let mut p = Parcel::default();
        p.i32(-8);
        p.string("");
        p.i32(0);
        p.i32(code);
        p.bytes().to_vec()
    }

    #[test]
    fn the_newer_kind_is_asked_with_the_slot_the_enrolment_and_the_password() {
        let call = ask(100_000, &[1; 58], &[2; 64]);
        let mut r = Reader::new(call.bytes());
        for _ in 0..3 {
            r.i32().unwrap();
        }
        assert_eq!(r.string().unwrap(), INTERFACE);
        assert_eq!(r.i32().unwrap(), 100_000);
        assert_eq!(r.i64().unwrap(), 0, "no challenge");
        assert_eq!(r.blob().unwrap(), vec![1; 58]);
        assert_eq!(r.blob().unwrap(), vec![2; 64]);
        assert_eq!(r.here(), call.bytes().len());
    }

    #[test]
    fn the_newer_kind_hands_over_the_note_field_by_field() {
        let reply = answered(&[0xAB; 32]);
        let token = note(&mut Reader::new(&reply)).unwrap();
        assert_eq!(
            token,
            Token { challenge: 0, user: 0x253c_22c3_acbb_a741, authenticator: 9, kind: 1, when: 1_700_000_000, mac: vec![0xAB; 32] }
        );
    }

    #[test]
    fn the_newer_kinds_refusals_say_what_they_mean() {
        let wrong = note(&mut Reader::new(&refused(-1))).unwrap_err();
        assert!(format!("{wrong:#}").starts_with("the secure world does not recognise that credential"));
        let waiting = note(&mut Reader::new(&refused(RETRY_TIMEOUT))).unwrap_err();
        assert!(format!("{waiting:#}").starts_with("the phone is holding off further tries"));
        assert!(note(&mut Reader::new(&answered(&[]))).is_err(), "a right answer with no note");
    }
}
