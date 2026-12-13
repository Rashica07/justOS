/* Runs a program as its debugger and, when one of its threads overflows
 * its stack (or another exception goes unhandled), prints the thread's
 * registers and its frames (module+offset) from the top and from where
 * it started: what recursed. Chromium-based programs (Visual Studio
 * Code, Discord, Steam's web helper) stopped on a stack overflow.
 * Usage: stkwatch.exe program.exe [arguments] */
#include <windows.h>
#include <dbghelp.h>
#include <psapi.h>
#include <stdio.h>

static HANDLE proc;

static void where(DWORD64 a, char *out, size_t n)
{
    HMODULE mods[512];
    DWORD need, i;
    MODULEINFO mi;
    char name[MAX_PATH];

    if (EnumProcessModulesEx(proc, mods, sizeof(mods), &need, LIST_MODULES_ALL))
        for (i = 0; i < need / sizeof(HMODULE) && i < 512; i++)
            if (GetModuleInformation(proc, mods[i], &mi, sizeof(mi)) && a >= (DWORD64)mi.lpBaseOfDll
                && a < (DWORD64)mi.lpBaseOfDll + mi.SizeOfImage) {
                GetModuleBaseNameA(proc, mods[i], name, sizeof(name));
                snprintf(out, n, "%s+%#llx", name, (unsigned long long)(a - (DWORD64)mi.lpBaseOfDll));
                return;
            }
    snprintf(out, n, "%#llx", (unsigned long long)a);
}

static void walk(HANDLE thread, CONTEXT *ctx)
{
    STACKFRAME64 f = {0};
    CONTEXT c = *ctx;
    static DWORD64 pcs[200000];
    int n = 0, i;
    char w[300];

    f.AddrPC.Offset = c.Rip; f.AddrPC.Mode = AddrModeFlat;
    f.AddrStack.Offset = c.Rsp; f.AddrStack.Mode = AddrModeFlat;
    f.AddrFrame.Offset = c.Rbp; f.AddrFrame.Mode = AddrModeFlat;
    while (n < 200000 && StackWalk64(IMAGE_FILE_MACHINE_AMD64, proc, thread, &f, &c, NULL,
                                     SymFunctionTableAccess64, SymGetModuleBase64, NULL)) {
        pcs[n++] = f.AddrPC.Offset;
        if (!f.AddrReturn.Offset) break;
    }
    printf("stkwatch: %d frames\n", n);
    for (i = 0; i < n && i < 60; i++) {
        where(pcs[i], w, sizeof(w));
        printf("stkwatch: #%d %s\n", i, w);
    }
    if (n > 60)
        for (i = n - 40 > 60 ? n - 40 : 60; i < n; i++) {
            where(pcs[i], w, sizeof(w));
            printf("stkwatch: #%d %s\n", i, w);
        }
}

int main(int argc, char **argv)
{
    STARTUPINFOA si = {sizeof(si)};
    PROCESS_INFORMATION pi;
    DEBUG_EVENT ev;
    char cmd[4096] = "";
    int i, reported = 0;
    HANDLE threads[4096] = {0};
    DWORD tids[4096] = {0}, nt = 0;

    setvbuf(stdout, NULL, _IONBF, 0);
    for (i = 1; i < argc; i++) {
        strcat(cmd, "\"");
        strcat(cmd, argv[i]);
        strcat(cmd, "\" ");
    }
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, DEBUG_ONLY_THIS_PROCESS, NULL, NULL, &si, &pi)) {
        printf("stkwatch: CreateProcess %lu\n", GetLastError());
        return 1;
    }
    proc = pi.hProcess;
    SymSetOptions(SYMOPT_DEFERRED_LOADS);
    for (;;) {
        DWORD cont = DBG_CONTINUE;
        if (!WaitForDebugEvent(&ev, INFINITE)) break;
        switch (ev.dwDebugEventCode) {
        case CREATE_PROCESS_DEBUG_EVENT:
            SymInitialize(proc, NULL, TRUE);
            threads[nt] = ev.u.CreateProcessInfo.hThread; tids[nt++] = ev.dwThreadId;
            break;
        case CREATE_THREAD_DEBUG_EVENT:
            if (nt < 4096) { threads[nt] = ev.u.CreateThread.hThread; tids[nt++] = ev.dwThreadId; }
            break;
        case LOAD_DLL_DEBUG_EVENT:
            SymRefreshModuleList(proc);
            break;
        case EXCEPTION_DEBUG_EVENT: {
            EXCEPTION_RECORD *r = &ev.u.Exception.ExceptionRecord;
            DWORD code = r->ExceptionCode;
            cont = DBG_EXCEPTION_NOT_HANDLED;
            if (code == EXCEPTION_BREAKPOINT || code == 0x406d1388 /* thread name */ || code == 0x40010006 /* output */
                || code == 0xe06d7363 /* C++ */ || code == 0x6ba || code == 0x40080201)
                break;
            if (code == EXCEPTION_STACK_OVERFLOW || !ev.u.Exception.dwFirstChance || reported < 3) {
                HANDLE t = NULL;
                CONTEXT ctx;
                char w[300];
                DWORD k;
                for (k = 0; k < nt; k++) if (tids[k] == ev.dwThreadId) t = threads[k];
                where((DWORD64)r->ExceptionAddress, w, sizeof(w));
                printf("stkwatch: exception %#lx (%s chance) at %s, thread %#lx\n", code,
                       ev.u.Exception.dwFirstChance ? "first" : "second", w, ev.dwThreadId);
                if (t && reported < 6) {
                    ctx.ContextFlags = CONTEXT_FULL;
                    if (GetThreadContext(t, &ctx)) {
                        printf("stkwatch: rip %#llx rsp %#llx rbp %#llx rcx %#llx rdx %#llx rax %#llx\n",
                               ctx.Rip, ctx.Rsp, ctx.Rbp, ctx.Rcx, ctx.Rdx, ctx.Rax);
                        walk(t, &ctx);
                    } else
                        printf("stkwatch: GetThreadContext %lu\n", GetLastError());
                }
                reported++;
            }
            break;
        }
        case EXIT_PROCESS_DEBUG_EVENT:
            printf("stkwatch: exit %#lx\n", ev.u.ExitProcess.dwExitCode);
            return 0;
        }
        ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, cont);
    }
    return 0;
}
