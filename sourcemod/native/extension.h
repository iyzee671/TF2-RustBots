#ifndef TF2_RUSTBOTS_EXTENSION_H
#define TF2_RUSTBOTS_EXTENSION_H

#include <smsdk_ext.h>

#include "spawn_ai/core_bridge.hpp"

class TF2RustBotsExtension final : public SDKExtension {
public:
    bool SDK_OnLoad(char *error, size_t maxlength, bool late) override;
    void SDK_OnUnload() override;
    void SDK_OnAllLoaded() override;
    bool QueryRunning(char *error, size_t maxlength) override;

    bool IsCoreReady() const noexcept {
        return core_.IsReady();
    }

private:
    spawn_ai::CoreBridge core_;
};

extern TF2RustBotsExtension g_TF2RustBots;

#endif // TF2_RUSTBOTS_EXTENSION_H
