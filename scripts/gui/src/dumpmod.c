/* Prints the bytes of a loaded DLL around an offset and the exports
 * nearest to it: dumpmod <dll> <hex offset> [bytes]. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    HMODULE m;
    IMAGE_NT_HEADERS *nt;
    IMAGE_EXPORT_DIRECTORY *ex;
    DWORD off, len, i, *names, *funcs;
    WORD *ords;
    unsigned char *base;
    if (argc < 3) return 2;
    m = LoadLibraryA(argv[1]);
    if (!m) { printf("LoadLibrary %s: %lu\n", argv[1], GetLastError()); return 1; }
    base = (unsigned char *)m;
    off = strtoul(argv[2], NULL, 16);
    len = argc > 3 ? strtoul(argv[3], NULL, 0) : 64;
    nt = (IMAGE_NT_HEADERS *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    printf("%s at %p, size %#lx\n", argv[1], base, nt->OptionalHeader.SizeOfImage);
    ex = (IMAGE_EXPORT_DIRECTORY *)(base + nt->OptionalHeader.DataDirectory[0].VirtualAddress);
    names = (DWORD *)(base + ex->AddressOfNames);
    funcs = (DWORD *)(base + ex->AddressOfFunctions);
    ords = (WORD *)(base + ex->AddressOfNameOrdinals);
    for (i = 0; i < ex->NumberOfNames; i++) {
        DWORD rva = funcs[ords[i]];
        if (rva + 0x200 > off && rva < off + 0x100)
            printf("export %s at %#lx\n", (char *)base + names[i], rva);
    }
    for (i = 0; i < len; i++)
        printf("%02x%s", base[off + i], (i % 16 == 15) ? "\n" : " ");
    printf("\n");
    return 0;
}
