//! Validated, engine-independent navigation graph and bounded A* search.
//!
//! The C++ layer owns engine access and supplies copied POD snapshots. This
//! module owns only Rust data and never retains pointers into the game engine.

use crate::abi::{
    SpawnAiNavAreaSnapshot, SpawnAiNavConnectionSnapshot, MAX_NAV_AREAS,
    MAX_NAV_CONNECTIONS,
};
use core::mem::size_of;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

const NAV_AREA_BLOCKED: u32 = 1 << 0;
const NAV_AREA_JUMP: u32 = 1 << 2;
const NAV_AREA_OBSTACLE_TOP: u32 = crate::abi::SPAWN_AI_NAV_OBSTACLE_TOP;
const NAV_AREA_NO_JUMP: u32 = crate::abi::SPAWN_AI_NAV_NO_JUMP;
const NAV_AREA_STAIRS: u32 = crate::abi::SPAWN_AI_NAV_STAIRS;
const NAV_AREA_AVOID: u32 = crate::abi::SPAWN_AI_NAV_AVOID;
const NAV_AREA_PRECISE: u32 = crate::abi::SPAWN_AI_NAV_PRECISE;
const NAV_AVOID_COST_MULTIPLIER: f32 = 4.0;
const NAV_CONNECTION_JUMP_UP: u32 = crate::abi::SPAWN_AI_NAV_CONNECTION_JUMP_UP;
const NAV_CONNECTION_DROP_DOWN: u32 = crate::abi::SPAWN_AI_NAV_CONNECTION_DROP_DOWN;
const NAV_CONNECTION_UNTRAVERSABLE_UP: u32 =
    crate::abi::SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_UP;
const NAV_CONNECTION_UNTRAVERSABLE_DROP: u32 =
    crate::abi::SPAWN_AI_NAV_CONNECTION_UNTRAVERSABLE_DROP;
const NAV_JUMP_COST_MULTIPLIER: f32 = 2.0;
const NAV_ROUTE_SIDE_PREFERENCE_PENALTY: f32 = 1.015;
const NAV_ROUTE_SIDE_DEAD_ZONE: f32 = 24.0;
const COST_EPSILON: f32 = 0.000_01;

#[derive(Clone, Copy, Debug)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    fn from_abi(value: crate::abi::SpawnAiVec3) -> Self {
        Self {
            x: value.x,
            y: value.y,
            z: value.z,
        }
    }

    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    fn distance(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

#[derive(Clone, Debug)]
struct NavEdge {
    to: usize,
    traversal_cost: f32,
    flags: u32,
    portal_center: Vec3,
}

#[derive(Clone, Debug)]
struct NavNode {
    id: u32,
    flags: u32,
    center: Vec3,
    half_width: f32,
    half_depth: f32,
    edges: Vec<NavEdge>,
}

/// Immutable Rust-owned graph for one map generation.
#[derive(Clone, Debug, Default)]
pub(crate) struct NavGraph {
    nodes: Vec<NavNode>,
    area_index: HashMap<u32, usize>,
    edge_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathSearchResult {
    Found(Vec<u32>),
    NotFound,
    ExpansionLimit,
}

#[derive(Clone, Copy, Debug)]
struct OpenEntry {
    area_index: usize,
    g_score: f32,
    f_score: f32,
    sequence: u64,
}

impl PartialEq for OpenEntry {
    fn eq(&self, other: &Self) -> bool {
        self.sequence == other.sequence
    }
}

impl Eq for OpenEntry {}

impl PartialOrd for OpenEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OpenEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is a max-heap. Reverse f-score and insertion order to
        // process the lowest estimate first, deterministically on ties.
        other
            .f_score
            .total_cmp(&self.f_score)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl NavGraph {
    pub(crate) fn from_snapshot(
        areas: &[SpawnAiNavAreaSnapshot],
        connections: &[SpawnAiNavConnectionSnapshot],
    ) -> Result<Self, &'static str> {
        if areas.len() > MAX_NAV_AREAS as usize
            || connections.len() > MAX_NAV_CONNECTIONS as usize
        {
            return Err("navigation snapshot exceeds ABI limits");
        }

        if areas.is_empty() && !connections.is_empty() {
            return Err("connections were supplied without navigation areas");
        }

        let mut area_index = HashMap::with_capacity(areas.len());
        let mut nodes = Vec::with_capacity(areas.len());

        for (index, area) in areas.iter().enumerate() {
            if area.struct_size < size_of::<SpawnAiNavAreaSnapshot>() as u32 {
                return Err("navigation area record is smaller than the ABI structure");
            }
            if area.area_id == 0 {
                return Err("navigation area ID zero is reserved");
            }

            let center = Vec3::from_abi(area.center);
            if !center.is_finite()
                || !area.half_width.is_finite()
                || !area.half_depth.is_finite()
                || area.half_width < 0.0
                || area.half_depth < 0.0
            {
                return Err("navigation area contains invalid geometry");
            }

            if area_index.insert(area.area_id, index).is_some() {
                return Err("navigation area IDs must be unique");
            }

            nodes.push(NavNode {
                id: area.area_id,
                flags: area.flags,
                center,
                half_width: area.half_width,
                half_depth: area.half_depth,
                edges: Vec::with_capacity(area.connection_count as usize),
            });
        }

        let mut referenced_connections = vec![false; connections.len()];
        let mut edge_count = 0usize;

        for (from_index, area) in areas.iter().enumerate() {
            let first = area.first_connection as usize;
            let count = area.connection_count as usize;
            let end = first
                .checked_add(count)
                .ok_or("navigation connection range overflow")?;
            if end > connections.len() {
                return Err("navigation area connection range is out of bounds");
            }

            for connection_index in first..end {
                if referenced_connections[connection_index] {
                    return Err("navigation connection ranges overlap");
                }
                referenced_connections[connection_index] = true;

                let connection = &connections[connection_index];
                if connection.struct_size
                    < size_of::<SpawnAiNavConnectionSnapshot>() as u32
                {
                    return Err("navigation connection record is smaller than the ABI structure");
                }
                if connection.from_area_id != area.area_id {
                    return Err("navigation connection is stored under the wrong source area");
                }

                let Some(&to_index) = area_index.get(&connection.to_area_id) else {
                    return Err("navigation connection points to an unknown area");
                };

                let portal = Vec3::from_abi(connection.portal_center);
                if !portal.is_finite()
                    || !connection.traversal_cost.is_finite()
                    || connection.traversal_cost <= 0.0
                {
                    return Err("navigation connection contains invalid cost or geometry");
                }

                nodes[from_index].edges.push(NavEdge {
                    to: to_index,
                    traversal_cost: connection.traversal_cost,
                    flags: connection.flags,
                    portal_center: portal,
                });
                edge_count += 1;
            }
        }

        if referenced_connections.iter().any(|referenced| !referenced) {
            return Err("navigation snapshot contains unassigned connections");
        }

        Ok(Self {
            nodes,
            area_index,
            edge_count,
        })
    }

    #[cfg(test)]
    fn area_count(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(test)]
    fn edge_count(&self) -> usize {
        self.edge_count
    }

    /// Measure distance from a position to an area's axis-aligned footprint
    /// and centre-height plane. Used by route-following hysteresis to avoid
    /// snapping down to an overlapping floor while the bot is on stairs.
    pub(crate) fn area_distance(
        &self,
        area_id: u32,
        position: crate::abi::SpawnAiVec3,
    ) -> Option<f32> {
        let &index = self.area_index.get(&area_id)?;
        let node = &self.nodes[index];
        let outside_x = (position.x - node.center.x).abs() - node.half_width;
        let outside_y = (position.y - node.center.y).abs() - node.half_depth;
        let dx = outside_x.max(0.0);
        let dy = outside_y.max(0.0);
        let dz = position.z - node.center.z;
        let distance_squared = dx * dx + dy * dy + dz * dz;
        if !distance_squared.is_finite() {
            return None;
        }
        Some(distance_squared.sqrt())
    }

    /// Resolve a world-space position to the closest area footprint.
    ///
    /// The current ABI stores axis-aligned XY half-extents plus the area's
    /// centre height. Distance is measured to that footprint in XY and to the
    /// centre plane in Z. Ties are resolved by the lower area ID, not insertion
    /// order, so the result is deterministic across equivalent snapshots.
    pub(crate) fn find_nearest_area(
        &self,
        position: crate::abi::SpawnAiVec3,
        max_snap_distance: f32,
    ) -> Option<u32> {
        let point = Vec3::from_abi(position);
        if !point.is_finite()
            || !max_snap_distance.is_finite()
            || max_snap_distance <= 0.0
        {
            return None;
        }

        let max_distance_squared = max_snap_distance * max_snap_distance;
        if !max_distance_squared.is_finite() {
            return None;
        }

        let mut nearest: Option<(usize, f32)> = None;
        for (index, node) in self.nodes.iter().enumerate() {
            if node.flags & NAV_AREA_BLOCKED != 0 {
                continue;
            }

            let outside_x = (point.x - node.center.x).abs() - node.half_width;
            let outside_y = (point.y - node.center.y).abs() - node.half_depth;
            let dx = outside_x.max(0.0);
            let dy = outside_y.max(0.0);
            let dz = point.z - node.center.z;
            let distance_squared = dx * dx + dy * dy + dz * dz;

            if !distance_squared.is_finite() || distance_squared > max_distance_squared {
                continue;
            }

            let should_replace = match nearest {
                None => true,
                Some((best_index, best_distance)) => {
                    distance_squared < best_distance
                        || (distance_squared == best_distance
                            && node.id < self.nodes[best_index].id)
                }
            };
            if should_replace {
                nearest = Some((index, distance_squared));
            }
        }

        nearest.map(|(index, _)| self.nodes[index].id)
    }

    /// Select a deterministic pseudo-random area centre reachable from the
    /// supplied start position through directed navmesh connections. Areas in
    /// the preferred distance band are used when possible; smaller maps fall
    /// back to any other reachable area at least 96 units away.
    pub(crate) fn random_reachable_goal(
        &self,
        start_position: crate::abi::SpawnAiVec3,
        min_distance: f32,
        max_distance: f32,
        seed: u64,
    ) -> Option<(crate::abi::SpawnAiVec3, u32)> {
        let start = Vec3::from_abi(start_position);
        if !start.is_finite()
            || !min_distance.is_finite()
            || !max_distance.is_finite()
            || min_distance < 0.0
            || max_distance <= min_distance
            || max_distance > 16384.0
        {
            return None;
        }

        let start_area_id = self.find_nearest_area(start_position, 512.0)?;
        let &start_index = self.area_index.get(&start_area_id)?;
        let min_squared = min_distance * min_distance;
        let max_squared = max_distance * max_distance;

        let mut visited = vec![false; self.nodes.len()];
        let mut queue = VecDeque::new();
        let mut preferred = Vec::new();
        let mut fallback = Vec::new();
        visited[start_index] = true;
        queue.push_back(start_index);

        while let Some(current_index) = queue.pop_front() {
            for edge in &self.nodes[current_index].edges {
                let next_index = edge.to;
                if visited[next_index]
                    || edge.flags
                        & (NAV_CONNECTION_UNTRAVERSABLE_UP
                            | NAV_CONNECTION_UNTRAVERSABLE_DROP) != 0
                    || self.nodes[next_index].flags
                        & (NAV_AREA_BLOCKED | NAV_AREA_OBSTACLE_TOP) != 0
                {
                    // The current locomotion layer cannot perform a reliable
                    // obstacle climb. Do not select or route through obstacle
                    // tops during automatic wandering.
                    continue;
                }

                visited[next_index] = true;
                queue.push_back(next_index);

                let candidate = &self.nodes[next_index];
                let dx = candidate.center.x - start.x;
                let dy = candidate.center.y - start.y;
                let distance_squared = dx * dx + dy * dy;
                if !distance_squared.is_finite() || distance_squared < 96.0 * 96.0 {
                    continue;
                }

                if candidate.flags & NAV_AREA_AVOID != 0 {
                    // The area can still be used as a bridge to other goals,
                    // but do not choose it as an automatic wandering target.
                    continue;
                }
                fallback.push(next_index);
                if distance_squared >= min_squared && distance_squared <= max_squared {
                    preferred.push(next_index);
                }
            }
        }

        let candidates = if preferred.is_empty() {
            &fallback
        } else {
            &preferred
        };
        if candidates.is_empty() {
            return None;
        }

        // SplitMix64 keeps random goal selection dependency-free and makes it
        // reproducible in tests while accepting a fresh SourceMod seed at runtime.
        let mut value = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^= value >> 31;
        let selected_index = (value % candidates.len() as u64) as usize;
        let selected = &self.nodes[candidates[selected_index]];

        Some((
            crate::abi::SpawnAiVec3 {
                x: selected.center.x,
                y: selected.center.y,
                z: selected.center.z,
            },
            selected.id,
        ))
    }

    /// Return a transition waypoint just beyond the shared portal.
    ///
    /// The small inward offset encourages the bot to cross into the next area
    /// instead of stopping directly on a boundary where nearest-area snapping
    /// could alternate between adjacent areas.
    pub(crate) fn transition_waypoint(
        &self,
        from_area_id: u32,
        to_area_id: u32,
    ) -> Option<crate::abi::SpawnAiVec3> {
        let &from_index = self.area_index.get(&from_area_id)?;
        let edge = self.nodes[from_index]
            .edges
            .iter()
            .find(|edge| self.nodes[edge.to].id == to_area_id)?;
        let target_center = self.nodes[edge.to].center;
        let dx = target_center.x - edge.portal_center.x;
        let dy = target_center.y - edge.portal_center.y;
        let dz = target_center.z - edge.portal_center.z;
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        let push = if length > 0.001 {
            24.0f32.min(length * 0.5) / length
        } else {
            0.0
        };

        Some(crate::abi::SpawnAiVec3 {
            x: edge.portal_center.x + dx * push,
            y: edge.portal_center.y + dy * push,
            z: edge.portal_center.z + dz * push,
        })
    }

    /// Return the first safe steering corner through a short sequence of
    /// adjacent navmesh portals. The corridor is limited by portal count,
    /// vertical displacement and jump edges so the funnel cannot shortcut
    /// between stacked floors or across a required jump.
    pub(crate) fn route_lookahead_target(
        &self,
        start_position: crate::abi::SpawnAiVec3,
        current_area_id: u32,
        route: &[u32],
        next_area_index: usize,
        final_goal: crate::abi::SpawnAiVec3,
    ) -> Option<crate::abi::SpawnAiVec3> {
        let &current_index = self.area_index.get(&current_area_id)?;

        // A position goal may be snapped to a nearby nav area even when the
        // requested coordinates lie outside that area's walkable footprint.
        // Following the raw point after reaching the final area can send the
        // player straight into a building wall or around an inaccessible
        // exterior corner. Keep the final steering point inside the resolved
        // goal area's footprint with enough clearance for the player hull.
        let goal_area_id = *route.last().unwrap_or(&current_area_id);
        let &goal_area_index = self.area_index.get(&goal_area_id)?;
        let goal_area = &self.nodes[goal_area_index];
        const GOAL_HULL_CLEARANCE: f32 = 24.0;
        let usable_half_width = (goal_area.half_width - GOAL_HULL_CLEARANCE).max(0.0);
        let usable_half_depth = (goal_area.half_depth - GOAL_HULL_CLEARANCE).max(0.0);
        let resolved_goal = crate::abi::SpawnAiVec3 {
            x: final_goal.x.clamp(
                goal_area.center.x - usable_half_width,
                goal_area.center.x + usable_half_width,
            ),
            y: final_goal.y.clamp(
                goal_area.center.y - usable_half_depth,
                goal_area.center.y + usable_half_depth,
            ),
            z: if (final_goal.z - goal_area.center.z).abs() <= 64.0 {
                final_goal.z
            } else {
                goal_area.center.z
            },
        };

        if next_area_index >= route.len() {
            return Some(resolved_goal);
        }

        const MAX_LOOKAHEAD_PORTALS: usize = 8;
        const MAX_LOOKAHEAD_HEIGHT: f32 = 48.0;

        let base_height = self.nodes[current_index].center.z;
        let mut portals = Vec::with_capacity(MAX_LOOKAHEAD_PORTALS);
        let mut from_area_id = current_area_id;
        let mut corridor_end = crate::abi::SpawnAiVec3 {
            x: self.nodes[current_index].center.x,
            y: self.nodes[current_index].center.y,
            z: self.nodes[current_index].center.z,
        };
        let mut reached_goal_area = false;

        let end_index = route.len().min(next_area_index + MAX_LOOKAHEAD_PORTALS);
        for route_index in next_area_index..end_index {
            let to_area_id = route[route_index];
            let from_index = *self.area_index.get(&from_area_id)?;
            let to_index = *self.area_index.get(&to_area_id)?;
            let from_node = &self.nodes[from_index];
            let to_node = &self.nodes[to_index];

            if !portals.is_empty()
                && (to_node.center.z - base_height).abs() > MAX_LOOKAHEAD_HEIGHT
            {
                break;
            }

            let edge = from_node.edges.iter()
                .find(|edge| self.nodes[edge.to].id == to_area_id)?;
            let jump_required = self.transition_requires_jump(from_area_id, to_area_id);
            let drop_down_transition = self.transition_is_drop_down(from_area_id, to_area_id);
            let transition_flags = from_node.flags | to_node.flags;
            let obstacle_top_transition = transition_flags & NAV_AREA_OBSTACLE_TOP != 0;
            let precise_transition = transition_flags & NAV_AREA_PRECISE != 0;
            let special_transition = jump_required
                || drop_down_transition
                || obstacle_top_transition
                || precise_transition;
            let (left, right) = if special_transition {
                // Keep jump, obstacle-top and precise portals as points;
                // do not smooth across a traversal that needs exact alignment.
                (edge.portal_center, edge.portal_center)
            } else {
                self.portal_sides(from_index, edge)?
            };
            portals.push((left, right));
            corridor_end = crate::abi::SpawnAiVec3 {
                x: to_node.center.x,
                y: to_node.center.y,
                z: edge.portal_center.z,
            };
            from_area_id = to_area_id;

            // Do not smooth past a transition which requires a jump. The
            // immediate portal remains the target so the existing jump pulse
            // logic can trigger at its proper distance.
            if special_transition {
                if drop_down_transition {
                    // A drop path must carry the bot beyond the ledge. A target
                    // exactly on the shared boundary can make the controller
                    // stop on the high surface forever. Aim a short distance
                    // into the lower area while preserving its landing height;
                    // ordinary forward movement then walks the bot off the lip.
                    let dx = to_node.center.x - edge.portal_center.x;
                    let dy = to_node.center.y - edge.portal_center.y;
                    let horizontal_length = (dx * dx + dy * dy).sqrt();
                    if horizontal_length > 1.0 {
                        let push = 64.0f32.min(horizontal_length * 0.5);
                        let scale = push / horizontal_length;
                        return Some(crate::abi::SpawnAiVec3 {
                            x: edge.portal_center.x + dx * scale,
                            y: edge.portal_center.y + dy * scale,
                            z: to_node.center.z,
                        });
                    }
                }

                // Preserve exact portal alignment for jump, obstacle-top and
                // PRECISE transitions instead of letting the funnel aim past it.
                return Some(crate::abi::SpawnAiVec3 {
                    x: edge.portal_center.x,
                    y: edge.portal_center.y,
                    z: edge.portal_center.z,
                });
            }

            if route_index + 1 == route.len() {
                corridor_end = resolved_goal;
                reached_goal_area = true;
                break;
            }
        }

        if portals.is_empty() {
            return self.transition_waypoint(current_area_id, route[next_area_index]);
        }

        // If the lookahead window reached the goal area, use the actual goal.
        // Otherwise stop the funnel in the last included area rather than
        // aiming through transitions which were intentionally not examined.
        if reached_goal_area {
            corridor_end = final_goal;
        }

        let start = Vec3::from_abi(start_position);
        let end = Vec3::from_abi(corridor_end);
        if !start.is_finite() || !end.is_finite() {
            return None;
        }

        let target = funnel_first_corner(start, end, &portals);
        Some(crate::abi::SpawnAiVec3 {
            x: target.x,
            y: target.y,
            z: target.z,
        })
    }

    /// Convert a validated A* area sequence into an explicit sequence of
    /// directional portals for Navigation V2. The legacy follower uses a
    /// 42-unit portal-edge inset to keep the player hull clear of jambs; the
    /// original geometry helper already applies 28 units, so V2 trims a
    /// further 14 units from each end.
    #[allow(dead_code)] // Used when the V2 follower is connected to runtime movement.
    pub(crate) fn build_route_corridor(
        &self,
        route: &[u32],
    ) -> Option<crate::navigation_v2::RouteCorridor> {
        if route.is_empty() {
            return None;
        }

        let mut portals = Vec::with_capacity(route.len().saturating_sub(1));
        for pair in route.windows(2) {
            let from_area_id = pair[0];
            let to_area_id = pair[1];
            let &from_index = self.area_index.get(&from_area_id)?;
            let &to_index = self.area_index.get(&to_area_id)?;
            let from_node = &self.nodes[from_index];
            let to_node = &self.nodes[to_index];
            let edge = from_node.edges.iter()
                .find(|edge| self.nodes[edge.to].id == to_area_id)?;

            let (mut left, mut right) = self.portal_sides(from_index, edge)?;
            let segment_dx = right.x - left.x;
            let segment_dy = right.y - left.y;
            let segment_length = (segment_dx * segment_dx + segment_dy * segment_dy).sqrt();
            if segment_length > 0.001 {
                let additional_inset = 14.0f32.min(segment_length * 0.5);
                let scale = additional_inset / segment_length;
                left.x += segment_dx * scale;
                left.y += segment_dy * scale;
                right.x -= segment_dx * scale;
                right.y -= segment_dy * scale;
            }

            let center_dx = to_node.center.x - from_node.center.x;
            let center_dy = to_node.center.y - from_node.center.y;
            portals.push(crate::navigation_v2::RoutePortal::new(
                from_area_id,
                to_area_id,
                crate::abi::SpawnAiVec3 {
                    x: edge.portal_center.x,
                    y: edge.portal_center.y,
                    z: edge.portal_center.z,
                },
                crate::abi::SpawnAiVec3 { x: left.x, y: left.y, z: edge.portal_center.z },
                crate::abi::SpawnAiVec3 { x: right.x, y: right.y, z: edge.portal_center.z },
                center_dx,
                center_dy,
                to_node.center.z - from_node.center.z,
                edge.flags,
            ));
        }

        crate::navigation_v2::RouteCorridor::new(route.to_vec(), portals)
    }

    fn portal_sides(
        &self,
        from_index: usize,
        edge: &NavEdge,
    ) -> Option<(Vec3, Vec3)> {
        let from = &self.nodes[from_index];
        let to = self.nodes.get(edge.to)?;

        let horizontal_dx = to.center.x - from.center.x;
        let horizontal_dy = to.center.y - from.center.y;
        if horizontal_dx * horizontal_dx + horizontal_dy * horizontal_dy <= 1.0 {
            let point = edge.portal_center;
            return Some((point, point));
        }

        let from_min_x = from.center.x - from.half_width;
        let from_max_x = from.center.x + from.half_width;
        let from_min_y = from.center.y - from.half_depth;
        let from_max_y = from.center.y + from.half_depth;
        let to_min_x = to.center.x - to.half_width;
        let to_max_x = to.center.x + to.half_width;
        let to_min_y = to.center.y - to.half_depth;
        let to_max_y = to.center.y + to.half_depth;

        let min_x = from_min_x.max(to_min_x);
        let max_x = from_max_x.min(to_max_x);
        let min_y = from_min_y.max(to_min_y);
        let max_y = from_max_y.min(to_max_y);
        if min_x > max_x || min_y > max_y {
            let point = edge.portal_center;
            return Some((point, point));
        }

        let span_x = max_x - min_x;
        let span_y = max_y - min_y;
        let mut first;
        let mut second;
        if span_x >= span_y {
            let middle_y = edge.portal_center.y.clamp(min_y, max_y);
            // Player-centre clearance: 24-unit hull half-width plus margin.
            let inset = 28.0f32.min(span_x * 0.5);
            first = Vec3 {
                x: min_x + inset,
                y: middle_y,
                z: edge.portal_center.z,
            };
            second = Vec3 {
                x: max_x - inset,
                y: middle_y,
                z: edge.portal_center.z,
            };
        } else {
            let middle_x = edge.portal_center.x.clamp(min_x, max_x);
            let inset = 28.0f32.min(span_y * 0.5);
            first = Vec3 {
                x: middle_x,
                y: min_y + inset,
                z: edge.portal_center.z,
            };
            second = Vec3 {
                x: middle_x,
                y: max_y - inset,
                z: edge.portal_center.z,
            };
        }

        let dx = to.center.x - from.center.x;
        let dy = to.center.y - from.center.y;
        let first_side = dx * (first.y - edge.portal_center.y)
            - dy * (first.x - edge.portal_center.x);
        let second_side = dx * (second.y - edge.portal_center.y)
            - dy * (second.x - edge.portal_center.x);

        if first_side >= second_side {
            Some((first, second))
        } else {
            core::mem::swap(&mut first, &mut second);
            Some((first, second))
        }
    }

    /// Return the shared portal centre for a directed transition.
    pub(crate) fn transition_portal_center(
        &self,
        from_area_id: u32,
        to_area_id: u32,
    ) -> Option<crate::abi::SpawnAiVec3> {
        let &from_index = self.area_index.get(&from_area_id)?;
        let edge = self.nodes[from_index]
            .edges
            .iter()
            .find(|edge| self.nodes[edge.to].id == to_area_id)?;
        Some(crate::abi::SpawnAiVec3 {
            x: edge.portal_center.x,
            y: edge.portal_center.y,
            z: edge.portal_center.z,
        })
    }

    /// Whether this directed transition is a supported fall from the source
    /// area to a lower destination area.
    pub(crate) fn transition_is_drop_down(
        &self,
        from_area_id: u32,
        to_area_id: u32,
    ) -> bool {
        let Some(&from_index) = self.area_index.get(&from_area_id) else {
            return false;
        };
        self.nodes[from_index]
            .edges
            .iter()
            .find(|edge| self.nodes[edge.to].id == to_area_id)
            .map(|edge| edge.flags & NAV_CONNECTION_DROP_DOWN != 0)
            .unwrap_or(false)
    }

    /// A jump attribute on either side of a transition marks this traversal
    /// as requiring a jump, except for directed drop-down edges.
    pub(crate) fn transition_requires_jump(
        &self,
        from_area_id: u32,
        to_area_id: u32,
    ) -> bool {
        let Some(&from_index) = self.area_index.get(&from_area_id) else {
            return false;
        };
        let Some(&to_index) = self.area_index.get(&to_area_id) else {
            return false;
        };
        let edge = self.nodes[from_index]
            .edges
            .iter()
            .find(|edge| self.nodes[edge.to].id == to_area_id);
        let Some(edge) = edge else {
            return false;
        };
        if edge.flags
            & (NAV_CONNECTION_DROP_DOWN
                | NAV_CONNECTION_UNTRAVERSABLE_UP
                | NAV_CONNECTION_UNTRAVERSABLE_DROP) != 0
        {
            return false;
        }

        let transition_area_flags =
            self.nodes[from_index].flags | self.nodes[to_index].flags;
        if transition_area_flags & NAV_AREA_OBSTACLE_TOP != 0 {
            // OBSTACLE_TOP is a climb point, not a generic jump instruction.
            // This locomotion layer deliberately routes around it rather than
            // issuing a speculative jump at the obstacle.
            return false;
        }
        if transition_area_flags & (NAV_AREA_NO_JUMP | NAV_AREA_STAIRS) != 0 {
            // Explicit map annotations win over inferred edge-height jumps.
            // Stairs should be walked; NO_JUMP inhibits discontinuity jumps.
            return false;
        }

        let edge_requires_jump = edge.flags & NAV_CONNECTION_JUMP_UP != 0;
        edge_requires_jump || transition_area_flags & NAV_AREA_JUMP != 0
    }

    /// Find a shortest weighted path using A*. The expansion limit prevents a
    /// malformed or unexpectedly large search from consuming an unbounded
    /// amount of one server-frame's work. A later milestone will make searches
    /// resumable across frames.
    pub(crate) fn find_path(
        &self,
        start_area_id: u32,
        goal_area_id: u32,
        max_expansions: usize,
    ) -> PathSearchResult {
        self.find_path_avoiding_edges(
            start_area_id,
            goal_area_id,
            max_expansions,
            &[],
        )
    }

    /// Find a route while excluding specific directed area transitions.
    /// This is used by local stuck recovery when a navmesh portal is physically
    /// obstructed even though the static graph marks it as connected.
    pub(crate) fn find_path_avoiding_edges(
        &self,
        start_area_id: u32,
        goal_area_id: u32,
        max_expansions: usize,
        avoided_edges: &[(u32, u32)],
    ) -> PathSearchResult {
        self.find_path_avoiding_edges_with_preference(
            start_area_id, goal_area_id, max_expansions, avoided_edges, 0,
        )
    }

    /// Find a route with a bounded per-bot preference for one side of the
    /// start-to-goal axis. This is a soft cost preference, never a hard block.
    pub(crate) fn find_path_avoiding_edges_with_preference(
        &self,
        start_area_id: u32,
        goal_area_id: u32,
        max_expansions: usize,
        avoided_edges: &[(u32, u32)],
        route_preference: i8,
    ) -> PathSearchResult {
        let Some(&start) = self.area_index.get(&start_area_id) else {
            return PathSearchResult::NotFound;
        };
        let Some(&goal) = self.area_index.get(&goal_area_id) else {
            return PathSearchResult::NotFound;
        };

        if self.nodes[start].flags & NAV_AREA_BLOCKED != 0
            || self.nodes[goal].flags & NAV_AREA_BLOCKED != 0
        {
            return PathSearchResult::NotFound;
        }

        if start == goal {
            return PathSearchResult::Found(vec![start_area_id]);
        }

        let start_center = self.nodes[start].center;
        let goal_center = self.nodes[goal].center;
        let route_dx = goal_center.x - start_center.x;
        let route_dy = goal_center.y - start_center.y;
        let route_length = (route_dx * route_dx + route_dy * route_dy).sqrt();
        let route_preference = route_preference.clamp(-1, 1);

        if max_expansions == 0 {
            return PathSearchResult::ExpansionLimit;
        }

        let mut open = BinaryHeap::new();
        let mut g_scores = vec![f32::INFINITY; self.nodes.len()];
        let mut parents = vec![None; self.nodes.len()];
        let mut sequence = 0u64;
        let mut expansions = 0usize;

        g_scores[start] = 0.0;
        open.push(OpenEntry {
            area_index: start,
            g_score: 0.0,
            f_score: self.nodes[start].center.distance(self.nodes[goal].center),
            sequence,
        });

        while let Some(current) = open.pop() {
            if current.g_score > g_scores[current.area_index] + COST_EPSILON {
                continue;
            }

            if current.area_index == goal {
                let mut path = Vec::new();
                let mut cursor = goal;
                path.push(self.nodes[cursor].id);
                while cursor != start {
                    let Some(parent) = parents[cursor] else {
                        return PathSearchResult::NotFound;
                    };
                    cursor = parent;
                    path.push(self.nodes[cursor].id);
                }
                path.reverse();
                return PathSearchResult::Found(path);
            }

            if expansions >= max_expansions {
                return PathSearchResult::ExpansionLimit;
            }
            expansions += 1;

            for edge in &self.nodes[current.area_index].edges {
                let next = edge.to;
                let transition = (
                    self.nodes[current.area_index].id,
                    self.nodes[next].id,
                );
                if avoided_edges.contains(&transition)
                    || edge.flags
                        & (NAV_CONNECTION_UNTRAVERSABLE_UP
                            | NAV_CONNECTION_UNTRAVERSABLE_DROP) != 0
                    || self.nodes[next].flags & NAV_AREA_BLOCKED != 0
                    // Obstacle-top areas are valid as the current area or an
                    // explicitly requested goal, but not as transit nodes.
                    || (next != goal
                        && self.nodes[next].flags & NAV_AREA_OBSTACLE_TOP != 0)
                {
                    continue;
                }

                // Mirror TF2's route preference: a jump-up is traversable
                // below max jump height, but costs twice as much as walking.
                let mut transition_cost = edge.traversal_cost;
                if self.transition_requires_jump(transition.0, transition.1) {
                    transition_cost *= NAV_JUMP_COST_MULTIPLIER;
                }
                // NAV_MESH_AVOID prefers other corridors when a safer
                // alternative exists; it does not make the area impassable.
                let area_cost = if self.nodes[next].flags & NAV_AREA_AVOID != 0 {
                    transition_cost * NAV_AVOID_COST_MULTIPLIER
                } else {
                    transition_cost
                };
                // A tiny cost preference distributes bots across near-equal
                // corridors without excluding a materially better route.
                let side_penalty = if route_length > 1.0 && route_preference != 0 {
                    let next_center = self.nodes[next].center;
                    let cross_track = route_dx * (next_center.y - start_center.y)
                        - route_dy * (next_center.x - start_center.x);
                    let lateral_offset = cross_track / route_length;
                    let prefers_opposite_side = (route_preference > 0
                        && lateral_offset < -NAV_ROUTE_SIDE_DEAD_ZONE)
                        || (route_preference < 0
                            && lateral_offset > NAV_ROUTE_SIDE_DEAD_ZONE);
                    if prefers_opposite_side {
                        NAV_ROUTE_SIDE_PREFERENCE_PENALTY
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                let tentative_g = current.g_score + area_cost * side_penalty;
                if tentative_g + COST_EPSILON >= g_scores[next] {
                    continue;
                }

                parents[next] = Some(current.area_index);
                g_scores[next] = tentative_g;
                sequence = sequence.wrapping_add(1);

                let heuristic = self.nodes[next].center.distance(self.nodes[goal].center);
                open.push(OpenEntry {
                    area_index: next,
                    g_score: tentative_g,
                    f_score: tentative_g + heuristic,
                    sequence,
                });
            }
        }

        PathSearchResult::NotFound
    }

    /// Keep A* as the authoritative planner. Only when it exhausts its
    /// expansion budget do we try a bounded greedy best-first search. The
    /// fallback is not optimal, but can find a usable corridor when A* spends
    /// its budget exploring a broad frontier.
    pub(crate) fn find_path_with_fallback(
        &self,
        start_area_id: u32,
        goal_area_id: u32,
        primary_expansion_limit: usize,
        fallback_expansion_limit: usize,
        avoided_edges: &[(u32, u32)],
        route_preference: i8,
    ) -> PathSearchResult {
        match self.find_path_avoiding_edges_with_preference(
            start_area_id,
            goal_area_id,
            primary_expansion_limit,
            avoided_edges,
            route_preference,
        ) {
            PathSearchResult::ExpansionLimit => self.find_greedy_best_first_path(
                start_area_id,
                goal_area_id,
                fallback_expansion_limit,
                avoided_edges,
                route_preference,
            ),
            primary_result => primary_result,
        }
    }

    fn find_greedy_best_first_path(
        &self,
        start_area_id: u32,
        goal_area_id: u32,
        max_expansions: usize,
        avoided_edges: &[(u32, u32)],
        route_preference: i8,
    ) -> PathSearchResult {
        let Some(&start) = self.area_index.get(&start_area_id) else {
            return PathSearchResult::NotFound;
        };
        let Some(&goal) = self.area_index.get(&goal_area_id) else {
            return PathSearchResult::NotFound;
        };
        if self.nodes[start].flags & NAV_AREA_BLOCKED != 0
            || self.nodes[goal].flags & NAV_AREA_BLOCKED != 0
        {
            return PathSearchResult::NotFound;
        }
        if start == goal {
            return PathSearchResult::Found(vec![start_area_id]);
        }
        if max_expansions == 0 {
            return PathSearchResult::ExpansionLimit;
        }

        let start_center = self.nodes[start].center;
        let goal_center = self.nodes[goal].center;
        let route_dx = goal_center.x - start_center.x;
        let route_dy = goal_center.y - start_center.y;
        let route_length = (route_dx * route_dx + route_dy * route_dy).sqrt();
        let route_preference = route_preference.clamp(-1, 1);

        let mut open = BinaryHeap::new();
        let mut g_scores = vec![f32::INFINITY; self.nodes.len()];
        let mut parents = vec![None; self.nodes.len()];
        let mut sequence = 0u64;
        let mut expansions = 0usize;

        g_scores[start] = 0.0;
        open.push(OpenEntry {
            area_index: start,
            g_score: 0.0,
            f_score: start_center.distance(goal_center),
            sequence,
        });

        while let Some(current) = open.pop() {
            if current.g_score > g_scores[current.area_index] + COST_EPSILON {
                continue;
            }
            if current.area_index == goal {
                let mut path = Vec::new();
                let mut cursor = goal;
                path.push(self.nodes[cursor].id);
                while cursor != start {
                    let Some(parent) = parents[cursor] else {
                        return PathSearchResult::NotFound;
                    };
                    cursor = parent;
                    path.push(self.nodes[cursor].id);
                }
                path.reverse();
                return PathSearchResult::Found(path);
            }
            if expansions >= max_expansions {
                return PathSearchResult::ExpansionLimit;
            }
            expansions += 1;

            for edge in &self.nodes[current.area_index].edges {
                let next = edge.to;
                let transition = (
                    self.nodes[current.area_index].id,
                    self.nodes[next].id,
                );
                if avoided_edges.contains(&transition)
                    || edge.flags
                        & (NAV_CONNECTION_UNTRAVERSABLE_UP
                            | NAV_CONNECTION_UNTRAVERSABLE_DROP) != 0
                    || self.nodes[next].flags & NAV_AREA_BLOCKED != 0
                    || (next != goal
                        && self.nodes[next].flags & NAV_AREA_OBSTACLE_TOP != 0)
                {
                    continue;
                }

                let mut transition_cost = edge.traversal_cost;
                if self.transition_requires_jump(transition.0, transition.1) {
                    transition_cost *= NAV_JUMP_COST_MULTIPLIER;
                }
                let area_cost = if self.nodes[next].flags & NAV_AREA_AVOID != 0 {
                    transition_cost * NAV_AVOID_COST_MULTIPLIER
                } else {
                    transition_cost
                };
                let side_penalty = if route_length > 1.0 && route_preference != 0 {
                    let next_center = self.nodes[next].center;
                    let cross_track = route_dx * (next_center.y - start_center.y)
                        - route_dy * (next_center.x - start_center.x);
                    let lateral_offset = cross_track / route_length;
                    let prefers_opposite_side = (route_preference > 0
                        && lateral_offset < -NAV_ROUTE_SIDE_DEAD_ZONE)
                        || (route_preference < 0
                            && lateral_offset > NAV_ROUTE_SIDE_DEAD_ZONE);
                    if prefers_opposite_side {
                        NAV_ROUTE_SIDE_PREFERENCE_PENALTY
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                let tentative_g = current.g_score + area_cost * side_penalty;
                if tentative_g + COST_EPSILON >= g_scores[next] {
                    continue;
                }

                parents[next] = Some(current.area_index);
                g_scores[next] = tentative_g;
                sequence = sequence.wrapping_add(1);
                open.push(OpenEntry {
                    area_index: next,
                    g_score: tentative_g,
                    // Unlike A*, accumulated route cost does not affect the
                    // greedy fallback's queue priority.
                    f_score: self.nodes[next].center.distance(goal_center),
                    sequence,
                });
            }
        }
        PathSearchResult::NotFound
    }
}

fn triangle_area_2d(apex: Vec3, first: Vec3, second: Vec3) -> f32 {
    (first.x - apex.x) * (second.y - apex.y)
        - (first.y - apex.y) * (second.x - apex.x)
}

fn same_point_2d(first: Vec3, second: Vec3) -> bool {
    let dx = first.x - second.x;
    let dy = first.y - second.y;
    dx * dx + dy * dy <= 0.0001
}

/// Return the first corner produced by a funnel through ordered left/right
/// portals. The caller deliberately limits the corridor before invoking it.
fn funnel_first_corner(
    start: Vec3,
    end: Vec3,
    portals: &[(Vec3, Vec3)],
) -> Vec3 {
    let apex = start;
    let mut left = start;
    let mut right = start;

    for index in 0..=portals.len() {
        let (new_left, new_right) = if index == portals.len() {
            (end, end)
        } else {
            portals[index]
        };

        if triangle_area_2d(apex, new_right, right) <= 0.0 {
            if same_point_2d(apex, right)
                || triangle_area_2d(apex, new_left, right) > 0.0
            {
                right = new_right;
            } else {
                return left;
            }
        }

        if triangle_area_2d(apex, new_left, left) >= 0.0 {
            if same_point_2d(apex, left)
                || triangle_area_2d(apex, new_right, left) < 0.0
            {
                left = new_left;
            } else {
                return right;
            }
        }
    }

    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::SpawnAiVec3;

    fn area(
        id: u32,
        first_connection: u32,
        connection_count: u32,
        x: f32,
        y: f32,
        flags: u32,
    ) -> SpawnAiNavAreaSnapshot {
        SpawnAiNavAreaSnapshot {
            struct_size: size_of::<SpawnAiNavAreaSnapshot>() as u32,
            area_id: id,
            flags,
            first_connection,
            connection_count,
            center: SpawnAiVec3 { x, y, z: 0.0 },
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
            portal_center: SpawnAiVec3 { x: 0.5, y: 0.0, z: 0.0 },
        }
    }

    fn test_graph() -> NavGraph {
        let areas = [
            area(10, 0, 2, 0.0, 0.0, 0),
            area(20, 2, 1, 1.0, 0.0, 0),
            area(30, 3, 1, 0.0, 2.0, 0),
            area(40, 4, 0, 2.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 1.0),
            connection(10, 30, 2.0),
            connection(20, 40, 1.0),
            connection(30, 40, 3.0),
        ];
        NavGraph::from_snapshot(&areas, &connections).expect("valid test graph")
    }

    #[test]
    fn navigation_v2_builds_inset_portals_and_advances_on_crossing() {
        let mut start = area(10, 0, 1, 0.0, 0.0, 0);
        let mut goal = area(20, 1, 0, 100.0, 0.0, 0);
        start.half_width = 50.0;
        start.half_depth = 50.0;
        goal.half_width = 50.0;
        goal.half_depth = 50.0;
        let mut edge = connection(10, 20, 100.0);
        edge.portal_center = SpawnAiVec3 { x: 50.0, y: 0.0, z: 0.0 };
        let graph = NavGraph::from_snapshot(&[start, goal], &[edge])
            .expect("valid two-area corridor");

        let corridor = graph.build_route_corridor(&[10, 20])
            .expect("Navigation V2 corridor");
        assert_eq!(corridor.area_ids, vec![10, 20]);
        assert_eq!(corridor.portals.len(), 1);

        // A 100-unit opening receives the same 42-unit total inset as SPawn.
        // Its safe half-width is therefore 8 units.
        let mut follower = crate::navigation_v2::PortalFollower::new(corridor);
        let target = follower.target(
            SpawnAiVec3 { x: 0.0, y: 30.0, z: 0.0 },
            SpawnAiVec3 { x: 100.0, y: 0.0, z: 0.0 },
        );
        assert!((target.x - 82.0).abs() < 0.01);
        assert!((target.y - 8.0).abs() < 0.01);

        assert_eq!(
            follower.advance(SpawnAiVec3 { x: 70.0, y: 0.0, z: 0.0 }, None),
            0
        );
        assert_eq!(follower.current_area_id(), 10);
        assert_eq!(
            follower.advance(SpawnAiVec3 { x: 80.0, y: 0.0, z: 0.0 }, None),
            1
        );
        assert!(follower.is_complete());
        assert_eq!(follower.current_area_id(), 20);
    }

    #[test]
    fn funnel_turns_at_the_first_safe_corner_in_a_bent_nav_corridor() {
        let start = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
        let end = Vec3 { x: 200.0, y: 100.0, z: 0.0 };
        let portals = [
            (
                Vec3 { x: 50.0, y: 2.0, z: 0.0 },
                Vec3 { x: 50.0, y: -2.0, z: 0.0 },
            ),
            (
                Vec3 { x: 68.0, y: 50.0, z: 0.0 },
                Vec3 { x: 132.0, y: 50.0, z: 0.0 },
            ),
            (
                Vec3 { x: 150.0, y: 132.0, z: 0.0 },
                Vec3 { x: 150.0, y: 68.0, z: 0.0 },
            ),
        ];

        let target = funnel_first_corner(start, end, &portals);
        assert!((target.x - 50.0).abs() < 0.01);
        assert!((target.y - 2.0).abs() < 0.01);
    }

    #[test]
    fn route_lookahead_projects_a_snapped_goal_inside_its_nav_area() {
        let mut goal_area = area(20, 0, 0, 100.0, 50.0, 0);
        goal_area.half_width = 64.0;
        goal_area.half_depth = 48.0;
        goal_area.center.z = 16.0;
        let graph = NavGraph::from_snapshot(&[goal_area], &[])
            .expect("valid goal area");

        // The raw destination is 400 units beyond the area and well outside
        // its Y bounds. The final waypoint must stay inside the hull-safe
        // footprint rather than steering through whatever geometry lies
        // between the snapped area and the raw coordinates.
        let projected = graph.route_lookahead_target(
            SpawnAiVec3 { x: 100.0, y: 50.0, z: 16.0 },
            20,
            &[20],
            1,
            SpawnAiVec3 { x: 500.0, y: -200.0, z: 120.0 },
        ).expect("projected goal waypoint");
        assert!((projected.x - 140.0).abs() < 0.001);
        assert!((projected.y - 26.0).abs() < 0.001);
        assert!((projected.z - 16.0).abs() < 0.001);

        // A valid in-area coordinate is preserved rather than being replaced
        // with the area's centre.
        let valid = graph.route_lookahead_target(
            SpawnAiVec3 { x: 100.0, y: 50.0, z: 16.0 },
            20,
            &[20],
            1,
            SpawnAiVec3 { x: 110.0, y: 40.0, z: 32.0 },
        ).expect("in-area goal waypoint");
        assert!((valid.x - 110.0).abs() < 0.001);
        assert!((valid.y - 40.0).abs() < 0.001);
        assert!((valid.z - 32.0).abs() < 0.001);
    }

    #[test]
    fn route_lookahead_smooths_a_bent_corridor_using_portal_geometry() {
        let mut a = area(10, 0, 1, 0.0, 0.0, 0);
        let mut b = area(20, 1, 1, 100.0, 0.0, 0);
        let mut c = area(30, 2, 1, 100.0, 100.0, 0);
        let mut d = area(40, 3, 0, 200.0, 100.0, 0);
        a.half_width = 50.0;
        a.half_depth = 20.0;
        b.half_width = 50.0;
        b.half_depth = 50.0;
        c.half_width = 50.0;
        c.half_depth = 50.0;
        d.half_width = 50.0;
        d.half_depth = 50.0;
        let connections = [
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: SpawnAiVec3 { x: 50.0, y: 0.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 20,
                to_area_id: 30,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: SpawnAiVec3 { x: 100.0, y: 50.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 30,
                to_area_id: 40,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: SpawnAiVec3 { x: 150.0, y: 100.0, z: 0.0 },
            },
        ];
        let graph = NavGraph::from_snapshot(&[a, b, c, d], &connections)
            .expect("valid bent corridor");

        let target = graph.route_lookahead_target(
            SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
            10,
            &[10, 20, 30, 40],
            1,
            SpawnAiVec3 { x: 200.0, y: 100.0, z: 0.0 },
        ).expect("corridor target");
        assert!((target.x - 50.0).abs() < 0.1);
        assert!(target.y.abs() < 0.1);
    }

    #[test]
    fn route_lookahead_does_not_shortcut_between_stacked_floors() {
        let mut a = area(10, 0, 1, 0.0, 0.0, 0);
        let mut b = area(20, 1, 1, 100.0, 0.0, 0);
        let mut upper = area(30, 2, 0, 100.0, 100.0, 0);
        a.half_width = 50.0;
        a.half_depth = 20.0;
        b.half_width = 50.0;
        b.half_depth = 50.0;
        upper.half_width = 50.0;
        upper.half_depth = 50.0;
        upper.center.z = 96.0;
        let connections = [
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 10,
                to_area_id: 20,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: SpawnAiVec3 { x: 50.0, y: 0.0, z: 0.0 },
            },
            SpawnAiNavConnectionSnapshot {
                struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
                from_area_id: 20,
                to_area_id: 30,
                flags: 0,
                traversal_cost: 100.0,
                portal_center: SpawnAiVec3 { x: 100.0, y: 50.0, z: 48.0 },
            },
        ];
        let graph = NavGraph::from_snapshot(&[a, b, upper], &connections)
            .expect("valid stacked corridor");

        let target = graph.route_lookahead_target(
            SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
            10,
            &[10, 20, 30],
            1,
            SpawnAiVec3 { x: 100.0, y: 100.0, z: 96.0 },
        ).expect("height-limited corridor target");
        assert!(target.x < 150.0);
        assert!(target.y < 60.0);
    }

    #[test]
    fn narrow_doorway_portals_collapse_to_a_hull_safe_centre_line() {
        let mut from = area(10, 0, 1, 0.0, 0.0, 0);
        let mut to = area(20, 1, 0, 64.0, 0.0, 0);
        from.half_width = 32.0;
        to.half_width = 32.0;
        from.half_depth = 24.0;
        to.half_depth = 24.0;
        let mut portal = connection(10, 20, 64.0);
        portal.portal_center = SpawnAiVec3 { x: 32.0, y: 0.0, z: 0.0 };
        let graph = NavGraph::from_snapshot(&[from, to], &[portal])
            .expect("valid narrow doorway graph");

        let (left, right) = graph.portal_sides(0, &graph.nodes[0].edges[0])
            .expect("shared doorway portal");
        assert!(same_point_2d(left, right));
        assert!(left.y.abs() < 0.001);
    }

    #[test]
    fn astar_prefers_a_detour_around_nav_mesh_avoid_areas() {
        let areas = [
            area(10, 0, 2, 0.0, 0.0, 0),
            area(20, 2, 1, 100.0, 0.0, NAV_AREA_AVOID),
            area(30, 3, 1, 0.0, 100.0, 0),
            area(40, 4, 0, 200.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 100.0),
            connection(10, 30, 100.0),
            connection(20, 40, 100.0),
            connection(30, 40, 223.6068),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid avoid-area graph");
        assert_eq!(
            graph.find_path(10, 40, 32),
            PathSearchResult::Found(vec![10, 30, 40])
        );
    }

    #[test]
    fn stairs_and_no_jump_annotations_suppress_inferred_jumps() {
        for flag in [NAV_AREA_STAIRS, NAV_AREA_NO_JUMP] {
            let areas = [
                area(10, 0, 1, 0.0, 0.0, 0),
                area(20, 1, 0, 100.0, 0.0, flag | NAV_AREA_JUMP),
            ];
            let mut connection = connection(10, 20, 100.0);
            connection.flags = NAV_CONNECTION_JUMP_UP;
            let graph = NavGraph::from_snapshot(&areas, &[connection])
                .expect("valid no-jump graph");
            assert!(!graph.transition_requires_jump(10, 20));
        }
    }

    #[test]
    fn precise_areas_stop_corridor_funneling_at_their_portal() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 1, 100.0, 0.0, NAV_AREA_PRECISE),
            area(30, 2, 0, 100.0, 100.0, 0),
        ];
        let connections = [
            connection(10, 20, 100.0),
            connection(20, 30, 100.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid precise corridor");
        let target = graph.route_lookahead_target(
            SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
            10,
            &[10, 20, 30],
            1,
            SpawnAiVec3 { x: 100.0, y: 100.0, z: 0.0 },
        ).expect("precise portal target");
        assert!((target.x - 0.5).abs() < 0.1);
        assert!(target.y.abs() < 0.1);
    }

    #[test]
    fn builds_area_and_connection_graph() {
        let graph = test_graph();
        assert_eq!(graph.area_count(), 4);
        assert_eq!(graph.edge_count(), 4);
    }

    #[test]
    fn jump_transition_uses_area_jump_attributes_and_portal_geometry() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, NAV_AREA_JUMP),
            area(20, 1, 0, 100.0, 0.0, 0),
        ];
        let connections = [connection(10, 20, 100.0)];
        let graph = NavGraph::from_snapshot(&areas, &connections).expect("valid graph");

        assert!(graph.transition_requires_jump(10, 20));
        let portal = graph.transition_portal_center(10, 20).expect("portal exists");
        assert!((portal.x - 0.5).abs() < 0.001);
        assert_eq!(portal.y, 0.0);
    }

    #[test]
    fn jump_transition_uses_directed_edge_height_discontinuity_flag() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 0, 100.0, 0.0, 0),
        ];
        let mut jump_connection = connection(10, 20, 100.0);
        jump_connection.flags = NAV_CONNECTION_JUMP_UP;
        let graph = NavGraph::from_snapshot(&areas, &[jump_connection])
            .expect("valid jump connection");

        assert!(graph.transition_requires_jump(10, 20));
        assert!(!graph.transition_requires_jump(20, 10));
    }

    #[test]
    fn nearest_area_uses_area_footprints_and_is_deterministic() {
        let areas = [
            area(20, 0, 0, 100.0, 0.0, 0),
            area(10, 0, 0, 0.0, 0.0, 0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &[]).expect("valid graph");

        // Inside the footprint is a zero-distance snap, even away from centre.
        assert_eq!(
            graph.find_nearest_area(
                SpawnAiVec3 { x: 25.0, y: 0.0, z: 0.0 },
                16.0
            ),
            Some(10)
        );

        // Equal-distance tie picks the smaller area ID.
        let tie_areas = [
            area(20, 0, 0, 32.0, 0.0, 0),
            area(10, 0, 0, -32.0, 0.0, 0),
        ];
        let tie_graph = NavGraph::from_snapshot(&tie_areas, &[]).expect("valid tie graph");
        assert_eq!(
            tie_graph.find_nearest_area(
                SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                64.0
            ),
            Some(10)
        );
    }

    #[test]
    fn nearest_area_rejects_non_finite_and_too_distant_positions() {
        let graph = test_graph();
        assert_eq!(
            graph.find_nearest_area(
                SpawnAiVec3 { x: f32::NAN, y: 0.0, z: 0.0 },
                128.0
            ),
            None
        );
        assert_eq!(
            graph.find_nearest_area(
                SpawnAiVec3 { x: 10_000.0, y: 0.0, z: 0.0 },
                128.0
            ),
            None
        );
    }

    #[test]
    fn transition_waypoint_is_offset_into_the_next_area() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 0, 100.0, 0.0, 0),
        ];
        let connections = [SpawnAiNavConnectionSnapshot {
            struct_size: size_of::<SpawnAiNavConnectionSnapshot>() as u32,
            from_area_id: 10,
            to_area_id: 20,
            flags: 0,
            traversal_cost: 100.0,
            portal_center: SpawnAiVec3 { x: 50.0, y: 8.0, z: 0.0 },
        }];
        let graph = NavGraph::from_snapshot(&areas, &connections).expect("valid graph");
        let waypoint = graph.transition_waypoint(10, 20).unwrap();

        let offset_x = waypoint.x - 50.0;
        let offset_y = waypoint.y - 8.0;
        let offset_distance = (offset_x * offset_x + offset_y * offset_y).sqrt();
        assert!((offset_distance - 24.0).abs() < 0.001);
        assert!(waypoint.x > 50.0);
        assert!(waypoint.y < 8.0);
        assert_eq!(waypoint.z, 0.0);
        assert!(graph.transition_waypoint(20, 10).is_none());
    }

    #[test]
    fn astar_finds_lowest_cost_route() {
        let graph = test_graph();
        assert_eq!(
            graph.find_path(10, 40, 32),
            PathSearchResult::Found(vec![10, 20, 40])
        );
    }

    #[test]
    fn greedy_fallback_is_used_only_after_astar_hits_its_budget() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 1, 100.0, 0.0, 0),
            area(30, 2, 1, 200.0, 0.0, 0),
            area(40, 3, 0, 300.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 100.0),
            connection(20, 30, 100.0),
            connection(30, 40, 100.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid fallback route graph");

        assert_eq!(
            graph.find_path_avoiding_edges_with_preference(10, 40, 1, &[], 0),
            PathSearchResult::ExpansionLimit
        );
        assert_eq!(
            graph.find_path_with_fallback(10, 40, 1, 8, &[], 0),
            PathSearchResult::Found(vec![10, 20, 30, 40])
        );
    }

    #[test]
    fn astar_can_exclude_a_stalled_transition_and_choose_an_alternative() {
        let areas = [
            area(10, 0, 2, 0.0, 0.0, 0),
            area(20, 2, 0, 100.0, 0.0, 0),
            area(30, 2, 1, 0.0, 100.0, 0),
        ];
        let connections = [
            connection(10, 20, 100.0),
            connection(10, 30, 100.0),
            connection(30, 20, 100.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections).expect("valid graph");

        assert_eq!(
            graph.find_path(10, 20, 32),
            PathSearchResult::Found(vec![10, 20])
        );
        assert_eq!(
            graph.find_path_avoiding_edges(10, 20, 32, &[(10, 20)]),
            PathSearchResult::Found(vec![10, 30, 20])
        );
    }

    #[test]
    fn astar_routes_around_obstacle_top_areas_when_a_bypass_exists() {
        let areas = [
            area(10, 0, 2, 0.0, 0.0, 0),
            area(20, 2, 1, 100.0, 0.0, NAV_AREA_OBSTACLE_TOP),
            area(30, 3, 1, 0.0, 100.0, 0),
            area(40, 4, 0, 200.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 1.0),
            connection(10, 30, 100.0),
            connection(20, 40, 1.0),
            connection(30, 40, 100.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid obstacle bypass graph");

        assert_eq!(
            graph.find_path(10, 40, 32),
            PathSearchResult::Found(vec![10, 30, 40])
        );
    }

    #[test]
    fn obstacle_top_areas_are_allowed_only_as_route_endpoints() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 1, 100.0, 0.0, NAV_AREA_OBSTACLE_TOP),
            area(30, 2, 0, 200.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 100.0),
            connection(20, 30, 100.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid obstacle endpoint graph");

        // A deliberate destination on an obstacle-top area remains addressable.
        assert_eq!(
            graph.find_path(10, 20, 16),
            PathSearchResult::Found(vec![10, 20])
        );
        // A bot already standing on the area may leave it normally.
        assert_eq!(
            graph.find_path(20, 30, 16),
            PathSearchResult::Found(vec![20, 30])
        );
        // But an ordinary route cannot use the obstacle top as a shortcut.
        assert_eq!(graph.find_path(10, 30, 16), PathSearchResult::NotFound);
    }

    #[test]
    fn obstacle_top_attribute_does_not_trigger_a_speculative_jump() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 0, 100.0, 0.0, NAV_AREA_OBSTACLE_TOP),
        ];
        let mut obstacle_connection = connection(10, 20, 100.0);
        obstacle_connection.flags = NAV_CONNECTION_JUMP_UP;
        let graph = NavGraph::from_snapshot(&areas, &[obstacle_connection])
            .expect("valid obstacle jump graph");

        assert!(!graph.transition_requires_jump(10, 20));
        assert!(!graph.transition_requires_jump(20, 10));
    }

    #[test]
    fn directed_drop_connections_are_valid_downhill_but_not_uphill() {
        let mut high = area(10, 0, 1, 0.0, 0.0, 0);
        high.center.z = 128.0;
        let low = area(20, 1, 1, 200.0, 0.0, 0);
        let mut down = connection(10, 20, 200.0);
        down.flags = NAV_CONNECTION_DROP_DOWN;
        let mut up = connection(20, 10, 200.0);
        up.flags = NAV_CONNECTION_UNTRAVERSABLE_UP;
        let graph = NavGraph::from_snapshot(&[high, low], &[down, up])
            .expect("valid directed drop graph");

        assert_eq!(
            graph.find_path(10, 20, 16),
            PathSearchResult::Found(vec![10, 20])
        );
        assert_eq!(graph.find_path(20, 10, 16), PathSearchResult::NotFound);
        assert!(graph.transition_is_drop_down(10, 20));
        assert!(!graph.transition_requires_jump(10, 20));
        assert!(!graph.transition_is_drop_down(20, 10));
    }

    #[test]
    fn random_goal_selection_does_not_select_an_unreachable_roof() {
        let low = area(10, 0, 1, 0.0, 0.0, 0);
        let mut high = area(20, 1, 0, 200.0, 0.0, 0);
        high.center.z = 128.0;
        let mut uphill = connection(10, 20, 200.0);
        uphill.flags = NAV_CONNECTION_UNTRAVERSABLE_UP;
        let graph = NavGraph::from_snapshot(&[low, high], &[uphill])
            .expect("valid one-way climb graph");

        assert!(
            graph.random_reachable_goal(
                SpawnAiVec3 { x: 0.0, y: 0.0, z: 0.0 },
                96.0,
                1024.0,
                7,
            ).is_none()
        );
    }

    #[test]
    fn drop_down_transition_is_a_funnel_boundary_and_never_jumps() {
        let mut high = area(10, 0, 1, 0.0, 0.0, NAV_AREA_JUMP);
        high.center.z = 128.0;
        let low = area(20, 1, 1, 100.0, 0.0, 0);
        let goal = area(30, 2, 0, 200.0, 100.0, 0);
        let mut down = connection(10, 20, 100.0);
        down.flags = NAV_CONNECTION_DROP_DOWN;
        down.portal_center = SpawnAiVec3 { x: 50.0, y: 0.0, z: 128.0 };
        let onward = connection(20, 30, 141.4);
        let graph = NavGraph::from_snapshot(&[high, low, goal], &[down, onward])
            .expect("valid drop-down corridor");

        assert!(!graph.transition_requires_jump(10, 20));
        let target = graph.route_lookahead_target(
            SpawnAiVec3 { x: 0.0, y: 0.0, z: 128.0 },
            10,
            &[10, 20, 30],
            1,
            SpawnAiVec3 { x: 200.0, y: 100.0, z: 0.0 },
        ).expect("drop-down portal target");
        assert!(target.x > 50.0 && target.x < 100.0);
        assert!(target.y.abs() < 0.001);
        assert!(target.z.abs() < 0.001);
    }

    #[test]
    fn jump_up_edges_are_penalized_so_walkable_routes_are_preferred() {
        let start = area(10, 0, 2, 0.0, 0.0, 0);
        let mid = area(20, 2, 1, 50.0, 20.0, 0);
        let goal = area(30, 3, 0, 100.0, 0.0, 0);
        let mut jump = connection(10, 30, 100.0);
        jump.flags = NAV_CONNECTION_JUMP_UP;
        let walk_first = connection(10, 20, 53.85165);
        let walk_second = connection(20, 30, 53.85165);
        let graph = NavGraph::from_snapshot(
            &[start, mid, goal],
            &[jump, walk_first, walk_second],
        ).expect("valid jump preference graph");

        assert_eq!(
            graph.find_path(10, 30, 16),
            PathSearchResult::Found(vec![10, 20, 30])
        );
    }

    #[test]
    fn astar_reports_disconnected_and_unknown_areas() {
        let areas = [area(10, 0, 0, 0.0, 0.0, 0), area(20, 0, 0, 1.0, 0.0, 0)];
        let graph = NavGraph::from_snapshot(&areas, &[]).expect("valid disconnected graph");
        assert_eq!(graph.find_path(10, 20, 16), PathSearchResult::NotFound);
        assert_eq!(graph.find_path(10, 99, 16), PathSearchResult::NotFound);
    }

    #[test]
    fn astar_does_not_route_through_blocked_areas() {
        let areas = [
            area(10, 0, 1, 0.0, 0.0, 0),
            area(20, 1, 1, 1.0, 0.0, NAV_AREA_BLOCKED),
            area(30, 2, 0, 2.0, 0.0, 0),
        ];
        let connections = [connection(10, 20, 1.0), connection(20, 30, 1.0)];
        let graph = NavGraph::from_snapshot(&areas, &connections).expect("valid graph");
        assert_eq!(graph.find_path(10, 30, 16), PathSearchResult::NotFound);
    }

    #[test]
    fn rejects_duplicate_area_ids_and_bad_connection_ranges() {
        let duplicate = [area(10, 0, 0, 0.0, 0.0, 0), area(10, 0, 0, 1.0, 0.0, 0)];
        assert!(NavGraph::from_snapshot(&duplicate, &[]).is_err());

        let bad_range = [area(10, 1, 1, 0.0, 0.0, 0)];
        let edges = [connection(10, 10, 1.0)];
        assert!(NavGraph::from_snapshot(&bad_range, &edges).is_err());
    }

    #[test]
    fn rejects_unknown_targets_and_non_finite_costs() {
        let areas = [area(10, 0, 1, 0.0, 0.0, 0)];
        let unknown_target = [connection(10, 99, 1.0)];
        assert!(NavGraph::from_snapshot(&areas, &unknown_target).is_err());

        let invalid_cost = [connection(10, 10, f32::NAN)];
        assert!(NavGraph::from_snapshot(&areas, &invalid_cost).is_err());
    }

    #[test]
    fn enforces_expansion_budget() {
        let graph = test_graph();
        assert_eq!(
            graph.find_path(10, 40, 0),
            PathSearchResult::ExpansionLimit
        );
    }

    #[test]
    fn seeded_route_preference_selects_opposite_near_equal_corridors() {
        let areas = [
            area(10, 0, 2, 0.0, 0.0, 0),
            area(20, 2, 1, 100.0, 64.0, 0),
            area(30, 3, 1, 100.0, -64.0, 0),
            area(40, 4, 0, 200.0, 0.0, 0),
        ];
        let connections = [
            connection(10, 20, 120.0),
            connection(10, 30, 120.0),
            connection(20, 40, 120.0),
            connection(30, 40, 120.0),
        ];
        let graph = NavGraph::from_snapshot(&areas, &connections)
            .expect("valid symmetric two-lane graph");

        let left = graph.find_path_avoiding_edges_with_preference(10, 40, 128, &[], 1);
        let right = graph.find_path_avoiding_edges_with_preference(10, 40, 128, &[], -1);

        assert_eq!(left, PathSearchResult::Found(vec![10, 20, 40]));
        assert_eq!(right, PathSearchResult::Found(vec![10, 30, 40]));
    }
}
