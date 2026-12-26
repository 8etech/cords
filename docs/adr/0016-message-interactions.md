# ADR 0016. Authenticated message interactions and local previews

Status — scoped implementation decision for v0.5, December 22, 2026.

## Message semantics

Use the existing v1 application envelope, authenticated sender, event ID,
cache, outbox, channel authorization and route sequence. Keep ordinary
message.create unchanged. A signed discovery feature, message-actions-v1,
enables sending message.action.v1. Its body is one strictly typed JSON value.
A literal JSON string in an ordinary message never executes an action.
No action changes the attachment manifest. Public messages bind the entire
value in the device signature. For MLS even the action kind stays inside
the group. All participating clients must understand the new inner kind
before enabling it on a mixed-version server. A v1-only reader can reject
unfamiliar events. The server omits the capability by default. Set
`message_actions = true` under `[server]` after all readers are upgraded
and refresh signed discovery on clients. Disabling the advertisement later
cannot undo history or force an old client to read it. This capability is
a compatibility signal, never an authorization boundary. Do not downgrade an action into an unverified text command.

A reply or direct mention is a new text message. Reference a prior message ID
in this server and channel without quoting its content. A mention refers to
an account ID chosen from the authenticated directory. Names and literal @
text grant no authority. Reactions are set operations on the authenticated
account's own reaction. Pins are shared conversation annotations available
to writers, without moderation powers or access to extra history. Last
accepted route sequence wins per reaction and pin. Only the original
account can request body edits or a terminal tombstone. Never update from
an unaccepted mutation or apply it to another mutation. An absent target
confers no history. Preserve immutable signed or encrypted events and
attachments for verification. This presentation tombstone is a deletion
request under section 13, not server redaction, remote erasure or omission
of MLS operations. ADR 0008's omission and rejoin gate remains closed.

Keep presentation indexes within the existing sealed account state, scoped
by server and route, in the same transaction as each cached receipt. Do not
advance the history cursor on local acceptance. Older receipts must not
reverse newer effects. Notifications must never display serialized actions.

## Link preview policy

No background URL requests, web view, embedded script, image loading,
tracking or previews on receipt. An explicit single-use approval is scoped
to one exact HTTPS URL from one visible message. Explain that the recipient's
network address and requested path become visible to the destination, even
in MLS. Use a separate credential-free client with no cookies, redirects or
ambient proxies. Allow only DNS names on standard HTTPS, verify public
addresses and pin the connection to a checked address. Limit time and
response bytes. Render only inert text metadata, separately labeled and
never authenticated as sender content. Do not persist or retransmit it.
