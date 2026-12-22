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
 * Submits one immutable player snapshot to the Rust core.
 *
 * The current Stage 3 core returns neutral actions. This native does not modify
 * the OnPlayerRunCmd command; non-neutral actions are rejected until command
 * application is implemented and tested in a later milestone.
 *
 * @return SpawnAiStatus numeric value (0 means success).
 */
native int TF2RustBots_ProcessBotCommand(
    int client,
    const float origin[3],
    const float velocity[3],
    const float eyeAngles[3],
    int team,
    int classId,
    int health,
    int maxHealth,
    bool alive,
    int serverTick,
    float gameTime);
