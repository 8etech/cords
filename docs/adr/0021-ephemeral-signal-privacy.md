# ADR 0021. Privacy and expiry of optional activity signals

Design constraints for the v0.6 roadmap, AGENTS §17 and CHECKPOINT §14.
No wire capability is enabled by this decision. ADR 0019 continues to
govern read state. ADR 0020 governs searches.

| Information | Classification and audience | Default and maximum lifetime |
| --- | --- | --- |
| Reading position, acknowledgements, favorites | Private device metadata in the account vault | Local only, retained under ADR 0019 |
| Search query and matches | Private, unlocked conversation context | Volatile, discard on dismissal or invalidation |
| Availability | Sensitive membership metadata visible to the chosen server and its authorized active members | Off per server, 60 seconds per lease |
| Typing in public channels | Sensitive activity metadata visible to the server and current readers | Off per channel, 6 seconds per signal |
| Typing in MLS channels | Sensitive activity for current authorized MLS devices. The relay still observes sender, timing, route and traffic size | Off per channel, 6 seconds per signal |
| Last seen | Sensitive behavioral history | No collection or transmission |

Only an explicit choice in the unlocked vault may enable transmission.
Explain the audience and timing exposure at the control. Scope grants to
the pinned server identity and immutable channel ID. A replacement channel
starts disabled. Never infer consent from notification settings, joining,
opening history, moving focus or reading a message. No draft content,
length, cursor, file details, channel name or device activity in a signal.

Require a negotiated, authenticated live connection. Recheck sender and
recipient eligibility on each delivery. Typing additionally requires send
authority at source and read authority at destination. Require an approved
MLS-protected ephemeral transport for encrypted conversations. Leave the
feature unavailable if that transport cannot safely handle loss, replay or
reordering without affecting durable MLS state.

Use bounded volatile state and monotonic timers. Only fresh local input
may refresh typing, at most once per three seconds. Availability may renew
every 30 seconds while opted in and unlocked. Never extend a deadline on
duplicates. Enforce the maximum age across relay and client queues. Drop
late signals and signals from superseded connections, grants and epochs.
Clear immediately on known loss of access, opt-out, lock, disconnect or
account change. Stop typing on send, clearing the composer or leaving the
conversation. A lost stop must expire without a reconnect. Treat absence
as unknown. Do not infer a last-seen time.

No database rows, history events, delivery cursors, offline queues, push
alerts, logs or analytics for these signals. Before enablement, test
default silence, expiry with a simulated clock, duplicate and delayed
delivery, lost stops, reconnect, permission loss, MLS exclusion, vault
switching and independence from durable message delivery. The transport,
preference UI and functional acceptance remain open.
