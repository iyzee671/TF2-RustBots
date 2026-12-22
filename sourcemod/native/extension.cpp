#include "extension.h"

#include <cstdio>

namespace {

cell_t Native_IsCoreReady(SourcePawn::IPluginContext *, const cell_t *) {
    return g_TF2RustBots.IsCoreReady() ? 1 : 0;
}

cell_t Native_GetAbiVersion(SourcePawn::IPluginContext *, const cell_t *) {
    return static_cast<cell_t>(spawn_ai_get_abi_version());
}

const sp_nativeinfo_t g_Natives[] = {
    {"TF2RustBots_IsCoreReady", Native_IsCoreReady},
    {"TF2RustBots_GetAbiVersion", Native_GetAbiVersion},
    {nullptr, nullptr},
};

void SetExtensionError(char *error, const size_t maxlength, const char *message) {
    if (error == nullptr || maxlength == 0) {
        return;
    }

    std::snprintf(error, maxlength, "%s", message);
    error[maxlength - 1] = '\0';
}

} // namespace

TF2RustBotsExtension g_TF2RustBots;
SMEXT_LINK(&g_TF2RustBots);

bool TF2RustBotsExtension::SDK_OnLoad(
    char *error,
    const size_t maxlength,
    const bool /*late*/) {
    if (!core_.Initialize()) {
        SetExtensionError(
            error,
            maxlength,
            "TF2-RustBots could not initialize the Rust AI core or its ABI version did not match.");
        return false;
    }

    smutils->LogMessage(
        myself,
        "Rust AI core initialized successfully (ABI version %u).",
        static_cast<unsigned>(spawn_ai_get_abi_version()));
    return true;
}

void TF2RustBotsExtension::SDK_OnAllLoaded() {
    sharesys->AddNatives(myself, g_Natives);
    smutils->LogMessage(myself, "Registered SourcePawn status natives.");
}

void TF2RustBotsExtension::SDK_OnUnload() {
    core_.Shutdown();
    smutils->LogMessage(myself, "Rust AI core shut down.");
}

bool TF2RustBotsExtension::QueryRunning(char *error, const size_t maxlength) {
    if (core_.IsReady()) {
        return true;
    }

    SetExtensionError(error, maxlength, "TF2-RustBots Rust AI core is not initialized.");
    return false;
}
