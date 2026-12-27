//! Manual external-network acceptance only. No arbitrary URL or existing account.
//! Create a fresh private receipt directory, run the packaged client once per
//! state and verify the sealed opt-out before permitting the restart.
use super::*;

#[tokio::test]
#[ignore = "manual packaged website check; requires explicit external disclosure consent"]
async fn packaged_website_once() -> Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    anyhow::ensure!(
        std::env::var("CORDS_TEST_TITLE_CONSENT").as_deref() == Ok("https://example.org/"),
        "requires fresh permission to share IP and path with example.org"
    );
    let client = PathBuf::from(std::env::var_os("CORDS_TEST_TITLE_CLIENT").context("client")?);
    let output = PathBuf::from(std::env::var_os("CORDS_TEST_TITLE_OUTPUT").context("output")?);
    anyhow::ensure!(client.is_absolute() && client.is_file() && output.is_absolute());
    std::fs::create_dir(&output)?;
    let (service, directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let ca = directory.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let root = directory.path().join("reader");
    let registry = AccountRegistry::open(&root, &migrations, Some(&ca)).await?;
    let password = uuid::Uuid::now_v7().to_string();
    let mut owner = registry
        .create("Disposable reader", &password, false)
        .await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    let route = owner
        .create_channel_with_mode("Website check", ConfidentialityMode::Public)
        .await?;
    owner.send(&route, "Preview https://example.org").await?;
    let account = owner.status().account_id;
    let mut prefs = owner.ui_preferences();
    assert_ne!(prefs["linkPreviews"], true);
    prefs["linkPreviews"] = true.into();
    owner.save_ui_preferences(prefs).await?;
    owner.shutdown().await;

    for (enabled, filename) in [(true, "approved.png"), (false, "disabled.png")] {
        let vault = registry.unlock(&account, &password).await?;
        assert_eq!(vault.ui_preferences()["linkPreviews"], enabled);
        vault.shutdown().await;
        let capture = output.join(filename);
        let mut command = Command::new(&client);
        command
            .env("CORDS_CLIENT_STATE", &root)
            .env("CORDS_CLIENT_CA", &ca)
            .env_remove("CORDS_TEST_DATABASE_URL")
            .env_remove("CORDS_TEST_TITLE_CONSENT")
            .env_remove("QT_PLUGIN_PATH")
            .env_remove("QML_IMPORT_PATH")
            .args([
                "--account",
                &account,
                "--password-stdin",
                "--window-size",
                "1000x700",
                "--capture",
            ])
            .arg(&capture)
            .args(["--capture-after", "19000", "--quit-after", "25000"])
            .stdin(Stdio::piped());
        let input = password.clone();
        let run = tokio::task::spawn_blocking(move || -> Result<()> {
            let mut process = command.spawn()?;
            writeln!(process.stdin.take().context("client stdin")?, "{input}")?;
            anyhow::ensure!(process.wait()?.success(), "packaged client failed");
            Ok(())
        })
        .await;
        if enabled {
            let mut vault = registry.unlock(&account, &password).await?;
            let mut prefs = vault.ui_preferences();
            prefs["linkPreviews"] = false.into();
            vault.save_ui_preferences(prefs).await?;
            vault.shutdown().await;
            println!("Saved opt-out before restart");
        }
        run??;
        anyhow::ensure!(capture.is_file(), "inspect package capture failure");
    }
    let vault = registry.unlock(&account, &password).await?;
    assert_eq!(vault.ui_preferences()["linkPreviews"], false);
    vault.shutdown().await;
    Ok(())
}
