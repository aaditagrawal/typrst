// File calls for names that are not UTF-8. Every name ends with a zero byte that counts in its length.
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int bad_name(const char *s, size_t len) { return len == 0 || strlen(s) != len - 1; }

// 0 or the error number
int32_t typrst_symlink(const char *to, size_t to_len, const char *at, size_t at_len) {
    if (bad_name(to, to_len) || bad_name(at, at_len)) return EINVAL;
    return symlink(to, at) ? errno : 0;
}

// Sets both times of a file or of a link itself, in seconds.
int32_t typrst_link_times(const char *at, size_t len, int64_t seconds) {
    if (bad_name(at, len)) return EINVAL;
    struct timespec both[2] = {{.tv_sec = seconds}, {.tv_sec = seconds}};
    return utimensat(AT_FDCWD, at, both, AT_SYMLINK_NOFOLLOW) ? errno : 0;
}

// The length of the path without links, or the negative error number.
int64_t typrst_real_path(const char *path, size_t len, char *out, size_t room) {
    if (bad_name(path, len)) return -EINVAL;
    char *real = realpath(path, 0);
    if (!real) return -(int64_t)errno;
    size_t n = strlen(real);
    if (n <= room) memcpy(out, real, n);
    free(real);
    return n <= room ? (int64_t)n : -ENAMETOOLONG;
}
