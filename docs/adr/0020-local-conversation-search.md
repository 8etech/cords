# ADR 0020. Search the unlocked local conversation cache

Accepted for the v0.6 implementation. Extends ADRs 0018 and 0019. Applies
to active public and MLS channels. Retained offline archives and DMs
remain separate under ADR 0007.

Search is a local operation. There is no protocol request, server index,
search analytics, query log, persistent search history or plaintext
SQLite index. Search only accepted posts already present on this device.
No automatic fetch, re-enrollment, attachment decoding or URL lookup
follows from matching text. Results can be incomplete even after a scan.

Rust owns the query, route set, scan cursor and results. Walk bounded
keyset batches, newest first within each route, yielding between batches
to prioritize lock, transfers, live events and navigation. Bound the page
and excerpt sizes. Authenticate each cache entry in its original context,
apply current edits, and exclude action rows and deleted posts. Match
text case-insensitively and filter authors by account ID. Pin and attachment filters use the
same visibility and projection checks. No global order is inferred from
independent channel sequence numbers.

Scope one request to the originating unlocked account, selected server
and foreground channel. Only currently verified, readable routes with
the required device membership are eligible. On scope loss, invalid
storage, access loss or a change to the append-only action projection,
discard affected search sessions and their presentation data. A later
post can be found by refreshing. Revalidate a result before jumping to
its authenticated history window. Navigation never acknowledges activity.
The UI must clear former fields, pending requests and results on lock
or scope change. These checks rely on last verified local policy while
offline and cannot predict revocations not yet delivered.
