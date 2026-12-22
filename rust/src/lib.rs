#![deny(unsafe_op_in_unsafe_fn)]

mod abi;
mod navigation;
mod navigation_v2;

use abi::{
    SpawnAiAction, SpawnAiBotInput, SpawnAiFrameInput, SpawnAiFrameOutput,
    SpawnAiNavAreaSnapshot, SpawnAiNavConnectionSnapshot, SpawnAiPlayerSnapshot,
    SpawnAiWorldSnapshot,
    ABI_VERSION, MAX_BOTS_PER_TICK, MAX_NAV_AREAS, MAX_NAV_CONNECTIONS,
    MAX_PLAYERS, STATUS_ABI_MISMATCH, STATUS_BUFFER_TOO_SMALL,
    STATUS_EXPANSION_LIMIT, STATUS_INTERNAL_ERROR, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_DATA, STATUS_NO_NAVIGATION, STATUS_NO_PATH,
    STATUS_OK, STATUS_POSITION_NOT_ON_NAV, SPAWN_AI_BOT_ENABLED,
    SPAWN_AI_BOT_NAVIGATION_V2,
    SPAWN_AI_GOAL_NONE, SPAWN_AI_GOAL_POSITION, SPAWN_AI_PLAYER_ALIVE,
    SPAWN_AI_PLAYER_GROUNDED, SPAWN_AI_NAV_JUMP,
    SPAWN_AI_ACTION_SET_BUTTONS, SPAWN_AI_ACTION_SET_MOVEMENT,
    SPAWN_AI_ACTION_SET_VIEW_ANGLES,
    SPAWN_AI_DEBUG_NONE,
    SPAWN_AI_DEBUG_MOVING,
    SPAWN_AI_DEBUG_FAILED_LATCHED,
    SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND,
    SPAWN_AI_DEBUG_CURRENT_AREA_NOT_FOUND,
    SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED,
    SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED,
    SPAWN_AI_DEBUG_STEERING_TARGET_REBUILD_FAILED,
    SPAWN_AI_DEBUG_STEERING_TARGET_MISSING,
    SPAWN_AI_DEBUG_GOAL_REACHED,
    SPAWN_AI_DEBUG_REACHED_HOLD,
    SPAWN_AI_DEBUG_TARGET_AT_POSITION,
    SPAWN_AI_DEBUG_STUCK_JUMP,
    SPAWN_AI_DEBUG_STUCK_REPLANNED,
    SPAWN_AI_DEBUG_NO_ALTERNATE_ROUTE,
};
use core::mem::size_of;
use navigation::{NavGraph, PathSearchResult};
use navigation_v2::{
    PortalFollower, ProgressStatus, ProgressTracker, RecoveryController, RecoveryDirective,
};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

const BOT_NAV_SNAP_DISTANCE: f32 = 512.0;
const BOT_NAV_MAX_EXPANSIONS: usize = 8192;
const BOT_NAV_FALLBACK_MAX_EXPANSIONS: usize = 8192;
const BOT_NAV_MOVE_SPEED: f32 = 300.0;
const BOT_NAV_GOAL_TOLERANCE: f32 = 36.0;
const BOT_NAV_STUCK_TIMEOUT_SECONDS: f64 = 0.45;
const BOT_NAV_PROGRESS_DISTANCE: f32 = 16.0;
const BOT_NAV_STUCK_JUMP_ATTEMPTS: u8 = 1;
const BOT_NAV_JUMP_TRIGGER_DISTANCE: f32 = 64.0;
const BOT_NAV_BUTTON_JUMP: u64 = 1 << 1;
const BOT_NAV_V2_MAX_YAW_RATE: f32 = 540.0;
const BOT_NAV_V2_TARGET_RESPONSE_SECONDS: f32 = 0.04;
const BOT_NAV_V2_YAW_RESPONSE_SECONDS: f32 = 0.06;
const BOT_NAV_V2_SPEED_ACCEL_RESPONSE_SECONDS: f32 = 0.16;
const BOT_NAV_V2_SPEED_BRAKE_RESPONSE_SECONDS: f32 = 0.06;

#[derive(Default)]
struct BotNavigationState {
    user_id: u32,
    has_goal: bool,
    goal_position: abi::SpawnAiVec3,
    goal_area_id: u32,
    route: Vec<u32>,
    next_area_index: usize,
    last_current_area: Option<u32>,
    avoided_edges: Vec<(u32, u32)>,
    jump_attempted_transition: Option<(u32, u32)>,
    stuck_jump_attempts: u8,
    progress_transition: Option<(u32, u32)>,
    best_progress_distance: f32,
    last_route_position: abi::SpawnAiVec3,
    has_route_position: bool,
    last_progress_time: f64,
    has_progress_sample: bool,
    failed: bool,
    reached: bool,
    failure_reason: u32,
    last_movement_yaw: Option<f32>,
}

#[derive(Default)]
struct BotNavigationV2State {
    user_id: u32,
    has_goal: bool,
    goal_position: abi::SpawnAiVec3,
    goal_area_id: u32,
    follower: Option<PortalFollower>,
    progress: ProgressTracker,
    recovery: RecoveryController,
    next_route_retry_time: f64,
    jump_attempted_transition: Option<(u32, u32)>,
    last_transition: Option<(u32, u32)>,
    reached: bool,
    smoothed_target: Option<abi::SpawnAiVec3>,
    smoothed_yaw: Option<f32>,
    smoothed_speed_scale: Option<f32>,
    last_steering_time: Option<f64>,
}

/// Opaque per-server AI context. Engine pointers and SourceMod handles must
/// never be stored here. The navigation cache contains only Rust-owned data.
#[repr(C)]
pub struct SpawnAiContext {
    update_count: u64,
    last_map_generation: u32,
    has_map_generation: bool,
    navigation: Option<NavGraph>,
    bot_navigation: HashMap<u32, BotNavigationState>,
    bot_navigation_v2: HashMap<u32, BotNavigationV2State>,
}

impl SpawnAiContext {
    fn new() -> Self {
        Self {
            update_count: 0,
            last_map_generation: 0,
            has_map_generation: false,
            navigation: None,
            bot_navigation: HashMap::new(),
            bot_navigation_v2: HashMap::new(),
        }
    }

    fn action_for_bot(
        &mut self,
        bot: &SpawnAiBotInput,
        player: Option<&SpawnAiPlayerSnapshot>,
        game_time_seconds: f64,
    ) -> SpawnAiAction {
        let mut action = stopped_action(bot.entity_index);

        if bot.goal_kind == SPAWN_AI_GOAL_NONE {
            self.bot_navigation.remove(&bot.entity_index);
            self.bot_navigation_v2.remove(&bot.entity_index);
            return action;
        }

        if bot.goal_kind != SPAWN_AI_GOAL_POSITION
            || bot.flags & SPAWN_AI_BOT_ENABLED == 0
        {
            return action;
        }

        let Some(player) = player else {
            return action;
        };
        if !game_time_seconds.is_finite()
            || player.struct_size < size_of::<SpawnAiPlayerSnapshot>() as u32
            || player.user_id != bot.user_id
            || player.entity_index != bot.entity_index
            || player.flags & SPAWN_AI_PLAYER_ALIVE == 0
            || !is_finite_vec3(player.origin)
            || !is_finite_vec3(bot.goal_position)
        {
            return action;
        }

        let Some(graph) = self.navigation.as_ref() else {
            return action;
        };

        if bot.flags & SPAWN_AI_BOT_NAVIGATION_V2 != 0 {
            self.bot_navigation.remove(&bot.entity_index);
            return action_for_bot_v2(
                graph,
                &mut self.bot_navigation_v2,
                bot,
                player,
                game_time_seconds,
            );
        }
        self.bot_navigation_v2.remove(&bot.entity_index);

        let state = self.bot_navigation.entry(bot.entity_index).or_default();
        let same_identity = state.user_id == bot.user_id;
        let same_goal = state.has_goal
            && distance_squared(state.goal_position, bot.goal_position) <= 1.0;
        if !same_identity || !same_goal {
            *state = BotNavigationState {
                user_id: bot.user_id,
                has_goal: true,
                goal_position: bot.goal_position,
                ..BotNavigationState::default()
            };
        }

        if state.failed {
            action.navigation_debug_reason = if state.failure_reason != SPAWN_AI_DEBUG_NONE {
                state.failure_reason
            } else {
                SPAWN_AI_DEBUG_FAILED_LATCHED
            };
            return action;
        }

        if state.goal_area_id == 0 {
            let Some(goal_area_id) = graph.find_nearest_area(
                state.goal_position,
                BOT_NAV_SNAP_DISTANCE,
            ) else {
                state.failed = true;
                state.failure_reason = SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND;
                action.navigation_debug_reason = SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND;
                return action;
            };
            state.goal_area_id = goal_area_id;
        }

        let Some(nearest_area_id) = graph.find_nearest_area(
            player.origin,
            BOT_NAV_SNAP_DISTANCE,
        ) else {
            action.navigation_debug_reason = SPAWN_AI_DEBUG_CURRENT_AREA_NOT_FOUND;
            return action;
        };
        let mut current_area_id = nearest_area_id;

        if state.route.is_empty() {
            if !rebuild_bot_route(graph, state, current_area_id) {
                state.failed = true;
                state.failure_reason = SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED;
                action.navigation_debug_reason = SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED;
                return action;
            }
        }

        let moved_from_route_anchor = !state.has_route_position
            || horizontal_distance_squared(state.last_route_position, player.origin)
                >= BOT_NAV_PROGRESS_DISTANCE * BOT_NAV_PROGRESS_DISTANCE;
        const ROUTE_AREA_HYSTERESIS: f32 = 8.0;
        const ROUTE_ANCHOR_LEAVE_DISTANCE: f32 = 72.0;

        let anchor_area = state.last_current_area;
        let anchor_route_index = anchor_area
            .and_then(|area_id| state.route.iter().position(|id| *id == area_id));
        let nearest_route_index = state.route.iter().position(|area_id| *area_id == nearest_area_id);

        match nearest_route_index {
            Some(route_index) if !state.has_route_position || anchor_area.is_none() => {
                state.last_route_position = player.origin;
                state.has_route_position = true;
                state.last_current_area = Some(nearest_area_id);
                state.next_area_index = state.next_area_index.max(route_index + 1);
            }
            Some(route_index) => {
                let anchor_id = anchor_area.unwrap();
                let anchor_index = anchor_route_index.unwrap_or(route_index);
                if route_index < anchor_index {
                    let anchor_distance = graph.area_distance(anchor_id, player.origin)
                        .unwrap_or(f32::INFINITY);
                    let candidate_distance = graph.area_distance(nearest_area_id, player.origin)
                        .unwrap_or(f32::INFINITY);

                    // A nearer-area snap can move backwards between overlapping
                    // stair/floor polygons. Keep following the route anchor
                    // until the bot has genuinely left its footprint.
                    if anchor_distance > ROUTE_ANCHOR_LEAVE_DISTANCE
                        && candidate_distance + ROUTE_AREA_HYSTERESIS < anchor_distance
                    {
                        state.last_current_area = Some(nearest_area_id);
                        state.last_route_position = player.origin;
                        state.next_area_index = route_index + 1;
                        state.jump_attempted_transition = None;
                        current_area_id = nearest_area_id;
                    } else {
                        current_area_id = anchor_id;
                    }
                } else if route_index > anchor_index {
                    let anchor_distance = graph.area_distance(anchor_id, player.origin)
                        .unwrap_or(f32::INFINITY);
                    let candidate_distance = graph.area_distance(nearest_area_id, player.origin)
                        .unwrap_or(f32::INFINITY);

                    // Advance through adjacent route areas only when the new
                    // surface is measurably closer than the previous one.
                    // This is the important stair-underfloor hysteresis.
                    if candidate_distance + ROUTE_AREA_HYSTERESIS < anchor_distance
                        || anchor_distance > ROUTE_ANCHOR_LEAVE_DISTANCE
                    {
                        state.last_current_area = Some(nearest_area_id);
                        state.last_route_position = player.origin;
                        state.next_area_index = state.next_area_index.max(route_index + 1);
                        state.jump_attempted_transition = None;
                        current_area_id = nearest_area_id;
                    } else {
                        current_area_id = anchor_id;
                    }
                } else {
                    state.next_area_index = state.next_area_index.max(route_index + 1);
                    current_area_id = anchor_id;
                }
            }
            None => {
                if let Some(anchor_id) = anchor_area {
                    let anchor_distance = graph.area_distance(anchor_id, player.origin)
                        .unwrap_or(f32::INFINITY);

                    // Nearby off-route areas often belong to a floor beneath
                    // stairs or a parallel nav strip around a brush corner.
                    // Do not replan until the bot has actually left the
                    // current route area's footprint.
                    if anchor_distance <= ROUTE_ANCHOR_LEAVE_DISTANCE
                        || !moved_from_route_anchor
                    {
                        current_area_id = anchor_id;
                    } else {
                        state.last_current_area = Some(nearest_area_id);
                        state.last_route_position = player.origin;
                        state.has_route_position = true;
                        if !rebuild_bot_route(graph, state, nearest_area_id) {
                            state.failed = true;
                            state.failure_reason = SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED;
                            action.navigation_debug_reason = SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED;
                            return action;
                        }
                        current_area_id = nearest_area_id;
                    }
                } else {
                    state.last_current_area = Some(nearest_area_id);
                    state.last_route_position = player.origin;
                    state.has_route_position = true;
                    if !rebuild_bot_route(graph, state, nearest_area_id) {
                        state.failed = true;
                        state.failure_reason = SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED;
                        action.navigation_debug_reason = SPAWN_AI_DEBUG_REBUILD_ROUTE_FAILED;
                        return action;
                    }
                    current_area_id = nearest_area_id;
                }
            }
        }

        let target = match graph.route_lookahead_target(
            player.origin,
            current_area_id,
            &state.route,
            state.next_area_index,
            state.goal_position,
        ) {
            Some(target) => target,
            None => {
                // A missing portal means the cached route is inconsistent.
                // Rebuild once from the currently accepted area before failing.
                if !rebuild_bot_route(graph, state, current_area_id) {
                    state.failed = true;
                    state.failure_reason = SPAWN_AI_DEBUG_STEERING_TARGET_REBUILD_FAILED;
                    action.navigation_debug_reason = SPAWN_AI_DEBUG_STEERING_TARGET_REBUILD_FAILED;
                    return action;
                }
                match graph.route_lookahead_target(
                    player.origin,
                    current_area_id,
                    &state.route,
                    state.next_area_index,
                    state.goal_position,
                ) {
                    Some(replanned_target) => {
                        // The route changed; allow the new corridor target to
                        // establish its own progress baseline on this tick.
                        state.progress_transition = None;
                        replanned_target
                    }
                    None => {
                        state.failed = true;
                        state.failure_reason = SPAWN_AI_DEBUG_STEERING_TARGET_MISSING;
                        action.navigation_debug_reason = SPAWN_AI_DEBUG_STEERING_TARGET_MISSING;
                        return action;
                    }
                }
            }
        };

        let dx = target.x - player.origin.x;
        let dy = target.y - player.origin.y;
        let dz = target.z - player.origin.z;
        let horizontal_distance = (dx * dx + dy * dy).sqrt();

        let is_final_target = current_area_id == state.goal_area_id
            || state.next_area_index >= state.route.len();
        if is_final_target
            && horizontal_distance <= BOT_NAV_GOAL_TOLERANCE
            && dz.abs() <= 64.0
        {
            state.reached = true;
            action.navigation_debug_reason = SPAWN_AI_DEBUG_GOAL_REACHED;
            return action;
        }

        // If the bot is nudged away after reaching its destination, allow it
        // to resume instead of permanently latching the completed state.
        if state.reached {
            if horizontal_distance <= BOT_NAV_GOAL_TOLERANCE * 1.75
                && dz.abs() <= 96.0
            {
                action.navigation_debug_reason = SPAWN_AI_DEBUG_REACHED_HOLD;
                return action;
            }
            state.reached = false;
        }

        let has_horizontal_target = horizontal_distance > 0.5;
        if !has_horizontal_target && dz.abs() <= 0.5 {
            action.navigation_debug_reason = SPAWN_AI_DEBUG_TARGET_AT_POSITION;
            return action;
        }

        // A vertically separated portal can be directly above/below the bot.
        // In that case preserve its current yaw and avoid driving in an
        // arbitrary horizontal direction, but still run stuck/jump recovery.
        let yaw = if has_horizontal_target {
            dy.atan2(dx).to_degrees()
        } else {
            state.last_movement_yaw.unwrap_or(player.eye_angles.y)
        };
        let movement_yaw = normalize_yaw(yaw);
        let previous_movement_yaw = state
            .last_movement_yaw
            .unwrap_or(player.eye_angles.y);
        let speed_scale = turn_speed_scale(movement_yaw, previous_movement_yaw);
        state.last_movement_yaw = Some(movement_yaw);

        action.flags = SPAWN_AI_ACTION_SET_MOVEMENT | SPAWN_AI_ACTION_SET_VIEW_ANGLES;
        action.forward_move = if has_horizontal_target {
            BOT_NAV_MOVE_SPEED * speed_scale
        } else {
            0.0
        };
        action.side_move = 0.0;
        action.up_move = 0.0;
        action.view_angles = abi::SpawnAiVec3 {
            x: player.eye_angles.x,
            y: movement_yaw,
            z: player.eye_angles.z,
        };
        action.movement_yaw = movement_yaw;

        // A static navmesh can describe a portal as connected even when a
        // prop physically blocks the direct approach. Progress means getting
        // closer to the active waypoint, not merely moving or jumping around
        // nearby. This prevents shuffling against a handle from restarting the
        // recovery timer indefinitely.
        let active_transition = if state.next_area_index < state.route.len() {
            Some((current_area_id, state.route[state.next_area_index]))
        } else {
            None
        };
        if !state.has_progress_sample || state.progress_transition != active_transition {
            state.progress_transition = active_transition;
            state.best_progress_distance = horizontal_distance;
            state.last_progress_time = game_time_seconds;
            state.has_progress_sample = true;
            state.stuck_jump_attempts = 0;
        } else if horizontal_distance + BOT_NAV_PROGRESS_DISTANCE <= state.best_progress_distance {
            state.best_progress_distance = horizontal_distance;
            state.last_progress_time = game_time_seconds;
            state.stuck_jump_attempts = 0;
        } else if game_time_seconds - state.last_progress_time >= BOT_NAV_STUCK_TIMEOUT_SECONDS {
            let active_transition_is_drop_down = active_transition
                .map(|(from, to)| graph.transition_is_drop_down(from, to))
                .unwrap_or(false);
            if !active_transition_is_drop_down
                && state.stuck_jump_attempts < BOT_NAV_STUCK_JUMP_ATTEMPTS
            {
                // If the bot is airborne, defer the attempt until a later
                // grounded check. Resetting the timer avoids command-rate
                // retries while still allowing an immediate jump on landing.
                state.last_progress_time = game_time_seconds;
                if player.flags & SPAWN_AI_PLAYER_GROUNDED != 0 {
                    action.flags |= SPAWN_AI_ACTION_SET_BUTTONS;
                    action.buttons_mask = BOT_NAV_BUTTON_JUMP;
                    action.buttons = BOT_NAV_BUTTON_JUMP;
                    state.stuck_jump_attempts += 1;
                }
                action.navigation_debug_reason = SPAWN_AI_DEBUG_STUCK_JUMP;
                return action;
            }

            if state.next_area_index < state.route.len() {
                let blocked_transition = (current_area_id, state.route[state.next_area_index]);
                if !state.avoided_edges.contains(&blocked_transition) {
                    state.avoided_edges.push(blocked_transition);
                }

                // A nav portal is one physical opening. Avoid it in both
                // directions so a later reverse trip does not retry the
                // same handle/window from the opposite side.
                let reverse_transition = (blocked_transition.1, blocked_transition.0);
                if !state.avoided_edges.contains(&reverse_transition) {
                    state.avoided_edges.push(reverse_transition);
                }

                if rebuild_bot_route(graph, state, current_area_id) {
                    state.progress_transition = None;
                    state.best_progress_distance = horizontal_distance;
                    state.last_progress_time = game_time_seconds;
                    state.stuck_jump_attempts = 0;
                    let mut stopped = stopped_action(bot.entity_index);
                    stopped.navigation_debug_reason = SPAWN_AI_DEBUG_STUCK_REPLANNED;
                    return stopped;
                }
            }

            state.failed = true;
            state.failure_reason = SPAWN_AI_DEBUG_NO_ALTERNATE_ROUTE;
            let mut stopped = stopped_action(bot.entity_index);
            stopped.navigation_debug_reason = SPAWN_AI_DEBUG_NO_ALTERNATE_ROUTE;
            return stopped;
        }

        // Navmesh jump areas are traversal hints. Pulse IN_JUMP once when the
        // bot is grounded and close enough to the transition portal to carry
        // the jump across it. A failed attempt is still handled by stuck
        // recovery, which may choose another route.
        if state.next_area_index < state.route.len() {
            let next_area_id = state.route[state.next_area_index];
            let transition = (current_area_id, next_area_id);
            if graph.transition_requires_jump(current_area_id, next_area_id)
                && state.jump_attempted_transition != Some(transition)
                && player.flags & SPAWN_AI_PLAYER_GROUNDED != 0
            {
                if let Some(portal) =
                    graph.transition_portal_center(current_area_id, next_area_id)
                {
                    let portal_dx = portal.x - player.origin.x;
                    let portal_dy = portal.y - player.origin.y;
                    let portal_distance = (portal_dx * portal_dx
                        + portal_dy * portal_dy)
                        .sqrt();
                    if portal_distance <= BOT_NAV_JUMP_TRIGGER_DISTANCE {
                        action.flags |= SPAWN_AI_ACTION_SET_BUTTONS;
                        action.buttons_mask = BOT_NAV_BUTTON_JUMP;
                        action.buttons = BOT_NAV_BUTTON_JUMP;
                        state.jump_attempted_transition = Some(transition);
                    }
                }
            }
        }
        action.navigation_debug_reason = SPAWN_AI_DEBUG_MOVING;
        action
    }

    fn update_navigation(
        &mut self,
        map_generation: u32,
        areas: &[SpawnAiNavAreaSnapshot],
        connections: &[SpawnAiNavConnectionSnapshot],
    ) -> Result<(), &'static str> {
        let map_changed =
            !self.has_map_generation || self.last_map_generation != map_generation;

        if map_changed {
            self.last_map_generation = map_generation;
            self.has_map_generation = true;
            self.navigation = None;
            self.bot_navigation.clear();
            self.bot_navigation_v2.clear();
        }

        if areas.is_empty() {
            if !connections.is_empty() {
                return Err("navigation connections were supplied without areas");
            }
            return Ok(());
        }

        // A map's static nav graph is copied and built once. Subsequent bot
        // ticks reuse this Rust-owned graph and never retain the C++ buffers.
        if self.navigation.is_none() {
            self.navigation = Some(NavGraph::from_snapshot(areas, connections)?);
        }

        Ok(())
    }
}

fn build_v2_follower(
    graph: &NavGraph,
    start_area_id: u32,
    goal_area_id: u32,
    avoided_edges: &[(u32, u32)],
    user_id: u32,
) -> Option<PortalFollower> {
    let path = match graph.find_path_with_fallback(
        start_area_id,
        goal_area_id,
        BOT_NAV_MAX_EXPANSIONS,
        BOT_NAV_FALLBACK_MAX_EXPANSIONS,
        avoided_edges,
        route_preference_for_user(user_id),
    ) {
        PathSearchResult::Found(route) if !route.is_empty() => route,
        PathSearchResult::Found(_)
        | PathSearchResult::NotFound
        | PathSearchResult::ExpansionLimit => return None,
    };

    graph
        .build_route_corridor(&path)
        .map(|corridor| {
            PortalFollower::new(corridor)
                .with_lane_preference(lane_preference_for_user(user_id))
        })
}

fn action_for_bot_v2(
    graph: &NavGraph,
    states: &mut HashMap<u32, BotNavigationV2State>,
    bot: &SpawnAiBotInput,
    player: &SpawnAiPlayerSnapshot,
    game_time_seconds: f64,
) -> SpawnAiAction {
    let mut action = stopped_action(bot.entity_index);
    let state = states.entry(bot.entity_index).or_default();

    let same_identity = state.user_id == bot.user_id;
    let same_goal = state.has_goal
        && distance_squared(state.goal_position, bot.goal_position) <= 1.0;
    if !same_identity || !same_goal {
        *state = BotNavigationV2State {
            user_id: bot.user_id,
            has_goal: true,
            goal_position: bot.goal_position,
            ..BotNavigationV2State::default()
        };
    }

    if state.goal_area_id == 0 {
        let Some(goal_area_id) = graph.find_nearest_area(
            state.goal_position,
            BOT_NAV_SNAP_DISTANCE,
        ) else {
            action.navigation_debug_reason = SPAWN_AI_DEBUG_GOAL_AREA_NOT_FOUND;
            state.next_route_retry_time = game_time_seconds + 1.0;
            return action;
        };
        state.goal_area_id = goal_area_id;
    }

    let Some(nearest_area_id) = graph.find_nearest_area(
        player.origin,
        BOT_NAV_SNAP_DISTANCE,
    ) else {
        action.navigation_debug_reason = SPAWN_AI_DEBUG_CURRENT_AREA_NOT_FOUND;
        return action;
    };

    if state.follower.is_none() {
        if game_time_seconds < state.next_route_retry_time {
            action.navigation_debug_reason = SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED;
            return action;
        }

        let Some(follower) = build_v2_follower(
            graph,
            nearest_area_id,
            state.goal_area_id,
            &[],
            bot.user_id,
        ) else {
            state.next_route_retry_time = game_time_seconds + 1.0;
            action.navigation_debug_reason = SPAWN_AI_DEBUG_INITIAL_ROUTE_FAILED;
            return action;
        };
        state.follower = Some(follower);
        state.progress.reset();
        state.recovery.reset();
        state.last_transition = None;
        state.jump_attempted_transition = None;
        state.next_route_retry_time = 0.0;
    }

    // Portal-plane crossing is the primary cursor. The nearest-area result is
    // supplied only for vertical/degenerate portals and for detecting a bot
    // that has been physically pushed well outside its active route corridor.
    let mut advanced = 0usize;
    {
        let follower = state.follower.as_mut().expect("follower initialized");
        advanced = follower.advance(player.origin, Some(nearest_area_id));
    }
    if advanced > 0 {
        state.progress.reset();
        state.recovery.reset();
        state.last_transition = None;
        state.jump_attempted_transition = None;
        state.reached = false;
    }

    let route_departed = {
        let follower = state.follower.as_ref().expect("follower initialized");
        !follower.route_area_ids().contains(&nearest_area_id)
            && graph
                .area_distance(follower.current_area_id(), player.origin)
                .unwrap_or(f32::INFINITY)
                > 72.0
    };
    if route_departed && game_time_seconds >= state.next_route_retry_time {
        if let Some(follower) = build_v2_follower(
            graph,
            nearest_area_id,
            state.goal_area_id,
            &[],
            bot.user_id,
        ) {
            state.follower = Some(follower);
            state.progress.reset();
            state.recovery.reset();
            state.last_transition = None;
            state.jump_attempted_transition = None;
            state.reached = false;
            state.next_route_retry_time = 0.0;
        } else {
            // Do not permanently fail a route because a temporary push or a
            // nearest-area misclassification made one replan unsuccessful.
            state.next_route_retry_time = game_time_seconds + 1.0;
        }
    }

    let (is_final_target, raw_target) = {
        let follower = state.follower.as_ref().expect("follower initialized");
        let is_final_target = follower.is_complete();
        let target = if is_final_target {
            graph
                .route_lookahead_target(
                    player.origin,
                    follower.current_area_id(),
                    follower.route_area_ids(),
                    follower.route_area_ids().len(),
                    state.goal_position,
                )
                .unwrap_or(state.goal_position)
        } else {
            follower.target(player.origin, state.goal_position)
        };
        (is_final_target, target)
    };

    // Arrival is measured against the projected goal, not a smoothed point
    // that may still be catching up with the final waypoint.
    let goal_dx = raw_target.x - player.origin.x;
    let goal_dy = raw_target.y - player.origin.y;
    let goal_dz = raw_target.z - player.origin.z;
    let goal_horizontal_distance = (goal_dx * goal_dx + goal_dy * goal_dy).sqrt();

    if is_final_target
        && goal_horizontal_distance <= BOT_NAV_GOAL_TOLERANCE
        && goal_dz.abs() <= 64.0
    {
        state.reached = true;
        state.smoothed_target = None;
        action.navigation_debug_reason = SPAWN_AI_DEBUG_GOAL_REACHED;
        return action;
    }

    if state.reached {
        if goal_horizontal_distance <= BOT_NAV_GOAL_TOLERANCE * 1.75
            && goal_dz.abs() <= 96.0
        {
            action.navigation_debug_reason = SPAWN_AI_DEBUG_REACHED_HOLD;
            return action;
        }
        state.reached = false;
    }

    let steering_dt = update_v2_steering_time(
        &mut state.last_steering_time,
        game_time_seconds,
    );
    let target = smooth_v2_target(state.smoothed_target, raw_target, steering_dt);
    state.smoothed_target = Some(target);

    let dx = target.x - player.origin.x;
    let dy = target.y - player.origin.y;
    let dz = target.z - player.origin.z;
    let horizontal_distance = (dx * dx + dy * dy).sqrt();
    let distance_to_target = (horizontal_distance * horizontal_distance + dz * dz).sqrt();

    let has_horizontal_target = horizontal_distance > 0.5;
    if !has_horizontal_target && dz.abs() <= 0.5 {
        action.navigation_debug_reason = SPAWN_AI_DEBUG_TARGET_AT_POSITION;
        return action;
    }

    let desired_yaw = if has_horizontal_target {
        dy.atan2(dx).to_degrees()
    } else {
        player.eye_angles.y
    };
    // Speed and steering response follow the previous movement heading, not
    // the view yaw. Combat may rotate the view independently without braking
    // or redirecting the navmesh movement vector.
    let initial_yaw = state.smoothed_yaw.unwrap_or(player.eye_angles.y);
    let target_speed_scale = turn_speed_scale_v2(desired_yaw, initial_yaw);
    let smoothed_yaw = smooth_v2_yaw(initial_yaw, desired_yaw, steering_dt);
    let initial_speed_scale = state
        .smoothed_speed_scale
        .unwrap_or(target_speed_scale);
    let speed_scale = smooth_v2_speed_scale(
        initial_speed_scale,
        target_speed_scale,
        steering_dt,
    );
    state.smoothed_yaw = Some(smoothed_yaw);
    state.smoothed_speed_scale = Some(speed_scale);

    action.flags = SPAWN_AI_ACTION_SET_MOVEMENT | SPAWN_AI_ACTION_SET_VIEW_ANGLES;
    action.forward_move = if has_horizontal_target {
        BOT_NAV_MOVE_SPEED * speed_scale
    } else {
        0.0
    };
    action.side_move = 0.0;
    action.up_move = 0.0;
    action.view_angles = abi::SpawnAiVec3 {
        x: player.eye_angles.x,
        y: smoothed_yaw,
        z: player.eye_angles.z,
    };
    action.movement_yaw = smoothed_yaw;

    let active_transition = state
        .follower
        .as_ref()
        .and_then(PortalFollower::active_transition);
    if state.last_transition != active_transition {
        state.last_transition = active_transition;
        state.jump_attempted_transition = None;
    }

    if let Some(transition) = active_transition {
        let progress_distance = state
            .follower
            .as_ref()
            .and_then(|follower| follower.distance_to_target(player.origin))
            .unwrap_or(distance_to_target);
        match state.progress.observe(
            game_time_seconds,
            transition,
            progress_distance,
        ) {
            ProgressStatus::Progressed => {
                state.recovery.notify_progress(transition);
            }
            ProgressStatus::Stuck => {
                let is_drop_down = graph.transition_is_drop_down(
                    transition.0,
                    transition.1,
                );
                match state.recovery.recover(
                    game_time_seconds,
                    transition,
                    true,
                    player.flags & SPAWN_AI_PLAYER_GROUNDED != 0,
                    is_drop_down,
                ) {
                    RecoveryDirective::TryJump => {
                        action.flags |= SPAWN_AI_ACTION_SET_BUTTONS;
                        action.buttons_mask = BOT_NAV_BUTTON_JUMP;
                        action.buttons = BOT_NAV_BUTTON_JUMP;
                        action.navigation_debug_reason = SPAWN_AI_DEBUG_STUCK_JUMP;
                        state.progress.reset();
                        return action;
                    }
                    RecoveryDirective::ReplanWithTemporaryAvoidance { transition, .. } => {
                        let reverse = (transition.1, transition.0);
                        let avoided_edges = [transition, reverse];
                        let current_area_id = state
                            .follower
                            .as_ref()
                            .expect("follower initialized")
                            .current_area_id();
                        if let Some(alternate) = build_v2_follower(
                            graph,
                            current_area_id,
                            state.goal_area_id,
                            &avoided_edges,
                            bot.user_id,
                        ) {
                            let old_route = state
                                .follower
                                .as_ref()
                                .expect("follower initialized")
                                .route_area_ids();
                            if alternate.route_area_ids() != old_route {
                                state.follower = Some(alternate);
                                state.progress.reset();
                                state.recovery.reset();
                                state.last_transition = None;
                                state.jump_attempted_transition = None;
                                let mut replanned = stopped_action(bot.entity_index);
                                replanned.navigation_debug_reason = SPAWN_AI_DEBUG_STUCK_REPLANNED;
                                return replanned;
                            }
                        }
                    }
                    RecoveryDirective::RetryOriginalRoute { transition: _ } => {
                        let current_area_id = state
                            .follower
                            .as_ref()
                            .expect("follower initialized")
                            .current_area_id();
                        if let Some(retried) = build_v2_follower(
                            graph,
                            current_area_id,
                            state.goal_area_id,
                            &[],
                            bot.user_id,
                        ) {
                            state.follower = Some(retried);
                            state.progress.reset();
                            state.recovery.reset();
                            state.last_transition = None;
                            state.jump_attempted_transition = None;
                            let mut replanned = stopped_action(bot.entity_index);
                            replanned.navigation_debug_reason = SPAWN_AI_DEBUG_STUCK_REPLANNED;
                            return replanned;
                        }
                        state.next_route_retry_time = game_time_seconds + 1.0;
                    }
                    RecoveryDirective::None
                    | RecoveryDirective::WaitForGrounded
                    | RecoveryDirective::WaitForTemporaryAvoidance { .. } => {}
                }
            }
            ProgressStatus::Tracking
            | ProgressStatus::Waiting
            | ProgressStatus::Stalled => {}
        }

        // Explicit NAV_MESH_JUMP annotations remain traversal hints. Pulse
        // the jump button once when grounded and near the exact active portal.
        if graph.transition_requires_jump(transition.0, transition.1)
            && state.jump_attempted_transition != Some(transition)
            && player.flags & SPAWN_AI_PLAYER_GROUNDED != 0
        {
            if let Some(portal) =
                graph.transition_portal_center(transition.0, transition.1)
            {
                let portal_dx = portal.x - player.origin.x;
                let portal_dy = portal.y - player.origin.y;
                let portal_distance = (portal_dx * portal_dx + portal_dy * portal_dy).sqrt();
                if portal_distance <= BOT_NAV_JUMP_TRIGGER_DISTANCE {
                    action.flags |= SPAWN_AI_ACTION_SET_BUTTONS;
                    action.buttons_mask = BOT_NAV_BUTTON_JUMP;
                    action.buttons = BOT_NAV_BUTTON_JUMP;
                    state.jump_attempted_transition = Some(transition);
                }
            }
        }
    }

    action.navigation_debug_reason = SPAWN_AI_DEBUG_MOVING;
    action
}

fn stopped_action(entity_index: u32) -> SpawnAiAction {
    SpawnAiAction {
        struct_size: size_of::<SpawnAiAction>() as u32,
        entity_index,
        flags: SPAWN_AI_ACTION_SET_MOVEMENT,
        ..SpawnAiAction::default()
    }
}

fn is_finite_vec3(value: abi::SpawnAiVec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

fn distance_squared(a: abi::SpawnAiVec3, b: abi::SpawnAiVec3) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    dx * dx + dy * dy + dz * dz
}

fn horizontal_distance_squared(a: abi::SpawnAiVec3, b: abi::SpawnAiVec3) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

fn route_preference_for_user(user_id: u32) -> i8 {
    match user_id.saturating_sub(1) % 3 {
        0 => -1,
        1 => 0,
        _ => 1,
    }
}

fn lane_preference_for_user(user_id: u32) -> f32 {
    match user_id.saturating_sub(1) % 3 {
        0 => 0.30,
        1 => 0.50,
        _ => 0.70,
    }
}

fn update_v2_steering_time(last_time: &mut Option<f64>, now: f64) -> f32 {
    let delta = (*last_time)
        .map(|previous| now - previous)
        .filter(|delta| delta.is_finite() && *delta > 0.0 && *delta <= 0.25)
        .unwrap_or(1.0 / 66.0);
    *last_time = Some(now);
    delta.clamp(1.0 / 240.0, 0.05) as f32
}

fn smooth_v2_target(
    current: Option<abi::SpawnAiVec3>,
    target: abi::SpawnAiVec3,
    delta_time: f32,
) -> abi::SpawnAiVec3 {
    let Some(current) = current else {
        return target;
    };
    let alpha = 1.0 - (-delta_time / BOT_NAV_V2_TARGET_RESPONSE_SECONDS).exp();
    abi::SpawnAiVec3 {
        x: current.x + (target.x - current.x) * alpha,
        y: current.y + (target.y - current.y) * alpha,
        z: current.z + (target.z - current.z) * alpha,
    }
}

fn smooth_v2_yaw(current: f32, target: f32, delta_time: f32) -> f32 {
    let difference = normalize_yaw(target - current);
    let alpha = 1.0 - (-delta_time / BOT_NAV_V2_YAW_RESPONSE_SECONDS).exp();
    let desired_step = difference * alpha;
    let maximum_step = BOT_NAV_V2_MAX_YAW_RATE * delta_time;
    normalize_yaw(current + desired_step.clamp(-maximum_step, maximum_step))
}

fn smooth_v2_speed_scale(current: f32, target: f32, delta_time: f32) -> f32 {
    let response = if target < current {
        BOT_NAV_V2_SPEED_BRAKE_RESPONSE_SECONDS
    } else {
        BOT_NAV_V2_SPEED_ACCEL_RESPONSE_SECONDS
    };
    let alpha = 1.0 - (-delta_time / response).exp();
    current + (target - current) * alpha
}

fn turn_speed_scale(target_yaw: f32, current_yaw: f32) -> f32 {
    let turn_delta = normalize_yaw(target_yaw - current_yaw).abs();
    if turn_delta >= 100.0 {
        0.50
    } else if turn_delta >= 50.0 {
        0.73
    } else {
        1.0
    }
}

fn turn_speed_scale_v2(target_yaw: f32, current_yaw: f32) -> f32 {
    let turn_delta = normalize_yaw(target_yaw - current_yaw).abs();
    if turn_delta <= 10.0 {
        1.0
    } else if turn_delta <= 45.0 {
        1.0 - ((turn_delta - 10.0) / 35.0) * 0.30
    } else if turn_delta <= 90.0 {
        0.70 - ((turn_delta - 45.0) / 45.0) * 0.35
    } else {
        0.35
    }
}

fn normalize_yaw(mut yaw: f32) -> f32 {
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    while yaw < -180.0 {
        yaw += 360.0;
    }
    yaw
}

fn rebuild_bot_route(
    graph: &NavGraph,
    state: &mut BotNavigationState,
    start_area_id: u32,
) -> bool {
    match graph.find_path_with_fallback(
        start_area_id,
        state.goal_area_id,
        BOT_NAV_MAX_EXPANSIONS,
        BOT_NAV_FALLBACK_MAX_EXPANSIONS,
        &state.avoided_edges,
        0,
    ) {
        navigation::PathSearchResult::Found(route) if !route.is_empty() => {
            state.route = route;
            state.next_area_index = 1;
            state.jump_attempted_transition = None;
            state.failed = false;
            state.failure_reason = SPAWN_AI_DEBUG_NONE;
            true
        }
        navigation::PathSearchResult::Found(_) => false,
        navigation::PathSearchResult::NotFound
        | navigation::PathSearchResult::ExpansionLimit => false,
    }
}

#[no_mangle]
pub extern "C" fn spawn_ai_get_abi_version() -> u32 {
    ABI_VERSION
}

#[no_mangle]
pub extern "C" fn spawn_ai_create() -> *mut SpawnAiContext {
    match catch_unwind(AssertUnwindSafe(|| Box::into_raw(Box::new(SpawnAiContext::new())))) {
        Ok(context) => context,
        Err(_) => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn spawn_ai_destroy(context: *mut SpawnAiContext) {
    if context.is_null() {
        return;
    }

    // SAFETY: the C++ owner must pass back a pointer returned by
    // spawn_ai_create(), exactly once, and must not use it afterwards.
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(Box::from_raw(context));
    }));
}

#[no_mangle]
pub unsafe extern "C" fn spawn_ai_update(
    context: *mut SpawnAiContext,
    input: *const SpawnAiFrameInput,
    output: *mut SpawnAiFrameOutput,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe {
        update_inner(context, input, output)
    }));

    result.unwrap_or(STATUS_INTERNAL_ERROR)
}

unsafe fn update_inner(
    context: *mut SpawnAiContext,
    input: *const SpawnAiFrameInput,
    output: *mut SpawnAiFrameOutput,
) -> i32 {
    if context.is_null() || input.is_null() || output.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }

    // SAFETY: nulls were checked. The caller guarantees that each pointer
    // references a readable/writable object of at least its advertised size.
    let ctx = unsafe { &mut *context };
    let frame = unsafe { &*input };
    let out = unsafe { &mut *output };

    if frame.struct_size < size_of::<SpawnAiFrameInput>() as u32
        || out.struct_size < size_of::<SpawnAiFrameOutput>() as u32
    {
        return STATUS_INVALID_ARGUMENT;
    }

    if frame.abi_version != ABI_VERSION {
        return STATUS_ABI_MISMATCH;
    }

    if frame.bot_count > MAX_BOTS_PER_TICK {
        return STATUS_INVALID_DATA;
    }

    if frame.bot_count > 0 && frame.bots.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }

    if out.action_capacity < frame.bot_count {
        out.action_count = 0;
        return STATUS_BUFFER_TOO_SMALL;
    }

    if frame.bot_count > 0 && out.actions.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }

    if frame.world.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }

    let world: &SpawnAiWorldSnapshot = unsafe { &*frame.world };
    if world.struct_size < size_of::<SpawnAiWorldSnapshot>() as u32 {
        return STATUS_INVALID_ARGUMENT;
    }
    if world.abi_version != ABI_VERSION {
        return STATUS_ABI_MISMATCH;
    }
    if world.player_count > MAX_PLAYERS
        || world.nav_area_count > MAX_NAV_AREAS
        || world.nav_connection_count > MAX_NAV_CONNECTIONS
    {
        return STATUS_INVALID_DATA;
    }
    if (world.player_count > 0 && world.players.is_null())
        || (world.nav_area_count > 0 && world.nav_areas.is_null())
        || (world.nav_connection_count > 0 && world.nav_connections.is_null())
    {
        return STATUS_INVALID_ARGUMENT;
    }

    let nav_areas: &[SpawnAiNavAreaSnapshot] = if world.nav_area_count == 0 {
        &[]
    } else {
        // SAFETY: non-null and bounded count were checked above. C++ owns
        // these copied POD records for the duration of this synchronous call.
        unsafe {
            core::slice::from_raw_parts(world.nav_areas, world.nav_area_count as usize)
        }
    };

    let nav_connections: &[SpawnAiNavConnectionSnapshot] =
        if world.nav_connection_count == 0 {
            &[]
        } else {
            // SAFETY: non-null and bounded count were checked above. C++ owns
            // these copied POD records for the duration of this synchronous call.
            unsafe {
                core::slice::from_raw_parts(
                    world.nav_connections,
                    world.nav_connection_count as usize,
                )
            }
        };

    if ctx
        .update_navigation(world.map_generation, nav_areas, nav_connections)
        .is_err()
    {
        return STATUS_INVALID_DATA;
    }

    let players: &[SpawnAiPlayerSnapshot] = if world.player_count == 0 {
        &[]
    } else {
        // SAFETY: pointer and bounded count were validated above. The C++
        // snapshot arrays remain alive for this synchronous update.
        unsafe { core::slice::from_raw_parts(world.players, world.player_count as usize) }
    };

    let bots: &[SpawnAiBotInput] = if frame.bot_count == 0 {
        &[]
    } else {
        // SAFETY: checked non-null and bounded count; array validity is part
        // of the C caller's contract for this synchronous call.
        unsafe { core::slice::from_raw_parts(frame.bots, frame.bot_count as usize) }
    };

    let actions: &mut [SpawnAiAction] = if frame.bot_count == 0 {
        &mut []
    } else {
        // SAFETY: checked non-null and capacity >= bot_count.
        unsafe { core::slice::from_raw_parts_mut(out.actions, frame.bot_count as usize) }
    };

    for (bot, action) in bots.iter().zip(actions.iter_mut()) {
        if bot.struct_size < size_of::<SpawnAiBotInput>() as u32
            || bot.entity_index == 0
            || bot.user_id == 0
        {
            out.action_count = 0;
            return STATUS_INVALID_DATA;
        }

        let player = players.iter().find(|player| {
            player.entity_index == bot.entity_index && player.user_id == bot.user_id
        });
        *action = ctx.action_for_bot(bot, player, world.game_time_seconds);
    }

    ctx.update_count = ctx.update_count.saturating_add(1);

    out.abi_version = ABI_VERSION;
    out.action_count = frame.bot_count;
    STATUS_OK
}

#[no_mangle]
pub unsafe extern "C" fn spawn_ai_find_path(
    context: *mut SpawnAiContext,
    map_generation: u32,
    start_position: abi::SpawnAiVec3,
    goal_position: abi::SpawnAiVec3,
    max_snap_distance: f32,
    max_expansions: u32,
    path_area_ids: *mut u32,
    path_capacity: u32,
    path_count: *mut u32,
    start_area_id: *mut u32,
    goal_area_id: *mut u32,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe {
        find_path_inner(
            context, map_generation, start_position, goal_position,
            max_snap_distance, max_expansions, path_area_ids, path_capacity,
            path_count, start_area_id, goal_area_id,
        )
    }));

    result.unwrap_or(STATUS_INTERNAL_ERROR)
}

unsafe fn find_path_inner(
    context: *mut SpawnAiContext,
    map_generation: u32,
    start_position: abi::SpawnAiVec3,
    goal_position: abi::SpawnAiVec3,
    max_snap_distance: f32,
    max_expansions: u32,
    path_area_ids: *mut u32,
    path_capacity: u32,
    path_count: *mut u32,
    start_area_id: *mut u32,
    goal_area_id: *mut u32,
) -> i32 {
    if context.is_null()
        || path_count.is_null()
        || start_area_id.is_null()
        || goal_area_id.is_null()
        || (path_capacity > 0 && path_area_ids.is_null())
    {
        return STATUS_INVALID_ARGUMENT;
    }

    if path_capacity > MAX_NAV_AREAS {
        return STATUS_INVALID_DATA;
    }

    // SAFETY: required output pointers were checked; the C++ caller owns each
    // output location for the complete synchronous call.
    unsafe {
        *path_count = 0;
        *start_area_id = 0;
        *goal_area_id = 0;
    }

    if !start_position.x.is_finite()
        || !start_position.y.is_finite()
        || !start_position.z.is_finite()
        || !goal_position.x.is_finite()
        || !goal_position.y.is_finite()
        || !goal_position.z.is_finite()
        || !max_snap_distance.is_finite()
        || max_snap_distance <= 0.0
        || max_snap_distance > 8192.0
    {
        return STATUS_INVALID_ARGUMENT;
    }

    // SAFETY: the C++ owner passes the opaque context returned by
    // spawn_ai_create(), and route queries run synchronously on the game thread.
    let ctx = unsafe { &*context };
    if !ctx.has_map_generation
        || ctx.last_map_generation != map_generation
        || ctx.navigation.is_none()
    {
        return STATUS_NO_NAVIGATION;
    }

    let graph = ctx.navigation.as_ref().expect("navigation checked above");
    let Some(start_id) = graph.find_nearest_area(start_position, max_snap_distance) else {
        return STATUS_POSITION_NOT_ON_NAV;
    };
    let Some(goal_id) = graph.find_nearest_area(goal_position, max_snap_distance) else {
        return STATUS_POSITION_NOT_ON_NAV;
    };

    // SAFETY: required output pointers were checked above.
    unsafe {
        *start_area_id = start_id;
        *goal_area_id = goal_id;
    }

    match graph.find_path(start_id, goal_id, max_expansions as usize) {
        navigation::PathSearchResult::Found(path) => {
            let required = path.len() as u32;
            // SAFETY: path_count is a checked writable output pointer.
            unsafe { *path_count = required };

            if path_capacity < required {
                return STATUS_BUFFER_TOO_SMALL;
            }

            if required > 0 {
                // SAFETY: non-null was checked when capacity > 0, and the
                // capacity check above proves the complete path fits.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        path.as_ptr(),
                        path_area_ids,
                        path.len(),
                    );
                }
            }
            STATUS_OK
        }
        navigation::PathSearchResult::NotFound => STATUS_NO_PATH,
        navigation::PathSearchResult::ExpansionLimit => STATUS_EXPANSION_LIMIT,
    }
}

#[no_mangle]
pub unsafe extern "C" fn spawn_ai_pick_random_goal(
    context: *mut SpawnAiContext,
    map_generation: u32,
    start_position: abi::SpawnAiVec3,
    min_distance: f32,
    max_distance: f32,
    seed: u64,
    goal_position: *mut abi::SpawnAiVec3,
    goal_area_id: *mut u32,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe {
        pick_random_goal_inner(
            context,
            map_generation,
            start_position,
            min_distance,
            max_distance,
            seed,
            goal_position,
            goal_area_id,
        )
    }));
    result.unwrap_or(STATUS_INTERNAL_ERROR)
}

unsafe fn pick_random_goal_inner(
    context: *mut SpawnAiContext,
    map_generation: u32,
    start_position: abi::SpawnAiVec3,
    min_distance: f32,
    max_distance: f32,
    seed: u64,
    goal_position: *mut abi::SpawnAiVec3,
    goal_area_id: *mut u32,
) -> i32 {
    if context.is_null() || goal_position.is_null() || goal_area_id.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }

    // SAFETY: required pointers are non-null and writable for this synchronous call.
    unsafe {
        *goal_position = abi::SpawnAiVec3::default();
        *goal_area_id = 0;
    }

    if !is_finite_vec3(start_position)
        || !min_distance.is_finite()
        || !max_distance.is_finite()
        || min_distance < 0.0
        || max_distance <= min_distance
        || max_distance > 16384.0
    {
        return STATUS_INVALID_ARGUMENT;
    }

    // SAFETY: the C++ owner passes the opaque context returned by
    // spawn_ai_create(); all calls are synchronous on the game thread.
    let ctx = unsafe { &*context };
    if !ctx.has_map_generation
        || ctx.last_map_generation != map_generation
        || ctx.navigation.is_none()
    {
        return STATUS_NO_NAVIGATION;
    }

    let graph = ctx.navigation.as_ref().expect("navigation checked above");
    let Some((position, area_id)) =
        graph.random_reachable_goal(start_position, min_distance, max_distance, seed)
    else {
        return STATUS_NO_PATH;
    };

    // SAFETY: required output pointers were checked above.
    unsafe {
        *goal_position = position;
        *goal_area_id = area_id;
    }
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use navigation::PathSearchResult;

    fn area(
        id: u32,
        first_connection: u32,
        connection_count: u32,
        x: f32,
    ) -> SpawnAiNavAreaSnapshot {
        SpawnAiNavAreaSnapshot {
            struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
            area_id: id,
            flags: 0,
            first_connection,
            connection_count,
            center: abi::SpawnAiVec3 { x, y: 0.0, z: 0.0 },
            half_width: 32.0,
            half_depth: 32.0,
        }
    }

    fn connection(from: u32, to: u32, cost: f32) -> SpawnAiNavConnectionSnapshot {
        SpawnAiNavConnectionSnapshot {
            struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
            from_area_id: from,
            to_area_id: to,
            flags: 0,
            traversal_cost: cost,
            portal_center: abi::SpawnAiVec3::default(),
        }
    }

    fn test_frame<'a>(
        world: &'a SpawnAiWorldSnapshot,
        bots: &'a [SpawnAiBotInput],
        actions: &'a mut [SpawnAiAction],
    ) -> SpawnAiFrameInput {
        SpawnAiFrameInput {
            struct_size: size_of::<SpawnAiFrameInput>() as u32,
            abi_version: ABI_VERSION,
            world,
            bots: bots.as_ptr(),
            bot_count: bots.len() as u32,
        }
    }

    #[test]
    fn abi_version_is_expected() {
        assert_eq!(spawn_ai_get_abi_version(), 3);
    }

    #[test]
    fn public_struct_layouts_are_stable() {
        assert_eq!(size_of::<abi::SpawnAiVec3>(), 12);
        assert_eq!(size_of::<abi::SpawnAiPlayerSnapshot>(), 76);
        assert_eq!(size_of::<SpawnAiNavAreaSnapshot>(), 40);
        assert_eq!(size_of::<SpawnAiNavConnectionSnapshot>(), 32);
        assert_eq!(size_of::<abi::SpawnAiBotInput>(), 48);
        assert_eq!(size_of::<SpawnAiAction>(), 72);
    }

    #[test]
    fn update_builds_and_caches_rust_owned_nav_graph() {
        let areas = [area(10, 0, 1, 0.0), area(20, 1, 0, 64.0)];
        let connections = [connection(10, 20, 64.0)];
        let world = SpawnAiWorldSnapshot {
            struct_size: size_of::<SpawnAiWorldSnapshot>() as u32,
            abi_version: ABI_VERSION,
            server_tick: 10,
            map_generation: 7,
            reserved: 0,
            game_time_seconds: 1.0,
            players: core::ptr::null(),
            player_count: 0,
            nav_areas: areas.as_ptr(),
            nav_area_count: areas.len() as u32,
            nav_connections: connections.as_ptr(),
            nav_connection_count: connections.len() as u32,
        };
        let bots = [SpawnAiBotInput {
            struct_size: size_of::<SpawnAiBotInput>() as u32,
            entity_index: 2,
            user_id: 3,
            team: 2,
            class_id: 1,
            flags: 1,
            goal_kind: 0,
            target_entity_index: 0,
            reserved: 0,
            goal_position: abi::SpawnAiVec3::default(),
        }];
        let mut actions = [SpawnAiAction::default()];
        let frame = test_frame(&world, &bots, &mut actions);
        let mut context = SpawnAiContext::new();
        let mut output = SpawnAiFrameOutput {
            struct_size: size_of::<SpawnAiFrameOutput>() as u32,
            abi_version: 0,
            actions: actions.as_mut_ptr(),
            action_capacity: actions.len() as u32,
            action_count: 0,
        };

        // SAFETY: this test passes valid, live Rust-owned arrays through the C ABI.
        let status = unsafe {
            update_inner(
                &mut context,
                &frame,
                &mut output,
            )
        };
        assert_eq!(status, STATUS_OK);
        assert_eq!(output.action_count, 1);
        assert_eq!(
            context.navigation.as_ref().unwrap().find_path(10, 20, 8),
            PathSearchResult::Found(vec![10, 20])
        );

        let cached_graph = context.navigation.as_ref().unwrap().clone();
        let second_world = SpawnAiWorldSnapshot {
            server_tick: 11,
            game_time_seconds: 1.1,
            ..world
        };
        let second_frame = test_frame(&second_world, &bots, &mut actions);
        // Keep a saved fingerprint to ensure a later empty snapshot does not
        // accidentally erase the graph inside the same map generation.
        let second_status = unsafe {
            update_inner(
                &mut context,
                &second_frame,
                &mut output,
            )
        };
        assert_eq!(second_status, STATUS_OK);
        assert_eq!(
            context.navigation.as_ref().unwrap().find_path(10, 20, 8),
            PathSearchResult::Found(vec![10, 20])
        );
        assert_eq!(cached_graph.find_path(10, 20, 8), PathSearchResult::Found(vec![10, 20]));
    }

    fn navigation_test_player(x: f32, user_id: u32) -> SpawnAiPlayerSnapshot {
        SpawnAiPlayerSnapshot {
            struct_size: size_of::<SpawnAiPlayerSnapshot>() as u32,
            entity_index: 2,
            user_id,
            team: 2,
            class_id: 1,
            flags: SPAWN_AI_PLAYER_ALIVE,
            health: 125,
            max_health: 125,
            origin: abi::SpawnAiVec3 { x, y: 0.0, z: 0.0 },
            velocity: abi::SpawnAiVec3::default(),
            eye_angles: abi::SpawnAiVec3::default(),
            active_weapon_definition_index: 0,
            reserved: 0,
        }
    }

    fn navigation_test_area(
        area_id: u32,
        first_connection: u32,
        connection_count: u32,
        x: f32,
        y: f32,
    ) -> SpawnAiNavAreaSnapshot {
        SpawnAiNavAreaSnapshot {
            struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
            area_id,
            flags: 0,
            first_connection,
            connection_count,
            center: abi::SpawnAiVec3 { x, y, z: 0.0 },
            half_width: 32.0,
            half_depth: 32.0,
        }
    }

    fn navigation_test_bot(goal_kind: u32) -> SpawnAiBotInput {
        SpawnAiBotInput {
            struct_size: size_of::<SpawnAiBotInput>() as u32,
            entity_index: 2,
            user_id: 77,
            team: 2,
            class_id: 1,
            flags: SPAWN_AI_BOT_ENABLED,
            goal_kind,
            target_entity_index: 0,
            reserved: 0,
            goal_position: abi::SpawnAiVec3 { x: 200.0, y: 0.0, z: 0.0 },
        }
    }

    fn navigation_test_context() -> SpawnAiContext {
        navigation_test_context_with_jump_flags(0)
    }

    fn navigation_test_context_with_jump_flags(area_20_flags: u32) -> SpawnAiContext {
        let areas = [
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 10,
                flags: 0,
                first_connection: 0,
                connection_count: 1,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 20,
                flags: area_20_flags,
                first_connection: 1,
                connection_count: 1,
                center: abi::SpawnAiVec3 { x: 100.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 30,
                flags: 0,
                first_connection: 2,
                connection_count: 0,
                center: abi::SpawnAiVec3 { x: 200.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
        ];
        let connections = [
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: abi::SpawnAiVec3 { x: 50.0, y: 0.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 20,
                to_area_id: 30,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: abi::SpawnAiVec3 { x: 150.0, y: 0.0, z: 0.0 },
            },
        ];
        let mut context = SpawnAiContext::new();
        context.update_navigation(1, &areas, &connections).unwrap();
        context
    }

    #[test]
    fn bot_goal_emits_forward_movement_and_portal_facing() {
        let mut context = navigation_test_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let player = navigation_test_player(0.0, 77);
        let action = context.action_for_bot(&bot, Some(&player), 1.0);

        assert_eq!(
            action.flags,
            SPAWN_AI_ACTION_SET_MOVEMENT | SPAWN_AI_ACTION_SET_VIEW_ANGLES
        );
        assert_eq!(action.entity_index, 2);
        assert!(action.forward_move > 0.0);
        assert_eq!(action.side_move, 0.0);
        assert!((action.view_angles.y).abs() < 0.001);
    }

    #[test]
    fn bot_pulses_jump_once_for_a_jump_transition_when_grounded() {
        let mut context =
            navigation_test_context_with_jump_flags(SPAWN_AI_NAV_JUMP);
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let mut player = navigation_test_player(0.0, 77);

        // A bot that is not grounded waits rather than wasting the jump input.
        let airborne = context.action_for_bot(&bot, Some(&player), 1.0);
        assert_eq!(airborne.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);

        player.flags |= SPAWN_AI_PLAYER_GROUNDED;
        let jump = context.action_for_bot(&bot, Some(&player), 1.1);
        assert_ne!(jump.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(jump.buttons_mask, BOT_NAV_BUTTON_JUMP);
        assert_eq!(jump.buttons, BOT_NAV_BUTTON_JUMP);

        // Remaining near the same portal does not cause the bot to hold or
        // repeatedly pulse jump on every command tick.
        let next_tick = context.action_for_bot(&bot, Some(&player), 1.2);
        assert_eq!(next_tick.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(
            context.bot_navigation.get(&2).unwrap().jump_attempted_transition,
            Some((10, 20))
        );
    }

    #[test]
    fn bot_route_advances_across_areas_and_stops_at_goal() {
        let mut context = navigation_test_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);

        let first = navigation_test_player(0.0, 77);
        let first_action = context.action_for_bot(&bot, Some(&first), 1.0);
        assert!(first_action.forward_move > 0.0);

        let second = navigation_test_player(90.0, 77);
        let second_action = context.action_for_bot(&bot, Some(&second), 1.1);
        assert!(second_action.forward_move > 0.0);

        let arrived = navigation_test_player(200.0, 77);
        let arrived_action = context.action_for_bot(&bot, Some(&arrived), 1.2);
        assert_eq!(arrived_action.flags, SPAWN_AI_ACTION_SET_MOVEMENT);
        assert_eq!(arrived_action.forward_move, 0.0);
        assert_eq!(arrived_action.side_move, 0.0);
    }

    #[test]
    fn v2_bot_advances_on_portal_crossing_and_reaches_projected_goal() {
        let mut context = navigation_test_context();
        let mut bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        bot.flags |= SPAWN_AI_BOT_NAVIGATION_V2;

        let start = navigation_test_player(0.0, 77);
        let first = context.action_for_bot(&bot, Some(&start), 1.0);
        assert!(first.forward_move > 0.0);
        assert_eq!(first.navigation_debug_reason, SPAWN_AI_DEBUG_MOVING);
        assert!(!context.bot_navigation.contains_key(&2));
        assert_eq!(
            context.bot_navigation_v2.get(&2).unwrap()
                .follower.as_ref().unwrap().current_area_id(),
            10
        );

        // The first portal is centred at x=50. Crossing more than 24 units
        // through its plane advances the explicit V2 route cursor.
        let first_crossing = navigation_test_player(80.0, 77);
        let second = context.action_for_bot(&bot, Some(&first_crossing), 1.1);
        assert!(second.forward_move > 0.0);
        assert_eq!(
            context.bot_navigation_v2.get(&2).unwrap()
                .follower.as_ref().unwrap().current_area_id(),
            20
        );

        // The second portal is centred at x=150. Once crossed, V2 uses the
        // same reachable-goal projection as the existing graph follower.
        let second_crossing = navigation_test_player(180.0, 77);
        let arrived = context.action_for_bot(&bot, Some(&second_crossing), 1.2);
        assert_eq!(arrived.navigation_debug_reason, SPAWN_AI_DEBUG_GOAL_REACHED);
        assert_eq!(arrived.forward_move, 0.0);
        assert!(context.bot_navigation_v2.get(&2).unwrap()
            .follower.as_ref().unwrap().is_complete());
    }

    #[test]
    fn navigation_mode_switch_clears_the_other_followers_state() {
        let mut context = navigation_test_context();
        let mut bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let player = navigation_test_player(0.0, 77);

        context.action_for_bot(&bot, Some(&player), 1.0);
        assert!(context.bot_navigation.contains_key(&2));
        assert!(!context.bot_navigation_v2.contains_key(&2));

        bot.flags |= SPAWN_AI_BOT_NAVIGATION_V2;
        context.action_for_bot(&bot, Some(&player), 1.1);
        assert!(!context.bot_navigation.contains_key(&2));
        assert!(context.bot_navigation_v2.contains_key(&2));

        bot.flags &= !SPAWN_AI_BOT_NAVIGATION_V2;
        context.action_for_bot(&bot, Some(&player), 1.2);
        assert!(context.bot_navigation.contains_key(&2));
        assert!(!context.bot_navigation_v2.contains_key(&2));
    }

    fn navigation_detour_context() -> SpawnAiContext {
        let areas = [
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 10, flags: 0, first_connection: 0, connection_count: 2,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                half_width: 32.0, half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 20, flags: 0, first_connection: 2, connection_count: 0,
                center: abi::SpawnAiVec3 { x: 100.0, y: 0.0, z: 0.0 },
                half_width: 32.0, half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 30, flags: 0, first_connection: 2, connection_count: 1,
                center: abi::SpawnAiVec3 { x: 0.0, y: 100.0, z: 0.0 },
                half_width: 32.0, half_depth: 32.0,
            },
        ];
        let connections = [
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10, to_area_id: 20, flags: 0,
                traversal_cost: 100.0,
                portal_center: abi::SpawnAiVec3 { x: 50.0, y: 0.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10, to_area_id: 30, flags: 0,
                traversal_cost: 100.0,
                portal_center: abi::SpawnAiVec3 { x: 0.0, y: 50.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 30, to_area_id: 20, flags: 0,
                traversal_cost: 100.0,
                portal_center: abi::SpawnAiVec3 { x: 50.0, y: 50.0, z: 0.0 },
            },
        ];
        let mut context = SpawnAiContext::new();
        context.update_navigation(1, &areas, &connections).unwrap();
        context
    }

    #[test]
    fn overlapping_floor_beneath_stairs_does_not_replace_route_anchor() {
        let mut stair_area = navigation_test_area(10, 0, 1, 0.0, 0.0);
        stair_area.center.z = 16.0;
        stair_area.half_width = 64.0;
        stair_area.half_depth = 64.0;

        let mut upper_area = navigation_test_area(20, 1, 0, 128.0, 0.0);
        upper_area.center.z = 32.0;
        upper_area.half_width = 64.0;
        upper_area.half_depth = 64.0;

        // A broad lower floor overlaps the staircase in XY, but is not part
        // of the bot's intended route to the upper landing.
        let mut lower_floor = navigation_test_area(30, 1, 0, 0.0, 0.0);
        lower_floor.center.z = 0.0;
        lower_floor.half_width = 128.0;
        lower_floor.half_depth = 128.0;

        let connection = SpawnAiNavConnectionSnapshot {
            struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
            from_area_id: 10,
            to_area_id: 20,
            flags: 0,
            traversal_cost: 128.0,
            portal_center: abi::SpawnAiVec3 { x: 64.0, y: 0.0, z: 24.0 },
        };
        let mut context = SpawnAiContext::new();
        context.update_navigation(1, &[stair_area, upper_area, lower_floor], &[connection])
            .unwrap();

        let mut bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        bot.goal_position = abi::SpawnAiVec3 { x: 128.0, y: 0.0, z: 32.0 };
        let mut on_stairs = navigation_test_player(0.0, 77);
        on_stairs.origin.z = 16.0;
        on_stairs.flags |= SPAWN_AI_PLAYER_GROUNDED;

        let first = context.action_for_bot(&bot, Some(&on_stairs), 1.0);
        assert!(first.forward_move > 0.0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().route, vec![10, 20]);

        // The player is snapped by vertical distance to the lower floor now,
        // but remains close to the active stair-area footprint. Keep the
        // upper-landing route instead of replanning through the underfloor.
        let mut lower_snap = on_stairs;
        lower_snap.origin.z = 0.0;
        let second = context.action_for_bot(&bot, Some(&lower_snap), 1.1);
        assert!(second.forward_move > 0.0);
        let state = context.bot_navigation.get(&2).unwrap();
        assert_eq!(state.route, vec![10, 20]);
        assert_eq!(state.last_current_area, Some(10));
    }

    #[test]
    fn sharp_corridor_turns_reduce_forward_speed() {
        assert_eq!(turn_speed_scale(30.0, 0.0), 1.0);
        assert!((turn_speed_scale(75.0, 0.0) - 0.73).abs() < 0.001);
        assert!((turn_speed_scale(120.0, 0.0) - 0.50).abs() < 0.001);
        assert!((turn_speed_scale(-170.0, 170.0) - 1.0).abs() < 0.001);
    }

    #[test]
    fn vertical_jump_motion_does_not_prevent_stuck_recovery() {
        let mut context = navigation_detour_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let mut grounded = navigation_test_player(0.0, 77);
        grounded.flags |= SPAWN_AI_PLAYER_GROUNDED;

        let first = context.action_for_bot(&bot, Some(&grounded), 1.0);
        assert!(first.forward_move > 0.0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().route, vec![10, 20]);

        // Jumping vertically without changing XY must not reset the stuck
        // timer. While airborne, recovery waits for the next grounded check.
        let mut airborne = grounded;
        airborne.flags &= !SPAWN_AI_PLAYER_GROUNDED;
        airborne.origin.z = 24.0;
        let airborne_check = context.action_for_bot(&bot, Some(&airborne), 1.9);
        assert!(airborne_check.forward_move > 0.0);
        assert_eq!(airborne_check.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 0);
        assert!(context.bot_navigation.get(&2).unwrap().avoided_edges.is_empty());

        // Returning to the original height still counts as no horizontal
        // progress, so the first grounded jump attempt is emitted.
        let first_jump = context.action_for_bot(&bot, Some(&grounded), 2.8);
        assert!(first_jump.forward_move > 0.0);
        assert_ne!(first_jump.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(first_jump.buttons_mask, BOT_NAV_BUTTON_JUMP);
        assert_eq!(first_jump.buttons, BOT_NAV_BUTTON_JUMP);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 1);

        // One failed jump is enough: the next stuck timeout switches routes,
        // even if the player snapshot is still in a vertical jump arc.
        let reroute = context.action_for_bot(&bot, Some(&airborne), 3.7);
        assert_eq!(reroute.forward_move, 0.0);
        let state = context.bot_navigation.get(&2).unwrap();
        assert_eq!(state.avoided_edges, vec![(10, 20), (20, 10)]);
        assert_eq!(state.route, vec![10, 30, 20]);
        assert_eq!(state.stuck_jump_attempts, 0);

        let alternate = context.action_for_bot(&bot, Some(&airborne), 3.71);
        assert!(alternate.forward_move > 0.0);
        assert!((alternate.view_angles.y - 90.0).abs() < 0.001);
    }

    #[test]
    fn lateral_shuffling_toward_a_blocked_handle_does_not_reset_recovery() {
        let mut context = navigation_detour_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let mut player = navigation_test_player(0.0, 77);
        player.flags |= SPAWN_AI_PLAYER_GROUNDED;

        let initial = context.action_for_bot(&bot, Some(&player), 1.0);
        assert!(initial.forward_move > 0.0);

        // These positions move laterally by more than the old 16-unit
        // displacement threshold, but they do not get closer to the portal.
        player.origin.y = 24.0;
        let first_jump = context.action_for_bot(&bot, Some(&player), 1.9);
        assert_ne!(first_jump.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 1);

        player.origin.y = -24.0;
        let reroute = context.action_for_bot(&bot, Some(&player), 2.8);
        assert_eq!(reroute.forward_move, 0.0);
        let state = context.bot_navigation.get(&2).unwrap();
        assert_eq!(state.avoided_edges, vec![(10, 20), (20, 10)]);
        assert_eq!(state.route, vec![10, 30, 20]);
    }

    fn navigation_vertical_snap_detour_context() -> SpawnAiContext {
        let areas = [
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 10,
                flags: 0,
                first_connection: 0,
                connection_count: 2,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 20,
                flags: 0,
                first_connection: 2,
                connection_count: 0,
                center: abi::SpawnAiVec3 { x: 200.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            // This overlapping upper area becomes the nearest-area result
            // during a jump arc, despite no horizontal movement. It is not
            // part of the bot's intended lower-floor route.
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 30,
                flags: 0,
                first_connection: 2,
                connection_count: 1,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 24.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 40,
                flags: 0,
                first_connection: 3,
                connection_count: 1,
                center: abi::SpawnAiVec3 { x: 0.0, y: 100.0, z: 24.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
        ];
        let connections = [
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 200.0,
                portal_center: abi::SpawnAiVec3 { x: 100.0, y: 0.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10,
                to_area_id: 40,
                flags: 0,
                traversal_cost: 300.0,
                portal_center: abi::SpawnAiVec3 { x: 0.0, y: 50.0, z: 12.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 30,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 200.0,
                portal_center: abi::SpawnAiVec3 { x: 100.0, y: 0.0, z: 24.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 40,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 200.0,
                portal_center: abi::SpawnAiVec3 { x: 50.0, y: 50.0, z: 12.0 },
            },
        ];
        let mut context = SpawnAiContext::new();
        context.update_navigation(1, &areas, &connections).unwrap();
        context
    }

    #[test]
    fn vertical_area_snap_changes_do_not_reset_stuck_recovery() {
        let mut context = navigation_vertical_snap_detour_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let mut grounded = navigation_test_player(0.0, 77);
        grounded.flags |= SPAWN_AI_PLAYER_GROUNDED;

        let first = context.action_for_bot(&bot, Some(&grounded), 1.0);
        assert!(first.forward_move > 0.0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().route, vec![10, 20]);

        // The airborne position snaps to a different nav area because that
        // area is vertically closer, but there is no horizontal progress.
        let mut airborne = grounded;
        airborne.flags &= !SPAWN_AI_PLAYER_GROUNDED;
        airborne.origin.z = 24.0;
        let upper_area = context.action_for_bot(&bot, Some(&airborne), 1.9);
        assert!(upper_area.forward_move > 0.0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 0);
        assert!(context.bot_navigation.get(&2).unwrap().avoided_edges.is_empty());

        // Repeated vertical snaps must preserve the retry counter, eventually
        // blacklisting the lower-side edge and selecting the alternate route.
        let first_jump = context.action_for_bot(&bot, Some(&grounded), 2.8);
        assert_ne!(first_jump.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 1);

        let reroute = context.action_for_bot(&bot, Some(&airborne), 3.7);
        assert_eq!(reroute.forward_move, 0.0);
        let state = context.bot_navigation.get(&2).unwrap();
        assert_eq!(state.avoided_edges, vec![(10, 20), (20, 10)]);
        assert_eq!(state.route, vec![10, 40, 20]);
        assert_eq!(state.stuck_jump_attempts, 0);
    }

    #[test]
    fn vertical_only_portal_target_still_allows_stuck_jump_recovery() {
        let areas = [
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 10,
                flags: 0,
                first_connection: 0,
                connection_count: 1,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
            SpawnAiNavAreaSnapshot {
                struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
                area_id: 20,
                flags: 0,
                first_connection: 1,
                connection_count: 0,
                center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 64.0 },
                half_width: 32.0,
                half_depth: 32.0,
            },
        ];
        let connections = [SpawnAiNavConnectionSnapshot {
            struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
            from_area_id: 10,
            to_area_id: 20,
            flags: 0,
            traversal_cost: 64.0,
            portal_center: abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 32.0 },
        }];
        let mut context = SpawnAiContext::new();
        context.update_navigation(1, &areas, &connections).unwrap();

        let mut bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        bot.goal_position = abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 64.0 };
        let mut player = navigation_test_player(0.0, 77);
        player.flags |= SPAWN_AI_PLAYER_GROUNDED;

        let approach = context.action_for_bot(&bot, Some(&player), 1.0);
        assert_eq!(approach.forward_move, 0.0);
        assert!(approach.flags & SPAWN_AI_ACTION_SET_MOVEMENT != 0);

        // The horizontal portal delta is zero, but its height is not. The
        // old early return skipped this timer and never emitted a jump.
        let stuck = context.action_for_bot(&bot, Some(&player), 1.9);
        assert_eq!(stuck.forward_move, 0.0);
        assert_ne!(stuck.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(stuck.buttons, BOT_NAV_BUTTON_JUMP);
    }

    #[test]
    fn bot_waits_until_grounded_before_using_stuck_jump() {
        let mut context = navigation_detour_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let player = navigation_test_player(0.0, 77);

        let first = context.action_for_bot(&bot, Some(&player), 1.0);
        assert!(first.forward_move > 0.0);

        let airborne_stall = context.action_for_bot(&bot, Some(&player), 1.9);
        assert!(airborne_stall.forward_move > 0.0);
        assert_eq!(airborne_stall.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(context.bot_navigation.get(&2).unwrap().stuck_jump_attempts, 0);
        assert!(context.bot_navigation.get(&2).unwrap().avoided_edges.is_empty());

        let mut grounded = player;
        grounded.flags |= SPAWN_AI_PLAYER_GROUNDED;
        let landed_stall = context.action_for_bot(&bot, Some(&grounded), 2.8);
        assert_ne!(landed_stall.flags & SPAWN_AI_ACTION_SET_BUTTONS, 0);
        assert_eq!(landed_stall.buttons, BOT_NAV_BUTTON_JUMP);
    }

    #[test]
    fn clearing_bot_goal_emits_stop_and_discards_route_state() {
        let mut context = navigation_test_context();
        let bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        let player = navigation_test_player(0.0, 77);
        let moving = context.action_for_bot(&bot, Some(&player), 1.0);
        assert!(moving.forward_move > 0.0);
        assert!(context.bot_navigation.contains_key(&2));

        let stopped_bot = navigation_test_bot(SPAWN_AI_GOAL_NONE);
        let stopped = context.action_for_bot(&stopped_bot, Some(&player), 1.1);
        assert_eq!(stopped.flags, SPAWN_AI_ACTION_SET_MOVEMENT);
        assert_eq!(stopped.forward_move, 0.0);
        assert!(!context.bot_navigation.contains_key(&2));
    }

    #[test]
    fn random_goal_selection_returns_only_directly_reachable_area_centres() {
        let areas = [
            area(10, 0, 1, 0.0),
            area(20, 1, 1, 200.0),
            area(30, 2, 0, 400.0),
            area(40, 2, 0, 800.0),
        ];
        let connections = [
            connection(10, 20, 200.0),
            connection(20, 30, 200.0),
        ];
        let mut context = SpawnAiContext::new();
        context.update_navigation(9, &areas, &connections).unwrap();

        let start = abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 };
        let (goal, area_id) = context.navigation.as_ref().unwrap()
            .random_reachable_goal(start, 100.0, 500.0, 12345)
            .expect("reachable goal exists");
        assert!(area_id == 20 || area_id == 30);
        assert!(goal.x == 200.0 || goal.x == 400.0);
        assert_eq!(goal.y, 0.0);
        assert_eq!(goal.z, 0.0);
    }

    #[test]
    fn exported_random_goal_query_returns_a_reachable_goal() {
        let areas = [
            area(10, 0, 1, 0.0),
            area(20, 1, 0, 200.0),
        ];
        let connections = [connection(10, 20, 200.0)];
        let mut context = SpawnAiContext::new();
        context.update_navigation(17, &areas, &connections).unwrap();

        let mut goal = abi::SpawnAiVec3::default();
        let mut goal_area_id = 0;
        let status = unsafe {
            spawn_ai_pick_random_goal(
                &mut context,
                17,
                abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                100.0,
                500.0,
                7,
                &mut goal,
                &mut goal_area_id,
            )
        };
        assert_eq!(status, STATUS_OK);
        assert_eq!(goal_area_id, 20);
        assert_eq!(goal.x, 200.0);
    }

    #[test]
    fn exported_path_query_snaps_positions_and_returns_ordered_area_ids() {
        let areas = [
            area(10, 0, 1, 0.0),
            area(20, 1, 1, 64.0),
            area(30, 2, 0, 128.0),
        ];
        let connections = [
            connection(10, 20, 64.0),
            connection(20, 30, 64.0),
        ];
        let mut context = SpawnAiContext::new();
        context.update_navigation(44, &areas, &connections).unwrap();

        let start = abi::SpawnAiVec3 { x: 4.0, y: 0.0, z: 0.0 };
        let goal = abi::SpawnAiVec3 { x: 132.0, y: 0.0, z: 0.0 };
        let mut path = [0u32; 4];
        let mut path_count = 0u32;
        let mut start_id = 0u32;
        let mut goal_id = 0u32;

        // SAFETY: context and output pointers refer to live Rust-owned storage.
        let status = unsafe {
            spawn_ai_find_path(
                &mut context, 44, start, goal, 32.0, 64,
                path.as_mut_ptr(), path.len() as u32,
                &mut path_count, &mut start_id, &mut goal_id,
            )
        };

        assert_eq!(status, STATUS_OK);
        assert_eq!(start_id, 10);
        assert_eq!(goal_id, 30);
        assert_eq!(path_count, 3);
        assert_eq!(&path[..3], &[10, 20, 30]);
    }

    #[test]
    fn exported_path_query_reports_snap_failure_and_expansion_limit() {
        let areas = [area(10, 0, 0, 0.0)];
        let mut context = SpawnAiContext::new();
        context.update_navigation(3, &areas, &[]).unwrap();

        let mut path = [0u32; 1];
        let mut path_count = 0u32;
        let mut start_id = 0u32;
        let mut goal_id = 0u32;
        let start = abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 };
        let far_goal = abi::SpawnAiVec3 { x: 5000.0, y: 0.0, z: 0.0 };

        // SAFETY: all pointers reference live storage for the duration of the call.
        let snap_status = unsafe {
            spawn_ai_find_path(
                &mut context, 3, start, far_goal, 64.0, 64,
                path.as_mut_ptr(), 1, &mut path_count, &mut start_id, &mut goal_id,
            )
        };
        assert_eq!(snap_status, STATUS_POSITION_NOT_ON_NAV);

        let connected_areas = [
            area(10, 0, 1, 0.0),
            area(20, 1, 0, 64.0),
        ];
        let connected = [connection(10, 20, 64.0)];
        context.update_navigation(4, &connected_areas, &connected).unwrap();
        let goal = abi::SpawnAiVec3 { x: 64.0, y: 0.0, z: 0.0 };

        // SAFETY: all pointers reference live storage for the duration of the call.
        let budget_status = unsafe {
            spawn_ai_find_path(
                &mut context, 4, start, goal, 16.0, 0,
                path.as_mut_ptr(), 1, &mut path_count, &mut start_id, &mut goal_id,
            )
        };
        assert_eq!(budget_status, STATUS_EXPANSION_LIMIT);
        assert_eq!(start_id, 10);
        assert_eq!(goal_id, 20);
    }

    #[test]
    fn map_generation_change_discards_old_navigation_graph() {
        let mut context = SpawnAiContext::new();
        let areas = [area(10, 0, 0, 0.0)];
        context.update_navigation(1, &areas, &[]).unwrap();
        assert!(context.navigation.is_some());

        context.update_navigation(2, &[], &[]).unwrap();
        assert!(context.navigation.is_none());
        assert_eq!(context.last_map_generation, 2);
    }

    #[test]
    fn update_rejects_malformed_nav_graph_before_producing_actions() {
        let areas = [area(10, 0, 1, 0.0)];
        let connections = [connection(10, 999, 64.0)];
        let world = SpawnAiWorldSnapshot {
            struct_size: size_of::<SpawnAiWorldSnapshot>() as u32,
            abi_version: ABI_VERSION,
            server_tick: 10,
            map_generation: 7,
            reserved: 0,
            game_time_seconds: 1.0,
            players: core::ptr::null(),
            player_count: 0,
            nav_areas: areas.as_ptr(),
            nav_area_count: areas.len() as u32,
            nav_connections: connections.as_ptr(),
            nav_connection_count: connections.len() as u32,
        };
        let mut context = SpawnAiContext::new();
        let result = context.update_navigation(7, &areas, &connections);
        assert!(result.is_err());
        assert!(context.navigation.is_none());
        assert_eq!(world.nav_area_count, 1);
    }

    #[test]
    fn v2_corner_speed_scale_brakes_monotonically_for_sharper_turns() {
        let straight = turn_speed_scale_v2(10.0, 0.0);
        let moderate = turn_speed_scale_v2(45.0, 0.0);
        let sharp = turn_speed_scale_v2(90.0, 0.0);
        let reversal = turn_speed_scale_v2(135.0, 0.0);

        assert_eq!(straight, 1.0);
        assert!(moderate < straight);
        assert!(sharp < moderate);
        assert!(reversal <= sharp);
        assert!(reversal >= 0.35);
    }

    #[test]
    fn v2_heading_smoothing_rate_limits_large_turns_and_wraps_short_way() {
        let turned = smooth_v2_yaw(90.0, 0.0, 1.0 / 66.0);
        assert!(turned < 90.0);
        assert!(turned > 80.0);

        let wrapped = smooth_v2_yaw(179.0, -179.0, 1.0 / 66.0);
        let wrap_delta = normalize_yaw(wrapped - 179.0);
        assert!(wrap_delta > 0.0);
        assert!(wrap_delta < 2.0);
    }

    #[test]
    fn v2_steering_target_interpolates_waypoint_changes() {
        let start = abi::SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 };
        let target = abi::SpawnAiVec3 { x: 100.0, y: 50.0, z: 0.0 };
        let first = smooth_v2_target(None, start, 1.0 / 66.0);
        let second = smooth_v2_target(Some(first), target, 1.0 / 66.0);
        assert!(second.x > 0.0 && second.x < target.x);
        assert!(second.y > 0.0 && second.y < target.y);
    }

    #[test]
    fn v2_bots_receive_stable_distinct_route_and_lane_preferences() {
        assert_eq!(route_preference_for_user(3), 1);
        assert_eq!(route_preference_for_user(4), -1);
        assert_eq!(route_preference_for_user(5), 0);
        assert_eq!(lane_preference_for_user(3), 0.70);
        assert_eq!(lane_preference_for_user(4), 0.30);
        assert_eq!(lane_preference_for_user(5), 0.50);
    }

    #[test]
    fn v2_runtime_turns_gradually_instead_of_snapping_to_target_yaw() {
        let mut context = navigation_test_context();
        let mut bot = navigation_test_bot(SPAWN_AI_GOAL_POSITION);
        bot.flags |= SPAWN_AI_BOT_NAVIGATION_V2;

        let mut first_player = navigation_test_player(0.0, 77);
        first_player.eye_angles.y = 90.0;
        let first = context.action_for_bot(&bot, Some(&first_player), 1.0);
        assert!(first.view_angles.y < 90.0);
        assert!(first.view_angles.y > 80.0);

        let mut second_player = navigation_test_player(0.0, 77);
        second_player.eye_angles.y = first.view_angles.y;
        let second = context.action_for_bot(&bot, Some(&second_player), 1.015);
        assert!(second.view_angles.y < first.view_angles.y);
        assert!(second.view_angles.y > 0.0);
    }
}
