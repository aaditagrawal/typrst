// Starts a program that outlives this one, like spawn_detached of the crate open: in a session of its own, without
// input and output, and nobody waits for it.
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

static void give_up(int to) {
    int32_t code = errno;
    ssize_t sent = write(to, &code, sizeof code);
    (void)sent;
    _exit(1);
}

// `args` holds the program and its arguments, a zero byte after each. 0, or the error number if it does not start.
int32_t typrst_detach(const char *args, size_t len) {
    size_t count = 0;
    for (size_t i = 0; i < len; i++) count += args[i] == 0;
    char **argv = calloc(count + 1, sizeof *argv);
    if (!argv) return ENOMEM;
    for (size_t i = 0, k = 0; i < len && k < count; k++) {
        argv[k] = (char *)args + i;
        while (args[i]) i++;
        i++;
    }
    int ends[2];
    if (pipe(ends)) { free(argv); return errno; }
    fcntl(ends[0], F_SETFD, FD_CLOEXEC);
    fcntl(ends[1], F_SETFD, FD_CLOEXEC);
    pid_t child = fork();
    if (child < 0) {
        int32_t code = errno;
        close(ends[0]); close(ends[1]); free(argv);
        return code;
    }
    if (child == 0) {
        // The pipe must not be one of the streams that are replaced.
        int to = fcntl(ends[1], F_DUPFD_CLOEXEC, 3);
        if (to < 0) give_up(ends[1]);
        int null = open("/dev/null", O_RDWR);
        if (null < 0) give_up(to);
        for (int fd = 0; fd < 3; fd++) if (dup2(null, fd) < 0) give_up(to);
        if (null > 2) close(null);
        sigset_t none;
        sigemptyset(&none);
        sigprocmask(SIG_SETMASK, &none, 0);
        signal(SIGPIPE, SIG_DFL);
        pid_t second = fork();
        if (second < 0) give_up(to);
        if (second > 0) _exit(0);
        if (setsid() < 0) give_up(to);
        execvp(argv[0], argv);
        give_up(to);
    }
    close(ends[1]);
    int32_t code = 0;
    ssize_t got;
    // The end of the pipe comes when the program runs.
    do got = read(ends[0], &code, sizeof code); while (got < 0 && errno == EINTR);
    if (got != (ssize_t)sizeof code) code = 0;
    close(ends[0]);
    int status;
    while (waitpid(child, &status, 0) < 0 && errno == EINTR) {}
    free(argv);
    return code;
}
