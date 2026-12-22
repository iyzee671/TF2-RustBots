# TF2-RustBots

A native C++/Rust player-bot framework for Team Fortress 2, developed as the successor to [SPawn Player Bots](https://github.com/iyzee671/spawn-bots).

This repository is intentionally separate from the original SourcePawn-only implementation. The original spawn-bots repository remains the behavioral reference and is not modified by this migration. The project license has not yet been selected; no license has been assigned.

## Architecture

    ┌──────────────────────────────────────────────┐
    │ SourcePawn / SourceMod plugin                │
    │ Admin commands · ConVars · configuration     │
    └──────────────────────┬───────────────────────┘
                           │ SourceMod native API
    ┌──────────────────────▼───────────────────────┐
    │ C++ SourceMod extension                      │
    │ TF2 entities · hooks · snapshots · traces    │
    │ command application · engine lifecycle       │
    └──────────────────────┬───────────────────────┘
                           │ stable C ABI
    ┌──────────────────────▼───────────────────────┐
    │ Rust AI core                                 │
    │ navigation · decisions · combat · memory     │
    │ class behavior · squads · objective logic    │
    └──────────────────────────────────────────────┘

### Responsibility boundaries

- **SourcePawn:** administration, configuration, commands, diagnostics and compatibility with SourceMod. It does not own the AI update loop or pathfinding.
- **C++:** the only layer that touches Source engine / TF2 interfaces. It collects engine state into plain snapshots, owns traces and hooks, and applies actions returned by the AI.
- **Rust:** deterministic decision-making over copied data. It does not receive Source engine pointers and does not call engine APIs.

The native boundary uses fixed-layout C-compatible structs, fixed-width integers, caller-owned arrays and an explicit ABI version. No Rust containers, C++ STL containers, engine pointers or SourceMod handles cross the boundary.

## Current milestone: SourceMod extension bootstrap

The repository now includes:

- a shared C header in abi/spawn_ai.h;
- a Rust static library exposing context creation/destruction and a validated frame-update entry point;
- a C++ ownership wrapper around the Rust context;
- a linked C++/Rust smoke test and C++ ABI layout checks;
- a real SourceMod C++ extension target using AlliedModders' SDK support source and headers;
- extension lifecycle handling that initializes and shuts down the Rust context;
- SourcePawn natives TF2RustBots_IsCoreReady and TF2RustBots_GetAbiVersion;
- a SourcePawn include and a minimal native smoke-test plugin;
- Windows and Linux CI for Rust, the linked ABI harness and the SourceMod extension.

The Rust update remains deliberately neutral: it returns empty actions and does not control players. This milestone proves the extension-to-Rust load/link path; it does not yet create fake clients or interact with TF2 entities. Live-server load/unload and map-transition testing is still pending.

## SourceMod extension API compatibility

The currently targeted runtime reports a maximum extension API version of **8**. The project therefore builds against AlliedModders' `1.12-dev` SDK branch, which declares extension API version 8.

Do not build this extension against SourceMod SDK `master` for this runtime: newer SDK headers declare extension API version 11 and SourceMod rejects the resulting binary as too new. The CI workflow checks the expected API constant before building.

If the SourceMod runtime is upgraded or reports a different maximum extension API version, update the SDK branch deliberately and test against that runtime. Do not manually override `GetExtensionVersion()` to disguise an API mismatch.

## Build the ABI checks

Requirements: Rust stable (rustup and cargo), CMake 3.20+, and a C++17 compiler.

From the repository root:

    cargo test --manifest-path rust/Cargo.toml
    cargo build --manifest-path rust/Cargo.toml --release
    cmake -S native -B build
    cmake --build build --config Release
    ctest --test-dir build --build-config Release --output-on-failure

## Build the SourceMod extension

Clone the compatible AlliedModders SourceMod SDK branch with its submodules, then configure CMake with that checkout:

    git clone --branch 1.12-dev --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod"
    cmake --build build --config Release

The extension is emitted in the build directory as tf2_rustbots.ext.so
(Linux), tf2_rustbots.ext.dll (Windows), or tf2_rustbots.ext.dylib
(macOS). Build for the same operating-system and CPU architecture as the TF2
server. See the SourceMod integration guide (sourcemod/README.md) for install
and runtime smoke-test instructions.

When Cargo is available, the CMake target builds the Rust static library,
links it into the C++ bridge and runs the standalone ABI smoke test. Without
Cargo, only the standalone C++ bridge/layout checks can be built. Without
SOURCEMOD_SDK, the SourceMod extension target is skipped.

## Directory layout

    abi/                    Public C ABI contract shared by C++ and Rust
    rust/                   Rust AI core (static library)
    native/                 C++ Rust-context bridge, ABI checks and CMake build
    sourcemod/native/        SourceMod C++ extension and SDK configuration
    sourcemod/scripting/     SourcePawn include and native smoke-test plugin
    docs/                   Architecture and migration documentation
    .github/workflows/      Cross-platform CI

## Migration principles

1. Keep the existing spawn-bots repository intact as a reference.
2. Port verified behavior deliberately; do not mechanically translate the old SourcePawn files.
3. Keep all engine-owned objects and calls on the C++ main thread.
4. Give Rust immutable snapshots and return compact action buffers.
5. Cache map/navmesh data by map generation; never query the engine once per A* node.
6. Make pathfinding budgetable/resumable so a single search cannot monopolize a server frame.
7. Preserve behavior behind tests and live-server verification; source code alone is not evidence of working gameplay.

## Status

| Milestone | Status |
|---|---|
| Separate repository and architecture | Complete |
| Versioned C ABI | Implemented and checked |
| Rust core lifecycle and frame contract | Implemented as a neutral stub; CI tests pass |
| C++ context bridge and ABI layout checks | CI and local compilation pass |
| Linked C++/Rust ABI smoke test | Windows and Linux CI pass |
| SourceMod C++ extension bootstrap | Implemented; rebuild against extension API 8 pending |
| SourcePawn administration plugin | Not started |
| TF2 fake-client lifecycle | Not started |
| Native navmesh extraction and Rust pathfinding | Not started |
| Live TF2 extension load/unload verification | Pending |

## Related project

- Legacy SourcePawn implementation: https://github.com/iyzee671/spawn-bots
- SourceMod extension development: https://wiki.alliedmods.net/Writing_extensions
- SourceMod SDK: https://github.com/alliedmodders/sourcemod
- SourceMod NavMesh dependency used by the legacy project: https://github.com/Zolfyyy/sourcepawn-navmesh
