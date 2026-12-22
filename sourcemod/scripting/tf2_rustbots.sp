#include <sourcemod>
#include <sdktools>
#include <sdktools_tempents_stocks>
#include <tf2>
#include <tf2_stocks>
#include <tf2_rustbots>

#define TF2RB_MAX_MANAGED_BOTS 64
#define TF2RB_DEFAULT_TEAM TFTeam_Red
#define TF2RB_DEFAULT_CLASS TFClass_Scout

public Plugin myinfo =
{
    name = "TF2-RustBots",
    author = "iyzee671",
    description = "Rust navmesh path-following TF2 bot framework",
    version = "0.27.0",
    url = "https://github.com/iyzee671/TF2-RustBots"
};

bool g_ManagedBot[MAXPLAYERS + 1];
int g_ManagedUserId[MAXPLAYERS + 1];
bool g_PendingBot[MAXPLAYERS + 1];
int g_PendingUserId[MAXPLAYERS + 1];
int g_LastReportedStatus[MAXPLAYERS + 1];
int g_NextBotNumber = 1;

ConVar g_hAutoWander;
ConVar g_hLocalAvoidance;
ConVar g_hVisualizePaths;
ConVar g_hDebugDiagnostics;
ConVar g_hNavigationV2;
ConVar g_hAutoCapturePoint;
int g_PathBeamSprite = 0;
float g_DiagnosticNextPrint[MAXPLAYERS + 1];
float g_DiagnosticPreviousOrigin[MAXPLAYERS + 1][3];
bool g_DiagnosticHasPreviousOrigin[MAXPLAYERS + 1];
float g_LocalSteeringLastCheck[MAXPLAYERS + 1];
float g_LocalSteeringLastUpdateTime[MAXPLAYERS + 1];
float g_LocalSteeringYawOffset[MAXPLAYERS + 1];
float g_LocalSteeringTargetYawOffset[MAXPLAYERS + 1];
int g_LocalSteeringState[MAXPLAYERS + 1];
bool g_WanderGoalActive[MAXPLAYERS + 1];
bool g_WanderManualOverride[MAXPLAYERS + 1];
bool g_BotGoalActive[MAXPLAYERS + 1];
float g_BotGoal[MAXPLAYERS + 1][3];
bool g_ManualGoalOverride[MAXPLAYERS + 1];
bool g_ObjectiveGoalActive[MAXPLAYERS + 1];
int g_ObjectivePointEntity[MAXPLAYERS + 1];
bool g_ObjectiveFailureLogged[MAXPLAYERS + 1];
float g_WanderGoal[MAXPLAYERS + 1][3];
float g_WanderLastOrigin[MAXPLAYERS + 1][3];
float g_WanderLastProgressTime[MAXPLAYERS + 1];

#define TF2RB_OBJECTIVE_UPDATE_INTERVAL 1.0
#define TF2RB_OBJECTIVE_GOAL_EPSILON 32.0

#define TF2RB_WANDER_MIN_DISTANCE 384.0
#define TF2RB_WANDER_MAX_DISTANCE 4096.0
#define TF2RB_WANDER_REACHED_DISTANCE 96.0
#define TF2RB_WANDER_PROGRESS_DISTANCE 48.0
#define TF2RB_WANDER_STUCK_TIMEOUT 12.0

#define TF2RB_PATH_VISUALIZE_INTERVAL 0.5
#define TF2RB_PATH_VISUALIZE_BEAM_LIFE 0.65
#define TF2RB_PATH_VISUALIZE_BEAM_WIDTH 2.5
#define TF2RB_PATH_VISUALIZE_MAX_BOTS 4
#define TF2RB_PATH_VISUALIZE_MAX_EDGES 32

public void OnPluginStart()
{
    if (!TF2RustBots_IsCoreReady())
    {
        SetFailState("TF2-RustBots native core is not ready.");
    }

    RegAdminCmd("sm_rustbots_add", Command_AddBot, ADMFLAG_GENERIC,
        "Creates one managed TF2-RustBots fake client.");
    RegAdminCmd("sm_rustbots_remove", Command_RemoveBots, ADMFLAG_GENERIC,
        "Removes all TF2-RustBots-managed fake clients.");
    RegAdminCmd("sm_rustbots_status", Command_BotStatus, ADMFLAG_GENERIC,
        "Displays managed fake clients and Rust update counts.");
    RegAdminCmd("sm_rustbots_path", Command_FindPath, ADMFLAG_GENERIC,
        "Prints a read-only navmesh route from a managed bot to a world position.");
    RegAdminCmd("sm_rustbots_goto", Command_Goto, ADMFLAG_GENERIC,
        "Sends a managed bot along the navmesh to a world-space destination.");
    RegAdminCmd("sm_rustbots_stop", Command_Stop, ADMFLAG_GENERIC,
        "Clears a managed bot's destination and stops it.");

    g_hAutoWander = CreateConVar(
        "sm_rustbots_wander",
        "0",
        "When enabled, managed bots automatically travel to random reachable navmesh areas.",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    HookConVarChange(g_hAutoWander, OnAutoWanderChanged);
    g_hLocalAvoidance = CreateConVar(
        "sm_rustbots_local_avoidance",
        "1",
        "Enable local steering; ignores team-gated spawn visualizers and touch-openable doors.",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    g_hVisualizePaths = CreateConVar(
        "sm_rustbots_visualize_paths",
        "0",
        "Draw navmesh route previews with colored beams (max 4 bots, 32 edges each).",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    g_hDebugDiagnostics = CreateConVar(
        "sm_rustbots_debug",
        "0",
        "Log read-only bot movement diagnostics once per second (commands, velocity, displacement and local steering).",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    g_hNavigationV2 = CreateConVar(
        "sm_rustbots_navigation_v2",
        "1",
        "Use the Rust Navigation V2 portal follower for all managed bots (default on; set to 0 for the V1 fallback).",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    HookConVarChange(g_hNavigationV2, OnNavigationV2Changed);
    g_hAutoCapturePoint = CreateConVar(
        "sm_rustbots_capture_point",
        "0",
        "When enabled, managed bots automatically move toward the nearest unlocked TF2 control point.",
        FCVAR_NOTIFY,
        true,
        0.0,
        true,
        1.0);
    HookConVarChange(g_hAutoCapturePoint, OnCapturePointChanged);

    CreateTimer(1.0, Timer_AutoWander, _, TIMER_REPEAT);
    CreateTimer(TF2RB_OBJECTIVE_UPDATE_INTERVAL, Timer_AutoCapturePoint, _, TIMER_REPEAT);
    CreateTimer(TF2RB_PATH_VISUALIZE_INTERVAL, Timer_VisualizeBotPaths, _, TIMER_REPEAT);

    PrintToServer(
        "[TF2-RustBots] Stage 4Q ready; ABI %d. Use sm_rustbots_add, sm_rustbots_capture_point, sm_rustbots_goto or sm_rustbots_wander. Navigation V2 is enabled by default; set sm_rustbots_navigation_v2 0 for V1.",
        TF2RustBots_GetAbiVersion());
}

public void OnMapStart()
{
    PrecachePathBeamSprite();
}

void PrecachePathBeamSprite()
{
    g_PathBeamSprite = PrecacheModel("materials/sprites/laserbeam.vmt", true);
    if (g_PathBeamSprite <= 0)
    {
        LogError("[TF2-RustBots] Could not precache laserbeam sprite; path visualization is unavailable.");
    }
}

public void OnPluginEnd()
{
    CleanupAllOwnedBots(true);
}

public void OnMapEnd()
{
    CleanupAllOwnedBots(true);
}

public void OnClientDisconnect(int client)
{
    if (client <= 0 || client > MaxClients)
    {
        return;
    }

    if (g_ManagedBot[client])
    {
        TF2RustBots_UnregisterBot(client);
    }

    ClearBotState(client);
}

public Action Command_AddBot(int client, int args)
{
    if (CountOwnedBots() >= TF2RB_MAX_MANAGED_BOTS)
    {
        ReplyToCommand(client, "[TF2-RustBots] Managed bot limit (%d) reached.",
            TF2RB_MAX_MANAGED_BOTS);
        return Plugin_Handled;
    }

    char botName[64];
    if (args >= 1)
    {
        GetCmdArg(1, botName, sizeof(botName));
    }
    else
    {
        Format(botName, sizeof(botName), "RustBot_%02d", g_NextBotNumber++);
    }

    int bot = CreateFakeClient(botName);
    if (bot == 0)
    {
        ReplyToCommand(client, "[TF2-RustBots] CreateFakeClient failed.");
        return Plugin_Handled;
    }

    int userId = GetClientUserId(bot);
    if (userId <= 0)
    {
        KickClient(bot, "TF2-RustBots could not obtain a client userid.");
        ReplyToCommand(client, "[TF2-RustBots] Fake client was created without a valid userid.");
        return Plugin_Handled;
    }

    g_PendingBot[bot] = true;
    g_PendingUserId[bot] = userId;
    RequestFrame(Frame_InitializeBot, userId);

    ReplyToCommand(client,
        "[TF2-RustBots] Created fake client %N (#%d); initializing next frame.",
        bot, bot);
    return Plugin_Handled;
}

public void Frame_InitializeBot(any userId)
{
    int bot = GetClientOfUserId(userId);
    if (bot <= 0)
    {
        return;
    }

    if (!g_PendingBot[bot] || g_PendingUserId[bot] != userId)
    {
        return;
    }

    if (!IsClientInGame(bot) || !IsFakeClient(bot))
    {
        ClearBotState(bot);
        if (IsClientConnected(bot) && IsFakeClient(bot))
        {
            KickClient(bot, "TF2-RustBots could not initialize this fake client.");
        }
        return;
    }

    ChangeClientTeam(bot, TF2RB_DEFAULT_TEAM);
    TF2_SetPlayerClass(bot, TF2RB_DEFAULT_CLASS, false, true);
    TF2_RespawnPlayer(bot);

    if (!TF2RustBots_RegisterBot(bot))
    {
        LogError("[TF2-RustBots] Could not register fake client %N (#%d).",
            bot, bot);
        ClearBotState(bot);
        KickClient(bot, "TF2-RustBots failed to register this bot.");
        return;
    }

    g_PendingBot[bot] = false;
    g_PendingUserId[bot] = 0;
    g_ManagedBot[bot] = true;
    g_ManagedUserId[bot] = userId;
    g_LastReportedStatus[bot] = 0;
    g_WanderGoalActive[bot] = false;
    g_WanderManualOverride[bot] = false;
    g_BotGoalActive[bot] = false;
    g_ManualGoalOverride[bot] = false;
    g_ObjectiveGoalActive[bot] = false;
    g_ObjectivePointEntity[bot] = -1;
    g_ObjectiveFailureLogged[bot] = false;

    PrintToServer(
        "[TF2-RustBots] Managed bot ready: %N (client %d, userid %d).",
        bot, bot, userId);
}

public Action Command_RemoveBots(int client, int args)
{
    int removed = CleanupAllOwnedBots(true);
    ReplyToCommand(client, "[TF2-RustBots] Removed %d owned bot(s).", removed);
    return Plugin_Handled;
}

public Action Command_BotStatus(int client, int args)
{
    int count = 0;
    int pending = 0;

    ReplyToCommand(client, "[TF2-RustBots] Core ready: %s; ABI: %d",
        TF2RustBots_IsCoreReady() ? "yes" : "no",
        TF2RustBots_GetAbiVersion());

    for (int bot = 1; bot <= MaxClients; bot++)
    {
        if (g_PendingBot[bot])
        {
            pending++;
            ReplyToCommand(client,
                "[TF2-RustBots] Client %d | userid %d | initialization pending",
                bot, g_PendingUserId[bot]);
            continue;
        }

        if (!IsTrackedBotCurrent(bot))
        {
            continue;
        }

        count++;
        ReplyToCommand(client,
            "[TF2-RustBots] %N | client %d | userid %d | Rust updates %d",
            bot, bot, g_ManagedUserId[bot],
            TF2RustBots_GetBotUpdateCount(bot));
    }

    ReplyToCommand(client,
        "[TF2-RustBots] Managed bots: %d; pending initialization: %d",
        count, pending);
    return Plugin_Handled;
}

public Action Command_FindPath(int client, int args)
{
    if (args != 4)
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Usage: sm_rustbots_path <bot_client> <goal_x> <goal_y> <goal_z>");
        return Plugin_Handled;
    }

    char arg[32];
    GetCmdArg(1, arg, sizeof(arg));
    int bot = StringToInt(arg);
    if (!IsTrackedBotCurrent(bot))
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Client %d is not a currently managed bot.", bot);
        return Plugin_Handled;
    }

    float goal[3];
    for (int axis = 0; axis < 3; axis++)
    {
        GetCmdArg(axis + 2, arg, sizeof(arg));
        goal[axis] = StringToFloat(arg);
    }

    // Diagnostic-only query limits. Route results are printed, never applied
    // to OnPlayerRunCmd. The fixed path buffer is intentionally bounded.
    int pathAreaIds[512];
    int pathCount = 0;
    int startAreaId = 0;
    int goalAreaId = 0;
    int status = TF2RustBots_FindPathFromBot(
        bot,
        goal[0], goal[1], goal[2],
        512.0,
        8192,
        pathAreaIds,
        sizeof(pathAreaIds),
        pathCount,
        startAreaId,
        goalAreaId);

    if (status == 0)
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Route for %N: area %d -> %d (%d areas).",
            bot, startAreaId, goalAreaId, pathCount);

        for (int offset = 0; offset < pathCount; offset += 12)
        {
            char line[256];
            char piece[24];
            Format(line, sizeof(line), "[TF2-RustBots]   ");
            int limit = offset + 12;
            if (limit > pathCount)
            {
                limit = pathCount;
            }

            for (int index = offset; index < limit; index++)
            {
                Format(piece, sizeof(piece), "%s%d",
                    index == offset ? "" : " -> ", pathAreaIds[index]);
                StrCat(line, sizeof(line), piece);
            }
            ReplyToCommand(client, "%s", line);
        }

        // Report the exact directed portal classification used by Rust A*.
        // This lets us distinguish a bad graph edge from failed movement.
        for (int index = 0; index + 1 < pathCount; index++)
        {
            float heightChange = 0.0;
            int edgeFlags = 0;
            float portalCenter[3];
            if (!TF2RustBots_GetNavConnectionInfo(
                pathAreaIds[index],
                pathAreaIds[index + 1],
                heightChange,
                edgeFlags,
                portalCenter))
            {
                continue;
            }

            char traversal[32];
            if ((edgeFlags & TF2RB_NAV_CONNECTION_UNTRAVERSABLE_UP) != 0)
            {
                strcopy(traversal, sizeof(traversal), "UNREACHABLE_UP");
            }
            else if ((edgeFlags & TF2RB_NAV_CONNECTION_UNTRAVERSABLE_DROP) != 0)
            {
                strcopy(traversal, sizeof(traversal), "UNREACHABLE_DROP");
            }
            else if ((edgeFlags & TF2RB_NAV_CONNECTION_DROP_DOWN) != 0)
            {
                strcopy(traversal, sizeof(traversal), "DROP_DOWN");
            }
            else if ((edgeFlags & TF2RB_NAV_CONNECTION_JUMP_UP) != 0)
            {
                strcopy(traversal, sizeof(traversal), "JUMP_UP");
            }
            else
            {
                strcopy(traversal, sizeof(traversal), "WALK");
            }

            ReplyToCommand(client,
                "[TF2-RustBots]   edge %d -> %d: deltaZ=%.1f (%s, flags=%d)",
                pathAreaIds[index],
                pathAreaIds[index + 1],
                heightChange,
                traversal,
                edgeFlags);
        }
        return Plugin_Handled;
    }

    switch (status)
    {
        case 3:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] Route needs %d areas; diagnostic buffer holds %d.",
                pathCount, sizeof(pathAreaIds));
        }
        case 6:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] Rust has no nav graph for the current map yet.");
        }
        case 7:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] Start or goal position is more than 512 units from navmesh.");
        }
        case 8:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] No route connects the resolved start and goal areas.");
        }
        case 9:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] A* reached its 8192-expansion budget.");
        }
        default:
        {
            ReplyToCommand(client,
                "[TF2-RustBots] Route query failed with status %d.", status);
        }
    }

    return Plugin_Handled;
}

public Action Command_Goto(int client, int args)
{
    if (args != 4)
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Usage: sm_rustbots_goto <bot_client> <goal_x> <goal_y> <goal_z>");
        return Plugin_Handled;
    }

    char arg[32];
    GetCmdArg(1, arg, sizeof(arg));
    int bot = StringToInt(arg);
    if (!IsTrackedBotCurrent(bot))
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Client %d is not a currently managed bot.", bot);
        return Plugin_Handled;
    }

    float goal[3];
    for (int axis = 0; axis < 3; axis++)
    {
        GetCmdArg(axis + 2, arg, sizeof(arg));
        if (!StringToFloatEx(arg, goal[axis]))
        {
            ReplyToCommand(client,
                "[TF2-RustBots] Invalid coordinate: %s", arg);
            return Plugin_Handled;
        }
    }

    if (!TF2RustBots_SetBotGoal(bot, goal[0], goal[1], goal[2]))
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Could not assign a destination to client %d.", bot);
        return Plugin_Handled;
    }

    g_WanderManualOverride[bot] = true;
    g_WanderGoalActive[bot] = false;
    g_BotGoalActive[bot] = true;
    g_ManualGoalOverride[bot] = true;
    g_ObjectiveGoalActive[bot] = false;
    g_ObjectivePointEntity[bot] = -1;
    for (int axis = 0; axis < 3; axis++)
    {
        g_BotGoal[bot][axis] = goal[axis];
    }

    ReplyToCommand(client,
        "[TF2-RustBots] Destination set for %N: (%.1f, %.1f, %.1f).",
        bot, goal[0], goal[1], goal[2]);
    return Plugin_Handled;
}

public Action Command_Stop(int client, int args)
{
    if (args != 1)
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Usage: sm_rustbots_stop <bot_client>");
        return Plugin_Handled;
    }

    char arg[32];
    GetCmdArg(1, arg, sizeof(arg));
    int bot = StringToInt(arg);
    if (!IsTrackedBotCurrent(bot))
    {
        ReplyToCommand(client,
            "[TF2-RustBots] Client %d is not a currently managed bot.", bot);
        return Plugin_Handled;
    }

    TF2RustBots_ClearBotGoal(bot);
    g_WanderManualOverride[bot] = true;
    g_WanderGoalActive[bot] = false;
    g_BotGoalActive[bot] = false;
    g_ManualGoalOverride[bot] = true;
    g_ObjectiveGoalActive[bot] = false;
    g_ObjectivePointEntity[bot] = -1;
    ReplyToCommand(client,
        "[TF2-RustBots] Cleared destination for %N; movement will stop on its next command tick.",
        bot);
    return Plugin_Handled;
}

public Action OnPlayerRunCmd(
    int client,
    int &buttons,
    int &impulse,
    float commandMove[3],
    float commandAngles[3],
    int &weapon,
    int &subtype,
    int &cmdnum,
    int &tickcount,
    int &seed,
    int mouse[2])
{
    if (!IsTrackedBotCurrent(client))
    {
        return Plugin_Continue;
    }

    // The extension reads the native IPlayerInfo snapshot. SourcePawn supplies
    // TF2's class ID, grounded state and command tick/time context.
    bool isGrounded = (GetEntityFlags(client) & FL_ONGROUND) != 0;
    float forwardMove = 0.0;
    float sideMove = 0.0;
    float upMove = 0.0;
    float desiredYaw = 0.0;
    int buttonMask = 0;
    int buttonValues = 0;
    int actionFlags = 0;
    int debugReason = TF2RB_DEBUG_NONE;

    int status = TF2RustBots_TickBot(
        client,
        view_as<int>(TF2_GetPlayerClass(client)),
        isGrounded,
        GetGameTickCount(),
        GetGameTime(),
        g_hNavigationV2 != null && g_hNavigationV2.BoolValue,
        forwardMove,
        sideMove,
        upMove,
        desiredYaw,
        buttonMask,
        buttonValues,
        actionFlags,
        debugReason);

    if (status == 0)
    {
        if ((actionFlags & TF2RB_ACTION_SET_VIEW_ANGLES) != 0)
        {
            commandAngles[1] = desiredYaw;
        }

        if ((actionFlags & TF2RB_ACTION_SET_MOVEMENT) != 0)
        {
            commandMove[0] = forwardMove;
            commandMove[1] = sideMove;
            commandMove[2] = upMove;

            // Rust still owns the navmesh route and desired heading. This
            // short-range hull sweep only biases that heading when the actual
            // player collision hull cannot safely follow it.
            if ((actionFlags & TF2RB_ACTION_SET_VIEW_ANGLES) != 0
                && forwardMove > 0.0
                && (buttonValues & IN_JUMP) == 0)
            {
                ApplyLocalHullSteering(client, desiredYaw, commandAngles[1], commandMove[0]);
            }
            else if (forwardMove <= 0.0)
            {
                ResetLocalSteering(client);
            }
        }
        else
        {
            ResetLocalSteering(client);
        }

        if ((actionFlags & TF2RB_ACTION_SET_BUTTONS) != 0)
        {
            buttons = (buttons & ~buttonMask) | (buttonValues & buttonMask);
        }
    }
    else
    {
        // Fail closed: never let a stale movement command continue after a
        // failed AI update for a managed bot.
        commandMove[0] = 0.0;
        commandMove[1] = 0.0;
        commandMove[2] = 0.0;
    }

    if (status != 0 && g_LastReportedStatus[client] != status)
    {
        LogError(
            "[TF2-RustBots] Rust command pipeline failed for client %d (userid %d): status %d.",
            client, g_ManagedUserId[client], status);
        g_LastReportedStatus[client] = status;
    }
    else if (status == 0)
    {
        g_LastReportedStatus[client] = 0;
    }

    // Diagnostic output is strictly observational: it records Rust's action,
    // the final SourcePawn command after local steering, and actual engine
    // velocity/displacement. It never changes the bot's movement.
    MaybePrintBotDiagnostics(
        client,
        status,
        isGrounded,
        forwardMove,
        sideMove,
        upMove,
        desiredYaw,
        actionFlags,
        buttonMask,
        buttonValues,
        buttons,
        debugReason,
        commandMove,
        commandAngles);

    // Rust applies the navmesh plan and jump pulses. The command hook adds
    // only a throttled hull-trace correction for immediate collision safety.
    return Plugin_Continue;
}

void GetDiagnosticReasonName(int reason, char[] buffer, int maxLength)
{
    switch (reason)
    {
        case TF2RB_DEBUG_MOVING: strcopy(buffer, maxLength, "MOVING");
        case TF2RB_DEBUG_FAILED_LATCHED: strcopy(buffer, maxLength, "FAILED_LATCHED");
        case TF2RB_DEBUG_GOAL_AREA_NOT_FOUND: strcopy(buffer, maxLength, "GOAL_AREA_NOT_FOUND");
        case TF2RB_DEBUG_CURRENT_AREA_NOT_FOUND: strcopy(buffer, maxLength, "CURRENT_AREA_NOT_FOUND");
        case TF2RB_DEBUG_INITIAL_ROUTE_FAILED: strcopy(buffer, maxLength, "INITIAL_ROUTE_FAILED");
        case TF2RB_DEBUG_REBUILD_ROUTE_FAILED: strcopy(buffer, maxLength, "REBUILD_ROUTE_FAILED");
        case TF2RB_DEBUG_STEERING_TARGET_REBUILD_FAILED: strcopy(buffer, maxLength, "TARGET_REBUILD_FAILED");
        case TF2RB_DEBUG_STEERING_TARGET_MISSING: strcopy(buffer, maxLength, "TARGET_MISSING");
        case TF2RB_DEBUG_GOAL_REACHED: strcopy(buffer, maxLength, "GOAL_REACHED");
        case TF2RB_DEBUG_REACHED_HOLD: strcopy(buffer, maxLength, "REACHED_HOLD");
        case TF2RB_DEBUG_TARGET_AT_POSITION: strcopy(buffer, maxLength, "TARGET_AT_POSITION");
        case TF2RB_DEBUG_STUCK_JUMP: strcopy(buffer, maxLength, "STUCK_JUMP");
        case TF2RB_DEBUG_STUCK_REPLANNED: strcopy(buffer, maxLength, "STUCK_REPLANNED");
        case TF2RB_DEBUG_NO_ALTERNATE_ROUTE: strcopy(buffer, maxLength, "NO_ALTERNATE_ROUTE");
        default: strcopy(buffer, maxLength, "NONE");
    }
}

void MaybePrintBotDiagnostics(
    int client,
    int status,
    bool isGrounded,
    float rustForward,
    float rustSide,
    float rustUp,
    float rustYaw,
    int actionFlags,
    int buttonMask,
    int buttonValues,
    int appliedButtons,
    int debugReason,
    const float commandMove[3],
    const float commandAngles[3])
{
    if (g_hDebugDiagnostics == null || !g_hDebugDiagnostics.BoolValue)
    {
        return;
    }

    float now = GetGameTime();
    if (now < g_DiagnosticNextPrint[client])
    {
        return;
    }
    g_DiagnosticNextPrint[client] = now + 1.0;

    float origin[3];
    float velocity[3];
    GetClientAbsOrigin(client, origin);
    GetEntPropVector(client, Prop_Data, "m_vecVelocity", velocity);

    float speed2D = SquareRoot(
        velocity[0] * velocity[0] + velocity[1] * velocity[1]);
    bool hasPreviousOrigin = g_DiagnosticHasPreviousOrigin[client];
    float displacement2D = 0.0;
    if (hasPreviousOrigin)
    {
        float dx = origin[0] - g_DiagnosticPreviousOrigin[client][0];
        float dy = origin[1] - g_DiagnosticPreviousOrigin[client][1];
        displacement2D = SquareRoot(dx * dx + dy * dy);
    }

    for (int axis = 0; axis < 3; axis++)
    {
        g_DiagnosticPreviousOrigin[client][axis] = origin[axis];
    }
    g_DiagnosticHasPreviousOrigin[client] = true;

    char state[32];
    char reasonName[40];
    GetDiagnosticReasonName(debugReason, reasonName, sizeof(reasonName));

    if (!hasPreviousOrigin)
    {
        strcopy(state, sizeof(state), "BASELINE");
    }
    else if (status != 0)
    {
        strcopy(state, sizeof(state), "NATIVE_ERROR");
    }
    else if ((actionFlags & TF2RB_ACTION_SET_MOVEMENT) == 0)
    {
        strcopy(state, sizeof(state), "AI_NO_MOVE_ACTION");
    }
    else if (FloatAbs(commandMove[0]) < 1.0
        && FloatAbs(commandMove[1]) < 1.0)
    {
        strcopy(state, sizeof(state), "ZERO_MOVE_COMMAND");
    }
    else if (speed2D < 8.0 && displacement2D < 8.0)
    {
        strcopy(state, sizeof(state), "COMMAND_NO_MOTION");
    }
    else if (displacement2D < 8.0 && speed2D >= 8.0)
    {
        strcopy(state, sizeof(state), "MOVING_NO_PROGRESS");
    }
    else
    {
        strcopy(state, sizeof(state), "MOVING");
    }

    float goalX = 0.0;
    float goalY = 0.0;
    float goalZ = 0.0;
    if (g_BotGoalActive[client])
    {
        goalX = g_BotGoal[client][0];
        goalY = g_BotGoal[client][1];
        goalZ = g_BotGoal[client][2];
    }

    PrintToServer(
        "[TF2-RustBots][DIAG] bot=%d state=%s reason=%s(%d) status=%d grounded=%d pos=(%.0f %.0f %.0f) vel=(%.1f %.1f %.1f) speed2d=%.1f moved1s=%.1f rustMove=(%.1f %.1f %.1f) finalMove=(%.1f %.1f %.1f) yaw=(rust %.1f final %.1f) local=(%d %.1f) actions=%d jump=(mask %d values %d applied %d) goal=(%.0f %.0f %.0f)",
        client,
        state,
        reasonName,
        debugReason,
        status,
        isGrounded ? 1 : 0,
        origin[0], origin[1], origin[2],
        velocity[0], velocity[1], velocity[2],
        speed2D,
        displacement2D,
        rustForward, rustSide, rustUp,
        commandMove[0], commandMove[1], commandMove[2],
        rustYaw, commandAngles[1],
        g_LocalSteeringState[client],
        g_LocalSteeringYawOffset[client],
        actionFlags,
        buttonMask,
        buttonValues,
        appliedButtons,
        goalX, goalY, goalZ);
}

bool IsTrackedBotCurrent(int client)
{
    if (client <= 0 || client > MaxClients || !g_ManagedBot[client])
    {
        return false;
    }

    if (!IsClientInGame(client)
        || !IsFakeClient(client)
        || GetClientUserId(client) != g_ManagedUserId[client]
        || !TF2RustBots_IsBotRegistered(client))
    {
        return false;
    }

    return true;
}

int CountOwnedBots()
{
    int count = 0;
    for (int client = 1; client <= MaxClients; client++)
    {
        if (g_ManagedBot[client] || g_PendingBot[client])
        {
            count++;
        }
    }
    return count;
}

int CleanupAllOwnedBots(bool kickClients)
{
    int removed = 0;

    for (int client = 1; client <= MaxClients; client++)
    {
        if (!g_ManagedBot[client] && !g_PendingBot[client])
        {
            continue;
        }

        int userId = g_ManagedBot[client]
            ? g_ManagedUserId[client]
            : g_PendingUserId[client];
        int currentClient = GetClientOfUserId(userId);

        if (g_ManagedBot[client])
        {
            TF2RustBots_UnregisterBot(client);
        }

        bool shouldKick = kickClients
            && currentClient == client
            && IsClientConnected(client)
            && IsFakeClient(client);

        ClearBotState(client);
        removed++;

        if (shouldKick)
        {
            KickClient(client, "TF2-RustBots lifecycle cleanup.");
        }
    }

    return removed;
}


public Action Timer_VisualizeBotPaths(Handle timer)
{
    if (g_hVisualizePaths == null
        || !g_hVisualizePaths.BoolValue
        || g_PathBeamSprite <= 0)
    {
        return Plugin_Continue;
    }

    int visualizedBots = 0;
    for (int bot = 1; bot <= MaxClients; bot++)
    {
        if (!IsTrackedBotCurrent(bot) || !g_BotGoalActive[bot])
        {
            continue;
        }

        if (visualizedBots >= TF2RB_PATH_VISUALIZE_MAX_BOTS)
        {
            break;
        }
        visualizedBots++;

        VisualizeOneBotPath(bot);
    }

    return Plugin_Continue;
}

void VisualizeOneBotPath(int bot)
{
    int pathAreaIds[512];
    int pathCount = 0;
    int startAreaId = 0;
    int goalAreaId = 0;
    int status = TF2RustBots_FindPathFromBot(
        bot,
        g_BotGoal[bot][0],
        g_BotGoal[bot][1],
        g_BotGoal[bot][2],
        512.0,
        8192,
        pathAreaIds,
        sizeof(pathAreaIds),
        pathCount,
        startAreaId,
        goalAreaId);

    if (status != 0 || pathCount <= 0)
    {
        return;
    }

    float segmentStart[3];
    GetClientAbsOrigin(bot, segmentStart);

    int walkColor[4] = {70, 220, 110, 255};
    int jumpColor[4] = {255, 190, 55, 255};
    int dropColor[4] = {65, 185, 255, 255};
    int goalColor[4] = {255, 255, 255, 255};

    int edgeCount = pathCount - 1;
    int edgesToDraw = edgeCount;
    if (edgesToDraw > TF2RB_PATH_VISUALIZE_MAX_EDGES)
    {
        edgesToDraw = TF2RB_PATH_VISUALIZE_MAX_EDGES;
    }

    for (int index = 0; index < edgesToDraw; index++)
    {
        float heightChange = 0.0;
        int edgeFlags = 0;
        float portalCenter[3];
        if (!TF2RustBots_GetNavConnectionInfo(
            pathAreaIds[index],
            pathAreaIds[index + 1],
            heightChange,
            edgeFlags,
            portalCenter))
        {
            return;
        }

        if ((edgeFlags & TF2RB_NAV_CONNECTION_DROP_DOWN) != 0)
        {
            DrawPathBeam(segmentStart, portalCenter, dropColor);
        }
        else if ((edgeFlags & TF2RB_NAV_CONNECTION_JUMP_UP) != 0)
        {
            DrawPathBeam(segmentStart, portalCenter, jumpColor);
        }
        else
        {
            DrawPathBeam(segmentStart, portalCenter, walkColor);
        }

        segmentStart[0] = portalCenter[0];
        segmentStart[1] = portalCenter[1];
        segmentStart[2] = portalCenter[2];
    }

    if (edgesToDraw == edgeCount)
    {
        DrawPathBeam(segmentStart, g_BotGoal[bot], goalColor);
    }
}

void DrawPathBeam(const float start[3], const float end[3], const int color[4])
{
    float dx = end[0] - start[0];
    float dy = end[1] - start[1];
    float dz = end[2] - start[2];
    if (dx * dx + dy * dy + dz * dz < 4.0)
    {
        return;
    }

    TE_SetupBeamPoints(
        start,
        end,
        g_PathBeamSprite,
        0,
        0,
        0,
        TF2RB_PATH_VISUALIZE_BEAM_LIFE,
        TF2RB_PATH_VISUALIZE_BEAM_WIDTH,
        TF2RB_PATH_VISUALIZE_BEAM_WIDTH,
        0,
        0.0,
        color,
        0);
    TE_SendToAll();
}

#define TF2RB_LOCAL_AVOIDANCE_INTERVAL 0.12
#define TF2RB_LOCAL_AVOIDANCE_DISTANCE 64.0
#define TF2RB_LOCAL_AVOIDANCE_MIN_CLEARANCE 0.92
#define TF2RB_LOCAL_AVOIDANCE_DIRECT_CLEAR 0.92
#define TF2RB_LOCAL_AVOIDANCE_STEP_HEIGHT 18.0
#define TF2RB_LOCAL_AVOIDANCE_SPEED_SCALE 0.75
#define TF2RB_LOCAL_AVOIDANCE_OFFSET_TURN_RATE 300.0

void ResetLocalSteering(int client)
{
    if (client <= 0 || client > MaxClients)
    {
        return;
    }

    g_LocalSteeringLastCheck[client] = 0.0;
    g_LocalSteeringLastUpdateTime[client] = 0.0;
    g_LocalSteeringYawOffset[client] = 0.0;
    g_LocalSteeringTargetYawOffset[client] = 0.0;
    g_LocalSteeringState[client] = 0;
}

void ApplyLocalHullSteering(int client, float desiredYaw, float &commandYaw, float &forwardMove)
{
    commandYaw = desiredYaw;
    if (g_hLocalAvoidance == null || !g_hLocalAvoidance.BoolValue)
    {
        ResetLocalSteering(client);
        return;
    }

    float now = GetGameTime();
    float deltaTime = 1.0 / 66.0;
    if (g_LocalSteeringLastUpdateTime[client] > 0.0)
    {
        deltaTime = now - g_LocalSteeringLastUpdateTime[client];
        if (deltaTime < 0.001)
        {
            deltaTime = 0.001;
        }
        else if (deltaTime > 0.05)
        {
            deltaTime = 0.05;
        }
    }
    g_LocalSteeringLastUpdateTime[client] = now;

    if (now - g_LocalSteeringLastCheck[client] < TF2RB_LOCAL_AVOIDANCE_INTERVAL)
    {
        ApplySmoothedLocalSteeringOffset(
            client, desiredYaw, deltaTime, commandYaw, forwardMove);
        return;
    }

    g_LocalSteeringLastCheck[client] = now;

    float origin[3];
    float clientMins[3];
    float clientMaxs[3];
    float hullMins[3];
    float hullMaxs[3];
    GetClientAbsOrigin(client, origin);
    if (!TF2RustBots_GetBotHull(client, clientMins, clientMaxs))
    {
        ResetLocalSteering(client);
        return;
    }

    // Keep the full player width and upper-body height, but omit the lowest
    // 18 units. TF2 movement can step over small lips within that height;
    // tracing them as walls causes needless sideways steering.
    hullMins[0] = clientMins[0];
    hullMins[1] = clientMins[1];
    hullMins[2] = clientMins[2] + TF2RB_LOCAL_AVOIDANCE_STEP_HEIGHT;
    hullMaxs[0] = clientMaxs[0];
    hullMaxs[1] = clientMaxs[1];
    hullMaxs[2] = clientMaxs[2];
    if (hullMins[2] >= hullMaxs[2] - 4.0)
    {
        hullMins[2] = clientMins[2];
    }

    float directFraction = 0.0;
    if (TraceBotHeading(client, origin, hullMins, hullMaxs, desiredYaw, directFraction)
        && directFraction >= TF2RB_LOCAL_AVOIDANCE_DIRECT_CLEAR)
    {
        g_LocalSteeringState[client] = 0;
        g_LocalSteeringTargetYawOffset[client] = 0.0;
        ApplySmoothedLocalSteeringOffset(
            client, desiredYaw, deltaTime, commandYaw, forwardMove);
        return;
    }

    float offsets[12] = {4.0, -4.0, 8.0, -8.0, 12.0, -12.0, 18.0, -18.0, 24.0, -24.0, 30.0, -30.0};
    float bestOffset = 0.0;
    float bestScore = -999999.0;
    bool foundClearHeading = false;

    for (int index = 0; index < sizeof(offsets); index++)
    {
        float candidateOffset = offsets[index];
        float candidateYaw = NormalizeLocalYaw(desiredYaw + candidateOffset);
        float fraction = 0.0;
        if (!TraceBotHeading(client, origin, hullMins, hullMaxs, candidateYaw, fraction)
            || fraction < TF2RB_LOCAL_AVOIDANCE_MIN_CLEARANCE)
        {
            continue;
        }

        // Clearance is the primary objective; among similarly clear paths,
        // prefer the smallest deviation from the navmesh heading.
        // Prefer the smallest correction that clears the hull. This
        // prevents a slightly cleaner far-side trace from pulling the bot
        // into a large, unnecessary arc around an otherwise passable corner.
        float score = fraction * 100.0 - FloatAbs(candidateOffset) * 0.45;
        if (g_LocalSteeringState[client] == 1
            && FloatAbs(candidateOffset - g_LocalSteeringTargetYawOffset[client]) <= 8.1)
        {
            score += 1.5;
        }

        if (!foundClearHeading || score > bestScore)
        {
            foundClearHeading = true;
            bestScore = score;
            bestOffset = candidateOffset;
        }
    }

    if (foundClearHeading)
    {
        g_LocalSteeringState[client] = 1;
        g_LocalSteeringTargetYawOffset[client] = bestOffset;
    }
    else
    {
        // A hull trace can see geometry that the player's real collision
        // rules permit (for example team-gated spawn barriers or doors that
        // open when touched). Never cancel the navmesh command just because
        // every local sample was rejected. Keep the original route heading;
        // engine movement and Rust's progress-based recovery remain in
        // control if the obstruction is genuinely solid.
        g_LocalSteeringState[client] = 0;
        g_LocalSteeringTargetYawOffset[client] = 0.0;
    }

    ApplySmoothedLocalSteeringOffset(
        client, desiredYaw, deltaTime, commandYaw, forwardMove);
}

void ApplySmoothedLocalSteeringOffset(
    int client,
    float desiredYaw,
    float deltaTime,
    float &commandYaw,
    float &forwardMove)
{
    float difference = NormalizeLocalYaw(
        g_LocalSteeringTargetYawOffset[client] - g_LocalSteeringYawOffset[client]);
    float maximumStep = TF2RB_LOCAL_AVOIDANCE_OFFSET_TURN_RATE * deltaTime;
    if (difference > maximumStep)
    {
        difference = maximumStep;
    }
    else if (difference < -maximumStep)
    {
        difference = -maximumStep;
    }

    g_LocalSteeringYawOffset[client] = NormalizeLocalYaw(
        g_LocalSteeringYawOffset[client] + difference);

    if (FloatAbs(g_LocalSteeringYawOffset[client]) > 0.5)
    {
        commandYaw = NormalizeLocalYaw(
            desiredYaw + g_LocalSteeringYawOffset[client]);
        forwardMove *= TF2RB_LOCAL_AVOIDANCE_SPEED_SCALE;
    }
    else
    {
        g_LocalSteeringYawOffset[client] = 0.0;
        commandYaw = desiredYaw;
    }
}

bool TraceBotHeading(int client, const float origin[3], const float hullMins[3], const float hullMaxs[3], float yaw, float &fraction)
{
    float start[3];
    float end[3];
    float radians = yaw * 0.017453292519943295;
    start[0] = origin[0];
    start[1] = origin[1];
    start[2] = origin[2];
    end[0] = origin[0] + Cosine(radians) * TF2RB_LOCAL_AVOIDANCE_DISTANCE;
    end[1] = origin[1] + Sine(radians) * TF2RB_LOCAL_AVOIDANCE_DISTANCE;

    // Sample the floor at the far end of this candidate heading. Follow a
    // moderate ground-height change during the sweep so sloped displacement
    // surfaces are not treated like vertical walls by a level trace.
    float groundStart[3];
    float groundEnd[3];
    float groundPosition[3];
    groundStart[0] = end[0];
    groundStart[1] = end[1];
    groundStart[2] = origin[2] + 64.0;
    groundEnd[0] = end[0];
    groundEnd[1] = end[1];
    groundEnd[2] = origin[2] - 64.0;
    TR_TraceRayFilter(
        groundStart,
        groundEnd,
        MASK_PLAYERSOLID,
        RayType_EndPoint,
        TraceFilter_LocalAvoidance,
        client);
    end[2] = origin[2];
    if (TR_DidHit() && !TR_StartSolid())
    {
        TR_GetEndPosition(groundPosition);
        float groundDelta = groundPosition[2] - origin[2];
        if (FloatAbs(groundDelta) <= 48.0)
        {
            end[2] = groundPosition[2];
        }
    }

    TR_TraceHullFilter(
        start,
        end,
        hullMins,
        hullMaxs,
        MASK_PLAYERSOLID,
        TraceFilter_LocalAvoidance,
        client);

    fraction = TR_GetFraction();
    return !TR_StartSolid() && !TR_AllSolid()
        && fraction >= TF2RB_LOCAL_AVOIDANCE_MIN_CLEARANCE;
}

public bool TraceFilter_LocalAvoidance(int entity, int contentsMask, any data)
{
    if (entity == data)
    {
        return false;
    }

    // SourceMod traces do not reproduce TF2's team-aware collision rules for
    // spawnroom visualizers. The bot's own player movement can pass these
    // barriers, so they must not be used to steer it away from a spawn exit.
    // Likewise, doors should be contacted by normal player movement so their
    // touch/open logic can run instead of being treated as static walls.
    if (entity > MaxClients && IsValidEntity(entity))
    {
        char classname[64];
        if (GetEntityClassname(entity, classname, sizeof(classname)))
        {
            if (StrEqual(classname, "func_respawnroomvisualizer", false)
                || StrEqual(classname, "func_door", false)
                || StrEqual(classname, "func_door_rotating", false)
                || StrEqual(classname, "prop_door_rotating", false))
            {
                return false;
            }
        }
    }

    return true;
}

float NormalizeLocalYaw(float yaw)
{
    while (yaw > 180.0)
    {
        yaw -= 360.0;
    }
    while (yaw < -180.0)
    {
        yaw += 360.0;
    }
    return yaw;
}

void ClearBotState(int client)
{
    ResetLocalSteering(client);
    g_ManagedBot[client] = false;
    g_ManagedUserId[client] = 0;
    g_PendingBot[client] = false;
    g_PendingUserId[client] = 0;
    g_LastReportedStatus[client] = 0;
    g_DiagnosticNextPrint[client] = 0.0;
    g_DiagnosticHasPreviousOrigin[client] = false;
    g_WanderGoalActive[client] = false;
    g_WanderManualOverride[client] = false;
    g_BotGoalActive[client] = false;
    g_ManualGoalOverride[client] = false;
    g_ObjectiveGoalActive[client] = false;
    g_ObjectivePointEntity[client] = -1;
    g_ObjectiveFailureLogged[client] = false;
    g_WanderLastProgressTime[client] = 0.0;
    for (int axis = 0; axis < 3; axis++)
    {
        g_WanderGoal[client][axis] = 0.0;
        g_BotGoal[client][axis] = 0.0;
        g_WanderLastOrigin[client][axis] = 0.0;
    }
}

public void OnNavigationV2Changed(ConVar convar, const char[] oldValue, const char[] newValue)
{
    if (StringToInt(newValue) != 0)
    {
        PrintToServer(
            "[TF2-RustBots] Navigation V2 enabled. Current SourcePawn hull steering remains active.");
    }
    else
    {
        PrintToServer(
            "[TF2-RustBots] Navigation V2 disabled; the V1 Rust follower is active as a fallback.");
    }
}

public void OnCapturePointChanged(ConVar convar, const char[] oldValue, const char[] newValue)
{
    bool enabled = StringToInt(newValue) != 0;

    for (int client = 1; client <= MaxClients; client++)
    {
        if (!IsTrackedBotCurrent(client))
        {
            continue;
        }

        if (enabled)
        {
            // Entering objective mode takes control from any previous wander
            // or manual destination. A later explicit goto/stop overrides it.
            TF2RustBots_ClearBotGoal(client);
            g_WanderGoalActive[client] = false;
            g_WanderManualOverride[client] = true;
            g_BotGoalActive[client] = false;
            g_ManualGoalOverride[client] = false;
            g_ObjectiveGoalActive[client] = false;
            g_ObjectivePointEntity[client] = -1;
            g_ObjectiveFailureLogged[client] = false;
        }
        else
        {
            if (g_ObjectiveGoalActive[client])
            {
                TF2RustBots_ClearBotGoal(client);
                g_BotGoalActive[client] = false;
            }

            g_ObjectiveGoalActive[client] = false;
            g_ObjectivePointEntity[client] = -1;
            g_ObjectiveFailureLogged[client] = false;
            g_WanderManualOverride[client] =
                !(g_hAutoWander != null && g_hAutoWander.BoolValue);
        }
    }

    if (enabled)
    {
        PrintToServer("[TF2-RustBots] Automatic control-point seeking enabled. Manual goto/stop still overrides individual bots.");
    }
    else
    {
        PrintToServer("[TF2-RustBots] Automatic control-point seeking disabled.");
    }
}

public Action Timer_AutoCapturePoint(Handle timer)
{
    if (g_hAutoCapturePoint == null || !g_hAutoCapturePoint.BoolValue)
    {
        return Plugin_Continue;
    }

    for (int client = 1; client <= MaxClients; client++)
    {
        if (!IsTrackedBotCurrent(client) || g_ManualGoalOverride[client])
        {
            continue;
        }

        int targetEntity = -1;
        float targetPosition[3];
        if (!FindNearestUnlockedControlPoint(client, targetEntity, targetPosition))
        {
            if (g_ObjectiveGoalActive[client])
            {
                TF2RustBots_ClearBotGoal(client);
                g_BotGoalActive[client] = false;
                g_ObjectiveGoalActive[client] = false;
                g_ObjectivePointEntity[client] = -1;
                PrintToServer("[TF2-RustBots] %N has no unlocked control point; objective movement paused.", client);
            }
            continue;
        }

        bool sameTarget = g_ObjectiveGoalActive[client]
            && g_ObjectivePointEntity[client] == targetEntity;
        if (sameTarget)
        {
            float dx = targetPosition[0] - g_BotGoal[client][0];
            float dy = targetPosition[1] - g_BotGoal[client][1];
            float dz = targetPosition[2] - g_BotGoal[client][2];
            if (dx * dx + dy * dy + dz * dz
                <= TF2RB_OBJECTIVE_GOAL_EPSILON * TF2RB_OBJECTIVE_GOAL_EPSILON)
            {
                continue;
            }
        }

        if (!TF2RustBots_SetBotGoal(
            client,
            targetPosition[0],
            targetPosition[1],
            targetPosition[2]))
        {
            if (!g_ObjectiveFailureLogged[client])
            {
                LogError("[TF2-RustBots] Could not assign control-point goal for %N (entity %d).",
                    client, targetEntity);
                g_ObjectiveFailureLogged[client] = true;
            }
            continue;
        }

        g_ObjectiveFailureLogged[client] = false;
        g_WanderGoalActive[client] = false;
        g_BotGoalActive[client] = true;
        g_ObjectiveGoalActive[client] = true;
        g_ObjectivePointEntity[client] = targetEntity;

        g_BotGoal[client][0] = targetPosition[0];
        g_BotGoal[client][1] = targetPosition[1];
        g_BotGoal[client][2] = targetPosition[2];

        PrintToServer("[TF2-RustBots] %N moving toward unlocked control point entity %d at (%.0f, %.0f, %.0f).",
            client, targetEntity,
            targetPosition[0], targetPosition[1], targetPosition[2]);
    }

    return Plugin_Continue;
}

bool FindNearestUnlockedControlPoint(int client, int &pointEntity, float goal[3])
{
    pointEntity = -1;

    if (!IsTrackedBotCurrent(client))
    {
        return false;
    }

    float botOrigin[3];
    GetClientAbsOrigin(client, botOrigin);

    float bestDistanceSquared = 999999999.0;
    int entity = -1;
    while ((entity = FindEntityByClassname(entity, "team_control_point")) != -1)
    {
        if (!IsValidEntity(entity)
            || !HasEntProp(entity, Prop_Data, "m_bLocked")
            || !HasEntProp(entity, Prop_Send, "m_vecOrigin"))
        {
            continue;
        }

        if (GetEntProp(entity, Prop_Data, "m_bLocked") != 0)
        {
            continue;
        }

        float candidate[3];
        GetEntPropVector(entity, Prop_Send, "m_vecOrigin", candidate);

        float dx = candidate[0] - botOrigin[0];
        float dy = candidate[1] - botOrigin[1];
        float dz = candidate[2] - botOrigin[2];
        float distanceSquared = dx * dx + dy * dy + dz * dz;
        if (distanceSquared < bestDistanceSquared)
        {
            bestDistanceSquared = distanceSquared;
            pointEntity = entity;
            goal[0] = candidate[0];
            goal[1] = candidate[1];
            goal[2] = candidate[2];
        }
    }

    return pointEntity != -1;
}

public void OnAutoWanderChanged(ConVar convar, const char[] oldValue, const char[] newValue)
{
    bool enabled = StringToInt(newValue) != 0;
    for (int client = 1; client <= MaxClients; client++)
    {
        if (!IsTrackedBotCurrent(client))
        {
            continue;
        }

        g_WanderGoalActive[client] = false;
        g_WanderManualOverride[client] = !enabled;
    }

    if (enabled)
    {
        PrintToServer("[TF2-RustBots] Automatic navmesh wandering enabled.");
    }
    else
    {
        PrintToServer("[TF2-RustBots] Automatic navmesh wandering disabled; current goals are left unchanged.");
    }
}

public Action Timer_AutoWander(Handle timer)
{
    if (g_hAutoWander == null
        || !g_hAutoWander.BoolValue
        || (g_hAutoCapturePoint != null && g_hAutoCapturePoint.BoolValue))
    {
        return Plugin_Continue;
    }

    float now = GetGameTime();
    for (int client = 1; client <= MaxClients; client++)
    {
        if (!IsTrackedBotCurrent(client) || g_WanderManualOverride[client])
        {
            continue;
        }

        if (!g_WanderGoalActive[client])
        {
            AssignRandomWanderGoal(client);
            continue;
        }

        float origin[3];
        GetClientAbsOrigin(client, origin);

        float dx = origin[0] - g_WanderGoal[client][0];
        float dy = origin[1] - g_WanderGoal[client][1];
        float dz = origin[2] - g_WanderGoal[client][2];
        if (dx * dx + dy * dy <= TF2RB_WANDER_REACHED_DISTANCE * TF2RB_WANDER_REACHED_DISTANCE
            && FloatAbs(dz) <= 128.0)
        {
            AssignRandomWanderGoal(client);
            continue;
        }

        float movedX = origin[0] - g_WanderLastOrigin[client][0];
        float movedY = origin[1] - g_WanderLastOrigin[client][1];
        if (movedX * movedX + movedY * movedY
            >= TF2RB_WANDER_PROGRESS_DISTANCE * TF2RB_WANDER_PROGRESS_DISTANCE)
        {
            g_WanderLastOrigin[client][0] = origin[0];
            g_WanderLastOrigin[client][1] = origin[1];
            g_WanderLastOrigin[client][2] = origin[2];
            g_WanderLastProgressTime[client] = now;
        }
        else if (now - g_WanderLastProgressTime[client] >= TF2RB_WANDER_STUCK_TIMEOUT)
        {
            // The core normally replans around blocked portals. This outer
            // timeout is a final safety net so auto-wandering does not remain
            // latched to a destination after navigation has exhausted its
            // alternatives.
            AssignRandomWanderGoal(client);
        }
    }

    return Plugin_Continue;
}

bool AssignRandomWanderGoal(int client)
{
    if (!IsTrackedBotCurrent(client))
    {
        return false;
    }

    float goalX = 0.0;
    float goalY = 0.0;
    float goalZ = 0.0;
    bool selected = false;

    // Try several independent seeds so successive destinations are unlikely
    // to select the same area centre.
    for (int attempt = 0; attempt < 4; attempt++)
    {
        if (!TF2RustBots_SetRandomBotGoal(
            client,
            TF2RB_WANDER_MIN_DISTANCE,
            TF2RB_WANDER_MAX_DISTANCE,
            GetURandomInt(),
            GetGameTime(),
            goalX,
            goalY,
            goalZ))
        {
            continue;
        }

        float dx = goalX - g_WanderGoal[client][0];
        float dy = goalY - g_WanderGoal[client][1];
        if (!g_WanderGoalActive[client]
            || dx * dx + dy * dy > 256.0 * 256.0
            || attempt == 3)
        {
            selected = true;
            break;
        }
    }

    if (!selected)
    {
        return false;
    }

    g_WanderGoal[client][0] = goalX;
    g_WanderGoal[client][1] = goalY;
    g_WanderGoal[client][2] = goalZ;
    g_BotGoal[client][0] = goalX;
    g_BotGoal[client][1] = goalY;
    g_BotGoal[client][2] = goalZ;
    g_BotGoalActive[client] = true;

    float origin[3];
    GetClientAbsOrigin(client, origin);
    g_WanderLastOrigin[client][0] = origin[0];
    g_WanderLastOrigin[client][1] = origin[1];
    g_WanderLastOrigin[client][2] = origin[2];
    g_WanderLastProgressTime[client] = GetGameTime();
    g_WanderGoalActive[client] = true;

    PrintToServer(
        "[TF2-RustBots] %N wandering to random navmesh goal (%.0f, %.0f, %.0f).",
        client, goalX, goalY, goalZ);
    return true;
}
