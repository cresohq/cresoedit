// Smart Connect for the iPhone app: what src/c_calls.rs offers. Computers and streams are numbers.
//
// A problem is 0 when the call worked, CRESO_SMART_NOT_PAIRED when the computer removed this phone, and
// CRESO_SMART_FAILED for everything else. Texts are UTF-8. A text that comes back belongs to the caller, who gives it to
// creso_smart_free. What waits for the network blocks its thread; creso_smart_end and creso_smart_release wake it.
#ifndef CRESO_SMART_H
#define CRESO_SMART_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define CRESO_SMART_FAILED 1
#define CRESO_SMART_NOT_PAIRED 2
#define CRESO_SMART_AT_END (-1)
#define CRESO_SMART_TIMED_OUT (-2)

void creso_smart_free(char *text);

// Waits. JSON: access, computer, host_id, and connects, or problem. client_id may be empty.
char *creso_smart_pair(const char *invitation, const char *label, const char *client_id, int32_t *problem);
// NULL when it is no invitation.
char *creso_smart_relay_of(const char *invitation, int32_t *problem);
// Waits.
bool creso_smart_sign_out(const char *access, int32_t *problem);

int64_t creso_smart_open(const char *access, int32_t *problem);
// Waits for the next change, as JSON: path and relay, or access. NULL after creso_smart_release.
char *creso_smart_next_event(int64_t computer, int32_t *problem);
// lan, tailscale, direct, or internet for an IP address, NULL for anything else.
char *creso_smart_path_to(const char *address, int32_t *problem);
void creso_smart_use_only_relay(int64_t computer, bool only_relay, int32_t *problem);
void creso_smart_network_changed(int64_t computer, int32_t *problem);
// Ends the connection when nobody uses it. Does not wait.
void creso_smart_close_unused(int64_t computer, int32_t *problem);
void creso_smart_release(int64_t computer, int32_t *problem);

// A stream that is not connected yet, so that creso_smart_end can interrupt creso_smart_connect.
int64_t creso_smart_stream(int64_t computer, int32_t *problem);
// Waits.
void creso_smart_connect(int64_t stream, int32_t *problem);
// Waits for at most within_ms, or for ever with 0. How many bytes came, CRESO_SMART_AT_END, or CRESO_SMART_TIMED_OUT.
int32_t creso_smart_read(int64_t stream, uint8_t *into, size_t length, uint32_t within_ms, int32_t *problem);
// Waits until everything is on its way.
void creso_smart_write(int64_t stream, const uint8_t *from, size_t length, int32_t *problem);
void creso_smart_end(int64_t stream);

#endif
