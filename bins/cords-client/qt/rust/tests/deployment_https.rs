//! Native bridge integration with an explicitly selected disposable HTTPS server.
use anyhow::{Context as _, Result, bail, ensure};
use cords_qt_bridge::{Desktop, ffi::Snapshot, start_desktop};
use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

fn wait(desktop: &Desktop, condition: impl Fn(&Snapshot) -> bool) -> Result<Snapshot> {
    let deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < deadline {
        for snapshot in desktop.take_updates()? {
            ensure!(
                snapshot.error.is_empty(),
                "Native operation failed: {}",
                snapshot.error
            );
            if condition(&snapshot) {
                return Ok(snapshot);
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
    bail!("Timed out waiting for the native account worker")
}

fn open(state: &Path) -> Result<Box<Desktop>> {
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../migrations/sqlite");
    start_desktop(
        state.to_string_lossy().into(),
        migrations.to_string_lossy().into(),
        String::new(),
    )
}

#[test]
#[ignore = "requires an explicitly designated disposable unclaimed HTTPS server"]
fn direct_https_owner_messages_attachment_and_client_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("CORDS_DEPLOYMENT_HTTPS_FIXTURE")?);
    let origin = std::fs::read_to_string(root.join("origin"))?
        .trim()
        .to_owned();
    let password = "Synthetic deployment vault fixture 73291!";
    let state = tempfile::tempdir()?;
    let desktop = open(state.path())?;
    wait(&desktop, |_| true)?;
    desktop.create_account("HTTPS deployment owner".into(), password.into(), false)?;
    let created = wait(&desktop, |snapshot| snapshot.completed == 1)?;
    let account = created.account;
    desktop.inspect_join_certificate(
        origin.clone(),
        root.join("server.pem").to_string_lossy().into(),
    )?;
    let preview = wait(&desktop, |snapshot| snapshot.completed == 2)?;
    assert_eq!(preview.join_origin, origin);
    assert_eq!(preview.join_ownership, "UNCLAIMED");
    assert!(preview.server.is_empty());
    eprintln!("Verified the unclaimed server and its TLS certificate");
    desktop.confirm_join(origin)?;
    let confirmed = wait(&desktop, |snapshot| snapshot.completed == 3)?;
    assert_eq!(confirmed.server, preview.join_server_id);
    let claim = Zeroizing::new(std::fs::read_to_string(root.join("claim"))?);
    desktop.claim_ownership(claim.trim().into())?;
    let owner = wait(&desktop, |snapshot| snapshot.completed == 4)?;
    assert_eq!(owner.admission, "active");
    eprintln!("Enrolled the owner");
    desktop.create_channel("Fixture public".into(), true)?;
    let public = wait(&desktop, |snapshot| snapshot.completed == 5)?;
    let public_route = public
        .channels
        .iter()
        .find(|channel| channel.name == "Fixture public")
        .context("Missing public channel")?
        .id
        .clone();
    desktop.select_channel(public_route.clone())?;
    wait(&desktop, |snapshot| snapshot.completed == 6)?;
    desktop.send_message(public_route, "Fixture public message".into())?;
    wait(&desktop, |snapshot| {
        snapshot.completed >= 7
            && snapshot
                .messages
                .iter()
                .any(|message| message.body == "Fixture public message")
    })?;
    desktop.create_channel("Fixture encrypted".into(), false)?;
    let encrypted = wait(&desktop, |snapshot| snapshot.completed >= 8)?;
    let route = encrypted
        .channels
        .iter()
        .find(|channel| channel.name == "Fixture encrypted")
        .context("Missing encrypted channel")?
        .id
        .clone();
    desktop.select_channel(route.clone())?;
    wait(&desktop, |snapshot| snapshot.completed >= 9)?;
    let source = state.path().join("fixture.txt");
    std::fs::write(&source, b"synthetic encrypted attachment")?;
    desktop.stage_attachments(route.clone(), vec![source.to_string_lossy().into()])?;
    let staging = wait(&desktop, |snapshot| {
        snapshot.completed >= 10 && !snapshot.attachment_drafts.is_empty()
    })?;
    let object = staging.attachment_drafts[0].id.clone();
    desktop.send_with_attachments(
        route.clone(),
        "Fixture encrypted attachment".into(),
        vec![object.clone()],
    )?;
    let received = wait(&desktop, |snapshot| {
        snapshot.messages.iter().any(|message| {
            message.body == "Fixture encrypted attachment"
                && message
                    .attachments
                    .iter()
                    .any(|attachment| attachment.id == object)
        })
    })?;
    let message = received
        .messages
        .iter()
        .find(|message| message.body == "Fixture encrypted attachment")
        .context("Missing encrypted attachment event")?
        .id
        .clone();
    let destination = state.path().join("saved.txt");
    desktop.save_attachment(
        route.clone(),
        message,
        object,
        destination.to_string_lossy().into(),
    )?;
    wait(&desktop, |snapshot| snapshot.notice == "Attachment saved")?;
    assert_eq!(
        std::fs::read(destination)?,
        b"synthetic encrypted attachment"
    );
    eprintln!("Verified public messaging, encrypted messaging, and attachment contents");
    drop(desktop);
    if std::env::var_os("CORDS_DEPLOYMENT_ROTATE_FIXTURE").is_some() {
        std::fs::write(root.join("rotate-request"), b"rotate and restart")?;
        let deadline = Instant::now() + Duration::from_secs(90);
        while !root.join("rotation-ready").is_file() {
            ensure!(
                Instant::now() < deadline,
                "Disposable rotation and restart timed out"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
    let restarted = open(state.path())?;
    wait(&restarted, |_| true)?;
    restarted.unlock_account(account, password.into())?;
    let reopened = wait(&restarted, |snapshot| snapshot.completed == 1)?;
    assert_eq!(reopened.server, confirmed.server);
    restarted.select_channel(route.clone())?;
    wait(&restarted, |snapshot| snapshot.completed == 2)?;
    restarted.synchronize()?;
    wait(&restarted, |snapshot| snapshot.completed == 3)?;
    restarted.send_message(route, "Fixture reconnected message".into())?;
    wait(&restarted, |snapshot| {
        snapshot
            .messages
            .iter()
            .any(|message| message.body == "Fixture reconnected message")
    })?;
    eprintln!("Verified reconnect and send after restart");
    drop(restarted);
    if let Some(package) = std::env::var_os("CORDS_DEPLOYMENT_PACKAGE") {
        let screenshot = std::env::var_os("CORDS_DEPLOYMENT_PACKAGE_CAPTURE")
            .context("Specify an output path for the installed desktop capture")?;
        let mut child = Command::new(package)
            .args([
                "--account",
                &reopened.account,
                "--password-stdin",
                "--capture",
            ])
            .arg(&screenshot)
            .args(["--capture-after", "6000", "--quit-after", "8000"])
            .env("CORDS_CLIENT_STATE", state.path())
            .env("QT_QPA_PLATFORM", "windows")
            .env("QT_QUICK_BACKEND", "software")
            .stdin(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .context("No packaged client stdin")?
            .write_all(format!("{password}\n").as_bytes())?;
        ensure!(
            child.wait()?.success() && Path::new(&screenshot).is_file(),
            "Packaged desktop did not reopen the tested account"
        );
    }
    Ok(())
}
