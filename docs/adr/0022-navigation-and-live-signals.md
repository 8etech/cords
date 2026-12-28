# ADR 0022. Shared navigation and bounded live signals

Extends ADRs 0019–0021 and AGENTS §§15 and 17. Add two independent,
optional signed discovery features. An older client retains its flat
channel listing and existing notification stream. A newer client leaves
unsupported operations disabled. No new history event kinds.

## channel-layout-v1

GET and POST /api/v1/layout use JSON over authenticated HTTPS. Apply
individual operations against the exact server layout revision under a
PostgreSQL row lock. Require current ManageServer authority and active
read access for each explicitly moved channel and placement reference.
Only return ordered readable IDs. A manager sees empty groups to edit
them. Other readers see only groups containing visible channels. Never
return hidden positions, channel counts or activity. A revision conflict
requires a fresh view and explicit retry. Notify using the existing
opaque access invalidation after commit.

These display categories have no permission inheritance. The existing
RBAC category, channel overrides, identity, history and roster are
independent. Removing a display category returns its channels to the
ungrouped list in order. Favorites and collapsed category IDs are private
to the account vault and pinned server. Only aggregate visible rows.

The server must apply migration 202612280001 before advertising the
feature. The layout contains a revision, a caller-specific manage flag,
ordered groups with IDs, names and routes, and loose routes. POST carries
the revision and a tagged create, rename, remove, order or move operation.
A null placement appends. Null group means ungrouped. Limit layouts to
100 groups and 1,000 active channels. Beyond that channel limit decline
edits and use flat navigation. The shared revision reveals that layout
changes happened, even when some of the layout is hidden.

## public-activity-v1

Use a separate authenticated WSS connection on /api/v1/events with
the cords.activity.v1.cbor subprotocol and bounded CBOR frames.
The ordinary history notification socket and its cursor remain unchanged.
Availability and public typing are separate, off by default and scoped to
the foreground server and conversation respectively. A missing signal
means unknown. Never infer offline status from silence. No last seen.
No encrypted typing until a reviewed loss-tolerant MLS transport exists.
Do not send encrypted-channel IDs or substitute public typing for MLS.

Require enforced roles and an authenticated active session. The native
client opens this connection only with an applicable grant. It displays
peer activity for the enabled scope. The server can see participation,
account, route of a public typing signal and timing. Eligible readers
can see those signals even if their client chooses to hide them.
Never send composer text, file details, navigation or search data.

Client frames are CBOR arrays [serial, available, route, remaining_ms]
of at most 256 bytes. Start at serial 1 and increment once per exchange.
Empty route stops typing. Zero with a route cannot extend a deadline.
Replies are [serial, entries] with entries either null (retain previous
deadlines) or a replacement array of [account, online_ms, route, typing_ms].
Bound replies to 32 KiB and 64 rows. Merge live sessions by account and
route. Never return individual device identities. Compare unexpired,
authorized deadlines for this reader before emitting a replacement.
A restricted typing change alone must produce the same null reply as
idle polling. This does not provide network timing resistance.

Use monotonic deadlines. Charge relay transit against the previous
exchange and count received lifetimes from the local request start.
Typing requires new edits, at most one refresh per three seconds with
a six second lifetime. Availability lasts up to 60 seconds and renews
when at most 30 seconds remain. Close on an access invalidation, missing
heartbeat, unexpected serial or protocol failure. Do not replay input.
Check current membership and policy on delivery, including public mode,
read access for both parties and send access for the publisher.

Development limits are eight live sockets per account and 64 per service.
Poll a second after each response. Require 500 ms between requests,
allow four seconds for input and two for exchange. Revalidate idle
connections at least every 15 seconds of polling. Keep all signals in
process memory. Multiple server processes do not share leases.
