#include "paint.h"

#include <shlwapi.h>
#include <wincodec.h>
#include <winrt/base.h>

#include <algorithm>
#include <cmath>

using winrt::check_hresult;
using winrt::com_ptr;

/// The colours, as red, green, and blue: the dark ones of the app.
constexpr UINT32 LEAF = 0xabd290;
constexpr UINT32 INK = 0x183706;
constexpr UINT32 LIGHT = 0xe1e4d9;
constexpr UINT32 BLANK = 0x1c211a;

/// Sizes in dp, those of the app's small window
constexpr float EDGE = 8;
constexpr float BUTTON = 32;
constexpr float SYMBOL = 20;
constexpr float RING = 48;
constexpr float DISC = 36;
constexpr float STROKE = 3;
constexpr float GAP = 4;
constexpr float TITLE_EM = 14, TITLE_HEIGHT = 20;
constexpr float DETAILS_EM = 12, DETAILS_HEIGHT = 16;

/// Letters are drawn this many times as large, and scaled down: Windows bends small ones to the pixels.
constexpr int FINER = 4;

constexpr float TURN = 6.2831853f;

Canvas::Canvas(int width, int height) : width(width), height(height) {
    BITMAPINFO about{};
    about.bmiHeader = {sizeof(BITMAPINFOHEADER), width, -height, 1, 32, BI_RGB};
    bitmap = CreateDIBSection(nullptr, &about, DIB_RGB_COLORS, (void**)&pixels, nullptr, 0);
    if (!bitmap) winrt::throw_last_error();
    dc = CreateCompatibleDC(nullptr);
    SelectObject(dc, bitmap);
}

Canvas::~Canvas() {
    DeleteDC(dc);
    DeleteObject(bitmap);
}

Mask::Mask(const std::wstring& text, const wchar_t* font, int weight, float em, int width, int height) : width(width) {
    cover.resize((size_t)width * height);
    // Windows doesn't take a text without letters.
    if (text.empty()) return;
    Canvas large(width * FINER, height * FINER);
    auto make = [&](const wchar_t* font, int weight) {
        int size = -(int)std::lround(em * FINER);
        return CreateFontW(size, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, font);
    };
    HFONT made = make(font, FW_NORMAL);
    HGDIOBJ before = SelectObject(large.dc, made);
    std::vector<WORD> known(text.size());
    GetGlyphIndicesW(large.dc, text.data(), (int)text.size(), known.data(), GGI_MARK_NONEXISTING_GLYPHS);
    if (std::ranges::count(known, 0xffff)) {
        // Windows' own font has the others, and knows where to look for the rest.
        HFONT other = make(L"Segoe UI", weight);
        SelectObject(large.dc, other);
        DeleteObject(made);
        made = other;
    }
    SetBkMode(large.dc, TRANSPARENT);
    SetTextColor(large.dc, 0xffffff);
    RECT room{0, 0, large.width, large.height};
    DrawTextW(large.dc, text.data(), (int)text.size(), &room, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(large.dc, before);
    DeleteObject(made);
    GdiFlush();
    for (int y = 0; y < height; y++) {
        for (int x = 0; x < width; x++) {
            UINT32 sum = 0;
            for (int line = y * FINER; line < (y + 1) * FINER; line++) {
                const UINT32* row = large.pixels + (size_t)line * large.width + x * FINER;
                for (int column = 0; column < FINER; column++) sum += row[column] & 0xff;
            }
            cover[(size_t)y * width + x] = (BYTE)(sum / (FINER * FINER));
        }
    }
}

/// `over` on `under`, with `alpha` of 256
static UINT32 mix(UINT32 under, UINT32 over, UINT32 alpha) {
    auto part = [&](UINT64 mask) { return (UINT32)(((under & mask) * (256 - alpha) + (over & mask) * alpha) >> 8 & mask); };
    return part(0xff00ff) | part(0x00ff00);
}

/// How much of a pixel is covered whose middle is `inside` pixels within an edge
static float edge(float inside) { return std::clamp(inside + 0.5f, 0.f, 1.f); }

void load_fonts() {
    for (int id = 1; id <= 3; id++) {
        HRSRC found = FindResourceW(nullptr, MAKEINTRESOURCEW(id), RT_RCDATA);
        if (!found) continue;
        DWORD count = 0;
        // Windows copies the font.
        AddFontMemResourceEx(LockResource(LoadResource(nullptr, found)), SizeofResource(nullptr, found), nullptr, &count);
    }
}

/// The middle of a picture, scaled to `side`
static std::vector<UINT32> scaled(const std::vector<BYTE>& file, int side) {
    auto factory = winrt::create_instance<IWICImagingFactory>(CLSID_WICImagingFactory);
    com_ptr<IStream> stream;
    stream.attach(SHCreateMemStream(file.data(), (UINT)file.size()));
    com_ptr<IWICBitmapDecoder> decoder;
    check_hresult(factory->CreateDecoderFromStream(stream.get(), nullptr, WICDecodeMetadataCacheOnDemand, decoder.put()));
    com_ptr<IWICBitmapFrameDecode> frame;
    check_hresult(decoder->GetFrame(0, frame.put()));
    UINT width = 0, height = 0;
    check_hresult(frame->GetSize(&width, &height));
    int least = (int)std::min(width, height);
    WICRect middle{((int)width - least) / 2, ((int)height - least) / 2, least, least};
    com_ptr<IWICBitmapClipper> clipper;
    check_hresult(factory->CreateBitmapClipper(clipper.put()));
    check_hresult(clipper->Initialize(frame.get(), &middle));
    com_ptr<IWICBitmapScaler> scaler;
    check_hresult(factory->CreateBitmapScaler(scaler.put()));
    check_hresult(scaler->Initialize(clipper.get(), side, side, WICBitmapInterpolationModeFant));
    com_ptr<IWICFormatConverter> converter;
    check_hresult(factory->CreateFormatConverter(converter.put()));
    check_hresult(converter->Initialize(scaler.get(), GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, nullptr, 0, WICBitmapPaletteTypeCustom));
    std::vector<UINT32> pixels((size_t)side * side);
    check_hresult(converter->CopyPixels(nullptr, side * 4, (UINT)pixels.size() * 4, (BYTE*)pixels.data()));
    for (auto& pixel : pixels) pixel &= 0xffffff;
    return pixels;
}

Face::Face(int side, float scale, const Song& song) : side(side), scale(scale), canvas(side, side) {
    int size = (int)std::lround(SYMBOL * scale);
    for (int i = 0; i < 7; i++) symbols[i] = Mask(std::wstring(1, (wchar_t)(L'A' + i)), L"Some Mini Icons", 0, SYMBOL * scale, size, size);
    change(song);
}

void Face::change(const Song& song) {
    int width = side - (int)(2 * EDGE * scale);
    title = Mask(song.title, L"Some Mini Title", FW_SEMIBOLD, TITLE_EM * scale, width, (int)std::lround(TITLE_HEIGHT * scale));
    artist = Mask(song.artist, L"Some Mini Text", FW_NORMAL, DETAILS_EM * scale, width, (int)std::lround(DETAILS_HEIGHT * scale));
    // The one before is given back first.
    picture = {};
    try {
        if (song.cover) picture = scaled(*song.cover, side);
    } catch (...) {
    }
    if (picture.empty()) {
        picture.assign((size_t)side * side, BLANK);
        int start = (side - symbols[6].width) / 2;
        stamp(picture.data(), symbols[6], start, start, LIGHT, 0.6f);
    }
}

float Face::middle() const {
    // The rows stand as far from each other as they can.
    float free = side / scale - 2 * EDGE - BUTTON - RING - TITLE_HEIGHT - DETAILS_HEIGHT;
    return (EDGE + BUTTON + free / 2 + RING / 2) * scale;
}

Face::Place Face::place(Button button) const {
    float corner = (EDGE + BUTTON / 2) * scale, half = side / 2.f, beside = (RING / 2 + GAP + BUTTON / 2) * scale;
    float size = BUTTON * scale;
    switch (button) {
        case Button::Grow: return {corner, corner, size};
        case Button::Close: return {side - corner, corner, size};
        case Button::Previous: return {half - beside, middle(), size};
        case Button::Next: return {half + beside, middle(), size};
        default: return {half, middle(), DISC * scale};
    }
}

std::optional<Button> Face::button(POINT at) const {
    for (Button button : {Button::Grow, Button::Close, Button::Previous, Button::Play, Button::Next}) {
        auto [x, y, size] = place(button);
        if (std::hypot(at.x - x, at.y - y) <= size / 2) return button;
    }
    return std::nullopt;
}

template <typename Cover>
void Face::shape(float x, float y, float radius, Cover cover) {
    auto first = [&](float middle) { return (int)std::max(middle - radius - 1, 0.f); };
    auto last = [&](float middle) { return std::min((int)(middle + radius + 2), side); };
    for (int row = first(y); row < last(y); row++) {
        for (int column = first(x); column < last(x); column++) {
            float dx = column + 0.5f - x, dy = row + 0.5f - y;
            auto [alpha, ink] = cover(std::hypot(dx, dy), dx, dy);
            if (alpha <= 0) continue;
            UINT32& pixel = canvas.pixels[(size_t)row * side + column];
            pixel = mix(pixel, ink, (UINT32)(alpha * 256));
        }
    }
}

void Face::stamp(UINT32* pixels, const Mask& mask, int left, int top, UINT32 ink, float alpha) const {
    UINT32 whole = (UINT32)(alpha * 257);
    for (size_t i = 0; i < mask.cover.size(); i++) {
        if (!mask.cover[i]) continue;
        UINT32& pixel = pixels[(top + i / mask.width) * side + left + i % mask.width];
        pixel = mix(pixel, ink, mask.cover[i] * whole >> 8);
    }
}

/// The disc of the play button, and around it how far the song is
void Face::ring(const Look& look) {
    auto [x, y, disc] = place(Button::Play);
    float half = STROKE / 2 * scale, radius = (RING / 2 - 2) * scale;
    float end = std::clamp(look.progress, 0.f, 1.f), shown = look.shown;
    float sin = std::sin(end * TURN), cos = std::cos(end * TURN);
    shape(x, y, radius + half, [&, disc = disc](float far_, float dx, float dy) -> std::pair<float, UINT32> {
        if (far_ < disc / 2 + 1) return {edge(disc / 2 - far_) * shown, LEAF};
        float line = edge(half - std::abs(far_ - radius));
        float turn = std::atan2(dx, -dy) / TURN;
        if (turn < 0) turn += 1;
        float done = line;
        if (end <= 0) {
            done = 0;
        } else if (turn > end) {
            // Its ends are round.
            float first = edge(half - std::hypot(dx, dy + radius));
            float last = edge(half - std::hypot(dx - radius * sin, dy + radius * cos));
            done = std::min(std::max(first, last), line);
        }
        return {(done + 0.35f * line * (1 - done)) * shown, LEAF};
    });
}

void Face::draw(const Look& look) {
    float shown = look.shown;
    if (shown <= 0) {
        std::ranges::copy(picture, canvas.pixels);
        return;
    }
    UINT32 dark = (UINT32)(0.6f * shown * 256);
    for (size_t i = 0; i < picture.size(); i++) canvas.pixels[i] = mix(picture[i], 0, dark);
    ring(look);
    auto ink_of = [](Button button) { return button == Button::Play ? INK : LIGHT; };
    if (look.over) {
        auto [x, y, size] = place(*look.over);
        float alpha = (look.pressed ? 0.12f : 0.08f) * shown;
        shape(x, y, size / 2, [&, size = size](float far_, float, float) { return std::pair(edge(size / 2 - far_) * alpha, ink_of(*look.over)); });
    }
    const std::pair<Button, int> all[] = {{Button::Grow, 0}, {Button::Close, 1}, {Button::Previous, 2}, {Button::Next, 3}, {Button::Play, look.playing ? 4 : 5}};
    for (auto [button, symbol] : all) {
        auto [x, y, _] = place(button);
        float half = symbols[symbol].width / 2.f;
        bool off = button == Button::Next && !look.has_next;
        stamp(canvas.pixels, symbols[symbol], (int)std::lround(x - half), (int)std::lround(y - half), ink_of(button), off ? 0.38f * shown : shown);
    }
    int left = (int)(EDGE * scale);
    float foot = side - EDGE * scale;
    stamp(canvas.pixels, title, left, (int)std::lround(foot - (DETAILS_HEIGHT + TITLE_HEIGHT) * scale), LIGHT, shown);
    stamp(canvas.pixels, artist, left, (int)std::lround(foot - DETAILS_HEIGHT * scale), LIGHT, 0.8f * shown);
}

void Face::show(HDC to) const { BitBlt(to, 0, 0, side, side, canvas.dc, 0, 0, SRCCOPY); }
