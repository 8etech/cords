//! Read-only compatibility checks for distribution-specific native installers.
use super::{DeploymentSession, HostInventory, run};
use anyhow::{Context as _, Result, bail, ensure};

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

    /// Check the prerequisites of the selected installer without changing host
    /// packages or refreshing repositories.
    ///
    /// # Errors
    /// Returns a reason when the host lacks systemd, a compatible glibc, or an
    /// available PostgreSQL package in its configured package sources.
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

        let package = self.postgres_package();
        let command = match self {
            Self::Debian13 => format!(
                "LC_ALL=C apt-cache policy {package} | grep -Eq '^[[:space:]]*Candidate:[[:space:]]*[0-9]'"
            ),
            Self::OpenSuseTumbleweed => format!(
                "LC_ALL=C zypper --non-interactive --no-refresh search --type package --match-exact {package} >/dev/null"
            ),
        };
        let unavailable = format!(
            "The configured package sources do not report {package}. Verify package availability on the host."
        );
        run(session, &command, &[], &unavailable).await?;
        Ok(())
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
