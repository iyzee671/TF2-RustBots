# Migration plan

## Stage 1 — ABI and native-core foundation (complete)

- [x] Separate project structure and architecture contract.
- [x] Versioned C ABI for world, bot, navmesh and action snapshots.
- [x] Rust static library with context lifecycle and neutral frame update.
- [x] C++ header/layout compilation checks.
- [x] Rust tests and release build on Windows and Linux CI.
- [x] Linked C++/Rust ABI smoke test on Windows and Linux CI.
- [x] C++ bridge and ABI layout checks locally and in CI.

Exit criterion met: the linked C++ harness creates the Rust context, performs a
neutral update, validates output and destroys the context.

## Stage 2 — SourceMod extension bootstrap (implemented; server test pending)

- [x] Build a C++ extension from AlliedModders' official SourceMod SDK support
  source and public headers.
- [x] Link the Rust static library and C++ ownership bridge into the extension.
- [x] Initialize and shut down the Rust context through the SourceMod extension
  lifecycle.
- [x] Register minimal readiness and ABI-version natives for SourcePawn.
- [x] Add a SourcePawn include and a small native smoke-test plugin.
- [x] Compile the extension in Windows and Linux CI.
- [ ] Verify extension load/unload, map change and clean shutdown on a live TF2
  server.

Exit criterion: CI proves that the native extension and Rust library link
successfully on both platforms. Runtime integration must still be checked on
the target TF2 server before starting fake-client work.

## Stage 3 — fake-client lifecycle and command pipeline

- Create/remove fake clients through the established TF2 command path.
- Capture one player snapshot and return a neutral action.
- Apply no movement until an explicit action flag is returned.
- Verify respawn, team/class selection, disconnect cleanup and map transitions.

## Stage 4 — navmesh extraction and Rust pathfinding

- Extract TF2 nav areas/connections in C++ when map data is ready.
- Copy/cache a graph in Rust keyed by map generation.
- Implement deterministic A* in Rust with a resumable expansion budget.
- Compare path correctness and frame-time distribution against the legacy
  SourcePawn NavMesh implementation.

## Stage 5 — player movement and combat foundations

- Route following and local movement intent.
- Aim/view control and weapon/button actions.
- Basic enemy/teammate perception and target selection.
- Recover from blocked corridors without clearing valid routes prematurely.

## Stage 6 — objectives and class behavior

- CTF, control points, KOTH and payload.
- Per-class behavior built on shared movement/combat interfaces.
- Medic healing/follow behavior, Scout mobility, Soldier explosive jumping,
  Engineer building logic, Spy stealth/disguise, and remaining classes.

## Stage 7 — squads, memory and performance

- Team-level assignments and grouping.
- Persistent memory and encounter history.
- Optional worker-thread planning over owned snapshots.
- Profiling and bot-count scaling tests.

The order is intentional: prove the native boundary and basic movement before
rebuilding sophisticated behavior. The legacy repository remains the source
of behavioral reference and regression scenarios throughout migration.
