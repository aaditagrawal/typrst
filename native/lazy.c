// Finds rarely used functions of the system when they are first called instead of at every start. dyld searches some 40
// libraries for each imported name; for the names below that would be a tenth of the time a one-page document takes.
// They serve watch, packages, the font cache and child processes. Each stub jumps through a pointer that at first leads to
// `resolve` and then to the function itself, with all argument registers and the stack as the caller left them.
#if defined(__APPLE__) && defined(__aarch64__)
#include <dlfcn.h>
#include <stdlib.h>

__attribute__((used, visibility("hidden"))) void *typrst_lazy_find(const char *name) {
    void *f = dlsym(RTLD_NEXT, name);
    if (!f) abort();
    return f;
}

// x16 and x17 may be changed by any call.
__asm__(".text\n.p2align 2\n"
        "_typrst_lazy_resolve:\n" // x16: the stub's slot, x17: its name
        "  stp x29, x30, [sp, #-224]!\n  mov x29, sp\n"
        "  stp x0, x1, [sp, #16]\n  stp x2, x3, [sp, #32]\n  stp x4, x5, [sp, #48]\n  stp x6, x7, [sp, #64]\n"
        "  stp x8, x16, [sp, #80]\n  stp q0, q1, [sp, #96]\n  stp q2, q3, [sp, #128]\n  stp q4, q5, [sp, #160]\n  stp q6, q7, [sp, #192]\n"
        "  mov x0, x17\n  bl _typrst_lazy_find\n  mov x17, x0\n"
        "  ldp q6, q7, [sp, #192]\n  ldp q4, q5, [sp, #160]\n  ldp q2, q3, [sp, #128]\n  ldp q0, q1, [sp, #96]\n  ldp x8, x16, [sp, #80]\n"
        "  ldp x6, x7, [sp, #64]\n  ldp x4, x5, [sp, #48]\n  ldp x2, x3, [sp, #32]\n  ldp x0, x1, [sp, #16]\n"
        "  ldp x29, x30, [sp], #224\n  str x17, [x16]\n  br x17\n");

#define LAZY(name)                                                                                                      \
    __asm__(".zerofill __DATA,__bss,_typrst_lazy_at_" #name ",8,3\n"                                                    \
            ".cstring\n_typrst_lazy_name_" #name ": .asciz \"" #name "\"\n"                                             \
            ".text\n.p2align 2\n.private_extern _" #name "\n.globl _" #name "\n_" #name ":\n"                          \
            "  adrp x16, _typrst_lazy_at_" #name "@PAGE\n  add x16, x16, _typrst_lazy_at_" #name "@PAGEOFF\n"           \
            "  ldr x17, [x16]\n  cbz x17, 1f\n  br x17\n"                                                              \
            "1: adrp x17, _typrst_lazy_name_" #name "@PAGE\n  add x17, x17, _typrst_lazy_name_" #name "@PAGEOFF\n"      \
            "  b _typrst_lazy_resolve\n");

LAZY(accept) LAZY(bind) LAZY(connect) LAZY(listen) LAZY(socket) LAZY(send) LAZY(recv) LAZY(getaddrinfo) LAZY(freeaddrinfo)
LAZY(getsockname) LAZY(getsockopt) LAZY(setsockopt) LAZY(kevent64) LAZY(kqueue) LAZY(poll) LAZY(pipe)
LAZY(fork) LAZY(waitpid) LAZY(kill) LAZY(raise) LAZY(getppid) LAZY(posix_spawnp)
LAZY(posix_spawn_file_actions_addchdir_np) LAZY(posix_spawn_file_actions_adddup2) LAZY(posix_spawn_file_actions_addopen)
LAZY(posix_spawn_file_actions_destroy) LAZY(posix_spawn_file_actions_init) LAZY(posix_spawnattr_destroy) LAZY(posix_spawnattr_init)
LAZY(posix_spawnattr_setflags) LAZY(posix_spawnattr_setpgroup) LAZY(posix_spawnattr_setsigdefault) LAZY(posix_spawnattr_setsigmask)
LAZY(dlopen) LAZY(dprintf) LAZY(fflush) LAZY(fchmod) LAZY(fclonefileat) LAZY(fsync) LAZY(ftruncate) LAZY(link) LAZY(mkdir) LAZY(rename)
LAZY(renameat) LAZY(rmdir) LAZY(unlink) LAZY(unlinkat) LAZY(nanosleep) LAZY(usleep) LAZY(sched_yield) LAZY(uname)
LAZY(pthread_detach) LAZY(pthread_attr_set_qos_class_np) LAZY(__getdirentries64)
#else
typedef int typrst_lazy_unused;
#endif
