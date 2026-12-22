#include "spawn_ai.h"

#include <cstddef>
#include <type_traits>

static_assert(SPAWN_AI_ABI_VERSION == 3u, "Update ABI version deliberately");
static_assert(sizeof(SpawnAiVec3) == 12, "SpawnAiVec3 layout changed");
static_assert(sizeof(SpawnAiPlayerSnapshot) == 76, "Player snapshot layout changed");
static_assert(sizeof(SpawnAiNavAreaSnapshot) == 40, "Nav area layout changed");
static_assert(sizeof(SpawnAiNavConnectionSnapshot) == 32, "Nav connection layout changed");
static_assert(sizeof(SpawnAiBotInput) == 48, "Bot input layout changed");
static_assert(sizeof(SpawnAiAction) == 72, "Action layout changed");
static_assert(offsetof(SpawnAiAction, buttons_mask) == 16, "Action button mask offset changed");
static_assert(offsetof(SpawnAiAction, view_angles) == 52, "Action angle offset changed");
static_assert(offsetof(SpawnAiAction, movement_yaw) == 64, "Movement yaw offset changed");
static_assert(std::is_standard_layout<SpawnAiWorldSnapshot>::value,
              "World snapshot must remain standard-layout");
static_assert(std::is_trivial<SpawnAiWorldSnapshot>::value,
              "World snapshot must remain trivial");

// This translation unit intentionally has no engine or SourceMod dependency.
// The real adapter will include the same ABI header and populate these records.
