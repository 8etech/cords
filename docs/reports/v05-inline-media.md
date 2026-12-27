# Inline media and website previews

December 26, 2026. [ADR 0017](../adr/0017-inline-media.md) supersedes the
per-request dialog in [the previous interaction record](v05-message-interactions.md).
This is development evidence. Production acceptance remains withheld.

## Signed source

- Base evidence `9cb1fda9a057e7c31afa671b8b9974dd3293819c`.
- Inline display and per-vault opt-in `2de2d30ac323c490cbc3a5dbd8396a54612f79be`.
- Timeline, seeking and combined card regression `688421e2fc631f92411ac2dd5761279882fa4053`.
- Windows method lookup and real button regression `db284c14aa9752e9628d6ab7efd39f24c991d25c`.

Git reported good signatures and both development refs were read back at
the last revision. The earlier packaged acceptances retain their original
revision and scope.

## Behavior and limits

**Implemented.** Supported images render from the first decoded frame.
Non-fragmented MP4-style media with internal track references gets a
player. Playback requires a click and starts muted. Saving is independent
of embedding. Inline attachments use authenticated Cords downloads capped
at 8 MiB per object. Images are limited to 16,777,216 source pixels and
1024 pixels on the longest displayed edge. Larger files and unsupported
containers or codecs need Save. Playback uses a memory buffer. Descriptive
udta and meta boxes and track handler names are removed from that copy.
The decoder can still report technical details such as codec, encoder
and duration. No guarantee of universal codec support.

**External connections.** Settings → Privacy → Show website previews in
chat is off by default. The saved choice applies to the current account.
Opt-in fetches only the first eligible standalone HTTPS address in a
visible message, including in MLS channels. It exposes the IP address
and requested path to the site. The card labels the website title as
unverified. No website thumbnails, script, redirects, user information,
query or fragment. One active preview request. At most 32 distinct
website entries cached per route, including unavailable titles. Clear
on opt-out, route change or lock. Disabling previews cannot recall a
request already received. No external website was contacted for the
synthetic chat link.

## Windows AMD64

**Layered checks passed.** Rust client core 43, protocol 25 and Qt bridge
16 library tests. After the playback-copy changes the bridge passed again,
including the two-vault restart test. Local TLS served a synthetic HTML
title and rejected redirects, non-HTML and excess length. Qt exercised
plain text rendering of markup-like input, missing consent, opt-in and
immediate clearing. Qt offscreen diagnostics included a font directory
warning, CPU frame conversion and an isolated temporary directory cleanup
warning. These tests do not establish public website availability.

**Live controller passed.** December 26, 21:41 EST. A separate member sent
badge.png, text, binary and a six-second H.264 test video via the disposable
TLS server in public Lobby. The production Qt shell loaded exactly two
media surfaces. Verified pixels, no autoplay, muted playback, pause,
seek to 3000 ms within 250 ms and lock cleanup passed. The title test
seeded the memory cache and simulated consent in the presentation only.
The real vault remained opted out. Three surfaces appeared, then two
after opt-out, retaining the image and video. Synthetic MP4 SHA-256
`b16a4d01e12ed0d05bcb5e17926835d12f833c158a66668d7b3e31ecfc5ee271`.

**Exploratory desktop observation.** At 21:37 EST an intermediate local
working-tree package displayed an image and a Play control without any
website card. The synthetic video advanced from frame 13 to frame 75 and
paused at 3.125 seconds. Keyboard focus showed the IP disclosure across
most of the window, prompting a narrower local tooltip. This intermediate
package predates the signed revisions and is excluded from release evidence.
Its ZIP SHA-256 is
`ccdc7e5f839e312d1088f766be4f2b3f85b99c93084fb38bdf529ccb6291f97d`.

**Regression at 688421e.** The public Garden and MLS Sequoia controller
flows passed with owner, administrator and independent member. They
covered reply, edit, pin, jump, reaction add/remove and delete, followed
by reopening the owner vault for another inline pass. Combined runtime
208.837 seconds. Media in this fixture was in public Lobby. This is not
a separate packaged MLS media verdict.

**Rejected Windows build.** The local incremental package-media-4 at
688421e passed four Qt suites, yet clicking Play in the packaged desktop
repeatedly ended the process with 0xc0000005. The trace entered QtCore
from QtQml before media initialization. MSVC generated the handler before
automatic QML type registration. The generated Play call used the old
method index 1 while the new meta-object listed toggle at 3. The tests
had called C++ directly. This package is preserved for diagnosis only.
ZIP SHA-256 `fdb514cc0b1460ca44c65675e5e44ed5ff4d879d1de554319d97650db2f8161e`.
The correction resolves MessagePreview from its bundled source on MSVC
and exercises the actual QML Play and Pause buttons in live tests.

**Corrective test.** On the intermediate Windows rebuild using runtime
lookup, clicking Play rendered the test video. Pause held frame 86
(3.583 s). A backward seek displayed frame 20 (0.833 s) while paused.
The process exited normally. At db284c1 the live controller test used
the actual QML buttons, passed in 16.684 s and again verified opt-out and
vault lock cleanup.

## Linux AMD64 CI

[Run 79](https://pubcode.archuser.org/8etech/cords/actions/runs/79/jobs/0)
failed before checkout because the runner could not resolve code.forgejo.org.
[Run 80](https://pubcode.archuser.org/8etech/cords/actions/runs/80/jobs/0)
succeeded for 688421e. Artifact 739 passed ZIP integrity, revision,
sidecar, ELF architecture, WSL Ubuntu offscreen picker and FFmpeg
plugin dependency checks. Tar SHA-256
`7546bc9ab05aac9b189443816901b5277cd9e1b0298a7e5f2636b237a0ba0ece`.
Executable SHA-256
`59cf4f16fffaba9f43796517d394aecb7d4726406ff36280e81d16d88bfb86e5`.

## Final development packages at db284c1

| Platform and provenance | Package SHA-256 | Executable SHA-256 |
| --- | --- | --- |
| Windows AMD64 local dev package-media-6.zip | `cf7a4795c31e6899d2b09a5fef0d41816cbad437ae761f091fd5f3787f484a8b` | `c4c7a7d574ef5328ac7268ee7829d2ee9436f9f4457330c59aede104e8243264` |
| Linux AMD64 CI 81 artifact 740 inner tar.gz | `9d0ef2b67fbece7c42bd1735cbf2858025aff9fd0bfe6c471d271700ab1b5c61` | `d45ab3d5c82b9edfc55117265527a5a160ad9e6fd22271e3a01aee81c8d5b722` |

**Windows PASS for direct image, video and disclosure checks.** Local
Qt 6.10.3 MSVC build passed QML controls, native media, native controller
and row filter in 2.27, 73.75, 73.84 and 0.21 seconds respectively.
The 347-entry ZIP passed CRC and PE AMD64 checks. At 21:53 EST on
December 26 the packaged client reopened Lobby at 1080 × 970. The image
was visible above the embedded player, with separate file actions.
No website card appeared under the default setting. Play produced frame
13 (0.542 s) with Unmute available. Pause held frame 110 (4.583 s).
Seeking back changed it to frame 35 (1.458 s) without restarting.
Keyboard focus in Privacy displayed the two-line IP warning below the
unchecked setting. No real privacy setting was changed. Client exit 0.
The disposable server rechecked both filenames in member history, passed
and exited 0. The isolated PostgreSQL instance was stopped.

**Linux PASS for CI and startup only.** [Run 81](https://pubcode.archuser.org/8etech/cords/actions/runs/81/jobs/0)
completed at 02:53 UTC on December 27. Verified ZIP integrity, embedded
source revision, SHA-256 sidecar and ELF AMD64. In a fresh WSL Ubuntu
directory, the package rendered the 1180 × 760 offscreen account picker
and exited successfully. The FFmpeg media plugin resolved Qt Multimedia,
avformat 61, avcodec 61 and avutil 59 without missing dependencies.

## Outstanding scope

The public website round trip through a packaged GUI, separate live
MLS media presentation, sound playback, interactive Linux media and
clean-machine distribution remain unverified. This work does not change
the prior deployment, authorization, WSS, draft or attachment verdicts.
Keep Windows and KDE notification delivery, Windows integrated deployment,
backend restart during transfers, previous approval gates, macOS, physical
ARM64, Raspberry Pi OS and openSUSE ARM64 separately BLOCKED. The original
account-worker incident remains OPEN. The Windows Play crash occurred
in QML invocation and does not identify the cause of that incident.
