use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;

/// Converts "r, g, b" (0-255 each) to a Windows COLORREF.
pub const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}

pub const BG: COLORREF = rgb(18, 18, 20);
pub const TEXT: COLORREF = rgb(242, 242, 246);
pub const TEXT_DIM: COLORREF = rgb(150, 150, 158);
pub const TEXT_FAINT: COLORREF = rgb(110, 110, 118);
pub const ACCENT: COLORREF = rgb(255, 255, 255);
pub const BUTTON_BG: COLORREF = rgb(44, 44, 50);
pub const TRACK_BG: COLORREF = rgb(40, 40, 47);
pub const ROW_CURRENT: COLORREF = rgb(43, 43, 48);
pub const KNOB: COLORREF = rgb(240, 240, 245);

pub unsafe fn fill(hdc: HDC, rect: &RECT, color: COLORREF) {
    SetDCBrushColor(hdc, color);
    FillRect(hdc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
}

pub unsafe fn text(
    hdc: HDC,
    s: &str,
    mut rect: RECT,
    color: COLORREF,
    format: DRAW_TEXT_FORMAT,
) {
    if s.is_empty() {
        return;
    }
    let mut w: Vec<u16> = s.encode_utf16().collect();
    SetTextColor(hdc, color);
    DrawTextW(hdc, &mut w, &mut rect, format);
}

pub unsafe fn rounded(hdc: HDC, rect: &RECT, color: COLORREF, diameter: i32) {
    SetDCBrushColor(hdc, color);
    let brush = SelectObject(hdc, GetStockObject(DC_BRUSH));
    let pen = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, diameter, diameter);
    SelectObject(hdc, pen);
    SelectObject(hdc, brush);
}

pub unsafe fn button(hdc: HDC, rect: &RECT, label: &str, font: HFONT, primary: bool) {
    let bg = if primary { ACCENT } else { BUTTON_BG };
    rounded(hdc, rect, bg, 12);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    text(
        hdc,
        label,
        *rect,
        if primary { BG } else { TEXT },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    SelectObject(hdc, old);
}

/// Draw a horizontal slider between x0 and x1 with the knob at `fraction`.
pub unsafe fn slider(hdc: HDC, x0: i32, x1: i32, y_center: i32, fraction: f32, knob: bool) {
    let frac = fraction.clamp(0.0, 1.0);
    let track = RECT {
        left: x0,
        top: y_center - 3,
        right: x1,
        bottom: y_center + 3,
    };
    rounded(hdc, &track, TRACK_BG, 6);

    let kx = x0 + ((x1 - x0) as f32 * frac).round() as i32;
    if kx > x0 {
        let filled = RECT {
            left: x0,
            top: y_center - 3,
            right: kx,
            bottom: y_center + 3,
        };
        rounded(hdc, &filled, ACCENT, 6);
    }

    if knob {
        let r = 6;
        rounded(hdc, &RECT { left: kx-r, top: y_center-r, right: kx+r, bottom: y_center+r }, KNOB, 2*r);
    }
}
