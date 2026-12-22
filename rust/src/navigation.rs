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
use std::collections::{BinaryHeap, HashMap};

const NAV_AREA_BLOCKED: u32 = 1 << 0;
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
}

#[derive(Clone, Debug)]
struct NavNode {
    id: u32,
    flags: u32,
    center: Vec3,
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
                if self.nodes[next].flags & NAV_AREA_BLOCKED != 0 {
                    continue;
                }

                // Connection flags are preserved in the graph for future
                // traversal policies; this first pathfinding pass treats
                // ordinary adjacency and ladder edges uniformly.
                let _connection_flags = edge.flags;
                let tentative_g = current.g_score + edge.traversal_cost;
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
            portal_center: SpawnAiVec3::default(),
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
    fn builds_area_and_connection_graph() {
        let graph = test_graph();
        assert_eq!(graph.area_count(), 4);
        assert_eq!(graph.edge_count(), 4);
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
}
