// A song's cover over all other windows, with its buttons while the pointer is there: the small window of
// Some as a program of its own, made of nothing but what Windows has.
//
//     some-mini [--app <some.exe>] [--no-controls] <song>...
//
// `--app` is what its first button opens, and `--no-controls` leaves out Windows' media controls.

#include <windows.h>

#include <dwmapi.h>
#include <objbase.h>
#include <shellapi.h>
#include <windowsx.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <filesystem>
#include <memory>
#include <optional>

#include "controls.h"
#include "paint.h"
#include "place.h"
#include "sound.h"

/// The timers: of the buttons as they come and go, of the ring, and of what is done once a song plays
constexpr UINT_PTR FADE = 1;
constexpr UINT_PTR TICK = 2;
constexpr UINT_PTR TIDY = 3;
/// Going back within this many seconds leads to the song before.
constexpr double STARTS_OVER = 3;
/// How far the arrows go, in seconds
constexpr double STEP = 10;

using Clock = std::chrono::steady_clock;

class App {
public:
    App(HWND window, std::vector<std::wstring> songs, std::wstring app, bool has_controls)
        : window(window), sound(window), songs(std::move(songs)), app(std::move(app)) {
        if (!this->songs.empty()) sound.open(this->songs[0]);
        if (has_controls) controls = Controls::make(window);
    }

    void paint(HDC to);
    std::optional<Button> button(POINT place) const { return face ? face->button(place) : std::nullopt; }
    /// Does what `message` asks for, and says whether that was all.
    bool hear(UINT message, WPARAM wparam, LPARAM lparam);

private:
    bool has_next() const { return at + 1 < songs.size(); }
    void redraw() const { InvalidateRect(window, nullptr, FALSE); }
    void point_at(std::optional<Button> button, DWORD how);
    void fade();
    void follow();
    bool key(WPARAM key);
    void press(Button button);
    void toggle();
    void go_to(size_t to);
    void opened();
    void tell();
    void tidy();

    HWND window;
    Sound sound;
    std::unique_ptr<Controls> controls;
    std::vector<std::wstring> songs;
    size_t at = 0;
    bool playing = true;
    std::unique_ptr<Face> face;
    /// How far the buttons are there
    float shown = 0;
    /// When they were drawn last, while they come or go
    std::optional<Clock::time_point> faded;
    bool hovered = false;
    /// Whether the keyboard was used last
    bool keyed = false;
    std::optional<Button> over;
    std::optional<Button> pressed;
    std::wstring app;
};

static std::unique_ptr<App> self;

void App::paint(HDC to) {
    if (!face) {
        RECT inside{};
        GetClientRect(window, &inside);
        face = std::make_unique<Face>(std::max(inside.right, 1L), GetDpiForWindow(window) / 96.f, sound.song());
    }
    double length = sound.length();
    float progress = length > 0 ? (float)(sound.time() / length) : 0;
    face->draw({shown, progress, playing, has_next(), pressed ? pressed : over, pressed.has_value()});
    face->show(to);
}

bool App::hear(UINT message, WPARAM wparam, LPARAM lparam) {
    POINT pointer{GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};
    switch (message) {
        case WM_SIZE:
            face.reset();
            redraw();
            return true;
        case WM_NCMOUSEMOVE:
            point_at(std::nullopt, TME_LEAVE | TME_NONCLIENT);
            return true;
        case WM_MOUSEMOVE:
            point_at(button(pointer), TME_LEAVE);
            return true;
        case WM_MOUSELEAVE:
        case WM_NCMOUSELEAVE:
            // It goes from a button to the picture by leaving the one and entering the other.
            if (!place::is_under_pointer(window)) {
                hovered = false;
                over.reset();
                fade();
            }
            return true;
        case WM_LBUTTONDOWN:
            pressed = button(pointer);
            SetCapture(window);
            redraw();
            return true;
        case WM_LBUTTONUP: {
            auto was = std::exchange(pressed, std::nullopt);
            ReleaseCapture();
            if (was && was == button(pointer)) press(*was);
            redraw();
            return true;
        }
        case WM_KEYDOWN:
            return key(wparam);
        case WM_KILLFOCUS:
            keyed = false;
            fade();
            return true;
        case WM_TIMER:
            if (wparam == FADE) fade();
            else if (wparam == TICK) redraw();
            else if (wparam == TIDY) tidy();
            return true;
        case OPENED:
            opened();
            return true;
        case ENDED:
            if (has_next()) {
                go_to(at + 1);
            } else {
                // The last one waits at its start.
                playing = false;
                sound.pause(true);
                sound.open(songs[at]);
            }
            return true;
        case FAILED_TO_OPEN:
            // One that doesn't play is passed over.
            if (has_next()) {
                go_to(at + 1);
            } else {
                playing = false;
                tell();
            }
            return true;
        case PRESSED:
            if ((Press)wparam == Press::Next) press(Button::Next);
            else if ((Press)wparam == Press::Previous) press(Button::Previous);
            else if (((Press)wparam == Press::Play) != playing) toggle();
            return true;
    }
    return false;
}

void App::point_at(std::optional<Button> button, DWORD how) {
    TRACKMOUSEEVENT track{sizeof track, how, window, 0};
    TrackMouseEvent(&track);
    if (over != button) {
        over = button;
        redraw();
    }
    if (!hovered) {
        hovered = true;
        fade();
    }
}

/// Brings the buttons a step closer to where they are to be, and has the next one follow.
void App::fade() {
    /// How long it takes for about two thirds of the way, in seconds
    constexpr float PACE = 0.035f;
    float to = hovered || keyed ? 1.f : 0.f;
    auto now = Clock::now();
    auto last = std::exchange(faded, now);
    float step = last ? std::chrono::duration<float>(now - *last).count() : 0.016f;
    shown += (to - shown) * (1 - std::exp(-step / PACE));
    if (std::abs(to - shown) < 0.01f) {
        shown = to;
        faded.reset();
        KillTimer(window, FADE);
    } else if (!last) {
        SetTimer(window, FADE, USER_TIMER_MINIMUM, nullptr);
    }
    redraw();
    follow();
}

/// Has the ring drawn again each time it is half a pixel further, and only while it is seen.
void App::follow() {
    if (shown > 0 && playing) {
        double around = 22 * 6.2831853 * GetDpiForWindow(window) / 96;
        UINT time = (UINT)(std::clamp(sound.length() / around / 2, 0.1, 5.) * 1000);
        SetCoalescableTimer(window, TICK, time, nullptr, time / 4);
    } else {
        KillTimer(window, TICK);
    }
}

bool App::key(WPARAM key) {
    bool control = GetKeyState(VK_CONTROL) < 0;
    auto step = [&](double by) { sound.seek(std::clamp(sound.time() + by, 0., sound.length())); };
    switch (key) {
        case VK_SPACE:
        case 'K': toggle(); break;
        case VK_LEFT: control ? press(Button::Previous) : step(-STEP); break;
        case VK_RIGHT: control ? press(Button::Next) : step(STEP); break;
        case VK_ESCAPE: press(Button::Grow); break;
        default: return false;
    }
    keyed = true;
    fade();
    return true;
}

void App::press(Button button) {
    switch (button) {
        case Button::Close:
            PostMessageW(window, WM_CLOSE, 0, 0);
            break;
        case Button::Grow:
            if (!app.empty() && at < songs.size()) {
                std::wstring song = L"\"" + songs[at] + L"\"";
                ShellExecuteW(nullptr, nullptr, app.c_str(), song.c_str(), nullptr, SW_SHOWNORMAL);
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
            break;
        case Button::Play:
            toggle();
            break;
        case Button::Next:
            if (has_next()) go_to(at + 1);
            break;
        case Button::Previous:
            if (at > 0 && sound.time() <= STARTS_OVER) go_to(at - 1);
            else sound.seek(0);
            redraw();
            break;
    }
}

void App::toggle() {
    playing = !playing;
    sound.pause(!playing);
    tell();
    follow();
    redraw();
}

void App::go_to(size_t to) {
    at = to;
    playing = true;
    sound.open(songs[to]);
    sound.pause(false);
}

/// Shows the song that was opened.
void App::opened() {
    Song song = sound.song();
    if (face) face->change(song);
    if (controls) controls->show(song, has_next());
    tell();
    follow();
    redraw();
    SetTimer(window, TIDY, 2000, nullptr);
}

/// Tells Windows how it is.
void App::tell() {
    if (controls) controls->tell(playing, sound.time(), sound.length());
}

/// Gives back what was only needed to open a song.
void App::tidy() {
    KillTimer(window, TIDY);
    CoFreeUnusedLibrariesEx(0, 0);
    HEAP_OPTIMIZE_RESOURCES_INFORMATION how{HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, 0};
    HeapSetInformation(nullptr, HeapOptimizeResources, &how, sizeof how);
}

static void move_to(HWND window, const RECT& at, UINT flags) {
    SetWindowPos(window, nullptr, at.left, at.top, at.right - at.left, at.bottom - at.top, flags | SWP_NOZORDER);
}

static LRESULT CALLBACK answer(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    POINT pointer{GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};
    switch (message) {
        case WM_NCCALCSIZE:
            // The window shows all over what would be its frame.
            if (wparam) return 0;
            break;
        case WM_NCACTIVATE:
            // Windows would draw the frame as it was before Vista.
            return DefWindowProcW(window, message, wparam, -1);
        case WM_ERASEBKGND:
            return 1;
        case WM_GETMINMAXINFO:
            place::limit(window, *(MINMAXINFO*)lparam);
            return 0;
        case WM_SIZING:
            place::fit(window, wparam, *(RECT*)lparam);
            return TRUE;
        case WM_NCLBUTTONDOWN:
            place::grip(window, pointer);
            break;
        case WM_MOVING:
            if (place::drag(window, *(RECT*)lparam)) return TRUE;
            break;
        case WM_NCHITTEST: {
            LRESULT hit = place::hit(window, pointer);
            ScreenToClient(window, &pointer);
            return hit == HTCAPTION && self && self->button(pointer) ? HTCLIENT : hit;
        }
        case WM_DPICHANGED:
            move_to(window, *(RECT*)lparam, SWP_NOACTIVATE);
            return 0;
        case WM_PAINT: {
            PAINTSTRUCT paint;
            HDC dc = BeginPaint(window, &paint);
            if (self) self->paint(dc);
            EndPaint(window, &paint);
            return 0;
        }
        case WM_DESTROY:
            PostQuitMessage(0);
            return 0;
        default:
            if (self && self->hear(message, wparam, lparam)) return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int) {
    std::vector<std::wstring> songs;
    std::wstring app;
    bool has_controls = true;
    int count = 0;
    wchar_t** given = CommandLineToArgvW(GetCommandLineW(), &count);
    for (int i = 1; i < count; i++) {
        std::wstring_view it = given[i];
        if (it == L"--app" && i + 1 < count) app = given[++i];
        else if (it == L"--no-controls") has_controls = false;
        else songs.push_back(std::filesystem::absolute(it));
    }
    LocalFree(given);

    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    load_fonts();
    WNDCLASSEXW about{sizeof about};
    about.lpfnWndProc = answer;
    about.hInstance = instance;
    about.hIcon = LoadIconW(instance, MAKEINTRESOURCEW(1));
    about.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    about.hbrBackground = (HBRUSH)GetStockObject(BLACK_BRUSH);
    about.lpszClassName = L"SomeMini";
    RegisterClassExW(&about);
    // The frame gives it the shadow and lets it be resized. None of it is seen.
    DWORD style = WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX;
    HWND window = CreateWindowExW(WS_EX_TOPMOST, about.lpszClassName, L"Some", style, 0, 0, 1, 1, nullptr, nullptr, instance, nullptr);
    if (!window) return 1;
    DWM_WINDOW_CORNER_PREFERENCE round = DWMWCP_ROUND;
    DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &round, sizeof round);
    self = std::make_unique<App>(window, std::move(songs), std::move(app), has_controls);
    move_to(window, place::first(window), SWP_FRAMECHANGED);
    ShowWindow(window, SW_SHOW);
    SetForegroundWindow(window);
    MSG message;
    while (GetMessageW(&message, nullptr, 0, 0) > 0) DispatchMessageW(&message);
    // The thread of the sound still has it, and all goes with the process.
    ExitProcess(0);
}
