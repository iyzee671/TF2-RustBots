#include "spawn_ai/core_bridge.hpp"

#include <cmath>
#include <cstdint>
#include <iostream>

int main() {
    spawn_ai::CoreBridge core;
    if (!core.Initialize()) {
        std::cerr << "Failed to create Rust AI context or ABI version mismatch\n";
        return 1;
    }

    SpawnAiNavAreaSnapshot areas[3]{};
    const std::uint32_t ids[3] = {101, 102, 103};
    const float centers[3] = {0.0f, 64.0f, 128.0f};
    for (std::uint32_t index = 0; index < 3; ++index) {
        areas[index].struct_size = static_cast<std::uint32_t>(sizeof(SpawnAiNavAreaSnapshot));
        areas[index].area_id = ids[index];
        areas[index].first_connection = index;
        areas[index].connection_count = index < 2 ? 1u : 0u;
        areas[index].center = SpawnAiVec3{centers[index], 0.0f, 0.0f};
        areas[index].half_width = 16.0f;
        areas[index].half_depth = 16.0f;
    }
    SpawnAiNavConnectionSnapshot connections[2]{};
    for (std::uint32_t index = 0; index < 2; ++index) {
        connections[index].struct_size =
            static_cast<std::uint32_t>(sizeof(SpawnAiNavConnectionSnapshot));
        connections[index].from_area_id = ids[index];
        connections[index].to_area_id = ids[index + 1];
        connections[index].traversal_cost = 64.0f;
        if (index == 0) {
            // This route transition is jump-required even though neither
            // connected nav area carries NAV_MESH_JUMP.
            connections[index].flags = SPAWN_AI_NAV_CONNECTION_JUMP_UP;
        }
        connections[index].portal_center = SpawnAiVec3{centers[index] + 32.0f, 0.0f, 0.0f};
    }

    SpawnAiWorldSnapshot world{};
    world.struct_size = static_cast<std::uint32_t>(sizeof(world));
    world.abi_version = SPAWN_AI_ABI_VERSION;
    world.server_tick = 1;
    world.map_generation = 1;
    world.game_time_seconds = 0.0;

    SpawnAiPlayerSnapshot player{};
    player.struct_size = static_cast<std::uint32_t>(sizeof(player));
    player.entity_index = 1;
    player.user_id = 1;
    player.team = 2;
    player.class_id = 1;
    player.flags = SPAWN_AI_PLAYER_ALIVE
        | SPAWN_AI_PLAYER_FAKE_CLIENT
        | SPAWN_AI_PLAYER_GROUNDED;
    player.health = 125;
    player.max_health = 125;
    player.origin = SpawnAiVec3{2.0f, 0.0f, 0.0f};
    player.eye_angles = SpawnAiVec3{0.0f, 0.0f, 0.0f};
    world.players = &player;
    world.player_count = 1;
    world.nav_areas = areas;
    world.nav_area_count = 3;
    world.nav_connections = connections;
    world.nav_connection_count = 2;

    SpawnAiBotInput bot{};
    bot.struct_size = static_cast<std::uint32_t>(sizeof(bot));
    bot.entity_index = 1;
    bot.user_id = player.user_id;
    bot.team = 2;
    bot.class_id = 1;
    bot.flags = SPAWN_AI_BOT_ENABLED;
    bot.goal_kind = SPAWN_AI_GOAL_POSITION;
    bot.goal_position = SpawnAiVec3{126.0f, 0.0f, 0.0f};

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
    const std::uint32_t expected_action_flags =
        SPAWN_AI_ACTION_SET_VIEW_ANGLES
        | SPAWN_AI_ACTION_SET_MOVEMENT
        | SPAWN_AI_ACTION_SET_BUTTONS;
    if (action_count != 1
        || action.entity_index != bot.entity_index
        || action.flags != expected_action_flags
        || action.forward_move <= 0.0f
        || action.side_move != 0.0f
        || action.up_move != 0.0f
        || action.buttons_mask != (1ull << 1)
        || action.buttons != (1ull << 1)
        || action.navigation_debug_reason != SPAWN_AI_DEBUG_MOVING
        || std::abs(action.view_angles.y) > 0.001f
        || std::abs(action.movement_yaw) > 0.001f) {
        std::cerr << "Rust did not return the expected first route-following action\n";
        return 3;
    }

    const SpawnAiVec3 start{2.0f, 0.0f, 0.0f};
    const SpawnAiVec3 goal{126.0f, 0.0f, 0.0f};
    std::uint32_t route[4]{};
    std::uint32_t route_count = 0;
    std::uint32_t start_area_id = 0;
    std::uint32_t goal_area_id = 0;
    const SpawnAiStatus route_status = core.FindPath(
        world.map_generation,
        start,
        goal,
        32.0f,
        64,
        route,
        4,
        &route_count,
        &start_area_id,
        &goal_area_id);

    if (route_status != SPAWN_AI_STATUS_OK
        || start_area_id != 101
        || goal_area_id != 103
        || route_count != 3
        || route[0] != 101
        || route[1] != 102
        || route[2] != 103) {
        std::cerr << "Rust path query failed with status "
                  << static_cast<int>(route_status)
                  << " (start " << start_area_id
                  << ", goal " << goal_area_id
                  << ", count " << route_count << ")\n";
        return 4;
    }

    SpawnAiVec3 randomGoal{};
    std::uint32_t randomGoalAreaId = 0;
    const SpawnAiStatus randomGoalStatus = core.PickRandomGoal(
        world.map_generation,
        start,
        32.0f,
        200.0f,
        0x12345678u,
        &randomGoal,
        &randomGoalAreaId);
    if (randomGoalStatus != SPAWN_AI_STATUS_OK
        || (randomGoalAreaId != 102 && randomGoalAreaId != 103)
        || (randomGoal.x != 64.0f && randomGoal.x != 128.0f)
        || randomGoal.y != 0.0f
        || randomGoal.z != 0.0f) {
        std::cerr << "Rust random reachable goal query failed with status "
                  << static_cast<int>(randomGoalStatus)
                  << " (area " << randomGoalAreaId << ")\n";
        return 5;
    }

    core.Shutdown();
    std::cout << "TF2-RustBots ABI and route-query smoke test passed (version "
              << SPAWN_AI_ABI_VERSION << ")\n";
    return 0;
}
