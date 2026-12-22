#ifndef SPAWN_AI_ABI_H
#define SPAWN_AI_ABI_H

/*
 * Public C ABI shared by the C++ SourceMod extension and the Rust AI core.
 * Keep this header and rust/src/abi.rs in sync. All structs are plain-data
 * records. Pointers are borrowed only for the duration of spawn_ai_update().
 */

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SPAWN_AI_ABI_VERSION 3u
#define SPAWN_AI_MAX_BOTS_PER_TICK 64u
#define SPAWN_AI_MAX_PLAYERS 128u
#define SPAWN_AI_MAX_NAV_AREAS 65536u
#define SPAWN_AI_MAX_NAV_CONNECTIONS 524288u

typedef struct SpawnAiContext SpawnAiContext;

typedef enum SpawnAiStatus {
    SPAWN_AI_STATUS_OK = 0,
    SPAWN_AI_STATUS_INVALID_ARGUMENT = 1,
    SPAWN_AI_STATUS_ABI_MISMATCH = 2,
    SPAWN_AI_STATUS_BUFFER_TOO_SMALL = 3,
    SPAWN_AI_STATUS_INVALID_DATA = 4,
    SPAWN_AI_STATUS_INTERNAL_ERROR = 5,
    SPAWN_AI_STATUS_NO_NAVIGATION = 6,
    SPAWN_AI_STATUS_POSITION_NOT_ON_NAV = 7,
    SPAWN_AI_STATUS_NO_PATH = 8,
    SPAWN_AI_STATUS_EXPANSION_LIMIT = 9
} SpawnAiStatus;

typedef struct SpawnAiVec3 {
    float x;
    float y;
    float z;
} SpawnAiVec3;

/* SpawnAiPlayerSnapshot.flags */
enum SpawnAiPlayerFlags {
    SPAWN_AI_PLAYER_ALIVE = 1u << 0,
    SPAWN_AI_PLAYER_FAKE_CLIENT = 1u << 1,
    SPAWN_AI_PLAYER_GROUNDED = 1u << 2,
    SPAWN_AI_PLAYER_DUCKING = 1u << 3,
    SPAWN_AI_PLAYER_INVULNERABLE = 1u << 4,
    SPAWN_AI_PLAYER_CARRYING_OBJECTIVE = 1u << 5
};

typedef struct SpawnAiPlayerSnapshot {
    uint32_t struct_size;
    uint32_t entity_index;
    uint32_t user_id;
    int32_t team;
    int32_t class_id;
    uint32_t flags;
    int32_t health;
    int32_t max_health;
    SpawnAiVec3 origin;
    SpawnAiVec3 velocity;
    SpawnAiVec3 eye_angles;
    uint32_t active_weapon_definition_index;
    uint32_t reserved;
} SpawnAiPlayerSnapshot;

/* SpawnAiNavAreaSnapshot.flags */
enum SpawnAiNavAreaFlags {
    SPAWN_AI_NAV_BLOCKED = 1u << 0,
    SPAWN_AI_NAV_CROUCH = 1u << 1,
    SPAWN_AI_NAV_JUMP = 1u << 2,
    SPAWN_AI_NAV_LADDER = 1u << 3,
    SPAWN_AI_NAV_RED_SPAWN = 1u << 4,
    SPAWN_AI_NAV_BLUE_SPAWN = 1u << 5,
    SPAWN_AI_NAV_SETUP_GATE = 1u << 6,
    /* TF2 NAV_MESH_OBSTACLE_TOP; the nav editor displays this as OBSTACLE. */
    SPAWN_AI_NAV_OBSTACLE_TOP = 1u << 7,
    SPAWN_AI_NAV_NO_JUMP = 1u << 8,
    SPAWN_AI_NAV_STAIRS = 1u << 9,
    SPAWN_AI_NAV_AVOID = 1u << 10,
    SPAWN_AI_NAV_PRECISE = 1u << 11
};

typedef struct SpawnAiNavAreaSnapshot {
    uint32_t struct_size;
    uint32_t area_id;
    uint32_t flags;
    uint32_t first_connection;
    uint32_t connection_count;
    SpawnAiVec3 center;
    float half_width;
    float half_depth;
} SpawnAiNavAreaSnapshot;

enum SpawnAiNavConnectionFlags {
    SPAWN_AI_NAV_CONNECTION_JUMP_UP = 1u << 0,
    SPAWN_AI_NAV_CONNECTION_DROP_DOWN = 1u << 1,
    SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_UP = 1u << 2,
    SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_DROP = 1u << 3
};

typedef struct SpawnAiNavConnectionSnapshot {
    uint32_t struct_size;
    uint32_t from_area_id;
    uint32_t to_area_id;
    uint32_t flags;
    float traversal_cost;
    SpawnAiVec3 portal_center;
} SpawnAiNavConnectionSnapshot;

typedef struct SpawnAiWorldSnapshot {
    uint32_t struct_size;
    uint32_t abi_version;
    uint64_t server_tick;
    uint32_t map_generation;
    uint32_t reserved;
    double game_time_seconds;
    const SpawnAiPlayerSnapshot *players;
    uint32_t player_count;
    const SpawnAiNavAreaSnapshot *nav_areas;
    uint32_t nav_area_count;
    const SpawnAiNavConnectionSnapshot *nav_connections;
    uint32_t nav_connection_count;
} SpawnAiWorldSnapshot;

/* SpawnAiBotInput.flags */
enum SpawnAiBotIntentFlags {
    SPAWN_AI_BOT_ENABLED = 1u << 0,
    SPAWN_AI_BOT_COMBAT_ACTIVE = 1u << 1,
    SPAWN_AI_BOT_HOLD_POSITION = 1u << 2,
    /* Opt in to the experimental portal-based Navigation V2 follower. */
    SPAWN_AI_BOT_NAVIGATION_V2 = 1u << 3
};

typedef enum SpawnAiGoalKind {
    SPAWN_AI_GOAL_NONE = 0,
    SPAWN_AI_GOAL_POSITION = 1,
    SPAWN_AI_GOAL_ENTITY = 2
} SpawnAiGoalKind;

typedef struct SpawnAiBotInput {
    uint32_t struct_size;
    uint32_t entity_index;
    uint32_t user_id;
    int32_t team;
    int32_t class_id;
    uint32_t flags;
    uint32_t goal_kind;
    uint32_t target_entity_index;
    uint32_t reserved;
    SpawnAiVec3 goal_position;
} SpawnAiBotInput;

typedef struct SpawnAiFrameInput {
    uint32_t struct_size;
    uint32_t abi_version;
    const SpawnAiWorldSnapshot *world;
    const SpawnAiBotInput *bots;
    uint32_t bot_count;
} SpawnAiFrameInput;

/* SpawnAiAction.flags */
enum SpawnAiActionFlags {
    SPAWN_AI_ACTION_SET_VIEW_ANGLES = 1u << 0,
    SPAWN_AI_ACTION_SET_MOVEMENT = 1u << 1,
    SPAWN_AI_ACTION_SET_BUTTONS = 1u << 2,
    SPAWN_AI_ACTION_SELECT_WEAPON = 1u << 3
};

/* SpawnAiAction.navigation_debug_reason: read-only Rust navigation diagnostic. */
typedef enum SpawnAiNavigationDebugReason {
    SPAWN_AI_DEBUG_NONE = 0,
    SPAWN_AI_DEBUG_MOVING = 1,
    SPAWN_AI_DEBUG_FAILED_LATCHED = 2,
    SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND = 3,
    SPAWN_AI_DEBUG_CURRENT_AREA_NOT_FOUND = 4,
    SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED = 5,
    SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED = 6,
    SPAWN_AI_DEBUG_STEERING_TARGET_REBUILD_FAILED = 7,
    SPAWN_AI_DEBUG_STEERING_TARGET_MISSING = 8,
    SPAWN_AI_DEBUG_GOAL_REACHED = 9,
    SPAWN_AI_DEBUG_REACHED_HOLD = 10,
    SPAWN_AI_DEBUG_TARGET_AT_POSITION = 11,
    SPAWN_AI_DEBUG_STUCK_JUMP = 12,
    SPAWN_AI_DEBUG_STUCK_REPLANNED = 13,
    SPAWN_AI_DEBUG_NO_ALTERNATE_ROUTE = 14
} SpawnAiNavigationDebugReason;

typedef struct SpawnAiAction {
    uint32_t struct_size;
    uint32_t entity_index;
    uint32_t flags;
    uint64_t buttons_mask;
    uint64_t buttons;
    int32_t weapon_definition_index;
    uint32_t navigation_debug_reason;
    float forward_move;
    float side_move;
    float up_move;
    SpawnAiVec3 view_angles;
    /* World-space heading used for movement; independent from view_angles. */
    float movement_yaw;
} SpawnAiAction;

typedef struct SpawnAiFrameOutput {
    uint32_t struct_size;
    uint32_t abi_version;
    SpawnAiAction *actions;
    uint32_t action_capacity;
    uint32_t action_count;
} SpawnAiFrameOutput;

/* ABI functions. No exception/panic may cross this boundary. */
uint32_t spawn_ai_get_abi_version(void);
SpawnAiContext *spawn_ai_create(void);
void spawn_ai_destroy(SpawnAiContext *context);
SpawnAiStatus spawn_ai_update(
    SpawnAiContext *context,
    const SpawnAiFrameInput *input,
    SpawnAiFrameOutput *output);

/*
 * Query the cached Rust-owned navigation graph. Start and goal are world
 * positions; the graph snaps each to its nearest area within max_snap_distance.
 * The ordered route is copied into caller-owned path_area_ids.
 */
SpawnAiStatus spawn_ai_find_path(
    SpawnAiContext *context,
    uint32_t map_generation,
    SpawnAiVec3 start_position,
    SpawnAiVec3 goal_position,
    float max_snap_distance,
    uint32_t max_expansions,
    uint32_t *path_area_ids,
    uint32_t path_capacity,
    uint32_t *path_count,
    uint32_t *start_area_id,
    uint32_t *goal_area_id);

/*
 * Select a pseudo-random area centre reachable from start_position through
 * directed navmesh connections. The preferred XY distance band is used when
 * possible; smaller maps fall back to another reachable area.
 */
SpawnAiStatus spawn_ai_pick_random_goal(
    SpawnAiContext *context,
    uint32_t map_generation,
    SpawnAiVec3 start_position,
    float min_distance,
    float max_distance,
    uint64_t random_seed,
    SpawnAiVec3 *goal_position,
    uint32_t *goal_area_id);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* SPAWN_AI_ABI_H */
