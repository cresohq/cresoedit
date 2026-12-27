// cresoedit-whisper <model>: writes down speech on a graphics card, for CresoEdit only.
//
// It is a program of its own so that it shares the ggml libraries of the voice, and so that a crash
// of a graphics driver does not take the editor down. crates/creso-speech/src/gpu.rs talks to it
// over its input and output and has the other half of the protocol. It ends when its input closes.
//
// First answer:   ready <device>          or  none  (no graphics card) and the end
// Requests:       detect <language or -> <samples>\n<samples>
//                 write <language> <bytes of the prompt> <samples>\n<prompt><samples>
// Answers:        language <detected> <its probability> <probability of the named one>
//                 segments <count>\n  and for each  <no-speech probability> <bytes>\n<text>
//                 error
// Samples are 16 kHz mono, 16-bit little-endian.

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <thread>
#include <vector>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

#include "ggml-backend.h"
#include "whisper.h"

namespace {

constexpr int SAMPLE_RATE = 16000;
// Like crates/creso-speech/src/engine.rs.
constexpr int BEAM_SIZE = 5;
// An hour of sound. More is no request of CresoEdit.
constexpr size_t MOST_SAMPLES = size_t(SAMPLE_RATE) * 3600;
constexpr size_t MOST_PROMPT = 64 * 1024;
// A device that needs longer for a moment of silence is no faster than the processor.
constexpr auto SLOWEST = std::chrono::seconds(3);

// The place of the first graphics card among all graphics devices, as whisper.cpp counts them, or -1.
// Integrated graphics are left out: they are slower than the processor next to them.
int graphics_card(std::string & name) {
    int place = 0;
    for (size_t i = 0; i < ggml_backend_dev_count(); ++i) {
        ggml_backend_dev_t device = ggml_backend_dev_get(i);
        const auto type = ggml_backend_dev_type(device);
        if (type == GGML_BACKEND_DEVICE_TYPE_GPU) {
            name = ggml_backend_dev_description(device);
            return place;
        }
        if (type == GGML_BACKEND_DEVICE_TYPE_IGPU) {
            ++place;
        }
    }
    return -1;
}

int threads() {
    return std::clamp(int(std::thread::hardware_concurrency()), 2, 8);
}

bool write_down(whisper_context * context, const std::vector<float> & audio, const char * language, const char * prompt) {
    auto params = whisper_full_default_params(WHISPER_SAMPLING_BEAM_SEARCH);
    params.beam_search.beam_size = BEAM_SIZE;
    params.n_threads        = threads();
    params.language         = language;
    params.initial_prompt   = prompt;
    params.no_context       = true;
    params.suppress_blank   = true;
    params.suppress_nst     = true;
    params.print_special    = false;
    params.print_progress   = false;
    params.print_realtime   = false;
    params.print_timestamps = false;
    return whisper_full(context, params, audio.data(), int(audio.size())) == 0;
}

// Prepares the graphics card, which can take seconds the first time, and tells whether it is fast.
bool warm_up(whisper_context * context) {
    const std::vector<float> silence(SAMPLE_RATE * 2, 0.0f);
    if (!write_down(context, silence, "en", "")) {
        return false;
    }
    const auto started = std::chrono::steady_clock::now();
    return write_down(context, silence, "en", "") && std::chrono::steady_clock::now() - started < SLOWEST;
}

bool read_samples(size_t count, std::vector<float> & audio) {
    if (count == 0 || count > MOST_SAMPLES) {
        return false;
    }
    std::vector<int16_t> samples(count);
    if (fread(samples.data(), sizeof(int16_t), count, stdin) != count) {
        return false;
    }
    audio.resize(count);
    std::transform(samples.begin(), samples.end(), audio.begin(), [](int16_t sample) { return float(sample) / 32768.0f; });
    return true;
}

void detect(whisper_context * context, const char * named, const std::vector<float> & audio) {
    std::vector<float> probabilities(size_t(whisper_lang_max_id()) + 1, 0.0f);
    if (whisper_pcm_to_mel(context, audio.data(), int(audio.size()), threads()) != 0) {
        puts("error");
        return;
    }
    const int id = whisper_lang_auto_detect(context, 0, threads(), probabilities.data());
    if (id < 0) {
        puts("error");
        return;
    }
    const int other = whisper_lang_id(named);
    printf("language %s %f %f\n", whisper_lang_str(id), double(probabilities[size_t(id)]),
           other < 0 ? 0.0 : double(probabilities[size_t(other)]));
}

void show_segments(whisper_context * context) {
    const int count = whisper_full_n_segments(context);
    printf("segments %d\n", count);
    for (int i = 0; i < count; ++i) {
        const char * text = whisper_full_get_segment_text(context, i);
        const size_t bytes = strlen(text);
        printf("%f %zu\n", double(whisper_full_get_segment_no_speech_prob(context, i)), bytes);
        fwrite(text, 1, bytes, stdout);
    }
}

// Answers one request. Returns false for one that makes no sense, after which nothing else would.
bool answer(whisper_context * context, const char * request) {
    char language[16] = {};
    size_t prompt_bytes = 0;
    size_t count = 0;
    std::vector<float> audio;
    if (sscanf(request, "detect %15s %zu", language, &count) == 2) {
        if (!read_samples(count, audio)) {
            return false;
        }
        detect(context, language, audio);
        return true;
    }
    if (sscanf(request, "write %15s %zu %zu", language, &prompt_bytes, &count) != 3 || prompt_bytes > MOST_PROMPT) {
        return false;
    }
    std::string prompt(prompt_bytes, '\0');
    if (fread(prompt.data(), 1, prompt_bytes, stdin) != prompt_bytes || !read_samples(count, audio)) {
        return false;
    }
    if (whisper_lang_id(language) >= 0 && write_down(context, audio, language, prompt.c_str())) {
        show_segments(context);
    } else {
        puts("error");
    }
    return true;
}

} // namespace

int main(int argc, char ** argv) {
    if (argc != 2) {
        fputs("usage: cresoedit-whisper <model>\n", stderr);
        return 2;
    }
#ifdef _WIN32
    // Samples are bytes: without it, Windows changes line ends and stops at a Ctrl+Z among them.
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    whisper_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    ggml_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    ggml_backend_load_all();
    std::string device;
    auto params = whisper_context_default_params();
    params.gpu_device = graphics_card(device);
    if (params.gpu_device < 0) {
        puts("none");
        return 0;
    }
    whisper_context * context = whisper_init_from_file_with_params(argv[1], params);
    if (context == nullptr || !warm_up(context)) {
        return 1;
    }
    printf("ready %s\n", device.c_str());
    fflush(stdout);
    char request[128];
    while (fgets(request, sizeof(request), stdin) != nullptr) {
        if (!answer(context, request)) {
            return 1;
        }
        fflush(stdout);
    }
    whisper_free(context);
    return 0;
}
