// SPDX-License-Identifier: MIT
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define DEFAULT_HID_ID "054C:00000DF2"

static const char *hidden_hid_id(void)
{
    const char *id = getenv("GYRO4U_HIDE_HID_ID");
    return id && *id ? id : DEFAULT_HID_ID;
}

/* Match the HID ID in the hidraw node's uevent; other paths are untouched. */
static int should_hide(const char *path)
{
    const char *base;
    char uevent[256];
    char buf[1024];
    FILE *file;
    size_t size;

    if (!path || strncmp(path, "/dev/hidraw", 11) != 0)
        return 0;

    base = strrchr(path, '/');
    base = base ? base + 1 : path;
    snprintf(uevent, sizeof(uevent), "/sys/class/hidraw/%s/device/uevent", base);
    file = fopen(uevent, "r");
    if (!file)
        return 0;
    size = fread(buf, 1, sizeof(buf) - 1, file);
    fclose(file);
    buf[size] = '\0';
    return strcasestr(buf, hidden_hid_id()) != NULL;
}

#define RESOLVE(name) \
    static __typeof__(name) *real_##name; \
    if (!real_##name) real_##name = dlsym(RTLD_NEXT, #name)

int open(const char *path, int flags, ...)
{
    va_list ap;
    int mode;
    RESOLVE(open);
    if (should_hide(path)) {
        errno = ENOENT;
        return -1;
    }
    va_start(ap, flags);
    mode = va_arg(ap, int);
    va_end(ap);
    return real_open(path, flags, mode);
}

int open64(const char *path, int flags, ...)
{
    va_list ap;
    int mode;
    RESOLVE(open64);
    if (should_hide(path)) {
        errno = ENOENT;
        return -1;
    }
    va_start(ap, flags);
    mode = va_arg(ap, int);
    va_end(ap);
    return real_open64(path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...)
{
    va_list ap;
    int mode;
    RESOLVE(openat);
    if (should_hide(path)) {
        errno = ENOENT;
        return -1;
    }
    va_start(ap, flags);
    mode = va_arg(ap, int);
    va_end(ap);
    return real_openat(dirfd, path, flags, mode);
}

int openat64(int dirfd, const char *path, int flags, ...)
{
    va_list ap;
    int mode;
    RESOLVE(openat64);
    if (should_hide(path)) {
        errno = ENOENT;
        return -1;
    }
    va_start(ap, flags);
    mode = va_arg(ap, int);
    va_end(ap);
    return real_openat64(dirfd, path, flags, mode);
}
