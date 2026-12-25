// Runs typrst_body() on a thread with a large stack: evaluation and layout recurse deeper than the main thread's 8 MiB.
// The pages are reserved, not committed. Returns its exit code, or -1 if there is no such thread.
#include <pthread.h>
#include <stdint.h>

// The program exports the real one. This stands in where nothing does: the binaries of `blood test`.
__attribute__((weak)) int32_t typrst_body(void) { return -1; }

static void *body(void *arg) {
    return (void *)(intptr_t)typrst_body();
}

int32_t typrst_run(void) {
    pthread_attr_t attr;
    pthread_t thread;
    void *code;
    if (pthread_attr_init(&attr) || pthread_attr_setstacksize(&attr, (size_t)1 << 30)) return -1;
    if (pthread_create(&thread, &attr, body, 0)) return -1;
    return pthread_join(thread, &code) ? 1 : (int32_t)(intptr_t)code;
}
