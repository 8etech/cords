# ADR 0017. Inline attachment media and optional website titles

Accepted for the December 26 inline media request. This supersedes the
single-use approval and dialog-only presentation in ADR 0016. No change
to message encoding, authority, or the public and MLS confidentiality
boundaries.

An account's sealed Privacy preference explicitly opts into fetching
titles for eligible links in visible messages. Default off, including
existing vaults. Explain IP and URL disclosure before enabling it.
Non-Cords destinations are external even when a link arrived via MLS.
Keep ADR 0016's separate network stack, direct public IPv4 HTTPS only,
no credentials, ambient proxy, redirects, script, images or active
content. Only the first eligible URL in a verified message is processed.
Label the result as unverified. Do not persist or forward it. Disable
future requests and drop visible results on opt-out. A request already
received by a site cannot be recalled.

Cords attachments instead use the authenticated manifest and existing
verified download. Never use an arbitrary URL or filename as a player
source. Render supported images automatically. Embed a player for
supported videos in the conversation without autoplay or sound on
receipt. Accept only bounded, self-contained media. Preserve explicit
save and the safe fallback for unsupported or oversized content.
Keep bytes and pixels in memory only. Limit background work, bind each
result to the current account, server, route, message and object and
clear presentation on scope change, loss of access or vault lock.
