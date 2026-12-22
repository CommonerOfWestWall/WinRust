//! The window: drawing primitives (GDI+ shapes, GDI text), dialogs, clicks and the message loop handler. The page itself, a
//! small desktop whose parts are the components, is in `ui/desk.rs`; where its parts stand is in `ui/layout.rs`.
use crate::*;

mod desk;
mod layout;
use layout::*;

/// The installer window's accent, Rust's own colour. It shadows the crate's lime one, which the update windows keep.
const ACCENT: u32 = rgb(206, 66, 43);

// ---------- drawing ----------
//
// One back buffer per paint: GDI+ for the anti-aliased shapes, then GDI (ClearType) for text on top.

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// COLORREF (0x00BBGGRR) + alpha -> GDI+ ARGB.
pub(crate) const fn argb(c: u32, a: u8) -> u32 {
    (a as u32) << 24 | (c & 255) << 16 | (c >> 8 & 255) << 8 | (c >> 16 & 255)
}

pub(crate) fn lerp(a: u32, b: u32, t: f32) -> u32 {
    let m = |sh: u32| (((a >> sh & 255) as f32) * (1.0 - t) + ((b >> sh & 255) as f32) * t) as u32;
    m(0) | m(8) << 8 | m(16) << 16
}

pub(crate) type Box4 = [f32; 4]; // left, top, right, bottom in logical px

pub(crate) struct Ui {
    dc: HDC,
    g: *mut GpGraphics,
    s: f32,
}
impl Ui {
    fn px(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }
    unsafe fn shape(&self, b: Box4, rad: f32, color: u32) {
        let (s, mut path) = (self.s, null_mut::<GpPath>());
        let (x, y, w, h) = (b[0] * s, b[1] * s, (b[2] - b[0]) * s, (b[3] - b[1]) * s);
        let d = (rad * 2.0 * s).min(h).min(w).max(0.01);
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        let mut br = null_mut::<GpSolidFill>();
        GdipCreateSolidFill(color, &mut br);
        GdipFillPath(self.g, br as *mut GpBrush, path);
        GdipDeleteBrush(br as *mut GpBrush);
        GdipDeletePath(path);
    }
    /// Rounded box with a 1 px outline (`line` == `fill` for none).
    unsafe fn round(&self, b: Box4, rad: f32, fill: u32, line: u32) {
        if line != fill {
            self.shape(b, rad, argb(line, 255));
            let i = 1.0 / self.s;
            self.shape([b[0] + i, b[1] + i, b[2] - i, b[3] - i], rad - i, argb(fill, 255));
        } else {
            self.shape(b, rad, argb(fill, 255));
        }
    }
    /// A box filled from its top left to its bottom right corner.
    unsafe fn gradient(&self, b: Box4, from: u32, to: u32) {
        let r = RectF { X: b[0] * self.s, Y: b[1] * self.s, Width: (b[2] - b[0]) * self.s, Height: (b[3] - b[1]) * self.s };
        let mut br = null_mut::<GpLineGradient>();
        GdipCreateLineBrushFromRect(&r, argb(from, 255), argb(to, 255), LinearGradientModeForwardDiagonal, WrapModeTileFlipXY, &mut br);
        GdipFillRectangle(self.g, br as *mut GpBrush, r.X, r.Y, r.Width, r.Height);
        GdipDeleteBrush(br as *mut GpBrush);
    }
    unsafe fn polygon(&self, pts: &[(f32, f32)], color: u32) {
        let p = self.points(pts);
        let mut br = null_mut::<GpSolidFill>();
        GdipCreateSolidFill(color, &mut br);
        GdipFillPolygon(self.g, br as *mut GpBrush, p.as_ptr(), p.len() as i32, FillModeAlternate);
        GdipDeleteBrush(br as *mut GpBrush);
    }
    unsafe fn polyline(&self, pts: &[(f32, f32)], width: f32, color: u32) {
        let p = self.points(pts);
        let mut pen = null_mut::<GpPen>();
        GdipCreatePen1(color, width * self.s, UnitPixel, &mut pen);
        GdipDrawLines(self.g, pen, p.as_ptr(), p.len() as i32);
        GdipDeletePen(pen);
    }
    fn points(&self, pts: &[(f32, f32)]) -> Vec<PointF> {
        pts.iter().map(|&(x, y)| PointF { X: x * self.s, Y: y * self.s }).collect()
    }
    unsafe fn font(&self, size: f32, weight: i32, face: &str) -> HFONT {
        CreateFontW(-self.px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr())
    }
    unsafe fn text_in(&self, s: &str, b: Box4, size: f32, weight: i32, color: u32, flags: u32, face: &str) {
        let f = self.font(size, weight, face);
        let of = SelectObject(self.dc, f);
        SetTextColor(self.dc, color);
        SetBkMode(self.dc, TRANSPARENT as i32);
        let mut r = RECT { left: self.px(b[0]), top: self.px(b[1]), right: self.px(b[2]), bottom: self.px(b[3]) };
        DrawTextW(self.dc, wide(s).as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        SelectObject(self.dc, of);
        DeleteObject(f);
    }
    unsafe fn text(&self, s: &str, b: Box4, size: f32, weight: i32, color: u32, flags: u32) {
        self.text_in(s, b, size, weight, color, flags, winrust_common::style::sans_face());
    }
    /// Width of a single line of text, logical px.
    unsafe fn width(&self, s: &str, size: f32, weight: i32) -> f32 {
        let f = self.font(size, weight, winrust_common::style::sans_face());
        let of = SelectObject(self.dc, f);
        let mut r: RECT = zeroed();
        DrawTextW(self.dc, wide(s).as_ptr(), -1, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(self.dc, of);
        DeleteObject(f);
        r.right as f32 / self.s
    }
}

// layout, logical px: the desktop (layout.rs), under it a footer with the links on the left and the buttons on the right.
pub(crate) const WIN_W: f32 = DESK_W;
pub(crate) const WIN_H: f32 = DESK_H + 70.0;
const PAD: f32 = 20.0;
const UP_T: f32 = DESK_H + 12.0; // the footer's upper line: version, "new version"
const LINK_T: f32 = DESK_H + 36.0; // the lower one: links
const LINK_H: f32 = 22.0;
pub(crate) const BTN_H: f32 = 38.0;
const BTN_Y: f32 = DESK_H + 16.0;
pub(crate) const BTN_W: f32 = 150.0;
const PRIMARY_W: f32 = 200.0; // "Nothing selected" is long in some languages

// clickable things
pub(crate) const ID_MAIN: usize = 0; // the primary button of the page
pub(crate) const ID_ROLLBACK: usize = 1;
pub(crate) const ID_OK: usize = 2;
pub(crate) const ID_CANCEL: usize = 3;
pub(crate) const ID_SWITCH: usize = 4;
pub(crate) const ID_GEAR: usize = 5;
pub(crate) const ID_LANG: usize = 6;
pub(crate) const ID_UPDATE: usize = 9; // "update available" link in the footer
const ID_BACK: usize = 10;
const ID_TRY: usize = 13; // "try without installing" on the first page, nothing installed yet
const ID_UPD_PAGE: usize = 15; // "Update" picks among the installed components (#539)
const ID_SHORTCUTS: usize = 16; // opens rust-shortcuts.exe when installed
const ID_DEFAULT_APPS: usize = 17; // done page: opens Default apps for WinRust Notepad
pub(crate) const ID_CHECK: usize = 100; // + plugin index: the whole window toggles it
pub(crate) const STARTING: usize = usize::MAX - 1; // JOB before apply() picks its first step

pub(crate) const HEAD: u32 = rgb(13, 27, 42); // footer and title bar
const ON_ACCENT: u32 = rgb(255, 255, 255); // text and ticks on the accent colour

thread_local! {
    static PAGE: Cell<u8> = const { Cell::new(0) }; // 0 choosing, 2 working, 3 done
    static REMOVING_ALL: Cell<bool> = const { Cell::new(false) }; // the job is "remove WinRust"
    static UPD_ONLY: Cell<bool> = const { Cell::new(false) }; // the desktop picks components to update, nothing is added or removed (#539)
}
/// Ticks of the "update selected" mode, apart from SELECTED: leaving the mode keeps the install / remove choice as it was.
static PICK: [std::sync::atomic::AtomicBool; PLUGINS.len()] = [const { std::sync::atomic::AtomicBool::new(false) }; PLUGINS.len()];

/// What "update selected" can refresh: installed components whose files differ from this installer, not the extras (debloat and purge would run again).
fn open_update_page() {
    UPD_ONLY.set(true);
    updatable().for_each(|i| PICK[i].store(STALE[i].load(Relaxed), Relaxed));
    MSG.lock().unwrap().0.clear();
    PAGE.set(0);
    HOVER.set(None);
}

fn updatable() -> impl Iterator<Item = usize> {
    ready().filter(|&i| INSTALLED[i].load(Relaxed))
}

/// Whether an installed component differs from the copy this installer carries: what the Update page offers (#1411).
fn any_stale() -> bool {
    updatable().any(|i| STALE[i].load(Relaxed))
}

/// The picked components, in install order: only those that are really outdated.
fn picked() -> Vec<usize> {
    updatable().filter(|&i| STALE[i].load(Relaxed) && PICK[i].load(Relaxed)).collect()
}
/// What the last job did, (plugin, install?, error) in order: the done page lists it.
pub(crate) static RESULTS: Mutex<Vec<(usize, bool, Option<String>)>> = Mutex::new(Vec::new());

/// Installable components, in install order (topbar comes before rust-explorer, which needs it).
pub(crate) fn ready() -> impl Iterator<Item = usize> {
    (0..PLUGINS.len()).filter(|&i| PLUGINS[i].actions.is_some() && PLUGINS[i].bulk)
}

/// On request only (command line `install debloat` or its box here), never part of "install everything".
pub(crate) fn extras() -> impl Iterator<Item = usize> {
    (0..PLUGINS.len()).filter(|&i| PLUGINS[i].actions.is_some() && !PLUGINS[i].bulk)
}

/// Every component the window can install, in install order: the components, then the extras.
pub(crate) fn rows() -> impl Iterator<Item = usize> {
    ready().chain(extras())
}

/// What the button would do now: (to remove, to install).
pub(crate) fn diff() -> (Vec<usize>, Vec<usize>) {
    plan(&rows().collect::<Vec<_>>(), |i| INSTALLED[i].load(Relaxed), |i| SELECTED[i].load(Relaxed))
}

/// The desktop starts as the system is, so a click there is a change the user makes. Only on a system without WinRust the
/// tools that replace nothing are picked already.
pub(crate) fn reset_selection() {
    UPD_ONLY.set(false);
    PICK.iter().for_each(|p| p.store(false, Relaxed));
    let fresh = !rows().any(|i| INSTALLED[i].load(Relaxed));
    for i in rows() {
        SELECTED[i].store(preselected(PLUGINS[i].name, INSTALLED[i].load(Relaxed), fresh), Relaxed);
    }
}

/// The running job's steps, (plugin, install?) in order: the progress page reads it.
pub(crate) static STEPS: Mutex<Vec<(usize, bool)>> = Mutex::new(Vec::new());

fn primary_box() -> Box4 {
    [WIN_W - PAD - PRIMARY_W, BTN_Y, WIN_W - PAD, BTN_Y + BTN_H]
}

fn back_box() -> Box4 {
    let p = primary_box();
    [p[0] - 10.0 - BTN_W, p[1], p[0] - 10.0, p[3]]
}

/// The language drop-down left of the buttons.
fn lang_box() -> Box4 {
    let b = back_box();
    [b[0] - 10.0 - 134.0, BTN_Y + 4.0, b[0] - 10.0, BTN_Y + BTN_H - 4.0]
}

/// "Remove WinRust": plain red text at the bottom left.
fn rollback_box() -> Box4 {
    [PAD, LINK_T, PAD + 180.0, LINK_T + LINK_H]
}

fn shortcuts_box() -> Box4 {
    [PAD + 190.0, LINK_T, PAD + 340.0, LINK_T + LINK_H]
}

/// The only link of its page: "Try for 15 minutes" while nothing is installed, "WinRust Notepad as default…" when done.
fn wide_link_box() -> Box4 {
    [PAD, LINK_T, lang_box()[0] - 10.0, LINK_T + LINK_H]
}

/// "New version v0.6.0" after the version.
fn update_box() -> Box4 {
    [PAD + 130.0, UP_T, lang_box()[0] - 10.0, UP_T + LINK_H]
}

thread_local! { static SHOW_DEFAULT: Cell<Option<bool>> = const { Cell::new(None) }; } // computed once per job

/// After installing wintools, when the signed-in user's .txt still opens with another program: Windows lets only the user
/// pick the default, so the done page links to Settings > Default apps > WinRust Notepad, where one click sets it.
fn show_default_link() -> bool {
    SHOW_DEFAULT.with(|c| {
        c.get().unwrap_or_else(|| {
            let installed = RESULTS.lock().unwrap().iter().any(|(i, install, err)| *install && err.is_none() && PLUGINS[*i].name == "wintools");
            let v = installed && !text_default_is_ours();
            c.set(Some(v));
            v
        })
    })
}

/// The user's handler for .txt is WinRust Notepad (UserChoiceLatest on newer Windows 11, else UserChoice).
fn text_default_is_ours() -> bool {
    let base = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.txt";
    let choice = reg_str(&format!(r"{base}\UserChoiceLatest\ProgId"), "ProgId").or_else(|| reg_str(&format!(r"{base}\UserChoice"), "ProgId"));
    choice.is_some_and(|p| p.eq_ignore_ascii_case("WinRustText"))
}

/// On/off switch inside the settings panel's first row.
pub(crate) fn switch_box(w: f32) -> Box4 {
    let (d, _, _) = settings_boxes(w);
    let mid = d[1] + 72.0 + 32.0;
    [d[2] - 24.0 - 16.0 - 40.0, mid - 12.0, d[2] - 24.0 - 16.0, mid + 12.0]
}

const LANG_ITEM_H: f32 = 26.0; // one item of the open list
const LANG_LIST: &str = "WinRustLangList";

/// Dialog panel and its (cancel, ok) buttons. Grows with the text: warnings must not end in "...".
pub(crate) fn dialog_boxes(w: f32) -> (Box4, Box4, Box4) {
    // shortcut: lines are estimated from the length (wide scripts count double); measure the text if it still gets cut
    let lines: usize = DIALOG.with_borrow(|d| d.as_ref().map_or(0, |d| d.text.lines().map(|l| l.chars().map(|c| if c >= '\u{2E80}' { 2 } else { 1 }).sum::<usize>().div_ceil(82).max(1)).sum()));
    panel_boxes(w, (lines as f32 * 17.5 + 150.0).clamp(240.0, WIN_H - 16.0))
}

/// The settings panel (one switch) and its (unused, done) buttons: a dialog's, shorter.
fn settings_boxes(w: f32) -> (Box4, Box4, Box4) {
    panel_boxes(w, 210.0)
}

fn panel_boxes(w: f32, dh: f32) -> (Box4, Box4, Box4) {
    let dw = 640.0;
    let (l, t) = ((w - dw) / 2.0, (WIN_H - dh) / 2.0);
    let (bt, r) = (t + dh - 20.0 - BTN_H, l + dw - 20.0);
    ([l, t, l + dw, t + dh], [r - BTN_W - 8.0 - BTN_W, bt, r - BTN_W - 8.0, bt + BTN_H], [r - BTN_W, bt, r, bt + BTN_H])
}

/// Pixels per logical px: the screen's DPI, shrunk so the whole window fits the work area (small screens, big DPI).
pub(crate) fn scale() -> f32 {
    unsafe {
        let dc = GetDC(null_mut());
        let mut s = GetDeviceCaps(dc, LOGPIXELSX as i32) as f32 / 96.0;
        ReleaseDC(null_mut(), dc);
        let mut wa: RECT = zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut _ as *mut _, 0) != 0 {
            let frame = GetSystemMetrics(SM_CYCAPTION) + 2 * GetSystemMetrics(SM_CYFIXEDFRAME) + 8;
            s = s.min(((wa.bottom - wa.top - frame) as f32 / WIN_H).min((wa.right - wa.left - 8) as f32 / WIN_W).max(0.5));
        }
        s
    }
}

/// A button: `kind` 0 = primary (accent), 1 = secondary (outlined), 2 = danger (red), 3 = disabled.
pub(crate) unsafe fn button(ui: &Ui, b: Box4, label: &str, kind: u8, hot: bool) {
    let (fill, line, fg, wt) = match kind {
        0 => (ACCENT, ACCENT, ON_ACCENT, 700),
        1 => (rgb(38, 46, 56), rgb(110, 124, 140), TEXT, 600),
        2 => (BAD, BAD, rgb(255, 255, 255), 700),
        _ => (rgb(52, 52, 52), rgb(52, 52, 52), lerp(DIM, BG, 0.3), 600),
    };
    let (fill, line) = if hot && kind != 3 { (lerp(fill, rgb(255, 255, 255), 0.12), lerp(line, rgb(255, 255, 255), 0.2)) } else { (fill, line) };
    ui.round(b, 4.0, fill, line);
    ui.text(label, b, 13.5, wt, fg, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}

/// The on/off switch of the settings panel.
unsafe fn switch(ui: &Ui, b: Box4, on: bool, dim: bool) {
    let track = if on { ACCENT } else { rgb(72, 72, 74) };
    let track = if dim { lerp(track, PANEL, 0.5) } else { track };
    let h = b[3] - b[1];
    ui.round(b, h / 2.0, track, track);
    let k = h - 4.0;
    let x = if on { b[2] - 2.0 - k } else { b[0] + 2.0 };
    ui.round([x, b[1] + 2.0, x + k, b[3] - 2.0], k / 2.0, rgb(255, 255, 255), rgb(255, 255, 255));
}

/// The colour of a component's picture.
fn tile_color(name: &str) -> u32 {
    match name {
        "rust-search" => rgb(10, 132, 255),
        "rtaskmgr-win32" => rgb(48, 209, 88),
        "topbar" => rgb(94, 92, 230),
        "rust-explorer" | "rust-explorer-app" => rgb(255, 159, 10),
        "wiztree" => rgb(191, 90, 242),
        "photoview" => rgb(255, 55, 95),
        "rust-shortcuts" => rgb(50, 173, 230),
        "wintools" => rgb(48, 176, 199),
        "debloat" => rgb(100, 210, 255),
        "purge" => rgb(255, 69, 58),
        _ => rgb(142, 142, 147),
    }
}

fn names(v: &[usize]) -> String {
    v.iter().map(|&i| PLUGINS[i].title.get()).collect::<Vec<_>>().join(", ")
}

pub(crate) unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, cw, ch);
    let ob = SelectObject(mem, bmp);
    let s = scale();
    let bgb = CreateSolidBrush(BG);
    FillRect(mem, &rc, bgb);
    DeleteObject(bgb);
    let mut g = null_mut::<GpGraphics>();
    GdipCreateFromHDC(mem, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let ui = Ui { dc: mem, g, s };
    let w = cw as f32 / s;
    let hover = HOVER.get();
    let hot = |id: usize| hover == Some(id);
    desk::paint(&ui, hover);

    // confirmation dialog over the dimmed window
    let dialog = DIALOG.with_borrow(|d| d.as_ref().map(|d| (d.title.clone(), d.text.clone(), d.ok.clone(), d.danger)));
    if let Some((title, text, ok_label, danger)) = dialog {
        ui.shape([0.0, 0.0, w, WIN_H + 1.0], 0.0, argb(0, 160));
        let (d, cancel, okb) = dialog_boxes(w);
        ui.round(d, 4.0, PANEL, BORDER);
        ui.shape([d[0], d[1], d[2], d[1] + 3.0], 0.0, argb(if danger { BAD } else { ACCENT }, 255));
        // the red of a danger is close to the accent: a warning sign tells them apart
        let tl = if danger { d[0] + 54.0 } else { d[0] + 24.0 };
        if danger {
            ui.text_in("\u{E7BA}", [d[0] + 24.0, d[1] + 22.0, tl, d[1] + 50.0], 20.0, 400, rgb(255, 204, 0), DT_LEFT | DT_VCENTER | DT_SINGLELINE, winrust_common::style::icon_face());
        }
        ui.text(&title, [tl, d[1] + 22.0, d[2] - 24.0, d[1] + 50.0], 16.0, 600, TEXT, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        ui.text(&text, [d[0] + 24.0, d[1] + 60.0, d[2] - 24.0, cancel[1] - 14.0], 12.5, 400, DIM, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS);
        button(&ui, cancel, t!("Отмена", "Cancel", ja: "キャンセル", pt: "Cancelar", zh: "取消", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", uk: "Скасувати"), 1, hot(ID_CANCEL));
        button(&ui, okb, &ok_label, if danger { 2 } else { 0 }, hot(ID_OK));
    }

    // settings panel of a plugin (topbar: the OneDrive icon)
    if let Some(i) = SETTINGS.get() {
        ui.shape([0.0, 0.0, w, WIN_H + 1.0], 0.0, argb(0, 160));
        let (d, _, closeb) = settings_boxes(w);
        ui.round(d, 4.0, PANEL, BORDER);
        ui.shape([d[0], d[1], d[2], d[1] + 3.0], 0.0, argb(ACCENT, 255));
        ui.text(&tf!("Настройки: {}", "{} settings", ja: "{} の設定", pt: "Configurações de {}", zh: "{} 设置", es: "Configuración de {}", de: "{}-Einstellungen", fr: "Paramètres de {}", tr: "{} ayarları", tw: "{} 設定", uk: "Налаштування: {}", PLUGINS[i].title.get()), [d[0] + 24.0, d[1] + 22.0, d[2] - 24.0, d[1] + 50.0], 16.0, 600, TEXT, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        let group = [d[0] + 24.0, d[1] + 72.0, d[2] - 24.0, d[1] + 72.0 + 64.0];
        let inner = rgb(56, 56, 56);
        ui.round(group, 3.0, inner, inner);
        let (sw, t) = (switch_box(w), group[1]);
        ui.text(t!("Скрыть значок OneDrive", "Hide the OneDrive icon", ja: "OneDrive アイコンを隠す", pt: "Ocultar o ícone do OneDrive", zh: "隐藏 OneDrive 图标", es: "Ocultar el ícono de OneDrive", de: "OneDrive-Symbol ausblenden", fr: "Masquer l’icône OneDrive", tr: "OneDrive simgesini gizle", tw: "隱藏 OneDrive 圖示", uk: "Приховати значок OneDrive"), [group[0] + 16.0, t + 12.0, sw[0] - 12.0, t + 32.0], 14.0, 500, TEXT, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        ui.text(t!("Синхронизация продолжает работать", "Sync keeps working", ja: "同期は引き続き動作します", pt: "A sincronização continua funcionando", zh: "同步功能仍可正常使用", es: "La sincronización sigue funcionando", de: "Die Synchronisierung läuft weiter", fr: "La synchronisation continue de fonctionner", tr: "Eşitleme çalışmaya devam eder", tw: "同步處理功能仍可正常運作", uk: "Синхронізація продовжує працювати"), [group[0] + 16.0, t + 32.0, sw[0] - 12.0, t + 52.0], 12.0, 400, DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        switch(&ui, sw, od_hidden(), false);
        button(&ui, closeb, t!("Готово", "Done", ja: "完了", pt: "Concluído", zh: "完成", es: "Listo", de: "Fertig", fr: "Terminé", tr: "Tamamlandı", tw: "完成", uk: "Готово"), 0, hot(ID_CANCEL));
    }

    GdipDeleteGraphics(g);
    BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, ob);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

// ---------- window ----------

/// What a confirmed dialog runs.
#[derive(Clone, Copy)]
pub(crate) enum Act {
    InstallAll,
    Rollback,
    UpdatePicked,
}
pub(crate) struct Dialog {
    title: String,
    text: String,
    ok: String,
    danger: bool,
    act: Act,
}
thread_local! { pub(crate) static DIALOG: std::cell::RefCell<Option<Dialog>> = const { std::cell::RefCell::new(None) }; }

/// Clickable thing under the cursor (ID_*). While a panel is up only its buttons count; while a job runs nothing does.
pub(crate) unsafe fn hit(hwnd: HWND, lp: isize) -> Option<usize> {
    let (x, y) = ((lp & 0xFFFF) as i16 as f32, ((lp >> 16) & 0xFFFF) as i16 as f32);
    let mut rc: RECT = zeroed();
    let s = scale();
    GetClientRect(hwnd, &mut rc);
    let w = rc.right as f32 / s;
    let inside = |b: Box4| x >= b[0] * s && x <= b[2] * s && y >= b[1] * s && y <= b[3] * s;
    if SETTINGS.get().is_some() {
        let (_, _, closeb) = settings_boxes(w);
        return if inside(switch_box(w)) { Some(ID_SWITCH) } else if inside(closeb) { Some(ID_CANCEL) } else { None };
    }
    if DIALOG.with_borrow(|d| d.is_some()) {
        let (_, cancel, ok) = dialog_boxes(w);
        return if inside(ok) { Some(ID_OK) } else if inside(cancel) { Some(ID_CANCEL) } else { None };
    }
    if BUSY.load(Relaxed) {
        return None;
    }
    if inside(lang_box()) {
        return Some(ID_LANG);
    }
    if update::NEWER.lock().unwrap().is_some() && inside(update_box()) {
        return Some(ID_UPDATE);
    }
    let n_inst = rows().any(|i| INSTALLED[i].load(Relaxed));
    match PAGE.get() {
        0 => {
            let upd = UPD_ONLY.get();
            if !upd && inside(desk::gear_box()) {
                return Some(ID_GEAR);
            }
            if let Some(i) = desk::part_at(inside) {
                return (!upd || STALE[i].load(Relaxed)).then_some(ID_CHECK + i);
            }
            if !upd && n_inst && inside(rollback_box()) {
                return Some(ID_ROLLBACK);
            }
            if !upd && n_inst && winrust_common::shortcuts::tool_exe().is_some() && inside(shortcuts_box()) {
                return Some(ID_SHORTCUTS);
            }
            if !upd && !n_inst && inside(wide_link_box()) {
                return Some(ID_TRY);
            }
            if inside(back_box()) {
                return desk::secondary().map(|(id, _)| id);
            }
            (inside(primary_box()) && desk::primary().1 != 3).then_some(ID_MAIN)
        }
        3 => {
            // a failed component shows its own error when pointed at
            if let Some(i) = desk::part_at(inside) {
                return RESULTS.lock().unwrap().iter().any(|r| r.0 == i && r.2.is_some()).then_some(ID_CHECK + i);
            }
            if show_default_link() && inside(wide_link_box()) {
                return Some(ID_DEFAULT_APPS);
            }
            if inside(back_box()) {
                return Some(ID_BACK);
            }
            inside(primary_box()).then_some(ID_MAIN)
        }
        _ => None,
    }
}

/// Runs `job` off the UI thread; its Ok/Err text becomes the status line and the done page follows. `which` = plugin
/// index, n = rollback.
pub(crate) fn start(hwnd: HWND, which: usize, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
    JOB.store(which, Relaxed);
    BUSY.store(true, Relaxed);
    REMOVING_ALL.set(which == PLUGINS.len());
    RESULTS.lock().unwrap().clear();
    SHOW_DEFAULT.set(None);
    MSG.lock().unwrap().0.clear();
    HOVER.set(None);
    PAGE.set(2);
    unsafe {
        SetTimer(hwnd, 1, 40, None); // the progress page animates while it waits
        InvalidateRect(hwnd, null(), 0);
    }
    let h = hwnd as isize;
    thread::spawn(move || {
        *MSG.lock().unwrap() = match job() {
            Ok(m) => (m, true),
            Err(e) => (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}", de: "Fehler: {e}", fr: "Erreur : {e}", tr: "Hata: {e}", tw: "錯誤：{e}", uk: "Помилка: {e}"), false),
        };
        refresh();
        BUSY.store(false, Relaxed);
        unsafe { PostMessageW(h as HWND, WM_DONE, 0, 0) };
    });
}

/// The job ended (WM_DONE): the done page.
pub(crate) unsafe fn finished(hwnd: HWND) {
    KillTimer(hwnd, 1);
    PAGE.set(3);
    InvalidateRect(hwnd, null(), 0);
}

/// The desktop's job: removes what was unticked, installs what was ticked, nothing else. A failed step does not
/// stop the others; the failures are listed at the end. `h` = window to repaint between steps.
pub(crate) fn apply(h: isize) -> Result<String, String> {
    let (rm, add) = diff();
    // diff() lists removals in reverse install order already: rust-explorer before topbar, else rs-shell restarts the bar or starts an Explorer that never becomes the shell (#324)
    apply_steps(h, rm.iter().map(|&i| (i, false)).chain(add.iter().map(|&i| (i, true))).collect(), false)
}

fn apply_steps(h: isize, steps: Vec<(usize, bool)>, update: bool) -> Result<String, String> {
    *STEPS.lock().unwrap() = steps.clone();
    let (mut added, mut removed, mut failed, mut warned) = (Vec::new(), Vec::new(), Vec::new(), false);
    for (i, install) in steps {
        JOB.store(i, Relaxed);
        unsafe { InvalidateRect(h as HWND, null(), 0) };
        let r = if install { install_plugin(i) } else { uninstall_plugin(i) };
        match r {
            Ok(_) => {
                warned |= !WARN.lock().unwrap().is_empty(); // each step clears the list first
                if install { added.push(PLUGINS[i].title.get()) } else { removed.push(PLUGINS[i].title.get()) }
                RESULTS.lock().unwrap().push((i, install, None));
            }
            Err(e) => {
                failed.push(format!("{}: {e}", PLUGINS[i].title.get()));
                RESULTS.lock().unwrap().push((i, install, Some(e)));
            }
        }
        refresh();
    }
    STEPS.lock().unwrap().clear();
    let mut done = vec![];
    if !added.is_empty() {
        done.push(format!("{} {}", if update { t!("Обновлено:", "Updated:", ja: "更新:", pt: "Atualizados:", zh: "已更新：", es: "Actualizado:", de: "Aktualisiert:", fr: "Mis à jour :", tr: "Güncellendi:", tw: "已更新：", uk: "Оновлено:") } else { t!("Установлено:", "Installed:", ja: "インストール:", pt: "Instalados:", zh: "已安装：", es: "Instalado:", de: "Installiert:", fr: "Installé :", tr: "Yüklendi:", tw: "已安裝：", uk: "Установлено:") }, added.join(", ")));
    }
    if !removed.is_empty() {
        done.push(format!("{} {}", t!("Удалено:", "Removed:", ja: "削除:", pt: "Removidos:", zh: "已移除：", es: "Quitado:", de: "Entfernt:", fr: "Supprimé :", tr: "Kaldırıldı:", tw: "已移除：", uk: "Видалено:"), removed.join(", ")));
    }
    let done = done.join(". ");
    if !failed.is_empty() {
        return Err(format!("{}.{}", failed.join("; "), if done.is_empty() { String::new() } else { format!(" {done}.") }));
    }
    let note = if warned { t!(" Есть предупреждения (см. %ProgramData%\\plugin-launcher\\install.log).", " There are warnings (see %ProgramData%\\plugin-launcher\\install.log).", ja: " 警告があります (%ProgramData%\\plugin-launcher\\install.log を参照)。", pt: " Há avisos (veja %ProgramData%\\plugin-launcher\\install.log).", zh: " 有警告（见 %ProgramData%\\plugin-launcher\\install.log）。", es: " Hay advertencias (consulta %ProgramData%\\plugin-launcher\\install.log).", de: " Es gibt Warnungen (siehe %ProgramData%\\plugin-launcher\\install.log).", fr: " Il y a des avertissements (voir %ProgramData%\\plugin-launcher\\install.log).", tr: " Uyarılar var (bkz. %ProgramData%\\plugin-launcher\\install.log).", tw: " 發生警告（請參閱 %ProgramData%\\plugin-launcher\\install.log）。", uk: " Є попередження (див. %ProgramData%\\plugin-launcher\\install.log).") } else { "" };
    Ok(format!("{done}.{note}"))
}

/// A purge that has run stays on: unticking it would only delete purge.exe, the apps do not come back.
fn locked(i: usize) -> bool {
    PLUGINS[i].name == "purge" && INSTALLED[i].load(Relaxed)
}

pub(crate) unsafe fn ask(hwnd: HWND, d: Dialog) {
    DIALOG.set(Some(d));
    HOVER.set(None);
    InvalidateRect(hwnd, null(), 0);
}

pub(crate) unsafe fn close_dialog(hwnd: HWND, run: bool) {
    let Some(d) = DIALOG.take() else { return };
    HOVER.set(None);
    InvalidateRect(hwnd, null(), 0);
    if !run {
        return;
    }
    match d.act {
        Act::Rollback => start(hwnd, PLUGINS.len(), rollback),
        Act::InstallAll => {
            let h = hwnd as isize;
            start(hwnd, STARTING, move || apply(h))
        }
        Act::UpdatePicked => {
            let (h, steps) = (hwnd as isize, picked().into_iter().map(|i| (i, true)).collect());
            start(hwnd, STARTING, move || apply_steps(h, steps, true))
        }
    }
}

pub(crate) unsafe fn click(hwnd: HWND, id: usize) {
    if SETTINGS.get().is_some() {
        if id == ID_SWITCH {
            if let Err(e) = set_od_hidden(!od_hidden()) {
                *MSG.lock().unwrap() = (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}", de: "Fehler: {e}", fr: "Erreur : {e}", tr: "Hata: {e}", tw: "錯誤：{e}", uk: "Помилка: {e}"), false);
            }
        } else if id == ID_CANCEL {
            SETTINGS.set(None);
        }
        HOVER.set(None);
        InvalidateRect(hwnd, null(), 0);
        return;
    }
    if id == ID_OK || id == ID_CANCEL {
        return close_dialog(hwnd, id == ID_OK);
    }
    if BUSY.load(Relaxed) {
        return;
    }
    let repaint = || InvalidateRect(hwnd, null(), 0);
    match (PAGE.get(), id) {
        (_, ID_LANG) => {
            open_lang_list(hwnd);
            HOVER.set(None);
            repaint();
        }
        (_, ID_UPDATE) => {
            let _ = Command::new(winrust_common::launch::system_program("explorer.exe")).arg(format!("{}/latest", update::BASE)).spawn();
        }
        (_, ID_SHORTCUTS) => {
            let _ = winrust_common::shortcuts::open_tool(None);
        }
        (0, ID_UPD_PAGE) => {
            open_update_page();
            repaint();
        }
        (0, ID_MAIN) if !UPD_ONLY.get() && diff() == (vec![], vec![]) && any_stale() => {
            open_update_page();
            repaint();
        }
        (0, ID_TRY) => {
            // its own process: the trial outlives this window and always puts the taskbar back
            match env::current_exe().and_then(|e| Command::new(e).arg("try").spawn()) {
                Ok(_) => { ShowWindow(hwnd, SW_MINIMIZE); }
                Err(e) => *MSG.lock().unwrap() = (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}", de: "Fehler: {e}", fr: "Erreur : {e}", tr: "Hata: {e}", tw: "錯誤：{e}", uk: "Помилка: {e}"), false),
            }
            repaint();
        }
        (0, ID_ROLLBACK) => ask(hwnd, Dialog {
            title: t!("Удалить WinRust?", "Remove WinRust?", ja: "WinRust を削除しますか?", pt: "Remover a WinRust?", zh: "移除 WinRust？", es: "¿Quitar WinRust?", de: "WinRust entfernen?", fr: "Désinstaller WinRust ?", tr: "WinRust kaldırılsın mı?", tw: "要移除 WinRust 嗎？", uk: "Видалити WinRust?").into(),
            text: t!("Все компоненты будут удалены. Вернутся поиск Windows, стандартный диспетчер задач, панель задач и обычный Проводник.", "All components will be removed. Windows Search, the stock Task Manager, the taskbar and regular Explorer come back.", ja: "すべてのコンポーネントが削除されます。Windows 検索、標準のタスク マネージャー、タスクバー、通常のエクスプローラーが元に戻ります。", pt: "Todos os componentes serão removidos. A Pesquisa do Windows, o Gerenciador de Tarefas padrão, a barra de tarefas e o Explorer comum voltam.", zh: "所有组件都将被移除。Windows 搜索、系统自带的任务管理器、任务栏和常规资源管理器都会恢复。", es: "Se quitarán todos los componentes. Vuelven la Búsqueda de Windows, el Administrador de tareas original, la barra de tareas y el Explorador normal.", de: "Alle Komponenten werden entfernt. Die Windows-Suche, der Standard-Task-Manager, die Taskleiste und der normale Explorer kommen zurück.", fr: "Tous les composants seront supprimés. La recherche Windows, le Gestionnaire des tâches, la barre des tâches et l’Explorateur seront restaurés.", tr: "Tüm bileşenler kaldırılacak. Windows Arama, yerleşik Görev Yöneticisi, görev çubuğu ve normal Explorer geri gelecek.", tw: "所有元件都將被移除。Windows Search、系統內建的工作管理員、工作列與標準檔案總管將會還原。", uk: "Усі компоненти буде видалено. Повернуться пошук Windows, стандартний диспетчер завдань, панель завдань і звичайний Провідник.").into(),
            ok: t!("Удалить всё", "Remove all", ja: "すべて削除", pt: "Remover tudo", zh: "全部移除", es: "Quitar todo", de: "Alles entfernen", fr: "Tout supprimer", tr: "Hepsini kaldır", tw: "全部移除", uk: "Видалити все").into(),
            danger: true,
            act: Act::Rollback,
        }),
        (0, ID_BACK) => {
            UPD_ONLY.set(false);
            HOVER.set(None);
            repaint();
        }
        (0, ID_GEAR) => {
            SETTINGS.set(PLUGINS.iter().position(|p| p.settings));
            HOVER.set(None);
            repaint();
        }
        (0, i) if i >= ID_CHECK && UPD_ONLY.get() => {
            let i = i - ID_CHECK;
            if STALE[i].load(Relaxed) {
                PICK[i].fetch_xor(true, Relaxed);
            }
            repaint();
        }
        (0, ID_MAIN) if UPD_ONLY.get() => {
            ask(hwnd, Dialog {
                title: t!("Обновить выбранные?", "Update the selected?", ja: "選択したものを更新しますか?", pt: "Atualizar os selecionados?", zh: "更新所选项目？", tw: "要更新所選項目嗎？", uk: "Оновити вибрані?").into(),
                text: tf!("Будут обновлены из этой версии установщика: {}. Остальные компоненты не трогаются, настройки сохраняются.", "Updated from this installer: {}. The other components are left alone, settings are kept.", ja: "このインストーラーから更新: {}。他のコンポーネントは変更されず、設定は保持されます。", pt: "Atualizados a partir deste instalador: {}. Os outros componentes ficam como estão, as configurações são mantidas.", zh: "将用此安装程序更新：{}。其他组件保持不变，设置会保留。", tw: "將由此安裝程式更新：{}。其他元件保持不變，設定將會保留。", uk: "Буде оновлено з цієї версії інсталятора: {}. Інші компоненти залишаться без змін, налаштування збережуться.", names(&picked())),
                ok: t!("Обновить", "Update", ja: "更新", pt: "Atualizar", zh: "更新", tw: "更新", uk: "Оновити").into(),
                danger: false,
                act: Act::UpdatePicked,
            })
        }
        (0, i) if i >= ID_CHECK => {
            let i = i - ID_CHECK;
            if !locked(i) {
                MSG.lock().unwrap().0.clear(); // an old error would hide what the choice does
                let on = !SELECTED[i].fetch_xor(true, Relaxed);
                if let Some((other, v)) = linked(PLUGINS[i].name, on) {
                    PLUGINS.iter().position(|p| p.name == other).inspect(|&o| SELECTED[o].store(v, Relaxed));
                }
            }
            repaint();
        }
        (0, ID_MAIN) => {
            let (rm, add) = diff();
            if rm.is_empty() && add.iter().all(|&i| replaces_nothing(PLUGINS[i].name)) {
                let h = hwnd as isize;
                return start(hwnd, STARTING, move || apply(h)); // nothing in Windows changes: no questions
            }
            let mut text = String::new();
            if !add.is_empty() {
                text.push_str(&tf!("Будет установлено: {}.", "To be installed: {}.", ja: "インストールされるもの: {}。", pt: "Serão instalados: {}.", zh: "将安装：{}。", es: "Se instalará: {}.", de: "Wird installiert: {}.", fr: "À installer : {}.", tr: "Yüklenecek: {}.", tw: "將安裝：{}。", uk: "Буде встановлено: {}.", names(&add)));
            }
            if !rm.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&tf!("Будет удалено: {} (вернутся стандартные части Windows).", "To be removed: {} (the stock Windows parts come back).", ja: "削除されるもの: {} (Windows 標準の部品が元に戻ります)。", pt: "Serão removidos: {} (as partes originais do Windows voltam).", zh: "将移除：{}（系统自带的 Windows 部件会恢复）。", es: "Se quitará: {} (vuelven las partes originales de Windows).", de: "Wird entfernt: {} (die Standardteile von Windows kommen zurück).", fr: "À supprimer : {} (les composants Windows d’origine seront restaurés).", tr: "Kaldırılacak: {} (Windows'un kendi bileşenleri geri gelir).", tw: "將移除：{}（Windows 原廠元件將會還原）。", uk: "Буде видалено: {} (повернуться стандартні компоненти Windows).", names(&rm)));
            }
            // what the big ones change gets its own warning
            let mut big: Vec<usize> = add.iter().copied().filter(|&i| PLUGINS[i].name == RUST_EXPLORER || !PLUGINS[i].bulk).collect();
            big.sort_by_key(|&i| PLUGINS[i].name != "purge"); // the one that cannot be undone is read first
            for i in big {
                text.push_str(&format!("\n\n{}: {}", PLUGINS[i].title.get(), PLUGINS[i].warn.get()));
            }
            if !add.is_empty() {
                text.push_str(t!("\n\nТочка восстановления создаётся, если включена защита системы.", "\n\nA restore point is made if System Protection is on.", ja: "\n\nシステムの保護が有効なら復元ポイントを作成します。", pt: "\n\nUm ponto de restauração é criado se a Proteção do Sistema estiver ativa.", zh: "\n\n如果已开启系统保护，安装前会创建还原点。", es: "\n\nSe crea un punto de restauración si la Protección del sistema está activada.", de: "\n\nEin Wiederherstellungspunkt wird erstellt, wenn der Systemschutz aktiviert ist.", fr: "\n\nUn point de restauration est créé si la protection du système est activée.", tr: "\n\nSistem Koruması açıksa geri yükleme noktası oluşturulur.", tw: "\n\n如果已開啟系統保護，將會建立還原點。", uk: "\n\nТочка відновлення створюється, якщо увімкнено захист системи."));
            }
            let purge = add.iter().any(|&i| PLUGINS[i].name == "purge");
            let (title, ok, danger) = if purge {
                (t!("Удалить приложения навсегда?", "Remove apps for good?", ja: "アプリを完全に削除しますか?", pt: "Remover os apps de vez?", zh: "永久删除应用？", es: "¿Quitar las aplicaciones para siempre?", de: "Apps dauerhaft entfernen?", fr: "Supprimer définitivement les applications ?", tr: "Uygulamalar kalıcı olarak silinsin mi?", tw: "要永久移除應用程式嗎？", uk: "Видалити програми назавжди?"), t!("Удалить навсегда", "Remove for good", ja: "完全に削除", pt: "Remover de vez", zh: "永久删除", es: "Quitar para siempre", de: "Dauerhaft entfernen", fr: "Supprimer définitivement", tr: "Kalıcı olarak sil", tw: "永久移除", uk: "Видалити назавжди"), true)
            } else if add.is_empty() {
                (t!("Удалить выбранное?", "Remove the selected?", ja: "選択したものを削除しますか?", pt: "Remover os selecionados?", zh: "移除所选项目？", es: "¿Quitar lo seleccionado?", de: "Auswahl entfernen?", fr: "Supprimer les éléments sélectionnés ?", tr: "Seçilenler kaldırılsın mı?", tw: "要移除選取的項目嗎？", uk: "Видалити вибране?"), t!("Удалить", "Remove", ja: "削除", pt: "Remover", zh: "移除", es: "Quitar", de: "Entfernen", fr: "Supprimer", tr: "Kaldır", tw: "移除", uk: "Видалити"), true)
            } else if rm.is_empty() {
                (t!("Установить выбранное?", "Install the selected?", ja: "選択したものをインストールしますか?", pt: "Instalar os selecionados?", zh: "安装所选项目？", es: "¿Instalar lo seleccionado?", de: "Auswahl installieren?", fr: "Installer les éléments sélectionnés ?", tr: "Seçilenler yüklensin mi?", tw: "要安裝選取的項目嗎？", uk: "Установити вибране?"), t!("Установить", "Install", ja: "インストール", pt: "Instalar", zh: "安装", es: "Instalar", de: "Installieren", fr: "Installer", tr: "Yükle", tw: "安裝", ko: "설치", uk: "Установити"), false)
            } else {
                (t!("Применить изменения?", "Apply the changes?", ja: "変更を適用しますか?", pt: "Aplicar as alterações?", zh: "应用更改？", es: "¿Aplicar los cambios?", de: "Änderungen anwenden?", fr: "Appliquer les modifications ?", tr: "Değişiklikler uygulansın mı?", tw: "要套用變更嗎？", uk: "Застосувати зміни?"), t!("Применить", "Apply", ja: "適用", pt: "Aplicar", zh: "应用", es: "Aplicar", de: "Anwenden", fr: "Appliquer", tr: "Uygula", tw: "套用", uk: "Застосувати"), false)
            };
            ask(hwnd, Dialog { title: title.into(), text, ok: ok.into(), danger, act: Act::InstallAll });
        }
        (3, ID_DEFAULT_APPS) => {
            // the installer runs elevated: explorer.exe opens Settings as the desktop user; one click there sets the default
            // RegisteredApplications keeps the English name in every UI language
            let uri = winrust_common::settings::default_apps_uri("WinRust Notepad");
            let _ = Command::new(winrust_common::launch::system_program("explorer.exe")).arg(uri).spawn();
        }
        (3, ID_BACK) => {
            reset_selection();
            MSG.lock().unwrap().0.clear();
            PAGE.set(0);
            HOVER.set(None);
            repaint();
        }
        (3, ID_MAIN) => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

thread_local! { static LANG_OPEN: Cell<Option<HWND>> = const { Cell::new(None) }; } // the open language list
thread_local! { static LANG_PARENT: Cell<Option<HWND>> = const { Cell::new(None) }; } // the window it belongs to
thread_local! { static LANG_HOVER: Cell<usize> = const { Cell::new(usize::MAX) }; }
thread_local! { static LANG_ANIM: Cell<Option<(std::time::Instant, i32, i32)>> = const { Cell::new(None) }; } // opened at, final x, y
const LANG_ANIM_MS: f32 = 160.0;
pub(crate) const WM_LANG_DONE: u32 = WM_APP + 9; // a language was picked in the list: say that a restart is needed
const LANGS: [i18n::Lang; 13] = [i18n::Lang::En, i18n::Lang::Ru, i18n::Lang::Ja, i18n::Lang::Pt, i18n::Lang::Zh, i18n::Lang::Cs, i18n::Lang::Es, i18n::Lang::De, i18n::Lang::Fr, i18n::Lang::Tr, i18n::Lang::ZhTw, i18n::Lang::Ko, i18n::Lang::Uk];

unsafe fn lang_scale() -> f32 {
    let dc = GetDC(null_mut());
    let s = GetDeviceCaps(dc, LOGPIXELSX as i32) as f32 / 96.0;
    ReleaseDC(null_mut(), dc);
    s
}

/// The item of the open list under `y` (device px), if any.
fn lang_item_at(y: i32, s: f32) -> Option<usize> {
    let pad = (4.0 * s) as i32;
    let h = (LANG_ITEM_H * s) as i32;
    let i = (y - pad) / h.max(1);
    (y >= pad && (i as usize) < LANGS.len()).then_some(i as usize)
}

unsafe fn paint_lang_list(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(h, &mut rc);
    let s = lang_scale();
    let bg = CreateSolidBrush(PANEL);
    FillRect(dc, &rc, bg);
    DeleteObject(bg);
    let border = CreateSolidBrush(BORDER);
    FillRect(dc, &RECT { right: rc.right, bottom: (s as i32).max(1), ..rc }, border);
    FillRect(dc, &RECT { left: rc.left, top: rc.bottom - (s as i32).max(1), right: rc.right, bottom: rc.bottom }, border);
    FillRect(dc, &RECT { left: rc.left, top: rc.top, right: (s as i32).max(1), bottom: rc.bottom }, border);
    FillRect(dc, &RECT { left: rc.right - (s as i32).max(1), top: rc.top, right: rc.right, bottom: rc.bottom }, border);
    DeleteObject(border);
    let pad = (4.0 * s) as i32;
    let ih = (LANG_ITEM_H * s) as i32;
    let hover = LANG_HOVER.get();
    let font = CreateFontW(-(13.0 * s) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide(winrust_common::style::sans_face()).as_ptr());
    for (i, l) in LANGS.iter().enumerate() {
        let r = RECT { left: (4.0 * s) as i32, top: pad + ih * i as i32, right: rc.right - (4.0 * s) as i32, bottom: pad + ih * (i as i32 + 1) };
        if i == hover {
            let b = CreateSolidBrush(lerp(PANEL, TEXT, 0.1));
            FillRect(dc, &r, b);
            DeleteObject(b);
        }
        let cur = *l == i18n::lang();
        let f = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, if cur { rgb(255, 150, 125) } else { TEXT });
        let mut tr = r;
        DrawTextW(dc, wide(l.name()).as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        if cur {
            let icon = CreateFontW(-(12.0 * s) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide(winrust_common::style::icon_face()).as_ptr());
            let fi = SelectObject(dc, icon);
            let mut tr = r;
            DrawTextW(dc, wide("\u{E73E}").as_ptr(), -1, &mut tr, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            SelectObject(dc, fi);
            DeleteObject(icon);
        }
        SelectObject(dc, f);
    }
    DeleteObject(font);
    EndPaint(h, &ps);
}

unsafe extern "system" fn lang_list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_lang_list(h);
            0
        }
        WM_MOUSEMOVE => {
            let s = lang_scale();
            let y = (lp >> 16) as i16 as i32;
            let i = lang_item_at(y, s).unwrap_or(usize::MAX);
            if i != LANG_HOVER.get() {
                LANG_HOVER.set(i);
                InvalidateRect(h, null(), 0);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            0
        }
        WM_MOUSELEAVE => {
            LANG_HOVER.set(usize::MAX);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let s = lang_scale();
            let y = (lp >> 16) as i16 as i32;
            if let Some(i) = lang_item_at(y, s) {
                let written = i18n::set_lang(LANGS[i]);
                // the installer repaints itself; the other programs read lang.txt when they start
                if let Some(parent) = LANG_PARENT.get() {
                    PostMessageW(parent, WM_LANG_DONE, written as usize, 0);
                }
            }
            DestroyWindow(h);
            0
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            DestroyWindow(h);
            0
        }
        WM_KILLFOCUS => {
            DestroyWindow(h);
            0
        }
        WM_TIMER => {
            // opening animation: fades in while sliding up into place, ease-out
            if let Some((t0, x, y)) = LANG_ANIM.get() {
                let t = (t0.elapsed().as_secs_f32() * 1000.0 / LANG_ANIM_MS).min(1.0);
                let e = 1.0 - (1.0 - t).powi(3);
                SetLayeredWindowAttributes(h, 0, (255.0 * e) as u8, LWA_ALPHA);
                SetWindowPos(h, null_mut(), x, y + (8.0 * lang_scale() * (1.0 - e)) as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                if t >= 1.0 {
                    KillTimer(h, 1);
                    LANG_ANIM.set(None);
                }
            }
            0
        }
        WM_DESTROY => {
            LANG_OPEN.set(None);
            LANG_ANIM.set(None);
            if let Some(p) = LANG_PARENT.get() {
                InvalidateRect(p, null(), 0); // the caret points up again
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// Opens the language list above its box in the footer.
pub(crate) unsafe fn open_lang_list(hwnd: HWND) {
    if LANG_OPEN.get().is_some() {
        return;
    }
    let s = lang_scale();
    let hi = GetModuleHandleW(null());
    let cls = wide(LANG_LIST);
    let wc = WNDCLASSW { lpfnWndProc: Some(lang_list_proc), hInstance: hi, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: cls.as_ptr(), ..zeroed() };
    RegisterClassW(&wc);
    let (b, ws) = (lang_box(), scale()); // the window's scale: smaller than the list's on a small screen
    let w = ((b[2] - b[0]) * ws) as i32;
    let h = ((LANG_ITEM_H * LANGS.len() as f32 + 8.0) * s) as i32;
    let mut pt = POINT { x: (b[0] * ws) as i32, y: (b[1] * ws) as i32 - 2 - h };
    ClientToScreen(hwnd, &mut pt);
    let list = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED, cls.as_ptr(), null(), WS_POPUP, pt.x, pt.y, w, h, null_mut(), null_mut(), hi, null());
    LANG_HOVER.set(usize::MAX);
    LANG_PARENT.set(Some(hwnd));
    LANG_OPEN.set(Some(list));
    SetLayeredWindowAttributes(list, 0, 0, LWA_ALPHA);
    LANG_ANIM.set(Some((std::time::Instant::now(), pt.x, pt.y)));
    SetTimer(list, 1, 10, None);
    ShowWindow(list, SW_SHOW);
    SetForegroundWindow(list);
    InvalidateRect(hwnd, null(), 0); // the caret points down while the list is open
}

/// The status line after a language switch: the other programs follow lang.txt at once. `written` is false
/// when lang.txt could not be written (the installer runs without administrator rights), which is said instead.
pub(crate) fn lang_changed(hwnd: HWND, written: bool) {
    let (text, ok) = if written {
        (
            t!(
                "Язык изменён во всех программах WinRust.",
                "Language changed in every WinRust program.",
                ja: "すべての WinRust プログラムの言語を変更しました。",
                pt: "Idioma alterado em todos os programas da WinRust.",
                zh: "所有 WinRust 程序的语言都已切换。", es: "Idioma cambiado en todos los programas de WinRust.", de: "Die Sprache wurde in allen WinRust-Programmen geändert.", fr: "La langue a été changée dans tous les programmes WinRust.", tr: "Dil bütün WinRust programlarında değiştirildi.", tw: "所有 WinRust 程式的語言均已切換。", ko: "모든 WinRust 프로그램의 언어가 변경되었습니다.", uk: "Мову змінено в усіх програмах WinRust."
            ),
            true,
        )
    } else {
        (
            t!(
                "Язык переключён только в этом окне: %ProgramData%\\WinRust\\lang.txt защищён от записи. Запустите установщик от имени администратора, чтобы он применился везде.",
                "Only this window switched: %ProgramData%\\WinRust\\lang.txt could not be written. Run the installer as administrator to apply the language everywhere.",
                ja: "このウィンドウだけが切り替わりました: %ProgramData%\\WinRust\\lang.txt に書き込めません。すべてに反映するにはインストーラーを管理者として実行してください。",
                pt: "Somente esta janela mudou: não foi possível gravar %ProgramData%\\WinRust\\lang.txt. Execute o instalador como administrador para aplicar o idioma em todos.",
                zh: "只有这个窗口切换了：无法写入 %ProgramData%\\WinRust\\lang.txt。请以管理员身份运行安装程序，才能让所有程序都生效。", es: "Solo cambió esta ventana: no se pudo escribir %ProgramData%\\WinRust\\lang.txt. Ejecuta el instalador como administrador para aplicar el idioma en todas.", de: "Nur dieses Fenster wurde umgestellt: %ProgramData%\\WinRust\\lang.txt konnte nicht geschrieben werden. Führen Sie das Setup als Administrator aus, um die Sprache überall zu übernehmen.", fr: "La langue n’a changé que dans cette fenêtre : impossible d’écrire %ProgramData%\\WinRust\\lang.txt. Relancez l’installeur en tant qu’administrateur pour appliquer la langue partout.", tr: "Yalnızca bu pencerenin dili değişti: %ProgramData%\\WinRust\\lang.txt yazılamadı. Her yerde uygulamak için kurucuyu yönetici olarak aç.", tw: "僅切換此視窗：無法寫入 %ProgramData%\\WinRust\\lang.txt。請以系統管理員身分執行安裝程式，以套用至所有程式。", ko: "이 창에만 언어가 적용되었습니다. %ProgramData%\\WinRust\\lang.txt에 쓸 수 없습니다. 모든 프로그램에 적용하려면 설치 프로그램을 관리자 권한으로 실행하세요.", uk: "Мову перемкнуто лише в цьому вікні: %ProgramData%\\WinRust\\lang.txt захищено від запису. Запустіть інсталятор від імені адміністратора, щоб вона застосувалася скрізь."
            ),
            false,
        )
    };
    *MSG.lock().unwrap() = (text.into(), ok);
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let h = hit(hwnd, lp);
            if h != HOVER.get() {
                HOVER.set(h);
                InvalidateRect(hwnd, null(), 0);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(LoadCursorW(null_mut(), if HOVER.get().is_some() { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_MOUSELEAVE => {
            HOVER.set(None);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP => {
            if let Some(i) = hit(hwnd, lp) {
                click(hwnd, i);
            }
        }
        WM_KEYDOWN if SETTINGS.get().is_some() && wp as u16 == VK_ESCAPE => {
            SETTINGS.set(None);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_KEYDOWN if DIALOG.with_borrow(|d| d.is_some()) => match wp as u16 {
            VK_ESCAPE => close_dialog(hwnd, false),
            VK_RETURN if DIALOG.with_borrow(|d| d.as_ref().is_some_and(|d| !d.danger)) => close_dialog(hwnd, true), // a dangerous one needs the click

            _ => {}
        },
        WM_LANG_DONE => lang_changed(hwnd, wp != 0),
        WM_DONE => finished(hwnd),
        WM_TIMER if wp == 1 => {
            InvalidateRect(hwnd, null(), 0); // the progress page's animation
        }
        WM_CLOSE if BUSY.load(Relaxed) => {} // closing mid-install would leave the system half-changed
        WM_DESTROY => {
            LANG_OPEN.with(|o| {
                if let Some(h) = o.take() {
                    DestroyWindow(h);
                }
            });
            PostQuitMessage(0)
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

