/* S2 spike probe: load EZVIZ Studio's installed netstream DLLs IN PLACE from a fresh
 * 32-bit process and report what loads. Throwaway spike code.
 *
 *   probe.exe sandbox <cmd> [args]   relaunch self at LOW integrity (cannot write into
 *                                    medium-IL folders such as the Studio install)
 *   probe.exe load <dll-path>...     load each DLL by full path, list loaded modules
 *   probe.exe exports-call <dll> <fn> call a no-arg export (e.g. version getters)
 *
 * Search order: SetDefaultDllDirectories(DEFAULT_DIRS) + AddDllDirectory(netstream dir),
 * and LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | DEFAULT_DIRS), so the cwd and
 * PATH are never searched and nothing is copied.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <psapi.h>
#include <sddl.h>
#include <stdio.h>
#include <wchar.h>

#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "psapi.lib")

static int sandbox(int argc, wchar_t **argv) {
    HANDLE tok = NULL, dup = NULL;
    PSID sid = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY |
                          TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY, &tok) ||
        !DuplicateTokenEx(tok, 0, NULL, SecurityImpersonation, TokenPrimary, &dup) ||
        !ConvertStringSidToSidW(L"S-1-16-4096", &sid)) { /* Low mandatory level */
        fprintf(stderr, "sandbox: token setup failed %lu\n", GetLastError());
        return 90;
    }
    TOKEN_MANDATORY_LABEL tml = {0};
    tml.Label.Attributes = SE_GROUP_INTEGRITY;
    tml.Label.Sid = sid;
    if (!SetTokenInformation(dup, TokenIntegrityLevel, &tml,
                             sizeof(tml) + GetLengthSid(sid))) {
        fprintf(stderr, "sandbox: set IL failed %lu\n", GetLastError());
        return 91;
    }
    wchar_t self[MAX_PATH];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    static wchar_t cmd[8192];
    _snwprintf(cmd, 8191, L"\"%s\"", self);
    for (int i = 2; i < argc; i++) {
        wcsncat(cmd, L" \"", 8191 - wcslen(cmd));
        wcsncat(cmd, argv[i], 8191 - wcslen(cmd));
        wcsncat(cmd, L"\"", 8191 - wcslen(cmd));
    }
    STARTUPINFOW si = {sizeof(si)};
    PROCESS_INFORMATION pi;
    if (!CreateProcessAsUserW(dup, NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        fprintf(stderr, "sandbox: CreateProcessAsUser failed %lu\n", GetLastError());
        return 92;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("[sandbox] child exit code %lu (0x%08lX)\n", code, code);
    return (int)code;
}

static void print_il(void) {
    HANDLE tok;
    BYTE buf[256];
    DWORD len;
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok) &&
        GetTokenInformation(tok, TokenIntegrityLevel, buf, sizeof(buf), &len)) {
        PSID sid = ((TOKEN_MANDATORY_LABEL *)buf)->Label.Sid;
        DWORD rid = *GetSidSubAuthority(sid, *GetSidSubAuthorityCount(sid) - 1);
        printf("[probe] integrity RID 0x%lX (%s), pointer size %u\n", rid,
               rid == 0x1000 ? "LOW" : rid == 0x2000 ? "MEDIUM" : "other",
               (unsigned)sizeof(void *));
    }
}

static void list_modules(void) {
    HMODULE mods[1024];
    DWORD need;
    if (!EnumProcessModules(GetCurrentProcess(), mods, sizeof(mods), &need)) return;
    for (DWORD i = 0; i < need / sizeof(HMODULE); i++) {
        wchar_t p[MAX_PATH];
        if (GetModuleFileNameW(mods[i], p, MAX_PATH)) wprintf(L"  module %s\n", p);
    }
}

static void setup_search(const wchar_t *dll) {
    SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    wchar_t dir[MAX_PATH];
    wcsncpy(dir, dll, MAX_PATH - 1);
    dir[MAX_PATH - 1] = 0;
    wchar_t *slash = wcsrchr(dir, L'\\');
    if (slash) *slash = 0;
    AddDllDirectory(dir);
    /* Extra dirs (e.g. the Studio root for libcurl/openssl), semicolon separated. */
    static wchar_t extra[4096];
    if (GetEnvironmentVariableW(L"S2_EXTRA_DIRS", extra, 4096)) {
        wchar_t *ctx = NULL;
        for (wchar_t *d = wcstok(extra, L";", &ctx); d; d = wcstok(NULL, L";", &ctx)) {
            if (!AddDllDirectory(d)) wprintf(L"[probe] AddDllDirectory %s failed\n", d);
            else wprintf(L"[probe] extra dll dir %s\n", d);
        }
    }
}

static HMODULE load(const wchar_t *dll) {
    HMODULE h = LoadLibraryExW(dll, NULL, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR |
                                              LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    if (!h) wprintf(L"[probe] LoadLibraryEx %s FAILED err=%lu\n", dll, GetLastError());
    else wprintf(L"[probe] loaded %s at %p\n", dll, (void *)h);
    return h;
}

int wmain(int argc, wchar_t **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) { fprintf(stderr, "usage: see source\n"); return 2; }
    if (!wcscmp(argv[1], L"sandbox")) return sandbox(argc, argv);
    print_il();
    wchar_t cwd[MAX_PATH];
    GetCurrentDirectoryW(MAX_PATH, cwd);
    wprintf(L"[probe] cwd %s\n", cwd);
    if (!wcscmp(argv[1], L"load")) {
        int fails = 0;
        if (argc > 2) setup_search(argv[2]);
        for (int i = 2; i < argc; i++) if (!load(argv[i])) fails++;
        list_modules();
        return fails;
    }
    if (!wcscmp(argv[1], L"exports-call") && argc >= 4) {
        setup_search(argv[2]);
        HMODULE h = load(argv[2]);
        if (!h) return 3;
        char fn[256];
        WideCharToMultiByte(CP_ACP, 0, argv[3], -1, fn, sizeof(fn), NULL, NULL);
        FARPROC f = GetProcAddress(h, fn);
        if (!f) { printf("[probe] no export %s\n", fn); return 4; }
        int r = ((int(__cdecl *)(void))f)();
        printf("[probe] %s() = %d (0x%08X)\n", fn, r, r);
        return 0;
    }
    if (!wcscmp(argv[1], L"cas-init") && argc >= 3) {
        /* No credentials: version, InitLib, GetLastError, FiniLib. Logging to stdout only. */
        setup_search(argv[2]);
        HMODULE h = load(argv[2]);
        if (!h) return 3;
        typedef int(__cdecl * fn0)(void);
        typedef int(__stdcall * fnlog)(int, int);
        typedef const char *(__stdcall * fnver)(void);
        fnlog setlog = (fnlog)GetProcAddress(h, "CASClient_setLogPrint");
        fnver ver = (fnver)GetProcAddress(h, "_CASClient_GetVersion@0");
        fn0 init = (fn0)GetProcAddress(h, "CASClient_InitLib");
        fn0 fini = (fn0)GetProcAddress(h, "CASClient_FiniLib");
        fn0 lasterr = (fn0)GetProcAddress(h, "CASClient_GetLastError");
        if (!setlog || !ver || !init || !fini || !lasterr) { printf("[probe] missing export\n"); return 4; }
        setlog(1, 0);
        printf("[probe] CASClient version: %s\n", ver());
        int r = init();
        printf("[probe] CASClient_InitLib() = %d, GetLastError = %d\n", r, lasterr());
        Sleep(3000); /* let worker threads start; observe network/log side effects */
        r = fini();
        printf("[probe] CASClient_FiniLib() = %d\n", r);
        return 0;
    }
    return 2;
}
