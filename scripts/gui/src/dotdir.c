/* Folders whose name ends in a dot, as Squirrel makes them for Discord's
 * Start menu ("Discord Inc."): Windows drops the dot, so the folder is
 * "Discord Inc" and paths through "Discord Inc." reach it. Prints what each
 * call returns. Usage: dotdir.exe <folder> */
#include <windows.h>
#include <stdio.h>

static void show(const char *what, BOOL ok)
{
    printf("dotdir: %s -> %s (error %lu)\n", what, ok ? "ok" : "failed", ok ? 0 : GetLastError());
}

int main(int argc, char **argv)
{
    char dir[MAX_PATH], path[MAX_PATH], full[MAX_PATH];
    WIN32_FIND_DATAA fd;
    HANDLE h;
    DWORD attr;

    snprintf(dir, sizeof(dir), "%s\\Discord Inc.", argc > 1 ? argv[1] : "C:\\dotdir");
    CreateDirectoryA(argc > 1 ? argv[1] : "C:\\dotdir", NULL);
    show("CreateDirectory(\"...\\Discord Inc.\")", CreateDirectoryA(dir, NULL));
    attr = GetFileAttributesA(dir);
    printf("dotdir: GetFileAttributes(dot) = 0x%lx\n", attr);
    GetFullPathNameA(dir, MAX_PATH, full, NULL);
    printf("dotdir: full path %s\n", full);
    snprintf(path, sizeof(path), "%s\\*", argc > 1 ? argv[1] : "C:\\dotdir");
    h = FindFirstFileA(path, &fd);
    if (h != INVALID_HANDLE_VALUE)
    {
        do printf("dotdir: entry [%s]\n", fd.cFileName); while (FindNextFileA(h, &fd));
        FindClose(h);
    }
    snprintf(path, sizeof(path), "%s\\Discord.lnk", dir);
    show("DeleteFile(missing file in dot folder)", DeleteFileA(path));
    h = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    show("CreateFile(in dot folder)", h != INVALID_HANDLE_VALUE);
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
    show("DeleteFile(in dot folder)", DeleteFileA(path));
    printf("dotdir-done\n");
    return 0;
}
