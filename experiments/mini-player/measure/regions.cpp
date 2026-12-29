// Says what the committed memory of a process is made of, as VMMap does.
//
//   regions <pid> [all]
//
// Of files that are mapped, only what the process could change counts: the rest is shared with others and
// can be read again from the disk.

#define UNICODE
#define _UNICODE
#define NOMINMAX
#include <windows.h>
#include <winternl.h>
#include <psapi.h>
#include <tlhelp32.h>
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <string>
#include <vector>

#pragma comment(lib, "psapi")
#pragma comment(lib, "ntdll")

struct Sum {
    double commit = 0, resident = 0;
    int count = 0;
};

static double resident_of(HANDLE process, char* start, size_t size) {
    size_t pages = size / 4096;
    std::vector<PSAPI_WORKING_SET_EX_INFORMATION> about(pages);
    for (size_t i = 0; i < pages; i++) about[i].VirtualAddress = start + i * 4096;
    QueryWorkingSetEx(process, about.data(), (DWORD)(pages * sizeof about[0]));
    size_t own = 0;
    for (auto& page : about) own += page.VirtualAttributes.Valid && !page.VirtualAttributes.Shared;
    return own * 4096 / 1048576.0;
}

int main(int count, char** given) {
    DWORD pid = (DWORD)atoi(given[1]);
    bool all = count > 2;
    HANDLE process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid);
    if (!process) return 1;

    // The heaps are listed in the process' own block.
    PROCESS_BASIC_INFORMATION basic{};
    NtQueryInformationProcess(process, ProcessBasicInformation, &basic, sizeof basic, nullptr);
    std::map<void*, int> heaps;
    ULONG number = 0;
    void* list = nullptr;
    ReadProcessMemory(process, (char*)basic.PebBaseAddress + 0xE8, &number, 4, nullptr);
    ReadProcessMemory(process, (char*)basic.PebBaseAddress + 0xF0, &list, 8, nullptr);
    std::vector<void*> bases(number);
    ReadProcessMemory(process, list, bases.data(), number * 8, nullptr);
    for (auto base : bases) heaps[base] = 1;

    std::map<void*, std::wstring> stacks;
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    THREADENTRY32 entry{sizeof entry};
    for (BOOL more = Thread32First(snapshot, &entry); more; more = Thread32Next(snapshot, &entry)) {
        if (entry.th32OwnerProcessID != pid) continue;
        HANDLE thread = OpenThread(THREAD_QUERY_INFORMATION, FALSE, entry.th32ThreadID);
        struct { NTSTATUS status; void* teb; CLIENT_ID id; ULONG_PTR mask; LONG priority, base; } info{};
        NtQueryInformationThread(thread, (THREADINFOCLASS)0, &info, sizeof info, nullptr);
        void* stack = nullptr;
        ReadProcessMemory(process, (char*)info.teb + 0x1478, &stack, 8, nullptr);
        stacks[stack] = L"";
        CloseHandle(thread);
    }

    std::map<std::wstring, Sum> kinds, images;
    struct Large { double commit, resident; void* base; DWORD protect; };
    std::vector<Large> others;
    std::map<void*, Large> by_allocation;
    MEMORY_BASIC_INFORMATION region;
    double total = 0;
    for (char* at = nullptr; VirtualQueryEx(process, at, &region, sizeof region); at = (char*)region.BaseAddress + region.RegionSize) {
        if (region.State != MEM_COMMIT) continue;
        double size = region.RegionSize / 1048576.0;
        DWORD protect = region.Protect & 0xff;
        bool writable = protect == PAGE_READWRITE || protect == PAGE_WRITECOPY || protect == PAGE_EXECUTE_READWRITE || protect == PAGE_EXECUTE_WRITECOPY;
        std::wstring kind;
        if (region.Type == MEM_IMAGE) {
            double own = resident_of(process, (char*)region.BaseAddress, region.RegionSize);
            wchar_t name[MAX_PATH] = L"?";
            GetMappedFileNameW(process, region.AllocationBase, name, MAX_PATH);
            std::wstring file = wcsrchr(name, '\\') ? wcsrchr(name, '\\') + 1 : name;
            if (writable) {
                images[file].commit += size;
                kinds[L"image data"].commit += size;
                total += size;
            }
            images[file].resident += own;
            kinds[L"image data"].resident += own;
            continue;
        }
        double own = resident_of(process, (char*)region.BaseAddress, region.RegionSize);
        if (region.Type == MEM_MAPPED) {
            kinds[L"shared or mapped (not counted)"].commit += size;
            kinds[L"shared or mapped (not counted)"].resident += own;
            continue;
        }
        total += size;
        kind = heaps.count(region.AllocationBase) ? L"heap" : stacks.count(region.AllocationBase) ? L"stack" : L"other private";
        kinds[kind].commit += size;
        kinds[kind].resident += own;
        kinds[kind].count++;
        if (kind == L"other private") {
            auto& sum = by_allocation[region.AllocationBase];
            sum.commit += size;
            sum.resident += own;
            sum.base = region.AllocationBase;
            sum.protect = region.Protect;
        }
    }
    PROCESS_MEMORY_COUNTERS_EX memory{};
    GetProcessMemoryInfo(process, (PROCESS_MEMORY_COUNTERS*)&memory, sizeof memory);
    wprintf(L"commit %.2f MB, of which found %.2f; %zu heaps, %zu threads\n", memory.PrivateUsage / 1048576.0, total, heaps.size(), stacks.size());
    for (auto& [name, sum] : kinds) wprintf(L"  %-34ls %8.2f MB, resident %7.2f, %d regions\n", name.c_str(), sum.commit, sum.resident, sum.count);
    std::vector<std::pair<std::wstring, Sum>> sorted(images.begin(), images.end());
    std::sort(sorted.begin(), sorted.end(), [](auto& a, auto& b) { return a.second.commit > b.second.commit; });
    wprintf(L"image data by file (%zu files):\n", sorted.size());
    for (size_t i = 0; i < sorted.size() && i < (all ? 60u : 14u); i++) wprintf(L"  %-34ls %8.3f MB, resident %7.3f\n", sorted[i].first.c_str(), sorted[i].second.commit, sorted[i].second.resident);
    for (auto& [_, one] : by_allocation) others.push_back(one);
    std::sort(others.begin(), others.end(), [](auto& a, auto& b) { return a.commit > b.commit; });
    wprintf(L"largest other private allocations (%zu):\n", others.size());
    for (size_t i = 0; i < others.size() && i < (all ? 40u : 14u); i++) wprintf(L"  %p %8.2f MB, resident %7.2f, protect 0x%lx\n", others[i].base, others[i].commit, others[i].resident, others[i].protect);
}
