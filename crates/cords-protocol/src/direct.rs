//! Authenticated, metadata-only consent followed by a two-leaf MLS route.
//! See ADR 0024. Peers must separately validate both device certificates.
use crate::messaging::{
    Contact, EventUpload, InvalidObject, Signed, Statement, canonical, decode, hash,
};
use serde::{Deserialize, Serialize};
pub const FEATURE: &str = "dm-pair-pilot-v1";
pub const ACTIONS: &str = "dm-pair-actions-v1";
pub const LINEAGE: &str = "dm-lineage-v1";
pub const HISTORY: &str = "dm-pages-v1";
pub const PAGE: usize = 16;
/// Byte budget leaves space for a terminal record and database framing.
pub const SEGMENT_BYTES: usize = 4 * 1024 * 1024 - 8192;
pub const UNANIMOUS: &str = "dm-unanimous-v1";
pub const CUTOVER: &str = "dm-pair-cutover-v1";
pub const FILES: &str = "dm-pair-files-v1";
pub const DEVICES: &str = "dm-pair-devices-v1";
pub const HEADS: &str = "dm-pair-heads-v1";
pub const ROUTES: usize = 16;
pub const LEGACY_MESSAGES: usize = 64;
pub const MESSAGES: usize = 256;
// Even at capacity all six additional installations may need exclusion.
pub const REMOVALS: usize = 6;
pub const MAX_RECORDS: usize = MESSAGES + REMOVALS + 10;
#[must_use]
pub fn message_limit(frames: &[Record]) -> usize {
    if matches!(
        frames.first().map(|r| &r.value.action),
        Some(Action::RequestContinuity | Action::Handoff { .. })
    ) {
        MESSAGES
    } else {
        LEGACY_MESSAGES
    }
}
#[must_use]
pub fn byte_limit(action: &Action) -> usize {
    match action {
        Action::Close => SEGMENT_BYTES + 8192,
        Action::Remove { .. } => SEGMENT_BYTES,
        _ => SEGMENT_BYTES - REMOVALS * 49152,
    }
}
pub const TEXT: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub account: String,
    pub device: String,
    pub binding: String,
}
impl Endpoint {
    /// # Errors
    /// Returns an error on noncanonical identity material.
    pub fn from_contact(c: &Contact) -> Result<Self, InvalidObject> {
        Ok(Self {
            account: c.authorization.value.account_id.clone(),
            device: c.authorization.value.device_id.clone(),
            binding: hash(canonical(&c.mls_binding)?),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub id: String,
    pub server: String,
    pub first: Endpoint,
    pub second: Endpoint,
}
fn uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|id| id.get_version_num() == 7 && id.to_string() == s)
}
impl Scope {
    #[must_use]
    pub fn valid(&self) -> bool {
        uuid(&self.id)
            && self.first.account != self.second.account
            && self.first.device != self.second.device
            && [&self.first, &self.second].iter().all(|p| uuid(&p.device))
            && [
                &self.first.account,
                &self.second.account,
                &self.first.binding,
                &self.second.binding,
                &self.server,
            ]
            .iter()
            .all(|s| s.len() == 43 && decode(s).is_ok_and(|v| v.len() == 32))
    }
    #[must_use]
    pub fn peer(&self, device: &str) -> Option<&Endpoint> {
        if device == self.first.device {
            Some(&self.second)
        } else if device == self.second.device {
            Some(&self.first)
        } else {
            None
        }
    }
    #[must_use]
    pub fn group(&self) -> String {
        format!("dm/{}", self.id)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Request,
    RequestActions,
    RequestDevices,
    RequestContinuity,
    Add {
        contact: Box<Contact>,
        package: String,
        commit: String,
        welcome: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ancestry: Option<String>,
    },
    Remove {
        revocation: Box<Signed<crate::messaging::DeviceRevocation>>,
        commit: String,
    },
    Cutover(String),
    Handoff {
        epoch: u64,
        links: Vec<Contact>,
        proof: String,
    },
    Vote(String),
    Activate,
    Withdraw,
    Accept(String),
    Welcome(String),
    Message(Box<EventUpload>),
    Close,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub scope: Scope,
    pub sender: String,
    pub previous: String,
    pub action: Action,
}
impl Statement for Frame {
    const DOMAIN: &'static str = "CORDS-DIRECT-PAIR-V1";
}
pub type Record = Signed<Frame>;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    pub scope: Scope,
    pub contacts: [Contact; 2],
    pub frames: Vec<Record>,
}

/// Additional delivery endpoints. The two anchors are immutable.
#[must_use]
pub fn linked(frames: &[Record]) -> std::collections::BTreeMap<&str, &Contact> {
    let mut map = std::collections::BTreeMap::new();
    for record in frames {
        match &record.value.action {
            Action::Handoff { links, .. } => {
                map.clear();
                for c in links {
                    map.insert(c.authorization.value.device_id.as_str(), c);
                }
            }
            Action::Add { contact, .. } => {
                map.insert(
                    contact.authorization.value.device_id.as_str(),
                    contact.as_ref(),
                );
            }
            Action::Remove { revocation, .. } => {
                map.remove(revocation.value.revoked_device_id.as_str());
            }
            _ => {}
        }
    }
    map
}
#[must_use]
pub fn change(action: &Action) -> bool {
    matches!(action, Action::Add { .. } | Action::Remove { .. })
}
#[must_use]
pub fn devices(frames: &[Record]) -> bool {
    matches!(
        frames.first().map(|f| &f.value.action),
        Some(Action::RequestDevices | Action::RequestContinuity | Action::Handoff { .. })
    )
}

/// First application ordinal (zero-based), including every device vote.
#[must_use]
pub fn start(frames: &[Record]) -> usize {
    match frames.first().map(|f| &f.value.action) {
        Some(Action::Handoff { links, .. }) => 3 + links.len(),
        Some(Action::Cutover(_)) => 2,
        _ => 3,
    }
}
#[must_use]
pub fn handoff(frames: &[Record]) -> bool {
    matches!(
        frames.first().map(|r| &r.value.action),
        Some(Action::Handoff { .. })
    )
}
#[must_use]
pub fn activated(frames: &[Record]) -> bool {
    !handoff(frames)
        || frames
            .get(start(frames) - 1)
            .is_some_and(|r| matches!(r.value.action, Action::Activate))
}

fn bounded(data: &str) -> bool {
    !data.is_empty() && data.len() <= 32768 && decode(data).is_ok()
}
/// # Errors
/// Rejects invalid sender, wrong phase and exhaustion of the message budget.
pub fn predecessor(
    scope: &Scope,
    frames: &[Record],
    sender: &str,
    action: &Action,
) -> Result<String, InvalidObject> {
    if !scope.valid()
        || (scope.peer(sender).is_none() && !linked(frames).contains_key(sender))
        || frames
            .last()
            .is_some_and(|r| matches!(r.value.action, Action::Close))
    {
        return Err(InvalidObject);
    }
    let first = sender == scope.first.device;
    let moving = frames
        .first()
        .is_some_and(|r| matches!(r.value.action, Action::Cutover(_)));
    let start = start(frames);
    if let Action::Handoff {
        epoch,
        links,
        proof,
    } = action
    {
        if !frames.is_empty()
            || !first
            || !bounded(proof)
            || !(1..=641).contains(epoch)
            || links.len() > 6
            || links.len() as u64 >= *epoch
            || !links
                .windows(2)
                .all(|w| w[0].authorization.value.device_id < w[1].authorization.value.device_id)
            || links.iter().any(|c| {
                c.user_card.is_some()
                    || scope.peer(&c.authorization.value.device_id).is_some()
                    || ![&scope.first.account, &scope.second.account]
                        .contains(&&c.authorization.value.account_id)
            })
            || [&scope.first, &scope.second].iter().any(|p| {
                links
                    .iter()
                    .filter(|c| c.authorization.value.account_id == p.account)
                    .count()
                    > 3
            })
        {
            return Err(InvalidObject);
        }
        return Ok(String::new());
    }
    if !activated(frames) {
        if frames
            .iter()
            .any(|r| matches!(r.value.action, Action::Withdraw | Action::Close))
        {
            return Err(InvalidObject);
        }
        return match action {
            Action::Activate if first && frames.len() + 1 == start => Ok(hash(canonical(&frames)?)),
            Action::Withdraw if first => Ok(hash(canonical(&frames[0])?)),
            Action::Vote(proof)
                if bounded(proof) && !first && !frames.iter().any(|r| r.value.sender == sender) =>
            {
                Ok(hash(canonical(&frames[0])?))
            }
            Action::Close => Ok(hash(canonical(&frames[0])?)),
            _ => Err(InvalidObject),
        };
    }
    let anchor = if first { &scope.first } else { &scope.second };
    let base = frames
        .iter()
        .rposition(|r| change(&r.value.action))
        .map_or(start, |i| i + 1);
    if change(action) {
        if let Action::Add {
            ancestry, contact, ..
        } = action
            && (ancestry.is_some() != handoff(frames)
                || ancestry
                    .as_ref()
                    .is_some_and(|h| decode(h).map_or(true, |d| d.len() != 32))
                || frames.iter().any(|r| match &r.value.action {
                    Action::Handoff { links, .. } => links.iter().any(|c| {
                        c.authorization.value.device_id == contact.authorization.value.device_id
                    }),
                    Action::Remove { revocation, .. } => {
                        revocation.value.revoked_device_id == contact.authorization.value.device_id
                    }
                    _ => false,
                }))
        {
            return Err(InvalidObject);
        }
        if !devices(frames)
            || sender != anchor.device
            || !(start
                ..message_limit(frames)
                    + start
                    + if matches!(action, Action::Remove { .. }) {
                        REMOVALS
                    } else {
                        0
                    })
                .contains(&frames.len())
        {
            return Err(InvalidObject);
        }
        let extra = linked(frames);
        match action {
            Action::Add{contact,package,commit,welcome,..} if bounded(package)&&bounded(commit)&&bounded(welcome)
                && contact.user_card.is_none() && contact.authorization.value.account_id==anchor.account
                && scope.peer(&contact.authorization.value.device_id).is_none()
                && !frames.iter().any(|r|matches!(&r.value.action,Action::Add{contact:c,..} if c.authorization.value.device_id==contact.authorization.value.device_id))
                && extra.values().filter(|c|c.authorization.value.account_id==anchor.account).count()<3=>{},
            Action::Remove{revocation,commit} if bounded(commit) && revocation.value.account_id==anchor.account &&
                extra.get(revocation.value.revoked_device_id.as_str()).is_some_and(|c| c.authorization.value.account_id==anchor.account)=>{},
            _=>return Err(InvalidObject)
        }
        return Ok(hash(canonical(&frames)?));
    }
    let prior = match action {
        Action::Request | Action::RequestActions | Action::RequestDevices | Action::RequestContinuity if first && frames.is_empty() => return Ok(String::new()),
        Action::Cutover(data) if bounded(data) && (frames.is_empty()
            || (moving && frames.len()==1 && frames[0].value.sender!=sender)) => return Ok(String::new()),
        Action::Accept(data) if !moving && !first && frames.len()==1 && bounded(data) => frames.last(),
        Action::Welcome(data) if !moving && first && frames.len()==2 && bounded(data) => frames.last(),
        Action::Close => frames.first(),
        Action::Message(e) if (start..message_limit(frames)+start).contains(&frames.len()) && e.protocol_version==1 &&
            e.route_kind=="dm" && e.route_id==scope.id && e.sender_device_id==sender &&
            e.content_encoding=="mls.application" && e.public_message.is_none() && (e.attachment_references.is_empty() || ((devices(frames)||moving) && e.attachment_references.len()<=8 &&
              e.attachment_references.iter().enumerate().all(|(i,file)|file.server_id==scope.server && !file.object_id.is_nil() && !e.attachment_references[..i].iter().any(|old|old.object_id==file.object_id)))) &&
            uuid(&e.event_id) && uuid(&e.idempotency_key) && bounded(&e.ciphertext) &&
            !frames.iter().any(|r|matches!(&r.value.action,Action::Message(old) if old.event_id==e.event_id || old.idempotency_key==e.idempotency_key)) =>
            frames[base..].iter().rev().find(|r|r.value.sender==sender).or_else(||frames.get(base-1)),
        _=>None
    };
    Ok(hash(canonical(prior.ok_or(InvalidObject)?)?))
}
/// Authenticated transport response. Prefix and count are scheduling hints only.
/// Verify every new record against the complete local prefix.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryPage {
    pub after: usize,
    pub total: usize,
    pub prefix: String,
    pub segment: Transcript,
}

impl Transcript {
    /// # Errors
    /// Verify structure and device signatures. Callers must check current authority.
    pub fn verify(&self) -> Result<(), InvalidObject> {
        self.verify_extension(&[])
    }

    /// Verify a suffix against an authenticated, locally retained prefix.
    /// # Errors
    /// Rejects changed bytes, unpinned contacts and malformed or unsigned extensions.
    /// Never pass an untrusted transport response as the accepted prefix.
    pub fn verify_extension(&self, accepted: &[Record]) -> Result<(), InvalidObject> {
        let s = &self.scope;
        if self.frames.is_empty()
            || self.frames.len() > MAX_RECORDS
            || accepted.len() > self.frames.len()
            || accepted.first().is_some_and(|r| &r.value.scope != s)
            || (!accepted.is_empty()
                && canonical(&self.frames[..accepted.len()].to_vec())? != canonical(&accepted)?)
            || Endpoint::from_contact(&self.contacts[0])? != s.first
            || Endpoint::from_contact(&self.contacts[1])? != s.second
        {
            return Err(InvalidObject);
        }
        for (i, r) in self.frames.iter().enumerate().skip(accepted.len()) {
            let v = &r.value;
            if &v.scope != s
                || predecessor(s, &self.frames[..i], &v.sender, &v.action)? != v.previous
            {
                return Err(InvalidObject);
            }
            let c = if s.peer(&v.sender).is_some() {
                &self.contacts[usize::from(v.sender == s.second.device)]
            } else {
                *linked(&self.frames[..i])
                    .get(v.sender.as_str())
                    .ok_or(InvalidObject)?
            };
            r.verify(&c.authorization.value.device_public_key)?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_handoff_framing_and_decisions() -> Result<(), Box<dyn std::error::Error>> {
        let vectors: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../test-vectors/direct-unanimous-v1.json"
        ))?;
        let frames = vectors
            .iter()
            .map(|v| serde_json::from_value::<Record>(v["frame"].clone()))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(frames.len(), 4);
        let scope = &frames[0].value.scope;
        let valid = |i: usize, prefix: &[Record]| {
            let v = &frames[i].value;
            predecessor(scope, prefix, &v.sender, &v.action).is_ok_and(|h| h == v.previous)
        };
        for (i, f) in frames.iter().enumerate() {
            f.verify(vectors[i]["public"].as_str().ok_or(InvalidObject)?)?;
            assert_eq!(
                hex::encode(crate::messaging::signing_bytes(&f.value)?),
                vectors[i]["hex"]
            );
            assert!(valid(i, &frames[..i.min(2)]));
        }
        assert!(!valid(2, &frames[..1]));
        assert!(!valid(1, &frames[..2]));
        assert!(!valid(3, &frames[..3]));
        assert!(valid(3, &frames[..1]));
        let cancelled = [frames[0].clone(), frames[3].clone()];
        assert!(!valid(1, &cancelled) && !valid(2, &cancelled) && !activated(&cancelled));
        assert!(activated(&frames[..3]));
        let mut forged = frames[..2].to_vec();
        forged[1].signature = frames[0].signature.clone();
        assert!(!valid(2, &forged));
        Ok(())
    }
    #[test]
    fn independent_lineage_framing() -> Result<(), Box<dyn std::error::Error>> {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-lineage-v1.json"))?;
        let mut r: Record = serde_json::from_value(v["frame"].clone())?;
        let pk = v["public"].as_str().ok_or(InvalidObject)?;
        r.verify(pk)?;
        assert_eq!(
            hex::encode(crate::messaging::signing_bytes(&r.value)?),
            v["hex"]
        );
        let original: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-devices-v1.json"))?;
        let prefix: Record = serde_json::from_value(original["frame"].clone())?;
        let Action::Add { ancestry, .. } = &mut r.value.action else {
            return Err(InvalidObject.into());
        };
        assert_eq!(ancestry.take(), Some(hash(canonical(&vec![prefix])?)));
        assert!(r.verify(pk).is_err());
        Ok(())
    }

    #[test]
    fn independent_device_request_vector() -> Result<(), Box<dyn std::error::Error>> {
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-devices-v1.json"))?;
        let r: Record = serde_json::from_value(j["frame"].clone())?;
        r.verify(j["public"].as_str().ok_or(InvalidObject)?)?;
        assert_eq!(
            hex::encode(crate::messaging::signing_bytes(&r.value)?),
            j["hex"]
        );
        let vectors = j["framing_only"].as_array().ok_or(InvalidObject)?;
        assert_eq!(vectors.len(), 2);
        for vector in vectors {
            let frame: Record = serde_json::from_value(vector["frame"].clone())?;
            frame.verify(j["public"].as_str().ok_or(InvalidObject)?)?;
            assert_eq!(
                hex::encode(crate::messaging::signing_bytes(&frame.value)?),
                vector["hex"]
            );
        }
        Ok(())
    }
    #[test]
    fn independent_action_request_vector() -> Result<(), Box<dyn std::error::Error>> {
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-actions-v1.json"))?;
        let mut r: Record = serde_json::from_value(j["frame"].clone())?;
        let key = j["public"].as_str().ok_or(InvalidObject)?;
        assert_eq!(
            hex::encode(crate::messaging::signing_bytes(&r.value)?),
            j["hex"]
        );
        r.verify(key)?;
        r.value.action = Action::Request;
        assert!(r.verify(key).is_err());
        Ok(())
    }
    #[test]
    fn independent_cutover_vector() -> Result<(), Box<dyn std::error::Error>> {
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-cutover-v1.json"))?;
        let r: Record = serde_json::from_value(j["frame"].clone())?;
        r.verify(j["public"].as_str().ok_or(InvalidObject)?)?;
        assert_eq!(
            hex::encode(crate::messaging::signing_bytes(&r.value)?),
            j["hex"]
        );
        let f = &r.value;
        let prior = std::slice::from_ref(&r);
        assert!(predecessor(&f.scope, prior, &f.sender, &f.action).is_err());
        assert!(predecessor(&f.scope, prior, &f.scope.second.device, &f.action).is_ok());
        assert!(
            predecessor(
                &f.scope,
                prior,
                &f.scope.second.device,
                &Action::Accept("AA".into())
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn independent_request_vector() -> Result<(), Box<dyn std::error::Error>> {
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../../../test-vectors/direct-pair-v1.json"))?;
        let mut r: Record = serde_json::from_value(j["frame"].clone())?;
        let key = j["public"].as_str().ok_or(InvalidObject)?;
        assert_eq!(
            hex::encode(crate::messaging::signing_bytes(&r.value)?),
            j["hex"]
        );
        r.verify(key)?;
        assert_eq!(
            predecessor(&r.value.scope, &[], &r.value.sender, &r.value.action)?,
            ""
        );
        assert!(predecessor(&r.value.scope, &[], &r.value.sender, &Action::Close).is_err());
        r.value.scope.server = r.value.scope.second.account.clone();
        assert!(r.verify(key).is_err());
        Ok(())
    }
}
