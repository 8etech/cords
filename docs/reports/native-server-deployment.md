# Native server deployment implementation and acceptance

The server HTTPS foundation is in `5757483`. Native identity review and deployment
preflight are in `e90403c4a61affe863e3b1226ab69fe4f1fcaa26`. The deployment
milestone and production acceptance remain open.

| Check | Implementation and acceptance |
| --- | --- |
| Create or Join Server interface | The native chooser opens either the join identity preview or the Create Server preflight. The create flow stops at host and privilege verification. |
| SSH connection and authentication | Read-only Linux preflight supports key files, password, and agent authentication. Host keys are reviewed before any authentication and saved per host and port in the current vault. Tests cover unknown and changed host keys, OpenSSH and password authentication to a synthetic SSH server, and encrypted PuTTY v2/v3 decoding. Packaged testing with a real SSH agent and full PuTTY authentication is pending. |
| Installation privilege handling | Preflight detects root, Docker access and passwordless sudo. The dedicated sudo prompt verifies an entered password on the authenticated SSH session with a no-op command. The synthetic server test checks rejection and acceptance. Installation under each privilege mode remains pending. |
| Native HTTPS integration | The server and local readiness client require TLS 1.3. Tests cover HTTPS readiness, plaintext rejection, reuse of the generated identity, and rejection of a different self-signed key or hostname. Join reviews signed name, description, owner and Cords signing identity alongside TLS trust. Imported CAs and self-signed certificates are scoped to one origin and stored in the vault. Automatic signed TLS key rotation and live packaged messaging, attachments, and reconnection remain pending. |
| Docker deployment on AMD64 | GUI deployment and packaged functional acceptance pending. |
| Docker deployment on ARM64 | GUI deployment and packaged functional acceptance pending. |
| Native deployment by distribution and architecture | Pending. Detecting a distribution during preflight does not establish installer support. |
| 64-bit Raspberry Pi OS | Pending. Verify compatibility through the Debian installer. |
| Owner enrollment and server integration | The existing enrollment flow remains available. Automatic deployment handoff and acceptance are pending. |
| Deployment persistence and recovery | The local test verifies TLS identity persistence across server configuration reload. Deployment restart, cancellation, and recovery acceptance are pending. |

## Reference distribution evidence

| Reference host | Read-only result |
| --- | --- |
| `192.168.86.54` | OpenSSH with strict host verification reported openSUSE Tumbleweed `20261210`, `ID_LIKE="opensuse suse"`, AMD64, glibc 2.44, and systemd 262. RPM reported no installed PostgreSQL 17 or 18 server package. This establishes the distribution reference and leaves native package availability and deployment unverified. |
| `192.168.86.41` | The workstation has no trusted SSH key for this address. No connection was attempted. |
| `mainsrv.archuser.org` | The configured account was denied public-key authentication. Distribution and architecture remain unverified. |

## Reproduction

```powershell
cargo test -p cords-client-core -p cords-server --locked --offline
cargo check -p cords-qt-bridge --locked --offline
```

Build the Windows package using the repository's `scripts/build-client-qt.py`
with Qt 6.10.3 and MSVC 2022. The Qt controller test
`addServerOpensCreateAndJoin` exercises both buttons using production QML.
Set `CORDS_DEPLOYMENT_SCREENSHOTS` to a local output directory when running
that test to capture all three dialogs from its synthetic fixture.

## Windows AMD64 build and test evidence

The package was built from a Git archive of
`e90403c4a61affe863e3b1226ab69fe4f1fcaa26`, using Qt 6.10.3, MSVC 2022, and
the Rust dev profile. The installed executable started with the packaged Windows
platform plugin, opened an isolated account picker, captured the window, and
exited successfully. This was a startup smoke test.

| Artifact | SHA-256 |
| --- | --- |
| `cords-e90403c-windows-amd64-dev.zip` | `b9dbd911bd734d2d0b4fc196eb7626511a2e6cab6097f7b235d4079cbd35ab92` |
| `Cords.exe` | `d06c8b07ba76149b22cd07604817be2171e02429289a0de621929d6a1ffd8743` |

The client-core and server command passed 24 tests. The Qt bridge checked
successfully. The native controller test passed from the archived revision and
captured the chooser, Create Server preflight, and Join dialog. Those three
images are from a synthetic controller fixture. The packaged startup capture is
from the installed executable. All outputs are under
`D:/codex-build/cords-native-deployment-20261213`.

No deployment host was modified. Live packaged infrastructure acceptance
requires a designated disposable environment and explicit confirmation for
any host changes. Previously approval-gated procedures remain **BLOCKED**.
