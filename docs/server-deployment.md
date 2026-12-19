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

### Existing Docker-hosted Nginx

In **Advanced**, choose the HTTPS upstream or TLS passthrough mode. Open
**Nginx configuration example**, fill in the backend address as seen from the
Nginx container, then copy the preview or save it locally. The public hostname
and port come from the HTTPS origin. The upstream port comes from the
deployment review. Verify that the Nginx container can route to the private
backend address even if public and internal DNS return different addresses.

For HTTPS upstream mode, use a DNS SAN on the backend certificate for
`proxy_ssl_name`. The upstream connection can use a private IP. The wizard
can add this DNS SAN when it generates the backend certificate. After the
backend is ready, export its public certificate from the helper if it is
self-signed. For a CA-issued backend certificate, mount the applicable CA
bundle in Nginx. Mount the selected trust file read-only and set
`proxy_ssl_trusted_certificate` to its path **inside** the container. Keep
the frontend certificate and its key on Nginx. No frontend wildcard key is
needed on the Cords host.

Include the terminating example in the Nginx `http` context. It forwards
ordinary requests and encrypted attachment chunks over verified HTTPS and
forwards WebSocket upgrades on `/api/v1/events`. For passthrough, use the
`stream` context and a dedicated TCP listener, or merge the Cords backend
into an existing SNI routing configuration. Only one listener can own a
given address and port. In passthrough mode Cords serves a certificate for
the public name.

Adjust the example to your existing listener and mounted paths. From the
proxy administrator's console, validate it with `docker exec <nginx-container>
nginx -t` before reloading it with `docker exec <nginx-container> nginx -s reload`.
The wizard only writes examples to a local path selected by the operator.

The terminating example uses this upstream pattern inside the public
`server` block. The frontend `listen … ssl` and certificate directives
remain part of that block.

```nginx
proxy_ssl_protocols TLSv1.3;
proxy_ssl_verify on;
proxy_ssl_verify_depth 4;
proxy_ssl_server_name on;
proxy_ssl_name backend.example.org;
proxy_ssl_trusted_certificate /etc/nginx/tls/cords-backend-trust.pem;
proxy_http_version 1.1;
client_max_body_size 8m;
proxy_request_buffering off;

location / {
    proxy_pass https://192.0.2.10:4848;
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto https;
}
location = /api/v1/events {
    proxy_pass https://192.0.2.10:4848;
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto https;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection upgrade;
    proxy_read_timeout 300s;
}
```

A dedicated passthrough listener can use the following inside `stream`.

```nginx
server {
    listen 443;
    proxy_pass 192.0.2.10:4848;
}
```

[Nginx HTTPS upstream settings](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_ssl_verify) ·
[WebSocket proxying](https://nginx.org/en/docs/http/websocket.html) ·
[Stream proxying](https://nginx.org/en/docs/stream/ngx_stream_proxy_module.html)

## Verify live updates

For live desktop updates, the same public origin must support WSS on
`/api/v1/events`. TLS passthrough carries the upgrade to Cords unchanged.
A terminating proxy must forward the upgrade over its verified HTTPS upstream.
If the upgrade temporarily fails, the desktop retries in the background
and reconciles activity over HTTPS. When checking a proxy, correlate an
HTTP 101 response with delivery in an independent recipient session.

For direct HTTPS and TLS passthrough, launch the desktop with
`CORDS_LIVE_DIAGNOSTICS=1` and capture standard error. An `upgraded` line
means the authenticated WebSocket handshake and subprotocol check succeeded.
An `activity` line means the client received a valid route notification.
Match the server ID in those lines to signed discovery and observe the
new message in the recipient window without refreshing. The diagnostic
lines contain the public server ID and lifecycle event.

## Recover a deployment

Cancellation takes effect at an operation boundary. Use the retry action in
the same review to reuse the project and its files. Once backend readiness
and identity have been verified, Cords records the project in the current
account's encrypted vault. From **Create a Server**, use **Resume deployment**
for the original public origin, including after locking or restarting the
desktop. The Nginx helper restores the saved routing mode, upstream
address and port, certificate name, and public backend certificate.

Choose **Verify endpoint and resume** after configuring the proxy or DNS.
Cords checks live HTTPS readiness, then verifies the Cords signing identity
against the saved SSH evidence. For direct HTTPS and passthrough it also
checks the TLS public key. The terminating proxy presents its own trusted
certificate. When the server is still unclaimed, authenticate to the saved
SSH host so Cords can read the original service's bootstrap code. This read
uses existing permissions first and requests sudo only if needed. The vault
record holds public trust material and connection settings. SSH passwords,
passphrases, sudo passwords, private keys and bootstrap codes are held only
for the active operation or session.

Recovery runs endpoint checks and, when needed, reads the existing service
logs. If log retention removed the bootstrap code, an authorized server
administrator can run the existing `cords-server ownership-bootstrap rotate`
command on the original unclaimed instance and use the normal Join and owner
claim flow after verifying its signing fingerprint.

**Dismiss local record** removes the saved checkpoint from the vault
while leaving the installed services and data in place. If installation was
interrupted before Cords saved a verified readiness checkpoint, inspect the
original project, service state, port and data before starting another
installation.
Investigate an unexpected SSH or Cords fingerprint change before proceeding.

## Artifact trust

Use an immutable signed Cords image digest when selecting an explicit release.
The verifier checks the image index for the target platform. Production
verification uses the pinned Cords release policy. Development builds can
use an explicitly designated HTTPS registry, scoped CA, and separate
development signing credentials. See
[`scripts/build-development-oci.sh`](../scripts/build-development-oci.sh).
The deployment development branch runs Linux release packaging in Forgejo.
Use a separate development-profile desktop package when exercising a signed
development registry against a disposable deployment host.
Production acceptance remains withheld.
