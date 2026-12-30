//! Exact membership verification for one two-account MLS group.
//! A proof here is necessary, never sufficient for server admission.
use super::*;
use cords_protocol::messaging::DeviceRevocation;

#[derive(Clone)]
struct Head {
    root: String,
    generation: u64,
    digest: String,
}

/// A candidate is independent of the last accepted roster. Install it only
/// after matching the expected committed group with [Self::verify].
#[derive(Clone)]
pub struct Roster {
    group: String,
    epoch: u64,
    heads: BTreeMap<String, Head>,
    active: BTreeMap<String, Contact>,
    seen: BTreeSet<String>,
    keys: BTreeSet<String>,
}

impl std::fmt::Debug for Roster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct roster [private]")
    }
}

impl Roster {
    /// Construct the epoch-one expectation from the two pinned endpoints.
    /// # Errors
    /// Rejects unverified credentials, repeated accounts, devices or keys.
    pub fn pair(scope: &Scope, contacts: &[Contact; 2], time: u64) -> Result<Self> {
        ensure!(scope.valid(), "Malformed direct scope");
        let mut roster = Self {
            group: scope.group(),
            epoch: 1,
            heads: BTreeMap::new(),
            active: BTreeMap::new(),
            seen: BTreeSet::new(),
            keys: BTreeSet::new(),
        };
        for (endpoint, c) in [&scope.first, &scope.second].into_iter().zip(contacts) {
            validate_contact(c, time)?;
            ensure!(
                &Endpoint::from_contact(c)? == endpoint,
                "Direct endpoint mismatch"
            );
            roster.insert(c)?;
        }
        Ok(roster)
    }

    fn insert(&mut self, contact: &Contact) -> Result<()> {
        let auth = &contact.authorization.value;
        ensure!(
            self.seen.insert(auth.device_id.clone())
                && self.keys.insert(auth.device_public_key.clone())
                && self
                    .keys
                    .insert(contact.mls_binding.value.mls_public_key.clone()),
            "Reused direct identity"
        );
        self.heads.insert(
            auth.account_id.clone(),
            Head {
                root: auth.root_public_key.clone(),
                generation: auth.generation,
                digest: hash(canonical(&contact.authorization)?),
            },
        );
        self.active.insert(auth.device_id.clone(), contact.clone());
        Ok(())
    }

    fn devices(&self, account: &str) -> usize {
        self.active
            .values()
            .filter(|c| c.authorization.value.account_id == account)
            .count()
    }

    /// Derive a single verified enrollment expectation. The MLS commit must
    /// still be checked in a disposable provider before changing live state.
    /// # Errors
    /// Requires a fresh root-authorized next device and its own KeyPackage.
    pub fn adding(&self, contact: &Contact, package: &[u8], time: u64) -> Result<Self> {
        validate_contact(contact, time)?;
        let auth = &contact.authorization.value;
        let head = self
            .heads
            .get(&auth.account_id)
            .context("Unrelated account")?;
        ensure!(
            self.devices(&auth.account_id) < 4
                && self.seen.len() < 64
                && auth.root_public_key == head.root
                && Some(auth.generation) == head.generation.checked_add(1)
                && auth.previous_record_hash.as_ref() == Some(&head.digest),
            "Stale or conflicting direct enrollment"
        );
        ConversationCrypto::validate_key_package(
            package,
            &auth.device_id,
            &decode(&contact.mls_binding.value.mls_public_key)?,
        )?;
        let mut next = self.clone();
        next.epoch = self.epoch.checked_add(1).context("Epoch exhausted")?;
        next.insert(contact)?;
        Ok(next)
    }

    /// Derive a cryptographic exclusion expectation after a root revocation.
    /// # Errors
    /// Refuses gaps, replays, unknown devices or removing the final account leaf.
    pub fn removing(&self, record: &Signed<DeviceRevocation>, time: u64) -> Result<Self> {
        let r = &record.value;
        let mut next = self.clone();
        let head = next
            .heads
            .get_mut(&r.account_id)
            .context("Unrelated account")?;
        record.verify(&head.root)?;
        ensure!(
            r.version == 1
                && r.issued_at <= time.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS)
                && Some(r.generation) == head.generation.checked_add(1)
                && r.previous_state_hash == head.digest
                && self.devices(&r.account_id) > 1
                && self.active.get(&r.revoked_device_id).is_some_and(|c| c
                    .authorization
                    .value
                    .account_id
                    == r.account_id),
            "Invalid direct revocation"
        );
        head.generation = r.generation;
        head.digest = hash(canonical(record)?);
        next.active.remove(&r.revoked_device_id);
        next.epoch = self.epoch.checked_add(1).context("Epoch exhausted")?;
        Ok(next)
    }

    /// Check a provider after Welcome, local merge, or offline commit replay.
    /// # Errors
    /// Rejects any additional, missing, expired or substituted device.
    pub fn verify(&self, crypto: &ConversationCrypto, time: u64) -> Result<()> {
        let actual = crypto.roster(&self.group)?;
        ensure!(
            crypto.epoch(&self.group)? == self.epoch && actual.len() == self.active.len(),
            "Unexpected direct epoch or leaf count"
        );
        for (device, contact) in &self.active {
            validate_contact(contact, time)?;
            ensure!(
                actual.iter().any(|(id, key)| id == device
                    && encode(key) == contact.mls_binding.value.mls_public_key),
                "Unexpected direct membership"
            );
        }
        Ok(())
    }
}
