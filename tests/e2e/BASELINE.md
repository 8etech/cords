# Production acceptance baseline

Use `AGENTS.md` §3.1 as the release gate, including its conditions. Apply accepted ADR supersessions. Use §§31 and 34–36 for test obligations and delivery gates, `KEY-SYSTEM.md` for key invariants, `CHECKPOINT.md` for ordered maturity, `ROADMAP.md` for milestone gates, and `UI-DESIGN.md` §10 for native desktop acceptance. Follow the published operator procedures for deployment. Historical reports can point to procedures and gaps.

## Starter traceability matrix

A procedure verifies only the assertions it runs. Items in the remaining evidence column need their own procedures or current evidence before the corresponding requirement can pass.

| Requirement source | Existing procedure | Expected evidence | Remaining evidence |
|---|---|---|---|
| AGENTS §§7–10, KEY-SYSTEM §§ Account root, Device identity, Recovery | `CORDS-IDENTITY-001` | Independent identities enroll and a pending request grants no access | Device authorization, revocation, rollback, recovery, complete admission policy matrix |
| AGENTS §8, KEY-SYSTEM § Server signing identity | `CORDS-SECURITY-001` | TLS and signing pin failures deny connection | Rotation, trusted invite pin, explicit trust reset |
| AGENTS §10 and accepted RBAC ADRs | `CORDS-POLICY-001` | Owner-only channel creation and role catalog operations follow policy | Current active policy enforcement and moderation across channel/account/device boundaries |
| AGENTS §§11, 13 and accepted public-channel ADR | `CORDS-MESSAGE-001`, `CORDS-PUBLIC-001`, `CORDS-SECURITY-001` | Independent recipients see ordered messages, retry and offline sync behave correctly, and exclusion is enforced | Complete lifecycle events, search, device-level epoch and history boundaries, confidentiality transitions |
| AGENTS §§3.1, 12 | No mapped procedure | Two-account MLS relay and device roster behave as specified | DM lifecycle, independent devices, blocking, and applicable relationship flows |
| AGENTS §3.1 and KEY-SYSTEM § Attachment encryption | `CORDS-PROFILE-001` for signed avatars | Independent clients agree on authorized avatar bytes | Encrypted file attachments, supported profiles and avatar scenarios |
| AGENTS §§3.1, 25, 27, 31 and operator guide | `CORDS-INFRA-001`, `CORDS-RECOVERY-001` | Disposable framework boot and extraction work; restart preserves tested state | Published deployment and setup, upgrade, backup/restore, protocol compatibility and existing workspace test execution |
| AGENTS §3.1, UI-DESIGN §10, native desktop ADR | Existing Qt fixture and GUI runners | Record each native OS and separate fixture interaction, packaged startup and live product workflows | Mandatory Windows, macOS and Linux evidence and remaining subjective evaluation |
| AGENTS §§3.1, 34 and ROADMAP voice milestone | No mapped procedure | One-to-one audio gate as scoped by the normative release requirements | Document applicability and verify supported media and relay behavior |

## Run record

For each procedure, record its stable ID, source requirement and applicability, expected result, observed result, status, source and suite identity, artifact and environment identity, and reviewed evidence path. Assign a separate stable defect ID for each distinct verified product defect and link its failing procedure. Preserve the failing assertion and keep product remediation separate.

Publish checkpoint, milestone, and overall release verdicts independently. Report implementation completeness, mapped acceptance procedures, procedures executed, and requirements verified as separate views of the matrix. Missing procedure coverage, unavailable execution, and failing product behavior are distinct outcomes. A mandatory requirement without verified evidence prevents acceptance.
