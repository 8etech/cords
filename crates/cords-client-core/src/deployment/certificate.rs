//! Validation of operator-supplied material before a deployment plan is applied.
use anyhow::{Context as _, Result, ensure};
use rustls::{
    ServerConfig,
    client::{verify_server_cert_signed_by_trust_anchor, verify_server_name},
    crypto::ring,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject as _},
    server::ParsedCertificate,
};
use std::{fmt, fs::File, io::Read as _, path::Path, sync::Arc};
use zeroize::Zeroizing;

const MAX_PEM_BYTES: u64 = 256 * 1024;

pub struct CertificateFiles {
    chain: Vec<u8>,
    key: Zeroizing<Vec<u8>>,
    ca: Option<Vec<u8>>,
    description: String,
    self_signed: bool,
}

impl fmt::Debug for CertificateFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CertificateFiles")
            .finish_non_exhaustive()
    }
}

impl CertificateFiles {
    /// Read bounded local files and validate them using the server's TLS provider.
    ///
    /// # Errors
    /// Rejects unreadable files, malformed certificates and keys, and key mismatches.
    pub fn load(chain: &Path, key: &Path, ca: Option<&Path>) -> Result<Self> {
        let chain = public_file(chain, "certificate chain")?;
        let key = read_pem(key, "private key")?;
        let ca = ca
            .map(|path| public_file(path, "CA certificate"))
            .transpose()?;
        let certificates = parse_certificates(&chain).context("Read the PEM certificate chain")?;
        let (leaf, intermediates) = certificates
            .split_first()
            .context("Select a PEM certificate chain")?;
        let (_, leaf_certificate) = x509_parser::parse_x509_certificate(leaf)
            .map_err(|_| anyhow::anyhow!("The first PEM certificate is invalid"))?;
        ensure!(
            leaf_certificate.validity().is_valid(),
            "The server certificate is expired or not yet valid. Check the certificate and local clock."
        );
        for certificate in intermediates {
            ParsedCertificate::try_from(certificate)
                .context("The PEM chain contains an invalid intermediate certificate")?;
        }
        let private_key = PrivateKeyDer::from_pem_slice(&key)
            .map_err(|_| anyhow::anyhow!("Select an unencrypted PEM private key"))?;
        let provider = Arc::new(ring::default_provider());
        ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(certificates.clone(), private_key)
            .context("The private key must match the first certificate in the PEM chain")?;
        if let Some(ca_pem) = &ca {
            let mut roots = rustls::RootCertStore::empty();
            for certificate in parse_certificates(ca_pem).context("Read the PEM CA bundle")? {
                let (_, parsed) =
                    x509_parser::parse_x509_certificate(&certificate).map_err(|_| {
                        anyhow::anyhow!("The CA bundle contains an invalid certificate")
                    })?;
                ensure!(
                    parsed.is_ca(),
                    "Select a CA bundle containing only CA certificates"
                );
                roots
                    .add(certificate)
                    .context("The CA certificate cannot be used as a trust anchor")?;
            }
            verify_server_cert_signed_by_trust_anchor(
                &ParsedCertificate::try_from(leaf)?,
                &roots,
                intermediates,
                UnixTime::now(),
                provider.signature_verification_algorithms.all,
            )
            .context("The selected CA bundle does not validate the server certificate chain")?;
        }
        use x509_parser::extensions::GeneralName;
        let names = leaf_certificate
            .subject_alternative_name()?
            .map(|extension| {
                extension
                    .value
                    .general_names
                    .iter()
                    .filter_map(|name| match name {
                        GeneralName::DNSName(dns) => Some((*dns).to_owned()),
                        GeneralName::IPAddress(bytes) => match *bytes {
                            [a, b, c, d] => {
                                Some(std::net::Ipv4Addr::new(*a, *b, *c, *d).to_string())
                            }
                            bytes => <[u8; 16]>::try_from(bytes)
                                .ok()
                                .map(|ip| std::net::Ipv6Addr::from(ip).to_string()),
                        },
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let description = format!(
            "Valid through {}. DNS names and IP addresses: {}. {} certificate(s) in the chain.",
            leaf_certificate.validity().not_after,
            names,
            certificates.len()
        );
        let self_signed =
            certificates.len() == 1 && leaf_certificate.subject() == leaf_certificate.issuer();
        Ok(Self {
            chain,
            key,
            ca,
            description,
            self_signed,
        })
    }

    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    #[must_use]
    pub fn self_signed(&self) -> bool {
        self.self_signed
    }

    /// Check the name the client or reverse proxy will use for the backend.
    ///
    /// # Errors
    /// Rejects invalid host names and certificates missing the required SAN.
    pub fn verify_hostname(&self, hostname: &str) -> Result<()> {
        let hostname = ServerName::try_from(hostname)
            .context("Enter a DNS name or IP address for the TLS endpoint")?;
        let certificates = parse_certificates(&self.chain)?;
        let leaf = certificates
            .first()
            .context("Select a PEM certificate chain")?;
        verify_server_name(&ParsedCertificate::try_from(leaf)?, &hostname)
            .context("The certificate does not cover the TLS endpoint's DNS name or IP address")
    }

    #[must_use]
    pub fn chain(&self) -> &[u8] {
        &self.chain
    }

    #[must_use]
    pub fn private_key(&self) -> &[u8] {
        &self.key
    }

    #[must_use]
    pub fn ca(&self) -> Option<&[u8]> {
        self.ca.as_deref()
    }
}

fn public_file(path: &Path, kind: &str) -> Result<Vec<u8>> {
    let bytes = read_pem(path, kind)?;
    // Treat a mistaken selection of a bundled key as sensitive and never forward it.
    ensure!(
        !bytes
            .windows(b"PRIVATE KEY".len())
            .any(|bytes| bytes == b"PRIVATE KEY"),
        "Select a separate {kind} file without a private key"
    );
    Ok(bytes.to_vec())
}

fn read_pem(path: &Path, kind: &str) -> Result<Zeroizing<Vec<u8>>> {
    let metadata = path
        .metadata()
        .with_context(|| format!("Could not inspect the selected {kind} file"))?;
    ensure!(metadata.is_file(), "Select a regular {kind} file");
    let file =
        File::open(path).with_context(|| format!("Could not open the selected {kind} file"))?;
    ensure!(file.metadata()?.is_file(), "Select a regular {kind} file");
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_PEM_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_PEM_BYTES,
        "The {kind} file must contain PEM data and be at most 256 KiB"
    );
    Ok(bytes)
}

fn parse_certificates(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>> {
    let certificates =
        CertificateDer::pem_slice_iter(pem).collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(
        !certificates.is_empty(),
        "The file does not contain a PEM certificate"
    );
    Ok(certificates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn installation_reuses_identical_files_and_rejects_different_material() -> Result<()> {
        use std::{os::unix::fs::PermissionsExt, process::Command};

        let root = tempfile::tempdir()?;
        let input = root.path().join("input");
        let output = root.path().join("output");
        std::fs::create_dir(&input)?;
        std::fs::write(input.join("chain.pem"), b"fixture certificate")?;
        std::fs::write(input.join("key.pem"), b"fixture key")?;
        let owner = Command::new("id").arg("-u").output()?;
        ensure!(owner.status.success(), "Could not resolve test account");
        let command = super::super::certificate_install_script(
            input.to_str().context("Invalid input path")?,
            output.to_str().context("Invalid output path")?,
            std::str::from_utf8(&owner.stdout)?.trim(),
        );
        let run = || Command::new("sh").args(["-c", &command]).status();
        assert!(run()?.success());
        assert!(run()?.success());
        let key = output.join("key.pem");
        assert_eq!(key.metadata()?.permissions().mode() & 0o777, 0o600);
        std::fs::write(input.join("key.pem"), b"different fixture key")?;
        assert!(!run()?.success());
        assert_eq!(std::fs::read(key)?, b"fixture key");
        Ok(())
    }

    #[test]
    fn accepts_matching_pem_and_rejects_mismatch_and_private_ca_input() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let chain = dir.path().join("chain.pem");
        let key = dir.path().join("key.pem");
        let pair = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let other = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        std::fs::write(&chain, pair.cert.pem())?;
        std::fs::write(&key, pair.signing_key.serialize_pem())?;
        let input = CertificateFiles::load(&chain, &key, None)?;
        input.verify_hostname("localhost")?;
        assert!(input.verify_hostname("another.example").is_err());
        assert!(!input.chain().is_empty());
        assert!(!input.private_key().is_empty());
        assert!(!format!("{input:?}").contains("PEM"));
        assert!(CertificateFiles::load(&chain, &key, Some(&key)).is_err());
        std::fs::write(&key, other.signing_key.serialize_pem())?;
        assert!(CertificateFiles::load(&chain, &key, None).is_err());
        let mut expired = rcgen::CertificateParams::new(vec!["localhost".into()])?;
        expired.not_after = rcgen::date_time_ymd(2000, 1, 1);
        std::fs::write(&chain, expired.self_signed(&other.signing_key)?.pem())?;
        let error = CertificateFiles::load(&chain, &key, None).unwrap_err();
        assert!(error.to_string().contains("expired"));
        Ok(())
    }

    #[test]
    fn validates_a_leaf_and_intermediate_against_the_selected_ca() -> Result<()> {
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};

        let directory = tempfile::tempdir()?;
        let mut root_params = CertificateParams::new(vec!["root.example".into()])?;
        root_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root_key = KeyPair::generate()?;
        let root_cert = root_params.self_signed(&root_key)?;
        let root = Issuer::new(root_params, root_key);
        let mut intermediate_params = CertificateParams::new(vec!["issuer.example".into()])?;
        intermediate_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        let intermediate_key = KeyPair::generate()?;
        let intermediate_cert = intermediate_params.signed_by(&intermediate_key, &root)?;
        let intermediate = Issuer::new(intermediate_params, intermediate_key);
        let leaf_key = KeyPair::generate()?;
        let leaf = CertificateParams::new(vec!["cords.example".into()])?
            .signed_by(&leaf_key, &intermediate)?;
        let chain = directory.path().join("chain.pem");
        let key = directory.path().join("key.pem");
        let ca = directory.path().join("ca.pem");
        std::fs::write(&chain, format!("{}{}", leaf.pem(), intermediate_cert.pem()))?;
        std::fs::write(&key, leaf_key.serialize_pem())?;
        std::fs::write(&ca, root_cert.pem())?;
        CertificateFiles::load(&chain, &key, Some(&ca))?.verify_hostname("cords.example")?;
        std::fs::write(&chain, leaf.pem())?;
        assert!(CertificateFiles::load(&chain, &key, Some(&ca)).is_err());
        Ok(())
    }
}
