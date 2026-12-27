# ADR 0018. Retained action history and bounded media

Accepted for the v0.5 maturation work. This extends ADR 0016 discovery
and ADR 0017 playback limits. The inner events and attachment format stay
unchanged. The first applicable incomplete gates are CHECKPOINT sections
13 and 18. The pre-release exception in AGENTS section 36.3 permits a
coordinated reader upgrade. Preserve existing vaults and history.

## Reader compatibility

Default off. Upgrade clients first. At the first explicitly enabled
server startup, permanently require action-aware readers for the whole
server, including devices that were offline. Record this in PostgreSQL
before advertising support. Schema version 22 remains compatible before
activation. Record version 23 with the active requirement to prevent
rollback to an unaware server binary. Never infer activation by inspecting
messages. An existing experimental deployment that has already used
actions must enable this setting on its first upgraded startup.

Every new client identifies its reader capability on every history GET,
including on servers that have never enabled actions. A missing or wrong
declaration gets an upgrade error before any page is returned once the
requirement is active. It is a compatibility declaration, never a proof
or a permission. Preserve authentication, route access and MLS checks.
No additional per-message signal reaches the server. All route history,
public and MLS, uses this endpoint. WSS notifications only prompt sync.
Keep the requirement on subsequent restarts even if the operator stops
advertising new writes. Current readers always decode retained actions.
Reauthentication refreshes signed discovery. Drain pending writes before
changing server policy. The switch cannot recall an accepted message or
safely re-encode pending MLS sends. Unknown mandatory events must stop
sync without moving the cursor past the unreadable event.

## Media

The v1 stream uses sequential authenticated chunks and a complete
ciphertext commitment. Range playback before verification would bypass
the final check. Retain sequential retrieval and verify before handoff.
Allow larger video only on explicit request. Bound resident payloads
across delegates and limit concurrent work. Seek in the verified copy.
No plaintext filesystem staging or persistent decoder cache. Supporting
network seeks needs a separately versioned authenticated random-access
format. Encrypted spooling could cap RAM but would still require complete
retrieval, a local key lifetime policy, seekable re-verification and
crash cleanup. Defer it while bounded memory suffices. Save stays
available independently.
