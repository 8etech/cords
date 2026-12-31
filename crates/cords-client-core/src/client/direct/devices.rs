//! Account-authorized linking and explicit, per-conversation device inclusion.
use super::*;
pub use cords_identity::Enrollment;
use cords_protocol::messaging::{DeviceAuthorization, DeviceRevocation};

#[derive(Serialize, Deserialize)]
pub(super) enum Issued {
    Device(Signed<DeviceAuthorization>),
    Removal(RevocationRequest),
}
/// Public, one-use enrollment package. Transfer over an independently verified path.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    server: String,
    thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ancestry: Option<String>,
    contact: Contact,
    package: String,
}
impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Device package [private]")
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct Waiting {
    pub(super) server: String,
    pub(super) snapshot: String,
    #[serde(default)]
    pub(super) history: Option<lineage::Evidence>,
    pub(super) package: String,
}

impl Client {
    #[must_use]
    pub fn root_present(&self) -> bool {
        self.identity.holds_root()
    }
    fn issuance_head(&self) -> Result<(u64, String)> {
        let list = &self.durable.direct.issued;
        ensure!(
            self.identity.holds_root() && list.len() < 64,
            "Use the original root installation"
        );
        Ok(match list.last() {
            None => (
                self.identity.authorization.value.generation,
                hash(canonical(&self.identity.authorization)?),
            ),
            Some(Issued::Device(c)) => (c.value.generation, hash(canonical(c)?)),
            Some(Issued::Removal(r)) => (r.record.value.generation, hash(canonical(&r.record)?)),
        })
    }
    /// Certify the complete public key compared on the new installation.
    /// # Errors
    /// Requires local root custody and durable storage. Never passes root material to the device.
    pub async fn certify_device(
        &mut self,
        verified_key: &str,
    ) -> Result<Signed<DeviceAuthorization>> {
        ensure!(
            !self.durable.burned && !self.durable.revoked,
            "Account unavailable"
        );
        for item in &self.durable.direct.issued {
            if let Issued::Device(c) = item
                && c.value.device_public_key == verified_key
            {
                ensure!(
                    !self.revoked_link(&c.value.device_id),
                    "Generate a fresh device key"
                );
                return Ok(c.clone());
            }
        }
        let (generation, previous) = self.issuance_head()?;
        let mut auth = self.identity.authorization.value.clone();
        ensure!(auth.device_public_key != verified_key, "Use a new key");
        auth.generation = generation
            .checked_add(1)
            .context("Device generation exhausted")?;
        auth.previous_record_hash = Some(previous);
        auth.created_at = now()?;
        auth.device_id = id();
        auth.device_public_key = verified_key.to_owned();
        let record = self.identity.sign_root(auth)?;
        cords_identity::validate_authorization(&record, now()?)?;
        self.durable
            .direct
            .issued
            .push(Issued::Device(record.clone()));
        self.save_issuance().await?;
        Ok(record)
    }
    pub(super) async fn save_issuance(&mut self) -> Result<()> {
        if let Err(e) = self.persist(&[], &[]).await {
            self.reload().await?;
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn revoked_link(&self, device: &str) -> bool {
        self.durable
            .direct
            .issued
            .iter()
            .any(|i| matches!(i,Issued::Removal(r) if r.record.value.revoked_device_id==device))
    }
    /// Stage the private package in this installation's vault before exporting the public part.
    /// # Errors
    /// Requires a linked installation, exact conversation ID and matching courier.
    pub async fn offer_direct_device(&mut self, thread: &str) -> Result<Offer> {
        self.prepare_offer(thread, None).await
    }

    pub(super) async fn prepare_offer(
        &mut self,
        thread: &str,
        history: Option<lineage::Evidence>,
    ) -> Result<Offer> {
        ensure!(
            !self.identity.holds_root()
                && self.supports_direct()
                && self.feature(wire::DEVICES)
                && !self.durable.direct.threads.contains_key(thread)
                && uuid::Uuid::parse_str(thread)
                    .is_ok_and(|v| v.get_version_num() == 7 && v.to_string() == thread),
            "Invalid linked device offer"
        );
        let server = self.durable.server_id.clone();
        let mut contact = self.self_contact()?;
        contact.user_card = None;
        ensure!(
            history.is_none() || !self.durable.direct.waiting.contains_key(thread),
            "An offer already exists. Use its conversation ID to retrieve it."
        );
        if !self.durable.direct.waiting.contains_key(thread) {
            ensure!(
                self.durable.direct.waiting.len() < ROUTES,
                "Too many device offers"
            );
            let provider = self.crypto.isolated_provider()?;
            let package = encode(provider.key_package()?);
            self.durable.direct.waiting.insert(
                thread.into(),
                Waiting {
                    server: server.clone(),
                    package,
                    history,
                    snapshot: encode(provider.snapshot()?.as_slice()),
                },
            );
            self.save_issuance().await?;
        }
        let offer = self
            .durable
            .direct
            .waiting
            .get(thread)
            .context("Missing offer")?;
        ensure!(offer.server == server, "Select the requested courier");
        Ok(Offer {
            ancestry: offer
                .history
                .as_ref()
                .map(lineage::Evidence::digest)
                .transpose()?,
            server,
            thread: thread.into(),
            contact,
            package: offer.package.clone(),
        })
    }

    pub(super) async fn device_change(&mut self, t: &mut Thread, op: Operation) -> Result<Action> {
        ensure!(
            self.feature(wire::DEVICES)
                && wire::devices(&t.frames)
                && t.ready()
                && self.identity.holds_root()
                && t.frames.len()
                    < wire::start(&t.frames)
                        + if self.feature(wire::LINEAGE) {
                            wire::message_limit(&t.frames)
                                + if matches!(op, Operation::RemoveDevice(_)) {
                                    wire::REMOVALS
                                } else {
                                    0
                                }
                        } else {
                            wire::LEGACY_MESSAGES
                        },
            "Device changes unavailable"
        );
        let provider = t.provider(&self.crypto)?;
        let roster = t.roster()?;
        roster.verify(&provider, now()?)?;
        let group = t.scope.group();
        let action = match op {
            Operation::AddDevice(offer) => {
                ensure!(
                    offer.ancestry == t.ancestry()?
                        && (t.prior.is_empty() || self.feature(wire::LINEAGE)),
                    "Prepare this invitation with the current courier evidence first"
                );
                let Offer {
                    ancestry,
                    server,
                    thread,
                    contact,
                    package,
                } = *offer;
                ensure!(thread==t.scope.id && server==t.scope.server && !self.revoked_link(&contact.authorization.value.device_id)
                    && self.durable.direct.issued.iter().any(|i| matches!(i,Issued::Device(c) if c.signature==contact.authorization.signature)),"Unexpected device");
                let kp = decode(&package)?;
                roster.adding(&contact, &kp, now()?)?;
                let end = Endpoint::from_contact(&contact)?;
                ensure!(
                    self.members()
                        .await?
                        .iter()
                        .any(|c| Endpoint::from_contact(c).ok().as_ref() == Some(&end)),
                    "Device must join this courier first"
                );
                let added = provider.add(&group, &kp)?;
                Action::Add {
                    ancestry,
                    contact: Box::new(contact),
                    package,
                    commit: encode(added.commit),
                    welcome: encode(added.welcome),
                }
            }
            Operation::RemoveDevice(device) => {
                ensure!(
                    wire::linked(&t.frames)
                        .get(device.as_str())
                        .is_some_and(|c| c.authorization.value.account_id
                            == self.identity.authorization.value.account_id),
                    "Unknown linked device"
                );
                let existing = self.durable.direct.issued.iter().find_map(|i| match i {
                    Issued::Removal(r) if r.record.value.revoked_device_id == device => {
                        Some(r.clone())
                    }
                    _ => None,
                });
                let request = if let Some(r) = existing {
                    r
                } else {
                    let (generation, previous_state_hash) = self.issuance_head()?;
                    let record = self.identity.sign_root(DeviceRevocation {
                        version: 1,
                        account_id: self.identity.authorization.value.account_id.clone(),
                        revoked_device_id: device.clone(),
                        issued_at: now()?,
                        previous_state_hash,
                        generation: generation.checked_add(1).context("Generation exhausted")?,
                    })?;
                    roster.removing(&record, now()?)?;
                    let request = RevocationRequest {
                        record,
                        idempotency_key: id(),
                    };
                    self.durable
                        .direct
                        .issued
                        .push(Issued::Removal(request.clone()));
                    self.save_issuance().await?;
                    request
                };
                roster.removing(&request.record, now()?)?;
                let accepted: bool = self.post("/api/v1/devices/revoke", &request, false).await?;
                ensure!(accepted, "Revocation not confirmed");
                Action::Remove {
                    revocation: Box::new(request.record),
                    commit: encode(provider.remove(&group, &device)?),
                }
            }
            _ => bail!("Expected device operation"),
        };
        t.save_provider(provider, &mut self.crypto)?;
        Ok(action)
    }
}

impl Thread {
    pub(super) fn roster(&self) -> Result<roster::Roster> {
        let contacts = self
            .original
            .as_deref()
            .context("Original roster missing")?;
        let scope = self.prior.first().map_or(&self.scope, |r| &r.value.scope);
        let mut roster = roster::Roster::pair(scope, contacts, now()?)?;
        for r in self.prior.iter().chain(&self.frames) {
            roster = advance(roster, &r.value.action)?;
        }
        Ok(roster)
    }
}
pub(super) fn advance(current: roster::Roster, action: &Action) -> Result<roster::Roster> {
    Ok(match action {
        Action::Add {
            contact, package, ..
        } => current.adding(contact, &decode(package)?, now()?)?,
        Action::Remove { revocation, .. } => current.removing(revocation, now()?)?,
        _ => current,
    })
}
