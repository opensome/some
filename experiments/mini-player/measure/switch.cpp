// Watches one window give way to another: presses a key in it, and writes down what the screen showed and what
// was heard before and after, each with its time.
//
//   switch <window> <key> <seconds> <out> <x,y,w,h>... [listen <pid>] [then [+]<program.exe>]
//
// key     its code, or 0 to press nothing. It is sent to the window, so the keyboard stays with its owner.
// x,y,w,h parts of the screen to watch, in pixels. <out>.frames gets a line for each time the screen changed:
//         the milliseconds since the key, and 16 x 16 gray points of each part.
// listen  <out>.sound gets what the process and those it started play, as 32-bit floats for two ears at 48 kHz,
//         as loud as Windows plays them. Its first line is the milliseconds since the key of the first sample.
// then    <out>.next gets the same of the next process with this name, as only those that are there already are
//         heard with the one before. With a plus it is one that is there already.

#define UNICODE
#define _UNICODE
#define NOMINMAX
#include <windows.h>
#include <audioclient.h>
#include <audioclientactivationparams.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <mmdeviceapi.h>
#include <tlhelp32.h>
#include <wrl/client.h>
#include <wrl/implements.h>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <set>
#include <string>
#include <thread>
#include <vector>
#pragma comment(lib, "d3d11")
#pragma comment(lib, "dxgi")
#pragma comment(lib, "mmdevapi")
#pragma comment(lib, "ole32")
#pragma comment(lib, "user32")

using Microsoft::WRL::ComPtr;

static std::atomic<bool> over = false;
static std::atomic<LONGLONG> pressed = 0;
static LARGE_INTEGER frequency;

static double since_key(LONGLONG at) { return double(at - pressed) * 1000 / frequency.QuadPart; }

static void check(HRESULT result, const char* what) {
    if (SUCCEEDED(result)) return;
    fprintf(stderr, "%s: 0x%08lx\n", what, result);
    exit(1);
}

struct Activated : Microsoft::WRL::RuntimeClass<Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>, Microsoft::WRL::FtmBase, IActivateAudioInterfaceCompletionHandler> {
    HANDLE done = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    STDMETHOD(ActivateCompleted)(IActivateAudioInterfaceAsyncOperation*) override {
        SetEvent(done);
        return S_OK;
    }
};

static void hear(DWORD pid, std::vector<float>* sound, LONGLONG* first, HANDLE ready) {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    AUDIOCLIENT_ACTIVATION_PARAMS what{};
    what.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    what.ProcessLoopbackParams = {pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE};
    PROPVARIANT wrapped{};
    wrapped.vt = VT_BLOB;
    wrapped.blob = {sizeof what, reinterpret_cast<BYTE*>(&what)};
    auto handler = Microsoft::WRL::Make<Activated>();
    ComPtr<IActivateAudioInterfaceAsyncOperation> operation;
    check(ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, __uuidof(IAudioClient), &wrapped, handler.Get(), &operation), "loopback");
    WaitForSingleObject(handler->done, INFINITE);
    HRESULT result = S_OK;
    ComPtr<IUnknown> made;
    check(operation->GetActivateResult(&result, &made), "loopback answer");
    check(result, "loopback result");
    ComPtr<IAudioClient> client;
    made.As(&client);
    WAVEFORMATEX format{WAVE_FORMAT_IEEE_FLOAT, 2, 48000, 48000 * 8, 8, 32, 0};
    check(client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 2000000, 0, &format, nullptr), "loopback format");
    HANDLE more = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    client->SetEventHandle(more);
    ComPtr<IAudioCaptureClient> capture;
    check(client->GetService(IID_PPV_ARGS(&capture)), "loopback capture");
    client->Start();
    if (ready) SetEvent(ready);
    while (!over) {
        WaitForSingleObject(more, 100);
        UINT32 waiting = 0;
        while (SUCCEEDED(capture->GetNextPacketSize(&waiting)) && waiting) {
            BYTE* data;
            UINT32 count;
            DWORD flags;
            UINT64 place, clock;
            capture->GetBuffer(&data, &count, &flags, &place, &clock);
            if (!*first) *first = LONGLONG(double(clock) / 1e7 * frequency.QuadPart);
            // What is missing because nothing played is silence, so that the time stays right.
            size_t due = size_t((double(clock) / 1e7 - double(*first) / frequency.QuadPart) * 48000 + 0.5);
            if (due > sound->size() / 2 + 480) sound->resize(due * 2);
            auto from = reinterpret_cast<float*>(data);
            if (flags & AUDCLNT_BUFFERFLAGS_SILENT) sound->resize(sound->size() + count * 2);
            else sound->insert(sound->end(), from, from + count * 2);
            capture->ReleaseBuffer(count);
        }
    }
}

static std::set<DWORD> named(const std::wstring& name) {
    std::set<DWORD> found;
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    PROCESSENTRY32W one{sizeof one};
    for (BOOL more = Process32FirstW(all, &one); more; more = Process32NextW(all, &one)) {
        if (name == one.szExeFile) found.insert(one.th32ProcessID);
    }
    CloseHandle(all);
    return found;
}

/// Waits for a process with this name that isn't there yet, and hears it from then on.
static void hear_next(std::wstring name, std::vector<float>* sound, LONGLONG* first, LONGLONG* made) {
    // With a plus it is there already.
    bool is_there = name[0] == L'+';
    if (is_there) name.erase(0, 1);
    auto before = is_there ? std::set<DWORD>{} : named(name);
    while (!over) {
        for (DWORD pid : named(name)) {
            if (before.count(pid)) continue;
            LARGE_INTEGER now;
            QueryPerformanceCounter(&now);
            *made = now.QuadPart;
            return hear(pid, sound, first, nullptr);
        }
        Sleep(1);
    }
}

static void keep(const std::wstring& path, const std::vector<float>& sound, LONGLONG first) {
    FILE* file = nullptr;
    _wfopen_s(&file, path.c_str(), L"wb");
    fprintf(file, "%.3f\n", since_key(first));
    fwrite(sound.data(), 4, sound.size(), file);
    fclose(file);
}

int wmain(int count, wchar_t** given) {
    if (count < 6) return fprintf(stderr, "switch <window> <key> <seconds> <out> <x,y,w,h>... [listen <pid>]\n"), 2;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    QueryPerformanceFrequency(&frequency);
    auto window = reinterpret_cast<HWND>(_wcstoui64(given[1], nullptr, 0));
    int key = _wtoi(given[2]);
    double seconds = _wtof(given[3]);
    std::wstring out = given[4];
    std::vector<RECT> parts;
    DWORD heard = 0;
    std::wstring next;
    for (int i = 5; i < count; i++) {
        if (!wcscmp(given[i], L"listen")) heard = _wtoi(given[++i]);
        else if (!wcscmp(given[i], L"then")) next = given[++i];
        else {
            long x, y, w, h;
            if (swscanf_s(given[i], L"%ld,%ld,%ld,%ld", &x, &y, &w, &h) == 4) parts.push_back({x, y, x + w, y + h});
        }
    }

    // The screen the window is on, with the card that shows it
    HMONITOR monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
    ComPtr<IDXGIFactory1> factory;
    check(CreateDXGIFactory1(IID_PPV_ARGS(&factory)), "dxgi");
    ComPtr<IDXGIAdapter1> adapter;
    ComPtr<IDXGIOutput1> screen;
    DXGI_OUTPUT_DESC about{};
    for (UINT i = 0; !screen && factory->EnumAdapters1(i, &adapter) == S_OK; i++) {
        ComPtr<IDXGIOutput> output;
        for (UINT j = 0; !screen && adapter->EnumOutputs(j, output.ReleaseAndGetAddressOf()) == S_OK; j++) {
            output->GetDesc(&about);
            if (about.Monitor == monitor) output.As(&screen);
        }
        if (!screen) adapter.Reset();
    }
    if (!screen) return fprintf(stderr, "the screen wasn't found\n"), 1;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    check(D3D11CreateDevice(adapter.Get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, nullptr, 0, D3D11_SDK_VERSION, &device, nullptr, &context), "d3d11");
    ComPtr<IDXGIOutputDuplication> duplication;
    check(screen->DuplicateOutput(device.Get(), &duplication), "duplication");

    std::vector<ComPtr<ID3D11Texture2D>> copies;
    for (auto& part : parts) {
        OffsetRect(&part, -about.DesktopCoordinates.left, -about.DesktopCoordinates.top);
        D3D11_TEXTURE2D_DESC of{UINT(part.right - part.left), UINT(part.bottom - part.top), 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0};
        ComPtr<ID3D11Texture2D> copy;
        check(device->CreateTexture2D(&of, nullptr, &copy), "copy");
        copies.push_back(copy);
    }

    std::vector<float> sound;
    LONGLONG first = 0;
    std::thread ears;
    if (heard) {
        HANDLE ready = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        ears = std::thread(hear, heard, &sound, &first, ready);
        WaitForSingleObject(ready, 5000);
    }

    std::vector<float> next_sound;
    LONGLONG next_first = 0, next_made = 0;
    std::thread next_ears;
    if (!next.empty()) next_ears = std::thread(hear_next, next, &next_sound, &next_first, &next_made);

    struct Frame { LONGLONG at; std::vector<unsigned char> points; };
    std::vector<Frame> frames;
    LARGE_INTEGER begun, now;
    QueryPerformanceCounter(&begun);
    // A second before, to know what is there
    const LONGLONG before = frequency.QuadPart;
    for (;;) {
        QueryPerformanceCounter(&now);
        if (!pressed && now.QuadPart - begun.QuadPart > before) {
            pressed = now.QuadPart;
            if (key) {
                PostMessageW(window, WM_KEYDOWN, key, 1 | MapVirtualKeyW(key, MAPVK_VK_TO_VSC) << 16);
                PostMessageW(window, WM_KEYUP, key, 1 | MapVirtualKeyW(key, MAPVK_VK_TO_VSC) << 16 | 3u << 30);
            }
        }
        if (pressed && now.QuadPart - pressed > seconds * frequency.QuadPart) break;
        DXGI_OUTDUPL_FRAME_INFO info;
        ComPtr<IDXGIResource> resource;
        HRESULT got = duplication->AcquireNextFrame(5, &info, &resource);
        if (got == DXGI_ERROR_WAIT_TIMEOUT) continue;
        check(got, "frame");
        if (info.LastPresentTime.QuadPart) {
            ComPtr<ID3D11Texture2D> picture;
            resource.As(&picture);
            for (size_t i = 0; i < parts.size(); i++) {
                D3D11_BOX box{UINT(parts[i].left), UINT(parts[i].top), 0, UINT(parts[i].right), UINT(parts[i].bottom), 1};
                context->CopySubresourceRegion(copies[i].Get(), 0, 0, 0, 0, picture.Get(), 0, &box);
            }
            Frame frame{info.LastPresentTime.QuadPart, {}};
            for (size_t i = 0; i < parts.size(); i++) {
                D3D11_MAPPED_SUBRESOURCE mapped;
                check(context->Map(copies[i].Get(), 0, D3D11_MAP_READ, 0, &mapped), "map");
                long w = parts[i].right - parts[i].left, h = parts[i].bottom - parts[i].top;
                for (int y = 0; y < 16; y++)
                    for (int x = 0; x < 16; x++) {
                        auto at = static_cast<unsigned char*>(mapped.pData) + (h * (2 * y + 1) / 32) * mapped.RowPitch + (w * (2 * x + 1) / 32) * 4;
                        frame.points.push_back((unsigned char)((at[0] * 29 + at[1] * 150 + at[2] * 77) >> 8));
                    }
                context->Unmap(copies[i].Get(), 0);
            }
            frames.push_back(std::move(frame));
        }
        duplication->ReleaseFrame();
    }
    over = true;
    if (ears.joinable()) ears.join();
    if (next_ears.joinable()) next_ears.join();

    FILE* file = nullptr;
    _wfopen_s(&file, (out + L".frames").c_str(), L"w");
    for (auto& frame : frames) {
        fprintf(file, "%.3f ", since_key(frame.at));
        for (auto point : frame.points) fprintf(file, "%02x", point);
        fputc('\n', file);
    }
    fclose(file);
    if (heard) keep(out + L".sound", sound, first);
    if (!next.empty()) keep(out + L".next", next_sound, next_first);
    printf("{\"frames\":%zu,\"next_starts_ms\":%.1f,\"key_s\":%.6f}\n", frames.size(), next_made ? since_key(next_made) : -1.0, double(pressed) / frequency.QuadPart);
}
