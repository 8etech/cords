# ADR 0019. Private read positions and activity navigation

Accepted for the v0.6 foundation. CHECKPOINT sections 13, 15 and 18
remain open. This extends 0008 and 0016 without changing the wire format.

Read state is sensitive local behavioral metadata, scoped to the current
installation, account vault, pinned server and channel ID. No read receipt,
network write, presence signal, plaintext index, notification or remote
analytics follows from reading or marking. Synchronizing authorized devices
would require a separate authenticated confidential account sync design.
The roadmap's cross-device gate remains open.

Persist the acknowledged sequence and outstanding incoming post identifiers
and direct-mention flags inside the existing sealed state in the same
transaction as receipt, cursor and action projection. Earlier cached rows
are the upgrade baseline. Newly verified history counts, including offline
delivery and background sync. An own-account post, pending send, commit,
reaction, pin, edit or tombstone cannot introduce activity. An accepted
deletion removes its target. Read actions prune the outstanding index.
The index grows with outstanding posts. Measure it before a storage split.

Opening, fetching, jumping, OS focus and selecting a server do not acknowledge
anything. Mark read consumes through the last incoming post in the displayed
activity snapshot. Later arrivals survive. Ignore duplicate acknowledgements,
reject stale scopes, and suppress summaries whenever the current verified
listing, membership or channel permissions no longer permit reading.
Removing a server discards its read positions. Vault lock clears presentation.
Mute and Do Not Disturb affect alerts independently.

One optional private saved place per channel lets a reader return to a
specific authenticated post, including one already read. Moving this
bookmark does not rewind the acknowledgement, alter counts, generate
an alert or change shared pins. Deleting the target clears it. Jumps
show surrounding posts in a bounded authenticated history window and
preserve an overlap when moving forward.
