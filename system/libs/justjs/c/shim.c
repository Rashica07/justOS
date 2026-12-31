// What QuickJS needs from a C library that justOS programs do not have, and
// the narrow interface the Rust side calls. Only integers and pointers cross
// that boundary: this code uses SSE, the rest of the program soft floats.
#include <pthread.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#include "quickjs.h"

// Provided by the Rust side.
void *jh_alloc(size_t size);
void jh_free(void *ptr);
void *jh_realloc(void *ptr, size_t size);
size_t jh_size(const void *ptr);
unsigned long long jh_now_ms(void);
_Noreturn void jh_abort(void);

void *malloc(size_t n) { return jh_alloc(n); }
void free(void *p) { jh_free(p); }
void *realloc(void *p, size_t n) { return jh_realloc(p, n); }
void *calloc(size_t n, size_t each) {
    if (each && n > (size_t)-1 / each) return 0;
    void *p = jh_alloc(n * each);
    if (p) memset(p, 0, n * each);
    return p;
}
size_t malloc_usable_size(void *p) { return p ? jh_size(p) : 0; }

_Noreturn void abort(void) { jh_abort(); }
_Noreturn void __assert_fail(const char *e, const char *f, int l, const char *fn) { jh_abort(); }

static int the_errno;
int *__errno_location(void) { return &the_errno; }
int *___errno_location(void) { return &the_errno; }

int gettimeofday(struct timeval *restrict tv, void *restrict tz) {
    unsigned long long ms = jh_now_ms();
    tv->tv_sec = ms / 1000;
    tv->tv_usec = ms % 1000 * 1000;
    return 0;
}
int clock_gettime(clockid_t id, struct timespec *ts) {
    unsigned long long ms = jh_now_ms();
    ts->tv_sec = ms / 1000;
    ts->tv_nsec = ms % 1000 * 1000000;
    return 0;
}
// The clock justOS gives is already local time.
struct tm *localtime_r(const time_t *restrict t, struct tm *restrict tm) {
    memset(tm, 0, sizeof *tm);
    tm->tm_mday = 1;
    return tm;
}

// Nothing is written anywhere: there is no console to debug on.
FILE *const stdout = 0;
FILE *const stderr = 0;
int printf(const char *restrict f, ...) { return 0; }
int fprintf(FILE *restrict s, const char *restrict f, ...) { return 0; }
int putchar(int c) { return c; }
int fputc(int c, FILE *s) { return c; }
int putc(int c, FILE *s) { return c; }
int puts(const char *s) { return 0; }
int fputs(const char *restrict s, FILE *restrict f) { return 0; }
int fflush(FILE *f) { return 0; }

// QuickJS's helpers for threads are never used: a program has one thread.
int pthread_attr_init(pthread_attr_t *a) { return 1; }
int pthread_attr_destroy(pthread_attr_t *a) { return 0; }
int pthread_attr_setdetachstate(pthread_attr_t *a, int s) { return 0; }
int pthread_attr_setstacksize(pthread_attr_t *a, size_t s) { return 0; }
int pthread_create(pthread_t *restrict t, const pthread_attr_t *restrict a, void *(*f)(void *), void *restrict arg) { return 1; }
int pthread_join(pthread_t t, void **r) { return 1; }
int pthread_mutex_init(pthread_mutex_t *restrict m, const pthread_mutexattr_t *restrict a) { return 0; }
int pthread_mutex_destroy(pthread_mutex_t *m) { return 0; }
int pthread_mutex_lock(pthread_mutex_t *m) { return 0; }
int pthread_mutex_unlock(pthread_mutex_t *m) { return 0; }
int pthread_condattr_init(pthread_condattr_t *a) { return 0; }
int pthread_condattr_destroy(pthread_condattr_t *a) { return 0; }
int pthread_condattr_setclock(pthread_condattr_t *a, clockid_t c) { return 0; }
int pthread_cond_init(pthread_cond_t *restrict c, const pthread_condattr_t *restrict a) { return 0; }
int pthread_cond_destroy(pthread_cond_t *c) { return 0; }
int pthread_cond_signal(pthread_cond_t *c) { return 0; }
int pthread_cond_broadcast(pthread_cond_t *c) { return 0; }
int pthread_cond_wait(pthread_cond_t *restrict c, pthread_mutex_t *restrict m) { jh_abort(); }
int pthread_cond_timedwait(pthread_cond_t *restrict c, pthread_mutex_t *restrict m, const struct timespec *restrict t) { jh_abort(); }
int pthread_once(pthread_once_t *once, void (*f)(void)) {
    if (!*once) {
        *once = 1;
        f();
    }
    return 0;
}
ssize_t readlink(const char *restrict path, char *restrict buf, size_t n) { return -1; }
_Noreturn void exit(int status) { jh_abort(); }

// How long the program kept the script waiting: not its fault.
static unsigned long long waited;

typedef struct {
    JSRuntime *runtime;
    JSContext *context;
    unsigned long long deadline;
    char *result;
    size_t result_len;
} justjs;

static int interrupted(JSRuntime *rt, void *opaque) {
    return jh_now_ms() > ((justjs *)opaque)->deadline + waited;
}

// ---- Modules: the page names them and has their source ready, in the
// functions `__moduleURL`, `__moduleSource` and `__moduleMeta`.

static JSValue ask(JSContext *ctx, const char *name, int argc, JSValue *argv) {
    JSValue global = JS_GetGlobalObject(ctx);
    JSValue f = JS_GetPropertyStr(ctx, global, name);
    JSValue out = JS_Call(ctx, f, global, argc, argv);
    JS_FreeValue(ctx, f);
    JS_FreeValue(ctx, global);
    for (int i = 0; i < argc; i++) JS_FreeValue(ctx, argv[i]);
    return out;
}

static char *module_name(JSContext *ctx, const char *base, const char *name, void *opaque) {
    JSValue args[] = {JS_NewString(ctx, base), JS_NewString(ctx, name)};
    JSValue url = ask(ctx, "__moduleURL", 2, args);
    const char *text = JS_IsException(url) ? 0 : JS_ToCString(ctx, url);
    JS_FreeValue(ctx, url);
    if (!text) return 0;
    char *out = js_strdup(ctx, text);
    JS_FreeCString(ctx, text);
    return out;
}

static JSModuleDef *module_load(JSContext *ctx, const char *name, void *opaque) {
    JSValue args[] = {JS_NewString(ctx, name)};
    JSValue source = ask(ctx, "__moduleSource", 1, args);
    size_t len;
    const char *text = JS_IsException(source) ? 0 : JS_ToCStringLen(ctx, &len, source);
    JS_FreeValue(ctx, source);
    if (!text) return 0;
    JSValue code = JS_Eval(ctx, text, len, name, JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_COMPILE_ONLY);
    JS_FreeCString(ctx, text);
    if (JS_IsException(code)) return 0;
    JSModuleDef *module = JS_VALUE_GET_PTR(code);
    // The runtime keeps the module: this was only another reference to it.
    JS_FreeValue(ctx, code);
    JSValue about[] = {JS_GetImportMeta(ctx, module), JS_NewString(ctx, name)};
    JSValue done = ask(ctx, "__moduleMeta", 2, about);
    if (JS_IsException(done)) JS_FreeValue(ctx, JS_GetException(ctx));
    JS_FreeValue(ctx, done);
    return module;
}

void justjs_free(justjs *js) {
    if (!js) return;
    if (js->context) JS_FreeContext(js->context);
    if (js->runtime) JS_FreeRuntime(js->runtime);
    jh_free(js->result);
    jh_free(js);
}

// ---- Bytes. What the page would do one character at a time.

static JSValue bytes_copy(JSContext *ctx, const uint8_t *data, size_t len) {
    JSValue buffer = JS_NewArrayBufferCopy(ctx, data, len);
    if (JS_IsException(buffer)) return buffer;
    // From where and how long: it reads them even when they are not given.
    JSValueConst args[] = {buffer, JS_UNDEFINED, JS_UNDEFINED};
    JSValue out = JS_NewTypedArray(ctx, 3, args, JS_TYPED_ARRAY_UINT8);
    JS_FreeValue(ctx, buffer);
    return out;
}

// `__utf8(text)`: its bytes.
static JSValue to_utf8(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    size_t len;
    const char *text = JS_ToCStringLen(ctx, &len, argv[0]);
    if (!text) return JS_EXCEPTION;
    JSValue out = bytes_copy(ctx, (const uint8_t *)text, len);
    JS_FreeCString(ctx, text);
    return out;
}

// `__text(bytes)`: the text they are; what is not UTF-8 becomes U+FFFD.
static JSValue from_utf8(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    size_t len;
    const uint8_t *data = JS_GetUint8Array(ctx, &len, argv[0]);
    if (!data) return JS_EXCEPTION;
    // At most three bytes for each.
    uint8_t *out = js_malloc(ctx, len * 3 + 1);
    if (!out) return JS_EXCEPTION;
    size_t n = 0;
    for (size_t i = 0; i < len;) {
        uint8_t c = data[i];
        int more = c < 0x80 ? 0 : c >= 0xC2 && c < 0xE0 ? 1 : c >= 0xE0 && c < 0xF0 ? 2 : c >= 0xF0 && c < 0xF5 ? 3 : -1;
        int good = 0;
        while (good < more && i + good + 1 < len) {
            uint8_t d = data[i + good + 1];
            uint8_t low = good == 0 ? (c == 0xE0 ? 0xA0 : c == 0xF0 ? 0x90 : 0x80) : 0x80;
            uint8_t high = good == 0 ? (c == 0xED ? 0x9F : c == 0xF4 ? 0x8F : 0xBF) : 0xBF;
            if (d < low || d > high) break;
            good++;
        }
        if (more >= 0 && good == more) {
            memcpy(out + n, data + i, more + 1);
            n += more + 1;
        } else {
            memcpy(out + n, "\xEF\xBF\xBD", 3);
            n += 3;
        }
        i += good + 1;
    }
    JSValue text = JS_NewStringLen(ctx, (char *)out, n);
    js_free(ctx, out);
    return text;
}

// `__latin(bytes)`: one character for each byte.
static JSValue to_latin(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    size_t len;
    const uint8_t *data = JS_GetUint8Array(ctx, &len, argv[0]);
    if (!data) return JS_EXCEPTION;
    uint8_t *out = js_malloc(ctx, len * 2 + 1);
    if (!out) return JS_EXCEPTION;
    size_t n = 0;
    for (size_t i = 0; i < len; i++) {
        if (data[i] >= 0x80) out[n++] = 0xC0 | data[i] >> 6;
        out[n++] = data[i] < 0x80 ? data[i] : 0x80 | (data[i] & 63);
    }
    JSValue text = JS_NewStringLen(ctx, (char *)out, n);
    js_free(ctx, out);
    return text;
}

// What only the program can do: a number for what, a text, bytes if there are
// any; bytes or null.
extern uint8_t *jh_host(int what, const uint8_t *text, size_t len, const uint8_t *data, size_t size, size_t *out);
static JSValue host(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    int what = 0;
    size_t len, size = 0, n = 0;
    if (JS_ToInt32(ctx, &what, argv[0])) return JS_EXCEPTION;
    const char *text = JS_ToCStringLen(ctx, &len, argv[1]);
    if (!text) return JS_EXCEPTION;
    const uint8_t *data = argc > 2 && JS_IsObject(argv[2]) ? JS_GetUint8Array(ctx, &size, argv[2]) : 0;
    if (!data) {
        size = 0;
        JS_FreeValue(ctx, JS_GetException(ctx));
    }
    unsigned long long from = jh_now_ms();
    uint8_t *out = jh_host(what, (const uint8_t *)text, len, data, size, &n);
    waited += jh_now_ms() - from;
    JS_FreeCString(ctx, text);
    if (!out) return JS_NULL;
    JSValue bytes = bytes_copy(ctx, out, n);
    free(out);
    return bytes;
}

// Runs a script as a page does: what it declares, `let` too, is there for the
// next one. `eval` keeps that to itself.
static JSValue script(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    size_t len;
    const char *text = JS_ToCStringLen(ctx, &len, argv[0]);
    if (!text) return JS_EXCEPTION;
    const char *name = JS_ToCString(ctx, argv[1]);
    JSValue out = name ? JS_Eval(ctx, text, len, name, JS_EVAL_TYPE_GLOBAL) : JS_EXCEPTION;
    JS_FreeCString(ctx, text);
    if (name) JS_FreeCString(ctx, name);
    return out;
}

static void add_script(JSContext *ctx) {
    JSValue global = JS_GetGlobalObject(ctx);
    JS_DefinePropertyValueStr(ctx, global, "__script", JS_NewCFunction(ctx, script, "script", 2), JS_PROP_CONFIGURABLE);
    JS_FreeValue(ctx, global);
}

// Another global object, with nothing in it but the language: for a worker.
// What it is made of keeps the context.
static JSValue realm(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    JSContext *other = JS_NewContext(JS_GetRuntime(ctx));
    if (!other) return JS_ThrowOutOfMemory(ctx);
    add_script(other);
    JSValue global = JS_GetGlobalObject(other);
    JS_FreeContext(other);
    return global;
}

static void helpers(JSContext *ctx) {
    add_script(ctx);
    JSValue global = JS_GetGlobalObject(ctx);
    JS_DefinePropertyValueStr(ctx, global, "__utf8", JS_NewCFunction(ctx, to_utf8, "encode", 1), JS_PROP_CONFIGURABLE);
    JS_DefinePropertyValueStr(ctx, global, "__text", JS_NewCFunction(ctx, from_utf8, "decode", 1), JS_PROP_CONFIGURABLE);
    JS_DefinePropertyValueStr(ctx, global, "__latin", JS_NewCFunction(ctx, to_latin, "latin", 1), JS_PROP_CONFIGURABLE);
    JS_DefinePropertyValueStr(ctx, global, "__host", JS_NewCFunction(ctx, host, "host", 2), JS_PROP_CONFIGURABLE);
    JS_DefinePropertyValueStr(ctx, global, "__realm", JS_NewCFunction(ctx, realm, "realm", 0), JS_PROP_CONFIGURABLE);
    JS_FreeValue(ctx, global);
}

// Gives the page bytes, as the global `name`. Whether there was room.
int justjs_put(justjs *js, const char *name, const uint8_t *data, size_t len) {
    JSValue bytes = bytes_copy(js->context, data, len);
    if (JS_IsException(bytes)) {
        JS_FreeValue(js->context, JS_GetException(js->context));
        return 0;
    }
    JSValue global = JS_GetGlobalObject(js->context);
    JS_DefinePropertyValueStr(js->context, global, name, bytes, JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE);
    JS_FreeValue(js->context, global);
    return 1;
}

// The bytes in the global `name`: a Uint8Array, good until the page runs.
const uint8_t *justjs_take(justjs *js, const char *name, size_t *len) {
    JSValue global = JS_GetGlobalObject(js->context);
    JSValue value = JS_GetPropertyStr(js->context, global, name);
    *len = 0;
    const uint8_t *data = JS_IsObject(value) ? JS_GetUint8Array(js->context, len, value) : 0;
    if (!data) {
        *len = 0;
        JS_FreeValue(js->context, JS_GetException(js->context));
    }
    JS_FreeValue(js->context, value);
    JS_FreeValue(js->context, global);
    return data;
}

justjs *justjs_new(size_t memory_limit, size_t stack_limit) {
    justjs *js = calloc(1, sizeof *js);
    if (!js) return 0;
    js->runtime = JS_NewRuntime();
    if (js->runtime) {
        JS_SetMemoryLimit(js->runtime, memory_limit);
        JS_SetMaxStackSize(js->runtime, stack_limit);
        JS_SetInterruptHandler(js->runtime, interrupted, js);
        JS_SetModuleLoaderFunc(js->runtime, module_name, module_load, 0);
        js->context = JS_NewContext(js->runtime);
    }
    if (!js->context) {
        justjs_free(js);
        return 0;
    }
    helpers(js->context);
    return js;
}

static void keep(justjs *js, JSValueConst value) {
    size_t len = 0;
    const char *text = JS_ToCStringLen(js->context, &len, value);
    jh_free(js->result);
    js->result = text ? jh_alloc(len ? len : 1) : 0;
    js->result_len = js->result ? len : 0;
    if (js->result) memcpy(js->result, text, len);
    if (text) JS_FreeCString(js->context, text);
}

// Lets the page do the next thing it had put off (a timer that is due), if it
// has a function for that. Whether there was one.
static int turn(JSContext *ctx) {
    JSValue global = JS_GetGlobalObject(ctx);
    JSValue f = JS_GetPropertyStr(ctx, global, "__turn");
    int more = 0;
    if (JS_IsFunction(ctx, f)) {
        JSValue out = JS_Call(ctx, f, global, 0, 0);
        if (JS_IsException(out)) JS_FreeValue(ctx, JS_GetException(ctx));
        else more = JS_ToBool(ctx, out);
        JS_FreeValue(ctx, out);
    }
    JS_FreeValue(ctx, f);
    JS_FreeValue(ctx, global);
    return more;
}

// How long the things put off may take after each call: the page has to be
// drawn, too.
#define TURNS_MS 100

// Runs `source`, which must end with a NUL at `source[len]`, and the promise
// reactions it leaves, for at most `ms`. 0: the result is the value as text;
// 1: it is the error.
int justjs_eval(justjs *js, const char *source, size_t len, unsigned long long ms) {
    JS_UpdateStackTop(js->runtime);
    js->deadline = jh_now_ms() + ms;
    waited = 0;
    JSValue value = JS_Eval(js->context, source, len, "page", JS_EVAL_TYPE_GLOBAL);
    int failed = JS_IsException(value);
    if (failed) {
        JSValue error = JS_GetException(js->context);
        keep(js, error);
        JS_FreeValue(js->context, error);
    } else if (JS_IsUndefined(value) || JS_IsNull(value)) {
        js->result_len = 0;
    } else {
        keep(js, value);
    }
    JS_FreeValue(js->context, value);
    JSContext *of;
    unsigned long long enough = jh_now_ms() + TURNS_MS;
    for (;;) {
        int left;
        while (jh_now_ms() <= js->deadline + waited && (left = JS_ExecutePendingJob(js->runtime, &of)) != 0) {
            if (left < 0) JS_FreeValue(js->context, JS_GetException(js->context));
        }
        if (jh_now_ms() > enough || jh_now_ms() > js->deadline + waited || !turn(js->context)) break;
    }
    return failed;
}

const char *justjs_result(const justjs *js, size_t *len) {
    *len = js->result_len;
    return js->result;
}
