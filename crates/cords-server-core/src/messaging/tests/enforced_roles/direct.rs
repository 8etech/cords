//! Disposable, independent account vaults. No service restarts or production credentials.
use super::*;

// Mirror the native account thread for the combined in-process debug
// fixtures. A single task drives several clients plus TLS and MLS providers.
fn desktop_stack<F, Fut>(scenario: F) -> Result<()>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<()>>,
{
    let worker = std::thread::Builder::new()
        .name("direct-fixture".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(Box::pin(scenario()))
        })?;
    worker
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[test]
#[ignore = "requires isolated PostgreSQL and authenticated TLS"]
fn direct_pair_tls() -> Result<()> {
    desktop_stack(run_pair_tls)
}

async fn run_pair_tls() -> Result<()> {
    use cords_client_core::client::direct::{Operation, Phase};
    let (service, directory, code) = fixture_with_state(false).await?;
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(directory.path().join("blobs"))?,
    );
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    use std::sync::atomic::Ordering::SeqCst;
    let probe = Arc::new(DirectProbe::default());
    let tls = traced_fixture(
        &service,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        None,
        Some(probe.clone()),
        false,
    )
    .await?;
    let ca = directory.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let owner_registry =
        AccountRegistry::open(&directory.path().join("a"), &migrations, Some(&ca)).await?;
    let peer_registry =
        AccountRegistry::open(&directory.path().join("b"), &migrations, Some(&ca)).await?;
    let password = "Synthetic message events only 8744!";
    let mut owner = owner_registry.create("Author", password, false).await?;
    let mut peer = peer_registry.create("Reader", password, false).await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    peer.trust(&tls.origin).await?;
    peer.authenticate().await?;

    let sender = owner.status().account_id;
    let target = peer.status().account_id;
    owner.synchronize().await?;
    peer.synchronize().await?;
    assert!(owner.supports_direct() && peer.supports_direct());
    assert!(owner.request_direct(&sender).await.is_err());
    let key = owner.request_direct(&target).await?;
    assert!(
        owner
            .direct(&key, Operation::Send("early".into()))
            .await
            .is_err()
    );
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].phase, Phase::Incoming);
    assert!(peer.conversations()[0].messages.is_empty());
    peer.direct(&key, Operation::Accept).await?;
    owner.refresh_direct().await?;
    owner.direct(&key, Operation::Establish).await?;
    peer.shutdown().await;
    let secret = "private synthetic delivery after disconnect";
    owner.direct(&key, Operation::Favorite).await?;
    owner.direct(&key, Operation::Draft(secret.into())).await?;
    let pool = service.0.store.pool();
    // Fail after local ratchet persistence, before courier acknowledgement.
    sqlx::raw_sql("CREATE FUNCTION reject_direct_once() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'test outage'; END $$;
        CREATE TRIGGER direct_outage BEFORE UPDATE ON direct_pairs FOR EACH ROW EXECUTE FUNCTION reject_direct_once()")
        .execute(pool).await?;
    assert!(
        owner
            .direct(&key, Operation::Send(secret.into()))
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].phase, Phase::Pending);
    owner.shutdown().await;
    sqlx::query("DROP TRIGGER direct_outage ON direct_pairs")
        .execute(pool)
        .await?;
    let mut owner = owner_registry.unlock(&sender, password).await?;
    assert_eq!(owner.conversations()[0].draft, secret);
    assert!(owner.conversations()[0].favorite);
    owner.direct(&key, Operation::Retry).await?;
    assert!(owner.conversations()[0].draft.is_empty());
    assert_eq!(owner.conversations()[0].messages.len(), 1);
    let wire: String = sqlx::query_scalar("SELECT frames FROM direct_pairs WHERE id=$1")
        .bind(&key)
        .fetch_one(pool)
        .await?;
    assert!(!wire.contains(secret));
    let records: Vec<cords_protocol::direct::Record> = serde_json::from_str(&wire)?;
    assert_eq!(records.len(), 4);
    let mut peer = peer_registry.unlock(&target, password).await?;
    peer.refresh_direct().await?;
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].messages.len(), 1);
    assert_eq!(peer.conversations()[0].messages[0].body, secret);
    assert_eq!(peer.conversations()[0].unread, 1);
    peer.direct(&key, Operation::Read).await?;
    peer.direct(&key, Operation::Send("received".into()))
        .await?;
    owner.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].messages[1].body, "received");
    // Fail AFTER the next accepted write. Retrying must acknowledge the stored
    // signed frame rather than advancing the ratchet or cursor again.
    let file = owner
        .stage_attachment(
            key.parse()?,
            8,
            "original.txt".into(),
            "text/plain".into(),
            &b"original"[..],
        )
        .await?;
    let descriptor = owner.resume_attachment(file).await?;
    probe.drop_ack.store(true, SeqCst);
    assert!(
        owner
            .direct(
                &key,
                Operation::Files("lost acknowledgement".into(), vec![descriptor])
            )
            .await
            .is_err()
    );
    assert!(!probe.drop_ack.load(SeqCst));
    owner.direct(&key, Operation::Retry).await?;
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].messages.len(), 3);
    assert_eq!(peer.conversations()[0].private_activity, "attachment");
    peer.direct(&key, Operation::Read).await?;
    assert_eq!(peer.conversations()[0].private_activity, "");
    let route = owner.create_channel("Search coverage").await?;
    owner.send(&route, "synthetic search sentinel").await?;
    owner.synchronize().await?;
    let count = probe.requests.load(SeqCst);
    let mut scan = owner.search_local(&route, true, "search sentinel", "", false, false)?;
    while scan.scanning() {
        scan.step(&owner, &route).await?;
    }
    assert_eq!(scan.hits(&owner, &route).len(), 1);
    assert_eq!(probe.requests.load(SeqCst), count);

    // A second eligible courier must not implicitly route this conversation.
    let home = owner.status().server_id;
    let (other, _state, claim) = fixture_with_state(false).await?;
    activate_candidate(&other).await?;
    let second_probe = Arc::new(DirectProbe::default());
    let second = traced_fixture(
        &other,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        None,
        Some(second_probe.clone()),
        true,
    )
    .await?;
    owner.trust(&second.origin).await?;
    owner.claim_ownership(&claim).await?;
    peer.trust(&second.origin).await?;
    peer.authenticate().await?;
    owner.synchronize().await?;
    peer.synchronize().await?;
    assert!(owner.supports_direct() && peer.supports_direct());
    assert!(owner.layout().is_none());
    let plain = owner
        .create_channel_with_mode("Flat", ConfidentialityMode::Public)
        .await?;
    owner.send(&plain, "legacy route").await?;
    owner.synchronize().await?;
    assert_eq!(second_probe.layout.load(SeqCst), 0);
    assert!(owner.request_direct(&target).await.is_err());
    assert!(
        owner
            .direct(&key, Operation::Send("wrong courier".into()))
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].messages.len(), 3);
    let copied: i64 = sqlx::query_scalar("SELECT count(*) FROM direct_pairs")
        .fetch_one(other.0.store.pool())
        .await?;
    assert_eq!(copied, 0);
    let away = owner.status().server_id;
    owner.select_server(&home).await?;
    peer.select_server(&home).await?;
    owner.synchronize().await?;
    peer.synchronize().await?;
    assert!(owner.layout().is_some());
    owner.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].id, key);
    let stale = owner
        .stage_attachment(
            key.parse()?,
            4,
            "draft.txt".into(),
            "text/plain".into(),
            &b"hold"[..],
        )
        .await?;
    owner.select_server(&away).await?;
    assert!(owner.direct(&key, Operation::Move).await.is_err());
    assert_eq!(owner.conversations()[0].server, home);
    owner.select_server(&home).await?;
    owner.cancel_attachment(stale).await?;
    assert!(owner.attachment_drafts(key.parse()?).await?.is_empty());
    owner.select_server(&away).await?;
    peer.select_server(&away).await?;
    owner.direct(&key, Operation::Draft("saved".into())).await?;
    second_probe.drop_ack.store(true, SeqCst);
    assert!(owner.direct(&key, Operation::Move).await.is_err());
    owner.shutdown().await;
    let mut owner = owner_registry.unlock(&sender, password).await?;
    assert_eq!(owner.conversations()[0].phase, Phase::Pending);
    owner.direct(&key, Operation::Retry).await?;
    assert_eq!(owner.conversations()[0].phase, Phase::Moving);
    assert!(
        owner
            .direct(&key, Operation::Send("early".into()))
            .await
            .is_err()
    );
    // A replacement cannot force a move by returning a competing route.
    assert!(peer.refresh_direct().await.is_err());
    assert_eq!(peer.conversations()[0].server, home);
    assert!(owner.direct(&key, Operation::Activate).await.is_err());
    peer.direct(&key, Operation::Move).await?;
    owner.refresh_direct().await?;
    assert!(owner.conversations()[0].can_activate);
    second_probe.drop_ack.store(true, SeqCst);
    assert!(owner.direct(&key, Operation::Activate).await.is_err());
    owner.shutdown().await;
    let mut owner = owner_registry.unlock(&sender, password).await?;
    assert!(owner.direct(&key, Operation::Withdraw).await.is_err());
    owner.direct(&key, Operation::Retry).await?;
    peer.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].draft, "saved");
    assert_eq!(owner.conversations()[0].phase, Phase::Ready);
    assert_eq!(peer.conversations()[0].phase, Phase::Ready);
    second_probe.receipt_only.store(true, SeqCst);
    assert!(
        owner
            .direct(&key, Operation::Send("saved".into()))
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].phase, Phase::Pending);
    assert_eq!(owner.conversations()[0].draft, "saved");
    owner.direct(&key, Operation::Retry).await?;
    peer.refresh_direct().await?;
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].messages.len(), 4);
    assert_eq!(peer.conversations()[0].messages[3].body, "saved");
    peer.direct(&key, Operation::Read).await?;
    let records: String = sqlx::query_scalar("SELECT frames FROM direct_pairs WHERE id=$1")
        .bind(&key)
        .fetch_one(other.0.store.pool())
        .await?;
    assert!(!records.contains(secret) && !records.contains(&home));
    assert_eq!(
        serde_json::from_str::<Vec<cords_protocol::direct::Record>>(&records)?.len(),
        4
    );
    owner.select_server(&home).await?;
    owner.refresh_direct().await?;
    assert!(owner.direct(&key, Operation::Move).await.is_err());
    assert!(
        owner
            .direct(&key, Operation::Send("stale".into()))
            .await
            .is_err()
    );
    owner.select_server(&away).await?;
    let (third, _third_dir, claim3) = fixture_with_state(false).await?;
    activate_candidate(&third).await?;
    let third_tls = traced_fixture(
        &third,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        None,
        None,
        false,
    )
    .await?;
    owner.trust(&third_tls.origin).await?;
    owner.claim_ownership(&claim3).await?;
    peer.trust(&third_tls.origin).await?;
    peer.authenticate().await?;
    owner.synchronize().await?;
    peer.synchronize().await?;
    assert!(peer.direct(&key, Operation::Move).await.is_err());
    assert_eq!(peer.conversations()[0].server, away);
    owner.direct(&key, Operation::Move).await?;
    peer.direct(&key, Operation::Move).await?;
    assert_eq!(peer.conversations()[0].phase, Phase::Moving);
    peer.shutdown().await;
    let mut peer = peer_registry.unlock(&target, password).await?;
    assert_eq!(peer.conversations()[0].moves, 2);
    owner.direct(&key, Operation::Activate).await?;
    peer.refresh_direct().await?;
    peer.direct(&key, Operation::Send("third courier".into()))
        .await?;
    owner.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].messages.len(), 5);
    assert_eq!(owner.conversations()[0].id, key);
    let current = owner.status().server_id;
    owner.select_server(&away).await?;
    assert!(owner.direct(&key, Operation::Move).await.is_err());
    owner.select_server(&current).await?;
    let previous = peer.conversations()[0].messages[2].message_id.clone();
    assert!(
        peer.prepare_attachment_download(&key, &previous, file)
            .await
            .is_err()
    );
    peer.select_server(&home).await?;
    let mut original = Vec::new();
    peer.prepare_attachment_download(&key, &previous, file)
        .await?
        .verify(&mut original, |_, _| {})
        .await?;
    assert_eq!(original, b"original");
    assert_eq!(peer.conversations()[0].server, current);
    peer.select_server(&current).await?;
    peer.direct(&key, Operation::Block).await?;
    peer.shutdown().await;
    let mut peer = peer_registry.unlock(&target, password).await?;
    assert_eq!(peer.conversations()[0].phase, Phase::Blocked);
    assert!(peer.conversations()[0].messages.is_empty());
    assert!(!peer.supports_activity());
    assert!(
        owner
            .direct(&key, Operation::Send("late".into()))
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].phase, Phase::Closed);
    peer.direct(&key, Operation::Unblock).await?;
    assert_eq!(peer.conversations()[0].phase, Phase::Closed);
    assert_eq!(peer.conversations()[0].messages.len(), 5);
    assert_eq!(peer.conversations()[0].unread, 0);
    assert!(peer.request_direct(&sender).await.is_err());
    peer.shutdown().await;
    owner.select_server(&home).await?;
    owner.shutdown().await;

    // Real desktop worker and two authenticated origins. Muting affects alerts
    // on only one server. Switching back and locking retain the original scope.
    let root = directory.path().join("a");
    tokio::task::spawn_blocking(move || -> Result<()> {
        use cords_qt_bridge::{Desktop, ffi, start_desktop};
        fn wait(desktop: &Desktop, n: u64) -> Result<ffi::Snapshot> {
            let end = std::time::Instant::now() + Duration::from_secs(40);
            while std::time::Instant::now() < end {
                for state in desktop.take_updates()? {
                    if state.completed >= n {
                        anyhow::ensure!(
                            state.error.is_empty(),
                            "Desktop operation {n} failed: {}",
                            state.error
                        );
                        return Ok(state);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            anyhow::bail!("Desktop operation {n} timed out")
        }
        let desktop = start_desktop(
            root.to_string_lossy().into(),
            migrations.to_string_lossy().into(),
            ca.to_string_lossy().into(),
        )?;
        wait(&desktop, 0)?;
        desktop.unlock_account(sender.clone(), password.into())?;
        let opened = wait(&desktop, 1)?;
        assert_eq!(opened.server, home);
        assert!(!opened.server_muted);
        desktop.mute_server(true)?;
        assert!(wait(&desktop, 2)?.server_muted);
        desktop.select_server(away.clone())?;
        let other = wait(&desktop, 3)?;
        assert_eq!(other.server, away);
        assert!(!other.server_muted);
        desktop.select_server(home.clone())?;
        assert!(wait(&desktop, 4)?.server_muted);
        desktop.lock_account(false)?;
        assert!(!wait(&desktop, 5)?.unlocked);
        desktop.unlock_account(sender, password.into())?;
        assert!(wait(&desktop, 6)?.server_muted);
        desktop.mute_server(false)?;
        assert!(!wait(&desktop, 7)?.server_muted);
        desktop.lock_account(false)?;
        assert!(!wait(&desktop, 8)?.unlocked);
        Ok(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn direct_pair_device_exclusion() -> Result<()> {
    use crate::messaging::direct::{append, index, read};
    use cords_protocol::direct::{Action, Endpoint, Frame, Scope};
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let (owner_id, owner_contact) = identity()?;
    let owner = claim_ownership(
        State(service.clone()),
        Json(ownership_request(&service, &owner_id, owner_contact.clone(), &code).await?),
    )
    .await?
    .0;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact.clone()).await?;
    let (outside, third) = identity()?;
    let outsider = join(&service, &outside, third).await?;
    let scope = Scope {
        id: id(),
        server: service.0.identity.server_id(),
        first: Endpoint::from_contact(&owner_contact)?,
        second: Endpoint::from_contact(&member_contact)?,
    };
    let packet = owner_id.sign_device(Frame {
        scope: scope.clone(),
        sender: scope.first.device.clone(),
        previous: String::new(),
        action: Action::Request,
    })?;
    let send = |headers, frame| append(State(service.clone()), headers, Json(frame));
    let get = |headers| {
        read(
            State(service.clone()),
            headers,
            axum::extract::Path(scope.id.clone()),
        )
    };
    assert!(send(headers(&outsider)?, packet.clone()).await.is_err());
    assert!(send(headers(&member)?, packet.clone()).await.is_err());
    let first = send(headers(&owner)?, packet.clone()).await?.0;
    assert_eq!(first, send(headers(&owner)?, packet.clone()).await?.0);
    assert!(get(headers(&outsider)?).await.is_err());
    assert!(
        index(State(service.clone()), headers(&outsider)?)
            .await?
            .0
            .is_empty()
    );
    let mut transcript = get(headers(&member)?).await?.0;
    assert_eq!(transcript.frames.len(), 1);
    transcript.verify()?;
    transcript.frames[0].value.sender = scope.second.device.clone();
    assert!(transcript.verify().is_err());
    let mut changed = packet.clone();
    changed.value.scope.server = hash("different courier");
    assert!(send(headers(&owner)?, changed).await.is_err());
    let forged = owner_id.sign_device(Frame {
        scope: scope.clone(),
        sender: scope.first.device.clone(),
        previous: first,
        action: Action::Accept("AA".into()),
    })?;
    assert!(send(headers(&owner)?, forged).await.is_err());
    let key = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
    let mut authorization = member_id.authorization.value.clone();
    authorization.device_id = id();
    authorization.device_public_key = encode(key.verifying_key().to_bytes());
    authorization.generation += 1;
    authorization.previous_record_hash = Some(hash(canonical(&member_id.authorization)?));
    let authorization = member_id.sign_root(authorization)?;
    let crypto = ConversationCrypto::new(authorization.value.device_id.clone())?;
    let sibling = Contact {
        mls_binding: cords_identity::sign(
            &key,
            cords_protocol::messaging::MlsBinding {
                version: 1,
                account_id: authorization.value.account_id.clone(),
                device_id: authorization.value.device_id.clone(),
                authorization_hash: hash(canonical(&authorization)?),
                mls_public_key: encode(crypto.public_key()),
            },
        )?,
        authorization,
        user_card: None,
    };

    let second = sibling_session(&service, &sibling, &key).await?;

    assert!(get(headers(&second)?).await.is_err());
    assert!(get(headers(&owner)?).await.is_err());
    assert!(get(headers(&member)?).await.is_err());
    assert!(send(headers(&owner)?, packet).await.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and authenticated TLS"]
async fn direct_crossed_requests_and_live_delivery() -> Result<()> {
    use cords_client_core::client::direct::{Operation, Phase};
    let (service, directory, code) = fixture_with_state(false).await?;
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(directory.path().join("blobs"))?,
    );
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let probe = Arc::new(DirectProbe::default());
    let tls = traced_fixture(
        &service,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        None,
        Some(probe.clone()),
        false,
    )
    .await?;
    let ca = directory.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let owner_registry =
        AccountRegistry::open(&directory.path().join("a"), &migrations, Some(&ca)).await?;
    let peer_registry =
        AccountRegistry::open(&directory.path().join("b"), &migrations, Some(&ca)).await?;
    let password = "Synthetic message events only 8744!";
    let mut owner = owner_registry.create("Author", password, false).await?;
    let mut peer = peer_registry.create("Reader", password, false).await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    peer.trust(&tls.origin).await?;
    peer.authenticate().await?;

    use cords_client_core::client::Notification;
    let mut outside =
        AccountRegistry::open(&directory.path().join("outside"), &migrations, Some(&ca))
            .await?
            .create("Outside", password, false)
            .await?;
    outside.trust(&tls.origin).await?;
    outside.authenticate().await?;
    owner.synchronize().await?;
    peer.synchronize().await?;
    outside.synchronize().await?;
    anyhow::ensure!(
        owner.supports_direct() && peer.supports_direct(),
        "Missing direct capabilities"
    );
    let server = owner.status().server_id;
    let sender = owner.status().account_id;
    let target = peer.status().account_id;
    let (a, b) = tokio::join!(owner.request_direct(&target), peer.request_direct(&sender));
    let key = a?;
    assert_eq!(key, b?);
    let (from, to) = if owner.conversations()[0].phase == Phase::Waiting {
        (&mut owner, &mut peer)
    } else {
        (&mut peer, &mut owner)
    };
    assert_eq!(to.conversations()[0].phase, Phase::Incoming);
    assert!(
        from.direct(&key, Operation::Send("early".into()))
            .await
            .is_err()
    );
    let (guard, mut unrelated) = outside.notifications().await?;
    let (a, mut left) = from.notifications().await?;
    let (b, mut right) = to.notifications().await?;
    to.direct(&key, Operation::Accept).await?;
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), left.recv()).await?,
        Some(Notification::Advanced)
    ));
    from.synchronize_server(&server).await?;
    assert_eq!(from.conversations()[0].phase, Phase::Establish);
    from.direct(&key, Operation::Establish).await?;
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), right.recv()).await?,
        Some(Notification::Advanced)
    ));
    to.synchronize_server(&server).await?;
    assert_eq!(to.conversations()[0].phase, Phase::Ready);
    to.direct(&key, Operation::Send("live".into())).await?;
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), left.recv()).await?,
        Some(Notification::Advanced)
    ));
    from.synchronize_server(&server).await?;
    from.synchronize_server(&server).await?;
    assert_eq!(from.conversations()[0].unread, 1);
    assert_eq!(from.conversations()[0].messages[0].body, "live");
    use cords_protocol::interactions::Action as Event;
    from.direct(&key, Operation::Draft("untouched composer".into()))
        .await?;
    to.direct(&key, Operation::Draft("other draft".into()))
        .await?;
    let target = from.conversations()[0].messages[0].message_id.clone();
    assert!(
        from.direct(
            &key,
            Operation::Interact(Event::Edit {
                target: target.clone(),
                text: "wrong".into()
            })
        )
        .await
        .is_err()
    );
    from.direct(
        &key,
        Operation::Interact(Event::Post {
            text: "reply".into(),
            reply: Some(target.clone()),
            mention: None,
        }),
    )
    .await?;
    from.direct(
        &key,
        Operation::Interact(Event::Reaction {
            target: target.clone(),
            emoji: "👍".into(),
            active: true,
        }),
    )
    .await?;
    to.direct(
        &key,
        Operation::Interact(Event::Edit {
            target,
            text: "edited".into(),
        }),
    )
    .await?;
    from.refresh_direct().await?;
    let rows = from.conversations()[0].posts(&from.status().account_id);
    assert_eq!(from.conversations()[0].draft, "untouched composer");
    assert_eq!(to.conversations()[0].draft, "other draft");
    assert_eq!(rows.len(), 2);
    assert!(rows[0].edited);
    assert_eq!(rows[0].message.body, "edited");
    assert_eq!(rows[0].reactions, vec![("👍".to_string(), 1, true)]);
    assert_eq!(rows[1].reply, "edited");
    assert_eq!(from.conversations()[0].unread, 1);
    while right.try_recv().is_ok() {}
    from.direct(&key, Operation::Block).await?;
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), right.recv()).await?,
        Some(Notification::Advanced)
    ));
    to.synchronize_server(&server).await?;
    assert_eq!(to.conversations()[0].phase, Phase::Closed);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), unrelated.recv())
            .await
            .is_err()
    );
    a.abort();
    b.abort();
    guard.abort();
    Ok(())
}

// Real account and device signatures, courier admission and OpenMLS. Commits
// below are delivered by the test, without enabling a sibling HTTP endpoint.
#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn direct_device_epochs() -> Result<()> {
    use cords_client_core::client::direct::roster::Roster;
    use cords_crypto::conversation::Processed;
    use cords_protocol::{
        direct::{Endpoint, Scope},
        messaging::DeviceRevocation,
    };
    fn sibling(
        parent: &Identity,
        generation: u64,
        previous: String,
    ) -> Result<(Contact, ConversationCrypto, ed25519_dalek::SigningKey)> {
        let key = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
        let mut cert = parent.authorization.value.clone();
        cert.device_id = id();
        cert.generation = generation;
        cert.previous_record_hash = Some(previous);
        cert.device_public_key = encode(key.verifying_key().to_bytes());
        let crypto = ConversationCrypto::new(cert.device_id.clone())?;
        let authorization = parent.sign_root(cert)?;
        let mls_binding = cords_identity::sign(
            &key,
            cords_protocol::messaging::MlsBinding {
                version: 1,
                account_id: authorization.value.account_id.clone(),
                device_id: authorization.value.device_id.clone(),
                authorization_hash: hash(canonical(&authorization)?),
                mls_public_key: encode(crypto.public_key()),
            },
        )?;
        Ok((
            Contact {
                authorization,
                mls_binding,
                user_card: None,
            },
            crypto,
            key,
        ))
    }
    let (s, _dir, code) = fixture_with_state(false).await?;
    activate_candidate(&s).await?;
    let alice = Identity::generate(now()?)?;
    let bob = Identity::generate(now()?)?;
    let a = ConversationCrypto::new(alice.authorization.value.device_id.clone())?;
    let b = ConversationCrypto::new(bob.authorization.value.device_id.clone())?;
    let ca = alice.contact(&a.public_key())?;
    let cb = bob.contact(&b.public_key())?;
    let _owner = claim_ownership(
        State(s.clone()),
        Json(ownership_request(&s, &alice, ca.clone(), &code).await?),
    )
    .await?;
    let _peer = join(&s, &bob, cb.clone()).await?;
    let scope = Scope {
        id: id(),
        server: s.0.identity.server_id(),
        first: Endpoint::from_contact(&ca)?,
        second: Endpoint::from_contact(&cb)?,
    };
    let group = scope.group();
    let g = &group;
    let roster = Roster::pair(&scope, &[ca, cb], now()?)?;
    a.create(g)?;
    let initial = a.add(g, &b.key_package()?)?;
    b.join(g, &initial.welcome)?;
    a.merge_pending(g)?;
    roster.verify(&a, now()?)?;
    let early = a.encrypt(g, b"before siblings")?;
    let _ = b.process(g, &early)?;

    let (left, l, lk) = sibling(&alice, 2, hash(canonical(&alice.authorization)?))?;
    let (right, r, rk) = sibling(&bob, 2, hash(canonical(&bob.authorization)?))?;
    let (ls, rs) = tokio::join!(
        sibling_session(&s, &left, &lk),
        sibling_session(&s, &right, &rk)
    );
    // Session validation is deliberately permit-limited. Retry only the
    // definitive busy response with a new challenge once the winner finished.
    let _left = match ls {
        Err(e)
            if e.downcast_ref::<ApiError>()
                .is_some_and(|e| e.1 == "CORDS_PROFILE_BUSY") =>
        {
            sibling_session(&s, &left, &lk).await?
        }
        result => result?,
    };
    let right_session = match rs {
        Err(e)
            if e.downcast_ref::<ApiError>()
                .is_some_and(|e| e.1 == "CORDS_PROFILE_BUSY") =>
        {
            sibling_session(&s, &right, &rk).await?
        }
        result => result?,
    };
    let lp = l.key_package()?;
    let rp = r.key_package()?;
    assert!(roster.adding(&left, &rp, now()?).is_err());
    let mut substituted = left.clone();
    substituted.authorization.value.generation += 1;
    assert!(roster.adding(&substituted, &lp, now()?).is_err());
    let first = roster.adding(&left, &lp, now()?)?;
    let competing = roster.adding(&right, &rp, now()?)?;
    let add = a.add(g, &lp)?;
    let stale = b.add(g, &rp)?;
    // Model a definitive loss of the simultaneous reservation. Retry with
    // a fresh package after accepting the other sibling's commit.
    b.discard_rejected_commit(g)?;
    a.merge_pending(g)?;
    assert!(matches!(b.process(g, &add.commit)?, Processed::Commit));
    assert!(competing.verify(&b, now()?).is_err());
    assert!(a.process(g, &stale.commit).is_err());
    l.join(g, &add.welcome)?;
    assert!(l.process(g, &early).is_err());
    first.verify(&l, now()?)?;
    let offline = l.snapshot()?;
    drop(l);
    let rp = r.key_package()?;
    let both = first.adding(&right, &rp, now()?)?;
    let add = b.add(g, &rp)?;
    b.merge_pending(g)?;
    a.process(g, &add.commit)?;
    r.join(g, &add.welcome)?;
    let l = ConversationCrypto::restore(&offline)?;
    l.process(g, &add.commit)?;
    for c in [&a, &b, &l, &r] {
        both.verify(c, now()?)?;
    }
    let left_post = l.encrypt(g, b"from left")?;
    let right_post = r.encrypt(g, b"from right")?;
    for c in [&a, &b] {
        assert!(
            matches!(c.process(g,&right_post)?,Processed::Application{device_id,plaintext}
            if device_id==right.authorization.value.device_id && plaintext.as_slice()==b"from right")
        );
        assert!(
            matches!(c.process(g,&left_post)?,Processed::Application{device_id,plaintext}
            if device_id==left.authorization.value.device_id && plaintext.as_slice()==b"from left")
        );
    }
    l.process(g, &right_post)?;
    r.process(g, &left_post)?;
    let revoked = bob.sign_root(DeviceRevocation {
        version: 1,
        account_id: right.authorization.value.account_id.clone(),
        revoked_device_id: right.authorization.value.device_id.clone(),
        generation: 3,
        issued_at: now()?,
        previous_state_hash: hash(canonical(&right.authorization)?),
    })?;
    assert!(
        both.removing(&alice.sign_root(revoked.value.clone())?, now()?)
            .is_err()
    );
    let excluded = both.removing(&revoked, now()?)?;
    let _ = lifecycle::revoke(
        State(s.clone()),
        Json(cords_protocol::messaging::RevocationRequest {
            record: revoked.clone(),
            idempotency_key: id(),
        }),
    )
    .await?;
    assert!(
        s.authenticate_token(&right_session.token, "channel.read")
            .await
            .is_err()
    );
    let remove = b.remove(g, &right.authorization.value.device_id)?;
    b.merge_pending(g)?;
    a.process(g, &remove)?;
    l.process(g, &remove)?;
    for c in [&a, &b, &l] {
        excluded.verify(c, now()?)?;
    }
    assert!(excluded.adding(&right, &rp, now()?).is_err());
    let after = b.encrypt(g, b"after removal")?;
    assert!(r.process(g, &after).is_err());
    a.process(g, &after)?;
    l.process(g, &after)?;
    let (fresh, f, fk) = sibling(&bob, 4, hash(canonical(&revoked)?))?;
    let _fresh = sibling_session(&s, &fresh, &fk).await?;
    let fp = f.key_package()?;
    let final_roster = excluded.adding(&fresh, &fp, now()?)?;
    let last = b.add(g, &fp)?;
    b.merge_pending(g)?;
    a.process(g, &last.commit)?;
    l.process(g, &last.commit)?;
    f.join(g, &last.welcome)?;
    assert!(f.process(g, &after).is_err());
    for c in [&a, &b, &l, &f] {
        final_roster.verify(c, now()?)?;
    }
    let future = a.encrypt(g, b"future")?;
    assert!(r.process(g, &future).is_err());
    assert!(
        matches!(f.process(g,&future)?,Processed::Application{plaintext,..} if plaintext.as_slice()==b"future")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn direct_request_budget_and_revocation() -> Result<()> {
    use crate::messaging::direct::{append, heads, read};
    use cords_protocol::direct::{Action, Endpoint, Frame, Scope};
    let (s, _dir, code) = fixture_with_state(false).await?;
    activate_candidate(&s).await?;
    let (owner_id, owner_contact) = identity()?;
    let owner = claim_ownership(
        State(s.clone()),
        Json(ownership_request(&s, &owner_id, owner_contact.clone(), &code).await?),
    )
    .await?
    .0;
    let mut members = Vec::new();
    for _ in 0..5 {
        let (user, contact) = identity()?;
        let member = join(&s, &user, contact.clone()).await?;
        let scope = Scope {
            id: id(),
            server: s.0.identity.server_id(),
            first: Endpoint::from_contact(&contact)?,
            second: Endpoint::from_contact(&owner_contact)?,
        };
        let request = user.sign_device(Frame {
            sender: scope.first.device.clone(),
            scope,
            previous: String::new(),
            action: Action::Request,
        })?;
        members.push((user, member, request));
    }
    let submit = |h, r| append(State(s.clone()), h, Json(r));
    for (_, member, r) in &members[..4] {
        let _ = submit(headers(member)?, r.clone()).await?;
    }
    let (_, fifth, request) = &members[4];
    assert!(submit(headers(fifth)?, request.clone()).await.is_err());
    assert_eq!(heads(State(s.clone()), headers(&owner)?).await?.0.len(), 4);
    // Decline is always possible and frees one unanswered-request slot.
    let first = &members[0].2;
    let decline = owner_id.sign_device(Frame {
        scope: first.value.scope.clone(),
        sender: first.value.scope.second.device.clone(),
        previous: hash(canonical(first)?),
        action: Action::Close,
    })?;
    let _ = submit(headers(&owner)?, decline).await?;
    let _ = submit(headers(fifth)?, request.clone()).await?;
    let id5 = request.value.scope.id.clone();
    let _ = lifecycle::revoke(
        State(s.clone()),
        Json(cords_protocol::messaging::RevocationRequest {
            record: members[4].0.revoke(now()?)?,
            idempotency_key: id(),
        }),
    )
    .await?;
    assert!(submit(headers(fifth)?, request.clone()).await.is_err());
    assert!(
        read(State(s.clone()), headers(&owner)?, axum::extract::Path(id5))
            .await
            .is_err()
    );
    remove_default_permission(&s, &owner, Permission::ViewServer).await?;
    assert!(
        heads(State(s.clone()), headers(&members[1].1)?)
            .await
            .is_err()
    );
    assert!(
        heads(State(s.clone()), headers(&owner)?)
            .await?
            .0
            .is_empty()
    );
    assert!(
        submit(headers(&members[1].1)?, members[1].2.clone())
            .await
            .is_err()
    );
    Ok(())
}

#[test]
#[ignore = "requires private PostgreSQL and TLS"]
fn direct_linked_network() -> Result<()> {
    desktop_stack(|| run_linked(false))
}
#[test]
#[ignore = "requires private PostgreSQL and TLS"]
fn direct_unanimous() -> Result<()> {
    desktop_stack(|| run_linked(true))
}
async fn run_linked(migrate: bool) -> Result<()> {
    use cords_client_core::client::direct::{Operation, Phase};
    let (service, directory, code) = fixture_with_state(false).await?;
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(directory.path().join("blobs"))?,
    );
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    use std::sync::atomic::Ordering::SeqCst;
    let probe = Arc::new(DirectProbe::default());
    let tls = traced_fixture(
        &service,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        None,
        Some(probe.clone()),
        false,
    )
    .await?;
    let ca = directory.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let owner_registry =
        AccountRegistry::open(&directory.path().join("a"), &migrations, Some(&ca)).await?;
    let peer_registry =
        AccountRegistry::open(&directory.path().join("b"), &migrations, Some(&ca)).await?;
    let password = "Synthetic message events only 8744!";
    let mut owner = owner_registry.create("Author", password, false).await?;
    let mut peer = peer_registry.create("Reader", password, false).await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    peer.trust(&tls.origin).await?;
    peer.authenticate().await?;

    let sender = owner.status().account_id;
    let target = peer.status().account_id;
    owner.synchronize().await?;
    peer.synchronize().await?;
    assert!(owner.supports_direct() && peer.supports_direct());
    assert!(owner.request_direct(&sender).await.is_err());
    let key = owner.request_direct(&target).await?;
    assert!(
        owner
            .direct(&key, Operation::Send("early".into()))
            .await
            .is_err()
    );
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].phase, Phase::Incoming);
    assert!(peer.conversations()[0].messages.is_empty());
    peer.direct(&key, Operation::Accept).await?;
    owner.refresh_direct().await?;
    owner.direct(&key, Operation::Establish).await?;

    use cords_identity::Enrollment;
    peer.refresh_direct().await?;
    owner
        .direct(&key, Operation::Send("before admission".into()))
        .await?;
    let linked_registry =
        AccountRegistry::open(&directory.path().join("linked"), &migrations, Some(&ca)).await?;
    let enroll = Enrollment::generate();
    let cert = peer.certify_device(&enroll.public_key()).await?;
    let device = cert.value.device_id.clone();
    assert!(
        Enrollment::generate()
            .finish(&target, cert.clone(), now()?)
            .is_err()
    );
    let identity = enroll.finish(&target, cert, now()?)?;
    assert!(!identity.holds_root() && identity.revoke(now()?).is_err());
    let mut linked = linked_registry
        .link_device("Linked", password, identity)
        .await?;
    linked.trust(&tls.origin).await?;
    linked.authenticate().await?;
    linked.synchronize().await?;
    assert!(linked.conversations().is_empty());
    owner
        .direct(&key, Operation::Send("while awaiting inclusion".into()))
        .await?;
    let package = linked.offer_direct_device(&key).await?;
    // Preserve the other account's competing proposal through an outage.
    let left = Enrollment::generate();
    let left_cert = owner.certify_device(&left.public_key()).await?;
    let mut sibling = AccountRegistry::open(&directory.path().join("left"), &migrations, Some(&ca))
        .await?
        .link_device("Left", password, left.finish(&sender, left_cert, now()?)?)
        .await?;
    sibling.trust(&tls.origin).await?;
    sibling.authenticate().await?;
    sibling.synchronize().await?;
    let pool = service.0.store.pool();
    sqlx::raw_sql("CREATE FUNCTION pending_add() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'outage'; END $$;
        CREATE TRIGGER pending_add BEFORE UPDATE ON direct_pairs FOR EACH ROW EXECUTE FUNCTION pending_add()").execute(pool).await?;
    assert!(
        owner
            .direct(
                &key,
                Operation::AddDevice(Box::new(sibling.offer_direct_device(&key).await?))
            )
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].phase, Phase::Pending);
    owner.shutdown().await;
    sqlx::raw_sql("DROP TRIGGER pending_add ON direct_pairs")
        .execute(pool)
        .await?;
    let (guard, mut inbox) = linked.notifications().await?;
    probe.drop_ack.store(true, SeqCst);
    assert!(
        peer.direct(&key, Operation::AddDevice(Box::new(package)))
            .await
            .is_err()
    );
    assert_eq!(peer.conversations()[0].phase, Phase::Pending);
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(4), inbox.recv()).await?,
        Some(cords_client_core::client::Notification::Advanced)
    ));
    drop(guard);
    peer.shutdown().await;
    let mut peer = peer_registry.unlock(&target, password).await?;
    peer.direct(&key, Operation::Retry).await?;
    let mut owner = owner_registry.unlock(&sender, password).await?;
    assert!(owner.direct(&key, Operation::Retry).await.is_err());
    owner.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].phase, Phase::Ready);
    owner
        .direct(
            &key,
            Operation::AddDevice(Box::new(sibling.offer_direct_device(&key).await?)),
        )
        .await?;
    sibling.refresh_direct().await?;
    assert_eq!(sibling.conversations()[0].devices.len(), 4);
    assert!(sibling.conversations()[0].messages.is_empty());
    linked.shutdown().await;
    let mut linked = linked_registry.unlock(&target, password).await?;
    linked.refresh_direct().await?;
    assert_eq!(linked.conversations()[0].messages.len(), 0);
    assert!(
        linked
            .certify_device(&Enrollment::generate().public_key())
            .await
            .is_err()
    );
    let (a, b) = tokio::join!(
        peer.direct(&key, Operation::Send("anchor".into())),
        linked.direct(&key, Operation::Send("sibling".into()))
    );
    a?;
    b?;
    owner.refresh_direct().await?;
    assert_eq!(owner.conversations()[0].messages.len(), 4);
    sibling.refresh_direct().await?;
    assert_eq!(sibling.conversations()[0].messages.len(), 2);
    linked.refresh_direct().await?;
    assert_eq!(linked.conversations()[0].messages.len(), 2);
    if migrate {
        let mut replacement = linked;
        return Box::pin(async {
            let home = owner.status().server_id;
            for client in [&mut peer, &mut replacement, &mut sibling] {
                client.refresh_direct().await?;
            }
            for attempt in 0_usize..4 {
                let turn = attempt.saturating_sub(1);
                eprintln!("handoff attempt {}", attempt + 1);
                let (next, state, claim) = fixture_with_state(false).await?;
                let next = next.with_attachment_blobs(
                    crate::attachment_blobs::LocalAttachmentBlobs::new(state.path().join("blobs"))?,
                );
                activate_candidate(&next).await?;
                let receipt = Arc::new(DirectProbe::default());
                let remote = traced_fixture(
                    &next,
                    certificate.cert.der().to_vec(),
                    certificate.signing_key.serialize_der(),
                    "127.0.0.1:0",
                    None,
                    Some(receipt.clone()),
                    false,
                )
                .await?;
                owner.trust(&remote.origin).await?;
                owner.claim_ownership(&claim).await?;
                for client in [&mut peer, &mut sibling] {
                    client.trust(&remote.origin).await?;
                    client.authenticate().await?;
                    client.synchronize().await?;
                }
                owner.synchronize().await?;
                assert!(owner.direct(&key, Operation::Move).await.is_err());
                replacement.trust(&remote.origin).await?;
                replacement.authenticate().await?;
                replacement.synchronize().await?;
                assert!(peer.direct(&key, Operation::Move).await.is_err());
                let faults = std::env::var_os("CORDS_DIRECT_CRASH_MATRIX").is_some();
                if faults && attempt == 2 {
                    owner.shutdown().await;
                    crash_series(directory.path(), "a", "open").await?;
                    owner = owner_registry.unlock(&sender, password).await?;
                    peer.shutdown().await;
                    crash_series(directory.path(), "b", "vote").await?;
                    peer = peer_registry.unlock(&target, password).await?;
                } else {
                    owner.direct(&key, Operation::Move).await?;
                    if attempt == 0 {
                        // Both accounts can authenticate elsewhere. Neither can establish
                        // a competing proposal while the first opening is unresolved.
                        let chosen = owner.status().server_id;
                        let (other, _state, claim) = fixture_with_state(false).await?;
                        activate_candidate(&other).await?;
                        let alternative = https_fixture(&other, &certificate).await?;
                        owner.trust(&alternative.origin).await?;
                        owner.claim_ownership(&claim).await?;
                        for client in [&mut peer, &mut sibling, &mut replacement] {
                            client.trust(&alternative.origin).await?;
                            client.authenticate().await?;
                            client.synchronize().await?;
                        }
                        owner.synchronize().await?;
                        assert!(owner.direct(&key, Operation::Move).await.is_err());
                        assert!(peer.direct(&key, Operation::Move).await.is_err());
                        assert_eq!(owner.conversations()[0].server, chosen);
                        assert_eq!(peer.conversations()[0].server, home);
                        let alternatives: i64 =
                            sqlx::query_scalar("SELECT count(*) FROM direct_pairs")
                                .fetch_one(other.0.store.pool())
                                .await?;
                        assert_eq!(alternatives, 0);
                        for client in [&mut owner, &mut peer, &mut sibling, &mut replacement] {
                            client.select_server(&chosen).await?;
                        }
                        receipt.drop_ack.store(true, SeqCst);
                        assert!(peer.direct(&key, Operation::Move).await.is_err());
                        receipt.offline.store(true, SeqCst);
                        peer.shutdown().await;
                        peer = peer_registry.unlock(&target, password).await?;
                        for _ in 0..3 {
                            assert!(peer.direct(&key, Operation::Retry).await.is_err());
                            assert!(
                                peer.direct(&key, Operation::Send("no fallback".into()))
                                    .await
                                    .is_err()
                            );
                            assert_eq!(peer.conversations()[0].phase, Phase::Pending);
                        }
                        receipt.offline.store(false, SeqCst);
                        peer.direct(&key, Operation::Retry).await?;
                    } else {
                        peer.direct(&key, Operation::Move).await?;
                    }
                }
                sibling.direct(&key, Operation::Move).await?;
                assert!(owner.direct(&key, Operation::Activate).await.is_err());
                assert_eq!(owner.conversations()[0].votes, 3);
                assert_eq!(owner.conversations()[0].required, 4);
                if turn == 0 {
                    if attempt == 0 {
                        // The still-uncommitted voter accepted a later source post.
                        let dest = replacement.status().server_id;
                        replacement.select_server(&home).await?;
                        replacement
                            .direct(&key, Operation::Send("late at source".into()))
                            .await?;
                        replacement.select_server(&dest).await?;
                        assert!(replacement.direct(&key, Operation::Move).await.is_err());
                        assert_eq!(replacement.conversations()[0].server, home);
                    } else {
                        replacement.direct(&key, Operation::Move).await?;
                        owner.refresh_direct().await?;
                        assert!(owner.conversations()[0].can_activate);
                        // Simulate loss of destination membership after the fourth vote.
                        let changed = sqlx::query(
                            "UPDATE memberships SET active=false WHERE device_id=$1 AND active",
                        )
                        .bind(&device)
                        .execute(next.0.store.pool())
                        .await?
                        .rows_affected();
                        assert_eq!(changed, 1);
                        assert!(owner.direct(&key, Operation::Activate).await.is_err());
                        assert!(!matches!(owner.conversations()[0].phase, Phase::Ready));
                    }
                    if faults && attempt == 1 {
                        owner.shutdown().await;
                        crash_series(directory.path(), "a", "withdraw").await?;
                        owner = owner_registry.unlock(&sender, password).await?;
                    } else {
                        receipt.drop_ack.store(true, SeqCst);
                        assert!(owner.direct(&key, Operation::Withdraw).await.is_err());
                        owner.direct(&key, Operation::Retry).await?;
                    }
                    for client in [&mut owner, &mut peer, &mut sibling] {
                        client.refresh_direct().await?;
                        assert_eq!(client.conversations()[0].server, home);
                        assert!(client.direct(&key, Operation::Move).await.is_err());
                        client.select_server(&home).await?;
                    }
                    if attempt == 1 {
                        // Restoration only allows the formerly disconnected device
                        // to read the already signed abort. No new vote is cast.
                        sqlx::query("UPDATE memberships SET active=true WHERE device_id=$1")
                            .bind(&device)
                            .execute(next.0.store.pool())
                            .await?;
                        replacement.refresh_direct().await?;
                        assert_eq!(replacement.conversations()[0].server, home);
                    }
                    replacement.select_server(&home).await?;
                    owner
                        .direct(&key, Operation::Send("after withdrawal".into()))
                        .await?;
                    for client in [&mut peer, &mut sibling, &mut replacement] {
                        client.refresh_direct().await?;
                    }
                    continue;
                }
                replacement.direct(&key, Operation::Move).await?;
                if faults && attempt == 2 {
                    owner.shutdown().await;
                    crash_series(directory.path(), "a", "activate").await?;
                    owner = owner_registry.unlock(&sender, password).await?;
                } else {
                    owner.direct(&key, Operation::Activate).await?;
                }
                for client in [&mut peer, &mut sibling, &mut replacement] {
                    client.refresh_direct().await?;
                    assert_eq!(client.conversations()[0].phase, Phase::Ready);
                    assert_eq!(client.conversations()[0].devices.len(), 4);
                }
                let (a, b) = tokio::join!(
                    owner.direct(&key, Operation::Send("anchor migrated".into())),
                    sibling.direct(&key, Operation::Send("linked migrated".into()))
                );
                a?;
                b?;
                for client in [&mut owner, &mut peer, &mut sibling, &mut replacement] {
                    client.refresh_direct().await?;
                    assert_eq!(client.conversations()[0].moves, turn);
                    assert!(
                        client.conversations()[0]
                            .messages
                            .iter()
                            .any(|m| m.body == "linked migrated")
                    );
                }
                assert!(
                    !replacement.conversations()[0]
                        .messages
                        .iter()
                        .any(|m| m.body == "before admission")
                );
                if turn == 2 && std::env::var("CORDS_DIRECT_LOAD").as_deref() == Ok("1") {
                    Box::pin(load_segment(
                        &mut owner,
                        &mut sibling,
                        &mut peer,
                        &next,
                        &key,
                    ))
                    .await?;
                }
                if turn == 2 {
                    peer.direct(&key, Operation::RemoveDevice(device.clone()))
                        .await?;
                    assert!(replacement.refresh_direct().await.is_err());
                    owner.refresh_direct().await?;
                    owner
                        .direct(&key, Operation::Send("post-move exclusion".into()))
                        .await?;
                    sibling.refresh_direct().await?;
                    assert_eq!(sibling.conversations()[0].devices.len(), 3);
                    assert_eq!(
                        sibling.conversations()[0].messages.last().unwrap().body,
                        "post-move exclusion"
                    );
                    Box::pin(async {
                        let enroll = Enrollment::generate();
                        let cert = peer.certify_device(&enroll.public_key()).await?;
                        assert_eq!(cert.value.generation, 4);
                        let id = cert.value.device_id.clone();
                        let fresh = AccountRegistry::open(
                            &directory.path().join("fresh"),
                            &migrations,
                            Some(&ca),
                        )
                        .await?;
                        let mut added = fresh
                            .link_device("Fresh", password, enroll.finish(&target, cert, now()?)?)
                            .await?;
                        assert!(!added.root_present());
                        added.trust(&remote.origin).await?;
                        added.authenticate().await?;
                        added.synchronize().await?;
                        let evidence = peer.direct_evidence(&key)?;
                        let mut malformed: serde_json::Value = serde_json::from_str(&evidence)?;
                        malformed["past"][0]["frames"][0]["signature"] =
                            serde_json::json!("invalid");
                        assert!(
                            added
                                .offer_with_evidence(&malformed.to_string())
                                .await
                                .is_err()
                        );
                        malformed = serde_json::from_str(&evidence)?;
                        malformed["past"].as_array_mut().unwrap().remove(0);
                        assert!(
                            added
                                .offer_with_evidence(&malformed.to_string())
                                .await
                                .is_err()
                        );
                        let offer = added.offer_with_evidence(&evidence).await?;
                        let mut mismatch = serde_json::to_value(&offer)?;
                        mismatch["ancestry"] = serde_json::json!("tampered");
                        assert!(
                            peer.direct(
                                &key,
                                Operation::AddDevice(Box::new(serde_json::from_value(mismatch)?))
                            )
                            .await
                            .is_err()
                        );
                        added.shutdown().await;
                        peer.direct(&key, Operation::AddDevice(Box::new(offer)))
                            .await?;
                        let mut added = fresh.unlock(&target, password).await?;
                        added.refresh_direct().await?;
                        assert!(added.conversations()[0].messages.is_empty());
                        added
                            .direct(&key, Operation::Send("new leaf".into()))
                            .await?;
                        owner.refresh_direct().await?;
                        assert_eq!(
                            owner.conversations()[0].messages.last().unwrap().body,
                            "new leaf"
                        );
                        peer.direct(&key, Operation::RemoveDevice(id)).await?;
                        assert!(added.refresh_direct().await.is_err());
                        assert!(
                            added
                                .direct(&key, Operation::Send("removed".into()))
                                .await
                                .is_err()
                        );
                        peer.direct(&key, Operation::Send("new exclusion".into()))
                            .await?;
                        sibling.refresh_direct().await?;
                        assert_eq!(
                            sibling.conversations()[0].messages.last().unwrap().body,
                            "new exclusion"
                        );
                        Ok::<_, anyhow::Error>(())
                    })
                    .await?;
                }
            }
            Ok(())
        })
        .await;
    }

    peer.direct(&key, Operation::RemoveDevice(device)).await?;
    assert!(linked.refresh_direct().await.is_err());
    owner
        .direct(&key, Operation::Send("after exclusion".into()))
        .await?;
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].messages.len(), 5);
    let fresh = Enrollment::generate();
    let new_cert = peer.certify_device(&fresh.public_key()).await?;
    let mut replacement =
        AccountRegistry::open(&directory.path().join("new"), &migrations, Some(&ca))
            .await?
            .link_device("New", password, fresh.finish(&target, new_cert, now()?)?)
            .await?;
    replacement.trust(&tls.origin).await?;
    replacement.authenticate().await?;
    replacement.synchronize().await?;
    peer.direct(
        &key,
        Operation::AddDevice(Box::new(replacement.offer_direct_device(&key).await?)),
    )
    .await?;
    owner
        .direct(&key, Operation::Send("new epoch".into()))
        .await?;
    replacement.refresh_direct().await?;
    assert_eq!(replacement.conversations()[0].messages.len(), 1);
    assert_eq!(replacement.conversations()[0].messages[0].body, "new epoch");
    assert!(
        linked
            .direct(&key, Operation::Send("forbidden".into()))
            .await
            .is_err()
    );
    let route = key.parse()?;
    let reply = cords_protocol::interactions::Action::Post {
        text: "retained context".into(),
        reply: Some(owner.conversations()[0].messages[0].message_id.clone()),
        mention: Some(target.clone()),
    };
    owner
        .direct(&key, Operation::Amend(Some(reply.clone())))
        .await?;
    let bytes = vec![0x42; 300_001];
    let first = owner
        .stage_attachment(
            route,
            bytes.len() as u64,
            "sealed-sample.bin".into(),
            "application/octet-stream".into(),
            bytes.as_slice(),
        )
        .await?;
    let second = owner
        .stage_attachment(
            route,
            5,
            "next.txt".into(),
            "text/plain".into(),
            &b"other"[..],
        )
        .await?;
    owner
        .direct(&key, Operation::Draft("with files".into()))
        .await?;
    owner.shutdown().await;
    let mut owner = owner_registry.unlock(&sender, password).await?;
    assert_eq!(owner.conversations()[0].amendment, Some(&reply));
    assert_eq!(owner.attachment_drafts(route).await?.len(), 2);
    // Drop the actual transport future at a chunk boundary, as the desktop does.
    let interrupted = tokio::sync::Notify::new();
    let upload = owner.prepare_attachment_upload(route, &[first]).await?;
    tokio::select! {
        biased;
        () = interrupted.notified() => {},
        _ = upload.upload(|_,done,total| if done == 1 && done < total {interrupted.notify_one();}) => panic!("upload ran past cancellation"),
    }
    assert_eq!(owner.attachment_drafts(route).await?.len(), 2);
    let mut progress = 0;
    assert!(
        owner
            .resume_attachment_with_progress(first, |_, _| {
                progress += 1;
            })
            .await
            .is_ok()
    );
    assert!(progress > 0);
    let files = vec![
        owner.resume_attachment(first).await?,
        owner.resume_attachment(second).await?,
    ];
    probe.drop_ack.store(true, SeqCst);
    assert!(
        owner
            .direct(&key, Operation::Files("with files".into(), files))
            .await
            .is_err()
    );
    assert_eq!(owner.conversations()[0].phase, Phase::Pending);
    assert!(owner.attachment_drafts(route).await?.is_empty());
    owner.direct(&key, Operation::Retry).await?;
    assert!(owner.staged_attachment_ids().await?.is_empty());
    replacement.refresh_direct().await?;
    let msg = &replacement.conversations()[0].messages[1];
    assert_eq!(msg.attachments.len(), 2);
    let mut out = Vec::new();
    let mid = msg.message_id.clone();
    let download = replacement
        .prepare_attachment_download(&key, &mid, first)
        .await?;
    let mut partial = Vec::new();
    tokio::select! {
        biased;
        () = interrupted.notified() => {},
        _ = download.verify(&mut partial, |done,total| if done == 1 && done < total {interrupted.notify_one();}) => panic!("download ran past cancellation"),
    }
    assert!(!partial.is_empty() && partial.len() < bytes.len());
    drop(partial);
    replacement
        .prepare_attachment_download(&key, &mid, first)
        .await?
        .verify(&mut out, |_, _| {})
        .await?;
    assert_eq!(out, bytes);
    let mut other = Vec::new();
    replacement
        .prepare_attachment_download(&key, &mid, second)
        .await?
        .verify(&mut other, |_, _| {})
        .await?;
    assert_eq!(other, b"other");
    owner.direct(&key, Operation::Interact(reply)).await?;
    assert!(owner.conversations()[0].amendment.is_none());
    replacement.refresh_direct().await?;
    assert_eq!(replacement.conversations()[0].private_activity, "mention");
    assert!(
        replacement.conversations()[0]
            .posts(&target)
            .last()
            .is_some_and(|p| p.mentioned && p.reply.is_empty())
    );
    let frames: String = sqlx::query_scalar("SELECT frames FROM direct_pairs WHERE id=$1")
        .bind(&key)
        .fetch_one(service.0.store.pool())
        .await?;
    assert!(!frames.contains("sealed-sample") && !frames.contains("with files"));
    assert!(!frames.contains("before admission") && !frames.contains("after exclusion"));
    Ok(())
}

// Keep this optional. Real client ratchets, vault writes and wire verification
// dominate the loopback debug run. No credentials, paths or bodies in metrics.
async fn load_segment(
    left: &mut cords_client_core::client::Client,
    right: &mut cords_client_core::client::Client,
    offline: &mut cords_client_core::client::Client,
    server: &Service,
    key: &str,
) -> Result<()> {
    use cords_client_core::client::direct::Operation;
    use std::time::Instant;
    async fn send(
        client: &mut cords_client_core::client::Client,
        key: &str,
        file: bool,
    ) -> Result<u128> {
        let started = Instant::now();
        let op = if file {
            let bytes = vec![0x5a; 300001];
            let descriptor = client
                .upload_attachment(
                    key.parse()?,
                    bytes.len() as u64,
                    "load.bin".into(),
                    "application/octet-stream".into(),
                    bytes.as_slice(),
                )
                .await?;
            Operation::Files("burst".into(), vec![descriptor])
        } else {
            Operation::Send("burst".into())
        };
        client.direct(key, op).await?;
        Ok(started.elapsed().as_millis())
    }
    let pool = server.0.store.pool();
    let deadlocks = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT deadlocks FROM pg_stat_database WHERE datname=current_database()",
        )
        .fetch_one(pool)
    };
    let before = deadlocks().await?;
    let n = offline.conversations()[0].messages.len();
    let mut plain = Vec::new();
    let mut files = Vec::new();
    eprintln!("load begin");
    let started = Instant::now();
    for i in 0..20 {
        let file = i % 4 == 0;
        let (a, b) = tokio::join!(send(left, key, file), send(right, key, file));
        let bucket = if file { &mut files } else { &mut plain };
        bucket.extend([a?, b?]);
    }
    let elapsed = started.elapsed().as_millis();
    eprintln!("load committed");
    let at = Instant::now();
    offline.refresh_direct().await?;
    let catchup = at.elapsed().as_millis();
    eprintln!("load synchronized");
    let posts = offline.conversations()[0].messages[n..].to_vec();
    assert_eq!(posts.len(), 40);
    let mut received = 0;
    for m in posts {
        for attachment in m.attachments {
            let mut bytes = Vec::new();
            offline
                .prepare_attachment_download(key, &m.message_id, attachment.object_id)
                .await?
                .verify(&mut bytes, |_, _| {})
                .await?;
            assert_eq!(bytes, vec![0x5a; 300001]);
            received += 1;
        }
    }
    assert_eq!(received, 10);
    let size: i32 = sqlx::query_scalar("SELECT octet_length(frames) FROM direct_pairs WHERE id=$1")
        .bind(key)
        .fetch_one(pool)
        .await?;
    let delta = deadlocks().await? - before;
    for (kind, bucket) in [("text", &mut plain), ("files", &mut files)] {
        bucket.sort_unstable();
        eprintln!(
            "load {kind} n={} median_ms={} p95_ms={} max_ms={}",
            bucket.len(),
            bucket[bucket.len() / 2 - 1],
            bucket[(95 * bucket.len()).div_ceil(100) - 1],
            bucket[bucket.len() - 1]
        );
    }
    eprintln!(
        "load total_ms={elapsed} catchup_ms={catchup} frames_bytes={size} deadlocks={delta} downloads={received}"
    );
    assert_eq!(delta, 0);
    if std::env::var_os("CORDS_DIRECT_GROWTH").is_some() {
        let mut end_to_end = Vec::new();
        let mut send_times = Vec::new();
        for i in 0..20 {
            let at = Instant::now();
            let (a, b) = tokio::join!(send(left, key, false), send(right, key, false));
            send_times.extend([a?, b?]);
            offline.refresh_direct().await?;
            assert_eq!(offline.conversations()[0].messages.len(), n + 42 + 2 * i);
            end_to_end.push(at.elapsed().as_millis());
        }
        end_to_end.sort_unstable();
        send_times.sort_unstable();
        eprintln!(
            "growth posts=80 send_p50_ms={} send_p95_ms={} pair_delivery_p50_ms={} pair_delivery_p95_ms={} deadlocks={}",
            send_times[19],
            send_times[37],
            end_to_end[9],
            end_to_end[18],
            deadlocks().await? - before
        );
        assert_eq!(deadlocks().await?, before);
    }
    Ok(())
}

// Run each edge in a fresh process against the same vault. The previous
// worker has exited before the next one acquires the installation.
async fn crash_series(root: &std::path::Path, side: &str, operation: &str) -> Result<()> {
    for edge in ["before", "sealed", "ack", "installed"] {
        let mut child = std::process::Command::new(std::env::current_exe()?)
            .args(["direct_boundary_worker", "--ignored", "--nocapture"])
            .env_remove("CORDS_TEST_DATABASE_URL")
            .env_remove("CORDS_DIRECT_TIMING")
            .env("CORDS_BOUNDARY_PROFILE", root.join(side))
            .env("CORDS_BOUNDARY_ACTION", operation)
            .env("CORDS_TEST_CRASH_AT", format!("{edge}.direct"))
            .spawn()?;
        let start = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                anyhow::ensure!(
                    status.code() == Some(73),
                    "Unexpected exit {operation} {edge}: {status}"
                );
                eprintln!("exit 73 {operation} {edge}");
                break;
            }
            if start.elapsed().as_secs() > 45 {
                child.kill()?;
                child.wait()?;
                anyhow::bail!("Boundary child stalled")
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }
    Ok(())
}

#[test]
#[ignore = "owned process-loss helper for the direct fixture"]
fn direct_boundary_worker() -> Result<()> {
    let Some(path) = std::env::var_os("CORDS_BOUNDARY_PROFILE") else {
        return Ok(());
    };
    desktop_stack(move || async move {
        use cords_client_core::client::direct::{Operation, Phase};
        let profile = PathBuf::from(path);
        let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let ca = profile.parent().unwrap().join("ca.pem");
        let registry = AccountRegistry::open(&profile, &migrations, Some(&ca)).await?;
        let user = registry.list().await?.remove(0);
        let mut client = registry
            .unlock(&user.account_id, "Synthetic message events only 8744!")
            .await?;
        let key = client.conversations()[0].id.to_string();
        let action = std::env::var("CORDS_BOUNDARY_ACTION")?;
        let retry = matches!(
            std::env::var("CORDS_TEST_CRASH_AT")?.as_str(),
            "ack.direct" | "installed.direct"
        );
        assert_eq!(client.conversations()[0].phase == Phase::Pending, retry);
        let op = if retry {
            Operation::Retry
        } else {
            match action.as_str() {
                "activate" => Operation::Activate,
                "withdraw" => Operation::Withdraw,
                "open" | "vote" => Operation::Move,
                _ => anyhow::bail!("Unknown operation"),
            }
        };
        client.direct(&key, op).await?;
        anyhow::bail!("Crash boundary did not fire")
    })
}
