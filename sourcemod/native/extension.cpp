#include "extension.h"

#include <cmath>
#include <cstdio>

// The TF2 SDK player-info interface references this global-vars type
// without including its definition; only a pointer is exposed here.
class CGlobalVars;

#include <game/server/iplayerinfo.h>

namespace {

cell_t Native_IsCoreReady(SourcePawn::IPluginContext *, const cell_t *) {
    return g_TF2RustBots.IsCoreReady() ? 1 : 0;
}

cell_t Native_GetAbiVersion(SourcePawn::IPluginContext *, const cell_t *) {
    return static_cast<cell_t>(spawn_ai_get_abi_version());
}

cell_t Native_RegisterBot(SourcePawn::IPluginContext *, const cell_t *params) {
    return g_TF2RustBots.RegisterBot(params[1]) ? 1 : 0;
}

cell_t Native_UnregisterBot(SourcePawn::IPluginContext *, const cell_t *params) {
    return g_TF2RustBots.UnregisterBot(params[1]) ? 1 : 0;
}

cell_t Native_IsBotRegistered(SourcePawn::IPluginContext *, const cell_t *params) {
    return g_TF2RustBots.IsBotRegistered(params[1]) ? 1 : 0;
}

cell_t Native_GetBotUpdateCount(SourcePawn::IPluginContext *, const cell_t *params) {
    return static_cast<cell_t>(g_TF2RustBots.GetBotUpdateCount(params[1]));
}

cell_t Native_TickBot(
    SourcePawn::IPluginContext *,
    const cell_t *params) {
    const SpawnAiStatus status = g_TF2RustBots.ProcessBotCommand(
        params[1],
        params[2],
        static_cast<uint64_t>(static_cast<uint32_t>(params[3])),
        static_cast<double>(sp_ctof(params[4])));
    return static_cast<cell_t>(status);
}

const sp_nativeinfo_t g_Natives[] = {
    {"TF2RustBots_IsCoreReady", Native_IsCoreReady},
    {"TF2RustBots_GetAbiVersion", Native_GetAbiVersion},
    {"TF2RustBots_RegisterBot", Native_RegisterBot},
    {"TF2RustBots_UnregisterBot", Native_UnregisterBot},
    {"TF2RustBots_IsBotRegistered", Native_IsBotRegistered},
    {"TF2RustBots_GetBotUpdateCount", Native_GetBotUpdateCount},
    {"TF2RustBots_TickBot", Native_TickBot},
    {nullptr, nullptr},
};

void SetExtensionError(char *error, const size_t maxlength, const char *message) {
    if (error == nullptr || maxlength == 0) {
        return;
    }

    std::snprintf(error, maxlength, "%s", message);
    error[maxlength - 1] = '\0';
}

} // namespace

TF2RustBotsExtension g_TF2RustBots;
SMEXT_LINK(&g_TF2RustBots);

bool TF2RustBotsExtension::SDK_OnLoad(
    char *error,
    const size_t maxlength,
    const bool /*late*/) {
    if (!core_.Initialize()) {
        SetExtensionError(
            error,
            maxlength,
            "TF2-RustBots could not initialize the Rust AI core or its ABI version did not match.");
        return false;
    }

    if (playerhelpers == nullptr) {
        core_.Shutdown();
        SetExtensionError(error, maxlength, "SourceMod player manager is unavailable.");
        return false;
    }

    playerhelpers->AddClientListener(this);
    ClearAllBotRegistrations();

    smutils->LogMessage(
        myself,
        "Rust AI core initialized successfully (ABI version %u).",
        static_cast<unsigned>(spawn_ai_get_abi_version()));
    return true;
}

void TF2RustBotsExtension::SDK_OnAllLoaded() {
    sharesys->AddNatives(myself, g_Natives);
    smutils->LogMessage(myself, "Registered SourcePawn bot lifecycle and command natives.");
}

void TF2RustBotsExtension::SDK_OnUnload() {
    if (playerhelpers != nullptr) {
        playerhelpers->RemoveClientListener(this);
    }

    ClearAllBotRegistrations();
    core_.Shutdown();
    smutils->LogMessage(myself, "Rust AI core shut down.");
}

bool TF2RustBotsExtension::QueryRunning(char *error, const size_t maxlength) {
    if (core_.IsReady() && playerhelpers != nullptr) {
        return true;
    }

    SetExtensionError(error, maxlength, "TF2-RustBots core or player manager is unavailable.");
    return false;
}

void TF2RustBotsExtension::OnClientDisconnecting(const int client) {
    ClearBotRegistration(client);
}

void TF2RustBotsExtension::OnCoreMapStart(
    edict_t * /*edictList*/,
    int /*edictCount*/,
    int /*clientMax*/) {
    ++mapGeneration_;
    if (mapGeneration_ == 0) {
        mapGeneration_ = 1;
    }
    ClearAllBotRegistrations();
}

void TF2RustBotsExtension::OnCoreMapEnd() {
    ClearAllBotRegistrations();
}

bool TF2RustBotsExtension::IsValidClientIndex(const int client) const noexcept {
    return client > 0
        && static_cast<size_t>(client) < bots_.size()
        && playerhelpers != nullptr
        && client <= playerhelpers->GetMaxClients();
}

SourceMod::IGamePlayer *TF2RustBotsExtension::GetCurrentGamePlayer(
    const int client) const noexcept {
    if (!IsValidClientIndex(client)) {
        return nullptr;
    }
    return playerhelpers->GetGamePlayer(client);
}

void TF2RustBotsExtension::ClearBotRegistration(const int client) noexcept {
    if (client <= 0 || static_cast<size_t>(client) >= bots_.size()) {
        return;
    }
    bots_[static_cast<size_t>(client)] = BotRegistration{};
}

void TF2RustBotsExtension::ClearAllBotRegistrations() noexcept {
    for (auto &bot : bots_) {
        bot = BotRegistration{};
    }
}

void TF2RustBotsExtension::ReportSnapshotFailure(
    const int client,
    const char *reason) noexcept {
    if (client <= 0 || static_cast<size_t>(client) >= bots_.size()) {
        return;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    if (registration.failureLogged) {
        return;
    }

    registration.failureLogged = true;
    smutils->LogMessage(
        myself,
        "Snapshot rejected for client %d (userid %d): %s",
        client,
        registration.userId,
        reason);
}

bool TF2RustBotsExtension::RegisterBot(const int client) noexcept {
    if (!core_.IsReady()) {
        return false;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    if (gamePlayer == nullptr
        || !gamePlayer->IsConnected()
        || !gamePlayer->IsInGame()
        || !gamePlayer->IsFakeClient()
        || gamePlayer->GetUserId() <= 0) {
        return false;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    const int userId = gamePlayer->GetUserId();
    const unsigned int serial = gamePlayer->GetSerial();

    if (registration.registered
        && registration.userId == userId
        && registration.serial == serial) {
        return true;
    }

    // A client slot may be reused for a different connection. Reset every
    // field, including velocity history, before tracking the new fake client.
    registration = BotRegistration{};
    registration.registered = true;
    registration.userId = userId;
    registration.serial = serial;
    return true;
}

bool TF2RustBotsExtension::UnregisterBot(const int client) noexcept {
    if (client <= 0 || static_cast<size_t>(client) >= bots_.size()) {
        return false;
    }

    const bool wasRegistered = bots_[static_cast<size_t>(client)].registered;
    ClearBotRegistration(client);
    return wasRegistered;
}

bool TF2RustBotsExtension::IsBotRegistered(const int client) const noexcept {
    if (!IsValidClientIndex(client)) {
        return false;
    }

    const BotRegistration &registration = bots_[static_cast<size_t>(client)];
    if (!registration.registered) {
        return false;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    return gamePlayer != nullptr
        && gamePlayer->IsConnected()
        && gamePlayer->IsInGame()
        && gamePlayer->IsFakeClient()
        && gamePlayer->GetUserId() == registration.userId
        && gamePlayer->GetSerial() == registration.serial;
}

uint32_t TF2RustBotsExtension::GetBotUpdateCount(const int client) const noexcept {
    if (!IsBotRegistered(client)) {
        return 0;
    }
    return bots_[static_cast<size_t>(client)].updateCount;
}

SpawnAiStatus TF2RustBotsExtension::ProcessBotCommand(
    const int client,
    const int classId,
    const uint64_t serverTick,
    const double gameTimeSeconds) noexcept {
    if (!IsBotRegistered(client)
        || classId < 0
        || classId > 9
        || !std::isfinite(gameTimeSeconds)) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    if (gamePlayer == nullptr
        || !gamePlayer->IsConnected()
        || !gamePlayer->IsInGame()
        || !gamePlayer->IsFakeClient()) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    IPlayerInfo *playerInfo = gamePlayer->GetPlayerInfo();
    if (playerInfo == nullptr) {
        ReportSnapshotFailure(client, "IGamePlayer::GetPlayerInfo returned null");
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    const bool playerInfoConnected = playerInfo->IsConnected();
    const bool playerInfoPlayer = playerInfo->IsPlayer();

    // Fake-client identity is already validated through SourceMod's
    // IGamePlayer::IsFakeClient() above. TF2's IPlayerInfo implementation
    // may report false here for SourceMod-created fake clients, so do not
    // use this secondary flag to reject an otherwise valid player snapshot.
    if (!playerInfoConnected || !playerInfoPlayer) {
        if (!registration.failureLogged) {
            registration.failureLogged = true;
            smutils->LogMessage(
                myself,
                "Snapshot rejected for client %d (userid %d): IPlayerInfo flags "
                "connected=%d player=%d (SourceMod fake-client validation passed)",
                client,
                registration.userId,
                playerInfoConnected ? 1 : 0,
                playerInfoPlayer ? 1 : 0);
        }
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    const Vector nativeOrigin = playerInfo->GetAbsOrigin();
    const CBotCmd lastCommand = playerInfo->GetLastUserCommand();

    const SpawnAiVec3 origin{
        nativeOrigin.x,
        nativeOrigin.y,
        nativeOrigin.z
    };
    const SpawnAiVec3 eyeAngles{
        lastCommand.viewangles.x,
        lastCommand.viewangles.y,
        lastCommand.viewangles.z
    };

    if (!std::isfinite(origin.x)
        || !std::isfinite(origin.y)
        || !std::isfinite(origin.z)
        || !std::isfinite(eyeAngles.x)
        || !std::isfinite(eyeAngles.y)
        || !std::isfinite(eyeAngles.z)) {
        ReportSnapshotFailure(client, "native origin or view angles contain non-finite values");
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    SpawnAiVec3 velocity{};

    // IPlayerInfo intentionally exposes position but not physical velocity.
    // Estimate it from successive native position samples without touching
    // entity memory or passing engine-owned data across the C ABI.
    if (registration.hasPreviousSample) {
        const double deltaTime = gameTimeSeconds - registration.previousSampleTime;
        if (deltaTime >= 0.001 && deltaTime <= 0.25) {
            const float dx = origin.x - registration.previousOrigin.x;
            const float dy = origin.y - registration.previousOrigin.y;
            const float dz = origin.z - registration.previousOrigin.z;
            const float speedSquared = (dx * dx + dy * dy + dz * dz)
                / static_cast<float>(deltaTime * deltaTime);

            // Ignore discontinuities such as teleports rather than reporting
            // an implausibly large velocity to the AI core.
            constexpr float kMaximumEstimatedSpeed = 3000.0f;
            if (std::isfinite(speedSquared)
                && speedSquared <= kMaximumEstimatedSpeed * kMaximumEstimatedSpeed) {
                const float inverseDeltaTime = 1.0f / static_cast<float>(deltaTime);
                velocity.x = dx * inverseDeltaTime;
                velocity.y = dy * inverseDeltaTime;
                velocity.z = dz * inverseDeltaTime;
            }
        }
    }

    const int health = playerInfo->GetHealth();
    const int reportedMaxHealth = playerInfo->GetMaxHealth();
    const int maxHealth = reportedMaxHealth > 0 ? reportedMaxHealth : health;
    const bool alive = !playerInfo->IsDead();
    const int team = playerInfo->GetTeamIndex();

    SpawnAiPlayerSnapshot player{};
    player.struct_size = static_cast<uint32_t>(sizeof(player));
    player.entity_index = static_cast<uint32_t>(client);
    player.user_id = static_cast<uint32_t>(registration.userId);
    player.team = team;
    player.class_id = classId;
    player.flags = SPAWN_AI_PLAYER_FAKE_CLIENT;
    if (alive) {
        player.flags |= SPAWN_AI_PLAYER_ALIVE;
    }
    player.health = health;
    player.max_health = maxHealth;
    player.origin = origin;
    player.velocity = velocity;
    player.eye_angles = eyeAngles;

    SpawnAiWorldSnapshot world{};
    world.struct_size = static_cast<uint32_t>(sizeof(world));
    world.abi_version = SPAWN_AI_ABI_VERSION;
    world.server_tick = serverTick;
    world.map_generation = mapGeneration_;
    world.game_time_seconds = gameTimeSeconds;
    world.players = &player;
    world.player_count = 1;

    SpawnAiBotInput bot{};
    bot.struct_size = static_cast<uint32_t>(sizeof(bot));
    bot.entity_index = static_cast<uint32_t>(client);
    bot.user_id = static_cast<uint32_t>(registration.userId);
    bot.team = team;
    bot.class_id = classId;
    bot.flags = SPAWN_AI_BOT_ENABLED;
    bot.goal_kind = SPAWN_AI_GOAL_NONE;

    SpawnAiFrameInput frame{};
    frame.struct_size = static_cast<uint32_t>(sizeof(frame));
    frame.abi_version = SPAWN_AI_ABI_VERSION;
    frame.world = &world;
    frame.bots = &bot;
    frame.bot_count = 1;

    SpawnAiAction action{};
    uint32_t actionCount = 0;
    const SpawnAiStatus status = core_.Update(frame, &action, 1, &actionCount);
    if (status != SPAWN_AI_STATUS_OK) {
        if (status == SPAWN_AI_STATUS_INVALID_DATA) {
            ReportSnapshotFailure(client, "Rust core rejected the frame as invalid data");
        }
        return status;
    }

    // Stage 4A still uses a read-only command pipeline. Do not alter user
    // commands until action application is implemented and tested separately.
    if (actionCount != 1
        || action.entity_index != static_cast<uint32_t>(client)
        || action.flags != 0) {
        ReportSnapshotFailure(client, "Rust returned an unexpected neutral action");
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    registration.previousOrigin = origin;
    registration.previousSampleTime = gameTimeSeconds;
    registration.hasPreviousSample = true;
    registration.failureLogged = false;

    if (registration.updateCount != 0xFFFFFFFFu) {
        ++registration.updateCount;
    }

    return SPAWN_AI_STATUS_OK;
}
