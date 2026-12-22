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
 * Returns the live player collision hull through TF2 IPlayerInfo.
 * mins and maxs are relative to the player's world-space origin.
 */
native bool TF2RustBots_GetBotHull(int client, float mins[3], float maxs[3]);

/**
 * Returns the extracted height change and traversal flags for one directed
 * navmesh edge. Positive height changes indicate an uphill transition.
 */
native bool TF2RustBots_GetNavConnectionInfo(
    int fromAreaId,
    int toAreaId,
    float &heightChange,
    int &flags,
    float portalCenter[3]);

#define TF2RB_NAV_CONNECTION_JUMP_UP (1 << 0)
#define TF2RB_NAV_CONNECTION_DROP_DOWN (1 << 1)
#define TF2RB_NAV_CONNECTION_UNTRAVERSABLE_UP (1 << 2)
#define TF2RB_NAV_CONNECTION_UNTRAVERSABLE_DROP (1 << 3)

/** Sets or replaces a managed bot's world-space movement destination. */
native bool TF2RustBots_SetBotGoal(int client, float goalX, float goalY, float goalZ);

/** Clears a managed bot's destination; the next command tick stops movement. */
native bool TF2RustBots_ClearBotGoal(int client);

/**
 * Chooses a random reachable nav-area centre and assigns it as the bot's goal.
 * If no area falls in the preferred distance band, the native may select any
 * other reachable area on the map.
 *
 * @param minDistance Preferred minimum horizontal distance from the bot.
 * @param maxDistance Preferred maximum horizontal distance from the bot.
 * @param randomSeed  Random seed supplied by the plugin.
 * @param gameTime    Current SourceMod game time, used to initialize nav data.
 * @param goalX       Receives the selected goal X coordinate.
 * @param goalY       Receives the selected goal Y coordinate.
 * @param goalZ       Receives the selected goal Z coordinate.
 *
 * @return True when a reachable nav-area centre was selected and assigned.
 */
native bool TF2RustBots_SetRandomBotGoal(
    int client,
    float minDistance,
    float maxDistance,
    int randomSeed,
    float gameTime,
    float &goalX,
    float &goalY,
    float &goalZ);

#define TF2RB_ACTION_SET_VIEW_ANGLES (1 << 0)
#define TF2RB_ACTION_SET_MOVEMENT (1 << 1)
#define TF2RB_DEBUG_NONE 0
#define TF2RB_DEBUG_MOVING 1
#define TF2RB_DEBUG_FAILED_LATCHED 2
#define TF2RB_DEBUG_GOAL_AREA_NOT_FOUND 3
#define TF2RB_DEBUG_CURRENT_AREA_NOT_FOUND 4
#define TF2RB_DEBUG_INITIAL_ROUTE_FAILED 5
#define TF2RB_DEBUG_REBUILD_ROUTE_FAILED 6
#define TF2RB_DEBUG_STEERING_TARGET_REBUILD_FAILED 7
#define TF2RB_DEBUG_STEERING_TARGET_MISSING 8
#define TF2RB_DEBUG_GOAL_REACHED 9
#define TF2RB_DEBUG_REACHED_HOLD 10
#define TF2RB_DEBUG_TARGET_AT_POSITION 11
#define TF2RB_DEBUG_STUCK_JUMP 12
#define TF2RB_DEBUG_STUCK_REPLANNED 13
#define TF2RB_DEBUG_NO_ALTERNATE_ROUTE 14

#define TF2RB_ACTION_SET_BUTTONS (1 << 2)

/**
 * Collects the native player state and submits one immutable snapshot to Rust.
 *
 * The C++ extension uses the TF2 IPlayerInfo interface for team, health,
 * origin, alive state and last-command view angles. Velocity is estimated
 * from successive native origin samples. SourcePawn supplies the TF2-specific
 * player class, grounded state, and current server tick/game time.
 *
 * Rust returns movement, view-angle and button actions through the output
 * references. SourcePawn applies only the fields marked in actionFlags.
 *
 * @param isGrounded Whether the bot currently has FL_ONGROUND.
 * @param useNavigationV2 Selects the experimental portal-based follower for
 *        this bot input. The default plugin setting leaves this disabled.
 * @param forwardMove Receives forward movement when SET_MOVEMENT is set.
 * @param sideMove Receives side movement when SET_MOVEMENT is set.
 * @param upMove Receives vertical movement when SET_MOVEMENT is set.
 * @param desiredYaw Receives view yaw when SET_VIEW_ANGLES is set.
 * @param movementYaw Receives the independent world-space movement heading.
 * @param buttonMask Receives command buttons to replace when SET_BUTTONS is set.
 * @param buttonValues Receives the desired values for masked command buttons.
 * @param actionFlags Receives SpawnAiAction.flags.
 *
 * @return SpawnAiStatus numeric value (0 means success).
 */
native int TF2RustBots_TickBot(
    int client,
    int classId,
    bool isGrounded,
    int serverTick,
    float gameTime,
    bool useNavigationV2,
    float &forwardMove,
    float &sideMove,
    float &upMove,
    float &desiredYaw,
    float &movementYaw,
    int &buttonMask,
    int &buttonValues,
    int &actionFlags,
    int &debugReason);

/**
 * Finds a route from a managed bot's current origin to a world-space goal.
 *
 * The native snaps both positions to the nearest Rust-owned nav-area
 * footprints, then performs bounded A*. It never changes player commands.
 *
 * @param client             Managed fake-client index used as the route start.
 * @param goalX              Goal world X coordinate.
 * @param goalY              Goal world Y coordinate.
 * @param goalZ              Goal world Z coordinate.
 * @param maxSnapDistance    Maximum distance for snapping either position.
 * @param maxExpansions      Maximum A* node expansions for this query.
 * @param pathAreaIds        Output array receiving ordered nav-area IDs.
 * @param pathCapacity       Number of cells in pathAreaIds.
 * @param pathCount          Receives the number of required/written area IDs.
 * @param startAreaId        Receives the resolved start area ID.
 * @param goalAreaId         Receives the resolved goal area ID.
 *
 * @return SpawnAiStatus numeric value (0 success, 3 output too small,
 *         6 no cached nav graph, 7 a position could not be snapped,
 *         8 no route, 9 expansion budget reached).
 */
native int TF2RustBots_FindPathFromBot(
    int client,
    float goalX,
    float goalY,
    float goalZ,
    float maxSnapDistance,
    int maxExpansions,
    int[] pathAreaIds,
    int pathCapacity,
    int &pathCount,
    int &startAreaId,
    int &goalAreaId);
