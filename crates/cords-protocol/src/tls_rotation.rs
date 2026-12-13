//! Persistent signing identity authorization for a direct TLS endpoint.
use crate::messaging::{InvalidObject, Signed, Statement, decode};
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/.well-known/cords/tls-identity";
pub const LIMIT: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotation {
    pub server_id: String,
    pub previous_key: String,
    pub replacement_key: String,
    pub valid_from: u64,
    pub valid_until: u64,
    pub sequence: u64,
}

impl Statement for Rotation {
    const DOMAIN: &'static str = "CORDS-TLS-ROTATION-V1";
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointIdentity {
    pub server_id: String,
    pub tls_key: String,
    pub sequence: u64,
}

impl Statement for EndpointIdentity {
    const DOMAIN: &'static str = "CORDS-TLS-ENDPOINT-V1";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messaging::{encode, hash, signing_bytes};
    use ed25519_dalek::{Signer as _, SigningKey};

    fn signed<T: Statement>(key: &SigningKey, value: T) -> Result<Signed<T>, InvalidObject> {
        let signature = encode(key.sign(&signing_bytes(&value)?).to_bytes());
        Ok(Signed { value, signature })
    }

    #[test]
    fn offline_client_checks_entire_chain_and_rejects_rollbacks() -> Result<(), InvalidObject> {
        let signer = SigningKey::from_bytes(&[21; 32]);
        let key = encode(signer.verifying_key().to_bytes());
        let old = hash(b"old spki");
        let middle = hash(b"middle spki");
        let last = hash(b"replacement spki");
        let rotation =
            |previous_key, replacement_key, valid_from, valid_until, sequence| Rotation {
                server_id: "server".into(),
                previous_key,
                replacement_key,
                valid_from,
                valid_until,
                sequence,
            };
        let evidence = Evidence {
            endpoint: signed(
                &signer,
                EndpointIdentity {
                    server_id: "server".into(),
                    tls_key: last.clone(),
                    sequence: 2,
                },
            )?,
            rotations: vec![
                signed(&signer, rotation(old.clone(), middle.clone(), 100, 150, 1))?,
                signed(&signer, rotation(middle.clone(), last.clone(), 160, 300, 2))?,
            ],
        };
        assert_eq!(verify(&evidence, &key, "server", &old, 0, &last, 175)?, 2);
        assert_eq!(
            verify(&evidence, &key, "server", &middle, 1, &last, 175)?,
            2
        );
        assert!(verify(&evidence, &key, "server", &old, 0, &last, 301).is_err());
        assert!(verify(&evidence, &key, "server", &old, 0, &last, 159).is_err());
        assert!(verify(&evidence, &key, "server", &last, 2, &middle, 175).is_err());
        assert!(verify(&evidence, &key, "separate proxy", &old, 0, &last, 175).is_err());
        let mut tampered = evidence.clone();
        tampered.rotations[0].value.valid_until = 250;
        assert!(verify(&tampered, &key, "server", &old, 0, &last, 175).is_err());
        let mut gap = evidence;
        gap.rotations.remove(0);
        assert!(verify(&gap, &key, "server", &old, 0, &last, 175).is_err());
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub endpoint: Signed<EndpointIdentity>,
    pub rotations: Vec<Signed<Rotation>>,
}

/// Verify an uninterrupted signed path from the persisted key and sequence.
/// Historical records are checked at their successor's activation order. The
/// final authorization must be valid when the replacement is first accepted.
///
/// # Errors
/// Returns an error for invalid signatures, rollback, expired authorization, or a discontinuity.
pub fn verify(
    evidence: &Evidence,
    signing_key: &str,
    server_id: &str,
    previous_key: &str,
    sequence: u64,
    presented_key: &str,
    time: u64,
) -> Result<u64, InvalidObject> {
    evidence.endpoint.verify(signing_key)?;
    let endpoint = &evidence.endpoint.value;
    if endpoint.server_id != server_id
        || endpoint.tls_key != presented_key
        || endpoint.sequence < sequence
        || evidence.rotations.len() > LIMIT
    {
        return Err(InvalidObject);
    }
    if presented_key == previous_key {
        return if endpoint.sequence == sequence {
            Ok(sequence)
        } else {
            Err(InvalidObject)
        };
    }
    let mut expected = sequence;
    let mut key = previous_key;
    let mut activated = 0;
    let mut expires = 0;
    for entry in evidence
        .rotations
        .iter()
        .filter(|entry| entry.value.sequence > sequence)
    {
        entry.verify(signing_key)?;
        let value = &entry.value;
        expected = expected.checked_add(1).ok_or(InvalidObject)?;
        if value.sequence != expected
            || value.server_id != server_id
            || value.previous_key != key
            || value.previous_key == value.replacement_key
            || decode(&value.replacement_key)?.len() != 32
            || value.valid_from < activated
            || value.valid_from > time
            || value.valid_until < value.valid_from
        {
            return Err(InvalidObject);
        }
        activated = value.valid_from;
        expires = value.valid_until;
        key = &value.replacement_key;
    }
    if expected == endpoint.sequence && key == presented_key && expires >= time {
        Ok(expected)
    } else {
        Err(InvalidObject)
    }
}
