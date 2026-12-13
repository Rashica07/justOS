/* Connects to itself on 127.0.0.1 and lists the TCP table with the owner of
 * each connection (GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL), as Steam
 * does to check that the program on the other end of its loopback socket is
 * its own steamwebhelper. Prints "tcptable: ..." lines, then "tcptable-done". */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <stdio.h>
#include <stdlib.h>

static void row(const MIB_TCPROW_OWNER_PID *r)
{
    struct in_addr l, rem;
    char ls[32], rs[32];
    l.s_addr = r->dwLocalAddr;
    rem.s_addr = r->dwRemoteAddr;
    strcpy(ls, inet_ntoa(l));
    strcpy(rs, inet_ntoa(rem));
    printf("tcptable: %s:%u -> %s:%u state %lu pid %lu\n", ls, ntohs((u_short)r->dwLocalPort), rs,
           ntohs((u_short)r->dwRemotePort), r->dwState, r->dwOwningPid);
}

int main(void)
{
    WSADATA wsa;
    SOCKET srv, cli, acc;
    struct sockaddr_in a;
    int len = sizeof(a);
    DWORD size = 0, ret, i;
    MIB_TCPTABLE_OWNER_PID *t;

    WSAStartup(MAKEWORD(2, 2), &wsa);
    printf("tcptable: my pid %lu\n", GetCurrentProcessId());
    srv = socket(AF_INET, SOCK_STREAM, 0);
    memset(&a, 0, sizeof(a));
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    bind(srv, (struct sockaddr *)&a, sizeof(a));
    listen(srv, 4);
    getsockname(srv, (struct sockaddr *)&a, &len);
    printf("tcptable: listening on port %u\n", ntohs(a.sin_port));
    cli = socket(AF_INET, SOCK_STREAM, 0);
    printf("tcptable: connect %d\n", connect(cli, (struct sockaddr *)&a, sizeof(a)));
    acc = accept(srv, NULL, NULL);
    printf("tcptable: accept %s\n", acc == INVALID_SOCKET ? "failed" : "ok");
    len = sizeof(a);
    getsockname(cli, (struct sockaddr *)&a, &len);
    printf("tcptable: client port %u\n", ntohs(a.sin_port));
    len = sizeof(a);
    getpeername(acc, (struct sockaddr *)&a, &len);
    printf("tcptable: server sees peer %s:%u\n", inet_ntoa(a.sin_addr), ntohs(a.sin_port));

    ret = GetExtendedTcpTable(NULL, &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
    printf("tcptable: size query %lu size %lu\n", ret, size);
    t = malloc(size + 4096);
    size += 4096;
    ret = GetExtendedTcpTable(t, &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
    printf("tcptable: GetExtendedTcpTable %lu rows %lu\n", ret, ret ? 0 : t->dwNumEntries);
    if (!ret) for (i = 0; i < t->dwNumEntries; i++) row(&t->table[i]);
    closesocket(acc);
    closesocket(cli);
    closesocket(srv);
    printf("tcptable-done\n");
    return 0;
}
