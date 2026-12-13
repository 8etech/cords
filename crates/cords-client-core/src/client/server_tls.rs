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
        let verifier = ImportedVerifier { verifier, pin };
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
        })
    }
}

pub(super) fn public_pem(pem: &[u8]) -> Result<Vec<u8>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut output = Vec::new();
    for certificate in CertificateDer::pem_slice_iter(pem) {
        let encoded = STANDARD.encode(certificate?.as_ref());
        output.extend_from_slice(b"-----BEGIN CERTIFICATE-----\n");
        for line in encoded.as_bytes().chunks(64) {
            output.extend_from_slice(line);
            output.push(b'\n');
        }
        output.extend_from_slice(b"-----END CERTIFICATE-----\n");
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
