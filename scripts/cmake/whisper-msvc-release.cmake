# Included by whisper.cpp's CMake build after `project()` (`CMAKE_PROJECT_INCLUDE` in
# `.cargo/config.toml`, which `whisper-rs-sys` forwards).
#
# With the Visual Studio generator, the `cmake` crate replaces CMake's `CMAKE_<LANG>_FLAGS_RELEASE`
# to choose /MD or /MT and drops every /O flag from it. Whisper then runs unoptimized and with
# assertions: a short sentence takes about a minute instead of a second or two. Put CMake's own
# release flags back; `scripts/package-windows.sh` checks for the cache entry.
if(MSVC)
    foreach(lang C CXX)
        if(NOT CMAKE_${lang}_FLAGS_RELEASE MATCHES "/O2")
            string(APPEND CMAKE_${lang}_FLAGS_RELEASE " /O2 /Ob2 /DNDEBUG")
        endif()
    endforeach()
    set(CRESO_WHISPER_RELEASE_FLAGS "${CMAKE_CXX_FLAGS_RELEASE}" CACHE STRING "" FORCE)
endif()
