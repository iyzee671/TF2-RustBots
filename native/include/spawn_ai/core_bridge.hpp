#ifndef SPAWN_AI_CORE_BRIDGE_HPP
#define SPAWN_AI_CORE_BRIDGE_HPP

#include "spawn_ai.h"

#include <cstdint>

namespace spawn_ai {

// Owns the opaque Rust context. This wrapper intentionally has no dependency
// on SourceMod or TF2 so the ABI boundary can be tested independently.
class CoreBridge final {
public:
    CoreBridge() noexcept = default;
    ~CoreBridge() noexcept;

    CoreBridge(const CoreBridge &) = delete;
    CoreBridge &operator=(const CoreBridge &) = delete;
    CoreBridge(CoreBridge &&) = delete;
    CoreBridge &operator=(CoreBridge &&) = delete;

    bool Initialize() noexcept;
    void Shutdown() noexcept;
    bool IsReady() const noexcept;

    SpawnAiStatus Update(
        const SpawnAiFrameInput &input,
        SpawnAiAction *actions,
        std::uint32_t action_capacity,
        std::uint32_t *action_count) noexcept;

    SpawnAiStatus FindPath(
        std::uint32_t map_generation,
        SpawnAiVec3 start_position,
        SpawnAiVec3 goal_position,
        float max_snap_distance,
        std::uint32_t max_expansions,
        std::uint32_t *path_area_ids,
        std::uint32_t path_capacity,
        std::uint32_t *path_count,
        std::uint32_t *start_area_id,
        std::uint32_t *goal_area_id) noexcept;

    SpawnAiStatus PickRandomGoal(
        std::uint32_t map_generation,
        SpawnAiVec3 start_position,
        float min_distance,
        float max_distance,
        std::uint64_t random_seed,
        SpawnAiVec3 *goal_position,
        std::uint32_t *goal_area_id) noexcept;

private:
    SpawnAiContext *context_ = nullptr;
};

} // namespace spawn_ai

#endif // SPAWN_AI_CORE_BRIDGE_HPP
