// Records which functions of CresoEdit run, in the order of their first use.
// scripts/record-function-order.py builds it and loads it with LD_PRELOAD. x86-64 Linux only.
//
// Every function starts with a breakpoint. The first call hits it, notes the function, and puts
// the original byte back, so each function costs one signal and then runs as always.
//
// CRESO_TRACE_FUNCTIONS: the function addresses in the file, sorted, as 32-bit numbers.
// CRESO_TRACE_OUT: where to write, followed by the role and number of the process
// (".editor.0", ".manager.1", ...): the chat manager is the same program. One count, then the addresses that ran (32-bit each). The
// file is mapped, so it is complete even when the program is killed.
// CRESO_TRACE_PROGRAM: the program to trace. Any other process that loads this does nothing.

#define _GNU_SOURCE
#include <fcntl.h>
#include <limits.h>
#include <link.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <ucontext.h>
#include <unistd.h>

#define BREAKPOINT 0xCC
#define MOST_PROCESSES 16

static uintptr_t base;
static const uint32_t *functions;
static size_t count;
static uint8_t *first_bytes;
static atomic_uint *used;
static uint32_t *order;

static void fail(const char *what) {
    perror(what);
    _exit(1);
}

static int find_base(struct dl_phdr_info *info, size_t size, void *data) {
    (void)size, (void)data;
    base = info->dlpi_addr; // The program comes first.
    return 1;
}

static void on_breakpoint(int number, siginfo_t *info, void *context) {
    (void)number, (void)info;
    greg_t *registers = ((ucontext_t *)context)->uc_mcontext.gregs;
    uintptr_t address = (uintptr_t)registers[REG_RIP] - 1;
    uintptr_t offset = address - base;
    size_t low = 0, high = count;
    while (low < high) {
        size_t middle = (low + high) / 2;
        if (functions[middle] < offset) low = middle + 1;
        else high = middle;
    }
    if (low == count || functions[low] != offset) {
        signal(SIGTRAP, SIG_DFL); // Not ours.
        return;
    }
    uint8_t expected = BREAKPOINT;
    // Another thread may have been first.
    if (atomic_compare_exchange_strong((_Atomic uint8_t *)address, &expected, first_bytes[low]))
        order[atomic_fetch_add(used, 1)] = (uint32_t)offset;
    registers[REG_RIP] = (greg_t)address;
}

__attribute__((constructor)) static void start(int argc, char **argv) {
    const char *program = getenv("CRESO_TRACE_PROGRAM"), *list = getenv("CRESO_TRACE_FUNCTIONS"),
               *out = getenv("CRESO_TRACE_OUT");
    char self[PATH_MAX];
    ssize_t length = readlink("/proc/self/exe", self, sizeof self - 1);
    if (!program || !list || !out || length < 0) return;
    self[length] = 0;
    if (strcmp(self, program)) return;
    // Every process of the program has a file of its own.
    int file = -1;
    const char *role = argc > 1 && !strcmp(argv[1], "--chat-manager") ? "manager" : "editor";
    for (int number = 0; file < 0 && number < MOST_PROCESSES; number++) {
        char own[PATH_MAX];
        if (snprintf(own, sizeof own, "%s.%s.%d", out, role, number) >= (int)sizeof own) return;
        file = open(own, O_RDWR | O_CREAT | O_EXCL, 0600);
    }
    if (file < 0) return;

    int input = open(list, O_RDONLY);
    struct stat info;
    if (input < 0 || fstat(input, &info) || info.st_size < 4) fail(list);
    count = (size_t)info.st_size / 4;
    functions = mmap(NULL, count * 4, PROT_READ, MAP_PRIVATE, input, 0);
    first_bytes = malloc(count);
    if (functions == MAP_FAILED || !first_bytes) fail(list);
    size_t bytes = (count + 1) * 4;
    if (ftruncate(file, (off_t)bytes)) fail(out);
    used = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    if (used == MAP_FAILED) fail(out);
    order = (uint32_t *)used + 1;

    dl_iterate_phdr(find_base, NULL);
    struct sigaction action = {.sa_sigaction = on_breakpoint,
                               .sa_flags = SA_SIGINFO | SA_NODEFER | SA_RESTART};
    if (sigaction(SIGTRAP, &action, NULL)) fail("sigaction");
    uintptr_t page = (uintptr_t)sysconf(_SC_PAGESIZE);
    uintptr_t begin = (base + functions[0]) & ~(page - 1);
    uintptr_t end = base + functions[count - 1] + 1;
    if (mprotect((void *)begin, end - begin, PROT_READ | PROT_WRITE | PROT_EXEC)) fail("mprotect");
    for (size_t i = 0; i < count; i++) {
        volatile uint8_t *code = (volatile uint8_t *)(base + functions[i]);
        first_bytes[i] = *code;
        *code = BREAKPOINT;
    }
}
