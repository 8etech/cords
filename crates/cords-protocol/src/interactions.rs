//! Authenticated inner events. Never interpret ordinary text as commands.
use crate::messaging::{MAX_TEXT, Message, decode, encode};
use serde::{Deserialize, Serialize};

/// Sent on all history page requests, independent of the message contents.
pub const READER_HEADER: &str = "x-cords-history-reader";
/// Signed discovery marker retained even when new writes are disabled.
pub const REQUIRED_READER: &str = "requires-message-actions-v1";
pub const FEATURE: &str = "message-actions-v1";
pub const KIND: &str = "message.action.v1";
pub const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🎉", "👀", "✅"];

/// Tagged payload inside a signed public message or an MLS application message.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Action {
    #[serde(rename = "message.create")]
    Post {
        text: String,
        reply: Option<String>,
        mention: Option<String>,
    },
    #[serde(rename = "message.edit")]
    Edit { target: String, text: String },
    #[serde(rename = "message.delete")]
    Delete { target: String },
    #[serde(rename = "reaction.set")]
    Reaction {
        target: String,
        emoji: String,
        active: bool,
    },
    #[serde(rename = "pin.set")]
    Pin { target: String, active: bool },
}

impl Action {
    #[must_use]
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::Post { reply, .. } => reply.as_deref(),
            Self::Edit { target, .. }
            | Self::Delete { target }
            | Self::Reaction { target, .. }
            | Self::Pin { target, .. } => Some(target),
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        if self
            .target()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return false;
        }
        let valid_text = |text: &str| !text.trim().is_empty() && text.len() <= MAX_TEXT;
        match self {
            Self::Post {
                text,
                reply,
                mention,
            } => {
                valid_text(text)
                    && (reply.is_some() || mention.is_some())
                    && mention.as_ref().is_none_or(|id| {
                        id.len() == 43
                            && decode(id)
                                .is_ok_and(|bytes| bytes.len() == 32 && encode(bytes) == *id)
                    })
            }
            Self::Edit { text, .. } => valid_text(text),
            Self::Reaction { emoji, .. } => REACTIONS.contains(&emoji.as_str()),
            Self::Pin { .. } | Self::Delete { .. } => true,
        }
    }
}

impl Message {
    /// Parse only the explicitly authenticated event kind.
    #[must_use]
    pub fn action(&self) -> Option<Action> {
        if self.event_kind != KIND || !self.attachments.is_empty() || self.body.len() > MAX_TEXT {
            return None;
        }
        let action: Action = serde_json::from_str(&self.body).ok()?;
        (action.valid() && action.target() != Some(self.message_id.as_str())).then_some(action)
    }

    #[must_use]
    pub fn valid_content(&self) -> bool {
        self.schema_version == 1
            && self.body.len() <= MAX_TEXT
            && (self.event_kind == "message.create" || self.action().is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actions_are_typed_and_bounded() {
        let target = "00000000-0000-0000-0000-000000000001".to_owned();
        let mut m = Message {
            schema_version: 1,
            message_id: "other".into(),
            sender_account_id: String::new(),
            sender_device_id: String::new(),
            client_timestamp: 1,
            event_kind: "message.create".into(),
            body: serde_json::to_string(&Action::Delete {
                target: target.clone(),
            })
            .unwrap(),
            attachments: vec![],
        };
        assert!(m.action().is_none());
        m.event_kind = KIND.into();
        assert!(m.valid_content());
        m.message_id.clone_from(&target);
        assert!(!m.valid_content());
        assert!(
            !Action::Reaction {
                target,
                emoji: "script".into(),
                active: true
            }
            .valid()
        );
        assert!(
            !Action::Post {
                text: "x".into(),
                reply: None,
                mention: Some("user".into())
            }
            .valid()
        );
        m.body = "x".repeat(MAX_TEXT + 1);
        assert!(!m.valid_content());
    }
}
