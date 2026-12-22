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
    description = "Fake-client lifecycle and native Rust command-pipeline test",
    version = "0.2.0",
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

    PrintToServer(
        "[TF2-RustBots] Stage 3 ready; ABI %d. Use sm_rustbots_add to create a test bot.",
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

    float origin[3];
    float velocity[3];
    float eyeAngles[3];

    GetClientAbsOrigin(client, origin);
    GetEntPropVector(client, Prop_Data, "m_vecVelocity", velocity);
    GetClientEyeAngles(client, eyeAngles);

    int health = GetClientHealth(client);
    int maxHealth = HasEntProp(client, Prop_Data, "m_iMaxHealth")
        ? GetEntProp(client, Prop_Data, "m_iMaxHealth")
        : health;

    int status = TF2RustBots_ProcessBotCommand(
        client,
        origin,
        velocity,
        eyeAngles,
        GetClientTeam(client),
        view_as<int>(TF2_GetPlayerClass(client)),
        health,
        maxHealth,
        IsPlayerAlive(client),
        GetGameTickCount(),
        GetGameTime());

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

    // Stage 3 intentionally leaves buttons, movement and view angles untouched.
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
