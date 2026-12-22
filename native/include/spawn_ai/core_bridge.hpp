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

private:
    SpawnAiContext *context_ = nullptr;
};

} // namespace spawn_ai

#endif // SPAWN_AI_CORE_BRIDGE_HPP
