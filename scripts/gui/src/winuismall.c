/* Small classes programs count on: Windows's virtual desktops (there is one,
 * and every window is on it) and the colours of Windows.UI.
 *
 * x86_64-w64-mingw32-gcc -O2 -o winuismall.exe winuismall.c -lole32 -luser32 */
#define COBJMACROS
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int checks, bad;

static void ok(int cond, const char *what)
{
    checks++;
    if (!cond) { bad++; printf("ws: BAD %s\n", what); }
}

typedef struct { BYTE a, r, g, b; } color_t;
typedef void *hstring;
typedef HRESULT (WINAPI *method)();

static const GUID clsid_desktops = {0xaa509086,0x5ca9,0x4c25,{0x8f,0x95,0x58,0x9d,0x3c,0x07,0xb4,0x8a}};
static const GUID iid_desktops = {0xa5cd92ff,0x29be,0x454c,{0x8d,0x04,0xd8,0x28,0x79,0xfb,0x3f,0x1b}};
static const GUID iid_helper = {0x8504dbea,0xfb6a,0x4144,{0xa6,0xc2,0x33,0x49,0x9c,0x92,0x84,0xf5}};
static const GUID iid_helper2 = {0x24d9af02,0x6eb0,0x4b94,{0x85,0x5c,0xfc,0xf0,0x81,0x8d,0x9a,0x16}};
static const GUID iid_colors = {0xcff52e04,0xcca6,0x4614,{0xa1,0x7e,0x75,0x49,0x10,0xc8,0x4a,0x99}};

static HRESULT (WINAPI *create_string)(const WCHAR *, UINT32, hstring *);
static const WCHAR *(WINAPI *string_buffer)(hstring, UINT32 *);
static HRESULT (WINAPI *get_factory)(hstring, REFIID, void **);

static HRESULT factory(const WCHAR *name, const GUID *iid, void **out)
{
    hstring s;

    *out = NULL;
    create_string(name, lstrlenW(name), &s);
    return get_factory(s, iid, out);
}

#define VTBL(p) (*(void ***)(p))

static color_t color(void *statics, int index)
{
    color_t c = {1, 2, 3, 4};
    ((HRESULT (WINAPI *)(void *, color_t *))VTBL(statics)[6 + index])(statics, &c);
    return c;
}

static int is(color_t c, int a, int r, int g, int b)
{
    return c.a == a && c.r == r && c.g == g && c.b == b;
}

int main(void)
{
    HMODULE rt = LoadLibraryA("combase.dll");
    IUnknown *desktops = NULL;
    GUID id = {0}, other = iid_colors;
    BOOL on = FALSE;
    void *h, *h2, *c;
    color_t v = {0};
    hstring name = NULL;
    HRESULT hr;
    HWND win;

    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    win = CreateWindowA("static", "w", WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
    hr = CoCreateInstance(&clsid_desktops, NULL, CLSCTX_ALL, &iid_desktops, (void **)&desktops);
    ok(SUCCEEDED(hr) && desktops, "the virtual desktops");
    if (desktops)
    {
#define CALL(n, ...) ((HRESULT (WINAPI *)(void *, HWND, const void *))VTBL(desktops)[n])(desktops, __VA_ARGS__)
        ok(CALL(3, win, &on) == S_OK && on, "a window on the desktop");
        ok(FAILED(CALL(3, (HWND)0x1234567, &on)) && !on, "no window");
        ok(CALL(4, win, &id) == S_OK && id.Data1, "the desktop's id");
        ok(CALL(5, win, &id) == S_OK, "moved to where it is");
        ok(FAILED(CALL(5, win, &other)), "a desktop there is not");
        ok(FAILED(CALL(5, GetDesktopWindow(), &id)), "another program's window");
        IUnknown_Release(desktops);
    }

    create_string = (void *)GetProcAddress(rt, "WindowsCreateString");
    string_buffer = (void *)GetProcAddress(rt, "WindowsGetStringRawBuffer");
    get_factory = (void *)GetProcAddress(rt, "RoGetActivationFactory");
    ok(SUCCEEDED(factory(L"Windows.UI.ColorHelper", &iid_helper, &h)) && h, "ColorHelper");
    if (h)
    {
        ((HRESULT (WINAPI *)(void *, BYTE, BYTE, BYTE, BYTE, color_t *))VTBL(h)[6])(h, 128, 255, 10, 20, &v);
        ok(is(v, 128, 255, 10, 20), "FromArgb");
    }
    ok(SUCCEEDED(factory(L"Windows.UI.ColorHelper", &iid_helper2, &h2)) && h2, "ColorHelper's names");
    if (h2)
    {
        color_t red = {255, 250, 3, 4};
        ((HRESULT (WINAPI *)(void *, color_t, hstring *))VTBL(h2)[6])(h2, red, &name);
        ok(name && !lstrcmpW(string_buffer(name, NULL), L"Red"), "ToDisplayName");
    }
    ok(SUCCEEDED(factory(L"Windows.UI.Colors", &iid_colors, &c)) && c, "Colors");
    if (c)
    {
        ok(is(color(c, 0), 255, 240, 248, 255), "AliceBlue, the first");
        ok(is(color(c, 7), 255, 0, 0, 0), "Black");
        ok(is(color(c, 9), 255, 0, 0, 255), "Blue");
        ok(is(color(c, 140), 255, 154, 205, 50), "YellowGreen, the last");
    }
    printf("ws: %d checks, %d bad\n", checks, bad);
    return bad != 0;
}
