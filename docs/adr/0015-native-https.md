# 0015. Native HTTPS and TLS identity continuity

Status: Accepted

## Decision

Every network-facing Cords application listener requires TLS 1.3 or later. API,
readiness, and realtime traffic use HTTPS and WSS, including on loopback,
container networks, and terminating proxy upstreams. A proxy may instead pass
TLS through. The requirement applies to Docker and native installations.

This supersedes the TLS 1.2 allowance in AGENTS.md section 15.1 and extends the
client trust model in section 8.3. Public trust and configured local CAs use
certificate validation. A client may also explicitly trust a self-signed
endpoint under a binding scoped to its origin. A request cannot bypass
certificate validation globally. Private LAN deployments may use IP SANs or
internal DNS without a public certificate.

Provision a persistent self-signed TLS identity unless the operator supplies a
certificate and key. Keep the TLS key separate from the persistent Cords signing
key. A terminating proxy presents its own TLS identity and verifies the backend
TLS identity. TLS evidence for either hop applies only to that hop.

Renewal with the same TLS public key requires no Cords rotation record when
certificate validation still succeeds. For a changed self-signed TLS key,
accept rotation authorized by the pinned Cords signing key. Bind the persistent
server identity, previous and new TLS public key fingerprints, validity window,
and increasing rotation sequence. Retain verifiable rotation history for
offline clients and persist accepted sequence state on the client. An
unauthorized replacement requires explicit verification. A TLS rotation cannot
authorize a Cords signing key change or replace a separate proxy identity.

The first-connection dialog distinguishes certificate and fingerprint
verification from names, descriptions, and ownership claims authenticated by
the pinned Cords identity. For GUI deployment, verify fingerprints obtained over
SSH after SSH host verification. Evaluate proxy and backend certificate trust
separately when TLS terminates at the proxy.
