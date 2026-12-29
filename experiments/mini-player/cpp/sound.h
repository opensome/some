// Plays files on a thread of its own: Media Foundation decodes them, and WASAPI takes the sound. Two seconds
// are handed over at a time, so the thread sleeps for most of that. Pausing doesn't wait for them.

#pragma once

#include <windows.h>

#include <chrono>
#include <condition_variable>
#include <deque>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

/// What the window is told: that the song is another one, that it is over, or that it can't be played.
constexpr UINT OPENED = WM_APP + 1;
constexpr UINT ENDED = WM_APP + 2;
constexpr UINT FAILED_TO_OPEN = WM_APP + 3;

using Bytes = std::shared_ptr<const std::vector<BYTE>>;

struct Song {
    std::wstring title;
    std::wstring artist;
    /// The picture's file
    Bytes cover;
    /// In seconds
    double length = 0;
};

class Sound {
public:
    /// Starts the thread, which tells `window` what happens.
    explicit Sound(HWND window);

    void open(std::wstring path);
    void pause(bool pause);
    /// To this second
    void seek(double to);

    Song song();
    double length();
    /// At which second the song is.
    double time();

private:
    struct Order {
        enum Kind { Open, Pause, Seek } kind;
        std::wstring path;
        bool pause = false;
        double to = 0;
    };

    void give(Order order);
    void run();

    HWND window;
    std::mutex orders_lock;
    std::condition_variable came;
    std::deque<Order> orders;

    std::mutex status_lock;
    Song shown;
    /// Where it was, and when, while it plays
    double at = 0;
    bool runs = false;
    std::chrono::steady_clock::time_point since;
};
