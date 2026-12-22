# SourceMod layer (planned)

The SourcePawn plugin remains the administrator-facing layer: commands,
ConVars, configuration, diagnostics and bot lifecycle requests.

The C++ SourceMod extension will register the natives that the SourcePawn
plugin consumes. It will own SourceMod/TF2 interfaces, collect player and
navmesh data on the game thread, call the Rust ABI once per AI frame, and apply
returned actions to fake clients.

The extension has deliberately not been stubbed with fake native functions in
this milestone. A SourcePawn plugin must not load against natives that do not
exist yet. The next integration milestone will start from AlliedModders'
official `extensions/public/sample_ext` SDK files and add the native API.

Reference: https://wiki.alliedmods.net/Writing_extensions
