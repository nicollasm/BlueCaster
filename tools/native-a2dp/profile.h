// The IDs are generated from the same model table as the INF.
// Reject incomplete MULTI_SZ values, unknown profiles and conflicting roles.
static int Xm5Role(const wchar_t *ids, size_t count, DEVICE_ROLE *out)
{
    int found = 0;
    if (count < 2 || ids[count - 1] || ids[count - 2])
        return 0;
    while (*ids) {
        for (size_t i = 0; i < sizeof(xm5Profiles) / sizeof(xm5Profiles[0]); ++i) {
            if (!_wcsicmp(ids, xm5Profiles[i].id)) {
                if (found && *out != xm5Profiles[i].role)
                    return 0;
                *out = xm5Profiles[i].role;
                found = 1;
            }
        }
        ids += wcslen(ids) + 1;
    }
    return found;
}
