#include <assert.h>
#include <wchar.h>
typedef enum { RoleA2dp, RoleAvrcp, RoleIdle } DEVICE_ROLE;
#include "models.h"
#include "profile.h"

#define ID(uuid) L"BTHENUM\\{0000" uuid L"-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0DF0\0"
#define MATCH(list) Xm5Role(list, sizeof(list) / sizeof(wchar_t), &role)

int main(void)
{
    DEVICE_ROLE role;
    assert(MATCH(ID(L"110B")) && role == RoleA2dp);
    assert(MATCH(L"other\0" ID(L"110E")) && role == RoleAvrcp);
    assert(MATCH(ID(L"110C")) && role == RoleIdle);
    assert(!MATCH(ID(L"110B") ID(L"110E")));
    assert(!MATCH(ID(L"111E")));  // hands-free
    assert(!MATCH(L"USB\\VID_8087&PID_0032\0"));
    assert(!MATCH(L"BTHENUM\\{0000110b-0000-1000-8000-00805f9b34fb}\0"));
    assert(!MATCH(L"BTHENUM\\{0000110b-0000-1000-8000-00805f9b34fb}_VID&000102b0_PID&0000\0"));
    assert(!Xm5Role(ID(L"110B"), 3, &role));
    assert(!Xm5Role(L"", 0, &role));
    return 0;
}
