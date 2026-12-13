/* Accepts connections on 127.0.0.1:8765 and never answers them: a web font
 * that never arrives (fontpage.c). Prints "hang-listening". */
#include <winsock2.h>
#include <stdio.h>

int main(void)
{
    WSADATA wsa;
    SOCKET s, c[64];
    struct sockaddr_in a = {0};
    int n = 0;

    WSAStartup(MAKEWORD(2, 2), &wsa);
    s = socket(AF_INET, SOCK_STREAM, 0);
    a.sin_family = AF_INET;
    a.sin_port = htons(8765);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(s, (struct sockaddr *)&a, sizeof(a)) || listen(s, 16)) {
        printf("hang: cannot listen (%d)\n", WSAGetLastError());
        return 1;
    }
    printf("hang-listening\n");
    fflush(stdout);
    while (n < 64 && (c[n] = accept(s, NULL, NULL)) != INVALID_SOCKET) {
        printf("hang: connection %d\n", ++n);
        fflush(stdout);
    }
    Sleep(INFINITE);
    return 0;
}
