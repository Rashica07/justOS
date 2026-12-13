/* TCP over the loopback the way Steam's client talks to its web helper:
 * non-blocking sockets driven by WSAEventSelect, a listening socket with
 * SOMAXCONN_HINT, FD_ACCEPT, FD_CONNECT, FD_READ and FD_CLOSE. Prints each
 * step and "looptcp-ok" when a message went both ways. */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <stdio.h>

static int wait_ev(SOCKET s, HANDLE ev, long bit, const char *what)
{
    WSANETWORKEVENTS ne;
    DWORD t0 = GetTickCount();
    for (;;) {
        DWORD r = WaitForSingleObject(ev, 5000);
        if (r != WAIT_OBJECT_0) {
            printf("%s: no event in 5 s\n", what);
            return -1;
        }
        if (WSAEnumNetworkEvents(s, ev, &ne)) {
            printf("%s: WSAEnumNetworkEvents %d\n", what, WSAGetLastError());
            return -1;
        }
        if (ne.lNetworkEvents & bit) {
            int b = 0;
            while (!((1L << b) & bit)) b++;
            printf("%s: events %#lx after %lu ms, error %d\n", what, ne.lNetworkEvents, GetTickCount() - t0, ne.iErrorCode[b]);
            return ne.iErrorCode[b];
        }
        printf("%s: other events %#lx\n", what, ne.lNetworkEvents);
    }
}

int main(void)
{
    WSADATA wd;
    struct sockaddr_in a = {0};
    int len = sizeof(a), n;
    char buf[64];
    SOCKET l, c, s;
    HANDLE el = WSACreateEvent(), ec = WSACreateEvent(), es = WSACreateEvent();
    WSAStartup(MAKEWORD(2, 2), &wd);
    setvbuf(stdout, NULL, _IONBF, 0);

    l = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(l, (struct sockaddr *)&a, sizeof(a)) || getsockname(l, (struct sockaddr *)&a, &len)) {
        printf("bind: %d\n", WSAGetLastError());
        return 1;
    }
    if (listen(l, -512)) {
        printf("listen: %d\n", WSAGetLastError());
        return 1;
    }
    printf("listening on port %d\n", ntohs(a.sin_port));
    WSAEventSelect(l, el, FD_ACCEPT);

    c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    WSAEventSelect(c, ec, FD_CONNECT);
    if (connect(c, (struct sockaddr *)&a, sizeof(a)) == 0)
        printf("connect: at once\n");
    else
        printf("connect: %d\n", WSAGetLastError());
    if (wait_ev(c, ec, FD_CONNECT, "client FD_CONNECT"))
        return 1;
    if (wait_ev(l, el, FD_ACCEPT, "server FD_ACCEPT"))
        return 1;
    s = accept(l, NULL, NULL);
    if (s == INVALID_SOCKET) {
        printf("accept: %d\n", WSAGetLastError());
        return 1;
    }
    WSAEventSelect(s, es, FD_READ | FD_CLOSE);
    WSAEventSelect(c, ec, FD_READ | FD_CLOSE);
    n = send(c, "ping", 4, 0);
    printf("client send: %d (%d)\n", n, n < 0 ? WSAGetLastError() : 0);
    if (wait_ev(s, es, FD_READ, "server FD_READ"))
        return 1;
    n = recv(s, buf, sizeof(buf), 0);
    printf("server recv: %d\n", n);
    n = send(s, "pong", 4, 0);
    printf("server send: %d (%d)\n", n, n < 0 ? WSAGetLastError() : 0);
    if (wait_ev(c, ec, FD_READ, "client FD_READ"))
        return 1;
    n = recv(c, buf, sizeof(buf), 0);
    printf("client recv: %d\n", n);
    closesocket(c);
    if (wait_ev(s, es, FD_CLOSE, "server FD_CLOSE"))
        return 1;
    printf("loop%s-ok\n", "tcp");
    return 0;
}
