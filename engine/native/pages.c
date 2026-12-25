// Pages are drawn by several processes at once. After layout nothing changes any more, so a copy of the process
// (copy on write) can draw pages and leave. A small piece of shared memory says which page is next and which are
// finished: some cores are several times slower than others, so nobody gets a fixed share.
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

typedef struct { _Atomic int64_t next; int64_t pages; _Atomic unsigned char done[]; } Board;
static Board *board;
static size_t board_size;
static pid_t children[8];
static int32_t started;

// How many processes are worth starting, 1 to 16.
int32_t typrst_share_cores(void) {
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n < 1 ? 1 : n > 16 ? 16 : (int32_t)n;
}

// Starts n - 1 copies for `pages` pages. Returns the number of the calling process: 0 is the original.
// Copying takes a while, so the copies help: 0 starts 1, both start one more, and so on.
int32_t typrst_share(int32_t n, int64_t pages) {
    if (n > 16) n = 16;
    started = 0;
    board_size = sizeof(Board) + (size_t)pages;
    board = mmap(0, board_size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0);
    if (board == MAP_FAILED) { board = 0; return 0; }
    board->pages = pages;
    int32_t me = 0;
    for (int32_t span = 1; span < n; span *= 2) {
        if (me + span >= n) continue;
        pid_t p = fork();
        if (p == 0) { me += span; started = 0; } else if (p > 0) children[started++] = p;
    }
    return me;
}

// The next page nobody draws yet, or -1.
int64_t typrst_share_next(void) {
    if (!board) return -1;
    int64_t k = atomic_fetch_add(&board->next, 1);
    return k < board->pages ? k : -1;
}

void typrst_share_done(int64_t k) { atomic_store(&board->done[k], 1); }

// Whether page `k` was finished. Only after typrst_share_join.
int32_t typrst_share_is_done(int64_t k) { return board && atomic_load(&board->done[k]); }

// Waits for the copies this process started, which wait for theirs.
void typrst_share_join(void) {
    for (int32_t i = 0; i < started; i++) { int status; waitpid(children[i], &status, 0); }
    started = 0;
}

// Ends a copy without running the exit handlers of the original.
void typrst_share_end(void) { typrst_share_join(); _exit(0); }

void typrst_share_free(void) { if (board) munmap(board, board_size); board = 0; }
