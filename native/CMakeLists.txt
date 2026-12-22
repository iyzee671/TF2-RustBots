cmake_minimum_required(VERSION 3.20)
project(tf2_rustbots_native LANGUAGES CXX)

set(REPO_ROOT "${CMAKE_CURRENT_LIST_DIR}/..")
set(SOURCEMOD_SDK "" CACHE PATH
    "Path to an AlliedModders SourceMod source checkout (with submodules)")

set(HL2SDK_TF2 "" CACHE PATH
    "Path to the AlliedModders HL2SDK TF2 checkout (tf2 branch)")

add_library(spawn_ai_native_bridge STATIC
    src/core_bridge.cpp
    src/abi_layout_check.cpp
)
target_include_directories(spawn_ai_native_bridge PUBLIC
    "${CMAKE_CURRENT_LIST_DIR}/include"
    "${REPO_ROOT}/abi"
)
target_compile_features(spawn_ai_native_bridge PUBLIC cxx_std_17)
set_target_properties(spawn_ai_native_bridge PROPERTIES
    POSITION_INDEPENDENT_CODE ON
)

if (MSVC)
    target_compile_options(spawn_ai_native_bridge PRIVATE /W4 /WX)
else()
    target_compile_options(spawn_ai_native_bridge PRIVATE -Wall -Wextra -Wpedantic -Werror)
endif()

# Rust is required for the linked smoke test and the SourceMod extension.
# Keep the C++ bridge/header target independently buildable on machines that
# have not installed rustup yet.
find_program(CARGO_EXECUTABLE cargo)
if (CARGO_EXECUTABLE)
    set(RUST_MANIFEST "${REPO_ROOT}/rust/Cargo.toml")
    set(RUST_TARGET_DIR "${REPO_ROOT}/rust/target")
    file(GLOB_RECURSE RUST_SOURCES CONFIGURE_DEPENDS "${REPO_ROOT}/rust/src/*.rs")

    if (MSVC)
        set(RUST_STATIC_LIBRARY "${RUST_TARGET_DIR}/release/spawn_ai_core.lib")
    else()
        set(RUST_STATIC_LIBRARY "${RUST_TARGET_DIR}/release/libspawn_ai_core.a")
    endif()

    add_custom_command(
        OUTPUT "${RUST_STATIC_LIBRARY}"
        COMMAND "${CMAKE_COMMAND}" -E env "CARGO_TARGET_DIR=${RUST_TARGET_DIR}"
                "${CARGO_EXECUTABLE}" build --manifest-path "${RUST_MANIFEST}" --release
        DEPENDS "${RUST_MANIFEST}" ${RUST_SOURCES}
        WORKING_DIRECTORY "${REPO_ROOT}"
        COMMENT "Building Rust AI core static library"
        VERBATIM
    )
    add_custom_target(spawn_ai_rust_build DEPENDS "${RUST_STATIC_LIBRARY}")

    add_executable(spawn_ai_abi_smoke src/abi_smoke.cpp)
    target_link_libraries(spawn_ai_abi_smoke PRIVATE
        spawn_ai_native_bridge
        "${RUST_STATIC_LIBRARY}"
    )
    add_dependencies(spawn_ai_abi_smoke spawn_ai_rust_build)

    if (MSVC)
        target_compile_options(spawn_ai_abi_smoke PRIVATE /W4 /WX)
        # Rust's Windows standard library uses WaitOnAddress and WakeByAddress*.
        target_link_libraries(spawn_ai_abi_smoke PRIVATE
            Synchronization
            advapi32 bcrypt ntdll userenv ws2_32
        )
    else()
        target_compile_options(spawn_ai_abi_smoke PRIVATE -Wall -Wextra -Wpedantic -Werror)
        if (APPLE)
            target_link_libraries(spawn_ai_abi_smoke PRIVATE pthread m)
        else()
            target_link_libraries(spawn_ai_abi_smoke PRIVATE dl pthread m rt util)
        endif()
    endif()

    enable_testing()
    add_test(NAME spawn_ai_abi_smoke COMMAND spawn_ai_abi_smoke)

    # The SourceMod extension is opt-in. The standalone ABI harness remains
    # usable without a full SourceMod source checkout.
    if (SOURCEMOD_SDK)
        get_filename_component(SOURCEMOD_SDK "${SOURCEMOD_SDK}" ABSOLUTE)

        set(SOURCEMOD_REQUIRED_FILES
            "${SOURCEMOD_SDK}/public/smsdk_ext.cpp"
            "${SOURCEMOD_SDK}/public/smsdk_ext.h"
            "${SOURCEMOD_SDK}/sourcepawn/include/sp_vm_api.h"
            "${SOURCEMOD_SDK}/public/amtl/amtl/am-string.h"
        )
        if (NOT HL2SDK_TF2)
            message(FATAL_ERROR
                "HL2SDK_TF2 is required for native TF2 player-state extraction. "
                "Set it to an AlliedModders hl2sdk checkout on the tf2 branch.")
        endif()
        get_filename_component(HL2SDK_TF2 "${HL2SDK_TF2}" ABSOLUTE)

        list(APPEND SOURCEMOD_REQUIRED_FILES
            "${HL2SDK_TF2}/public/game/server/iplayerinfo.h"
            "${HL2SDK_TF2}/public/mathlib/vector.h"
            "${HL2SDK_TF2}/game/server/nav_area.h"
            "${HL2SDK_TF2}/game/shared/tf/tf_shareddefs.h"
        )

        foreach(REQUIRED_FILE IN LISTS SOURCEMOD_REQUIRED_FILES)
            if (NOT EXISTS "${REQUIRED_FILE}")
                message(FATAL_ERROR
                    "Incomplete native SDK checkout: missing ${REQUIRED_FILE}. "
                    "Check both the SourceMod SDK and TF2 HL2SDK paths."
                )
            endif()
        endforeach()

        set(SOURCEMOD_EXTENSION_SOURCES
            "${SOURCEMOD_SDK}/public/smsdk_ext.cpp"
            "${REPO_ROOT}/sourcemod/native/extension.cpp"
        )
        if (UNIX AND NOT APPLE)
            list(APPEND SOURCEMOD_EXTENSION_SOURCES
                "${SOURCEMOD_SDK}/public/amtl/compat/stdcxx.cpp"
            )
        endif()

        add_library(tf2_rustbots_extension SHARED ${SOURCEMOD_EXTENSION_SOURCES})
        target_include_directories(tf2_rustbots_extension PRIVATE
            "${REPO_ROOT}/sourcemod/native"
            "${REPO_ROOT}/native/include"
            "${REPO_ROOT}/abi"
            "${SOURCEMOD_SDK}/public"
            "${SOURCEMOD_SDK}/public/extensions"
            "${SOURCEMOD_SDK}/sourcepawn/include"
            "${SOURCEMOD_SDK}/public/amtl"
            "${SOURCEMOD_SDK}/public/amtl/amtl"
            "${HL2SDK_TF2}/public"
            "${HL2SDK_TF2}/public/tier0"
            "${HL2SDK_TF2}/public/tier1"
            "${HL2SDK_TF2}/game/server"
            "${HL2SDK_TF2}/game/shared"
            "${HL2SDK_TF2}/game/shared/tf"
        )
        target_compile_features(tf2_rustbots_extension PRIVATE cxx_std_17)
        target_compile_definitions(tf2_rustbots_extension PRIVATE
            SOURCEMOD_BUILD
            HAVE_STDINT_H
            GAME_DLL
            TF_DLL
        )
        target_link_libraries(tf2_rustbots_extension PRIVATE
            spawn_ai_native_bridge
            "${RUST_STATIC_LIBRARY}"
        )
        add_dependencies(tf2_rustbots_extension spawn_ai_rust_build)

        set_target_properties(tf2_rustbots_extension PROPERTIES
            PREFIX ""
            OUTPUT_NAME "tf2_rustbots"
            CXX_VISIBILITY_PRESET hidden
            VISIBILITY_INLINES_HIDDEN ON
        )

        if (MSVC)
            # Mirror the TF2 SDK's 64-bit Windows compiler defines. In particular,
            # threadtools.h requires COMPILER_MSVC64 for its pause intrinsic.
            target_compile_definitions(tf2_rustbots_extension PRIVATE
                WIN32 _WINDOWS COMPILER_MSVC COMPILER_MSVC64 NOMINMAX
            )
            target_compile_options(tf2_rustbots_extension PRIVATE /W3)
            target_link_libraries(tf2_rustbots_extension PRIVATE
                Synchronization
                advapi32 bcrypt ntdll userenv ws2_32
            )
            set_target_properties(tf2_rustbots_extension PROPERTIES SUFFIX ".ext.dll")
        elseif (APPLE)
            target_compile_definitions(tf2_rustbots_extension PRIVATE OSX _OSX POSIX)
            target_link_libraries(tf2_rustbots_extension PRIVATE pthread m)
            set_target_properties(tf2_rustbots_extension PROPERTIES SUFFIX ".ext.dylib")
        else()
            # The TF2 SDK's platform headers use the legacy GNUC macro in addition
            # to compiler-provided __GNUC__.
            target_compile_definitions(tf2_rustbots_extension PRIVATE LINUX _LINUX POSIX GNUC)
            target_compile_options(tf2_rustbots_extension PRIVATE
                -fno-strict-aliasing
                -fvisibility=hidden
                -fvisibility-inlines-hidden
                -Wno-non-virtual-dtor
                -Wno-overloaded-virtual
            )
            target_link_options(tf2_rustbots_extension PRIVATE
                -static-libstdc++
                -static-libgcc
            )
            target_link_libraries(tf2_rustbots_extension PRIVATE
                dl pthread m rt util
            )
            set_target_properties(tf2_rustbots_extension PROPERTIES SUFFIX ".ext.so")
        endif()

        message(STATUS "SourceMod extension target enabled: tf2_rustbots_extension")
    else()
        message(STATUS
            "SOURCEMOD_SDK was not set: skipping the SourceMod extension target")
    endif()
else()
    if (SOURCEMOD_SDK)
        message(FATAL_ERROR
            "SOURCEMOD_SDK was provided, but cargo was not found. Install Rust stable first.")
    endif()
    message(WARNING
        "cargo was not found: building C++ bridge/layout checks only; Rust ABI smoke test is disabled")
endif()
