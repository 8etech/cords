use anyhow::{Context as _, Result};
use axum::serve::Listener;
use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpListener, task::JoinSet};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject as _},
    },
    server::TlsStream,
};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    certificate: Option<PathBuf>,
    private_key: Option<PathBuf>,
    certificate_export: Option<PathBuf>,
    subject_alt_names: Vec<String>,
    organization: Option<String>,
}

type SignedRotation = cords_protocol::messaging::Signed<cords_protocol::tls_rotation::Rotation>;

fn exported_certificate(data_dir: &Path, settings: &Settings) -> PathBuf {
    settings
        .certificate_export
        .clone()
        .unwrap_or_else(|| data_dir.join("tls-certificate.pem"))
}

fn public_certificate(path: &Path) -> Result<(String, u64)> {
    let certificate = CertificateDer::pem_file_iter(path)?
        .next()
        .context("Missing TLS certificate")??;
    let (_, certificate) = x509_parser::parse_x509_certificate(certificate.as_ref())
        .map_err(|_| anyhow::anyhow!("Invalid TLS certificate"))?;
    Ok((
        cords_protocol::messaging::hash(certificate.public_key().raw),
        certificate.validity().not_after.timestamp().try_into()?,
    ))
}

fn read_rotations(data_dir: &Path) -> Result<Vec<SignedRotation>> {
    match std::fs::read(data_dir.join("tls-rotations.json")) {
        Ok(bytes) => {
            anyhow::ensure!(
                bytes.len() <= 256 * 1024,
                "TLS rotation history exceeds 256 KiB"
            );
            Ok(serde_json::from_slice(&bytes)?)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn authorize_rotation(
    data_dir: &Path,
    settings: &Settings,
    identity: &cords_server_core::ServerIdentity,
    replacement_certificate: &Path,
    now: u64,
) -> Result<u64> {
    use fs2::FileExt as _;
    use std::io::Write as _;
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join("tls-rotation.lock"))?;
    lock.lock_exclusive()?;
    let (previous_key, _) = public_certificate(&exported_certificate(data_dir, settings))?;
    let (replacement_key, valid_until) = public_certificate(replacement_certificate)?;
    anyhow::ensure!(
        valid_until > now && previous_key != replacement_key,
        "Replacement must be unexpired and have a different TLS public key"
    );
    let mut rotations = read_rotations(data_dir)?;
    anyhow::ensure!(
        rotations.len() < cords_protocol::tls_rotation::LIMIT,
        "TLS rotation history is full"
    );
    if let Some(last) = rotations.last() {
        if last.value.previous_key == previous_key && last.value.replacement_key == replacement_key
        {
            return Ok(last.value.sequence);
        }
        anyhow::ensure!(
            last.value.replacement_key == previous_key,
            "An authorized certificate replacement is already pending"
        );
    }
    anyhow::ensure!(
        !rotations
            .iter()
            .any(|record| record.value.previous_key == replacement_key
                || record.value.replacement_key == replacement_key),
        "Do not reuse a retired TLS public key"
    );
    let sequence = rotations
        .last()
        .map_or(0, |entry| entry.value.sequence)
        .checked_add(1)
        .context("TLS rotation sequence is exhausted")?;
    rotations.push(
        identity.sign_tls_rotation(cords_protocol::tls_rotation::Rotation {
            server_id: identity.server_id(),
            previous_key,
            replacement_key,
            valid_from: now,
            valid_until,
            sequence,
        })?,
    );
    let mut file = tempfile::NamedTempFile::new_in(data_dir)?;
    serde_json::to_writer(file.as_file_mut(), &rotations)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(data_dir.join("tls-rotations.json"))?;
    Ok(sequence)
}

pub(crate) fn evidence(
    data_dir: &Path,
    settings: &Settings,
    identity: &cords_server_core::ServerIdentity,
) -> Result<cords_protocol::tls_rotation::Evidence> {
    let (tls_key, _) = public_certificate(&exported_certificate(data_dir, settings))?;
    let mut rotations = read_rotations(data_dir)?;
    let sequence = if let Some(active) = rotations
        .iter()
        .position(|entry| entry.value.replacement_key == tls_key)
    {
        rotations.truncate(active + 1);
        rotations[active].value.sequence
    } else {
        rotations.clear();
        0
    };
    let endpoint = identity.sign_tls_endpoint(cords_protocol::tls_rotation::EndpointIdentity {
        server_id: identity.server_id(),
        tls_key,
        sequence,
    })?;
    Ok(cords_protocol::tls_rotation::Evidence {
        endpoint,
        rotations,
    })
}

/// Probe a local listener using the certificate name from the advertised HTTPS URL.
pub(crate) async fn local_healthcheck(
    url: &str,
    ca: Option<&Path>,
    address: std::net::SocketAddr,
) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio_rustls::{
        TlsConnector,
        rustls::{self, RootCertStore, pki_types::ServerName},
    };

    let url = reqwest::Url::parse(url).context("Invalid readiness URL")?;
    anyhow::ensure!(
        url.scheme() == "https"
            && url.path() == "/health/ready"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Use an HTTPS readiness URL ending in /health/ready",
    );
    let host = url.host_str().context("The readiness URL has no host")?;
    let name = ServerName::try_from(host.trim_matches(['[', ']']).to_owned())
        .context("Invalid readiness certificate name")?;
    let mut roots = RootCertStore::empty();
    if let Some(path) = ca {
        for certificate in CertificateDer::pem_file_iter(path)? {
            roots.add(certificate?)?;
        }
    } else {
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    }
    anyhow::ensure!(
        !roots.is_empty(),
        "No trust anchors for the readiness certificate"
    );
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let stream = tokio::net::TcpStream::connect(address).await?;
        let mut stream = TlsConnector::from(Arc::new(config))
            .connect(name, stream)
            .await?;
        let authority = url
            .port()
            .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
        stream
            .write_all(
                format!(
                    "GET /health/ready HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await?;
        let reader = BufReader::new(stream);
        let mut response = Vec::new();
        use tokio::io::AsyncReadExt as _;
        reader.take(128).read_until(b'\n', &mut response).await?;
        anyhow::ensure!(
            response.starts_with(b"HTTP/1.1 204 ") && response.ends_with(b"\r\n"),
            "The HTTPS readiness endpoint did not return 204"
        );
        Ok(())
    })
    .await
    .context("The local HTTPS readiness check timed out")?
}

pub(crate) fn load(data_dir: &Path, origin_host: &str, settings: &Settings) -> Result<TlsAcceptor> {
    let managed = data_dir.join("tls-identity.pem");
    let default_export = data_dir.join("tls-certificate.pem");
    let export = settings
        .certificate_export
        .as_deref()
        .unwrap_or(&default_export);
    let (certificate, private_key) = match (
        settings.certificate.as_deref(),
        settings.private_key.as_deref(),
    ) {
        (Some(certificate), Some(private_key)) => (certificate, private_key),
        (None, None) => {
            generate_if_missing(&managed, origin_host, settings)?;
            (managed.as_path(), managed.as_path())
        }
        _ => anyhow::bail!("configure both server TLS certificate and private key"),
    };
    if let Ok(existing_export) = export.canonicalize()
        && [certificate, private_key].into_iter().any(|path| {
            path.canonicalize()
                .is_ok_and(|input| input == existing_export)
        })
    {
        anyhow::bail!("the TLS export must be separate from the input certificate and private key");
    }
    let chain = CertificateDer::pem_file_iter(certificate)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("could not read server TLS certificate chain")?;
    let key = PrivateKeyDer::from_pem_file(private_key)
        .context("could not read server TLS private key")?;
    let export_pem = chain.iter().map(pem_certificate).collect::<String>();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(chain, key)
    .context("invalid server TLS certificate or private key")?;
    publish_certificate(export, &export_pem)?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

fn pem_certificate(cert: &CertificateDer<'_>) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let encoded = STANDARD.encode(cert.as_ref());
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

fn publish_certificate(path: &Path, pem: &str) -> Result<()> {
    use std::io::Write as _;
    let directory = path
        .parent()
        .context("export path has no parent directory")?;
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o644))
            .tempfile_in(directory)?
    };
    #[cfg(not(unix))]
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(pem.as_bytes())?;
    file.persist(path)
        .context("could not publish server TLS certificate")?;
    Ok(())
}

fn generate_if_missing(path: &Path, origin_host: &str, settings: &Settings) -> Result<()> {
    use std::io::Write as _;

    if path.try_exists()? {
        return Ok(());
    }
    let directory = path
        .parent()
        .context("TLS identity has no parent directory")?;
    std::fs::create_dir_all(directory)?;
    let mut names = vec![origin_host.trim_matches(['[', ']']).to_owned()];
    if origin_host != "localhost" {
        names.push("localhost".to_owned());
    }
    names.extend(settings.subject_alt_names.iter().cloned());
    names.sort_unstable();
    names.dedup();
    let mut params = rcgen::CertificateParams::new(names)?;
    if let Some(organization) = &settings.organization {
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, organization.as_str());
    }
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let signing_key = rcgen::KeyPair::generate()?;
    let certificate = params.self_signed(&signing_key)?;
    let key = Zeroizing::new(signing_key.serialize_pem());
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(certificate.pem().as_bytes())?;
    file.write_all(key.as_bytes())?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.error).context("could not persist the server TLS identity"),
    }
}

pub(crate) struct TlsListener {
    listener: TcpListener,
    acceptor: TlsAcceptor,
    handshakes: JoinSet<Option<(TlsStream<tokio::net::TcpStream>, SocketAddr)>>,
}

impl TlsListener {
    pub(crate) fn new(listener: TcpListener, acceptor: TlsAcceptor) -> Self {
        Self {
            listener,
            acceptor,
            handshakes: JoinSet::new(),
        }
    }
}

impl Listener for TlsListener {
    type Io = TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            tokio::select! {
                (socket, address) = Listener::accept(&mut self.listener), if self.handshakes.len() < 128 => {
                    let acceptor = self.acceptor.clone();
                    self.handshakes.spawn(async move {
                        let stream = tokio::time::timeout(Duration::from_secs(5), acceptor.accept(socket))
                            .await.ok()?.ok()?;
                        Some((stream, address))
                    });
                }
                result = self.handshakes.join_next(), if !self.handshakes.is_empty() => {
                    if let Some(Ok(Some(connection))) = result {
                        return connection;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[test]
    fn rotation_authorizes_only_the_served_key_and_keeps_offline_history() -> Result<()> {
        let data = tempfile::tempdir()?;
        let settings = Settings::default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let (identity, _) = cords_server_core::ServerIdentity::load_or_create(
            &data.path().join("server-signing.key"),
        )?;
        let signing_key = identity
            .signed_metadata("Fixture")?
            .metadata
            .server_signing_key;
        let server_id = identity.server_id();
        load(data.path(), "localhost", &settings)?;
        let initial = evidence(data.path(), &settings, &identity)?
            .endpoint
            .value
            .tls_key;
        for expected in [1, 2] {
            let certificate = data.path().join(format!("certificate-{expected}.pem"));
            let key = data.path().join(format!("key-{expected}.pem"));
            let pair = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
            std::fs::write(&certificate, pair.cert.pem())?;
            std::fs::write(&key, pair.signing_key.serialize_pem())?;
            assert_eq!(
                authorize_rotation(data.path(), &settings, &identity, &certificate, now)?,
                expected
            );
            assert_eq!(
                evidence(data.path(), &settings, &identity)?
                    .endpoint
                    .value
                    .sequence,
                expected - 1
            );
            load(
                data.path(),
                "localhost",
                &Settings {
                    certificate: Some(certificate),
                    private_key: Some(key),
                    ..Settings::default()
                },
            )?;
        }
        let proof = evidence(data.path(), &settings, &identity)?;
        let current = &proof.endpoint.value.tls_key;
        assert_eq!(
            cords_protocol::tls_rotation::verify(
                &proof,
                &signing_key,
                &server_id,
                &initial,
                0,
                current,
                now,
            )?,
            2
        );
        assert!(
            cords_protocol::tls_rotation::verify(
                &proof,
                &signing_key,
                &server_id,
                current,
                2,
                &initial,
                now,
            )
            .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn serves_only_tls_and_reuses_generated_identity() -> Result<()> {
        let data = tempfile::tempdir()?;
        let settings = Settings::default();
        let acceptor = load(data.path(), "127.0.0.1", &settings)?;
        let identity = data.path().join("tls-identity.pem");
        let original = Zeroizing::new(std::fs::read(&identity)?);
        load(data.path(), "localhost", &settings)?;
        assert_eq!(original.as_slice(), std::fs::read(&identity)?);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let app = axum::Router::new().route(
            "/health/ready",
            axum::routing::get(|| async { axum::http::StatusCode::NO_CONTENT }),
        );
        let task =
            tokio::spawn(
                async move { axum::serve(TlsListener::new(listener, acceptor), app).await },
            );
        let mut plaintext = tokio::net::TcpStream::connect(address).await?;
        plaintext
            .write_all(b"GET /health/ready HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await?;
        let mut response = [0; 32];
        match tokio::time::timeout(Duration::from_secs(2), plaintext.read(&mut response)).await? {
            Ok(length) => assert!(!response[..length].starts_with(b"HTTP/")),
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => (),
            Err(error) => return Err(error.into()),
        }
        let url = format!("https://localhost:{}/health/ready", address.port());
        let public = data.path().join("tls-certificate.pem");
        assert!(!std::fs::read_to_string(&public)?.contains("PRIVATE KEY"));
        crate::healthcheck(&url, Some(&public)).await?;
        local_healthcheck("https://localhost/health/ready", Some(&public), address).await?;
        local_healthcheck("https://127.0.0.1/health/ready", Some(&public), address).await?;
        assert!(
            local_healthcheck("https://other.example/health/ready", Some(&public), address)
                .await
                .is_err()
        );
        task.abort();
        Ok(())
    }
}
