# Native server deployment implementation and acceptance

## Development branch publication

On December 20, read-only diagnostics traced Git's temporary-object-directory
error to shared Forgejo storage. Both the Cords repository and the
`actions/gh-sync` comparison repository served Git reads and had writable
object-directory permissions for Forgejo's UID 1000. Both resolve to the
same read-write ext4 volume, with 0 available blocks and 9,735,293 free
inodes at inspection. The root filesystem had 31 GiB available. Forgejo's
container logs confirmed `no space left on device` for archive writes
across four repository IDs and for an Actions artifact finalization under
the same data mount. Later inspections still found zero available blocks.
Publication was blocked until storage maintenance. A subsequent normal
push and [verified development builds](desktop-policy-and-drafts.md#local-development-and-ci)
confirmed that the repository and artifact store accepted writes again.

## Linux deployment workflow closure

The operator formally closed the ordinary packaged Linux deployment
component at `c064000fa5a5c9a98b6e0cfaa85e721197aa4bf9`.

The ordinary Linux packaged deployment procedures below close the Linux
desktop deployment component alongside the previously accepted Docker,
native, administrator TLS, reverse proxy and WSS procedures. Cross-platform,
privilege, prerequisite and production gates retain their independent scope.

| Procedure | Packaged result |
| --- | --- |
| Resume an already-enrolled server | On `5bbc072`, a cloned synthetic owner vault was seeded with a saved recovery record for the installed direct HTTPS fixture. The wizard verified the endpoint and opened the existing owner in the sidebar without prompting for SSH or sudo. The persisted signing identity and existing Cords and PostgreSQL container IDs matched before and after. |
| Dismiss without affecting the deployment | Dismissed a second saved record through the GUI confirmation. Relaunched the desktop and checked that the record was still absent. The terminating fixture retained both container IDs and its signed identity. |
| Normal Join Server | Independent test accounts used the normal Join flow and separate admission from the owner. The direct and passthrough cases carried public traffic. The terminating proxy case also carried MLS traffic. See the transport receipts below. |
| Certificate picker and drag-and-drop | An independent Qt Widgets file source and drop target exchanged a valid local file URL. The same source exposed one URL at entry and none at drop in a standalone Qt Quick control and did not select the file on `5bbc072`. `9c07d57` retains the entered URL through that Qt drop event. Its packaged wizard accepted separate drops for the chain, private key and CA. Replacement updated the chain, and cancelling a subsequent picker kept the current choice. |
| Configuration review and native exports | On `9c07d57`, validated certificate SANs appeared in review. Returning to configuration preserved certificate paths, routing, ports and the upstream name. The native Save dialog exported an Nginx example containing the configured ports, upstream name and upstream verification. The backend test port stayed unused. Post-enrollment public certificate exports for generated and administrator TLS were verified in the earlier packaged procedures below. |

`9c07d5746fa3578fc9e09f2849a4ec6de15dddaa` also gives already-enrolled
recovery its own ownership verification wording. The recovery behavior was
exercised on `5bbc072`, and the wording change was included in the later
build. Evidence under the development artifact directory uses the
`recovery-edge-*`, `closure-drag-positive-*` and `closure-fixed-*` prefixes.

| Development package | SHA-256 |
| --- | --- |
| Linux AMD64 local archive | `99758266570cbbbe8a2c487f7ea9622b9af1da5cf4b3cfe8c14308d98560d828` |
| Windows AMD64 local archive | `f3603766c84bd7fcde9ac67e18acb7ced54d23b8d39d655ecb53829999ffbf14` |
| Forgejo Linux AMD64 package, artifact 696 | `8ad950d79ef68295e4e27acf3296b354be48027b0e7b6f75ec2895aa0e9ee75a` |

[Forgejo run 66](https://pubcode.archuser.org/8etech/cords/actions/runs/66)
passed four native test groups and published the Linux archive
`cords-client-linux-x86_64-0.1.0.tar.gz`. The artifact source receipt matches
the revision. The Windows archive above came from the local build.
Historical run 64 and its scope remain below.

The isolated Windows smoke checked the local ZIP and each extracted file.
The installed executable returned an empty account list for a fresh profile
and displayed the native account picker. Windows deployment and attachment
workflow acceptance still require separate functional runs.

## Packaged direct and passthrough transport checks

The operator formally accepted Linux native WSS on `5bbc072` for the
documented scope. Direct HTTPS and TLS passthrough each carried live public
messages before and after backend restart. Terminating Nginx carried public
and MLS traffic in the packaged runs, including verified HTTPS fallback and
return to WSS for an MLS channel. Vault lock, unlock, account isolation and
local server removal are accepted within the synthetic multi-server test.
This acceptance does not extend to the remaining deployment or active
transfer procedures. Historical failures below remain part of the record.

The Linux development package at `5bbc072ff245d2974d6c6ac11856f5f5adec1a86`
adds opt-in, server-scoped WSS diagnostics. Package SHA-256
`b2b1aa78b87ca12d1abaad4a9e2b5c4820bbd3b24bf1013a17eb8545ac8bf44b`.
[Forgejo run 64](https://pubcode.archuser.org/8etech/cords/actions/runs/64)
passed. Artifact 694's package SHA-256 is
`2c93f06bc63aea7bc280b5b977b025e2bf07ab58f50458ebd8fc0e9f11fcc33e`.
Both Windows bridge subscription tests passed locally.

| Procedure | Result |
| --- | --- |
| Direct HTTPS | Two independent packaged sessions used the existing generated-TLS Docker fixture. The recipient explicitly trusted the public certificate retrieved from the installed fixture. Its diagnostic log recorded an upgrade, then new WSS activity for the signed server ID while a new public marker appeared without a refresh. |
| TLS passthrough | Reused the existing backend, signing identity, certificate and owner vault. A disposable Nginx stream listener forwarded TCP to the existing backend. Separately verified discovery over each port returned the same signing identity. A second account joined and was approved. The packaged recipient logged an upgrade and new WSS activity matching the public marker it displayed. |
| Restart | Restarted the two disposable Cords containers and left the databases in place. Both recipient upgrade counts increased from one to two. Signed identities matched, and the recipient displayed a new message over each connection after restart. |
| Account boundary | The recipient held subscriptions for three verified servers. Manual lock closed its established connections to all three. A new blank vault inherited no connections. Reopening the original vault produced three fresh upgrades and restored its selected channel and history. |
| Local server removal | Removed only the passthrough server from the synthetic recipient's local account using the packaged GUI. The origin disappeared from its sidebar and no longer produced WSS activity for that recipient. The passthrough endpoint stayed ready and its owner still received WSS activity. An established TCP socket remained briefly after removal, so TCP socket counts alone were insufficient to attribute activity to WSS. |
| Terminating proxy and HTTPS fallback | Temporarily returned HTTP 503 only for the WSS route on the disposable terminating Nginx fixture. HTTPS readiness and message submission continued. The recipient displayed a new encrypted message without a WSS activity entry for that server. Restored the original configuration byte-for-byte, observed another upgrade, and verified the next encrypted message produced WSS activity and appeared in the recipient. |
| Direct certificate notice | The exported and presented certificate fingerprints matched, and the leaf contained `DNS:localhost`. The packaged direct upgrade and delivery were verified after restart. The earlier discovery notice remains unresolved, as does its relationship to the separate Debian observation. |
| Guest controller timeout | The three cases following the original last reported pass completed in isolation in 15.3 seconds. A separate full, instrumented run completed in 99.0 seconds with 24 passes and four fixture-dependent skips. It used 90% CPU and about 430 MiB peak RSS. The unchanged native-controller CTest then passed in 104.67 seconds on the guest. These results show limited timing headroom without establishing the cause of the earlier 120-second timeout. |

Screenshots and sanitized receipts use the `wss-direct-diagnostic-*`,
`wss-passthrough-diagnostic-*` and `wss-lifecycle-*` prefixes in the
development evidence directory. The existing terminating-Nginx acceptance
and OCI receipts retain their original scope.

The normal [Tumbleweed OSS repository index](https://download.opensuse.org/tumbleweed/repo/oss/x86_64/)
now lists the corrected `libvirt-daemon-driver-network-12.10.0-2.1.x86_64`
RPM. The host remains on `12.10.0-1.2`. Its unprivileged, no-refresh
query could not build the local repository cache, so no on-host candidate
resolution was claimed. No repository, package, firewall or shared
network changes were applied.

### Separate shared-host maintenance recommendation

Schedule the host's normal Tumbleweed distribution update only after the
operator approves a maintenance window. Use the configured distribution
repositories and confirm the update includes `12.10.0-2.1` or a newer
network driver built with the same permission fix. Take a supported
root filesystem snapshot where available and record the installed package
set, inactive libvirt network XML, both file ACLs and bridge zone assignments.
Verify available console access and back up data or configuration outside
the snapshot's scope before the update.

During the approved window, verify that the generated dnsmasq files are
readable by its service account after libvirt regenerates them. Verify the
disposable guest lease, DNS resolution, strict SSH and SELinux enforcing
status. Check whether libvirt assigns `virbr0` to the existing `libvirt` zone
after service startup. Treat a persistent `bridge/@zone` change as a separate
decision if libvirt still fails to assign it. Use the saved XML definition
to roll that change back. For a failed distribution update, use the host's
supported snapshot rollback where applicable. The older package can
reintroduce the file-permission defect. Reapply only the previously approved
ACLs and runtime bridge assignment if they are lost and still needed.
[openSUSE snapshot and rollback documentation](https://doc.opensuse.org/documentation/tumbleweed/snapper/)

## Discord behavioral reference

In the dedicated Codex Parity Test server, creating a text channel from its
category opened the new channel. The creation dialog grouped type, name and
visibility. Channel settings separated overview from permissions and showed
category inheritance, with per-role Deny, Passthrough and Allow controls.
Server settings separated default permissions from custom role creation.
These observations support keeping effective permissions and inheritance
visible in Cords while keeping them distinct from MLS confidentiality.

The native file chooser staged a synthetic attachment with a visible remove
action. Both the staged file and a separate unsent text draft stayed with
their original channel when switching to general and back. Removing the
staged file cleared it before sending. Cords' existing direct Attach files
action avoids Discord's intermediate menu. The comparison did not measure a
Discord upload, download or reconnect. Only the new test channel and
synthetic composer state were created.

## Native WSS integration follow-up

`d6d7273f60d171f2c2f21d0d9df5e08ed9126aec` integrates the existing Rust
WSS subscription into the Qt worker. It keeps one connection per admitted
server, schedules HTTPS cursor reconciliation on activity and reconnection,
and uses generation checks and task cancellation at the account boundary.
The Windows working-tree Rust bridge suite passed 10 tests, including the
two new subscription lifecycle tests. The independent Rust TLS and
PostgreSQL test passed at `1852a41`. It observed MLS traffic through a
background server subscription, retained the foreground server, closed the
socket when its receiver was dropped, recovered an event missed during
disconnection and verified that another sync did not re-emit it.

| Package or CI result | Evidence |
| --- | --- |
| Hosted Linux `d6d7273` | [Run 57](https://pubcode.archuser.org/8etech/cords/actions/runs/57) passed, artifact 688. Package SHA-256 `16e53e48f3ee7df06a5a953e08933727db7c0feb9614c2b3bd57f7037460b711`. |
| Linux AMD64 development `d6d7273` | Package SHA-256 `f12ea823b56d74d13457286f6c6b432a453b3ace0510f364a24ce025218e0416`. On the disposable guest the initial parallel link was killed. Serial packaging completed. The separate initial guest CTest run failed native-media and timed out in native-controller. |
| Windows AMD64 development `d6d7273` | All four Qt CTest targets passed. Package SHA-256 `5e8e075a1d74a3cea61acce9bafd92f703908f29bae26185a6ebcedebf75f1cd`. |
| Hosted Linux scheduling follow-up `25c3a26` | [Run 58](https://pubcode.archuser.org/8etech/cords/actions/runs/58) passed, artifact 689. Published package checksum `5e0630d25f2619c9f5b0e6e64b548ba1f88fedc237997f9069bc8d4fb911d643`. |
| Linux AMD64 development `7fc27c8` | Package SHA-256 `0eb6c887c7be8a714fab593db86f59a393c34580a5fa81ec93b9a1e2c22050c8`. The guest's earlier media failure passed on rerun. Native-controller still reached its 120-second timeout. |
| Windows AMD64 development `7fc27c8` | All four local Qt CTest targets passed. Package SHA-256 `0e6d6e489d436fbc5714e21f35c840ae1637534206ddcceb3b8be2c41f1b3320`. |
| Hosted Linux with attachment scheduling fix | [Run 61](https://pubcode.archuser.org/8etech/cords/actions/runs/61) passed on documentation revision `05a6d10`, artifact 691. Package SHA-256 `0f6806d9522a4a34e1c8e356ec83be68768c68d42d5fac435ae1f5f740ecdde4`. Run 60 was cancelled. |

On December 18 the hosted Linux package recorded `GET /api/v1/events`
with HTTP 101 at both existing terminating Nginx fixtures when the
account vault reopened. This supersedes the zero-upgrade result only
for the WSS-enabled candidate. Two independent Linux development-package
sessions established ordinary Join and owner approval on the administrator
TLS proxy. The recipient loaded the public channel, then passively received
several messages without clicking Refresh. Nginx recorded the corresponding
event submissions and cursor-based reads seconds apart, within one healthy
maintenance interval. The recipient's unsent draft stayed intact during
incoming delivery. Both sessions upgraded again after restarting only Cords
on the server, and the fingerprint matched the pre-restart value. The
recipient displayed a new message after that restart and another after
reopening its own vault in a fresh process. Screenshots use the `wss-peer-*`
prefix in the existing disposable development evidence directory.

The recipient saved the public attachment byte-for-byte. The first send
stayed queued until periodic reconciliation because staging the uploaded
objects did not wake the worker. `7fc27c8` schedules synchronization of
the originating server immediately after the attachment is durably queued.
The owner also enrolled the independent recipient's device in the encrypted
channel through the native roster interface. The recipient received a new
MLS message without refreshing. With the `7fc27c8` sender and `d6d7273`
recipient, Nginx recorded the encrypted attachment upload and message
submission in successive seconds. The recipient showed the attachment
approximately four seconds after Send and saved it byte-for-byte.
Screenshots use the `wss-fixed-attachment-*` prefix.

The previous signed server manifests were reused. The changes affect client
code, server test code and documentation. The synthetic recipient also joined
the direct HTTPS fixture using its independently retrieved public certificate.
The already-open second packaged session displayed the new public marker over
the direct origin without a manual refresh. The direct fixture has no HTTP
upgrade access log, so this observation does not close the direct WSS gate.
The owner UI displayed a cached-profile `UnknownIssuer` notice for direct
discovery while the new message was visible. Its cause and any relationship
to the historical Debian notice remain unverified. Passthrough and
simultaneous transfer coverage remain open.
The already-enrolled and dismissal recovery cases, certificate interaction,
Windows deployment and approval-gated procedures retain their separate
acceptance requirements.

Read-only openSUSE Build Service inspection found the dnsmasq fix
(`bsc#1295718`) in Factory source revision 454 and a matching Factory
x86-64 build of `libvirt-daemon-driver-network-12.10.0-2.1`, newer than
the installed `12.10.0-1.2`. This is a maintenance candidate. Verify the
package in the configured repository and schedule any installation
separately. The shared host was left unchanged.
[Factory changelog](https://api.opensuse.org/public/source/openSUSE:Factory/libvirt/libvirt.changes)
[Factory binaries](https://api.opensuse.org/public/build/openSUSE:Factory/standard/x86_64/libvirt)

## Closure follow-up on the accepted candidate

The installed `cd2f13b` package and existing signed OCI artifacts were reused.
[Forgejo run 54](https://pubcode.archuser.org/8etech/cords/actions/runs/54)
remains the build record for that candidate.
[Run 55](https://pubcode.archuser.org/8etech/cords/actions/runs/55) also passed
on the subsequent documentation revision `f25a074`.

| Procedure | Result |
| --- | --- |
| Direct Docker, administrator TLS, both Nginx recovery modes, enrollment, persistence and attachment integrity | Accepted within the packaged Ubuntu AMD64 scope below. Native Debian, native openSUSE and emulated ARM64 retain their separately recorded scopes. |
| Packaged WSS on direct HTTPS, TLS passthrough and terminating Nginx | **BLOCKED by client implementation.** The Qt runtime schedules HTTPS history synchronization every three seconds across tracked servers. The Rust WSS subscription is available to the legacy bridge and developer client, and the Qt runtime never calls it. There were zero WebSocket upgrades in the two recovered Nginx access logs. A successful submission or an arriving message alone cannot establish WSS delivery. Reconnection and restart remain part of the packaged WSS procedure. |
| Normal Join after recovery | The packaged Join dialog independently verified the claimed administrator TLS server, signed owner, signing identity and frontend certificate. Verification stopped at the admission confirmation. See `screenshots/admin-tls/closure-join-result.png` in the development evidence directory. |
| Saved recovery edge cases | An unavailable frontend retained its checkpoint through a desktop restart in both accepted recovery runs. The already-enrolled case and dismissal against an actual installed server remain open. The vault regression covers persistence of local dismissal. |
| Certificate interaction | The existing picker and persisted certificate installation evidence remains accepted. Native X11 drag attempts using a separate Qt file-URL source did not visibly select the chain, key or CA on this fixture. The drag source has no independent successful drop control yet, so drag-and-drop remains unverified. Replacement, picker cancellation and configuration round-trip need dedicated observations. |
| Other outstanding coverage | Packaged Windows deployment, the remaining privilege and prerequisite configurations, physical ARM64, Raspberry Pi OS 64-bit and openSUSE ARM64 remain separate. Existing attachment approval gates remain **BLOCKED**. |

### Disposable infrastructure follow-up

Read-only SSH confirmed openSUSE Tumbleweed with libvirt
`12.10.0-1.2`, firewalld `2.5.2-1.2` and dnsmasq `2.93-4.1`.
The `default` NAT network remains active and autostart-enabled, with
`virbr0` in `libvirt` at runtime and absent from that zone's permanent
interface list. DHCP acknowledgements continued for the builder. The two
files retained their original inodes and the approved dnsmasq read ACL.
SELinux remained enforcing.

The installed upstream libvirt version regenerates both dnsmasq files by
writing a new file at mode `0600` and renaming it over the original.
The rewrite does not copy the old inode's ACL, which explains why the
current ACL should be treated as temporary. An upstream fix changes the
generated mode to `0644`. A distribution package carrying that fix is the
supported path to evaluate during maintenance. No regeneration or package
upgrade was forced on the shared host.
[libvirt 12.10.0 dnsmasq code](https://github.com/libvirt/libvirt/blob/v12.10.0/src/util/virdnsmasq.c)
[Atomic rewrite implementation](https://github.com/libvirt/libvirt/blob/v12.10.0/src/util/virfile.c)
[Upstream permission fix](https://lists.libvirt.org/archives/list/devel%40lists.libvirt.org/message/LANTUFJN6EXREHIHK43YXA4POUZA3EEH/)

The persistent network XML has no explicit zone. Libvirt documents
`libvirt` as the default for a NAT bridge and supports explicitly setting
that zone in the network XML. The runtime assignment repaired DHCP, but
the available journal did not establish why the automatic assignment
was absent. Reload behavior was not induced. If investigation establishes
that a persistent explicit assignment is needed, scope it to
`bridge/@zone` on the `default` network, save the inactive XML first,
and restore that definition for rollback. Schedule any activation
requiring a network restart as separate approved maintenance.
[Libvirt network XML](https://libvirt.org/formatnetwork.html)

## Disposable infrastructure recovery and development CI

The libvirt DHCP failure had two observed conditions. The shared host's
`default.hostsfile` and `default.addnhosts` were owned by `root:root` with
mode `0600` and base ACL entries `user::rw-`, `group::---` and
`other::---`. The `dnsmasq` service account could not read either file.
The operator approved adding `user:dnsmasq:r--` to exactly those files
and sending SIGHUP to the `default.conf` dnsmasq process. Its journal
confirmed both files reloaded. A guest reboot still sent DHCP requests
without a reply.

The bridge `virbr0` had no firewalld zone assignment. Its fallback
`public` zone did not allow DHCP. After inspecting the existing `libvirt`
zone, the operator approved assigning only `virbr0` to that zone at runtime.
The builder's original MAC received `192.168.122.89/24` and strict SSH
connected using the existing host key. The zone has no permanent assignment
for `virbr0`, so the runtime repair can be lost on reload if libvirt does not
reapply it. Both ACLs and original file inodes survived the targeted dnsmasq
reload and guest reboot. Libvirt did not regenerate either file during this
test. Whether regeneration preserves the ACL remains unverified.

Development revision `eea35077912cd3b41c80bb869bf76bbbe8bde6c2` adds a
Linux packaging workflow limited to `codex/persistent-deployment-recovery`.
The existing checks workflow listens to `main`, version tags and pull
requests. [Forgejo run 53](https://pubcode.archuser.org/8etech/cords/actions/runs/53)
completed successfully on the Linux runner and uploaded artifact 684.
The repository UI continued to report no matching online `windows-latest`
runner. Windows was built independently on the workstation.

| Development artifact | SHA-256 |
| --- | --- |
| Source archive `source-eea3507.tar.gz` | `46c206757d8f7777011aef50f1be165d15919eda899128dfd34e5b4dd96a04af` |
| Forgejo Linux AMD64 package, run 53 | `d95e4819f504f7b814d88a023e89a7ace8cb194f6e04849e815b18420223d3ba` |
| Linux AMD64 development build for the signed local registry | `95e12069121c4931bdc2d17ff4a44bc96bbe42ba392394760bfb9e462012d690` |
| Windows AMD64 development package | `eefa85150eebdd61301f9990ec4696252fcd119748a412fa96aa7cd9407d6702` |

The server build inputs are unchanged from `171bb2f`. The AMD64
`sha256:17b0acee7562aa36885e450ca4066d40c88b677f8427713b043e42d59a0120ae`
and ARM64
`sha256:833db90ce6ae2d637805163ec33707ddf8388b6325e1a8993afb735304f4668c`
development manifests were verified again against the scoped development
signing key and registry CA. Development signatures use the existing
private-registry policy without a public transparency log.

The packaged Linux default Docker procedure passed on the restored Ubuntu
AMD64 guest. The `171bb2f` app retained Docker and automatically generated
TLS, presented installation review, completed verified readiness and owner
enrollment, and opened the server in the sidebar. It sent ordinary and
encrypted messages and uploaded an attachment. After recreating only the
Cords container and restarting the desktop with `eea3507`, the TLS
certificate and signing identity matched, the attachment downloaded
byte-for-byte, and a new encrypted message was accepted. The original
timeout evidence remains recorded below. Screenshots use the
`continued-default-*` prefix under the existing local deployment artifacts.

Packaged reverse-proxy recovery with generated TLS passed on the same Ubuntu
AMD64 guest using `eea3507`. With the HTTPS frontend offline, Cords saved the
verified readiness checkpoint and exported the Nginx configuration and
backend certificate. After a full desktop restart and configuration of the
frontend, the wizard resumed the original project, independently verified
the frontend certificate and the Cords signing identity, and enrolled the
owner after fresh SSH authentication. Both container IDs and the signing
fingerprint matched across recovery. An encrypted message and an attachment
were accepted through Nginx, and the downloaded bytes matched the source.
The packaged observation did not independently establish a WSS upgrade.
Screenshots use the `continued-recovery-auto-*` prefix.

The first administrator TLS run returned HTTP 204 from the backend over
verified HTTPS, but Compose failed readiness with `UnknownIssuer`.
`cd2f13b` renders the administrator hostname, loopback connection address
and CA into the real Compose healthcheck. The five Docker deployment unit
tests passed, including a private CA and distinct backend hostname
regression. The corrected command returned success in the preserved failed
fixture without replacing either container.

The `cd2f13b` Linux development package then passed the administrator TLS
recovery on a fresh disposable project. Compose reached healthy with the
configured CA, SNI name and loopback socket. The wizard saved a verified
checkpoint while the frontend refused connections. The operator copied
and saved the generated Nginx configuration and exported a public
certificate that matched the installed leaf. After a full desktop restart,
Cords verified the restored proxy's separate frontend certificate and the
original Cords signing key, prompted for fresh SSH authentication, enrolled
the owner, and opened the server. PostgreSQL and Cords container IDs and the
signing identity matched before and after recovery. An encrypted message
and attachment were accepted through Nginx. The native save produced
bytes identical to the original fixture. Screenshots use the
`continued-admin-fixed-*` prefix.

[Forgejo run 54](https://pubcode.archuser.org/8etech/cords/actions/runs/54)
passed and published Linux artifact 685 with source revision
`cd2f13bd15999fc0f94a79d1362062952eb85512`. The Windows development
package was built locally and all four Qt CTest targets passed.

| `cd2f13b` artifact | SHA-256 |
| --- | --- |
| Forgejo Linux release-profile package, artifact 685 | `41e5cc83cb439e1fb74d402c683f9a9e7739b36f93237cd0425f4a83ded908cf` |
| Linux AMD64 development package | `4e49aa44377c2c12bc768ee099acc6bac463e612d1e7f69868e8c620bfbd230c` |
| Windows AMD64 development package | `d513609b969b5ab5840844cc4ed5d9a7720b2fbdbf41fe30da23ed159312eacf` |

The targeted Linux attachment-publication regression passed on the guest.
Live packaged WSS upgrade, administrator certificate drag-and-drop,
and already-enrolled or dismissed recovery records still require live
verification. The separate Debian `UnknownIssuer` observation remains
unresolved. Existing platform and approval-gated records below retain
their original scope.

## Persistent deployment recovery

`38efec1313cce9c37a17746ffe4a6dfe1aa6c6c4` adds account-vault recovery of
an installed backend awaiting frontend verification or owner enrollment.
`93c0e2f10b54dcf4503b4eef56fc944b1591ffa8` normalizes the SSH-retrieved
certificate before export or persistence so extra PEM blocks are discarded.
`d8c2526efdebf57f66cf421013dcfd989ce7cfda` keeps the Nginx export buttons
inside the dialog at the tested window size.
The previously accepted Linux packages and development OCI digests remain
recorded below. These revisions changed client code.

| Windows AMD64 build | Source archive SHA-256 | Package ZIP SHA-256 |
| --- | --- | --- |
| `38efec1` | `b8a823c853b688f54442b30d88e9e1fd6c1420f8839fb37bb06b909d7f1160c9` | `6395c6261f7fe7a63716e0e1bcf53d0e73bcb481c2210594f37c937da46e2db0` |
| `93c0e2f` | `b0322fb5a6ce00be80d24e1f8c6a6a432ce6fa1661f3199c1160a4251ec352b8` | `432824ee0c4859142dc12252fbe6505f8cdd8032d709bbc0fa84b494f426e229` |
| `d8c2526` | `7ac9eb405e9aee27ba804161ee3f61a5aeb3c8538a68c63a1215a192a44f72bb` | `715fee82e96f224820a973dd7f445870b3be1265465d32c51ed753bcea04317a` |

| Procedure | Current evidence |
| --- | --- |
| Vault recovery | The repository-local regression closes and reopens a vault, verifies the saved deployment ID, SSH target, public origin, routing settings, public certificate and edited proxy address, then checks that an unavailable HTTPS endpoint prevents enrollment. Dismissing the record persists across another reopen. |
| Enrollment behavior | Resume makes a live HTTPS readiness request and checks the saved Cords signing identity before enrollment. Direct HTTPS and passthrough also check the public TLS key. An unclaimed server requires fresh verified SSH authentication to read its original bootstrap logs. The reader tries the authenticated account's permissions first. A claimed server that already belongs to the current account needs no SSH or sudo. Resume calls neither installer. |
| Desktop workflow | All four Windows CTest targets passed on `93c0e2f`. The controller covers Create/Join entry points, the saved-recovery UI and the Nginx example and local export. The packaged Windows app also opened the recovery fixture, rejected its deliberately offline HTTPS endpoint, and retained the checkpoint. After a full desktop restart the next package reopened the same vault, restored an edited upstream address, and copied the regenerated Nginx configuration. Windows Create and Join entry points, switching to administrator TLS, and cancelling the certificate picker were exercised in the installed package. |
| Security boundary | The vault checkpoint contains no SSH password, key passphrase, sudo password, private key or bootstrap code. The same-session installer can still use the transient bootstrap code already read over SSH. Local dismissal performs no remote action. |
| Default Docker and live reverse proxy recovery | **BLOCKED** for packaged end-to-end acceptance. Retain the earlier jump-host SSH timeouts and the packaged default review. The jump host became reachable and its designated builder VM started, but the guest has no DHCP lease and SSH to `192.168.122.89:22` returns `No route to host`. The libvirt DHCP service recorded permission errors for its `default.hostsfile` and `default.addnhosts`. Shared host settings were left untouched. |
| Operational reference inspection | **BLOCKED**. Strict SSH reports that no ED25519 host key is known for `192.168.86.41`. The operator needs to verify the expected ED25519 fingerprint from a trusted source and establish the corresponding trust record before inspection. Existing trust records and proxy settings were left untouched. |
| Attachment continuation | The current working-tree Windows Qt composer suite passed, including cancellation preserving both origin and destination drafts. This is a local regression result. Packaged attachment evidence and pending procedures remain in the existing component report. |
| Forgejo checks | Implementation pushed to `codex/persistent-deployment-recovery` on Pubcode. This topic-branch push does not trigger the existing checks workflow. Pubcode also reports no matching online `windows-latest` runner. |

Live packaged recovery with both certificate modes, default Docker enrollment,
fresh Linux packaging, packaged certificate drag-and-drop and the independent
physical ARM64 procedures remain pending. The Debian `UnknownIssuer` notice
remains an unresolved historical observation. The client’s scoped TLS transport
and background profile scheduling were reviewed. No contemporaneous request
trace identifies the failing connection, and certificate errors remain visible.
Previously approval-gated procedures stay **BLOCKED**. Production acceptance
remains withheld.

Linux client-core, protocol and server unit suites passed 60 tests on
`93c0e2f`. The Windows working-tree check passed 67 Rust unit tests, and the
separate attachment composer fixture passed. Local sanitized evidence is
under `D:/codex-build/cords-native-deployment-47456f7/`, including
`screenshots/recovery-93c0e2f/saved-deployment.png` and
`fixture-nginx-export-93c0e2f.conf`. On `d8c2526`, the QML and native
controller tests passed again. The installed application restored the
same edited upstream and displayed all export actions inside the dialog.
See `screenshots/recovery-d8c2526/packaged-restored-nginx.jpeg`.
Native save dialog submission remains unverified in packaged GUI automation.
The controller verifies local export.

## Nginx assistance and frontend recovery

Product revision `3fb80485e39bc8aa50ee9985d6bb54c9fd815137`, source archive
SHA-256 `cf6f8329524d940a59b1fdf61400a2adfc9f35728204f81751553cbe680800fd`.
Windows AMD64 package `cords-3fb8048-windows-amd64-dev.zip`, SHA-256
`0b7097135875ea9c85822b9e051155c24545bed064c34348cb92edd5d7014172`.
Follow-up revision `4a8a73b8e3c7324ad7109e89eb1a7794ccae61d2` guards
initial dialog state and verifies reopening the recovery dialog. Its source
archive SHA-256 is
`64859271e337a864d49c4f31c016637423689955ff3856b77e5e574c3b6ee4aa`.
The Windows AMD64 package `cords-4a8a73b-windows-amd64-dev.zip` has SHA-256
`d9f52d2a79f1eeb3bff45a8d8171d39ae4a802ff7000c4bbb75659b5520172c7`.
The targeted Windows controller tests passed on this follow-up. The synthetic
recovery screenshot is in `screenshots/nginx-4a8a73b-readable/retry-endpoint-verification.png`
under the local development artifacts directory.

The earlier `171bb2f` development packages and signed OCI digests below
remain the reference artifacts for the prior accepted deployment runs.
The proxy helper and recovery changed client code. No new OCI images were
published for this revision while the development registry was unreachable.

| Check | Result |
| --- | --- |
| Default Docker deployment | **BLOCKED** for packaged end-to-end completion. SSH to the authorized disposable infrastructure jump host `192.168.86.54:22` timed out again. The earlier packaged review evidence is retained. |
| Administrator-provided certificates and native installation | Accepted on packaged `171bb2f` for Ubuntu AMD64 Docker and Debian 13 AMD64 native. Deployment was unavailable for a rerun on `3fb8048`. |
| Direct HTTPS | Packaged `171bb2f` evidence retained, including the private CA, signed Cords identity checks and restart persistence. |
| Nginx terminating proxy example | **PASS**, local synthetic Nginx 1.28.3. The template sent TLS 1.3 upstream with independent frontend trust, passed a WebSocket upgrade and a 262,160-byte POST with byte comparison, and refused an incorrect backend name with HTTP 502. Separate runs trusted a CA-issued backend and a self-signed backend. |
| Nginx passthrough example | **PASS**, local synthetic Nginx stream test. Verified HTTPS through the TCP listener and compared the served certificate fingerprint with the backend certificate. |
| Frontend recovery | The wizard retains the verified backend certificate, signing identity and enrollment material in the unlocked session. Retry skips SSH installation, uses no sudo password and independently verifies the frontend and signing identity. Packaged live recovery, persistence across a full app restart and durable resumption after locking remain pending. |
| Certificate interface | Earlier packaged picker, cancellation, incorrect key and correction checks retained. Packaged drag-and-drop, mode switching, maintenance and full proxy deployment remain pending. |
| Desktop platform | Windows AMD64 development package built with Qt 6.10.3. All four local CTest targets passed. Windows live deployment and a fresh Linux package remain pending. |
| Physical ARM64 and distribution coverage | Prior emulated Debian ARM64, Debian AMD64 and openSUSE AMD64 evidence retained. Physical Raspberry Pi OS, other physical ARM64, openSUSE ARM64, Debian Docker prerequisites, Compose-only and remaining privilege modes stay pending. |
| Overall milestone | Production acceptance remains withheld. Previously approval-gated procedures remain **BLOCKED**. |

SSH to the operational Nginx reference host `192.168.86.41` reached
host-key verification and stopped there. No operational configuration,
certificate or private key was inspected or copied. The local proxy tests
used synthetic keys and distinct frontend and backend certificate chains.
Linux client-core, protocol and server unit suites passed 59 tests.
The earlier Debian post-enrollment `UnknownIssuer` notice remains unresolved.
Code review confirmed that owner enrollment uses the inspected CA transport,
persists the scoped CA, and then installs the origin transport before claiming
ownership. Available evidence does not identify the request that produced the
notice. A live trace on an authorized disposable server is still needed.

## Packaged administrator TLS development candidate

Source revision `171bb2fdbaf41750cead11d839f2ab2d7ceb80ea`, with source archive
SHA-256 `c6920da339415e6641610308982c4aecb731720f9dc0c45d75ba69c0fd65fed9`.

| Artifact | SHA-256 or OCI manifest digest |
| --- | --- |
| `cords-171bb2f-linux-amd64-dev.tar.gz` | `4c0cf5ed8fab351cf64b1fcdfc440c24d98dc887c1ea4ddafe60de111e6c0b4a` |
| `cords-171bb2f-windows-amd64-dev.zip` | `58a930e85596216256a7dd0228f98e5d25e07ab374d85baceabbbea11c4722e0` |
| Development OCI, Linux AMD64 | `sha256:17b0acee7562aa36885e450ca4066d40c88b677f8427713b043e42d59a0120ae` |
| Development OCI, Linux ARM64 | `sha256:833db90ce6ae2d637805163ec33707ddf8388b6325e1a8993afb735304f4668c` |

The Linux and Windows AMD64 desktops were built with
`scripts/build-client-qt.py --profile dev` and Qt 6.10.3. The installed Windows
app opened and exited cleanly in an isolated startup smoke test
(`windows-packaged-isolated.png`). The server build contexts were compiled
with Rust 1.97.1 from
`985e7f8`. The only source delta at the recorded candidate revision is
`Shell.qml`, which is absent from the server build inputs. Both development
manifests used the repository Dockerfile, carry the candidate source revision,
and were independently verified with Cosign against the development public key.
The wizard selected the AMD64 artifact by digest from the disposable registry.
The ARM64 image executed the readiness command help in emulation.

The packaged Linux desktop exercised the native file picker, including cancellation,
a mismatched key with an actionable error, and correction using a leaf and
intermediate chain plus a local root CA. The review showed the DNS and IP SANs,
expiration, chain length and persistent destination before confirmation.

| Packaged workflow | Result |
| --- | --- |
| Docker with administrator TLS, Ubuntu AMD64 | Owner enrollment and automatic sidebar addition completed. A new encrypted message was accepted, and an uploaded attachment was downloaded and compared byte-for-byte. The TLS fingerprint and independent signing fingerprint persisted through container recreation. The enrolled server remained in the sidebar after the desktop restarted. |
| Native with administrator TLS, Debian 13 AMD64 | Stopped after the current operation, then resumed the same project with the reviewed files. Enrollment, sidebar addition, encrypted messaging and byte-for-byte attachment download completed. The TLS fingerprint and signing fingerprint persisted through Cords and PostgreSQL service restarts. An `UnknownIssuer` notice briefly appeared after enrollment and cleared during subsequent activity. |
| Docker with automatically generated TLS, Ubuntu AMD64 | The packaged wizard reached the installation review with Advanced collapsed and automatic certificate generation selected. SSH to the disposable infrastructure jump host timed out before the confirmation could be driven. End-to-end completion remains pending for this candidate. |

Both installations verified owner-only file modes and expected service ownership.
The private staging inbox was absent after successful deployment. The Windows
Rust suites for client core, Qt bridge, protocol and server passed 75 tests.
Four disposable-fixture or manual tests remained ignored by default. Windows
QML controls, native media and row filters passed CTest. The controller passed
on rerun after updating its stale confirmation-button locator, a test-only
change. Four controller cases that require disposable fixtures remained skipped.
The Linux
installation regression passed, checking owner-only permissions, retry with
identical material, and refusal to replace a different key. The candidate's
packaged screenshots and receipts are kept with local development artifacts
under `D:/codex-build/cords-native-deployment-47456f7/`: package and receipt
files in `171bb2f`, screenshots in `screenshots/admin-tls`. The principal
screenshots are `invalid-key.png`, `review-supplied.png`,
`docker-complete.png`, `native-stopped.png`, `native-retry.png` and
`native-complete.png`. The automatic certificate review is
`managed-review.png`.

The following prior results remain supporting evidence: clean Ubuntu Docker
prerequisite installation, complete emulated ARM64 deployments, openSUSE
Tumbleweed AMD64 native deployment, proxy coverage and signed TLS rotation.
The consolidated run leaves drag-and-drop interaction, custom TLS through a
terminating proxy, upgrades with existing administrator certificates, other
desktop packages and live Windows deployment, Debian Docker prerequisite and
Compose-only installation, the remaining live privilege variants, and
physical ARM64 including Raspberry Pi OS and openSUSE ARM64 pending.
Previously approval-gated procedures remain
**BLOCKED**. Production acceptance remains withheld.

## Docker wizard and HTTPS continuity

| Check | Current result |
| --- | --- |
| Docker workflow implementation | `47456f729a6d17097af0501890a6668128ef264d` adds release-digest and platform selection, Cosign verification, explicit host-change confirmation, prerequisite installation paths, isolated Compose configuration, TLS readiness and identity checks, and owner enrollment. The wizard reports progress, stops at operation boundaries, and retries the same project while the review remains open. |
| Docker AMD64, existing prerequisites | **PASS** in a disposable Ubuntu 24.04 VM using the existing cloud-init infrastructure. The native Qt test applied the confirmed, signed-image deployment using existing Docker and Compose with passwordless sudo. SSH key verification, HTTPS readiness, owner enrollment, sidebar integration, public and encrypted messaging, and encrypted attachment save with byte comparison passed. |
| Docker ARM64, emulated | **PASS** on a QEMU-system Debian 13 ARM64 guest using the signed ARM64 digest. Earlier attempts exposed Debian's separate `docker-cli` package and Compose 2.26's log formatting. `fa68f09` and `bf1a5e8` address those failures. The final run passed enrollment, messaging, attachment byte comparison, and an authenticated send after container recreation. Physical ARM64 acceptance remains pending. |
| Prerequisite installation | **PASS** for Ubuntu 24.04 AMD64 from a second clean disposable VM with neither Docker nor Compose present. The confirmed wizard installed `docker.io` `29.1.3-0ubuntu3~24.04.2` and `docker-compose-v2` `2.40.3+ds1-0ubuntu1~24.04.1`, started Docker, and passed the same owner, messaging, and attachment checks. Debian 13 and the Compose-only live installation paths remain unverified. |
| Native Debian 13 AMD64 | **PASS** in a clean disposable Debian 13 VM. The `e5bebd3` desktop fixture deployed the signed Linux artifact, installed PostgreSQL 17.12, Skopeo, and umoci, and started the dedicated systemd units. Owner enrollment, sidebar integration, public and encrypted messaging, and attachment round trip passed. The guest had no Docker installation. |
| Native Debian 13 ARM64, emulated | **PASS** for the approved development fixture in the QEMU-system Debian guest. Verified native service deployment, owner enrollment, public and encrypted messaging, attachment byte comparison, both persistent fingerprints after service restart, and a new accepted encrypted send. Raspberry Pi OS hardware acceptance remains pending. |
| Native openSUSE Tumbleweed AMD64 | **PASS** on disposable snapshot `20261210` with SELinux enforcing. `1c54056` adds persistent labels for the dedicated PostgreSQL data and socket paths. Enrollment, messaging, and attachment byte comparison passed. Both services and cryptographic identities persisted after restart. The Native option is enabled on the verified AMD64 snapshot. |
| Signed TLS rotation | `de97b13` adds operator authorization, server-published proof and client persistence. Tests reject gaps, rollback, invalid signatures, and expired authorization. A live desktop-bridge run followed an authorized replacement after the Linux server and Windows bridge both restarted. |
| Direct HTTPS integration | The `641f2406b2a947c362024128106a2db190b4cbc1` native bridge test joined using an imported self-signed certificate, enrolled the owner, sent public and encrypted messages, uploaded and downloaded an attachment, and sent again after both restarts. The fixture used Linux AMD64 with unprivileged, loopback-only PostgreSQL 18.3 in WSL. It did not use Docker. |
| Desktop installation review | The Windows Qt controller test opened Create or Join and exercised the production review UI with synthetic state. The screenshot is labeled as fixture evidence and did not trigger a host change. |
| SSH key and privilege regression | A local synthetic SSH server accepted actual password and OpenSSH authentication, including a protected OpenSSH key, and protected PPK v2 and v3 keys. It rejected unknown or changed host keys before user authentication and checked the separate sudo input. Platform agent acceptance and all privilege modes during a real Docker install remain pending. |

The ordinary client, protocol and server suite passed 53 tests from the archived
Docker revision. The first live native run exposed a worker stack overflow in
the development build. `641f240` increased the worker's stack reservation and
boxed the Docker future. The fixture then passed, including HTTPS reconnection
after signed rotation and attachment byte comparison.

### Fresh development artifacts

| Artifact | Source | SHA-256 |
| --- | --- | --- |
| `cords-641f240-windows-amd64-dev.zip` | `641f240` | `6ab6a7d83c5ab5996f30875ac978379bceffac60cdfe0c4e79d9e030c2ec339b` |
| `Cords.exe` in the ZIP | `641f240` | `00c2a18b193c62084537cd076742dd70b00f7f6bae292020fbca7958d8d7f4ba` |
| `cords-server-47456f7-linux-amd64-dev.tar.gz` | `47456f7` | `c4732478dca02a84b3b98bfc3d45c6a4cd6349a0e2d091fa3ccc720d08c18506` |
| `cords-server` in the tarball | `47456f7` | `31bb514b3b613d3e4bd1deda3186fc0b5d28c37eb49f039725b4598639267d28` |
| `cords-9758433-windows-amd64-dev.zip` | `9758433` | `1a7e209e39d03892e947c4cc787bcbc8b02592723d53e758c6ad1de395779` |
| `Cords.exe` in the `9758433` ZIP | `9758433` | `f9a3e96c75cfe0062f0e2f0725a0a9b8a9a9a74e51cb1d8a6842d5f6f0d91f98` |
| `cords-784c58e-linux-amd64-dev.tar.gz` | `784c58e` | `ff7229737188bb548f49d46a1f69a5b2273a37d969cd5bcb651a1bc837a3b583` |
| `Cords` executable in the Linux desktop tarball | `784c58e` | `73d2869c262b67e2d38089bddc2365712f460768d861a4b47e3ab2969f901b9a` |
| `cords-e5bebd3-linux-amd64-dev.tar.gz` | `e5bebd3` | `abdfc2c866795f430fba76327b74b3ec1e0632c37d03cb657be2e5625be7e1ee` |
| `Cords` executable for the native Debian test | `e5bebd3` | `2cd9d4269b4d7c528c525c12b3b6bf50e94c25e6d46d5324b73795ab20acba71` |
| `cords-e832774-linux-amd64-dev.tar.gz` | `e832774` | `0f791365613179f45326f0d5f408bfe66d864fa6fbe194ced107991728548d4b` |
| `Cords` executable for the proxy tests | `e832774` | `4e52e52204a428c44ad0f158b7f46d0aaee7798570de3110c23d523cea0aa232` |

Artifacts and screenshots are under `D:/codex-build/cords-native-deployment-47456f7`.
The Linux tarball is an unsigned local development build with configuration and
migrations. It cannot satisfy the wizard's signed OCI artifact requirement.

The installed `9758433` package reopened the live direct HTTPS fixture after
server TLS rotation and displayed the encrypted channel, attachment, and a
message sent after reconnecting. The screenshot is
`screenshots/packaged-live-reconnect-9758433.png`. The packaged restart
verified the SQLite migration fix for LF and CRLF checkouts.

Revision `784c58e5a963bf5263d9258934dd72a0009857a6` builds development
OCI artifacts with `scripts/build-development-oci.sh`. Its debug deployment
client accepts a designated registry, scoped CA, and development public
signing key through environment variables. The disposable VM hosts the HTTPS
registry on loopback and holds the dedicated private signing key. The build
script records each source revision, platform, immutable image digest, and
verification result. The Windows desktop package from this revision built
successfully. Deployment acceptance uses the Linux package inside the VM
because workstation SSH forwarding was rejected.

The AMD64 development index is
`localhost:5443/cords-development@sha256:539126ce97b2433a582325c1072fdcb93830ed6ae39c00a5267b9f90fbe10708`.
It contains the runnable manifest
`sha256:01e9b2737b2931386148a9aeb5ebb18c9fc0790217377c32ac96b8eb88a796cc`
and build provenance. The initial BuildKit push selected HTTP for the
loopback registry. The successful retry exported the same cached image as an
OCI archive, preserved the digests during the HTTPS upload, and verified the
index from the registry using Cosign and the dedicated development public key.
For direct BuildKit pushes, configure `http = false` and the registry CA in
the registry section of `buildkitd.toml`.

The ARM64 development index is
`192.168.122.89:5443/cords-development@sha256:ae672333c96a8991cbecf1493a728c12f40a8b2264e7abfebe3574b10c27c879`.
Its runnable manifest is
`sha256:6cf1f5e00e303f6fb4c0560866eb71556d55b2a29bf15ea75b7f826ee9309ffe`.
The same `784c58e` source archive was cross-compiled with Rust 1.97.1 and Zig
0.15.2 using `cargo zigbuild --locked --release --target
aarch64-unknown-linux-gnu.2.36 --bin cords-server`. The resulting AArch64
binary had SHA-256
`5b04a0327e3a54c4662bb2adac6849af59412422fd2caf96d670717134cc0ede`.
The maximum referenced glibc symbol version was 2.34. The unchanged
repository Dockerfile used a BuildKit `builder` named context containing that
binary at `source/target/release/cords-server` and the same revision's
migrations at `source/migrations/postgres`. The development registry received
the OCI archive over HTTPS with preserved digests before Cosign signing and
verification. The slower emulated compilation was cancelled after this image
passed signature verification and its user-mode startup check.

The Linux package started with its packaged Qt xcb plugin after the Ubuntu
guest installed `libxcb-shape0`. The empty account listing was a packaged
startup smoke test. The current Qt controller test `liveServerDeploymentWorkflow`
requires the private `CORDS_QT_DEPLOYMENT_FIXTURE` JSON and an isolated account
directory. It exercises the production chooser and installation confirmation
with real SSH, then checks sidebar enrollment, public and encrypted messages,
and an encrypted attachment round trip.

In the AMD64 Docker run, forcing recreation of the Cords container preserved
the TLS public key and Cords signing key. Requests over TLS 1.2 and plaintext
failed. The installed Linux desktop package reopened the encrypted channel
and displayed both its messages and attachment. A separate restarted Qt
controller sent an encrypted message that the server accepted after the
recreation. See `screenshots/docker-review.png`, `screenshots/docker-complete.png`,
and `screenshots/packaged-docker-reconnect.png`.

The native installer reuses the SSH confirmation, privilege handling, artifact
selection, HTTPS identity verification, and owner enrollment used by Docker.
It verifies the image signature, uses Skopeo and umoci to extract the server
binary and migrations, and installs dedicated Cords and PostgreSQL systemd
units. PostgreSQL for Cords uses a private Unix socket and separate persistent
state. The package manager can initialize its distribution-default PostgreSQL
service during initial package installation, which appears in the plan review.
On Debian 13 AMD64, restarting the Cords systemd unit kept both persistent
identities and the application data. The installed package reopened the
encrypted channel and the restarted Qt controller sent another message that
the server accepted. See `screenshots/native-debian-amd64/native-packaged-reconnect.png`.

The physical ARM64 reference remains read-only. Both ARM64 deployment results
used a Debian 13 ARM64 guest under QEMU system emulation, with the ARM64
kernel and a separately verified ARM64 Cosign binary. The captured Qt tests
and review screens are under `screenshots/arm64-docker-verified`,
`screenshots/arm64-native-verified`, and `screenshots/native-tumbleweed-retry`.

Revision `e832774` adds optional certificate DNS names, IP addresses, and
organization, plus explicit direct HTTPS, HTTPS reverse proxy, and TLS
passthrough choices. Revision `2093540` shows the verified Cords signing
fingerprint, backend and public TLS fingerprints, and the owner account after
creation. Direct and passthrough deployments compare the public TLS key
against the SSH-obtained certificate. Terminating proxies use separate public
certificate validation and still require the Cords signing fingerprint match.

Both reverse-proxy modes passed with `e832774` on disposable AMD64 Ubuntu.
TLS passthrough forwarded the project's own certificate. The terminating
Nginx fixture served a distinct certificate trusted by the desktop OS and
verified the Cords certificate on its TLS 1.3 upstream. Both live Qt runs
completed owner enrollment, sent public and encrypted messages, and saved
an encrypted attachment with exact byte comparison. The generated backend
certificate contained the requested DNS name, IPv4 and IPv6 SANs, and
organization.
Review and enrollment evidence is under `screenshots/proxy-passthrough` and
`screenshots/proxy-termination`. The current client-core and Cords server
unit suites passed 32 tests, and the Qt Rust bridge checked successfully.
The `2093540` direct Docker fixture also completed with matching TLS
fingerprints visible in `screenshots/deployment-identity/deployment-complete.png`.
A negative fixture used the trusted terminating proxy while it deliberately
forwarded to a different Cords signing identity. The wizard rejected the
endpoint and the new local account's sidebar stayed empty.

At that checkpoint the GUI provisioned self-signed backend certificates,
and administrator-provided files were configured directly on the server.
The packaged candidate above verifies both installation backends with
administrator-provided files. Physical ARM64, Raspberry Pi OS, openSUSE
ARM64, and complete live coverage of SSH and privilege modes remain pending.

The administrator TLS file validator now checks bounded PEM inputs, key
matching, DNS and IP SANs, and the selected CA chain before host changes.
Two local unit tests cover a matching and mismatched key, rejection of
private key material in a CA input, and a signed leaf and intermediate.
The validator is available in the Rust core. Wizard selection, persistent
installation of these files, and packaged functional acceptance for this
mode remain open. The [wizard operator guide](../server-deployment.md)
documents the already verified deployment paths.

The server's local readiness probe now accepts an explicit socket address
while validating the HTTPS name in the URL. The local TLS test exercises
DNS and IP SANs, rejects a different name, and retains the existing
plaintext rejection and persistent identity checks.

To reproduce the live direct HTTPS regression, create an isolated unclaimed
Cords server with a generated self-signed certificate. Set
`CORDS_DEPLOYMENT_HTTPS_FIXTURE` to a private directory containing its HTTPS
origin in `origin`, public certificate in `server.pem`, and one-time bootstrap
secret in `claim`. Run
`cargo test -p cords-qt-bridge --test deployment_https --locked -- --ignored`.
For rotation coverage, set `CORDS_DEPLOYMENT_ROTATE_FIXTURE` and have the fixture
authorize and install the new TLS key when the test writes `rotate-request`.
Write `rotation-ready` after HTTPS readiness returns. Keep the original public
certificate in `server.pem` so the fixture tests the existing trust pin.

Previously approval-gated procedures remain **BLOCKED** and unattempted. No
reference host was modified. Production acceptance remains withheld.

## Earlier preflight checkpoint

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
| `192.168.86.41` | Read-only SSH from the trusted reference host reported Debian 13.6, ARM64, glibc 2.41 with a Raspberry Pi package revision, OpenSSL 3.5.7, and systemd 257 on a Raspberry Pi 4 Model B. The Debian trixie arm64 cache offers PostgreSQL 17.12. The observed `os-release` identifies Debian, and the package ABI and hardware evidence support testing this system through the Debian backend. |
| `mainsrv.archuser.org` | Read-only SSH from the trusted reference host reported Debian 13.7, AMD64, glibc 2.41, OpenSSL 3.5.10, and systemd 257. The Debian trixie amd64 cache offers PostgreSQL 17.12. |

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
