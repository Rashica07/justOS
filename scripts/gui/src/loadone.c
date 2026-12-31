/* Loads one library and says whether it could: with WINEDEBUG=+relay, what a
 * library asked for as it started is all that is in the log. */
#include <windows.h>
#include <shellapi.h>
#include <stdio.h>
#include <wchar.h>

int main(void)
{
    int argc;
    WCHAR **argv = CommandLineToArgvW( GetCommandLineW(), &argc );
    WCHAR dir[MAX_PATH], *slash;
    HMODULE module;

    if (argc < 2 || wcslen( argv[1] ) >= MAX_PATH) return 2;
    wcscpy( dir, argv[1] );
    if ((slash = wcsrchr( dir, '\\' ))) *slash = 0;
    SetDllDirectoryW( dir );
    OutputDebugStringA( "loadone: start" );
    module = LoadLibraryExW( argv[1], NULL, LOAD_WITH_ALTERED_SEARCH_PATH );
    printf( "loadone: %p, error %lu\n", module, module ? 0 : GetLastError() );
    fflush( stdout );
    return !module;
}
