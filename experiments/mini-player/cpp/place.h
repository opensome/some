// Where the window is and how large: a square between two sizes, that stands beside the edges of the screen
// it is dragged close to. The rules are those of the app's `frame.rs`.

#pragma once

#include <windows.h>

namespace place {

/// Where it opens: in the corner at the bottom right.
RECT first(HWND window);
void limit(HWND window, MINMAXINFO& limits);
/// Keeps it a square while it is dragged by `side`. What is across from there stays where it is.
void fit(HWND window, WPARAM side, RECT& at);
/// Notes where the pointer was pressed. It has moved on by the time that counts as dragging.
void grip(HWND window, POINT pointer);
/// Puts it where it is dragged, or beside the edge that is close. Windows goes on from where it is, and so it
/// would never get away from an edge again.
bool drag(HWND window, RECT& at);
/// The edge that is at a place of the screen, or HTCAPTION, by which the window is dragged
LRESULT hit(HWND window, POINT pointer);
bool is_under_pointer(HWND window);

}  // namespace place
