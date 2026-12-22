# TF2-RustBots

A native C++/Rust player-bot framework for Team Fortress 2, developed as the successor to [SPawn Player Bots](https://github.com/iyzee671/spawn-bots).

This repository is intentionally separate from the original SourcePawn-only implementation. The original spawn-bots repository remains the behavioral reference and is not modified by this migration. The project license has not yet been selected; no license has been assigned.

## Architecture

    ┌──────────────────────────────────────────────┐
    │ SourcePawn / SourceMod plugin                │
    │ Admin commands · fake-client lifecycle       │
    │ thin per-command trigger · TF2 class ID       │
    └──────────────────────┬───────────────────────┘
                           │ SourceMod native API
    ┌──────────────────────▼───────────────────────┐
    │ C++ SourceMod extension                      │
    │ client validation · player snapshots         │
    │ TF2 navmesh extraction · immutable map cache │
    │ command-action validation and application     │
    └──────────────────────┬───────────────────────┘
                           │ stable C ABI
    ┌──────────────────────▼───────────────────────┐
    │ Rust AI core                                 │
    │ owned nav graph · bounded A* · route control │
    │ combat · memory · class and objective logic  │
    └──────────────────────────────────────────────┘

### Stage 4A — Native player-state extraction

Common player-state extraction runs in the C++ extension through TF2's HL2SDK `IPlayerInfo` interface. SourcePawn remains responsible for bot lifecycle/admin commands and acts as the per-command trigger; it supplies only the TF2-specific class ID and tick/time context. Velocity is estimated from successive native origin samples because `IPlayerInfo` does not expose physical velocity. Engine reads and Rust calls remain synchronous on the game thread.

### Stage 4B — Static navmesh graph

The extension reads TF2's loaded `TheNavAreas` vector and copies each area's ID, centre, dimensions, crouch/jump attributes, and directed walking adjacency into plain C ABI records. The Windows x64 lookup uses a validated RIP-relative signature; Linux resolves the exported `TheNavAreas` symbol. If the signature or symbol cannot be resolved, navmesh extraction is disabled safely and the extension still loads.

Rust validates the copied records, creates a graph containing only Rust-owned data, and caches it by map generation. The graph builder rejects duplicate/zero IDs, invalid geometry, out-of-range or overlapping connection spans, unknown neighbours, and invalid costs. A deterministic weighted A* search is implemented with an expansion limit. Its heuristic is the Euclidean distance between area centres; the first native edge cost is the same centre-to-centre distance.

This is deliberately a **static geometry/connectivity snapshot**. Dynamic blockers, door state, team-specific restrictions, spawn/setup-gate semantics, ladder traversal actions, and resumable searches are not included yet. No engine call is made from the A* search, and no engine-owned pointer crosses the ABI.

## Current milestone

The repository includes:

- a shared, versioned C ABI with bounded nav-area and nav-connection records;
- a Rust static library with context lifecycle and a validated frame update;
- a C++ bridge and SourceMod extension linked with Rust;
- SourcePawn readiness, ABI-version, lifecycle, and status natives;
- fake-client lifecycle/admin commands with a thin command trigger;
- opt-in basic control-point seeking that assigns each bot the nearest unlocked `team_control_point` as a navigation goal;
- native TF2 player-state extraction through `IPlayerInfo`;
- C++ loaded-navmesh lookup and immutable per-map POD snapshot caching;
- Rust-owned nav graph construction, validation, nearest-area snapping, and bounded deterministic A*;
- a versioned C ABI path-query function and C++ bridge;
- Rust-owned per-bot route state and portal-based movement actions;
- grounded single-jump actions for navmesh transitions marked as jump-required;
- height-aware corridor funneling across up to eight navmesh portals, route-area hysteresis for overlapping floors, and slower cornering;
- extraction of TF2 `NAV_MESH_OBSTACLE_TOP` (shown as `OBSTACLE`) and routing that avoids obstacle-top areas as intermediate waypoints;
- waypoint-progress stuck detection with one quick grounded jump attempt, bidirectional blocked-portal avoidance, and A* detour fallback;
- final destination points are projected into a hull-safe part of the resolved nav area instead of steering beyond the reachable navmesh footprint;
- Rust selection of random, graph-reachable nav-area centres for automatic bot wandering;
- opt-in SourceMod `sm_rustbots_wander` ConVar with arrival and long-stall retargeting;
- SourceMod `goto` / `stop` goal commands and a read-only `sm_rustbots_path` diagnostic;
- Windows and Linux CI for Rust tests, a linked route-following ABI smoke test, and SourceMod extension compilation/linking.

### Stage 4C — diagnostic route queries

A read-only native route query starts from a managed bot's current `IPlayerInfo` origin and accepts a world-space goal. Rust snaps both positions to the nearest cached axis-aligned nav-area footprint within a caller-supplied distance, then runs the existing bounded A* search. It returns an ordered list of nav-area IDs plus the resolved start and goal area IDs. A zero-bot world update synchronizes the current map graph before the query, so the admin command does not depend on the next bot command tick.

The `sm_rustbots_path` command exposes this for diagnostics. It has a fixed 512-unit snap distance, an 8,192-expansion budget and a 512-area output buffer. It reports the route to the invoking console and **never modifies movement, buttons, view angles or bot commands**. The first live route query succeeded on the user's TF2 listen server: area 2 to area 162 over 34 areas.

### Stage 4D — controlled route following

The admin interface now supports `sm_rustbots_goto <bot_client> <x> <y> <z>` and `sm_rustbots_stop <bot_client>`. C++ stores the active destination with the managed bot registration and passes it with each native player snapshot. Rust owns each bot's navigation state, computes an A* route when a goal is assigned, and advances through the route as the bot enters subsequent nav areas.

For each transition Rust uses the extracted connection portal, with a small offset into the next area so the bot doesn't aim to stop on the shared boundary. If the bot enters an area outside its route, Rust attempts a new route from that area. Movement and yaw are returned as ordinary action records; SourcePawn applies only those flagged fields to `OnPlayerRunCmd`. A destination within the arrival tolerance produces zero movement, and clearing a goal also produces a stop action.

The Rust route follower uses navmesh portal geometry and a short lookahead funnel rather than aiming at each portal centre independently. It pulls a path through up to eight consecutive portals, insets the usable portal edges to avoid hugging brush corners, and limits lookahead across stacked floors and jump transitions. Sharp turns reduce forward speed. Stuck detection measures progress toward the active steering target: after 0.45 seconds without at least 16 units of improvement in horizontal distance, it sends one grounded jump pulse. If the bot is still stuck at the next check, Rust excludes the blocked directed nav connection in both directions and runs A* again. If no alternate route exists, the bot stops instead of retrying the same portal. Stage 4J adds a separate short-range player-hull sweep after Rust chooses its heading; the route itself remains a static navmesh graph. Stair/floor route hysteresis and curved-corridor steering are covered in Stage 4H. Jump hints are covered separately in Stage 4E, and stuck-triggered jumping in Stage 4F. Ladders, crouch traversal, class-specific Scout movement, full dynamic nav-blocker integration and combat remain outside this milestone.
### Stage 4E — jump traversal from navmesh edge discontinuities

Version 0.8.0 introduced grounded single-jump button actions for areas explicitly marked `NAV_MESH_JUMP`. Live testing on Harvest showed that this was insufficient for the red top balcony: the ground and balcony are connected in the navmesh, but the window opening itself has no navmesh area and the relevant connected areas are not necessarily marked with that area attribute.

Version 0.9.0 therefore classifies directed nav connections using the vertical height difference at their shared portal. Version 0.18.0 corrects the maximum single-jump height to TF2's actual `CTFBotLocomotion::GetMaxJumpHeight()` value of 72 units; the earlier 41.8-unit threshold was incorrect. An upward edge discontinuity of at least the 18-unit step height and below 72 units is marked as a jump-up connection. Rust treats this connection metadata as jump-required in addition to the existing `NAV_MESH_JUMP` area hint.

When the bot is within 64 world units of the portal and SourcePawn reports it grounded, Rust returns a one-command `IN_JUMP` pulse. The per-bot route state records the attempted directed transition so it does not continuously hold or reissue jump while approaching it. SourcePawn supplies grounded state through `GetEntityFlags(client) & FL_ONGROUND` and applies the returned button mask through `OnPlayerRunCmd`. The C ABI layout remains unchanged; the existing nav-connection flags field is reused.

This remains basic single-jump traversal: Scout double-jumps, drops, ladders, crouch traversal, trajectory planning and dynamic obstacle detection are not implemented. The new edge-height classification and button action are covered by Rust and linked ABI smoke tests; live Harvest verification is pending.


### Stage 4F — jump-first stuck recovery

Version 0.13.0 shortens stuck recovery to 0.45 seconds without at least 16 units of improvement toward the active steering target. Bots make one grounded jump attempt; if that does not clear the obstruction, the next stuck check blacklists both directed versions of the blocked area pair and runs A* again. This reduces the normal jump-then-reroute wait from about 2.5 seconds to under one second when the bot is grounded. Vertical jump arcs and lateral shuffling still do not count as progress. If no alternate route exists, the bot stops rather than continuing to jump at the same obstruction. Regression tests cover the shorter sequence, vertical snaps and bidirectional portal avoidance. Live testing is still needed on Harvest, especially around the terrace handle.

### Stage 4G — automatic random navmesh wandering

Version 0.12.0 adds the opt-in ConVar `sm_rustbots_wander` (default `0`). Setting it to `1` makes every managed bot without a manual override choose a random reachable nav-area centre as its destination. Rust performs a directed-graph BFS from the bot's current nearest area, preferring candidate centres 384–4096 horizontal units away; if that range contains no reachable area, it falls back to another reachable area at least 96 units away. This uses the cached Rust-owned nav graph, not arbitrary random world coordinates.

The SourcePawn timer checks destinations once per second. A bot receives a new destination when it comes within 96 horizontal units of its current target, or when it makes less than 48 units of horizontal movement for 12 seconds. Manual `sm_rustbots_goto` and `sm_rustbots_stop` take control of that bot while automatic wandering is enabled. Setting the ConVar back to `0` stops automatic retargeting but leaves an already assigned destination intact. The random-goal selector is covered by Rust tests and the linked C++/Rust ABI smoke test; the SourcePawn plugin still needs to be compiled locally and the wander behavior verified in live TF2.

### Stage 4H — curved corridors and stair route stability

Version 0.13.0 builds short portal corridors from the overlapping XY footprints of adjacent nav areas and applies a 2D funnel to select the first safe steering corner. The portal endpoints are inset by 18 units to keep the steering line away from brush edges. Lookahead covers at most eight portals and is stopped at jump-required transitions or when the route rises more than 48 units above its starting area. Vertically aligned portals remain point targets, so overlapping stacked areas cannot make the bot steer sideways. Sharp yaw changes reduce forward movement to 73% or 50% of the normal command, depending on turn angle.

The area selector now keeps its current route anchor while it remains within 72 units of that nav area's footprint. It advances to a later route area only when that surface is measurably closer, and ignores nearby off-route areas while still inside the current footprint. This is intended to keep a staircase route from snapping to a large floor polygon underneath it. Rust tests cover a bent corridor, stacked-floor lookahead limits, a lower floor overlapping a stair area, vertical-only portals and turn-speed scaling. These are geometry-level tests; live Harvest verification is pending for the stair brush, the curved clip-brush boundary outside spawn rooms, and the terrace corner.

### Stage 4I — TF2 obstacle-top area semantics

Version 0.14.0 preserves the TF2 `NAV_MESH_OBSTACLE_TOP` area attribute (displayed as `OBSTACLE` by the nav editor) in the existing nav-area flags field. This attribute identifies a climb point on top of an obstacle; it is not equivalent to a normal walking surface or a generic instruction to jump.

Because the current movement controller does not implement reliable obstacle climbing, A* treats obstacle-top areas as non-traversable intermediate nodes. They remain valid when the bot is already standing on one or when an administrator explicitly chooses one as the destination, but ordinary routes will go around them when a bypass exists. Automatic wandering neither selects obstacle-top areas as goals nor routes through them. Transitions touching an obstacle-top area do not emit speculative jump actions, and the corridor funnel stops at that portal instead of smoothing through the obstacle. The C ABI struct layout and ABI version remain unchanged. Rust regression tests cover bypass selection, endpoint exceptions and jump suppression; live Harvest validation around the terrace handle is still required.

### Stage 4J — doorway and displacement collision steering

Version 0.15.0 introduced local collision checks after Rust produces its navmesh heading. The SourcePawn command hook performs at most one check per bot every 0.12 seconds, sweeping the bot's live collision hull 64 units ahead with `MASK_PLAYERSOLID`. Hull mins/maxs come from TF2 `IPlayerInfo::GetPlayerMins/GetPlayerMaxs` through an extension native, rather than guessed class dimensions. A downward floor probe at each candidate heading adjusts the sweep's endpoint to follow moderate rises or drops in the ground. The lowest 18 units are omitted from this steering hull so small lips that TF2 can step over do not cause unnecessary detours.

Version 0.16.0 corrects a live movement regression in that first implementation. SourceMod traces do not reproduce TF2's team-aware collision behavior for spawnroom visualizers, and treating closed/touch-openable doors as permanent obstacles can keep a bot from reaching the door trigger. The local trace filter now ignores `func_respawnroomvisualizer`, `func_door`, `func_door_rotating` and `prop_door_rotating`, while retaining world geometry, player clips and other solid entities. The direct-heading clearance threshold is aligned with the candidate threshold (0.92) to avoid unnecessary detours for minor trace clipping.

Most importantly, if none of the sampled headings is clear, local avoidance no longer writes zero forward movement. It restores the unmodified navmesh heading and lets actual player collision plus Rust's progress-based stuck recovery decide whether the route needs a jump/replan. This prevents a false-positive trace from deadlocking a bot at a spawn exit. `sm_rustbots_local_avoidance` remains enabled by default and can be set to `0` for an A/B comparison. These changes are SourcePawn-side; the C ABI layout and Rust navigation graph are unchanged.

The Rust funnel now insets portal centre-line boundaries by 28 units, approximately the Scout hull half-width plus a small margin. Narrow portals collapse to a centre target instead of encouraging the bot to scrape the jamb. The extractor also preserves `NAV_MESH_NO_JUMP`, `NAV_MESH_STAIRS`, `NAV_MESH_AVOID` and `NAV_MESH_PRECISE`: stairs/no-jump annotations suppress inferred jump pulses, avoid areas receive a four-times A* traversal cost and are not selected as random destinations, and precise areas stop corridor smoothing at their portal. Rust tests cover narrow-doorway geometry and these movement annotations.

### Stage 4K — direction-aware drop-down and jump-up traversal

Version 0.17.0 introduced direction-aware classification, and version 0.18.0 corrects its geometry and jump threshold. The maximum TF2 bot jump height is 72 units (not 41.8); the step height is 18 units and the death-drop height is 1000 units. Version 0.18.0 manually reproduces the SDK's `CNavArea::ComputePortal` coordinate selection and clamping, then samples both areas' edge elevations at their own portal points. This avoids falling back to area-centre height differences when connected nav rectangles have a small gap or imperfectly aligned extents. A rise of at least 18 and below 72 units is a jump-up with a two-times route cost; a rise at or above 72 is rejected. Downward transitions remain valid until the death-drop limit.

The policy is directional: the high-to-low edge remains available for a fall, while a reciprocal low-to-high edge that exceeds jump height is rejected. Rust A* and automatic random-goal selection both honor the new flags. Drop-down edges stop corridor funneling at the ledge, use the source-area surface height as the steering portal height, and then aim up to 64 units into the lower area so the bot actually walks off the ledge instead of stopping on its boundary. They never trigger the generic stuck-recovery jump. The C ABI record layout and ABI version remain unchanged; the existing connection-flags field carries the new traversal semantics. Regression tests cover downhill-only routes, unreachable roof goals, drop-specific steering, suppression of jump recovery on drops, and route preference for walking over jump-up edges. Windows and Linux CI pass Rust tests, release builds, the C++ extension build, and the linked ABI smoke test. Local SourcePawn compilation and live Harvest validation remain pending.

### Stage 4L — exact nav portal height classification and route diagnostics

Version 0.18.0 fixes two inaccuracies in the first directed-edge pass. The maximum single-jump height is now 72 units, matching `CTFBotLocomotion::GetMaxJumpHeight()`; the old 41.8-unit value was incorrect. Portal elevation is now measured by reproducing the TF2 SDK's `CNavArea::ComputePortal` XY selection and source-edge clamping, then sampling the source and destination area elevations at their separate portal points. This preserves the engine's behavior even when connected nav rectangles have slightly mismatched extents and avoids the old fallback to area-centre Z values.

The existing `sm_rustbots_path` diagnostic now prints each selected directed edge's measured `deltaZ`, flags and traversal class (`WALK`, `JUMP_UP`, `DROP_DOWN`, `UNREACHABLE_UP` or `UNREACHABLE_DROP`). This is diagnostic only; it does not change bot movement. It lets live testing establish whether a bot is being given an incorrect uphill edge or whether the graph route is correct but the movement controller fails to execute it. The C ABI snapshot layout and ABI version remain unchanged. Windows and Linux CI passed Rust tests, release builds, the C++ extension build, and the linked ABI smoke test. Local SourcePawn compilation and live Harvest validation are still required.

### Stage 4N — live movement diagnostics

Version 0.20.0 adds the opt-in `sm_rustbots_debug` ConVar (default `0`). When enabled, each managed bot prints one diagnostic line per second containing the Rust action, final movement command after SourcePawn local steering, current origin, engine velocity, one-second horizontal displacement, grounded state, yaw, steering offset, button data and assigned goal. The output classifies the sample as `MOVING`, `COMMAND_NO_MOTION`, `MOVING_NO_PROGRESS`, `ZERO_MOVE_COMMAND`, `AI_NO_MOVE_ACTION` or `NATIVE_ERROR`.

This is read-only instrumentation and does not modify movement. It identifies whether Rust stops issuing movement, local steering alters the command, or TF2 receives a movement command but produces no physical motion. Version 0.21.0 extends the diagnostic line with a Rust-side reason code carried in the existing reserved action field (the public ABI layout and ABI version remain unchanged). The reason distinguishes normal movement, goal/current-area snapping failures, route rebuild failures, a missing steering target, goal-reached/hold states, an already-reached steering point, a stuck jump attempt, a successful stuck replan, and failure to find an alternate route. The original failure reason is retained across subsequent ticks, so the one-time transition into a failed state is not lost between one-second log samples. This is specifically intended to identify why a bot returns a zero movement command. It still does not expose the exact route-area IDs or private avoided-edge list. Enable with `sm_rustbots_debug 1` and disable with `sm_rustbots_debug 0`.

### Stage 4M — live navmesh route visualization

Version 0.19.0 adds the opt-in SourceMod ConVar `sm_rustbots_visualize_paths` (default `0`). When enabled, a repeating timer requests a read-only A* route preview from each managed bot's current position to its currently assigned manual or automatic-wander destination, then draws the route as short-lived beam segments. Walking connections are green, jump-up connections orange, drop-down connections blue, and the final leg to the destination white. The preview follows extracted nav connection portal coordinates, so vertical drop transitions are visible rather than being represented only by area-centre lines.

For server and network safety, the visualizer refreshes every 0.5 seconds and draws at most four managed bots and at most 32 edges per bot per refresh. Beams are sent as short-lived temp entities to in-game clients; it uses the TF2 laserbeam sprite and creates no permanent entities. Disable it with `sm_rustbots_visualize_paths 0`.

This is a route preview reconstructed by the same read-only path-query native used by `sm_rustbots_path`; it does not expose Rust's private per-bot route cache or its stuck-recovery blacklist. It therefore shows the current graph route to the assigned goal, which can differ briefly from an already cached/replanned movement route. It does not affect bot movement. Windows CI compiles both SourcePawn plugins with SourceMod 1.13.0.7344, and the Windows/Linux native test matrix passes. Live testing is still needed to confirm beam visibility and usefulness on Harvest.


### Stage 4O — reachable final-goal projection

Version 0.22.0 projects the final steering point into the resolved destination nav area's footprint. A* already snapped the requested world position to a nearby goal area, but the route follower previously kept steering toward the original coordinates. When a requested point was outside that area, a bot could finish the navmesh route and then walk directly into a wall or an inaccessible building edge. The final point is now clamped to the area rectangle with 24 units of player-hull clearance; an in-area coordinate is preserved, and an incompatible height is resolved to the area's surface height. Rust regression tests cover both out-of-area projection and preservation of valid in-area goals. This addresses unreachable final approach points; obstructions at intermediate doorways and corners still require live validation and may need a separate local-recovery improvement.

## Navigation V2 — primary route follower

The `navigation-v2` branch is a parallel rewrite of route execution, using
the previous SPawn implementation as the behavioural reference. V2 is now
the default follower because its initial live tests have outperformed V1:
elevated destinations, blocked-route reconstruction, recovery around multiple
obstacles and seven bots moving toward a shared destination. The SourceMod
ConVar `sm_rustbots_navigation_v2` defaults to `1`; set it to `0` to fall back
to V1 for A/B testing. Keep the branch and draft PR isolated until broader
repeatability and crowding tests are complete.

The current V2 slices add:

- An explicit directional portal sequence derived from an A* area route.
- Portal approach points projected onto the closest point of the safe opening,
  rather than always aiming at the portal midpoint.
- The 42-unit total portal-edge inset used by SPawn to preserve player-hull
  clearance through narrow doorways.
- Route progress based on crossing the portal plane through its usable
  aperture, instead of relying on nearest-area snapping as the primary route
  cursor.
- A destination-area confirmation fallback for portals with no usable XY
  direction.
- Progress measurement against the active portal's approach target. A sample
  counts as progress only after at least 16 units of distance reduction; one
  0.9-second window reports a stall, and two consecutive failed windows are
  required before recovery is requested.
- A recoverable stuck policy: one jump attempt when the bot is grounded and
  the transition permits it, followed by an eight-second temporary avoidance
  lease for the active directed portal. When the lease expires, the original
  route can be retried. Changing portals or recording renewed progress resets
  the recovery state.
- Collision-aware portal lane selection: seven bounded probe positions are
  generated across the safe opening; the engine adapter supplies hull-sweep
  results, and Rust chooses a clear lane while retaining the previous lane
  when alternatives are nearly equivalent. When all probes fail, the normal
  portal target is preserved rather than issuing a stop.
- Rust tests for portal approach/crossing, outside-aperture movement,
  overlapping floors, vertical portals, progress thresholds, clock resets,
  grounded jump recovery, drop-down handling, temporary-avoidance expiry,
  clearance probe geometry, lane selection, hysteresis, blocked-lane fallback
  and invalid sweep samples.

The portal follower, progress tracker and recovery controller are now
connected to a separate per-bot Rust runtime path. The C ABI structure layout
is unchanged; an existing `SpawnAiBotInput.flags` bit selects V2. The SourceMod
ConVar `sm_rustbots_navigation_v2` passes that bit to Rust and defaults to
`1`, making V2 the active follower by default while retaining V1 as a runtime
fallback. V2 owns its own route cursor and retryable temporary recovery state.
Route rebuild failures are retried rather than permanently latching the bot
as failed.

The seven-point clearance probe generator and lane-selection policy are still
engine-independent: the current runtime does not yet feed actual TF2 hull
sweep results into that selector. V2 currently benefits from the existing
SourcePawn local hull-steering correction after the Rust movement command.
That steering remains enabled independently of the V2 ConVar. The next step is
to connect bounded engine-side hull sweeps to the V2 lane selector, then test
the opt-in route in Harvest. Full TF2 objective selection and combat remain
future work. A separate, opt-in SourcePawn objective adapter now provides a
deliberately basic control-point seeking test mode; it is not a full TF2 bot
objective system.

The branch also fixes the existing `sm_rustbots_path` edge diagnostic's float
format string: SourcePawn's formatter does not accept the previous `%+`
combination, which shifted the remaining format arguments and produced bogus
flags values.

### Stage 4S — independent movement, fallback routing and basic combat

The C ABI is now version 3. Rust returns a world-space movement heading
separately from view angles. SourcePawn converts that heading into forward and
side command movement relative to the final view yaw, after the combat aim
controller has had a chance to rotate the bot's view. Local hull avoidance
still traces and corrects the route heading, but no longer turns the bot's
view to match its movement. This allows bots to strafe toward a navmesh target
while looking at an opponent.

A* remains the primary route planner, including its traversal costs,
preferred-route bias and temporary blocked-edge avoidance. Only when A*
reaches its expansion limit does Rust run a bounded greedy best-first search
as a secondary fallback. The fallback uses the same navmesh traversal rules
and blocked-edge exclusions, but it does not promise A*'s optimal route cost.
A* success and exhaustive no-path results are unchanged.

The SourcePawn adapter adds an initial combat layer: every 0.20 seconds it
searches for the nearest visible opposing player within 1,800 units, smoothly
turns view yaw and pitch toward the target, and holds primary fire once aligned
within 3 degrees. The `sm_rustbots_combat` ConVar defaults to enabled. This
is deliberately a baseline aiming/firing controller, not class-specific combat:
it does not yet predict projectile trajectories, lead moving targets, select
weapons, dodge threats, use class abilities or implement Medic support. Enemy
selection and visibility remain in SourcePawn until the Rust world snapshot is
expanded to include the full player set.

New bots choose whichever of RED or BLU currently has fewer players; ties are
randomized. Each bot also receives a uniformly randomized TF2 class. This
balances the teams as bots are added and replaces the previous RED Scout-only
spawn configuration.

The new ABI layout, planner fallback and SourcePawn command pipeline require
automated compilation and live TF2 verification before their behavior should
be treated as proven.

### Stage 4R — per-bot route variation and smoothed locomotion

Navigation V2 now derives a stable route-side preference and safe portal-lane
preference from each managed bot's SourceMod userid. A* adds a 1.5% cost
penalty only to areas clearly on the opposite side of the start-to-goal axis.
This is a soft preference, not a hard restriction: unavailable or materially
better routes remain available. Within a portal, lane preference is blended
only when the already-inset safe opening is sufficiently wide; narrow
doorways retain the centred target.

The V2 runtime interpolates steering targets with a 0.04-second response,
rate-limits yaw changes to 540 degrees per second, and brakes more strongly
for sharper turns. Per-bot lane preference is capped to an 18-unit physical
shift. SourcePawn local hull avoidance remains the final short-range collision
correction; it now considers offsets only up to 30 degrees, prefers the
smallest correction that clears the hull, and rate-limits correction changes
to 300 degrees per second. Portal crossing, jump actions, progress measurement
and temporary blocked-edge recovery remain unchanged.

Rust tests cover left/right selection in equivalent corridors, wide-versus-
narrow portal lane selection, time-based target interpolation, yaw wrap-around
and gradual runtime turning. The SourcePawn controller is compiled with the
plugin. Automated checks do not replace live TF2 verification of route quality,
smoothness and how visible the per-bot differences are on real maps.

### Stage 4P — basic control-point seeking

Version 0.24.0 adds the opt-in SourceMod ConVar `sm_rustbots_capture_point`
(default `0`). When enabled, a one-second objective timer searches for
unlocked `team_control_point` entities and assigns each managed bot the
nearest one as its Rust navigation goal. Goal assignments are kept stable
while the selected entity and position remain unchanged. If every point is
locked (for example during KOTH setup), bots wait; the timer assigns a goal
when a point unlocks. Bots remain at the point after arrival rather than
choosing another random destination.

This first pass is intentionally a movement test, not full TF2 objective AI.
It does not yet inspect point ownership, capture prerequisites/order, defend
versus attack roles, player/enemy pressure, payloads or CTF flags. It is best
suited to a single active point such as KOTH/Harvest. On maps with multiple
unlocked points, each bot simply selects the nearest unlocked point; that may
not be the strategically correct point. No combat or capture-area awareness
has been added.

Enable it with `sm_rustbots_capture_point 1`, then create bots with
`sm_rustbots_add`. The bots select their own movement destination; no
`sm_rustbots_goto` commands are needed. An explicit `sm_rustbots_goto` or
`sm_rustbots_stop` overrides objective seeking for that bot. Toggle the
ConVar off and back on to return all managed bots to objective control.
Objective seeking pauses automatic random wandering while it is enabled.
The SourcePawn 1.13.0.7344 compile passed in GitHub Actions run #287; live TF2 verification of the new objective adapter is pending.

## SourceMod extension API compatibility

The tested SourceMod runtime accepts extension API version 8. Build against AlliedModders' 1.12-dev SDK branch. Newer SDK master declares API version 11 and is rejected by this runtime.

## Build the ABI checks

Requirements: Rust stable (rustup and cargo), CMake 3.20+, and a C++17 compiler.

    cargo test --manifest-path rust/Cargo.toml
    cargo build --manifest-path rust/Cargo.toml --release
    cmake -S native -B build
    cmake --build build --config Release
    ctest --test-dir build --build-config Release --output-on-failure

## Build the SourceMod extension

    git clone --branch 1.12-dev --recurse-submodules https://github.com/alliedmodders/sourcemod deps/sourcemod
    git clone --branch tf2 https://github.com/alliedmodders/hl2sdk deps/hl2sdk-tf2
    cmake -S native -B build -DCMAKE_BUILD_TYPE=Release -DSOURCEMOD_SDK="$PWD/deps/sourcemod" -DHL2SDK_TF2="$PWD/deps/hl2sdk-tf2"
    cmake --build build --config Release

On Windows with a Visual Studio generator:

    cmake -S native -B build -A x64 -DCMAKE_BUILD_TYPE=Release "-DSOURCEMOD_SDK=$PWD\deps\sourcemod" "-DHL2SDK_TF2=$PWD\deps\hl2sdk-tf2"
    cmake --build build --config Release --clean-first

The extension is emitted as `tf2_rustbots.ext.dll` on Windows. For a 64-bit SourceMod installation, install it under `tf/addons/sourcemod/extensions/x64/`.

Copy `sourcemod/gamedata/tf2_rustbots.txt` to `tf/addons/sourcemod/gamedata/tf2_rustbots.txt`. This gamedata file provides the platform-specific `TheNavAreas` lookup used by the extension. The extension logs whether lookup was resolved and, once nav data is available, how many areas and walking connections were copied.

## SourcePawn plugins

Compile both plugins from `sourcemod/scripting/` with SourceMod's `spcomp.exe` and the local `sourcemod/scripting/include` directory:

- `tf2_rustbots_status.sp` — minimal extension/Rust ABI status check.
- `tf2_rustbots.sp` — fake-client lifecycle, route diagnostics, movement goal commands and the native snapshot/action pipeline.

The `tf2_rustbots.inc` include declares the extension dependency and native interfaces, including grounded-state input and returned jump-button actions. Place the compiled `.smx` files under `tf/addons/sourcemod/plugins/`.

Compile the plugin after updating the repository so the `sm_rustbots_path`, `sm_rustbots_goto`, `sm_rustbots_stop` commands, the `sm_rustbots_wander`, `sm_rustbots_capture_point`, `sm_rustbots_combat` and `sm_rustbots_local_avoidance` ConVars and the random-goal native declaration are included.

## Test commands

    sm_rustbots_add
    sm_rustbots_status
    sm_rustbots_path <bot_client> <goal_x> <goal_y> <goal_z>
    sm_rustbots_goto <bot_client> <goal_x> <goal_y> <goal_z>
    sm_rustbots_stop <bot_client>
    sm_rustbots_wander 1
    sm_rustbots_wander 0
    sm_rustbots_local_avoidance 1
    sm_rustbots_local_avoidance 0
    sm_rustbots_navigation_v2 0
    sm_rustbots_navigation_v2 1
    sm_rustbots_remove

The first command creates one RED Scout fake client. While it is in-game, the C++ extension reads its native player state through `IPlayerInfo` and forwards an immutable snapshot to Rust. The first successful bot tick after nav data is available also triggers the one-time-per-map navmesh copy and Rust graph build.

For Stage 4B, check the regular SourceMod log for:

- `Resolved TF2 TheNavAreas vector`
- `Copied TF2 navmesh for map generation ...: ... areas, ... walking connections.`

The latter confirms C++ extraction completed. The current live-tested map produced 1,200 areas and 5,273 walking connections, and two managed bots continued to receive Rust updates.

To query a route, use the bot's client index shown by `sm_rustbots_status` and supply a goal in TF2 world coordinates. For example:

    sm_rustbots_path 2 1200 800 64

The example coordinates are placeholders; choose a goal point on the current map. A successful response prints the resolved start/goal area IDs and the ordered route area IDs. Status 6 means the Rust graph is not cached for this map, 7 means the start or goal could not be snapped within 512 units, 8 means no route exists, 9 means the 8,192-expansion budget was reached, and 3 means the route exceeds the 512-area diagnostic output buffer.

The `path` command is diagnostic only. `sm_rustbots_navigation_v2` defaults to `1` (the Rust V2 portal follower); set it to `0` to restore the V1 fallback, or `1` to re-enable V2. V2 keeps the existing SourcePawn local hull-steering correction active. The V2 clearance-lane selector is not yet connected to live hull-sweep observations, so V2 is the preferred tested follower, but collision-aware portal-lane selection is not complete. To move a bot manually, assign a destination with `goto`; use `stop` to clear it. Enable `sm_rustbots_visualize_paths 1` to draw short-lived colored beams for up to four managed bots: green for walking, orange for jump-ups, blue for drops and white for the final goal leg. Enable `sm_rustbots_debug 1` to print one line per second with Rust's movement action, applied command, real velocity and measured displacement. Set it back to `0` to disable visualization. This is a read-only A* route preview; the private per-bot stuck-recovery blacklist is not currently exposed to the visualizer. To enable basic control-point seeking, run `sm_rustbots_capture_point 1`; set it to `0` to disable it. The ConVar defaults to `0`. Each bot moves toward the nearest unlocked `team_control_point` and stays there; this is intended first for single-point KOTH maps, not strategic multi-point selection. The goal is chosen automatically, so no `goto` command is needed. Manual `goto` and `stop` override objective seeking for that bot until the ConVar is toggled off and back on. While objective seeking is active, automatic random wandering is paused. To enable automatic random wandering instead, run `sm_rustbots_wander 1`; use `sm_rustbots_wander 0` to disable automatic retargeting. Wander selects only graph-reachable nav-area centres, uses the preferred 384–4096-unit distance band when possible, and retargets on arrival or after 12 seconds without horizontal movement. Manual `goto` and `stop` override auto-wander for the affected bot until the ConVar is toggled off and back on. Local collision-aware steering is enabled by default; `sm_rustbots_local_avoidance 0` disables the 64-unit hull sweeps for direct comparison, and `sm_rustbots_local_avoidance 1` restores them. The current locomotion pass supports ordinary walking, navmesh-hinted single jumps and local collision-aware steering, with one grounded jump retry before bidirectional blocked-portal avoidance and A* rerouting. It still does not climb ladders, crouch or use Scout double-jump. The remove command kicks only bots created by this plugin. Plugin unload and map end also clean up project-owned bots.

## Migration principles

1. Keep the existing spawn-bots repository intact as a reference.
2. Port verified behavior deliberately; do not mechanically translate the old SourcePawn files.
3. Keep engine-owned objects and calls on the C++ main thread.
4. Give Rust immutable snapshots and return compact action buffers.
5. Cache map/navmesh data by map generation; never query the engine once per A* node.
6. Make pathfinding budgetable/resumable so a single search cannot monopolize a server frame.
7. Preserve behavior behind tests and live-server verification; source code alone is not evidence of working gameplay.

## Status

| Milestone | Status |
|---|---|
| Separate repository and architecture | Complete |
| Versioned C ABI | Implemented and checked |
| Rust core lifecycle and frame contract | Implemented; CI tests pass |
| C++ context bridge and ABI layout checks | CI and local compilation pass |
| Linked C++/Rust ABI smoke test | Windows and Linux CI pass |
| SourceMod extension bootstrap | Runtime verified in TF2 listen server |
| Fake-client lifecycle and neutral command pipeline | Live-tested: create, register, update and remove |
| Native player-state extraction through TF2 IPlayerInfo | Live-tested in TF2 listen server: native snapshots reach Rust and successful update counts increase |
| Rust nav graph validation and bounded A* | Implemented; unit tests pass on Windows and Linux |
| Native TF2 navmesh extraction and extension build | Windows and Linux CI compile/link pass; live-tested: 1,200 areas and 5,273 walking connections copied |
| Live navmesh graph acceptance in Rust | Live-tested: two managed bots continued receiving updates after graph ingestion |
| Rust nearest-area snapping and route-query FFI | Implemented; Rust unit tests and linked C++/Rust smoke test cover successful routes, snap failures, and expansion limits |
| SourceMod read-only route diagnostic command | Live-tested: route from area 2 to area 162 over 34 areas |
| Rust portal-based per-bot route following | Implemented; unit tests cover movement output, route progression, corridor funneling and stop behavior |
| Waypoint-progress stuck detection, fast jump-first recovery and bidirectional portal rerouting | Implemented in 0.13.0; one grounded jump then A* fallback, with shorter 0.45-second stuck interval |
| SourcePawn movement action application and goto/stop commands | Live-tested: ordinary walking and stuck rerouting |
| Grounded single-jump traversal for jump-marked areas and upward navmesh edge discontinuities | Implemented in 0.9.0; Rust and ABI smoke tests added; live test pending |
| Random reachable navmesh goal selection | Implemented in Rust/C++ with Rust tests and linked ABI smoke coverage |
| Automatic random navmesh wandering | Implemented in SourcePawn as opt-in `sm_rustbots_wander`; local plugin compilation and live TF2 verification pending |
| Curved-corridor steering and stair route stability | Implemented in 0.13.0; funnel, stacked-floor, stair-anchor and vertical-portal regression tests pass on Windows and Linux CI; live Harvest verification pending |
| TF2 OBSTACLE / obstacle-top area handling | Implemented in 0.14.0; Rust regression tests added; Windows and Linux CI passed; live Harvest validation pending |
| TF2 NO_JUMP / STAIRS / AVOID / PRECISE area semantics | Extracted in 0.15.0; Rust route-cost and traversal tests pass on Windows and Linux CI; live map verification pending |
| Physical obstacle avoidance / trace-based steering | 0.16.0 filters team-gated spawn barriers and touch-openable doors, and never cancels forward movement when no local detour is found; SourcePawn compile and live validation pending |
| Direction-aware drop-down / jump-up traversal | 0.18.0 uses TF2's 72-unit maximum jump height and reproduces ComputePortal geometry; per-edge deltaZ diagnostics added; Windows/Linux CI passed; SourcePawn compile and live Harvest verification pending |
| Live route visualization | 0.19.0 adds `sm_rustbots_visualize_paths` with green walk, orange jump and blue drop beams; SourcePawn compile passes with 1.13.0.7344; live TF2 verification pending |
| Live movement diagnostics | 0.20.0 compares Rust commands with engine velocity/displacement; 0.21.0 adds explicit Rust zero-command reason codes; Windows/Linux CI validation pending |
| Final destination projection into resolved nav-area footprint | Implemented in 0.22.0; Rust regression tests added; Windows/Linux CI and live Harvest validation pending |
| Navigation V2 portal corridor and retryable recovery | Default follower on `navigation-v2` (`sm_rustbots_navigation_v2 1`); 74 Rust tests pass on Windows/Linux, native extension and ABI smoke build pass; live-tested on Harvest for balcony traversal, alternate routing through a doorway, recovery around a terrace handle and seven-bot movement to a shared destination; repeatability/crowding validation continues |
| Basic control-point seeking | Implemented as opt-in `sm_rustbots_capture_point` in SourcePawn; Windows CI SourcePawn compile passed in run #287; live KOTH/Harvest objective test pending |
| Multi-bot locomotion variation and steering smoothing | Stage 4R implemented; follow-up corner-control pass caps portal lane shift at 18 units, limits local correction to 30 degrees and reduces target lag; CI verification and live TF2 retest pending |
| Objective frontier selection | Planned: select currently capturable points first, then approach only the next locked point whose team prerequisites are already satisfied; do not skip earlier objectives |
| Scout double-jump, ladders and class-specific movement | Not implemented |
| Combat actions | Not started |

## Related project

- Legacy SourcePawn implementation: https://github.com/iyzee671/spawn-bots
- SourceMod extension development: https://wiki.alliedmods.net/Writing_extensions
- SourceMod SDK: https://github.com/alliedmodders/sourcemod
- TF2 HL2SDK: https://github.com/alliedmodders/hl2sdk
