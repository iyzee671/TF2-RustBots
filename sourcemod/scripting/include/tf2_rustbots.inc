#if defined _tf2_rustbots_included
    #endinput
#endif
#define _tf2_rustbots_included

public Extension __ext_tf2_rustbots =
{
    name = "TF2-RustBots",
    file = "tf2_rustbots.ext",
    autoload = 1,
    required = 1,
};

/**
 * Returns whether the native Rust AI context was initialized successfully.
 *
 * The current core is a neutral stub and does not control any players yet.
 */
native bool TF2RustBots_IsCoreReady();

/**
 * Returns the C ABI version reported by the loaded Rust core.
 */
native int TF2RustBots_GetAbiVersion();
