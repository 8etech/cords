# Deploy a Cords server

## Choose an installation method

In the desktop sidebar, open **Add Server**, then **Create a Server**. Enter
the SSH host, port, user, and authentication method. Test the connection and
compare the SSH key fingerprint with a trusted record before accepting it.
Enter the public HTTPS origin and review the plan before confirming changes.

Docker is the default. It uses Docker Engine and Compose v2, a dedicated
Compose project, and separate persistent Cords and PostgreSQL volumes.
The wizard can install missing packages on Ubuntu 24.04 and Debian 13.
An existing Docker installation must expose a usable local Docker socket.

In **Advanced**, select **Native installation** for verified combinations.
The native installer verifies the same signed OCI artifact, extracts its
server binary and migrations with Skopeo and umoci, and runs Cords and its
private PostgreSQL instance as dedicated systemd services. The deployment
review lists the host packages and explains that PostgreSQL packages may
initialize the distribution's default service. On the verified Tumbleweed
snapshot, the plan also lists the deployment-specific SELinux changes.

On Debian, operators who already manage PostgreSQL cluster defaults can use
`create_main_cluster = false` in `/etc/postgresql-common/createcluster.conf`
to avoid automatic creation of a default cluster during package installation.
This setting is system-wide. The wizard leaves that policy under the
operator's control and uses its own private cluster.
[Debian pg_createcluster manual](https://manpages.debian.org/trixie/postgresql-common/pg_createcluster.1.en.html)

| Target | Recorded verification |
| --- | --- |
| Ubuntu 24.04 AMD64, Docker | Live development fixture with existing and missing prerequisites |
| Debian 13 ARM64, Docker | System-emulated live development fixture |
| Debian 13 AMD64, native | Live disposable VM |
| Debian 13 ARM64, native | System-emulated live development fixture |
| openSUSE Tumbleweed 20261210 AMD64, native | Live disposable VM with SELinux enforcing |

Native selection is available for verified AMD64 combinations when the host's
runtime and package checks pass. Physical ARM64, Raspberry Pi OS, and openSUSE
ARM64 acceptance remain pending. See the [acceptance record](reports/native-server-deployment.md)
for the exact builds, package hashes, and test scope.

## Privileges and persistent state

The installer can use an authorized root login, passwordless sudo, or a
separate interactive sudo password. Docker can use the SSH user's existing
Docker access when it suffices. Native installation and system package
changes require elevated privileges. Cosign must be available on the SSH host.

- Docker configuration lives under
  `~/.local/share/cords-deployments/<project>/`. Keep the project's Cords and
  PostgreSQL named volumes when recreating containers.
- Native deployments install binary and migration files under
  `/opt/cords-deployments/<project>/`, configuration under
  `/etc/cords-deployments/<project>/`, and persistent Cords and PostgreSQL
  state under `/var/lib/cords-deployments/<project>/`.
- The Cords state includes the persistent signing identity, TLS material,
  and encrypted attachment storage. The PostgreSQL instance uses a private
  Unix socket. Back up the database and Cords state together.

## HTTPS and reverse proxies

All Cords application endpoints use TLS 1.3. The wizard defaults to a
persistent self-signed certificate. Advanced settings allow extra DNS and IP
SANs and an optional organization. Choose **Use my own certificate** to
select or drop a PEM certificate chain, unencrypted PEM private key, and
optional CA bundle. Put the leaf certificate first, followed by its
intermediates. For a TLS-terminating proxy, enter the DNS name or IP the
proxy uses to verify the backend. The review shows certificate validity,
names, and the destination. The public proxy certificate is validated
separately using the desktop's trust configuration.

Docker stores these files at `/var/lib/cords/admin-tls/` in the Cords named
volume. Native deployment stores them at
`/var/lib/cords-deployments/<project>/server/admin-tls/`. They are readable
by the service identity. A retry reuses identical files and rejects different
files at those paths. Use the signed rotation workflow for later key changes.
Direct server installation can still set `certificate` and `private_key`
under `[server.tls]`.

When the backend certificate covers a DNS name or IP other than the local
listener address, probe the backend socket while verifying the certificate
against its own name. For example:

```sh
cords-server healthcheck --url https://cords.example.org/health/ready \
  --connect-to 127.0.0.1:4848 --ca /etc/cords/tls/backend-ca.pem
```

Omit `--ca` when the backend uses a CA trusted by the host.

For TLS passthrough, point the proxy at the reviewed backend port and forward
the TLS connection intact. For TLS termination, give the proxy a certificate
trusted by the desktop and configure a TLS 1.3 HTTPS upstream that verifies
the backend certificate and hostname. Forward WebSocket upgrades on the
HTTPS route. Keep the public HTTPS origin distinct from the upstream
address and port where appropriate.

The wizard checks the Cords signing fingerprint against the verified SSH
session. For direct HTTPS and TLS passthrough it also matches the endpoint's
TLS public key to the backend certificate. A terminating proxy has a
separately validated public certificate.

## Recover a deployment

Cancellation takes effect at an operation boundary. Use the retry action in
the same review to reuse the project and its files. If the dialog was closed,
inspect the original names, service state, port, and data before starting
another installation. Keep the existing volume or state directories.
Investigate an unexpected SSH or Cords fingerprint change before proceeding.

## Artifact trust

Use an immutable signed Cords image digest when selecting an explicit release.
The verifier checks the image index for the target platform. Production
verification uses the pinned Cords release policy. Development builds can
use an explicitly designated HTTPS registry, scoped CA, and separate
development signing credentials. See
[`scripts/build-development-oci.sh`](../scripts/build-development-oci.sh).
Production acceptance remains withheld.
