# Changes to extern/aurora that upstream (encounter/aurora) doesn't have yet. The submodule stays at the
# upstream commit; each patch in cmake/patches/aurora is applied to its working tree at configure time
# and skipped when it is already in (applied before, or merged upstream after a submodule bump). A
# patch that does neither stops the configure: rebase it onto the new aurora or drop it.
#
# - 0009-osfastcast-through-s32 (N91, listed first so its note doesn't collide with later ones): OSf32tou8 & co.
#   convert through s32, so a value out of the small type's range wraps as on x86 on every platform (a direct
#   cast is undefined; wasm clamped a fade alpha's negatives to 0).
# - 0001-rmlui-code-input-type (N37): InputType::Code, a soft keyboard without autocorrect or
#   auto-capitalization, for the Online menu's Code and Relay URL fields.
# - (N152, aurora 51797212) 0002-gfx-depth-copy-formats, 0006-ostime-dst-offset and 0013-surface-sync-unlocked are
#   gone: upstream has every depth copy format, an OSTime that keeps daylight saving time, and surface waits outside
#   the SurfaceLock. gfx/common.cpp is split into modules (frame, recording, encoding); the others were rebased onto
#   them.
# - 0003-gfx-frame-capture (N60): aurora_capture_frame(path, delay_frames) saves the game frame (the EFB as
#   presented, before RmlUi/ImGui) to a PNG via a GPU readback, so tests get screenshots of hidden windows.
# - 0004-emscripten (N87): the browser build. Dawn is emdawnwebgpu (the browser's WebGPU), the surface SDL's
#   canvas, no render/pipeline threads and no pipeline cache, aurora_update() yields to the browser once per frame
#   (Asyncify), imgui's wgpu backend built in Dawn mode (cmake/AuroraDearImguiProvider.cmake), nod's single-threaded
#   disc reader. Everything is under EMSCRIPTEN / __EMSCRIPTEN__ but a size_t cast wasm32 needs.
# - 0005-gx-firefox-wgsl (N93): on Emscripten the GX shaders' vbuf/abuf helpers that take a ptr<storage> parameter
#   (Firefox's WGSL compiler, naga, has no unrestricted_pointer_parameters) are specialized per buffer before the
#   module is created. (Its array_start half is upstream: the immediates pack it as three vec4u.)
# - 0007-web-staging-writebuffer (N90): in the browser a frame is written to one buffer in the wasm heap and only the
#   bytes it used go to the staging buffer (queue.WriteBuffer), instead of mapping the whole ~61 MB staging buffer,
#   which emdawnwebgpu copies through the heap at every map and unmap (28 of 38 ms a frame in Chromium). Only under
#   __EMSCRIPTEN__.
# - 0010-app-lifecycle (N110): iOS/Android app events (WILL/DID_ENTER_BACKGROUND, DID_ENTER_FOREGROUND) mark the
#   window backgrounded as WINDOW_MINIMIZED/RESTORED did; aurora_can_present() (releases the surface when backgrounded)
#   for the game's hold; aurora_begin_frame_always() begins a frame that can't be shown and aurora_end_frame drops it
#   without a submit; aurora_end_frame with no frame begun drops the recorded GX instead of aborting ("No active frame
#   packet": the iOS crash on Control Center and the Local Network prompt).
# - 0011-gfx-negative-viewport (N105): a GX viewport with a negative width or height (m411 hides split-screen quarters
#   with one, under an empty scissor) reaches the render pass as the same rectangle with positive sides. The browser's
#   WebGPU rejected SetViewport(1284, 20, -20, 938) as a fatal validation error; desktop Dawn skips validation.
# - 0011-turbo-present-skip (N120): aurora_set_present_skip(bool): while set, a frame's texture uploads and palette
#   conversions are submitted but its vertex/uniform/index/storage copies, render passes and EFB copies aren't encoded
#   and nothing is presented; readbacks are still encoded so their callbacks run. In gfx/frame.cpp and
#   gfx/encoding.cpp (begin_frame/end_frame of aurora.cpp are 0003's and 0010's hunks). partyboard's --turbo shows
#   ~30 frames a second with it.
# - 0012-device-loss-recovery (N118): a lost Dawn device (driver reset, GPU fault) no longer FATALs. The lost callback
#   marks it and the next aurora_update makes a new device and every GPU object again: gfx::shutdown_for_device_loss
#   (gx keeps the loaded texture objects/TLUTs, texture_replacement its registrations), webgpu::release_device (keeps
#   the instance and the pipeline cache's store; shutdown is release_device + g_shuttingDown + the rest), imgui's wgpu
#   backend, RmlUi's textures (Rml::ReleaseTextures) and render interface targets, then initialize again. More than 3
#   losses in 10 s still FATAL. aurora_force_device_loss() (aurora/gfx.h, Dawn's ForceLoss) for tests. Its hunks keep
#   clear of the other patches' context (recover_device sits before shutdown(), the staging generation before
#   map_staging_buffer).
# - 0014-gfx-frame-capture-ui (N129): aurora_capture_frame_ui(path, delay_frames) (aurora/frame_capture_ui.h) saves
#   the frame as shown, RmlUi's render target (game image + RmlUi, no ImGui), to a PNG: 0003's capture is the EFB
#   before RmlUi, so overlays (the saving icon) never showed in tests. Encoded in end_frame's present callback when
#   RmlUi drew; while a capture waits RmlUi draws over the game's image (not as upstream's transparent overlay) so
#   its target holds the whole frame. New files plus a few lines in aurora.cpp, rmlui.cpp and aurora_gx.cmake.
# - 0015-mingw-dawn-instance-descriptor (N138): the MinGW build (windows-mingw preset) doesn't chain
#   dawn::native::DawnInstanceDescriptor into the instance descriptor. Dawn's DLL is the MSVC-built package, and GCC
#   puts the struct's first member in wgpu::ChainedStruct's tail padding where MSVC doesn't: Dawn read every field
#   8 bytes off (backendValidationLevel's 2 as the platform pointer, a crash in CreateInstance's adapter request).
#   One line after 0004's #endif in initialize(), under __MINGW32__.
# - 0018-web-gx-immediates-uniform (N152): the browser's WebGPU (emdawnwebgpu) has no immediates, which aurora's GX
#   draws use since 51797212 (DrawImmediateData: vertex start, matrix index, fog range, array starts). Under
#   __EMSCRIPTEN__ the same 64 bytes go to the uniform buffer per draw and are bound as group 3 (the WGSL
#   `var<immediate>` becomes a `var<uniform>`); desktop keeps immediates.
# - 0019-dvd-reads-on-the-caller (N152): aurora's DVD worker thread (since 51797212) is never started, so every
#   DVDReadAsync runs, callback included, before it returns, as before the bump. With the worker a load ended on a
#   frame that depended on thread timing: party.script hash logs differed run to run and from the old build (the
#   board started 3 frames later), which would split netplay peers.
# - 0020-vec-square-mag-no-fma (N152): PSVECSquareMag sums as before aurora f8573d3, which made it two fmaf (the
#   GameCube's rounding). Game logic takes the value (board, hsfanim, m433, m438 distance checks), so offline and
#   netplay results stay as before the bump. Plain float math under -ffp-contract=off is the same bits on every
#   platform; fmaf would lean on each libm's (MinGW's included).
# - 0021-card-region-from-disc (N152): since aurora a4397b9 the card's region (MemoryCardA.USA.raw, USA/Card A) comes
#   from CARDInit's game name, which must be a 4-char disc ID. Ours is "Party Board" (the name inside the card, where
#   every save lives), so no card opened: the game asked to continue without saving. The region comes from the disc's
#   ID again when the name is not 4 chars. Upstream partyboard's fix (148b46d2, CARDInit "GMPE"/"01") would move saves.
# - 0022-web-gx-fifo-inline (N152): aurora 51797212 processes GX commands on a fifo worker thread; the browser build has
#   no threads (its std::jthread throws at aurora_initialize), so there the commands run inline as each draw is published.
# - 0023-web-end-frame-no-yield (N152): aurora 51797212's end_frame work runs through a std::function (the render
#   worker's item, run inline on the web). 0004's process_events yields (emscripten_sleep), and Asyncify doesn't
#   instrument C++ indirect calls (tools/web_asyncify_list.py), so the first frame trapped. There it only polls events.
find_package(Git REQUIRED)
file(GLOB PB_AURORA_PATCHES ${CMAKE_SOURCE_DIR}/cmake/patches/aurora/*.patch)
list(SORT PB_AURORA_PATCHES)
# A checkout that pulled a submodule bump while extern/aurora held the old commit's patched tree (git leaves a dirty
# submodule where it was): go to the commit the superproject records, dropping the old patch results and the files
# the patches create, so this commit's patches apply to its own tree (N152's bump broke the merge gate this way).
execute_process(COMMAND ${GIT_EXECUTABLE} rev-parse HEAD:extern/aurora WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}
    OUTPUT_VARIABLE pb_aurora_want OUTPUT_STRIP_TRAILING_WHITESPACE RESULT_VARIABLE pb_want_result ERROR_QUIET)
execute_process(COMMAND ${GIT_EXECUTABLE} rev-parse HEAD WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/aurora
    OUTPUT_VARIABLE pb_aurora_have OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET)
if (pb_want_result EQUAL 0 AND NOT pb_aurora_want STREQUAL pb_aurora_have)
    message(STATUS "extern/aurora: at ${pb_aurora_have}, the superproject records ${pb_aurora_want}: checking it out")
    foreach (patch IN LISTS PB_AURORA_PATCHES)
        file(STRINGS ${patch} news REGEX "^--- /dev/null")
        if (news)
            execute_process(COMMAND ${GIT_EXECUTABLE} apply --summary ${patch}
                WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/aurora OUTPUT_VARIABLE summary ERROR_QUIET)
            string(REGEX MATCHALL "create mode [0-9]+ [^\n]+" creates "${summary}")
            foreach (line IN LISTS creates)
                string(REGEX REPLACE "create mode [0-9]+ " "" path "${line}")
                file(REMOVE ${CMAKE_SOURCE_DIR}/extern/aurora/${path})
            endforeach ()
        endif ()
    endforeach ()
    execute_process(COMMAND ${GIT_EXECUTABLE} checkout -f -q ${pb_aurora_want}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/aurora RESULT_VARIABLE checkout_result ERROR_VARIABLE checkout_error)
    if (NOT checkout_result EQUAL 0)
        message(FATAL_ERROR "extern/aurora: can't check out ${pb_aurora_want}:\n${checkout_error}")
    endif ()
endif ()
foreach (patch IN LISTS PB_AURORA_PATCHES)
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${patch})
    execute_process(COMMAND ${GIT_EXECUTABLE} apply --reverse --check ${patch}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/aurora RESULT_VARIABLE reverse OUTPUT_QUIET ERROR_QUIET)
    if (reverse EQUAL 0)
        continue()
    endif ()
    execute_process(COMMAND ${GIT_EXECUTABLE} apply ${patch}
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/extern/aurora RESULT_VARIABLE result ERROR_VARIABLE error)
    if (NOT result EQUAL 0)
        message(FATAL_ERROR "extern/aurora: ${patch} doesn't apply:\n${error}")
    endif ()
    message(STATUS "extern/aurora: applied ${patch}")
endforeach ()
