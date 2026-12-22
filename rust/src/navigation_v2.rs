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
const PORTAL_CLEARANCE_PROBE_COUNT: usize = 7;
const MIN_PORTAL_SWEEP_CLEARANCE: f32 = 0.92;
const PORTAL_TARGET_HYSTERESIS: f32 = 6.0;

#[derive(Clone, Copy)]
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

    fn closest_fraction(&self, position: SpawnAiVec3) -> f32 {
        let dx = self.right.x - self.left.x;
        let dy = self.right.y - self.left.y;
        let length_squared = dx * dx + dy * dy;
        if length_squared <= VECTOR_EPSILON * VECTOR_EPSILON {
            return 0.5;
        }

        (((position.x - self.left.x) * dx
            + (position.y - self.left.y) * dy)
            / length_squared)
            .clamp(0.0, 1.0)
    }

    fn point_at_fraction(&self, fraction: f32) -> SpawnAiVec3 {
        let fraction = fraction.clamp(0.0, 1.0);
        let point = SpawnAiVec3 {
            x: self.left.x + (self.right.x - self.left.x) * fraction,
            y: self.left.y + (self.right.y - self.left.y) * fraction,
            z: self.center.z,
        };

        if self.normal_x == 0.0 && self.normal_y == 0.0 {
            return point;
        }

        SpawnAiVec3 {
            x: point.x + self.normal_x * TARGET_CROSSING_OFFSET,
            y: point.y + self.normal_y * TARGET_CROSSING_OFFSET,
            z: point.z,
        }
    }

    /// Closest point on the already-inset portal segment to the bot's XY
    /// position. This is the same useful property as
    /// CNavArea::ComputeClosestPointInPortal: approach the opening where the
    /// bot actually is, rather than always aiming at the portal midpoint.
    pub(crate) fn closest_point(&self, position: SpawnAiVec3) -> SpawnAiVec3 {
        let fraction = self.closest_fraction(position);
        let mut point = self.point_at_fraction(fraction);
        point.x -= self.normal_x * TARGET_CROSSING_OFFSET;
        point.y -= self.normal_y * TARGET_CROSSING_OFFSET;
        point
    }

    fn lane_fraction(&self, position: SpawnAiVec3, lane_preference: f32) -> f32 {
        let current_fraction = self.closest_fraction(position);
        let preferred = lane_preference.clamp(0.25, 0.75);

        // A neutral preference keeps the nearest safe point unchanged. Only
        // non-neutral per-bot preferences bias the target toward a shared lane.
        if (preferred - 0.5).abs() <= 0.001 {
            return current_fraction;
        }

        let dx = self.right.x - self.left.x;
        let dy = self.right.y - self.left.y;
        let opening_width = (dx * dx + dy * dy).sqrt();
        if opening_width <= VECTOR_EPSILON {
            return current_fraction;
        }

        // Portal endpoints have already been inset for player-hull clearance.
        // Narrow openings stay centred. On wide openings, keep lane variation
        // subtle and cap its physical displacement so it cannot create a
        // large lateral swing while rounding the portal.
        let lane_strength = ((opening_width - 48.0) / 128.0).clamp(0.0, 0.55);
        let requested_shift = (preferred - current_fraction)
            * opening_width
            * lane_strength;
        let bounded_shift = requested_shift.clamp(-18.0, 18.0);
        current_fraction + bounded_shift / opening_width
    }

    /// Aim through the opening, not at the portal boundary itself. The target
    /// remains on the destination side to prevent boundary oscillation.
    pub(crate) fn steering_target(&self, position: SpawnAiVec3) -> SpawnAiVec3 {
        self.steering_target_with_preference(position, 0.5)
    }

    pub(crate) fn steering_target_with_preference(
        &self,
        position: SpawnAiVec3,
        lane_preference: f32,
    ) -> SpawnAiVec3 {
        self.point_at_fraction(self.lane_fraction(position, lane_preference))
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

#[derive(Clone)]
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

/// A point the engine adapter should hull-sweep before committing to a
/// portal lane. The parameter is normalized along the already-inset opening.
#[derive(Clone, Copy)]
pub(crate) struct PortalProbeTarget {
    pub(crate) portal_fraction: f32,
    pub(crate) position: SpawnAiVec3,
}

/// Collision result supplied by the engine adapter for one portal lane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PortalSweepResult {
    pub(crate) portal_fraction: f32,
    pub(crate) trace_fraction: f32,
    pub(crate) start_solid: bool,
    pub(crate) all_solid: bool,
}

impl PortalSweepResult {
    fn is_clear(self) -> bool {
        self.portal_fraction.is_finite()
            && (0.0..=1.0).contains(&self.portal_fraction)
            && self.trace_fraction.is_finite()
            && (0.0..=1.0).contains(&self.trace_fraction)
            && !self.start_solid
            && !self.all_solid
            && self.trace_fraction >= MIN_PORTAL_SWEEP_CLEARANCE
    }
}

/// Result of selecting a lane through the current portal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortalSteeringStatus {
    ClearLane,
    NoClearLane,
}

/// Target selection is always a movement target. When no probe is clear, the
/// normal portal target is returned so collision uncertainty never becomes an
/// unconditional stop command.
#[derive(Clone, Copy)]
pub(crate) struct PortalSteeringTarget {
    pub(crate) position: SpawnAiVec3,
    pub(crate) portal_fraction: f32,
    pub(crate) trace_fraction: f32,
    pub(crate) status: PortalSteeringStatus,
}

/// Stateful route cursor. It does not infer progress from nearest-area
/// snapping: ordinary transitions advance through portal-plane crossing.
/// Degenerate vertical portals require explicit destination-area confirmation.
#[derive(Clone)]
pub(crate) struct PortalFollower {
    corridor: RouteCorridor,
    next_portal: usize,
    selected_portal_fraction: Option<f32>,
    lane_preference: f32,
}

impl PortalFollower {
    pub(crate) fn new(corridor: RouteCorridor) -> Self {
        Self {
            corridor,
            next_portal: 0,
            selected_portal_fraction: None,
            lane_preference: 0.5,
        }
    }

    pub(crate) fn with_lane_preference(mut self, lane_preference: f32) -> Self {
        self.lane_preference = if lane_preference.is_finite() {
            lane_preference.clamp(0.25, 0.75)
        } else {
            0.5
        };
        self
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
            .map(|portal| portal.steering_target_with_preference(
                position,
                self.lane_preference,
            ))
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
        if advanced > 0 {
            self.selected_portal_fraction = None;
        }
        advanced
    }

    /// Generate a bounded set of points along the safe portal opening.
    /// The engine adapter traces a player hull from the current origin to each
    /// point. The endpoints stay inside the already-inset opening.
    pub(crate) fn clearance_probe_targets(&self) -> Vec<PortalProbeTarget> {
        let Some(portal) = self.active_portal() else {
            return Vec::new();
        };

        let mut targets = Vec::with_capacity(PORTAL_CLEARANCE_PROBE_COUNT);
        for index in 0..PORTAL_CLEARANCE_PROBE_COUNT {
            let fraction = (index as f32 + 1.0)
                / (PORTAL_CLEARANCE_PROBE_COUNT as f32 + 1.0);
            targets.push(PortalProbeTarget {
                portal_fraction: fraction,
                position: portal.point_at_fraction(fraction),
            });
        }
        targets
    }

    /// Select the safest reachable lane through the active portal.
    ///
    /// The nearest usable lane is preferred; better trace clearance can justify
    /// a modest lateral detour. The previous lane is retained while it remains
    /// clear and is within a small score margin of the new best lane, avoiding
    /// left/right oscillation when two neighboring traces are nearly equal.
    ///
    /// If every probe is blocked or invalid, return the ordinary portal target
    /// instead of stopping. The progress/recovery policy can then decide what
    /// to do if the bot genuinely cannot traverse the obstruction.
    pub(crate) fn select_clearance_aware_target(
        &mut self,
        position: SpawnAiVec3,
        sweeps: &[PortalSweepResult],
    ) -> Option<PortalSteeringTarget> {
        let portal = self.active_portal()?;
        let preferred_fraction = portal.lane_fraction(position, self.lane_preference);
        let fallback = portal.point_at_fraction(preferred_fraction);

        let dx = portal.right.x - portal.left.x;
        let dy = portal.right.y - portal.left.y;
        let opening_width = (dx * dx + dy * dy).sqrt();

        let mut best: Option<(PortalSteeringTarget, f32)> = None;
        let mut previous: Option<(PortalSteeringTarget, f32)> = None;

        for sweep in sweeps {
            if !sweep.is_clear() {
                continue;
            }

            let fraction = sweep.portal_fraction;
            let target = portal.point_at_fraction(fraction);
            let dx = target.x - position.x;
            let dy = target.y - position.y;
            let dz = target.z - position.z;
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            if !distance.is_finite() {
                continue;
            }

            let lateral_detour = (fraction - preferred_fraction).abs() * opening_width;
            let score = distance + lateral_detour * 0.75
                - (sweep.trace_fraction - MIN_PORTAL_SWEEP_CLEARANCE) * 8.0;

            let candidate = PortalSteeringTarget {
                position: target,
                portal_fraction: fraction,
                trace_fraction: sweep.trace_fraction,
                status: PortalSteeringStatus::ClearLane,
            };

            if self
                .selected_portal_fraction
                .map(|selected| (selected - fraction).abs() <= 0.001)
                .unwrap_or(false)
            {
                previous = Some((candidate, score));
            }

            if best.map(|(_, best_score)| score < best_score).unwrap_or(true) {
                best = Some((candidate, score));
            }
        }

        let Some((best_target, best_score)) = best else {
            self.selected_portal_fraction = None;
            return Some(PortalSteeringTarget {
                position: fallback,
                portal_fraction: preferred_fraction,
                trace_fraction: 0.0,
                status: PortalSteeringStatus::NoClearLane,
            });
        };

        let selected = match previous {
            Some((previous_target, previous_score))
                if previous_score <= best_score + PORTAL_TARGET_HYSTERESIS =>
            {
                previous_target
            }
            _ => best_target,
        };
        self.selected_portal_fraction = Some(selected.portal_fraction);
        Some(selected)
    }

    /// The directed edge represented by the active portal.
    pub(crate) fn active_transition(&self) -> Option<(u32, u32)> {
        self.active_portal()
            .map(|portal| (portal.from_area_id, portal.to_area_id))
    }

    /// Three-dimensional distance to the current portal's approach target.
    /// The target is projected onto the closest point of the safe opening,
    /// so lateral movement toward a usable part of a doorway counts as
    /// progress instead of measuring against a fixed midpoint.
    pub(crate) fn distance_to_target(&self, position: SpawnAiVec3) -> Option<f32> {
        let target = self.active_portal()?.steering_target_with_preference(
            position,
            self.lane_preference,
        );
        let dx = target.x - position.x;
        let dy = target.y - position.y;
        let dz = target.z - position.z;
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        distance.is_finite().then_some(distance)
    }

    /// Ordered area IDs for the immutable route behind this cursor.
    pub(crate) fn route_area_ids(&self) -> &[u32] {
        &self.corridor.area_ids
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

/// How much progress the active portal has made during the current
/// observation window. One failed window is treated as a stall; two
/// consecutive failed windows are required before recovery may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgressStatus {
    Tracking,
    Progressed,
    Waiting,
    Stalled,
    Stuck,
}

const PROGRESS_SAMPLE_INTERVAL_SECONDS: f64 = 0.9;
const MIN_PROGRESS_DISTANCE: f32 = 16.0;
const REQUIRED_STALLED_WINDOWS: u8 = 2;

/// Tracks distance-to-portal progress independently from route geometry.
///
/// The caller supplies game time and the distance to the active portal target.
/// Progress is only recorded when that distance improves by at least 16 units;
/// nearby shuffling or lateral jitter therefore cannot keep resetting the
/// stuck timer. A new directed transition always starts a fresh baseline.
#[derive(Default)]
pub(crate) struct ProgressTracker {
    transition: Option<(u32, u32)>,
    best_remaining_distance: f32,
    next_check_time: f64,
    last_observed_time: f64,
    failed_windows: u8,
    initialized: bool,
}

impl ProgressTracker {
    fn begin_window(
        &mut self,
        now: f64,
        transition: (u32, u32),
        remaining_distance: f32,
    ) {
        self.transition = Some(transition);
        self.best_remaining_distance = remaining_distance;
        self.next_check_time = now + PROGRESS_SAMPLE_INTERVAL_SECONDS;
        self.last_observed_time = now;
        self.failed_windows = 0;
        self.initialized = true;
    }

    /// Feed one observation for the active directed portal.
    ///
    /// Invalid samples are ignored. A backwards time jump (for example after
    /// a map pause/reset) starts a new baseline instead of instantly declaring
    /// the bot stuck.
    pub(crate) fn observe(
        &mut self,
        now: f64,
        transition: (u32, u32),
        remaining_distance: f32,
    ) -> ProgressStatus {
        if !now.is_finite()
            || !remaining_distance.is_finite()
            || remaining_distance < 0.0
        {
            return ProgressStatus::Waiting;
        }

        if !self.initialized
            || self.transition != Some(transition)
            || now < self.last_observed_time
        {
            self.begin_window(now, transition, remaining_distance);
            return ProgressStatus::Tracking;
        }

        self.last_observed_time = now;

        if remaining_distance + MIN_PROGRESS_DISTANCE
            <= self.best_remaining_distance
        {
            self.begin_window(now, transition, remaining_distance);
            return ProgressStatus::Progressed;
        }

        if now < self.next_check_time {
            return ProgressStatus::Waiting;
        }

        // Account for skipped observations without performing an unbounded
        // loop if the server clock jumps a long way between updates.
        let overdue = now - self.next_check_time;
        let additional_windows = (overdue / PROGRESS_SAMPLE_INTERVAL_SECONDS)
            .floor()
            .min(REQUIRED_STALLED_WINDOWS as f64) as u8;
        let windows_due = 1u8.saturating_add(additional_windows);
        self.failed_windows = self
            .failed_windows
            .saturating_add(windows_due)
            .min(REQUIRED_STALLED_WINDOWS);
        self.next_check_time = now + PROGRESS_SAMPLE_INTERVAL_SECONDS;

        if self.failed_windows >= REQUIRED_STALLED_WINDOWS {
            ProgressStatus::Stuck
        } else {
            ProgressStatus::Stalled
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Recovery requests are decisions for the future runtime adapter. This
/// module does not issue engine commands or perform a path search itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RecoveryDirective {
    None,
    WaitForGrounded,
    TryJump,
    ReplanWithTemporaryAvoidance {
        transition: (u32, u32),
        expires_at: f64,
    },
    WaitForTemporaryAvoidance {
        transition: (u32, u32),
        expires_at: f64,
    },
    RetryOriginalRoute {
        transition: (u32, u32),
    },
}

const TEMPORARY_AVOIDANCE_SECONDS: f64 = 8.0;

/// A bounded recovery cycle for one directed portal.
///
/// The policy mirrors the useful legacy behaviour: give a grounded bot one
/// jump opportunity, then request an alternate route. Unlike the old runtime
/// implementation, an avoided portal receives an eight-second lease rather
/// than a permanent blacklist entry. If no alternate path works, the original
/// route becomes eligible again when the lease expires.
#[derive(Default)]
pub(crate) struct RecoveryController {
    transition: Option<(u32, u32)>,
    last_observed_time: Option<f64>,
    jump_attempted: bool,
    temporary_avoidance_until: Option<f64>,
}

impl RecoveryController {
    pub(crate) fn recover(
        &mut self,
        now: f64,
        transition: (u32, u32),
        can_jump: bool,
        grounded: bool,
        is_drop_down: bool,
    ) -> RecoveryDirective {
        if !now.is_finite() {
            return RecoveryDirective::None;
        }

        let clock_went_backwards = self
            .last_observed_time
            .map(|last| now < last)
            .unwrap_or(false);
        if self.transition != Some(transition) || clock_went_backwards {
            *self = Self {
                transition: Some(transition),
                last_observed_time: Some(now),
                ..Self::default()
            };
        } else {
            self.last_observed_time = Some(now);
        }

        if let Some(expires_at) = self.temporary_avoidance_until {
            if now < expires_at {
                return RecoveryDirective::WaitForTemporaryAvoidance {
                    transition,
                    expires_at,
                };
            }

            // The alternate-route lease expired. Allow the original edge to
            // be considered again instead of leaving a permanent failure.
            self.temporary_avoidance_until = None;
            return RecoveryDirective::RetryOriginalRoute { transition };
        }

        if can_jump && !is_drop_down && !self.jump_attempted {
            if !grounded {
                return RecoveryDirective::WaitForGrounded;
            }

            self.jump_attempted = true;
            return RecoveryDirective::TryJump;
        }

        let expires_at = now + TEMPORARY_AVOIDANCE_SECONDS;
        if !expires_at.is_finite() {
            return RecoveryDirective::None;
        }
        self.temporary_avoidance_until = Some(expires_at);
        RecoveryDirective::ReplanWithTemporaryAvoidance {
            transition,
            expires_at,
        }
    }

    /// Clear jump/avoidance state after the progress tracker reports renewed
    /// movement on this same portal. A recovered bot should not keep paying
    /// for an old avoidance decision.
    pub(crate) fn notify_progress(&mut self, transition: (u32, u32)) {
        if self.transition == Some(transition) {
            self.jump_attempted = false;
            self.temporary_avoidance_until = None;
        }
    }

    /// Returns the active temporary edge lease, if it has not expired.
    /// The caller can use this to filter or penalize the edge during A*.
    pub(crate) fn temporarily_avoided_transition(
        &self,
        now: f64,
    ) -> Option<(u32, u32)> {
        if !now.is_finite() {
            return None;
        }

        match (self.transition, self.temporary_avoidance_until) {
            (Some(transition), Some(expires_at)) if now < expires_at => {
                Some(transition)
            }
            _ => None,
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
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
    fn clearance_probe_targets_are_bounded_and_stay_inside_the_safe_opening() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -50.0, 0.0),
                vec3(100.0, 50.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let follower = PortalFollower::new(corridor);

        let probes = follower.clearance_probe_targets();
        assert_eq!(probes.len(), PORTAL_CLEARANCE_PROBE_COUNT);
        assert!(probes.first().unwrap().portal_fraction > 0.0);
        assert!(probes.last().unwrap().portal_fraction < 1.0);
        assert!(probes.iter().all(|probe| {
            (probe.position.x - 132.0).abs() < 0.001
                && probe.position.y >= -50.0
                && probe.position.y <= 50.0
        }));
    }

    #[test]
    fn collision_aware_target_chooses_a_clear_lane_when_center_is_blocked() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -60.0, 0.0),
                vec3(100.0, 60.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        let target = follower
            .select_clearance_aware_target(
                vec3(40.0, 0.0, 0.0),
                &[
                    PortalSweepResult { portal_fraction: 0.50, trace_fraction: 0.20, start_solid: false, all_solid: false },
                    PortalSweepResult { portal_fraction: 0.35, trace_fraction: 0.98, start_solid: false, all_solid: false },
                    PortalSweepResult { portal_fraction: 0.65, trace_fraction: 0.96, start_solid: false, all_solid: false },
                ],
            )
            .expect("active portal");
        assert_eq!(target.status, PortalSteeringStatus::ClearLane);
        assert_eq!(target.portal_fraction, 0.35);
        assert!((target.position.y - (-18.0)).abs() < 0.001);
    }

    #[test]
    fn collision_aware_target_keeps_previous_lane_within_hysteresis_margin() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -100.0, 0.0),
                vec3(100.0, 100.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        let first = follower
            .select_clearance_aware_target(
                vec3(40.0, -45.0, 0.0),
                &[PortalSweepResult {
                    portal_fraction: 0.25, trace_fraction: 0.95,
                    start_solid: false, all_solid: false,
                }],
            )
            .unwrap();
        assert_eq!(first.portal_fraction, 0.25);

        let second = follower
            .select_clearance_aware_target(
                vec3(40.0, -45.0, 0.0),
                &[
                    PortalSweepResult {
                        portal_fraction: 0.25, trace_fraction: 0.93,
                        start_solid: false, all_solid: false,
                    },
                    PortalSweepResult {
                        portal_fraction: 0.30, trace_fraction: 0.99,
                        start_solid: false, all_solid: false,
                    },
                ],
            )
            .unwrap();
        assert_eq!(second.portal_fraction, 0.25);
    }

    #[test]
    fn collision_aware_target_changes_lane_when_previous_lane_becomes_blocked() {
        let corridor = RouteCorridor::new(
            vec![10, 20],
            vec![portal(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -100.0, 0.0),
                vec3(100.0, 100.0, 0.0),
            )],
        )
        .expect("valid corridor");
        let mut follower = PortalFollower::new(corridor);

        follower.select_clearance_aware_target(
            vec3(40.0, -45.0, 0.0),
            &[PortalSweepResult {
                portal_fraction: 0.25, trace_fraction: 0.99,
                start_solid: false, all_solid: false,
            }],
        );
        let target = follower
            .select_clearance_aware_target(
                vec3(40.0, -45.0, 0.0),
                &[
                    PortalSweepResult {
                        portal_fraction: 0.25, trace_fraction: 0.10,
                        start_solid: false, all_solid: false,
                    },
                    PortalSweepResult {
                        portal_fraction: 0.50, trace_fraction: 0.99,
                        start_solid: false, all_solid: false,
                    },
                ],
            )
            .unwrap();
        assert_eq!(target.portal_fraction, 0.50);
    }

    #[test]
    fn collision_aware_target_falls_back_to_route_target_when_every_probe_is_blocked() {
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
        let position = vec3(40.0, 12.0, 0.0);
        let fallback = follower.target(position, vec3(200.0, 0.0, 0.0));
        let target = follower
            .select_clearance_aware_target(
                position,
                &[
                    PortalSweepResult {
                        portal_fraction: 0.25, trace_fraction: 0.4,
                        start_solid: false, all_solid: false,
                    },
                    PortalSweepResult {
                        portal_fraction: 0.75, trace_fraction: 1.0,
                        start_solid: true, all_solid: false,
                    },
                ],
            )
            .unwrap();
        assert_eq!(target.status, PortalSteeringStatus::NoClearLane);
        assert!((target.position.x - fallback.x).abs() < 0.001);
        assert!((target.position.y - fallback.y).abs() < 0.001);
    }

    #[test]
    fn collision_aware_target_ignores_invalid_and_out_of_range_sweep_results() {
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

        let target = follower
            .select_clearance_aware_target(
                vec3(40.0, 0.0, 0.0),
                &[
                    PortalSweepResult {
                        portal_fraction: f32::NAN, trace_fraction: 1.0,
                        start_solid: false, all_solid: false,
                    },
                    PortalSweepResult {
                        portal_fraction: 0.5, trace_fraction: f32::INFINITY,
                        start_solid: false, all_solid: false,
                    },
                    PortalSweepResult {
                        portal_fraction: 0.5, trace_fraction: 0.91,
                        start_solid: false, all_solid: false,
                    },
                ],
            )
            .unwrap();
        assert_eq!(target.status, PortalSteeringStatus::NoClearLane);
    }

    #[test]
    fn portal_follower_exposes_active_transition_and_target_distance() {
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
        let follower = PortalFollower::new(corridor);

        assert_eq!(follower.active_transition(), Some((10, 20)));
        let distance = follower
            .distance_to_target(vec3(40.0, 24.0, 0.0))
            .expect("active portal target");
        assert!((distance - 92.0).abs() < 0.001);
    }

    #[test]
    fn progress_tracker_requires_two_failed_windows_before_stuck() {
        let mut tracker = ProgressTracker::default();
        let transition = (10, 20);

        assert_eq!(
            tracker.observe(0.0, transition, 100.0),
            ProgressStatus::Tracking
        );
        assert_eq!(
            tracker.observe(0.89, transition, 98.0),
            ProgressStatus::Waiting
        );
        assert_eq!(
            tracker.observe(0.90, transition, 98.0),
            ProgressStatus::Stalled
        );
        assert_eq!(
            tracker.observe(1.79, transition, 97.0),
            ProgressStatus::Waiting
        );
        assert_eq!(
            tracker.observe(1.80, transition, 97.0),
            ProgressStatus::Stuck
        );
    }

    #[test]
    fn progress_tracker_ignores_small_shuffling_and_resets_on_real_progress() {
        let mut tracker = ProgressTracker::default();
        let transition = (10, 20);

        tracker.observe(0.0, transition, 100.0);
        tracker.observe(0.90, transition, 99.0);
        assert_eq!(
            tracker.observe(1.80, transition, 84.0),
            ProgressStatus::Progressed
        );
        assert_eq!(
            tracker.observe(2.69, transition, 83.0),
            ProgressStatus::Waiting
        );
        assert_eq!(
            tracker.observe(2.70, transition, 83.0),
            ProgressStatus::Stalled
        );
    }

    #[test]
    fn progress_tracker_starts_a_fresh_baseline_for_each_portal() {
        let mut tracker = ProgressTracker::default();

        tracker.observe(0.0, (10, 20), 100.0);
        assert_eq!(
            tracker.observe(2.0, (20, 30), 180.0),
            ProgressStatus::Tracking
        );
        assert_eq!(
            tracker.observe(2.89, (20, 30), 179.0),
            ProgressStatus::Waiting
        );
    }

    #[test]
    fn progress_tracker_recovers_cleanly_from_clock_rewind_and_invalid_samples() {
        let mut tracker = ProgressTracker::default();
        let transition = (10, 20);

        tracker.observe(10.0, transition, 100.0);
        assert_eq!(
            tracker.observe(11.0, transition, f32::NAN),
            ProgressStatus::Waiting
        );
        assert_eq!(
            tracker.observe(1.0, transition, 90.0),
            ProgressStatus::Tracking
        );
        assert_eq!(
            tracker.observe(1.89, transition, 90.0),
            ProgressStatus::Waiting
        );
    }

    #[test]
    fn recovery_waits_for_ground_before_its_single_jump_attempt() {
        let mut recovery = RecoveryController::default();
        let transition = (10, 20);

        assert_eq!(
            recovery.recover(0.0, transition, true, false, false),
            RecoveryDirective::WaitForGrounded
        );
        assert_eq!(
            recovery.recover(0.1, transition, true, true, false),
            RecoveryDirective::TryJump
        );
        assert_eq!(
            recovery.recover(0.2, transition, true, true, false),
            RecoveryDirective::ReplanWithTemporaryAvoidance {
                transition,
                expires_at: 8.2,
            }
        );
    }

    #[test]
    fn recovery_skips_jump_for_drop_down_transitions() {
        let mut recovery = RecoveryController::default();
        let transition = (20, 10);

        assert_eq!(
            recovery.recover(2.0, transition, true, true, true),
            RecoveryDirective::ReplanWithTemporaryAvoidance {
                transition,
                expires_at: 10.0,
            }
        );
    }

    #[test]
    fn temporary_portal_avoidance_expires_and_allows_original_route_retry() {
        let mut recovery = RecoveryController::default();
        let transition = (10, 20);

        assert_eq!(
            recovery.recover(0.0, transition, false, true, false),
            RecoveryDirective::ReplanWithTemporaryAvoidance {
                transition,
                expires_at: 8.0,
            }
        );
        assert_eq!(
            recovery.temporarily_avoided_transition(7.99),
            Some(transition)
        );
        assert_eq!(recovery.temporarily_avoided_transition(8.0), None);
        assert_eq!(
            recovery.recover(8.0, transition, false, true, false),
            RecoveryDirective::RetryOriginalRoute { transition }
        );
        assert_eq!(
            recovery.recover(8.1, transition, false, true, false),
            RecoveryDirective::ReplanWithTemporaryAvoidance {
                transition,
                expires_at: 16.1,
            }
        );
    }

    #[test]
    fn renewed_progress_clears_temporary_avoidance_and_rearms_recovery() {
        let mut recovery = RecoveryController::default();
        let transition = (10, 20);

        recovery.recover(0.0, transition, false, true, false);
        assert_eq!(
            recovery.temporarily_avoided_transition(1.0),
            Some(transition)
        );

        recovery.notify_progress(transition);
        assert_eq!(recovery.temporarily_avoided_transition(1.0), None);
        assert_eq!(
            recovery.recover(1.1, transition, true, true, false),
            RecoveryDirective::TryJump
        );
    }

    #[test]
    fn recovery_resets_jump_and_avoidance_state_when_portal_changes() {
        let mut recovery = RecoveryController::default();

        assert_eq!(
            recovery.recover(0.0, (10, 20), true, true, false),
            RecoveryDirective::TryJump
        );
        assert_eq!(
            recovery.recover(1.0, (20, 30), true, true, false),
            RecoveryDirective::TryJump
        );
    }

    #[test]
    fn recovery_ignores_invalid_time_without_latching_a_failure() {
        let mut recovery = RecoveryController::default();

        assert_eq!(
            recovery.recover(f64::NAN, (10, 20), true, true, false),
            RecoveryDirective::None
        );
        assert_eq!(
            recovery.recover(0.0, (10, 20), true, true, false),
            RecoveryDirective::TryJump
        );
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

    #[test]
    fn stable_lane_preferences_diversify_wide_portals_but_not_narrow_ones() {
        fn target_for_lane(half_width: f32, preference: f32) -> SpawnAiVec3 {
            let portal = RoutePortal::new(
                10,
                20,
                vec3(100.0, 0.0, 0.0),
                vec3(100.0, -half_width, 0.0),
                vec3(100.0, half_width, 0.0),
                1.0,
                0.0,
                0.0,
                0,
            );
            let corridor = RouteCorridor::new(vec![10, 20], vec![portal])
                .expect("valid one-portal corridor");
            PortalFollower::new(corridor)
                .with_lane_preference(preference)
                .target(vec3(0.0, 0.0, 0.0), vec3(200.0, 0.0, 0.0))
        }

        let wide_left = target_for_lane(150.0, 0.25);
        let wide_right = target_for_lane(150.0, 0.75);
        assert!(wide_left.y < -17.9);
        assert!(wide_right.y > 17.9);
        assert!(wide_left.y >= -18.1);
        assert!(wide_right.y <= 18.1);
        assert!(wide_right.y - wide_left.y <= 36.2);

        let narrow_left = target_for_lane(20.0, 0.25);
        let narrow_right = target_for_lane(20.0, 0.75);
        assert!((narrow_left.y - narrow_right.y).abs() < 0.001);
        assert!(narrow_left.y.abs() < 0.001);

        let degenerate_left = target_for_lane(0.0, 0.25);
        let degenerate_right = target_for_lane(0.0, 0.75);
        assert!(degenerate_left.x.is_finite() && degenerate_left.y.is_finite());
        assert!(degenerate_right.x.is_finite() && degenerate_right.y.is_finite());
    }
}
