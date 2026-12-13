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

    #[tokio::test]
    async fn serves_only_tls_and_reuses_generated_identity() -> Result<()> {
        let data = tempfile::tempdir()?;
        let settings = Settings::default();
        let acceptor = load(data.path(), "localhost", &settings)?;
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
        task.abort();
        Ok(())
    }
}
