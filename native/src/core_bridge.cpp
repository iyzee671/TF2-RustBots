#include "spawn_ai/core_bridge.hpp"

#include <cstddef>

namespace spawn_ai {

CoreBridge::~CoreBridge() noexcept {
    Shutdown();
}

bool CoreBridge::Initialize() noexcept {
    if (context_ != nullptr) {
        return true;
    }

    if (spawn_ai_get_abi_version() != SPAWN_AI_ABI_VERSION) {
        return false;
    }

    context_ = spawn_ai_create();
    return context_ != nullptr;
}

void CoreBridge::Shutdown() noexcept {
    if (context_ == nullptr) {
        return;
    }

    spawn_ai_destroy(context_);
    context_ = nullptr;
}

bool CoreBridge::IsReady() const noexcept {
    return context_ != nullptr;
}

SpawnAiStatus CoreBridge::Update(
    const SpawnAiFrameInput &input,
    SpawnAiAction *actions,
    const std::uint32_t action_capacity,
    std::uint32_t *action_count) noexcept {
    if (action_count == nullptr || context_ == nullptr) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *action_count = 0;

    SpawnAiFrameOutput output{};
    output.struct_size = static_cast<std::uint32_t>(sizeof(output));
    output.abi_version = SPAWN_AI_ABI_VERSION;
    output.actions = actions;
    output.action_capacity = action_capacity;
    output.action_count = 0;

    const SpawnAiStatus status = spawn_ai_update(context_, &input, &output);
    if (status == SPAWN_AI_STATUS_OK) {
        *action_count = output.action_count;
    }
    return status;
}

SpawnAiStatus CoreBridge::FindPath(
    const std::uint32_t map_generation,
    const SpawnAiVec3 start_position,
    const SpawnAiVec3 goal_position,
    const float max_snap_distance,
    const std::uint32_t max_expansions,
    std::uint32_t *path_area_ids,
    const std::uint32_t path_capacity,
    std::uint32_t *path_count,
    std::uint32_t *start_area_id,
    std::uint32_t *goal_area_id) noexcept {
    if (context_ == nullptr
        || path_count == nullptr
        || start_area_id == nullptr
        || goal_area_id == nullptr
        || (path_capacity > 0 && path_area_ids == nullptr)) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *path_count = 0;
    *start_area_id = 0;
    *goal_area_id = 0;

    return spawn_ai_find_path(
        context_,
        map_generation,
        start_position,
        goal_position,
        max_snap_distance,
        max_expansions,
        path_area_ids,
        path_capacity,
        path_count,
        start_area_id,
        goal_area_id);
}

SpawnAiStatus CoreBridge::PickRandomGoal(
    const std::uint32_t map_generation,
    const SpawnAiVec3 start_position,
    const float min_distance,
    const float max_distance,
    const std::uint64_t random_seed,
    SpawnAiVec3 *goal_position,
    std::uint32_t *goal_area_id) noexcept {
    if (context_ == nullptr || goal_position == nullptr || goal_area_id == nullptr) {
        return SPAWN_AI_STATUS_INVALID_ARGUMENT;
    }

    *goal_position = SpawnAiVec3{};
    *goal_area_id = 0;
    return spawn_ai_pick_random_goal(
        context_,
        map_generation,
        start_position,
        min_distance,
        max_distance,
        random_seed,
        goal_position,
        goal_area_id);
}

} // namespace spawn_ai
