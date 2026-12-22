//! Experimental portal-crossing navigation follower.
//!
//! Navigation V2 deliberately separates route geometry from route execution.
//! The global A* route remains a sequence of area IDs; this module turns that
//! sequence into explicit, directional portals and advances only after the
//! bot crosses the active portal. It is engine-independent and unit-testable.

use crate::abi::SpawnAiVec3;

const DEFAULT_CROSSING_DEPTH: f32 = 24.0;
const APERTURE_TOLERANCE: f32 = 8.0;
const MAX_WALK_VERTICAL_SEPARATION: f32 = 72.0;
const DROP_VERTICAL_ALLOWANCE: f32 = 48.0;
const TARGET_CROSSING_OFFSET: f32 = 32.0;
const VECTOR_EPSILON: f32 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RoutePortal {
    pub(crate) from_area_id: u32,
    pub(crate) to_area_id: u32,
    pub(crate) center: SpawnAiVec3,
    left: SpawnAiVec3,
    right: SpawnAiVec3,
    normal_x: f32,
    normal_y: f32,
    half_width: f32,
    height_delta: f32,
    pub(crate) traversal_flags: u32,
}

impl RoutePortal {
    pub(crate) fn new(
        from_area_id: u32,
        to_area_id: u32,
        center: SpawnAiVec3,
        left: SpawnAiVec3,
        right: SpawnAiVec3,
        normal_x: f32,
        normal_y: f32,
        height_delta: f32,
        traversal_flags: u32,
    ) -> Self {
        let normal_length = (normal_x * normal_x + normal_y * normal_y).sqrt();
        let (normal_x, normal_y) = if normal_length > VECTOR_EPSILON {
            (normal_x / normal_length, normal_y / normal_length)
        } else {
            (0.0, 0.0)
        };
        let dx = right.x - left.x;
        let dy = right.y - left.y;

        Self {
            from_area_id,
            to_area_id,
            center,
            left,
            right,
            normal_x,
            normal_y,
            half_width: (dx * dx + dy * dy).sqrt() * 0.5,
            height_delta,
            traversal_flags,
        }
    }

    /// Closest point on the already-inset portal segment to the bot's XY
    /// position. This is the same useful property as
    /// CNavArea::ComputeClosestPointInPortal: approach the opening where the
    /// bot actually is, rather than always aiming at its midpoint.
    pub(crate) fn closest_point(&self, position: SpawnAiVec3) -> SpawnAiVec3 {
        let dx = self.right.x - self.left.x;
        let dy = self.right.y - self.left.y;
        let length_squared = dx * dx + dy * dy;
        if length_squared <= VECTOR_EPSILON * VECTOR_EPSILON {
            return self.center;
        }

        let projection = (((position.x - self.left.x) * dx
            + (position.y - self.left.y) * dy)
            / length_squared)
            .clamp(0.0, 1.0);

        SpawnAiVec3 {
            x: self.left.x + dx * projection,
            y: self.left.y + dy * projection,
            z: self.center.z,
        }
    }

    /// Aim through the opening, not at the portal boundary itself. The target
    /// remains on the destination side to prevent boundary oscillation.
    pub(crate) fn steering_target(&self, position: SpawnAiVec3) -> SpawnAiVec3 {
        let point = self.closest_point(position);
        if self.normal_x == 0.0 && self.normal_y == 0.0 {
            return point;
        }

        SpawnAiVec3 {
            x: point.x + self.normal_x * TARGET_CROSSING_OFFSET,
            y: point.y + self.normal_y * TARGET_CROSSING_OFFSET,
            z: point.z,
        }
    }

    /// True only after the bot's centre has crossed the portal plane through
    /// the safe aperture. For a vertically aligned connection, route-area
    /// confirmation is required instead of guessing from XY movement.
    pub(crate) fn has_crossed(&self, position: SpawnAiVec3) -> bool {
        if self.normal_x == 0.0 && self.normal_y == 0.0 {
            return false;
        }

        let dx = position.x - self.center.x;
        let dy = position.y - self.center.y;
        let signed_depth = dx * self.normal_x + dy * self.normal_y;
        if signed_depth < DEFAULT_CROSSING_DEPTH {
            return false;
        }

        let lateral = -dx * self.normal_y + dy * self.normal_x;
        if lateral.abs() > self.half_width + APERTURE_TOLERANCE {
            return false;
        }

        let vertical_allowance = if self.height_delta < -MAX_WALK_VERTICAL_SEPARATION {
            self.height_delta.abs() + DROP_VERTICAL_ALLOWANCE
        } else {
            MAX_WALK_VERTICAL_SEPARATION
        };
        (position.z - self.center.z).abs() <= vertical_allowance
    }

    fn is_xy_degenerate(&self) -> bool {
        self.normal_x == 0.0 && self.normal_y == 0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RouteCorridor {
    pub(crate) area_ids: Vec<u32>,
    pub(crate) portals: Vec<RoutePortal>,
}

impl RouteCorridor {
    pub(crate) fn new(area_ids: Vec<u32>, portals: Vec<RoutePortal>) -> Option<Self> {
        if area_ids.is_empty() || portals.len() + 1 != area_ids.len() {
            return None;
        }

        for (index, portal) in portals.iter().enumerate() {
            if portal.from_area_id != area_ids[index]
                || portal.to_area_id != area_ids[index + 1]
            {
                return None;
            }
        }

        Some(Self { area_ids, portals })
    }
}

/// Stateful route cursor. It does not infer progress from nearest-area
/// snapping: ordinary transitions advance through portal-plane crossing.
/// Degenerate vertical portals require explicit destination-area confirmation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PortalFollower {
    corridor: RouteCorridor,
    next_portal: usize,
}

impl PortalFollower {
    pub(crate) fn new(corridor: RouteCorridor) -> Self {
        Self {
            corridor,
            next_portal: 0,
        }
    }

    pub(crate) fn active_portal(&self) -> Option<&RoutePortal> {
        self.corridor.portals.get(self.next_portal)
    }

    pub(crate) fn target(
        &self,
        position: SpawnAiVec3,
        final_goal: SpawnAiVec3,
    ) -> SpawnAiVec3 {
        self.active_portal()
            .map(|portal| portal.steering_target(position))
            .unwrap_or(final_goal)
    }

    /// Advance through every portal physically crossed in this update.
    /// The area hint is used only for portals with no usable XY direction.
    pub(crate) fn advance(
        &mut self,
        position: SpawnAiVec3,
        observed_area_id: Option<u32>,
    ) -> usize {
        let mut advanced = 0;
        while let Some(portal) = self.active_portal() {
            let geometric_crossing = portal.has_crossed(position);
            let area_confirmed = portal.is_xy_degenerate()
                && observed_area_id == Some(portal.to_area_id);
            if !geometric_crossing && !area_confirmed {
                break;
            }
            self.next_portal += 1;
            advanced += 1;
        }
        advanced
    }

    pub(crate) fn current_area_id(&self) -> u32 {
        self.corridor.area_ids[self.next_portal]
    }

    pub(crate) fn next_portal_index(&self) -> usize {
        self.next_portal
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.next_portal >= self.corridor.portals.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec3(x: f32, y: f32, z: f32) -> SpawnAiVec3 {
        SpawnAiVec3 { x, y, z }
    }

    fn portal(
        from: u32,
        to: u32,
        center: SpawnAiVec3,
        left: SpawnAiVec3,
        right: SpawnAiVec3,
    ) -> RoutePortal {
        RoutePortal::new(from, to, center, left, right, 1.0, 0.0, 0.0, 0)
    }

    #[test]
    fn approach_uses_the_nearest_safe_point_in_the_portal() {
        let opening = portal(
            10,
            20,
            vec3(100.0, 0.0, 0.0),
            vec3(100.0, -30.0, 0.0),
            vec3(100.0, 30.0, 0.0),
        );

        let target = opening.steering_target(vec3(40.0, 24.0, 0.0));
        assert!((target.x - 132.0).abs() < 0.001);
        assert!((target.y - 24.0).abs() < 0.001);
    }

    #[test]
    fn portal_progress_requires_crossing_the_plane() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -20.0, 0.0),
                vec3(100.0, 20.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        assert_eq!(follower.advance(vec3(90.0, 0.0, 0.0), None), 0);
        assert_eq!(follower.current_area_id(), 10);
        assert_eq!(follower.advance(vec3(130.0, 0.0, 0.0), None), 1);
        assert!(follower.is_complete());
        assert_eq!(follower.current_area_id(), 20);
    }

    #[test]
    fn portal_progress_does_not_accept_crossing_outside_the_opening() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -20.0, 0.0),
                vec3(100.0, 20.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        assert_eq!(follower.advance(vec3(130.0, 34.0, 0.0), None), 0);
        assert_eq!(follower.current_area_id(), 10);
    }

    #[test]
    fn portal_progress_rejects_an_overlapping_floor_crossing() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -30.0, 0.0),
                vec3(100.0, 30.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        assert_eq!(follower.advance(vec3(130.0, 0.0, 160.0), None), 0);
        assert_eq!(follower.current_area_id(), 10);
    }

    #[test]
    fn vertical_portals_require_destination_area_confirmation() {
        let vertical = RoutePortal::new(
            10, 20, vec3(0.0, 0.0, 64.0),
            vec3(0.0, 0.0, 64.0), vec3(0.0, 0.0, 64.0),
            0.0, 0.0, 64.0, 0,
        );
        let corridor = RouteCorridor::new(vec![10, 20], vec![vertical])
            .expect("valid vertical corridor");
        let mut follower = PortalFollower::new(corridor);

        assert_eq!(follower.advance(vec3(0.0, 0.0, 96.0), None), 0);
        assert_eq!(follower.advance(vec3(0.0, 0.0, 96.0), Some(20)), 1);
        assert!(follower.is_complete());
    }

    #[test]
    fn corridor_rejects_mismatched_portal_sequences() {
        let invalid = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                30,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -20.0, 0.0),
                vec3(100.0, 20.0, 0.0),
            )],
        );
        assert!(invalid.is_none());
    }
}
