//! The invite's secret and what is proved with it.

use crate::wire::{GuestId, Path, Tag};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};

/// Random bytes. A system that has none cannot make a secure connection at all, and no peer
/// has a hand in it.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("the system gives random numbers");
    bytes
}

/// Compares without telling by the time it takes how much of it was right.
pub(crate) fn same(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let different = left
        .iter()
        .zip(right)
        .fold(0, |all, (left, right)| all | (left ^ right));
    std::hint::black_box(different) == 0
}

/// A keyed hash of `parts`, whose lengths must be fixed or follow from `purpose`.
pub(crate) fn hash(key: &hmac::Key, purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut context = hmac::Context::with_key(key);
    context.update(purpose.as_bytes());
    context.update(&[0]);
    for part in parts {
        context.update(part);
    }
    let mut whole = [0; 32];
    whole.copy_from_slice(context.sign().as_ref());
    whole
}

pub(crate) fn tag(key: &hmac::Key, purpose: &str, parts: &[&[u8]]) -> Tag {
    let mut tag = [0; 16];
    tag.copy_from_slice(&hash(key, purpose, parts)[..16]);
    tag
}

/// What everybody with the same invite shares.
#[derive(Clone)]
pub(crate) struct Secret {
    bytes: [u8; 16],
    key: hmac::Key,
}

impl Secret {
    pub fn new(bytes: [u8; 16]) -> Self {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &bytes);
        Self { bytes, key }
    }

    pub fn random() -> Self {
        Self::new(random())
    }

    pub fn bytes(&self) -> [u8; 16] {
        self.bytes
    }

    /// Shows the host that a probe comes from somebody with the invite.
    pub fn probe(&self, guest: GuestId, sequence: u64) -> Tag {
        tag(&self.key, "probe", &[&guest, &sequence.to_be_bytes()])
    }

    /// Shows the guest that the answer comes from the host.
    pub fn reply(&self, guest: GuestId, sequence: u64, cookie: &Tag, known: bool) -> Tag {
        let sequence = sequence.to_be_bytes();
        tag(
            &self.key,
            "reply",
            &[&guest, &sequence, cookie, &[u8::from(known)]],
        )
    }

    /// Shows the host that whoever got the cookie has the invite too: without it, somebody who
    /// saw a probe pass could send it again from elsewhere and take the guest's place.
    pub fn use_path(&self, guest: GuestId, sequence: u64, cookie: &Tag) -> Tag {
        tag(&self.key, "use", &[&guest, &sequence.to_be_bytes(), cookie])
    }

    /// What the relay is given to tell apart who may join: it follows from the secret, but the
    /// secret does not follow from it.
    pub fn join_key(&self) -> Tag {
        tag(&self.key, "relay join", &[])
    }

    /// Proves the invite over the finished TLS connection, of which `exported` is unique.
    pub fn admission(&self, exported: &[u8; 32]) -> [u8; 32] {
        hash(&self.key, "admission", &[exported])
    }
}

/// Proof to the relay that a guest's invite is the host's current one.
pub(crate) fn join_token(join_key: &Tag, cookie: &Tag, guest: GuestId) -> Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, join_key);
    tag(&key, "join", &[cookie, &guest])
}

/// Cookies: proof that a packet's sender really receives at the address it claims, without
/// keeping anything about it until then.
pub(crate) struct Cookies {
    key: hmac::Key,
    started: std::time::Instant,
}

/// A cookie is good for one to two of these.
const COOKIE_SECONDS: u64 = 30;

impl Cookies {
    pub fn new() -> Self {
        Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &random::<32>()),
            started: std::time::Instant::now(),
        }
    }

    pub fn make(&self, path: Path, about: &[u8]) -> Tag {
        self.of(self.period(), path, about)
    }

    pub fn check(&self, cookie: &Tag, path: Path, about: &[u8]) -> bool {
        let period = self.period();
        same(cookie, &self.of(period, path, about))
            || period
                .checked_sub(1)
                .is_some_and(|before| same(cookie, &self.of(before, path, about)))
    }

    fn period(&self) -> u64 {
        self.started.elapsed().as_secs() / COOKIE_SECONDS
    }

    fn of(&self, period: u64, path: Path, about: &[u8]) -> Tag {
        tag(
            &self.key,
            "cookie",
            &[&period.to_be_bytes(), &path.bytes(), about],
        )
    }
}
