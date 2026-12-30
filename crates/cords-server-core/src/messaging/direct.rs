//! Opt-in shared-server courier. The relay never receives an MLS group secret.
use super::*;
use cords_crypto::conversation::ConversationCrypto;
use cords_protocol::{
    direct::{Action, Endpoint, ROUTES, Record, Scope, Transcript},
    roles::Permission,
};
use sqlx::PgPool;

async fn session<'a>(
    s: &Service,
    headers: &HeaderMap,
    pool: &'a PgPool,
    writing: bool,
) -> Result<(Tx<'a>, Membership)> {
    let actor = s.authenticate(headers, "channel.read").await?;
    let mut tx = pool.begin().await?;
    if writing {
        s.authorize_mutation(&mut tx, headers, &actor, None).await?;
    } else {
        s.authorize_session(&mut tx, headers, &actor).await?;
    }
    if !sqlx::query_scalar::<_, bool>("SELECT active FROM role_policy WHERE singleton FOR SHARE")
        .fetch_one(&mut *tx)
        .await?
    {
        return Err(denied());
    }
    s.require_current_policy(&mut tx, &actor.value, Permission::ViewServer, None)
        .await?;
    Ok((tx, actor.value))
}

async fn contact(s: &Service, tx: &mut Tx<'_>, end: &Endpoint) -> Result<Contact> {
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
        .bind(&end.account)
        .execute(&mut **tx)
        .await?;
    let rows=sqlx::query("SELECT d.contact,m.credential FROM device_contacts d JOIN memberships m ON m.device_id=d.device_id WHERE d.account_id=$1 AND m.active LIMIT 2 FOR SHARE OF d,m")
        .bind(&end.account).fetch_all(&mut **tx).await?;
    let [row] = rows.as_slice() else {
        return Err(denied());
    };
    let mut c: Contact = parse(row.try_get("contact")?)?;
    c.user_card = None;
    let member: Signed<Membership> = parse(row.try_get("credential")?)?;
    member.verify(&encode(s.0.identity.signing_key.verifying_key().to_bytes()))?;
    validate_contact(&c, now()?)?;
    if member.value.status != "active"
        || member.value.server_id != s.0.identity.server_id()
        || member.value.device_id != end.device
        || member.value.account_id != end.account
        || Endpoint::from_contact(&c)? != *end
    {
        return Err(denied());
    }
    s.require_current_policy(tx, &member.value, Permission::ViewServer, None)
        .await?;
    Ok(c)
}
async fn pair(
    s: &Service,
    tx: &mut Tx<'_>,
    actor: &Membership,
    scope: &Scope,
) -> Result<[Contact; 2]> {
    if !scope.valid()
        || scope.server != s.0.identity.server_id()
        || scope.peer(&actor.device_id).is_none()
    {
        return Err(denied());
    }
    Ok([
        contact(s, tx, &scope.first).await?,
        contact(s, tx, &scope.second).await?,
    ])
}
pub(super) async fn index(
    State(s): State<Service>,
    headers: HeaderMap,
) -> Result<Json<Vec<Scope>>> {
    let Json(rows) = heads(State(s), headers).await?;
    Ok(Json(rows.into_iter().map(|(scope, _)| scope).collect()))
}
pub(super) async fn heads(
    State(s): State<Service>,
    headers: HeaderMap,
) -> Result<Json<Vec<(Scope, i32)>>> {
    let (mut tx, actor) = session(&s, &headers, s.0.store.pool(), false).await?;
    let raw: Vec<(String,i32)> = sqlx::query_as(
        "SELECT scope,json_array_length(frames::json) FROM direct_pairs WHERE a=$1 OR b=$1 ORDER BY id LIMIT 17",
    )
    .bind(&actor.account_id)
    .fetch_all(&mut *tx)
    .await?;
    if raw.len() > ROUTES {
        return Err(conflict());
    }
    let mut scopes = Vec::new();
    for (item, count) in raw {
        let scope: Scope = parse(&item)?;
        match pair(&s, &mut tx, &actor, &scope).await {
            Ok(_) => scopes.push((scope, count)),
            Err(ApiError(StatusCode::FORBIDDEN, _)) => {}
            Err(error) => return Err(error),
        }
    }
    tx.commit().await?;
    Ok(Json(scopes))
}
pub(super) async fn read(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Transcript>> {
    let (mut tx, actor) = session(&s, &headers, s.0.store.pool(), false).await?;
    let row = sqlx::query("SELECT scope,frames FROM direct_pairs WHERE id=$1 AND (a=$2 OR b=$2)")
        .bind(id)
        .bind(&actor.account_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(denied)?;
    let scope: Scope = parse(row.try_get("scope")?)?;
    let contacts = pair(&s, &mut tx, &actor, &scope).await?;
    let frames = parse(row.try_get("frames")?)?;
    tx.commit().await?;
    Ok(Json(Transcript {
        scope,
        contacts,
        frames,
    }))
}
pub(super) async fn append(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(record): Json<Record>,
) -> Result<Json<String>> {
    let (mut tx, actor) = session(&s, &headers, s.0.store.pool(), true).await?;
    let v = &record.value;
    let scope = &v.scope;
    if actor.device_id != v.sender || canonical(&record)?.len() > 40000 {
        return Err(denied());
    }
    let contacts = pair(&s, &mut tx, &actor, scope).await?;
    let signer = &contacts[usize::from(scope.second.device == actor.device_id)];
    record.verify(&signer.authorization.value.device_public_key)?;
    match &v.action {
        Action::Cutover(data) => {
            if ConversationCrypto::application_epoch(&scope.group(), &decode(data)?)? != 1 {
                return Err(denied());
            }
        }
        Action::Welcome(w) => ConversationCrypto::single_welcome(&decode(w)?)?,
        Action::Message(e) => {
            if e.sender_member_id != actor.member_id
                || ConversationCrypto::application_epoch(&scope.group(), &decode(&e.ciphertext)?)?
                    != 1
            {
                return Err(denied());
            }
        }
        _ => {}
    }
    let digest = hash(canonical(&record)?);
    let mut accounts = [&scope.first.account, &scope.second.account];
    accounts.sort();
    // Serialize the two quotas in a stable order, including simultaneous reverse requests.
    for user in accounts {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,91))")
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    let old = sqlx::query("SELECT scope,frames FROM direct_pairs WHERE a=$1 AND b=$2 FOR UPDATE")
        .bind(accounts[0])
        .bind(accounts[1])
        .fetch_optional(&mut *tx)
        .await?;
    let mut frames: Vec<Record> = if let Some(row) = old {
        if parse::<Scope>(row.try_get("scope")?)? != *scope {
            return Err(conflict());
        }
        parse(row.try_get("frames")?)?
    } else {
        if !matches!(
            v.action,
            Action::Request | Action::RequestActions | Action::Cutover(_)
        ) {
            return Err(denied());
        }
        for user in accounts {
            let (total, waiting): (i64,i64) =
                sqlx::query_as("SELECT count(*),count(*) FILTER(WHERE json_array_length(frames::json)=1) FROM direct_pairs WHERE a=$1 OR b=$1")
                    .bind(user)
                    .fetch_one(&mut *tx)
                    .await?;
            if waiting >= 4 || usize::try_from(total).map_err(|_| bad())? >= ROUTES {
                return Err(conflict());
            }
        }
        Vec::new()
    };
    for prior in &frames {
        if hash(canonical(prior)?) == digest {
            return Ok(Json(digest));
        }
    }
    if cords_protocol::direct::predecessor(scope, &frames, &v.sender, &v.action)? != v.previous {
        return Err(conflict());
    }
    if let Action::Accept(kp) = &v.action {
        cords_crypto::conversation::ConversationCrypto::validate_key_package(
            &decode(kp)?,
            &v.sender,
            &decode(&signer.mls_binding.value.mls_public_key)?,
        )?;
    }
    let recipient = scope.peer(&v.sender).ok_or_else(denied)?.device.clone();
    let id = scope.id.clone();
    let encoded = json(scope)?;
    let a = accounts[0].clone();
    let b = accounts[1].clone();
    frames.push(record);
    // Never overwrite an unrelated conversation on an id collision.
    let result=sqlx::query("INSERT INTO direct_pairs(id,a,b,scope,frames) VALUES($1,$2,$3,$4,$5) ON CONFLICT(id) DO UPDATE SET frames=EXCLUDED.frames WHERE direct_pairs.scope=EXCLUDED.scope")
        .bind(id).bind(a).bind(b).bind(encoded).bind(json(&frames)?).execute(&mut *tx).await?;
    if result.rows_affected() != 1 {
        return Err(conflict());
    }
    tx.commit().await?;
    // Reuse the empty, device-scoped invalidation. Replays return above without
    // causing additional websocket traffic. Reconnect always reconciles.
    let _ =
        s.0.notifications
            .send(Notice::DeviceAccessChanged(recipient));
    Ok(Json(digest))
}
