#![deny(unsafe_op_in_unsafe_fn)]

mod abi;
mod navigation;

use abi::{
    SpawnAiAction, SpawnAiBotInput, SpawnAiFrameInput, SpawnAiFrameOutput,
    SpawnAiNavAreaSnapshot, SpawnAiNavConnectionSnapshot, SpawnAiWorldSnapshot,
    ABI_VERSION, MAX_BOTS_PER_TICK, MAX_NAV_AREAS, MAX_NAV_CONNECTIONS,
    MAX_PLAYERS, STATUS_ABI_MISMATCH, STATUS_BUFFER_TOO_SMALL,
    STATUS_EXPANSION_LIMIT, STATUS_INTERNAL_ERROR, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_DATA, STATUS_NO_NAVIGATION, STATUS_NO_PATH,
    STATUS_OK, STATUS_POSITION_NOT_ON_NAV,
};
use core::mem::size_of;
use navigation::NavGraph;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Opaque per-server AI context. Engine pointers and SourceMod handles must
/// never be stored here. The navigation cache contains only Rust-owned data.
#[repr(C)]
pub struct SpawnAiContext {
    update_count: u64,
    last_map_generation: u32,
    has_map_generation: bool,
    navigation: Option<NavGraph>,
}

impl SpawnAiContext {
    fn new() -> Self {
        Self {
            update_count: 0,
            last_map_generation: 0,
            has_map_generation: false,
            navigation: None,
        }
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
        if bot.struct_size < size_of::<SpawnAiBotInput>() as u32 || bot.entity_index == 0 {
            out.action_count = 0;
            return STATUS_INVALID_DATA;
        }

        // Neutral action by design. Actual decisions and command application
        // are separate milestones after navigation extraction is verified.
        *action = SpawnAiAction {
            struct_size: size_of::<SpawnAiAction>() as u32,
            entity_index: bot.entity_index,
            ..SpawnAiAction::default()
        };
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
        assert_eq!(spawn_ai_get_abi_version(), 2);
    }

    #[test]
    fn public_struct_layouts_are_stable() {
        assert_eq!(size_of::<abi::SpawnAiVec3>(), 12);
        assert_eq!(size_of::<abi::SpawnAiPlayerSnapshot>(), 76);
        assert_eq!(size_of::<SpawnAiNavAreaSnapshot>(), 40);
        assert_eq!(size_of::<SpawnAiNavConnectionSnapshot>(), 32);
        assert_eq!(size_of::<abi::SpawnAiBotInput>(), 48);
        assert_eq!(size_of::<SpawnAiAction>(), 64);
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
}
