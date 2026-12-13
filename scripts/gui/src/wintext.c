/* Prints the title of every visible top-level window and the text of its
 * child windows (a message box's message, its buttons), so the serial log
 * says what a dialog says. Usage: wintext.exe */
#include <windows.h>
#include <stdio.h>

static BOOL CALLBACK child(HWND hwnd, LPARAM depth)
{
    WCHAR text[1024], cls[64];
    (void)depth;
    if (!IsWindowVisible(hwnd)) return TRUE;
    GetClassNameW(hwnd, cls, 64);
    if (GetWindowTextW(hwnd, text, 1024) > 0)
    {
        /* In pieces of 60 characters: the serial console cuts long lines. */
        size_t len = wcslen(text), i;
        printf("wintext:   [%ls]\n", cls);
        for (i = 0; i < len; i += 60)
            printf("wintext:   | %.60ls\n", text + i);
    }
    return TRUE;
}

static BOOL CALLBACK top(HWND hwnd, LPARAM unused)
{
    WCHAR text[512], cls[64];
    DWORD pid = 0;
    RECT r;
    (void)unused;
    if (!IsWindowVisible(hwnd)) return TRUE;
    GetWindowTextW(hwnd, text, 512);
    GetClassNameW(hwnd, cls, 64);
    GetWindowThreadProcessId(hwnd, &pid);
    GetWindowRect(hwnd, &r);
    printf("wintext: window \"%ls\" [%ls] pid %lu %ldx%ld\n", text, cls, pid, r.right - r.left, r.bottom - r.top);
    EnumChildWindows(hwnd, child, 0);
    return TRUE;
}

int main(void)
{
    EnumWindows(top, 0);
    printf("wintext-done\n");
    fflush(stdout);
    return 0;
}
