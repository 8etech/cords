//! Transient local searches run only when higher priority work is idle.
use super::*;

pub(super) fn reset(view: &mut ffi::Snapshot) {
    view.search_hits.clear();
    view.search_token.clear();
    view.search_running = false;
    view.search_more = false;
}

impl Worker {
    pub(super) fn search_current(&self) -> bool {
        self.client
            .as_ref()
            .zip(self.search.as_ref())
            .is_some_and(|(client, search)| search.current(client, &self.view.route))
    }
    pub(super) fn clear_search(&mut self) {
        self.search = None;
        reset(&mut self.view);
    }
    pub(super) fn check_search(&mut self) {
        if self.search.is_some() && !self.search_current() {
            self.clear_search();
        }
    }
    pub(super) async fn discovery(&mut self, command: Command) -> Result<()> {
        self.check_search();
        match command {
            Command::FindPosts(token, query, author, all, pinned, files) => {
                self.clear_search();
                ensure!(
                    !token.is_empty() && token.len() <= 64,
                    "Invalid search request"
                );
                let client = self.client.as_ref().context("Account locked")?;
                self.search = Some(client.search_local(
                    &self.view.route,
                    all,
                    &query,
                    &author,
                    pinned,
                    files,
                )?);
                self.view.search_token = token;
                self.view.search_running = true;
            }
            Command::SearchPage(token, false) => {
                if self.view.search_token == token {
                    self.clear_search();
                }
            }
            Command::SearchPage(token, true) => {
                ensure!(
                    self.view.search_token == token && self.view.search_more,
                    "Search changed"
                );
                self.search.as_mut().context("Search closed")?.resume();
                self.view.search_hits.clear();
                self.view.search_more = false;
                self.view.search_running = true;
            }
            Command::OpenHit(token, index) => {
                ensure!(token == self.view.search_token, "Search changed");
                let client = self.client.as_ref().context("Account locked")?;
                let hit = self
                    .search
                    .as_ref()
                    .context("Search expired")?
                    .hits(client, &self.view.route)
                    .get(index as usize)
                    .context("Result unavailable")?;
                let route = hit.route.clone();
                let target = hit.id.clone();
                let end = client.page_after(&route, &target, 75).await?;
                let window = client.history_window(&route, Some(&end), 100).await?;
                ensure!(
                    window.messages.iter().any(|m| m.message_id == target),
                    "Result unavailable"
                );
                self.clear_search();
                self.history_scope = (
                    self.view.account.clone(),
                    self.view.server.clone(),
                    route.clone(),
                );
                self.view.route = route;
                self.jump_focus = Some(target);
                self.history_end = Some(end);
                self.history_limit = 100;
            }
            _ => anyhow::bail!("Invalid search command"),
        }
        Ok(())
    }
    pub(super) async fn scan_history(&mut self) {
        match self.scan_slice().await {
            Ok(false) => return,
            Ok(true) => {}
            Err(_) => {
                self.clear_search();
                self.view.error =
                    "Search stopped. Access changed or local history could not be verified.".into();
            }
        }
        self.publish();
    }
    async fn scan_slice(&mut self) -> Result<bool> {
        let client = self.client.as_ref().context("Account locked")?;
        let search = self.search.as_mut().context("Search expired")?;
        search.step(client, &self.view.route).await?;
        if search.scanning() {
            return Ok(false);
        }
        let mut hits = Vec::new();
        for hit in search.hits(client, &self.view.route) {
            let author = client
                .cached_account_profile_state(&hit.account)?
                .agreed
                .map(|profile| profile.display_name)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| hit.account.clone());
            hits.push(ffi::SearchHit {
                id: hit.id.clone(),
                route: hit.route.clone(),
                account: hit.account.clone(),
                channel: hit.channel.clone(),
                author,
                excerpt: hit.excerpt.clone(),
                timestamp: hit.timestamp,
                pinned: hit.pinned,
            });
        }
        self.view.search_hits = hits;
        self.view.search_running = false;
        self.view.search_more = search.more();
        Ok(true)
    }
}
