# SourceMod integration

The SourceMod layer is split into two parts:

- The **C++ extension** owns the SourceMod lifecycle and the Rust context. It
  currently exposes only readiness and ABI-version natives.
- The **SourcePawn plugin** will remain the administrator-facing layer for
  commands, ConVars, configuration, diagnostics and bot lifecycle requests.

## Build the extension

Requirements:

- Rust stable (rustup and cargo);
- CMake 3.20+;
- a C++17 toolchain;
- a SourceMod source checkout with its submodules.

From the repository root:

    git clone --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod"
    cmake --build build --config Release

The extension binary is emitted in the build directory as
tf2_rustbots.ext.so on Linux, tf2_rustbots.ext.dll on Windows, or
tf2_rustbots.ext.dylib on macOS. Build for the same operating-system and
CPU architecture as the TF2 dedicated server and its SourceMod installation.

The standalone ABI smoke test remains available even when SOURCEMOD_SDK is
omitted. CI builds the extension against AlliedModders' current SourceMod SDK
on Windows and Linux.

## Install and smoke-test

1. Copy the generated extension to tf/addons/sourcemod/extensions/.
2. Copy scripting/include/tf2_rustbots.inc to
   tf/addons/sourcemod/scripting/include/.
3. Compile scripting/tf2_rustbots_status.sp with SourceMod's spcomp.
4. Copy the resulting .smx to tf/addons/sourcemod/plugins/.
5. Start the server and verify the plugin prints the ABI version.

SourceMod should autoload the extension because the include declares it as a
required dependency. The extension logs successful Rust-context initialization,
native registration and shutdown.

## Deliberate limitations

This milestone does **not** create fake clients, read TF2 entities, hook game
events, access the TF2 navmesh, or issue player commands. The Rust update
function still returns neutral actions. Runtime verification on an actual TF2
server—including extension load/unload, map transitions and clean shutdown—is
still required before moving on to bot lifecycle work.

The original SourcePawn-only
[SPawn Player Bots](https://github.com/iyzee671/spawn-bots) repository remains
untouched and is used only as a behavioral reference.
