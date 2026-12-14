//! Distribution-specific native deployment using verified Cords OCI artifacts.
use super::{
    Access, DeploymentSession, HostInventory, Options, Stage,
    docker::{Registry, bootstrap_from_logs, resolve_image},
    privileged, run,
};
use crate::client::Client;
use anyhow::{Context as _, Result, bail, ensure};
use cords_protocol::ServerOrigin;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Debian13,
    OpenSuseTumbleweed,
}

impl Backend {
    /// Select a backend from the host's reported release. A matching release
    /// still needs a runtime and package probe before it can be installed.
    ///
    /// # Errors
    /// Returns an explanation when the architecture or release is unsupported.
    pub fn select(host: &HostInventory) -> Result<Self> {
        ensure!(
            matches!(
                host.architecture.as_str(),
                "x86_64" | "amd64" | "aarch64" | "arm64"
            ),
            "Native installation requires an AMD64 or ARM64 Linux host"
        );
        let matches_family = |family| {
            host.distribution_like
                .split_ascii_whitespace()
                .any(|id| id == family)
        };
        match host.distribution.as_str() {
            "debian" if host.distribution_version == "13" => Ok(Self::Debian13),
            "opensuse-tumbleweed" if is_snapshot(&host.distribution_version) => {
                Ok(Self::OpenSuseTumbleweed)
            }
            "raspbian"
                if matches_family("debian")
                    && host.distribution_version == "13"
                    && host.distribution_codename == "trixie" =>
            {
                Ok(Self::Debian13)
            }
            _ => bail!(
                "No native installer targets {} {}. Use Docker if available.",
                host.distribution,
                host.distribution_version,
            ),
        }
    }

    #[must_use]
    pub const fn postgres_package(self) -> &'static str {
        match self {
            Self::Debian13 => "postgresql-17",
            Self::OpenSuseTumbleweed => "postgresql17-server",
        }
    }

    #[must_use]
    pub fn verified_for(self, host: &HostInventory) -> bool {
        matches!(host.architecture.as_str(), "x86_64" | "amd64")
            && Self::select(host).ok() == Some(self)
            && match self {
                Self::Debian13 => true,
                Self::OpenSuseTumbleweed => host.distribution_version == "20261210",
            }
    }

    const fn postgres_bin(self) -> &'static str {
        match self {
            Self::Debian13 => "/usr/lib/postgresql/17/bin",
            Self::OpenSuseTumbleweed => "/usr/lib/postgresql17/bin",
        }
    }

    fn prerequisite_command(self) -> String {
        let packages = self.packages();
        match self {
            Self::Debian13 => format!(
                "apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends --no-remove {packages}"
            ),
            Self::OpenSuseTumbleweed => {
                format!("zypper --non-interactive install --no-recommends {packages}")
            }
        }
    }

    fn packages(self) -> String {
        let policy = if self == Self::OpenSuseTumbleweed {
            " policycoreutils-python-utils"
        } else {
            ""
        };
        format!("{} skopeo umoci{policy}", self.postgres_package())
    }

    /// Check the prerequisites of the selected installer without changing host
    /// packages or refreshing repositories.
    ///
    /// # Errors
    /// Returns a reason when the host lacks systemd, a compatible glibc, or an
    /// available required package in its configured package sources.
    pub async fn probe(self, session: &DeploymentSession) -> Result<()> {
        let runtime = run(
            session,
            "set -eu; LC_ALL=C getconf GNU_LIBC_VERSION; ps -p 1 -o comm=",
            &[],
            "Could not check the host's native runtime over SSH",
        )
        .await?;
        let mut runtime = std::str::from_utf8(&runtime)?.lines().map(str::trim);
        let glibc = runtime
            .next()
            .and_then(|line| line.strip_prefix("glibc "))
            .and_then(|version| version.split_once('.'))
            .and_then(|(major, minor)| {
                Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?))
            })
            .context("The native server requires a compatible GNU C library")?;
        ensure!(
            glibc >= (2, 36),
            "The native server requires glibc 2.36 or later"
        );
        ensure!(
            runtime.next() == Some("systemd"),
            "The native installer requires systemd"
        );

        let packages = self.packages();
        let query = match self {
            Self::Debian13 => {
                "LC_ALL=C apt-cache policy \"$package\" | grep -Eq '^[[:space:]]*Candidate:[[:space:]]*[0-9]'"
            }
            Self::OpenSuseTumbleweed => {
                "LC_ALL=C zypper --non-interactive --no-refresh search --type package --match-exact \"$package\" >/dev/null"
            }
        };
        let command = format!("set -e; for package in {packages}; do {query}; done");
        let unavailable = format!(
            "The configured package sources must report all of these packages: {packages}. Check the host's package metadata."
        );
        run(session, &command, &[], &unavailable).await?;
        Ok(())
    }
}

pub struct NativePlan {
    id: String,
    target: (String, u16, String),
    backend: Backend,
    access: Access,
    origin: ServerOrigin,
    port: u16,
    name: String,
    image: String,
    registry: Registry,
    architecture: &'static str,
    options: Options,
}

impl std::fmt::Debug for NativePlan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativePlan")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl NativePlan {
    /// Build a review plan without modifying the target.
    ///
    /// # Errors
    /// Returns an error for incompatible prerequisites or an unavailable artifact.
    pub async fn new(
        session: &DeploymentSession,
        host: &HostInventory,
        name: &str,
        origin: &str,
        image: &str,
        options: Options,
    ) -> Result<Self> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 100 && !name.contains(char::is_control),
            "Enter a server display name of 1 to 100 characters",
        );
        let backend = Backend::select(host)?;
        backend.probe(session).await?;
        let architecture = match host.architecture.as_str() {
            "x86_64" | "amd64" => "amd64",
            "aarch64" | "arm64" => "arm64",
            _ => bail!("Native installation requires AMD64 or ARM64"),
        };
        let origin = ServerOrigin::parse(origin).context("Enter a bare HTTPS server origin")?;
        let port = options.listener(&origin)?;
        let registry = Registry::load()?;
        let image = resolve_image(&registry, image, &format!("linux/{architecture}")).await?;
        let access = if host.root {
            Access::Direct
        } else if host.passwordless_sudo {
            Access::PasswordlessSudo
        } else {
            Access::Sudo
        };
        let (hostname, ssh_port, username) = session.target();
        Ok(Self {
            id: Uuid::now_v7().simple().to_string(),
            target: (hostname.into(), ssh_port, username.into()),
            backend,
            access,
            origin,
            port,
            name: name.into(),
            image,
            registry,
            architecture,
            options,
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

    #[must_use]
    pub fn summary(&self) -> String {
        let (host, port, user) = &self.target;
        let labels = if self.backend == Backend::OpenSuseTumbleweed {
            " When SELinux is active, label this instance's PostgreSQL data and socket directories."
        } else {
            ""
        };
        format!(
            "{} on {}\nSSH: {user}@{host}:{port}\nSigned image: {} (linux/{})\nUse the host package manager to ensure these packages are installed: {}. The PostgreSQL package may initialize its packaged default service.\nInstall dedicated Cords and PostgreSQL systemd services, with separate persistent data directories and a private PostgreSQL socket. Publish HTTPS on port {}.{labels}{}",
            self.name,
            self.origin,
            self.image,
            self.architecture,
            self.backend.packages(),
            self.port,
            format!(
                "{}{}",
                self.options.review(),
                if self.options.administrator.is_some() {
                    format!(
                        "\nCertificate files will be stored at /var/lib/cords-deployments/cords-{}/server/admin-tls.",
                        self.id
                    )
                } else {
                    String::new()
                }
            ),
        )
    }

    /// Apply the reviewed plan over the same authenticated SSH target.
    ///
    /// # Errors
    /// Returns an error if confirmation, artifact verification, installation,
    /// readiness checks or owner enrollment fails.
    pub async fn apply(
        &self,
        session: &DeploymentSession,
        client: &mut Client,
        confirmation: &str,
        sudo: &str,
        mut stage: impl FnMut(Stage) -> Result<()>,
    ) -> Result<String> {
        let (host, port, user) = &self.target;
        ensure!(
            confirmation == self.id && session.target() == (host.as_str(), *port, user.as_str()),
            "Review and confirm this installation first",
        );
        ensure!(
            !self.needs_password() || (!sudo.is_empty() && !sudo.contains(['\r', '\n', '\0'])),
            "Enter your sudo password",
        );
        let image = &self.image;
        let transparency = if self.registry.development {
            " --insecure-ignore-tlog"
        } else {
            ""
        };
        stage(Stage::VerifyImage)?;
        run(
            session,
            &format!("command -v cosign >/dev/null && cosign verify --key /dev/stdin{transparency} '{image}'"),
            self.registry.key.as_bytes(),
            "Install Cosign on the host and verify the selected Cords image signature",
        ).await?;

        stage(Stage::Prerequisites)?;
        privileged(
            session,
            self.access,
            sudo,
            &self.backend.prerequisite_command(),
            "The host package manager could not install the native prerequisites",
        )
        .await?;

        let project = format!("cords-{}", self.id);
        let workspace = format!("$HOME/.local/share/cords-deployments/{project}");
        let data = format!("/var/lib/cords-deployments/{project}/server");
        stage(Stage::WriteConfiguration)?;
        let unpack = format!(
            r#"set -eu
umask 077
directory="{workspace}"
mkdir -p -- "$directory"
scratch=$(mktemp -d "$directory/oci.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
skopeo --override-os linux --override-arch {} copy --quiet --preserve-digests 'docker://{image}' "oci:$scratch/image:cords"
umoci unpack --rootless --image "$scratch/image:cords" "$scratch/bundle"
test -x "$scratch/bundle/rootfs/usr/local/bin/cords-server"
test -d "$scratch/bundle/rootfs/opt/cords/migrations/postgres"
printf '%s\n' "${{scratch##*/}}"
trap - EXIT"#,
            self.architecture
        );
        let scratch = run(
            session,
            &unpack,
            &[],
            "Could not unpack the verified Cords image",
        )
        .await?;
        let scratch = std::str::from_utf8(&scratch)?.trim();
        ensure!(
            scratch.strip_prefix("oci.").is_some_and(
                |suffix| suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            ),
            "The remote unpack directory is invalid",
        );
        let files = SystemdFiles::new(self, &project)?;
        let install = files.install_command(&format!("{workspace}/{scratch}/bundle/rootfs"), image);
        let installed = privileged(
            session,
            self.access,
            sudo,
            &install,
            "Could not install the dedicated native service files",
        )
        .await;
        let cleanup = format!("rm -rf -- \"{workspace}/{scratch}\"");
        let discarded = run(
            session,
            &cleanup,
            &[],
            "Could not clean the temporary image files",
        )
        .await;
        installed?;
        discarded?;
        if self.options.administrator.is_some() {
            self.options.stage_certificate(session, &workspace).await?;
            let script = super::certificate_install_script(
                &format!("{workspace}/certificate-inbox"),
                &format!("{data}/admin-tls"),
                &files.service_user,
            );
            privileged(
                session,
                self.access,
                sudo,
                &script,
                "Could not install the certificate in the native Cords state directory",
            )
            .await?;
            super::clear_certificate_inbox(session, &workspace).await?;
        }

        stage(Stage::StartServices)?;
        privileged(
            session,
            self.access,
            sudo,
            &format!(
                "set -e; systemctl daemon-reload; systemctl reset-failed {project}-postgres.service {project}.service 2>/dev/null || true; systemctl enable --now {project}.service"
            ),
            "Could not start the native Cords service",
        )
        .await?;

        stage(Stage::VerifyReadiness)?;
        let args = self
            .options
            .readiness_args(self.port, &data)
            .into_iter()
            .map(|arg| format!("'{}'", arg.replace('\'', "'\"'\"'")))
            .collect::<Vec<_>>()
            .join(" ");
        let readiness = format!(
            "for attempt in $(seq 1 30); do if '/opt/cords-deployments/{project}/cords-server' {args} >/dev/null 2>&1; then exit 0; fi; sleep 2; done; exit 1",
        );
        privileged(
            session,
            self.access,
            sudo,
            &readiness,
            "Native Cords did not become ready over HTTPS",
        )
        .await?;
        let certificate = privileged(
            session,
            self.access,
            sudo,
            &format!("cat '/var/lib/cords-deployments/{project}/server/tls-certificate.pem'"),
            "Could not retrieve the public Cords certificate over SSH",
        )
        .await?;
        let logs = privileged(
            session,
            self.access,
            sudo,
            &format!("journalctl --no-pager --output=cat --lines=200 --unit={project}.service"),
            "Could not retrieve the persistent Cords identity over SSH",
        )
        .await?;
        let (server, code) = bootstrap_from_logs(&logs)?;
        self.options
            .verify_and_enroll(
                client,
                &self.origin,
                &certificate,
                &server,
                code.as_deref().map(String::as_str),
                stage,
            )
            .await
    }
}

struct SystemdFiles {
    project: String,
    service_user: String,
    selinux: bool,
    config: String,
    postgres_unit: String,
    server_unit: String,
}

impl SystemdFiles {
    fn new(plan: &NativePlan, project: &str) -> Result<Self> {
        let service_user = format!("cords-{}", &plan.id[..26]);
        let pg_bin = plan.backend.postgres_bin();
        let pg_state = format!("/var/lib/cords-deployments/{project}/postgres");
        let socket = format!("/run/{project}");
        let display_name = serde_json::to_string(&plan.name)?.replace('$', "\\u0024");
        let mut config = format!(
            r#"[server]
listen = "0.0.0.0:{}"
public_origin = {}
name = {}
join_policy = "moderator_approval"
data_dir = "/var/lib/cords-deployments/{project}/server"

[database]
url = "postgresql://localhost/postgres?host={socket}&user={service_user}"
migrations_dir = "/opt/cords-deployments/{project}/migrations"
"#,
            plan.port,
            serde_json::to_string(plan.origin.as_str())?,
            display_name,
        );
        config.push_str(&plan.options.certificate_config(&format!(
            "/var/lib/cords-deployments/{project}/server/admin-tls"
        ))?);
        let postgres_unit = format!(
            r#"[Unit]
Description=Cords private PostgreSQL instance
PartOf={project}.service

[Service]
User={service_user}
StateDirectory=cords-deployments/{project}/postgres
StateDirectoryMode=0700
RuntimeDirectory={project}
RuntimeDirectoryMode=0700
NoNewPrivileges=true
ProtectHome=true
ProtectSystem=strict
PrivateTmp=true
ExecStartPre=/bin/sh -c 'test -s {pg_state}/PG_VERSION || exec {pg_bin}/initdb -D {pg_state} --auth-local=peer --auth-host=scram-sha-256 --no-instructions'
ExecStart={pg_bin}/postgres -D {pg_state} -k {socket} -c listen_addresses=
ExecStartPost=/usr/bin/timeout 35 /bin/sh -c 'until {pg_bin}/pg_isready -q -h {socket} -d postgres; do sleep 1; done'
Restart=on-failure
"#
        );
        let bind_capability = if plan.port < 1024 {
            "AmbientCapabilities=CAP_NET_BIND_SERVICE\nCapabilityBoundingSet=CAP_NET_BIND_SERVICE\n"
        } else {
            "CapabilityBoundingSet=\n"
        };
        let server_unit = format!(
            r#"[Unit]
Description=Cords server
After=network-online.target {project}-postgres.service
Requires={project}-postgres.service

[Service]
User={service_user}
StateDirectory=cords-deployments/{project}/server
StateDirectoryMode=0700
NoNewPrivileges=true
ProtectHome=true
ProtectSystem=strict
PrivateTmp=true
{bind_capability}ExecStart=/opt/cords-deployments/{project}/cords-server --config /etc/cords-deployments/{project}/server.toml serve --migrate
Restart=on-failure

[Install]
WantedBy=multi-user.target
"#
        );
        Ok(Self {
            project: project.into(),
            service_user,
            selinux: plan.backend == Backend::OpenSuseTumbleweed,
            config,
            postgres_unit,
            server_unit,
        })
    }

    fn install_command(&self, rootfs: &str, image: &str) -> String {
        let project = &self.project;
        let user = &self.service_user;
        let line = |value: &str| value.replace('\'', "'\"'\"'");
        let config = line(&self.config);
        let postgres = line(&self.postgres_unit);
        let server = line(&self.server_unit);
        let labels = if self.selinux {
            format!(
                r#"if test -r /sys/fs/selinux/enforce; then
  database=/var/lib/cords-deployments/{project}/postgres
  socket=/run/{project}
  install -d -m 0700 -o '{user}' -g '{user}' "$database" "$socket"
  semanage fcontext -a -t postgresql_db_t "$database(/.*)?" ||
    semanage fcontext -m -t postgresql_db_t "$database(/.*)?"
  semanage fcontext -a -t postgresql_var_run_t "$socket(/.*)?" ||
    semanage fcontext -m -t postgresql_var_run_t "$socket(/.*)?"
  restorecon -R -- "$database" "$socket"
fi
"#
            )
        } else {
            String::new()
        };
        format!(
            r#"set -eu
umask 022
root=/opt/cords-deployments/{project}
conf=/etc/cords-deployments/{project}
install -d -m 0755 "$root" "$conf" "$root/migrations"
if test -f "$root/artifact"; then
  test "$(cat "$root/artifact")" = '{image}'
else
  ! id '{user}' >/dev/null 2>&1
  (set -C; printf '%s\n' '{image}' > "$root/artifact")
fi
if ! id '{user}' >/dev/null 2>&1; then
  useradd --system --user-group --no-create-home --shell /usr/sbin/nologin '{user}'
fi
{labels}install -m 0755 "{rootfs}/usr/local/bin/cords-server" "$root/cords-server"
install -m 0644 "{rootfs}/opt/cords/migrations/postgres/"*.sql "$root/migrations/"
printf '%s' '{config}' > "$conf/server.toml"
printf '%s' '{postgres}' > /etc/systemd/system/{project}-postgres.service
printf '%s' '{server}' > /etc/systemd/system/{project}.service"#,
        )
    }
}

fn is_snapshot(version: &str) -> bool {
    version.len() == 8 && version.as_bytes().iter().all(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_reference_backends_on_supported_architectures() -> Result<()> {
        for architecture in ["x86_64", "aarch64"] {
            for (release, backend) in [
                (
                    "ID=debian\nVERSION_ID=13\nVERSION_CODENAME=trixie",
                    Backend::Debian13,
                ),
                (
                    "ID=opensuse-tumbleweed\nID_LIKE=\"opensuse suse\"\nVERSION_ID=20261210",
                    Backend::OpenSuseTumbleweed,
                ),
            ] {
                let host = HostInventory::parse(&format!(
                    "{architecture}\n1000\nno\nno\nnone\nno\n{release}"
                ))?;
                assert_eq!(Backend::select(&host)?, backend);
                assert_eq!(backend.verified_for(&host), architecture == "x86_64");
            }
        }
        Ok(())
    }

    #[test]
    fn requires_a_compatible_release_and_64_bit_architecture() -> Result<()> {
        let trixie = "\n1000\nno\nno\nnone\nno\nID=raspbian\nID_LIKE=debian\nVERSION_ID=13\nVERSION_CODENAME=trixie";
        let host = HostInventory::parse(&format!("aarch64{trixie}"))?;
        assert_eq!(Backend::select(&host)?, Backend::Debian13);
        assert!(Backend::select(&HostInventory::parse(&format!("armv7l{trixie}"))?).is_err());
        let older = "x86_64\n1000\nno\nno\nnone\nno\nID=debian\nVERSION_ID=12";
        let unsupported =
            "aarch64\n1000\nno\nno\nnone\nno\nID=some-derivative\nID_LIKE=debian\nVERSION_ID=13";
        assert!(Backend::select(&HostInventory::parse(older)?).is_err());
        assert!(Backend::select(&HostInventory::parse(unsupported)?).is_err());
        Ok(())
    }
}
