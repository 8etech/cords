use super::{Client, hash};
use anyhow::{Context as _, Result, ensure};
use rustls::{
    DigitallySignedStruct, Error, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject as _},
};
use std::sync::Arc;

pub(super) struct Transport {
    pub http: reqwest::Client,
    pub tls: Arc<rustls::ClientConfig>,
    pub trust: &'static str,
    pub self_signed_key: Option<String>,
}

pub(super) fn key_fingerprint(der: &[u8]) -> Result<String> {
    let (_, cert) = x509_parser::parse_x509_certificate(der)
        .map_err(|_| anyhow::anyhow!("The server's TLS certificate could not be read"))?;
    Ok(hash(cert.public_key().raw))
}

impl Transport {
    pub(super) fn from_pem(pem: &[u8]) -> Result<Self> {
        let certs =
            CertificateDer::pem_slice_iter(pem).collect::<std::result::Result<Vec<_>, _>>()?;
        ensure!(!certs.is_empty(), "Select a PEM certificate or CA bundle");
        let mut pin = None;
        let mut roots = rustls::RootCertStore::empty();
        for cert in &certs {
            let (_, parsed) = x509_parser::parse_x509_certificate(cert.as_ref())
                .map_err(|_| anyhow::anyhow!("The selected certificate could not be read"))?;
            if !parsed.is_ca() {
                ensure!(
                    certs.len() == 1 && parsed.subject() == parsed.issuer(),
                    "Select a CA bundle or one self-signed server certificate"
                );
                pin = Some(key_fingerprint(cert.as_ref())?);
            }
            roots.add(cert.clone())?;
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .context("Invalid TLS trust anchor")?;
        let builder = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?;
        let trust = if pin.is_some() {
            "Imported self-signed certificate"
        } else {
            "Imported local certificate authority"
        };
        let verifier = ImportedVerifier {
            verifier,
            pin: pin.clone(),
        };
        let tls = builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let http = Client::http_builder()
            .use_preconfigured_tls(tls.clone())
            .build()?;
        Ok(Self {
            http,
            tls: Arc::new(tls),
            trust,
            self_signed_key: pin,
        })
    }
}

/// Fetch only public rotation evidence. The candidate certificate validates
/// its own name, lifetime, and TLS handshake. It confers no application trust
/// until the response is verified against the existing Cords signing pin.
pub(super) async fn rotation_evidence(
    origin: &cords_protocol::ServerOrigin,
) -> Result<(cords_protocol::tls_rotation::Evidence, Vec<u8>, String)> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(CandidateVerifier(provider)))
        .with_no_client_auth();
    let isolated = Client::http_builder()
        .use_preconfigured_tls(config)
        .no_proxy()
        .build()?;
    let response = isolated
        .get(origin.join(cords_protocol::tls_rotation::PATH)?)
        .send()
        .await?
        .error_for_status()?;
    let peer = response
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(reqwest::tls::TlsInfo::peer_certificate)
        .context("Missing replacement TLS certificate")?;
    let fingerprint = key_fingerprint(peer)?;
    let pem = encode_certificate(peer);
    Ok((read_evidence(response).await?, pem, fingerprint))
}

pub(super) async fn read_evidence(
    mut response: reqwest::Response,
) -> Result<cords_protocol::tls_rotation::Evidence> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 256 * 1024,
            "TLS evidence exceeded 256 KiB"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[derive(Debug)]
struct CandidateVerifier(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for CandidateVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let (_, cert) = x509_parser::parse_x509_certificate(end_entity.as_ref())
            .map_err(|_| rustls::CertificateError::BadEncoding)?;
        if cert.subject() != cert.issuer() || cert.is_ca() || !intermediates.is_empty() {
            return Err(rustls::CertificateError::UnknownIssuer.into());
        }
        let mut roots = rustls::RootCertStore::empty();
        roots.add(end_entity.clone())?;
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), self.0.clone())
            .build()
            .map_err(|_| rustls::CertificateError::UnknownIssuer)?
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn encode_certificate(der: &[u8]) -> Vec<u8> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let encoded = STANDARD.encode(der);
    let mut output = b"-----BEGIN CERTIFICATE-----\n".to_vec();
    for line in encoded.as_bytes().chunks(64) {
        output.extend_from_slice(line);
        output.push(b'\n');
    }
    output.extend_from_slice(b"-----END CERTIFICATE-----\n");
    output
}

pub(crate) fn public_pem(pem: &[u8]) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    for certificate in CertificateDer::pem_slice_iter(pem) {
        output.extend(encode_certificate(certificate?.as_ref()));
    }
    ensure!(!output.is_empty(), "Select a PEM certificate or CA bundle");
    Ok(output)
}

#[derive(Debug)]
struct ImportedVerifier {
    verifier: Arc<WebPkiServerVerifier>,
    pin: Option<String>,
}

impl ServerCertVerifier for ImportedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self
            .pin
            .as_ref()
            .is_some_and(|pin| key_fingerprint(end_entity.as_ref()).as_ref().ok() != Some(pin))
        {
            return Err(Error::General(
                "The trusted self-signed TLS public key changed".into(),
            ));
        }
        self.verifier
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.verifier
            .verify_tls12_signature(message, cert, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.verifier
            .verify_tls13_signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.verifier.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpListener,
    };

    #[tokio::test]
    async fn rotation_probe_fetches_public_proof_and_checks_new_leaf() -> Result<()> {
        use cords_protocol::{
            ServerOrigin,
            messaging::{Signed, Statement, encode, signing_bytes},
            tls_rotation::{self, EndpointIdentity, Evidence, Rotation},
        };
        use ed25519_dalek::{Signer as _, SigningKey};
        fn sign<T: Statement>(signer: &SigningKey, value: T) -> Result<Signed<T>> {
            let signature = encode(signer.sign(&signing_bytes(&value)?).to_bytes());
            Ok(Signed { value, signature })
        }
        let old = rcgen::generate_simple_self_signed(["localhost".into()])?;
        let new = rcgen::generate_simple_self_signed(["localhost".into()])?;
        let signer = SigningKey::from_bytes(&[17; 32]);
        let old_key = key_fingerprint(old.cert.der().as_ref())?;
        let new_key = key_fingerprint(new.cert.der().as_ref())?;
        let evidence = Evidence {
            endpoint: sign(
                &signer,
                EndpointIdentity {
                    server_id: "fixture".into(),
                    tls_key: new_key.clone(),
                    sequence: 1,
                },
            )?,
            rotations: vec![sign(
                &signer,
                Rotation {
                    server_id: "fixture".into(),
                    previous_key: old_key.clone(),
                    replacement_key: new_key.clone(),
                    valid_from: 1,
                    valid_until: 100,
                    sequence: 1,
                },
            )?],
        };
        let json = serde_json::to_vec(&evidence)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let origin = ServerOrigin::parse(&format!(
            "https://localhost:{}",
            listener.local_addr()?.port()
        ))?;
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![new.cert.der().clone()],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(new.signing_key.serialize_der())),
        )?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let Ok(mut stream) = acceptor.accept(socket).await else {
                    continue;
                };
                let mut request = Vec::new();
                let mut reader = tokio::io::BufReader::new(&mut stream);
                use tokio::io::AsyncBufReadExt as _;
                reader.read_until(b'\n', &mut request).await?;
                anyhow::ensure!(
                    request.starts_with(format!("GET {} ", tls_rotation::PATH).as_bytes()),
                    "The rotation probe requested something other than public evidence"
                );
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            json.len()
                        )
                        .as_bytes(),
                    )
                    .await?;
                stream.write_all(&json).await?;
                stream.shutdown().await?;
                break;
            }
            Ok::<(), anyhow::Error>(())
        });
        let (received, pem, presented) = rotation_evidence(&origin).await?;
        let signing_key = encode(signer.verifying_key().to_bytes());
        assert_eq!(
            tls_rotation::verify(
                &received,
                &signing_key,
                "fixture",
                &old_key,
                0,
                &presented,
                50
            )?,
            1
        );
        assert_eq!(
            Transport::from_pem(&pem)?.self_signed_key.as_deref(),
            Some(new_key.as_str())
        );
        task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn imported_leaf_requires_matching_key_and_hostname() -> Result<()> {
        let identity = rcgen::generate_simple_self_signed(["localhost".into()])?;
        let candidate = identity.cert.pem();
        let transport = Transport::from_pem(candidate.as_bytes())?;
        let other = rcgen::generate_simple_self_signed(["localhost".into()])?;
        let other_transport = Transport::from_pem(other.cert.pem().as_bytes())?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let server = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.cert.der().clone()],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(
                identity.signing_key.serialize_der(),
            )),
        )?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let Ok(mut stream) = acceptor.accept(socket).await else {
                    continue;
                };
                let mut request = [0; 1024];
                if stream.read(&mut request).await.is_ok() {
                    let _ = stream
                        .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                        .await;
                    let _ = stream.shutdown().await;
                }
            }
        });
        let url = format!("https://localhost:{}/", address.port());
        assert_eq!(
            transport.http.get(&url).send().await?.status(),
            reqwest::StatusCode::NO_CONTENT
        );
        assert!(other_transport.http.get(&url).send().await.is_err());
        assert!(
            transport
                .http
                .get(format!("https://{address}/"))
                .send()
                .await
                .is_err()
        );
        task.abort();
        Ok(())
    }
}
