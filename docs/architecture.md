# Architecture and ownership rules

## Responsibility boundaries

- **SourcePawn:** starts and removes fake clients using SourceMod's supported APIs, assigns the initial TF2 team/class, owns admin commands, and receives OnPlayerRunCmd.
- **C++ extension:** validates managed clients through SourceMod's player-manager interface, tracks connection serials and user IDs, constructs the stable C ABI snapshots, and owns the Rust context.
- **Rust:** consumes copied snapshots and returns action records. It never receives engine pointers or calls Source APIs.

Stage 3 uses a deliberately narrow SourcePawn snapshot adapter for position, velocity, angles, health, team and class. This lets us verify the client-command-to-Rust path without introducing HL2SDK/TF2 binary interfaces prematurely. Later native snapshot extraction can move these reads into C++ once the engine interface layer is added.

## Main-thread boundary

All SourceMod callbacks, fake-client lifecycle operations, snapshot collection and C++/Rust calls currently run synchronously on the game thread. No worker thread calls engine interfaces or owns client pointers.

Rust receives plain snapshots and returns actions. It must not hold pointers to engine entities, CBaseEntity, CNavArea, SourceMod handles, or SourcePawn VM objects. Entity indices and nav-area IDs are values, not pointers.

## Stage 3 frame flow

1. An administrator invokes sm_rustbots_add.
2. SourcePawn creates a fake client with CreateFakeClient, then assigns its team and Scout class and respawns it on the next frame.
3. The C++ extension verifies that the client is connected, in-game and fake, then records both userid and connection serial.
4. SourcePawn's OnPlayerRunCmd captures the bot's origin, velocity, eye angles, health, team and class.
5. The snapshot is passed to the C++ extension, which constructs one bounded SpawnAiFrameInput.
6. Rust validates the data and returns one action with flags == 0.
7. C++ verifies the neutral action and returns success. SourcePawn returns Plugin_Continue without modifying buttons, movement, weapon or view angles.

The command pipeline currently runs once per user command for managed bots only. It does not run for human players or unmanaged fake clients.

## Client identity and cleanup

A client index can be reused. Therefore, a registration stores the SourceMod userid and connection serial, and every command verifies that the current client still matches both values. C++ also listens for disconnecting clients and clears registrations.

The SourcePawn plugin unregisters and kicks only the fake clients it created when the plugin unloads or a map ends. Unmanaged clients are never touched. The extension also clears its registry on disconnect and map lifecycle callbacks.

## Ownership and lifetime

- SpawnAiContext is created and destroyed by Rust; C++ treats it as opaque.
- All snapshot and output buffers are owned by C++ and remain valid only during the synchronous FFI call.
- Pointers embedded in SpawnAiFrameInput are borrowed only during spawn_ai_update.
- Rust must not retain snapshot pointers after returning.
- Any data retained between frames must be copied into Rust-owned structures.
- No Rust panic or C++ exception may cross the C ABI.

## Threading

The first implementation is single-threaded and deterministic. Later, pure Rust planning can be budgeted or moved to workers using owned snapshots. Worker threads must never call Source engine interfaces or dereference engine-owned objects. Results must be handed back to the main thread before application.

## ABI evolution

The ABI is versioned. Structs start with struct_size; the frame carries an abi_version. A breaking field/order/meaning change requires an ABI version increment and coordinated C++/Rust changes. Append-only compatible extensions may use struct_size to detect the fields available, but v1 currently expects at least the full v1 struct sizes.
