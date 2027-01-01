/* Guarded calls into the game: a fault (access violation, illegal instruction, ...) in game code
 * or in a read or write of game memory comes back as its exception code instead of ending the process.
 * Rust cannot catch Windows structured exceptions itself, so these few lines are C (MSVC __try).
 * Each guard wraps only the game call or the copy: no Rust frames sit between __try and the fault. */
#include <windows.h>
#include <string.h>

typedef struct {
    unsigned long long *args;
    unsigned long long *ret;
    int argc;
    int retc;
} vwe_native_ctx;

typedef void (*vwe_handler)(vwe_native_ctx *);

/* Calls a script command's handler. 0, or the exception code it raised. */
int vwe_call_native(void *handler, vwe_native_ctx *ctx) {
    __try {
        ((vwe_handler)handler)(ctx);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return (int)GetExceptionCode();
    }
}

/* Copies n bytes from game memory. 0, or the exception code (the destination is then zeroed). */
int vwe_read(void *dst, const void *src, size_t n) {
    __try {
        memcpy(dst, src, n);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        memset(dst, 0, n);
        return (int)GetExceptionCode();
    }
}

/* Copies n bytes to game memory. 0, or the exception code. */
int vwe_write(void *dst, const void *src, size_t n) {
    __try {
        memcpy(dst, src, n);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return (int)GetExceptionCode();
    }
}

/* Copies n bytes to game memory that the game only reads, if the expected ones are there. 0, or what failed (-1: others
 * are there, or the pages can't be made writable). */
int vwe_patch_read_only(void *dst, const void *expected, const void *src, size_t n) {
    DWORD was;
    int failed = -1;
    if (!VirtualProtect(dst, n, PAGE_READWRITE, &was)) {
        return failed;
    }
    __try {
        if (memcmp(dst, expected, n) == 0) {
            memcpy(dst, src, n);
            failed = 0;
        }
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        failed = (int)GetExceptionCode();
    }
    VirtualProtect(dst, n, was, &was);
    return failed;
}

/* Swaps the pointer at dst from expected to desired in one atomic step (a game write that won the
 * race is left alone). 0, or the exception code. *seen gets what was there before. */
int vwe_cas_ptr(void *volatile *dst, void *expected, void *desired, void **seen) {
    __try {
        *seen = InterlockedCompareExchangePointer(dst, desired, expected);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        *seen = NULL;
        return (int)GetExceptionCode();
    }
}

/* i32 Weather_GetTypeIndexFromHash(u32 hash). */
int vwe_call_i32_u32(void *fn, unsigned int a, int *out) {
    __try {
        *out = ((int (*)(unsigned int))fn)(a);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        *out = -1;
        return (int)GetExceptionCode();
    }
}

/* void Weather_ResetForcedTransition(u8). */
int vwe_call_void_u8(void *fn, unsigned char a) {
    __try {
        ((void (*)(unsigned char))fn)(a);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return (int)GetExceptionCode();
    }
}

/* void Weather_SetNowPersist(u32 index, u8 flags). */
int vwe_call_void_u32_u8(void *fn, unsigned int a, unsigned char b) {
    __try {
        ((void (*)(unsigned int, unsigned char))fn)(a, b);
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return (int)GetExceptionCode();
    }
}

/* void Weather_ClearPersist(). */
int vwe_call_void(void *fn) {
    __try {
        ((void (*)(void))fn)();
        return 0;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return (int)GetExceptionCode();
    }
}
