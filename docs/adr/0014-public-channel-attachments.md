# ADR 0014: Public channel attachment confidentiality

- Status: Implemented for transfer acceptance
- Date: 2026-12-11

## Context

ADR 0006 allows a server to read a signed public-channel application event.
AGENTS.md §14 and KEY-SYSTEM.md define the confidentiality of encrypted
attachments. Public-channel transfers need an explicit descriptor policy.

## Decision

Both channel modes use the same bounded ciphertext chunk format, immutable
store, and route-scoped authorization. The uploader binds every chunk to
the pinned server identity, channel UUID and server-generated object UUID.
The relay associates the opaque object UUID with an accepted event in the
same transaction that writes the event and its idempotency receipt.

On MLS channels the descriptor, including the key, goes inside the MLS
application message. It does not appear in the relay manifest. On public
channels the descriptor appears in the device-signed public application
message. Public attachment content and metadata are consequently readable
by the server. This expressly extends ADR 0006's public confidentiality
exception only to attachments associated with a public-channel event.

## Consequences

Public transfer authorization still requires current channel permissions.
Neither confidentiality mode permits known object IDs to bypass authorization.
Removal prevents subsequent unauthorized server-mediated retrieval. A copy
or key obtained during authorization stays with its recipient.

Peer compatibility negotiation and packaged native acceptance remain release
gates. The server-side acceptance procedure exercises the new message format
with clients from one fixed revision.
