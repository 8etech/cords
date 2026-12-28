//! Display metadata only. Never write channel_access_policy.category_id.
use super::*;
use cords_protocol::organization::{Change, Edit, Layout, MAX_ROUTES};
use std::collections::BTreeSet;

pub(super) async fn read(
    State(service): State<Service>,
    headers: HeaderMap,
) -> Result<Json<Layout>> {
    request(service, headers, None).await
}
pub(super) async fn write(
    State(service): State<Service>,
    headers: HeaderMap,
    Json(edit): Json<Edit>,
) -> Result<Json<Layout>> {
    request(service, headers, Some(edit)).await
}

async fn request(s: Service, headers: HeaderMap, edit: Option<Edit>) -> Result<Json<Layout>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    let writing = edit.is_some();
    if writing {
        s.authorize_mutation(&mut tx, &headers, &member, None)
            .await?;
    } else {
        s.authorize_session(&mut tx, &headers, &member).await?;
    }
    if !sqlx::query_scalar::<_, bool>("SELECT active FROM role_policy WHERE singleton")
        .fetch_one(&mut *tx)
        .await?
    {
        return if writing {
            Err(denied())
        } else {
            Ok(Json(Layout::default()))
        };
    }
    let query = if writing {
        "SELECT document FROM channel_layout WHERE singleton FOR UPDATE"
    } else {
        "SELECT document FROM channel_layout WHERE singleton"
    };
    let raw: String = sqlx::query_scalar(query).fetch_one(&mut *tx).await?;
    let mut layout: Layout = parse(&raw)?;
    if !layout.valid() {
        return Err(bad());
    }
    // Keep unplaced channels in a deterministic order. Retired channels
    // remain readable through their own archive surface.
    let routes: Vec<String> =
        sqlx::query_scalar("SELECT id FROM channels WHERE NOT retired ORDER BY id LIMIT 1001")
            .fetch_all(&mut *tx)
            .await?;
    if routes.len() > MAX_ROUTES {
        return if writing {
            Err(conflict())
        } else {
            Ok(Json(Layout::default()))
        };
    }
    let (manage, visible) = crate::authorization::runtime::readable_layout(
        &mut tx,
        &member.value.device_id,
        &s.0.identity.server_id(),
        &encode(s.0.identity.signing_key.verifying_key().to_bytes()),
        now()?,
        &routes,
    )
    .await?;
    if writing && !manage {
        return Err(denied());
    }
    let active: BTreeSet<_> = routes.iter().collect();
    let placed: BTreeSet<_> = layout.routes().cloned().collect();
    layout.loose.retain(|id| active.contains(id));
    for group in &mut layout.groups {
        group.routes.retain(|id| active.contains(id));
    }
    layout
        .loose
        .extend(routes.into_iter().filter(|id| !placed.contains(id)));
    if let Some(edit) = edit {
        if edit.revision != layout.revision {
            return Err(conflict());
        }
        if let Change::Move { route, before, .. } = &edit.change {
            if !visible.contains(route) || before.as_ref().is_some_and(|id| !visible.contains(id)) {
                return Err(denied());
            }
        }
        layout = layout.changed(edit.change, id()).ok_or_else(bad)?;
        sqlx::query("UPDATE channel_layout SET document=$1 WHERE singleton")
            .bind(json(&layout)?)
            .execute(&mut *tx)
            .await?;
    }
    layout.manage = manage;
    layout.loose.retain(|id| visible.contains(id));
    for group in &mut layout.groups {
        group.routes.retain(|id| visible.contains(id));
    }
    layout.groups.retain(|g| manage || !g.routes.is_empty());
    tx.commit().await?;
    if writing {
        let _ = s.0.notifications.send(Notice::AccessChanged);
    }
    Ok(Json(layout))
}
