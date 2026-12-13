use crate::{data::*, paint::*};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{Com::*, LibraryLoader::GetModuleHandleW, Registry::*, Threading::CreateMutexW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
const TRAY: u32 = WM_APP + 1;
const DATA: u32 = WM_APP + 2;
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "TokenPulse";
const STYLE: u32 = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    #[serde(deserialize_with = "read_radius")]
    capsule_radius: i32,
    cache: bool,
    tray: bool,
    lock: bool,
    location: Option<(i32, i32)>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            capsule_radius: 14,
            cache: false,
            tray: false,
            lock: false,
            location: None,
        }
    }
}
fn read_radius<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_i64().map(|x| x.clamp(0, 14) as i32).unwrap_or(14))
}
pub fn saved_radius() -> i32 {
    read::<Settings>("settings.json").capsule_radius
}
const RADII: [(i32, &str); 5] = [
    (0, "直角 (0 px)"),
    (4, "方正 (4 px)"),
    (8, "柔和 (8 px)"),
    (11, "圆润 (11 px)"),
    (14, "药丸 (14 px) · 默认"),
];
unsafe fn radius_menu(value: i32) -> HMENU {
    let menu = CreatePopupMenu();
    for (r, label) in RADII {
        let flags = if r == value { MF_CHECKED } else { MF_STRING };
        AppendMenuW(menu, flags, (100 + r) as usize, wide(label).as_ptr());
    }
    if !RADII.iter().any(|(r, _)| *r == value) {
        AppendMenuW(
            menu,
            MF_CHECKED | MF_GRAYED,
            0,
            wide(&format!("自定义 ({value} px)")).as_ptr(),
        );
    }
    menu
}
fn read_reg(key: &str, name: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut buf = vec![0u8; 4096];
        let mut size = buf.len() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_ANY,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        );
        if r == 0 {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}
fn autostart(enable: bool) -> bool {
    unsafe {
        let key = wide(RUN);
        let name = wide(NAME);
        if enable {
            let cmd = wide(&format!(
                "\"{}\"",
                std::env::current_exe().unwrap().display()
            ));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            ) == 0
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) == 0
        }
    }
}
fn dark() -> bool {
    read_reg(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .and_then(|a| a.first().copied())
    .unwrap_or(0)
        == 0
}
fn mouse() -> POINT {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        p
    }
}
fn bounds(hwnd: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r);
        r
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn screen(p: POINT) -> (MONITORINFO, u32) {
    unsafe {
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(mon, &mut m);
        let (mut x, mut y) = (96, 96);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (m, x.clamp(96, 768))
    }
}
fn fullscreen(mon: RECT) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() || IsIconic(fg) != 0 {
            return false;
        }
        let mut class = [0u16; 128];
        let len = GetClassNameW(fg, class.as_mut_ptr(), 128);
        if matches!(
            String::from_utf16_lossy(&class[..len as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "TokenPulse.Native"
        ) {
            return false;
        }
        let mut state = 0;
        SHQueryUserNotificationState(&mut state);
        let r = bounds(fg);
        let same = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL)
            == MonitorFromRect(&mon, MONITOR_DEFAULTTONULL);
        let full = r.left <= mon.left
            && r.right >= mon.right
            && r.top <= mon.top
            && r.bottom >= mon.bottom;
        full || (same && matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE))
    }
}
fn clamp(v: i32, min: i32, max: i32) -> i32 {
    v.max(min).min(max.max(min))
}
fn fit(mut p: POINT, work: RECT, dpi: u32, snap: bool) -> POINT {
    let r = work.right - px(96, dpi);
    let b = work.bottom - px(28, dpi);
    p.x = clamp(p.x, work.left, r);
    p.y = clamp(p.y, work.top, b);
    if snap {
        let margin = px(6, dpi);
        let edge = px(14, dpi);
        if p.x - work.left < edge {
            p.x = work.left + margin
        } else if r - p.x < edge {
            p.x = r - margin
        }
        if p.y - work.top < edge {
            p.y = work.top + margin
        } else if b - p.y < edge {
            p.y = b - margin
        }
    }
    p
}
unsafe fn icon() -> HICON {
    let mut buf = [0u32; 32 * 32];
    for y in 0..32 {
        for x in 0..32 {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let mut p = if dx * dx + dy * dy < 236. {
                0xff0f141b
            } else {
                0
            };
            for (k, h) in [(6, 8), (12, 19), (18, 12), (24, 15)] {
                if x >= k - 1 && x <= k + 1 && y >= (32 - h) / 2 && y < (32 + h) / 2 {
                    p = 0xff2dd4bf
                }
            }
            buf[y * 32 + x] = p;
        }
    }
    let b = CreateBitmap(32, 32, 1, 32, buf.as_ptr().cast());
    let mask = CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr().cast());
    let i = CreateIconIndirect(&ICONINFO {
        fIcon: 1,
        hbmColor: b,
        hbmMask: mask,
        ..Default::default()
    });
    DeleteObject(b);
    DeleteObject(mask);
    i
}
#[derive(Clone, Copy)]
struct E(HWND, u32, usize, isize);
thread_local! {static QUEUE:RefCell<Vec<E>>=const{RefCell::new(Vec::new())};}
unsafe extern "system" fn wnd(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => HTCLIENT as isize,
        WM_CLOSE | WM_TIMER | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DISPLAYCHANGE
        | WM_DPICHANGED | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSEMOVE | TRAY
        | DATA | WM_CANCELMODE | WM_CAPTURECHANGED => {
            QUEUE.with(|q| q.borrow_mut().push(E(hwnd, msg, w, l)));
            0
        }
        _ if msg >= 0xc000 => {
            QUEUE.with(|q| q.borrow_mut().push(E(hwnd, msg, w, l)));
            DefWindowProcW(hwnd, msg, w, l)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}
struct App {
    hw: HWND,
    pop: HWND,
    icon: HICON,
    taskbar: u32,
    view: View,
    settings: Settings,
    pos: POINT,
    dpi: u32,
    main: Canvas,
    panel: Option<Canvas>,
    page: Page,
    prev: Page,
    week: usize,
    paused: Arc<AtomicBool>,
    hover: bool,
    hidden: bool,
    drag: Option<(POINT, POINT, bool)>,
    left: bool,
    esc: bool,
    dirty: bool,
    exit: bool,
    loading: bool,
    rx: mpsc::Receiver<View>,
    last_check: Instant,
    last_refresh: Instant,
}
impl App {
    unsafe fn tray(&self, op: u32) -> bool {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as _,
            hWnd: self.hw,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        let tip = wide(&format!(
            "TokenPulse  ·  {}  {} Tokens\n单击切换显示，右键打开菜单",
            if self.settings.cache {
                "含缓存"
            } else {
                "非缓存"
            },
            grouped(self.view.total(0).total(self.settings.cache))
        ));
        let n = tip.len().min(127);
        d.szTip[..n].copy_from_slice(&tip[..n]);
        Shell_NotifyIconW(op, &d) != 0
    }
    fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    fn save(&self) {
        let _ = store("settings.json", &self.settings);
    }
    unsafe fn reposition(&mut self, dark: bool) -> Result<()> {
        let (m, dpi) = screen(self.pos);
        self.pos = fit(self.pos, m.rcWork, dpi, false);
        if self.dpi != dpi || self.main.dark != dark {
            self.dpi = dpi;
            self.main = Canvas::new(96, 28, dpi, dark)?;
            self.panel = None
        }
        self.dirty = true;
        Ok(())
    }
    unsafe fn close(&mut self) {
        self.page = Page::Closed;
        self.panel = None;
        ShowWindow(self.pop, SW_HIDE);
        self.dirty = true
    }
    unsafe fn action(&mut self, a: Action) {
        match a {
            Action::Show(mut p) => {
                if matches!(p, Page::Tool(..)) && !matches!(self.page, Page::Tool(..)) {
                    self.prev = self.page
                }
                if let Page::Tool(i, k) = p {
                    if k > 0
                        && k == 2 + self.view.period[self.week][i]
                            .models
                            .len()
                            .saturating_sub(1)
                            / 4
                    {
                        self.week = 1;
                        p = Page::Tool(
                            i,
                            2 + self.view.period[1][i].models.len().saturating_sub(1) / 4,
                        )
                    }
                }
                if matches!(p, Page::Quick) {
                    self.week = 0
                }
                self.page = p;
                self.left = GetAsyncKeyState(VK_LBUTTON as i32) < 0;
                self.esc = GetAsyncKeyState(VK_ESCAPE as i32) < 0;
            }
            Action::Close => self.close(),
            Action::Back => {
                self.page = match self.page {
                    Page::Tool(i, k) if k > 0 => Page::Tool(i, 0),
                    Page::Tool(..) => self.prev,
                    Page::Bridge => Page::Tool(1, 0),
                    Page::Coverage(_) => Page::All(0),
                    _ => {
                        self.week = 0;
                        Page::Quick
                    }
                }
            }
            Action::Period(w) => {
                self.week = w;
                self.page = match self.page {
                    Page::Tool(i, _) => Page::Tool(i, 0),
                    Page::Bridge => Page::Bridge,
                    _ => Page::All(0),
                }
            }
            Action::Cache => {
                self.settings.cache = !self.settings.cache;
                self.save();
                self.tray(NIM_MODIFY);
            }
            Action::Hide => {
                self.close();
                self.settings.tray = !self.settings.tray;
                self.save()
            }
            Action::Pause => {
                self.paused.fetch_xor(true, Ordering::Relaxed);
            }
        }
        self.dirty = true
    }
    unsafe fn paint(&mut self) -> Result<()> {
        self.dirty = false;
        let m = screen(self.pos).0.rcWork;
        if self.settings.tray || self.hidden {
            ShowWindow(self.hw, SW_HIDE);
            ShowWindow(self.pop, SW_HIDE);
            return Ok(());
        }
        let pause = self.paused();
        self.main.capsule(
            &self.view,
            self.settings.cache,
            pause,
            self.hover,
            self.loading,
            self.settings.capsule_radius,
        )?;
        ensure!(self.main.show(self.hw, self.pos));
        ShowWindow(self.hw, SW_SHOWNOACTIVATE);
        if self.page == Page::Closed {
            return Ok(());
        }
        let (w, h) = dims(self.page);
        if self
            .panel
            .as_ref()
            .is_none_or(|p| p.size.cx != px(w, self.dpi) || p.size.cy != px(h, self.dpi))
        {
            self.panel = Some(Canvas::new(w, h, self.dpi, self.main.dark)?);
        }
        let p = self.panel.as_mut().unwrap();
        p.panel(
            &self.view,
            self.page,
            self.week,
            self.settings.cache,
            pause,
            self.loading,
        )?;
        let gap = px(8, self.dpi);
        let x = clamp(
            self.pos.x + self.main.size.cx - p.size.cx,
            m.left,
            m.right - p.size.cx,
        );
        let above = self.pos.y - p.size.cy - gap;
        let below = self.pos.y + self.main.size.cy + gap;
        let mut at = POINT {
            x,
            y: if above >= m.top {
                above
            } else {
                clamp(below, m.top, m.bottom - p.size.cy)
            },
        };
        if above < m.top && below + p.size.cy > m.bottom {
            at.x = if self.pos.x - p.size.cx - gap >= m.left {
                self.pos.x - p.size.cx - gap
            } else {
                clamp(
                    self.pos.x + self.main.size.cx + gap,
                    m.left,
                    m.right - p.size.cx,
                )
            };
        }
        ensure!(p.show(self.pop, at));
        ShowWindow(self.pop, SW_SHOWNOACTIVATE);
        SetWindowPos(
            self.pop,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
        Ok(())
    }
    unsafe fn menu(&mut self) {
        self.close();
        let menu = CreatePopupMenu();
        let mouse = mouse();
        for (id, label, checked) in [
            (1, "含缓存总量", self.settings.cache),
            (2, "仅非缓存用量", !self.settings.cache),
            (0, "", false),
            (3, "仅托盘", self.settings.tray),
            (4, "锁定位置", self.settings.lock),
            (9, "胶囊圆角", false),
            (5, "恢复默认位置", false),
            (6, "暂停采集", self.paused()),
            (7, "开机自启", read_reg(RUN, NAME).is_some()),
            (0, "", false),
            (8, "退出 TokenPulse", false),
        ] {
            if id == 9 {
                let sub = radius_menu(self.settings.capsule_radius);
                if AppendMenuW(menu, MF_POPUP, sub as usize, wide(label).as_ptr()) == 0 {
                    DestroyMenu(sub);
                }
                continue;
            }
            AppendMenuW(
                menu,
                if id == 0 {
                    MF_SEPARATOR
                } else if checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                },
                id,
                wide(label).as_ptr(),
            );
        }
        SetForegroundWindow(self.hw);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            mouse.x,
            mouse.y,
            0,
            self.hw,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(self.hw, WM_NULL, 0, 0);
        match cmd {
            1 | 2 => {
                self.settings.cache = cmd == 1;
                self.tray(NIM_MODIFY);
            }
            3 => self.action(Action::Hide),
            4 => self.settings.lock = !self.settings.lock,
            5 => {
                self.settings.location = None;
                self.pos = default_pos();
                let _ = self.reposition(self.main.dark);
            }
            6 => self.action(Action::Pause),
            7 => {
                if !autostart(read_reg(RUN, NAME).is_none()) {
                    MessageBoxW(
                        null_mut(),
                        wide("无法更新当前账户的开机自启选项。").as_ptr(),
                        wide("TokenPulse").as_ptr(),
                        MB_ICONWARNING,
                    );
                }
            }
            8 => self.exit = true,
            100..=114 => self.settings.capsule_radius = cmd - 100,
            _ => {}
        }
        self.save();
        self.dirty = true
    }
    unsafe fn tick(&mut self) {
        let p = mouse();
        if !matches!(self.page, Page::Closed) {
            if !contains(bounds(self.pop), p) {
                if let Some(canvas) = self.panel.as_mut() {
                    self.dirty |= canvas.set_hover(-1, -1);
                }
            }
            let outside = !contains(bounds(self.hw), p) && !contains(bounds(self.pop), p);
            let left = GetAsyncKeyState(VK_LBUTTON as i32);
            let esc = GetAsyncKeyState(VK_ESCAPE as i32);
            if ((left < 0 && !self.left
                || left & 1 != 0
                || GetAsyncKeyState(VK_RBUTTON as i32) < 0)
                && outside)
                || (esc < 0 && !self.esc || esc & 1 != 0)
            {
                self.close()
            }
            self.left = left < 0;
            self.esc = esc < 0;
        }
        if self.hover && !contains(bounds(self.hw), p) {
            self.hover = false;
            self.dirty = true
        }
        if self.last_check.elapsed() >= Duration::from_millis(520) {
            self.last_check = Instant::now();
            let hidden = fullscreen(screen(self.pos).0.rcMonitor);
            if self.hidden != hidden {
                self.hidden = hidden;
                if hidden {
                    self.close()
                }
                self.dirty = true
            }
        }
        if self.last_refresh.elapsed() >= Duration::from_secs(60) {
            self.last_refresh = Instant::now();
            if !self.tray(NIM_MODIFY) {
                self.tray(NIM_ADD);
            }
        }
    }
    unsafe fn event(&mut self, E(h, msg, _w, l): E) -> Result<()> {
        match msg {
            WM_TIMER => self.tick(),
            WM_CLOSE => self.exit = true,
            DATA => {
                while let Ok(v) = self.rx.try_recv() {
                    self.view = v;
                    self.loading = false;
                    self.dirty = true;
                }
                self.tray(NIM_MODIFY);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DPICHANGED | WM_DISPLAYCHANGE => {
                self.reposition(dark())?
            }
            WM_RBUTTONUP => self.menu(),
            WM_LBUTTONDOWN if h == self.hw => {
                self.drag = Some((mouse(), self.pos, false));
                SetCapture(h);
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => self.drag = None,
            WM_MOUSEMOVE if h == self.pop => {
                if let Some(canvas) = self.panel.as_mut() {
                    self.dirty |= canvas.set_hover(
                        (l as i16 as i32) * 96 / self.dpi as i32,
                        ((l >> 16) as i16 as i32) * 96 / self.dpi as i32,
                    );
                }
            }
            WM_MOUSEMOVE if h == self.hw => {
                if !self.hover {
                    self.hover = true;
                    self.dirty = true
                }
                if let Some((p, orig, moved)) = self.drag {
                    let pt = mouse();
                    let (dx, dy) = (pt.x - p.x, pt.y - p.y);
                    if !self.settings.lock
                        && (moved || dx.abs() > px(4, self.dpi) || dy.abs() > px(4, self.dpi))
                    {
                        if !moved {
                            self.close()
                        }
                        self.drag = Some((p, orig, true));
                        self.pos = POINT {
                            x: orig.x + dx,
                            y: orig.y + dy,
                        };
                        let (_, dpi) = screen(pt);
                        if dpi != self.dpi {
                            self.reposition(self.main.dark)?
                        }
                        SetWindowPos(
                            self.hw,
                            HWND_TOPMOST,
                            self.pos.x,
                            self.pos.y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            WM_LBUTTONUP if h == self.hw => {
                let drag = self.drag.take();
                ReleaseCapture();
                if let Some((_, _, moved)) = drag {
                    if moved {
                        let (s, _) = screen(mouse());
                        self.pos = fit(self.pos, s.rcWork, self.dpi, true);
                        self.settings.location = Some((self.pos.x, self.pos.y));
                        self.save();
                        self.dirty = true
                    } else if (l as i16) >= 0
                        && (l as i16 as i32) < self.main.size.cx
                        && ((l >> 16) as i16) >= 0
                        && ((l >> 16) as i16 as i32) < self.main.size.cy
                    {
                        if self.page == Page::Closed {
                            self.action(Action::Show(Page::Quick))
                        } else {
                            self.close()
                        }
                    }
                }
            }
            WM_LBUTTONUP if h == self.pop => {
                let x = (l as i16 as i32) * 96 / self.dpi as i32;
                let y = ((l >> 16) as i16 as i32) * 96 / self.dpi as i32;
                let a = self
                    .panel
                    .as_ref()
                    .and_then(|p| p.hits.iter().find(|r| r.has(x, y)))
                    .map(|r| r.4);
                if let Some(action) = a {
                    self.action(action)
                }
            }
            TRAY => match l as u32 {
                WM_LBUTTONUP => self.action(Action::Hide),
                WM_RBUTTONUP => self.menu(),
                _ => {}
            },
            _ if msg == self.taskbar => {
                self.tray(NIM_ADD);
            }
            _ => {}
        }
        Ok(())
    }
}
fn default_pos() -> POINT {
    let (m, d) = screen(POINT { x: 0, y: 0 });
    POINT {
        x: m.rcWork.right - px(114, d),
        y: m.rcWork.bottom - px(42, d),
    }
}
pub fn run() -> Result<()> {
    unsafe {
        let lock = CreateMutexW(null(), 0, wide("Local\\TokenPulse.7E7A6F1C.v1").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        ensure!(!lock.is_null());
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let instance = GetModuleHandleW(null());
        let class = wide("TokenPulse.Native");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        ensure!(RegisterClassW(&wc) != 0);
        let make = |name: &str| {
            CreateWindowExW(
                STYLE,
                class.as_ptr(),
                wide(name).as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        let hw = make("TokenPulse");
        let pop = make("用量明细");
        ensure!(!hw.is_null() && !pop.is_null());
        for h in [hw, pop] {
            let no = 1u32;
            DwmSetWindowAttribute(
                h,
                DWMWA_NCRENDERING_POLICY as u32,
                (&no as *const u32).cast(),
                4,
            );
        }
        let settings: Settings = read("settings.json");
        let pos = settings
            .location
            .map(|(x, y)| POINT { x, y })
            .unwrap_or_else(default_pos);
        let (m, dpi) = screen(pos);
        let pos = fit(pos, m.rcWork, dpi, false);
        let (tx, rx) = mpsc::channel();
        let pause = Arc::new(AtomicBool::new(false));
        let main = Canvas::new(96, 28, dpi, dark())?;
        let mut a = App {
            hw,
            pop,
            view: View::default(),
            hidden: fullscreen(m.rcMonitor),
            settings,
            pos,
            dpi,
            main,
            panel: None,
            icon: icon(),
            taskbar: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            page: Page::Closed,
            prev: Page::Quick,
            drag: None,
            hover: false,
            dirty: true,
            week: 0,
            paused: pause.clone(),
            left: false,
            esc: false,
            loading: true,
            exit: false,
            rx,
            last_check: Instant::now(),
            last_refresh: Instant::now(),
        };
        let id = hw as usize;
        std::thread::spawn(move || {
            let mut engine = Engine::new();
            if let Some(v) = engine.cached() {
                let _ = tx.send(v);
                PostMessageW(id as HWND, DATA, 0, 0);
            }
            loop {
                if !pause.load(Ordering::Relaxed) {
                    if let Some(v) = engine.scan() {
                        if tx.send(v).is_err() {
                            break;
                        }
                        PostMessageW(id as HWND, DATA, 0, 0);
                    }
                }
                std::thread::sleep(Duration::from_millis(2100))
            }
        });
        if !a.tray(NIM_ADD) {
            a.settings.tray = false
        }
        a.paint()?;
        SetTimer(hw, 1, 150, None);
        let mut msg = MSG::default();
        let mut fast = false;
        while !a.exit && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            let mut queue = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
            for e in queue.drain(..) {
                a.event(e)?
            }
            let open = a.page != Page::Closed;
            if open != fast {
                SetTimer(hw, 1, if open { 45 } else { 150 }, None);
                fast = open
            }
            if a.dirty {
                a.paint()?;
            }
        }
        a.tray(NIM_DELETE);
        KillTimer(hw, 1);
        DestroyIcon(a.icon);
        DestroyWindow(pop);
        DestroyWindow(hw);
        drop(a);
        CloseHandle(lock);
        CoUninitialize();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_upgrade_and_radius_limits() {
        let old: Settings =
            serde_json::from_value(serde_json::json!({"location":[7,31],"cache":true})).unwrap();
        assert_eq!(old.location, Some((7, 31)));
        assert!(old.cache);
        assert_eq!(old.capsule_radius, 14);
        for r in -2i32..=16 {
            let s: Settings =
                serde_json::from_value(serde_json::json!({"capsule_radius":r})).unwrap();
            let copy: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            assert_eq!(copy.capsule_radius, r.clamp(0, 14));
        }
    }

    #[test]
    fn menu_checks_only_current_preset() {
        unsafe {
            for (r, _) in RADII {
                let menu = radius_menu(r);
                assert_eq!(GetMenuItemCount(menu), 5);
                for (value, _) in RADII {
                    let state = GetMenuState(menu, (100 + value) as u32, MF_BYCOMMAND);
                    assert_eq!((state & MF_CHECKED) != 0, r == value);
                }
                DestroyMenu(menu);
            }
        }
    }
}
