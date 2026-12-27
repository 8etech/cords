# Cords v0.5 maturation and release readiness

27 December 2026. **Development evidence only. Production acceptance withheld.**
This supplements [message interactions](v05-message-interactions.md),
[inline media](v05-inline-media.md) and [desktop administration and attachments](desktop-administration-and-attachments.md).
Their accepted scopes and the earlier channel authorization, WSS, deployment,
attachment lifecycle, drafts and outgoing lifecycle decisions stand.

## Source and distribution

The starting playback fix was `db284c14aa9752e9628d6ab7efd39f24c991d25c`.
Its evidence commit was `a6db8ed9b09e445046e0b927a94dc663a0489c41`.
The following signed changes preserve that ancestry.

- `cde2113efd2a74e010e7e69a826d4f7293113549` introduced [ADR 0018](../adr/0018-reader-requirements-and-media-budgets.md), the reader requirement, media budgets, mention search, decoder and index work. Run 82 stopped before checkout during DNS resolution for the action host.
- A, `37c1743ea3a188e6fda935496a8f218b2bd528bb`, rechecks access on unchanged routes. [Run 83](https://pubcode.archuser.org/8etech/cords/actions/runs/83/jobs/0) passed.
- B, `7430fde0139689405c4bcdf24940ba604651d730`, already contained the interrupted diagnostic changes on resumption. Preserved intervening commit `d08f5e6585dc1ec191af6189b63446cc5febde31`. [Run 84](https://pubcode.archuser.org/8etech/cords/actions/runs/84/jobs/0) passed.
- `9769c3b44c6a534746005d41659a82857dfabc6f` isolated the manual website procedure. Batch selection lists 69 of 76 normally ignored server tests. Six require manual fixtures or consent and one is a child process driven by a parent test. These remain independently gated. The workflow YAML and PowerShell script parsed.
- C, `9d5a79526a4364422f50a52f41d060ca0c0b92b7`, batches authenticated history reads and adds scaling probes. Both development branches were verified at C after a normal push. [Run 85](https://pubcode.archuser.org/8etech/cords/actions/runs/85/jobs/0) passed.
- D, `f0c8bfbbe04bc4ee62d3ee346681e4c9112d80e9`, refined static certificate and connection refusal messages, extracted the batch reader and documented distribution checks. [Run 86](https://pubcode.archuser.org/8etech/cords/actions/runs/86/jobs/0) passed.

SHA-256 values below cover the package and the Cords executable inside it.
Windows packages are local MSVC AMD64 Qt 6.10.3 Release builds, archived
after installation. Build 5 completed before B was committed, with the
matching diagnostic source in the tree. Linux AMD64 tarballs are Forgejo
development artifacts. Checked ZIP CRC, source-revision file, tarball
sidecar and ELF machine. Git signatures and these checks do not establish
release signing or clean-machine acceptance.

| Build | Package | Executable |
| --- | --- | --- |
| A Windows mature-release-4.zip | `058d7065d559a5f67c7599c2e1747a0fac8cfdc7e9fe4b25dc0bcc58bd7b3019` | `fe3af26493775403e74823ac7a16e5c19b0502334979cacaf55771f8dd01a6a7` |
| A Linux 83 / 741 | `ab2ae05e6adeeb816c8f7f3f08980e122a1c6d47493dc83e162420ea2deba756` | `f27ce14f7993596ec513d11256abcd4c2216956341c703610e7bdad1892a8ee1` |
| B Windows mature-release-5.zip | `7bc0c187479392ca2792fe78899b427de62d6648f4714d26e707a530e1e8ed2f` | `6d230dac759c396ab5b0a052cd2275e85bce008f92515640ea070376821d0ab1` |
| B Linux 84 / 742 | `88b72038176a1fe56c9fc8f5a0b7adeff2819b08d26d27877e1a59fd03a9815f` | `259224c2e3d3a9bf3b121b5c32d6e83983974d1f423fe6aa230609df6bae5d4c` |
| C Windows mature-release-6.zip | `d512969b0d9ac3c5a82e28a23668ae6b95988ba46da6c158c3daab0e566a453e` | `87bdb7f78190efaa68b4fca5e8cab45502ea77e1e91864589c55e99066baadb5` |
| C Linux 85 / 743 | `0b1c30a57d989cda9d9b95583e94d24d621c002eb5a6df5fa183b41f8234b4e9` | `49ce3a3fa981a4c30692110f1ab01e414a9daea1cdf2aea2dfa4bbdb159461e6` |
| D Windows mature-release-7.zip | `ffdac012044e2ef1438e1919e5db9dab29a723a43d885395fa9c03cda499cdec` | `d7a01232648699f0c517719d122a5cac35e675f7db58cd543d5e28a4305789b9` |
| D Linux 86 / 744 | `46e68c96eecf4b46d12863f4dde3a85c5b850fde047ad7eaf4ab087582341dd6` | `a789a9fd7a0c8e82d460e47d70da5010aed91e222693e2c3a36b0d5cd0414797` |

## Interoperability and everyday messaging

**Implementation and targeted regression PASS.** Follow the [upgrade guide](../op-guide.md).
Upgrade readers and drain pending writes before explicit activation.
Unactivated deployments still accept older readers. First activation records
the permanent floor in PostgreSQL, moves schema 22 to 23 and advertises
`requires-message-actions-v1` in signed discovery. An experimental server
that has already written actions must activate on its first upgraded start.
Disabling new actions later leaves this requirement intact. Every authorized
history read must declare `x-cords-history-reader: message-actions-v1`.
Missing or ambiguous declarations fail before delivery, including for
returning offline members. This declaration conveys no authorization.
WSS prompts synchronization. Old programs can still have old local history.
The gate does not decode unknown future actions, transform history or grant
old MLS keys.

Tested public and MLS action projection, restart, idempotent handoff,
pin navigation, edits, reactions, mentions and tombstones. A focused
dialog test covers searchable mentions, ambiguous names and clearing on
navigation. Reply context and attachment controls improved. Full keyboard,
screen-reader and multi-user GUI acceptance remains open.

## Media

**Packaged functional PASS for the listed procedures at A.** Separate
synthetic public Lobby and MLS Media lab. The public MP4 was 173,392
bytes. The MLS MP4 was 9,610,576 bytes with a valid padding box. Both
contained six seconds of 320×180 H.264 test frames. Padding exercises
retrieval size without simulating high-resolution decode cost.

- Windows rendered both PNGs. The large explicit load showed 5% progress,
  reached Play, decoded frame 15 at 0.625 s and sought to frame 76 at
  3.167 s. Switching to the six-second PCM fixture reset the video.
  After restart the public player reached frame 21 at 0.875 s.
- Ubuntu 26.04.1 WSLg Wayland ran the CI package with SDK paths unset.
  Public PNG and video appeared. Playback reached frame 19, paused at
  frame 93 and sought back to frame 28. In MLS the image appeared,
  the silent PCM clock advanced to six seconds, and video verification
  advanced from 2% to 29% before cancellation. The card returned to
  Load. Explicit retry decoded frame 17, a seek displayed frame 30,
  and Unload removed the player while Save remained. Both clients exited
  normally. **Audible sound remains unverified** on both systems.

Small eligible files load automatically up to 8 MiB. Large video and
supported PCM WAVE require an explicit request up to 100 MiB. The worker
checks chunks incrementally and verifies the final commitment before
Qt receives media. Seeking uses the verified in-memory copy. One active
player and a 128 MiB retained-media budget bound application payloads.
That budget excludes transient verification, Qt, driver and codec allocations.
No plaintext media staging or persistent media cache. Network seek and
pre-verification playback remain excluded by the current format. Save
remains independent. Revocation, loss of read permission, MLS exclusion,
route change and locking invalidate previews. A and B live Qt tests passed
actual QML play/pause, seeking and cleanup with the TLS fixture. The A
fixture processes ended before stop assertions during interruption. B
repeated the procedure in a fresh fixture and passed the separate final
attachment assertions.

## Website privacy

**Opt-out PASS. External title retrieval BLOCKED.** On A the operator
saw the initially unchecked per-account setting and the IP/path disclosure,
saved opt-in, saw an unavailable title, disabled it and saw the card
disappear. Restart kept the link as text and showed local media.
The one separately approved diagnostic retry on B used the isolated
`packaged_website_once` test added in 9769c3b. It generated a new vault,
one public message with the sole eligible link `https://example.org/`
and a local TLS server. No existing account was changed.

At 22:00 UTC the packaged GUI showed **Secure connection failed**.
This is a connection-stage classification. It does not isolate TCP or TLS
or prove what the remote host received. No further external retry was
made. The fixture saved opt-out through the vault API before restart.
At 22:01 UTC the second process displayed the same message without the
card. Vault reopen verified false before and after that process. The test
completed in 65.43 s. This is presentation and persisted-consent evidence,
not a packet trace. Local HTTPS tests separately cover a successful inert
title, blocked redirects, unsuccessful status, unsupported content and
size limits. Qt and Rust tests cover consent at request and publication,
cache clearing and separate accounts. Static failure reasons do not
forward URL-bearing library errors. MLS protects the post in transit.
Opting in still lets a destination observe the request, IP, path and timing.
No external thumbnails, scripts, ambient credentials or verification bypass.

For any future run require separate authorization, a trusted packaged
executable, a new private output directory, and the isolated PostgreSQL
test environment. Never provision external consent in CI. Inspect both
captures locally. A successful harness exit only establishes the lifecycle
assertions, not successful retrieval. Private captures, vaults, identifiers
and raw logs stay outside Git.

## Performance

Release timings on this Windows development machine are diagnostic, with
varying background build load. They are not product latency targets.

| Measurement | Before | After |
| --- | --- | --- |
| JPEG XL cold Wasm compilation | 4.797 s | 1.384 s, repeated fresh processes 1.532–1.964 s |
| First frame after compilation | 1.281 ms | 0.942 ms |
| Warm frame median / p95 | 0.998 / 1.195 ms | 0.689 / 0.878 ms |
| SQLite latest 101 identifiers in 100,000 | 30.883 ms | 0.025 ms |
| SQLite anchor at 40,000 | 17.045 ms | 3.446 ms |
| Authenticated window, 100 messages | 11.313 ms | 0.987 ms, repeat 1.513 ms |
| Authenticated window, 300 messages | 34.005 ms | 2.587 ms, repeat 3.979 ms |

The codec probe uses the synthetic animated fixture and
`release_first_frame_cost`. Temporary local Rayon workers (up to four)
parallelize compilation. No wider Wasm imports, persistent compiled binary,
fuel change or relaxed decode limits. The repeated processes consumed
5.30–6.02 CPU seconds and sampled peaks of 396–433 MiB. Startup memory
remains material. Separate A interactive samples showed a Windows peak
working set of 336,941,056 bytes and 3.61 CPU seconds during playback,
and Linux WSLg high water 419,944 KiB with 30 CPU seconds at 67 seconds
elapsed. Linux reported software decoding. These are process samples,
not media allocations or leak tests.

The SQLite medians use nine in-memory repetitions on synthetic rows.
The expression index avoids a temporary sort. The full Rust window
probe uses 21 samples after restart with 1,001 rows, including sequence
ties. Selection still streams only identifiers. Batches of at most 32
selected ciphertexts replace one SQLite call per row. Restore display
order independently of SQL IN result order, authenticate per server,
route and ID, then project. Substituting another same-route ciphertext
fails. A corrupt unselected row does not prevent loading a newer window.
The 300-row p95 fell from 40.96 to 3.21 ms (repeat 4.49 ms).

To reproduce the release probes, set `CORDS_MEASURE_HISTORY=1` for this
command only.

```text
cargo test --locked --release -p cords-client-core --lib -- projection_scaling history_windows_are_bounded --include-ignored --nocapture --test-threads=1
```

A sample reopened the synthetic vault in 107 ms. The separate seven-run
empty registry process timing (`--list-accounts`) was 342 ms median
on C Windows and 37 ms on C Linux WSL. This excludes rendering and unlock.
The C Linux package produced its picker at the scheduled 1.6 s capture.
First interactive frame, scrolling under sustained uploads, sound, and
steady-state GPU cost still need representative desktop traces.

| Synthetic actions, ten per target | Sealed bytes | Median serialize + seal | Median open + parse |
| --- | ---: | ---: | ---: |
| 1,000 | 52,649 | 0.18 ms | 0.39 ms |
| 10,000 | 527,851 | 1.21 ms | 3.52 ms |
| 100,000 | 5,297,853 | 20.20 ms | 44.40 ms |

Seven samples at each size on C, including a hidden ID per event, a
pin and one actor reaction per target. This isolates the projection from
other vault data and disk I/O. Growth is linear in this workload. Rewriting
the full sealed state on persistence remains a cost. Any segmented
projection needs atomic receipt and cursor updates, rollback protection,
and a migration plan. Do not discard hidden IDs or expose plaintext
metadata in SQLite to reduce it.

## Regression and release gates

- A and B Windows CTest passed all four suites. On B a fresh live
  run including consent clearing, dialog navigation and media passed
  five Qt entries including setup and cleanup in 24.47 s. Qt reported
  temporary-directory cleanup warnings. No new account-worker cause
  was established.
- C passed 105 default Rust library tests (43 client, 25 protocol,
  17 bridge, 16 server, four storage). Five additional isolated PostgreSQL
  and TLS tests passed in 92.27 s. Covered route reauthorization, foreign
  server bindings, global quota races, expiry and reclamation, live send
  revocation and public/MLS action history. A service reconstructed
  against the same DB is distinct from a backend process restart during
  a pending transfer.
- C Windows CTest passed all four suites in 2.79, 20.38, 18.37 and
  0.10 s respectively. The C release Qt controller
  administration case passed in 223.35 s.
  Against independent sessions it covered public and encrypted creation,
  roles, assignment, revocation/restoration, MLS removal and re-enrollment,
  succession, admin denial of retirement and owner retirement. The member
  saw the fresh epoch but no excluded post. The fixture passed its final
  checks in 383.87 s. This used native controllers, not every packaged GUI
  gesture.
- D passed 43 client release tests, including refusal of a locally
  generated untrusted website certificate and acceptance with an
  explicitly supplied test root. No public URL was used for D tests.
  Targeted Clippy completed with warnings (35 client test and 68 server
  test warnings including duplicates). Strict workspace lint acceptance
  remains open. Windows CTest passed all four suites in 2.07, 20.53,
  18.31 and 0.16 s. The first link attempt collided with the running
  C administration executable. Rebuilding after it closed succeeded.
  D Linux passed fresh offscreen picker capture and library resolution.
  Empty registry CLI medians over seven launches were 406 ms Windows
  (one 2.43 s outlier) and 38 ms Linux. These final package checks do
  not repeat A's manual playback or B's external connection attempt.

### Distribution

On A Windows the process ran with only Windows and System32 on PATH.
Loaded modules showed packaged Qt Multimedia, the FFmpeg plugin, avcodec,
avformat, avutil and swresample. MSVC runtime DLLs came from System32.
The installed runtime reported 14.52.37029.0. The Windows package
includes the Windows platform plugin only. A forced offscreen launch
on C failed, and the ordinary Windows registry CLI succeeded. Offscreen
Qt controller suites run with SDK test tooling, not from the ZIP.

On A Linux the running Wayland process mapped the bundled Qt and FFmpeg
libraries. The X11 plugin initially lacked nine system libraries. Isolated
extraction of distro packages checked against apt SHA-256 metadata
resolved the dependencies without installing host packages. No final
interactive X11 verdict. C passed offscreen startup and dynamic dependency
resolution with SDK paths unset. X11 dependency checks included the
private distro libraries. See the [runtime checklist](../../build-scripts/README.md#verifying-desktop-runtime-dependencies).
Clean VMs without development tools, hardware video and audio remain
separate gates.

### Roadmap reconciliation

| v0.5 area | Evidence and next gate |
| --- | --- |
| Bounded sharing and quotas | File, image, audio and video paths exist. Global and account reservations tested. Stress sustained churn, failed uploads and storage exhaustion. |
| Encryption and key delivery | Existing per-attachment encryption and MLS delivery retained. Public channels remain the explicit signed-public exception. Foreign server binding rejected. Keep authorization and corrupt-content gates. |
| Transfer reliability and garbage collection | Earlier scoped cancellation, concurrency, retry, process loss and integrity verdicts stand. Expiry reclamation tested. Backend restart and exhaustive orphan recovery remain BLOCKED. |
| Safe opening, paste, drops and previews | Verified media and Save fallback, previous clipboard tests retained. Native cross-window file-manager drops remain BLOCKED by the single-window input boundary. |
| Reactions, pins and mentions | Action history tested across public and MLS with access control. Searchable mention selection and reply navigation advance everyday use. Full packaged administration and notification delivery remain independent. |
| Website privacy | Opt-in, disclosure, local success, specific failures and opt-out demonstrated. Live external title success remains BLOCKED. |

Next priorities are storage pressure and restart recovery, realistic
desktop scrolling, keyboard and administrator workflows, and v0.6
unread navigation. No roadmap box is closed by these measurements alone.
Windows interruption-permitted alerts and Linux Plasma session/DND delivery
are **BLOCKED**. WSLg provides no representative Plasma privacy state.
No OS preference was changed. Windows integrated provisioning remains
**BLOCKED** without a designated disposable target and authentication path.
Existing Linux provisioning acceptance stands. Independent macOS,
physical ARM64, Raspberry Pi OS, openSUSE ARM64, infrastructure and
previous approval gates remain **BLOCKED**. The unexplained account
worker incident remains open independently of the fixed QML playback defect.

### Fixture closeout

Both replacement TLS/WSS fixtures completed their stop assertions.
The website harness closed both clients, verified persisted opt-out
and used a temporary vault. The replacement loopback PostgreSQL cluster
had zero other client sessions before shutdown. Both it and the previous
local cluster were verified inactive. No operational deployment hosts
were used. Automatic approval review blocked the combined recursive
Windows and WSL file removal by policy. Private disposable directories
remain outside Git, including the earlier interrupted fixtures. Preserve
the packages, sanitized receipts and existing reports separately.
