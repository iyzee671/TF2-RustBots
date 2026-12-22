#ifndef TF2_RUSTBOTS_EXTENSION_H
#define TF2_RUSTBOTS_EXTENSION_H

#include <smsdk_ext.h>

#include "spawn_ai/core_bridge.hpp"

#include <array>
#include <cstdint>
#include <vector>

class TF2RustBotsExtension final : public SDKExtension,
                                   private SourceMod::IClientListener {
public:
    bool SDK_OnLoad(char *error, size_t maxlength, bool late) override;
    void SDK_OnUnload() override;
    void SDK_OnAllLoaded() override;
    bool QueryRunning(char *error, size_t maxlength) override;

    void OnClientDisconnecting(int client) override;
    void OnCoreMapStart(edict_t *edictList, int edictCount, int clientMax) override;
    void OnCoreMapEnd() override;

    bool IsCoreReady() const noexcept {
        return core_.IsReady();
    }

    bool RegisterBot(int client) noexcept;
    bool UnregisterBot(int client) noexcept;
    bool IsBotRegistered(int client) const noexcept;
    uint32_t GetBotUpdateCount(int client) const noexcept;
    bool GetBotHull(int client, SpawnAiVec3 *mins, SpawnAiVec3 *maxs) const noexcept;
    bool SetBotGoal(int client, SpawnAiVec3 goalPosition) noexcept;
    bool ClearBotGoal(int client) noexcept;
    bool GetNavConnectionInfo(
        uint32_t fromAreaId,
        uint32_t toAreaId,
        float *heightChange,
        uint32_t *flags,
        SpawnAiVec3 *portalCenter) const noexcept;

    SpawnAiStatus FindPathFromBot(
        int client,
        SpawnAiVec3 goalPosition,
        float maxSnapDistance,
        uint32_t maxExpansions,
        uint32_t *pathAreaIds,
        uint32_t pathCapacity,
        uint32_t *pathCount,
        uint32_t *startAreaId,
        uint32_t *goalAreaId) noexcept;

    SpawnAiStatus SetRandomBotGoal(
        int client,
        float minDistance,
        float maxDistance,
        uint64_t randomSeed,
        double gameTimeSeconds,
        SpawnAiVec3 *goalPosition) noexcept;

    SpawnAiStatus ProcessBotCommand(
        int client,
        int classId,
        bool isGrounded,
        uint64_t serverTick,
        double gameTimeSeconds,
        bool useNavigationV2,
        SpawnAiAction *actionOut) noexcept;

private:
    struct BotRegistration {
        bool registered = false;
        int userId = 0;
        unsigned int serial = 0;
        uint32_t updateCount = 0;
        SpawnAiVec3 previousOrigin{};
        double previousSampleTime = 0.0;
        bool hasPreviousSample = false;
        bool failureLogged = false;
        bool hasGoal = false;
        SpawnAiVec3 goalPosition{};
    };

    static constexpr size_t kMaxTrackedClients = SPAWN_AI_MAX_PLAYERS + 1;

    bool IsValidClientIndex(int client) const noexcept;
    SourceMod::IGamePlayer *GetCurrentGamePlayer(int client) const noexcept;
    void ClearBotRegistration(int client) noexcept;
    void ClearAllBotRegistrations() noexcept;
    void ReportSnapshotFailure(int client, const char *reason) noexcept;

    bool InitializeNavMeshAccess() noexcept;
    void ShutdownNavMeshAccess() noexcept;
    bool EnsureNavigationSnapshot(double gameTimeSeconds) noexcept;
    bool BuildNavigationSnapshot() noexcept;
    void ClearNavigationSnapshot() noexcept;

    spawn_ai::CoreBridge core_;
    std::array<BotRegistration, kMaxTrackedClients> bots_{};
    SourceMod::IGameConfig *navGameConfig_ = nullptr;
    void *navAreasVector_ = nullptr;
    std::vector<SpawnAiNavAreaSnapshot> navAreasSnapshot_;
    std::vector<SpawnAiNavConnectionSnapshot> navConnectionsSnapshot_;
    std::vector<float> navConnectionHeightChanges_;
    uint32_t navSnapshotGeneration_ = 0;
    double nextNavSnapshotAttemptTime_ = 0.0;
    bool navSnapshotReady_ = false;
    bool navSnapshotFailureLogged_ = false;
    uint32_t mapGeneration_ = 1;
};

extern TF2RustBotsExtension g_TF2RustBots;

#endif // TF2_RUSTBOTS_EXTENSION_H
