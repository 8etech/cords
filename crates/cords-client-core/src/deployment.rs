//! Deployment operations shared by desktop and other frontends.
pub mod certificate;
pub mod docker;
pub mod native;
use crate::client::Client;
use anyhow::{Context as _, Result, bail, ensure};
use cords_protocol::ServerOrigin;
use russh::{
    ChannelMsg, client,
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey},
};
use serde::{Deserialize, Serialize};
use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    Docker,
    Native,
}

#[derive(Debug, Default)]
pub struct Options {
    backend_port: Option<u16>,
    terminating_proxy: bool,
    sans: Vec<String>,
    organization: String,
    administrator: Option<certificate::CertificateFiles>,
    backend_name: Option<String>,
    proxy_address: String,
    proxy_name: String,
}

impl Options {
    /// Retain the address entered in the local proxy helper.
    pub fn set_proxy_address(&mut self, address: String, name: String) {
        self.proxy_address = address;
        self.proxy_name = name;
    }
    /// Validate certificate metadata and the optional reverse-proxy listener.
    ///
    /// # Errors
    /// Returns an explanation for invalid SANs, organization, or port settings.
    pub fn new(
        backend_port: u16,
        terminating_proxy: bool,
        names: &str,
        organization: &str,
    ) -> Result<Self> {
        ensure!(
            names.len() <= 4096,
            "Enter at most 4096 bytes of certificate names"
        );
        let mut sans = Vec::new();
        for name in names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if let Ok(address) = name.parse::<IpAddr>() {
                sans.push(address.to_string());
            } else {
                let domain = name.strip_prefix("*.").unwrap_or(name);
                ensure!(
                    domain.len() <= 253
                        && domain.split('.').all(|label| {
                            !label.is_empty()
                                && label.len() <= 63
                                && !label.starts_with('-')
                                && !label.ends_with('-')
                                && label
                                    .bytes()
                                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                        }),
                    "Enter comma-separated DNS names or IP addresses for the TLS certificate",
                );
                sans.push(name.to_ascii_lowercase());
            }
        }
        sans.sort_unstable();
        sans.dedup();
        ensure!(
            sans.len() <= 32,
            "Enter at most 32 additional certificate names"
        );
        let organization = organization.trim();
        ensure!(
            organization.chars().count() <= 100 && !organization.contains(char::is_control),
            "Enter an optional certificate organization of at most 100 characters",
        );
        ensure!(
            !terminating_proxy || backend_port != 0,
            "Enter the HTTPS upstream port for the reverse proxy",
        );
        Ok(Self {
            backend_port: (backend_port != 0).then_some(backend_port),
            terminating_proxy,
            sans,
            organization: organization.into(),
            administrator: None,
            backend_name: None,
            proxy_address: String::new(),
            proxy_name: String::new(),
        })
    }

    fn listener(&self, origin: &ServerOrigin) -> Result<u16> {
        self.backend_port
            .or(origin.join("/")?.port_or_known_default())
            .context("Missing HTTPS port")
    }

    /// Use the selected certificate and validate the name used on the backend.
    pub fn with_certificate(
        mut self,
        files: certificate::CertificateFiles,
        origin: &str,
        upstream_name: &str,
    ) -> Result<Self> {
        let url = ServerOrigin::parse(origin)?.join("/")?;
        let name = if self.terminating_proxy {
            upstream_name.trim()
        } else {
            url.host_str()
                .context("Missing HTTPS hostname")?
                .trim_matches(['[', ']'])
        };
        files.verify_hostname(name)?;
        self.backend_name = Some(name.to_owned());
        self.administrator = Some(files);
        Ok(self)
    }

    fn uses_custom_tls_config(&self) -> bool {
        self.administrator.is_some() || !self.sans.is_empty() || !self.organization.is_empty()
    }

    fn certificate_config(&self, directory: &str) -> Result<String> {
        if self.administrator.is_some() {
            return Ok(format!(
                "\n[server.tls]\ncertificate = \"{directory}/chain.pem\"\nprivate_key = \"{directory}/key.pem\"\n"
            ));
        }
        if !self.uses_custom_tls_config() {
            return Ok(String::new());
        }
        let mut config = format!(
            "\n[server.tls]\nsubject_alt_names = {}\n",
            serde_json::to_string(&self.sans)?,
        );
        if !self.organization.is_empty() {
            let organization = serde_json::to_string(&self.organization)?.replace('$', "\\u0024");
            config.push_str(&format!("organization = {organization}\n"));
        }
        Ok(config)
    }

    fn review(&self) -> String {
        let mut review = String::new();
        if let Some(files) = &self.administrator {
            review.push_str(&format!(
                "\nAdministrator-provided certificate. {}",
                files.description()
            ));
        } else {
            review.push_str("\nAutomatically generate a persistent self-signed certificate.");
        }
        if self.terminating_proxy {
            review.push_str("\nUse the existing reverse proxy's public certificate. Its upstream must use HTTPS and trust the Cords backend certificate.");
        } else if self.backend_port.is_some() {
            review.push_str("\nThe reverse proxy must pass TLS through to Cords. Cords serves the public certificate.");
        }
        if !self.sans.is_empty() {
            review.push_str(&format!(
                "\nAdditional certificate names: {}",
                self.sans.join(", ")
            ));
        }
        if !self.organization.is_empty() {
            review.push_str(&format!(
                "\nCertificate organization: {}",
                self.organization
            ));
        }
        review
    }

    fn readiness_args(&self, port: u16, directory: &str) -> Vec<String> {
        let mut args = vec!["healthcheck".into()];
        if let (Some(files), Some(name)) = (&self.administrator, &self.backend_name) {
            let host = if name.contains(':') {
                format!("[{name}]")
            } else {
                name.clone()
            };
            args.extend([
                "--url".into(),
                format!("https://{host}/health/ready"),
                "--connect-to".into(),
                format!("127.0.0.1:{port}"),
            ]);
            if files.ca().is_some() {
                args.extend(["--ca".into(), format!("{directory}/admin-tls/ca.pem")]);
            } else if files.self_signed() {
                args.extend(["--ca".into(), format!("{directory}/admin-tls/chain.pem")]);
            }
        } else {
            args.extend([
                "--url".into(),
                format!("https://localhost:{port}/health/ready"),
                "--ca".into(),
                format!("{directory}/tls-certificate.pem"),
            ]);
        }
        args
    }

    async fn stage_certificate(&self, session: &DeploymentSession, workspace: &str) -> Result<()> {
        if let Some(files) = &self.administrator {
            let inbox = format!("{workspace}/certificate-inbox");
            for (name, bytes) in [
                ("chain.pem", Some(files.chain())),
                ("key.pem", Some(files.private_key())),
                ("ca.pem", files.ca()),
            ] {
                if let Some(bytes) = bytes {
                    docker::write_config(session, &inbox, name, "0600", bytes).await?;
                }
            }
        }
        Ok(())
    }

    fn public_trust(&self, certificate: &[u8]) -> Option<Vec<u8>> {
        if self.terminating_proxy {
            None
        } else if let Some(files) = &self.administrator {
            files
                .ca()
                .map(<[u8]>::to_vec)
                .or_else(|| files.self_signed().then(|| certificate.to_vec()))
        } else {
            Some(certificate.to_vec())
        }
    }
}

/// Account-local record of an installed backend awaiting endpoint verification
/// and owner enrollment. This type contains no private key or bootstrap code.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recovery {
    pub id: String,
    pub method: Method,
    pub endpoint: SshEndpoint,
    pub origin: String,
    pub backend_port: u16,
    pub routing_mode: u8,
    pub upstream_name: String,
    pub proxy_address: String,
    pub administrator_certificate: bool,
    pub certificate: Vec<u8>,
    server_id: String,
    public_trust: Option<Vec<u8>>,
    docker_endpoint: Option<String>,
}

impl Recovery {
    async fn preview(&self, client: &Client) -> Result<crate::client::JoinIdentity> {
        let preview = client
            .inspect_deployment_endpoint(&self.origin, self.public_trust.clone())
            .await?;
        ensure!(
            preview.server_id == self.server_id,
            "The HTTPS endpoint presents a different Cords signing identity"
        );
        ensure!(
            self.routing_mode == 1 || preview.tls_public_key == self.backend_key()?,
            "The HTTPS endpoint presents a different TLS public key from the SSH-verified server"
        );
        Ok(preview)
    }

    fn backend_key(&self) -> Result<String> {
        use rustls::pki_types::{CertificateDer, pem::PemObject as _};
        let certificate_der = CertificateDer::from_pem_slice(&self.certificate)
            .context("The SSH session did not supply a valid public certificate")?;
        let (_, parsed) = x509_parser::parse_x509_certificate(&certificate_der)
            .map_err(|_| anyhow::anyhow!("The SSH-verified TLS certificate could not be read"))?;
        Ok(cords_protocol::messaging::hash(parsed.public_key().raw))
    }

    async fn enroll(
        &self,
        client: &mut Client,
        preview: &crate::client::JoinIdentity,
        code: Option<&str>,
        mut stage: impl FnMut(Stage) -> Result<()>,
    ) -> Result<String> {
        stage(Stage::EnrollOwner)?;
        client.enroll_deployed_server(preview, code).await?;
        client.dismiss_deployment_recovery(&self.id).await?;
        let owner = client.status().account_id;
        Ok(format!(
            "Server-reported name: {}\nServer-reported description: {}\nVerified owner account: {}\nCords signing fingerprint (matched over SSH): {}\nBackend TLS fingerprint (obtained over SSH): {}\nPublic TLS fingerprint: {}\n{}",
            preview.server_name,
            preview.description.as_deref().unwrap_or(""),
            owner,
            preview.server_id,
            self.backend_key()?,
            preview.tls_public_key,
            if self.routing_mode == 1 {
                preview.certificate_trust
            } else {
                "Public TLS fingerprint matched the backend over SSH"
            },
        ))
    }

    /// Recheck a saved deployment and enroll without running an installer.
    ///
    /// # Errors
    /// Returns an error if the endpoint, identity, SSH authorization or
    /// enrollment cannot be verified.
    pub async fn resume(
        &self,
        client: &mut Client,
        ssh: Option<(&DeploymentSession, &HostInventory)>,
        sudo: &str,
        mut stage: impl FnMut(Stage) -> Result<()>,
    ) -> Result<String> {
        stage(Stage::VerifyEndpoint)?;
        let preview = self.preview(client).await?;
        let code = if preview.ownership == "UNCLAIMED" {
            let (session, inventory) = ssh.context(
                "The endpoint is verified. Authenticate to the original SSH host to retrieve the owner bootstrap code",
            )?;
            self.read_bootstrap(session, inventory, sudo).await?
        } else {
            None
        };
        self.enroll(client, &preview, code.as_deref().map(String::as_str), stage)
            .await
    }

    async fn read_bootstrap(
        &self,
        session: &DeploymentSession,
        inventory: &HostInventory,
        sudo: &str,
    ) -> Result<Option<Zeroizing<String>>> {
        ensure!(
            session.target()
                == (
                    self.endpoint.host.as_str(),
                    self.endpoint.port,
                    self.endpoint.user.as_str()
                ),
            "Authenticate to the SSH host recorded for this deployment"
        );
        ensure!(
            uuid::Uuid::parse_str(&self.id)?.simple().to_string() == self.id,
            "Invalid saved deployment identifier"
        );
        let project = format!("cords-{}", self.id);
        let command = match self.method {
            Method::Docker => {
                let socket = self
                    .docker_endpoint
                    .as_deref()
                    .context("Missing saved Docker socket")?;
                ensure!(
                    socket == "unix:///var/run/docker.sock"
                        || socket
                            .strip_prefix("unix:///run/user/")
                            .and_then(|path| path.strip_suffix("/docker.sock"))
                            .is_some_and(|uid| uid.parse::<u32>().is_ok()),
                    "Invalid saved Docker socket"
                );
                let docker = format!("docker --host '{socket}'");
                format!(
                    "set -e; id=$({docker} ps --filter 'label=com.docker.compose.project={project}' --filter 'label=com.docker.compose.service=cords-server' --format '{{{{.ID}}}}'); case \"$id\" in ''|*[!0-9a-f]*) exit 1;; esac; {docker} logs --tail 200 \"$id\""
                )
            }
            Method::Native => {
                format!("journalctl --no-pager --output=cat --lines=200 --unit={project}.service")
            }
        };
        let read = async |access| {
            let logs = privileged(
                session,
                access,
                sudo,
                &command,
                "Could not read the original Cords service logs",
            )
            .await?;
            docker::bootstrap_from_logs(&logs)
        };
        let (server_id, code) = match read(Access::Direct).await {
            Ok(evidence) => evidence,
            Err(error) if inventory.root => return Err(error),
            Err(_) if inventory.passwordless_sudo => read(Access::PasswordlessSudo).await?,
            Err(_) => {
                ensure!(
                    !sudo.is_empty() && !sudo.contains(['\r', '\n', '\0']),
                    "Enter the sudo password to read the original service logs"
                );
                read(Access::Sudo).await?
            }
        };
        ensure!(
            server_id == self.server_id,
            "The original Cords service signing identity has changed"
        );
        Ok(code)
    }
}

fn certificate_install_script(input: &str, output: &str, owner: &str) -> String {
    format!(
        r#"set -eu
umask 077
install -d -m 0700 -o '{owner}' "{output}"
for name in chain.pem key.pem ca.pem; do
    src="{input}/$name"
    dst="{output}/$name"
    if ! test -f "$src"; then
        test "$name" = ca.pem && continue
        exit 1
    fi
    tmp=$(mktemp "{output}/.certificate.XXXXXXXX")
    trap 'rm -f -- "$tmp"' EXIT
    install -m 0600 -o '{owner}' "$src" "$tmp"
    if ! ln -- "$tmp" "$dst" 2>/dev/null; then
        test ! -L "$dst" && cmp -s -- "$tmp" "$dst" || exit 1
    fi
    rm -f -- "$tmp"
    trap - EXIT
done"#
    )
}

async fn clear_certificate_inbox(session: &DeploymentSession, workspace: &str) -> Result<()> {
    let command = format!(
        "set -e; inbox=\"{workspace}/certificate-inbox\"; rm -f -- \"$inbox/chain.pem\" \"$inbox/key.pem\" \"$inbox/ca.pem\"; rmdir -- \"$inbox\""
    );
    run(
        session,
        &command,
        &[],
        "Could not remove temporary certificate files",
    )
    .await?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub enum Stage {
    VerifyImage,
    Prerequisites,
    WriteConfiguration,
    StartServices,
    VerifyReadiness,
    VerifyEndpoint,
    EnrollOwner,
}

impl Stage {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VerifyImage => "Verifying the Cords release signature",
            Self::Prerequisites => "Preparing host prerequisites",
            Self::WriteConfiguration => "Writing private deployment configuration",
            Self::StartServices => "Starting PostgreSQL and Cords",
            Self::VerifyReadiness => "Installation complete. Checking backend HTTPS readiness.",
            Self::VerifyEndpoint => "Backend ready. Verifying the client-facing HTTPS endpoint.",
            Self::EnrollOwner => {
                "Client-facing HTTPS verified. Enrolling this account as server owner."
            }
        }
    }
}

#[derive(Debug)]
enum Installer {
    Docker(docker::DockerPlan),
    Native(native::NativePlan),
}

pub(super) struct ReadyBackend {
    certificate: Vec<u8>,
    server_id: String,
    code: Option<Zeroizing<String>>,
}

impl ReadyBackend {
    fn new(certificate: &[u8], server_id: String, code: Option<Zeroizing<String>>) -> Result<Self> {
        Ok(Self {
            certificate: crate::client::server_tls::public_pem(certificate)
                .context("Could not read the SSH-verified public backend certificate")?,
            server_id,
            code,
        })
    }
}

pub struct Plan {
    installer: Installer,
    ready: Option<ReadyBackend>,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("id", &self.id())
            .field("backend_ready", &self.backend_ready())
            .finish_non_exhaustive()
    }
}

impl Plan {
    /// Prepare the selected backend for review.
    ///
    /// # Errors
    /// Returns an error for unsupported prerequisites or an unavailable artifact.
    pub async fn new(
        method: Method,
        session: &DeploymentSession,
        inventory: &HostInventory,
        name: &str,
        origin: &str,
        image: &str,
        options: Options,
    ) -> Result<Self> {
        let installer = match method {
            Method::Docker => {
                docker::DockerPlan::new(session, inventory, name, origin, image, options)
                    .await
                    .map(Installer::Docker)
            }
            Method::Native => {
                native::NativePlan::new(session, inventory, name, origin, image, options)
                    .await
                    .map(Installer::Native)
            }
        }?;
        Ok(Self {
            installer,
            ready: None,
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        match &self.installer {
            Installer::Docker(plan) => plan.id(),
            Installer::Native(plan) => plan.id(),
        }
    }

    #[must_use]
    pub fn needs_password(&self) -> bool {
        self.ready.is_none()
            && match &self.installer {
                Installer::Docker(plan) => plan.needs_password(),
                Installer::Native(plan) => plan.needs_password(),
            }
    }

    #[must_use]
    pub fn summary(&self) -> String {
        match &self.installer {
            Installer::Docker(plan) => plan.summary(),
            Installer::Native(plan) => plan.summary(),
        }
    }

    #[must_use]
    pub fn backend_ready(&self) -> bool {
        self.ready.is_some()
    }

    #[must_use]
    pub fn backend_certificate_pem(&self) -> Option<&str> {
        std::str::from_utf8(&self.ready.as_ref()?.certificate).ok()
    }

    /// Execute the approved plan using the backend chosen during review.
    ///
    /// # Errors
    /// Returns an error if confirmation or any deployment stage fails.
    pub async fn apply(
        &mut self,
        session: &DeploymentSession,
        client: &mut Client,
        confirmation: &str,
        sudo: &str,
        mut stage: impl FnMut(Stage) -> Result<()>,
    ) -> Result<String> {
        ensure!(
            confirmation == self.id(),
            "Review and confirm this installation first"
        );
        if self.ready.is_none() {
            self.ready = Some(match &self.installer {
                Installer::Docker(plan) => {
                    docker::apply(session, plan, confirmation, sudo, &mut stage).await?
                }
                Installer::Native(plan) => {
                    plan.apply(session, confirmation, sudo, &mut stage).await?
                }
            });
        }
        let ready = self
            .ready
            .as_ref()
            .context("Backend readiness is unavailable")?;
        let (method, options, origin, docker_endpoint) = match &self.installer {
            Installer::Docker(plan) => (
                Method::Docker,
                &plan.options,
                &plan.origin,
                Some(plan.docker_endpoint.clone()),
            ),
            Installer::Native(plan) => (Method::Native, &plan.options, &plan.origin, None),
        };
        let (host, port, user) = session.target();
        let record = Recovery {
            id: self.id().to_owned(),
            method,
            endpoint: SshEndpoint::new(host, port, user)?,
            origin: origin.to_string(),
            backend_port: options.listener(origin)?,
            routing_mode: if options.terminating_proxy {
                1
            } else if options.backend_port.is_some() {
                2
            } else {
                0
            },
            upstream_name: options.proxy_name.clone(),
            proxy_address: options.proxy_address.clone(),
            administrator_certificate: options.administrator.is_some(),
            certificate: ready.certificate.to_vec(),
            server_id: ready.server_id.clone(),
            public_trust: options.public_trust(&ready.certificate),
            docker_endpoint,
        };
        let saved = client
            .deployment_recovery()
            .find(|saved| saved.id == record.id)
            .cloned();
        let record = if let Some(saved) = saved {
            saved
        } else {
            client.save_deployment_recovery(record.clone()).await?;
            record
        };
        stage(Stage::VerifyEndpoint)?;
        let preview = record.preview(client).await?;
        record
            .enroll(
                client,
                &preview,
                ready.code.as_deref().map(String::as_str),
                stage,
            )
            .await
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SshEndpoint {
    host: String,
    port: u16,
    user: String,
}

impl SshEndpoint {
    #[must_use]
    pub fn parts(&self) -> (&str, u16, &str) {
        (&self.host, self.port, &self.user)
    }
    /// Validate the target without accepting URL paths, user information, or commands.
    ///
    /// # Errors
    /// Returns an error for invalid host, port, or username.
    pub fn new(host: &str, port: u16, user: &str) -> Result<Self> {
        let host = host.trim();
        let address = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        let host = if let Ok(ip) = address.parse::<IpAddr>() {
            ip.to_string()
        } else {
            ensure!(
                !host.is_empty()
                    && host.len() <= 253
                    && host.trim_end_matches('.').split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    }),
                "Enter an SSH hostname or IP address"
            );
            host.to_ascii_lowercase()
        };
        ensure!(port != 0, "SSH port must be between 1 and 65535");
        let user = user.trim();
        ensure!(
            !user.is_empty() && user.len() <= 256 && !user.contains(char::is_control),
            "Enter an SSH username"
        );
        Ok(Self {
            host,
            port,
            user: user.into(),
        })
    }

    pub(crate) fn trust_key(&self) -> String {
        format!("[{}]:{}", self.host, self.port)
    }
}

pub enum SshAuthentication {
    Key {
        path: PathBuf,
        passphrase: Zeroizing<String>,
    },
    Password(Zeroizing<String>),
    Agent,
}

impl std::fmt::Debug for SshAuthentication {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SshAuthentication { .. }")
    }
}

#[derive(Clone, Debug)]
pub struct HostKeyReview {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub previous: Option<String>,
}

#[derive(Debug)]
pub enum ConnectionTest {
    ReviewHost(HostKeyReview),
    Authenticated(HostInventory, DeploymentSession),
}

pub struct DeploymentSession(client::Handle<HostVerifier>, SshEndpoint);

impl std::fmt::Debug for DeploymentSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DeploymentSession { .. }")
    }
}

impl DeploymentSession {
    #[must_use]
    pub fn target(&self) -> (&str, u16, &str) {
        (&self.1.host, self.1.port, &self.1.user)
    }
    /// Check sudo authentication with a no-op. Keep the password on SSH stdin.
    ///
    /// # Errors
    /// Returns a timeout, transport error, or rejected sudo authentication.
    pub async fn verify_sudo(&self, mut password: Zeroizing<String>) -> Result<()> {
        ensure!(
            !password.contains(['\r', '\n', '\0']),
            "Enter a single-line sudo password"
        );
        password.push('\n');
        tokio::time::timeout(Duration::from_secs(15), async {
            let mut channel = self.0.channel_open_session().await?;
            channel.exec(true, "sudo -k -S -p '' -- true").await?;
            channel.data(password.as_bytes()).await?;
            drop(password);
            channel.eof().await?;
            let mut exit = None;
            while let Some(message) = channel.wait().await {
                if let ChannelMsg::ExitStatus { exit_status } = message {
                    exit = Some(exit_status);
                }
            }
            ensure!(
                exit == Some(0),
                "Sudo authentication failed or the account lacks permission"
            );
            Ok(())
        })
        .await
        .context("Sudo authentication timed out")?
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Direct,
    PasswordlessSudo,
    Sudo,
}

async fn privileged(
    session: &DeploymentSession,
    access: Access,
    sudo: &str,
    command: &str,
    error: &str,
) -> Result<Zeroizing<Vec<u8>>> {
    if access == Access::Direct {
        return run(session, command, &[], error).await;
    }
    // Expand the project path with the SSH user's HOME, independently of sudo.
    let command = command.replace("$HOME", "${CORDS_DEPLOYMENT_HOME}");
    let escaped = command.replace('\'', "'\"'\"'");
    let flags = if access == Access::Sudo {
        "-k -S -p ''"
    } else {
        "-n"
    };
    let command = format!("sudo {flags} -- env CORDS_DEPLOYMENT_HOME=\"$HOME\" sh -c '{escaped}'");
    let input = Zeroizing::new(if access == Access::Sudo {
        format!("{sudo}\n")
    } else {
        String::new()
    });
    run(session, &command, input.as_bytes(), error).await
}

async fn run(
    session: &DeploymentSession,
    command: &str,
    input: &[u8],
    error: &str,
) -> Result<Zeroizing<Vec<u8>>> {
    tokio::time::timeout(Duration::from_secs(360), async {
        let mut channel = session.0.channel_open_session().await?;
        channel.exec(true, command).await?;
        if !input.is_empty() {
            channel.data(input).await?;
        }
        channel.eof().await?;
        let mut output = Zeroizing::new(Vec::new());
        let mut status = None;
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } if output.len() + data.len() <= 512 * 1024 => {
                    output.extend_from_slice(&data)
                }
                ChannelMsg::Data { .. } => bail!("Remote command output exceeded 512 KiB"),
                ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                _ => (),
            }
        }
        ensure!(status == Some(0), "{error}");
        Ok(output)
    })
    .await
    .context("The remote operation timed out; review the existing deployment before retrying")?
}

#[derive(Debug)]
pub struct HostInventory {
    pub architecture: String,
    pub distribution: String,
    pub distribution_like: String,
    pub distribution_version: String,
    pub distribution_codename: String,
    pub root: bool,
    pub docker: bool,
    pub compose: bool,
    pub docker_access: bool,
    pub passwordless_sudo: bool,
    pub(crate) docker_endpoint: Option<String>,
}

const INVENTORY_COMMAND: &str = "set -e; uname -m; uid=$(id -u); printf '%s\n' \"$uid\"; \
    if command -v docker >/dev/null 2>&1; then echo yes; else echo no; fi; \
    if docker compose version >/dev/null 2>&1; then echo yes; else echo no; fi; \
    if docker --host unix:///var/run/docker.sock info >/dev/null 2>&1; then echo system; \
    elif docker --host \"unix:///run/user/$uid/docker.sock\" info >/dev/null 2>&1; then echo rootless; \
    else echo none; fi; \
    if sudo -n -k -- true >/dev/null 2>&1; then echo yes; else echo no; fi; cat /etc/os-release";

impl HostInventory {
    fn parse(text: &str) -> Result<Self> {
        let mut lines = text.lines();
        let architecture = lines
            .next()
            .context("Missing remote architecture")?
            .to_owned();
        let uid: u32 = lines.next().context("Missing remote account ID")?.parse()?;
        let flag = |line| match line {
            Some("yes") => Ok(true),
            Some("no") => Ok(false),
            _ => anyhow::bail!("Invalid remote prerequisite result"),
        };
        let docker = flag(lines.next())?;
        let compose = flag(lines.next())?;
        let docker_endpoint = match lines.next() {
            Some("system") => Some("unix:///var/run/docker.sock".into()),
            Some("rootless") => Some(format!("unix:///run/user/{uid}/docker.sock")),
            Some("none") => None,
            _ => anyhow::bail!("Invalid Docker socket inventory"),
        };
        let passwordless_sudo = flag(lines.next())?;
        let fields: std::collections::BTreeMap<_, _> =
            lines.filter_map(|line| line.split_once('=')).collect();
        let field = |name| {
            fields
                .get(name)
                .map_or("", |value| value.trim_matches(['"', '\'']))
                .to_owned()
        };
        let distribution = field("ID");
        ensure!(
            !distribution.is_empty(),
            "The remote Linux distribution has no ID in /etc/os-release"
        );
        Ok(Self {
            architecture,
            distribution,
            distribution_like: field("ID_LIKE"),
            distribution_version: field("VERSION_ID"),
            distribution_codename: field("VERSION_CODENAME"),
            root: uid == 0,
            docker,
            compose,
            docker_access: docker_endpoint.is_some(),
            docker_endpoint,
            passwordless_sudo,
        })
    }
}

struct HostVerifier {
    pin: Option<String>,
    observed: Arc<Mutex<Option<(String, String)>>>,
}

impl client::Handler for HostVerifier {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKey) -> Result<bool, Self::Error> {
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        if let Ok(mut state) = self.observed.lock() {
            *state = Some((key.algorithm().to_string(), fingerprint.clone()));
        }
        Ok(self.pin.as_deref() == Some(fingerprint.as_str()))
    }
}

pub(crate) async fn test_connection(
    endpoint: &SshEndpoint,
    authentication: SshAuthentication,
    pin: Option<&str>,
) -> Result<ConnectionTest> {
    let observed = Arc::new(Mutex::new(None));
    let handler = HostVerifier {
        pin: pin.map(str::to_owned),
        observed: observed.clone(),
    };
    let config = client::Config {
        inactivity_timeout: Some(Duration::from_secs(45)),
        keepalive_interval: Some(Duration::from_secs(10)),
        keepalive_max: 3,
        ..Default::default()
    };
    let connection = tokio::time::timeout(
        Duration::from_secs(15),
        client::connect(
            Arc::new(config),
            (endpoint.host.as_str(), endpoint.port),
            handler,
        ),
    )
    .await
    .context("SSH connection timed out")?;
    if let Some((algorithm, fingerprint)) = observed.lock().ok().and_then(|mut state| state.take())
        && pin != Some(fingerprint.as_str())
    {
        return Ok(ConnectionTest::ReviewHost(HostKeyReview {
            host: endpoint.host.clone(),
            port: endpoint.port,
            algorithm,
            fingerprint,
            previous: pin.map(str::to_owned),
        }));
    }
    let mut session = connection.context("Could not establish SSH transport")?;
    let accepted = match authentication {
        SshAuthentication::Key { path, passphrase } => {
            let key = tokio::task::spawn_blocking(move || {
                use std::io::Read as _;
                const LIMIT: u64 = 1024 * 1024;
                ensure!(
                    std::fs::metadata(&path)?.is_file(),
                    "Choose an SSH private key file"
                );
                let mut contents = Zeroizing::new(String::new());
                std::fs::File::open(path)?
                    .take(LIMIT + 1)
                    .read_to_string(&mut contents)?;
                ensure!(
                    contents.len() as u64 <= LIMIT,
                    "The SSH private key is too large"
                );
                decode_private_key(&contents, &passphrase)
            })
            .await??;
            let hash = session.best_supported_rsa_hash().await?.flatten();
            session
                .authenticate_publickey(
                    &endpoint.user,
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await?
                .success()
        }
        SshAuthentication::Password(password) => session
            .authenticate_password(&endpoint.user, password.as_str())
            .await?
            .success(),
        SshAuthentication::Agent => authenticate_agent(&mut session, &endpoint.user).await?,
    };
    ensure!(accepted, "The SSH server rejected these credentials");
    let channel = session.channel_open_session().await?;
    channel.exec(true, INVENTORY_COMMAND).await?;
    let (mut reader, mut output, mut exit) = (channel, Vec::new(), None);
    while let Some(message) = reader.wait().await {
        match message {
            ChannelMsg::Data { data } => {
                ensure!(
                    output.len() + data.len() <= 16 * 1024,
                    "Host inventory exceeded 16 KiB"
                );
                output.extend_from_slice(&data);
            }
            ChannelMsg::ExitStatus { exit_status } => exit = Some(exit_status),
            _ => (),
        }
    }
    ensure!(
        exit == Some(0),
        "SSH authentication succeeded, but Linux inventory failed"
    );
    let text = String::from_utf8(output).context("Host inventory is not UTF-8")?;
    Ok(ConnectionTest::Authenticated(
        HostInventory::parse(&text)?,
        DeploymentSession(session, endpoint.clone()),
    ))
}

fn decode_private_key(contents: &str, passphrase: &str) -> Result<russh::keys::PrivateKey> {
    russh::keys::decode_secret_key(contents, (!passphrase.is_empty()).then_some(passphrase))
        .map_err(|_| {
            anyhow::anyhow!(
                "Could not unlock or read the private key. Check its format and passphrase."
            )
        })
}

#[cfg(any(unix, windows))]
async fn authenticate_agent(
    session: &mut client::Handle<HostVerifier>,
    user: &str,
) -> Result<bool> {
    use russh::keys::agent::client::AgentClient;
    #[cfg(unix)]
    let mut agent = AgentClient::connect_env()
        .await
        .context("No SSH agent is available through SSH_AUTH_SOCK")?;
    #[cfg(windows)]
    let mut agent = tokio::time::timeout(
        Duration::from_secs(3),
        AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent"),
    )
    .await
    .context("The OpenSSH agent did not respond")?
    .context("The Windows OpenSSH agent is unavailable")?;
    let hash = session.best_supported_rsa_hash().await?.flatten();
    for identity in agent
        .request_identities()
        .await
        .context("Could not list SSH agent identities")?
    {
        if session
            .authenticate_publickey_with(user, identity.public_key().into_owned(), hash, &mut agent)
            .await?
            .success()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(not(any(unix, windows)))]
async fn authenticate_agent(
    _session: &mut client::Handle<HostVerifier>,
    _user: &str,
) -> Result<bool> {
    anyhow::bail!("SSH agent support is unavailable on this platform")
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn saved_deployment_survives_reopen_but_must_recheck_the_live_endpoint()
    -> anyhow::Result<()> {
        use super::{Client, Method, ReadyBackend, Recovery, SshEndpoint, Stage};
        let vault = tempfile::tempdir()?;
        let migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let password = b"vault test passphrase 8426";
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let origin = format!("https://{}", listener.local_addr()?);
        drop(listener);
        let fixture = rcgen::generate_simple_self_signed(vec!["backend.example.org".into()])?;
        let mixed_pem = format!(
            "{}{}",
            fixture.cert.pem(),
            fixture.signing_key.serialize_pem()
        );
        let certificate = ReadyBackend::new(
            mixed_pem.as_bytes(),
            "verified signing identity".into(),
            None,
        )?
        .certificate;
        assert!(
            !certificate
                .windows("PRIVATE KEY".len())
                .any(|part| part == b"PRIVATE KEY")
        );
        let record = Recovery {
            id: uuid::Uuid::now_v7().simple().to_string(),
            method: Method::Docker,
            endpoint: SshEndpoint::new("backend.example.org", 2222, "operator")?,
            origin: origin.clone(),
            backend_port: 4848,
            routing_mode: 1,
            upstream_name: "backend.example.org".into(),
            proxy_address: "192.0.2.10".into(),
            administrator_certificate: true,
            certificate: certificate.clone(),
            server_id: "verified signing identity".into(),
            public_trust: None,
            docker_endpoint: Some("unix:///var/run/docker.sock".into()),
        };
        let mut client = Client::open(vault.path(), &migrations, Some(password), None).await?;
        client.save_deployment_recovery(record.clone()).await?;
        client
            .save_deployment_proxy_address(&record.id, "192.0.2.11".into())
            .await?;
        drop(client);

        let mut client = Client::open(vault.path(), &migrations, Some(password), None).await?;
        let restored = client.deployment_recovery().next().unwrap().clone();
        assert_eq!(restored.id, record.id);
        assert_eq!(restored.origin, origin);
        assert_eq!(
            restored.endpoint.parts(),
            ("backend.example.org", 2222, "operator")
        );
        assert_eq!(restored.certificate, certificate);
        assert_eq!(restored.proxy_address, "192.0.2.11");
        assert_eq!(restored.upstream_name, "backend.example.org");
        let mut stages = Vec::new();
        let error = restored
            .resume(&mut client, None, "", |stage| {
                stages.push(stage);
                Ok(())
            })
            .await
            .unwrap_err();
        assert!(error.to_string().contains("client-facing HTTPS endpoint"));
        assert!(matches!(stages.as_slice(), [Stage::VerifyEndpoint]));
        assert!(client.deployment_recovery().next().is_some());
        client.dismiss_deployment_recovery(&record.id).await?;
        drop(client);
        let client = Client::open(vault.path(), &migrations, Some(password), None).await?;
        assert!(client.deployment_recovery().next().is_none());
        Ok(())
    }

    use super::*;
    use russh::{
        Channel, ChannelId,
        keys::{
            PrivateKey,
            ssh_key::{
                LineEnding,
                private::{Ed25519Keypair, KeypairData},
            },
        },
        server::{self, Auth, Server as _, Session},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn opens_encrypted_putty_v2_and_v3_keys() -> Result<()> {
        for (fixture, algorithm) in [
            (
                include_str!("../tests/fixtures/ssh/rsa-encrypted-v2.ppk"),
                "ssh-rsa",
            ),
            (
                include_str!("../tests/fixtures/ssh/ed25519-encrypted-v3.ppk"),
                "ssh-ed25519",
            ),
        ] {
            assert!(decode_private_key(fixture, "wrong passphrase").is_err());
            assert_eq!(
                decode_private_key(fixture, "123")?.algorithm().as_str(),
                algorithm
            );
        }
        Ok(())
    }

    #[derive(Clone)]
    struct Fixture {
        auth_attempts: Arc<AtomicUsize>,
        allowed_keys: Vec<PublicKey>,
        sudo_channel: Option<ChannelId>,
        sudo_input: Vec<u8>,
    }

    impl server::Server for Fixture {
        type Handler = Self;

        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            self.clone()
        }
    }

    impl server::Handler for Fixture {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            self.auth_attempts.fetch_add(1, Ordering::Relaxed);
            Ok(if user == "fixture" && password == "synthetic-password" {
                Auth::Accept
            } else {
                Auth::Reject {
                    proceed_with_methods: None,
                    partial_success: false,
                }
            })
        }

        async fn auth_publickey(
            &mut self,
            user: &str,
            key: &PublicKey,
        ) -> Result<Auth, Self::Error> {
            self.auth_attempts.fetch_add(1, Ordering::Relaxed);
            Ok(
                if user == "fixture"
                    && self
                        .allowed_keys
                        .iter()
                        .any(|allowed| key.key_data() == allowed.key_data())
                {
                    Auth::Accept
                } else {
                    Auth::Reject {
                        proceed_with_methods: None,
                        partial_success: false,
                    }
                },
            )
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            command: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if command == b"sudo -k -S -p '' -- true" {
                self.sudo_channel = Some(channel);
                self.sudo_input.clear();
                return session.channel_success(channel);
            }
            assert_eq!(command, INVENTORY_COMMAND.as_bytes());
            session.channel_success(channel)?;
            session.data(
                channel,
                b"aarch64\n1000\nyes\nno\nnone\nno\nID=debian\nVERSION_ID=13\n".to_vec(),
            )?;
            session.exit_status_request(channel, 0)?;
            session.eof(channel)?;
            session.close(channel)
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            bytes: &[u8],
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            assert_eq!(self.sudo_channel, Some(channel));
            self.sudo_input.extend_from_slice(bytes);
            Ok(())
        }

        async fn channel_eof(
            &mut self,
            channel: ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if self.sudo_channel == Some(channel) {
                session.exit_status_request(
                    channel,
                    u32::from(self.sudo_input != b"synthetic-sudo\n"),
                )?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn unknown_and_changed_keys_are_reviewed_before_authentication() -> Result<()> {
        let host_key = PrivateKey::new(
            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[17; 32])),
            "test host",
        )?;
        let auth_key = PrivateKey::new(
            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[29; 32])),
            "test account",
        )?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let endpoint = SshEndpoint::new("127.0.0.1", listener.local_addr()?.port(), "fixture")?;
        let auth_attempts = Arc::new(AtomicUsize::new(0));
        let protected = [
            (
                "v2.ppk",
                include_str!("../tests/fixtures/ssh/rsa-encrypted-v2.ppk"),
                "123",
            ),
            (
                "v3.ppk",
                include_str!("../tests/fixtures/ssh/ed25519-encrypted-v3.ppk"),
                "123",
            ),
            (
                "openssh",
                include_str!("../tests/fixtures/ssh/ed25519-openssh-encrypted"),
                "hunter42",
            ),
        ];
        let mut allowed_keys = vec![auth_key.public_key().clone()];
        for (_, key, passphrase) in protected {
            allowed_keys.push(decode_private_key(key, passphrase)?.public_key().clone());
        }
        let mut fixture = Fixture {
            auth_attempts: auth_attempts.clone(),
            allowed_keys,
            sudo_channel: None,
            sudo_input: Vec::new(),
        };
        let server = tokio::spawn(async move {
            fixture
                .run_on_socket(
                    Arc::new(server::Config {
                        keys: vec![host_key],
                        ..Default::default()
                    }),
                    &listener,
                )
                .await
        });
        let password = || SshAuthentication::Password(Zeroizing::new("synthetic-password".into()));
        let ConnectionTest::ReviewHost(first) =
            test_connection(&endpoint, password(), None).await?
        else {
            anyhow::bail!("unknown host was not stopped");
        };
        assert!(first.previous.is_none());
        assert!(
            matches!(test_connection(&endpoint, password(), Some("SHA256:changed")).await?,
            ConnectionTest::ReviewHost(review) if review.previous.as_deref() == Some("SHA256:changed"))
        );
        assert_eq!(auth_attempts.load(Ordering::Relaxed), 0);
        let ConnectionTest::Authenticated(inventory, session) =
            test_connection(&endpoint, password(), Some(&first.fingerprint)).await?
        else {
            anyhow::bail!("trusted host could not authenticate")
        };
        assert_eq!(inventory.architecture, "aarch64");
        assert_eq!(inventory.distribution, "debian");
        assert!(inventory.docker && !inventory.compose);
        assert!(
            session
                .verify_sudo(Zeroizing::new("wrong".into()))
                .await
                .is_err()
        );
        session
            .verify_sudo(Zeroizing::new("synthetic-sudo".into()))
            .await?;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("synthetic-key");
        std::fs::write(&path, auth_key.to_openssh(LineEnding::LF)?.as_bytes())?;
        let auth = SshAuthentication::Key {
            path,
            passphrase: Zeroizing::new(String::new()),
        };
        assert!(matches!(
            test_connection(&endpoint, auth, Some(&first.fingerprint)).await?,
            ConnectionTest::Authenticated(_, _)
        ));
        for (filename, contents, passphrase) in protected {
            let path = directory.path().join(filename);
            std::fs::write(&path, contents)?;
            let auth = SshAuthentication::Key {
                path,
                passphrase: Zeroizing::new(passphrase.into()),
            };
            assert!(
                matches!(
                    test_connection(&endpoint, auth, Some(&first.fingerprint)).await?,
                    ConnectionTest::Authenticated(_, _)
                ),
                "{filename} did not authenticate"
            );
        }
        server.abort();
        Ok(())
    }
}
