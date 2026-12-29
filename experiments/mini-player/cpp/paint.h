// Draws the window with the processor alone. It is small and seldom drawn, and a graphics card would want
// tens of megabytes for its driver in this process.

#pragma once

#include <windows.h>

#include <optional>
#include <string>
#include <vector>

#include "sound.h"

enum class Button { Grow, Close, Previous, Play, Next };

/// Pixels that Windows can draw on and copy to a window, from the top to the bottom
struct Canvas {
    HDC dc;
    HBITMAP bitmap;
    UINT32* pixels = nullptr;
    int width, height;

    Canvas(int width, int height);
    ~Canvas();
    Canvas(const Canvas&) = delete;
    Canvas& operator=(const Canvas&) = delete;
};

/// How much of each pixel something covers
struct Mask {
    std::vector<BYTE> cover;
    int width = 0;

    Mask() = default;
    /// `text` in the middle of `width` and `height`, cut off if it is longer
    Mask(const std::wstring& text, const wchar_t* font, int weight, float em, int width, int height);
};

/// What of the song shows, and how
struct Look {
    /// How far the buttons are there, from 0 to 1
    float shown;
    /// How far the song is, from 0 to 1
    float progress;
    bool playing;
    bool has_next;
    /// The button under the pointer, and whether it is pressed
    std::optional<Button> over;
    bool pressed;
};

/// Makes the fonts that are in the program known to it.
void load_fonts();

/// All that is drawn, at one size
class Face {
public:
    Face(int side, float scale, const Song& song);

    /// Shows another song at the same size.
    void change(const Song& song);
    /// The button at a place of the window
    std::optional<Button> button(POINT at) const;
    /// Draws all of it.
    void draw(const Look& look);
    /// Copies what was drawn to a window.
    void show(HDC to) const;

private:
    struct Place {
        float x, y, size;
    };

    /// The middle of the ring
    float middle() const;
    /// Where the middle of `button` is, and how large it is
    Place place(Button button) const;
    void ring(const Look& look);
    void stamp(UINT32* pixels, const Mask& mask, int left, int top, UINT32 ink, float alpha) const;
    /// Asks `cover` about each pixel up to `radius` from the middle: how much of it is in which colour.
    template <typename Cover>
    void shape(float x, float y, float radius, Cover cover);

    int side;
    float scale;
    Canvas canvas;
    /// The cover in the window's size
    std::vector<UINT32> picture;
    Mask title, artist;
    /// The symbols: open, close, previous, next, pause, play, and the note
    Mask symbols[7];
};
