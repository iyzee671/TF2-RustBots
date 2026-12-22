//! Rust mirror of the public C ABI in `abi/spawn_ai.h`.
//!
//! Keep field order, integer widths, pointer constness and repr(C) in sync
//! with the header. Do not put Rust-owned containers or engine objects here.

pub const ABI_VERSION: u32 = 3;
pub const MAX_BOTS_PER_TICK: u32 = 64;
pub const MAX_PLAYERS: u32 = 128;
pub const MAX_NAV_AREAS: u32 = 65_536;
pub const MAX_NAV_CONNECTIONS: u32 = 524_288;

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARGUMENT: i32 = 1;
pub const STATUS_ABI_MISMATCH: i32 = 2;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 3;
pub const STATUS_INVALID_DATA: i32 = 4;
pub const STATUS_INTERNAL_ERROR: i32 = 5;
pub const STATUS_NO_NAVIGATION: i32 = 6;
pub const STATUS_POSITION_NOT_ON_NAV: i32 = 7;
pub const STATUS_NO_PATH: i32 = 8;
pub const STATUS_EXPANSION_LIMIT: i32 = 9;

pub const SPAWN_AI_PLAYER_ALIVE: u32 = 1 << 0;
pub const SPAWN_AI_PLAYER_GROUNDED: u32 = 1 << 2;
pub const SPAWN_AI_BOT_ENABLED: u32 = 1 << 0;
pub const SPAWN_AI_BOT_NAVIGATION_V2: u32 = 1 << 3;
pub const SPAWN_AI_GOAL_NONE: u32 = 0;
pub const SPAWN_AI_GOAL_POSITION: u32 = 1;
pub const SPAWN_AI_ACTION_SET_VIEW_ANGLES: u32 = 1 << 0;
pub const SPAWN_AI_ACTION_SET_MOVEMENT: u32 = 1 << 1;
pub const SPAWN_AI_ACTION_SET_BUTTONS: u32 = 1 << 2;
pub const SPAWN_AI_NAV_JUMP: u32 = 1 << 2;
pub const SPAWN_AI_NAV_OBSTACLE_TOP: u32 = 1 << 7;
pub const SPAWN_AI_NAV_NO_JUMP: u32 = 1 << 8;
pub const SPAWN_AI_NAV_STAIRS: u32 = 1 << 9;
pub const SPAWN_AI_NAV_AVOID: u32 = 1 << 10;
pub const SPAWN_AI_NAV_PRECISE: u32 = 1 << 11;
pub const SPAWN_AI_NAV_CONNECTION_JUMP_UP: u32 = 1 << 0;
pub const SPAWN_AI_NAV_CONNECTION_DROP_DOWN: u32 = 1 << 1;
pub const SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_UP: u32 = 1 << 2;
pub const SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_DROP: u32 = 1 << 3;

pub const SPAWN_AI_DEBUG_NONE: u32 = 0;
pub const SPAWN_AI_DEBUG_MOVING: u32 = 1;
pub const SPAWN_AI_DEBUG_FAILED_LATCHED: u32 = 2;
pub const SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND: u32 = 3;
pub const SPAWN_AI_DEBUG_CURRENT_AREA_NOT_FOUND: u32 = 4;
pub const SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED: u32 = 5;
pub const SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED: u32 = 6;
pub const SPAWN_AI_DEBUG_STEERING_TARGET_REBUILD_FAILED: u32 = 7;
pub const SPAWN_AI_DEBUG_STEERING_TARGET_MISSING: u32 = 8;
pub const SPAWN_AI_DEBUG_GOAL_REACHED: u32 = 9;
pub const SPAWN_AI_DEBUG_REACHED_HOLD: u32 = 10;
pub const SPAWN_AI_DEBUG_TARGET_AT_POSITION: u32 = 11;
pub const SPAWN_AI_DEBUG_STUCK_JUMP: u32 = 12;
pub const SPAWN_AI_DEBUG_STUCK_REPLANNED: u32 = 13;
pub const SPAWN_AI_DEBUG_NO_ALTERNATE_ROUTE: u32 = 14;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SpawnAiVec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiPlayerSnapshot {
    pub struct_size: u32,
    pub entity_index: u32,
    pub user_id: u32,
    pub team: i32,
    pub class_id: i32,
    pub flags: u32,
    pub health: i32,
    pub max_health: i32,
    pub origin: SpawnAiVec3,
    pub velocity: SpawnAiVec3,
    pub eye_angles: SpawnAiVec3,
    pub active_weapon_definition_index: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiNavAreaSnapshot {
    pub struct_size: u32,
    pub area_id: u32,
    pub flags: u32,
    pub first_connection: u32,
    pub connection_count: u32,
    pub center: SpawnAiVec3,
    pub half_width: f32,
    pub half_depth: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiNavConnectionSnapshot {
    pub struct_size: u32,
    pub from_area_id: u32,
    pub to_area_id: u32,
    pub flags: u32,
    pub traversal_cost: f32,
    pub portal_center: SpawnAiVec3,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiWorldSnapshot {
    pub struct_size: u32,
    pub abi_version: u32,
    pub server_tick: u64,
    pub map_generation: u32,
    pub reserved: u32,
    pub game_time_seconds: f64,
    pub players: *const SpawnAiPlayerSnapshot,
    pub player_count: u32,
    pub nav_areas: *const SpawnAiNavAreaSnapshot,
    pub nav_area_count: u32,
    pub nav_connections: *const SpawnAiNavConnectionSnapshot,
    pub nav_connection_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiBotInput {
    pub struct_size: u32,
    pub entity_index: u32,
    pub user_id: u32,
    pub team: i32,
    pub class_id: i32,
    pub flags: u32,
    pub goal_kind: u32,
    pub target_entity_index: u32,
    pub reserved: u32,
    pub goal_position: SpawnAiVec3,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpawnAiFrameInput {
    pub struct_size: u32,
    pub abi_version: u32,
    pub world: *const SpawnAiWorldSnapshot,
    pub bots: *const SpawnAiBotInput,
    pub bot_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SpawnAiAction {
    pub struct_size: u32,
    pub entity_index: u32,
    pub flags: u32,
    pub buttons_mask: u64,
    pub buttons: u64,
    pub weapon_definition_index: i32,
    pub navigation_debug_reason: u32,
    pub forward_move: f32,
    pub side_move: f32,
    pub up_move: f32,
    pub view_angles: SpawnAiVec3,
    pub movement_yaw: f32,
}

#[repr(C)]
pub struct SpawnAiFrameOutput {
    pub struct_size: u32,
    pub abi_version: u32,
    pub actions: *mut SpawnAiAction,
    pub action_capacity: u32,
    pub action_count: u32,
}
