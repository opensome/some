#include "sound.h"

#include <initguid.h>

#include <audioclient.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mmdeviceapi.h>
#include <propkey.h>
#include <propsys.h>
#include <propvarutil.h>
#include <shobjidl.h>
#include <winrt/base.h>

#include <algorithm>
#include <filesystem>
#include <optional>

using winrt::check_hresult;
using winrt::com_ptr;

namespace {

/// How much sound Windows gets at a time, in seconds.
constexpr double BUFFER = 2;
/// How much of it is left when more is handed over.
constexpr double RESERVE = 0.5;
/// How much of it there is before a song starts.
constexpr double START = 0.1;
/// Media Foundation counts time in these.
constexpr double SECOND = 1e7;

constexpr DWORD AUDIO = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
constexpr DWORD SOURCE = (DWORD)MF_SOURCE_READER_MEDIASOURCE;

struct Free {
    void operator()(void* memory) const { CoTaskMemFree(memory); }
};
using Format = std::unique_ptr<WAVEFORMATEX, Free>;
using Text = std::unique_ptr<wchar_t, Free>;

/// The device Windows plays on, and its name.
std::pair<com_ptr<IMMDevice>, std::wstring> standard(IMMDeviceEnumerator* devices) {
    com_ptr<IMMDevice> device;
    check_hresult(devices->GetDefaultAudioEndpoint(eRender, eMultimedia, device.put()));
    wchar_t* id = nullptr;
    check_hresult(device->GetId(&id));
    Text name(id);
    return {device, name.get()};
}

/// Where the sound goes.
struct Speaker {
    com_ptr<IMMDeviceEnumerator> devices;
    /// The name Windows has for the device
    std::wstring device;
    com_ptr<IAudioClient> client;
    com_ptr<IAudioRenderClient> render;
    /// How many samples fit in
    UINT32 size = 0;
    /// What it takes
    WORD channels;
    DWORD rate;

    explicit Speaker(const WAVEFORMATEX* format) : channels(format->nChannels), rate(format->nSamplesPerSec) {
        devices = winrt::create_instance<IMMDeviceEnumerator>(__uuidof(MMDeviceEnumerator), CLSCTX_ALL);
        auto [found, name] = standard(devices.get());
        device = std::move(name);
        check_hresult(found->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, client.put_void()));
        // Windows brings it to the rate of the device, in its own process.
        DWORD flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        auto length = (REFERENCE_TIME)(BUFFER * SECOND);
        check_hresult(client->Initialize(AUDCLNT_SHAREMODE_SHARED, flags, length, 0, format, nullptr));
        check_hresult(client->GetService(IID_PPV_ARGS(render.put())));
        check_hresult(client->GetBufferSize(&size));
    }

    /// Whether Windows still plays on this device
    bool is_standard() const {
        try {
            return standard(devices.get()).second == device;
        } catch (...) {
            return false;
        }
    }

    /// How many samples are still to be heard
    UINT32 waiting() const {
        UINT32 count = 0;
        check_hresult(client->GetCurrentPadding(&count));
        return count;
    }

    /// Starting what runs already fails, which is as good.
    void run(bool runs) const { runs ? client->Start() : client->Stop(); }

    void empty() const {
        client->Stop();
        client->Reset();
    }
};

/// The song that plays.
struct Playing {
    com_ptr<IMFSourceReader> reader;
    Format format;
    /// Decoded, but there was no room for it
    std::vector<BYTE> rest;
    /// How many samples were handed over since `from`
    UINT64 given = 0;
    /// The second it was sent to last
    double from = 0;
    bool read = false;

    /// At which second it is heard.
    double time(const Speaker* speaker) const {
        UINT32 waiting = 0;
        if (speaker) speaker->client->GetCurrentPadding(&waiting);
        return from + (double)(given - std::min<UINT64>(given, waiting)) / format->nSamplesPerSec;
    }

    /// Hands over as much as fits, and says for how many seconds that is enough, or nothing once all was
    /// heard.
    std::optional<double> fill(const Speaker& speaker) {
        // Another device was chosen, or this one is gone.
        if (!speaker.is_standard()) throw winrt::hresult_error(AUDCLNT_E_DEVICE_INVALIDATED);
        double rate = format->nSamplesPerSec;
        UINT32 waiting = speaker.waiting();
        // It is heard as soon as there is a little.
        if (waiting == 0) waiting = hand_over(speaker, (UINT32)(START * rate));
        if (waiting == 0 && read) {
            speaker.empty();
            return std::nullopt;
        }
        speaker.run(true);
        waiting += hand_over(speaker, speaker.size - waiting);
        double left = waiting / rate;
        return std::max(read ? left : left - RESERVE, 0.005);
    }

    /// Hands over up to about `room` samples, and says how many.
    UINT32 hand_over(const Speaker& speaker, UINT32 room) {
        UINT32 done = 0;
        while (done < room) {
            if (rest.empty() && !decode()) break;
            UINT32 block = format->nBlockAlign;
            UINT32 count = std::min(speaker.size - speaker.waiting(), (UINT32)(rest.size() / block));
            if (count == 0) break;
            size_t bytes = (size_t)count * block;
            BYTE* to = nullptr;
            check_hresult(speaker.render->GetBuffer(count, &to));
            memcpy(to, rest.data(), bytes);
            check_hresult(speaker.render->ReleaseBuffer(count, 0));
            rest.erase(rest.begin(), rest.begin() + bytes);
            given += count;
            done += count;
        }
        return done;
    }

    /// Decodes the next piece, if there is one.
    bool decode() {
        while (!read) {
            DWORD flags = 0;
            com_ptr<IMFSample> sample;
            check_hresult(reader->ReadSample(AUDIO, 0, nullptr, &flags, nullptr, sample.put()));
            read = flags & MF_SOURCE_READERF_ENDOFSTREAM;
            if (!sample) continue;
            com_ptr<IMFMediaBuffer> buffer;
            check_hresult(sample->ConvertToContiguousBuffer(buffer.put()));
            BYTE* start = nullptr;
            DWORD length = 0;
            check_hresult(buffer->Lock(&start, nullptr, &length));
            rest.insert(rest.end(), start, start + length);
            buffer->Unlock();
            return true;
        }
        return false;
    }

    void seek(double to, const Speaker& speaker) {
        speaker.empty();
        rest.clear();
        PROPVARIANT place;
        InitPropVariantFromInt64((LONGLONG)(to * SECOND), &place);
        check_hresult(reader->SetCurrentPosition(GUID_NULL, place));
        from = to;
        given = 0;
        read = false;
    }
};

/// All that is in the stream that `value` is.
Bytes all(const PROPVARIANT& value) {
    if (value.vt != VT_STREAM || !value.pStream) return nullptr;
    value.pStream->Seek({}, STREAM_SEEK_SET, nullptr);
    std::vector<BYTE> bytes;
    for (;;) {
        size_t start = bytes.size();
        bytes.resize(start + 64 * 1024);
        ULONG read = 0;
        value.pStream->Read(bytes.data() + start, (ULONG)(bytes.size() - start), &read);
        bytes.resize(start + read);
        if (read == 0) break;
    }
    // Windows leaves a byte of the text before it, if that is in UTF-16.
    if (bytes.size() > 1 && bytes[0] == 0 && (bytes[1] == 0xff || bytes[1] == 0x89)) bytes.erase(bytes.begin());
    bytes.shrink_to_fit();
    return bytes.empty() ? nullptr : std::make_shared<const std::vector<BYTE>>(std::move(bytes));
}

/// Reads the title, the artist, and the cover from the file, the way the Explorer does. Media Foundation has
/// them as well, but not the cover of an MP3.
void describe(const std::wstring& path, Song& song) {
    com_ptr<IPropertyStore> store;
    if (FAILED(SHGetPropertyStoreFromParsingName(path.c_str(), nullptr, GPS_DEFAULT, IID_PPV_ARGS(store.put())))) return;
    auto text = [&](const PROPERTYKEY& key, std::wstring& into) {
        PROPVARIANT value{};
        wchar_t* shown = nullptr;
        if (SUCCEEDED(store->GetValue(key, &value)) && SUCCEEDED(PSFormatForDisplayAlloc(key, value, PDFF_DEFAULT, &shown))) {
            Text owned(shown);
            if (*shown) into = shown;
        }
        PropVariantClear(&value);
    };
    text(PKEY_Title, song.title);
    text(PKEY_Author, song.artist);
    PROPVARIANT cover{};
    if (SUCCEEDED(store->GetValue(PKEY_ThumbnailStream, &cover))) song.cover = all(cover);
    PropVariantClear(&cover);
}

Playing open_song(const std::wstring& path, std::unique_ptr<Speaker>& speaker, Song& song) {
    Playing opened;
    check_hresult(MFCreateSourceReaderFromURL(path.c_str(), nullptr, opened.reader.put()));
    auto& reader = opened.reader;
    // The cover is a stream of its own, which would be read as well.
    check_hresult(reader->SetStreamSelection((DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE));
    check_hresult(reader->SetStreamSelection(AUDIO, TRUE));
    com_ptr<IMFMediaType> wanted, given;
    check_hresult(MFCreateMediaType(wanted.put()));
    check_hresult(wanted->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio));
    check_hresult(wanted->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_Float));
    check_hresult(reader->SetCurrentMediaType(AUDIO, nullptr, wanted.get()));
    check_hresult(reader->GetCurrentMediaType(AUDIO, given.put()));
    WAVEFORMATEX* format = nullptr;
    check_hresult(MFCreateWaveFormatExFromMFMediaType(given.get(), &format, nullptr));
    opened.format.reset(format);
    PROPVARIANT length{};
    check_hresult(reader->GetPresentationAttribute(SOURCE, MF_PD_DURATION, &length));
    song.length = length.uhVal.QuadPart / SECOND;
    song.title = std::filesystem::path(path).stem().wstring();
    // A song without them is shown by the name of its file.
    describe(path, song);
    if (!speaker || speaker->channels != format->nChannels || speaker->rate != format->nSamplesPerSec) {
        speaker.reset();
        // Without a device it is tried again while the song waits.
        try {
            speaker = std::make_unique<Speaker>(format);
        } catch (...) {
        }
    }
    return opened;
}

}  // namespace

Sound::Sound(HWND window) : window(window) {
    // It has no deep calls. The default is 1 MB, of which little would be used.
    auto start = [](void* self) -> DWORD {
        ((Sound*)self)->run();
        return 0;
    };
    HANDLE thread = CreateThread(nullptr, 256 * 1024, start, this, STACK_SIZE_PARAM_IS_A_RESERVATION, nullptr);
    if (thread) CloseHandle(thread);
}

void Sound::give(Order order) {
    {
        std::lock_guard held(orders_lock);
        orders.push_back(std::move(order));
    }
    came.notify_one();
}

void Sound::open(std::wstring path) { give({Order::Open, std::move(path)}); }
void Sound::pause(bool pause) { give({Order::Pause, {}, pause}); }
void Sound::seek(double to) { give({Order::Seek, {}, false, to}); }

Song Sound::song() {
    std::lock_guard held(status_lock);
    return shown;
}

double Sound::length() {
    std::lock_guard held(status_lock);
    return shown.length;
}

double Sound::time() {
    std::lock_guard held(status_lock);
    std::chrono::duration<double> passed{};
    if (runs) passed = std::chrono::steady_clock::now() - since;
    return std::min(at + passed.count(), shown.length);
}

void Sound::run() {
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED)) || FAILED(MFStartup(MF_VERSION, MFSTARTUP_LITE))) {
        PostMessageW(window, FAILED_TO_OPEN, 0, 0);
        return;
    }
    std::unique_ptr<Speaker> speaker;
    std::optional<Playing> playing;
    bool paused = false;
    for (;;) {
        // How long nothing has to be done, or nothing until something is asked for
        std::optional<double> rest;
        if (playing && !paused) {
            try {
                if (!speaker) speaker = std::make_unique<Speaker>(playing->format.get());
                rest = playing->fill(*speaker);
                if (!rest) {
                    playing.reset();
                    PostMessageW(window, ENDED, 0, 0);
                }
            } catch (...) {
                // Such as headphones that were plugged in or out: it goes on with what is there now.
                double heard = playing->time(speaker.get());
                if (speaker) speaker->empty();
                rest = 1;
                try {
                    speaker = std::make_unique<Speaker>(playing->format.get());
                    playing->seek(heard, *speaker);
                    rest = 0;
                } catch (...) {
                }
            }
        }
        if (playing) {
            std::lock_guard held(status_lock);
            at = playing->time(speaker.get());
            runs = !paused;
            since = std::chrono::steady_clock::now();
        }
        Order order;
        {
            std::unique_lock held(orders_lock);
            auto is_there = [&] { return !orders.empty(); };
            if (!rest) {
                came.wait(held, is_there);
            } else if (!came.wait_for(held, std::chrono::duration<double>(*rest), is_there)) {
                continue;
            }
            order = std::move(orders.front());
            orders.pop_front();
        }
        try {
            switch (order.kind) {
                case Order::Pause:
                    paused = order.pause;
                    if (speaker) speaker->run(!paused);
                    break;
                case Order::Seek:
                    if (playing && speaker) playing->seek(order.to, *speaker);
                    break;
                case Order::Open: {
                    // What played before shouldn't go on while the next is on its way.
                    if (speaker) speaker->empty();
                    playing.reset();
                    Song song;
                    playing = open_song(order.path, speaker, song);
                    {
                        std::lock_guard held(status_lock);
                        shown = std::move(song);
                        at = 0;
                        runs = false;
                    }
                    PostMessageW(window, OPENED, 0, 0);
                    break;
                }
            }
        } catch (...) {
            if (!playing) PostMessageW(window, FAILED_TO_OPEN, 0, 0);
        }
    }
}
