#ifndef TF2_RUSTBOTS_SMSDK_CONFIG_H
#define TF2_RUSTBOTS_SMSDK_CONFIG_H

#define SMEXT_CONF_NAME "TF2-RustBots"
#define SMEXT_CONF_DESCRIPTION "Native C++/Rust player-bot framework for TF2"
#define SMEXT_CONF_VERSION "0.22.0"
#define SMEXT_CONF_AUTHOR "iyzee671"
#define SMEXT_CONF_URL "https://github.com/iyzee671/TF2-RustBots"
#define SMEXT_CONF_LOGTAG "TF2-RustBots"
#define SMEXT_CONF_LICENSE "Unspecified"
#define SMEXT_CONF_DATESTRING __DATE__

#define SMEXT_LINK(name) SDKExtension *g_pExtensionIface = name

// The extension validates fake clients and observes their connection lifecycle
// through SourceMod's stable player-manager interface.
#define SMEXT_ENABLE_PLAYERHELPERS
#define SMEXT_ENABLE_GAMECONF

#endif // TF2_RUSTBOTS_SMSDK_CONFIG_H
