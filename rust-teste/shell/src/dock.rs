//! dock.cpp: o Dock no estilo do macOS. Duas janelas: o fundo (vidro arredondado) e, por cima, a dos ícones (podem
//! crescer para fora do fundo na ampliação). Embaixo, à esquerda ou à direita; Sequoia, Tahoe, Golden Gate e Leopard
//! (a prateleira de vidro em perspectiva). Minimizadas com a miniatura do DWM, Pilha de Downloads, badges, arrastar
//! para reordenar e o "puf", soltar arquivos, ocultação (comum e inteligente).
#![allow(dead_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use comum::ctxmenu::{self, Item as MItem};
use comum::windows::core::*;
use comum::windows::Foundation::Numerics::Matrix3x2;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Dwm::*;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::Ole::*;
use comum::windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount};
use comum::windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use comum::windows::Win32::UI::Accessibility::*;
use comum::windows::Win32::UI::Controls::WM_MOUSELEAVE;
use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::apps::{self, App};
use crate::missioncontrol;
use crate::alertas;
use crate::genio;
use crate::pilhas;
use crate::atalhos;
use crate::revelar;
use crate::mesa;
use crate::launchpad;
use crate::{anim, backdrop, liquid, log, menubar, notificacoes, shell, ui};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    App,
    Sep,
    Downloads,
    Trash,
    Launchpad,
    MinWin,
    Ghost,
    /// pasta do usuário (issue #108)
    Folder,
}
#[derive(Clone, Copy)]
struct It {
    kind: Kind,
    app: i32,
    cx: f32,
    size: f32,
    /// janela minimizada (MinWin)
    win: HWND,
    /// saindo do Dock
    leaving: bool,
    /// app saindo (índice em ghosts)
    ghost: i32,
    /// índice em FOLDERS (Folder)
    folder: i32,
}
impl It {
    fn new(kind: Kind, app: i32) -> It {
        It { kind, app, cx: 0.0, size: 0.0, win: HWND::default(), leaving: false, ghost: -1, folder: -1 }
    }
}

// ---- pastas do usuário no lado direito do Dock (issue #108): uma por linha em %APPDATA%\Shell\dock-pastas.txt
// (variáveis de ambiente valem; linhas vazias ou com # no começo são ignoradas, assim como caminhos que não são
// pasta). Entre o Downloads e as janelas minimizadas, como no Mac. Botão direito > "Remover do Dock" tira a pasta;
// arrastar arquivos para cima do ícone os move para ela.
static FOLDERS: Global<Vec<String>> = Global::new(Vec::new());
fn folders() -> &'static mut Vec<String> {
    FOLDERS.get()
}
fn folder_at(it: &It) -> Option<String> {
    if it.kind != Kind::Folder || it.folder < 0 {
        return None;
    }
    folders().get(it.folder as usize).cloned()
}
fn folders_file() -> String {
    let d = format!("{}\\Shell", menubar::known_folder(&FOLDERID_RoamingAppData));
    let _ = std::fs::create_dir_all(&d);
    format!("{d}\\dock-pastas.txt")
}
fn load_folders() {
    let f = folders();
    f.clear();
    let Ok(t) = std::fs::read_to_string(folders_file()) else { return };
    for line in t.trim_start_matches('\u{feff}').lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let mut exp = [0u16; 520];
        let n = unsafe { comum::windows::Win32::System::Environment::ExpandEnvironmentStringsW(pc(&wz(s)), Some(&mut exp)) } as usize;
        let s = if n > 0 && n <= exp.len() { from_w(&exp[..n - 1]) } else { s.to_string() };
        if std::path::Path::new(&s).is_dir() {
            f.push(s);
        }
    }
}
fn save_folders() {
    if shell::foto() {
        return;
    }
    let s: String = folders().iter().map(|p| format!("{p}\n")).collect();
    let arq = folders_file();
    let tmp = format!("{arq}.tmp");
    if std::fs::write(&tmp, format!("\u{feff}{s}")).is_ok() && std::fs::rename(&tmp, &arq).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}
/// Fixa pastas no lado direito do Dock (issue #469: arrastar uma pasta para o Dock, ou "Adicionar ao Dock" no Finder
/// e na mesa). As que já estão ficam onde estão. Devolve quantas entraram.
pub fn fixar_pastas(paths: &[String]) -> usize {
    let n = comum::novoarq::fixar_no_dock(paths); // grava o dock-pastas.txt (e avisa este mesmo Shell, que relê)
    if n > 0 {
        load_folders();
        each(|| {
            build_items();
            paint();
        });
        log!("dock: {n} pasta(s) fixada(s)");
    }
    n
}
/// prévia das janelas (issue #467): o app sob o ponteiro, ou nenhum
fn atualiza_previa(hv: i32) {
    let st = d();
    if hv < 0 || st.dragging || st.press >= 0 || !crate::previa::ligado() {
        crate::previa::solta();
        return;
    }
    let it = st.items[hv as usize];
    if it.kind != Kind::App {
        crate::previa::solta();
        return;
    }
    let wins: Vec<(HWND, String)> = apps::list().get(it.app as usize).map(|a| a.wins.iter().map(|w| (w.hwnd, w.title.clone())).collect()).unwrap_or_default();
    // centrada no ícone como está agora (ampliado e deslocado pela ampliação), logo acima dele
    let topo = st.bg.top + pad_top() + st.tile - it.size.max(st.tile);
    crate::previa::quer(wins, to_screen(it.cx, topo - 4.0), pos(), sc());
}
fn folder_name(p: &str) -> String {
    let n = p.rsplit(['\\', '/']).next().unwrap_or("");
    if n.is_empty() {
        p.to_string()
    } else {
        n.to_string()
    }
}
/// o desenho do pacote para a pasta: as conhecidas têm glifo próprio (como no Mac); as demais, a pasta azul comum
fn folder_icon(path: &str) -> &'static str {
    let a = path.trim_end_matches('\\').to_lowercase();
    let eq = |id: &GUID| {
        let k = menubar::known_folder(id);
        let k = k.trim_end_matches('\\');
        !k.is_empty() && k.to_lowercase() == a
    };
    if eq(&FOLDERID_Desktop) {
        "folder desktop"
    } else if eq(&FOLDERID_Documents) {
        "folder docs"
    } else if eq(&FOLDERID_Downloads) {
        "folder downloads"
    } else if eq(&FOLDERID_Music) {
        "folder music"
    } else if eq(&FOLDERID_Pictures) {
        "folder pictures"
    } else if eq(&FOLDERID_Videos) {
        "folder videos"
    } else {
        "folder default"
    }
}
#[derive(Clone, Default)]
struct Ghost {
    id: String,
    mac: bool,
    t0: f64,
    pos: usize,
}
#[derive(Clone, Copy, Default)]
struct Poof {
    x: f32,
    y: f32,
    t0: f64,
}
const ACR_DARK: u32 = 0x401E_1C1C;
const ACR_LIGHT: u32 = 0x40F6_F6F6;
const SLOT_MS: f64 = 300.0;
const POOF_MS: f64 = 420.0;
const WM_DOCKFRAME: u32 = WM_APP + 40;
const WM_DOCKSTACK: u32 = WM_APP + 43;
const TIMER_HIDECHECK: usize = 7101;
/// confere se o ponteiro ainda está no Dock enquanto ele acha que está (a ampliação não fica presa)
const TIMER_SAIDA: usize = 7103;

struct D {
    tile: f32,
    tile_want: f32,
    espaco: f32,
    folga_pt: f32,
    margem_pt: f32,
    raio_pct: f32,
    vidro_opac: f32,
    vidro_cor: i32,
    mostra_sep: bool,
    separa_abertos: bool,
    mostra_launchpad: bool,
    mostra_finder: bool,
    indicador: i32,
    indicador_grande: bool,
    min_no_icone: bool,
    rotulos: bool,
    sep_hover: bool,
    resizing: bool,
    resize_y: i32,
    resize_tile: f32,
    large: f32,
    magnify: bool,
    autohide: bool,
    /// ocultar=desligado (PR #187, issue #179): o Dock nunca aparece e não reserva espaço
    desligado: bool,
    smart: bool,
    /// barrinha na borda com o Dock oculto (dock_barra_oculto)
    barra_oculto: bool,
    covered: bool,
    cover_at: u32,
    back: HWND,
    icons: HWND,
    owner: HWND,
    thumb_wnd: HWND,
    min_order: Vec<HWND>,
    thumbs: HashMap<isize, isize>,
    appear: HashMap<isize, f64>,
    leave: HashMap<isize, (f64, i32)>,
    ghosts: Vec<Ghost>,
    app_in: HashMap<String, f64>,
    prev_apps: Vec<(String, bool)>,
    built_once: bool,
    poof: Poof,
    nudge: HashMap<String, u32>,
    last_badge: HashMap<String, i32>,
    sb: ui::Surface,
    gi: ui::GpuSurface,
    win: RECT,
    last_bg: RectF,
    items: Vec<It>,
    bmps: HashMap<String, Option<ID2D1Bitmap>>,
    bmp_rt: usize,
    tf_label: Option<IDWriteTextFormat>,
    mouse_x: f32,
    last_mouse_x: f32,
    mag_amt: f32,
    last_frame: f64,
    hover: i32,
    press: i32,
    dragging: bool,
    drag_out: bool,
    drag_to: i32,
    press_pt: POINT,
    glass: bool,
    fullscreen: bool,
    hidden: bool,
    reveal: f32,
    bg: RectF,
    trash_full: bool,
    drop_hit: i32,
    pos: i32,
    custom_icon: HashMap<String, bool>,
    seen: HashMap<String, i64>,
    shell_start: i64,
    stack: Vec<(String, ui::Img, Option<ID2D1Bitmap>)>,
    stack_paths: Vec<String>,
    stack_at: u32,
    stack_rt: usize,
    stack_style: String,
    /// modo foto: a tela inteira (px) e a escala
    foto: Option<(RECT, f32)>,
    /// PR #355: o monitor deste Dock (0 = o do ajuste dock_monitor, o principal)
    mon: isize,
}
static ST: Global<Option<D>> = Global::new(None);
// PR #355: o Dock em todos os monitores (Ajustes > Mesa e Dock > Monitor do Dock = Todos os monitores). Cada monitor
// além do principal tem o seu estado (EXTRA); d() devolve o do Dock em que se está mexendo agora (CUR, 0 = o
// principal). As janelas de cada Dock escolhem o estado delas ao receber uma mensagem; as funções públicas passam
// por todos.
static EXTRA: Global<Vec<Box<D>>> = Global::new(Vec::new());
static CUR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FUNDO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0); // > 0: dentro de um Dock só
fn primary() -> &'static mut D {
    ST.get().get_or_insert_with(new_d)
}
fn d() -> &'static mut D {
    let c = CUR.load(Ordering::Relaxed);
    if c != 0 {
        unsafe { &mut *(c as *mut D) }
    } else {
        primary()
    }
}
/// troca o Dock atual enquanto vive (volta ao anterior no fim)
struct UseView(usize);
impl UseView {
    fn new(v: usize) -> UseView {
        FUNDO.fetch_add(1, Ordering::Relaxed);
        UseView(CUR.swap(v, Ordering::Relaxed))
    }
}
impl Drop for UseView {
    fn drop(&mut self) {
        CUR.store(self.0, Ordering::Relaxed);
        FUNDO.fetch_sub(1, Ordering::Relaxed);
    }
}
/// cada Dock (o principal e os dos outros monitores)
fn views() -> Vec<usize> {
    let mut v = vec![0usize];
    v.extend(EXTRA.get().iter_mut().map(|b| &mut **b as *mut D as usize));
    v
}
/// chamada de fora (outro módulo): passa por todos os Docks; de dentro de um Dock, só por ele
fn each(f: impl Fn()) {
    if FUNDO.load(Ordering::Relaxed) > 0 {
        f();
        return;
    }
    for v in views() {
        let _g = UseView::new(v);
        f();
    }
}
fn view_of_hwnd(h: HWND) -> usize {
    for b in EXTRA.get().iter_mut() {
        if b.icons == h || b.back == h || b.thumb_wnd == h {
            return &mut **b as *mut D as usize;
        }
    }
    0
}
fn view_of_monitor(hm: HMONITOR) -> Option<usize> {
    if hm == { let _g = UseView::new(0); dock_mon() } {
        return Some(0);
    }
    EXTRA.get().iter_mut().find(|b| b.mon == hm.0 as isize).map(|b| &mut **b as *mut D as usize)
}
fn new_d() -> D {
    D {
        tile: 48.0,
        tile_want: 48.0,
        espaco: 0.0,
        folga_pt: 0.0,
        margem_pt: -1.0,
        raio_pct: -1.0,
        vidro_opac: -1.0,
        vidro_cor: 0,
        mostra_sep: true,
        separa_abertos: true,
        mostra_launchpad: true,
        mostra_finder: true,
        indicador: 0,
        indicador_grande: false,
        min_no_icone: false,
        rotulos: true,
        sep_hover: false,
        resizing: false,
        resize_y: 0,
        resize_tile: 0.0,
        large: 128.0,
        magnify: false,
        autohide: false,
    desligado: false,
        smart: false,
        barra_oculto: true,
        covered: false,
        cover_at: 0,
        back: HWND::default(),
        icons: HWND::default(),
        owner: HWND::default(),
        thumb_wnd: HWND::default(),
        min_order: Vec::new(),
        thumbs: HashMap::new(),
        appear: HashMap::new(),
        leave: HashMap::new(),
        ghosts: Vec::new(),
        app_in: HashMap::new(),
        prev_apps: Vec::new(),
        built_once: false,
        poof: Poof::default(),
        nudge: HashMap::new(),
        last_badge: HashMap::new(),
        sb: ui::Surface::default(),
        gi: ui::GpuSurface::default(),
        win: RECT::default(),
        last_bg: rf(0.0, 0.0, 0.0, 0.0),
        items: Vec::new(),
        bmps: HashMap::new(),
        bmp_rt: 0,
        tf_label: None,
        mouse_x: -1.0,
        last_mouse_x: -1.0,
        mag_amt: 0.0,
        last_frame: 0.0,
        hover: -1,
        press: -1,
        dragging: false,
        drag_out: false,
        drag_to: -1,
        press_pt: POINT::default(),
        glass: false,
        fullscreen: false,
        hidden: false,
        reveal: 1.0,
        bg: rf(0.0, 0.0, 0.0, 0.0),
        trash_full: false,
        drop_hit: -1,
        pos: 0,
        custom_icon: HashMap::new(),
        seen: HashMap::new(),
        shell_start: 0,
        stack: Vec::new(),
        stack_paths: Vec::new(),
        stack_at: 0,
        stack_rt: 0,
        stack_style: String::new(),
        foto: None,
        mon: 0,
    }
}
// ---- medidas (vídeo e capturas do Sequoia; Tahoe pelo guia macOS26-Theme-Reference; Leopard pelas fotos do 10.5)
fn tahoe() -> bool {
    liquid::on()
}
fn leo() -> bool {
    liquid::leopard()
}
fn pad_top() -> f32 {
    d().tile * if tahoe() { 0.156 } else if leo() { 0.06 } else { 0.099 }
}
fn pad_bottom() -> f32 {
    d().tile * if tahoe() { 0.148 } else if leo() { 0.36 } else { 0.196 }
}
fn pad_x() -> f32 {
    d().tile * if tahoe() { 0.125 } else if leo() { 0.55 } else { 0.041 }
}
fn margin() -> f32 {
    if d().margem_pt >= 0.0 {
        d().margem_pt
    } else {
        d().tile * if leo() { 0.0 } else { 0.10 }
    }
}
fn sep_w() -> f32 {
    d().tile * if tahoe() { 0.484 } else if leo() { 0.80 } else { 0.40 }
}
fn slot() -> f32 {
    d().tile * if tahoe() { 1.0625 } else if leo() { 1.17 } else { 1.076 } + d().espaco
}
fn dock_radius() -> f32 {
    if d().raio_pct >= 0.0 {
        (d().tile + pad_top() + pad_bottom()) * 0.5 * d().raio_pct
    } else {
        d().tile * if tahoe() { 0.40 } else { 0.28 }
    }
}
fn art_pack() -> f32 {
    if leo() {
        1.25
    } else {
        1.0
    }
}
fn art_win() -> f32 {
    if leo() {
        1.0
    } else {
        0.80
    }
}
fn slot_factor(it: &It) -> f32 {
    let now = anim::now();
    let k = it.win.0 as isize;
    if it.leaving {
        return d().leave.get(&k).map(|f| 1.0 - anim::ease(((now - f.0) / SLOT_MS).min(1.0) as f32)).unwrap_or(0.0);
    }
    d().appear.get(&k).map(|f| anim::ease(((now - f) / SLOT_MS).min(1.0) as f32)).unwrap_or(1.0)
}
fn app_factor(it: &It) -> f32 {
    let now = anim::now();
    if it.kind == Kind::Ghost {
        return d().ghosts.get(it.ghost as usize).map(|g| 1.0 - anim::ease(((now - g.t0) / SLOT_MS).min(1.0) as f32)).unwrap_or(0.0);
    }
    if it.kind != Kind::App {
        return 1.0;
    }
    let Some(a) = apps::list().get(it.app as usize) else { return 1.0 };
    d().app_in.get(&a.id).map(|f| anim::ease(((now - f) / SLOT_MS).min(1.0) as f32)).unwrap_or(1.0)
}
fn slot_settled(it: &It) -> bool {
    !it.leaving && slot_factor(it) >= 0.999 && !genio::busy(it.win)
}
// ---- Lixeira cheia ou vazia, numa thread (o SHQueryRecycleBin chegou a segurar a interface 10 s; issue #32)
static LIX_RODANDO: AtomicBool = AtomicBool::new(false);
static LIX_DE_NOVO: AtomicBool = AtomicBool::new(false);
fn pedir_lixeira() {
    if shell::foto() {
        let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        d().trash_full = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q).is_ok() } && q.i64NumItems > 0;
        return;
    }
    if LIX_RODANDO.swap(true, Ordering::Relaxed) {
        LIX_DE_NOVO.store(true, Ordering::Relaxed);
        return;
    }
    std::thread::spawn(|| unsafe {
        let ci = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut cheia;
        loop {
            LIX_DE_NOVO.store(false, Ordering::Relaxed);
            let t0 = GetTickCount();
            let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
            cheia = SHQueryRecycleBinW(PCWSTR::null(), &mut q).is_ok() && q.i64NumItems > 0;
            let ms = GetTickCount() - t0;
            if ms > 500 {
                log!("dock: a Lixeira levou {ms} ms para responder (fora da interface)");
            }
            if !LIX_DE_NOVO.load(Ordering::Relaxed) {
                break;
            }
        }
        if ci.is_ok() {
            CoUninitialize();
        }
        shell::na_interface(Box::new(move || {
            LIX_RODANDO.store(false, Ordering::Relaxed);
            if LIX_DE_NOVO.swap(false, Ordering::Relaxed) {
                pedir_lixeira();
            }
            if cheia != d().trash_full {
                d().trash_full = cheia;
                paint();
            }
        }));
    });
}
fn sc() -> f32 {
    if let Some((_, s)) = d().foto {
        return s;
    }
    ui::scale(d().icons)
}
/// 0 embaixo, 1 esquerda, 2 direita (o Leopard fica sempre embaixo)
fn pos() -> i32 {
    if leo() {
        0
    } else {
        d().pos
    }
}
fn vert() -> bool {
    pos() != 0
}
/// espaço para ampliar e para a etiqueta (dos lados a etiqueta fica ao lado do ícone)
fn win_h() -> f32 {
    d().large + pad_top() + pad_bottom() + margin() + if vert() { 280.0 } else { 52.0 }
}
/// o monitor do Dock (dock_monitor = \\.\DISPLAY2; vazio = o principal), guardado por 2 s
fn dock_mon() -> HMONITOR {
    if d().mon != 0 {
        return HMONITOR(d().mon as *mut c_void);
    }
    static C: Global<(String, isize, u32)> = Global::new((String::new(), 0, 0));
    let c = C.get();
    let want = shell::setting("dock_monitor", "");
    let now = unsafe { GetTickCount() };
    if c.1 != 0 && want == c.0 && now.wrapping_sub(c.2) < 2000 {
        return HMONITOR(c.1 as *mut c_void);
    }
    c.0 = want.clone();
    c.2 = now;
    let mut found = HMONITOR::default();
    unsafe {
        if !want.is_empty() {
            struct F<'a>(&'a str, HMONITOR);
            unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
                let f = &mut *(p.0 as *mut F);
                let mut mi = MONITORINFOEXW::default();
                mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                if GetMonitorInfoW(hm, &mut mi as *mut _ as *mut MONITORINFO).as_bool() && from_w(&mi.szDevice).eq_ignore_ascii_case(f.0) {
                    f.1 = hm;
                    return FALSE;
                }
                TRUE
            }
            let mut f = F(&want, HMONITOR::default());
            let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut f as *mut _ as isize));
            found = f.1;
        }
        let hm = if found.0.is_null() { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) } else { found };
        if hm.0 as isize != c.1 && c.1 != 0 {
            log!("Dock: monitor {}", if want.is_empty() || found.0.is_null() { "principal" } else { &want });
        }
        c.1 = hm.0 as isize;
        hm
    }
}
fn monitor() -> RECT {
    if let Some((r, _)) = d().foto {
        return r;
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(dock_mon(), &mut mi);
    }
    mi.rcMonitor
}
/// a janela dos ícones na tela (px): embaixo, a faixa de baixo do monitor; dos lados, a coluna da borda abaixo da barra
fn strip() -> RECT {
    let m = monitor();
    let h = (win_h() * sc()).round() as i32;
    let top = m.top + if d().foto.is_some() { (menubar::bar_pt() * sc()).round() as i32 } else { menubar::reserved_on(dock_mon()) };
    match pos() {
        1 => RECT { left: m.left, top, right: m.left + h, bottom: m.bottom },
        2 => RECT { left: m.right - h, top, right: m.right, bottom: m.bottom },
        _ => RECT { left: m.left, top: m.bottom - h, right: m.right, bottom: m.bottom },
    }
}
/// comprimento disponível ao longo do Dock (pt)
fn axis_len() -> f32 {
    let s = strip();
    (if vert() { s.bottom - s.top } else { s.right - s.left }) as f32 / sc()
}
fn to_win(x: f32, y: f32) -> Ponto {
    match pos() {
        1 => pt(win_h() - y, x),
        2 => pt(y, x),
        _ => pt(x, y),
    }
}
fn to_local(x: f32, y: f32) -> Ponto {
    match pos() {
        1 => pt(y, win_h() - x),
        2 => pt(y, x),
        _ => pt(x, y),
    }
}
fn dock_matrix() -> Matrix3x2 {
    match pos() {
        1 => Matrix3x2 { M11: 0.0, M12: 1.0, M21: -1.0, M22: 0.0, M31: win_h(), M32: 0.0 },
        2 => Matrix3x2 { M11: 0.0, M12: 1.0, M21: 1.0, M22: 0.0, M31: 0.0, M32: 0.0 },
        _ => mat::ident(),
    }
}
fn rect_to_win(r: RectF) -> RectF {
    let (a, b) = (to_win(r.left, r.top), to_win(r.right, r.bottom));
    rf(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
}
/// um quadrado do sistema do Dock em pé na janela (ícones não giram)
fn up(r: RectF) -> RectF {
    let c = to_win((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
    let (w, h) = ((r.right - r.left) / 2.0, (r.bottom - r.top) / 2.0);
    rf(c.x - w, c.y - h, c.x + w, c.y + h)
}
fn to_screen(x: f32, y: f32) -> POINT {
    let (s, k) = (strip(), sc());
    let p = to_win(x, y);
    POINT { x: s.left + (p.x * k).round() as i32, y: s.top + (p.y * k).round() as i32 }
}
fn to_screen_rect(local: RectF) -> RECT {
    let (s, k) = (strip(), sc());
    let r = rect_to_win(local);
    RECT { left: s.left + (r.left * k).round() as i32, top: s.top + (r.top * k).round() as i32, right: s.left + (r.right * k).round() as i32, bottom: s.top + (r.bottom * k).round() as i32 }
}
fn screen_to_local(p: POINT) -> Ponto {
    let (s, k) = (strip(), sc());
    to_local((p.x - s.left) as f32 / k, (p.y - s.top) as f32 / k)
}
/// coordenada de tela que cresce para dentro da tela (arrastar o separador muda o tamanho)
fn inward(c: POINT) -> i32 {
    match pos() {
        1 => c.x,
        2 => -c.x,
        _ => -c.y,
    }
}
/// muitos apps abertos: o Dock encolhe para caber na tela (como no Mac)
fn fit_tile() {
    d().tile = d().tile_want;
    let w = axis_len() - 16.0;
    let mut units = 0.0;
    for it in &d().items {
        units += if it.kind == Kind::Sep { sep_w() / d().tile } else { slot() / d().tile };
    }
    units += 2.0 * pad_x() / d().tile;
    if units > 0.0 && d().tile * units > w {
        d().tile = (w / units).max(16.0);
    }
}
fn build_items() {
    let st = d();
    st.items.clear();
    let l = apps::list();
    for (i, a) in l.iter().enumerate() {
        if !(a.finder && !st.mostra_finder && a.wins.is_empty()) {
            st.items.push(It::new(Kind::App, i as i32));
        }
        if a.finder && !leo() && st.mostra_launchpad {
            st.items.push(It::new(Kind::Launchpad, -1));
        }
    }
    // quem entrou e quem saiu desde a última vez
    let now0 = anim::now();
    let cur: Vec<(String, bool)> = l.iter().map(|a| (a.id.clone(), a.mac)).collect();
    if st.built_once && !st.dragging {
        for (id, _) in &cur {
            if !st.prev_apps.iter().any(|p| &p.0 == id) {
                st.app_in.insert(id.clone(), now0);
            }
        }
        for (k, p) in st.prev_apps.iter().enumerate() {
            if !cur.iter().any(|c| c.0 == p.0) && !st.ghosts.iter().any(|g| g.id == p.0) {
                st.ghosts.push(Ghost { id: p.0.clone(), mac: p.1, t0: now0, pos: k });
            }
        }
    }
    st.built_once = true;
    st.prev_apps = cur;
    st.app_in.retain(|_, t| now0 - *t <= SLOT_MS + 30.0);
    st.ghosts.retain(|g| now0 - g.t0 <= SLOT_MS + 30.0);
    for gi in 0..st.ghosts.len() {
        let mut seen = 0;
        let mut at = st.items.len();
        for (k, it) in st.items.iter().enumerate() {
            if it.kind != Kind::App {
                continue;
            }
            if seen >= st.ghosts[gi].pos {
                at = k;
                break;
            }
            seen += 1;
        }
        let mut g = It::new(Kind::Ghost, -1);
        g.ghost = gi as i32;
        st.items.insert(at, g);
    }
    // issue #49: os abertos que não estão no Dock ficam depois de uma divisória
    if st.separa_abertos && !leo() {
        let mut tem_fixo = false;
        for k in 0..st.items.len() {
            if st.items[k].kind != Kind::App {
                continue;
            }
            let a = &l[st.items[k].app as usize];
            if a.pinned || a.finder {
                tem_fixo = true;
                continue;
            }
            if tem_fixo {
                st.items.insert(k, It::new(Kind::Sep, -1));
            }
            break;
        }
    }
    if st.mostra_sep || leo() {
        st.items.push(It::new(Kind::Sep, -1));
    }
    if leo() {
        st.items.push(It::new(Kind::Launchpad, -1)); // Leopard: a pasta Aplicativos à direita, como as Pilhas do 10.5
    }
    if shell::setting("dock_downloads", "1") != "0" {
        st.items.push(It::new(Kind::Downloads, -1));
    }
    // as pastas do usuário (dock-pastas.txt), entre o Downloads e as minimizadas (issue #108)
    for k in 0..folders().len() {
        let mut fi = It::new(Kind::Folder, -1);
        fi.folder = k as i32;
        st.items.push(fi);
    }
    // minimizadas: as que continuam ficam na ordem; as novas entram no fim
    let mut mins: Vec<(HWND, i32)> = Vec::new();
    for (i, a) in l.iter().enumerate() {
        for w in &a.wins {
            if w.minimized && !revelar::owns(w.hwnd) && genio::phase(w.hwnd) != 2 && !apps::is_hidden(w.hwnd) {
                mins.push((w.hwnd, i as i32));
            }
        }
    }
    let now = anim::now();
    for (i, a) in l.iter().enumerate() {
        for w in &a.wins {
            if genio::phase(w.hwnd) == 2 && !st.leave.contains_key(&(w.hwnd.0 as isize)) {
                st.leave.insert(w.hwnd.0 as isize, (now, i as i32));
            }
        }
    }
    st.leave.retain(|_, v| now - v.0 <= SLOT_MS + 30.0);
    for (mh, _) in &mins {
        st.appear.entry(mh.0 as isize).or_insert(now);
    }
    st.appear.retain(|k, _| mins.iter().any(|m| m.0 .0 as isize == *k));
    let in_mins = |h: HWND| mins.iter().find(|m| m.0 == h).map(|m| m.1).unwrap_or(-1);
    let mut keep: Vec<HWND> = st.min_order.iter().copied().filter(|h| in_mins(*h) >= 0 || st.leave.contains_key(&(h.0 as isize))).collect();
    for (mh, _) in &mins {
        if !keep.contains(mh) {
            keep.push(*mh);
        }
    }
    st.min_order = keep;
    if st.min_no_icone {
        st.min_order.clear();
    }
    for h in st.min_order.clone() {
        let ai = in_mins(h);
        let mut it = It::new(Kind::MinWin, if ai >= 0 { ai } else { st.leave.get(&(h.0 as isize)).map(|v| v.1).unwrap_or(-1) });
        it.win = h;
        it.leaving = ai < 0;
        if it.app >= 0 && (it.app as usize) < l.len() {
            st.items.push(it);
        }
    }
    let order = st.min_order.clone();
    st.thumbs.retain(|k, th| {
        let keep = order.iter().any(|h| h.0 as isize == *k);
        if !keep {
            unsafe {
                let _ = DwmUnregisterThumbnail(*th);
            }
        }
        keep
    });
    st.items.push(It::new(Kind::Trash, -1));
    pedir_lixeira();
    fit_tile();
}
/// posições e tamanhos (com ampliação), centralizado na tela
fn layout() {
    let st = d();
    let w = axis_len();
    let slot = slot();
    let mut base = pad_x();
    let mut c0 = Vec::new();
    for it in &st.items {
        let wd = if it.kind == Kind::Sep { sep_w() } else { slot };
        c0.push(base + wd / 2.0);
        base += wd;
    }
    base += pad_x();
    let left0 = (w - base) / 2.0;
    // Tahoe: curva cos² com alcance de ~3,5 ícones para cada lado
    let (m, r) = (st.large / st.tile, if tahoe() { 3.5 } else { 2.6 });
    let mut wv = Vec::new();
    let mut total = pad_x() * 2.0;
    // issue #532: a largura com a ampliação inteira (o fundo é outra janela e chega um quadro depois dos ícones: na
    // entrada da ampliação ele já nasce do tamanho final e os ícones crescem por dentro dele, sem sair pela borda)
    let mut total_cheio = pad_x() * 2.0;
    let mx = if st.mouse_x >= 0.0 { st.mouse_x } else { st.last_mouse_x };
    for i in 0..st.items.len() {
        let mut s = 1.0;
        let mut s_cheio = 1.0;
        let kind = st.items[i].kind;
        if st.magnify && mx >= 0.0 && st.mag_amt > 0.001 && kind != Kind::Sep && !st.dragging {
            let dd = (mx - (left0 + c0[i])).abs() / slot;
            if dd < r {
                let k = (dd / r * std::f32::consts::PI / 2.0).cos();
                s = 1.0 + (m - 1.0) * k * k * st.mag_amt;
                s_cheio = 1.0 + (m - 1.0) * k * k;
            }
        }
        let mut sep_s = 1.0;
        let mut sep_cheio = 1.0;
        if tahoe() && st.magnify && mx >= 0.0 && st.mag_amt > 0.001 && kind == Kind::Sep && !st.dragging {
            let dd = (mx - (left0 + c0[i])).abs() / slot;
            if dd < r {
                let k = (dd / r * std::f32::consts::PI / 2.0).cos();
                sep_s = 1.0 + (40.0 / 31.0 - 1.0) * k * k * st.mag_amt;
                sep_cheio = 1.0 + (40.0 / 31.0 - 1.0) * k * k;
            }
        }
        st.items[i].size = if kind == Kind::Sep { 0.0 } else { st.tile * s };
        let it = st.items[i];
        let fator = if kind == Kind::MinWin { slot_factor(&it) } else { app_factor(&it) };
        wv.push(if kind == Kind::Sep { sep_w() * sep_s } else { slot * s * fator });
        total += *wv.last().unwrap();
        total_cheio += if kind == Kind::Sep { sep_w() * sep_cheio } else { slot * s_cheio * fator };
    }
    // arrastando um app fixo: os outros abrem espaço ao vivo onde ele cairia
    let mut order: Vec<usize> = (0..st.items.len()).collect();
    let l = apps::list();
    // App aberto ou recente (depois da divisória) também: levado para cima dos fixos, abre o espaço e, solto ali, fica
    // fixo nesse lugar (como no Mac). Longe dos fixos ele fica onde está.
    let drag = if st.dragging && st.press >= 0 && (st.press as usize) < st.items.len() && st.items[st.press as usize].kind == Kind::App && !l[st.items[st.press as usize].app as usize].finder { st.press } else { -1 };
    let drag_fixo = drag >= 0 && l[st.items[drag as usize].app as usize].pinned;
    st.drag_to = -1;
    if drag >= 0 {
        let du = drag as usize;
        order.retain(|&x| x != du);
        total -= wv[du];
        let mut longe = false; // não fixo e o ponteiro fora da área dos fixos: sem espaço aberto
        if !drag_fixo && !st.drag_out {
            let mut xx = (w - total - wv[du]) / 2.0 + pad_x();
            let mut fim_fixos = -1.0f32;
            for &oi in &order {
                let it = &st.items[oi];
                xx += wv[oi];
                if it.kind == Kind::App && (l[it.app as usize].pinned || l[it.app as usize].finder) {
                    fim_fixos = xx;
                }
            }
            longe = fim_fixos < 0.0 || st.mouse_x > fim_fixos + wv[du] * 0.5;
        }
        if longe || (st.drag_out && !drag_fixo) {
            order.insert(du.min(order.len()), du);
            total += wv[du];
        } else if !st.drag_out {
            let mut xx = (w - total - wv[du]) / 2.0 + pad_x();
            let (mut p, mut first_pinned, mut last_pinned) = (-1i32, -1i32, -1i32);
            for (k, &oi) in order.iter().enumerate() {
                let it = &st.items[oi];
                let pinned = it.kind == Kind::App && l[it.app as usize].pinned && !l[it.app as usize].finder;
                if pinned {
                    if first_pinned < 0 {
                        first_pinned = k as i32;
                    }
                    last_pinned = k as i32;
                }
                let c = xx + wv[oi] / 2.0;
                if p < 0 && pinned && st.mouse_x < c {
                    p = k as i32;
                }
                xx += wv[oi];
            }
            if first_pinned < 0 {
                first_pinned = order.len() as i32 - 1;
                last_pinned = first_pinned;
            }
            if p < 0 {
                p = last_pinned + 1;
            }
            p = p.clamp(first_pinned, last_pinned + 1);
            order.insert(p as usize, du);
            total += wv[du];
            let from = st.items[du].app;
            let pu = p as usize;
            st.drag_to = if p > first_pinned {
                let prev = st.items[order[pu - 1]].app;
                prev + (prev < from) as i32
            } else if pu + 1 < order.len() && st.items[order[pu + 1]].kind == Kind::App {
                let nx = st.items[order[pu + 1]].app;
                nx - (nx > from) as i32
            } else {
                from
            };
        }
    }
    let mut x = (w - total) / 2.0 + pad_x();
    for &i in &order {
        let target = x + wv[i] / 2.0;
        let it = &mut st.items[i];
        it.cx = if st.dragging && it.cx > 0.0 { it.cx + (target - it.cx) * 0.35 } else { target };
        x += wv[i];
    }
    if drag >= 0 && st.drag_out {
        st.items[drag as usize].cx = -1000.0;
    }
    let h = win_h();
    let hide = (1.0 - anim::ease_in_out(st.reveal)) * (st.tile + pad_top() + pad_bottom() + margin() + 2.0);
    let bottom = h - margin() + hide;
    let largura = if st.magnify && st.mouse_x >= 0.0 && st.mag_amt < 0.999 && !st.dragging { total.max(total_cheio) } else { total };
    st.bg = rf((w - largura) / 2.0, bottom - (st.tile + pad_top() + pad_bottom()), (w + largura) / 2.0, bottom);
}
fn reset_bmps(rt: &ID2D1RenderTarget) {
    let k = ui::chave_alvo(rt);
    if d().bmp_rt != k {
        d().bmps.clear();
        d().bmp_rt = k;
    }
}
/// ícone do pacote por nome (Downloads, Lixeira, Launchpad), em cache por render target
fn pack_bitmap(rt: &ID2D1RenderTarget, name: &str) -> Option<ID2D1Bitmap> {
    reset_bmps(rt);
    // as pastas e a Lixeira não seguem o estilo dos ícones (como no macOS 26); no Transparente escuro ficam cinza
    let keep = name.starts_with("folder") || name.starts_with("trash");
    let gray = keep && ui::icon_style() == "transparente" && ui::dark();
    let st = if keep { "padrao".to_string() } else { ui::icon_style() };
    let key = format!("pack:{}:{name}", if keep { st.clone() + if gray { "/cinza" } else { "" } } else { ui::icon_style_key() });
    if let Some(b) = d().bmps.get(&key) {
        return b.clone();
    }
    let path = ui::pack_icon(name);
    let mut b = None;
    if let Some(mut img) = if path.is_empty() { None } else { ui::load_png(&path) } {
        ui::style_icon(img.w, img.h, &mut img.px, &st);
        if gray {
            for p in img.px.chunks_exact_mut(4) {
                let l = ((0.2126 * p[2] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[0] as f64) * 0.92).min(255.0).round() as u8;
                let v = l.min(p[3]);
                p[0] = v;
                p[1] = v;
                p[2] = v;
            }
        }
        b = ui::bitmap(rt, img.w, img.h, &img.px);
    }
    d().bmps.insert(key, b.clone());
    b
}
// ---- Downloads "como Pilha": os arquivos mais novos empilhados em vez da pasta (imagens lidas numa thread)
static STACK_NEW: Mutex<Option<Vec<(String, ui::Img)>>> = Mutex::new(None);
static STACK_BUSY: AtomicBool = AtomicBool::new(false);
fn stack_mode() -> bool {
    shell::setting("pilha_exibir", "pilha") == "pilha"
}
fn refresh_stack(px: i32) {
    let now = unsafe { GetTickCount() };
    if STACK_BUSY.load(Ordering::Relaxed) || (d().stack_at != 0 && now.wrapping_sub(d().stack_at) < 4000) {
        return;
    }
    d().stack_at = now.max(1);
    let paths = pilhas::recentes(3);
    if paths == d().stack_paths {
        return;
    }
    d().stack_paths = paths.clone();
    let carrega = move || -> Vec<(String, ui::Img)> { paths.iter().filter_map(|p| ui::file_image(p, px).map(|i| (p.clone(), i))).collect() };
    if shell::foto() {
        *STACK_NEW.lock().unwrap() = Some(carrega());
        return;
    }
    STACK_BUSY.store(true, Ordering::Relaxed);
    let w = d().icons.0 as isize;
    std::thread::spawn(move || unsafe {
        let co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let v = carrega();
        if co.is_ok() {
            CoUninitialize();
        }
        *STACK_NEW.lock().unwrap() = Some(v);
        STACK_BUSY.store(false, Ordering::Relaxed);
        if w != 0 {
            let _ = PostMessageW(HWND(w as *mut c_void), WM_DOCKSTACK, WPARAM(0), LPARAM(0));
        }
    });
}
/// a pilha no lugar do ícone (de trás para a frente: o mais novo por cima, um pouco girado cada um)
unsafe fn draw_stack(rt: &ID2D1RenderTarget, ir: RectF) -> bool {
    let st = ui::icon_style();
    let k = ui::chave_alvo(rt);
    if d().stack_rt != k || st != d().stack_style {
        for s in d().stack.iter_mut() {
            s.2 = None;
        }
        d().stack_rt = k;
        d().stack_style = st;
    }
    if let Some(v) = STACK_NEW.lock().unwrap().take() {
        d().stack = v.into_iter().map(|(p, i)| (p, i, None)).collect();
    }
    if d().stack.is_empty() {
        return false;
    }
    let (cx, cy, side) = ((ir.left + ir.right) / 2.0, (ir.top + ir.bottom) / 2.0, (ir.right - ir.left) * 0.86);
    const ROT: [f32; 3] = [0.0, -7.0, 6.0];
    let mut old = Matrix3x2::default();
    rt.GetTransform(&mut old);
    for i in (0..d().stack.len()).rev() {
        let s = &mut d().stack[i];
        if s.2.is_none() && !s.1.px.is_empty() {
            s.2 = ui::bitmap(rt, s.1.w, s.1.h, &s.1.px);
        }
        let Some(b) = &s.2 else { continue };
        let sz = b.GetSize();
        let kk = (side / sz.width).min(side / sz.height);
        let (w, h) = (sz.width * kk, sz.height * kk);
        let dy = i as f32 * side * 0.04;
        rt.SetTransform(&mat::mul(&mat::rot(ROT[i % 3], cx, cy), &old));
        rt.DrawBitmap(b, Some(&rf(cx - w / 2.0, cy - h / 2.0 - dy, cx + w / 2.0, cy + h / 2.0 - dy)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
    }
    rt.SetTransform(&old);
    true
}
/// o ícone já é um quadrado arredondado cheio (formato dos ícones do Mac)?
fn is_tile_shaped(w: u32, h: u32, px: &[u8]) -> bool {
    if w == 0 || h == 0 || px.len() < (w * h * 4) as usize {
        return true;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w as i32, h as i32, -1i32, -1i32);
    for y in 0..h {
        for x in 0..w {
            if px[((y * w + x) * 4 + 3) as usize] > 40 {
                x0 = x0.min(x as i32);
                x1 = x1.max(x as i32);
                y0 = y0.min(y as i32);
                y1 = y1.max(y as i32);
            }
        }
    }
    if x1 < 0 {
        return true;
    }
    let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    if bw / bh < 0.9 || bw / bh > 1.1 {
        return false;
    }
    let a = |fx: f32, fy: f32| {
        let (x, y) = (x0 + (fx * (bw - 1.0)) as i32, y0 + (fy * (bh - 1.0)) as i32);
        px[((y as u32 * w + x as u32) * 4 + 3) as usize]
    };
    [(0.5, 0.06), (0.06, 0.5), (0.94, 0.5), (0.5, 0.94), (0.5, 0.5)].iter().all(|q| a(q.0, q.1) >= 200)
}
/// Tahoe (issue #45): o ícone fora do formato vai para dentro do quadrado arredondado cinza (dock_icones_cinza)
/// ícone quadrado cheio de cantos vivos (Buzz, Affinity, capas de jogos): passava como "já no formato" e aparecia como
/// um quadrado reto no meio dos ícones arredondados (PR #262). Os cantos opacos da caixa do desenho denunciam; aí recorta
/// pelo mesmo quadrado arredondado do jail (raio 22,5%), com a borda suavizada.
fn arredonda_cantos(w: u32, h: u32, px: &mut [u8]) {
    let (w, h) = (w as i32, h as i32);
    let a = |px: &[u8], x: i32, y: i32| px[((y * w + x) * 4 + 3) as usize];
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
    for y in 0..h {
        for x in 0..w {
            if a(px, x, y) > 40 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < 0 {
        return;
    }
    let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let r = bw.min(bh) * 0.225;
    let d = 1.max((bw.min(bh) * 0.02) as i32); // um pouco para dentro do canto (borda serrilhada do ícone)
    let vivos = [(x0 + d, y0 + d), (x1 - d, y0 + d), (x0 + d, y1 - d), (x1 - d, y1 - d)].iter().filter(|&&(x, y)| a(px, x, y) > 200).count();
    if vivos < 3 {
        return; // já arredondado (ou de formato próprio)
    }
    let (cx, cy) = (x0 as f32 + bw / 2.0, y0 as f32 + bh / 2.0);
    for y in 0..h {
        for x in 0..w {
            let qx = ((x as f32 + 0.5 - cx).abs() - (bw / 2.0 - r)).max(0.0);
            let qy = ((y as f32 + 0.5 - cy).abs() - (bh / 2.0 - r)).max(0.0);
            let cov = (0.5 - ((qx * qx + qy * qy).sqrt() - r)).clamp(0.0, 1.0);
            if cov >= 1.0 {
                continue;
            }
            let o = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                px[o + c] = (px[o + c] as f32 * cov).round() as u8; // pré-multiplicado: tudo junto
            }
        }
    }
}
pub fn cela(w: u32, h: u32, px: &mut Vec<u8>) {
    if !tahoe() || shell::setting("dock_icones_cinza", "1") != "1" {
        return;
    }
    if is_tile_shaped(w, h, px) {
        arredonda_cantos(w, h, px);
        return;
    }
    *px = jail(w, h, px, ui::icon_style() == "escuro");
}
fn jail(w: u32, h: u32, src: &[u8], dark: bool) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    let (ww, hh) = (w as f32, h as f32);
    let r = ww * 0.225;
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let qx = ((px - ww / 2.0).abs() - (ww / 2.0 - r)).max(0.0);
            let qy = ((py - hh / 2.0).abs() - (hh / 2.0 - r)).max(0.0);
            let dd = (qx * qx + qy * qy).sqrt() - r;
            let cov = (0.5 - dd).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let t = py / hh;
            let c = if dark { 0.30 - 0.08 * t } else { 0.96 - 0.10 * t };
            let o = ((y * w + x) * 4) as usize;
            let v = (c * 255.0 * cov).round() as u8;
            out[o] = v;
            out[o + 1] = v;
            out[o + 2] = v;
            out[o + 3] = (255.0 * cov).round() as u8;
        }
    }
    let s = 0.70f32;
    let (ox, oy) = (ww * (1.0 - s) / 2.0, hh * (1.0 - s) / 2.0);
    for y in 0..h {
        for x in 0..w {
            let sx = (x as f32 + 0.5 - ox) / s - 0.5;
            let sy = (y as f32 + 0.5 - oy) / s - 0.5;
            if sx < -1.0 || sy < -1.0 || sx > ww || sy > hh {
                continue;
            }
            let (ix, iy) = (sx.floor() as i32, sy.floor() as i32);
            let (fx, fy) = (sx - ix as f32, sy - iy as f32);
            let mut acc = [0f32; 4];
            for k in 0..4 {
                let (xx, yy) = (ix + (k & 1), iy + (k >> 1));
                if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                    continue;
                }
                let wgt = (if k & 1 != 0 { fx } else { 1.0 - fx }) * (if k >> 1 != 0 { fy } else { 1.0 - fy });
                let p = ((yy as u32 * w + xx as u32) * 4) as usize;
                for c in 0..4 {
                    acc[c] += src[p + c] as f32 * wgt;
                }
            }
            let sa = acc[3] / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let o = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] + out[o + c] as f32 * (1.0 - sa)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}
/// menus abertos ficam por cima do Dock, como no Mac (depois de subir o Dock, os menus do Shell sobem de novo)
fn menus_por_cima() {
    unsafe {
        let mut menus = Vec::new();
        let mut w = GetTopWindow(None).unwrap_or_default();
        while !w.0.is_null() {
            if GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
                break;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == comum::windows::Win32::System::Threading::GetCurrentProcessId() && IsWindowVisible(w).as_bool() {
                let c = shell::class_name(w);
                if c == "MenuTahoePopup" || c == "MenuTestePopup" || c == "ShellMenuMac" {
                    menus.push(w);
                }
            }
            w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
        }
        for m in menus.iter().rev() {
            let _ = SetWindowPos(*m, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
fn icon_name(a: &App) -> String {
    if a.finder {
        "Finder".into()
    } else {
        a.name.clone()
    }
}
fn icon_exe(a: &App) -> String {
    if a.finder {
        String::new()
    } else if a.exe.is_empty() {
        a.id.clone()
    } else {
        a.exe.clone()
    }
}
fn custom_icon_path(a: &App) -> String {
    apps::custom_icon(&icon_name(a), &icon_exe(a))
}
/// o ícone próprio do Launchpad no Dock (Launchpad.png na pasta dos ícones próprios)
fn launchpad_proprio(rt: &ID2D1RenderTarget) -> Option<ID2D1Bitmap> {
    reset_bmps(rt);
    if let Some(b) = d().bmps.get("proprio:launchpad") {
        return b.clone();
    }
    if d().custom_icon.get("launchpad:") == Some(&false) {
        return None;
    }
    let f = apps::custom_icon("Launchpad", "");
    let img = if f.is_empty() { None } else { ui::load_png(&f) };
    d().custom_icon.insert("launchpad:".into(), img.is_some());
    let mut img = img?;
    let st = ui::icon_style();
    if st != "padrao" {
        ui::style_icon(img.w, img.h, &mut img.px, &st);
    }
    let b = ui::bitmap(rt, img.w, img.h, &img.px);
    d().bmps.insert("proprio:launchpad".into(), b.clone());
    b
}
fn icon_bitmap(rt: &ID2D1RenderTarget, a: &mut App) -> Option<ID2D1Bitmap> {
    reset_bmps(rt);
    let pk = format!("proprio:{}", a.id);
    if let Some(b) = d().bmps.get(&pk) {
        return b.clone();
    }
    if d().custom_icon.get(&a.id) != Some(&false) {
        let f = custom_icon_path(a);
        let img = if f.is_empty() { None } else { ui::load_png(&f) };
        d().custom_icon.insert(a.id.clone(), img.is_some());
        if let Some(mut img) = img {
            let st = ui::icon_style();
            if st != "padrao" {
                ui::style_icon(img.w, img.h, &mut img.px, &st);
            }
            let b = ui::bitmap(rt, img.w, img.h, &img.px);
            d().bmps.insert(pk, b.clone());
            if b.is_some() {
                return b;
            }
        }
    }
    // o App pode ser novo (fechou e abriu de novo): ensure_icon antes acerta o a.mac (issue #8)
    if a.icon.is_empty() {
        apps::ensure_icon(a, (d().large * sc()).min(256.0).round() as i32);
    }
    let jail_on = tahoe() && !a.mac && !a.finder && shell::setting("dock_icones_cinza", "1") == "1";
    let st = ui::icon_style();
    let key = format!("{}{}{}", ui::icon_style_key(), if jail_on { "|j:" } else { ":" }, a.id);
    if let Some(b) = d().bmps.get(&key) {
        return b.clone();
    }
    let mut base = a.icon.clone();
    if jail_on && !is_tile_shaped(a.iw, a.ih, &base) {
        base = jail(a.iw, a.ih, &base, st == "escuro");
    }
    if st != "padrao" {
        ui::style_icon(a.iw, a.ih, &mut base, &st);
    }
    let b = if base.is_empty() { None } else { ui::bitmap(rt, a.iw, a.ih, &base) };
    d().bmps.insert(key, b.clone());
    b
}
/// pulo do Mac: cada salto é uma parábola (sobe freando e desce acelerando)
fn bounce_offset(a: &App) -> f32 {
    let now = anim::tick();
    let hop = |ms: f64, period: f32| {
        let u = (ms / period as f64).rem_euclid(1.0) as f32;
        4.0 * u * (1.0 - u)
    };
    let t = d().tile;
    if a.launched_at != 0 && now - (a.launched_at as f64) < 8000.0 && shell::setting("animar_abertura", "1") == "1" {
        return -hop(now - a.launched_at as f64, 620.0) * t * 0.5;
    }
    if a.attention_at != 0 && now - (a.attention_at as f64) < 1860.0 {
        return -hop(now - a.attention_at as f64, 620.0) * t * 0.65;
    }
    if let Some(&n) = d().nudge.get(&a.id) {
        if now - (n as f64) < 620.0 {
            return -hop(now - n as f64, 620.0) * t * 0.45;
        }
    }
    0.0
}
/// ocultação inteligente: a janela do app em foco (ou um diálogo dela) cobre a área do Dock à mostra? (issue #38, #64)
fn window_over_dock() -> bool {
    let bg = d().bg;
    let dk = to_screen_rect(rf(bg.left, win_h() - (d().tile + pad_top() + pad_bottom() + margin()), bg.right, win_h()));
    if dk.right <= dk.left {
        return false;
    }
    unsafe {
        let fg = GetForegroundWindow();
        let mut fg_root = if fg.0.is_null() { HWND::default() } else { GetAncestor(fg, GA_ROOTOWNER) };
        let mesa_na_frente = !fg_root.0.is_null() && mesa::is_desk_class(&shell::class_name(fg_root));
        let mut top = HWND::default();
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() {
            let mut cl = 0u32;
            let ok = IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && !apps::is_shell_window(h) && !shell::nossa(h) && apps::is_app_window(h);
            if ok {
                let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cl as *mut _ as *mut c_void, 4);
                if cl == 0 && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
                    top = h;
                    break;
                }
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
        if !top.0.is_null() && mesa_na_frente {
            let recente = apps::of_window(top).is_some_and(|a| a.aberto_em != 0 && GetTickCount().wrapping_sub(a.aberto_em) <= 15000);
            if !recente {
                top = HWND::default();
            }
        }
        if !top.0.is_null() {
            fg_root = GetAncestor(top, GA_ROOTOWNER);
        } else if mesa_na_frente {
            return false;
        }
        if fg_root.0.is_null() || apps::is_shell_window(fg_root) || shell::nossa(fg_root) {
            return false;
        }
        struct C {
            dk: RECT,
            hit: bool,
            raiz: HWND,
        }
        unsafe extern "system" fn cb(h: HWND, p: LPARAM) -> BOOL {
            let c = &mut *(p.0 as *mut C);
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || apps::is_shell_window(h) || shell::nossa(h) || GetAncestor(h, GA_ROOTOWNER) != c.raiz {
                return TRUE;
            }
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let app = apps::is_app_window(h);
            if !app && (GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0) {
                return TRUE;
            }
            if !app {
                let mut cl = 0u32;
                let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cl as *mut _ as *mut c_void, 4);
                if cl != 0 {
                    return TRUE;
                }
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut c_void, std::mem::size_of::<RECT>() as u32).is_err() {
                let _ = GetWindowRect(h, &mut r);
            }
            let mut x = RECT::default();
            if IntersectRect(&mut x, &r, &c.dk).as_bool() {
                c.hit = true;
                return FALSE;
            }
            TRUE
        }
        let mut c = C { dk, hit: false, raiz: fg_root };
        let _ = EnumWindows(Some(cb), LPARAM(&mut c as *mut _ as isize));
        c.hit
    }
}
/// esconder agora? sempre (ocultação comum) ou só com janela por cima (inteligente); o mouse na borda mostra
fn want_hidden() -> bool {
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    let mon = monitor();
    let k = sc();
    let along = if vert() { c.y >= mon.top && c.y < mon.bottom } else { c.x >= mon.left && c.x < mon.right };
    let dist = match pos() {
        1 => c.x - mon.left,
        2 => mon.right - 1 - c.x,
        _ => mon.bottom - 1 - c.y,
    };
    let bg = d().bg;
    let near_edge = along && dist >= 0 && (dist <= 1 || (d().reveal > 0.5 && dist < ((bg.bottom - bg.top + 30.0) * k) as i32));
    let now = unsafe { GetTickCount() };
    if d().smart && now.wrapping_sub(d().cover_at) >= 100 {
        d().cover_at = now;
        d().covered = window_over_dock();
    }
    (!d().smart || d().covered) && !near_edge && d().press < 0
}
fn animating() -> bool {
    let now = unsafe { GetTickCount() };
    for a in apps::list().iter() {
        if (a.launched_at != 0 && now.wrapping_sub(a.launched_at) < 8000) || (a.attention_at != 0 && now.wrapping_sub(a.attention_at) < 1800) {
            return true;
        }
    }
    if d().nudge.values().any(|t| now.wrapping_sub(*t) < 640) {
        return true;
    }
    let nw = anim::now();
    if d().ghosts.iter().any(|g| nw - g.t0 < SLOT_MS + 20.0) || d().app_in.values().any(|t| nw - t < SLOT_MS + 20.0) {
        return true;
    }
    if d().poof.t0 > 0.0 && nw - d().poof.t0 < POOF_MS {
        return true;
    }
    if d().magnify && ((d().mouse_x >= 0.0 && d().mag_amt < 0.999) || (d().mouse_x < 0.0 && d().mag_amt > 0.001)) {
        return true;
    }
    if d().items.iter().any(|it| it.kind == Kind::MinWin && (it.leaving || slot_factor(it) < 0.999 || genio::busy(it.win))) {
        return true;
    }
    d().dragging || (d().autohide && ((d().hidden && d().reveal > 0.0) || (!d().hidden && d().reveal < 1.0)))
}
fn label(it: &It) -> String {
    let l = apps::list();
    match it.kind {
        Kind::App => apps::nome_visivel(&icon_name(&l[it.app as usize]), &icon_exe(&l[it.app as usize])),
        Kind::MinWin => {
            let t = shell::window_text(it.win);
            if t.is_empty() {
                apps::nome_visivel(&icon_name(&l[it.app as usize]), &icon_exe(&l[it.app as usize]))
            } else {
                t
            }
        }
        Kind::Downloads => "Downloads".into(),
        Kind::Folder => folder_at(&it).map(|p| folder_name(&p)).unwrap_or_default(),
        Kind::Launchpad => {
            if leo() {
                tr("Aplicativos")
            } else {
                "Launchpad".into()
            }
        }
        Kind::Trash => tr("Lixeira"),
        _ => String::new(),
    }
}
/// a tinta do vidro do Dock (Composição e foto)
fn glass_tint() -> Cor {
    let dark = ui::dark();
    let mut tint = if dark { col(0.13, 0.14, 0.15, 0.50) } else { col(0.98, 0.98, 0.99, 0.38) };
    // Tahoe: medido no guia (seções 52 e 60): 39 % de um cinza 0,28 (escuro) / 0,56 (claro) por cima do desfoque
    if tahoe() {
        tint = if dark { col(0.28, 0.28, 0.29, 0.39) } else { col(0.56, 0.56, 0.57, 0.39) };
    }
    match d().vidro_cor {
        1 => tint = col(0.97, 0.97, 0.98, tint.a),
        2 => tint = col(0.10, 0.10, 0.11, tint.a),
        3 => {
            let ac = ui::accent();
            tint = col(ac.r, ac.g, ac.b, tint.a);
        }
        _ => {}
    }
    if d().vidro_opac >= 0.0 {
        tint.a = d().vidro_opac;
    }
    tint
}
fn paint_back() {
    let st = d();
    let k = sc();
    let bgs = to_screen_rect(st.bg);
    let (mut x, mut y, mut w, mut h) = (bgs.left, bgs.top, bgs.right - bgs.left, bgs.bottom - bgs.top);
    unsafe {
        if st.reveal <= 0.01 || leo() {
            let _ = ShowWindow(st.back, SW_HIDE);
            st.last_bg = rf(0.0, 0.0, 0.0, 0.0);
            return;
        }
        let same = st.bg.left == st.last_bg.left && st.bg.top == st.last_bg.top && st.bg.right == st.last_bg.right && st.bg.bottom == st.last_bg.bottom;
        if same && IsWindowVisible(st.back).as_bool() {
            return;
        }
        st.last_bg = st.bg;
        let rad = dock_radius();
        if st.glass {
            let _ = SetWindowPos(st.back, if st.thumb_wnd.0.is_null() { st.icons } else { st.thumb_wnd }, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            backdrop::set(st.back, w as f32, h as f32, rad * k, glass_tint());
            return;
        }
        // sem a Composição: acrílico com o canto de 8 do DWM, encolhido para caber dentro da curva
        let inn = if rad > 8.0 { ((rad - 8.0) * k * 0.293).ceil() as i32 + 1 } else { 0 };
        x += inn;
        y += inn;
        w -= 2 * inn;
        h -= 2 * inn;
        let _ = SetWindowPos(st.back, if st.thumb_wnd.0.is_null() { st.icons } else { st.thumb_wnd }, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let Some(rt) = ui::begin(&mut st.sb, w, h, k) else { return };
        let dark = ui::dark();
        let mut fill = if dark { col(0.11, 0.11, 0.12, 0.30) } else { col(1.0, 1.0, 1.0, 0.20) };
        match st.vidro_cor {
            1 => fill = col(1.0, 1.0, 1.0, fill.a),
            2 => fill = col(0.10, 0.10, 0.11, fill.a),
            3 => {
                let ac = ui::accent();
                fill = col(ac.r, ac.g, ac.b, fill.a);
            }
            _ => {}
        }
        if st.vidro_opac >= 0.0 {
            fill.a = st.vidro_opac;
        }
        if let Ok(br) = rt.CreateSolidColorBrush(&fill, None) {
            rt.FillRectangle(&rf(0.0, 0.0, w as f32 / k, h as f32 / k), &br);
        }
        ui::end(&mut st.sb, false, POINT::default());
    }
}
/// onde fica a miniatura de uma janela minimizada (pt, na janela dos ícones, em pé)
fn min_thumb_rect(it: &It, baseline: f32) -> RectF {
    let bx = it.size * 0.92;
    let (mut ww, mut wh) = (16.0f32, 10.0f32);
    unsafe {
        let mut got = false;
        if let Some(&th) = d().thumbs.get(&(it.win.0 as isize)) {
            if let Ok(sz) = DwmQueryThumbnailSourceSize(th) {
                if sz.cx > 0 && sz.cy > 0 {
                    ww = sz.cx as f32;
                    wh = sz.cy as f32;
                    got = true;
                }
            }
        }
        if !got {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(it.win, &mut wp).is_ok() {
                let r = wp.rcNormalPosition;
                if r.right > r.left {
                    ww = (r.right - r.left) as f32;
                    wh = (r.bottom - r.top) as f32;
                }
            }
        }
    }
    let k = (bx / ww).min(bx / wh);
    let (w, h) = (ww * k, wh * k);
    let c = to_win(it.cx, baseline - it.size / 2.0);
    rf(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0)
}
/// miniaturas do DWM das minimizadas, na janela própria entre o fundo e a dos ícones
fn update_thumbs(baseline: f32) {
    let st = d();
    if st.thumb_wnd.0.is_null() {
        return;
    }
    let (k, strip) = (sc(), strip());
    let mut rects: Vec<(HWND, RECT)> = Vec::new();
    let show = !st.fullscreen && st.reveal > 0.5;
    unsafe {
        for it in st.items.clone().iter().filter(|it| it.kind == Kind::MinWin) {
            if !slot_settled(it) {
                if let Some(&th) = st.thumbs.get(&(it.win.0 as isize)) {
                    let tp = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: FALSE, ..Default::default() };
                    let _ = DwmUpdateThumbnailProperties(th, &tp);
                }
                continue;
            }
            if !st.thumbs.contains_key(&(it.win.0 as isize)) {
                if let Ok(th) = DwmRegisterThumbnail(st.thumb_wnd, it.win) {
                    st.thumbs.insert(it.win.0 as isize, th);
                }
            }
            let r = min_thumb_rect(it, baseline);
            let px = RECT { left: strip.left + (r.left * k).round() as i32, top: strip.top + (r.top * k).round() as i32, right: strip.left + (r.right * k).round() as i32, bottom: strip.top + (r.bottom * k).round() as i32 };
            rects.push((it.win, px));
        }
        if rects.is_empty() || !show {
            let _ = ShowWindow(st.thumb_wnd, SW_HIDE);
            return;
        }
        // PR #175: a janela fica sempre com a faixa inteira, como a dos ícones (cuja imagem nunca é recriada, então nada
        // pisca). Antes ela era redimensionada para a caixa das miniaturas a cada quadro da ampliação e as miniaturas do DWM
        // piscavam (o resize da janela hospedeira faz o DWM redesenhar em branco por um quadro). O clique continua passando
        // (WM_NCHITTEST = HTTRANSPARENT), por isso cobrir a faixa toda não atrapalha.
        let mut cur = RECT::default();
        let _ = GetWindowRect(st.thumb_wnd, &mut cur);
        if !IsWindowVisible(st.thumb_wnd).as_bool() || cur.left != strip.left || cur.top != strip.top || cur.right != strip.right || cur.bottom != strip.bottom {
            let _ = SetWindowPos(st.thumb_wnd, st.icons, strip.left, strip.top, strip.right - strip.left, strip.bottom - strip.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        // O HTTRANSPARENT só passa o clique para janelas da mesma thread: cobrindo a faixa inteira, a janela engolia os
        // cliques dos outros programas logo acima do Dock (teste ao vivo, 27/11/2026). A região da janela fica só nas
        // miniaturas (o tamanho da janela não muda, então nada pisca); fora delas o clique vai para quem está embaixo.
        {
            static ULTIMA: Global<Vec<RECT>> = Global::new(Vec::new());
            let agora: Vec<RECT> = rects.iter().map(|(_, px)| RECT { left: px.left - strip.left, top: px.top - strip.top, right: px.right - strip.left, bottom: px.bottom - strip.top }).collect();
            let ult = ULTIMA.get();
            let igual = ult.len() == agora.len() && ult.iter().zip(&agora).all(|(a, b)| a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom);
            if !igual {
                let rgn = CreateRectRgn(0, 0, 0, 0);
                for r in &agora {
                    let p = CreateRectRgn(r.left, r.top, r.right, r.bottom);
                    let _ = CombineRgn(rgn, rgn, p, RGN_OR);
                    let _ = DeleteObject(p);
                }
                let _ = SetWindowRgn(st.thumb_wnd, rgn, true); // a janela fica dona da região
                *ult = agora;
            }
        }
        for (w, px) in rects {
            let Some(&th) = st.thumbs.get(&(w.0 as isize)) else { continue };
            let tp = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: px.left - strip.left, top: px.top - strip.top, right: px.right - strip.left, bottom: px.bottom - strip.top },
                fVisible: TRUE,
                opacity: 255,
                fSourceClientAreaOnly: FALSE,
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(th, &tp);
        }
    }
}
// ---- badge vermelho (número de avisos): notificações do app depois da última vez que ele esteve na frente, ou "(3)"
fn now_ft() -> i64 {
    unsafe {
        let f = GetSystemTimeAsFileTime();
        (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64
    }
}
fn badge_count(a: &App) -> i32 {
    if a.finder {
        return 0;
    }
    let mut title = 0;
    for w in &a.wins {
        let t: Vec<char> = w.title.chars().collect();
        if t.len() > 2 && t[0] == '(' {
            if let Some(e) = t.iter().position(|&c| c == ')') {
                if e > 1 && e < 6 && t[1..e].iter().all(|c| c.is_ascii_digit()) {
                    title = title.max(t[1..e].iter().collect::<String>().parse().unwrap_or(0));
                }
            }
        }
    }
    let since = d().shell_start.max(d().seen.get(&a.id).copied().unwrap_or(0));
    let name = a.name.to_lowercase();
    let mut stem = a.exe.rsplit('\\').next().unwrap_or("").to_string();
    if stem.len() > 4 {
        stem.truncate(stem.len() - 4);
    }
    static CACHE: Global<(Vec<notificacoes::Brief>, u32)> = Global::new((Vec::new(), 0));
    let c = CACHE.get();
    let now = unsafe { GetTickCount() };
    if now.wrapping_sub(c.1) > 300 {
        c.0 = notificacoes::recentes();
        c.1 = now;
    }
    let toasts = c
        .0
        .iter()
        .filter(|n| n.time > since)
        .filter(|n| {
            let (app, au) = (n.app.to_lowercase(), n.aumid.to_lowercase());
            (!name.is_empty() && app == name) || a.id == format!("aumid:{au}") || (stem.len() >= 4 && (app == stem || au.contains(&stem)))
        })
        .count() as i32;
    title.max(toasts).max(sistema_count(a))
}
/// O número do próprio app, como na barra de tarefas do Windows (selos.rs): o badge dos apps do pacote (WhatsApp) e o
/// número no texto do ícone da bandeja do mesmo .exe (Telegram). Ajuste dock_contadores=1 liga (desligado por padrão).
fn sistema_count(a: &App) -> i32 {
    if shell::setting("dock_contadores", "0") != "1" {
        return 0;
    }
    let mut n = 0;
    if let Some(au) = a.id.strip_prefix("aumid:") {
        n = crate::selos::do_app(au);
    }
    if !a.exe.is_empty() && !a.exe.contains("\\windowsapps\\") {
        static EXE: Global<Option<HashMap<isize, String>>> = Global::new(None);
        let cache = EXE.get().get_or_insert_with(HashMap::new);
        if cache.len() > 256 {
            cache.clear();
        }
        for t in crate::tray::icons() {
            if t.hidden || t.tip.is_empty() {
                continue;
            }
            let exe = cache
                .entry(t.hwnd.0 as isize)
                .or_insert_with(|| {
                    let mut pid = 0u32;
                    unsafe { GetWindowThreadProcessId(t.hwnd, Some(&mut pid)) };
                    apps::exe_of_pid(pid).to_lowercase()
                })
                .clone();
            if exe == a.exe {
                n = n.max(crate::selos::do_texto(&t.tip));
            }
        }
    }
    n
}
// Issue #357: o ícone do Calendário mostra o dia de hoje, como no Mac (o PNG do pacote traz uma data fixa). Por cima
// do corpo do ícone (80% do desenho do pacote): o fundo branco, o dia da semana em vermelho e o número grande.
fn is_calendar_app(a: &App) -> bool {
    if d().custom_icon.get(&a.id).copied().unwrap_or(false) {
        return false; // ícone escolhido pela pessoa fica como está
    }
    a.exe.to_lowercase().ends_with(&comum::nomes::EXE_CALENDAR.to_lowercase())
}
unsafe fn draw_calendar_date(rt: &ID2D1RenderTarget, br: &ID2D1SolidColorBrush, iw: RectF) {
    thread_local! {
        static TF: (IDWriteTextFormat, IDWriteTextFormat) = (
            ui::format(58.0, DWRITE_FONT_WEIGHT_LIGHT, false, DWRITE_TEXT_ALIGNMENT_CENTER),
            ui::format(17.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER),
        );
    }
    use comum::windows::Win32::Globalization::GetDateFormatEx;
    use comum::windows::Win32::System::SystemInformation::GetLocalTime;
    let st = GetLocalTime();
    let mut buf = [0u16; 32];
    let fmt = wz("ddd");
    let n = GetDateFormatEx(PCWSTR::null(), Default::default(), Some(&st), pc(&fmt), Some(&mut buf), PCWSTR::null());
    let mut sem = String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]).to_uppercase();
    if let Some(i) = sem.find('.') {
        sem.truncate(i); // "TER." -> "TER"
    }
    let dia = st.wDay.to_string();
    let w_ = iw.right - iw.left;
    let m = w_ * 0.10;
    let b = w_ - 2.0 * m;
    let body = rf(iw.left + m, iw.top + m, iw.right - m, iw.bottom - m);
    // pedido de 02/12/2026: com os ícones Escuros (ou Transparentes) do macOS 26/27 o calendário branco destoava no
    // Dock. Escuro: corpo grafite e número claro, como o Calendário escuro do Mac; Transparente/Tingido: vidro claro
    let estilo = ui::icon_style();
    let (corpo, semana, numero) = match estilo.as_str() {
        "escuro" => (col(0.11, 0.11, 0.12, 1.0), col(1.0, 0.27, 0.25, 1.0), col(0.96, 0.96, 0.97, 1.0)),
        // opaco: o ícone de vidro do pacote traz a data fixa gravada e ela aparecia por baixo (foto de 02/12/2026).
        // O cinza é o do corpo dos outros ícones de vidro: mais escuro no Tahoe, mais claro no Golden Gate
        "transparente" | "tingido" => {
            // o vidro dos vizinhos: quase preto no modo escuro, cinza médio no claro (fotos de 02/12/2026)
            let g = match (ui::dark(), crate::liquid::golden()) {
                (true, false) => 0.09,
                (true, true) => 0.11,
                (false, false) => 0.36,
                (false, true) => 0.40,
            };
            (col(g, g, g + 0.02, 1.0), col(1.0, 1.0, 1.0, 0.80), col(1.0, 1.0, 1.0, 0.96))
        }
        _ => (col(1.0, 1.0, 1.0, 1.0), col(0.96, 0.23, 0.21, 1.0), col(0.16, 0.16, 0.17, 1.0)),
    };
    br.SetColor(&corpo);
    let rrb = comum::rr(body, b * 0.225, b * 0.225);
    rt.FillRoundedRectangle(&rrb, br);
    if estilo == "transparente" || estilo == "tingido" {
        // a peça de vidro dos outros ícones Transparentes: brilho de cima para baixo e a borda clara (mais forte em cima)
        let (top, bot) = (pt(body.left, body.top), pt(body.left, body.bottom));
        if let Some(g) = gradient(rt, top, bot, &[(0.0, col(1.0, 1.0, 1.0, 0.16)), (0.45, col(1.0, 1.0, 1.0, 0.04)), (1.0, col(1.0, 1.0, 1.0, 0.0))]) {
            rt.FillRoundedRectangle(&rrb, &g);
        }
        let k = if ui::dark() { 0.45 } else { 1.0 }; // no escuro a borda dos vizinhos é bem discreta
        if let Some(g) = gradient(rt, top, bot, &[(0.0, col(1.0, 1.0, 1.0, 0.55 * k)), (0.5, col(1.0, 1.0, 1.0, 0.14 * k)), (1.0, col(1.0, 1.0, 1.0, 0.30 * k))]) {
            let rim = comum::rr(rf(body.left + 0.5, body.top + 0.5, body.right - 0.5, body.bottom - 0.5), b * 0.225 - 0.5, b * 0.225 - 0.5);
            rt.DrawRoundedRectangle(&rim, &g, (b * 0.012).max(1.0), None);
        }
    }
    let mut antes = Default::default();
    rt.GetTransform(&mut antes);
    let k = b / 100.0;
    let t = comum::windows::Foundation::Numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: body.left, M32: body.top };
    rt.SetTransform(&(t * antes));
    TF.with(|(tf_dia, tf_sem)| {
        br.SetColor(&semana);
        rt.DrawText(&w_str(&sem), tf_sem, &rf(0.0, 8.0, 100.0, 30.0), br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        br.SetColor(&numero);
        rt.DrawText(&w_str(&dia), tf_dia, &rf(0.0, 22.0, 100.0, 96.0), br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    });
    rt.SetTransform(&antes);
}
fn w_str(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
unsafe fn draw_badge(rt: &ID2D1RenderTarget, br: &ID2D1SolidColorBrush, ib: RectF, n: i32) {
    let body = ib.right - ib.left;
    let (cx, cy) = ((ib.left + ib.right) / 2.0, (ib.top + ib.bottom) / 2.0);
    // medidas da referência do Mac: círculo de ~44% do ícone, passando ~13% da borda à direita e ~10% para cima
    let dd = body * 0.44;
    let t = if n > 99 { "99+".to_string() } else { n.to_string() };
    let tf = ui::format(dd * 0.60, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_CENTER);
    let tw = ui::text_width(&tf, &t);
    let w = dd.max(tw + dd * 0.55);
    let (bx, by) = (cx + body / 2.0 + body * 0.13 - w / 2.0, cy - body / 2.0 - body * 0.10 + dd / 2.0);
    let r = rf(bx - w / 2.0, by - dd / 2.0, bx + w / 2.0, by + dd / 2.0);
    br.SetColor(&col(0.0, 0.0, 0.0, 0.18));
    rt.FillRoundedRectangle(&comum::rr(rf(r.left, r.top + dd * 0.04, r.right, r.bottom + dd * 0.06), dd / 2.0, dd / 2.0), br);
    br.SetColor(&col(1.0, 0.231, 0.188, 1.0));
    rt.FillRoundedRectangle(&comum::rr(r, dd / 2.0, dd / 2.0), br);
    let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    br.SetColor(&col(1.0, 1.0, 1.0, 1.0));
    let tw_ = w_(&t);
    rt.DrawText(&tw_, &tf, &rf(r.left, r.top - dd * 0.04, r.right, r.bottom - dd * 0.04), br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
}
fn w_(s: &str) -> Vec<u16> {
    comum::w(s)
}
unsafe extern "system" fn fg_event(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    each(|| fg_event_v(h, obj));
}
unsafe fn fg_event_v(h: HWND, obj: i32) {
    if obj != OBJID_WINDOW.0 || h.0.is_null() {
        return;
    }
    if let Some(a) = apps::of_window(h) {
        let had = badge_count(a) > 0;
        d().seen.insert(a.id.clone(), now_ft());
        if had {
            paint();
        }
    }
}
/// a etiqueta com o nome (sempre em pé): embaixo acima do ícone com a setinha; dos lados, ao lado dele
struct LabelBox {
    r: RectF,
    tri: [Ponto; 3],
    inn: Ponto,
    t: String,
}
fn label_geom(lab: i32) -> Option<LabelBox> {
    let st = d();
    if !st.rotulos || lab < 0 || lab as usize >= st.items.len() || st.items[lab as usize].kind == Kind::Sep || st.reveal <= 0.9 {
        return None;
    }
    let it = st.items[lab as usize];
    let tf = st.tf_label.clone()?;
    let mut t = label(&it);
    let mut tw = ui::text_width(&tf, &t) + 22.0;
    let th = 26.0;
    let baseline = st.bg.top + pad_top() + st.tile;
    if !vert() {
        let top = baseline - it.size - 14.0 - th;
        let r = rf(it.cx - tw / 2.0, top, it.cx + tw / 2.0, top + th);
        let (cx, ab) = (it.cx, r.bottom - 0.5);
        return Some(LabelBox { r, tri: [pt(cx - 7.0, ab), pt(cx, ab + 7.0), pt(cx + 7.0, ab)], inn: pt(0.0, 1.0), t });
    }
    const MAXW: f32 = 250.0;
    if tw > MAXW {
        while t.chars().count() > 1 && ui::text_width(&tf, &(t.clone() + "…")) + 22.0 > MAXW {
            t.pop();
        }
        t.push('…');
        tw = ui::text_width(&tf, &t) + 22.0;
    }
    let tip = to_win(it.cx, baseline - it.size - 7.5);
    let s = if pos() == 1 { 1.0 } else { -1.0 };
    let ab = tip.x + s * 7.0;
    let r = if s > 0.0 { rf(ab - 0.5, tip.y - th / 2.0, ab - 0.5 + tw, tip.y + th / 2.0) } else { rf(ab + 0.5 - tw, tip.y - th / 2.0, ab + 0.5, tip.y + th / 2.0) };
    Some(LabelBox { r, tri: [pt(ab, tip.y - 7.0), tip, pt(ab, tip.y + 7.0)], inn: pt(-s, 0.0), t })
}
unsafe fn gradient(rt: &ID2D1RenderTarget, a: Ponto, b: Ponto, stops: &[(f32, Cor)]) -> Option<ID2D1LinearGradientBrush> {
    let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: *c }).collect();
    let sc_ = rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
    rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b }, None, &sc_).ok()
}
unsafe fn path(pts: &[Ponto], filled: bool) -> Option<ID2D1PathGeometry> {
    let g = ui::d2d().CreatePathGeometry().ok()?;
    let sk = g.Open().ok()?;
    sk.BeginFigure(pts[0], if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
    sk.AddLines(&pts[1..]);
    sk.EndFigure(D2D1_FIGURE_END_CLOSED);
    sk.Close().ok()?;
    Some(g)
}
pub fn paint() {
    each(paint_v); // PR #355: em todos os Docks
}
fn paint_v() {
    let st = d();
    if !st.icons.0.is_null() && st.desligado && st.foto.is_none() {
        // Dock desligado (issue #179): tudo escondido, sem reserva na área de trabalho
        unsafe {
            for w in [st.icons, st.back, st.thumb_wnd] {
                if !w.0.is_null() {
                    let _ = ShowWindow(w, SW_HIDE);
                }
            }
        }
        return;
    }
    if (st.icons.0.is_null() && st.foto.is_none()) || st.fullscreen {
        if !st.thumb_wnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(st.thumb_wnd, SW_HIDE);
            }
        }
        return;
    }
    layout();
    let k = sc();
    let strip = strip();
    let (w, h) = (strip.right - strip.left, strip.bottom - strip.top);
    // janela justa no Dock; inteira (etiqueta e ampliação) só com o mouse em cima ou animando
    let active = st.mouse_x >= 0.0 || st.dragging || st.resizing || st.press >= 0 || st.drop_hit >= 0 || animating();
    let lbox = label_geom(if st.dragging { -1 } else { st.hover });
    let bgw = rect_to_win(st.bg);
    let mut want = RECT { left: (bgw.left * k).floor() as i32 - 2, top: (bgw.top * k).floor() as i32 - 2, right: (bgw.right * k).ceil() as i32 + 2, bottom: (bgw.bottom * k).ceil() as i32 + 2 };
    unsafe {
        if !st.icons.0.is_null() {
            // o vidro do Dock (px da janela) para os menus não passarem por cima dele
            let u16_ = |v: i32| v.clamp(0, 0xFFFF) as usize;
            let pk = u16_(want.left) | u16_(want.top) << 16 | u16_(want.right) << 32 | u16_(want.bottom) << 48;
            let _ = SetPropW(st.icons, w!("WacOSDockVidro"), HANDLE(pk as *mut c_void));
        }
    }
    let poofing = st.poof.t0 > 0.0 && anim::now() - st.poof.t0 < POOF_MS;
    if active && (!vert() || st.dragging || st.resizing || poofing) {
        want = RECT { left: 0, top: 0, right: w, bottom: h };
    } else if active {
        let head = (if st.magnify { st.large - st.tile } else { 0.0 }).max(st.tile * 0.7) + 8.0;
        let mut a = rect_to_win(rf(0.0, st.bg.top - head, axis_len(), win_h()));
        if let Some(l) = &lbox {
            a.left = a.left.min(l.r.left - 2.0);
            a.right = a.right.max(l.r.right + 2.0);
        }
        want = RECT { left: (a.left * k).floor() as i32, top: (a.top * k).floor() as i32, right: (a.right * k).ceil() as i32, bottom: (a.bottom * k).ceil() as i32 };
    }
    if let Some(p) = barra_rect() {
        // a barrinha também é desenhada (e recebe o mouse, que já mostra o Dock)
        let pw_ = rect_to_win(p);
        want.left = want.left.min((pw_.left * k).floor() as i32 - 1);
        want.top = want.top.min((pw_.top * k).floor() as i32 - 1);
        want.right = want.right.max((pw_.right * k).ceil() as i32 + 1);
        want.bottom = want.bottom.max((pw_.bottom * k).ceil() as i32 + 1);
    }
    want.left = want.left.max(0);
    want.right = want.right.min(w);
    want.top = want.top.max(0);
    want.bottom = want.bottom.min(h);
    if want.bottom <= want.top {
        want.bottom = want.top + 1;
    }
    if want.right <= want.left {
        want.right = want.left + 1;
    }
    // na foto: o vidro do fundo primeiro (no PC é a janela de baixo, desenhada pela Composição)
    if st.foto.is_some() && !leo() && st.reveal > 0.01 {
        if let Some(f) = ui::foto() {
            let r = to_screen_rect(st.bg);
            unsafe {
                f.dc.SetTransform(&mat::ident());
                backdrop::foto_vidro(&f.dc, rf(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32), dock_radius() * k, glass_tint());
            }
        }
    }
    st.gi.foto_pos = (strip.left as f32, strip.top as f32);
    let Some(dc) = ui::gpu_begin(&mut st.gi, w, h, k) else { return };
    let rt: ID2D1RenderTarget = dc.cast().unwrap();
    unsafe {
        paint_on(&rt, k, lbox);
    }
    ui::gpu_end(&mut st.gi);
    if st.foto.is_some() {
        return;
    }
    unsafe {
        let moved = want != st.win;
        if moved {
            // a janela fica sempre com a faixa inteira; só a região (onde ela recebe o mouse) muda
            let first = st.win.right <= st.win.left || st.win.bottom <= st.win.top;
            st.win = want;
            SetWindowRgn(st.icons, CreateRectRgn(want.left, want.top, want.right, want.bottom), true);
            let mut cur = RECT::default();
            let _ = GetWindowRect(st.icons, &mut cur);
            if first || cur != strip || !IsWindowVisible(st.icons).as_bool() {
                ui::gpu_offset(&st.gi, 0.0, 0.0);
                let _ = SetWindowPos(st.icons, HWND_TOPMOST, strip.left, strip.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                menus_por_cima();
            }
        }
    }
    paint_back();
    update_thumbs(st.bg.top + pad_top() + st.tile);
}
/// a barrinha da borda com o Dock oculto (ocultar automático ou inteligente): 1/3 da tela, centrada, a 4 pt da borda,
/// cinza clara translúcida; some enquanto o Dock aparece. Em coordenadas do Dock (de lado, vira vertical sozinha)
fn barra_rect() -> Option<RectF> {
    let st = d();
    if !st.autohide || !st.barra_oculto || st.desligado || st.reveal > 0.98 {
        return None;
    }
    let (ax, h) = (axis_len(), win_h());
    let (bw, bh) = ((ax / 3.0).max(80.0), 5.0);
    Some(rf((ax - bw) / 2.0, h - 4.0 - bh, (ax + bw) / 2.0, h - 4.0))
}
#[allow(unused_assignments)]
unsafe fn paint_on(rt: &ID2D1RenderTarget, k: f32, lbox: Option<LabelBox>) {
    let st = d();
    let mut base = Matrix3x2::default();
    rt.GetTransform(&mut base);
    let dock_t = mat::mul(&dock_matrix(), &base);
    rt.SetTransform(&dock_t);
    if let Some(p) = barra_rect() {
        // a barrinha some conforme o Dock aparece
        let a = (1.0 - st.reveal).clamp(0.0, 1.0);
        if let Ok(b) = rt.CreateSolidColorBrush(&col(0.86, 0.86, 0.88, 0.55 * a), None) {
            rt.FillRoundedRectangle(&comum::rr(p, 2.5, 2.5), &b);
            b.SetColor(&col(0.0, 0.0, 0.0, 0.12 * a));
            rt.DrawRoundedRectangle(&comum::rr(p, 2.5, 2.5), &b, 0.5, None);
        }
    }
    let dark = ui::dark();
    let Ok(br) = rt.CreateSolidColorBrush(&col(0.0, 0.0, 0.0, 0.004), None) else { return };
    let rad = dock_radius();
    let bg = st.bg;
    let tile = st.tile;
    // quase transparente: só para o fundo do Dock receber o clique
    rt.FillRoundedRectangle(&comum::rr(bg, rad, rad), &br);
    let px = 1.0 / k;
    let leo = leo();
    let (mut leo_back, mut leo_front, mut leo_in) = (0.0, 0.0, 0.0);
    let mut shelf: Option<ID2D1PathGeometry> = None;
    if leo {
        // Leopard: a prateleira de vidro em perspectiva (tampo translúcido, frente clara, fios de luz)
        let basey = bg.top + pad_top() + tile;
        leo_back = basey - tile * 0.52;
        leo_front = bg.bottom - (tile * 0.04).max(2.0);
        leo_in = (leo_front - leo_back) * 0.95;
        shelf = path(&[pt(bg.left + leo_in, leo_back), pt(bg.right - leo_in, leo_back), pt(bg.right, leo_front), pt(bg.left, leo_front)], true);
        if let (Some(sh), Some(lb)) = (&shelf, gradient(rt, pt(0.0, leo_back), pt(0.0, leo_front), &[(0.0, col(1.0, 1.0, 1.0, 0.36)), (0.08, col(0.96, 0.96, 0.98, 0.24)), (0.45, col(0.92, 0.92, 0.95, 0.20)), (1.0, col(0.95, 0.95, 0.97, 0.30))])) {
            rt.FillGeometry(sh, &lb, None);
        }
        br.SetColor(&col(1.0, 1.0, 1.0, 0.92));
        rt.FillRectangle(&rf(bg.left, leo_front, bg.right, leo_front + px), &br);
        if let Some(lb) = gradient(rt, pt(0.0, leo_front + px), pt(0.0, bg.bottom), &[(0.0, col(0.86, 0.86, 0.88, 0.80)), (1.0, col(0.62, 0.62, 0.65, 0.80))]) {
            rt.FillRectangle(&rf(bg.left, leo_front + px, bg.right, bg.bottom), &lb);
        }
        br.SetColor(&col(1.0, 1.0, 1.0, 0.70));
        rt.DrawLine(pt(bg.left + leo_in, leo_back), pt(bg.right - leo_in, leo_back), &br, px, None);
        br.SetColor(&col(1.0, 1.0, 1.0, 0.35));
        rt.DrawLine(pt(bg.left + leo_in, leo_back), pt(bg.left, leo_front), &br, px, None);
        rt.DrawLine(pt(bg.right - leo_in, leo_back), pt(bg.right, leo_front), &br, px, None);
    }
    // reflexo no tampo (Leopard): o desenho espelhado no pé, recortado pelo tampo e sumindo para a frente
    let reflect = |base_y: f32, draw: &dyn Fn()| {
        let Some(sh) = &shelf else { return };
        let Some(lb) = gradient(rt, pt(0.0, base_y), pt(0.0, base_y + tile * 0.42), &[(0.0, col(1.0, 1.0, 1.0, 0.30)), (1.0, col(1.0, 1.0, 1.0, 0.0))]) else { return };
        let lp = D2D1_LAYER_PARAMETERS { contentBounds: rf(-1e7, -1e7, 1e7, 1e7), geometricMask: std::mem::ManuallyDrop::new(Some(sh.cast().unwrap())), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: mat::ident(), opacity: 1.0, opacityBrush: std::mem::ManuallyDrop::new(Some(lb.cast().unwrap())), layerOptions: D2D1_LAYER_OPTIONS_NONE };
        rt.PushLayer(&lp, None);
        let mut old = Matrix3x2::default();
        rt.GetTransform(&mut old);
        rt.SetTransform(&mat::mul(&mat::scale(1.0, -1.0, 0.0, base_y), &old));
        draw();
        rt.SetTransform(&old);
        rt.PopLayer();
    };
    if !leo && !(st.glass && backdrop::liquid()) {
        // bordas do vidro (como no Sequoia): 1 px escuro por fora, 1 px claro logo por dentro
        br.SetColor(&if dark { col(0.0, 0.0, 0.0, 0.40) } else { col(0.0, 0.0, 0.0, 0.10) });
        rt.DrawRoundedRectangle(&comum::rr(rf(bg.left + px / 2.0, bg.top + px / 2.0, bg.right - px / 2.0, bg.bottom - px / 2.0), rad - px / 2.0, rad - px / 2.0), &br, px, None);
        br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.16) } else { col(1.0, 1.0, 1.0, 0.55) });
        rt.DrawRoundedRectangle(&comum::rr(rf(bg.left + px * 1.5, bg.top + px * 1.5, bg.right - px * 1.5, bg.bottom - px * 1.5), rad - px * 1.5, rad - px * 1.5), &br, px, None);
    }
    let baseline = bg.top + pad_top() + tile;
    let l = apps::list();
    for i in 0..st.items.len() {
        let it = st.items[i];
        if it.kind == Kind::Sep && leo {
            // Leopard: a "faixa de pedestres" do 10.5 em perspectiva
            let w = bg.right - bg.left;
            let t = if w > 0.0 { (it.cx - bg.left) / w } else { 0.5 };
            let bx = it.cx + (bg.left + leo_in + t * (w - 2.0 * leo_in) - it.cx) * 0.35;
            const N: i32 = 7;
            for dd in 0..N {
                let (a, b2) = ((dd as f32 + 0.15) / N as f32, (dd as f32 + 0.62) / N as f32);
                let (ya, yb) = (leo_back + (leo_front - leo_back) * a, leo_back + (leo_front - leo_back) * b2);
                let (xa, xb) = (bx + (it.cx - bx) * a, bx + (it.cx - bx) * b2);
                let (ha, hb) = (tile * (0.10 + 0.09 * a), tile * (0.10 + 0.09 * b2));
                if let Some(g2) = path(&[pt(xa - ha, ya), pt(xa + ha, ya), pt(xb + hb, yb), pt(xb - hb, yb)], true) {
                    br.SetColor(&col(0.86, 0.86, 0.88, 0.28 + 0.22 * a));
                    rt.FillGeometry(&g2, &br, None);
                }
            }
            continue;
        }
        if it.kind == Kind::Sep {
            br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.22) } else { col(0.0, 0.0, 0.0, 0.18) });
            let (h, cy) = (tile * 0.93, (bg.top + bg.bottom) / 2.0);
            rt.DrawLine(pt(it.cx, cy - h / 2.0), pt(it.cx, cy + h / 2.0), &br, 1.0, None);
            continue;
        }
        if st.dragging && i as i32 == st.press && it.kind == Kind::App {
            continue; // está na mão do usuário
        }
        if it.kind == Kind::MinWin {
            if !slot_settled(&it) {
                continue;
            }
            let tr_ = min_thumb_rect(&it, baseline);
            let a = &mut l[it.app as usize];
            let bs = it.size * 0.40;
            let br2 = rf(tr_.right - bs * 0.78, tr_.bottom - bs * 0.78, tr_.right + bs * 0.22, tr_.bottom + bs * 0.22);
            rt.SetTransform(&base);
            if a.finder {
                ui::draw_folder(rt, br2, 0xE8B7);
            } else if let Some(b) = icon_bitmap(rt, a) {
                let art2 = (br2.right - br2.left) * if a.mac { art_pack() } else { art_win() };
                let (cx2, cy2) = ((br2.left + br2.right) / 2.0, (br2.top + br2.bottom) / 2.0);
                rt.DrawBitmap(&b, Some(&rf(cx2 - art2 / 2.0, cy2 - art2 / 2.0, cx2 + art2 / 2.0, cy2 + art2 / 2.0)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            rt.SetTransform(&dock_t);
            continue;
        }
        let s = it.size * app_factor(&it);
        if it.kind == Kind::Ghost {
            let Some(gh) = st.ghosts.get(it.ghost as usize) else { continue };
            if s < 1.0 {
                continue;
            }
            let art = s * if gh.mac { art_pack() } else { art_win() };
            let ir = rf(it.cx - art / 2.0, baseline - (s + art) / 2.0, it.cx + art / 2.0, baseline - (s - art) / 2.0);
            rt.SetTransform(&base);
            if let Some(Some(b)) = st.bmps.get(&gh.id) {
                rt.DrawBitmap(b, Some(&up(ir)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            rt.SetTransform(&dock_t);
            continue;
        }
        let dy = if it.kind == Kind::App { bounce_offset(&l[it.app as usize]) } else { 0.0 };
        let mut b: Option<ID2D1Bitmap> = None;
        let mut mac = false;
        if it.kind == Kind::App {
            let a = &mut l[it.app as usize];
            b = icon_bitmap(rt, a);
            mac = a.mac || st.custom_icon.get(&a.id) == Some(&true);
        } else if it.kind == Kind::Downloads && stack_mode() {
            // Downloads como Pilha: os arquivos mais novos empilhados
            refresh_stack((st.large * k).min(256.0).round() as i32);
            let art = s * art_win();
            let sr = rf(it.cx - art / 2.0, baseline - (s + art) / 2.0, it.cx + art / 2.0, baseline - (s - art) / 2.0);
            reflect(sr.bottom, &|| {
                draw_stack(rt, sr);
            });
            rt.SetTransform(&base);
            let drew = draw_stack(rt, up(sr));
            rt.SetTransform(&dock_t);
            if drew {
                continue;
            }
            b = pack_bitmap(rt, "folder downloads");
            mac = b.is_some();
        } else if it.kind == Kind::Launchpad && !leo && {
            b = launchpad_proprio(rt);
            b.is_some()
        } {
            mac = true;
        } else {
            let n = match it.kind {
                Kind::Launchpad => "Launchpad",
                Kind::Downloads => "folder downloads",
                Kind::Folder if folder_at(&it).is_some() => folder_icon(&folder_at(&it).unwrap_or_default()),
                _ if st.trash_full => "trashfull@2x",
                _ => "trashempty@2x",
            };
            b = pack_bitmap(rt, n);
            mac = b.is_some();
        }
        // ícones do pacote já têm a margem do Mac; os do Windows (recortados) ficam com o mesmo corpo visual
        let art = s * if mac { art_pack() } else { art_win() };
        let ir = rf(it.cx - art / 2.0, baseline - (s + art) / 2.0 + dy, it.cx + art / 2.0, baseline - (s - art) / 2.0 + dy);
        if let Some(bb) = &b {
            reflect(baseline + dy, &|| rt.DrawBitmap(bb, Some(&ir), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None));
        }
        {
            let iw = up(ir);
            rt.SetTransform(&base);
            if let Some(bb) = &b {
                if let Ok(dc) = rt.cast::<ID2D1DeviceContext>() {
                    dc.DrawBitmap(bb, Some(&iw), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
                } else {
                    rt.DrawBitmap(bb, Some(&iw), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                }
            } else if it.kind == Kind::App {
                if l[it.app as usize].finder {
                    ui::draw_folder(rt, iw, 0xE8B7);
                }
            } else if it.kind == Kind::Downloads {
                ui::draw_folder(rt, iw, 0xE896);
            } else if it.kind == Kind::Folder {
                ui::draw_folder(rt, iw, 0xE8B7);
            } else if it.kind == Kind::Trash {
                ui::draw_trash(rt, iw, st.trash_full);
            }
            if b.is_some() && mac && !leo && it.kind == Kind::App && is_calendar_app(&l[it.app as usize]) {
                draw_calendar_date(rt, &br, iw); // issue #357
            }
            if it.kind == Kind::App {
                let n = badge_count(&l[it.app as usize]);
                if n > 0 {
                    let m = if mac { (iw.right - iw.left) * 0.10 } else { 0.0 };
                    draw_badge(rt, &br, rf(iw.left + m, iw.top + m, iw.right - m, iw.bottom - m), n);
                }
            }
            if (i as i32 == st.press && !st.dragging && GetKeyState(VK_LBUTTON.0 as i32) < 0) || i as i32 == st.drop_hit {
                br.SetColor(&col(0.0, 0.0, 0.0, if i as i32 == st.drop_hit { 0.25 } else { 0.35 }));
                rt.FillRoundedRectangle(&comum::rr(iw, art * 0.22, art * 0.22), &br);
            }
            rt.SetTransform(&dock_t);
        }
        // ponto de app aberto; o Finder, como no Mac, está sempre aberto
        if it.kind == Kind::App && (!l[it.app as usize].wins.is_empty() || l[it.app as usize].finder) && shell::setting("indicadores", "1") == "1" {
            if leo {
                // Leopard: a luz azul do app aberto, acesa no tampo junto da borda da frente
                let lc = pt(it.cx, bg.bottom - tile * 0.13);
                let (rx, ry) = ((tile * 0.14).max(3.0), (tile * 0.06).max(1.5));
                let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: col(1.0, 1.0, 1.0, 1.0) }, D2D1_GRADIENT_STOP { position: 0.32, color: col(0.72, 0.87, 1.0, 0.95) }, D2D1_GRADIENT_STOP { position: 1.0, color: col(0.40, 0.58, 0.92, 0.0) }];
                if let Ok(gs) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    if let Ok(rb) = rt.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: lc, gradientOriginOffset: pt(0.0, 0.0), radiusX: rx, radiusY: ry }, None, &gs) {
                        rt.FillEllipse(&ell(lc, rx, ry), &rb);
                    }
                }
            } else {
                let th = tahoe();
                br.SetColor(&if th {
                    if dark {
                        col(1.0, 1.0, 1.0, 0.85)
                    } else {
                        col(0.05, 0.07, 0.20, 0.85)
                    }
                } else if dark {
                    col(1.0, 1.0, 1.0, 0.55)
                } else {
                    col(0.0, 0.0, 0.0, 0.50)
                });
                // issue #444: "Grande" (dock_indicador_tamanho) para quem não enxerga o ponto do Mac
                let grande = if st.indicador_grande { 1.7 } else { 1.0 };
                let dr = (tile * if th { 0.028 } else { 0.034 }).max(1.25) * grande;
                let dyy = bg.bottom - tile * if th { 0.088 } else { 0.068 };
                if st.indicador == 1 {
                    let hw = tile * 0.16;
                    rt.FillRoundedRectangle(&comum::rr(rf(it.cx - hw, dyy - dr * 0.8, it.cx + hw, dyy + dr * 0.8), dr * 0.8, dr * 0.8), &br);
                } else {
                    rt.FillEllipse(&ell(pt(it.cx, dyy), dr, dr), &br);
                }
            }
        }
    }
    if st.poof.t0 > 0.0 && anim::now() - st.poof.t0 < POOF_MS {
        // o "puf": bolinhas de fumaça que se abrem e somem
        let u = ((anim::now() - st.poof.t0) / POOF_MS) as f32;
        let e = 1.0 - (1.0 - u) * (1.0 - u);
        let (r_, alpha) = (tile * (0.30 + 0.55 * e), (1.0 - u) * (1.0 - u));
        for kk in 0..7 {
            let ang = kk as f32 * 6.2832 / 7.0 + 0.4;
            let r = tile * (0.10 + 0.42 * e);
            let (px2, py2) = (st.poof.x + ang.cos() * r, st.poof.y + ang.sin() * r * 0.8);
            let pr = r_ * (0.42 + 0.10 * ((kk * 37) % 5) as f32 / 4.0);
            br.SetColor(&if dark { col(0.86, 0.86, 0.88, 0.85 * alpha) } else { col(0.97, 0.97, 0.98, 0.95 * alpha) });
            rt.FillEllipse(&ell(pt(px2, py2), pr, pr), &br);
            br.SetColor(&col(0.0, 0.0, 0.0, 0.10 * alpha));
            rt.DrawEllipse(&ell(pt(px2, py2), pr, pr), &br, 0.8, None);
        }
        br.SetColor(&if dark { col(0.93, 0.93, 0.95, 0.9 * alpha) } else { col(1.0, 1.0, 1.0, alpha) });
        rt.FillEllipse(&ell(pt(st.poof.x, st.poof.y), r_ * 0.55, r_ * 0.5), &br);
    }
    // etiqueta com o nome, em pé
    rt.SetTransform(&base);
    let tfl = st.tf_label.clone();
    if let (Some(lb), Some(tfl)) = (lbox, &tfl) {
        let th = 26.0;
        let r = lb.r;
        let t = w_(&lb.t);
        if leo {
            let rr2 = th / 2.0 - 2.0;
            let q = rf(r.left, r.top + 2.0, r.right, r.bottom - 2.0);
            br.SetColor(&col(0.0, 0.0, 0.0, 0.62));
            rt.FillRoundedRectangle(&comum::rr(q, rr2, rr2), &br);
            br.SetColor(&col(1.0, 1.0, 1.0, 0.20));
            rt.DrawRoundedRectangle(&comum::rr(q, rr2, rr2), &br, 0.8, None);
            br.SetColor(&col(1.0, 1.0, 1.0, 0.97));
            rt.DrawText(&t, tfl, &r, &br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        } else {
            // PR #345: a caixa e a setinha numa forma só, para o contorno seguir por fora sem emenda na junção
            let tp = lb.tri;
            let bolha: Option<ID2D1PathGeometry> = (|| {
                let f = ui::d2d();
                let caixa = f.CreateRoundedRectangleGeometry(&comum::rr(r, 6.0, 6.0)).ok()?;
                let seta = path(&tp, true)?;
                let g = f.CreatePathGeometry().ok()?;
                let sk = g.Open().ok()?;
                caixa.CombineWithGeometry(&seta, D2D1_COMBINE_MODE_UNION, None, 0.25, &sk).ok()?;
                sk.Close().ok()?;
                Some(g)
            })();
            br.SetColor(&if dark { col(0.17, 0.17, 0.18, 0.92) } else { col(0.94, 0.94, 0.95, 0.95) });
            match &bolha {
                Some(g) => rt.FillGeometry(g, &br, None),
                None => rt.FillRoundedRectangle(&comum::rr(r, 6.0, 6.0), &br),
            }
            br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.14) } else { col(0.0, 0.0, 0.0, 0.10) });
            match &bolha {
                Some(g) => rt.DrawGeometry(g, &br, 0.8, None),
                None => rt.DrawRoundedRectangle(&comum::rr(r, 6.0, 6.0), &br, 0.8, None),
            }
            br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.92) } else { col(0.0, 0.0, 0.0, 0.85) });
            rt.DrawText(&t, tfl, &r, &br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    // ícone sendo arrastado
    if st.dragging && st.press >= 0 && st.items[st.press as usize].kind == Kind::App {
        let strip = strip();
        let a = &mut l[st.items[st.press as usize].app as usize];
        let mut c = POINT::default();
        let _ = GetCursorPos(&mut c);
        let (mx, my) = ((c.x - strip.left) as f32 / k, (c.y - strip.top) as f32 / k);
        let art = tile * if a.mac { art_pack() } else { art_win() };
        let ir = rf(mx - art / 2.0, my - art / 2.0, mx + art / 2.0, my + art / 2.0);
        if a.finder {
            ui::draw_folder(rt, ir, 0xE8B7);
        } else if let Some(b) = icon_bitmap(rt, a) {
            rt.DrawBitmap(&b, Some(&ir), if st.drag_out { 0.5 } else { 1.0 }, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
        if st.drag_out && !a.finder {
            if let Some(tfl) = &tfl {
                let t = tr("Remover");
                let tw = ui::text_width(tfl, &t) + 22.0;
                let r = rf(mx - tw / 2.0, ir.top - 34.0, mx + tw / 2.0, ir.top - 10.0);
                br.SetColor(&col(0.17, 0.17, 0.18, 0.92));
                rt.FillRoundedRectangle(&comum::rr(r, 6.0, 6.0), &br);
                br.SetColor(&col(1.0, 1.0, 1.0, 0.92));
                rt.DrawText(&w_(&t), tfl, &r, &br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            }
        }
    }
}
fn hit_sep(x: f32, y: f32) -> bool {
    let st = d();
    if y < st.bg.top || y > st.bg.bottom {
        return false;
    }
    st.items.iter().any(|it| it.kind == Kind::Sep && (x - it.cx).abs() < sep_w() / 2.0)
}
fn hit_test(x: f32, y: f32) -> i32 {
    let st = d();
    if y < st.bg.top - if st.magnify { st.large - st.tile } else { 0.0 } || y > st.bg.bottom + margin() {
        return -1;
    }
    for (i, it) in st.items.iter().enumerate() {
        let half = if it.kind == Kind::Sep { sep_w() } else { it.size.max(st.tile) } / 2.0;
        if x >= it.cx - half && x < it.cx + half && it.kind != Kind::Sep && it.kind != Kind::Ghost {
            return i as i32;
        }
    }
    -1
}
// ---- menus de botão direito
fn open_finder(args: &str) {
    // duplo clique no ícone (ou na pasta, Lixeira, Downloads): o 2º clique chegava antes de a janela nova entrar na
    // lista do app e abria outro Finder. O mesmo pedido em menos de 1 s vale uma vez (o Finder também junta repetidos)
    static ULTIMO: Mutex<(String, u32)> = Mutex::new((String::new(), 0));
    let agora = unsafe { GetTickCount() };
    if let Ok(mut u) = ULTIMO.lock() {
        if u.1 != 0 && u.0 == args && agora.wrapping_sub(u.1) < 1000 {
            log!("dock: Finder já pedido há {} ms; clique repetido ignorado", agora.wrapping_sub(u.1));
            return;
        }
        *u = (args.to_string(), agora.max(1));
    }
    if let Some(a) = apps::list().iter().find(|a| a.finder) {
        shell::abrir(Some("open"), &a.launch, args, "", SW_SHOWNORMAL);
    }
}
fn mi(l: &str, id: i32) -> MItem {
    MItem::new(l, id)
}
fn show_menu(idx: usize, items: &[MItem]) -> i32 {
    ctxmenu::plain_next(); // o menu do Dock no Mac não tem ícones
    let k = sc();
    let mut p = to_screen(d().items[idx].cx, d().bg.top - 8.0);
    if !vert() {
        ctxmenu::above_next();
    } else {
        p.y -= ((items.len() as f32 * 22.0 * k + 12.0 * k) / 2.0).round() as i32;
    }
    unsafe {
        let _ = ShowWindow(d().owner, SW_SHOWNA); // escondida fora do menu: visível, recebia o foco ao minimizar a janela da frente (#199)
        let _ = SetForegroundWindow(d().owner);
    }
    let id = ctxmenu::show_items(d().owner, p, items);
    unsafe {
        let _ = ShowWindow(d().owner, SW_HIDE);
    }
    id
}
pub fn latest_downloads(n: usize) -> Vec<String> {
    let dir = menubar::known_folder(&FOLDERID_Downloads);
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    use std::os::windows::fs::MetadataExt;
                    !n.starts_with('.') && e.metadata().map(|m| m.file_attributes() & 0x6 == 0).unwrap_or(false)
                })
                .map(|e| (e.metadata().and_then(|m| m.created()).unwrap_or(std::time::UNIX_EPOCH), e.path().to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().take(n).map(|x| x.1).collect()
}
/// o .exe e a identidade (AUMID) de um app do Dock, para achar as listas de atalhos dele
fn jump_ids(a: &App) -> (String, String) {
    let mut exe = [&a.exe, &a.launch].iter().find(|c| c.to_lowercase().ends_with(".exe") && !c.starts_with("aumid:")).map(|c| c.to_string()).unwrap_or_default();
    if exe.is_empty() && !a.wins.is_empty() {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(a.wins[0].hwnd, Some(&mut pid)) };
        exe = apps::exe_of_pid(pid);
    }
    let aumid = if let Some(x) = a.id.strip_prefix("aumid:") {
        x.to_string()
    } else if let Some(x) = a.launch.strip_prefix("shell:AppsFolder\\") {
        x.to_string()
    } else if !a.wins.is_empty() {
        atalhos::aumid_of(a.wins[0].hwnd)
    } else {
        String::new()
    };
    (exe, aumid)
}
fn context_menu(i: usize) {
    let it = d().items[i];
    match it.kind {
        Kind::Downloads => {
            pilhas::menu(to_screen(it.cx, d().bg.top - 4.0));
            d().stack_at = 0;
            d().stack_paths.clear();
            paint();
            return;
        }
        Kind::Launchpad => {
            if leo() {
                return;
            }
            let proprio = !apps::custom_icon("Launchpad", "").is_empty();
            let mut opts = mi(&tr("Opções"), 0);
            opts.sub.push(mi(&tr("Alterar Ícone…"), 2));
            if proprio {
                opts.sub.push(mi(&tr("Restaurar Ícone Original"), 3));
            }
            opts.sub.push(MItem::sep());
            opts.sub.push(mi(&tr("Remover do Dock"), 4));
            match show_menu(i, &[opts, MItem::sep(), mi(&tr("Abrir"), 1)]) {
                1 => launchpad::toggle(),
                2 => apps::choose_icon("Launchpad", ""),
                3 => apps::restore_icon("Launchpad", ""),
                4 => {
                    shell::set_setting("dock_launchpad", "0");
                    reload_settings();
                }
                _ => {}
            }
            return;
        }
        Kind::Folder => {
            // pasta do usuário: abrir, tirar do Dock (issue #108)
            let Some(p) = folder_at(&it) else { return };
            match show_menu(i, &[mi(&tr("Abrir no Finder"), 1), MItem::sep(), mi(&tr("Remover do Dock"), 2)]) {
                1 => open_finder(&p),
                2 => {
                    folders().remove(it.folder as usize);
                    save_folders();
                    build_items();
                    paint();
                }
                _ => {}
            }
            return;
        }
        Kind::Trash => {
            let id = show_menu(i, &[mi(&tr("Abrir"), 1), MItem::sep(), mi(&tr("Esvaziar Lixeira…"), 2).disabled(!d().trash_full)]);
            if id == 1 {
                open_finder("shell:RecycleBinFolder");
            }
            if id == 2 {
                alertas::confirm(&tr("Tem certeza de que deseja apagar permanentemente os itens da Lixeira?"), &tr("Você não pode desfazer esta ação."), &tr("Esvaziar Lixeira"), Box::new(|| {
                    unsafe {
                        let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOSOUND);
                    }
                    shell::sound("empty_trash");
                    build_items();
                    paint();
                }), "");
            }
            return;
        }
        _ => {}
    }
    if it.kind != Kind::App {
        return;
    }
    let a = apps::list()[it.app as usize].clone();
    let mut m: Vec<MItem> = a.wins.iter().take(15).enumerate().map(|(k, w)| mi(&w.title, 3000 + k as i32)).collect();
    if !m.is_empty() {
        m.push(MItem::sep());
    }
    // do próprio app, como no Mac: recentes, tarefas e o que está tocando
    let mut jl: Vec<atalhos::Item> = Vec::new();
    let (mut m_exe, mut m_aumid) = (String::new(), String::new());
    if !a.finder {
        let (exe, aumid) = jump_ids(&a);
        let rec = atalhos::recent(&aumid, &exe, 8);
        let tasks = atalhos::tasks(&exe);
        let media = atalhos::media_of(&exe, &aumid);
        m_exe = exe;
        m_aumid = aumid;
        if media.has {
            let mut now = media.title.clone();
            if !media.artist.is_empty() {
                now += &format!(" \u{2014} {}", media.artist);
            }
            if !now.is_empty() {
                m.push(mi(&now, 0).disabled(true));
            }
            m.push(mi(&tr(if media.playing { "Pausar" } else { "Reproduzir" }), 7000));
            if media.can_next {
                m.push(mi(&tr("Próxima"), 7001));
            }
            if media.can_prev {
                m.push(mi(&tr("Anterior"), 7002));
            }
            m.push(MItem::sep());
        }
        if !rec.is_empty() {
            m.push(mi(&tr("Recentes"), 0).disabled(true));
            for r in rec {
                m.push(mi(&r.title, 6000 + jl.len() as i32));
                jl.push(r);
            }
            m.push(MItem::sep());
        }
        if !tasks.is_empty() {
            for t in tasks {
                m.push(mi(&t.title, 6000 + jl.len() as i32));
                jl.push(t);
            }
            m.push(MItem::sep());
        }
    }
    if a.finder {
        m.push(mi(&tr("Nova Janela do Finder"), 20));
        m.push(mi(&tr("Buscar…"), 21));
        m.push(MItem::sep());
    }
    let mut opts = mi(&tr("Opções"), 0);
    if !a.finder {
        if a.pinned || (a.recent && a.wins.is_empty()) {
            opts.sub.push(mi(&tr("Remover do Dock"), 17));
        }
        if !a.pinned || !a.wins.is_empty() {
            opts.sub.push(mi(&tr("Manter no Dock"), 10).checked(a.pinned));
        }
    } else {
        opts.sub.push(mi(&tr("Manter no Dock"), 23).checked(d().mostra_finder));
    }
    opts.sub.push(mi(&tr("Abrir ao Iniciar Sessão"), 11).checked(apps::open_at_login(&a)));
    opts.sub.push(mi(&tr("Mostrar no Finder"), 12));
    opts.sub.push(MItem::sep());
    opts.sub.push(mi(&tr("Alterar Ícone…"), 18));
    if !custom_icon_path(&a).is_empty() {
        opts.sub.push(mi(&tr("Restaurar Ícone Original"), 19));
    }
    if !a.finder {
        opts.sub.push(mi(&tr("Renomear…"), 22));
    }
    m.push(opts);
    m.push(MItem::sep());
    if !a.wins.is_empty() {
        m.push(mi(&tr("Mostrar Todas as Janelas"), 13));
        m.push(mi(&tr("Ocultar"), 14));
        if !a.finder {
            // Encerrar pede para fechar (como o X); Forçar Encerramento termina a tarefa, como no Mac
            m.push(mi(&tr("Encerrar"), 24));
            m.push(mi(&tr("Forçar Encerramento"), 15));
        }
    } else {
        m.push(mi(&tr("Abrir"), 16));
    }
    let id = show_menu(i, &m);
    let Some(ap) = apps::find_by_id(&a.id) else { return };
    match id {
        10 => {
            let (i2, p) = (ap.id.clone(), !ap.pinned);
            apps::set_pinned(&i2, p);
            update();
            return;
        }
        17 => {
            let i2 = ap.id.clone();
            if ap.pinned {
                apps::set_pinned(&i2, false);
            } else {
                apps::forget_recent(&i2);
            }
            update();
            return;
        }
        11 => apps::set_open_at_login(ap, !apps::open_at_login(ap)),
        12 => apps::show_in_finder(ap),
        18 => apps::choose_icon(&icon_name(ap), &icon_exe(ap)),
        22 => apps::renomear(&icon_name(ap), &icon_exe(ap)),
        23 => {
            shell::set_setting("dock_finder", if d().mostra_finder { "0" } else { "1" });
            reload_settings();
        }
        19 => apps::restore_icon(&icon_name(ap), &icon_exe(ap)),
        13 => missioncontrol::toggle_app(&apps::expose_id_of(&ap.id, &ap.exe), &ap.name), // como no Mac: o Exposé do app
        14 => apps::hide(ap),
        15 => apps::quit(ap),
        24 => apps::close(ap),
        16 => {
            apps::launch(ap, "");
            update();
        }
        20 => open_finder(""),
        21 => open_finder("--spotlight"),
        _ => {}
    }
    if id >= 6000 && ((id - 6000) as usize) < jl.len() {
        atalhos::run(&jl[(id - 6000) as usize]);
        return;
    }
    if (7000..=7002).contains(&id) {
        atalhos::media_command(&m_exe, &m_aumid, id - 7000);
        return;
    }
    if id >= 3000 && ((id - 3000) as usize) < ap.wins.len() {
        let w = ap.wins[(id - 3000) as usize].hwnd;
        unsafe {
            if IsIconic(w).as_bool() {
                shell::restaurar(w);
            }
            let _ = SetForegroundWindow(w);
        }
    }
}
/// o nome do monitor para o Windows (\\.\DISPLAY2)
fn nome_monitor(hm: isize) -> String {
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if GetMonitorInfoW(HMONITOR(hm as *mut c_void), &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
            let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            return String::from_utf16_lossy(&mi.szDevice[..n]);
        }
    }
    String::new()
}
/// dock_ocultar_em: monitores (nome do Windows, separados por ";") em que o Dock fica oculto e aparece com o ponteiro
/// na borda, quando ele está em todos os monitores; trocado pelo menu do fundo do Dock > "Dock nos Monitores"
fn dock_oculto_em(hm: isize) -> bool {
    let nome = nome_monitor(hm).to_uppercase();
    !nome.is_empty() && shell::setting("dock_ocultar_em", "").split(';').any(|x| x.trim().to_uppercase() == nome)
}
/// os monitores secundários, com o nome do aparelho e a resolução (para o menu)
fn secundarios() -> Vec<(isize, String)> {
    let mut mons: Vec<isize> = Vec::new();
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(hm, &mut mi).as_bool() && mi.dwFlags & MONITORINFOF_PRIMARY == 0 {
            (*(l.0 as *mut Vec<isize>)).push(hm.0 as isize);
        }
        TRUE
    }
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut mons as *mut _ as isize));
    }
    mons.into_iter()
        .map(|m| {
            let dev = nome_monitor(m);
            let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let wdev: Vec<u16> = dev.encode_utf16().chain(std::iter::once(0)).collect();
            let nome = if unsafe { EnumDisplayDevicesW(PCWSTR(wdev.as_ptr()), 0, &mut dd, 0) }.as_bool() {
                let n = dd.DeviceString.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&dd.DeviceString[..n])
            } else {
                dev.clone()
            };
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe {
                let _ = GetMonitorInfoW(HMONITOR(m as *mut c_void), &mut mi);
            }
            let r = mi.rcMonitor;
            (m, format!("{} — {} × {}", if nome.is_empty() { dev } else { nome }, r.right - r.left, r.bottom - r.top))
        })
        .collect()
}
/// liga (mostrar) ou põe em auto-ocultar o Dock do monitor hm
fn troca_dock_monitor(hm: isize, secs: &[(isize, String)]) {
    let todos = shell::setting("dock_monitor", "") == "todos";
    let nome = nome_monitor(hm);
    let mut lista: Vec<String> = shell::setting("dock_ocultar_em", "").split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(&nome)).collect();
    let mostrar = !(todos && !dock_oculto_em(hm));
    if mostrar {
        if !todos {
            // estava só no principal: passa a todos, e os outros secundários ficam ocultos
            shell::set_setting("dock_monitor", "todos");
            for (o, _) in secs {
                if *o != hm {
                    lista.push(nome_monitor(*o));
                }
            }
        }
    } else {
        lista.push(nome.clone());
    }
    shell::set_setting("dock_ocultar_em", &lista.join(";"));
    log!("Dock: {} em {nome}", if mostrar { "mostrado" } else { "oculto" });
    sync_displays();
    reload_settings();
    crate::apply_work_area();
}
fn background_menu() {
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
        let _ = ShowWindow(d().owner, SW_SHOWNA); // escondida fora do menu: visível, recebia o foco ao minimizar a janela da frente (#199)
        let _ = SetForegroundWindow(d().owner);
    }
    if !vert() {
        c.y = to_screen(0.0, d().bg.top - 8.0).y;
        ctxmenu::above_next();
    }
    let tema = shell::setting("tema", "auto");
    let st = d();
    let items = [
        mi(&tr("Ativar Ocultação"), 1).checked(st.autohide && !st.smart),
        mi(&tr("Ocultação Inteligente"), 7).checked(st.smart),
        mi(&tr("Ativar Ampliação"), 2).checked(st.magnify),
        MItem::sep(),
        mi(&tr("Aparência Automática"), 4).checked(tema != "claro" && tema != "escuro"),
        mi(&tr("Aparência Clara"), 5).checked(tema == "claro"),
        mi(&tr("Aparência Escura"), 6).checked(tema == "escuro"),
        MItem::sep(),
    ];
    // "Dock nos Monitores": um item por monitor secundário, marcado se ele tem o Dock sempre à mostra
    let secs = secundarios();
    let mut items = items.to_vec();
    if !secs.is_empty() {
        let todos = shell::setting("dock_monitor", "") == "todos";
        let sub: Vec<MItem> = secs.iter().enumerate().take(8).map(|(k, (m, nome))| mi(nome, 100 + k as i32).checked(todos && !dock_oculto_em(*m))).collect();
        items.push(mi(&tr("Dock nos Monitores"), 0).sub(sub));
        items.push(MItem::sep());
    }
    items.push(mi(&tr("Ajustes do Dock…"), 3));
    let id = ctxmenu::show_items(st.owner, c, &items);
    unsafe {
        let _ = ShowWindow(st.owner, SW_HIDE);
    }
    if id >= 100 && ((id - 100) as usize) < secs.len() {
        troca_dock_monitor(secs[(id - 100) as usize].0, &secs);
        return;
    }
    if (4..=6).contains(&id) {
        shell::set_setting("tema", ["auto", "claro", "escuro"][(id - 4) as usize]);
        apply_theme();
        menubar::apply_theme();
        return;
    }
    if id == 1 || id == 7 {
        let smart = if id == 7 { !st.smart } else { false };
        let on = if id == 7 { smart } else { !(st.autohide && !st.smart) };
        shell::set_setting("ocultar", if !on { "0" } else if smart { "inteligente" } else { "1" });
        st.autohide = on;
        st.smart = smart;
        st.covered = false;
        st.cover_at = 0;
        st.hidden = false;
        crate::apply_work_area();
        ui::frame_clock(st.icons, WM_DOCKFRAME, true);
    }
    if id == 2 {
        st.magnify = !st.magnify;
    }
    if id == 3 {
        shell::open_settings("dock");
    }
    paint();
}
/// o quadrado do ícone de um item na tela (sem ampliação: a posição de descanso)
fn icon_slot_rect(it: &It) -> RECT {
    let (s, top) = (d().tile, d().bg.top + pad_top());
    to_screen_rect(rf(it.cx - s / 2.0, top, it.cx + s / 2.0, top + s))
}
fn refresh_all() {
    apps::refresh();
    build_items();
    paint();
}
fn left_click(i: usize) {
    let it = d().items[i];
    if it.kind == Kind::Folder {
        // a pasta no Finder
        if let Some(p) = folder_at(&it) {
            open_finder(&p);
        }
        return;
    }
    unsafe {
        match it.kind {
            Kind::MinWin => {
                // volta para a tela pelo funil (gênio ao contrário) e sai do Dock
                let h = it.win;
                let (s, top) = (it.size, d().bg.top + pad_top() + d().tile - it.size);
                let from = to_screen_rect(rf(it.cx - s / 2.0, top, it.cx + s / 2.0, top + s));
                if !genio::restore(h, from) {
                    shell::restaurar(h);
                    shell::traz_pra_frente(h);
                    let _ = SetForegroundWindow(h);
                }
                refresh_all();
            }
            Kind::App => {
                let a = &mut apps::list()[it.app as usize];
                // PR #290: o ícone do Finder também agrupa o Explorador, mas ele não substitui uma janela do Finder
                if a.finder && !a.wins.iter().any(|w| shell::class_name(w.hwnd) == "ArquivosJanela") {
                    open_finder("");
                    ui::frame_clock(d().icons, WM_DOCKFRAME, true);
                    return;
                }
                // o app já está na frente: o clique oculta (as janelas somem e voltam no próximo clique)
                let fg = GetForegroundWindow();
                let fg_dono = if fg.0.is_null() { HWND::default() } else { GetAncestor(fg, GA_ROOTOWNER) };
                let mut front = a.wins.iter().any(|w| (w.hwnd == fg || w.hwnd == fg_dono) && !IsIconic(w.hwnd).as_bool());
                if !front && !fg.0.is_null() && !IsIconic(fg).as_bool() && !apps::is_shell_window(fg) && !a.wins.is_empty() {
                    let id = a.id.clone();
                    front = apps::of_window(if fg_dono.0.is_null() { fg } else { fg_dono }).is_some_and(|x| x.id == id);
                }
                if !front && !a.wins.is_empty() && !(!fg.0.is_null() && IsIconic(fg).as_bool()) {
                    let c1 = if fg.0.is_null() { "-".into() } else { shell::class_name(fg) };
                    let c2 = if !fg_dono.0.is_null() && fg_dono != fg { shell::class_name(fg_dono) } else { "-".into() };
                    log!("dock: clique em {} ativa (frente: {c1}, dona {c2}; {} janelas do app)", a.name, a.wins.len());
                }
                if front && shell::setting("dock_clique_oculta", "1") == "1" {
                    apps::hide(a);
                    refresh_all();
                    return;
                }
                if d().min_no_icone && !a.wins.is_empty() {
                    let any_shown = a.wins.iter().any(|w| !w.minimized && !apps::is_hidden(w.hwnd));
                    if let Some(m) = a.wins.iter().find(|w| w.minimized && !apps::is_hidden(w.hwnd)).map(|w| w.hwnd) {
                        if !any_shown && genio::restore(m, icon_slot_rect(&it)) {
                            refresh_all();
                            return;
                        }
                    }
                }
                // issue #472: todas as janelas do app minimizadas (na direita do Dock): o clique no ícone do app traz a
                // janela pelo gênio, saindo da miniatura dela, como o clique na própria miniatura (antes ela "pulava" na tela)
                if !d().min_no_icone && !a.wins.is_empty() && !a.wins.iter().any(|w| !w.minimized && !apps::is_hidden(w.hwnd)) {
                    let mins: Vec<HWND> = a.wins.iter().filter(|w| w.minimized).map(|w| w.hwnd).collect();
                    if let Some(mw) = d().items.iter().rev().find(|x| x.kind == Kind::MinWin && mins.contains(&x.win)).copied() {
                        let (sz, top) = (mw.size, d().bg.top + pad_top() + d().tile - mw.size);
                        let from = to_screen_rect(rf(mw.cx - sz / 2.0, top, mw.cx + sz / 2.0, top + sz));
                        if genio::restore(mw.win, from) {
                            log!("dock: {} volta pelo gênio da miniatura", a.name);
                            refresh_all();
                            return;
                        }
                    }
                }
                apps::activate(a);
                ui::frame_clock(d().icons, WM_DOCKFRAME, true);
            }
            Kind::Trash => open_finder("shell:RecycleBinFolder"),
            Kind::Launchpad if leo() => open_apps_stack(),
            Kind::Launchpad => launchpad::toggle(),
            Kind::Downloads if shell::setting("pilhas", "1") == "1" => pilhas::show(to_screen(it.cx, d().bg.top - 4.0)),
            Kind::Downloads => {
                let files = latest_downloads(12);
                let mut m: Vec<MItem> = files.iter().enumerate().map(|(k, f)| mi(f.rsplit('\\').next().unwrap_or(""), 5000 + k as i32)).collect();
                if m.is_empty() {
                    m.push(mi(&tr("Nenhum item"), 0).disabled(true));
                }
                m.push(MItem::sep());
                m.push(mi(&tr("Abrir no Finder"), 30));
                let id = show_menu(i, &m);
                if id == 30 {
                    open_finder("shell:Downloads");
                } else if id >= 5000 && ((id - 5000) as usize) < files.len() {
                    shell::abrir(Some("open"), &files[(id - 5000) as usize], "", "", SW_SHOWNORMAL);
                }
            }
            _ => {}
        }
    }
}
// ---- soltar arquivos no Dock: na Lixeira apaga (com desfazer), num app abre com ele; programas ficam fixos
#[implement(IDropTarget)]
struct DockDrop {
    programs: std::cell::Cell<bool>,
    /// só pastas sendo arrastadas: soltas num lugar vazio do Dock (ou na divisória/Downloads), ficam fixadas (#469)
    pastas: std::cell::Cell<bool>,
    /// PR #355: o Dock desta janela (0 = o principal)
    view: usize,
}
pub(crate) fn files_of(dobj: Option<&IDataObject>) -> Vec<String> {
    let mut files = Vec::new();
    let Some(dobj) = dobj else { return files };
    unsafe {
        let fe = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        if let Ok(mut sm) = dobj.GetData(&fe) {
            let hd = HDROP(comum::windows::Win32::System::Memory::GlobalLock(sm.u.hGlobal));
            let n = DragQueryFileW(hd, 0xFFFF_FFFF, None);
            for kk in 0..n {
                let mut f = [0u16; 520];
                DragQueryFileW(hd, kk, Some(&mut f));
                files.push(from_w(&f));
            }
            let _ = comum::windows::Win32::System::Memory::GlobalUnlock(sm.u.hGlobal);
            ReleaseStgMedium(&mut sm);
        }
    }
    files
}
impl DockDrop {
    fn at(&self, p: &POINTL) -> i32 {
        let q = screen_to_local(POINT { x: p.x, y: p.y });
        hit_test(q.x, q.y)
    }
    fn pin_spot(&self, i: i32) -> bool {
        self.programs.get() && (i < 0 || matches!(d().items[i as usize].kind, Kind::App | Kind::Sep | Kind::Launchpad))
    }
    fn folder_spot(&self, i: i32) -> bool {
        self.pastas.get() && (i < 0 || matches!(d().items[i as usize].kind, Kind::Sep | Kind::Downloads | Kind::MinWin))
    }
    fn effect(&self, i: i32) -> DROPEFFECT {
        if self.pin_spot(i) || self.folder_spot(i) {
            return DROPEFFECT_LINK;
        }
        if i < 0 {
            return DROPEFFECT_NONE;
        }
        match d().items[i as usize].kind {
            Kind::Trash | Kind::Folder => DROPEFFECT_MOVE, // pasta: move para dentro (issue #108)
            Kind::App => DROPEFFECT_COPY,
            _ => DROPEFFECT_NONE,
        }
    }
}
impl IDropTarget_Impl for DockDrop_Impl {
    fn DragEnter(&self, d_: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let _g = UseView::new(self.view);
        let files = files_of(d_);
        self.programs.set(!files.is_empty() && files.iter().all(|f| apps::is_program_file(f)));
        self.pastas.set(!files.is_empty() && files.iter().all(|f| std::path::Path::new(f).is_dir()));
        self.DragOver(MODIFIERKEYS_FLAGS(0), p, e)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let _g = UseView::new(self.view);
        let i = self.at(p);
        let ef = self.effect(i);
        unsafe { *e = ef };
        let hl = if ef.0 != 0 && !self.pin_spot(i) && !self.folder_spot(i) { i } else { -1 };
        if hl != d().drop_hit {
            d().drop_hit = hl;
            paint();
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        let _g = UseView::new(self.view);
        d().drop_hit = -1;
        paint();
        Ok(())
    }
    fn Drop(&self, d_: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let _g = UseView::new(self.view);
        let i = self.at(p);
        let ef = self.effect(i);
        unsafe { *e = ef };
        d().drop_hit = -1;
        if ef.0 != 0 && self.folder_spot(i) {
            // pasta solta num lugar vazio do Dock: fica fixada, como no Mac (issue #469)
            self.pastas.set(false);
            fixar_pastas(&files_of(d_));
            return Ok(());
        }
        if ef.0 != 0 && self.pin_spot(i) {
            let mut at = if i >= 0 && d().items[i as usize].kind == Kind::App { d().items[i as usize].app } else { -1 };
            let mut any = false;
            for f in files_of(d_) {
                if apps::pin_path(&f, at) {
                    any = true;
                    if at > 0 {
                        at += 1;
                    }
                }
            }
            self.programs.set(false);
            if any {
                apps::refresh();
                build_items();
            }
            paint();
            return Ok(());
        }
        self.programs.set(false);
        let files = if ef.0 != 0 { files_of(d_) } else { Vec::new() };
        if !files.is_empty() && i >= 0 && d().items[i as usize].kind == Kind::Folder {
            // pasta do usuário no Dock (issue #108, PR #110): move para ela
            if let Some(dest) = folder_at(&d().items[i as usize]) {
                let mut from: Vec<u16> = Vec::new();
                let mut n = 0;
                for f in &files {
                    // issue #100: pasta especial ou raiz de disco não é movida (nem por engano)
                    if shell::pasta_protegida(f) {
                        log!("dock: '{f}' é uma pasta do sistema: não é movida");
                        continue;
                    }
                    from.extend(f.encode_utf16());
                    from.push(0);
                    n += 1;
                }
                from.push(0);
                let mut to: Vec<u16> = dest.encode_utf16().collect();
                to.extend([0, 0]);
                if n > 0 {
                    // com desfazer, como na Lixeira
                    let mut op = SHFILEOPSTRUCTW { hwnd: d().icons, wFunc: FO_MOVE, pFrom: PCWSTR(from.as_ptr()), pTo: PCWSTR(to.as_ptr()), fFlags: FOF_ALLOWUNDO.0 as u16, ..Default::default() };
                    unsafe {
                        SHFileOperationW(&mut op);
                    }
                }
            }
        } else if !files.is_empty() && i >= 0 && d().items[i as usize].kind == Kind::Trash {
            // issue #100: pastas especiais (Downloads, Documentos, Mesa...) e raízes de disco nunca vão para a Lixeira por
            // aqui; o resto vai e fica no shell.log
            let mut from: Vec<u16> = Vec::new();
            let mut n = 0;
            for f in &files {
                if shell::pasta_protegida(f) {
                    log!("dock: '{f}' é uma pasta do sistema: não vai para a Lixeira");
                    continue;
                }
                log!("dock: para a Lixeira (soltado na Lixeira do Dock): {f}");
                from.extend(f.encode_utf16());
                from.push(0);
                n += 1;
            }
            from.push(0);
            if n > 0 {
                let mut op = SHFILEOPSTRUCTW { hwnd: d().icons, wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: FOF_ALLOWUNDO.0 as u16, ..Default::default() };
                unsafe {
                    SHFileOperationW(&mut op);
                }
            }
            build_items();
        } else if !files.is_empty() && i >= 0 && d().items[i as usize].kind == Kind::App {
            let args: String = files.iter().map(|f| format!("\"{f}\" ")).collect();
            apps::launch(&mut apps::list()[d().items[i as usize].app as usize], &args);
        }
        paint();
        Ok(())
    }
}
fn local_of(l: LPARAM) -> Ponto {
    let k = sc();
    to_local(get_x_lparam(l) as f32 / k, get_y_lparam(l) as f32 / k)
}
unsafe extern "system" fn icons_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let _g = UseView::new(view_of_hwnd(h));
    icons_proc_v(h, m, w, l)
}
unsafe fn icons_proc_v(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let k = sc();
    let st = d();
    // teste (clicar no ícone sem mexer no mouse do PC): wParam = uma janela; devolve o meio do ícone do app dela
    static TESTE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let teste = *TESTE.get_or_init(|| RegisterWindowMessageW(w!("ShellDockTesteIcone")));
    if m == teste && teste != 0 {
        for it in st.items.iter().filter(|it| it.kind == Kind::App && it.app >= 0) {
            if apps::list().get(it.app as usize).is_some_and(|a| a.wins.iter().any(|x| x.hwnd.0 as usize == w.0)) {
                let p = to_win(it.cx, st.bg.top + pad_top() + st.tile / 2.0);
                return LRESULT(((p.x * k).round() as i32 & 0xFFFF | ((p.y * k).round() as i32) << 16) as isize);
            }
        }
        return LRESULT(-1);
    }
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if st.sep_hover || st.resizing {
                SetCursor(LoadCursorW(None, if vert() { IDC_SIZEWE } else { IDC_SIZENS }).unwrap_or_default());
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            let lp = local_of(l);
            let (x, y) = (lp.x, lp.y);
            if st.resizing {
                // arrastando o separador: para cima aumenta, para baixo diminui
                let mut c = POINT::default();
                let _ = GetCursorPos(&mut c);
                st.tile = (st.resize_tile + (inward(c) - st.resize_y) as f32 / k).clamp(16.0, 128.0);
                st.tile_want = st.tile;
                st.large = st.large.max(st.tile);
                paint();
                return LRESULT(0);
            }
            st.sep_hover = hit_sep(x, y);
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            if st.press >= 0 && !st.dragging && w.0 & 1 != 0 {
                let mut c = POINT::default();
                let _ = GetCursorPos(&mut c);
                let it = st.items[st.press as usize];
                if ((c.x - st.press_pt.x).abs() + (c.y - st.press_pt.y).abs()) as f32 > 6.0 * k && it.kind == Kind::App && !apps::list()[it.app as usize].finder {
                    st.dragging = true;
                    ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                }
            }
            if st.dragging {
                st.drag_out = y < st.bg.top - st.tile * 1.2;
                st.mouse_x = x;
                paint();
                return LRESULT(0);
            }
            // acima dos ícones (fora da ampliação) já é fora do Dock: solta a faixa na hora
            let head = if st.magnify { st.large - st.tile } else { 0.0 };
            if y < st.bg.top - head || x < st.bg.left - st.tile || x > st.bg.right + st.tile {
                if st.mouse_x >= 0.0 || st.hover >= 0 {
                    st.mouse_x = -1.0;
                    st.hover = -1;
                    crate::previa::solta();
                    if animating() {
                        ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                    }
                    paint();
                }
                return LRESULT(0);
            }
            st.mouse_x = x;
            st.last_mouse_x = x;
            // o ponteiro pode sair sem WM_MOUSELEAVE (depois do clique com captura, ou o Dock descendo por baixo dele
            // quando um app abre e ele se esconde): a ampliação ficava enorme. Uma olhada a cada 150 ms resolve
            SetTimer(h, TIMER_SAIDA, 150, None);
            if animating() {
                ui::frame_clock(st.icons, WM_DOCKFRAME, true);
            }
            let hv = hit_test(x, y);
            if hv != st.hover {
                atualiza_previa(hv);
            }
            if hv != st.hover || st.magnify {
                st.hover = hv;
                paint();
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            crate::previa::solta(); // fica aberta se o ponteiro foi para ela
            if !st.dragging {
                st.mouse_x = -1.0;
                st.hover = -1;
                if animating() {
                    ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                }
                paint();
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            crate::previa::esconde();
            let lp = local_of(l);
            if hit_sep(lp.x, lp.y) {
                let mut c = POINT::default();
                let _ = GetCursorPos(&mut c);
                st.resizing = true;
                st.resize_y = inward(c);
                st.resize_tile = st.tile;
                SetCapture(h);
                return LRESULT(0);
            }
            st.press = hit_test(lp.x, lp.y);
            let _ = GetCursorPos(&mut st.press_pt);
            SetCapture(h);
            paint();
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if st.resizing {
                st.resizing = false;
                let _ = ReleaseCapture();
                shell::set_setting("tamanho", &(st.tile.round() as i32).to_string());
                crate::apply_work_area();
                paint();
                return LRESULT(0);
            }
            let _ = ReleaseCapture();
            let p = st.press;
            st.press = -1;
            if st.dragging {
                st.dragging = false;
                if p >= 0 && st.items[p as usize].kind == Kind::App {
                    let ai = st.items[p as usize].app;
                    let a = &apps::list()[ai as usize];
                    if st.drag_out {
                        if a.pinned {
                            // o "puf" do Mac
                            let mut c = POINT::default();
                            let _ = GetCursorPos(&mut c);
                            let q = screen_to_local(c);
                            st.poof = Poof { x: q.x, y: q.y, t0: anim::now() };
                            let id = a.id.clone();
                            apps::set_pinned(&id, false);
                            shell::sound("poof_item_off_dock");
                            ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                        }
                    } else if a.pinned && st.drag_to >= 0 && st.drag_to != ai {
                        apps::move_app(ai as usize, st.drag_to.clamp(1, apps::list().len() as i32 - 1) as usize);
                    } else if !a.pinned && st.drag_to >= 0 {
                        // app aberto/recente solto entre os fixos: fica fixo ali
                        let id = a.id.clone();
                        let to = st.drag_to;
                        apps::set_pinned(&id, true); // vai para o fim dos fixos
                        let idx = apps::list().iter().position(|x| x.id == id).map(|k| k as i32).unwrap_or(-1);
                        if idx > 0 && to != idx {
                            apps::move_app(idx as usize, to.clamp(1, idx) as usize);
                        }
                        log!("dock: {id} fixado no Dock pelo arraste (lugar {to})");
                    }
                }
                st.drag_out = false;
                build_items();
                paint();
                return LRESULT(0);
            }
            let lp = local_of(l);
            let i = hit_test(lp.x, lp.y);
            paint();
            if i >= 0 && i == p {
                left_click(i as usize);
            }
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            // botão do meio: uma janela nova do app (como na barra do Windows)
            let lp = local_of(l);
            let i = hit_test(lp.x, lp.y);
            if i < 0 {
                return LRESULT(0);
            }
            let it = st.items[i as usize];
            match it.kind {
                Kind::App => {
                    let a = &mut apps::list()[it.app as usize];
                    let exe = a.exe.rsplit('\\').next().unwrap_or("").to_lowercase();
                    let chromium = ["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe", "opera.exe", "thorium.exe"].contains(&exe.as_str());
                    if a.finder {
                        open_finder("");
                    } else {
                        apps::launch(a, if chromium { "--new-window" } else { "" });
                    }
                    log!("dock: nova janela de {} (botão do meio)", a.name);
                    ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                }
                Kind::Trash => open_finder("shell:RecycleBinFolder"),
                Kind::Downloads => open_finder("shell:Downloads"),
                _ => {}
            }
            paint();
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            crate::previa::esconde();
            let lp = local_of(l);
            let i = hit_test(lp.x, lp.y);
            st.hover = -1;
            if i >= 0 {
                context_menu(i as usize);
            } else if lp.y >= st.bg.top {
                background_menu();
            }
            paint();
            return LRESULT(0);
        }
        WM_DOCKSTACK => {
            paint();
            return LRESULT(0);
        }
        WM_TIMER if w.0 == TIMER_DISPLAYS => {
            if CUR.load(Ordering::Relaxed) == 0 {

                sync_displays();
            }
            return LRESULT(0);
        }
        WM_TIMER if w.0 == TIMER_SAIDA => {
            if st.mouse_x < 0.0 {
                let _ = KillTimer(h, TIMER_SAIDA);
                return LRESULT(0);
            }
            if st.dragging || st.press >= 0 {
                return LRESULT(0);
            }
            let mut c = POINT::default();
            let _ = GetCursorPos(&mut c);
            let sob = WindowFromPoint(c);
            let fora = sob != h && GetAncestor(sob, GA_ROOT) != h;
            if fora || st.reveal < 0.5 {
                log!("dock: o ponteiro saiu sem aviso; a ampliação volta");
                let _ = KillTimer(h, TIMER_SAIDA);
                crate::previa::solta();
                st.mouse_x = -1.0;
                st.hover = -1;
                ui::frame_clock(st.icons, WM_DOCKFRAME, true);
                paint();
            }
            return LRESULT(0);
        }
        WM_TIMER if w.0 == TIMER_HIDECHECK => {
            if !st.autohide {
                let _ = KillTimer(h, TIMER_HIDECHECK);
                return LRESULT(0);
            }
            if want_hidden() != st.hidden {
                let _ = KillTimer(h, TIMER_HIDECHECK);
                ui::frame_clock(st.icons, WM_DOCKFRAME, true);
            }
            return LRESULT(0);
        }
        WM_DOCKFRAME => {
            let now = anim::now();
            let dt = if st.last_frame != 0.0 { ((now - st.last_frame) / 1000.0).clamp(0.0, 0.05) as f32 } else { 0.016 };
            st.last_frame = now;
            // ampliação: chega ao alvo em ~0,15 s (exponencial por tempo, igual em 60 ou 144 Hz)
            let target = if st.mouse_x >= 0.0 && !st.dragging { 1.0 } else { 0.0 };
            st.mag_amt += (target - st.mag_amt) * (1.0 - (-dt / 0.05).exp());
            if (target - st.mag_amt).abs() < 0.002 {
                st.mag_amt = target;
            }
            if st.autohide {
                st.hidden = want_hidden();
                st.reveal = (st.reveal + if st.hidden { -dt } else { dt } / 0.32).clamp(0.0, 1.0);
            } else {
                st.reveal = 1.0;
            }
            if st.items.iter().any(|it| it.kind == Kind::MinWin && it.leaving && slot_factor(it) <= 0.001) {
                build_items();
            }
            if st.hover >= 0 && !st.dragging && st.press < 0 && crate::previa::ligado() {
                atualiza_previa(st.hover); // a prévia acompanha o ícone enquanto a ampliação o move
            }
            let an = animating();
            paint();
            if !an && !st.autohide {
                ui::frame_clock(st.icons, WM_DOCKFRAME, false);
            } else if !an && st.autohide && st.reveal == if st.hidden { 0.0 } else { 1.0 } {
                // ocultação parada: sem quadro a cada atualização, só uma olhada a cada 100 ms
                ui::frame_clock(st.icons, WM_DOCKFRAME, false);
                SetTimer(st.icons, TIMER_HIDECHECK, 100, None);
            }
            ui::frame_ack(h, WM_DOCKFRAME);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}
unsafe extern "system" fn back_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let _g = UseView::new(view_of_hwnd(h));
    back_proc_v(h, m, w, l)
}
unsafe fn back_proc_v(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
unsafe extern "system" fn thumb_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let _g = UseView::new(view_of_hwnd(h));
    thumb_proc_v(h, m, w, l)
}
unsafe fn thumb_proc_v(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(h, m, w, l),
    }
}
unsafe extern "system" fn def_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}
// ---- interface pública
pub fn hwnd() -> HWND {
    d().icons
}
pub fn fundo() -> HWND {
    d().back
}
/// o vidro do Dock na tela (o que o último desenho guardou em "WacOSDockVidro"); None = fora da tela/oculto
/// A barra de menus embaixo mede o Dock principal. Chamada durante o desenho do Dock de outro monitor (Dock em todos os
/// monitores), a medida vinha do Dock de lá, fora do monitor principal, e a barra subia para o topo sem motivo.
pub fn vidro_principal() -> Option<RECT> {
    let _g = UseView::new(0);
    vidro()
}
/// reserved_height do Dock principal
pub fn reserved_height_principal() -> i32 {
    let _g = UseView::new(0);
    reserved_height()
}
pub fn vidro() -> Option<RECT> {
    let ic = d().icons;
    unsafe {
        if ic.0.is_null() || !IsWindowVisible(ic).as_bool() {
            return None;
        }
        let pk = GetPropW(ic, w!("WacOSDockVidro")).0 as usize;
        let mut wr = RECT::default();
        if pk == 0 || GetWindowRect(ic, &mut wr).is_err() {
            return None;
        }
        let out = RECT { left: wr.left + (pk & 0xFFFF) as i32, top: wr.top + ((pk >> 16) & 0xFFFF) as i32, right: wr.left + ((pk >> 32) & 0xFFFF) as i32, bottom: wr.top + ((pk >> 48) & 0xFFFF) as i32 };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut x = RECT::default();
        if GetMonitorInfoW(MonitorFromRect(&out, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() && IntersectRect(&mut x, &out, &mi.rcMonitor).as_bool() && x == out {
            Some(out)
        } else {
            None
        }
    }
}
pub fn monitor_handle() -> HMONITOR {
    dock_mon()
}
pub fn posicao() -> i32 {
    pos()
}
/// a espessura do Dock na borda dele (+ a folga, dock_folga); com ocultação, nada
pub fn reserved_height() -> i32 {
    // dock_reservar=0: o Dock fica sempre visível, mas não tira espaço das janelas (elas passam por baixo). Com o
    // Explorer brigando pela área de trabalho, a reserva fazia o Dock e as janelas tremerem a cada segundo
    if d().icons.0.is_null() || d().autohide || d().desligado || shell::setting("dock_reservar", "1") == "0" {
        return 0;
    }
    ((d().tile + pad_top() + pad_bottom() + margin() + d().folga_pt) * sc()).round() as i32
}
fn read_settings() {
    load_folders(); // o dock-pastas.txt pode ter mudado (issue #108)
    let st = d();
    let num = |k: &str, def: f32| {
        let v = shell::setting(k, "");
        if v.is_empty() {
            def
        } else {
            v.parse().unwrap_or(def)
        }
    };
    st.tile = num("tamanho", 48.0);
    st.large = num("ampliacao_tamanho", 128.0);
    st.magnify = shell::setting("ampliacao", "0") == "1";
    let oc = shell::setting("ocultar", "0");
    st.autohide = oc == "1" || oc == "inteligente";
    st.desligado = oc == "desligado";
    st.smart = oc == "inteligente";
    if st.mon != 0 && dock_oculto_em(st.mon) {
        // dock_ocultar_em: neste monitor o Dock fica oculto e aparece com o ponteiro na borda (os outros não mudam)
        st.autohide = true;
        st.smart = false;
    }
    st.barra_oculto = shell::setting("dock_barra_oculto", "1") == "1";
    st.tile = st.tile.clamp(16.0, 128.0);
    st.tile_want = st.tile;
    st.large = st.large.clamp(st.tile, 256.0);
    st.espaco = num("dock_espaco", 0.0).clamp(0.0, 48.0);
    st.folga_pt = num("dock_folga", 0.0).clamp(0.0, 24.0);
    st.margem_pt = num("dock_margem", -1.0);
    if st.margem_pt >= 0.0 {
        st.margem_pt = st.margem_pt.min(80.0);
    }
    st.raio_pct = num("dock_raio", -1.0);
    if st.raio_pct >= 0.0 {
        st.raio_pct = (st.raio_pct / 100.0).min(1.0);
    }
    st.vidro_opac = num("dock_opacidade", -1.0);
    if st.vidro_opac >= 0.0 {
        st.vidro_opac = (st.vidro_opac / 100.0).min(1.0);
    }
    st.vidro_cor = match shell::setting("dock_cor", "auto").as_str() {
        "clara" => 1,
        "escura" => 2,
        "destaque" => 3,
        _ => 0,
    };
    st.mostra_sep = shell::setting("dock_separador", "1") != "0";
    st.separa_abertos = shell::setting("dock_separar_abertos", "1") != "0";
    st.mostra_launchpad = shell::setting("dock_launchpad", "1") != "0";
    st.mostra_finder = shell::setting("dock_finder", "1") != "0";
    st.indicador = (shell::setting("dock_indicador", "ponto") == "traco") as i32;
    st.indicador_grande = shell::setting("dock_indicador_tamanho", "normal") == "grande";
    st.min_no_icone = shell::setting("dock_minimizar_no_icone", "0") == "1";
    st.rotulos = shell::setting("dock_rotulos", "1") != "0";
    st.pos = match shell::setting("dock_posicao", "baixo").as_str() {
        "esquerda" => 1,
        "direita" => 2,
        _ => 0,
    };
    st.custom_icon.clear();
    fit_tile();
}
/// chegou ou saiu notificação: redesenha os badges (o número subiu: o ícone dá um pulo)
pub fn badges_changed() {
    each(badges_changed_v); // PR #355: em todos os Docks
}
fn badges_changed_v() {
    let mut any = false;
    for a in apps::list().iter() {
        let n = badge_count(a);
        if let Some(&f) = d().last_badge.get(&a.id) {
            if n > f && shell::setting("pulo_notificacao", "1") == "1" {
                d().nudge.insert(a.id.clone(), unsafe { GetTickCount() });
                any = true;
            }
        }
        d().last_badge.insert(a.id.clone(), n);
    }
    if any {
        ui::frame_clock(d().icons, WM_DOCKFRAME, true);
    }
    if !d().icons.0.is_null() {
        paint();
    }
}
pub fn icons_changed() {
    each(icons_changed_v); // PR #355: em todos os Docks
}
fn icons_changed_v() {
    d().bmps.clear();
    d().custom_icon.clear();
    if !d().icons.0.is_null() {
        paint();
    }
}
pub fn reload_settings() {
    each(reload_settings_v); // PR #355: em todos os Docks
}
fn reload_settings_v() {
    let (hide, smart, pos0, reserva) = (d().autohide, d().smart, d().pos, reserved_height());
    read_settings();
    if d().icons.0.is_null() {
        return;
    }
    let st = d();
    if pos0 != st.pos {
        log!("Dock: posição {}", ["embaixo", "esquerda", "direita"][st.pos as usize]);
        st.mouse_x = -1.0;
        st.last_mouse_x = -1.0;
        st.hover = -1;
        st.mag_amt = 0.0;
        if st.resizing || st.dragging || st.press >= 0 {
            st.resizing = false;
            st.dragging = false;
            st.drag_out = false;
            st.press = -1;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        for it in st.items.iter_mut() {
            it.cx = 0.0;
        }
    }
    if hide != st.autohide || smart != st.smart {
        st.hidden = false;
        st.covered = false;
        st.cover_at = 0;
        ui::frame_clock(st.icons, WM_DOCKFRAME, true);
    }
    st.win = RECT::default();
    st.last_bg = rf(0.0, 0.0, 0.0, 0.0);
    st.bmps.clear();
    build_items();
    paint();
    if pos0 != d().pos || reserva != reserved_height() {
        crate::apply_work_area();
    }
}
/// as janelas do Dock atual (o principal na criação; os outros monitores em sync_displays)
unsafe fn create_windows(hi: HINSTANCE) -> bool {
    let st = d();
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        st.icons = CreateWindowExW(ex | WS_EX_NOREDIRECTIONBITMAP, w!("ShellDock"), w!("Dock"), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
        // fundo: vidro da Composição (curva suave de qualquer raio); se não der, o acrílico antigo
        st.back = CreateWindowExW(ex | WS_EX_NOREDIRECTIONBITMAP, w!("ShellDockFundo"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
        st.glass = !st.back.0.is_null() && backdrop::attach(st.back);
        if !st.glass {
            if !st.back.0.is_null() {
                let _ = DestroyWindow(st.back);
            }
            st.back = CreateWindowExW(ex, w!("ShellDockFundo"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
        }
        st.owner = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("ShellDockDono"), w!(""), WS_POPUP, -32000, -32000, 1, 1, None, None, hi, None).unwrap_or_default();
        st.thumb_wnd = CreateWindowExW(ex | WS_EX_NOREDIRECTIONBITMAP, w!("ShellDockMinimizadas"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, hi, None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(st.owner, COLORREF(0), 0, LWA_ALPHA);
        if st.icons.0.is_null() || st.back.0.is_null() {
            return false;
        }
        for w in [st.icons, st.back, st.owner, st.thumb_wnd] {
            if !w.0.is_null() {
                apps::ours().push(w);
            }
        }
        st.gi.hwnd = st.icons;
        st.sb.hwnd = st.back;
        let corner: u32 = if st.glass { 1 } else { 2 };
        let _ = DwmSetWindowAttribute(st.back, DWMWINDOWATTRIBUTE(33), &corner as *const _ as *const c_void, 4);
        let no_border: u32 = 0xFFFF_FFFE;
        let _ = DwmSetWindowAttribute(st.back, DWMWINDOWATTRIBUTE(34), &no_border as *const _ as *const c_void, 4);
        if !st.glass {
            ui::acrylic(st.back, if ui::dark() { ACR_DARK } else { ACR_LIGHT });
        }
        st.tf_label = Some(ui::format(13.0, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_CENTER));
        let dt: IDropTarget = DockDrop { programs: std::cell::Cell::new(false), pastas: std::cell::Cell::new(false), view: CUR.load(Ordering::Relaxed) }.into();
        let _ = RegisterDragDrop(st.icons, &dt);
        std::mem::forget(dt);
        build_items();
        let _ = ShowWindow(st.icons, SW_SHOWNOACTIVATE);
    true
}
const TIMER_DISPLAYS: usize = 7102;
/// PR #355: com "Todos os monitores", um Dock em cada monitor além do principal; sem, só o principal
fn sync_displays() {
    if primary().icons.0.is_null() || ctxmenu::is_open() || shell::foto() {
        return;
    }
    let todos = shell::setting("dock_monitor", "") == "todos";
    let mut mons: Vec<isize> = Vec::new();
    if todos {
        unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(hm, &mut mi).as_bool() && mi.dwFlags & MONITORINFOF_PRIMARY == 0 {
                (*(l.0 as *mut Vec<isize>)).push(hm.0 as isize);
            }
            TRUE
        }
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut mons as *mut _ as isize));
        }
        let principal = { let _g = UseView::new(0); dock_mon().0 as isize };
        mons.retain(|&m| m != principal);
    }
    let mut mudou = false;
    // os que saíram (monitor desligado ou a opção desligada)
    let ex = EXTRA.get();
    let mut i = 0;
    while i < ex.len() {
        if mons.contains(&ex[i].mon) {
            i += 1;
            continue;
        }
        let v = ex.remove(i);
        unsafe {
            let _ = RevokeDragDrop(v.icons);
            for w in [v.icons, v.back, v.thumb_wnd, v.owner] {
                if !w.0.is_null() {
                    let _ = DestroyWindow(w);
                }
            }
        }
        log!("Dock: saiu do monitor {:x}", v.mon);
        mudou = true;
    }
    // os novos
    for m in mons {
        if EXTRA.get().iter().any(|b| b.mon == m) {
            continue;
        }
        let mut v = Box::new(new_d());
        v.mon = m;
        v.shell_start = primary().shell_start;
        let ptr = &mut *v as *mut D as usize;
        EXTRA.get().push(v);
        let _g = UseView::new(ptr);
        read_settings();
        let hi = unsafe { HINSTANCE(comum::windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(|x| x.0).unwrap_or_default()) };
        if unsafe { create_windows(hi) } {
            log!("Dock: também no monitor {m:x}");
            paint_v();
        }
        mudou = true;
    }
    if mudou {
        crate::apply_work_area();
    }
}
/// PR #355: o Dock deste monitor existe (o principal ou o de "Todos os monitores")
pub fn on_monitor(hm: HMONITOR) -> bool {
    view_of_monitor(hm).is_some()
}
/// o espaço que o Dock deste monitor reserva na borda (px)
pub fn reserved_on(hm: HMONITOR) -> i32 {
    match view_of_monitor(hm) {
        Some(v) => {
            let _g = UseView::new(v);
            reserved_height()
        }
        None => 0,
    }
}
pub fn create(hi: HINSTANCE) -> bool {
    read_settings();
    let st = d();
    st.shell_start = now_ft();
    unsafe {
        let _ = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(fg_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(back_proc), hInstance: hi, lpszClassName: w!("ShellDockFundo"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(icons_proc), hInstance: hi, lpszClassName: w!("ShellDock"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(def_proc), hInstance: hi, lpszClassName: w!("ShellDockDono"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(thumb_proc), hInstance: hi, lpszClassName: w!("ShellDockMinimizadas"), ..Default::default() });
        if !create_windows(hi) {
            return false;
        }
        // PR #355: confere os monitores a cada meio segundo (Dock em todos: um Dock por monitor)
        SetTimer(st.icons, TIMER_DISPLAYS, 500, None);
    }
    paint();
    if d().autohide {
        ui::frame_clock(d().icons, WM_DOCKFRAME, true);
    }
    true
}
/// tela: onde a janela minimizada vai parar (no ícone do app com dock_minimizar_no_icone)
pub fn minimize_target(h: HWND) -> RECT {
    // PR #355: com um Dock em cada monitor, o do monitor da janela
    if FUNDO.load(Ordering::Relaxed) == 0 && !EXTRA.get().is_empty() && !h.0.is_null() {
        if let Some(v) = view_of_monitor(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }) {
            let _g = UseView::new(v);
            return minimize_target(h);
        }
    }
    if d().min_no_icone && !h.0.is_null() {
        let r = app_icon_target(h);
        if r.right > r.left {
            return r;
        }
    }
    if let Some(it) = d().items.iter().find(|it| it.kind == Kind::Trash) {
        let (cx, s, top) = (it.cx - slot() / 2.0, d().tile, d().bg.top + pad_top());
        return to_screen_rect(rf(cx - s / 2.0, top, cx + s / 2.0, top + s));
    }
    RECT::default()
}
/// tela: o ícone do app dono da janela (vazio se não está no Dock)
pub fn app_icon_target(h: HWND) -> RECT {
    // PR #355: com um Dock em cada monitor, o do monitor da janela
    if FUNDO.load(Ordering::Relaxed) == 0 && !EXTRA.get().is_empty() && !h.0.is_null() {
        if let Some(v) = view_of_monitor(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }) {
            let _g = UseView::new(v);
            return app_icon_target(h);
        }
    }
    if h.0.is_null() {
        return RECT::default();
    }
    let Some(id) = apps::of_window(h).map(|a| a.id.clone()) else { return RECT::default() };
    for it in d().items.clone().iter() {
        if it.kind == Kind::App && apps::list().get(it.app as usize).is_some_and(|a| a.id == id) {
            return icon_slot_rect(it);
        }
    }
    RECT::default()
}
/// apps mudaram
pub fn update() {
    each(update_v); // PR #355: em todos os Docks
}
fn update_v() {
    build_items();
    d().last_frame = 0.0;
    if animating() {
        ui::frame_clock(d().icons, WM_DOCKFRAME, true);
    }
    paint();
}
/// app em tela cheia na frente: some (as miniaturas das minimizadas também)
/// PR #355: tela cheia no monitor `fm` (ou tela travada): some o Dock daquele monitor
pub fn set_fullscreen_mon(locked: bool, fs: bool, fm: HMONITOR) {
    each(|| set_fullscreen_v(locked || (fs && fm == dock_mon())));
}
pub fn set_fullscreen(on: bool) {
    each(|| set_fullscreen_v(on));
}
fn set_fullscreen_v(on: bool) {
    let st = d();
    if st.icons.0.is_null() || on == st.fullscreen {
        return;
    }
    st.fullscreen = on;
    unsafe {
        if on {
            let _ = ShowWindow(st.icons, SW_HIDE);
            let _ = ShowWindow(st.back, SW_HIDE);
            if !st.thumb_wnd.0.is_null() {
                let _ = ShowWindow(st.thumb_wnd, SW_HIDE);
            }
            return;
        }
    }
    st.win = RECT::default();
    st.last_bg = rf(0.0, 0.0, 0.0, 0.0);
    paint();
}
pub fn apply_theme() {
    each(apply_theme_v); // PR #355: em todos os Docks
}
fn apply_theme_v() {
    if d().icons.0.is_null() {
        return;
    }
    if !d().glass {
        ui::acrylic(d().back, if ui::dark() { ACR_DARK } else { ACR_LIGHT });
    }
    d().last_bg = rf(0.0, 0.0, 0.0, 0.0);
    paint();
}
/// Leopard: a pasta Aplicativos (o item do Launchpad, à direita) como Pilha em Grade
pub fn open_apps_stack() {
    if let Some(it) = d().items.iter().find(|it| it.kind == Kind::Launchpad) {
        pilhas::show_apps(to_screen(it.cx, d().bg.top - 4.0));
    }
}
pub fn open_downloads_stack() {
    if let Some(it) = d().items.iter().find(|it| it.kind == Kind::Downloads) {
        pilhas::show(to_screen(it.cx, d().bg.top - 4.0));
    }
}
/// por cima de janelas de tela inteira nossas (Launchpad)
pub fn raise() {
    each(raise_v); // PR #355: em todos os Docks
}
fn raise_v() {
    let st = d();
    if st.icons.0.is_null() {
        return;
    }
    let alheias = shell::alheias_no_topo();
    unsafe {
        let _ = SetWindowPos(st.back, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetWindowPos(st.icons, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        if !st.thumb_wnd.0.is_null() {
            let _ = SetWindowPos(st.thumb_wnd, st.icons, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); // miniaturas acima do vidro
        }
    }
    menus_por_cima();
    shell::devolve_alheias(&alheias);
}
/// modo foto: o Dock desenhado na tela da foto (tela: px; escala), com o mouse opcional sobre um app (etiqueta e
/// ampliação)
pub fn foto(tela: RECT, escala: f32, mouse_no_app: Option<usize>) {
    d().foto = Some((tela, escala));
    read_settings();
    if d().autohide && mouse_no_app.is_none() {
        d().reveal = 0.0; // ocultar ligado: a foto mostra o Dock escondido (e a barrinha da borda)
    }
    d().tf_label = Some(ui::format(13.0, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_CENTER));
    build_items();
    layout();
    if let Some(n) = mouse_no_app {
        if let Some(i) = d().items.iter().position(|it| it.kind == Kind::App && it.app as usize == n) {
            d().hover = i as i32;
            d().mouse_x = d().items[i].cx;
            d().last_mouse_x = d().mouse_x;
            d().mag_amt = 1.0;
            layout();
        }
    }
    paint();
}
