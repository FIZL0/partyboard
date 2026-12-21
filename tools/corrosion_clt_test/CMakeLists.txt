# Configure-only check for cmake/corrosion_macos_sdk.cmake (run by tools/corrosion_clt_test.sh).
# Imports a one-file crate with the Corrosion version nod pins, for a macOS Rust target, and links a
# shared library to it, as libdol.dylib links nod. Without the fix the generated link line carries
# -L/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib (the B1 macOS CI failure).
cmake_minimum_required(VERSION 3.25)
project(corrosion_clt_test C)

include(FetchContent)
FetchContent_Declare(Corrosion
        GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
        GIT_TAG v0.6.1)
FetchContent_MakeAvailable(Corrosion)
corrosion_import_crate(MANIFEST_PATH ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml)

option(PB_APPLY_FIX "Include cmake/corrosion_macos_sdk.cmake" ON)
if (PB_APPLY_FIX)
    include(${CMAKE_CURRENT_SOURCE_DIR}/../../cmake/corrosion_macos_sdk.cmake)
endif ()

add_library(probe SHARED probe.c)
target_link_libraries(probe PRIVATE nod)
