# Added to the build of the voice by scripts/build-voice.sh, so that both programs use the same ggml
# libraries, compiled with the same definitions. Needs WHISPER_SOURCE_DIR.
# whisper.cpp asks for an old CMake, which ignores CMAKE_MSVC_RUNTIME_LIBRARY without this.
set(CMAKE_POLICY_DEFAULT_CMP0091 NEW)
set(WHISPER_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
add_subdirectory("${WHISPER_SOURCE_DIR}" whisper EXCLUDE_FROM_ALL)
add_executable(cresoedit-whisper main.cpp)
target_compile_features(cresoedit-whisper PRIVATE cxx_std_17)
target_compile_options(cresoedit-whisper PRIVATE -Wall -Wextra)
target_link_libraries(cresoedit-whisper PRIVATE whisper ggml ggml-base)
