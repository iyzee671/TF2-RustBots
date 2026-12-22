# TF2-RustBots

A native C++/Rust player-bot framework for Team Fortress 2, developed as the successor to [SPawn Player Bots](https://github.com/iyzee671/spawn-bots).

This repository is intentionally separate from the original SourcePawn-only implementation. The original spawn-bots repository remains the behavioral reference and is not modified by this migration. The project license has not yet been selected; no license has been assigned.

## Architecture

    ┌──────────────────────────────────────────────┐
    │ SourcePawn / SourceMod plugin                │
    │ Admin commands · fake-client lifecycle       │
    │ thin per-command trigger · TF2 class ID       │
    └──────────────────────┬───────────────────────┘
                           │ SourceMod native API
    ┌──────────────────────▼───────────────────────┐
    │ C++ SourceMod extension                      │
    │ client validation · native player snapshots  │
    │ registration · Rust context · action checks   │
    └──────────────────────┬───────────────────────┘
                           │ stable C ABI
    ┌──────────────────────▼───────────────────────┐
    │ Rust AI core                                 │
    │ navigation · decisions · combat · memory     │
    │ class behavior · squads · objective logic    │
    └──────────────────────────────────────────────┘

Stage 4A moves common player-state extraction into the C++ extension through TF2's HL2SDK `IPlayerInfo` interface. SourcePawn remains responsible for bot lifecycle/admin commands and acts as the per-command trigger; it supplies only the TF2-specific class ID and tick/time context. Velocity is estimated from successive native origin samples because `IPlayerInfo` does not expose physical velocity. All engine reads and Rust calls remain synchronous on the game thread.

## Current milestone

The repository includes:

- a shared, versioned C ABI;
- a Rust static library with context lifecycle and a validated frame update;
- a C++ bridge and a real SourceMod extension linked with Rust;
- SourcePawn readiness and ABI-version natives;
- a SourcePawn fake-client lifecycle/admin plugin with a thin command trigger;
- native TF2 player-state extraction through `IPlayerInfo`;
- Windows and Linux CI for the Rust core, ABI smoke test and SourceMod extension.

The Rust update remains deliberately neutral. It validates snapshots and returns one action per managed bot with flags == 0. The current command pipeline does not move, aim, fire or otherwise alter the bot's user command.

## SourceMod extension API compatibility

The tested SourceMod runtime accepts extension API version 8. Build against AlliedModders' 1.12-dev SDK branch. Newer SDK master declares API version 11 and is rejected by this runtime.

## Build the ABI checks

Requirements: Rust stable (rustup and cargo), CMake 3.20+, and a C++17 compiler.

    cargo test --manifest-path rust/Cargo.toml
    cargo build --manifest-path rust/Cargo.toml --release
    cmake -S native -B build
    cmake --build build --config Release
    ctest --test-dir build --build-config Release --output-on-failure

## Build the SourceMod extension

    git clone --branch 1.12-dev --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    git clone --branch tf2 https://github.com/alliedmodders/hl2sdk deps/hl2sdk-tf2
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod" -DHL2SDK_TF2="$PWD/deps/hl2sdk-tf2"
    cmake --build build --config Release

On Windows with a Visual Studio generator:

    cmake -S native -B build -A x64 -DCMAKE_BUILD_TYPE=Release "-DSOURCEMOD_SDK=$PWD\deps\sourcemod" "-DHL2SDK_TF2=$PWD\deps\hl2sdk-tf2"
    cmake --build build --config Release --clean-first

The extension is emitted as tf2_rustbots.ext.dll on Windows. For a 64-bit
SourceMod installation, install it under
tf/addons/sourcemod/extensions/x64/.

## SourcePawn plugins

Compile both plugins from sourcemod/scripting/ with SourceMod's
spcomp.exe and the local sourcemod/scripting/include directory:

- tf2_rustbots_status.sp — minimal extension/Rust ABI status check.
- tf2_rustbots.sp — Stage 4A fake-client lifecycle and native snapshot pipeline.

The tf2_rustbots.inc include declares the extension dependency and native
interfaces. Place the compiled .smx files under
tf/addons/sourcemod/plugins/.

## Stage 4A test commands

    sm_rustbots_add
    sm_rustbots_status
    sm_rustbots_remove

The first command creates one RED Scout fake client. While it is in-game, the
C++ extension reads its native player state through `IPlayerInfo` and forwards
an immutable snapshot to Rust. The status command shows the client registration
and successful Rust update count. The remove command kicks only bots created
by this plugin. Plugin unload and map end also clean up project-owned bots.
The Rust core still returns neutral actions; no movement or aiming is applied.

## Migration principles

1. Keep the existing spawn-bots repository intact as a reference.
2. Port verified behavior deliberately; do not mechanically translate the old SourcePawn files.
3. Keep engine-owned objects and calls on the C++ main thread.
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
| SourceMod extension bootstrap | Runtime verified in TF2 listen server |
| Fake-client lifecycle and neutral command pipeline | Live-tested: create, register, update and remove |
| Native player-state extraction through TF2 IPlayerInfo | Live-tested in TF2 listen server: native snapshots reach Rust and successful update counts increase |
| Native navmesh extraction and Rust pathfinding | Not started |
| Actual movement and combat actions | Not started |

## Related project

- Legacy SourcePawn implementation: https://github.com/iyzee671/spawn-bots
- SourceMod extension development: https://wiki.alliedmods.net/Writing_extensions
- SourceMod SDK: https://github.com/alliedmodders/sourcemod
- SourceMod NavMesh dependency used by the legacy project: https://github.com/Zolfyyy/sourcepawn-navmesh
