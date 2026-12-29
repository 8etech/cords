//! Shared layout plus vault-private preferences for one pinned server.
use super::*;
use cords_protocol::organization::{Edit, FEATURE, Layout};
use std::collections::BTreeSet;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Navigation {
    pub layout: Layout,
    pub collapsed: BTreeSet<String>,
    pub presence: bool,
    pub typing: BTreeSet<String>,
}

impl Client {
    pub(super) fn feature(&self, feature: &str) -> bool {
        self.durable
            .server_features
            .get(&self.durable.server_id)
            .is_some_and(|v| v.iter().any(|f| f == feature))
    }
    pub(super) fn navigation_mut(&mut self) -> &mut Navigation {
        self.durable
            .navigation
            .entry(self.durable.server_id.clone())
            .or_default()
    }
    pub(super) fn navigation(&self) -> Option<&Navigation> {
        self.durable.navigation.get(&self.durable.server_id)
    }
    /// Currently visible layout on the selected server, if negotiated.
    #[must_use]
    pub fn layout(&self) -> Option<&Layout> {
        self.navigation()
            .filter(|_| self.feature(FEATURE))
            .map(|n| &n.layout)
    }
    pub(super) fn hide_layout(&mut self) {
        let nav = self.navigation_mut();
        nav.layout = Layout {
            revision: nav.layout.revision,
            ..Layout::default()
        };
    }
    fn accept_layout(&mut self, layout: Layout) -> Result<()> {
        ensure!(layout.valid(), "Invalid channel organization");
        let nav = self.navigation_mut();
        ensure!(
            layout.revision >= nav.layout.revision,
            "Channel organization is out of date"
        );
        // A reader cannot distinguish a removed category from a temporarily
        // empty one. Keep its private preference across filtered listings.
        if layout.manage || nav.collapsed.len() >= 1_000 {
            nav.collapsed
                .retain(|id| layout.groups.iter().any(|g| &g.id == id));
        }
        nav.layout = layout;
        Ok(())
    }
    pub(super) async fn refresh_layout(&mut self) -> Result<()> {
        if self.feature(FEATURE) {
            let layout = self.get("/api/v1/layout").await?;
            self.accept_layout(layout)?;
        }
        Ok(())
    }
    /// # Errors
    /// Refuses stale permissions or stale layout revisions. Never replays edits.
    pub async fn organize(&mut self, edit: Edit) -> Result<()> {
        self.ensure_session().await?;
        ensure!(
            self.layout()
                .is_some_and(|l| l.manage && l.revision == edit.revision),
            "Review the current category order before editing"
        );
        match self.post("/api/v1/layout", &edit, true).await {
            Ok(layout) => self.accept_layout(layout)?,
            Err(error) => {
                self.refresh_layout().await?;
                self.persist(&[], &[]).await?;
                return Err(error.context(
                    "Organization changed or unavailable. Review the list and try again",
                ));
            }
        }
        self.persist(&[], &[]).await
    }
    #[must_use]
    pub fn collapsed(&self, id: &str) -> bool {
        self.navigation().is_some_and(|n| {
            n.collapsed.contains(id) && n.layout.groups.iter().any(|g| g.id == id)
        })
    }
    /// # Errors
    /// Requires an existing group and writable vault.
    pub async fn collapse(&mut self, id: String, collapsed: bool) -> Result<()> {
        ensure!(
            self.layout()
                .is_some_and(|l| l.groups.iter().any(|g| g.id == id)),
            "Category unavailable"
        );
        let set = &mut self.navigation_mut().collapsed;
        if collapsed {
            set.insert(id);
        } else {
            set.remove(&id);
        }
        self.persist(&[], &[]).await
    }
}
