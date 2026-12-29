//! Disposable, independent account vaults. No service restarts or production credentials.
use super::*;

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and authenticated TLS"]
async fn direct_pair_tls() -> Result<()> {
    use cords_client_core::client::direct::{Operation, Phase};
    let (service, directory, code) = fixture_with_state(false).await?;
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
    probe.drop_ack.store(true, SeqCst);
    assert!(
        owner
            .direct(&key, Operation::Send("lost acknowledgement".into()))
            .await
            .is_err()
    );
    assert!(!probe.drop_ack.load(SeqCst));
    owner.direct(&key, Operation::Retry).await?;
    peer.refresh_direct().await?;
    assert_eq!(peer.conversations()[0].messages.len(), 3);
    peer.direct(&key, Operation::Read).await?;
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
    assert_eq!(peer.conversations()[0].messages.len(), 3);
    assert_eq!(peer.conversations()[0].unread, 0);
    assert!(peer.request_direct(&sender).await.is_err());
    peer.shutdown().await;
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
