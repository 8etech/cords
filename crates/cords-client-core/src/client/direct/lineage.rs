//! ADR 0028. Private, out-of-band enrollment evidence. Never a network request.
use super::*;

const LIMIT: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    scope: Scope,
    past: Vec<Transcript>,
}

impl Evidence {
    pub(super) fn digest(&self) -> Result<String> {
        let frames: Vec<_> = self.past.iter().flat_map(|s| &s.frames).collect();
        Ok(hash(canonical(&frames)?))
    }

    // This only restores public records. It grants no access without the matching
    // signed Add, one-use package, Welcome and exact post-commit MLS roster.
    pub(super) fn restore(&self, t: &mut Thread) -> Result<()> {
        ensure!(
            self.scope == t.scope && self.scope.valid() && (1..=8).contains(&self.past.len()),
            "Wrong or incomplete enrollment evidence"
        );
        for segment in &self.past {
            let scope = &segment.scope;
            ensure!(
                scope.id == t.scope.id
                    && scope.server != t.scope.server
                    && !t.anchors.contains_key(&scope.server)
                    && scope.first.account == t.scope.first.account
                    && scope.first.device == t.scope.first.device
                    && scope.second.account == t.scope.second.account
                    && scope.second.device == t.scope.second.device,
                "Conflicting courier history"
            );
            segment.verify()?;
            ensure!(
                wire::devices(&segment.frames)
                    && wire::activated(&segment.frames)
                    && segment.frames.len() >= wire::start(&segment.frames)
                    && !segment
                        .frames
                        .iter()
                        .any(|r| matches!(r.value.action, Action::Close | Action::Withdraw)),
                "Incomplete courier segment"
            );
            if let Some(original) = &t.original {
                for (old, c) in original.iter().zip(&segment.contacts) {
                    validate_contact(c, now()?)?;
                    ensure!(
                        canonical(&old.authorization)? == canonical(&c.authorization)?,
                        "Changed anchor"
                    );
                }
                t.verify_successor(&segment.frames)?;
            } else {
                ensure!(
                    matches!(
                        segment.frames[0].value.action,
                        Action::RequestDevices | Action::RequestContinuity
                    ) && segment
                        .contacts
                        .iter()
                        .all(|c| c.authorization.value.generation == 1
                            && c.authorization.value.previous_record_hash.is_none()),
                    "Missing original authorizations"
                );
                t.original = Some(Box::new(segment.contacts.clone()));
            }
            let ancestry = t.ancestry()?;
            for r in &segment.frames {
                if let Action::Add {
                    ancestry: signed, ..
                } = &r.value.action
                {
                    ensure!(*signed == ancestry, "Mismatched enrollment prefix");
                }
            }
            t.anchors
                .insert(scope.server.clone(), segment.contacts.clone());
            t.prior.extend_from_slice(&segment.frames);
        }
        t.roster()?;
        Ok(())
    }
}

impl Thread {
    pub(super) fn ancestry(&self) -> Result<Option<String>> {
        if self.prior.is_empty() {
            Ok(None)
        } else {
            Ok(Some(hash(canonical(&self.prior)?)))
        }
    }

    pub(super) fn verify_successor(&self, frames: &[Record]) -> Result<()> {
        let Some(Action::Handoff { epoch, links, .. }) = frames.first().map(|r| &r.value.action)
        else {
            bail!("Missing signed courier opening")
        };
        let expected = wire::linked(&self.prior);
        ensure!(
            wire::activated(frames)
                && *epoch
                    == 1 + self
                        .prior
                        .iter()
                        .filter(|r| wire::change(&r.value.action))
                        .count() as u64
                && links.len() == expected.len(),
            "Unexpected activation roster or epoch"
        );
        for c in links {
            validate_contact(c, now()?)?;
            let prev = expected
                .get(c.authorization.value.device_id.as_str())
                .context("Unexpected handoff device")?;
            ensure!(
                canonical(&prev.authorization)? == canonical(&c.authorization)?,
                "Changed handoff authorization"
            );
        }
        Ok(())
    }
}

impl Client {
    /// Export only retained signed public records for private delivery to one's own installation.
    /// # Errors
    /// Requires a stable, moved conversation and all original courier contacts.
    pub fn direct_evidence(&self, key: &str) -> Result<String> {
        let t = self
            .durable
            .direct
            .threads
            .get(key)
            .context("Unknown conversation")?;
        ensure!(
            self.identity.holds_root()
                && self.feature(wire::LINEAGE)
                && t.ready()
                && t.pending.is_none()
                && !t.prior.is_empty()
                && t.scope.server == self.durable.server_id
                && !self.durable.burned
                && !self.durable.revoked,
            "Select the active courier after a completed move"
        );
        let mut past = Vec::new();
        for frames in t.prior.chunk_by(|a, b| a.value.scope == b.value.scope) {
            let scope = frames[0].value.scope.clone();
            let contacts = t
                .anchors
                .get(&scope.server)
                .context("Historical contacts missing. Cannot export proof.")?
                .clone();
            past.push(Transcript {
                scope,
                contacts,
                frames: frames.to_vec(),
            });
        }
        let evidence = Evidence {
            scope: t.scope.clone(),
            past,
        };
        let json = serde_json::to_string(&evidence)?;
        ensure!(json.len() <= LIMIT, "Enrollment evidence exceeds 512 KiB");
        Ok(json)
    }

    /// Check public history before preparing a new device's one-use package.
    /// # Errors
    /// Rejects malformed history, wrong courier, unlinked accounts and incomplete chains.
    pub async fn offer_with_evidence(&mut self, json: &str) -> Result<devices::Offer> {
        ensure!(
            json.len() <= LIMIT && self.feature(wire::LINEAGE) && !self.identity.holds_root(),
            "Enrollment unavailable"
        );
        let evidence: Evidence =
            serde_json::from_str(json).context("Invalid enrollment evidence")?;
        let scope = &evidence.scope;
        ensure!(
            scope.server == self.durable.server_id,
            "Select the current courier"
        );
        let peer = correspondent(scope, &self.identity.authorization.value.account_id)?;
        ensure!(
            !self.durable.direct.blocked.contains(&peer.account),
            "Contact blocked"
        );
        let mut t = Thread::new(scope.clone());
        evidence.restore(&mut t)?;
        let id = scope.id.clone();
        self.prepare_offer(&id, Some(evidence)).await
    }
}
