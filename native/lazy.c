// Finds the functions of the system when they are first called instead of all of them at every start. dyld searches some
// 40 libraries for each imported name, which for 100 names took as long as a page of text. Here a name is looked up in its
// own library only, and never if it is not used. Each stub is as long as the linker's: it jumps through a pointer that at
// first leads to `resolve` and then to the function itself, with all argument registers and the stack as the caller left
// them. Imported as usual: data, what `find` itself needs, `__error` (the search may change errno) and what the handler of
// a crash calls.
#if defined(__APPLE__) && defined(__aarch64__)
#include <dlfcn.h>
#include <stdlib.h>

// `name` starts with the letter of its library. Any other library that has the function will do as well.
__attribute__((used, visibility("hidden"))) void *typrst_lazy_find(const char *name) {
    static void *libraries[26];
    void **library = &libraries[*name - 'a'];
    if (!*library) {
        const char *path = 0;
        switch (*name) {
        case 'c': path = "/usr/lib/system/libsystem_c.dylib"; break;
        case 'd': path = "/usr/lib/system/libdyld.dylib"; break;
        case 'k': path = "/usr/lib/system/libsystem_kernel.dylib"; break;
        case 'l': path = "/usr/lib/system/libsystem_malloc.dylib"; break;
        case 'm': path = "/usr/lib/system/libsystem_m.dylib"; break;
        case 'p': path = "/usr/lib/system/libsystem_platform.dylib"; break;
        case 't': path = "/usr/lib/system/libsystem_pthread.dylib"; break;
        }
        if (path) *library = dlopen(path, RTLD_NOLOAD | RTLD_LAZY);
    }
    void *f = *library ? dlsym(*library, name + 1) : 0;
    if (!f) f = dlsym(RTLD_NEXT, name + 1);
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

#define LAZY(library, name)                                                                                             \
    __asm__(".cstring\n_typrst_lazy_name_" #name ": .asciz \"" #library #name "\"\n"                                    \
            ".text\n.p2align 2\n.private_extern _" #name "\n.globl _" #name "\n_" #name ":\n"                          \
            "  adrp x16, _typrst_lazy_at_" #name "@PAGE\n  ldr x17, [x16, _typrst_lazy_at_" #name "@PAGEOFF]\n  br x17\n" \
            "_typrst_lazy_first_" #name ":\n"                                                                          \
            "  adrp x16, _typrst_lazy_at_" #name "@PAGE\n  add x16, x16, _typrst_lazy_at_" #name "@PAGEOFF\n"           \
            "  adrp x17, _typrst_lazy_name_" #name "@PAGE\n  add x17, x17, _typrst_lazy_name_" #name "@PAGEOFF\n"      \
            "  b _typrst_lazy_resolve\n"                                                                                \
            ".data\n.p2align 3\n_typrst_lazy_at_" #name ": .quad _typrst_lazy_first_" #name "\n.text\n");

// The runtime
LAZY(p, bzero) LAZY(p, memchr) LAZY(p, memcmp) LAZY(p, memcpy) LAZY(p, memmove) LAZY(p, memset) LAZY(p, strlen)
LAZY(l, calloc) LAZY(l, free) LAZY(l, malloc) LAZY(l, posix_memalign) LAZY(l, realloc)
LAZY(c, _NSGetEnviron) LAZY(c, atexit) LAZY(c, clock_gettime) LAZY(c, clock_gettime_nsec_np) LAZY(c, getenv) LAZY(c, getpagesize)
LAZY(c, isatty) LAZY(c, signal) LAZY(c, sigaction) LAZY(c, sigaltstack) LAZY(k, sigprocmask)
LAZY(c, sysconf) LAZY(c, sysctl) LAZY(c, sysctlbyname) LAZY(k, getentropy) LAZY(k, getpid)
LAZY(k, getrlimit) LAZY(k, ioctl) LAZY(k, issetugid) LAZY(k, madvise) LAZY(k, mmap) LAZY(k, mprotect) LAZY(k, munmap)
// Threads
LAZY(t, pthread_atfork) LAZY(t, pthread_attr_destroy) LAZY(t, pthread_attr_init) LAZY(t, pthread_attr_setguardsize)
LAZY(t, pthread_attr_setstacksize) LAZY(t, pthread_create) LAZY(t, pthread_is_threaded_np) LAZY(t, pthread_join)
LAZY(t, pthread_key_create) LAZY(t, pthread_self) LAZY(t, pthread_setspecific) LAZY(t, pthread_detach)
LAZY(t, pthread_attr_set_qos_class_np) LAZY(t, sched_yield) LAZY(k, __ulock_wait) LAZY(k, __ulock_wake)
// Files
LAZY(k, close) LAZY(k, fcntl) LAZY(k, fstat) LAZY(k, fstatat) LAZY(k, linkat) LAZY(k, lstat) LAZY(k, mkdirat) LAZY(k, open)
LAZY(k, openat) LAZY(k, pread) LAZY(k, pwrite) LAZY(k, read) LAZY(k, readlink) LAZY(k, symlink) LAZY(k, utimensat)
LAZY(k, fchmod) LAZY(k, fclonefileat) LAZY(k, fsync) LAZY(k, ftruncate) LAZY(k, link) LAZY(k, mkdir) LAZY(k, rename)
LAZY(k, renameat) LAZY(k, rmdir) LAZY(k, unlink) LAZY(k, unlinkat) LAZY(k, __getdirentries64) LAZY(c, getcwd)
LAZY(c, realpath$DARWIN_EXTSN) LAZY(c, dprintf) LAZY(c, fflush)
// Numbers and time
LAZY(m, __sincos_stret) LAZY(m, __sincosf_stret) LAZY(m, acos) LAZY(m, acosf) LAZY(m, atan2) LAZY(m, atan2f) LAZY(m, cbrt)
LAZY(m, cos) LAZY(m, cosf) LAZY(m, fmod) LAZY(m, fmodf) LAZY(m, hypot) LAZY(m, log) LAZY(m, log10f) LAZY(m, log2) LAZY(m, logf)
LAZY(m, pow) LAZY(m, powf) LAZY(m, sinf) LAZY(m, tan) LAZY(m, tanf) LAZY(c, localtime_r) LAZY(c, nanosleep) LAZY(c, usleep)
// Child processes and signals
LAZY(k, dup2) LAZY(k, execve) LAZY(c, execvp) LAZY(k, setsid) LAZY(c, fork) LAZY(c, waitpid) LAZY(k, kill) LAZY(c, raise)
LAZY(k, getppid) LAZY(k, pipe) LAZY(c, posix_spawnp) LAZY(k, posix_spawn_file_actions_addchdir_np)
LAZY(k, posix_spawn_file_actions_adddup2) LAZY(k, posix_spawn_file_actions_addopen) LAZY(k, posix_spawn_file_actions_destroy)
LAZY(k, posix_spawn_file_actions_init) LAZY(k, posix_spawnattr_destroy) LAZY(k, posix_spawnattr_init)
LAZY(k, posix_spawnattr_setflags) LAZY(k, posix_spawnattr_setpgroup) LAZY(k, posix_spawnattr_setsigdefault)
LAZY(k, posix_spawnattr_setsigmask) LAZY(c, uname)
// The network
LAZY(k, accept) LAZY(k, bind) LAZY(k, connect) LAZY(k, listen) LAZY(k, socket) LAZY(c, send) LAZY(c, recv) LAZY(k, getsockname)
LAZY(k, getsockopt) LAZY(k, setsockopt) LAZY(k, kevent64) LAZY(k, kqueue) LAZY(k, poll) LAZY(s, getaddrinfo) LAZY(s, freeaddrinfo)
// Loaded images
LAZY(d, _NSGetExecutablePath) LAZY(d, _dyld_get_image_header) LAZY(d, _dyld_get_image_name) LAZY(d, _dyld_image_count)
#else
typedef int typrst_lazy_unused;
#endif
