#[cfg(windows)]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::ffi::OsStr;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT,
        WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, GetSysColorBrush, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, COLOR_WINDOW, DIB_RGB_COLORS, HBITMAP,
    };
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
        NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, IsDialogMessageW,
        IsIconic, IsWindowVisible, KillTimer, ShowWindow,
        MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
        TrackPopupMenu, TranslateMessage, HICON, HMENU, ICONINFO, MB_ICONINFORMATION, MB_OK,
        MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
        SendMessageW, CW_USEDEFAULT, ICON_BIG, ICON_SMALL, MINMAXINFO, SW_HIDE, SW_RESTORE, SW_SHOW,
        SW_SHOWNORMAL, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP,
        WM_GETMINMAXINFO, WM_SETICON, WM_SIZE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    use crate::audio::{AudioSupervisor, BridgeState};
    use crate::config::DspConfig;
    use crate::dashboard::{
        Dashboard, HEIGHT, MIN_HEIGHT, MIN_WIDTH, OVERVIEW_COMMAND, SETUP_COMMAND, THEME_COMMAND,
        WIDTH,
    };
    use crate::dsp::LiveDspControl;
    use crate::settings::{config_dir, save_settings, save_user_settings, SavedSettings};

    const WM_TRAYICON: u32 = WM_APP + 1;
    const WM_SHOW_DASHBOARD: u32 = WM_APP + 2;
    const TRAY_WINDOW_CLASS: &str = "NoiseDitchTrayClass";
    const TIMER_POLL_ID: usize = 1;
    const TIMER_DASHBOARD_ID: usize = 2;
    const TRAY_UID: u32 = 1;

    // Menu command IDs
    const CMD_TOGGLE_NC: usize = 1001;
    const CMD_TOGGLE_GATE: usize = 1002;
    const CMD_STRENGTH_70: usize = 1010;
    const CMD_STRENGTH_85: usize = 1011;
    const CMD_STRENGTH_100: usize = 1012;
    const CMD_THRESH_40: usize = 1020;
    const CMD_THRESH_34: usize = 1021;
    const CMD_THRESH_28: usize = 1022;
    const CMD_THRESH_24: usize = 1023;
    const CMD_FLOOR_24: usize = 1030;
    const CMD_FLOOR_36: usize = 1031;
    const CMD_FLOOR_48: usize = 1032;
    const CMD_FLOOR_60: usize = 1033;
    const CMD_CALIBRATE: usize = 1040;
    const CMD_AUTOSTART: usize = 1050;
    const CMD_OPEN_CONFIG: usize = 1051;
    const CMD_DASHBOARD: usize = 1052;
    const CMD_QUIT: usize = 1099;

    const REG_RUN_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const REG_VALUE_NAME: &str = "NoiseDitch";

    pub struct SingleInstanceGuard(HANDLE);

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    /// Acquires a per-session named mutex so agents cannot accidentally run two bridges at once.
    pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
        let name = to_wide("Local\\NoiseDitch_SingleInstance");
        unsafe {
            let handle = CreateMutexW(null(), 1, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(SingleInstanceGuard(handle))
        }
    }

    /// Returns true if Windows created a dedicated console window solely for this process
    /// (i.e. double-clicked from Explorer rather than run inside an existing terminal).
    pub fn launched_from_explorer() -> bool {
        let mut pids = [0u32; 2];
        let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 2) };
        count == 1
    }

    pub fn show_already_running_notice() {
        let title = to_wide("Noise Ditch");
        let body = to_wide(
            "Noise Ditch is already running.\nCheck the system tray icon near the clock.",
        );
        unsafe {
            MessageBoxW(
                null_mut(),
                body.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum IconKind {
        Active,
        Paused,
        Reconnecting,
    }

    struct TrayAppState {
        hwnd: HWND,
        supervisor: AudioSupervisor,
        settings: SavedSettings,
        icon_active: HICON,
        icon_paused: HICON,
        icon_reconnecting: HICON,
        icon_registered: bool,
        dashboard: Option<Dashboard>,
        last_icon: IconKind,
        last_tip: String,
    }

    thread_local! {
        static TRAY_STATE: RefCell<Option<TrayAppState>> = const { RefCell::new(None) };
        static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
        static REFRESH_ICON: Cell<bool> = const { Cell::new(false) };
    }

    pub fn run_tray_app(
        mut settings: SavedSettings,
        cli_input: Option<String>,
        cli_output: Option<String>,
        cli_dsp_override: Option<DspConfig>,
        hide_console: bool,
        show_dashboard: bool,
    ) -> Result<(), String> {
        let Some(_guard) = acquire_single_instance() else {
            if show_dashboard {
                let class = to_wide(TRAY_WINDOW_CLASS);
                unsafe {
                    let hwnd = FindWindowW(class.as_ptr(), null());
                    if !hwnd.is_null() && PostMessageW(hwnd, WM_SHOW_DASHBOARD, 0, 0) != 0 {
                        return Ok(());
                    }
                }
            }
            if hide_console {
                show_already_running_notice();
            } else {
                eprintln!("Noise Ditch is already running (check your system tray).");
            }
            return Ok(());
        };

        if let Some(i) = cli_input {
            settings.input_device = Some(i);
        }
        if let Some(o) = cli_output {
            settings.output_device = Some(o);
        }
        if let Some(dsp) = cli_dsp_override {
            settings.dsp = dsp;
        }

        if hide_console {
            unsafe {
                FreeConsole();
            }
        }

        let live_ctrl = Arc::new(LiveDspControl::from_config(&settings.dsp));
        let supervisor = AudioSupervisor::start(
            settings.input_device.clone(),
            settings.output_device.clone(),
            settings.dsp.clone(),
            live_ctrl,
        );

        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide(TRAY_WINDOW_CLASS);

            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: class_name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);

            let title = to_wide("Noise Ditch");
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME
                    | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                supervisor.stop();
                return Err("Failed to create Win32 tray message window.".to_string());
            }

            let window_icon = create_brand_icon(None);
            let icon_active = create_brand_icon(Some((4, 113, 82)));
            let icon_paused = create_brand_icon(Some((145, 82, 0)));
            let icon_reconnecting = create_brand_icon(Some((185, 40, 49)));
            if !window_icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, window_icon as isize);
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, window_icon as isize);
            }

            let initial_tip = "Noise Ditch — Starting...".to_string();
            let taskbar_created = to_wide("TaskbarCreated");
            TASKBAR_CREATED.set(RegisterWindowMessageW(taskbar_created.as_ptr()));
            let icon_registered = add_tray_icon(hwnd, icon_reconnecting, &initial_tip);

            TRAY_STATE.with(|slot| {
                *slot.borrow_mut() = Some(TrayAppState {
                    hwnd,
                    supervisor,
                    settings,
                    icon_active,
                    icon_paused,
                    icon_reconnecting,
                    icon_registered,
                    dashboard: None,
                    last_icon: IconKind::Reconnecting,
                    last_tip: initial_tip,
                });
            });

            SetTimer(hwnd, TIMER_POLL_ID, 500, None);
            if show_dashboard {
                open_dashboard(hwnd);
            }

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if IsWindowVisible(hwnd) != 0 && IsDialogMessageW(hwnd, &msg) != 0 {
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            KillTimer(hwnd, TIMER_POLL_ID);
            KillTimer(hwnd, TIMER_DASHBOARD_ID);
            remove_tray_icon(hwnd);
            if !window_icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, 0);
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, 0);
                DestroyIcon(window_icon);
            }

            TRAY_STATE.with(|slot| {
                if let Some(state) = slot.borrow_mut().take() {
                    state.supervisor.stop();
                    if !state.icon_active.is_null() {
                        DestroyIcon(state.icon_active);
                    }
                    if !state.icon_paused.is_null() {
                        DestroyIcon(state.icon_paused);
                    }
                    if !state.icon_reconnecting.is_null() {
                        DestroyIcon(state.icon_reconnecting);
                    }
                }
            });
        }

        Ok(())
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg != 0 && msg == TASKBAR_CREATED.get() {
            REFRESH_ICON.set(true);
            return 0;
        }

        if let Some(result) = crate::dashboard::paint_message(hwnd, msg, wparam, lparam, CMD_TOGGLE_NC) {
            return result;
        }

        match msg {
            WM_SHOW_DASHBOARD => {
                open_dashboard(hwnd);
                0
            }
            WM_TRAYICON => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                if mouse_msg == WM_RBUTTONUP {
                    show_context_menu(hwnd);
                } else if mouse_msg == WM_LBUTTONUP {
                    open_dashboard(hwnd);
                }
                0
            }
            WM_COMMAND => {
                let cmd_id = (wparam & 0xFFFF) as usize;
                handle_menu_command(hwnd, cmd_id);
                0
            }
            WM_TIMER => {
                if wparam == TIMER_POLL_ID {
                    refresh_tray_status();
                } else if wparam == TIMER_DASHBOARD_ID {
                    refresh_dashboard();
                }
                0
            }
            WM_SIZE => {
                TRAY_STATE.with(|slot| {
                    if let Ok(guard) = slot.try_borrow() {
                        if let Some(dashboard) = guard.as_ref().and_then(|state| state.dashboard.as_ref()) {
                            dashboard.layout(hwnd);
                        }
                    }
                });
                0
            }
            WM_GETMINMAXINFO if lparam != 0 => {
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                let info = &mut *(lparam as *mut MINMAXINFO);
                info.ptMinTrackSize.x = MIN_WIDTH;
                info.ptMinTrackSize.y = MIN_HEIGHT;
                result
            }
            WM_CLOSE => {
                KillTimer(hwnd, TIMER_DASHBOARD_ID);
                crate::dashboard::clear_history();
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn tray_status(supervisor: &AudioSupervisor) -> (IconKind, &'static str) {
        match supervisor.state() {
            BridgeState::Connecting => (IconKind::Reconnecting, "Connecting audio devices"),
            BridgeState::Reconnecting => (
                IconKind::Reconnecting,
                "Audio offline. Check your headset and VB-CABLE.",
            ),
            BridgeState::Running if supervisor.is_calibrating() => {
                (IconKind::Paused, "Calibrating. Stay quiet for 3 seconds.")
            }
            BridgeState::Running if supervisor.live_ctrl().is_bypass() => {
                (IconKind::Paused, "Paused. Microphone audio is unfiltered.")
            }
            BridgeState::Running => (IconKind::Active, "Ready. Noise cancellation is on."),
        }
    }

    fn open_dashboard(hwnd: HWND) {
        let ready = TRAY_STATE.with(|slot| {
            let Ok(mut guard) = slot.try_borrow_mut() else {
                return false;
            };
            let Some(state) = guard.as_mut() else {
                return false;
            };
            if state.dashboard.is_none() {
                state.dashboard = unsafe {
                    Dashboard::new(hwnd, GetModuleHandleW(null()), CMD_TOGGLE_NC, state.settings.dashboard_dark)
                };
            }
            state.dashboard.is_some()
        });
        unsafe {
            if ready {
                refresh_dashboard();
                ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(hwnd);
                SetTimer(hwnd, TIMER_DASHBOARD_ID, 100, None);
            } else {
                let title = to_wide("Noise Ditch");
                let text = to_wide("Could not open the dashboard. Right-click the tray icon for controls.");
                MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
            }
        }
    }

    fn refresh_dashboard() {
        TRAY_STATE.with(|slot| {
            let Ok(mut guard) = slot.try_borrow_mut() else {
                return;
            };
            let Some(state) = guard.as_mut() else {
                return;
            };
            let Some(dashboard) = state.dashboard.as_mut() else {
                return;
            };
            let supervisor = &state.supervisor;
            let running = supervisor.state() == BridgeState::Running;
            let route = if running {
                let description = supervisor.status_text();
                match description.split_once(" -> ") {
                    Some((mic, cable)) => (mic.to_string(), cable.to_string()),
                    None => (description, "Not connected".to_string()),
                }
            } else {
                let detail = supervisor.status_text();
                (
                    detail.strip_prefix("Waiting: ").unwrap_or("Waiting for the microphone and VB-CABLE.").to_string(),
                    "Not connected".to_string(),
                )
            };
            let levels = running.then(|| {
                let (input, output, ..) = supervisor.metrics().load();
                (input, output)
            });
            unsafe {
                dashboard.refresh(tray_status(supervisor).1, supervisor.live_ctrl().is_bypass(), route, levels);
            }
        });
    }

    fn refresh_tray_status() {
        TRAY_STATE.with(|slot| {
            // A tray menu can run a nested Windows message loop while borrowing the state.
            let Ok(mut guard) = slot.try_borrow_mut() else {
                return;
            };
            let Some(state) = guard.as_mut() else {
                return;
            };

            if state.supervisor.take_calibration_completed() {
                state.settings.dsp.gate_open_db = state.supervisor.live_ctrl().gate_open_db();
                let _ = save_settings(&state.settings);
            }

            let (kind, status) = tray_status(&state.supervisor);
            let tip = format!("Noise Ditch: {status}");

            let taskbar_recreated = REFRESH_ICON.replace(false);
            if taskbar_recreated || !state.icon_registered || kind != state.last_icon || tip != state.last_tip {
                let hicon = match kind {
                    IconKind::Active => state.icon_active,
                    IconKind::Paused => state.icon_paused,
                    IconKind::Reconnecting => state.icon_reconnecting,
                };
                state.icon_registered = unsafe {
                    update_tray_icon(state.hwnd, hicon, &tip)
                        || add_tray_icon(state.hwnd, hicon, &tip)
                };
                state.last_icon = kind;
                state.last_tip = tip;
            }
        });
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        TRAY_STATE.with(|slot| {
            let guard = slot.borrow();
            let Some(state) = guard.as_ref() else {
                return;
            };

            let ctrl = state.supervisor.live_ctrl();
            let nc_enabled = !ctrl.is_bypass();
            let gate_enabled = ctrl.is_gate_enabled();
            let strength = ctrl.strength();
            let open_db = ctrl.gate_open_db();
            let floor_db = ctrl.gate_floor_db();
            let calibrating = state.supervisor.is_calibrating();
            let autostart = is_autostart_enabled();

            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }

            let (kind, status) = tray_status(&state.supervisor);
            append_item(menu, MF_STRING | MF_GRAYED, 0, status);
            if kind == IconKind::Reconnecting {
                append_item(menu, MF_STRING | MF_GRAYED, 0, &state.supervisor.status_text());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());

            // Core toggles
            append_check(menu, CMD_TOGGLE_NC, "Noise Cancellation", nc_enabled);
            append_check(
                menu,
                CMD_TOGGLE_GATE,
                "Near-Field Voice Gate",
                gate_enabled,
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());

            // Strength submenu
            let str_menu = CreatePopupMenu();
            append_check(
                str_menu,
                CMD_STRENGTH_70,
                "Natural Voice (70%)",
                (strength - 0.70).abs() < 0.05,
            );
            append_check(
                str_menu,
                CMD_STRENGTH_85,
                "Balanced BPO (85%)",
                (strength - 0.85).abs() < 0.05,
            );
            append_check(
                str_menu,
                CMD_STRENGTH_100,
                "Maximum Suppression (100%)",
                strength >= 0.95,
            );
            append_submenu(
                menu,
                str_menu,
                &format!("Suppression Strength ({:.0}%)", strength * 100.0),
            );

            // Gate threshold submenu
            let thr_menu = CreatePopupMenu();
            append_check(
                thr_menu,
                CMD_THRESH_40,
                "Quiet Room (-40 dB)",
                (open_db - (-40.0)).abs() < 1.5,
            );
            append_check(
                thr_menu,
                CMD_THRESH_34,
                "Normal Office (-34 dB)",
                (open_db - (-34.0)).abs() < 1.5,
            );
            append_check(
                thr_menu,
                CMD_THRESH_28,
                "Noisy BPO Floor (-28 dB)",
                (open_db - (-28.0)).abs() < 1.5,
            );
            append_check(
                thr_menu,
                CMD_THRESH_24,
                "Very Noisy Floor (-24 dB)",
                (open_db - (-24.0)).abs() < 1.5,
            );
            append_submenu(
                menu,
                thr_menu,
                &format!("Gate Threshold ({open_db:.1} dB)"),
            );

            // Gate floor submenu
            let flr_menu = CreatePopupMenu();
            append_check(
                flr_menu,
                CMD_FLOOR_24,
                "Gentle (-24 dB)",
                (floor_db - (-24.0)).abs() < 2.0,
            );
            append_check(
                flr_menu,
                CMD_FLOOR_36,
                "Standard (-36 dB)",
                (floor_db - (-36.0)).abs() < 2.0,
            );
            append_check(
                flr_menu,
                CMD_FLOOR_48,
                "Deep (-48 dB)",
                (floor_db - (-48.0)).abs() < 2.0,
            );
            append_check(
                flr_menu,
                CMD_FLOOR_60,
                "Near-Mute (-60 dB)",
                floor_db <= -55.0,
            );
            append_submenu(menu, flr_menu, &format!("Closed Gate Floor ({floor_db:.0} dB)"));

            // Live calibration
            if calibrating {
                append_item(
                    menu,
                    MF_STRING | MF_GRAYED,
                    CMD_CALIBRATE,
                    "Calibrating Room (stay silent 3s)...",
                );
            } else {
                append_item(
                    menu,
                    MF_STRING,
                    CMD_CALIBRATE,
                    "Auto-Calibrate Room Floor (3s)",
                );
            }

            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            append_check(menu, CMD_AUTOSTART, "Start with Windows", autostart);
            append_item(menu, MF_STRING, CMD_DASHBOARD, "Open Dashboard...");
            append_item(menu, MF_STRING, CMD_OPEN_CONFIG, "Open Settings Folder");
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            append_item(menu, MF_STRING, CMD_QUIT, "Quit");

            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
            TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            );
            DestroyMenu(menu);
        });
    }

    fn handle_menu_command(hwnd: HWND, cmd_id: usize) {
        if cmd_id == CMD_QUIT {
            unsafe {
                PostQuitMessage(0);
            }
            return;
        }

        if cmd_id == CMD_AUTOSTART {
            let currently = is_autostart_enabled();
            let _ = set_autostart(!currently);
            return;
        }

        if cmd_id == CMD_DASHBOARD {
            open_dashboard(hwnd);
            return;
        }

        if cmd_id == OVERVIEW_COMMAND || cmd_id == SETUP_COMMAND {
            TRAY_STATE.with(|slot| {
                if let Ok(guard) = slot.try_borrow() {
                    if let Some(dashboard) = guard.as_ref().and_then(|state| state.dashboard.as_ref()) {
                        unsafe { dashboard.select_page(hwnd, cmd_id == SETUP_COMMAND) };
                    }
                }
            });
            return;
        }

        if cmd_id == CMD_OPEN_CONFIG {
            let dir = config_dir();
            let _ = std::fs::create_dir_all(&dir);
            let op = to_wide("open");
            let path_w = to_wide(&dir.to_string_lossy());
            unsafe {
                ShellExecuteW(
                    null_mut(),
                    op.as_ptr(),
                    path_w.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            }
            return;
        }

        TRAY_STATE.with(|slot| {
            let mut guard = slot.borrow_mut();
            let Some(state) = guard.as_mut() else {
                return;
            };
            let ctrl = state.supervisor.live_ctrl();
            let mut changed = true;

            match cmd_id {
                THEME_COMMAND => {
                    state.settings.dashboard_dark = !state.settings.dashboard_dark;
                    if let Some(dashboard) = &state.dashboard {
                        unsafe { dashboard.set_dark(hwnd, state.settings.dashboard_dark) };
                    }
                    let _ = save_user_settings(&state.settings);
                    return;
                }
                CMD_TOGGLE_NC => {
                    let next = !ctrl.is_bypass();
                    ctrl.set_bypass(next);
                    state.settings.dsp.bypass = next;
                }
                CMD_TOGGLE_GATE => {
                    let next = !ctrl.is_gate_enabled();
                    ctrl.set_gate_enabled(next);
                    state.settings.dsp.gate_enabled = next;
                }
                CMD_STRENGTH_70 => {
                    ctrl.set_strength(0.70);
                    state.settings.dsp.suppression_strength = 0.70;
                }
                CMD_STRENGTH_85 => {
                    ctrl.set_strength(0.85);
                    state.settings.dsp.suppression_strength = 0.85;
                }
                CMD_STRENGTH_100 => {
                    ctrl.set_strength(1.0);
                    state.settings.dsp.suppression_strength = 1.0;
                }
                CMD_THRESH_40 => {
                    ctrl.set_gate_open_db(-40.0);
                    state.settings.dsp.gate_open_db = -40.0;
                }
                CMD_THRESH_34 => {
                    ctrl.set_gate_open_db(-34.0);
                    state.settings.dsp.gate_open_db = -34.0;
                }
                CMD_THRESH_28 => {
                    ctrl.set_gate_open_db(-28.0);
                    state.settings.dsp.gate_open_db = -28.0;
                }
                CMD_THRESH_24 => {
                    ctrl.set_gate_open_db(-24.0);
                    state.settings.dsp.gate_open_db = -24.0;
                }
                CMD_FLOOR_24 => {
                    ctrl.set_gate_floor_db(-24.0);
                    state.settings.dsp.gate_floor_db = -24.0;
                }
                CMD_FLOOR_36 => {
                    ctrl.set_gate_floor_db(-36.0);
                    state.settings.dsp.gate_floor_db = -36.0;
                }
                CMD_FLOOR_48 => {
                    ctrl.set_gate_floor_db(-48.0);
                    state.settings.dsp.gate_floor_db = -48.0;
                }
                CMD_FLOOR_60 => {
                    ctrl.set_gate_floor_db(-60.0);
                    state.settings.dsp.gate_floor_db = -60.0;
                }
                CMD_CALIBRATE => {
                    state.supervisor.trigger_live_calibration();
                    changed = false;
                }
                _ => changed = false,
            }

            if changed {
                let _ = save_settings(&state.settings);
            }
        });

        refresh_tray_status();
    }

    unsafe fn append_item(menu: HMENU, flags: u32, id: usize, label: &str) {
        let wide = to_wide(label);
        AppendMenuW(menu, flags, id, wide.as_ptr());
    }

    unsafe fn append_check(menu: HMENU, id: usize, label: &str, checked: bool) {
        let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
        append_item(menu, flags, id, label);
    }

    unsafe fn append_submenu(parent: HMENU, sub: HMENU, label: &str) {
        let wide = to_wide(label);
        AppendMenuW(parent, MF_POPUP, sub as usize, wide.as_ptr());
    }

    unsafe fn add_tray_icon(hwnd: HWND, hicon: HICON, tip: &str) -> bool {
        let mut nid = make_nid(hwnd, hicon, tip);
        Shell_NotifyIconW(NIM_ADD, &mut nid) != 0
    }

    unsafe fn update_tray_icon(hwnd: HWND, hicon: HICON, tip: &str) -> bool {
        let mut nid = make_nid(hwnd, hicon, tip);
        Shell_NotifyIconW(NIM_MODIFY, &mut nid) != 0
    }

    unsafe fn remove_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        Shell_NotifyIconW(NIM_DELETE, &mut nid);
    }

    fn make_nid(hwnd: HWND, hicon: HICON, tip: &str) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = hicon;

        let wide: Vec<u16> = tip.encode_utf16().take(127).collect();
        for (dst, &src) in nid.szTip.iter_mut().zip(wide.iter()) {
            *dst = src;
        }
        nid
    }

    /// Renders the Pandr mark in pink and white, with a badge for tray status.
    unsafe fn create_brand_icon(status: Option<(u8, u8, u8)>) -> HICON {
        const SIZE: i32 = 32;
        const MARK: &[u8; (SIZE * SIZE) as usize] = include_bytes!("tray-mark.alpha");
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            },
            bmiColors: [zeroed(); 1],
        };

        let mut bits_ptr: *mut core::ffi::c_void = null_mut();
        let hbm_color: HBITMAP = CreateDIBSection(
            null_mut(),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            null_mut(),
            0,
        );
        if hbm_color.is_null() || bits_ptr.is_null() {
            return null_mut();
        }

        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (SIZE * SIZE * 4) as usize);
        let cx = 15.5f32;
        let cy = 15.5f32;
        let radius = 14.0f32;

        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * SIZE + x) * 4) as usize;

                if let Some((r, g, b)) = status {
                    let badge_dist = (x as f32 - 24.5).hypot(y as f32 - 24.5);
                    if badge_dist <= 6.0 {
                        let badge = if badge_dist <= 4.5 { [b, g, r, 255] } else { [255; 4] };
                        pixels[idx..idx + 4].copy_from_slice(&badge);
                        continue;
                    }
                }

                if dist > radius + 0.5 {
                    pixels[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                    continue;
                }

                let alpha = if dist <= radius - 0.5 {
                    255u8
                } else {
                    (((radius + 0.5 - dist).clamp(0.0, 1.0)) * 255.0) as u8
                };

                let coverage = u16::from(MARK[idx / 4]);
                let blend = |channel: u8| {
                    let mixed = (u16::from(channel) * (255 - coverage) + 255 * coverage) / 255;
                    (mixed * u16::from(alpha) / 255) as u8
                };
                pixels[idx..idx + 4].copy_from_slice(&[blend(149), blend(73), blend(207), alpha]);
            }
        }

        let mask_bits = [0u8; (SIZE * SIZE / 8) as usize];
        let hbm_mask: HBITMAP = CreateBitmap(SIZE, SIZE, 1, 1, mask_bits.as_ptr() as *const _);

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&info);
        DeleteObject(hbm_color as _);
        DeleteObject(hbm_mask as _);
        hicon
    }

    fn is_autostart_enabled() -> bool {
        let subkey = to_wide(REG_RUN_PATH);
        let value_name = to_wide(REG_VALUE_NAME);
        unsafe {
            let mut hkey: HKEY = null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return false;
            }
            let mut size = 0u32;
            let status = RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                null(),
                null_mut(),
                null_mut(),
                &mut size,
            );
            RegCloseKey(hkey);
            status == 0 && size > 0
        }
    }

    fn set_autostart(enable: bool) -> Result<(), String> {
        let subkey = to_wide(REG_RUN_PATH);
        let value_name = to_wide(REG_VALUE_NAME);
        unsafe {
            let mut hkey: HKEY = null_mut();
            let status =
                RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey);
            if status != 0 {
                return Err(format!("Failed to open Run registry key (code {status})"));
            }
            let res = if enable {
                let exe = std::env::current_exe()
                    .map_err(|e| format!("Failed to locate executable path: {e}"))?;
                let cmd = format!("\"{}\" --tray", exe.display());
                let wide = to_wide(&cmd);
                let byte_len = (wide.len() * size_of::<u16>()) as u32;
                let st = RegSetValueExW(
                    hkey,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr() as *const u8,
                    byte_len,
                );
                if st == 0 {
                    Ok(())
                } else {
                    Err(format!("RegSetValueExW failed (code {st})"))
                }
            } else {
                let _ = RegDeleteValueW(hkey, value_name.as_ptr());
                Ok(())
            };
            RegCloseKey(hkey);
            res
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }
}

#[cfg(windows)]
pub use imp::{acquire_single_instance, launched_from_explorer, run_tray_app};

#[cfg(not(windows))]
pub fn launched_from_explorer() -> bool {
    false
}

#[cfg(not(windows))]
pub fn run_tray_app(
    _settings: crate::settings::SavedSettings,
    _cli_input: Option<String>,
    _cli_output: Option<String>,
    _cli_dsp_override: Option<crate::config::DspConfig>,
    _hide_console: bool,
    _show_dashboard: bool,
) -> Result<(), String> {
    Err("System Tray mode is only supported on Windows.".to_string())
}
