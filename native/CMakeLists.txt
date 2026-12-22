cmake_minimum_required(VERSION 3.20)
project(tf2_rustbots_native LANGUAGES CXX)

set(REPO_ROOT "${CMAKE_CURRENT_LIST_DIR}/..")

add_library(spawn_ai_native_bridge STATIC
    src/core_bridge.cpp
    src/abi_layout_check.cpp
)
target_include_directories(spawn_ai_native_bridge PUBLIC
    "${CMAKE_CURRENT_LIST_DIR}/include"
    "${REPO_ROOT}/abi"
)
target_compile_features(spawn_ai_native_bridge PUBLIC cxx_std_17)

if (MSVC)
    target_compile_options(spawn_ai_native_bridge PRIVATE /W4 /WX)
else()
    target_compile_options(spawn_ai_native_bridge PRIVATE -Wall -Wextra -Wpedantic -Werror)
endif()

# Rust is required for the linked smoke test. Keep the C++ bridge/header target
# independently buildable on machines that have not installed rustup yet.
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
        # Microsoft documents these imports in Synchronization.lib.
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
else()
    message(WARNING "cargo was not found: building C++ bridge/layout checks only; Rust ABI smoke test is disabled")
endif()
