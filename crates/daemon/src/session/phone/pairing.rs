//! One open pairing, from the code on the screen to a phone that is kept.
//!
//! The steps and the arithmetic are in the link contract ("Pairing") and are tested
//! against `tests/link/pairing.json`. State lives in memory only: closing the
//! pairing, five minutes without a phone, or a restart forget it. The first right
//! proof spends the code. Nothing reaches `phones.json` before the person at the
//! computer has confirmed the check words and the phone has run its test.
use super::{
    super::api::{Fault, Result},
    store::{Permissions, Pin},
};
use aws_lc_rs::{
    constant_time, hmac,
    signature::{ECDSA_P256_SHA256_ASN1, ParsedPublicKey},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const OPEN_FOR: Duration = Duration::from_secs(300);
const TEST_WITHIN: Duration = Duration::from_secs(120);
/// Wrong proofs without a wait, and the number that closes the pairing.
const FREE_TRIES: u32 = 3;
const MAX_TRIES: u32 = 10;
const MAX_HELLOS: usize = 16;
static WORDS: &str = include_str!("words.txt");

struct Hello {
    nonce: [u8; 32],
    name: String,
    model: String,
}
#[derive(Clone)]
pub(super) struct Candidate {
    pub pin: Pin,
    pub name: String,
    pub model: String,
    pub confirm_key: String,
    pub words: Vec<&'static str>,
    pub permissions: Permissions,
}
pub(super) enum Stage {
    /// Showing the code.
    Open,
    /// A phone proved the code. The person compares the words.
    Waiting(Candidate),
    /// Confirmed. The phone may run its test.
    Trial(Candidate, Instant),
    Declined(Pin),
    Done(Pin),
}
pub(super) struct Pairing {
    pub code: String,
    opened: Instant,
    wrong: u32,
    next_try: Instant,
    hellos: BTreeMap<Pin, Hello>,
    pub stage: Stage,
}
pub(super) fn decode32(text: &str) -> Option<[u8; 32]> {
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}
fn commit(nonce: &[u8; 32]) -> [u8; 32] {
    Sha256::digest(nonce).into()
}
fn proof(
    code: &str,
    computer: &Pin,
    phone: &Pin,
    nonce: &[u8; 32],
    theirs: &[u8; 32],
) -> hmac::Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes());
    let mut mac = hmac::Context::with_key(&key);
    for part in [
        b"happybot-pair-v1".as_slice(),
        &computer.0,
        &phone.0,
        &commit(nonce),
        theirs,
    ] {
        mac.update(part);
    }
    mac.sign()
}
fn words(computer: &Pin, phone: &Pin, nonce: &[u8; 32], theirs: &[u8; 32]) -> Vec<&'static str> {
    let list: Vec<_> = WORDS.lines().collect();
    let mut hash = Sha256::new();
    for part in [
        b"happybot-words-v1".as_slice(),
        &computer.0,
        &phone.0,
        nonce,
        theirs,
    ] {
        hash.update(part);
    }
    hash.finalize()[..4]
        .iter()
        .map(|n| list[*n as usize])
        .collect()
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Fault::failed("Could not make a pairing code."))?;
    Ok(bytes)
}
fn over() -> Fault {
    Fault::new(
        "pairing_closed",
        "This code no longer works. Show a new one on the computer.",
    )
}

impl Pairing {
    pub fn open() -> Result<Self> {
        let code = random::<8>()?
            .iter()
            .map(|b| ALPHABET[(b & 31) as usize] as char)
            .collect();
        let now = Instant::now();
        Ok(Self {
            code,
            opened: now,
            wrong: 0,
            next_try: now,
            hellos: BTreeMap::new(),
            stage: Stage::Open,
        })
    }
    /// Seconds until the current stage runs out.
    pub fn left(&self) -> u64 {
        let end = match self.stage {
            Stage::Trial(_, since) => since + TEST_WITHIN,
            _ => self.opened + OPEN_FOR,
        };
        end.saturating_duration_since(Instant::now()).as_secs()
    }
    pub fn expired(&self) -> bool {
        self.left() == 0
    }
    /// Whether a key that is not paired may finish a handshake now.
    pub fn admits(&self, pin: &Pin) -> bool {
        match &self.stage {
            Stage::Open => !self.expired(),
            Stage::Waiting(c) => c.pin == *pin && !self.expired(),
            Stage::Trial(c, _) => c.pin == *pin && !self.expired(),
            // Long enough to tell the phone how it ended.
            Stage::Declined(p) => p == pin && !self.expired(),
            // From here on only the list of phones counts. Vouching for the key
            // here as well would keep a phone in after its removal.
            Stage::Done(_) => false,
        }
    }
    pub fn hello(&mut self, pin: Pin, name: String, model: String) -> Result<[u8; 32]> {
        if !matches!(self.stage, Stage::Open) || self.expired() {
            return Err(over());
        }
        if self.hellos.len() >= MAX_HELLOS && !self.hellos.contains_key(&pin) {
            return Err(Fault::new("busy", "Too many phones are trying to pair."));
        }
        let nonce = random()?;
        self.hellos.insert(pin, Hello { nonce, name, model });
        Ok(commit(&nonce))
    }
    /// Checks a proof. A right one spends the code and returns the computer's nonce.
    pub fn prove(
        &mut self,
        computer: &Pin,
        pin: Pin,
        nonce: &str,
        given: &str,
        confirm_key: &str,
    ) -> Result<[u8; 32]> {
        if !matches!(self.stage, Stage::Open) || self.expired() {
            return Err(over());
        }
        if Instant::now() < self.next_try {
            return Err(Fault::new(
                "slow_down",
                "Too many wrong codes. Wait a moment and try again.",
            ));
        }
        // One hello buys one try, so that a nonce never meets two proofs.
        let hello = self
            .hellos
            .remove(&pin)
            .ok_or_else(|| Fault::invalid("Start the pairing first."))?;
        let theirs = decode32(nonce).ok_or_else(|| Fault::invalid("The nonce is malformed."))?;
        let given = decode32(given).ok_or_else(|| Fault::invalid("The proof is malformed."))?;
        if !confirm_key_valid(confirm_key) {
            return Err(Fault::invalid("The phone's confirmation key is malformed."));
        }
        let wanted = proof(&self.code, computer, &pin, &hello.nonce, &theirs);
        if constant_time::verify_slices_are_equal(wanted.as_ref(), &given).is_err() {
            self.wrong += 1;
            if self.wrong >= MAX_TRIES {
                self.opened = Instant::now() - OPEN_FOR;
                return Err(over());
            }
            if self.wrong >= FREE_TRIES {
                self.next_try =
                    Instant::now() + Duration::from_secs(1 << (self.wrong - FREE_TRIES));
            }
            return Err(Fault::new(
                "wrong_code",
                "That code is not right. Check it and try again.",
            ));
        }
        self.stage = Stage::Waiting(Candidate {
            words: words(computer, &pin, &hello.nonce, &theirs),
            pin,
            name: hello.name,
            model: hello.model,
            confirm_key: confirm_key.to_owned(),
            permissions: Permissions::default(),
        });
        self.hellos.clear();
        Ok(hello.nonce)
    }
    pub fn answer(&mut self, accept: bool, permissions: Permissions) -> Result<()> {
        let Stage::Waiting(candidate) = &self.stage else {
            return Err(Fault::missing("No phone is waiting for an answer."));
        };
        if self.expired() {
            return Err(over());
        }
        self.stage = if accept {
            let mut candidate = candidate.clone();
            candidate.permissions = permissions;
            Stage::Trial(candidate, Instant::now())
        } else {
            Stage::Declined(candidate.pin)
        };
        Ok(())
    }
}
/// An uncompressed or compressed P-256 key in SubjectPublicKeyInfo form.
fn confirm_key_valid(text: &str) -> bool {
    URL_SAFE_NO_PAD.decode(text).is_ok_and(|der| {
        der.len() <= 200 && ParsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &der).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn confirm_key() -> String {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        URL_SAFE_NO_PAD.encode(rcgen::PublicKeyData::subject_public_key_info(&key))
    }

    #[test]
    fn arithmetic_matches_the_shared_answers() {
        assert_eq!(
            WORDS,
            include_str!("../../../tests/link/words.txt"),
            "the packaged word list drifted from the contract"
        );
        let data: Value =
            serde_json::from_str(include_str!("../../../tests/link/pairing.json")).unwrap();
        for case in data["cases"].as_array().unwrap() {
            let bytes = |key: &str| decode32(case[key].as_str().unwrap()).unwrap();
            let (computer, phone) = (Pin(bytes("computer_pin")), Pin(bytes("phone_pin")));
            let (ours, theirs) = (bytes("computer_nonce"), bytes("phone_nonce"));
            assert_eq!(commit(&ours), bytes("commit"));
            let code = case["code"].as_str().unwrap();
            assert_eq!(
                proof(code, &computer, &phone, &ours, &theirs).as_ref(),
                bytes("proof")
            );
            assert_eq!(
                serde_json::json!(words(&computer, &phone, &ours, &theirs)),
                case["words"]
            );
        }
    }

    #[test]
    fn a_code_works_once_and_wrong_ones_slow_down_then_close() {
        let (computer, phone) = (Pin([1; 32]), Pin([2; 32]));
        let nonce = URL_SAFE_NO_PAD.encode([3; 32]);
        let key = confirm_key();
        let mut pairing = Pairing::open().unwrap();
        assert!(pairing.code.bytes().all(|b| ALPHABET.contains(&b)));
        assert!(pairing.admits(&phone));
        let wrong = URL_SAFE_NO_PAD.encode([4; 32]);
        for attempt in 1..=MAX_TRIES {
            pairing.hello(phone, "Phone".into(), String::new()).unwrap();
            if attempt > FREE_TRIES {
                let early = pairing.prove(&computer, phone, &nonce, &wrong, &key);
                assert_eq!(early.unwrap_err().code, "slow_down");
                pairing.next_try = Instant::now();
            }
            let code = pairing
                .prove(&computer, phone, &nonce, &wrong, &key)
                .unwrap_err()
                .code;
            assert_eq!(
                code,
                if attempt == MAX_TRIES {
                    "pairing_closed"
                } else {
                    "wrong_code"
                }
            );
        }
        assert!(!pairing.admits(&phone));

        let mut pairing = Pairing::open().unwrap();
        pairing.hello(phone, "Phone".into(), String::new()).unwrap();
        let ours = pairing.hellos[&phone].nonce;
        let right = proof(&pairing.code, &computer, &phone, &ours, &[3; 32]);
        let right = URL_SAFE_NO_PAD.encode(right.as_ref());
        let missing = pairing.prove(&computer, phone, &nonce, &right, "AAAA");
        assert_eq!(missing.unwrap_err().code, "invalid");
        // The failed try used up the hello.
        assert!(
            pairing
                .prove(&computer, phone, &nonce, &right, &key)
                .is_err()
        );
        pairing.hello(phone, "Phone".into(), String::new()).unwrap();
        let ours = pairing.hellos[&phone].nonce;
        let right = proof(&pairing.code, &computer, &phone, &ours, &[3; 32]);
        let right = URL_SAFE_NO_PAD.encode(right.as_ref());
        assert_eq!(
            pairing
                .prove(&computer, phone, &nonce, &right, &key)
                .unwrap(),
            ours
        );
        // The code is spent, and only this phone gets further.
        assert!(!pairing.admits(&Pin([9; 32])));
        assert!(pairing.admits(&phone));
        assert!(
            pairing
                .hello(Pin([9; 32]), "Other".into(), String::new())
                .is_err()
        );
        pairing.answer(true, Permissions::default()).unwrap();
        assert!(matches!(pairing.stage, Stage::Trial(..)));
        assert!(pairing.answer(true, Permissions::default()).is_err());
    }
}
