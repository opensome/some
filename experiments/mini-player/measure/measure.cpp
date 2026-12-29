// Measures what a running program takes from the computer, and prints it as one line of JSON.
//
//   measure <pid> <seconds> [mute] [follow] [trim]
//
// mute    keeps its sound out of the speakers. The decoding and the mixing stay the same.
// follow  keeps the program's window under the pointer, so that it shows its buttons, and puts it back.
// trim    empties its working set first: what comes back is what it really touches.
// threads says which threads woke up, on the error output.
//
// Memory is read ten times a second, and the median and the highest are given. All else is counted from
// the start to the end.

#define UNICODE
#define _UNICODE
#define NOMINMAX
#include <windows.h>
#include <winternl.h>
#include <psapi.h>
#include <pdh.h>
#include <pdhmsg.h>
#include <mmdeviceapi.h>
#include <audiopolicy.h>
#include <tlhelp32.h>
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#pragma comment(lib, "pdh")
#pragma comment(lib, "psapi")
#pragma comment(lib, "ole32")
#pragma comment(lib, "user32")
#pragma comment(lib, "ntdll")

namespace {

// PROCESS_MEMORY_COUNTERS_EX2, which older SDKs lack.
struct Counters {
    DWORD cb;
    DWORD PageFaultCount;
    SIZE_T PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage;
    SIZE_T QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage;
    SIZE_T PrivateUsage, PrivateWorkingSetSize;
    ULONG64 SharedCommitUsage;
};

// The parts of SYSTEM_PROCESS_INFORMATION and SYSTEM_THREAD_INFORMATION that winternl.h hides.
struct ThreadInfo {
    LARGE_INTEGER KernelTime, UserTime, CreateTime;
    ULONG WaitTime;
    PVOID StartAddress;
    CLIENT_ID ClientId;
    LONG Priority, BasePriority;
    ULONG ContextSwitches, ThreadState, WaitReason;
};

struct ProcessInfo {
    ULONG NextEntryOffset, NumberOfThreads;
    LARGE_INTEGER WorkingSetPrivateSize;
    ULONG HardFaultCount, NumberOfThreadsHighWatermark;
    ULONGLONG CycleTime;
    LARGE_INTEGER CreateTime, UserTime, KernelTime;
    UNICODE_STRING ImageName;
    LONG BasePriority;
    HANDLE UniqueProcessId;
    HANDLE InheritedFromUniqueProcessId;
    ULONG HandleCount, SessionId;
    ULONG_PTR UniqueProcessKey;
    SIZE_T PeakVirtualSize, VirtualSize;
    ULONG PageFaultCount;
    SIZE_T Memory[9];
    LARGE_INTEGER Io[6];
    ThreadInfo Threads[1];
};

struct Threads {
    ULONG count = 0;
    ULONG handles = 0;
    /// By thread, as those that end take their count with them
    std::map<ULONG_PTR, ULONG> switches;
};

Threads threads_of(DWORD pid) {
    static std::vector<char> buffer(1 << 20);
    ULONG needed = 0;
    while (NtQuerySystemInformation(SystemProcessInformation, buffer.data(), (ULONG)buffer.size(), &needed) == (NTSTATUS)0xC0000004L) {
        buffer.resize(needed + (1 << 16));
    }
    Threads found;
    for (auto at = buffer.data();;) {
        auto info = reinterpret_cast<ProcessInfo*>(at);
        if ((DWORD)(ULONG_PTR)info->UniqueProcessId == pid) {
            found.count = info->NumberOfThreads;
            found.handles = info->HandleCount;
            for (ULONG i = 0; i < info->NumberOfThreads; i++) {
                found.switches[(ULONG_PTR)info->Threads[i].ClientId.UniqueThread] = info->Threads[i].ContextSwitches;
            }
            break;
        }
        if (!info->NextEntryOffset) break;
        at += info->NextEntryOffset;
    }
    return found;
}

ULONG64 cpu_time(HANDLE process) {
    FILETIME made, ended, kernel, user;
    GetProcessTimes(process, &made, &ended, &kernel, &user);
    auto number = [](FILETIME t) { return ((ULONG64)t.dwHighDateTime << 32) | t.dwLowDateTime; };
    return number(kernel) + number(user);
}

/// The sum of all instances of a counter that belong to the process.
struct Gpu {
    PDH_HQUERY query = nullptr;
    PDH_HCOUNTER busy = nullptr, own = nullptr, shared = nullptr;
    std::wstring prefix;

    explicit Gpu(DWORD pid) : prefix(L"pid_" + std::to_wstring(pid) + L"_") {
        PdhOpenQueryW(nullptr, 0, &query);
        PdhAddEnglishCounterW(query, L"\\GPU Engine(*)\\Utilization Percentage", 0, &busy);
        PdhAddEnglishCounterW(query, L"\\GPU Process Memory(*)\\Dedicated Usage", 0, &own);
        PdhAddEnglishCounterW(query, L"\\GPU Process Memory(*)\\Shared Usage", 0, &shared);
        PdhCollectQueryData(query);
    }

    double sum(PDH_HCOUNTER counter) {
        DWORD size = 0, count = 0;
        if (PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &size, &count, nullptr) != (PDH_STATUS)PDH_MORE_DATA) return 0;
        std::vector<char> buffer(size);
        auto items = reinterpret_cast<PDH_FMT_COUNTERVALUE_ITEM_W*>(buffer.data());
        if (PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &size, &count, items) != ERROR_SUCCESS) return 0;
        double total = 0;
        for (DWORD i = 0; i < count; i++) {
            if (wcsncmp(items[i].szName, prefix.c_str(), prefix.size()) == 0) total += items[i].FmtValue.doubleValue;
        }
        return total;
    }
};

/// Mutes the sessions of the process, and says whether there is one that plays.
bool mute(DWORD pid) {
    bool plays = false;
    IMMDeviceEnumerator* devices = nullptr;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices)))) return false;
    IMMDeviceCollection* all = nullptr;
    devices->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE, &all);
    UINT count = 0;
    if (all) all->GetCount(&count);
    for (UINT i = 0; i < count; i++) {
        IMMDevice* device = nullptr;
        IAudioSessionManager2* manager = nullptr;
        IAudioSessionEnumerator* sessions = nullptr;
        all->Item(i, &device);
        if (device && SUCCEEDED(device->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL, nullptr, (void**)&manager)) &&
            SUCCEEDED(manager->GetSessionEnumerator(&sessions))) {
            int many = 0;
            sessions->GetCount(&many);
            for (int j = 0; j < many; j++) {
                IAudioSessionControl* control = nullptr;
                IAudioSessionControl2* more = nullptr;
                ISimpleAudioVolume* volume = nullptr;
                sessions->GetSession(j, &control);
                DWORD owner = 0;
                if (control && SUCCEEDED(control->QueryInterface(&more)) && SUCCEEDED(more->GetProcessId(&owner)) && owner == pid) {
                    AudioSessionState state{};
                    control->GetState(&state);
                    plays |= state == AudioSessionStateActive;
                    if (SUCCEEDED(control->QueryInterface(&volume))) volume->SetMute(TRUE, nullptr);
                }
                if (volume) volume->Release();
                if (more) more->Release();
                if (control) control->Release();
            }
        }
        if (sessions) sessions->Release();
        if (manager) manager->Release();
        if (device) device->Release();
    }
    if (all) all->Release();
    devices->Release();
    return plays;
}

struct Search {
    DWORD pid;
    HWND found;
};

HWND window_of(DWORD pid) {
    Search search{pid, nullptr};
    EnumWindows(
        [](HWND window, LPARAM data) -> BOOL {
            auto& search = *reinterpret_cast<Search*>(data);
            DWORD owner = 0;
            GetWindowThreadProcessId(window, &owner);
            RECT at{};
            GetWindowRect(window, &at);
            if (owner == search.pid && IsWindowVisible(window) && at.right - at.left > 60 && at.bottom - at.top > 60) {
                search.found = window;
                return FALSE;
            }
            return TRUE;
        },
        (LPARAM)&search);
    return search.found;
}

/// Which file the code at an address is from
std::wstring owner_of(HANDLE process, void* address) {
    HMODULE modules[1024];
    DWORD needed = 0;
    EnumProcessModules(process, modules, sizeof modules, &needed);
    for (DWORD i = 0; i < needed / sizeof(HMODULE); i++) {
        MODULEINFO info{};
        GetModuleInformation(process, modules[i], &info, sizeof info);
        if (address >= info.lpBaseOfDll && address < (char*)info.lpBaseOfDll + info.SizeOfImage) {
            wchar_t name[MAX_PATH];
            GetModuleBaseNameW(process, modules[i], name, MAX_PATH);
            wchar_t more[32];
            swprintf(more, 32, L"+0x%llx", (unsigned long long)((char*)address - (char*)info.lpBaseOfDll));
            return std::wstring(name) + more;
        }
    }
    return L"?";
}

void list_threads(HANDLE process, const Threads& before, const Threads& after, double seconds) {
    for (auto [id, switches] : after.switches) {
        auto known = before.switches.find(id);
        double rate = (switches - (known == before.switches.end() ? 0 : known->second)) / seconds;
        HANDLE thread = OpenThread(THREAD_QUERY_INFORMATION, FALSE, (DWORD)id);
        void* start = nullptr;
        NtQueryInformationThread(thread, (THREADINFOCLASS)9, &start, sizeof start, nullptr);
        wchar_t* name = nullptr;
        GetThreadDescription(thread, &name);
        fwprintf(stderr, L"%8.1f/s  %6llu  %ls  %ls\n", rate, (unsigned long long)id, owner_of(process, start).c_str(), name ? name : L"");
        CloseHandle(thread);
    }
}

double median(std::vector<double> values) {
    if (values.empty()) return 0;
    std::sort(values.begin(), values.end());
    return values[values.size() / 2];
}

double most(const std::vector<double>& values) {
    return values.empty() ? 0 : *std::max_element(values.begin(), values.end());
}

double mean(const std::vector<double>& values) {
    double sum = 0;
    for (double value : values) sum += value;
    return values.empty() ? 0 : sum / values.size();
}

}  // namespace

int main(int count, char** given) {
    if (count < 3) {
        fprintf(stderr, "measure <pid> <seconds> [mute] [follow] [trim]\n");
        return 2;
    }
    DWORD pid = (DWORD)atoi(given[1]);
    double seconds = atof(given[2]);
    bool mutes = false, follows = false, trims = false, lists = false;
    for (int i = 3; i < count; i++) {
        mutes |= !strcmp(given[i], "mute");
        follows |= !strcmp(given[i], "follow");
        trims |= !strcmp(given[i], "trim");
        lists |= !strcmp(given[i], "threads");
    }
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    HANDLE process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SET_QUOTA, FALSE, pid);
    if (!process) {
        fprintf(stderr, "no such process: %lu\n", GetLastError());
        return 1;
    }
    bool plays = mutes && mute(pid);
    HWND window = window_of(pid);
    RECT size{};
    if (window) GetWindowRect(window, &size);
    if (trims) SetProcessWorkingSetSize(process, (SIZE_T)-1, (SIZE_T)-1);
    auto follow = [&] {
        if (!follows || !window) return;
        POINT pointer;
        GetCursorPos(&pointer);
        RECT at;
        GetWindowRect(window, &at);
        int width = at.right - at.left, height = at.bottom - at.top;
        // Over the picture and beside the buttons
        int x = pointer.x - width / 2, y = pointer.y - height / 3;
        MONITORINFO screen{sizeof screen};
        GetMonitorInfoW(MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST), &screen);
        x = std::clamp<int>(x, screen.rcWork.left, screen.rcWork.right - width);
        y = std::clamp<int>(y, screen.rcWork.top, screen.rcWork.bottom - height);
        if (abs(at.left - x) > width / 4 || abs(at.top - y) > height / 8) {
            SetWindowPos(window, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    };
    follow();
    if (follows) Sleep(1500);

    Gpu gpu(pid);
    int over = 0, looks = 0;
    std::vector<double> private_set, whole_set, commit, busy, gpu_own, gpu_shared;
    IO_COUNTERS io_before{}, io_after{};
    GetProcessIoCounters(process, &io_before);
    Threads threads_before = threads_of(pid);
    ULONG64 cycles_before = 0, cycles_after = 0;
    QueryProcessCycleTime(process, &cycles_before);
    ULONG64 cpu_before = cpu_time(process);
    Counters memory{};
    memory.cb = sizeof memory;
    GetProcessMemoryInfo(process, (PROCESS_MEMORY_COUNTERS*)&memory, sizeof memory);
    DWORD faults_before = memory.PageFaultCount;
    LARGE_INTEGER frequency, start, now;
    QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&start);
    double elapsed = 0;
    std::map<ULONG_PTR, ULONG> last = threads_before.switches;
    ULONG64 switched = 0;
    int ticks = 0;
    DWORD exit_code = STILL_ACTIVE;
    while (elapsed < seconds) {
        Sleep(100);
        GetExitCodeProcess(process, &exit_code);
        if (exit_code != STILL_ACTIVE) break;
        QueryPerformanceCounter(&now);
        elapsed = double(now.QuadPart - start.QuadPart) / frequency.QuadPart;
        GetProcessMemoryInfo(process, (PROCESS_MEMORY_COUNTERS*)&memory, sizeof memory);
        private_set.push_back(memory.PrivateWorkingSetSize / 1048576.0);
        whole_set.push_back(memory.WorkingSetSize / 1048576.0);
        commit.push_back(memory.PrivateUsage / 1048576.0);
        POINT pointer;
        GetCursorPos(&pointer);
        RECT at{};
        GetWindowRect(window, &at);
        over += PtInRect(&at, pointer) != 0;
        looks++;
        if (++ticks % 10 == 0) {
            follow();
            PdhCollectQueryData(gpu.query);
            busy.push_back(gpu.sum(gpu.busy));
            gpu_own.push_back(gpu.sum(gpu.own) / 1048576.0);
            gpu_shared.push_back(gpu.sum(gpu.shared) / 1048576.0);
            auto known = threads_of(pid).switches;
            for (auto [id, switches] : known) {
                auto before = last.find(id);
                switched += switches - (before == last.end() ? 0 : before->second);
            }
            last = std::move(known);
        }
    }
    if (exit_code != STILL_ACTIVE) {
        fprintf(stderr, "it ended while it was measured: %lu\n", exit_code);
        return 1;
    }
    Threads threads_after = threads_of(pid);
    QueryProcessCycleTime(process, &cycles_after);
    ULONG64 cpu_after = cpu_time(process);
    GetProcessIoCounters(process, &io_after);
    double cpu_ms = (cpu_after - cpu_before) / 1e4;
    if (follows && window) {
        SetWindowPos(window, HWND_TOPMOST, size.left, size.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }

    if (lists) list_threads(process, threads_before, threads_after, elapsed);

    HMODULE modules[1024];
    DWORD needed = 0;
    EnumProcessModules(process, modules, sizeof modules, &needed);

    printf(
        "{\"seconds\":%.1f,\"pointer_over_percent\":%.0f,\"plays\":%s,\"width\":%ld,\"height\":%ld,"
        "\"private_ws\":%.2f,\"private_ws_max\":%.2f,\"ws\":%.2f,\"commit\":%.2f,\"commit_peak\":%.2f,"
        "\"cpu_ms_per_s\":%.3f,\"cpu_percent_core\":%.4f,\"mcycles_per_s\":%.3f,\"switches_per_s\":%.1f,\"faults_per_s\":%.1f,"
        "\"gpu_percent\":%.3f,\"gpu_percent_max\":%.3f,\"gpu_dedicated\":%.2f,\"gpu_shared\":%.2f,"
        "\"read_kb_per_s\":%.3f,\"write_kb_per_s\":%.3f,\"read_ops_per_s\":%.2f,\"write_ops_per_s\":%.2f,"
        "\"threads\":%lu,\"handles\":%lu,\"gdi\":%lu,\"user\":%lu,\"modules\":%lu}\n",
        elapsed, looks ? 100.0 * over / looks : 0.0, plays ? "true" : "false", size.right - size.left, size.bottom - size.top, median(private_set), most(private_set), median(whole_set),
        median(commit), memory.PeakPagefileUsage / 1048576.0, cpu_ms / elapsed, cpu_ms / elapsed / 10, (cycles_after - cycles_before) / 1e6 / elapsed,
        switched / elapsed, (memory.PageFaultCount - faults_before) / elapsed, mean(busy), most(busy), median(gpu_own), median(gpu_shared),
        (io_after.ReadTransferCount - io_before.ReadTransferCount) / 1024.0 / elapsed,
        (io_after.WriteTransferCount - io_before.WriteTransferCount) / 1024.0 / elapsed,
        (io_after.ReadOperationCount - io_before.ReadOperationCount) / elapsed,
        (io_after.WriteOperationCount - io_before.WriteOperationCount) / elapsed, threads_after.count, threads_after.handles,
        GetGuiResources(process, GR_GDIOBJECTS), GetGuiResources(process, GR_USEROBJECTS), needed / (DWORD)sizeof(HMODULE));
    return 0;
}
