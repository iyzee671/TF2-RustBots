#include <tf2_rustbots>

public void OnPluginStart()
{
    if (!TF2RustBots_IsCoreReady())
    {
        SetFailState("TF2-RustBots native core is not ready.");
    }

    PrintToServer(
        "[TF2-RustBots] Extension ready; Rust ABI version: %d",
        TF2RustBots_GetAbiVersion());
}
