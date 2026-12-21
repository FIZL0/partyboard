# Corrosion (pulled in by aurora's nod, extern/aurora/cmake/AuroraNodProvider.cmake) gives the
# Rust targets it imports on macOS a hard-coded
#   INTERFACE_LINK_DIRECTORIES /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib
# so every library linking nod (libdol.dylib, the game) gets `-L<that dir>` and an rpath to it.
# ld then resolves -lSystem/-lc/-lm/-lpthread/-lc++ from the Command Line Tools SDK instead of
# the -isysroot one (Xcode's). When the CLT SDK is newer than the Xcode linker (GitHub macOS image
# 20261021: CLT MacOSX27.0.sdk beside Xcode 26.6), its .tbd files name architectures the linker
# does not know ("arm64e.x1-macos") and the link fails with "tapi error: malformed file".
# The sysroot alone finds those libraries, so drop the CLT directory from the imported targets.
# A no-op on every other platform (the property is only set for macOS targets).
function(pb_drop_clt_link_dirs)
    foreach (_target IN LISTS ARGN)
        if (NOT TARGET ${_target})
            continue()
        endif ()
        get_target_property(_dirs ${_target} INTERFACE_LINK_DIRECTORIES)
        if (NOT _dirs)
            continue()
        endif ()
        set(_kept ${_dirs})
        list(FILTER _kept EXCLUDE REGEX "^/Library/Developer/CommandLineTools/SDKs/")
        if (NOT _kept STREQUAL _dirs)
            set_property(TARGET ${_target} PROPERTY INTERFACE_LINK_DIRECTORIES "${_kept}")
            message(STATUS "partyboard: dropped Command Line Tools SDK link dir from ${_target}")
        endif ()
    endforeach ()
endfunction()

# Corrosion names its imported targets <crate target>-static / <crate target>-shared; nod's is `nod`.
pb_drop_clt_link_dirs(nod-static nod-shared)
