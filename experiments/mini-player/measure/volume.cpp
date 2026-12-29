// Sets how loud Windows plays a program, which it keeps for the next time: volume <part of its path> <0 to 1>
//
// What is muted can't be listened to either, so a switch is measured with programs too quiet for the user.

#define NOMINMAX
#include <windows.h>
#include <audiopolicy.h>
#include <mmdeviceapi.h>
#include <wrl/client.h>
#include <cstdio>
#include <cwchar>
#pragma comment(lib, "ole32")

using Microsoft::WRL::ComPtr;

int wmain(int count, wchar_t** given) {
    if (count < 3) return fprintf(stderr, "volume <part of its path> <0 to 1>\n"), 2;
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) return 1;
    ComPtr<IMMDeviceEnumerator> devices;
    ComPtr<IMMDevice> device;
    ComPtr<IAudioSessionManager2> manager;
    ComPtr<IAudioSessionEnumerator> all;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices))) ||
        FAILED(devices->GetDefaultAudioEndpoint(eRender, eMultimedia, &device)) ||
        FAILED(device->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL, nullptr, &manager)) ||
        FAILED(manager->GetSessionEnumerator(&all))) {
        return 1;
    }
    int found = 0, sessions = 0;
    all->GetCount(&sessions);
    for (int i = 0; i < sessions; i++) {
        ComPtr<IAudioSessionControl> one;
        ComPtr<IAudioSessionControl2> two;
        ComPtr<ISimpleAudioVolume> volume;
        LPWSTR id = nullptr;
        if (FAILED(all->GetSession(i, &one)) || FAILED(one.As(&two)) || FAILED(one.As(&volume))) continue;
        if (FAILED(two->GetSessionIdentifier(&id))) continue;
        if (wcsstr(id, given[1])) {
            volume->SetMasterVolume((float)_wtof(given[2]), nullptr);
            volume->SetMute(FALSE, nullptr);
            found++;
        }
        CoTaskMemFree(id);
    }
    printf("%d\n", found);
    return found ? 0 : 1;
}
