# TF2-RustBots

A native C++/Rust player-bot framework for Team Fortress 2, developed as the successor to [SPawn Player Bots](https://github.com/iyzee671/spawn-bots).

This repository is intentionally separate from the original SourcePawn-only implementation. The original `spawn-bots` repository remains the behavioral reference and is not modified by this migration. The project license has not yet been selected; no license has been assigned.

## Architecture

```text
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
```

### Responsibility boundaries

- **SourcePawn:** administration, configuration, commands, diagnostics and compatibility with SourceMod. It does not own the AI update loop or pathfinding.
- **C++:** the only layer that touches Source engine / TF2 interfaces. It collects engine state into plain snapshots, owns traces and hooks, and applies actions returned by the AI.
- **Rust:** deterministic decision-making over copied data. It does not receive Source engine pointers and does not call engine APIs.

The native boundary uses fixed-layout C-compatible structs, fixed-width integers, caller-owned arrays and an explicit ABI version. No `String`, `Vec`, C++ STL container, engine pointer or SourceMod handle crosses the boundary.

## Current milestone: ABI foundation

This starter establishes the first C++ ↔ Rust contract. It includes:

- a shared C header in `abi/spawn_ai.h`;
- a Rust `staticlib` exposing context creation/destruction and a validated frame-update entry point;
- a neutral/no-op update implementation that returns one empty action per input bot (the AI is deliberately not implemented yet);
- a small C++ ownership wrapper around the Rust context;
- a linked C++/Rust smoke test that creates a context, submits one bot snapshot, checks the neutral action, and destroys the context;
- C++ compile-time layout checks;
- a SourceMod integration note and migration plan;
- CI for Rust tests/build and C++ ABI-header compilation.

The no-op output is intentional: it proves the contract without unexpectedly moving live bots. No SourceMod extension or playable bot is implemented in this first milestone.

## Build the ABI checks

Requirements:

- Rust stable toolchain (`rustup`, `cargo`);
- CMake 3.20+;
- a C++17 compiler.

From the repository root:

```sh
cargo test --manifest-path rust/Cargo.toml
cargo build --manifest-path rust/Cargo.toml --release
cmake -S native -B build
cmake --build build --config Release
ctest --test-dir build --build-config Release --output-on-failure
```

When Cargo is available, the CMake target builds the Rust static library, links it into the C++ bridge, and runs an ABI smoke-test executable. Without Cargo, it still builds the standalone C++ bridge and ABI layout checks. It does not yet build a SourceMod extension.

## Directory layout

```text
abi/                 Public C ABI contract shared by C++ and Rust
rust/                Rust AI core (static library)
native/              C++ Rust-context bridge, ABI checks and future engine adapter
sourcemod/           SourcePawn integration notes and future plugin
docs/                Architecture and migration documentation
.github/workflows/   Cross-platform CI
```

## Migration principles

1. Keep the existing `spawn-bots` repository intact as a reference.
2. Port verified behavior deliberately; do not mechanically translate the old SourcePawn files.
3. Keep all engine-owned objects and calls on the C++ main thread.
4. Give Rust immutable snapshots and return compact action buffers.
5. Cache map/navmesh data by map generation; never query the engine once per A* node.
6. Make pathfinding budgetable/resumable so a single search cannot monopolize a server frame.
7. Preserve behavior behind tests and live-server verification; source code alone is not evidence of working gameplay.

## Status

| Milestone | Status |
|---|---|
| Separate repository and architecture | Repository created; starter committed |
| Versioned C ABI | Implemented in source; C++ layout checks pass locally |
| Rust core lifecycle and frame contract | Implemented as a neutral stub; Rust build/test pending CI |
| C++ context bridge and ABI layout checks | C++ compilation verified locally with GCC 14.2 / CMake 3.31.6 |
| Linked C++/Rust ABI smoke test | Implemented; not yet run because Cargo is unavailable in the preparation environment |
| SourceMod C++ extension | Not started |
| SourcePawn administration plugin | Not started |
| TF2 fake-client lifecycle | Not started |
| Native navmesh extraction and Rust pathfinding | Not started |

## Related project

- Legacy SourcePawn implementation: https://github.com/iyzee671/spawn-bots
- SourceMod extension development: https://wiki.alliedmods.net/Writing_extensions
- SourceMod NavMesh dependency used by the legacy project: https://github.com/Zolfyyy/sourcepawn-navmesh
