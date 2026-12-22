//! Proof that a person confirmed one exact action on their phone.
//!
//! The phone keeps a second key in its secure hardware that signs only after a
//! fingerprint, face or PIN check. The signature covers a challenge that works once,
//! the decision and the exact text that the phone showed (link contract, "Confirming a
//! `danger` action"). Pure functions: the caller owns the challenge and uses it up.
use super::{
    super::{
        api::{Fault, Result},
        store as files,
    },
    store::Phone,
};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;

/// The uncompressed point at the end of a P-256 SubjectPublicKeyInfo.
const POINT: usize = 65;

/// What a phone shows for an approval, and what it signs.
pub(super) fn shown(event: &Value) -> String {
    let text = |key: &str| event[key].as_str().unwrap_or_default().to_owned();
    format!("{}\n{}", text("summary"), text("detail"))
}
pub(super) fn signed_text(challenge: &str, decision: &str, shown: &str) -> String {
    format!(
        "happybot-confirm-v1\n{challenge}\n{decision}\n{}",
        files::hash(shown.as_bytes())
    )
}
pub(super) fn check(
    phone: &Phone,
    challenge: &str,
    decision: &str,
    shown: &str,
    signature: &str,
) -> Result<()> {
    let refused = || {
        Fault::new(
            "not_confirmed",
            "Confirm this with your fingerprint, face or PIN on the phone.",
        )
    };
    let key = URL_SAFE_NO_PAD
        .decode(&phone.confirm_key)
        .ok()
        .filter(|k| k.len() > POINT)
        .ok_or_else(refused)?;
    let signature = URL_SAFE_NO_PAD.decode(signature).map_err(|_| refused())?;
    if challenge.is_empty() || signature.is_empty() {
        return Err(refused());
    }
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &key[key.len() - POINT..])
        .verify(
            signed_text(challenge, decision, shown).as_bytes(),
            &signature,
        )
        .map_err(|_| refused())
}
