// What plays, as Windows shows it over its volume and on the lock screen, and the media keys.

#pragma once

#include <windows.h>

#include <memory>

#include "sound.h"

/// What the window is told that is pressed, with one of `Press`.
constexpr UINT PRESSED = WM_APP + 4;

enum class Press { Play, Pause, Next, Previous };

class Controls {
public:
    /// Nothing if Windows doesn't have them.
    static std::unique_ptr<Controls> make(HWND window);
    ~Controls();

    /// Shows another song.
    void show(const Song& song, bool has_next);
    void tell(bool playing, double at, double length);

private:
    struct Inside;
    explicit Controls(std::unique_ptr<Inside> inside);
    std::unique_ptr<Inside> inside;
};
