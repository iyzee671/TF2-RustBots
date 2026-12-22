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

## Stage 2 — SourceMod extension bootstrap (runtime verified)

- [x] Build a C++ extension from AlliedModders' SourceMod SDK support source and public headers.
- [x] Pin the build to SourceMod extension API 8 for compatibility with the tested runtime.
- [x] Link the Rust static library and C++ ownership bridge into the extension.
- [x] Initialize and shut down the Rust context through the SourceMod extension lifecycle.
- [x] Register minimal readiness and ABI-version natives for SourcePawn.
- [x] Add a SourcePawn include and a small native smoke-test plugin.
- [x] Compile on Windows and Linux CI.
- [x] Load the extension and the status plugin in a TF2 Windows x64 listen server.

Exit criterion met: the extension loads in the user's TF2 listen server and the
SourcePawn status plugin is no longer failed.

## Stage 3 — fake-client lifecycle and command pipeline (implemented; live test pending)

- [x] Add administrator commands to create, inspect and remove managed fake clients.
- [x] Create fake clients through SourceMod's CreateFakeClient and initialize team/class on the next frame.
- [x] Register fake clients in C++ using userid and connection-serial identity.
- [x] Clear registrations on disconnect and map lifecycle callbacks.
- [x] Capture origin, velocity, eye angles, team, class and health in OnPlayerRunCmd.
- [x] Pass a bounded per-bot snapshot through C++ to Rust on the game thread.
- [x] Validate the returned action and keep command input unchanged while action flags are zero.
- [x] Kick only project-owned bots on plugin unload/map end.
- [ ] Verify create, team/class selection, respawn, status update count and removal on the user's TF2 listen server.
- [ ] Verify disconnect and map-transition cleanup in live gameplay.

Stage 3 deliberately produces no movement. Its exit criterion is a stable
create/register/snapshot/update/unregister lifecycle with no unintended command
changes. Real action application is a later milestone.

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
