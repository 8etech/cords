//! Opt-in shared-server courier. The relay never receives an MLS group secret.
use super::*;
use cords_crypto::conversation::ConversationCrypto;
use cords_protocol::direct as wire;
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
    require_direct_policy(s, &mut tx, &actor.value).await?;
    Ok((tx, actor.value))
}

pub(super) async fn require_direct_policy(
    s: &Service,
    tx: &mut Tx<'_>,
    actor: &Membership,
) -> Result<()> {
    // Hold a shared policy snapshot to commit. Never upgrade it on a
    // participant recheck. Pair, object and quota writes have separate locks.
    let decision = crate::authorization::runtime::courier(
        tx,
        &actor.device_id,
        &s.0.identity.server_id(),
        &encode(s.0.identity.signing_key.verifying_key().to_bytes()),
        now()?,
    )
    .await?;
    if decision.subject.account_id != actor.account_id {
        return Err(denied());
    }
    decision.require(Permission::ViewServer)?;
    Ok(())
}

async fn contact(s: &Service, tx: &mut Tx<'_>, end: &Endpoint, multi: bool) -> Result<Contact> {
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
        .bind(&end.account)
        .execute(&mut **tx)
        .await?;
    let rows=sqlx::query("SELECT d.contact,m.credential FROM device_contacts d JOIN memberships m ON m.device_id=d.device_id WHERE d.account_id=$1 AND m.active AND (NOT $2 OR d.device_id=$3) LIMIT 2 FOR SHARE OF d,m")
        .bind(&end.account).bind(multi).bind(&end.device).fetch_all(&mut **tx).await?;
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
    require_direct_policy(s, tx, &member.value).await?;
    Ok(c)
}
async fn pair(
    s: &Service,
    tx: &mut Tx<'_>,
    actor: &Membership,
    scope: &Scope,
    frames: &[Record],
) -> Result<[Contact; 2]> {
    if !scope.valid()
        || scope.server != s.0.identity.server_id()
        || (scope.peer(&actor.device_id).is_none()
            && !wire::linked(frames).contains_key(actor.device_id.as_str()))
    {
        return Err(denied());
    }
    Ok([
        contact(s, tx, &scope.first, wire::devices(frames)).await?,
        contact(s, tx, &scope.second, wire::devices(frames)).await?,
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
    let raw: Vec<(String, String)> = sqlx::query_as(
        "SELECT scope,frames FROM direct_pairs WHERE a=$1 OR b=$1 ORDER BY id LIMIT 17",
    )
    .bind(&actor.account_id)
    .fetch_all(&mut *tx)
    .await?;
    if raw.len() > ROUTES {
        return Err(conflict());
    }
    let mut scopes = Vec::new();
    for (item, encoded) in raw {
        let frames: Vec<Record> = parse(&encoded)?;
        let count = i32::try_from(frames.len()).map_err(|_| bad())?;
        let scope: Scope = parse(&item)?;
        match pair(&s, &mut tx, &actor, &scope, &frames).await {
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
    let frames: Vec<Record> = parse(row.try_get("frames")?)?;
    let contacts = pair(&s, &mut tx, &actor, &scope, &frames).await?;
    tx.commit().await?;
    Ok(Json(Transcript {
        scope,
        contacts,
        frames,
    }))
}
pub(super) async fn page(
    state: State<Service>,
    headers: HeaderMap,
    Path((id, after)): Path<(String, usize)>,
) -> Result<Json<wire::HistoryPage>> {
    let Json(mut segment) = read(state, headers, Path(id)).await?;
    let total = segment.frames.len();
    if after > total {
        return Err(conflict());
    }
    let prefix = hash(canonical(&segment.frames[..after].to_vec())?);
    segment.frames.truncate(after + wire::PAGE);
    segment.frames.drain(..after);
    Ok(Json(wire::HistoryPage {
        after,
        total,
        prefix,
        segment,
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
    if !scope.valid()
        || scope.server != s.0.identity.server_id()
        || (actor.account_id != scope.first.account && actor.account_id != scope.second.account)
        || actor.device_id != v.sender
        || canonical(&record)?.len() > 40000
    {
        return Err(denied());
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
            Action::Request
                | Action::RequestActions
                | Action::RequestDevices
                | Action::RequestContinuity
                | Action::Cutover(_)
                | Action::Handoff { .. }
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
    if frames.is_empty()
        && sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM channels WHERE id=$1)")
            .bind(&scope.id)
            .fetch_one(&mut *tx)
            .await?
    {
        return Err(denied());
    }
    for prior in &frames {
        if prior.signature == record.signature && hash(canonical(prior)?) == digest {
            pair(&s, &mut tx, &actor, scope, &frames).await?;
            if prior.value.sender != actor.device_id {
                return Err(denied());
            }
            return Ok(Json(digest));
        }
    }
    let initial = std::slice::from_ref(&record);
    let contacts = pair(
        &s,
        &mut tx,
        &actor,
        scope,
        if frames.is_empty() { initial } else { &frames },
    )
    .await?;
    let extra = wire::linked(&frames);
    let initial_epoch = match frames.first().map_or(&v.action, |r| &r.value.action) {
        Action::Handoff { epoch, .. } => *epoch,
        _ => 1,
    };
    let epoch = initial_epoch
        + u64::try_from(
            frames
                .iter()
                .filter(|r| wire::change(&r.value.action))
                .count(),
        )
        .map_err(|_| bad())?;
    let signer = extra
        .get(actor.device_id.as_str())
        .copied()
        .unwrap_or(&contacts[usize::from(scope.second.device == actor.device_id)]);
    record.verify(&signer.authorization.value.device_public_key)?;
    match &v.action {
        Action::Handoff { links, proof, .. } => {
            if links.len() > 6
                || ConversationCrypto::application_epoch(&scope.group(), &decode(proof)?)? != epoch
            {
                return Err(denied());
            }
            for c in links {
                let current = contact(&s, &mut tx, &Endpoint::from_contact(c)?, true).await?;
                if canonical(&current)? != canonical(c)? {
                    return Err(denied());
                }
            }
        }
        Action::Vote(data) => {
            if ConversationCrypto::application_epoch(&scope.group(), &decode(data)?)? != epoch {
                return Err(denied());
            }
        }
        Action::Cutover(data) => {
            if ConversationCrypto::application_epoch(&scope.group(), &decode(data)?)? != 1 {
                return Err(denied());
            }
        }
        Action::Add {
            contact: c,
            package,
            welcome,
            commit,
            ..
        } => {
            let registered = contact(&s, &mut tx, &Endpoint::from_contact(c)?, true).await?;
            if canonical(c)? != canonical(&registered)? {
                return Err(denied());
            }
            ConversationCrypto::single_welcome(&decode(welcome)?)?;
            ConversationCrypto::validate_key_package(
                &decode(package)?,
                &c.authorization.value.device_id,
                &decode(&c.mls_binding.value.mls_public_key)?,
            )?;
            ConversationCrypto::check_commit(&scope.group(), epoch, &decode(commit)?)?;
        }
        Action::Remove { revocation, commit } => {
            let stored: String =
                sqlx::query_scalar("SELECT record FROM device_revocations WHERE device_id=$1")
                    .bind(&revocation.value.revoked_device_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(denied)?;
            if canonical(&parse::<Signed<cords_protocol::messaging::DeviceRevocation>>(&stored)?)?
                != canonical(revocation)?
            {
                return Err(denied());
            }
            ConversationCrypto::check_commit(&scope.group(), epoch, &decode(commit)?)?;
        }
        Action::Welcome(w) => ConversationCrypto::single_welcome(&decode(w)?)?,
        Action::Message(e) => {
            if e.sender_member_id != actor.member_id
                || ConversationCrypto::application_epoch(&scope.group(), &decode(&e.ciphertext)?)?
                    != epoch
            {
                return Err(denied());
            }
        }
        _ => {}
    }
    if matches!(
        v.action,
        Action::Message(_) | Action::Add { .. } | Action::Vote(_) | Action::Activate
    ) {
        for c in extra.values() {
            contact(&s, &mut tx, &Endpoint::from_contact(c)?, true).await?;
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
    let mut recipients = vec![scope.first.device.clone(), scope.second.device.clone()];
    if let Action::Message(e) = &v.action
        && !e.attachment_references.is_empty()
    {
        if s.0.attachment_blobs.is_none() {
            return Err(denied());
        }
        for reference in &e.attachment_references {
            let count=sqlx::query("UPDATE attachment_reservations SET associated_at=$4,direct_frame=$5 WHERE object_id=$1::text::uuid AND direct_id=$2 AND uploader_device_id=$3 AND sealed_at IS NOT NULL AND associated_at IS NULL AND NOT cancelled AND expires_at>$4")
                .bind(reference.object_id.to_string()).bind(&scope.id).bind(&actor.device_id)
                .bind(int(now()?)?).bind(i64::try_from(frames.len()+1).map_err(|_|bad())?).execute(&mut *tx).await?.rows_affected();
            if count != 1 {
                return Err(denied());
            }
        }
    }
    let id = scope.id.clone();
    let encoded = json(scope)?;
    let a = accounts[0].clone();
    let b = accounts[1].clone();
    let budget = wire::byte_limit(&record.value.action);
    frames.push(record);
    let serialized = json(&frames)?;
    if serialized.len() > budget {
        return Err(conflict());
    }
    recipients.extend(wire::linked(&frames).keys().map(|d| d.to_string()));
    // Never overwrite an unrelated conversation on an id collision.
    let result=sqlx::query("INSERT INTO direct_pairs(id,a,b,scope,frames) VALUES($1,$2,$3,$4,$5) ON CONFLICT(id) DO UPDATE SET frames=EXCLUDED.frames WHERE direct_pairs.scope=EXCLUDED.scope")
        .bind(id).bind(a).bind(b).bind(encoded).bind(serialized).execute(&mut *tx).await?;
    if result.rows_affected() != 1 {
        return Err(conflict());
    }
    tx.commit().await?;
    // Reuse the empty, device-scoped invalidation. Replays return above without
    // causing additional websocket traffic. Reconnect always reconciles.
    for recipient in recipients {
        if recipient != actor.device_id {
            let _ =
                s.0.notifications
                    .send(Notice::DeviceAccessChanged(recipient));
        }
    }
    Ok(Json(digest))
}

/// Reauthorize the actual roster under a shared transcript lock on every chunk.
pub(super) async fn file_access(
    s: &Service,
    tx: &mut Tx<'_>,
    actor: &Membership,
    id: &str,
) -> Result<i64> {
    let row = sqlx::query(
        "SELECT scope,frames FROM direct_pairs WHERE id=$1 AND (a=$2 OR b=$2) FOR SHARE",
    )
    .bind(id)
    .bind(&actor.account_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(denied)?;
    let scope: Scope = parse(row.try_get("scope")?)?;
    let frames: Vec<Record> = parse(row.try_get("frames")?)?;
    let moving = matches!(
        frames.first().map(|r| &r.value.action),
        Some(Action::Cutover(_))
    );
    if (!moving && !wire::devices(&frames))
        || !wire::activated(&frames)
        || frames.len() < wire::start(&frames)
        || frames
            .last()
            .is_some_and(|r| matches!(r.value.action, Action::Close))
    {
        return Err(denied());
    }
    pair(s, tx, actor, &scope, &frames).await?;
    for c in wire::linked(&frames).values() {
        contact(s, tx, &Endpoint::from_contact(c)?, true).await?;
    }
    let joined=frames.iter().position(|r|matches!(&r.value.action,Action::Add{contact,..} if contact.authorization.value.device_id==actor.device_id));
    Ok(i64::try_from(joined.map_or(0, |i| i + 1)).map_err(|_| bad())?)
}
