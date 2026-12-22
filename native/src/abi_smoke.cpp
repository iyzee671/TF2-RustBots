#include "spawn_ai/core_bridge.hpp"

#include <cstdint>
#include <iostream>

int main() {
    spawn_ai::CoreBridge core;
    if (!core.Initialize()) {
        std::cerr << "Failed to create Rust AI context or ABI version mismatch\n";
        return 1;
    }

    SpawnAiWorldSnapshot world{};
    world.struct_size = static_cast<std::uint32_t>(sizeof(world));
    world.abi_version = SPAWN_AI_ABI_VERSION;
    world.server_tick = 1;
    world.map_generation = 1;
    world.game_time_seconds = 0.0;

    SpawnAiBotInput bot{};
    bot.struct_size = static_cast<std::uint32_t>(sizeof(bot));
    bot.entity_index = 1;
    bot.team = 2;
    bot.class_id = 1;
    bot.flags = SPAWN_AI_BOT_ENABLED;

    SpawnAiFrameInput input{};
    input.struct_size = static_cast<std::uint32_t>(sizeof(input));
    input.abi_version = SPAWN_AI_ABI_VERSION;
    input.world = &world;
    input.bots = &bot;
    input.bot_count = 1;

    SpawnAiAction action{};
    std::uint32_t action_count = 0;
    const SpawnAiStatus status = core.Update(input, &action, 1, &action_count);

    if (status != SPAWN_AI_STATUS_OK) {
        std::cerr << "spawn_ai_update failed with status " << static_cast<int>(status) << '\n';
        return 2;
    }
    if (action_count != 1 || action.entity_index != bot.entity_index || action.flags != 0) {
        std::cerr << "Unexpected first-milestone action buffer contents\n";
        return 3;
    }

    core.Shutdown();
    std::cout << "TF2-RustBots ABI smoke test passed (version "
              << SPAWN_AI_ABI_VERSION << ")\n";
    return 0;
}
