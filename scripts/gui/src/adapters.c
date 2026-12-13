/* Prints what GetAdaptersAddresses returns (Node's os.networkInterfaces,
 * used by Visual Studio Code, failed with error 2). */
#include <winsock2.h>
#include <iphlpapi.h>
#include <stdio.h>
#include <stdlib.h>

int main(void)
{
    ULONG len = 0, r, fam[] = {AF_UNSPEC, AF_INET, AF_INET6};
    int i;

    setvbuf(stdout, NULL, _IONBF, 0);
    for (i = 0; i < 3; i++) {
        IP_ADAPTER_ADDRESSES *a, *p;
        len = 0;
        r = GetAdaptersAddresses(fam[i], GAA_FLAG_INCLUDE_PREFIX, NULL, NULL, &len);
        printf("adapters: family %lu size query %lu len %lu\n", fam[i], r, len);
        if (r != ERROR_BUFFER_OVERFLOW) continue;
        a = malloc(len);
        r = GetAdaptersAddresses(fam[i], GAA_FLAG_INCLUDE_PREFIX, NULL, a, &len);
        printf("adapters: family %lu result %lu\n", fam[i], r);
        for (p = r ? NULL : a; p; p = p->Next)
            printf("adapters: %s type %lu oper %d unicast %s\n", p->AdapterName, p->IfType, p->OperStatus,
                   p->FirstUnicastAddress ? "yes" : "no");
        free(a);
    }
    printf("adapters-done\n");
    return 0;
}
