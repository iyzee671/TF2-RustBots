#include <sourcemod>
#include <sdktools>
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
    version = "0.10.0",
    url = "https://github.com/iyzee671/TF2-RustBots"
};

bool g_ManagedBot[MAXPLAYERS + 1];
int g_ManagedUserId[MAXPLAYERS + 1];
bool g_PendingBot[MAXPLAYERS + 1];
int g_PendingUserId[MAXPLAYERS + 1];
int g_LastReportedStatus[MAXPLAYERS + 1];
int g_NextBotNumber = 1;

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

    PrintToServer(
        "[TF2-RustBots] Stage 4F ready; ABI %d. Use sm_rustbots_add and sm_rustbots_goto.",
        TF2RustBots_GetAbiVersion());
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

    int status = TF2RustBots_TickBot(
        client,
        view_as<int>(TF2_GetPlayerClass(client)),
        isGrounded,
        GetGameTickCount(),
        GetGameTime(),
        forwardMove,
        sideMove,
        upMove,
        desiredYaw,
        buttonMask,
        buttonValues,
        actionFlags);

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

    // Stage 4E applies Rust movement, yaw and explicit button-mask actions.
    // The first button action is a one-command jump pulse; combat remains off.
    return Plugin_Continue;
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

void ClearBotState(int client)
{
    g_ManagedBot[client] = false;
    g_ManagedUserId[client] = 0;
    g_PendingBot[client] = false;
    g_PendingUserId[client] = 0;
    g_LastReportedStatus[client] = 0;
}
