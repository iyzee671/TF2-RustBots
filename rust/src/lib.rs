#![deny(unsafe_op_in_unsafe_fn)]

mod abi;

use abi::{
    SpawnAiAction, SpawnAiBotInput, SpawnAiFrameInput, SpawnAiFrameOutput,
    SpawnAiWorldSnapshot, ABI_VERSION, MAX_BOTS_PER_TICK, MAX_NAV_AREAS,
    MAX_NAV_CONNECTIONS, MAX_PLAYERS, STATUS_ABI_MISMATCH,
    STATUS_BUFFER_TOO_SMALL, STATUS_INTERNAL_ERROR, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_DATA, STATUS_OK,
};
use core::mem::size_of;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Opaque per-server AI context. Engine pointers and SourceMod handles must
/// never be stored here.
#[repr(C)]
pub struct SpawnAiContext {
    update_count: u64,
    last_map_generation: u32,
    has_map_generation: bool,
}

impl SpawnAiContext {
    fn new() -> Self {
        Self {
            update_count: 0,
            last_map_generation: 0,
            has_map_generation: false,
        }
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

        // Neutral action by design. The first milestone tests the interface;
        // actual player-like decisions will be added in later milestones.
        *action = SpawnAiAction {
            struct_size: size_of::<SpawnAiAction>() as u32,
            entity_index: bot.entity_index,
            ..SpawnAiAction::default()
        };
    }

    if !ctx.has_map_generation || ctx.last_map_generation != world.map_generation {
        ctx.last_map_generation = world.map_generation;
        ctx.has_map_generation = true;
    }
    ctx.update_count = ctx.update_count.saturating_add(1);

    out.abi_version = ABI_VERSION;
    out.action_count = frame.bot_count;
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_expected() {
        assert_eq!(spawn_ai_get_abi_version(), 1);
    }

    #[test]
    fn public_struct_layouts_are_stable() {
        assert_eq!(size_of::<abi::SpawnAiVec3>(), 12);
        assert_eq!(size_of::<abi::SpawnAiPlayerSnapshot>(), 76);
        assert_eq!(size_of::<abi::SpawnAiNavAreaSnapshot>(), 40);
        assert_eq!(size_of::<abi::SpawnAiNavConnectionSnapshot>(), 32);
        assert_eq!(size_of::<abi::SpawnAiBotInput>(), 48);
        assert_eq!(size_of::<SpawnAiAction>(), 64);
    }
}
