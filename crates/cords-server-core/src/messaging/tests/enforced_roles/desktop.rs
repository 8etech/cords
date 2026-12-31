//! Local live acceptance. Only the packaged desktops open the two operator
//! vaults after setup. Never write credentials or message content to receipts.
use super::*;
use cords_client_core::accounts::AccountRegistry;
use cords_protocol::roles::ADMIN_ROLE;
use std::path::PathBuf;

#[path = "direct.rs"]
mod direct;

#[path = "website.rs"]
mod website;

#[tokio::test]
#[ignore = "manual packaged owner and administrator desktops; new private directory required"]
async fn packaged_admin_fixture() -> Result<()> {
    let root = PathBuf::from(std::env::var("CORDS_PACKAGED_ADMIN_FIXTURE")?);
    anyhow::ensure!(
        root.is_absolute() && !root.exists(),
        "expected a fresh fixture path"
    );
    std::fs::create_dir(&root)?;
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(root.join("blobs"))?,
    );
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let ca = root.join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let password = "Local admin desktop fixture 84136!";
    let mut owner = AccountRegistry::open(&root.join("owner"), &migrations, Some(&ca))
        .await?
        .create("Desktop owner", password, false)
        .await?;
    let mut admin = AccountRegistry::open(&root.join("admin"), &migrations, Some(&ca))
        .await?
        .create("Desktop administrator", password, false)
        .await?;
    let mut peer = AccountRegistry::open(&root.join("member"), &migrations, Some(&ca))
        .await?
        .create("Independent recipient", password, false)
        .await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    admin.trust(&tls.origin).await?;
    admin.authenticate().await?;
    peer.trust(&tls.origin).await?;
    peer.authenticate().await?;
    owner
        .change_role_policy(&request(
            0,
            RoleChange::AssignRole {
                account_id: admin.status().account_id,
                role_id: ADMIN_ROLE.into(),
            },
        ))
        .await?;
    let lobby = owner
        .create_channel_with_mode("Lobby", ConfidentialityMode::Public)
        .await?;
    peer.join_channel(&lobby).await?;
    admin.join_channel(&lobby).await?;
    let png = include_bytes!("../../../../../../bins/cords-client/qt/assets/128x128.png");
    let plain = b"Literal text: <img src='https://invalid.example/pixel'>";
    let mut files = Vec::new();
    for (name, bytes) in [
        ("badge.png", &png[..]),
        ("note.txt", &plain[..]),
        ("unsupported.bin", &b"\x00\xff"[..]),
    ] {
        files.push(
            peer.upload_attachment(
                lobby.parse()?,
                u64::try_from(bytes.len())?,
                name.into(),
                "application/octet-stream".into(),
                bytes,
            )
            .await?,
        );
    }
    peer.stage_send_with_attachments(&lobby, "Three verified files", files)
        .await?;
    peer.flush().await?;
    let movie = std::env::var_os("CORDS_TEST_INLINE_MP4");
    if let Some(path) = &movie {
        let bytes = std::fs::read(path)?;
        anyhow::ensure!(bytes.len() <= 1024 * 1024 && bytes.get(4..8) == Some(b"ftyp"));
        let file = peer
            .upload_attachment(
                lobby.parse()?,
                u64::try_from(bytes.len())?,
                "sample.mp4".into(),
                "video/mp4".into(),
                &bytes[..],
            )
            .await?;
        peer.stage_send_with_attachments(&lobby, "Video fixture https://example.org", vec![file])
            .await?;
        peer.flush().await?;
        if let Some(audio) = std::env::var_os("CORDS_TEST_INLINE_WAV") {
            let encrypted = owner.create_channel("Media lab").await?;
            peer.publish_key_package().await?;
            owner
                .add_member(&encrypted, &peer.status().device_id)
                .await?;
            peer.join_channel(&encrypted).await?;
            let wave = std::fs::read(audio)?;
            anyhow::ensure!(wave.starts_with(b"RIFF") && wave.len() <= 1024 * 1024);
            // A well-formed top-level free box expands the real video
            // beyond the automatic threshold without a codec dependency.
            let mut large = bytes;
            let padding = 9 * 1024 * 1024_u32;
            large.extend_from_slice(&padding.to_be_bytes());
            large.extend_from_slice(b"free");
            large.resize(large.len() + padding as usize - 8, 0);
            let mut uploads = Vec::new();
            for (name, mime, blob) in [
                ("photo.png", "image/png", &png[..]),
                ("silence.wav", "audio/wav", &wave[..]),
                ("large.mp4", "video/mp4", &large[..]),
            ] {
                uploads.push(
                    peer.upload_attachment(
                        encrypted.parse()?,
                        u64::try_from(blob.len())?,
                        name.into(),
                        mime.into(),
                        blob,
                    )
                    .await?,
                );
            }
            peer.stage_send_with_attachments(&encrypted, "Encrypted media lab", uploads)
                .await?;
            peer.flush().await?;
        }
    }
    if std::env::var_os("CORDS_TEST_ACTIVITY").is_some() {
        peer.members().await?;
        peer.stage_action(
            &lobby,
            cords_protocol::interactions::Action::Post {
                text: "Direct mention".into(),
                reply: None,
                mention: Some(owner.status().account_id),
            },
        )
        .await?;
        peer.flush().await?;
    }
    peer.publish_key_package().await?;
    admin.publish_key_package().await?;
    owner.synchronize().await?;
    admin.synchronize().await?;
    let owner_device = owner.status().device_id;
    let admin_device = admin.status().device_id;
    let member_device = peer.status().device_id;
    let ids = serde_json::json!({"fixture":"desktop-admin-v1","owner":owner.status().account_id,"admin":admin.status().account_id,
        "member":peer.status().account_id,"device":member_device});
    owner.shutdown().await;
    admin.shutdown().await;
    std::fs::write(root.join("ready.json"), serde_json::to_vec(&ids)?)?;
    let (mut socket, mut notices) = peer.notifications().await?;
    let mut sent = std::collections::BTreeSet::new();
    let mut order = 0;
    let pool = service.0.store.pool();
    let deadline = tokio::time::Instant::now() + Duration::from_mins(40);
    loop {
        anyhow::ensure!(
            tokio::time::Instant::now() < deadline,
            "desktop fixture timeout"
        );
        anyhow::ensure!(!tls.task.is_finished(), "fixture listener stopped");
        let inspect = root.join(format!("inspect-{order}"));
        let stop = root.join("stop").exists();
        let live = tokio::time::timeout(Duration::from_millis(400), notices.recv()).await;
        if live.is_err() && !inspect.exists() && !stop {
            continue;
        }
        let received = matches!(live, Ok(Some(_)));
        if matches!(live, Ok(None)) {
            socket.abort();
            (socket, notices) = peer.notifications().await?;
            println!("Member WSS renewed");
        }
        // An invalidation can arrive while an older list is being read.
        // Re-read permissions, never infer exclusion from a failed fetch.
        for attempt in 0..3 {
            match peer.synchronize().await {
                Ok(_) => break,
                Err(error)
                    if attempt < 2
                        && error
                            .downcast_ref::<cords_client_core::client::ApiFailure>()
                            .is_some_and(|failure| failure.code == "CORDS_PERMISSION_DENIED") =>
                {
                    println!("Member access changed during synchronization");
                }
                Err(error) => return Err(error.context("member synchronization")),
            }
        }
        let mut routes = Vec::new();
        for channel in peer.cached_channels() {
            let route = &channel.channel_id;
            if !channel.locally_archived && route != &lobby && sent.insert(route.clone()) {
                peer.send(route, "Independent member delivery")
                    .await
                    .map_err(|error| error.context("peer send"))?;
                peer.publish_key_package().await?;
            }
            let history = peer
                .history(route)
                .await
                .map_err(|error| error.context("peer history"))?;
            let window = peer.history_window(route, None, 100).await?;
            let projected = window.decorations.values().any(|d| {
                d.edited
                    && d.pinned
                    && d.reply.is_some()
                    && d.mention.as_ref() == Some(&peer.status().account_id)
                    && d.reactions
                        .iter()
                        .any(|(_, count, mine)| *count == 1 && !mine)
            });
            routes.push(serde_json::json!({"name":channel.name,"count":history.len(),
                    "projected":projected, "deleted":window.decorations.values().any(|d|d.deleted),
                    "reactions":window.decorations.values().map(|d|d.reactions.len()).sum::<usize>(),
                    "excluded":history.iter().any(|m|m.body == "Excluded epoch"),
                    "fresh":history.iter().any(|m|m.body == "Fresh enrollment"),
                    "owner_messages":history.iter().filter(|m|m.sender_device_id==owner_device).count(),
                    "admin_messages":history.iter().filter(|m|m.sender_device_id==admin_device).count(),
                    "attachments":history.iter().map(|m|m.attachments.len()).sum::<usize>()}));
        }
        let channels = sqlx::query_as::<_, (String, String, bool, bool, bool, i64, bool)>(
            "SELECT c.name, c.confidentiality_mode, c.creator=$1, c.creator=$2,
                c.retired, c.epoch, EXISTS(SELECT 1 FROM channel_members
                WHERE channel_id=c.id AND device_id=$3 AND active AND delivery_active)
             FROM channels c ORDER BY c.id",
        )
        .bind(&owner_device)
        .bind(&admin_device)
        .bind(&member_device)
        .fetch_all(pool)
        .await?;
        let operations = sqlx::query_scalar::<_, String>(
            "SELECT operation FROM role_policy_changes ORDER BY revision",
        )
        .fetch_all(pool)
        .await?;
        let receipt = serde_json::json!({"time":now()?,"wss":received,"member":routes,"channels":channels,"operations":operations});
        if received {
            println!("Live {receipt}");
        }
        let scratch = root.join("current.tmp");
        std::fs::write(&scratch, serde_json::to_vec(&receipt)?)?;
        std::fs::rename(&scratch, root.join("current.json"))?;
        if inspect.exists() || stop {
            std::fs::write(
                root.join(format!("receipt-{order}.json")),
                serde_json::to_vec_pretty(&receipt)?,
            )?;
            order += 1;
        }
        if stop {
            break;
        }
    }

    socket.abort();
    let purpose = std::fs::read_to_string(root.join("stop"))?;
    if matches!(purpose.trim(), "direct" | "direct-media") {
        let files: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM attachment_reservations WHERE direct_frame IS NOT NULL",
        )
        .fetch_one(pool)
        .await?;
        anyhow::ensure!(
            files
                == if purpose.trim() == "direct-media" {
                    4
                } else {
                    2
                },
            "Unexpected direct attachment count"
        );
        let wire: String = sqlx::query_scalar("SELECT frames FROM direct_pairs")
            .fetch_one(pool)
            .await?;
        anyhow::ensure!(
            !wire.contains("Direct file test")
                && !wire.contains("Private synthetic media")
                && !wire.contains("mature-silence.wav")
                && !wire.contains("synthetic-inline.mp4")
                && !wire.contains("note.txt")
                && !wire.contains("From linked device")
        );
    } else if purpose.trim() == "inline" {
        anyhow::ensure!(movie.is_some());
        if std::env::var_os("CORDS_TEST_INLINE_WAV").is_some() {
            let encrypted: String = sqlx::query_scalar("SELECT id FROM channels WHERE name='Media lab' AND confidentiality_mode='encrypted'")
                .fetch_one(pool).await?;
            let messages = peer.history(&encrypted).await?;
            anyhow::ensure!(messages.iter().any(|m| m.attachments.len() == 3));
        }
        let history = peer.history(&lobby).await?;
        anyhow::ensure!(history.iter().any(|m| {
            m.attachments
                .iter()
                .any(|file| file.filename == "sample.mp4")
        }));
        anyhow::ensure!(history.iter().any(|m| {
            m.attachments
                .iter()
                .any(|file| file.filename == "badge.png")
        }));
    } else if purpose.trim() == "clipboard" {
        let delivered = peer.history(&lobby).await?;
        let mut from_owner = delivered
            .iter()
            .filter(|m| m.sender_device_id == owner_device);
        let message = from_owner.next().context("missing clipboard delivery")?;
        anyhow::ensure!(from_owner.next().is_none(), "duplicate clipboard delivery");
        let files = &message.attachments;
        anyhow::ensure!(
            files.len() == 2
                && files.iter().any(|f| f.filename == "note.txt")
                && files
                    .iter()
                    .any(|f| f.filename.starts_with("pasted-") && f.filename.ends_with(".png")),
            "expected clipboard image and text in one message"
        );
    } else {
        let expected: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM channels WHERE creator=$1 AND confidentiality_mode='encrypted')
             AND EXISTS(SELECT 1 FROM channels WHERE creator=$2 AND confidentiality_mode='public')",
        )
        .bind(&owner_device)
        .bind(&admin_device)
        .fetch_one(pool)
        .await?;
        anyhow::ensure!(expected, "missing packaged channel creations");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and working TLS"]
async fn interactions_across_public_and_mls_history() -> Result<()> {
    use cords_protocol::interactions::Action;
    let (service, directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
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
    let who = peer.status().account_id;
    owner.members().await?;
    let public = owner
        .create_channel_with_mode("Posted", ConfidentialityMode::Public)
        .await?;
    peer.join_channel(&public).await?;
    let encrypted = owner.create_channel("Private").await?;
    peer.publish_key_package().await?;
    owner
        .add_member(&encrypted, &peer.status().device_id)
        .await?;
    peer.join_channel(&encrypted).await?;
    for route in [&public, &encrypted] {
        let target = owner.send(route, "original").await?;
        peer.synchronize().await?;
        let sid = peer.status().server_id;
        let mut original_search = peer.search_local(route, false, "Original", "", false, false)?;
        while original_search.scanning() {
            original_search.step(&peer, route).await?;
        }
        assert_eq!(original_search.hits(&peer, route).len(), 1);
        assert!(original_search.hits(&owner, route).is_empty());
        let initial = peer.channel_activity(&sid, route);
        assert_eq!(initial.unread, 1);
        assert_eq!(initial.first, target);
        assert_eq!(initial.mentions, 0);
        assert_eq!(owner.server_activity(&sid), (0, 0));
        assert!(
            peer.save_place(&owner.status().account_id, &sid, route, &target)
                .await
                .is_err()
        );
        peer.favorite_channel(&who, &sid, route, true).await?;
        peer.save_place(&who, &sid, route, &target).await?;
        let edit = Action::Edit {
            target: target.clone(),
            text: "corrected".into(),
        };
        let delete = Action::Delete {
            target: target.clone(),
        };
        assert!(peer.stage_action(route, edit.clone()).await.is_err());
        assert!(peer.stage_action(route, delete.clone()).await.is_err());
        let other = if route == &public {
            &encrypted
        } else {
            &public
        };
        assert!(owner.stage_action(other, edit.clone()).await.is_err());
        let reaction = |active| Action::Reaction {
            target: target.clone(),
            emoji: "👍".into(),
            active,
        };
        peer.stage_action(route, reaction(true)).await?;
        peer.flush().await?;
        let pin = |active| Action::Pin {
            target: target.clone(),
            active,
        };
        owner.stage_action(route, pin(true)).await?;
        owner.flush().await?;
        owner.stage_action(route, edit).await?;
        owner.flush().await?;
        let reply = owner
            .stage_action(
                route,
                Action::Post {
                    text: "follow up".into(),
                    reply: Some(target.clone()),
                    mention: Some(who.clone()),
                },
            )
            .await?;
        // Lose the sending session between the durable handoff and first attempt.
        let author = owner.status().account_id;
        owner.shutdown().await;
        owner = owner_registry.unlock(&author, password).await?;
        owner.flush().await?;
        owner.flush().await?;
        peer.synchronize().await?;
        assert_eq!(
            peer.history(route)
                .await?
                .iter()
                .filter(|m| m.message_id == reply)
                .count(),
            1
        );
        peer.shutdown().await;
        peer = peer_registry.unlock(&who, password).await?;
        let view = peer.history_window(route, None, 2).await?;
        assert_eq!(view.messages.len(), 2);
        assert!(original_search.hits(&peer, route).is_empty());
        let mut pinned = peer.search_local(other, true, "CORRECTED", &author, true, false)?;
        while pinned.scanning() {
            pinned.step(&peer, other).await?;
        }
        let [hit] = pinned.hits(&peer, other) else {
            anyhow::bail!("Expected a single accessible edited pin")
        };
        assert_eq!(hit.route, *route);
        assert_eq!(hit.id, target);
        assert_eq!(hit.excerpt, "corrected");
        assert!(pinned.hits(&peer, route).is_empty());
        for (body, actor, matches) in [
            ("original", "", 0),
            ("corrected", &who, 0),
            ("follow up", &author, 1),
        ] {
            let mut find = peer.search_local(route, false, body, actor, false, false)?;
            while find.scanning() {
                find.step(&peer, route).await?;
            }
            assert_eq!(find.hits(&peer, route).len(), matches);
        }
        let activity = peer.channel_activity(&sid, route);
        assert_eq!(activity.unread, 2);
        assert_eq!(activity.first, target);
        assert_eq!(activity.saved, target);
        assert!(activity.favorite);
        assert!(!owner.channel_activity(&sid, route).favorite);
        assert_eq!(activity.mention, reply);
        assert_eq!(peer.server_activity(&sid), (2, 1));
        assert_eq!(peer.server_activity("foreign"), (0, 0));
        assert_eq!(peer.page_after(route, &target, 75).await?, reply);
        assert!(peer.mark_read(&author, &sid, route, &reply).await.is_err());
        assert!(
            peer.mark_read(&who, "foreign", route, &reply)
                .await
                .is_err()
        );
        assert_eq!(view.messages[0].body, "corrected");
        assert_eq!(view.messages[1].body, "follow up");
        assert_eq!(view.decorations[&reply].reply.as_ref(), Some(&target));
        assert_eq!(view.decorations[&reply].mention.as_ref(), Some(&who));
        let details = &view.decorations[&target];
        assert!(details.edited && details.pinned);
        assert_eq!(details.reactions, vec![("👍".to_owned(), 1, true)]);
        assert_eq!(peer.pinned_messages(route), vec![target.clone()]);
        let jump = peer.history_window(route, Some(&target), 1).await?;
        assert_eq!(jump.messages[0].message_id, target);
        assert!(jump.has_newer);
        peer.stage_action(route, reaction(false)).await?;
        peer.flush().await?;
        peer.stage_action(route, pin(false)).await?;
        peer.flush().await?;
        owner.synchronize().await?;
        let view = owner.history_window(route, None, 2).await?;
        assert!(view.decorations[&target].reactions.is_empty());
        assert!(owner.pinned_messages(route).is_empty());
        owner.stage_action(route, delete).await?;
        owner.flush().await?;
        peer.synchronize().await?;
        let view = peer.history_window(route, None, 2).await?;
        assert!(view.decorations[&target].deleted);
        assert!(pinned.hits(&peer, other).is_empty());
        let mut removed = peer.search_local(other, true, "corrected", "", false, false)?;
        while removed.scanning() {
            removed.step(&peer, other).await?;
        }
        assert!(removed.hits(&peer, other).is_empty());
        assert_eq!(peer.channel_activity(&sid, route).first, reply);
        assert!(peer.channel_activity(&sid, route).saved.is_empty());
        assert!(peer.save_place(&who, &sid, route, &target).await.is_err());
        assert_eq!(peer.server_activity(&sid), (1, 1));
        peer.mark_read(&who, &sid, route, &reply).await?;
        peer.shutdown().await;
        peer = peer_registry.unlock(&who, password).await?;
        peer.synchronize().await?;
        assert_eq!(peer.server_activity(&sid), (0, 0));
        assert_eq!(view.messages[0].body, "Message deleted");
        assert!(peer.stage_action(route, pin(true)).await.is_err());
        println!(
            "Verified {} actions and restart",
            if route == &public { "public" } else { "MLS" }
        );
    }
    peer.shutdown().await;
    owner.shutdown().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and authenticated TLS"]
async fn display_order_and_private_activity() -> Result<()> {
    use cords_protocol::organization::{Change, Edit};
    let (service, directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    assert!(service.0.store.require_action_readers(true).await?);
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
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

    owner.members().await?;
    let public = owner
        .create_channel_with_mode("Posted", ConfidentialityMode::Public)
        .await?;
    peer.join_channel(&public).await?;
    let encrypted = owner.create_channel("Private").await?;

    owner.synchronize().await?;
    peer.synchronize().await?;
    let change = |revision, change| Edit { revision, change };
    let create = change(
        0,
        Change::Create {
            name: "Workshop".into(),
        },
    );
    assert!(peer.organize(create.clone()).await.is_err());
    let (_subscription, mut updates) = peer.notifications().await?;
    owner.organize(create).await?;
    tokio::time::timeout(Duration::from_secs(10), updates.recv())
        .await?
        .ok_or_else(|| anyhow::anyhow!("no layout update"))?;
    let group = owner.layout().unwrap().groups[0].id.clone();
    let mv = |route: &str| Change::Move {
        route: route.into(),
        group: Some(group.clone()),
        before: None,
    };
    owner.organize(change(1, mv(&encrypted))).await?;
    peer.synchronize().await?;
    assert!(peer.layout().unwrap().groups.is_empty());
    owner.organize(change(2, mv(&public))).await?;
    peer.synchronize().await?;
    assert_eq!(
        peer.layout().unwrap().groups[0].routes,
        vec![public.clone()]
    );
    peer.collapse(group.clone(), true).await?;
    assert!(!owner.collapsed(&group));
    let peer_id = peer.status().account_id;
    peer.shutdown().await;
    let mut peer = peer_registry.unlock(&peer_id, password).await?;
    assert!(peer.collapsed(&group));
    peer.publish_key_package().await?;
    owner
        .add_member(&encrypted, &peer.status().device_id)
        .await?;
    peer.join_channel(&encrypted).await?;
    let epoch = peer
        .cached_channels()
        .into_iter()
        .find(|c| c.channel_id == encrypted)
        .unwrap()
        .epoch;
    owner
        .organize(change(
            3,
            Change::Move {
                route: public.clone(),
                group: Some(group.clone()),
                before: Some(encrypted.clone()),
            },
        ))
        .await?;
    owner
        .organize(change(
            4,
            Change::Rename {
                group: group.clone(),
                name: "Lab".into(),
            },
        ))
        .await?;
    peer.synchronize().await?;
    assert_eq!(
        peer.layout().unwrap().groups[0].routes,
        vec![public.clone(), encrypted.clone()]
    );
    assert_eq!(peer.layout().unwrap().groups[0].name, "Lab");
    owner
        .organize(change(
            5,
            Change::Remove {
                group: group.clone(),
            },
        ))
        .await?;
    peer.synchronize().await?;
    assert_eq!(
        peer.layout().unwrap().loose,
        vec![public.clone(), encrypted.clone()]
    );
    assert!(!peer.collapsed(&group));
    assert_eq!(
        peer.cached_channels()
            .into_iter()
            .find(|c| c.channel_id == encrypted)
            .unwrap()
            .epoch,
        epoch
    );
    owner.send(&encrypted, "After reorganization").await?;
    peer.synchronize().await?;
    assert!(
        peer.history(&encrypted)
            .await?
            .iter()
            .any(|m| m.body == "After reorganization")
    );
    let mut admin =
        AccountRegistry::open(&directory.path().join("manager"), &migrations, Some(&ca))
            .await?
            .create("Manager", password, false)
            .await?;
    admin.trust(&tls.origin).await?;
    admin.authenticate().await?;
    owner
        .change_role_policy(&request(
            0,
            RoleChange::AssignRole {
                account_id: admin.status().account_id,
                role_id: ADMIN_ROLE.into(),
            },
        ))
        .await?;
    admin.synchronize().await?;
    owner.synchronize().await?;
    assert!(admin.layout().unwrap().manage);
    let (a, b) = tokio::join!(
        owner.organize(change(6, Change::Create { name: "A".into() })),
        admin.organize(change(6, Change::Create { name: "B".into() }))
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(owner.layout().unwrap().revision, 7);
    assert_eq!(
        owner.layout().unwrap().groups,
        admin.layout().unwrap().groups
    );
    assert_eq!(admin.layout().unwrap().revision, 7);
    peer.synchronize().await?;
    use cords_client_core::client::signals::Link;
    let mut left = Link::default();
    let mut right = Link::default();
    let sid = peer.status().server_id;
    let author = owner.status().account_id;
    assert!(!owner.shares_availability() && !owner.shares_typing(&public));
    assert!(owner.share_activity(Some(&encrypted), true).await.is_err());
    for client in [&mut owner, &mut peer] {
        client.share_activity(None, true).await?;
        client.share_activity(Some(&public), true).await?;
    }
    owner.maintain_activity(&mut left, &public);
    peer.maintain_activity(&mut right, &public);
    macro_rules! eventually {
        ($condition:expr) => {
            tokio::time::timeout(Duration::from_secs(14), async {
                while !($condition) {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await
            .map_err(|_| anyhow::anyhow!("activity timeout at line {}", line!()))?;
        };
    }
    eventually!(
        left.view(&author, &sid, &public).ready
            && right
                .view(&peer_id, &sid, &public)
                .available
                .contains(&author)
    );
    left.input(&public, true);
    eventually!(right.view(&peer_id, &sid, &public).typing.contains(&author));
    assert!(right.view(&peer_id, "other", &public).available.is_empty());
    assert!(right.view(&author, &sid, &public).available.is_empty());
    assert!(right.view(&peer_id, &sid, &encrypted).typing.is_empty());
    eventually!(right.view(&peer_id, &sid, &public).typing.is_empty());
    left.input(&public, true);
    eventually!(right.view(&peer_id, &sid, &public).typing.contains(&author));
    left.input(&public, false);
    eventually!(right.view(&peer_id, &sid, &public).typing.is_empty());
    left.clear();
    eventually!(
        !right
            .view(&peer_id, &sid, &public)
            .available
            .contains(&author)
    );
    owner.maintain_activity(&mut left, &public);
    eventually!(
        right
            .view(&peer_id, &sid, &public)
            .available
            .contains(&author)
    );
    assert!(right.view(&peer_id, &sid, &public).typing.is_empty());
    // Revoke send authority while a real peer is typing. Wait for
    // invalidation of both live sessions, not just the typing timeout.
    right.input(&public, true);
    eventually!(left.view(&author, &sid, &public).typing.contains(&peer_id));
    owner
        .change_role_policy(&request(
            1,
            RoleChange::SetChannelOverride {
                channel_id: public.clone(),
                role_id: cords_protocol::roles::DEFAULT_ROLE.into(),
                rule: cords_protocol::roles::Override {
                    allow: [].into(),
                    deny: [Permission::SendMessages].into(),
                },
            },
        ))
        .await?;
    eventually!(
        !left.view(&author, &sid, &public).ready && !right.view(&peer_id, &sid, &public).ready
    );
    assert!(left.view(&author, &sid, &public).typing.is_empty());
    peer.synchronize().await?;
    assert!(!peer.typing_allowed(&public));
    assert!(!peer.shares_typing(&public));
    assert!(peer.shares_availability());
    owner
        .change_role_policy(&request(
            2,
            RoleChange::SetChannelOverride {
                channel_id: public.clone(),
                role_id: cords_protocol::roles::DEFAULT_ROLE.into(),
                rule: cords_protocol::roles::Override {
                    allow: [].into(),
                    deny: [].into(),
                },
            },
        ))
        .await?;
    peer.synchronize().await?;
    assert!(peer.typing_allowed(&public));
    assert!(!peer.shares_typing(&public));
    left.clear();
    right.clear();
    peer.maintain_activity(&mut right, &public);
    owner.maintain_activity(&mut left, &public);
    eventually!(
        right
            .view(&peer_id, &sid, &public)
            .available
            .contains(&author)
    );
    right.input(&public, true);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(left.view(&author, &sid, &public).ready);
    assert!(left.view(&author, &sid, &public).typing.is_empty());

    owner.share_activity(None, false).await?;
    owner.share_activity(Some(&public), false).await?;
    owner.maintain_activity(&mut left, &public);
    eventually!(
        !right
            .view(&peer_id, &sid, &public)
            .available
            .contains(&author)
    );
    right.clear();

    // Losing the last readable child hides the category from this device.
    // After access returns, keep the local collapse, never the old consent.
    let group = owner.layout().unwrap().groups[0].id.clone();
    owner
        .organize(change(
            7,
            Change::Move {
                route: public.clone(),
                group: Some(group.clone()),
                before: None,
            },
        ))
        .await?;
    peer.synchronize().await?;
    peer.collapse(group.clone(), true).await?;
    peer.share_activity(Some(&public), true).await?;
    for (revision, hidden) in [(3, true), (4, false)] {
        owner
            .change_role_policy(&request(
                revision,
                RoleChange::SetChannelOverride {
                    channel_id: public.clone(),
                    role_id: cords_protocol::roles::DEFAULT_ROLE.into(),
                    rule: cords_protocol::roles::Override {
                        allow: [].into(),
                        deny: hidden
                            .then_some(Permission::ReadMessages)
                            .into_iter()
                            .collect(),
                    },
                },
            ))
            .await?;
        peer.synchronize().await?;
        assert_eq!(peer.layout().unwrap().groups.is_empty(), hidden);
        assert_eq!(peer.collapsed(&group), !hidden);
        assert!(!peer.shares_typing(&public));
    }
    assert!(peer.typing_allowed(&public));
    assert!(!owner.collapsed(&group));
    Ok(())
}
