use std::cell::Cell;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, DeleteObject,
    DrawFocusRect, DrawTextW, EndPaint, ExtSelectClipRgn, FillRect, GdiGradientFill,
    GetStockObject, GetSysColor, GetTextExtentPoint32W, InvalidateRect, Polyline, RedrawWindow,
    RemoveFontMemResourceEx, RestoreDC, RoundRect, SaveDC, SelectObject, SetBkColor, SetBkMode,
    SetDCBrushColor, SetDIBitsToDevice, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, DC_BRUSH, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    GRADIENT_FILL_RECT_H, GRADIENT_RECT, HDC, HFONT, NULL_PEN, PAINTSTRUCT, PS_SOLID,
    RDW_ALLCHILDREN, RDW_INVALIDATE, RGN_AND, TRANSPARENT, TRIVERTEX,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DrawIconEx, GetClientRect, GetDlgCtrlID, GetWindowTextW,
    MoveWindow, SendMessageW, SetWindowTextW, ShowWindow, SystemParametersInfoW, BS_OWNERDRAW,
    DI_NORMAL, ICON_BIG, SPI_GETHIGHCONTRAST, SW_HIDE, SW_SHOWNA, WM_CTLCOLORSTATIC, WM_DRAWITEM,
    WM_GETFONT, WM_GETICON, WM_PAINT, WM_SETFONT, WS_CHILD, WS_TABSTOP,
};

pub const WIDTH: i32 = 1040;
pub const HEIGHT: i32 = 620;
pub const MIN_WIDTH: i32 = 550;
pub const MIN_HEIGHT: i32 = 612;
pub const THEME_COMMAND: usize = 2004;
pub const OVERVIEW_COMMAND: usize = 2006;
pub const SETUP_COMMAND: usize = 2007;
const HEADER: usize = 2001;
const INPUT: usize = 2002;
const OUTPUT: usize = 2003;
const ACCENT_TEXT: usize = 2005;
const MUTED_HEADER: usize = 2008;
const MUTED_TEXT: usize = 2009;
const STATUS_MARK: usize = 2010;
const ACCENT_HEADER: usize = 2011;
const INPUT_LEVEL: usize = 2012;
const OUTPUT_LEVEL: usize = 2013;
const SS_NOPREFIX: u32 = 0x80;
const SS_OWNERDRAW: u32 = 0x0d;
const SS_ENDELLIPSIS: u32 = 0x4000;
const PINK: u32 = rgb(0xcf4995);
const SAMPLES: usize = 50;
const FLOOR_DBFS: i32 = -96;
const ROW_HEIGHT: i32 = 55;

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
    static SETUP_PAGE: Cell<bool> = const { Cell::new(false) };
    static STATUS_KIND: Cell<StatusKind> = const { Cell::new(StatusKind::Offline) };
}

#[derive(Clone, Copy)]
enum StatusKind {
    Ready,
    Paused,
    Offline,
}

struct Layout {
    width: i32,
    wide: bool,
    header_bottom: i32,
    hero_y: i32,
    tabs: RECT,
    cards: [RECT; 3],
    route_y: i32,
}

impl Layout {
    unsafe fn window(hwnd: HWND) -> Self {
        let mut client = rect(0, 0, 0, 0);
        GetClientRect(hwnd, &mut client);
        let width = client.right.max(480);
        let wide = width >= 800;
        let inline_nav = width >= 880;
        let header_bottom = if inline_nav { 66 } else { 102 };
        let hero_y = header_bottom + 14;
        let left = 28;
        let right = width - 28;
        let tabs_left = if inline_nav { right - 427 } else { left };
        let tabs_top = if inline_nav { 14 } else { 63 };
        let tabs = rect(tabs_left, tabs_top, tabs_left + 282, tabs_top + 35);
        let card_y = hero_y + 93;
        let cards = if wide {
            let column = (right - left - 28) / 3;
            [
                rect(left, card_y, left + column, card_y + 126),
                rect(
                    left + column + 14,
                    card_y,
                    left + 2 * column + 14,
                    card_y + 126,
                ),
                rect(left + 2 * column + 28, card_y, right, card_y + 126),
            ]
        } else {
            [
                rect(left, card_y, right, card_y + 66),
                rect(left, card_y + 73, right, card_y + 139),
                rect(left, card_y + 146, right, card_y + 212),
            ]
        };
        Self {
            width,
            wide,
            cards,
            header_bottom,
            hero_y,
            tabs,
            route_y: cards[2].bottom + 15,
        }
    }

    fn table_y(&self, setup: bool) -> i32 {
        if setup {
            self.cards[0].top
        } else {
            self.route_y
        }
    }
}

pub struct Dashboard {
    children: Vec<HWND>,
    fonts: [HFONT; 4],
    font_resources: [HANDLE; 2],
    brand: [HWND; 2],
    tabs: [HWND; 2],
    page_labels: [HWND; 3],
    card_labels: [HWND; 3],
    status_mark: HWND,
    status_detail: HWND,
    status: HWND,
    toggle: HWND,
    theme_toggle: HWND,
    input: HWND,
    output: HWND,
    level_labels: [HWND; 2],
    level_units: [HWND; 2],
    last_levels: [Option<i32>; 2],
    route: HWND,
    cable: HWND,
    route_heading: HWND,
    route_keys: [HWND; 4],
    aircall_devices: [HWND; 2],
    last_status: &'static str,
    last_bypass: Option<bool>,
    last_route: (String, String),
}

impl Dashboard {
    pub unsafe fn new(
        parent: HWND,
        instance: HINSTANCE,
        toggle_id: usize,
        dark: bool,
    ) -> Option<Self> {
        DARK.set(dark);
        SETUP_PAGE.set(false);
        clear_history();
        let font_resources = [
            register_font(include_bytes!(
                "../assets/fonts/montserrat/Montserrat-Regular.ttf"
            )),
            register_font(include_bytes!(
                "../assets/fonts/montserrat/Montserrat-Bold.ttf"
            )),
        ];
        let family = wide(
            if font_resources.iter().all(|resource| !resource.is_null()) {
                "Montserrat"
            } else {
                "Segoe UI"
            },
        );
        let mut ui = Self {
            children: Vec::new(),
            fonts: [
                font(&family, -15, 400),
                font(&family, -15, 700),
                font(&family, -30, 700),
                font(&family, -31, 700),
            ],
            font_resources,
            brand: [null_mut(); 2],
            tabs: [null_mut(); 2],
            page_labels: [null_mut(); 3],
            card_labels: [null_mut(); 3],
            status_mark: null_mut(),
            status_detail: null_mut(),
            status: null_mut(),
            toggle: null_mut(),
            theme_toggle: null_mut(),
            input: null_mut(),
            output: null_mut(),
            level_labels: [null_mut(); 2],
            level_units: [null_mut(); 2],
            last_levels: [None; 2],
            route: null_mut(),
            cable: null_mut(),
            route_heading: null_mut(),
            route_keys: [null_mut(); 4],
            aircall_devices: [null_mut(); 2],
            last_status: "",
            last_bypass: None,
            last_route: (String::new(), String::new()),
        };
        let fonts = ui.fonts;
        let mut control = |class: &str, label: &str, style: u32, id: usize, font: HFONT| {
            let hwnd = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(label).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                0,
                0,
                parent,
                id as _,
                instance,
                null_mut(),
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
        let [body, heading, title, metric] = fonts;
        let button = WS_TABSTOP | BS_OWNERDRAW as u32;
        let text = SS_NOPREFIX | SS_ENDELLIPSIS;
        ui.brand[0] = control("STATIC", "NOISE DITCH", text, HEADER, heading)?;
        ui.brand[1] = control("STATIC", "AGENT AUDIO", text, MUTED_HEADER, body)?;
        ui.theme_toggle = control("BUTTON", theme_action(dark), button, THEME_COMMAND, heading)?;
        ui.tabs[0] = control("BUTTON", "Overview", button, OVERVIEW_COMMAND, heading)?;
        ui.tabs[1] = control("BUTTON", "Audio Setup", button, SETUP_COMMAND, heading)?;
        ui.page_labels[0] = control("STATIC", "", text, ACCENT_HEADER, heading)?;
        ui.page_labels[1] = control("STATIC", "", text, HEADER, title)?;
        ui.page_labels[2] = control("STATIC", "", text, MUTED_HEADER, body)?;
        ui.toggle = control(
            "BUTTON",
            "Turn on noise cancellation",
            button,
            toggle_id,
            heading,
        )?;
        ui.card_labels[0] = control("STATIC", "CALL STATUS", text, MUTED_TEXT, heading)?;
        ui.card_labels[1] = control("STATIC", "MICROPHONE INPUT", text, MUTED_TEXT, heading)?;
        ui.card_labels[2] = control("STATIC", "VIRTUAL MIC OUTPUT", text, ACCENT_TEXT, heading)?;
        ui.status = control("STATIC", "", text, 0, metric)?;
        ui.status_detail = control("STATIC", "", SS_NOPREFIX, MUTED_TEXT, body)?;
        ui.status_mark = control("STATIC", "", SS_OWNERDRAW, STATUS_MARK, body)?;
        ui.level_labels[0] = control("STATIC", "—", SS_OWNERDRAW, INPUT_LEVEL, metric)?;
        ui.level_labels[1] = control("STATIC", "—", SS_OWNERDRAW, OUTPUT_LEVEL, metric)?;
        ui.level_units[0] = control("STATIC", "dBFS", text, MUTED_TEXT, body)?;
        ui.level_units[1] = control("STATIC", "dBFS", text, MUTED_TEXT, body)?;
        ui.input = control(
            "STATIC",
            "Microphone input over the last five seconds",
            SS_OWNERDRAW,
            INPUT,
            body,
        )?;
        ui.output = control(
            "STATIC",
            "Virtual microphone output over the last five seconds",
            SS_OWNERDRAW,
            OUTPUT,
            body,
        )?;
        ui.route_heading = control("STATIC", "", text, HEADER, heading)?;
        for (index, name) in [
            "Microphone input",
            "Virtual cable",
            "Aircall microphone",
            "Aircall speaker",
        ]
        .into_iter()
        .enumerate()
        {
            ui.route_keys[index] = control("STATIC", name, text, MUTED_TEXT, heading)?;
        }
        ui.route = control("STATIC", "", SS_NOPREFIX, 0, body)?;
        ui.cable = control("STATIC", "", SS_NOPREFIX, 0, body)?;
        ui.aircall_devices[0] = control(
            "STATIC",
            "CABLE Output (or Noise Ditch Microphone)",
            SS_NOPREFIX,
            0,
            body,
        )?;
        ui.aircall_devices[1] = control("STATIC", "Your headset or speakers", text, 0, body)?;
        ui.select_page(parent, false);
        Some(ui)
    }

    pub unsafe fn select_page(&self, parent: HWND, setup: bool) {
        SETUP_PAGE.set(setup);
        let copy = if setup {
            [
                "DEVICE CONFIGURATION",
                "Audio Setup",
                "Select the devices below in Aircall or your softphone.",
            ]
        } else {
            [
                "LIVE AUDIO MONITOR",
                "Call Overview",
                overview_summary(self.last_status),
            ]
        };
        for (hwnd, text) in self.page_labels.iter().zip(copy) {
            SetWindowTextW(*hwnd, wide(text).as_ptr());
        }
        SetWindowTextW(
            self.route_heading,
            wide(if setup {
                "AUDIO DEVICES"
            } else {
                "SIGNAL ROUTE"
            })
            .as_ptr(),
        );
        self.layout(parent);
    }

    pub unsafe fn layout(&self, parent: HWND) {
        let layout = Layout::window(parent);
        let setup = SETUP_PAGE.get();
        let width = layout.width;
        let brand_right = if layout.tabs.top == 14 {
            layout.tabs.left
        } else {
            width - 153
        };
        let brand_width = brand_right - 243;
        put(self.brand[0], 231, 12, brand_width, 21, true);
        put(self.brand[1], 231, 34, brand_width, 20, true);
        put(self.theme_toggle, width - 153, 14, 125, 35, true);
        put(
            self.tabs[0],
            layout.tabs.left + 4,
            layout.tabs.top + 4,
            135,
            27,
            true,
        );
        put(
            self.tabs[1],
            layout.tabs.left + 143,
            layout.tabs.top + 4,
            135,
            27,
            true,
        );
        put(self.page_labels[0], 28, layout.hero_y, width - 56, 19, true);
        put(
            self.page_labels[1],
            28,
            layout.hero_y + 19,
            width - 295,
            38,
            true,
        );
        put(
            self.page_labels[2],
            28,
            layout.hero_y + 60,
            width - 56,
            21,
            true,
        );
        put(
            self.toggle,
            width - 256,
            layout.hero_y + 17,
            228,
            40,
            !setup,
        );

        for (index, card) in layout.cards.iter().enumerate() {
            put(
                self.card_labels[index],
                card.left + 16,
                card.top + 10,
                if layout.wide {
                    card.right - card.left - 54
                } else {
                    178
                },
                22,
                !setup,
            );
        }
        let status_card = layout.cards[0];
        put(
            self.status,
            status_card.left + 41,
            status_card.top + 27,
            status_card.right - status_card.left - 57,
            36,
            !setup,
        );
        put(
            self.status_mark,
            status_card.left + 16,
            status_card.top + 37,
            17,
            17,
            !setup,
        );
        put(
            self.status_detail,
            status_card.left + 16,
            status_card.top + 77,
            status_card.right - status_card.left - 32,
            44,
            !setup && layout.wide,
        );
        for (index, chart) in [self.input, self.output].into_iter().enumerate() {
            let box_area = layout.cards[index + 1];
            let card_width = box_area.right - box_area.left;
            put(
                self.level_labels[index],
                box_area.left + 16,
                box_area.top + 27,
                106,
                36,
                !setup,
            );
            put(
                self.level_units[index],
                box_area.left + 128,
                box_area.top + 43,
                42,
                20,
                !setup,
            );
            let (x, y, width) = if layout.wide {
                (box_area.left + 16, box_area.top + 70, card_width - 32)
            } else {
                (box_area.left + 204, box_area.top + 12, card_width - 222)
            };
            put(
                chart,
                x,
                y,
                width,
                if layout.wide { 40 } else { 42 },
                !setup,
            );
        }

        let table_y = layout.table_y(setup);
        put(self.route_heading, 28, table_y, width - 56, 22, true);
        let values = [
            self.route,
            self.cable,
            self.aircall_devices[0],
            self.aircall_devices[1],
        ];
        for (index, (key, value)) in self.route_keys.iter().zip(values).enumerate() {
            let visible = setup || index < 2;
            let row_y = table_y + 29 + index as i32 * ROW_HEIGHT;
            put(*key, 43, row_y, 158, 22, visible);
            put(value, 212, row_y, width - 256, 47, visible);
        }
        RedrawWindow(
            parent,
            null_mut(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }

    pub unsafe fn refresh(
        &mut self,
        status: &'static str,
        bypass: bool,
        route: (String, String),
        levels: Option<(f32, f32)>,
    ) {
        if self.last_status != status {
            let (label, detail, kind) = if status.starts_with("Ready") {
                ("Ready", "Noise cancellation is on.", StatusKind::Ready)
            } else if status.starts_with("Paused") {
                (
                    "Paused",
                    "Microphone audio is unfiltered.",
                    StatusKind::Paused,
                )
            } else if status.starts_with("Calibrating") {
                (
                    "Calibrating",
                    "Stay quiet for 3 seconds.",
                    StatusKind::Paused,
                )
            } else if status.starts_with("Connecting") {
                (
                    "Connecting",
                    "Looking for audio devices.",
                    StatusKind::Offline,
                )
            } else {
                (
                    "Offline",
                    "Check the microphone and VB-CABLE.",
                    StatusKind::Offline,
                )
            };
            STATUS_KIND.set(kind);
            SetWindowTextW(self.status, wide(label).as_ptr());
            SetWindowTextW(self.status_detail, wide(detail).as_ptr());
            if !SETUP_PAGE.get() {
                SetWindowTextW(self.page_labels[2], wide(overview_summary(status)).as_ptr());
            }
            InvalidateRect(self.status_mark, null_mut(), 0);
            self.last_status = status;
        }
        if self.last_bypass != Some(bypass) {
            let action = if bypass {
                "Turn on noise cancellation"
            } else {
                "Pause noise cancellation"
            };
            SetWindowTextW(self.toggle, wide(action).as_ptr());
            self.last_bypass = Some(bypass);
        }
        if self.last_route != route {
            SetWindowTextW(self.route, wide(&route.0).as_ptr());
            SetWindowTextW(self.cable, wide(&route.1).as_ptr());
            self.last_route = route;
        }
        let readings = [
            levels.map(|(input, _)| input),
            levels.map(|(_, output)| output),
        ];
        for (index, db) in readings.into_iter().enumerate() {
            let level = db
                .filter(|value| value.is_finite())
                .map(|value| value.round() as i32);
            if self.last_levels[index] != level {
                let label = match level {
                    None => "—".to_string(),
                    Some(db) if db < FLOOR_DBFS => format!("≤−{}", -FLOOR_DBFS),
                    Some(db) if db < 0 => format!("−{}", -db),
                    Some(db) => db.to_string(),
                };
                SetWindowTextW(self.level_labels[index], wide(&label).as_ptr());
                InvalidateRect(self.level_labels[index], null_mut(), 0);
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
        RedrawWindow(
            parent,
            null_mut(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }
}

unsafe fn put(hwnd: HWND, x: i32, y: i32, width: i32, height: i32, visible: bool) {
    MoveWindow(hwnd, x, y, width.max(1), height, 0);
    ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
}

pub fn clear_history() {
    INPUT_HISTORY.set(EMPTY_HISTORY);
    OUTPUT_HISTORY.set(EMPTY_HISTORY);
}

fn theme_action(dark: bool) -> &'static str {
    if dark {
        "Light mode"
    } else {
        "Dark mode"
    }
}

fn overview_summary(status: &str) -> &'static str {
    if status.starts_with("Audio offline") {
        "Audio offline. Open Audio Setup to check your devices."
    } else {
        "Input and output activity over the last five seconds."
    }
}

fn push_level(
    history: &'static std::thread::LocalKey<Cell<LevelHistory>>,
    db: Option<f32>,
) -> bool {
    let mut next = history.get();
    if let Some(db) = db.filter(|value| value.is_finite()) {
        next.samples.rotate_left(1);
        let floor = FLOOR_DBFS as f32;
        next.samples[SAMPLES - 1] = ((db.clamp(floor, 0.0) - floor) / -floor * 100.0).round() as u8;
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
    muted: u32,
    selected_tab: u32,
    selected_text: u32,
    contrast: bool,
}

unsafe fn palette() -> Palette {
    let mut contrast: HIGHCONTRASTW = std::mem::zeroed();
    contrast.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    if SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        contrast.cbSize,
        (&mut contrast as *mut HIGHCONTRASTW).cast(),
        0,
    ) != 0
        && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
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
            muted: GetSysColor(COLOR_WINDOWTEXT),
            selected_tab: GetSysColor(COLOR_HIGHLIGHT),
            selected_text: GetSysColor(COLOR_HIGHLIGHTTEXT),
            contrast: true,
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
            muted: rgb(0xa6a3a8),
            selected_tab: rgb(0xffffff),
            selected_text: rgb(0x000000),
            contrast: false,
        };
    }
    Palette {
        canvas: rgb(0xe3e3e2),
        card: rgb(0xffffff),
        text: rgb(0x000000),
        accent: rgb(0xa63274),
        track: rgb(0xe3e3e2),
        button: PINK,
        button_text: rgb(0x000000),
        border: rgb(0xcecbcf),
        muted: rgb(0x555158),
        selected_tab: rgb(0x17151a),
        selected_text: rgb(0xffffff),
        contrast: false,
    }
}

pub unsafe fn paint_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    toggle_id: usize,
) -> Option<LRESULT> {
    match message {
        WM_PAINT => {
            let colors = palette();
            let mut state: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut state);
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let layout = Layout::window(hwnd);
            fill(dc, &client, colors.canvas);
            let icon = SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) as _;
            DrawIconEx(dc, 27, 10, icon, 40, 40, 0, null_mut(), DI_NORMAL);
            paint_wordmark(dc, colors);
            fill(dc, &rect(218, 14, 219, 48), colors.border);
            card(dc, &layout.tabs, colors, colors.border);
            fill(
                dc,
                &rect(
                    0,
                    layout.header_bottom,
                    layout.width,
                    layout.header_bottom + 1,
                ),
                colors.border,
            );
            fill(
                dc,
                &rect(0, layout.hero_y + 85, layout.width, layout.hero_y + 86),
                colors.border,
            );
            let setup = SETUP_PAGE.get();
            if !setup {
                for (index, area) in layout.cards.iter().enumerate() {
                    let highlighted = index == 2;
                    if highlighted && DARK.get() && !colors.contrast {
                        let glow =
                            rect(area.left - 2, area.top - 2, area.right + 2, area.bottom + 2);
                        rounded(dc, &glow, 16, rgb(0x38202e));
                    }
                    card(
                        dc,
                        area,
                        colors,
                        if highlighted {
                            colors.accent
                        } else {
                            colors.border
                        },
                    );
                    if layout.wide && index > 0 {
                        paint_card_icon(
                            dc,
                            area.right - 34,
                            area.top + 12,
                            highlighted,
                            if highlighted {
                                colors.accent
                            } else {
                                colors.muted
                            },
                        );
                    }
                }
            }
            {
                let table_y = layout.table_y(setup);
                let rows = if setup { 4 } else { 2 };
                card(
                    dc,
                    &rect(
                        28,
                        table_y + 24,
                        layout.width - 28,
                        table_y + 24 + rows * ROW_HEIGHT,
                    ),
                    colors,
                    colors.border,
                );
                for row in 1..rows {
                    let y = table_y + 24 + row * ROW_HEIGHT;
                    fill(dc, &rect(29, y, layout.width - 29, y + 1), colors.border);
                }
            }
            EndPaint(hwnd, &state);
            Some(0)
        }
        WM_CTLCOLORSTATIC => {
            let colors = palette();
            let dc = wparam as HDC;
            let id = GetDlgCtrlID(lparam as HWND) as usize;
            let background = if [HEADER, MUTED_HEADER, ACCENT_HEADER].contains(&id) {
                colors.canvas
            } else {
                colors.card
            };
            let color = match id {
                ACCENT_TEXT | ACCENT_HEADER => colors.accent,
                MUTED_HEADER | MUTED_TEXT => colors.muted,
                _ => colors.text,
            };
            SetTextColor(dc, color);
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
                    let history = if item.CtlID as usize == INPUT {
                        INPUT_HISTORY.get()
                    } else {
                        OUTPUT_HISTORY.get()
                    };
                    let trace = if item.CtlID as usize == OUTPUT {
                        colors.accent
                    } else {
                        colors.muted
                    };
                    paint_sparkline(item.hwndItem, dc, bounds, colors, history, trace);
                }
                INPUT_LEVEL | OUTPUT_LEVEL => {
                    fill(dc, &bounds, colors.card);
                    paint_tabular_value(item.hwndItem, dc, bounds, colors.text);
                }
                STATUS_MARK => {
                    fill(dc, &bounds, colors.card);
                    let color = if colors.contrast {
                        colors.accent
                    } else {
                        match STATUS_KIND.get() {
                            StatusKind::Ready => rgb(0x34d399),
                            StatusKind::Paused => rgb(0xfbbf24),
                            StatusKind::Offline => colors.accent,
                        }
                    };
                    rounded(dc, &bounds, 16, colors.track);
                    let dot = rect(
                        bounds.left + 4,
                        bounds.top + 4,
                        bounds.right - 4,
                        bounds.bottom - 4,
                    );
                    rounded(dc, &dot, 10, color);
                }
                id if id == toggle_id
                    || [THEME_COMMAND, OVERVIEW_COMMAND, SETUP_COMMAND].contains(&id) =>
                {
                    let theme = id == THEME_COMMAND;
                    let tab = id == OVERVIEW_COMMAND || id == SETUP_COMMAND;
                    fill(dc, &bounds, if tab { colors.card } else { colors.canvas });
                    let pressed = item.itemState & ODS_SELECTED != 0;
                    let selected_tab = tab && (id == SETUP_COMMAND) == SETUP_PAGE.get();
                    let text_color = if selected_tab {
                        rounded(dc, &bounds, 12, colors.selected_tab);
                        colors.selected_text
                    } else if theme {
                        card(dc, &bounds, colors, colors.border);
                        colors.text
                    } else if tab {
                        if pressed {
                            rounded(dc, &bounds, 12, colors.track)
                        }
                        colors.muted
                    } else if pressed || colors.contrast {
                        rounded(
                            dc,
                            &bounds,
                            13,
                            if pressed { colors.track } else { colors.button },
                        );
                        if pressed {
                            colors.text
                        } else {
                            colors.button_text
                        }
                    } else {
                        rounded_gradient(dc, &bounds, rgb(0xaf327a), rgb(0x8b265c));
                        rgb(0xffffff)
                    };
                    let mut text = [0u16; 80];
                    let len = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
                    let mut label = bounds;
                    SetBkMode(dc, TRANSPARENT as i32);
                    draw_centered(
                        item.hwndItem,
                        dc,
                        &text[..len.max(0) as usize],
                        &mut label,
                        text_color,
                    );
                    if item.itemState & ODS_FOCUS != 0 {
                        DrawFocusRect(
                            dc,
                            &rect(
                                bounds.left + 4,
                                bounds.top + 4,
                                bounds.right - 4,
                                bounds.bottom - 4,
                            ),
                        );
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

unsafe fn paint_wordmark(dc: HDC, colors: Palette) {
    const WIDTH: usize = 134;
    const HEIGHT: usize = 48;
    const ALPHA: &[u8; WIDTH * HEIGHT] = include_bytes!("pandr-wordmark.alpha");
    let mut pixels = [0u32; WIDTH * HEIGHT];
    for (pixel, &coverage) in pixels.iter_mut().zip(ALPHA) {
        let blend = |shift: u32| {
            let background = (colors.canvas >> shift) & 255;
            let foreground = (colors.text >> shift) & 255;
            (background * (255 - u32::from(coverage)) + foreground * u32::from(coverage)) / 255
        };
        *pixel = (blend(0) << 16) | (blend(8) << 8) | blend(16);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: WIDTH as i32,
            biHeight: -(HEIGHT as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        },
        bmiColors: [std::mem::zeroed(); 1],
    };
    SetDIBitsToDevice(
        dc,
        78,
        15,
        WIDTH as u32,
        HEIGHT as u32,
        0,
        0,
        0,
        HEIGHT as u32,
        pixels.as_ptr().cast(),
        &bmi,
        DIB_RGB_COLORS,
    );
}

unsafe fn rounded_gradient(dc: HDC, area: &RECT, start: u32, end: u32) {
    rounded(dc, area, 13, start);
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let clip = CreateRoundRectRgn(area.left, area.top, area.right, area.bottom, 13, 13);
    if !clip.is_null() {
        if ExtSelectClipRgn(dc, clip, RGN_AND) != 0 {
            let vertex = |x, y, color: u32| TRIVERTEX {
                x,
                y,
                Red: ((color & 255) << 8) as u16,
                Green: (color & 0xff00) as u16,
                Blue: ((color >> 8) & 0xff00) as u16,
                Alpha: 0,
            };
            let vertices = [
                vertex(area.left, area.top, start),
                vertex(area.right, area.bottom, end),
            ];
            let mesh = GRADIENT_RECT {
                UpperLeft: 0,
                LowerRight: 1,
            };
            GdiGradientFill(
                dc,
                vertices.as_ptr(),
                2,
                (&mesh as *const GRADIENT_RECT).cast(),
                1,
                GRADIENT_FILL_RECT_H,
            );
        }
        DeleteObject(clip);
    }
    RestoreDC(dc, saved);
}

unsafe fn paint_sparkline(
    hwnd: HWND,
    dc: HDC,
    bounds: RECT,
    colors: Palette,
    history: LevelHistory,
    trace: u32,
) {
    fill(dc, &bounds, colors.card);
    if history.count == 0 {
        let mut label = bounds;
        draw_centered(hwnd, dc, &wide("No audio yet"), &mut label, colors.muted);
        return;
    }
    let plot = rect(
        bounds.left + 1,
        bounds.top + 3,
        bounds.right - 1,
        bounds.bottom - 3,
    );
    let width = plot.right - plot.left - 1;
    let height = plot.bottom - plot.top - 1;
    for fraction in [0, 1, 2] {
        let y = plot.top + height * fraction / 2;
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
        fill(dc, &rect(p.x - 2, p.y - 1, p.x + 1, p.y + 2), trace);
        return;
    }
    stroke(dc, &points[first..], 1, trace);
}

unsafe fn paint_card_icon(dc: HDC, x: i32, y: i32, output: bool, color: u32) {
    let p = |dx, dy| POINT {
        x: x + dx,
        y: y + dy,
    };
    if output {
        stroke(
            dc,
            &[
                p(0, 8),
                p(4, 8),
                p(7, 3),
                p(10, 13),
                p(13, 5),
                p(16, 8),
                p(20, 8),
            ],
            1,
            color,
        );
    } else {
        stroke(
            dc,
            &[
                p(7, 2),
                p(11, 2),
                p(13, 4),
                p(13, 8),
                p(11, 10),
                p(7, 10),
                p(5, 8),
                p(5, 4),
                p(7, 2),
            ],
            1,
            color,
        );
        stroke(
            dc,
            &[p(2, 7), p(2, 9), p(6, 13), p(12, 13), p(16, 9), p(16, 7)],
            1,
            color,
        );
        stroke(dc, &[p(9, 13), p(9, 17)], 1, color);
    }
}

unsafe fn stroke(dc: HDC, points: &[POINT], width: i32, color: u32) {
    let pen = CreatePen(PS_SOLID, width, color);
    if !pen.is_null() {
        let old_pen = SelectObject(dc, pen);
        Polyline(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

unsafe fn paint_tabular_value(hwnd: HWND, dc: HDC, bounds: RECT, color: u32) {
    let mut text = [0u16; 16];
    let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    let previous = if font.is_null() {
        null_mut()
    } else {
        SelectObject(dc, font)
    };
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    let glyph_width = |glyph: u16| {
        let mut extent = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, &glyph, 1, &mut extent);
        extent.cx.max(1)
    };
    let digit_width = (b'0'..=b'9')
        .map(|digit| glyph_width(u16::from(digit)))
        .max()
        .unwrap_or(18);
    let mut x = bounds.left;
    for &glyph in &text[..len] {
        let width = if (u16::from(b'0')..=u16::from(b'9')).contains(&glyph) {
            digit_width
        } else {
            glyph_width(glyph)
        };
        let mut slot = rect(x, bounds.top, (x + width).min(bounds.right), bounds.bottom);
        DrawTextW(
            dc,
            &glyph,
            1,
            &mut slot,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        x += width;
    }
    if !previous.is_null() {
        SelectObject(dc, previous);
    }
}

unsafe fn draw_centered(hwnd: HWND, dc: HDC, text: &[u16], bounds: &mut RECT, color: u32) {
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    let previous = if font.is_null() {
        null_mut()
    } else {
        SelectObject(dc, font)
    };
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    DrawTextW(
        dc,
        text.as_ptr(),
        text.len() as i32,
        bounds,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    if !previous.is_null() {
        SelectObject(dc, previous);
    }
}

const fn rgb(value: u32) -> u32 {
    ((value & 0xff) << 16) | (value & 0xff00) | (value >> 16)
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

unsafe fn fill(dc: HDC, area: &RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FillRect(dc, area, GetStockObject(DC_BRUSH).cast());
}

unsafe fn rounded(dc: HDC, area: &RECT, radius: i32, color: u32) {
    let old_brush = SelectObject(dc, GetStockObject(DC_BRUSH));
    let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
    SetDCBrushColor(dc, color);
    RoundRect(
        dc,
        area.left,
        area.top,
        area.right,
        area.bottom,
        radius,
        radius,
    );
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
            for resource in self.font_resources {
                if !resource.is_null() {
                    RemoveFontMemResourceEx(resource);
                }
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn register_font(data: &[u8]) -> HANDLE {
    let mut count = 0;
    AddFontMemResourceEx(
        data.as_ptr().cast(),
        data.len() as u32,
        null_mut(),
        &raw mut count,
    )
}

unsafe fn font(family: &[u16], height: i32, weight: i32) -> HFONT {
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        0,
        0,
        family.as_ptr(),
    )
}
