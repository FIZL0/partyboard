# Changes to extern/musyx that upstream (AxioDL/musyx) doesn't have. As cmake/aurora_patches.cmake: the submodule stays
# at the upstream commit, each patch in cmake/patches/musyx is applied to its working tree at configure time and
# skipped when it is already in. A patch that does neither stops the configure.
#
# - 0001-snd3d-no-listener-pan (N125): CalcEmitter with no listener (msm removes it between overlays) left the pans
#   unwritten, and s3dHandle passed its uninitialized locals to SetFXParameters' clip127((1 +- pan) * 64.f), a float
#   -> u8 conversion of garbage (inf, NaN, 1e24: undefined). They are 0 now. Audio thread only, the voice's volume
#   is 0 there, and the game never reads it back (netplay's msm answers are stubbed, src/port/msm.c).
find_package(Git REQUIRED)
file(GLOB PB_MUSYX_PATCHES ${CMAKE_SOURCE_DIR}/cmake/patches/musyx/*.patch)
list(SORT PB_MUSYX_PATCHES)
# As aurora_patches.cmake: a reused worktree can keep extern/musyx on another commit (a submodule bump on another
# branch, git leaving a dirty submodule where it was). Go to the commit the superproject records, dropping the old
# patch results and the files the patches create, so these patches apply to its own tree (T6: a slot kept N153's
# musyx 15e2d06d and the Android build failed in synth.c).
execute_process(COMMAND ${GIT_EXECUTABLE} rev-parse HEAD:extern/musyx WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}
    OUTPUT_VARIABLE pb_musyx_want OUTPUT_STRIP_TRAILING_WHITESPACE RESULT_VARIABLE pb_musyx_want_result ERROR_QUIET)
execute_process(COMMAND ${GIT_EXECUTABLE} rev-parse HEAD WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/musyx
    OUTPUT_VARIABLE pb_musyx_have OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET)
if (pb_musyx_want_result EQUAL 0 AND NOT pb_musyx_want STREQUAL pb_musyx_have)
    message(STATUS "extern/musyx: at ${pb_musyx_have}, the superproject records ${pb_musyx_want}: checking it out")
    foreach (patch IN LISTS PB_MUSYX_PATCHES)
        file(STRINGS ${patch} news REGEX "^--- /dev/null")
        if (news)
            execute_process(COMMAND ${GIT_EXECUTABLE} apply --summary ${patch}
                WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/musyx OUTPUT_VARIABLE summary ERROR_QUIET)
            string(REGEX MATCHALL "create mode [0-9]+ [^\n]+" creates "${summary}")
            foreach (line IN LISTS creates)
                string(REGEX REPLACE "create mode [0-9]+ " "" path "${line}")
                file(REMOVE ${CMAKE_SOURCE_DIR}/extern/musyx/${path})
            endforeach ()
        endif ()
    endforeach ()
    execute_process(COMMAND ${GIT_EXECUTABLE} checkout -f -q ${pb_musyx_want}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/musyx RESULT_VARIABLE checkout_result ERROR_VARIABLE checkout_error)
    if (NOT checkout_result EQUAL 0)
        message(FATAL_ERROR "extern/musyx: can't check out ${pb_musyx_want}:\n${checkout_error}")
    endif ()
endif ()
foreach (patch IN LISTS PB_MUSYX_PATCHES)
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${patch})
    execute_process(COMMAND ${GIT_EXECUTABLE} apply --reverse --check ${patch}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/musyx RESULT_VARIABLE reverse OUTPUT_QUIET ERROR_QUIET)
    if (reverse EQUAL 0)
        continue()
    endif ()
    execute_process(COMMAND ${GIT_EXECUTABLE} apply ${patch}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/musyx RESULT_VARIABLE result ERROR_VARIABLE error)
    if (NOT result EQUAL 0)
        message(FATAL_ERROR "extern/musyx: ${patch} doesn't apply:\n${error}")
    endif ()
    message(STATUS "extern/musyx: applied ${patch}")
endforeach ()
