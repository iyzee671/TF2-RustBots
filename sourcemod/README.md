# SourceMod integration

The SourceMod layer is split into two parts:

- The **C++ extension** owns the SourceMod lifecycle, validates managed clients,
  constructs ABI snapshots and owns the Rust context.
- The **SourcePawn plugin** owns admin commands and fake-client lifecycle,
  collects a temporary per-command snapshot and forwards it to the extension.

## SourceMod extension API compatibility

The target SourceMod runtime reports a maximum extension API version of 8.
Build against AlliedModders' 1.12-dev SDK branch, which declares API version
8. Do not use the newer SDK master branch for this runtime: it declares
extension API version 11 and produces an extension the runtime rejects.

## Build the extension

Requirements:

- Rust stable (rustup and cargo);
- CMake 3.20+;
- a C++17 toolchain;
- the AlliedModders SourceMod 1.12-dev source checkout with its submodules.

From the repository root:

    git clone --branch 1.12-dev --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod"
    cmake --build build --config Release

If you already cloned the SourceMod SDK on another branch:

    git -C deps/sourcemod fetch origin
    git -C deps/sourcemod checkout 1.12-dev
    git -C deps/sourcemod submodule update --init --recursive

On Windows PowerShell, quote the SDK path if the repository path contains
spaces:

    cmake -S native -B build -A x64 -DCMAKE_BUILD_TYPE=Release "-DSOURCEMOD_SDK=$PWD/deps/sourcemod"
    cmake --build build --config Release --clean-first

## Install

1. On a 64-bit Windows SourceMod installation, copy the extension to
   tf/addons/sourcemod/extensions/x64/tf2_rustbots.ext.dll.
2. Compile scripting/tf2_rustbots.sp and
   scripting/tf2_rustbots_status.sp with spcomp, using
   scripting/include as the include directory.
3. Copy both generated .smx files to tf/addons/sourcemod/plugins/.
4. Restart TF2 and check sm exts list and sm plugins list.

The tf2_rustbots.inc file is needed to compile the plugins, but it does not
need to be installed on the game server when the .smx files are already
compiled.

## Stage 3 commands

In the TF2 server console:

    sm_rustbots_add
    sm_rustbots_status
    sm_rustbots_remove

sm_rustbots_add creates one managed RED Scout fake client. An optional first
argument supplies its name. The plugin configures the client on the next frame,
respawns it, registers it with the native extension and begins collecting a
snapshot on OnPlayerRunCmd.

sm_rustbots_status lists managed clients and their successful Rust update
counts. The count should increase while the bot is receiving commands.

sm_rustbots_remove unregisters and kicks only bots created by this plugin.
Those same owned bots are cleaned up on plugin unload and map end. Disconnects
are also removed from the C++ registry.

## Safety boundary

Stage 3 is a read-only command pipeline. Rust returns an action with
flags == 0; C++ verifies that output and SourcePawn returns
Plugin_Continue. No buttons, movement, weapon selection or view angles are
modified. A non-neutral action is rejected rather than silently applied.
Real command application will be implemented and tested separately.

The original SourcePawn-only
[SPawn Player Bots](https://github.com/iyzee671/spawn-bots) repository remains
untouched and is used only as a behavioral reference.
