use std::cell::Cell;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LRESULT, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, DeleteObject, DrawFocusRect, DrawTextW, EndPaint, FillRect,
    GetStockObject, GetSysColor, InvalidateRect, Polyline, RedrawWindow, RoundRect, SelectObject, SetBkColor, SetBkMode,
    SetDCBrushColor, SetTextColor, COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_HIGHLIGHT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, DC_BRUSH, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    HDC, HFONT, NULL_PEN, PAINTSTRUCT, PS_SOLID, RDW_ALLCHILDREN, RDW_INVALIDATE, TRANSPARENT,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DrawIconEx, GetClientRect, GetDlgCtrlID, GetWindowTextW,
    SendMessageW, SetWindowTextW, SystemParametersInfoW, BS_OWNERDRAW,
    DI_NORMAL, ICON_BIG, SPI_GETHIGHCONTRAST, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_GETFONT,
    WM_GETICON, WM_PAINT, WM_SETFONT,
    WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};

pub const WIDTH: i32 = 696;
pub const HEIGHT: i32 = 614;
pub const THEME_COMMAND: usize = 2004;
const HEADER: usize = 2001;
const INPUT: usize = 2002;
const OUTPUT: usize = 2003;
const ACCENT_TEXT: usize = 2005;
const SS_NOPREFIX: u32 = 0x80;
const SS_OWNERDRAW: u32 = 0x0d;
const SS_ENDELLIPSIS: u32 = 0x4000;
const PINK: u32 = rgb(0xcf4995);
const SAMPLES: usize = 50;

#[derive(Clone, Copy)]
struct LevelHistory {
    samples: [u8; SAMPLES],
    count: usize,
}

const EMPTY_HISTORY: LevelHistory = LevelHistory {
    samples: [0; SAMPLES],
    count: 0,
};

thread_local! {
    static DARK: Cell<bool> = const { Cell::new(false) };
    static INPUT_HISTORY: Cell<LevelHistory> = const { Cell::new(EMPTY_HISTORY) };
    static OUTPUT_HISTORY: Cell<LevelHistory> = const { Cell::new(EMPTY_HISTORY) };
}

pub struct Dashboard {
    children: Vec<HWND>,
    fonts: [HFONT; 3],
    status: HWND,
    toggle: HWND,
    theme_toggle: HWND,
    input: HWND,
    output: HWND,
    level_labels: [HWND; 2],
    last_levels: [Option<i32>; 2],
    route: HWND,
    cable: HWND,
    last_status: &'static str,
    last_bypass: Option<bool>,
    last_route: (String, String),
}

impl Dashboard {
    pub unsafe fn new(parent: HWND, instance: HINSTANCE, toggle_id: usize, dark: bool) -> Option<Self> {
        DARK.set(dark);
        clear_history();
        let mut ui = Self {
            children: Vec::new(),
            fonts: [font(-16, 400), font(-20, 600), font(-34, 700)],
            status: null_mut(),
            toggle: null_mut(),
            theme_toggle: null_mut(),
            input: null_mut(),
            output: null_mut(),
            level_labels: [null_mut(); 2],
            last_levels: [None; 2],
            route: null_mut(),
            cable: null_mut(),
            last_status: "",
            last_bypass: None,
            last_route: (String::new(), String::new()),
        };
        let fonts = ui.fonts;
        let mut control = |class: &str,
                           label: &str,
                           [x, y, width, height]: [i32; 4],
                           style: u32,
                           id: usize,
                           font: HFONT| {
            let hwnd = CreateWindowExW(
                0, wide(class).as_ptr(), wide(label).as_ptr(), WS_CHILD | WS_VISIBLE | style,
                x, y, width, height, parent, id as _, instance, null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }
            ui.children.push(hwnd);
            if !font.is_null() {
                SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
            }
            Some(hwnd)
        };
        let [body, heading, title] = fonts;
        control("STATIC", "Noise Ditch", [72, 19, 400, 43], 0, HEADER, title)?;
        control("STATIC", "LIVE AUDIO  ·  LAST 5 SECONDS", [74, 62, 400, 20], 0, HEADER, body)?;
        ui.theme_toggle = control(
            "BUTTON", theme_action(dark), [506, 26, 142, 34],
            WS_TABSTOP | BS_OWNERDRAW as u32, THEME_COMMAND, body,
        )?;
        control("STATIC", "CALL STATUS", [44, 108, 320, 22], 0, ACCENT_TEXT, body)?;
        ui.status = control("STATIC", "", [44, 135, 330, 38], SS_NOPREFIX, 0, body)?;
        ui.toggle = control(
            "BUTTON", "Turn on noise cancellation", [392, 118, 236, 42],
            WS_TABSTOP | BS_OWNERDRAW as u32, toggle_id, body,
        )?;
        control("STATIC", "MICROPHONE INPUT", [44, 207, 250, 22], 0, 0, body)?;
        control("STATIC", "VIRTUAL MIC OUTPUT", [356, 207, 270, 22], 0, ACCENT_TEXT, body)?;
        ui.level_labels[0] = control("STATIC", "— dBFS", [44, 232, 260, 35], 0, 0, heading)?;
        ui.level_labels[1] = control("STATIC", "— dBFS", [356, 232, 260, 35], 0, 0, heading)?;
        ui.input = control("STATIC", "Microphone input over the last five seconds", [44, 271, 272, 43], SS_OWNERDRAW, INPUT, body)?;
        ui.output = control("STATIC", "Virtual microphone output over the last five seconds", [356, 271, 272, 43], SS_OWNERDRAW, OUTPUT, body)?;
        control("STATIC", "Audio Setup", [44, 359, 560, 27], 0, 0, heading)?;
        control("STATIC", "CONNECTED DEVICES", [44, 395, 560, 22], 0, 0, body)?;
        ui.route = control("STATIC", "", [44, 419, 584, 22], SS_NOPREFIX | SS_ENDELLIPSIS, 0, body)?;
        ui.cable = control("STATIC", "", [44, 444, 584, 22], SS_NOPREFIX | SS_ENDELLIPSIS, 0, body)?;
        control("STATIC", "IN AIRCALL OR YOUR SOFTPHONE", [44, 475, 560, 22], 0, 0, body)?;
        control("STATIC", "Microphone: CABLE Output (or Noise Ditch Microphone)", [44, 498, 584, 22], 0, 0, body)?;
        control("STATIC", "Speaker: your headset", [44, 524, 584, 22], 0, 0, body)?;
        Some(ui)
    }

    pub unsafe fn refresh(&mut self, status: &'static str, bypass: bool, route: (String, String), levels: Option<(f32, f32)>) {
        if self.last_status != status {
            SetWindowTextW(self.status, wide(status).as_ptr());
            self.last_status = status;
        }
        if self.last_bypass != Some(bypass) {
            let action = if bypass { "Turn on noise cancellation" } else { "Pause noise cancellation" };
            SetWindowTextW(self.toggle, wide(action).as_ptr());
            self.last_bypass = Some(bypass);
        }
        if self.last_route != route {
            SetWindowTextW(self.route, wide(&route.0).as_ptr());
            SetWindowTextW(self.cable, wide(&route.1).as_ptr());
            self.last_route = route;
        }
        let readings = [levels.map(|(input, _)| input), levels.map(|(_, output)| output)];
        for (index, db) in readings.into_iter().enumerate() {
            let level = db.filter(|value| value.is_finite()).map(|value| value.round() as i32);
            if self.last_levels[index] != level {
                let label = level.map_or_else(|| "— dBFS".to_string(), |db| format!("{db} dBFS"));
                SetWindowTextW(self.level_labels[index], wide(&label).as_ptr());
                self.last_levels[index] = level;
            }
        }
        if push_level(&INPUT_HISTORY, levels.map(|(input, _)| input)) {
            InvalidateRect(self.input, null_mut(), 0);
        }
        if push_level(&OUTPUT_HISTORY, levels.map(|(_, output)| output)) {
            InvalidateRect(self.output, null_mut(), 0);
        }
    }

    pub unsafe fn set_dark(&self, parent: HWND, dark: bool) {
        DARK.set(dark);
        SetWindowTextW(self.theme_toggle, wide(theme_action(dark)).as_ptr());
        RedrawWindow(parent, null_mut(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

pub fn clear_history() {
    INPUT_HISTORY.set(EMPTY_HISTORY);
    OUTPUT_HISTORY.set(EMPTY_HISTORY);
}

fn theme_action(dark: bool) -> &'static str {
    if dark { "Light mode" } else { "Dark mode" }
}

fn push_level(history: &'static std::thread::LocalKey<Cell<LevelHistory>>, db: Option<f32>) -> bool {
    let mut next = history.get();
    if let Some(db) = db {
        next.samples.rotate_left(1);
        next.samples[SAMPLES - 1] = ((db + 80.0).clamp(0.0, 80.0) * 1.25).round() as u8;
        next.count = (next.count + 1).min(SAMPLES);
    } else if next.count != 0 {
        next = EMPTY_HISTORY;
    } else {
        return false;
    }
    history.set(next);
    true
}

#[derive(Clone, Copy)]
struct Palette {
    canvas: u32,
    card: u32,
    text: u32,
    accent: u32,
    track: u32,
    button: u32,
    button_text: u32,
    border: u32,
}

unsafe fn palette() -> Palette {
    let mut contrast: HIGHCONTRASTW = std::mem::zeroed();
    contrast.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    if SystemParametersInfoW(
        SPI_GETHIGHCONTRAST, contrast.cbSize, (&mut contrast as *mut HIGHCONTRASTW).cast(), 0,
    ) != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
    {
        return Palette {
            canvas: GetSysColor(COLOR_WINDOW),
            card: GetSysColor(COLOR_WINDOW),
            text: GetSysColor(COLOR_WINDOWTEXT),
            accent: GetSysColor(COLOR_HIGHLIGHT),
            track: GetSysColor(COLOR_BTNFACE),
            button: GetSysColor(COLOR_BTNFACE),
            button_text: GetSysColor(COLOR_BTNTEXT),
            border: GetSysColor(COLOR_WINDOWTEXT),
        };
    }
    if DARK.get() {
        return Palette {
            canvas: rgb(0x000000),
            card: rgb(0x111013),
            text: rgb(0xffffff),
            accent: rgb(0xf276bb),
            track: rgb(0x262329),
            button: PINK,
            button_text: rgb(0x000000),
            border: rgb(0x39353d),
        };
    }
    Palette {
        canvas: rgb(0xe3e3e2),
        card: rgb(0xffffff),
        text: rgb(0x000000),
        accent: PINK,
        track: rgb(0xe3e3e2),
        button: PINK,
        button_text: rgb(0x000000),
        border: rgb(0xcecbcf),
    }
}

pub unsafe fn paint_message(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, toggle_id: usize,
) -> Option<LRESULT> {
    match message {
        WM_PAINT => {
            let colors = palette();
            let mut state: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut state);
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            fill(dc, &client, colors.canvas);
            let icon = SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) as _;
            DrawIconEx(dc, 24, 24, icon, 36, 36, 0, null_mut(), DI_NORMAL);
            card(dc, &rect(24, 94, 648, 182), colors, colors.border);
            card(dc, &rect(24, 194, 334, 329), colors, colors.border);
            card(dc, &rect(338, 194, 648, 329), colors, colors.accent);
            card(dc, &rect(24, 341, 648, 558), colors, colors.border);
            EndPaint(hwnd, &state);
            Some(0)
        }
        WM_CTLCOLORSTATIC => {
            let colors = palette();
            let dc = wparam as HDC;
            let id = GetDlgCtrlID(lparam as HWND) as usize;
            let background = if id == HEADER {
                colors.canvas
            } else {
                colors.card
            };
            SetTextColor(dc, if id == ACCENT_TEXT { colors.accent } else { colors.text });
            SetBkColor(dc, background);
            SetDCBrushColor(dc, background);
            Some(GetStockObject(DC_BRUSH) as LRESULT)
        }
        WM_DRAWITEM if lparam != 0 => {
            let item = &*(lparam as *const DRAWITEMSTRUCT);
            let colors = palette();
            let dc = item.hDC;
            let bounds = item.rcItem;
            match item.CtlID as usize {
                INPUT | OUTPUT => {
                    let history = if item.CtlID as usize == INPUT { INPUT_HISTORY.get() } else { OUTPUT_HISTORY.get() };
                    paint_sparkline(item.hwndItem, dc, bounds, colors, history);
                }
                id if id == toggle_id || id == THEME_COMMAND => {
                    let theme = id == THEME_COMMAND;
                    fill(dc, &bounds, if theme { colors.canvas } else { colors.card });
                    let pressed = item.itemState & ODS_SELECTED != 0;
                    let secondary = pressed || theme;
                    let button = if secondary { colors.track } else { colors.button };
                    rounded(dc, &bounds, 13, button);
                    let mut text = [0u16; 80];
                    let len = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
                    let mut label = bounds;
                    SetBkMode(dc, TRANSPARENT as i32);
                    draw_centered(item.hwndItem, dc, &text[..len.max(0) as usize], &mut label, if secondary { colors.text } else { colors.button_text });
                    if item.itemState & ODS_FOCUS != 0 {
                        DrawFocusRect(dc, &rect(bounds.left + 4, bounds.top + 4, bounds.right - 4, bounds.bottom - 4));
                    }
                }
                _ => return None,
            }
            Some(1)
        }
        _ => None,
    }
}

unsafe fn card(dc: HDC, area: &RECT, colors: Palette, border: u32) {
    rounded(dc, area, 14, border);
    let inner = rect(area.left + 1, area.top + 1, area.right - 1, area.bottom - 1);
    rounded(dc, &inner, 13, colors.card);
}

unsafe fn paint_sparkline(hwnd: HWND, dc: HDC, bounds: RECT, colors: Palette, history: LevelHistory) {
    fill(dc, &bounds, colors.card);
    rounded(dc, &bounds, 12, colors.track);
    let chart = rect(bounds.left + 8, bounds.top + 6, bounds.right - 8, bounds.bottom - 6);
    rounded(dc, &chart, 8, colors.card);
    if history.count == 0 {
        let mut label = bounds;
        draw_centered(hwnd, dc, &wide("Waiting for audio"), &mut label, colors.text);
        return;
    }
    let plot = rect(chart.left + 4, chart.top + 4, chart.right - 4, chart.bottom - 4);
    let width = plot.right - plot.left - 1;
    let height = plot.bottom - plot.top - 1;
    for fraction in [1, 2, 3] {
        let y = plot.top + height * fraction / 4;
        fill(dc, &rect(plot.left, y, plot.right, y + 1), colors.track);
    }
    let mut points = [POINT { x: 0, y: 0 }; SAMPLES];
    let first = SAMPLES - history.count;
    for (index, point) in points.iter_mut().enumerate().skip(first) {
        point.x = plot.left + index as i32 * width / (SAMPLES as i32 - 1);
        point.y = plot.bottom - 1 - i32::from(history.samples[index]) * height / 100;
    }
    if history.count == 1 {
        let p = points[SAMPLES - 1];
        fill(dc, &rect(p.x - 2, p.y - 1, p.x + 1, p.y + 2), colors.accent);
        return;
    }
    let pen = CreatePen(PS_SOLID, 2, colors.accent);
    if !pen.is_null() {
        let old_pen = SelectObject(dc, pen);
        Polyline(dc, points[first..].as_ptr(), history.count as i32);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

unsafe fn draw_centered(hwnd: HWND, dc: HDC, text: &[u16], bounds: &mut RECT, color: u32) {
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    let previous = if font.is_null() { null_mut() } else { SelectObject(dc, font) };
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    DrawTextW(dc, text.as_ptr(), text.len() as i32, bounds, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    if !previous.is_null() {
        SelectObject(dc, previous);
    }
}

const fn rgb(value: u32) -> u32 {
    ((value & 0xff) << 16) | (value & 0xff00) | (value >> 16)
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

unsafe fn fill(dc: HDC, area: &RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FillRect(dc, area, GetStockObject(DC_BRUSH).cast());
}

unsafe fn rounded(dc: HDC, area: &RECT, radius: i32, color: u32) {
    let old_brush = SelectObject(dc, GetStockObject(DC_BRUSH));
    let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
    SetDCBrushColor(dc, color);
    RoundRect(dc, area.left, area.top, area.right, area.bottom, radius, radius);
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        unsafe {
            for child in self.children.drain(..) {
                DestroyWindow(child);
            }
            for font in self.fonts {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn font(height: i32, weight: i32) -> HFONT {
    CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 0, 0, wide("Segoe UI").as_ptr())
}
