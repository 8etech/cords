# Linux channel authorization component acceptance

The scoped Linux channel authorization workflow is formally accepted at
`896f62ba4eaf20ac0354dab4044d630751057a7f`. It covers three-account native
administration, independent read and send permissions, scoped role grants,
fresh MLS enrollment and exclusion, known-ID authorization, live filtering,
reconnection, restart persistence, and channel identity and succession.

Evidence remains under `/opt/agent/artifacts/cords/`. Run
`cords-e2e-20261210-205612-056008` contains the packaged walkthrough and
checksums, `cords-e2e-20261210-180211-34f24d` the server and SQLite
regressions, and `cords-e2e-20261210-204448-536a3d` the independent
network and restart tests. Run `cords-e2e-20261210-180720-6207c0`
retains the earlier unexplained launcher exit. The successful retest leaves
the cause unresolved.

ADR 0006 defines retirement and authenticated succession for this workflow.
Outgoing lifecycle, attachments, Windows and macOS each retain their own
acceptance gates. Production acceptance remains withheld.
