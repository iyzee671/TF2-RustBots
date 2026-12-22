# C ABI contract — version 1

Canonical C declarations: `abi/spawn_ai.h`.
Rust mirror: `rust/src/abi.rs`.

## Entry points

- `spawn_ai_get_abi_version()` returns the ABI version compiled into the Rust
  library.
- `spawn_ai_create()` allocates an opaque context; it returns null on failure.
- `spawn_ai_destroy()` releases a context created by `spawn_ai_create()`.
- `spawn_ai_update()` validates one frame snapshot and writes up to one action
  per bot into a C++-owned output buffer.

## Data model

`SpawnAiWorldSnapshot` carries the server tick/time, a map-generation counter,
player snapshots and optional navmesh arrays. `SpawnAiBotInput` describes each
controlled bot and its current high-level goal. `SpawnAiAction` can independently
request view-angle, movement, button or weapon changes using flags.

The arrays are caller-owned, contiguous and valid only during the call. A zero
count permits a null pointer. Non-zero counts require non-null pointers and are
bounded by the public maximum constants.

## Neutral first implementation

The current Rust update does not control bots. It validates the contract and
returns an action for each bot with `flags == 0`. This is a deliberate safety
property: until decision-making is implemented and tested, the native core
cannot move or fire a player.

## Button semantics

`buttons_mask` identifies which command-button bits the action intends to
modify; `buttons` contains the desired values for those bits. C++ remains
responsible for translating the action into the exact TF2 user-command
representation.

## Units and conventions

- Positions and velocities: Source world units and units per second.
- Angles: Source-style pitch/yaw/roll in degrees.
- Movement: forward/side/up command units; C++ clamps to the game's valid
  ranges before application.
- Team and class IDs: TF2 numeric values copied by C++, not reinterpretations
  of Source engine enum types inside Rust.
- Weapon selection: TF2 item definition index, not an engine pointer.
