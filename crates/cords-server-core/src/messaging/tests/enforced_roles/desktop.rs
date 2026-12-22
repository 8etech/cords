//! Local live acceptance. Only the packaged desktops open the two operator
//! vaults after setup. Never write credentials or message content to receipts.
use super::*;
use cords_client_core::accounts::AccountRegistry;
use cords_protocol::roles::ADMIN_ROLE;
use std::path::PathBuf;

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
            routes.push(serde_json::json!({"name":channel.name,"count":history.len(),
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
    if std::fs::read_to_string(root.join("stop"))?.trim() == "clipboard" {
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
