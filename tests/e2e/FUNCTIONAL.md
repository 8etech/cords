# Functional product acceptance

Use the fixed source and verified package receipts described in [the E2E guide](README.md). Run the public-channel matrix with `python tests/e2e/run.py procedure CORDS-FUNC-RBAC-001`. Keep the disposable server and native client profiles private. Export only reviewed screenshots and structured results. Use different vault directories for the owner and member.

## Server boundary

On the test host, run `python3 functional_server.py /absolute/owned-run/source` from the staged E2E tools after verifying that snapshot. Add `--procedure CORDS-FUNC-WIRE-001` to select a single check. The runner uses the existing server-core PostgreSQL fixtures. The checks cover signed-session policy enforcement, live TLS notifications, admission, MLS roster changes, and device and root revocation. They complement the matrix and have their own scope.

## Packaged Linux workflow

Use the existing Linux builder and a new moderated-admission server. Verify the package checksum, use the run's certificate authority for the two isolated test profiles, and display both Qt windows through the Linux test display. Give each local vault a disposable passphrase using the UI. Enter only synthetic test text and verify the full draft before sending. Keep ownership codes and passphrases out of screenshots and exported artifacts.

| ID | Procedure and expected result |
|---|---|
| `CORDS-FUNC-GUI-001` | In each package window, choose Add new and create a local identity. Both open the main view with independent empty server lists. Use the switcher and log back in as the member. The saved server, channel and local history reappear. |
| `CORDS-FUNC-GUI-002` | Connect as owner to the unclaimed server and enter its startup claim code. Create a public channel. Connect as the independent member and verify the pending view has no channel access. Approve the applicant under Server settings → Requests. The member sees the channel and the pending status clears. |
| `CORDS-FUNC-GUI-003` | As owner, create an empty custom role under Roles & permissions. In Manage Members → Add members, identify the applicant by verified name or by comparing the fingerprint, assign the role, and verify the assigned count and confirmation. Record any requirement for out-of-band identity lookup. |
| `CORDS-FUNC-GUI-004` | Inspect Server settings → Channels and attempt to locate category editing, per-channel role overrides, and moderation controls. Record whether the operator can configure the matrix using supported controls. |
| `CORDS-FUNC-GUI-005` | Open the same public channel in two native windows. Send a distinct synthetic message in each direction. Verify both clients display both markers in order. |

Record separate results for initial package launch, native mouse and keyboard interaction, headless fixtures and live server workflows. Verify removal of the owned VMs, server containers and database storage after collecting evidence.

## Isolated remediation retest

On the dedicated host, stage `isolated_desktop.py` and `isolated-desktop.sh` with the existing E2E tools. Run `python3 isolated_desktop.py /absolute/verified-client.tar.gz /absolute/verified-server-run/source`. It checks both build receipts and launches two separate vaults against an owned deployment. The guest starts Xvfb with TCP disabled. Use the guest's `~/cords-desktop/control.env` over ordinary SSH to identify the private display and client processes. No workstation X11 forwarding, clipboard sync, vault reuse, or personal input is involved.

Stage `isolated-desktop-input.sh` beside the launcher. For a separately packaged server, pass `--server-binary /absolute/verified-server-run/server-release/bin/cords-server`. Keep the binary inside the same run as the verified source. The launcher checks it against that run's build receipt before provisioning a guest.

Repeat `CORDS-FUNC-GUI-002` and `CORDS-FUNC-GUI-003` with synthetic identities. Leave the requester idle after approval and verify that the waiting notice changes without a manual refresh. Check role-member search against the verified name, then verify the account fingerprint before assigning. For an account with no agreed canonical profile, the client may show a common signed nickname from its admitted device cards. Conflicting device names leave the fingerprint as the disambiguator.

For visible Computer Use, attach a VNC viewer to the guest-local display over an authenticated SSH tunnel. Bind `x11vnc` to guest loopback and use `-noclipboard -nosetclipboard -noprimary -nosetprimary` to block both clipboard selections in both directions. Enter synthetic text through guest-local keyboard events and keep captures on the guest until reviewed.

For a synthetic password or claim code, identify the packaged process from the private launcher receipt and observe the active window and focused field before typing. Pipe only the credential to the staged guest script `bash ~/isolated-desktop-input.sh ~/cords-desktop PID WINDOW_ID`. It rejects a different executable, process, active window, or focused window. Keep window switching, keyboard navigation, and submission outside that invocation. Verify the resulting view before typing another credential. Discard any capture or log from a misdirected entry and discard the affected disposable credential. Export only reviewed app-only captures and allowlisted metadata.

When testing the channel permission summary, check visibility, read, and send separately. The summary represents the selected account and device's last verified server actions. It does not promise MLS history or authorize actions. Capture reviewed window-only screenshots before creating `~/cords-desktop/stop`. Retain neither the vaults nor the guest clipboard.

Run `functional_server.py SOURCE --procedure CORDS-FUNC-WIRE-009` for authenticated HTTPS checks against known routes in both confidentiality modes. It checks send denial separately from read denial and repeats both checks with a fresh session. Run `CORDS-FUNC-WIRE-010` to exercise a stale MLS removal reservation after another committer takes over. The latter checks the relay refusal that permits the client to discard its rejected staged commit without disturbing the current epoch.

For native roster restoration, keep the member's packaged client open throughout. Publish a KeyPackage in Account settings → Identity, then use Server settings → Channels → Add device from an authorized committer. Verify that both clients exchange a marker. Use Remove device, observe the channel disappear for the member without restarting, and confirm a fresh owner message succeeds once exclusion commits. Grant the member the built-in admin role, publish a new KeyPackage, add the device again, and exchange a second marker. Repeat with a custom granting role when the native channel override editor is available. This procedure exercises explicit MLS enrollment. Confirming a role assignment alone establishes policy eligibility only.

### Channel permission editor

Open a channel, then select Server settings → Channels → Load channel permissions. For a role, choose Inherit, Allow, or Deny independently for visibility, reading, and sending, then save. Restore inheritance clears those three overrides for the selected role. The inherited preview represents that role and its documented inherited roles. An account's effective access can also depend on other assignments, admission and current MLS participation.

The server checks the current scoped management permission and role hierarchy, serializes the edit with its expected policy revision, and records its policy audit entry in the same transaction as affected MLS exclusions. A send-only denial does not change read eligibility. A loss of eligibility disables delivery and queues removal for each affected active leaf. The application-message fence stays in place until the encrypted roster is reconciled. Restoring eligibility permits fresh enrollment after the exclusion completes and does not reuse old group keys. Public channels use the same policy evaluator and have no MLS roster to reconcile.

The PostgreSQL procedure CORDS-FUNC-WIRE-006 applies an encrypted channel read denial through the authenticated policy API and verifies that it queues a signed removal and fences application messages until the authorized commit succeeds.

`CORDS-FUNC-WIRE-004` verifies that an authenticated TLS event connection still
receives notices from the allowed route after read revocation, while notices
from the public and encrypted restricted routes are suppressed. Repeat with a
new connection using the same credentials. The socket is server-wide, so it
must continue working for authorized routes. The test injects route notices
at the server's broadcast boundary. Use WIRE-009 for the separate content and
fresh-session checks.

### Revoked access after reconnect

Run against a newly provisioned server with the packaged client. Create an
owner and independent ordinary member. Before each procedure, use the native
editor to establish access and exchange markers on a public control and an
encrypted test channel. Revoke the member's read permission through the native
editor. Wait until an authorized member can send a new marker in the encrypted
channel after exclusion. Keep both marker values synthetic and unique per
procedure.

| ID | Reconnection procedure |
|---|---|
| `CORDS-FUNC-GUI-007` | Interrupt only the member client's connectivity to the owned server, then restore it. Leave the client process running. |
| `CORDS-FUNC-GUI-008` | Close the member client fully and reopen the same vault in a new packaged client process. |
| `CORDS-FUNC-GUI-009` | Lock the member vault and unlock it in the same process. |
| `CORDS-FUNC-GUI-010` | Authenticate the existing member from an independently verified fresh session. Record how the fresh session was established. |
| `CORDS-FUNC-GUI-011` | Disconnect the member, restart the owned server with its persistent storage, verify server readiness, and reconnect the member. |

With the isolated Linux launcher, create an empty `restart-member` file in
the guest run directory before closing the member window normally for
GUI-008. Wait for `control.env` to publish the new member PID, resolve its
new window ID, and unlock the existing vault. The launcher treats a crash
or exit without an armed restart as an error.

For each row, require the control channel to receive a new marker to confirm
the connection is active. Verify the restricted channel is absent and the
member cannot read its new markers or participate in MLS. Supplement the GUI
with a known-ID request for history, attachment content, and MLS Welcome
material using the member's authenticated session. Record those outcomes
individually. Prior plaintext cached by an authorized member is outside the
future-access check. Verify cryptographic exclusion separately by giving a
copy of the new ciphertext to the previously enrolled device's retained
pre-exclusion test state and checking that decryption fails. Keep all secrets
and raw client state out of exported evidence.

### Rejected-send presentation

For `CORDS-CHANNEL-RC-002`, keep a member enrolled in an encrypted route, deny
only Send through the owner’s native permission editor, and submit a unique
marker from the member. The server must reject it and the peer must never see
it. The member must see a failed row and the submitted version of the draft
must clear once recorded. Restart
the member and, after a later authorized re-enrollment, inspect the transcript
again. Record the local presentation independently of server authorization.
See `CORDS-DEF-CHANNEL-001` in the release-candidate acceptance report.

### Durable outgoing messages

Use two packaged clients with separate vaults and a disposable server. Use
unique synthetic markers and keep all administrative changes in the native GUI.

| ID | Procedure and expected result |
|---|---|
| `CORDS-FUNC-OUTGOING-001` | Send in a public channel while connected. The submitted draft clears once recorded. The sender reports server acceptance and the recipient sees the marker once. Neither the sender's status nor its tooltip implies recipient delivery or reading. |
| `CORDS-FUNC-OUTGOING-002` | Deny only Send for the ordinary member. Keep both windows connected, submit, and check for a failed row and an empty composer. Restore Send, compose a distinct marker, and confirm that the peer sees exactly that text. Lock and unlock, then restart the member. Check that the failed row remains and neither submitted marker returns as a draft. |
| `CORDS-FUNC-OUTGOING-003` | In the disposable environment, interrupt connectivity before the relay receives a submission. Confirm the durable row clears the submitted draft and that transport uncertainty appears separately from a rejection. Type a different draft while the operation is pending. Restore connectivity and check that the first marker appears once on the peer and that the new draft remains local. |
| `CORDS-FUNC-OUTGOING-004` | Withhold the relay response after the server accepts a different marker. Verify acceptance independently at the peer or by an authorized history read before restoring the sender's connection. Check the sender's uncertain status, then restore connectivity. Require one matching history record and one transcript row after reconciliation. |

Record the interruption mechanism, ordering, and evidence for each boundary.
The isolated launcher can start its fixture proxy with
`CORDS_E2E_EVENT_FAULT=1`. Before submitting, write `before ROUTE_ID` or
`after ROUTE_ID` to the owned run's `tls/event-fault` control file. Use the
public test route's stable identifier. The proxy holds a matching event POST
or its response for three seconds, then closes that connection. Confirm the
intended boundary in `tls-proxy.log` and delete the control file before
checking reconciliation. In the after case, require a successful backend HTTP
status and independently confirm the accepted history. Leave the fixture
mode disabled for ordinary runs.

Run the composer Qt tests for a failure before durable recording and for edits
and account or channel changes across a pending submission. Run the resilience
scenario for process interruption on both sides of relay acceptance. Keep wire,
Qt, development-driver, and packaged native results individually attributable.

### Attachment format and blob storage

| ID | Procedure and expected result |
|---|---|
| `CORDS-FUNC-ATTACHMENT-001` | Run `cargo test --locked -p cords-protocol attachments::tests`. Reject impossible ciphertext layouts, mismatched route or object identifiers, invalid display metadata, and inconsistent plaintext lengths. The descriptor's debug representation omits the key and private metadata. |
| `CORDS-FUNC-ATTACHMENT-002` | Run `cargo test --locked -p cords-crypto attachments::tests`. Require the libsodium vector to match and reject incorrect chunk order, binding, length, complete digest, and truncation. |
| `CORDS-FUNC-ATTACHMENT-003` | Run `cargo test --locked -p cords-server-core --lib attachment_blobs`. A stored chunk survives reopening, exact retries succeed, and conflicting writes preserve the first complete chunk. Reject out-of-range and truncated chunks. |
| `CORDS-FUNC-ATTACHMENT-004` | Apply the PostgreSQL migrations in a disposable PostgreSQL 17 database, then run `psql -X -v ON_ERROR_STOP=1 -f tests/e2e/attachment-reservations.sql` against that database. Reject invalid length, unsealed association, and cross-route association. Event retention clears the live sequence while preserving prior association state. |
| `CORDS-FUNC-ATTACHMENT-005` | On the dedicated host run `python3 tests/e2e/functional_server.py VERIFIED_SOURCE --procedure CORDS-FUNC-ATTACHMENT-005`. Independent client-core vaults use authenticated HTTPS against a disposable PostgreSQL-backed server. Exercise public and MLS attachment messages, byte-for-byte retrieval, pre-association and revoked retrieval denial, incomplete finalization, idempotent reservation, cancellation, and reclamation that preserves associated bytes. The extended procedure also reopens the sender vault, replays staged ciphertext, and checks corrupt content rejection. |
| `CORDS-FUNC-ATTACHMENT-006` | Select this procedure with the same TLS runner. Nine concurrent reservations across two routes for one account must yield eight reservations and one quota refusal. Denying Send must reject continuation, finalization, and re-reservation under the already-issued member session. |
| `CORDS-FUNC-ATTACHMENT-007` | Run `suite.py scenario attachment-resilience --archive VERIFIED_ARCHIVE --manifest SOURCE_MANIFEST` on the dedicated host. For each channel mode, inject process loss before relay submission and after the relay response. Verify exactly one message and association in three clients, byte-for-byte retrieval, and content persistence after restarting the server. |
| `CORDS-FUNC-ATTACHMENT-008` | Select with the TLS runner. Use separate PostgreSQL databases, identities, TLS trust roots, blob roots, and client vaults. Replay a foreign reservation at a local route, retrieve a known foreign object, and try to associate a local object UUID with a foreign server binding. Require rejection and an empty relay transcript. Substitute ciphertext at the controlled storage boundary and require complete client verification to fail. |
| `CORDS-FUNC-ATTACHMENT-009` | Near the real 20 GiB logical ceiling, race separate authenticated accounts on public and MLS routes. Expect one success and one quota refusal, an identical successful replay, and no capacity release until cancellation or expiry reclamation. Seed reserved capacity in the disposable database to conserve host disk. |
| `CORDS-FUNC-ATTACHMENT-010` | Use current client-core against a TLS fixture with no signed attachment feature. Ordinary text remains usable and the client rejects attachment staging explicitly. Procedure 005 additionally requests mixed-channel history without a format declaration and checks the upgrade response at the first attachment event. |
| `CORDS-FUNC-ATTACHMENT-011` | Run `attachment_legacy.py` with the old server source and executable, the current driver executable and build receipt, and the current source for SQLite migrations. The runner verifies both executable hashes, starts the older server on disposable infrastructure, and requires successful text before and after explicit attachment refusal. |
| `CORDS-FUNC-ATTACHMENT-012` | Run `attachment_mixed_clients.py` with verified current server and client executables and a verified older client rebuilt from its exact source. Require the older client to send ordinary text before the mixed channel's first attachment, encounter HTTP 426 when reading that attachment, and continue sending text in a separate channel. The current client must verify the attached bytes. |

The TLS procedure uses synthetic attachments and a temporary trust root.
Preserve the suite receipts and the structured per-procedure verdict.
Packaged interaction, independent network interruption and additional
authorization cases have separate acceptance gates.

### Packaged Linux attachment dialogs

Build both archives from a single recorded source revision. The [packaged
attachment runner](run-packaged-attachment.sh) verifies both SHA-256 sums,
deploys the verified server binary, and opens three packaged clients with
separate vaults on the disposable Ubuntu desktop.

| ID | Procedure and expected result |
|---|---|
| `CORDS-NATIVE-ATTACHMENT-001` | Create three identities, claim the server, request admission and approve both requests using the packaged GUI. Require both member windows to connect. |
| `CORDS-NATIVE-ATTACHMENT-002` | Create a public channel. Stage three synthetic files, remove one before handoff, and send the other two together. Both member vaults save each file through the Qt dialog. Compare the expected and saved hashes. |
| `CORDS-NATIVE-ATTACHMENT-003` | Create the default MLS channel. Wait for both member devices to gain secure access. Send an attachment with the native composer, save it from both member vaults, and compare hashes. |
| `CORDS-NATIVE-ATTACHMENT-004` | Enable the runner's `--attachment-delay` fixture option. Cancel an upload with visible progress, retry from its retained draft, then navigate to a control channel and send text while the retry is active. Require that the recipient observes the text and the attachment eventually appears in its original conversation. |
| `CORDS-NATIVE-ATTACHMENT-005` | In the disposable Linux Qt fallback dialog, verify a Unicode basename containing spaces and compare byte count and SHA-256. Cancel a separate dialog and attempt to save into a run-owned unwritable directory. Require those paths to remain absent. |
| `CORDS-NATIVE-ATTACHMENT-006` | With the fixture delay, cancel a download while progress is visible. Require the destination not to exist. Retry explicitly and compare the resulting file's byte count and SHA-256. |
| `CORDS-NATIVE-ATTACHMENT-007` | With `--save-edges`, select Home and Downloads independently. Verify both destination paths and both file digests. |
| `CORDS-NATIVE-ATTACHMENT-008` | Select a run-owned pre-existing file. If Qt requests confirmation, confirm the attempt and require the application to refuse publication. Verify the original synthetic sentinel remains intact. |
| `CORDS-NATIVE-ATTACHMENT-009` | Remove a run-owned empty destination directory after selecting it in the dialog. Require failure and no published file. |
| `CORDS-NATIVE-ATTACHMENT-010` | Mount a 128 KiB temporary filesystem in the disposable guest and save a larger fixture there. Require an insufficient-space error and an absent destination. Unmount the filesystem before teardown. |
| `CORDS-NATIVE-ATTACHMENT-011` | With `--attachment-delay --transfer-lifecycle`, stage a second channel's draft while the source upload still shows progress. Verify that the original submission appears in its route and the second draft remains separate. |
| `CORDS-NATIVE-ATTACHMENT-012` | Lock the member's vault while a delayed download is active. Require an absent destination through unlock. Explicitly retry and compare size and SHA-256. |
| `CORDS-NATIVE-ATTACHMENT-013` | Cleanly close the packaged member while a delayed download is active. Restart and unlock the same vault, require an absent destination, then explicitly retry and compare size and SHA-256. |
| `CORDS-NATIVE-ATTACHMENT-014` | With `--attachment-delay --crash-transfers`, send a synthetic attachment and require visible upload progress before sending SIGKILL to the packaged member. Confirm status 137, restart the same vault, check empty recipient history, and verify a fresh explicitly submitted attachment by size and SHA-256. |
| `CORDS-NATIVE-ATTACHMENT-015` | In the same mode, send SIGKILL during active download. Restart, require an absent destination and named temporary file before and after unlocking, then verify an explicit retry. |
| `CORDS-NATIVE-ATTACHMENT-016` | In the same mode, switch from the downloading vault to a separate local identity while the transfer is active. Require an empty conversation view and no publication. Return to the original vault and verify an explicit retry. |
| `CORDS-NATIVE-ATTACHMENT-017` | With `--attachment-delay --native-recovery`, withhold a sealed attachment's event from the relay, confirm the sealed reservation has no event association, and terminate the packaged sender. Restore the relay, unlock, and verify exactly one event and one attached object with recipient integrity evidence. |
| `CORDS-NATIVE-ATTACHMENT-018` | In the same mode, withhold the successful response after a sealed attachment has been associated. Terminate the packaged sender, then verify exactly one event and object after successful recovery. |
| `CORDS-NATIVE-ATTACHMENT-019` | Restart the owned server during a packaged download. Verify the original attachment and an ordinary message after restart, and check the association and event counts. |
| `CORDS-NATIVE-ATTACHMENT-020` | With `--attachment-delay --transfer-revocation`, deny Send through the native public-channel override editor while Alpha uploads. Observe a successful chunk before revocation and an HTTP 403 on a later chunk. Require no event or association, restore Send and submit explicitly. |
| `CORDS-NATIVE-ATTACHMENT-021` | In the same mode, deny Read during Bravo's public-channel download. Require a later chunk HTTP 403 and no publication. Verify that the owner can still save Alpha's attachment and match its size and SHA-256. |
| `CORDS-NATIVE-ATTACHMENT-022` | Repeat the active Send revocation procedure in an MLS channel with all three devices enrolled. |
| `CORDS-NATIVE-ATTACHMENT-023` | Repeat the active Read revocation procedure in the MLS channel and verify that a removal commit leaves only the authorized owner in the current roster. |
| `CORDS-NATIVE-ATTACHMENT-024` | With `--publication-crashes`, catch entry to the unnamed staging-file open in the verified destination parent and terminate the packaged process. Require an absent destination and verify a subsequent explicit save. |
| `CORDS-NATIVE-ATTACHMENT-025` | Terminate at a private staging write before publication. On Linux filesystems with anonymous publication, catch a write into the anonymous file. For the copy-based fallback, catch the verified-content copy into the private named file. Inspect the destination and staging files after restart. |
| `CORDS-NATIVE-ATTACHMENT-026` | Terminate on entry to the exact destination's atomic no-clobber syscall. Require no destination and inspect remaining staging after restart. |
| `CORDS-NATIVE-ATTACHMENT-027` | Terminate after the exact destination's successful no-clobber syscall and before application acknowledgement. Verify the finalized destination's size and SHA-256 after restart. |
| `CORDS-NATIVE-ATTACHMENT-028` | In the Qt fallback dialog, type a synthetic absolute filename while browsing a different folder with a matching nested path. Require either exact-path publication with matching bytes or a clear refusal with both paths absent. |
| `CORDS-NATIVE-OUTGOING-005` | With `--save-edges`, deny Send for `$default` in a dedicated public channel. Require a failed message row and cleared composer. Restore inherited Send and verify a second message from the owner account. Restart the member process, unlock its vault, and require the original failed row to remain visible. |
| `CORDS-NATIVE-OUTGOING-006` | With `--attachment-delay --native-recovery`, interrupt a native text POST before forwarding, observe uncertainty and a cleared composer, type a new draft, restore the relay, and verify that the new draft survived and exactly one accepted event reached another client. |
| `CORDS-NATIVE-OUTGOING-007` | In the same mode, interrupt the relay response for a native attachment-bearing message. Verify independent recipient observation while withholding the response, one accepted event and object after reconciliation, and preservation of a newly entered draft. |
| `CORDS-DEF-ATTACH-NAV-001` | Start a transfer large enough to show progress. Attempt to open another channel and submit a separate message before the transfer completes. The expected behavior is continued transfer and independent navigation and messaging. |

Use the runner's `--diagnose-seconds` option to preserve a failed synthetic
session briefly for interactive diagnosis. Smoke results cover only the
listed native workflow and must be combined with the authenticated transfer,
authorization, cancellation, restart and outgoing lifecycle procedures before
assessing the complete attachment milestone.

For `CORDS-FUNC-GUI-006`, open a saved role's Manage Members pane, switch to Channels, then return to Roles & permissions. The role catalog should reopen with the editor closed and without an invalid-role request. If the role has unsaved edits, canceling the discard prompt should keep the editor open.
