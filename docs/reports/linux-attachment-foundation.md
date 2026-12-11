# Linux attachment foundation verification

Wire metadata and local blob storage are in revision
`1b7ff1505452df9df166421b7ae64415f836ebaf`. PostgreSQL reservation and
association constraints were tested at
`d0dd3e4561b0e7050070a0b24b5b2e2c90f94819`.

| Scope | Status | Evidence |
|---|---|---|
| Linux channel authorization regression | PASS | Ten existing PostgreSQL/TLS procedures passed at `1b7ff15`, including current policy, live filtering and MLS roster transitions. |
| Linux outgoing lifecycle regression | PASS for wire coverage | The staged-send and definitive rejection checks in CORDS-FUNC-WIRE-006 passed at `1b7ff15`. The current native outgoing regression is NOT TESTED. |
| Attachment protocol and cryptographic correctness | PASS for foundation procedures | The descriptor and chunk tests passed. Coverage includes impossible lengths, wrong route and object, filename validation, the libsodium vector, and complete ciphertext verification. |
| Attachment server infrastructure | PASS for storage and schema procedures | Linux blob tests passed for restart, truncated chunks and conflicting concurrent writes. PostgreSQL 17 applied all migrations and rejected invalid, unsealed, and cross-route associations. Authenticated transfers remain NOT TESTED. |
| Packaged Linux attachment acceptance | NOT TESTED | Upload and retrieval handlers, transactional association, quotas and cleanup, and native workflows remain open. |
| Overall production readiness | BLOCKED | Attachment acceptance and native Windows and macOS gates remain open. |

The accepted Linux channel authorization and outgoing workflow revisions remain
recorded in their component reports. The new work adds protocol types, a file
store, and schema constraints. It does not alter the outgoing composer or
enable an attachment route in the running server.

The exact source archive checksum and sanitized regression results are under
`/opt/agent/artifacts/cords/cords-attachment-foundation-1b7ff1505452df9df166421b7ae64415f836ebaf/`.
Schema results and checksum are under
`/opt/agent/artifacts/cords/cords-attachment-schema-d0dd3e4561b0e7050070a0b24b5b2e2c90f94819/`.
The isolated PostgreSQL containers were removed. No release packages were
built for this foundation verification.
