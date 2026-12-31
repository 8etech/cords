//! ADR 0027. Tentative votes do not activate delivery.
use super::*;

impl Thread {
    fn control(&self, epoch: u64, links: &[Contact]) -> Result<Vec<u8>> {
        let old = &self.prior.last().context("No predecessor")?.value.scope;
        let endpoints = links
            .iter()
            .map(Endpoint::from_contact)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(canonical(&(
            "cords.dm.unanimous",
            self.generation(),
            old,
            &self.scope,
            hash(canonical(&self.prior)?),
            epoch,
            endpoints,
        ))?)
    }

    pub(super) fn verify_vote(
        &self,
        provider: &ConversationCrypto,
        opening: &Record,
        vote: &Record,
    ) -> Result<()> {
        let Action::Handoff { epoch, links, .. } = &opening.value.action else {
            bail!("Missing signed proposal")
        };
        let data = match &vote.value.action {
            Action::Handoff { proof, .. } | Action::Vote(proof) => proof,
            _ => bail!("Expected a courier approval"),
        };
        let group = self.scope.group();
        let bytes = decode(data)?;
        ensure!(
            provider.epoch(&group)? == *epoch
                && ConversationCrypto::application_epoch(&group, &bytes)? == *epoch,
            "Different MLS epoch. Synchronize on the previous server."
        );
        let Processed::Application {
            device_id,
            plaintext,
        } = provider.process(&group, &bytes)?
        else {
            bail!("Expected an encrypted approval")
        };
        ensure!(
            device_id == vote.value.sender
                && plaintext.as_slice() == self.control(*epoch, links)?.as_slice(),
            "History differs. Ask the initiator to cancel before synchronizing."
        );
        Ok(())
    }

    pub(super) fn deciding(&self) -> bool {
        wire::handoff(&self.frames) && !wire::activated(&self.frames) && !self.closed()
    }
}

impl Client {
    // Match the actual live leaves, never all directory entries for either account.
    async fn destination(&mut self, t: &Thread) -> Result<(Scope, Vec<Contact>)> {
        let members = self.members().await?;
        let lookup = |old: &Contact| -> Result<Contact> {
            let auth = &old.authorization;
            let id = &auth.value.device_id;
            ensure!(
                !self.revoked_link(id),
                "Reconcile revoked devices on the original server first"
            );
            let mut found = members
                .iter()
                .filter(|c| c.authorization.value.device_id == *id);
            let mut new = found
                .next()
                .context("Every conversation device must join the selected server first")?
                .clone();
            validate_contact(&new, now()?)?;
            ensure!(
                found.next().is_none() && canonical(&new.authorization)? == canonical(auth)?,
                "The new server has different device credentials"
            );
            new.user_card = None;
            Ok(new)
        };
        let old = t
            .original
            .as_ref()
            .context("Missing original credentials")?;
        let mut scope = t.scope.clone();
        scope.first = Endpoint::from_contact(&lookup(&old[0])?)?;
        scope.second = Endpoint::from_contact(&lookup(&old[1])?)?;
        scope.server.clone_from(&self.durable.server_id);
        let links = wire::linked(&t.frames)
            .into_values()
            .map(lookup)
            .collect::<Result<Vec<_>>>()?;
        let local = Endpoint::from_contact(&self.self_contact()?)?;
        ensure!(
            local == scope.first
                || local == scope.second
                || links
                    .iter()
                    .any(|c| Endpoint::from_contact(c).ok().as_ref() == Some(&local)),
            "This device is not on the destination roster"
        );
        Ok((scope, links))
    }

    pub(super) async fn propose(&mut self, mut t: Thread) -> Result<()> {
        ensure!(
            self.feature(wire::UNANIMOUS) && t.provider.is_some() && t.withdrawals.len() < 8,
            "Courier does not support this move or the proposal limit was reached"
        );
        let (scope, links) = Box::pin(self.destination(&t)).await?;
        let me = &self.identity.authorization.value.device_id;
        let first = scope.first.device == *me;
        let group = scope.group();
        let provider = t.provider(&self.crypto)?;
        check_roster(&t, &provider)?;
        let epoch = provider.epoch(&group)?;
        t.prior.append(&mut t.frames);
        t.scope = scope;
        let control = t.control(epoch, &links)?;
        // A competing or missing proposal must never freeze the voting device.
        if !first {
            let proposal: Transcript = self
                .get(&format!("/api/v1/direct/{}", t.scope.id))
                .await
                .context("No proposal available. Check the destination with the initiator.")?;
            ensure!(
                proposal.scope == t.scope
                    && wire::handoff(&proposal.frames)
                    && !wire::activated(&proposal.frames),
                "Select the server chosen by the conversation initiator"
            );
            proposal.verify()?;
            let open = &proposal.frames[0];
            let Action::Handoff {
                links: expected, ..
            } = &open.value.action
            else {
                bail!("No proposal")
            };
            ensure!(
                canonical(expected)? == canonical(&links)?,
                "Destination roster differs"
            );
            for vote in &proposal.frames {
                ensure!(vote.value.sender != *me, "Unexpected earlier vote");
                t.verify_vote(&provider, open, vote)?;
            }
            t.frames = proposal.frames;
        }
        let proof = encode(provider.encrypt(&group, &control)?);
        let action = if first {
            Action::Handoff {
                epoch,
                links,
                proof,
            }
        } else {
            Action::Vote(proof)
        };
        t.save_provider(provider, &mut self.crypto)?;
        Box::pin(self.stage_direct(t, action, None)).await
    }

    pub(super) async fn decide(&mut self, t: Thread, activate: bool) -> Result<()> {
        ensure!(
            t.deciding()
                && t.scope.first.device == self.identity.authorization.value.device_id
                && self.feature(wire::UNANIMOUS),
            "Only the original initiator may decide an open proposal"
        );
        let action = if activate {
            ensure!(
                t.frames.len() + 1 == wire::start(&t.frames),
                "Waiting for other devices"
            );
            let (scope, links) = Box::pin(self.destination(&t)).await?;
            let Action::Handoff {
                links: expected, ..
            } = &t.frames[0].value.action
            else {
                bail!("Missing proposal")
            };
            ensure!(
                scope == t.scope && canonical(expected)? == canonical(&links)?,
                "Device list changed. Cancel the move."
            );
            check_roster(&t, &t.provider(&self.crypto)?)?;
            Action::Activate
        } else {
            Action::Withdraw
        };
        Box::pin(self.stage_direct(t, action, None)).await
    }

    // Called only after full prefix, signatures and local decision receipt checks.
    pub(super) async fn withdrawn(&mut self, mut t: Thread) -> Result<()> {
        let opening = t.frames.first().context("Missing proposal")?;
        let end = t.frames.last().context("Missing withdrawal")?;
        ensure!(
            t.deciding()
                && matches!(end.value.action, Action::Withdraw)
                && t.pending
                    .as_ref()
                    .is_none_or(|(r, _)| matches!(r.value.action, Action::Vote(_))),
            "Conflicting decision"
        );
        t.withdrawals
            .insert(t.scope.server.clone(), (opening.clone(), end.clone()));
        let source = t
            .prior
            .last()
            .context("Missing history")?
            .value
            .scope
            .clone();
        let boundary = t
            .prior
            .iter()
            .position(|r| r.value.scope == source)
            .context("Missing segment")?;
        t.scope = source;
        t.frames = t.prior.split_off(boundary);
        t.pending = None;
        self.durable.direct.threads.insert(t.scope.id.clone(), t);
        self.save_issuance().await
    }
}
