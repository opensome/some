#include "controls.h"

#include <systemmediatransportcontrolsinterop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Media.h>
#include <winrt/Windows.Storage.Streams.h>

using namespace winrt::Windows::Media;
using namespace winrt::Windows::Storage::Streams;

struct Controls::Inside {
    SystemMediaTransportControls controls{nullptr};
};

Controls::Controls(std::unique_ptr<Inside> inside) : inside(std::move(inside)) {}
Controls::~Controls() = default;

std::unique_ptr<Controls> Controls::make(HWND window) {
    try {
        auto interop = winrt::get_activation_factory<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>();
        auto inside = std::make_unique<Inside>();
        auto& controls = inside->controls;
        winrt::check_hresult(interop->GetForWindow(window, winrt::guid_of<ISystemMediaTransportControls>(), winrt::put_abi(controls)));
        controls.IsPlayEnabled(true);
        controls.IsPauseEnabled(true);
        controls.IsPreviousEnabled(true);
        // It comes on a thread of Windows' own.
        controls.ButtonPressed([window](auto&&, const SystemMediaTransportControlsButtonPressedEventArgs& event) {
            Press press;
            switch (event.Button()) {
                case SystemMediaTransportControlsButton::Play: press = Press::Play; break;
                case SystemMediaTransportControlsButton::Pause: press = Press::Pause; break;
                case SystemMediaTransportControlsButton::Next: press = Press::Next; break;
                case SystemMediaTransportControlsButton::Previous: press = Press::Previous; break;
                default: return;
            }
            PostMessageW(window, PRESSED, (WPARAM)press, 0);
        });
        return std::unique_ptr<Controls>(new Controls(std::move(inside)));
    } catch (...) {
        return nullptr;
    }
}

/// A picture as Windows takes it
static RandomAccessStreamReference picture(const std::vector<BYTE>& file) {
    InMemoryRandomAccessStream stream;
    DataWriter writer(stream.GetOutputStreamAt(0));
    writer.WriteBytes(file);
    // This thread has a window, and C++/WinRT doesn't let such a one wait.
    auto stored = writer.StoreAsync();
    while (stored.Status() == winrt::Windows::Foundation::AsyncStatus::Started) SwitchToThread();
    return RandomAccessStreamReference::CreateFromStream(stream);
}

void Controls::show(const Song& song, bool has_next) {
    try {
        auto display = inside->controls.DisplayUpdater();
        display.Type(MediaPlaybackType::Music);
        display.MusicProperties().Title(song.title);
        display.MusicProperties().Artist(song.artist);
        display.Thumbnail(song.cover ? picture(*song.cover) : nullptr);
        display.Update();
        inside->controls.IsNextEnabled(has_next);
    } catch (...) {
    }
}

void Controls::tell(bool playing, double at, double length) {
    try {
        auto time = [](double seconds) { return winrt::Windows::Foundation::TimeSpan((int64_t)(seconds * 1e7)); };
        inside->controls.PlaybackStatus(playing ? MediaPlaybackStatus::Playing : MediaPlaybackStatus::Paused);
        SystemMediaTransportControlsTimelineProperties line;
        line.Position(time(at));
        line.MaxSeekTime(time(length));
        line.EndTime(time(length));
        inside->controls.UpdateTimelineProperties(line);
    } catch (...) {
    }
}
