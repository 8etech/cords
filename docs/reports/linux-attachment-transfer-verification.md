# Linux attachment transfer verification

The authenticated transfer pipeline has provisional component acceptance for
the original HTTPS, cryptographic, authorization, persistence and
process-loss cases recorded below. Full attachment acceptance and production
acceptance remain open. The Linux channel authorization and outgoing lifecycle
component acceptances retain their documented scopes.

The authenticated transfer candidate is
`aa6ab5b04f98ff44ff997e867a3f12037d552cd2`. The same product code is used in
the independent process-loss procedure at
`5e4cfc044f4e985adc90318d20b8d36a41c5f6a5` and the extended TLS fixture
at `d3441b447ccc5626539ca2b7d6851f5485870444`.

| Scope | Status | Evidence |
|---|---|---|
| Protocol and cryptographic foundation | PASS | Existing descriptor and chunk verification passed. Relay storage held ciphertext for both channel modes. |
| Authenticated server transfer | PASS for exercised HTTPS procedures | Independent clients reserved uploads, submitted chunks, sealed, associated, retrieved and verified exact bytes in public and MLS routes. An incomplete upload could not be sealed. A withheld chunk acknowledgement caused a timeout after the relay stored the bytes. The next attempt replayed the same ciphertext and completed. |
| Attachment authorization | PASS for exercised HTTPS cases | An independent member could not continue another device's upload, retrieve before association, or retrieve by known ID after Read revocation. Send revocation denied continuation, finalization and reservation replay under the existing session. Unsealed and cross-route references rolled back the event; the recipient saw neither rejected message. |
| Storage lifecycle and resource enforcement | PASS for tested limits | Identical reservation retries returned the same object. Nine concurrent reservations produced eight successes and one refusal. The 1 GiB account byte limit rejected a reservation until cancelled reservations were reclaimed. Cleanup retained associated files. |
| Encrypted attachment integration | PASS for exercised MLS round trip | A second device obtained the descriptor through MLS, used the authenticated relay to retrieve ciphertext, and recovered the exact synthetic file. Corruption failed verification. |
| Native attachment workflows | NOT TESTED | Qt integration follows complete server-side transfer acceptance. No release packages were built. |
| Linux channel authorization regression | PASS | All ten PostgreSQL/TLS wire procedures passed on the candidate. |
| Linux outgoing lifecycle regression | PASS for wire coverage | CORDS-FUNC-WIRE-006 passed. The packaged outgoing regression on this candidate remains NOT TESTED. |
| Production readiness | BLOCKED | Full attachment acceptance and the independent native platform gates remain open. |

An independent vault reopening recovered its sealed attachment stage.
The repeat used identical ciphertext. Message acceptance removed that stage
from the vault. The acceptance driver redacts attachment keys from reply,
history and notification output.

Three cloud-init guests exercised the real server binary with
`CORDS-FUNC-ATTACHMENT-007`. In each channel mode, the sender process
terminated once before relay submission and once after receiving the relay
response. Each case converged on one message and one attachment association
in all three clients, with complete content verification. The four
attachments remained available after a server restart.

The independent driver evidence is under
`/opt/agent/artifacts/cords/cords-attachment-resilience-5e4cfc044f4e985adc90318d20b8d36a41c5f6a5/`.
The build receipt contains both executable hashes. Guest and framework
identities and infrastructure cleanup are recorded alongside it.

The workstation ran 72 Rust library, driver and Qt bridge tests at
`9c978bd639183da5288e029ec663fc74e18e8db3`. The chunk verifier rejected
substituted server and route bindings. This execution exercised the Rust
bridge without a packaged Qt client.

Full transfer acceptance remains open. Mixed-version capability negotiation,
independent cross-server HTTP association, and the server-wide byte ceiling
need release verification. The native attachment and packaged outgoing
regressions remain separate procedures.

The TLS evidence and source checksum are under
`/opt/agent/artifacts/cords/cords-transfer-d3441b447ccc5626539ca2b7d6851f5485870444/`.
The extended run passed all twelve procedures. The earlier candidate receipts
are under
`/opt/agent/artifacts/cords/cords-transfer-aa6ab5b04f98ff44ff997e867a3f12037d552cd2/`.
The dedicated host used Rust 1.97.1 and a disposable PostgreSQL 17 container.
See [the procedures](../../tests/e2e/FUNCTIONAL.md#attachment-format-and-blob-storage)
for reproduction. The earlier Linux component acceptances and unresolved
launcher issue remain recorded in their respective reports.
