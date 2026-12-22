# Migration plan

## Stage 1 — ABI and native-core foundation (current)

- [x] Separate project structure and architecture contract.
- [x] Versioned C ABI for world, bot, navmesh and action snapshots.
- [x] Rust static library with context lifecycle and neutral frame update.
- [x] C++ header/layout compilation checks.
- [ ] Compile and run Rust tests on the developer machine / CI.
- [x] Compile C++ bridge and ABI layout checks locally (GCC 14.2, CMake 3.31.6).
- [ ] Run the linked C++/Rust ABI smoke test in CI or on a machine with Rust installed.

Exit criterion: the Rust library can be linked by a small C++ harness, the
harness can create/update/destroy the context, and all ABI/version checks pass.

## Stage 2 — SourceMod extension bootstrap

- Build from AlliedModders' official sample extension SDK.
- Load the Rust static library into the extension binary.
- Register a minimal version/status native for SourcePawn.
- Add lifecycle and logging hooks; do not spawn or control bots yet.
- Verify extension load/unload, map change and clean shutdown on a TF2 server.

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
