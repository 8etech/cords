//! `OpenMLS` objects stay in this module. Snapshots must only enter authenticated storage.
use ::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const SUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

#[derive(Debug, thiserror::Error)]
#[error("MLS operation rejected or persistent state is invalid")]
pub struct CryptoError;
fn checked<T, E>(value: Result<T, E>) -> Result<T, CryptoError> {
    value.map_err(|_| CryptoError)
}

pub struct ConversationCrypto {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    device_id: String,
}
impl std::fmt::Debug for ConversationCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConversationCrypto")
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u16,
    device_id: String,
    signer: SignatureKeyPair,
    records: Vec<(Vec<u8>, Vec<u8>)>,
}

#[derive(Debug)]
pub struct Commit {
    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
}
#[derive(Debug)]
pub enum Processed {
    Application {
        device_id: String,
        plaintext: Zeroizing<Vec<u8>>,
    },
    Commit,
}

impl ConversationCrypto {
    /// Check public Welcome framing for one recipient. Only joining and
    /// validating the resulting roster establishes who is in the group.
    /// # Errors
    /// Rejects a different suite, malformed frame or recipient count.
    pub fn single_welcome(bytes: &[u8]) -> Result<(), CryptoError> {
        let message = checked(MlsMessageIn::tls_deserialize_exact(bytes))?;
        match message.extract() {
            MlsMessageBodyIn::Welcome(w) if w.ciphersuite() == SUITE && w.secrets().len() == 1 => {
                Ok(())
            }
            _ => Err(CryptoError),
        }
    }
    /// # Errors
    /// Reject a wrong group, epoch or content type before accepting a staged change.
    pub fn check_commit(route: &str, epoch: u64, bytes: &[u8]) -> Result<(), CryptoError> {
        let message = checked(MlsMessageIn::tls_deserialize_exact(bytes))?;
        let wire = checked(message.try_into_protocol_message())?;
        if wire.content_type() != ContentType::Commit
            || wire.group_id().as_slice() != route.as_bytes()
            || wire.epoch().as_u64() != epoch
        {
            return Err(CryptoError);
        }
        Ok(())
    }
    /// Inspect public MLS framing without decrypting or claiming authenticity.
    /// Recipients still authenticate the sender and ciphertext through MLS.
    /// # Errors
    /// Rejects malformed frames, wrong groups and non-private application messages.
    pub fn application_epoch(route: &str, bytes: &[u8]) -> Result<u64, CryptoError> {
        let message = checked(MlsMessageIn::tls_deserialize_exact(bytes))?;
        let protocol = checked(message.try_into_protocol_message())?;
        if protocol.wire_format() != WireFormat::PrivateMessage
            || protocol.content_type() != ContentType::Application
            || protocol.group_id().as_slice() != route.as_bytes()
        {
            return Err(CryptoError);
        }
        Ok(protocol.epoch().as_u64())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn new(device_id: String) -> Result<Self, CryptoError> {
        Ok(Self {
            provider: OpenMlsRustCrypto::default(),
            signer: checked(SignatureKeyPair::new(SUITE.signature_algorithm()))?,
            device_id,
        })
    }
    /// Fresh storage under the same certified MLS signer. No existing
    /// KeyPackages, group secrets or ratchets are transferred.
    /// # Errors
    /// Fails if the library cannot serialize the device credential.
    pub fn isolated_provider(&self) -> Result<Self, CryptoError> {
        let bytes = Zeroizing::new(checked(serde_json::to_vec(&self.signer))?);
        Ok(Self {
            provider: OpenMlsRustCrypto::default(),
            signer: checked(serde_json::from_slice(&bytes))?,
            device_id: self.device_id.clone(),
        })
    }
    pub fn public_key(&self) -> Vec<u8> {
        self.signer.to_public_vec()
    }
    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(self.device_id.as_bytes().to_vec()).into(),
            signature_key: self.signer.to_public_vec().into(),
        }
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn snapshot(&self) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        #[derive(Serialize)]
        struct Borrowed<'a> {
            version: u16,
            device_id: &'a str,
            signer: &'a SignatureKeyPair,
            records: &'a [(Vec<u8>, Vec<u8>)],
        }
        // Serialize a borrowed signer; do not require clonable secret-key features.
        let mut records: Vec<_> = checked(self.provider.storage().values.read())?
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        records.sort_by(|a, b| a.0.cmp(&b.0));
        let records = Zeroizing::new(records);
        let output = checked(serde_json::to_vec(&Borrowed {
            version: 1,
            device_id: &self.device_id,
            signer: &self.signer,
            records: &records,
        }))?;
        Ok(Zeroizing::new(output))
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn restore(bytes: &[u8]) -> Result<Self, CryptoError> {
        let snapshot: Snapshot = checked(serde_json::from_slice(bytes))?;
        if snapshot.version != 1 {
            return Err(CryptoError);
        }
        let provider = OpenMlsRustCrypto::default();
        checked(provider.storage().values.write())?.extend(snapshot.records);
        Ok(Self {
            provider,
            signer: snapshot.signer,
            device_id: snapshot.device_id,
        })
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn key_package(&self) -> Result<Vec<u8>, CryptoError> {
        let bundle = checked(KeyPackage::builder().build(
            SUITE,
            &self.provider,
            &self.signer,
            self.credential(),
        ))?;
        checked(bundle.key_package().tls_serialize_detached())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn validate_key_package(bytes: &[u8], device: &str, key: &[u8]) -> Result<(), CryptoError> {
        let provider = OpenMlsRustCrypto::default();
        let incoming = checked(KeyPackageIn::tls_deserialize_exact(bytes))?;
        let package = checked(incoming.validate(provider.crypto(), ProtocolVersion::Mls10))?;
        if package.ciphersuite() != SUITE
            || package.leaf_node().credential().serialized_content() != device.as_bytes()
            || package.leaf_node().signature_key().as_slice() != key
        {
            return Err(CryptoError);
        }
        Ok(())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn create(&self, route: &str) -> Result<(), CryptoError> {
        if checked(MlsGroup::load(
            self.provider.storage(),
            &GroupId::from_slice(route.as_bytes()),
        ))?
        .is_some()
        {
            return Err(CryptoError);
        }
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(SUITE)
            .use_ratchet_tree_extension(true)
            .max_past_epochs(0)
            .build();
        checked(MlsGroup::new_with_group_id(
            &self.provider,
            &self.signer,
            &config,
            GroupId::from_slice(route.as_bytes()),
            self.credential(),
        ))?;
        Ok(())
    }
    fn group(&self, route: &str) -> Result<MlsGroup, CryptoError> {
        checked(MlsGroup::load(
            self.provider.storage(),
            &GroupId::from_slice(route.as_bytes()),
        ))?
        .ok_or(CryptoError)
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn epoch(&self, route: &str) -> Result<u64, CryptoError> {
        Ok(self.group(route)?.epoch().as_u64())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn add(&self, route: &str, package: &[u8]) -> Result<Commit, CryptoError> {
        let incoming = checked(KeyPackageIn::tls_deserialize_exact(package))?;
        let package = checked(incoming.validate(self.provider.crypto(), ProtocolVersion::Mls10))?;
        if package.ciphersuite() != SUITE {
            return Err(CryptoError);
        }
        let mut group = self.group(route)?;
        let (commit, welcome, _) =
            checked(group.add_members(&self.provider, &self.signer, &[package]))?;
        Ok(Commit {
            commit: checked(commit.tls_serialize_detached())?,
            welcome: checked(welcome.tls_serialize_detached())?,
        })
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn merge_pending(&self, route: &str) -> Result<(), CryptoError> {
        checked(self.group(route)?.merge_pending_commit(&self.provider))
    }
    /// Discard a locally staged member commit after the relay conclusively rejected it.
    /// # Errors
    /// Returns an error if the group is missing or its storage cannot be updated.
    pub fn discard_rejected_commit(&self, route: &str) -> Result<(), CryptoError> {
        checked(
            self.group(route)?
                .clear_pending_commit(self.provider.storage()),
        )
    }
    /// Stage cryptographic removal; persist and obtain relay acceptance before merging.
    /// # Errors
    /// Returns an error if the device is absent or MLS rejects the removal.
    pub fn remove(&self, route: &str, device: &str) -> Result<Vec<u8>, CryptoError> {
        let mut group = self.group(route)?;
        let member = group
            .members()
            .find(|member| member.credential.serialized_content() == device.as_bytes())
            .ok_or(CryptoError)?;
        let (commit, _, _) =
            checked(group.remove_members(&self.provider, &self.signer, &[member.index]))?;
        checked(commit.tls_serialize_detached())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn join(&self, route: &str, welcome: &[u8]) -> Result<(), CryptoError> {
        if checked(MlsGroup::load(
            self.provider.storage(),
            &GroupId::from_slice(route.as_bytes()),
        ))?
        .is_some()
        {
            return Err(CryptoError);
        }
        let message = checked(MlsMessageIn::tls_deserialize_exact(welcome))?;
        let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
            return Err(CryptoError);
        };
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .max_past_epochs(0)
            .build();
        let staged = checked(StagedWelcome::new_from_welcome(
            &self.provider,
            &config,
            welcome,
            None,
        ))?;
        let group = checked(staged.into_group(&self.provider))?;
        if group.group_id().as_slice() != route.as_bytes() {
            return Err(CryptoError);
        }
        Ok(())
    }
    /// Build replacement state in isolation after a fresh server-authorized add.
    /// The caller must verify the new roster before persisting this snapshot.
    /// # Errors
    /// Rejects invalid Welcome material or an epoch that does not advance.
    pub fn rejoin(&self, route: &str, welcome: &[u8]) -> Result<Self, CryptoError> {
        let previous_epoch = self.epoch(route)?;
        let replacement = Self::restore(&self.snapshot()?)?;
        checked(
            replacement
                .group(route)?
                .delete(replacement.provider.storage()),
        )?;
        replacement.join(route, welcome)?;
        if replacement.epoch(route)? <= previous_epoch {
            return Err(CryptoError);
        }
        Ok(replacement)
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn encrypt(&self, route: &str, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let message = checked(self.group(route)?.create_message(
            &self.provider,
            &self.signer,
            plaintext,
        ))?;
        checked(message.tls_serialize_detached())
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn process(&self, route: &str, bytes: &[u8]) -> Result<Processed, CryptoError> {
        self.process_from(route, bytes, None)
    }
    /// # Errors
    /// Additionally match the authenticated MLS sender to a signed delivery envelope.
    pub fn process_from(
        &self,
        route: &str,
        bytes: &[u8],
        expected: Option<&str>,
    ) -> Result<Processed, CryptoError> {
        let incoming = checked(MlsMessageIn::tls_deserialize_exact(bytes))?;
        let protocol = checked(incoming.try_into_protocol_message())?;
        let mut group = self.group(route)?;
        let processed = checked(group.process_message(&self.provider, protocol))?;
        let device_id = checked(String::from_utf8(
            processed.credential().serialized_content().to_vec(),
        ))?;
        if expected.is_some_and(|id| id != device_id) {
            return Err(CryptoError);
        }
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => Ok(Processed::Application {
                device_id,
                plaintext: Zeroizing::new(message.into_bytes()),
            }),
            ProcessedMessageContent::StagedCommitMessage(commit) => {
                checked(group.merge_staged_commit(&self.provider, *commit))?;
                Ok(Processed::Commit)
            }
            _ => Err(CryptoError),
        }
    }
    /// # Errors
    /// Returns an error if MLS rejects the operation or the stored group state is invalid.
    pub fn roster(&self, route: &str) -> Result<Vec<(String, Vec<u8>)>, CryptoError> {
        self.group(route)?
            .members()
            .map(|member| {
                Ok((
                    checked(String::from_utf8(
                        member.credential.serialized_content().to_vec(),
                    ))?,
                    member.signature_key,
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_provider_keeps_the_signer_without_copying_groups() -> Result<(), CryptoError> {
        let channel = ConversationCrypto::new("one".into())?;
        channel.create("channel")?;
        let direct = channel.isolated_provider()?;
        assert_eq!(direct.public_key(), channel.public_key());
        assert!(direct.epoch("channel").is_err());
        direct.create("dm/example")?;
        assert!(channel.epoch("dm/example").is_err());
        let restored = ConversationCrypto::restore(&direct.snapshot()?)?;
        assert_eq!(restored.epoch("dm/example")?, 0);
        assert!(restored.epoch("channel").is_err());
        Ok(())
    }

    #[test]
    fn independent_persistent_members_exchange() -> Result<(), CryptoError> {
        let a = ConversationCrypto::new("a".into())?;
        let b = ConversationCrypto::new("b".into())?;
        assert_ne!(a.public_key(), b.public_key());
        let package = b.key_package()?;
        ConversationCrypto::validate_key_package(&package, "b", &b.public_key())?;
        assert!(ConversationCrypto::validate_key_package(&package, "a", &a.public_key()).is_err());
        a.create("channel")?;
        let commit = a.add("channel", &package)?;
        a.merge_pending("channel")?;
        ConversationCrypto::single_welcome(&commit.welcome)?;
        assert!(ConversationCrypto::single_welcome(&commit.commit).is_err());
        assert!(ConversationCrypto::single_welcome(b"plain").is_err());
        b.join("channel", &commit.welcome)?;
        let bytes = a.encrypt("channel", b"hello")?;
        assert_eq!(ConversationCrypto::application_epoch("channel", &bytes)?, 1);
        assert!(ConversationCrypto::application_epoch("other", &bytes).is_err());
        assert!(ConversationCrypto::application_epoch("channel", &commit.welcome).is_err());
        assert!(
            ConversationCrypto::application_epoch("channel", &bytes[..bytes.len() - 1]).is_err()
        );
        let Processed::Application {
            device_id,
            plaintext,
        } = b.process("channel", &bytes)?
        else {
            return Err(CryptoError);
        };
        assert_eq!(device_id, "a");
        assert_eq!(&**plaintext, b"hello");
        let a = ConversationCrypto::restore(&a.snapshot()?)?;
        let b = ConversationCrypto::restore(&b.snapshot()?)?;
        assert!(b.process("channel", &bytes).is_err());
        let bytes = b.encrypt("channel", b"after restart")?;
        assert!(matches!(
            a.process("channel", &bytes)?,
            Processed::Application { .. }
        ));
        assert_eq!(a.epoch("channel")?, 1);
        let _rejected = a.remove("channel", "b")?;
        let a = ConversationCrypto::restore(&a.snapshot()?)?;
        a.discard_rejected_commit("channel")?;
        assert_eq!(a.epoch("channel")?, 1);
        assert_eq!(a.roster("channel")?.len(), 2);
        let removal = a.remove("channel", "b")?;
        assert!(ConversationCrypto::application_epoch("channel", &removal).is_err());
        let offline_b = ConversationCrypto::restore(&b.snapshot()?)?;
        a.merge_pending("channel")?;
        assert!(matches!(b.process("channel", &removal)?, Processed::Commit));
        let after_removal = a.encrypt("channel", b"excluded")?;
        assert!(b.process("channel", &after_removal).is_err());
        assert!(
            offline_b.process("channel", &after_removal).is_err(),
            "an offline removed device must not decrypt ciphertext from the new epoch"
        );
        assert!(b.rejoin("channel", &commit.welcome).is_err());
        assert!(b.rejoin("channel", b"invalid welcome").is_err());
        let added = a.add("channel", &b.key_package()?)?;
        a.merge_pending("channel")?;
        let fresh = b.rejoin("channel", &added.welcome)?;
        assert_eq!(fresh.epoch("channel")?, a.epoch("channel")?);
        assert!(matches!(
            fresh.process("channel", &a.encrypt("channel", b"fresh enrollment")?)?,
            Processed::Application { .. }
        ));
        Ok(())
    }
}
