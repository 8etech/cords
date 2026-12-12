# Linux native attachment remediation

## Baseline save investigation

Run `cords-e2e-20261212-171100-b1d867` used the original
`c5637d53cdde0cc6dc7ffc49f51141c4e3db7c01` packages. The native client archive
SHA-256 was `4c601acf34ae624c980b1c0e9af3b10f48d430caa4ddc66c736f02c1ce5d4381`.
Three independent synthetic accounts were admitted in the packaged GUI.
The owner sent a public attachment and a second vault opened the fallback
Save dialog. These checks preceded changes to the application's save path.

| Input | Expected | Observed |
|---|---|---|
| Browse into `/home/testuser/Cordstest` and enter `baseline-save.txt` | Publish exactly at that path | Qt and the Rust worker both accessed the requested absolute path. The worker opened an anonymous staging file, copied verified bytes to a 0600 file and used `renameat2(RENAME_NOREPLACE)` successfully. The selected file existed and its 630,000 bytes matched the source SHA-256 `dbafbd4a9180caaccfdae3f761df991999d41a0d6707e89d4a62b25846d3361b`. |
| Enter `/home/testuser/Cordstest/baseline-absolute.txt` in Filename while browsing Cordstest | Use that absolute path or reject it without publishing | The Qt fallback prefixed its current folder to the typed absolute string. The worker received the same combined path. The request failed without publication at the requested destination. |

The fallback path concatenation explains the reproduced filesystem error.
The earlier success notice had no verified dialog result or syscall trace,
so its actual destination cannot be reconstructed. A successful notification
with a missing file at a verified destination did not reproduce. The native
procedure now verifies the folder and basename before acceptance, tracks the
expected absolute destination, and checks both file size and SHA-256.
Typed absolute paths in the fallback Filename field remain unsupported.

The original failures and the traced continuation are preserved under
`/opt/agent/artifacts/cords/cords-e2e-20261212-171100-b1d867/`.
The trace includes synthetic paths only. It records the filesystem
boundary shared by Qt and Rust without adding persistent application logs.

## Remediation

- Upload and download network work now uses a bounded background task with
  an originating account and server scope. The serial account lane still
  owns the durable outbox and MLS state. Upload handoff gets its own composer
  receipt, so an unrelated text send cannot clear the attachment draft.
- The download task verifies every chunk and the full object, and prepares
  the private publication file. The account lane checks account state and
  cancellation before the no-clobber rename. A lock or account close aborts
  and drains the task before releasing the vault.
- Definitive rejection and stage deletion share one SQLite transaction.
  Staging ownership is checked against the sealed descriptor and original
  route. An older vault reclaims known rejected stages when reopened.
  Pending and uncertain stages remain owned by their existing outgoing
  record. The failed transcript remains visible.
- The native harness adds isolated input and output directories, file-size
  receipts, exact-path checks, and synthetic syscall tracing. It uses the
  private display and existing process and focus checks for credential input.

The [attachment milestone](../plans/attachment-milestone.md#local-draft-ownership)
describes cancellation, retry, rejection, and abandonment.
