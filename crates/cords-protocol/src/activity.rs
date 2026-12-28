//! Bounded CBOR request/response on a dedicated authenticated socket.
//! No free text or client-supplied sender identity.
use minicbor::{Decoder, Encoder};
pub const FEATURE: &str = "public-activity-v1";
pub const PROTOCOL: &str = "cords.activity.v1.cbor";
pub const LIMIT: usize = 64;
pub const MAX_FRAME: usize = 32768;
pub const TYPING_MS: u32 = 6000;
pub const ONLINE_MS: u32 = 60000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pulse {
    pub serial: u64,
    pub available: bool,
    pub route: String,
    /// Zero with a route keeps the existing deadline. Empty route stops.
    pub remaining_ms: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub account: String,
    pub online_ms: u32,
    pub route: String,
    pub typing_ms: u32,
}
fn key(s: &str) -> bool {
    s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
impl Pulse {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Encoder::new(Vec::new());
        let _ = e
            .array(4)
            .and_then(|e| e.u64(self.serial))
            .and_then(|e| e.bool(self.available))
            .and_then(|e| e.str(&self.route))
            .and_then(|e| e.u32(self.remaining_ms));
        e.into_writer()
    }
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut d = Decoder::new(bytes);
        if bytes.len() > 256 || d.array().ok()?? != 4 {
            return None;
        }
        let pulse = Self {
            serial: d.u64().ok()?,
            available: d.bool().ok()?,
            route: d.str().ok()?.into(),
            remaining_ms: d.u32().ok()?,
        };
        (pulse.serial > 0
            && d.position() == bytes.len()
            && key(&pulse.route)
            && pulse.remaining_ms <= TYPING_MS
            && (!pulse.route.is_empty() || pulse.remaining_ms == 0))
            .then_some(pulse)
    }
}

/// None is a keepalive and cannot renew any client-side lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub serial: u64,
    pub entries: Option<Vec<Entry>>,
}
impl Reply {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Encoder::new(Vec::new());
        let _ = e.array(2).and_then(|e| e.u64(self.serial));
        if let Some(entries) = &self.entries {
            let _ = e.array(entries.len() as u64);
            for row in entries {
                let _ = e
                    .array(4)
                    .and_then(|e| e.str(&row.account))
                    .and_then(|e| e.u32(row.online_ms))
                    .and_then(|e| e.str(&row.route))
                    .and_then(|e| e.u32(row.typing_ms));
            }
        } else {
            let _ = e.null();
        }
        e.into_writer()
    }
    #[must_use]
    pub fn decode(bytes: &[u8], serial: u64) -> Option<Self> {
        let mut d = Decoder::new(bytes);
        if bytes.len() > MAX_FRAME || d.array().ok()?? != 2 || d.u64().ok()? != serial {
            return None;
        }
        let entries = if d.datatype().ok()? == minicbor::data::Type::Null {
            d.null().ok()?;
            None
        } else {
            let count = d.array().ok()??;
            if count > LIMIT as u64 {
                return None;
            }
            let mut rows = Vec::new();
            for _ in 0..count {
                if d.array().ok()?? != 4 {
                    return None;
                }
                let row = Entry {
                    account: d.str().ok()?.into(),
                    online_ms: d.u32().ok()?,
                    route: d.str().ok()?.into(),
                    typing_ms: d.u32().ok()?,
                };
                if row.account.is_empty()
                    || !key(&row.account)
                    || !key(&row.route)
                    || row.online_ms > ONLINE_MS
                    || row.typing_ms > TYPING_MS
                    || row.route.is_empty() != (row.typing_ms == 0)
                {
                    return None;
                }
                rows.push(row);
            }
            Some(rows)
        };
        (d.position() == bytes.len()).then_some(Self { serial, entries })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_rejects_malformed_or_stale_frames() {
        let mut p = Pulse {
            serial: 1,
            available: true,
            route: "lobby".into(),
            remaining_ms: TYPING_MS,
        };
        let mut bytes = p.encode();
        assert_eq!(Pulse::decode(&bytes), Some(p.clone()));
        bytes.push(0);
        assert!(Pulse::decode(&bytes).is_none());
        p.remaining_ms += 1;
        assert!(Pulse::decode(&p.encode()).is_none());
        let mut reply = Reply {
            serial: 2,
            entries: Some(vec![Entry {
                account: "a".into(),
                online_ms: 400,
                ..Default::default()
            }]),
        };
        assert_eq!(Reply::decode(&reply.encode(), 2), Some(reply.clone()));
        assert!(Reply::decode(&reply.encode(), 1).is_none());
        reply.entries = Some(vec![Entry::default(); LIMIT + 1]);
        assert!(Reply::decode(&reply.encode(), 2).is_none());
    }
}
