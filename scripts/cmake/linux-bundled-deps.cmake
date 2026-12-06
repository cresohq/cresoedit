# Loaded through CMAKE_TOOLCHAIN_FILE_<target> (see .cargo/config.toml) for every CMake-based
# dependency built for Linux. It is not a cross toolchain: it only pins options of bundled C/C++
# libraries so the result does not depend on which system packages happen to be installed.
#
# espeak-ng (built by `espeak-rs-sys` for Piper TTS) compiles in the system's sonic and pcaudio
# libraries when it finds them, but `espeak-rs-sys` emits no link flags for them, so linking
# fails with undefined `sonicCreateStream` / `audio_object_open` symbols. CresoEdit only uses
# espeak-ng for phonemes and plays audio itself, so both stay off.
set(USE_LIBSONIC OFF CACHE BOOL "espeak-ng: do not link libsonic" FORCE)
set(USE_LIBPCAUDIO OFF CACHE BOOL "espeak-ng: do not link pcaudiolib" FORCE)
