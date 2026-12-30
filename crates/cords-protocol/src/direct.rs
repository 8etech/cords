//! Authenticated, metadata-only consent followed by a two-leaf MLS route.
//! See ADR 0024. Peers must separately validate both device certificates.
use crate::messaging::{
    Contact, EventUpload, InvalidObject, Signed, Statement, canonical, decode, hash,
};
use serde::{Deserialize, Serialize};
pub const FEATURE: &str = "dm-pair-pilot-v1";
pub const ACTIONS: &str = "dm-pair-actions-v1";
pub const CUTOVER: &str = "dm-pair-cutover-v1";
pub const HEADS: &str = "dm-pair-heads-v1";
pub const ROUTES: usize = 16;
pub const MESSAGES: usize = 64;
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
    Cutover(String),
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
        || scope.peer(sender).is_none()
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
    let start = if moving { 2 } else { 3 };
    let prior = match action {
        Action::Request | Action::RequestActions if first && frames.is_empty() => return Ok(String::new()),
        Action::Cutover(data) if bounded(data) && (frames.is_empty()
            || (moving && frames.len()==1 && frames[0].value.sender!=sender)) => return Ok(String::new()),
        Action::Accept(data) if !moving && !first && frames.len()==1 && bounded(data) => frames.last(),
        Action::Welcome(data) if !moving && first && frames.len()==2 && bounded(data) => frames.last(),
        Action::Close => frames.first(),
        Action::Message(e) if (start..MESSAGES+start).contains(&frames.len()) && e.protocol_version==1 &&
            e.route_kind=="dm" && e.route_id==scope.id && e.sender_device_id==sender &&
            e.content_encoding=="mls.application" && e.public_message.is_none() && e.attachment_references.is_empty() &&
            uuid(&e.event_id) && uuid(&e.idempotency_key) && bounded(&e.ciphertext) &&
            !frames.iter().any(|r|matches!(&r.value.action,Action::Message(old) if old.event_id==e.event_id || old.idempotency_key==e.idempotency_key)) =>
            frames[start..].iter().rev().find(|r|r.value.sender==sender).or_else(||frames.get(start-1)),
        _=>None
    };
    Ok(hash(canonical(prior.ok_or(InvalidObject)?)?))
}
impl Transcript {
    /// # Errors
    /// Verify structure and device signatures. Callers must check current authority.
    pub fn verify(&self) -> Result<(), InvalidObject> {
        let s = &self.scope;
        if self.frames.is_empty()
            || self.frames.len() > MESSAGES + 4
            || Endpoint::from_contact(&self.contacts[0])? != s.first
            || Endpoint::from_contact(&self.contacts[1])? != s.second
        {
            return Err(InvalidObject);
        }
        for (i, r) in self.frames.iter().enumerate() {
            let v = &r.value;
            if &v.scope != s
                || predecessor(s, &self.frames[..i], &v.sender, &v.action)? != v.previous
            {
                return Err(InvalidObject);
            }
            let c = &self.contacts[usize::from(v.sender == s.second.device)];
            r.verify(&c.authorization.value.device_public_key)?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
