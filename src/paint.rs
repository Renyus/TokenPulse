use crate::data::*;
use std::{collections::HashMap, ptr::null_mut};
use windows::core::{w, Result as WinResult};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    Gdi::HDC,
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Page {
    #[default]
    Closed,
    Quick,
    All(usize),
    Tool(usize, usize),
    Coverage(usize),
    Bridge,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Close,
    Back,
    Show(Page),
    Period(usize),
    Cache,
    Hide,
    Pause,
}
#[derive(Clone, Debug)]
pub struct Hit(pub i32, pub i32, pub i32, pub i32, pub Action);
impl Hit {
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.0 && y >= self.1 && x < self.0 + self.2 && y < self.1 + self.3
    }
}

const X: i32 = 16;
const Y: i32 = 14;
const W: i32 = 324;
const R: i32 = W - X;
const CW: i32 = R - X;
const EDGE: u32 = 0;
const BG: u32 = 1;
const INK: u32 = 2;
const DIM: u32 = 3;
const TEAL: u32 = 4;
const BLUE: u32 = 5;
const SLOT: u32 = 6;
const MUTED: u32 = 7;
const HOVER: u32 = 8;
const LIT: u32 = 9;
const RULE: u32 = 10;
const GLOW: u32 = 11;
const OUTLINE: u32 = 12;
const NIGHT: [u32; 13] = [
    0x253244, 0x0f141b, 0xf1f5f9, 0x8b9bb0, 0x2dd4bf, 0x93c5fd, 0x161d27, 0x5c6d82, 0x1d2735,
    0x3a506b, 0x1c2532, 0x2dd4bf, 0x2dd4bf,
];
const DAY: [u32; 13] = [
    0xcbd5e1, 0xf8fafc, 0x0f172a, 0x475569, 0x0d9488, 0x2563eb, 0xeef2f6, 0x94a3b8, 0xe2e8f0,
    0x94a3b8, 0xe2e8f0, 0x0d9488, 0x0d9488,
];
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}
use windows_numerics::Vector2;
use Align::*;
pub struct Canvas {
    rt: ID2D1DCRenderTarget,
    write: IDWriteFactory,
    colors: Vec<ID2D1SolidColorBrush>,
    hover: Option<Action>,
    figures: IDWriteTypography,
    formats: HashMap<(i32, bool, Align), IDWriteTextFormat>,
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub size: SIZE,
    pub hits: Vec<Hit>,
    pub dark: bool,
}
fn color(k: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((k >> 16) & 255) as f32 / 255.,
        g: ((k >> 8) & 255) as f32 / 255.,
        b: (k & 255) as f32 / 255.,
        a: 1.,
    }
}
impl Canvas {
    pub fn new(wid: i32, height: i32, dpi: u32, dark: bool) -> WinResult<Self> {
        unsafe {
            let size = SIZE {
                cx: px(wid, dpi),
                cy: px(height, dpi),
            };
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            })?;
            let mut colors = Vec::new();
            let figures = write.CreateTypography()?;
            figures.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            for (idx, v) in (if dark { NIGHT } else { DAY }).into_iter().enumerate() {
                let mut c = color(v);
                c.a = match idx as u32 {
                    GLOW => {
                        if dark {
                            0.14
                        } else {
                            0.10
                        }
                    }
                    OUTLINE => {
                        if dark {
                            0.30
                        } else {
                            0.28
                        }
                    }
                    _ => 1.,
                };
                colors.push(rt.CreateSolidColorBrush(&c, None)?)
            }
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: size.cx,
                    biHeight: -size.cy,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bits.is_null() {
                DeleteDC(dc);
                return Err(windows::core::Error::from_thread());
            }
            let old = SelectObject(dc, bmp);
            let o = Self {
                rt,
                write,
                colors,
                hover: None,
                figures,
                formats: HashMap::new(),
                dc,
                bmp,
                old,
                bits: bits.cast(),
                size,
                hits: Vec::new(),
                dark,
            };
            o.rt.BindDC(
                HDC(dc),
                &windows::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: size.cx,
                    bottom: size.cy,
                },
            )?;
            o.rt.SetDpi(dpi as f32, dpi as f32);
            o.rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(o)
        }
    }
    pub fn show(&self, hw: HWND, at: POINT) -> bool {
        unsafe {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hw,
                null_mut(),
                &at,
                &self.size,
                self.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.size.cx * self.size.cy * 4) as usize) }
    }
    pub fn begin(&mut self) {
        self.hits.clear();
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F::default()));
        }
    }
    pub fn end(&self) -> WinResult<()> {
        unsafe { self.rt.EndDraw(None, None) }
    }
    fn rect(&self, x: i32, y: i32, w: i32, h: i32, r: i32, k: u32) {
        unsafe {
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x as _,
                        top: y as _,
                        right: (x + w) as _,
                        bottom: (y + h) as _,
                    },
                    radiusX: r as _,
                    radiusY: r as _,
                },
                &self.colors[k as usize],
            )
        }
    }

    fn stroke(&self, x: i32, y: i32, w: i32, h: i32, r: i32, k: u32) {
        let rad = (r as f32 - 0.5).max(0.);
        let shape = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x as f32 + 0.5,
                top: y as f32 + 0.5,
                right: (x + w) as f32 - 0.5,
                bottom: (y + h) as f32 - 0.5,
            },
            radiusX: rad,
            radiusY: rad,
        };
        unsafe {
            self.rt
                .DrawRoundedRectangle(&shape, &self.colors[k as usize], 1., None)
        }
    }
    // DirectWrite performs layout within the actual hit rectangle. Tabular figures
    // keep changing model counts and timestamps stable, including CJK fallback.
    fn text(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        h: i32,
        sz: i32,
        k: u32,
        bold: bool,
        align: Align,
        s: &str,
    ) {
        self.label(
            x as f32,
            y as f32,
            width as f32,
            h as f32,
            sz,
            k,
            bold,
            align,
            s,
        )
    }
    fn label(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        h: f32,
        sz: i32,
        k: u32,
        bold: bool,
        align: Align,
        s: &str,
    ) {
        unsafe {
            let key = (sz, bold, align);
            if !self.formats.contains_key(&key) {
                let Ok(f) = self.write.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    sz as f32,
                    w!("zh-CN"),
                ) else {
                    return;
                };
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = f.SetTextAlignment(match align {
                    Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                });
                self.formats.insert(key, f);
            }
            let data = s.encode_utf16().collect::<Vec<_>>();
            let Ok(layout) = self
                .write
                .CreateTextLayout(&data, &self.formats[&key], width, h)
            else {
                return;
            };
            let range = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: data.len() as u32,
            };
            if s.bytes().any(|v| v.is_ascii_digit()) {
                let _ = layout.SetTypography(&self.figures, range);
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() && metrics.width > width {
                let _ =
                    layout.SetFontSize((sz as f32 * (width - 0.5) / metrics.width).max(9.), range);
            }
            self.rt.DrawTextLayout(
                Vector2 { X: x, Y: y },
                &layout,
                &self.colors[k as usize],
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }
    pub fn set_hover(&mut self, x: i32, y: i32) -> bool {
        let new = self.hits.iter().find(|h| h.has(x, y)).map(|h| h.4);
        let changed = new != self.hover;
        self.hover = new;
        changed
    }
    fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, a: Action) {
        self.hits.push(Hit(x, y, w, h, a))
    }
    fn button(&mut self, x: i32, y: i32, w: i32, h: i32, s: &str, primary: bool, a: Action) {
        if self.hover == Some(a) {
            self.rect(x, y, w, h, 6, HOVER)
        }
        if primary {
            self.rect(x, y, w, h, 6, GLOW);
            self.stroke(x, y, w, h, 6, OUTLINE)
        }
        self.text(
            x,
            y,
            w,
            h,
            12,
            if primary { TEAL } else { DIM },
            primary,
            Center,
            s,
        );
        self.hit(x, y, w, h, a)
    }
    fn icon_button(
        &mut self,
        x: i32,
        y: i32,
        size: i32,
        label: &str,
        a: Option<Action>,
        slot: bool,
    ) {
        if slot || a.is_some() && a == self.hover {
            self.rect(
                x,
                y,
                size,
                size,
                6,
                if a.is_some() && a == self.hover {
                    HOVER
                } else {
                    SLOT
                },
            )
        }
        self.text(
            x,
            y,
            size,
            size,
            18,
            if a.is_none() { MUTED } else { DIM },
            false,
            Center,
            label,
        );
        if let Some(a) = a {
            self.hit(x, y, size, size, a)
        }
    }
    fn head(&mut self, w: i32, s: &str, back: bool, extra: Option<(&str, Action)>) {
        let start = if back {
            self.icon_button(X, Y, 24, "‹", Some(Action::Back), false);
            X + 28
        } else {
            X
        };
        let mut end = w - X - 24;
        self.icon_button(end, Y, 24, "×", Some(Action::Close), false);
        if let Some((name, a)) = extra {
            end -= 84;
            self.button(end, Y, 80, 24, name, true, a)
        }
        self.text(start, Y, end - start - 4, 24, 14, INK, true, Left, s);
    }
    fn line(&self, y: i32, w: i32) {
        self.rect(X, y, w - X * 2, 1, 0, RULE)
    }
    fn kv(&mut self, y: i32, label: &str, value: &str, col: u32) {
        self.text(X, y, 100, 24, 12, DIM, false, Left, label);
        self.text(X + 104, y, CW - 104, 24, 12, col, true, Right, value);
    }
    fn segment(&mut self, x: i32, y: i32, w: i32, h: i32, options: [(&str, Action, bool); 2]) {
        self.rect(x, y, w, h, 7, SLOT);
        for (i, (name, a, on)) in options.into_iter().enumerate() {
            let left = x + 2 + i as i32 * (w - 4) / 2;
            let width = x + 2 + (i + 1) as i32 * (w - 4) / 2 - left;
            if on || self.hover == Some(a) {
                self.rect(left, y + 2, width, h - 4, 5, if on { GLOW } else { HOVER })
            }
            self.text(
                left,
                y + 2,
                width,
                h - 4,
                12,
                if on { TEAL } else { MUTED },
                on,
                Center,
                name,
            );
            if !on {
                self.hit(left, y, width, h, a)
            }
        }
    }
    fn tabs(&mut self, week: usize, cache: bool) {
        self.segment(
            X,
            46,
            112,
            26,
            [
                ("今天", Action::Period(0), week == 0),
                ("近 7 天", Action::Period(1), week == 1),
            ],
        );
        self.segment(
            X + 120,
            46,
            CW - 120,
            26,
            [
                ("仅非缓存", Action::Cache, !cache),
                ("含缓存总量", Action::Cache, cache),
            ],
        );
    }
    fn entry(&mut self, w: i32, y: i32, i: usize, s: &Sum, cache: bool) {
        let code = [
            "CX", "AC", "AG", "DS", "CC", "OC", "GE", "CL", "LM", "ZC", "AP",
        ][i];
        let a = Action::Show(Page::Tool(i, 0));
        if self.hover == Some(a) {
            self.rect(X, y, w - 2 * X, 32, 6, HOVER)
        }
        self.rect(X, y + 5, 22, 22, 6, SLOT);
        self.text(X, y + 5, 22, 22, 10, TEAL, true, Center, code);
        let end = w - X;
        self.text(
            X + 30,
            y,
            end - 76 - X - 30,
            32,
            12,
            INK,
            false,
            Left,
            NAMES[i],
        );
        let n = if s.count > 0 {
            compact(s.u.total(cache))
        } else {
            "—".into()
        };
        self.text(end - 72, y, 52, 32, 12, INK, true, Right, &n);
        self.text(end - 12, y, 12, 32, 17, DIM, false, Right, "›");
        self.hit(X, y, w - 2 * X, 32, a)
    }
    fn pager(&mut self, y: i32, p: usize, max: usize, prev: Page, next: Page) {
        self.icon_button(
            R - 100,
            y,
            28,
            "‹",
            (p > 0).then_some(Action::Show(prev)),
            true,
        );
        self.text(
            R - 72,
            y,
            44,
            28,
            12,
            DIM,
            false,
            Center,
            &format!("{} / {}", p + 1, max),
        );
        self.icon_button(
            R - 28,
            y,
            28,
            "›",
            (p + 1 < max).then_some(Action::Show(next)),
            true,
        );
    }
    fn wide_button(&mut self, y: i32, s: &str, a: Action) {
        self.rect(
            X,
            y,
            CW,
            32,
            8,
            if self.hover == Some(a) { HOVER } else { SLOT },
        );
        self.text(X + 12, y, CW - 40, 32, 12, TEAL, true, Left, s);
        self.text(R - 28, y, 16, 32, 17, TEAL, false, Right, "›");
        self.hit(X, y, CW, 32, a)
    }
    pub fn capsule(
        &mut self,
        v: &View,
        cache: bool,
        pause: bool,
        hover: bool,
        loading: bool,
        radius: i32,
    ) -> WinResult<()> {
        self.begin();
        let r = radius.clamp(0, 14);
        let pad = 8 + (r as f32 * 0.28).round() as i32;
        self.rect(0, 0, 96, 28, r, BG);
        self.stroke(0, 0, 96, 28, r, if hover { LIT } else { EDGE });
        if pause {
            for x in [pad + 3, pad + 9] {
                self.rect(x, 9, 2, 10, 1, TEAL)
            }
        } else if v.stale() && !loading {
            self.text(pad, 0, 14, 28, 16, DIM, true, Center, "◷")
        } else {
            for (dx, h) in [(0, 6), (4, 14), (8, 8), (12, 10)] {
                self.rect(pad + dx, 14 - h / 2, 2, h, 1, TEAL)
            }
        }
        let val = if loading || v.last_sync == 0 {
            "—".into()
        } else {
            compact(v.total(0).total(cache))
        };
        self.text(
            pad + 18,
            0,
            96 - 2 * pad - 28,
            28,
            14,
            INK,
            true,
            Center,
            &val,
        );
        for x in [-2.1, 2.1] {
            for y in [-4.2, 0., 4.2] {
                let point = Vector2 {
                    X: (96 - pad - 3) as f32 + x,
                    Y: 14. + y,
                };
                unsafe {
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point,
                            radiusX: 0.8,
                            radiusY: 0.8,
                        },
                        &self.colors[DIM as usize],
                    )
                }
            }
        }
        self.end()
    }
    pub fn panel(
        &mut self,
        v: &View,
        page: Page,
        week: usize,
        cache: bool,
        pause: bool,
        loading: bool,
    ) -> WinResult<()> {
        let (w, h) = dims(page);
        self.begin();
        self.rect(0, 0, w, h, 12, BG);
        self.stroke(0, 0, w, h, 12, EDGE);
        let foot = h - Y - 28;
        match page {
            Page::Quick => {
                let title = if loading {
                    "正在读取"
                } else if pause {
                    "采集已暂停"
                } else if v.stale() {
                    "今日 · 部分滞后"
                } else {
                    "今日用量"
                };
                self.head(
                    w,
                    title,
                    false,
                    Some((
                        if cache {
                            "含缓存总量"
                        } else {
                            "仅非缓存"
                        },
                        Action::Cache,
                    )),
                );
                let u = v.total(0);
                self.text(
                    X,
                    46,
                    w - X * 2,
                    32,
                    26,
                    INK,
                    true,
                    Left,
                    &grouped(u.total(cache)),
                );
                let col = (w - 2 * X - 16) as f32 / 3.;
                for (i, (name, value, color)) in [
                    ("新鲜输入", u.fresh, TEAL),
                    ("缓存命中", u.read, MUTED),
                    ("输出", u.out, BLUE),
                ]
                .into_iter()
                .enumerate()
                {
                    let x = X as f32 + i as f32 * (col + 8.);
                    if i > 0 {
                        self.rect(x.round() as i32 - 4, 88, 1, 36, 0, RULE)
                    }
                    self.label(x, 86., col, 16., 11, DIM, false, Left, name);
                    self.label(x, 106., col, 20., 14, color, true, Left, &compact(value));
                }
                self.line(134, w);
                if !loading && v.period[0].iter().all(|s| s.count == 0) {
                    let detected = v.status.iter().any(|s| s == "已检测");
                    self.text(
                        X,
                        146,
                        w - X * 2,
                        24,
                        12,
                        INK,
                        true,
                        Center,
                        if detected {
                            "今天还没有用量记录"
                        } else {
                            "尚未发现可读取的用量记录"
                        },
                    );
                    self.text(
                        X,
                        170,
                        w - X * 2,
                        20,
                        11,
                        DIM,
                        false,
                        Center,
                        "支持的工具写入本地记录后会自动更新",
                    );
                    self.button(
                        X + 48,
                        198,
                        128,
                        28,
                        "查看数据来源  ›",
                        false,
                        Action::Show(Page::Coverage(0)),
                    );
                } else {
                    for (k, &i) in v.order(0, cache).iter().take(3).enumerate() {
                        self.entry(w, 138 + 32 * k as i32, i, &v.period[0][i], cache)
                    }
                }
                self.line(237, w);
                self.button(X, foot, 52, 28, "仅托盘", false, Action::Hide);
                self.button(
                    X + 56,
                    foot,
                    40,
                    28,
                    if pause { "继续" } else { "暂停" },
                    false,
                    Action::Pause,
                );
                self.button(
                    w - X - 88,
                    foot,
                    88,
                    28,
                    "全部工具  ›",
                    true,
                    Action::Show(Page::All(0)),
                );
            }
            Page::All(p) => {
                self.head(
                    w,
                    "用量明细",
                    true,
                    Some(("覆盖与对账", Action::Show(Page::Coverage(0)))),
                );
                self.tabs(week, cache);
                self.text(
                    X,
                    80,
                    CW,
                    24,
                    17,
                    INK,
                    true,
                    Left,
                    &format!("{} Tokens", grouped(v.total(week).total(cache))),
                );
                self.line(112, w);
                for (k, &i) in v.order(week, cache).iter().skip(p * 5).take(5).enumerate() {
                    self.entry(w, 116 + 32 * k as i32, i, &v.period[week][i], cache)
                }
                self.line(279, w);
                self.text(
                    X,
                    foot,
                    180,
                    28,
                    11,
                    DIM,
                    false,
                    Left,
                    "—   本期没有可确认记录",
                );
                self.pager(
                    foot,
                    p,
                    v.tools().len().div_ceil(5),
                    Page::All(p.saturating_sub(1)),
                    Page::All(p + 1),
                );
            }
            Page::Tool(i, p) => {
                let t = &v.period[week][i];
                self.head(
                    w,
                    if i == 1 {
                        "可可 · ACP 实际用量"
                    } else {
                        NAMES[i]
                    },
                    true,
                    None,
                );
                self.tabs(week, cache);
                let show = |n| {
                    if t.count == 0 {
                        "—".into()
                    } else {
                        grouped(n)
                    }
                };
                let total = if t.count == 0 {
                    "本期未收到用量".into()
                } else {
                    format!("{} Tokens", grouped(t.u.total(cache)))
                };
                self.text(X, 80, CW, 24, 17, INK, true, Left, &total);
                self.kv(112, "新鲜输入", &show(t.u.fresh), TEAL);
                let rate = if t.count == 0 || i == 8 {
                    "—".into()
                } else {
                    format!("{}  ·  {}", grouped(t.u.read), t.u.rate())
                };
                self.kv(136, "缓存命中", &rate, MUTED);
                self.kv(160, "输出", &show(t.u.out), BLUE);
                if i == 6 {
                    self.kv(184, "其中思考", &show(t.u.think), MUTED)
                } else if matches!(i, 1 | 2 | 8 | N) {
                    self.kv(184, "缓存写入", "—", MUTED)
                } else {
                    self.kv(184, "缓存写入", &show(t.u.writes), MUTED)
                }
                self.line(216, w);
                let max = 3 + t.models.len().saturating_sub(1) / 4;
                let p = p.min(max - 1);
                let price = t
                    .estimate
                    .map(|c| format!("预估 USD {c:.4}"))
                    .unwrap_or_else(|| "未定价".into());
                if p == 0 {
                    if i == 1 {
                        self.kv(224, "模型调用", &format!("{} 次", t.count), INK);
                        self.kv(248, "其中汇总补缺", &format!("{} 次", t.checks), MUTED);
                    } else {
                        self.kv(224, "用量记录", &format!("{} 条", t.count), INK);
                        self.kv(248, "费用", &price, MUTED);
                    }
                    self.kv(272, "统计来源", SOURCES[i], MUTED);
                    self.kv(296, "最近记录", &date(t.last, "%m-%d %H:%M:%S"), MUTED);
                    if i == 1 {
                        self.wide_button(328, "Bridge 主调用与预检对账", Action::Show(Page::Bridge))
                    } else {
                        self.text(
                            X,
                            328,
                            CW,
                            32,
                            11,
                            DIM,
                            false,
                            Left,
                            if i == 8 {
                                "会话缺时间时按最后回复估算日期"
                            } else {
                                &v.status[i]
                            },
                        )
                    }
                } else if p + 1 == max {
                    for k in 0..7 {
                        let key = date(start(k + 1), "%m-%d");
                        let val = v.period[1][i]
                            .days
                            .get(&key)
                            .map(|u| grouped(u.total(cache)))
                            .unwrap_or_else(|| "—".into());
                        let y = 220 + k as i32 * 20;
                        self.text(X, y, 100, 20, 12, DIM, false, Left, &key);
                        self.text(X + 104, y, CW - 104, 20, 12, TEAL, true, Right, &val);
                    }
                } else {
                    let mut list: Vec<_> = t.models.iter().collect();
                    list.sort_by_key(|(_, u)| std::cmp::Reverse(u.total(cache)));
                    for (k, (m, u)) in list.iter().skip((p - 1) * 4).take(4).enumerate() {
                        let y = 224 + 28 * k as i32;
                        self.text(X, y, 208, 28, 12, DIM, false, Left, &short(m, 29));
                        self.text(
                            R - 80,
                            y,
                            80,
                            28,
                            12,
                            TEAL,
                            true,
                            Right,
                            &compact(u.total(cache)),
                        )
                    }
                    if list.is_empty() {
                        self.text(
                            X,
                            224,
                            CW,
                            24,
                            12,
                            DIM,
                            false,
                            Left,
                            "本期暂无可确认的用量记录",
                        )
                    }
                    if i == 1 {
                        self.text(
                            X,
                            336,
                            CW,
                            24,
                            11,
                            DIM,
                            false,
                            Left,
                            &format!("费用  ·  {price}"),
                        )
                    }
                }
                self.segment(
                    X,
                    foot,
                    CW - 108,
                    28,
                    [
                        (
                            "按模型查看",
                            Action::Show(Page::Tool(i, 1)),
                            p > 0 && p + 1 < max,
                        ),
                        (
                            "逐日 · 7 天",
                            Action::Show(Page::Tool(i, max - 1)),
                            p + 1 == max,
                        ),
                    ],
                );
                self.pager(
                    foot,
                    p,
                    max,
                    Page::Tool(i, p.saturating_sub(1)),
                    Page::Tool(i, p + 1),
                );
            }
            Page::Bridge => {
                let b = &v.bridge[week];
                self.head(w, "可可 · Bridge 对账", true, None);
                self.tabs(week, cache);
                self.kv(
                    80,
                    "主调用事件",
                    &format!(
                        "{} 次    {}",
                        b.count - b.checks,
                        grouped(b.u.total(cache) - b.aux.total(cache))
                    ),
                    INK,
                );
                self.kv(
                    112,
                    "辅助预检事件",
                    &format!("{} 次    {}", b.checks, grouped(b.aux.total(cache))),
                    TEAL,
                );
                self.line(144, w);
                self.kv(152, "新鲜输入", &grouped(b.u.fresh), TEAL);
                self.kv(176, "缓存命中", &grouped(b.u.read), MUTED);
                self.kv(200, "输出", &grouped(b.u.out), BLUE);
                self.kv(224, "其中思考", &grouped(b.u.think), MUTED);
                self.kv(248, "最早记录", &date(b.first, "%m-%d %H:%M"), MUTED);
                self.line(280, w);
                self.text(
                    X,
                    288,
                    CW,
                    24,
                    12,
                    TEAL,
                    true,
                    Left,
                    "这里只做核对，不再加到总量。",
                );
                self.text(
                    X,
                    312,
                    CW,
                    24,
                    11,
                    DIM,
                    false,
                    Left,
                    "一次事件可触发多次模型调用，原库会轮转。",
                );
                self.wide_button(foot - 4, "返回实际 ACP 用量", Action::Back);
            }
            Page::Coverage(p) => {
                self.head(w, "数据覆盖与对账", true, None);
                let a = &v.audit;
                if p == 0 {
                    for (idx, i) in v.tools().into_iter().enumerate() {
                        let y = 46 + idx as i32 * 24;
                        let action = Action::Show(Page::Tool(i, 0));
                        if self.hover == Some(action) {
                            self.rect(X, y, CW, 24, 6, HOVER)
                        }
                        self.text(X, y, 132, 24, 12, INK, false, Left, NAMES[i]);
                        let status = if v.status[i] != "已检测" {
                            v.status[i].clone()
                        } else if v.period[1][i].count == 0 {
                            "近 7 天无记录".into()
                        } else {
                            format!(
                                "{}  ·  {}",
                                if i == 9 {
                                    "汇总"
                                } else if (i == 2 && a.fallback > 0)
                                    || (i == 1 && a.acp_fallback > 0)
                                {
                                    "混合"
                                } else {
                                    "原生"
                                },
                                date(v.period[1][i].last, "%m-%d %H:%M")
                            )
                        };
                        self.text(
                            X + 136,
                            y,
                            CW - 136,
                            24,
                            11,
                            if status.contains("重试") { INK } else { DIM },
                            false,
                            Right,
                            &status,
                        );
                        self.hit(X, y, CW, 24, action);
                    }
                } else if p == 1 {
                    self.kv(46, "近 7 天 CC 记录", "Antigravity 去重", TEAL);
                    for (k, (label, n)) in [
                        ("隔离 ACP", a.excluded),
                        ("原生优先", a.matched),
                        ("汇总补缺", a.fallback),
                        ("归属待核对", a.unknown),
                        ("隔离 DSH 文件", a.dsh_bridge),
                        ("ACP 补缺", a.acp_fallback),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.kv(78 + k as i32 * 28, label, &n.to_string(), INK)
                    }
                    if v.has_bridge {
                        self.kv(246, "可可库最早", &date(a.retained, "%m-%d %H:%M"), DIM)
                    }
                    self.kv(274, "本地开始记录", &date(v.born, "%m-%d %H:%M"), DIM);
                } else {
                    for (k, s) in [
                        "待核实的入口",
                        "Cursor 原生、Copilot、MiniMax、Ollama",
                        "ChatGPT、Claude 桌面、Grok",
                        "Comfy 工作流、WSL 独立环境",
                        "缺少可靠用量的入口不计入合计。",
                        "数据保留",
                        "本地保留最近 7 个自然日的计数。",
                        "原库缺失的历史不会自动补齐。",
                        "ZCode 汇总依赖 CC Switch 同步。",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.text(
                            X,
                            46 + k as i32 * 28,
                            CW,
                            24,
                            12,
                            if k == 0 || k == 5 { TEAL } else { DIM },
                            false,
                            Left,
                            s,
                        )
                    }
                }
                self.line(foot - 8, w);
                self.text(
                    X,
                    foot,
                    180,
                    28,
                    11,
                    DIM,
                    false,
                    Left,
                    &format!(
                        "{}  ·  {}",
                        if v.saved {
                            "本地只读采集"
                        } else {
                            "保存失败"
                        },
                        date(v.last_sync, "%H:%M:%S")
                    ),
                );
                self.pager(
                    foot,
                    p,
                    3,
                    Page::Coverage(p.saturating_sub(1)),
                    Page::Coverage(p + 1),
                )
            }
            Page::Closed => {}
        }
        self.end()
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
pub fn px(v: i32, dpi: u32) -> i32 {
    (v * dpi as i32 + 48) / 96
}
pub fn dims(page: Page) -> (i32, i32) {
    match page {
        Page::Quick => (256, 288),
        Page::All(_) => (324, 330),
        Page::Tool(..) | Page::Bridge => (324, 410),
        Page::Coverage(_) => (324, 368),
        _ => (96, 28),
    }
}
pub fn short(s: &str, len: usize) -> String {
    if s.chars().count() > len {
        format!("{}…", s.chars().take(len - 1).collect::<String>())
    } else {
        s.into()
    }
}
pub fn compact(n: u64) -> String {
    let mut v = n as f64;
    let mut idx = 0;
    while v >= 999.5 && idx < 4 {
        v /= 1000.;
        idx += 1
    }
    if idx == 0 {
        return n.to_string();
    }
    let s = if v >= 100. {
        format!("{v:.0}")
    } else if v >= 10. {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    };
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    format!("{}{}", s, ["", "K", "M", "B", "T"][idx])
}
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut t = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            t.push(',')
        }
        t.push(ch)
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radius_pixels_and_dpi() {
        for dpi in [96, 120, 144, 192] {
            for theme in [true, false] {
                let mut c = Canvas::new(96, 28, dpi, theme).unwrap();
                for r in [0, 4, 8, 11, 14] {
                    c.capsule(&View::default(), false, false, false, false, r)
                        .unwrap();
                    assert_eq!(c.size.cx, px(96, dpi));
                    let data = c.pixels();
                    assert_eq!(data[3], if r == 0 { 255 } else { 0 });
                    assert_eq!(data[c.size.cx as usize * 2 + 3], 255);
                    assert_eq!(data[data.len() - 1], data[3]);
                }
            }
        }
    }
    #[test]
    fn controls_fit_and_are_disjoint() {
        let mut v = View::default();
        v.has_bridge = true;
        v.period[0][1].count = 1;
        for page in [
            Page::Quick,
            Page::All(0),
            Page::Tool(1, 0),
            Page::Tool(1, 1),
            Page::Tool(1, 2),
            Page::Bridge,
            Page::Coverage(0),
            Page::Coverage(1),
            Page::Coverage(2),
        ] {
            let (w, h) = dims(page);
            let mut c = Canvas::new(w, h, 96, true).unwrap();
            for cache in [false, true] {
                c.panel(&v, page, 0, cache, false, false).unwrap();
                for (k, a) in c.hits.iter().enumerate() {
                    assert!(
                        a.0 >= X && a.0 + a.2 <= w - X && a.1 >= Y && a.1 + a.3 <= h - Y,
                        "{page:?} {a:?}"
                    );
                    for b in &c.hits[..k] {
                        assert!(
                            a.0 + a.2 <= b.0
                                || b.0 + b.2 <= a.0
                                || a.1 + a.3 <= b.1
                                || b.1 + b.3 <= a.1,
                            "{page:?} {a:?} {b:?}"
                        );
                    }
                }
                if page == Page::Tool(1, 0) {
                    assert!(c.hits.iter().any(|r| r.0 == X
                        && r.2 == CW
                        && r.3 == 32
                        && r.4 == Action::Show(Page::Bridge)));
                }
            }
        }
    }
}
