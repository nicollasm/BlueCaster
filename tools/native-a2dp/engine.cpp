// Foreground-only host for the Apache-2.0 ldac-a2dp-windows session.
// No service registration, first-device fallback, WASAPI loopback or installer.
#include "svc.h"
#include <windows.h>
#include <shlobj.h>
#include <cstdio>
#include <filesystem>
#include <iostream>

static std::atomic<bool> stopped{false};

// This process owns the lock for the whole lifetime of the audio session,
// including shutdown after a Ctrl+C or the loss of the launching CLI.
static bool claimSession()
{
    HANDLE token;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token))
        return false;
    TOKEN_ELEVATION elevation{};
    DWORD size = 0;
    BOOL ok = GetTokenInformation(token, TokenElevation, &elevation, sizeof(elevation), &size);
    CloseHandle(token);
    if (!ok || elevation.TokenIsElevated)
        return false;
    PWSTR local = nullptr;
    if (FAILED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &local)))
        return false;
    const auto folder = std::filesystem::path(local) / L"BlueCaster" / L"native-a2dp";
    CoTaskMemFree(local);
    std::error_code ec;
    if (!std::filesystem::equivalent(folder, L".", ec) || ec)
        return false;
    // The handle is intentionally held until process teardown.
    HANDLE lock = CreateFileW(L"session.lock", GENERIC_WRITE, 0, nullptr, OPEN_ALWAYS,
                              FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
    return lock != INVALID_HANDLE_VALUE;
}

static BOOL WINAPI stopSession(DWORD)
{
    stopped = true;
    return TRUE;
}

int main(int argc, char **argv)
{
    if (argc != 2)
        return 2;
    const std::string mode = argv[1];
    SessionOptions options;
    options.watchSettings = false;
    if (mode == "--simulate") {
        options.address = "02:00:00:00:00:01";
        options.sinkKind = "null";
        options.source = "wav:tone.wav";
        options.dumpPath = "frames.ldac";
        options.seconds = 1.5;
    } else if (mode == "--device") {
        // The CLI sends the address on a private pipe, never the command line.
        char address[19];
        if (!std::cin.getline(address, sizeof(address)) || !ParseAddress(address) ||
            FormatAddress(ParseAddress(address)) != address)
            return 2;
        options.address = address;
        // The upstream session prints device addresses to stdout.
        FILE *discard = nullptr;
        if (freopen_s(&discard, "NUL", "w", stdout) != 0)
            return 1;
        options.source = "endpoint";
        options.sinkKind = "driver";
    } else {
        return 2;
    }

    // Accept only a small flat device profile. Bound the parser's recursion.
    char json[2048];
    if (!std::cin.getline(json, sizeof(json)))
        return 2;
    options.request = json;
    size_t braces = 0;
    for (char c : options.request) {
        if (c == '[' || (c == '{' && ++braces > 3))
            return 2;
    }
    if (mode == "--device" && !claimSession())
        return 1;
    if (!SetConsoleCtrlHandler(stopSession, TRUE))
        return 1;
    std::string reason;
    auto end = RunSession(options, stopped, reason);
    if ((end == SessionEnd::Finished && mode == "--simulate") || end == SessionEnd::Stopped)
        return 0;
    std::cerr << "Native session stopped: " << SessionEndName(end) << "\n";
    return 1;
}
