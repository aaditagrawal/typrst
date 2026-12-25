// Embeds data/assets.bin in a section of its own and tells Blood where it lives:
// the path of the image that contains it plus its file offset, so that the data can be
// mapped instead of copied.
#if defined(__linux__)
#define _GNU_SOURCE
#endif
#include <dlfcn.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#if defined(__linux__)
#include <link.h>
#include <unistd.h>
#define ASSET_SECTION ".typrst_assets"
#else
#include <mach-o/dyld.h>
#define ASSET_SECTION "__TEXT,__typrst"
// The header of the image this file is linked into.
extern const struct mach_header __dso_handle;
#endif

__attribute__((section(ASSET_SECTION), used, aligned(64)))
static const unsigned char blob[] = {
#embed "../data/assets.bin"
};

#if defined(__linux__)
static int find_phdr(struct dl_phdr_info *info, size_t size, void *data) {
    uint64_t *out = data;
    uintptr_t at = (uintptr_t)blob;
    for (int i = 0; i < info->dlpi_phnum; i++) {
        const ElfW(Phdr) *ph = &info->dlpi_phdr[i];
        uintptr_t lo = info->dlpi_addr + ph->p_vaddr;
        if (ph->p_type == PT_LOAD && at >= lo && at < lo + ph->p_filesz) {
            out[0] = ph->p_offset + (at - lo);
            out[1] = info->dlpi_name != NULL && info->dlpi_name[0] != 0;
            return 1;
        }
    }
    return 0;
}
#endif

// Writes the image path to `path` and the file offset of the blob to `out[0]`. Returns the
// path length or 0 if the image cannot be determined.
uint64_t typrst_assets_locate(uint8_t *path, size_t cap, uint64_t *out, size_t outs) {
    if (outs < 1) return 0;
#if defined(__linux__)
    uint64_t found[2] = {0, 0};
    if (!dl_iterate_phdr(find_phdr, found)) return 0;
    out[0] = found[0];
    if (!found[1]) {
        ssize_t n = readlink("/proc/self/exe", (char *)path, cap);
        return n > 0 && (size_t)n < cap ? (uint64_t)n : 0;
    }
#endif
    const char *name = NULL;
#if defined(__linux__)
    Dl_info info;
    if (dladdr(blob, &info)) name = info.dli_fname;
#else
    // Not dladdr: it also looks for the nearest symbol, which is slow with many of them.
    for (uint32_t i = 0; i < _dyld_image_count() && !name; i++)
        if ((const void *)_dyld_get_image_header(i) == (const void *)&__dso_handle) name = _dyld_get_image_name(i);
    out[0] = (uint64_t)((uintptr_t)blob - (uintptr_t)&__dso_handle);
#endif
    if (name == NULL) return 0;
    size_t len = strlen(name);
    if (len == 0 || len > cap) return 0;
    memcpy(path, name, len);
    return len;
}

// Copies `len` bytes starting at `from`; returns the number of bytes copied.
uint64_t typrst_assets_copy(uint64_t from, uint8_t *dst, size_t len) {
    if (from > sizeof blob || len > sizeof blob - from) return 0;
    memcpy(dst, blob + from, len);
    return len;
}
