# Linux outgoing lifecycle acceptance

## WSS-enabled candidate follow-up

On packaged Linux revision `9c07d5746fa3578fc9e09f2849a4ec6de15dddaa`, the
recipient entered an ordinary direct-HTTPS message while download retry
progress showed 18%. The message subsequently appeared once with server
acceptance and the composer was clear. A terminating Nginx procedure also
displayed an incoming MLS message during a different active download. The
package evidence and boundaries are recorded in the
[attachment report](linux-native-attachment-acceptance.md).

The current checks did not repeat the pending, failed, uncertain and
process-loss suite. The revision-specific acceptance and evidence below
retain their original scope.

The same source revision passed all 35 client-core library tests on the
disposable Linux guest with `cargo test -p cords-client-core --lib --locked`,
including durable local state rollback and attachment cleanup after reopening.
The guest receipt is `attachment-direct-core-regressions.log`.

A timed follow-up on the same package showed an ordinary public message
from the uploading account with server acceptance while a separate MLS
attachment upload still showed 13% progress. See the timestamped
[attachment report](linux-native-attachment-acceptance.md).

In a later transport-phase process-loss check, reopening the packaged
sender restored its sealed attachment draft. The independent recipient
observed one accepted message and one association after explicit retry.
The earlier accepted durable handoff and relay-response boundary cases
retain their original scope.

Candidate `0bfb50b644767ab7659c5ddd432f88dbf99128eb`. The native procedure ran
with harness `739b57767d56faef4b632bd375e368f8c1582143` in a disposable Ubuntu
guest on the dedicated test host. The procedures retested
`CORDS-DEF-OUTGOING-001` on fresh client and server archives.

**Component accepted.** The packaged Linux outgoing lifecycle is formally
accepted at this revision. The [Linux channel authorization component](linux-channel-authorization-acceptance.md)
retains its independent acceptance at `896f62ba4eaf20ac0354dab4044d630751057a7f`.

**CORDS-DEF-OUTGOING-001 closed.** The [durable submission handoff](../../crates/cords-client-core/src/client.rs)
publishes a receipt to the [native composer](../../bins/cords-client/qt/qml/Shell.qml).
The [Qt regressions](../../bins/cords-client/qt/tests/tst_composer_drafts.qml)
and CORDS-FUNC-WIRE-006 cover the handoff and definitive rejection. Packaged
native evidence is identified below.

| Scope | Verdict | Evidence |
|---|---|---|
| Linux channel authorization regression | PASS | Ten PostgreSQL and TLS procedures passed, including scoped policy, live filtering and MLS roster transitions. The exhaustive packaged workflow retains its separate [component acceptance](linux-channel-authorization-acceptance.md). |
| Packaged Linux outgoing message lifecycle | PASS | The composer released submitted text at the durable outbox handoff. HTTP 403 left a failed row through permission restoration, unlock and process restart. Controlled loss of the request and loss of a successful relay response each reconciled to one message. Newly typed text survived a pending transmission. |
| Linux automated coverage | PASS | All four Qt test groups and 89 applicable Rust library and binary tests passed. The Qt regressions exercised draft scoping and failure before durable recording. SQLite rollback, migration and authenticated restart regressions passed. |
| Process-loss and restart regressions | PASS | Three independent clients converged to exactly one copy after process loss at each of the durable outbox and relay response boundaries. The same run passed the network impairment and durable server restart checks. |
| CORDS-DEF-LAUNCHER-001 | BLOCKED | The original launcher exit 1 in `cords-e2e-20261210-180720-6207c0` remains unexplained. The [launcher](../../tests/e2e/isolated-desktop.sh) now identifies which child exited and its status. Both packaged clients survived the current fault run and the launcher exited zero. |
| Overall production readiness | BLOCKED | Encrypted attachments and the Windows and macOS native platform gates remain open. |

The packaged client keeps channel navigation disabled during the in-flight
command. Returning to a channel after reconnection preserved its independent
draft. Server acceptance appears as `Accepted by server`. Recipient history
was independently observed in a second native client.

The build and regression receipts are under
`/opt/agent/artifacts/cords/cords-composer-0bfb50b644767ab7659c5ddd432f88dbf99128eb/`.
The packaged native report and reviewed screenshots are under
`/opt/agent/artifacts/cords/cords-e2e-20261210-212306-11b4a0/`. The launcher
removed the guest, containers and volumes after evidence collection.
The independent process-loss results are under
`/opt/agent/artifacts/cords/cords-e2e-20261210-213520-cac3eb/`.

| Linux archive | SHA-256 |
|---|---|
| `cords-client-linux-x86_64-0.1.0.tar.gz` | `ef9d0268efb8c60eedc24026ce963d946d8a3905b19e3df22e6f3f1593ac422f` |
| `cords-server-linux-x86_64-0.1.0.tar.gz` | `f747060ab41f9e4d4442882f3fa73b3a203c11d739caa519566267f2eba6fcd9` |
