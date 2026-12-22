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

} // namespace spawn_ai
