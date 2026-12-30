//! One outstanding visible preview. No UI command completion, outbox change or URL supplied as media.
use crate::{Desktop, ffi, preview, runtime::Scope};
use cords_client_core::client::{Client, PreparedAttachmentDownload};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
};
use tokio::sync::Notify;

#[derive(Clone)]
pub(super) struct Request {
    pub(super) ticket: u64,
    scope: Scope,
    message: String,
    object: String,
    link: String,
    expanded: bool,
    percent: Arc<AtomicU8>,
}
#[derive(Default)]
struct Slot {
    request: Option<Request>,
    result: Option<ffi::FilePreview>,
}
#[derive(Default)]
pub(super) struct Exchange {
    slot: Mutex<Slot>,
    pub(super) changed: Notify,
}
impl Exchange {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub(super) fn pending(&self) -> Option<Request> {
        self.slot().request.clone()
    }
    pub(super) fn current(&self, ticket: u64) -> bool {
        self.slot()
            .request
            .as_ref()
            .is_some_and(|r| r.ticket == ticket)
    }
    pub(super) fn clear(&self) {
        *self.slot() = Slot::default();
        self.changed.notify_one();
    }
    pub(super) fn revalidate(&self, view: &ffi::Snapshot) {
        let mut slot = self.slot();
        if slot.request.as_ref().is_some_and(|r| !r.valid(view)) {
            *slot = Slot::default();
            self.changed.notify_one();
        }
    }
    pub(super) fn finish(
        &self,
        view: &ffi::Snapshot,
        request: &Request,
        mut item: ffi::FilePreview,
    ) {
        let mut slot = self.slot();
        if slot
            .request
            .as_ref()
            .is_some_and(|r| r.ticket == request.ticket)
        {
            if !request.valid(view) {
                *slot = Slot::default();
                return;
            }
            item.ticket = request.ticket;
            slot.result = Some(item);
        }
    }
}

impl Desktop {
    pub fn request_inline(
        &self,
        ticket: u64,
        route: String,
        message: String,
        object: String,
        link: String,
        expanded: bool,
    ) -> bool {
        if ticket == 0 || self.lock.pending() || object.is_empty() == link.is_empty() {
            return false;
        }
        let Ok(scope) = self.scope.lock() else {
            return false;
        };
        if scope.account.is_empty()
            || route.is_empty()
            || (scope.route != route && (scope.direct_focus != route || !link.is_empty()))
        {
            return false;
        }
        let inline = &self.transfers.inline;
        let mut slot = inline.slot();
        if slot.request.is_some() {
            return false;
        }
        slot.request = Some(Request {
            ticket,
            scope: Scope {
                route,
                ..scope.clone()
            },
            message,
            object,
            link,
            expanded,
            percent: Arc::default(),
        });
        inline.changed.notify_one();
        true
    }
    pub fn cancel_inline(&self) {
        self.transfers.inline.clear();
    }
    pub fn inline_percent(&self) -> u8 {
        self.transfers
            .inline
            .slot()
            .request
            .as_ref()
            .map_or(0, |req| req.percent.load(Ordering::Relaxed))
    }
    pub fn inline_active(&self) -> bool {
        self.transfers.inline.slot().request.is_some()
    }
    pub fn take_inline(&self) -> Vec<ffi::FilePreview> {
        let Ok(scope) = self.scope.lock() else {
            return Vec::new();
        };
        let mut slot = self.transfers.inline.slot();
        let Some(result) = slot.result.take() else {
            return Vec::new();
        };
        let Some(req) = slot.request.take() else {
            return Vec::new();
        };
        if self.lock.pending() || !req.still_focused(&scope) {
            return Vec::new();
        }
        vec![result]
    }
}

pub(super) enum Prepared {
    Attachment(Box<PreparedAttachmentDownload>),
    Website(String),
}
// A displayed object must disappear on a policy update even when its
// message body and route ID are unchanged. Legacy servers still enforce
// retrieval on every chunk when a local permission snapshot is absent.
pub(super) fn previews_allowed(view: &ffi::Snapshot) -> bool {
    view.unlocked
        && !view.burned
        && !view.revoked
        && view.channels.iter().any(|channel| {
            channel.id == view.route
                && (channel.mode == "public" || channel.joined)
                && (!channel.permissions_known
                    || (channel.can_view_channel && channel.can_read_messages))
        })
}

impl Request {
    // A DM opens over the selected channel. Never treat a channel switch
    // as permission to publish a completed DM preview into another inbox.
    fn still_focused(&self, active: &Scope) -> bool {
        let scope = &self.scope;
        active.account == scope.account
            && active.server == scope.server
            && if scope.route == scope.direct_focus {
                !scope.route.is_empty()
                    && self.link.is_empty()
                    && !self.object.is_empty()
                    && active.direct_focus == scope.route
            } else {
                active.route == scope.route
            }
    }

    fn direct_file(&self, view: &ffi::Snapshot) -> bool {
        view.unlocked
            && !view.burned
            && !view.revoked
            && view.supports_direct
            && !view.direct_incomplete
            && view.account == self.scope.account
            && view.server == self.scope.server
            && !self.object.is_empty()
            && self.link.is_empty()
            && view.direct_focus == self.scope.route
            && view.direct_threads.iter().any(|t| {
                t.id == self.scope.route
                    && t.phase == "Ready"
                    && t.files
                    && t.posts.iter().any(|p| {
                        p.id == self.message
                            && p.files.iter().any(|f| {
                                f.server == view.server
                                    && f.id == self.object
                                    && f.size <= preview::limit(self.expanded) as u64
                            })
                    })
            })
    }
    fn valid(&self, view: &ffi::Snapshot) -> bool {
        self.direct_file(view) || self.row(view).is_some()
    }

    fn row<'a>(&self, view: &'a ffi::Snapshot) -> Option<&'a ffi::MessageRow> {
        if !previews_allowed(view)
            || view.account != self.scope.account
            || view.server != self.scope.server
            || view.route != self.scope.route
        {
            return None;
        }
        view.messages.iter().find(|m| {
            m.actionable
                && !m.deleted
                && m.id == self.message
                && if self.object.is_empty() {
                    view.preferences.link_previews && !self.link.is_empty() && self.link == m.link
                } else {
                    m.attachments.iter().any(|f| {
                        f.id == self.object && f.size <= preview::limit(self.expanded) as u64
                    })
                }
        })
    }
    pub(super) async fn prepare(
        &self,
        view: &ffi::Snapshot,
        client: Option<&mut Client>,
    ) -> Option<Prepared> {
        let client = client?;
        if !self.direct_file(view) {
            let m = self.row(view)?;
            client.cached_channel_name(&self.scope.server, &self.scope.route)?;
            if self.object.is_empty() {
                return Some(Prepared::Website(m.body.clone()));
            }
        }
        client
            .prepare_attachment_download(
                &self.scope.route,
                &self.message,
                self.object.parse().ok()?,
            )
            .await
            .ok()
            .map(|d| Prepared::Attachment(Box::new(d)))
    }
    pub(super) async fn complete(self, prepared: Option<Prepared>) -> (Self, ffi::FilePreview) {
        let result = match prepared {
            Some(Prepared::Website(body)) => Some(
                match cords_client_core::links::fetch(&body, &self.link).await {
                    Ok(text) => ffi::FilePreview {
                        text,
                        ..Default::default()
                    },
                    Err(reason) => ffi::FilePreview {
                        website_failure: reason.into(),
                        ..Default::default()
                    },
                },
            ),
            Some(Prepared::Attachment(download)) => tokio::time::timeout(
                std::time::Duration::from_secs(if self.expanded { 300 } else { 30 }),
                preview::inline(*download, self.expanded, &self.percent),
            )
            .await
            .ok()
            .and_then(Result::ok),
            None => None,
        };
        (self, result.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_result_requires_the_same_focused_thread_and_vault() {
        let mut current = Scope {
            account: "account".into(),
            server: "pinned".into(),
            route: "lobby".into(),
            direct_focus: "pair".into(),
        };
        let mut request = Request {
            ticket: 1,
            scope: Scope {
                route: "pair".into(),
                ..current.clone()
            },
            message: "message".into(),
            object: "object".into(),
            link: String::new(),
            expanded: false,
            percent: Arc::default(),
        };
        assert!(request.still_focused(&current));
        current.direct_focus.clear();
        assert!(!request.still_focused(&current));
        current.direct_focus = "another".into();
        assert!(!request.still_focused(&current));
        current.direct_focus = "pair".into();
        current.account = "other".into();
        assert!(!request.still_focused(&current));
        current.account = "account".into();
        current.server = "other".into();
        assert!(!request.still_focused(&current));
        current.server = "pinned".into();
        request.link = "https://example.org".into();
        assert!(!request.still_focused(&current));
    }
    #[test]
    fn external_preview_is_opt_in_and_rechecked_at_publication() {
        let mut view = crate::runtime::empty_snapshot();
        view.unlocked = true;
        view.account = "owner".into();
        view.server = "fixture".into();
        view.route = "public".into();
        view.channels.push(ffi::ChannelRow {
            id: view.route.clone(),
            mode: "encrypted".into(),
            joined: true,
            permissions_known: true,
            can_view_channel: true,
            can_read_messages: true,
            ..Default::default()
        });
        let req = Request {
            scope: Scope {
                account: view.account.clone(),
                server: view.server.clone(),
                route: view.route.clone(),
                direct_focus: String::new(),
            },
            message: "id".into(),
            ticket: 2,
            expanded: false,
            percent: Arc::default(),
            link: "https://example.org".into(),
            object: String::new(),
        };
        view.messages.push(ffi::MessageRow {
            id: req.message.clone(),
            link: req.link.clone(),
            actionable: true,
            ..Default::default()
        });
        assert!(req.row(&view).is_none());
        view.preferences.link_previews = true;
        assert!(req.row(&view).is_some());
        let e = Exchange::default();
        e.slot().request = Some(req.clone());
        view.channels[0].can_read_messages = false;
        e.revalidate(&view);
        assert!(!e.current(2));
        view.channels[0].can_read_messages = true;
        view.channels[0].joined = false;
        assert!(req.row(&view).is_none());
        view.channels[0].joined = true;
        view.revoked = true;
        assert!(req.row(&view).is_none());
        view.revoked = false;
        e.slot().request = Some(req.clone());
        view.preferences.link_previews = false;
        e.revalidate(&view);
        e.finish(&view, &req, ffi::FilePreview::default());
        assert!(!e.current(2) && e.slot().result.is_none());
        view.preferences.link_previews = true;
        view.messages[0].deleted = true;
        assert!(req.row(&view).is_none());
        view.messages[0].deleted = false;
        view.account = "other".into();
        assert!(req.row(&view).is_none());
        view.account = "owner".into();
        view.unlocked = false;
        assert!(req.row(&view).is_none());
    }
}
