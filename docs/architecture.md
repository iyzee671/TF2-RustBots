# Architecture and ownership rules

## Main-thread boundary

All Source engine and TF2 interaction stays in the C++ extension on the game
thread. This includes entity access, player property reads, traces, navmesh
queries, hooks, and issuing movement/weapon/button commands.

Rust receives plain snapshots and returns actions. It must not hold pointers to
engine entities, `CBaseEntity`, `CNavArea`, SourceMod handles, or SourcePawn
VM objects. Entity indices and nav-area IDs are values, not pointers.

## Frame flow

1. SourceMod/TF2 invokes the extension's scheduled update on the game thread.
2. C++ collects one world snapshot for the frame, including players and cached
   navmesh graph data.
3. C++ fills a bounded bot-input array and calls `spawn_ai_update` once.
4. Rust computes decisions using in-memory data only.
5. Rust fills the caller-owned action array.
6. C++ validates each action and applies it through TF2/SourceMod interfaces.

The eventual implementation should avoid one FFI call per bot, player, entity
or navmesh edge. One frame call with arrays amortizes the boundary cost.

## Ownership and lifetime

- `SpawnAiContext` is created and destroyed by Rust; C++ treats it as opaque.
- All snapshot and output buffers are owned by C++.
- Pointers embedded in `SpawnAiFrameInput` are borrowed only during the
  synchronous `spawn_ai_update` call.
- Rust must not retain snapshot pointers after returning.
- Any data retained between frames must be copied into Rust-owned structures.
- No Rust panic or C++ exception may cross the C ABI.

## Threading

The first implementation is single-threaded and deterministic. Later, pure
Rust planning can be budgeted or moved to workers using owned snapshots. Worker
threads must never call Source engine interfaces or dereference engine-owned
objects. Results must be handed back to the main thread before application.

## ABI evolution

The ABI is versioned. Structs start with `struct_size`; the frame carries an
`abi_version`. A breaking field/order/meaning change requires an ABI version
increment and coordinated C++/Rust changes. Append-only compatible extensions
may use `struct_size` to detect the fields available, but v1 currently expects
at least the full v1 struct sizes.
