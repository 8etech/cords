# ADR 0023. Encrypted activity review and local audio output

Decision for this milestone under AGENTS sections 11, 12, 17 and 18,
KEY-SYSTEM and ADRs 0007, 0011, 0021 and 0022. No new wire feature.

## Keep encrypted typing unavailable

Cords currently sends durable MLS applications through
`Client::stage_application` and receives them through
`ConversationCrypto::process` and the ordered history path. OpenMLS
application messages advance a sender ratchet. See
[RFC 9420 sections 9 and 15](https://www.rfc-editor.org/rfc/rfc9420.html#section-9).
Discarding messages on a parallel socket would create potentially unbounded
gaps for offline devices. Persisting and replaying all typing to fill those
gaps violates the no-history contract. Cloning a live group to avoid
persisting its updates is unsafe. An MLS exporter alone also does not
authenticate one individual sender among recipients with the same secret.
No custom cipher, signing protocol or alternate plaintext path.

Candidate for review only. Use a separate short-lived OpenMLS group
per active channel epoch, with independent fresh KeyPackages, group ID,
Welcome and ratchets. Use ordinary MLS private application messages.
Require authenticated binding to the parent pinned server, channel ID,
group ID, epoch and authorized device roster. Each participant verifies
that binding and all leaves against current parent membership and device
credentials. Restrict participation to explicitly enabled current devices.
A missing binding, conflicting view or pending commit disables the feature.
The relay cannot establish trusted membership by itself.

- Negotiate separately on authenticated WSS. Legacy clients participate
  in ordinary chat without receiving signals or advancing either ratchet.
  Relay checks read, send, active membership and epoch before accepting
  and again before delivering. Clients check sender leaf and current
  authorization. Never infer account identity from an outer envelope.
- Carry only a start or stop, per-leaf sequence, parent context and a
  short-lived freshness binding inside MLS. Reject duplicates, old
  epochs and out-of-order starts after stops. A receipt-relative timer
  alone cannot detect malicious delay. Require independently verifiable
  freshness, e.g. recipient challenges with local monotonic deadlines,
  before enabling any design. Maximum age six seconds including queues.
- Tear down on lock, disconnect, permission or roster change, epoch
  transition and opt-out. Discard on reconnect and require fresh
  membership and input. No application retry, history or signal logging.
  Aggregate authorized leaves by account and expire each independently.
- Bound participants, setup work, active groups, frames and skipped-key
  windows. Refresh at most once per three seconds per device. Drop an
  overloaded context without touching chat. Do not publish participation
  rosters as presence. Relay still observes routes, participants and timing.

This candidate entails additional roster disclosure, churn and authenticated
bootstrap work. Group binding, freshness, KeyPackage replenishment, hard
budgets and loss/rejoin behavior need a reviewed protocol, test vectors
and independent approval before implementation. No capability advertised.

## Audio dependency order

AGENTS section 18 requires MLS DM signaling before one-to-one calls.
The channel-only relay lacks the two-account device roster, consent,
blocking and courier continuity in ADR 0007. Do not substitute server
channels, persistent public offers or a separate signaling service.
Native WebRTC integration and scoped TURN remain future work. No group
media or SFU trust claim.

Use the existing Qt Multimedia output path for local speaker selection
and volume first. Hold device identifiers only in the unlocked controller.
Never put them in account sync, logs or QML. On disconnect of a selected
output, mute before the user chooses another. Media always starts muted.
Do not access the microphone, change OS volume or initiate network calls.
This is local playback groundwork only.
