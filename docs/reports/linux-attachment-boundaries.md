# Linux attachment boundary verification

Candidate `98b9d3254be438eee4c6b70a7bea944079114438`.
The authenticated TLS run `cords-e2e-20261211-174507-7d18e4` passed all
15 procedures on the dedicated Linux host. The TLS fixture used PostgreSQL
17, separate databases for the cross-server test, and ephemeral trust roots.
It was removed after the run.

| Scope | Verdict | Observed result |
|---|---|---|
| Attachment protocol and cryptography | PASS for exercised cases | Pinned server identity binds reservations, descriptors and references. The original chunk format authenticated ciphertext and rejected substitutions. |
| Authenticated server-side transfer pipeline | PASS for exercised TLS and deployment cases | Public and MLS transfers, durable vault staging, identical chunk replay, message association, and lost chunk acknowledgement recovery passed. Three independent clients retained one message and one object per forced exit boundary and verified the bytes after the server restarted. The same runtime passed the extended cleanup and service replacement procedures below. |
| Mixed-version negotiation | PASS for exercised protocol and executable pairs | A current client sent text through the older server before and after an explicit attachment refusal. On the current server an older client sent text in a mixed channel before its first attachment, received an upgrade error at that boundary, and still sent text in a separate control channel. |
| Cross-server isolation | PASS | Two actual HTTPS servers used distinct identities, PostgreSQL databases, blob directories and trust roots. A replayed foreign reservation and known-ID reads were denied. An attachment with a valid local object UUID but foreign server binding produced no event. Substituted ciphertext yielded no staged plaintext. |
| Attachment authorization | PASS for exercised TLS cases | Current read and send policies continued to control known-ID retrieval, reservation replay, continuation and finalization. Unsealed and cross-channel associations rolled back. |
| Storage lifecycle and global resource enforcement | PASS for tested accounting | Concurrent public and MLS reservations from separate accounts competed for the remaining real 20 GiB logical allowance. One succeeded and one was refused. Idempotent replay left the charge stable. Cancellation and expiration freed allowance after reclamation. The fixture seeded reserved capacity and avoided writing 20 GiB of files. |
| Native Qt attachment workflows | NOT TESTED in this run | Native integration began after this transfer gate passed. |
| Packaged Linux attachment acceptance | NOT TESTED | No attachment-enabled release package was exercised. |
| Linux outgoing lifecycle regression | PASS for wire coverage | CORDS-FUNC-WIRE-006 passed. The packaged candidate regression remains NOT TESTED. |
| Linux channel authorization regression | PASS | All ten existing PostgreSQL/TLS procedures passed. Earlier scoped Linux acceptance remains recorded. |
| Overall production readiness | BLOCKED | Native attachment and outgoing acceptance, and the independent Windows and macOS gates, remain open. The historical launcher issue is tracked separately. |

The source checksum, structured verdicts and test receipts are under
`/opt/agent/artifacts/cords/cords-attachment-boundaries-98b9d3254be438eee4c6b70a7bea944079114438/`.
Reproduction commands are in [the functional procedures](../../tests/e2e/FUNCTIONAL.md#attachment-format-and-blob-storage).
See [the protocol documentation](../protocol/attachment-chunks.md#authenticated-transfers)
for the older-reader boundary and the difference between logical quota and
physical storage.

The executable compatibility runs used the pre-attachment revision
`0bfb50b644767ab7659c5ddd432f88dbf99128eb` and the current candidate.
`cords-e2e-20261211-175717-40830c` exercised the older server artifact.
`cords-e2e-20261211-175813-330c37` exercised a rebuilt older client.
The current executable hashes were verified against the candidate build
receipt. Both disposable deployments were removed.

An initial three-client execution stopped before provisioning when the shared
host fell below its memory safeguard. The retry
`cords-e2e-20261211-185132-8f0cfc` reused the two verified executables once
the host had sufficient memory. It completed all four public and MLS
process-loss cases and the deployed server restart check. Its artifact
directory contains the initial safeguard result, verified executable
hashes, framework and guest image identities, and cleanup receipt.

The follow-up run `cords-e2e-20261211-185348-79f402` passed all 15 HTTPS
procedures at test revision `a42f13884dd0fc6bfc9fcbdd87f687302e1efcd2`.
Production source files were unchanged from `98b9d32`. The expanded cases
ran cleanup concurrently with chunk replay, finalization and association.
They also started a replacement HTTPS service with the same identity,
database and storage, and observed that the quota remained saturated.
The evidence and teardown receipt are under
`/opt/agent/artifacts/cords/cords-attachment-races-a42f13884dd0fc6bfc9fcbdd87f687302e1efcd2/`.
