// The system's log and signposts. Both are macros that put their text in a
// section of its own, so they are used from C, where Apple documents them.
#include <dispatch/dispatch.h>
#include <os/log.h>
#include <os/signpost.h>
#include <stdbool.h>

static os_log_t messages(void) {
    static os_log_t log;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ log = os_log_create("dev.secant", "ios"); });
    return log;
}

// Off, at the cost of one load, unless Instruments records it.
static os_log_t frames(void) {
    static os_log_t log;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ log = os_log_create("dev.secant", OS_LOG_CATEGORY_DYNAMIC_TRACING); });
    return log;
}

void secant_ios_say(const char *message) { os_log_error(messages(), "%{public}s", message); }

void secant_ios_frame_begin(void) { os_signpost_interval_begin(frames(), OS_SIGNPOST_ID_EXCLUSIVE, "Frame"); }
void secant_ios_frame_end(bool drawn) {
    os_signpost_interval_end(frames(), OS_SIGNPOST_ID_EXCLUSIVE, "Frame", "%{public}s", drawn ? "drawn" : "same as before");
}
void secant_ios_frame_skipped(void) { os_signpost_event_emit(frames(), OS_SIGNPOST_ID_EXCLUSIVE, "Skipped", "the GPU is behind"); }
void secant_ios_touch(double late) { os_signpost_event_emit(frames(), OS_SIGNPOST_ID_EXCLUSIVE, "Touch", "%.2f ms after the glass", late * 1000.0); }
