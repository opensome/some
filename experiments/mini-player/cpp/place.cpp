#include "place.h"

#include <algorithm>
#include <cmath>
#include <initializer_list>

namespace place {

/// In dp: the sizes it can have, how far it stands from the edges of the screen, how close it has to come for
/// that, and how wide its own edges are.
constexpr float LEAST = 148;
constexpr float FIRST = 164;
constexpr float MOST = 320;
constexpr float MARGIN = 16;
constexpr float PULL = 20;
constexpr float EDGE = 5;

/// Where the pointer has it while it is dragged, in widths and heights
static float grip_x, grip_y;

static float scale(HWND window) { return GetDpiForWindow(window) / 96.f; }

static RECT rect(HWND window) {
    RECT at{};
    GetWindowRect(window, &at);
    return at;
}

/// The part of a screen that the taskbar leaves free
static RECT room(HMONITOR monitor) {
    MONITORINFO screen{sizeof screen};
    GetMonitorInfoW(monitor, &screen);
    return screen.rcWork;
}

RECT first(HWND window) {
    RECT free = room(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY));
    int side = (int)(FIRST * scale(window)), margin = (int)(MARGIN * scale(window));
    return {free.right - margin - side, free.bottom - margin - side, free.right - margin, free.bottom - margin};
}

void limit(HWND window, MINMAXINFO& limits) {
    LONG least = (LONG)(LEAST * scale(window)), most = (LONG)(MOST * scale(window));
    limits.ptMinTrackSize = {least, least};
    limits.ptMaxTrackSize = {most, most};
}

void fit(HWND window, WPARAM side, RECT& at) {
    bool is_tall = side == WMSZ_TOP || side == WMSZ_BOTTOM;
    LONG length = is_tall ? at.bottom - at.top : at.right - at.left;
    length = std::clamp(length, (LONG)(LEAST * scale(window)), (LONG)(MOST * scale(window)));
    if (side == WMSZ_LEFT || side == WMSZ_TOPLEFT || side == WMSZ_BOTTOMLEFT) at.left = at.right - length;
    else at.right = at.left + length;
    if (side == WMSZ_TOP || side == WMSZ_TOPLEFT || side == WMSZ_TOPRIGHT) at.top = at.bottom - length;
    else at.bottom = at.top + length;
}

void grip(HWND window, POINT pointer) {
    RECT at = rect(window);
    grip_x = (float)(pointer.x - at.left) / std::max(at.right - at.left, 1L);
    grip_y = (float)(pointer.y - at.top) / std::max(at.bottom - at.top, 1L);
}

static LONG settle(LONG start, LONG length, LONG first, LONG last, float scale) {
    LONG margin = (LONG)(MARGIN * scale), pull = (LONG)(PULL * scale), over = margin + length / 2;
    LONG to_first = first + margin - start, to_last = last - margin - start - length;
    bool by_first = to_first >= -pull && to_first <= over, by_last = to_last >= -over && to_last <= pull;
    if (by_first && (!by_last || std::abs(to_first) <= std::abs(to_last))) return start + to_first;
    return by_last ? start + to_last : start;
}

bool drag(HWND window, RECT& at) {
    POINT pointer;
    // The keyboard can move it too, step by step.
    if (GetKeyState(VK_LBUTTON) >= 0 || !GetCursorPos(&pointer)) return false;
    RECT free = room(MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST));
    LONG width = at.right - at.left, height = at.bottom - at.top;
    at.left = settle(pointer.x - std::lround(grip_x * width), width, free.left, free.right, scale(window));
    at.top = settle(pointer.y - std::lround(grip_y * height), height, free.top, free.bottom, scale(window));
    at.right = at.left + width;
    at.bottom = at.top + height;
    return true;
}

LRESULT hit(HWND window, POINT pointer) {
    RECT at = rect(window);
    int edge = (int)(EDGE * scale(window));
    int across = (pointer.x >= at.right - edge) - (pointer.x < at.left + edge);
    int down = (pointer.y >= at.bottom - edge) - (pointer.y < at.top + edge);
    constexpr LRESULT hits[3][3] = {
        {HTTOPLEFT, HTTOP, HTTOPRIGHT},
        {HTLEFT, HTCAPTION, HTRIGHT},
        {HTBOTTOMLEFT, HTBOTTOM, HTBOTTOMRIGHT},
    };
    return hits[down + 1][across + 1];
}

bool is_under_pointer(HWND window) {
    POINT pointer;
    return GetCursorPos(&pointer) && WindowFromPoint(pointer) == window;
}

}  // namespace place
