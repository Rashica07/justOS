/* TCP over the loopback the way Steam's client accepts its web helper:
 * a listening socket on a completion port with 16 AcceptEx posted ahead,
 * then a client that connects. Prints each step and "loopacc-ok" when the
 * accept completed and a message went both ways. With "x" as argument the
 * client is another process (this program run with "c PORT") that connects
 * without blocking and waits with select, as Chromium does; then it prints
 * "loopaccx-ok". */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <mswsock.h>
#include <stdio.h>
#include <stdlib.h>

#define N 16

static int client(int port)
{
    struct sockaddr_in a = {0};
    u_long nb = 1;
    fd_set w, e;
    struct timeval tv = {5, 0};
    char buf[16];
    DWORD t0 = GetTickCount();
    SOCKET c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    int n;

    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    a.sin_port = htons(port);
    ioctlsocket(c, FIONBIO, &nb);
    if (!connect(c, (struct sockaddr *)&a, sizeof(a)))
        printf("child: connected at once\n");
    else if (WSAGetLastError() != WSAEWOULDBLOCK) {
        printf("child: connect %d\n", WSAGetLastError());
        return 1;
    }
    FD_ZERO(&w); FD_SET(c, &w);
    FD_ZERO(&e); FD_SET(c, &e);
    n = select(0, NULL, &w, &e, &tv);
    printf("child: select %d (writable %d, error %d) after %lu ms\n", n, FD_ISSET(c, &w), FD_ISSET(c, &e), GetTickCount() - t0);
    if (n != 1 || !FD_ISSET(c, &w))
        return 1;
    send(c, "ping", 4, 0);
    FD_ZERO(&w); FD_SET(c, &w);
    tv.tv_sec = 5;
    n = select(0, &w, NULL, NULL, &tv);
    n = n == 1 ? recv(c, buf, sizeof(buf), 0) : -1;
    printf("child: got %d bytes\n", n);
    return n == 4 ? 0 : 1;
}

int main(int argc, char **argv)
{
    WSADATA wd;
    struct sockaddr_in a = {0};
    int len = sizeof(a), i, n;
    char buf[64], addrs[N][2 * (sizeof(struct sockaddr_in6) + 16)];
    SOCKET l, c, acc[N];
    OVERLAPPED ov[N];
    LPFN_ACCEPTEX acceptex;
    GUID g = WSAID_ACCEPTEX;
    DWORD got, t0;
    ULONG_PTR key;
    OVERLAPPED *done;
    HANDLE port;

    WSAStartup(MAKEWORD(2, 2), &wd);
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 2 && argv[1][0] == 'c')
        return client(atoi(argv[2]));
    l = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(l, (struct sockaddr *)&a, sizeof(a)) || listen(l, SOMAXCONN)) {
        printf("bind/listen %d\n", WSAGetLastError());
        return 1;
    }
    getsockname(l, (struct sockaddr *)&a, &len);
    printf("listening on port %d\n", ntohs(a.sin_port));
    if (WSAIoctl(l, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof(g), &acceptex, sizeof(acceptex), &got, NULL, NULL)) {
        printf("no AcceptEx %d\n", WSAGetLastError());
        return 1;
    }
    port = CreateIoCompletionPort((HANDLE)l, NULL, 1, 0);
    for (i = 0; i < N; i++) {
        acc[i] = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
        memset(&ov[i], 0, sizeof(ov[i]));
        if (!acceptex(l, acc[i], addrs[i], 0, sizeof(addrs[i]) / 2, sizeof(addrs[i]) / 2, &got, &ov[i])
            && WSAGetLastError() != ERROR_IO_PENDING) {
            printf("AcceptEx %d: error %d\n", i, WSAGetLastError());
            return 1;
        }
    }
    printf("%d AcceptEx pending\n", N);
    if (argc > 1 && argv[1][0] == 'x') {
        STARTUPINFOA si = {sizeof(si)};
        PROCESS_INFORMATION pi;
        char cmd[MAX_PATH + 32], self[MAX_PATH];
        DWORD code = 1;

        GetModuleFileNameA(NULL, self, sizeof(self));
        sprintf(cmd, "\"%s\" c %d", self, ntohs(a.sin_port));
        t0 = GetTickCount();
        if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
            printf("CreateProcess %lu\n", GetLastError());
            return 1;
        }
        if (!GetQueuedCompletionStatus(port, &got, &key, &done, 15000)) {
            printf("no accept completion in 15 s (error %lu)\n", GetLastError());
            return 1;
        }
        i = (int)(done - ov);
        printf("accept %d completed after %lu ms, status %#lx\n", i, GetTickCount() - t0, (unsigned long)done->Internal);
        setsockopt(acc[i], SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l, sizeof(l));
        n = recv(acc[i], buf, sizeof(buf), 0);
        printf("server got %d bytes\n", n);
        send(acc[i], "pong", 4, 0);
        WaitForSingleObject(pi.hProcess, 15000);
        GetExitCodeProcess(pi.hProcess, &code);
        printf("child exit %lu\n", code);
        if (!code && n == 4)
            printf("loopaccx-%s\n", "ok");
        return 0;
    }
    c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    t0 = GetTickCount();
    if (connect(c, (struct sockaddr *)&a, sizeof(a))) {
        printf("connect %d\n", WSAGetLastError());
        return 1;
    }
    printf("client connected after %lu ms\n", GetTickCount() - t0);
    if (!GetQueuedCompletionStatus(port, &got, &key, &done, 5000)) {
        printf("no accept completion in 5 s (error %lu, overlapped %p)\n", GetLastError(), done);
        for (i = 0; i < N; i++)
            printf("  accept %d: Internal %#lx\n", i, (unsigned long)ov[i].Internal);
        return 1;
    }
    i = (int)(done - ov);
    printf("accept %d completed after %lu ms, status %#lx\n", i, GetTickCount() - t0, (unsigned long)done->Internal);
    setsockopt(acc[i], SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l, sizeof(l));
    send(c, "ping", 4, 0);
    n = recv(acc[i], buf, sizeof(buf), 0);
    printf("server got %d bytes\n", n);
    send(acc[i], "pong", 4, 0);
    n = recv(c, buf, sizeof(buf), 0);
    printf("client got %d bytes\n", n);
    if (n == 4)
        printf("loopacc-%s\n", "ok");
    return 0;
}
