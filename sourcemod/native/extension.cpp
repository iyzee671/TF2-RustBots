#include "extension.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <new>

// Follow the HL2SDK game-server include order: cbase.h must precede nav headers.
#include <cbase.h>
#include <nav_area.h>

// The TF2 SDK player-info interface references this global-vars type
// without including its definition; only a pointer is exposed here.
class CGlobalVars;

#include <game/server/iplayerinfo.h>

namespace {

bool ResolveRipRelativeAddress(
    const uintptr_t instructionAddress,
    const size_t displacementOffset,
    uintptr_t *resolvedAddress) noexcept {
    if (resolvedAddress == nullptr || instructionAddress == 0) {
        return false;
    }

    int32_t displacement = 0;
    std::memcpy(
        &displacement,
        reinterpret_cast<const void *>(instructionAddress + displacementOffset),
        sizeof(displacement));

    const int64_t nextInstruction = static_cast<int64_t>(
        instructionAddress + displacementOffset + sizeof(displacement));
    const int64_t target = nextInstruction + static_cast<int64_t>(displacement);
    if (target <= 0) {
        return false;
    }

    *resolvedAddress = static_cast<uintptr_t>(target);
    return true;
}

bool IsFiniteVector(const Vector &value) noexcept {
    return std::isfinite(value.x)
        && std::isfinite(value.y)
        && std::isfinite(value.z);
}

constexpr float kNavStepHeight = 18.0f;
constexpr float kNavSingleJumpHeight = 72.0f;
constexpr float kNavDeathDropHeight = 1000.0f;

NavDirType OppositeNavDirection(const NavDirType direction) noexcept {
    switch (direction) {
        case NORTH: return SOUTH;
        case SOUTH: return NORTH;
        case EAST: return WEST;
        case WEST: return EAST;
        default: return NUM_DIRECTIONS;
    }
}

bool EstimateNavEdgeHeight(
    const CNavArea *area,
    const NavDirType direction,
    const float x,
    const float y,
    float *height) noexcept {
    if (area == nullptr || height == nullptr) {
        return false;
    }

    Vector first;
    Vector second;
    float coordinate = 0.0f;
    bool interpolateAlongX = true;

    switch (direction) {
        case NORTH:
            first = area->GetCorner(NORTH_WEST);
            second = area->GetCorner(NORTH_EAST);
            coordinate = x;
            break;
        case SOUTH:
            first = area->GetCorner(SOUTH_WEST);
            second = area->GetCorner(SOUTH_EAST);
            coordinate = x;
            break;
        case EAST:
            first = area->GetCorner(NORTH_EAST);
            second = area->GetCorner(SOUTH_EAST);
            coordinate = y;
            interpolateAlongX = false;
            break;
        case WEST:
            first = area->GetCorner(NORTH_WEST);
            second = area->GetCorner(SOUTH_WEST);
            coordinate = y;
            interpolateAlongX = false;
            break;
        default:
            return false;
    }

    const float start = interpolateAlongX ? first.x : first.y;
    const float end = interpolateAlongX ? second.x : second.y;
    const float span = end - start;
    const float fraction = std::abs(span) > 0.001f
        ? std::clamp((coordinate - start) / span, 0.0f, 1.0f)
        : 0.5f;
    *height = first.z + (second.z - first.z) * fraction;
    return std::isfinite(*height);
}

// Reproduces CNavArea::ComputePortal's XY selection and clamping, then samples
// the selected area's edge elevation. This matters when nav areas are linked
// despite a tiny XY gap or imperfectly aligned extents: the engine still
// clamps the portal to the source area's edge instead of falling back to the
// two area centres.
bool EstimateNavPortalPoint(
    const CNavArea *from,
    const CNavArea *to,
    const NavDirType direction,
    Vector *portal) noexcept {
    if (from == nullptr || to == nullptr || portal == nullptr) {
        return false;
    }

    const Vector fromNorthWest = from->GetCorner(NORTH_WEST);
    const Vector fromSouthEast = from->GetCorner(SOUTH_EAST);
    const Vector toNorthWest = to->GetCorner(NORTH_WEST);
    const Vector toSouthEast = to->GetCorner(SOUTH_EAST);

    float x = 0.0f;
    float y = 0.0f;
    switch (direction) {
        case NORTH: {
            float left = std::max(fromNorthWest.x, toNorthWest.x);
            float right = std::min(fromSouthEast.x, toSouthEast.x);
            left = std::clamp(left, fromNorthWest.x, fromSouthEast.x);
            right = std::clamp(right, fromNorthWest.x, fromSouthEast.x);
            x = (left + right) * 0.5f;
            y = fromNorthWest.y;
            break;
        }
        case SOUTH: {
            float left = std::max(fromNorthWest.x, toNorthWest.x);
            float right = std::min(fromSouthEast.x, toSouthEast.x);
            left = std::clamp(left, fromNorthWest.x, fromSouthEast.x);
            right = std::clamp(right, fromNorthWest.x, fromSouthEast.x);
            x = (left + right) * 0.5f;
            y = fromSouthEast.y;
            break;
        }
        case EAST: {
            float top = std::max(fromNorthWest.y, toNorthWest.y);
            float bottom = std::min(fromSouthEast.y, toSouthEast.y);
            top = std::clamp(top, fromNorthWest.y, fromSouthEast.y);
            bottom = std::clamp(bottom, fromNorthWest.y, fromSouthEast.y);
            x = fromSouthEast.x;
            y = (top + bottom) * 0.5f;
            break;
        }
        case WEST: {
            float top = std::max(fromNorthWest.y, toNorthWest.y);
            float bottom = std::min(fromSouthEast.y, toSouthEast.y);
            top = std::clamp(top, fromNorthWest.y, fromSouthEast.y);
            bottom = std::clamp(bottom, fromNorthWest.y, fromSouthEast.y);
            x = fromNorthWest.x;
            y = (top + bottom) * 0.5f;
            break;
        }
        default:
            return false;
    }

    float z = 0.0f;
    if (!EstimateNavEdgeHeight(from, direction, x, y, &z)) {
        return false;
    }

    *portal = Vector(x, y, z);
    return IsFiniteVector(*portal);
}

bool EstimatePortalCenter(
    const CNavArea *from,
    const CNavArea *to,
    const NavDirType direction,
    Vector *portal,
    float *heightChange) noexcept {
    const NavDirType opposite = OppositeNavDirection(direction);
    if (opposite == NUM_DIRECTIONS || portal == nullptr || heightChange == nullptr) {
        return false;
    }

    Vector fromPortal;
    Vector toPortal;
    if (!EstimateNavPortalPoint(from, to, direction, &fromPortal)
        || !EstimateNavPortalPoint(to, from, opposite, &toPortal)) {
        return false;
    }

    *heightChange = toPortal.z - fromPortal.z;
    *portal = fromPortal;
    return std::isfinite(*heightChange) && IsFiniteVector(*portal);
}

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

cell_t Native_GetBotHull(
    SourcePawn::IPluginContext *context,
    const cell_t *params) {
    cell_t *minsCells = nullptr;
    cell_t *maxsCells = nullptr;
    if (context == nullptr
        || context->LocalToPhysAddr(params[2], &minsCells) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[3], &maxsCells) != SP_ERROR_NONE) {
        return 0;
    }

    SpawnAiVec3 mins{};
    SpawnAiVec3 maxs{};
    if (!g_TF2RustBots.GetBotHull(params[1], &mins, &maxs)) {
        return 0;
    }

    minsCells[0] = sp_ftoc(mins.x);
    minsCells[1] = sp_ftoc(mins.y);
    minsCells[2] = sp_ftoc(mins.z);
    maxsCells[0] = sp_ftoc(maxs.x);
    maxsCells[1] = sp_ftoc(maxs.y);
    maxsCells[2] = sp_ftoc(maxs.z);
    return 1;
}

cell_t Native_FindPathFromBot(
    SourcePawn::IPluginContext *context,
    const cell_t *params) {
    cell_t *pathCells = nullptr;
    cell_t *pathCountCell = nullptr;
    cell_t *startAreaCell = nullptr;
    cell_t *goalAreaCell = nullptr;

    if (context == nullptr
        || context->LocalToPhysAddr(params[7], &pathCells) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[9], &pathCountCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[10], &startAreaCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[11], &goalAreaCell) != SP_ERROR_NONE) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *pathCountCell = 0;
    *startAreaCell = 0;
    *goalAreaCell = 0;

    const cell_t pathCapacityCell = params[8];
    if (pathCapacityCell <= 0
        || static_cast<uint32_t>(pathCapacityCell) > SPAWN_AI_MAX_NAV_AREAS) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    const SpawnAiVec3 goalPosition{
        sp_ctof(params[2]),
        sp_ctof(params[3]),
        sp_ctof(params[4])
    };

    try {
        std::vector<uint32_t> path(
            static_cast<size_t>(pathCapacityCell), 0u);
        uint32_t pathCount = 0;
        uint32_t startAreaId = 0;
        uint32_t goalAreaId = 0;

        const SpawnAiStatus status = g_TF2RustBots.FindPathFromBot(
            params[1],
            goalPosition,
            sp_ctof(params[5]),
            static_cast<uint32_t>(params[6]),
            path.data(),
            static_cast<uint32_t>(path.size()),
            &pathCount,
            &startAreaId,
            &goalAreaId);

        *pathCountCell = static_cast<cell_t>(pathCount);
        *startAreaCell = static_cast<cell_t>(startAreaId);
        *goalAreaCell = static_cast<cell_t>(goalAreaId);

        if (status == SPAWN_AI_STATUS_OK) {
            for (uint32_t index = 0; index < pathCount; ++index) {
                pathCells[index] = static_cast<cell_t>(path[index]);
            }
        }
        return static_cast<cell_t>(status);
    } catch (const std::bad_alloc &) {
        return SPAWN_AI_STATUS_INTERNAL_ERROR;
    } catch (...) {
        return SPAWN_AI_STATUS_INTERNAL_ERROR;
    }
}

cell_t Native_GetNavConnectionInfo(
    SourcePawn::IPluginContext *context,
    const cell_t *params) {
    cell_t *heightChangeCell = nullptr;
    cell_t *flagsCell = nullptr;
    cell_t *portalCells = nullptr;
    if (context == nullptr
        || context->LocalToPhysAddr(params[3], &heightChangeCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[4], &flagsCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[5], &portalCells) != SP_ERROR_NONE) {
        return 0;
    }

    float heightChange = 0.0f;
    uint32_t flags = 0;
    SpawnAiVec3 portal{};
    if (!g_TF2RustBots.GetNavConnectionInfo(
            static_cast<uint32_t>(params[1]),
            static_cast<uint32_t>(params[2]),
            &heightChange,
            &flags,
            &portal)) {
        return 0;
    }

    *heightChangeCell = sp_ftoc(heightChange);
    *flagsCell = static_cast<cell_t>(flags);
    portalCells[0] = sp_ftoc(portal.x);
    portalCells[1] = sp_ftoc(portal.y);
    portalCells[2] = sp_ftoc(portal.z);
    return 1;
}

cell_t Native_SetRandomBotGoal(
    SourcePawn::IPluginContext *context,
    const cell_t *params) {
    cell_t *goalXCell = nullptr;
    cell_t *goalYCell = nullptr;
    cell_t *goalZCell = nullptr;
    if (context == nullptr
        || context->LocalToPhysAddr(params[6], &goalXCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[7], &goalYCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[8], &goalZCell) != SP_ERROR_NONE) {
        return 0;
    }

    SpawnAiVec3 goal{};
    const SpawnAiStatus status = g_TF2RustBots.SetRandomBotGoal(
        params[1],
        sp_ctof(params[2]),
        sp_ctof(params[3]),
        static_cast<uint64_t>(static_cast<uint32_t>(params[4])),
        static_cast<double>(sp_ctof(params[5])),
        &goal);
    if (status != SPAWN_AI_STATUS_OK) {
        return 0;
    }

    *goalXCell = sp_ftoc(goal.x);
    *goalYCell = sp_ftoc(goal.y);
    *goalZCell = sp_ftoc(goal.z);
    return 1;
}

cell_t Native_SetBotGoal(
    SourcePawn::IPluginContext *,
    const cell_t *params) {
    const SpawnAiVec3 goal{
        sp_ctof(params[2]),
        sp_ctof(params[3]),
        sp_ctof(params[4])
    };
    return g_TF2RustBots.SetBotGoal(params[1], goal) ? 1 : 0;
}

cell_t Native_ClearBotGoal(
    SourcePawn::IPluginContext *,
    const cell_t *params) {
    return g_TF2RustBots.ClearBotGoal(params[1]) ? 1 : 0;
}

cell_t Native_TickBot(
    SourcePawn::IPluginContext *context,
    const cell_t *params) {
    cell_t *forwardMoveCell = nullptr;
    cell_t *sideMoveCell = nullptr;
    cell_t *upMoveCell = nullptr;
    cell_t *yawCell = nullptr;
    cell_t *movementYawCell = nullptr;
    cell_t *buttonMaskCell = nullptr;
    cell_t *buttonValuesCell = nullptr;
    cell_t *actionFlagsCell = nullptr;
    cell_t *debugReasonCell = nullptr;

    if (context == nullptr
        || context->LocalToPhysAddr(params[7], &forwardMoveCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[8], &sideMoveCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[9], &upMoveCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[10], &yawCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[11], &movementYawCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[12], &buttonMaskCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[13], &buttonValuesCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[14], &actionFlagsCell) != SP_ERROR_NONE
        || context->LocalToPhysAddr(params[15], &debugReasonCell) != SP_ERROR_NONE) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *forwardMoveCell = sp_ftoc(0.0f);
    *sideMoveCell = sp_ftoc(0.0f);
    *upMoveCell = sp_ftoc(0.0f);
    *yawCell = sp_ftoc(0.0f);
    *movementYawCell = sp_ftoc(0.0f);
    *buttonMaskCell = 0;
    *buttonValuesCell = 0;
    *actionFlagsCell = 0;
    *debugReasonCell = 0;

    SpawnAiAction action{};
    const SpawnAiStatus status = g_TF2RustBots.ProcessBotCommand(
        params[1],
        params[2],
        params[3] != 0,
        static_cast<uint64_t>(static_cast<uint32_t>(params[4])),
        static_cast<double>(sp_ctof(params[5])),
        params[6] != 0,
        &action);

    if (status == SPAWN_AI_STATUS_OK) {
        *forwardMoveCell = sp_ftoc(action.forward_move);
        *sideMoveCell = sp_ftoc(action.side_move);
        *upMoveCell = sp_ftoc(action.up_move);
        *yawCell = sp_ftoc(action.view_angles.y);
        *movementYawCell = sp_ftoc(action.movement_yaw);
        if ((action.flags & SPAWN_AI_ACTION_SET_BUTTONS) != 0) {
            *buttonMaskCell = static_cast<cell_t>(action.buttons_mask);
            *buttonValuesCell = static_cast<cell_t>(action.buttons);
        }
        *actionFlagsCell = static_cast<cell_t>(action.flags);
        *debugReasonCell = static_cast<cell_t>(action.navigation_debug_reason);
    }
    return static_cast<cell_t>(status);
}

const sp_nativeinfo_t g_Natives[] = {
    {"TF2RustBots_IsCoreReady", Native_IsCoreReady},
    {"TF2RustBots_GetAbiVersion", Native_GetAbiVersion},
    {"TF2RustBots_RegisterBot", Native_RegisterBot},
    {"TF2RustBots_UnregisterBot", Native_UnregisterBot},
    {"TF2RustBots_IsBotRegistered", Native_IsBotRegistered},
    {"TF2RustBots_GetBotUpdateCount", Native_GetBotUpdateCount},
    {"TF2RustBots_GetBotHull", Native_GetBotHull},
    {"TF2RustBots_SetBotGoal", Native_SetBotGoal},
    {"TF2RustBots_SetRandomBotGoal", Native_SetRandomBotGoal},
    {"TF2RustBots_ClearBotGoal", Native_ClearBotGoal},
    {"TF2RustBots_TickBot", Native_TickBot},
    {"TF2RustBots_FindPathFromBot", Native_FindPathFromBot},
    {"TF2RustBots_GetNavConnectionInfo", Native_GetNavConnectionInfo},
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
    InitializeNavMeshAccess();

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
    ShutdownNavMeshAccess();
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
    ClearNavigationSnapshot();
}

void TF2RustBotsExtension::OnCoreMapEnd() {
    ClearAllBotRegistrations();
    ClearNavigationSnapshot();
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

bool TF2RustBotsExtension::InitializeNavMeshAccess() noexcept {
    if (gameconfs == nullptr) {
        smutils->LogMessage(myself, "Navmesh unavailable: SourceMod game config interface is missing.");
        return false;
    }

    char error[512]{};
    if (!gameconfs->LoadGameConfigFile("tf2_rustbots", &navGameConfig_, error, sizeof(error))) {
        if (navGameConfig_ != nullptr) {
            gameconfs->CloseGameConfigFile(navGameConfig_);
            navGameConfig_ = nullptr;
        }
        smutils->LogMessage(
            myself,
            "Navmesh lookup disabled: could not load gamedata/tf2_rustbots.txt (%s).",
            error[0] != '\0' ? error : "no gamedata error details");
        return false;
    }

    void *signatureAddress = nullptr;
    if (!navGameConfig_->GetMemSig("TheNavAreas", &signatureAddress)
        || signatureAddress == nullptr) {
        smutils->LogMessage(
            myself,
            "Navmesh lookup disabled: gamedata signature TheNavAreas was not found for this TF2 build.");
        return false;
    }

    uintptr_t vectorAddress = reinterpret_cast<uintptr_t>(signatureAddress);

#if defined(_WIN32)
    // The Windows gamedata signature begins at CNavMesh::CommandNavUpdateLighting.
    // Validate all three RIP-relative references before trusting the global address.
    uintptr_t expectedCountAddress = 0;
    uintptr_t firstCountReference = 0;
    uintptr_t secondCountReference = 0;
    uintptr_t messageAddress = 0;
    if (!ResolveRipRelativeAddress(vectorAddress, 3, &expectedCountAddress)
        || !ResolveRipRelativeAddress(vectorAddress, 34, &firstCountReference)
        || !ResolveRipRelativeAddress(vectorAddress, 45, &secondCountReference)
        || !ResolveRipRelativeAddress(vectorAddress, 52, &messageAddress)
        || firstCountReference != expectedCountAddress + 16
        || secondCountReference != expectedCountAddress + 16) {
        smutils->LogMessage(
            myself,
            "Navmesh lookup disabled: TF2 nav_update_lighting signature references did not validate.");
        return false;
    }

    constexpr char kExpectedMessage[] = "Computed lighting for %d/%d areas\n";
    if (std::memcmp(
            reinterpret_cast<const void *>(messageAddress),
            kExpectedMessage,
            sizeof(kExpectedMessage)) != 0) {
        smutils->LogMessage(
            myself,
            "Navmesh lookup disabled: TF2 nav_update_lighting message validation failed.");
        return false;
    }

    vectorAddress = expectedCountAddress;
#endif

    if (vectorAddress == 0 || vectorAddress % alignof(void *) != 0) {
        smutils->LogMessage(myself, "Navmesh lookup disabled: TheNavAreas address is invalid or misaligned.");
        return false;
    }

    navAreasVector_ = reinterpret_cast<void *>(vectorAddress);
    smutils->LogMessage(myself, "Resolved TF2 TheNavAreas vector; waiting for the map navmesh.");
    return true;
}

void TF2RustBotsExtension::ShutdownNavMeshAccess() noexcept {
    ClearNavigationSnapshot();
    navAreasVector_ = nullptr;
    if (navGameConfig_ != nullptr && gameconfs != nullptr) {
        gameconfs->CloseGameConfigFile(navGameConfig_);
        navGameConfig_ = nullptr;
    }
}

void TF2RustBotsExtension::ClearNavigationSnapshot() noexcept {
    navAreasSnapshot_.clear();
    navConnectionsSnapshot_.clear();
    navConnectionHeightChanges_.clear();
    navSnapshotGeneration_ = 0;
    nextNavSnapshotAttemptTime_ = 0.0;
    navSnapshotReady_ = false;
    navSnapshotFailureLogged_ = false;
}

bool TF2RustBotsExtension::EnsureNavigationSnapshot(
    const double gameTimeSeconds) noexcept {
    if (navSnapshotReady_ && navSnapshotGeneration_ == mapGeneration_) {
        return true;
    }
    if (navAreasVector_ == nullptr || gameTimeSeconds < nextNavSnapshotAttemptTime_) {
        return false;
    }

    // Some map-load sequences expose an empty global vector briefly. Retry
    // periodically until the nav data appears rather than rebuilding every
    // bot command or treating an empty startup vector as the completed mesh.
    nextNavSnapshotAttemptTime_ = gameTimeSeconds + 0.5;
    return BuildNavigationSnapshot();
}

bool TF2RustBotsExtension::BuildNavigationSnapshot() noexcept {
    try {
        auto *sourceAreas = static_cast<NavAreaVector *>(navAreasVector_);
        const int sourceAreaCount = sourceAreas->Count();
        if (sourceAreaCount <= 0) {
            return false;
        }
        if (static_cast<uint32_t>(sourceAreaCount) > SPAWN_AI_MAX_NAV_AREAS) {
            if (!navSnapshotFailureLogged_) {
                navSnapshotFailureLogged_ = true;
                smutils->LogMessage(
                    myself,
                    "Navmesh extraction rejected: %d areas exceeds ABI limit %u.",
                    sourceAreaCount,
                    SPAWN_AI_MAX_NAV_AREAS);
            }
            return false;
        }

        std::vector<SpawnAiNavAreaSnapshot> areas;
        std::vector<SpawnAiNavConnectionSnapshot> connections;
        std::vector<float> connectionHeightChanges;
        areas.reserve(static_cast<size_t>(sourceAreaCount));

        for (int areaIndex = 0; areaIndex < sourceAreaCount; ++areaIndex) {
            CNavArea *area = (*sourceAreas)[areaIndex];
            if (area == nullptr) {
                if (!navSnapshotFailureLogged_) {
                    navSnapshotFailureLogged_ = true;
                    smutils->LogMessage(myself, "Navmesh extraction rejected: area %d is null.", areaIndex);
                }
                return false;
            }

            const Vector &center = area->GetCenter();
            const float sizeX = area->GetSizeX();
            const float sizeY = area->GetSizeY();
            if (!IsFiniteVector(center)
                || !std::isfinite(sizeX)
                || !std::isfinite(sizeY)
                || sizeX < 0.0f
                || sizeY < 0.0f) {
                if (!navSnapshotFailureLogged_) {
                    navSnapshotFailureLogged_ = true;
                    smutils->LogMessage(
                        myself,
                        "Navmesh extraction rejected: area %u has invalid geometry.",
                        area->GetID());
                }
                return false;
            }

            SpawnAiNavAreaSnapshot snapshot{};
            snapshot.struct_size = static_cast<uint32_t>(sizeof(snapshot));
            snapshot.area_id = area->GetID();
            snapshot.first_connection = static_cast<uint32_t>(connections.size());
            snapshot.center = SpawnAiVec3{center.x, center.y, center.z};
            snapshot.half_width = sizeX * 0.5f;
            snapshot.half_depth = sizeY * 0.5f;

            const int attributes = area->GetAttributes();
            if (attributes & NAV_MESH_CROUCH) {
                snapshot.flags |= SPAWN_AI_NAV_CROUCH;
            }
            if (attributes & NAV_MESH_JUMP) {
                snapshot.flags |= SPAWN_AI_NAV_JUMP;
            }
            // "OBSTACLE" in TF2's nav editor is NAV_MESH_OBSTACLE_TOP:
            // a designated climb point on the tip of an obstacle. Preserve
            // it so the walking-only Rust navigator can avoid treating it as
            // an ordinary intermediate floor area.
            if (attributes & NAV_MESH_OBSTACLE_TOP) {
                snapshot.flags |= SPAWN_AI_NAV_OBSTACLE_TOP;
            }
            if (attributes & NAV_MESH_NO_JUMP) {
                snapshot.flags |= SPAWN_AI_NAV_NO_JUMP;
            }
            if (attributes & NAV_MESH_STAIRS) {
                snapshot.flags |= SPAWN_AI_NAV_STAIRS;
            }
            if (attributes & NAV_MESH_AVOID) {
                snapshot.flags |= SPAWN_AI_NAV_AVOID;
            }
            if (attributes & NAV_MESH_PRECISE) {
                snapshot.flags |= SPAWN_AI_NAV_PRECISE;
            }
            // Do not bake IsBlocked() into this per-map cache: doors,
            // func_nav_blockers and TF round-state can change at runtime.
            // A live blocked-area overlay will be added in a later milestone.

            for (int direction = 0; direction < NUM_DIRECTIONS; ++direction) {
                const int adjacentCount = area->GetAdjacentCount(
                    static_cast<NavDirType>(direction));
                if (adjacentCount < 0) {
                    if (!navSnapshotFailureLogged_) {
                        navSnapshotFailureLogged_ = true;
                        smutils->LogMessage(
                            myself,
                            "Navmesh extraction rejected: area %u has a negative adjacency count.",
                            area->GetID());
                    }
                    return false;
                }

                for (int adjacentIndex = 0; adjacentIndex < adjacentCount; ++adjacentIndex) {
                    CNavArea *adjacent = area->GetAdjacentArea(
                        static_cast<NavDirType>(direction),
                        adjacentIndex);
                    if (adjacent == nullptr) {
                        if (!navSnapshotFailureLogged_) {
                            navSnapshotFailureLogged_ = true;
                            smutils->LogMessage(
                                myself,
                                "Navmesh extraction rejected: area %u has a null adjacent area.",
                                area->GetID());
                        }
                        return false;
                    }

                    const Vector &adjacentCenter = adjacent->GetCenter();
                    const float dx = adjacentCenter.x - center.x;
                    const float dy = adjacentCenter.y - center.y;
                    const float dz = adjacentCenter.z - center.z;
                    const float traversalCost = std::sqrt(dx * dx + dy * dy + dz * dz);
                    if (!IsFiniteVector(adjacentCenter)
                        || !std::isfinite(traversalCost)
                        || traversalCost <= 0.0f) {
                        if (!navSnapshotFailureLogged_) {
                            navSnapshotFailureLogged_ = true;
                            smutils->LogMessage(
                                myself,
                                "Navmesh extraction rejected: edge %u -> %u has invalid geometry or cost.",
                                area->GetID(),
                                adjacent->GetID());
                        }
                        return false;
                    }

                    if (connections.size() >= SPAWN_AI_MAX_NAV_CONNECTIONS) {
                        if (!navSnapshotFailureLogged_) {
                            navSnapshotFailureLogged_ = true;
                            smutils->LogMessage(
                                myself,
                                "Navmesh extraction rejected: connection count exceeds ABI limit %u.",
                                SPAWN_AI_MAX_NAV_CONNECTIONS);
                        }
                        return false;
                    }

                    float connectionHeightChange = 0.0f;
                    Vector portal;
                    if (!EstimatePortalCenter(
                            area,
                            adjacent,
                            static_cast<NavDirType>(direction),
                            &portal,
                            &connectionHeightChange)) {
                        if (!navSnapshotFailureLogged_) {
                            navSnapshotFailureLogged_ = true;
                            smutils->LogMessage(myself, "Navmesh extraction rejected: invalid portal estimate.");
                        }
                        return false;
                    }

                    SpawnAiNavConnectionSnapshot connection{};
                    connection.struct_size = static_cast<uint32_t>(sizeof(connection));
                    connection.from_area_id = area->GetID();
                    connection.to_area_id = adjacent->GetID();
                    // Mirror TF2's CTFBotPathCost policy for each directed
                    // adjacency. A rise at/above max jump height is impossible
                    // for this walking/jumping controller; a smaller rise
                    // needs a jump. Downward transitions remain valid (and are
                    // marked so Rust does not funnel or jump across the ledge),
                    // unless the fall exceeds TF2's death-drop height.
                    if (connectionHeightChange >= kNavSingleJumpHeight) {
                        connection.flags |= SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_UP;
                    } else if (connectionHeightChange >= kNavStepHeight) {
                        connection.flags |= SPAWN_AI_NAV_CONNECTION_JUMP_UP;
                    } else if (connectionHeightChange < -kNavDeathDropHeight) {
                        connection.flags |= SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_DROP;
                    } else if (connectionHeightChange < -kNavStepHeight) {
                        connection.flags |= SPAWN_AI_NAV_CONNECTION_DROP_DOWN;
                    }
                    connection.traversal_cost = traversalCost;
                    connection.portal_center = SpawnAiVec3{portal.x, portal.y, portal.z};
                    connections.push_back(connection);
                    connectionHeightChanges.push_back(connectionHeightChange);
                }
            }

            const size_t connectionCount = connections.size()
                - static_cast<size_t>(snapshot.first_connection);
            if (connectionCount > std::numeric_limits<uint32_t>::max()) {
                return false;
            }
            snapshot.connection_count = static_cast<uint32_t>(connectionCount);
            areas.push_back(snapshot);
        }

        navAreasSnapshot_.swap(areas);
        navConnectionsSnapshot_.swap(connections);
        navConnectionHeightChanges_.swap(connectionHeightChanges);
        navSnapshotGeneration_ = mapGeneration_;
        navSnapshotReady_ = true;
        navSnapshotFailureLogged_ = false;

        smutils->LogMessage(
            myself,
            "Copied TF2 navmesh for map generation %u: %u areas, %u walking connections.",
            mapGeneration_,
            static_cast<unsigned>(navAreasSnapshot_.size()),
            static_cast<unsigned>(navConnectionsSnapshot_.size()));
        return true;
    } catch (const std::bad_alloc &) {
        if (!navSnapshotFailureLogged_) {
            navSnapshotFailureLogged_ = true;
            smutils->LogMessage(myself, "Navmesh extraction failed: out of memory.");
        }
        return false;
    } catch (...) {
        if (!navSnapshotFailureLogged_) {
            navSnapshotFailureLogged_ = true;
            smutils->LogMessage(myself, "Navmesh extraction failed with an unexpected native exception.");
        }
        return false;
    }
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

bool TF2RustBotsExtension::GetBotHull(
    const int client,
    SpawnAiVec3 *minsOut,
    SpawnAiVec3 *maxsOut) const noexcept {
    if (minsOut == nullptr || maxsOut == nullptr || !IsBotRegistered(client)) {
        return false;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    if (gamePlayer == nullptr
        || !gamePlayer->IsConnected()
        || !gamePlayer->IsInGame()
        || !gamePlayer->IsFakeClient()) {
        return false;
    }

    IPlayerInfo *playerInfo = gamePlayer->GetPlayerInfo();
    if (playerInfo == nullptr || !playerInfo->IsConnected() || !playerInfo->IsPlayer()) {
        return false;
    }

    const Vector mins = playerInfo->GetPlayerMins();
    const Vector maxs = playerInfo->GetPlayerMaxs();
    if (!IsFiniteVector(mins)
        || !IsFiniteVector(maxs)
        || mins.x >= maxs.x
        || mins.y >= maxs.y
        || mins.z >= maxs.z) {
        return false;
    }

    *minsOut = SpawnAiVec3{mins.x, mins.y, mins.z};
    *maxsOut = SpawnAiVec3{maxs.x, maxs.y, maxs.z};
    return true;
}

bool TF2RustBotsExtension::SetBotGoal(
    const int client,
    const SpawnAiVec3 goalPosition) noexcept {
    if (!IsBotRegistered(client)
        || !std::isfinite(goalPosition.x)
        || !std::isfinite(goalPosition.y)
        || !std::isfinite(goalPosition.z)) {
        return false;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    registration.goalPosition = goalPosition;
    registration.hasGoal = true;
    return true;
}

bool TF2RustBotsExtension::ClearBotGoal(const int client) noexcept {
    if (!IsBotRegistered(client)) {
        return false;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    const bool hadGoal = registration.hasGoal;
    registration.hasGoal = false;
    registration.goalPosition = SpawnAiVec3{};
    return hadGoal;
}

bool TF2RustBotsExtension::GetNavConnectionInfo(
    const uint32_t fromAreaId,
    const uint32_t toAreaId,
    float *heightChange,
    uint32_t *flags,
    SpawnAiVec3 *portalCenter) const noexcept {
    if (!navSnapshotReady_
        || navSnapshotGeneration_ != mapGeneration_
        || heightChange == nullptr
        || flags == nullptr
        || portalCenter == nullptr
        || navConnectionHeightChanges_.size() != navConnectionsSnapshot_.size()) {
        return false;
    }

    // Match Rust's directed edge lookup, which selects the first connection
    // stored for this source/target pair.
    for (size_t index = 0; index < navConnectionsSnapshot_.size(); ++index) {
        const SpawnAiNavConnectionSnapshot &connection = navConnectionsSnapshot_[index];
        if (connection.from_area_id == fromAreaId
            && connection.to_area_id == toAreaId) {
            *heightChange = navConnectionHeightChanges_[index];
            *flags = connection.flags;
            *portalCenter = connection.portal_center;
            return true;
        }
    }
    return false;
}

SpawnAiStatus TF2RustBotsExtension::FindPathFromBot(
    const int client,
    const SpawnAiVec3 goalPosition,
    const float maxSnapDistance,
    const uint32_t maxExpansions,
    uint32_t *pathAreaIds,
    const uint32_t pathCapacity,
    uint32_t *pathCount,
    uint32_t *startAreaId,
    uint32_t *goalAreaId) noexcept {
    if (!IsBotRegistered(client)
        || pathCount == nullptr
        || startAreaId == nullptr
        || goalAreaId == nullptr
        || (pathCapacity > 0 && pathAreaIds == nullptr)) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *pathCount = 0;
    *startAreaId = 0;
    *goalAreaId = 0;

    if (!navSnapshotReady_ || navSnapshotGeneration_ != mapGeneration_) {
        return SPAWN_AI_STATUS_NO_NAVIGATION;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    if (gamePlayer == nullptr
        || !gamePlayer->IsConnected()
        || !gamePlayer->IsInGame()
        || !gamePlayer->IsFakeClient()) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    IPlayerInfo *playerInfo = gamePlayer->GetPlayerInfo();
    if (playerInfo == nullptr || !playerInfo->IsConnected() || !playerInfo->IsPlayer()) {
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    const Vector nativeOrigin = playerInfo->GetAbsOrigin();
    const SpawnAiVec3 startPosition{
        nativeOrigin.x,
        nativeOrigin.y,
        nativeOrigin.z
    };
    if (!std::isfinite(startPosition.x)
        || !std::isfinite(startPosition.y)
        || !std::isfinite(startPosition.z)
        || !std::isfinite(goalPosition.x)
        || !std::isfinite(goalPosition.y)
        || !std::isfinite(goalPosition.z)) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    // Route queries can be issued before the next bot update. Submit a
    // zero-bot world frame so Rust has the current map's immutable nav graph.
    SpawnAiWorldSnapshot world{};
    world.struct_size = static_cast<uint32_t>(sizeof(world));
    world.abi_version = SPAWN_AI_ABI_VERSION;
    world.map_generation = mapGeneration_;
    world.nav_areas = navAreasSnapshot_.data();
    world.nav_area_count = static_cast<uint32_t>(navAreasSnapshot_.size());
    world.nav_connections = navConnectionsSnapshot_.data();
    world.nav_connection_count = static_cast<uint32_t>(navConnectionsSnapshot_.size());

    SpawnAiFrameInput frame{};
    frame.struct_size = static_cast<uint32_t>(sizeof(frame));
    frame.abi_version = SPAWN_AI_ABI_VERSION;
    frame.world = &world;
    frame.bots = nullptr;
    frame.bot_count = 0;

    uint32_t ignoredActionCount = 0;
    const SpawnAiStatus syncStatus = core_.Update(
        frame,
        nullptr,
        0,
        &ignoredActionCount);
    if (syncStatus != SPAWN_AI_STATUS_OK) {
        return syncStatus;
    }

    return core_.FindPath(
        mapGeneration_,
        startPosition,
        goalPosition,
        maxSnapDistance,
        maxExpansions,
        pathAreaIds,
        pathCapacity,
        pathCount,
        startAreaId,
        goalAreaId);
}

SpawnAiStatus TF2RustBotsExtension::SetRandomBotGoal(
    const int client,
    const float minDistance,
    const float maxDistance,
    const uint64_t randomSeed,
    const double gameTimeSeconds,
    SpawnAiVec3 *goalPosition) noexcept {
    if (!IsBotRegistered(client)
        || goalPosition == nullptr
        || !std::isfinite(minDistance)
        || !std::isfinite(maxDistance)
        || !std::isfinite(gameTimeSeconds)) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }
    *goalPosition = SpawnAiVec3{};

    if (!EnsureNavigationSnapshot(gameTimeSeconds)
        || !navSnapshotReady_
        || navSnapshotGeneration_ != mapGeneration_) {
        return SPAWN_AI_STATUS_NO_NAVIGATION;
    }

    SourceMod::IGamePlayer *gamePlayer = GetCurrentGamePlayer(client);
    if (gamePlayer == nullptr
        || !gamePlayer->IsConnected()
        || !gamePlayer->IsInGame()
        || !gamePlayer->IsFakeClient()) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    IPlayerInfo *playerInfo = gamePlayer->GetPlayerInfo();
    if (playerInfo == nullptr || !playerInfo->IsConnected() || !playerInfo->IsPlayer()) {
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    const Vector nativeOrigin = playerInfo->GetAbsOrigin();
    const SpawnAiVec3 startPosition{
        nativeOrigin.x,
        nativeOrigin.y,
        nativeOrigin.z
    };
    if (!std::isfinite(startPosition.x)
        || !std::isfinite(startPosition.y)
        || !std::isfinite(startPosition.z)) {
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    // Synchronize the Rust-owned graph before asking it to choose a reachable
    // random area. This is the same zero-bot update used by the path diagnostic.
    SpawnAiWorldSnapshot world{};
    world.struct_size = static_cast<uint32_t>(sizeof(world));
    world.abi_version = SPAWN_AI_ABI_VERSION;
    world.map_generation = mapGeneration_;
    world.game_time_seconds = gameTimeSeconds;
    world.nav_areas = navAreasSnapshot_.data();
    world.nav_area_count = static_cast<uint32_t>(navAreasSnapshot_.size());
    world.nav_connections = navConnectionsSnapshot_.data();
    world.nav_connection_count = static_cast<uint32_t>(navConnectionsSnapshot_.size());

    SpawnAiFrameInput frame{};
    frame.struct_size = static_cast<uint32_t>(sizeof(frame));
    frame.abi_version = SPAWN_AI_ABI_VERSION;
    frame.world = &world;
    frame.bots = nullptr;
    frame.bot_count = 0;

    uint32_t ignoredActionCount = 0;
    const SpawnAiStatus syncStatus = core_.Update(
        frame,
        nullptr,
        0,
        &ignoredActionCount);
    if (syncStatus != SPAWN_AI_STATUS_OK) {
        return syncStatus;
    }

    uint32_t goalAreaId = 0;
    const SpawnAiStatus status = core_.PickRandomGoal(
        mapGeneration_,
        startPosition,
        minDistance,
        maxDistance,
        randomSeed,
        goalPosition,
        &goalAreaId);
    if (status != SPAWN_AI_STATUS_OK) {
        return status;
    }

    BotRegistration &registration = bots_[static_cast<size_t>(client)];
    registration.goalPosition = *goalPosition;
    registration.hasGoal = true;
    return SPAWN_AI_STATUS_OK;
}

SpawnAiStatus TF2RustBotsExtension::ProcessBotCommand(
    const int client,
    const int classId,
    const bool isGrounded,
    const uint64_t serverTick,
    const double gameTimeSeconds,
    const bool useNavigationV2,
    SpawnAiAction *actionOut) noexcept {
    if (!IsBotRegistered(client)
        || classId < 0
        || classId > 9
        || !std::isfinite(gameTimeSeconds)
        || actionOut == nullptr) {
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
    if (isGrounded) {
        player.flags |= SPAWN_AI_PLAYER_GROUNDED;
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

    if (EnsureNavigationSnapshot(gameTimeSeconds)) {
        world.nav_areas = navAreasSnapshot_.data();
        world.nav_area_count = static_cast<uint32_t>(navAreasSnapshot_.size());
        world.nav_connections = navConnectionsSnapshot_.data();
        world.nav_connection_count = static_cast<uint32_t>(navConnectionsSnapshot_.size());
    }

    SpawnAiBotInput bot{};
    bot.struct_size = static_cast<uint32_t>(sizeof(bot));
    bot.entity_index = static_cast<uint32_t>(client);
    bot.user_id = static_cast<uint32_t>(registration.userId);
    bot.team = team;
    bot.class_id = classId;
    bot.flags = SPAWN_AI_BOT_ENABLED
        | (useNavigationV2 ? SPAWN_AI_BOT_NAVIGATION_V2 : 0u);
    bot.goal_kind = registration.hasGoal
        ? SPAWN_AI_GOAL_POSITION
        : SPAWN_AI_GOAL_NONE;
    bot.goal_position = registration.goalPosition;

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

    constexpr uint32_t kSupportedActionFlags =
        SPAWN_AI_ACTION_SET_VIEW_ANGLES
        | SPAWN_AI_ACTION_SET_MOVEMENT
        | SPAWN_AI_ACTION_SET_BUTTONS;
    if (actionCount != 1
        || action.entity_index != static_cast<uint32_t>(client)
        || (action.flags & ~kSupportedActionFlags) != 0
        || !std::isfinite(action.forward_move)
        || !std::isfinite(action.side_move)
        || !std::isfinite(action.up_move)
        || !std::isfinite(action.view_angles.x)
        || !std::isfinite(action.view_angles.y)
        || !std::isfinite(action.view_angles.z)
        || !std::isfinite(action.movement_yaw)
        || ((action.flags & SPAWN_AI_ACTION_SET_BUTTONS) != 0
            && ((action.buttons_mask & ~uint64_t{0xFFFFFFFFu}) != 0
                || (action.buttons & ~action.buttons_mask) != 0))) {
        ReportSnapshotFailure(client, "Rust returned an invalid navigation action");
        return SPAWN_AI_STATUS_INVALID_DATA;
    }

    *actionOut = action;

    registration.previousOrigin = origin;
    registration.previousSampleTime = gameTimeSeconds;
    registration.hasPreviousSample = true;
    registration.failureLogged = false;

    if (registration.updateCount != 0xFFFFFFFFu) {
        ++registration.updateCount;
    }

    return SPAWN_AI_STATUS_OK;
}
