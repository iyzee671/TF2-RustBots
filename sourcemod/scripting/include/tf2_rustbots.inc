#if defined _tf2_rustbots_included
    #endinput
#endif
#define _tf2_rustbots_included

public Extension __ext_tf2_rustbots =
{
    name = "TF2-RustBots",
    file = "tf2_rustbots.ext",
    autoload = 1,
    required = 1,
};

/** Returns whether the native Rust AI context was initialized successfully. */
native bool TF2RustBots_IsCoreReady();

/** Returns the C ABI version reported by the loaded Rust core. */
native int TF2RustBots_GetAbiVersion();

/** Registers an in-game fake client as a TF2-RustBots-managed bot. */
native bool TF2RustBots_RegisterBot(int client);

/** Removes a client from the managed-bot registry. Safe to call repeatedly. */
native bool TF2RustBots_UnregisterBot(int client);

/** Returns whether the given client is currently registered and still matches its connection serial. */
native bool TF2RustBots_IsBotRegistered(int client);

/** Returns the number of successful Rust command-pipeline updates for this bot. */
native int TF2RustBots_GetBotUpdateCount(int client);

/**
 * Collects the native player state and submits one immutable snapshot to Rust.
 *
 * The C++ extension uses the TF2 IPlayerInfo interface for team, health,
 * origin, alive state and last-command view angles. Velocity is estimated
 * from successive native origin samples. SourcePawn supplies the TF2-specific
 * player class plus the current server tick and game time.
 *
 * The current Rust core returns neutral actions; this native does not modify
 * the OnPlayerRunCmd command.
 *
 * @return SpawnAiStatus numeric value (0 means success).
 */
native int TF2RustBots_TickBot(
    int client,
    int classId,
    int serverTick,
    float gameTime);
