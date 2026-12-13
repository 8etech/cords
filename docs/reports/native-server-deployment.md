# Native server deployment implementation and acceptance

The HTTPS foundation is implemented. The deployment milestone and production acceptance remain open.

| Check | Implementation and acceptance |
| --- | --- |
| Create or Join Server interface | Pending. |
| SSH connection and authentication | Pending. |
| Installation privilege handling | Pending. |
| Native HTTPS integration | The server and local readiness client require TLS 1.3. The local regression verifies HTTPS readiness, plaintext rejection, and reuse of the generated identity. The checked-in Docker and test proxy configurations use HTTPS upstreams. Packaged acceptance, desktop self-signed trust, and signed TLS key rotation remain pending. |
| Docker deployment on AMD64 | GUI deployment and packaged functional acceptance pending. |
| Docker deployment on ARM64 | GUI deployment and packaged functional acceptance pending. |
| Native deployment by distribution and architecture | Pending. Reference-host OS versions and supported packages still need verification. |
| 64-bit Raspberry Pi OS | Pending. Verify compatibility through the Debian installer. |
| Owner enrollment and server integration | The existing enrollment flow remains available. Automatic deployment handoff and acceptance are pending. |
| Deployment persistence and recovery | The local test verifies TLS identity persistence across server configuration reload. Deployment restart, cancellation, and recovery acceptance are pending. |

Local checks used `cargo test -p cords-server --offline`, Python syntax validation for the changed test fixtures, and Bash syntax validation for `cords-up.sh`. Packaged runs require a designated disposable Linux environment with Docker, Compose, and the native client build. No deployment host was modified. Previously approval-gated procedures remain BLOCKED.
