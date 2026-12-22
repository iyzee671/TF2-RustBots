# SourceMod integration

The SourceMod layer is split into two parts:

- The **C++ extension** owns the SourceMod lifecycle and the Rust context. It
  currently exposes only readiness and ABI-version natives.
- The **SourcePawn plugin** will remain the administrator-facing layer for
  commands, ConVars, configuration, diagnostics and bot lifecycle requests.

## SourceMod extension API compatibility

The target SourceMod runtime currently reports a maximum extension API version
of 8. Build against AlliedModders' `1.12-dev` SDK branch, which declares API
version 8. Do not use the newer SDK `master` branch for this runtime: it
declares extension API version 11 and produces an extension the runtime
rejects as too new.

The CI workflow pins this SDK branch and checks the API constant before
compiling. If the runtime is upgraded, update the SDK branch and verify the
runtime's accepted API version before changing this pin.

## Build the extension

Requirements:

- Rust stable (rustup and cargo);
- CMake 3.20+;
- a C++17 toolchain;
- the AlliedModders SourceMod `1.12-dev` source checkout with its submodules.

From the repository root:

    git clone --branch 1.12-dev --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod"
    cmake --build build --config Release

If you already cloned the SourceMod SDK on another branch, switch the existing
checkout instead of cloning again:

    git -C deps/sourcemod fetch origin
    git -C deps/sourcemod checkout 1.12-dev
    git -C deps/sourcemod submodule update --init --recursive

On Windows PowerShell, the equivalent commands are:

    git -C "deps\sourcemod" fetch origin
    git -C "deps\sourcemod" checkout 1.12-dev
    git -C "deps\sourcemod" submodule update --init --recursive

After switching the SDK branch, force a clean rebuild so every extension
translation unit is compiled against the matching headers:

    cmake --build build --config Release --clean-first

The extension binary is emitted in the build directory as
tf2_rustbots.ext.so on Linux, tf2_rustbots.ext.dll on Windows, or
tf2_rustbots.ext.dylib on macOS. Build for the same operating-system and
CPU architecture as the TF2 server and its SourceMod installation.

## Install and smoke-test

1. On a 64-bit installation, copy the generated extension to
   tf/addons/sourcemod/extensions/x64/. (Use the architecture-specific
   directory matching the server.)
2. Compile scripting/tf2_rustbots_status.sp with SourceMod's spcomp.
3. Copy the resulting .smx to tf/addons/sourcemod/plugins/.
4. Start the server and verify the plugin prints the ABI version.

SourceMod should autoload the extension because the include declares it as a
required dependency. The extension logs successful Rust-context initialization,
native registration and shutdown.

The include file is needed when compiling the SourcePawn plugin, but it does
not need to be installed on the server to run an already-compiled .smx.

## Deliberate limitations

This milestone does **not** create fake clients, read TF2 entities, hook game
events, access the TF2 navmesh, or issue player commands. The Rust update
function still returns neutral actions. Runtime verification on an actual TF2
server—including extension load/unload, map transitions and clean shutdown—is
still required before moving on to bot lifecycle work.

The original SourcePawn-only
[SPawn Player Bots](https://github.com/iyzee671/spawn-bots) repository remains
untouched and is used only as a behavioral reference.
