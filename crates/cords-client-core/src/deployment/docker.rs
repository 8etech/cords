//! Compose deployment using the repository's PostgreSQL and Cords OCI topology.
use super::{Access, DeploymentSession, HostInventory, Options, Stage, privileged, run};
use anyhow::{Context as _, Result, bail, ensure};
use cords_protocol::{ServerOrigin, messaging::encode};
use serde_json::{Value, json};
use std::{fmt, time::Duration};
use uuid::Uuid;
use zeroize::Zeroizing;

const RELEASE_REPOSITORY: &str = "ghcr.io/firebadnofire/cords";
const RELEASE_KEY: &str = include_str!("../../../../.forgejo/release-keys/cosign.pub");
const BOOTSTRAP_CODE_LENGTH: usize = 43;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_publishes_only_cords_and_keeps_both_data_volumes() -> Result<()> {
        let compose = render_compose(
            "image@sha256:digest",
            "linux/arm64",
            "https://host:4848",
            "Price $5",
            4848,
            "fixture-secret",
            &Options::new(0, false, "", "")?,
        )?;
        let value: Value = serde_json::from_str(&compose)?;
        let postgres = &value["services"]["postgres"];
        let cords = &value["services"]["cords-server"];
        assert!(postgres["ports"].is_null());
        assert_eq!(cords["ports"][0], "4848:4848");
        assert_eq!(cords["platform"], "linux/arm64");
        assert_eq!(cords["environment"]["CORDS_SERVER__NAME"], "Price $$5");
        assert_eq!(cords["volumes"][0], "server-data:/var/lib/cords");
        assert_eq!(
            cords["healthcheck"]["test"],
            json!([
                "CMD",
                "cords-server",
                "healthcheck",
                "--ca",
                "/var/lib/cords/tls-certificate.pem"
            ])
        );
        assert_eq!(
            postgres["volumes"][0],
            "postgres-data:/var/lib/postgresql/data"
        );
        assert!(prerequisite_commands(Prerequisites::Existing).is_empty());
        let compose_only = prerequisite_commands(Prerequisites::Debian {
            engine: false,
            compose: true,
        })
        .join("\n");
        assert!(compose_only.contains("--no-remove"));
        assert!(!compose_only.contains("docker.io"));
        assert!(!compose_only.contains("docker-cli"));
        assert!(!compose_only.contains("systemctl"));
        let debian_engine = prerequisite_commands(Prerequisites::Debian {
            engine: true,
            compose: false,
        })
        .join("\n");
        assert!(debian_engine.contains("docker.io docker-cli"));
        Ok(())
    }

    #[test]
    fn reads_bootstrap_fields_from_json_without_using_text_logs() -> Result<()> {
        let logs = format!(
            "server_id=untrusted\n{{\"fields\":{{\"message\":\"loaded persistent Cords server identity\",\"server_id\":\"expected\"}}}}\n{{\"fields\":{{\"claim_code\":\"{}\"}}}}\n",
            "a".repeat(43),
        );
        let (server, secret) = bootstrap_from_logs(logs.as_bytes())?;
        assert_eq!(server, "expected");
        assert!(secret.is_some());
        assert!(bootstrap_from_logs(b"untrusted").is_err());
        Ok(())
    }

    #[test]
    fn custom_certificate_metadata_uses_the_native_tls_configuration() -> Result<()> {
        let options = Options::new(
            5555,
            true,
            "Server.Example, 192.0.2.1, 2001:db8::1",
            "Org \"Lab\"",
        )?;
        assert_eq!(
            options.listener(&ServerOrigin::parse("https://server.example")?)?,
            5555
        );
        let tls = options.certificate_config("/var/lib/cords/admin-tls")?;
        assert!(tls.starts_with("\n[server.tls]\n"));
        assert!(
            tls.contains("subject_alt_names = [\"192.0.2.1\",\"2001:db8::1\",\"server.example\"]")
        );
        assert!(tls.contains("organization = \"Org \\\"Lab\\\"\""));
        assert!(Options::new(0, true, "", "").is_err());
        assert!(Options::new(0, false, "https://server.example", "").is_err());

        let compose = render_compose(
            "image@sha256:digest",
            "linux/amd64",
            "https://server.example",
            "Fixture",
            5555,
            "fixture-secret",
            &options,
        )?;
        let doc: Value = serde_json::from_str(&compose)?;
        assert_eq!(
            doc["services"]["cords-server"]["volumes"][1],
            "./server.toml:/opt/cords/server.toml:ro"
        );
        Ok(())
    }

    #[test]
    fn compose_checks_administrator_tls_with_the_backend_hostname_and_ca() -> Result<()> {
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};

        let directory = tempfile::tempdir()?;
        let mut root_params = CertificateParams::new(vec!["root.example".into()])?;
        root_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root_key = KeyPair::generate()?;
        let root_cert = root_params.self_signed(&root_key)?;
        let root = Issuer::new(root_params, root_key);
        let leaf_key = KeyPair::generate()?;
        let leaf =
            CertificateParams::new(vec!["backend.example".into()])?.signed_by(&leaf_key, &root)?;
        let chain = directory.path().join("chain.pem");
        let key = directory.path().join("key.pem");
        let ca = directory.path().join("ca.pem");
        std::fs::write(&chain, leaf.pem())?;
        std::fs::write(&key, leaf_key.serialize_pem())?;
        std::fs::write(&ca, root_cert.pem())?;

        let origin = "https://frontend.example";
        let files = super::super::certificate::CertificateFiles::load(&chain, &key, Some(&ca))?;
        let options =
            Options::new(5555, true, "", "")?.with_certificate(files, origin, "backend.example")?;
        let compose = render_compose(
            "image@sha256:digest",
            "linux/amd64",
            origin,
            "Fixture",
            5555,
            "fixture-secret",
            &options,
        )?;
        let doc: Value = serde_json::from_str(&compose)?;
        assert_eq!(
            doc["services"]["cords-server"]["healthcheck"]["test"],
            json!([
                "CMD",
                "cords-server",
                "healthcheck",
                "--url",
                "https://backend.example/health/ready",
                "--connect-to",
                "127.0.0.1:4848",
                "--ca",
                "/var/lib/cords/admin-tls/ca.pem"
            ])
        );
        Ok(())
    }

    #[test]
    fn confirmation_is_bound_to_the_reviewed_target_and_plan() -> Result<()> {
        let mut plan = DockerPlan {
            id: "fixture-plan".into(),
            project: "cords-fixture-plan".into(),
            target: ("fixture.example".into(), 2222, "operator".into()),
            origin: ServerOrigin::parse("https://fixture.example:4848")?,
            image: "fixture-image".into(),
            image_key: RELEASE_KEY.into(),
            development_image: false,
            platform: "linux/amd64",
            docker_endpoint: "unix:///var/run/docker.sock".into(),
            server_name: "Fixture".into(),
            port: 4848,
            access: Access::Sudo,
            install: Prerequisites::Existing,
            compose: Zeroizing::new(String::new()),
            options: Options::default(),
            server_config: None,
        };
        let exact = ("fixture.example", 2222, "operator");
        assert!(plan.authorize(exact, "stale-plan", "test-only").is_err());
        assert!(
            plan.authorize(("fixture.example", 22, "operator"), plan.id(), "test-only")
                .is_err()
        );
        assert!(
            plan.authorize(("fixture.example", 2222, "another"), plan.id(), "test-only")
                .is_err()
        );
        assert!(plan.authorize(exact, plan.id(), "two\nlines").is_err());
        assert!(plan.authorize(exact, plan.id(), "").is_err());
        plan.authorize(exact, plan.id(), "test-only")?;
        plan.install = Prerequisites::Ubuntu {
            engine: true,
            compose: true,
        };
        let summary = plan.summary();
        assert!(summary.contains("docker.io"));
        assert!(summary.contains("docker-compose-plugin"));
        assert!(summary.contains("docker-compose-v2"));
        assert!(summary.contains("Enable and start the Docker system service if it is inactive."));
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prerequisites {
    Existing,
    Debian { engine: bool, compose: bool },
    Ubuntu { engine: bool, compose: bool },
}

impl Prerequisites {
    fn missing_packages(self) -> Option<(Option<&'static str>, Option<&'static str>)> {
        let (engine, compose, engine_packages, plugin) = match self {
            Self::Existing => return None,
            Self::Debian { engine, compose } => {
                (engine, compose, "docker.io docker-cli", "docker-compose")
            }
            Self::Ubuntu { engine, compose } => (engine, compose, "docker.io", "docker-compose-v2"),
        };
        Some((engine.then_some(engine_packages), compose.then_some(plugin)))
    }
}

pub struct DockerPlan {
    id: String,
    project: String,
    target: (String, u16, String),
    pub(super) origin: ServerOrigin,
    image: String,
    image_key: String,
    development_image: bool,
    platform: &'static str,
    pub(super) docker_endpoint: String,
    server_name: String,
    port: u16,
    access: Access,
    install: Prerequisites,
    compose: Zeroizing<String>,
    pub(super) options: Options,
    server_config: Option<String>,
}

impl fmt::Debug for DockerPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DockerPlan")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl DockerPlan {
    /// Prepare a deployment for review. This operation changes no remote state.
    ///
    /// # Errors
    /// Returns an error for unsupported architecture, prerequisites or configuration.
    pub async fn new(
        session: &DeploymentSession,
        inventory: &HostInventory,
        name: &str,
        origin: &str,
        image: &str,
        options: Options,
    ) -> Result<Self> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 100 && !name.contains(char::is_control),
            "Enter a server display name of 1 to 100 characters"
        );
        let origin = ServerOrigin::parse(origin).context("Enter a bare HTTPS server origin")?;
        let port = options.listener(&origin)?;
        let platform = match inventory.architecture.as_str() {
            "x86_64" | "amd64" => "linux/amd64",
            "aarch64" | "arm64" => "linux/arm64",
            _ => bail!("Docker deployment requires an AMD64 or ARM64 Linux host"),
        };
        let install = match (inventory.docker, inventory.compose) {
            (true, true) => Prerequisites::Existing,
            (docker, compose) => match (
                inventory.distribution.as_str(),
                inventory.distribution_version.as_str(),
            ) {
                ("debian", "13") => Prerequisites::Debian {
                    engine: !docker,
                    compose: !compose,
                },
                ("ubuntu", "24.04") => Prerequisites::Ubuntu {
                    engine: !docker,
                    compose: !compose,
                },
                _ => bail!(
                    "Install Docker Engine and Docker Compose v2 on this distribution, then test the connection again"
                ),
            },
        };
        let access = if inventory.root
            || (inventory.docker_access && install == Prerequisites::Existing && port >= 1024)
        {
            Access::Direct
        } else if inventory.passwordless_sudo {
            Access::PasswordlessSudo
        } else {
            Access::Sudo
        };
        let registry = Registry::load()?;
        let image = resolve_image(&registry, image, platform).await?;
        let id = Uuid::now_v7().simple().to_string();
        let docker_endpoint = if access == Access::Direct {
            inventory
                .docker_endpoint
                .clone()
                .unwrap_or_else(|| "unix:///var/run/docker.sock".into())
        } else {
            "unix:///var/run/docker.sock".into()
        };
        let project = format!("cords-{id}");
        let password = Zeroizing::new(encode(cords_crypto::protection::random_key().as_ref()));
        let tls = options.certificate_config("/var/lib/cords/admin-tls")?;
        let server_config = (!tls.is_empty())
            .then(|| format!("{}{tls}", include_str!("../../../../deploy/server.toml")));
        let compose = render_compose(
            &image,
            platform,
            origin.as_str(),
            name,
            port,
            &password,
            &options,
        )?;
        let (host, ssh_port, user) = session.target();
        Ok(Self {
            id,
            project,
            target: (host.into(), ssh_port, user.into()),
            origin,
            image,
            image_key: registry.key,
            development_image: registry.development,
            platform,
            docker_endpoint,
            server_name: name.into(),
            port,
            access,
            install,
            compose,
            options,
            server_config,
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn needs_password(&self) -> bool {
        self.access == Access::Sudo
    }

    fn authorize(&self, target: (&str, u16, &str), confirmation: &str, sudo: &str) -> Result<()> {
        ensure!(
            confirmation == self.id
                && target
                    == (
                        self.target.0.as_str(),
                        self.target.1,
                        self.target.2.as_str()
                    ),
            "Review and confirm this installation first"
        );
        ensure!(
            !self.needs_password() || (!sudo.is_empty() && !sudo.contains(['\r', '\n', '\0'])),
            "Enter your sudo password"
        );
        Ok(())
    }

    #[must_use]
    pub fn summary(&self) -> String {
        let (host, port, user) = &self.target;
        let prerequisites = if let Some((engine, compose)) = self.install.missing_packages() {
            let mut changes = vec!["Refresh the APT package index.".into()];
            if let Some(packages) = engine {
                changes.push(format!(
                    "Install {}. Enable and start the Docker system service if it is inactive.",
                    packages
                        .split_ascii_whitespace()
                        .collect::<Vec<_>>()
                        .join(" and "),
                ));
            }
            if let Some(fallback) = compose {
                changes.push(format!(
                    "If Compose is still missing, install docker-compose-plugin when available, otherwise {fallback}."
                ));
            }
            changes.join("\n")
        } else {
            "Use the existing Docker Engine and Compose.".into()
        };
        format!(
            "{} on {}\nSSH: {}@{}:{}\nImage: {} ({})\nHTTPS: port {} on all host interfaces{}\n{}\nVerify the image with Cosign and the {}. Create project {} and private configuration under ~/.local/share/cords-deployments, with separate persistent Cords and PostgreSQL volumes.",
            self.server_name,
            self.origin,
            user,
            host,
            port,
            self.image,
            self.platform,
            self.port,
            format!(
                "{}{}",
                self.options.review(),
                if self.options.administrator.is_some() {
                    "\nCertificate files will be stored in the Cords data volume at /var/lib/cords/admin-tls."
                } else {
                    ""
                }
            ),
            prerequisites,
            if self.development_image {
                "explicitly configured development key"
            } else {
                "Cords release key"
            },
            self.project
        )
    }
}

pub(super) struct Registry {
    repository: String,
    pub(super) key: String,
    ca: Option<reqwest::Certificate>,
    pub(super) development: bool,
}

impl Registry {
    pub(super) fn load() -> Result<Self> {
        #[cfg(debug_assertions)]
        if let Ok(repository) = std::env::var("CORDS_DEV_OCI_REPOSITORY") {
            let (authority, path) = repository
                .split_once('/')
                .context("Enter the development registry and repository path")?;
            let authority = ServerOrigin::parse(&format!("https://{authority}"))?;
            ensure!(
                authority
                    .as_str()
                    .strip_prefix("https://")
                    .is_some_and(|normalized| {
                        normalized
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".:-[]".contains(&b))
                    })
                    && path.split('/').all(|segment| {
                        !segment.is_empty()
                            && segment != "."
                            && segment != ".."
                            && segment.bytes().all(|b| {
                                b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)
                            })
                    }),
                "Invalid development registry repository"
            );
            let repository = format!(
                "{}/{path}",
                authority.as_str().trim_start_matches("https://")
            );
            let key = std::fs::read_to_string(
                std::env::var_os("CORDS_DEV_OCI_SIGNING_PUB")
                    .context("A development verification public key is required")?,
            )?;
            ensure!(
                !key.contains("PRIVATE KEY") && key.starts_with("-----BEGIN PUBLIC KEY-----"),
                "The development OCI key must be a PEM public key"
            );
            let ca = std::fs::read(
                std::env::var_os("CORDS_DEV_OCI_TLS_CA")
                    .context("A development registry TLS CA is required")?,
            )?;
            return Ok(Self {
                repository,
                key,
                ca: Some(reqwest::Certificate::from_pem(&ca)?),
                development: true,
            });
        }
        Ok(Self {
            repository: RELEASE_REPOSITORY.into(),
            key: RELEASE_KEY.into(),
            ca: None,
            development: false,
        })
    }
}

pub(super) async fn resolve_image(
    registry: &Registry,
    input: &str,
    platform: &str,
) -> Result<String> {
    use std::fmt::Write as _;
    let requested = input.trim();
    let reference = if requested.is_empty() {
        "latest".into()
    } else {
        let input = requested
            .strip_prefix(&registry.repository)
            .and_then(|value| value.strip_prefix('@'))
            .unwrap_or(requested);
        let hex = input
            .strip_prefix("sha256:")
            .context("Enter an official Cords image SHA-256 digest")?;
        ensure!(
            hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "The Cords image digest must contain 64 hexadecimal digits"
        );
        format!("sha256:{}", hex.to_ascii_lowercase())
    };
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none());
    if let Some(ca) = &registry.ca {
        builder = builder.add_root_certificate(ca.clone());
    }
    let http = builder.build()?;
    let (host, path) = registry
        .repository
        .split_once('/')
        .context("Invalid release repository")?;
    let mut request = http.get(format!("https://{host}/v2/{path}/manifests/{reference}"))
        .header(reqwest::header::ACCEPT, "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json");
    if !registry.development {
        let token: Value = http
            .get("https://ghcr.io/token")
            .query(&[
                ("service", "ghcr.io"),
                ("scope", "repository:firebadnofire/cords:pull"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        request = request.bearer_auth(
            token["token"]
                .as_str()
                .context("The registry did not provide anonymous Cords image access")?,
        );
    }
    let mut response = request
        .send()
        .await?
        .error_for_status()
        .context("The requested Cords container release is unavailable")?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 1024 * 1024,
            "The Cords release manifest exceeded 1 MiB"
        );
        bytes.extend_from_slice(&chunk);
    }
    let architecture = platform.trim_start_matches("linux/");
    let manifest: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        manifest["manifests"]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|entry| {
                entry["platform"]["os"] == "linux"
                    && entry["platform"]["architecture"] == architecture
            })),
        "The official Cords release does not list an image for {platform}"
    );
    let mut resolved = String::from("sha256:");
    for byte in cords_protocol::messaging::decode(&cords_protocol::messaging::hash(&bytes))? {
        write!(resolved, "{byte:02x}")?;
    }
    ensure!(
        reference == "latest" || resolved == reference,
        "Registry manifest digest does not match the requested Cords release"
    );
    Ok(format!("{}@{resolved}", registry.repository))
}

fn render_compose(
    image: &str,
    platform: &str,
    origin: &str,
    name: &str,
    port: u16,
    password: &str,
    options: &Options,
) -> Result<Zeroizing<String>> {
    // JSON is a valid Compose document. Literal dollar signs in user input
    // must survive Compose interpolation.
    let name = name.replace('$', "$$");
    let mut server_mounts = vec!["server-data:/var/lib/cords"];
    if options.uses_custom_tls_config() {
        server_mounts.push("./server.toml:/opt/cords/server.toml:ro");
    }
    let mut healthcheck = vec!["CMD".into(), "cords-server".into()];
    if options.administrator.is_some() {
        healthcheck.extend(options.readiness_args(4848, "/var/lib/cords"));
    } else {
        healthcheck.extend(
            ["healthcheck", "--ca", "/var/lib/cords/tls-certificate.pem"].map(str::to_owned),
        );
    }
    let document = json!({
        "services": {
            "postgres": {
                "image": "docker.io/library/postgres:17-bookworm", "platform": platform,
                "restart": "unless-stopped",
                "environment": { "POSTGRES_DB": "cords", "POSTGRES_USER": "cords", "POSTGRES_PASSWORD": password },
                "volumes": ["postgres-data:/var/lib/postgresql/data"],
                "healthcheck": { "test": ["CMD", "pg_isready", "-U", "cords", "-d", "cords"],
                    "interval": "5s", "timeout": "3s", "retries": 20 },
            },
            "cords-server": {
                "image": image, "platform": platform, "restart": "unless-stopped",
                "command": ["--config", "/opt/cords/server.toml", "serve", "--migrate"],
                "environment": {
                    "CORDS_SERVER__NAME": name, "CORDS_SERVER__PUBLIC_ORIGIN": origin,
                    "CORDS_DATABASE__URL": format!("postgres://cords:{password}@postgres:5432/cords"),
                },
                "depends_on": { "postgres": { "condition": "service_healthy" } },
                "volumes": server_mounts, "ports": [format!("{port}:4848")],
                "healthcheck": { "test": healthcheck, "interval": "5s", "timeout": "4s", "retries": 24 },
            }
        },
        "volumes": { "server-data": {}, "postgres-data": {} }
    });
    Ok(Zeroizing::new(serde_json::to_string(&document)?))
}

/// Apply the exact plan reviewed in the UI. Cancellation takes effect between stages.
///
/// # Errors
/// Returns an error if confirmation, prerequisites, SSH execution or ownership enrollment fails.
pub(super) async fn apply(
    session: &DeploymentSession,
    plan: &DockerPlan,
    confirmation: &str,
    sudo: &str,
    mut stage: impl FnMut(Stage) -> Result<()>,
) -> Result<super::ReadyBackend> {
    plan.authorize(session.target(), confirmation, sudo)?;
    let directory = format!("$HOME/.local/share/cords-deployments/{}", plan.project);
    let image = &plan.image;
    stage(Stage::VerifyImage)?;
    let transparency = if plan.development_image {
        " --insecure-ignore-tlog"
    } else {
        ""
    };
    let verify = format!(
        "command -v cosign >/dev/null && cosign verify --key /dev/stdin{transparency} '{image}'"
    );
    run(
        session,
        &verify,
        plan.image_key.as_bytes(),
        "Install Cosign on the host and verify that the selected image is signed by Cords",
    )
    .await?;
    stage(Stage::Prerequisites)?;
    if plan.install != Prerequisites::Existing {
        for command in prerequisite_commands(plan.install) {
            privileged(
                session,
                plan.access,
                sudo,
                &command,
                "Docker prerequisite installation failed; inspect the host package manager",
            )
            .await?;
        }
    }
    let docker = format!("docker --host '{}'", plan.docker_endpoint);
    privileged(
        session,
        plan.access,
        sudo,
        &format!("{docker} compose version >/dev/null && {docker} info >/dev/null"),
        "Docker Compose or the Docker daemon is unavailable to the selected account",
    )
    .await?;
    stage(Stage::WriteConfiguration)?;
    if let Some(config) = &plan.server_config {
        write_config(
            session,
            &directory,
            "server.toml",
            "0644",
            config.as_bytes(),
        )
        .await?;
    }
    write_config(
        session,
        &directory,
        "compose.json",
        "0600",
        plan.compose.as_bytes(),
    )
    .await?;
    stage(Stage::StartServices)?;
    let compose = format!(
        "{docker} compose --project-name '{}' --file \"{directory}/compose.json\"",
        plan.project
    );
    privileged(
        session,
        plan.access,
        sudo,
        &format!("{compose} pull"),
        "Docker could not pull the reviewed image for this architecture",
    )
    .await?;
    privileged(session, plan.access, sudo, &format!(
        "test \"$({docker} image inspect --format '{{{{ index .Config.Labels \"chat.cords.native-https\" }}}}' '{image}')\" = 'v1'"
    ), "The selected signed release does not advertise native HTTPS support").await?;
    if plan.options.administrator.is_some() {
        privileged(session, plan.access, sudo, &format!(
            "test \"$({docker} image inspect --format '{{{{ index .Config.Labels \"chat.cords.local-https-readiness\" }}}}' '{image}')\" = 'v1'"
        ), "Select a Cords image that supports administrator certificate readiness checks").await?;
        plan.options.stage_certificate(session, &directory).await?;
        let install =
            super::certificate_install_script("/input", "/var/lib/cords/admin-tls", "4848");
        let install = install.replace('\'', "'\"'\"'");
        privileged(session, plan.access, sudo, &format!(
            "{compose} run --rm -T --no-deps --user 0 --volume \"{directory}/certificate-inbox:/input:ro\" --entrypoint /bin/sh cords-server -c '{install}'"
        ), "Could not install the certificate into the persistent Cords volume").await?;
        super::clear_certificate_inbox(session, &directory).await?;
    }
    privileged(session, plan.access, sudo, &format!("{compose} up -d --no-build --wait --wait-timeout 150"),
        "Compose could not start the project. Check the selected host port, image availability, disk space, and Docker service state").await?;
    stage(Stage::VerifyReadiness)?;
    let certificate = privileged(
        session,
        plan.access,
        sudo,
        &format!("{compose} exec -T cords-server cat /var/lib/cords/tls-certificate.pem"),
        "Could not retrieve the public deployment certificate over SSH",
    )
    .await?;
    let logs = privileged(
        session,
        plan.access,
        sudo,
        &format!(
            "set -e; id=$({compose} ps -q cords-server); case \"$id\" in ''|*[!0-9a-f]*) exit 1;; esac; {docker} logs --tail 200 \"$id\""
        ),
        "Could not retrieve the deployed Cords server identity over SSH",
    )
    .await?;
    let (server_id, code) = bootstrap_from_logs(&logs)?;
    super::ReadyBackend::new(&certificate, server_id, code)
}

pub(super) async fn write_config(
    session: &DeploymentSession,
    directory: &str,
    name: &str,
    mode: &str,
    contents: &[u8],
) -> Result<()> {
    let command = format!(
        r#"set -eu
umask 077
dir="{directory}"
mkdir -p -- "$dir"
tmp=$(mktemp "$dir/.{name}.XXXXXXXX")
trap 'rm -f -- "$tmp"' EXIT
cat > "$tmp"
chmod {mode} "$tmp"
if ! ln -- "$tmp" "$dir/{name}" 2>/dev/null; then
    test ! -L "$dir/{name}" && cmp -s -- "$tmp" "$dir/{name}" || exit 1
fi"#
    );
    run(
        session,
        &command,
        contents,
        "The deployment directory could not be written or contains a different configuration",
    )
    .await?;
    Ok(())
}

fn prerequisite_commands(install: Prerequisites) -> Vec<String> {
    let Some((engine, compose)) = install.missing_packages() else {
        return Vec::new();
    };
    let mut commands = vec!["apt-get update".into()];
    if let Some(packages) = engine {
        commands.push(format!(
            "DEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove --no-install-recommends {packages}"
        ));
    }
    if let Some(plugin) = compose {
        commands.push(format!(
            "if ! docker compose version >/dev/null 2>&1; then
if apt-cache show docker-compose-plugin >/dev/null 2>&1; then
DEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove --no-install-recommends docker-compose-plugin
else DEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove --no-install-recommends {plugin}
fi; fi"
        ));
    }
    if engine.is_some() {
        commands.push(
            "if ! systemctl is-active --quiet docker; then systemctl enable --now docker; fi"
                .into(),
        );
    }
    commands
}

pub(super) fn bootstrap_from_logs(logs: &[u8]) -> Result<(String, Option<Zeroizing<String>>)> {
    let mut identity = None;
    let mut code = None;
    for line in logs.split(|byte| *byte == b'\n') {
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let fields = &record["fields"];
        if matches!(
            fields["message"].as_str(),
            Some(
                "loaded persistent Cords server identity"
                    | "created a new persistent Cords server identity; verify that the data volume is durable"
            )
        ) {
            identity = fields["server_id"].as_str().map(str::to_owned);
        }
        if let Some(value) = fields["claim_code"].as_str()
            && value.len() == BOOTSTRAP_CODE_LENGTH
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            code = Some(Zeroizing::new(value.to_owned()));
        }
    }
    Ok((
        identity.context("No persistent Cords server identity was reported")?,
        code,
    ))
}
