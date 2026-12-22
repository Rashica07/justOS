/* Wait completion packets (NtCreateWaitCompletionPacket and its two), on
 * which WinUI 3's message loops wait: what is posted, when, once for each
 * association, and what cancelling does.
 *
 * x86_64-w64-mingw32-gcc -O2 -o waitpacket.exe waitpacket.c -lntdll */
#include <windows.h>
#include <winternl.h>
#include <stdio.h>

typedef NTSTATUS (NTAPI *create_t)(HANDLE *, ACCESS_MASK, OBJECT_ATTRIBUTES *);
typedef NTSTATUS (NTAPI *assoc_t)(HANDLE, HANDLE, HANDLE, void *, void *, NTSTATUS, ULONG_PTR, BOOLEAN *);
typedef NTSTATUS (NTAPI *cancel_t)(HANDLE, BOOLEAN);

static int checks, bad;
static HANDLE port;

static void ok(int cond, const char *what)
{
    checks++;
    if (!cond) { bad++; printf("wp: BAD %s (error %lu)\n", what, GetLastError()); }
}

/* the next message has this key, or there is none within ms (key 0) */
static int next(ULONG_PTR key, DWORD ms)
{
    OVERLAPPED_ENTRY e;
    ULONG n = 0;

    if (!GetQueuedCompletionStatusEx(port, &e, 1, &n, ms, FALSE) || !n) return key == 0;
    if (e.lpCompletionKey != key) printf("wp: got key %llu\n", (unsigned long long)e.lpCompletionKey);
    return e.lpCompletionKey == key && (ULONG_PTR)e.lpOverlapped == key + 1000 &&
           e.dwNumberOfBytesTransferred == key + 2000;
}

#define ASSOC(packet, target, key) assoc(packet, port, target, (void *)(ULONG_PTR)(key), (void *)(ULONG_PTR)((key) + 1000), 0, (key) + 2000, &was)

/* The port every WinUI program makes, and waits for with a packet. */
static void ports(HANDLE packet, assoc_t assoc, cancel_t cancel)
{
    HMODULE nt = GetModuleHandleA("ntdll.dll");
    NTSTATUS (WINAPI *make)(HANDLE *, OBJECT_ATTRIBUTES *, void *) = (void *)GetProcAddress(nt, "NtAlpcCreatePort");
    NTSTATUS (WINAPI *join)(HANDLE *, UNICODE_STRING *, void *, void *, ULONG, void *, void *, void *, void *, void *, LARGE_INTEGER *) =
        (void *)GetProcAddress(nt, "NtAlpcConnectPort");
    NTSTATUS (WINAPI *receive)(HANDLE, ULONG, void *, void *, void *, SIZE_T *, void *, LARGE_INTEGER *) =
        (void *)GetProcAddress(nt, "NtAlpcSendWaitReceivePort");
    NTSTATUS (WINAPI *begin)(ULONG, void *, SIZE_T, SIZE_T *) = (void *)GetProcAddress(nt, "AlpcInitializeMessageAttribute");
    void *(WINAPI *part)(void *, ULONG) = (void *)GetProcAddress(nt, "AlpcGetMessageAttribute");
    static WCHAR name[] = L"\\RPC Control\\justos-port", none[] = L"\\RPC Control\\justos-none";
    UNICODE_STRING str = {sizeof(name) - 2, sizeof(name), name}, no = {sizeof(none) - 2, sizeof(none), none};
    OBJECT_ATTRIBUTES attr = {.Length = sizeof(attr), .ObjectName = &str, .Attributes = OBJ_CASE_INSENSITIVE};
    LARGE_INTEGER soon = {.QuadPart = -100000};
    HANDLE alpc = NULL, named = NULL, other = NULL;
    BYTE message[256];
    SIZE_T size = sizeof(message);
    BOOLEAN was = 7;

    ok(make(&alpc, NULL, NULL) == 0 && alpc, "a port");
    ok(ASSOC(packet, alpc, 20) == 0 && !was && next(0, 50), "it is waited for");
    ok(cancel(packet, TRUE) == 0, "and no more");
    ok(receive(alpc, 0, NULL, NULL, message, &size, NULL, &soon) == STATUS_TIMEOUT, "no message");
    ok(make(&named, &attr, NULL) == 0 && named, "a port with a name");
    ok(make(&other, &attr, NULL) == (NTSTATUS)0xC0000035 && !other, "the name is taken");
    ok(join(&other, &no, NULL, NULL, 0, NULL, NULL, NULL, NULL, NULL, &soon) == (NTSTATUS)0xC0000034, "no such port");
    ok(begin(0xe0000000, message, sizeof(message), &size) == 0 && size == 96, "attributes of a message");
    ok(part(message, 0x40000000) == message + 32 && !part(message, 0x10000000), "and where they are");
    CloseHandle(alpc);
    CloseHandle(named);
}

int main(void)
{
    HMODULE nt = GetModuleHandleA("ntdll");
    create_t create = (create_t)(void *)GetProcAddress(nt, "NtCreateWaitCompletionPacket");
    assoc_t assoc = (assoc_t)(void *)GetProcAddress(nt, "NtAssociateWaitCompletionPacket");
    cancel_t cancel = (cancel_t)(void *)GetProcAddress(nt, "NtCancelWaitCompletionPacket");
    HANDLE a, b, automatic, manual, sem, timer;
    LARGE_INTEGER due;
    BOOLEAN was;
    DWORD t, info;
    int i, all;

    setvbuf(stdout, NULL, _IONBF, 0);
    if (!create || !assoc || !cancel) { printf("wp: missing\n"); return 1; }
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1);
    automatic = CreateEventA(NULL, FALSE, FALSE, NULL);
    manual = CreateEventA(NULL, TRUE, TRUE, NULL);
    sem = CreateSemaphoreA(NULL, 0, 10, NULL);
    timer = CreateWaitableTimerA(NULL, FALSE, NULL);
    ok(create(&a, MAXIMUM_ALLOWED, NULL) == 0 && a, "create");
    ok(create(&b, MAXIMUM_ALLOWED, NULL) == 0 && b && b != a, "create another");
    ok(GetHandleInformation(a, &info), "a handle");

    was = 7;
    ok(ASSOC(a, automatic, 1) == 0 && was == FALSE, "associate, not signaled");
    ok(next(0, 100), "nothing before the signal");
    ok(ASSOC(a, automatic, 9) == (NTSTATUS)0xC00000EF, "associated already");
    SetEvent(automatic);
    ok(next(1, 2000), "the message of the event");
    ok(WaitForSingleObject(automatic, 0) == WAIT_TIMEOUT, "the signal was taken");
    SetEvent(automatic);
    ok(next(0, 100), "one message for one association");
    ok(ASSOC(a, automatic, 2) == 0 && was == TRUE, "associate, signaled already");
    ok(next(2, 0), "its message is there at once");
    ok(WaitForSingleObject(automatic, 0) == WAIT_TIMEOUT, "and the signal taken");

    ok(ASSOC(a, automatic, 3) == 0, "again");
    ok(ASSOC(b, manual, 4) == 0 && was == TRUE && next(4, 0), "a manual event");
    ok(WaitForSingleObject(manual, 0) == WAIT_OBJECT_0, "which stays set");
    ok(cancel(a, FALSE) == 0, "cancel");
    SetEvent(automatic);
    ok(next(0, 150), "nothing after cancelling");
    ok(WaitForSingleObject(automatic, 0) == WAIT_OBJECT_0, "the signal is still there");
    ok(cancel(a, FALSE) == (NTSTATUS)0xC0000120, "nothing to cancel");

    ok(ASSOC(a, manual, 5) == 0 && ASSOC(b, manual, 6) == 0, "two messages in the port");
    ok(cancel(a, FALSE) == STATUS_PENDING, "posted already");
    ok(cancel(a, TRUE) == 0, "taken back");
    ok(next(6, 0) && next(0, 0), "the other one stays");

    ok(ASSOC(a, sem, 7) == 0 && !was, "a semaphore");
    ReleaseSemaphore(sem, 2, NULL);
    ok(next(7, 2000), "its message");
    ok(WaitForSingleObject(sem, 0) == WAIT_OBJECT_0 && WaitForSingleObject(sem, 0) == WAIT_TIMEOUT, "one taken of two");
    due.QuadPart = -500000;
    SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE);
    ok(ASSOC(a, timer, 8) == 0 && next(8, 2000), "a timer");

    for (i = all = 0, t = GetTickCount(); i < 500; i++)
    {
        if (ASSOC(a, automatic, 100 + i) || was) break;
        SetEvent(automatic);
        all += next(100 + i, 2000);
    }
    ok(all == 500, "five hundred in a row");
    printf("wp: 500 waits in %lu ms\n", GetTickCount() - t);

    ok(ASSOC(b, automatic, 10) == 0, "a packet to close");
    CloseHandle(b);
    SetEvent(automatic);
    ok(next(0, 150), "closed: no message");
    ok(ASSOC(b, automatic, 11) == (NTSTATUS)0xC0000008, "closed: not a packet");
    ok(cancel(manual, TRUE) == (NTSTATUS)0xC0000008, "an event is not a packet");
    ResetEvent(automatic);
    ok(ASSOC(a, automatic, 12) == 0, "a target to close");
    CloseHandle(automatic);
    ok(next(0, 50) && cancel(a, TRUE) == 0, "it goes on waiting");
    for (i = 0; i < 300; i++) if (create(&b, MAXIMUM_ALLOWED, NULL) || !CloseHandle(b)) break;
    ok(i == 300, "three hundred made and closed");
    ok(ASSOC(a, manual, 13) == 0 && next(13, 0), "the first one still works");
    ports(a, assoc, cancel);
    printf("wp: %d checks, %d bad\n", checks, bad);
    return bad != 0;
}
