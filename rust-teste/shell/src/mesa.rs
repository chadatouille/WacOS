//! mesa.cpp: a mesa própria (papel de parede + ícones da Área de Trabalho), para o Shell rodar sem a mesa do Explorador.
//! Ajuste `explorer`: fundo (padrão: o Explorador fica rodando escondido, a nossa mesa por cima da dele), 1 (a mesa é o
//! Explorador; a nossa só cobre o buraco se ele cair) ou 0 (o Shell pede ao Explorador para sair e vira o shell).
//! O vigia (--mesa-vigia) abre o Explorador se o Shell sumir, e reinicia o Shell travado (sem pulso há 20 s).
//! Ícones no jeito do Mac: grade a partir do canto de cima à direita, nome branco com sombra, seleção azul, posição
//! livre ("Ordenar Por > Nenhum") ou na grade, Pilhas, retângulo de seleção, arrastar (OLE), soltar, F2, Delete, Ctrl+C/X/V.
//! O botão direito num ícone abre o menu do shell do Windows (com as extensões) no visual do Mac (comum::ctxmenu); no
//! vazio, o menu da mesa com "Mais Opções do Windows…".
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::Mutex;

use comum::ctxmenu::{self, Item as MItem};
use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Dwm::*;
use comum::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::Graphics::Imaging::*;
use comum::windows::Win32::Storage::FileSystem::*;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::DataExchange::*;
use comum::windows::Win32::System::LibraryLoader::*;
use comum::windows::Win32::System::Memory::*;
use comum::windows::Win32::System::Ole::*;
use comum::windows::Win32::System::Registry::*;
use comum::windows::Win32::System::SystemInformation::*;
use comum::windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use comum::windows::Win32::System::Threading::*;
use comum::windows::Win32::UI::Controls::*;
use comum::windows::Win32::UI::HiDpi::GetDpiForWindow;
use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
use comum::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::widgets;
use crate::jogo;
use crate::quicklook;
use crate::{apps, dock, liquid, log, menubar, shell, ui};

const DESK_CLASS: PCWSTR = w!("SequoiaMesa");
const CTL_CLASS: PCWSTR = w!("SequoiaMesaControle");
const WM_MS_ICONS: u32 = WM_APP + 90;
const WM_MS_CHANGED: u32 = WM_APP + 91;
const WM_MS_SHN: u32 = WM_APP + 92;
const WM_MS_ENDEDIT: u32 = WM_APP + 93;
const WM_MS_REBUILD: u32 = WM_APP + 94;
const WM_MS_WALLNOW: u32 = WM_APP + 95;
const EXPLORER_EXIT: u32 = WM_USER + 436; // "Sair do Explorador" (Shell_TrayWnd)
const MARGIN_R: f32 = 10.0;
const MARGIN_T: f32 = 8.0;
const LABEL_GAP: f32 = 5.0;
const WINLOGON: &str = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon";

struct Medidas {
    icon: f32,
    cell_w: f32,
    cell_h: f32,
    label_h: f32,
    texto: f32,
}
#[derive(Default)]
struct Mon {
    h: HWND,
    r: RECT,
    primary: bool,
    wall_dc: HDC,
    buf_dc: HDC,
    wall: HBITMAP,
    buf: HBITMAP,
    wall_old: HGDIOBJ,
    buf_old: HGDIOBJ,
    buf_bits: usize,
    rt: Option<ID2D1DCRenderTarget>,
}
#[derive(Default, Clone)]
struct Item {
    path: String,
    name: String,
    key: String,
    dir: bool,
    mtime: u64,
    col: i32,
    row: i32,
    ox: f32,
    oy: f32,
    sel: bool,
    px: Vec<u8>,
    iw: u32,
    ih: u32,
    bmp: Option<ID2D1Bitmap>,
    loading: bool,
    stack: bool,
    kind: i32,
}
struct S {
    hi: HINSTANCE,
    msg_wnd: HWND,
    ctl: HWND,
    m: Medidas,
    we_closed: bool,
    explorer_at_start: bool,
    close_asked_at: u32,
    close_tries: i32,
    explorer_gone_at: u32,
    orig_min: MINIMIZEDMETRICS,
    min_changed: bool,
    end_event: HANDLE,
    user_desk: String,
    public_desk: String,
    pos_file: String,
    mons: Vec<Mon>,
    items: Vec<Item>,
    stacks: bool,
    open_stacks: BTreeSet<i32>,
    pos: BTreeMap<String, (i32, i32)>,
    off: BTreeMap<String, (f32, f32)>,
    grab: POINT,
    tf: Option<IDWriteTextFormat>,
    tf_key: (f32, f32),
    br: Option<ID2D1SolidColorBrush>,
    br_rt: usize,
    press: i32,
    press_pt: POINT,
    press_ctrl: bool,
    band: bool,
    band_a: POINT,
    band_b: POINT,
    band_orig: Vec<bool>,
    drag_src: bool,
    drag_anchor: i32,
    drop_hi: i32,
    drop_hint: POINT,
    drop_hint_at: u32,
    rename_after: String,
    edit: HWND,
    edit_old: isize,
    edit_idx: i32,
    edit_font: HFONT,
    edit_ending: bool,
    shn_id: u32,
    watch_stop: HANDLE,
    blocked: Vec<RECT>,
    /// os retângulos dos widgets da última arrumação (issue #504)
    widgets_vistos: Vec<RECT>,
    live: bool,
    live_last: u32,
    force_rebuild: bool,
    rebuild_later: bool,
    shown: Vec<HWND>,
    frente_antes: isize, // a janela que estava na frente quando a mesa apareceu (issue #297)
    last_state: i32,
    last_wall: String,
    last_wall_check: u32,
    last_ghost_check: u32,
    last_start: u32,
    told: bool,
    tick_n: i32,
    widgets_last: Vec<RECT>,
    last_icons: i32,
    tema_antes: i32,
    no_explorer_on_exit: bool,
    /// modo foto: tamanho da tela (px) e escala
    foto: Option<(i32, i32, f32)>,
    fs: ui::GpuSurface,
}
static SS: Global<Option<S>> = Global::new(None);
fn s() -> &'static mut S {
    SS.get().get_or_insert_with(|| S {
        hi: HINSTANCE::default(),
        msg_wnd: HWND::default(),
        ctl: HWND::default(),
        m: Medidas { icon: 64.0, cell_w: 106.0, cell_h: 108.0, label_h: 32.0, texto: 12.0 },
        we_closed: false,
        explorer_at_start: false,
        close_asked_at: 0,
        close_tries: 0,
        explorer_gone_at: 0,
        orig_min: MINIMIZEDMETRICS { cbSize: std::mem::size_of::<MINIMIZEDMETRICS>() as u32, ..Default::default() },
        min_changed: false,
        end_event: HANDLE::default(),
        user_desk: String::new(),
        public_desk: String::new(),
        pos_file: String::new(),
        mons: Vec::new(),
        items: Vec::new(),
        stacks: false,
        open_stacks: BTreeSet::new(),
        pos: BTreeMap::new(),
        off: BTreeMap::new(),
        grab: POINT { x: -1, y: -1 },
        tf: None,
        tf_key: (0.0, 0.0),
        br: None,
        br_rt: 0,
        press: -1,
        press_pt: POINT::default(),
        press_ctrl: false,
        band: false,
        band_a: POINT::default(),
        band_b: POINT::default(),
        band_orig: Vec::new(),
        drag_src: false,
        drag_anchor: -1,
        drop_hi: -1,
        drop_hint: POINT { x: -1, y: -1 },
        drop_hint_at: 0,
        rename_after: String::new(),
        edit: HWND::default(),
        edit_old: 0,
        edit_idx: -1,
        edit_font: HFONT::default(),
        edit_ending: false,
        shn_id: 0,
        watch_stop: HANDLE::default(),
        blocked: Vec::new(),
        widgets_vistos: Vec::new(),
        live: false,
        live_last: 0,
        force_rebuild: false,
        rebuild_later: false,
        shown: Vec::new(),
        frente_antes: 0,
        last_state: -1,
        last_wall: String::new(),
        last_wall_check: 0,
        last_ghost_check: 0,
        last_start: 0,
        told: false,
        tick_n: 0,
        widgets_last: Vec::new(),
        last_icons: -1,
        tema_antes: -1,
        no_explorer_on_exit: false,
        foto: None,
        fs: ui::GpuSurface::default(),
    })
}
static STANDALONE: AtomicBool = AtomicBool::new(false);
static UWP_WANT: AtomicBool = AtomicBool::new(false);
static UWP_PENDING: Mutex<String> = Mutex::new(String::new());
static UWP_IDLE_SINCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static FUNDO: AtomicBool = AtomicBool::new(true);
static WALL_NOW: Mutex<String> = Mutex::new(String::new());
static ICON_GEN: AtomicI32 = AtomicI32::new(0);
static CTL: AtomicIsize = AtomicIsize::new(0);
struct Loaded {
    gen: i32,
    key: String,
    w: u32,
    h: u32,
    px: Vec<u8>,
}
static LOADED: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());

/// relê as medidas (Ajustes > Mesa e Dock > Personalizar a Mesa); true se mudaram
fn ler_medidas() -> bool {
    let st = s();
    let num = |k: &str, d: f32| {
        let v = shell::setting(k, "");
        if v.is_empty() {
            d
        } else {
            v.replace(',', ".").parse().unwrap_or(d)
        }
    };
    let icon = num("mesa_icone_tamanho", 64.0).clamp(16.0, 128.0);
    let esp = num("mesa_espaco", 0.0).clamp(-20.0, 80.0);
    let txt = num("mesa_texto", 12.0).clamp(10.0, 16.0);
    let m = &mut st.m;
    let mudou = icon != m.icon || txt != m.texto || icon + 42.0 + esp != m.cell_w;
    m.icon = icon;
    m.texto = txt;
    m.label_h = (txt * 2.67).round(); // duas linhas de nome
    m.cell_w = (icon + 42.0 + esp).max(icon + 8.0);
    m.cell_h = (icon + 12.0 + m.label_h + esp).max(icon + m.label_h);
    mudou
}
fn livre() -> bool {
    shell::setting("mesa_grade", "0") != "1"
}
fn icones_on() -> bool {
    shell::setting("mesa_icones", "1") != "0"
}
fn lower(t: &str) -> String {
    t.to_lowercase()
}
fn parent(p: &str) -> String {
    p.rsplit_once('\\').map(|x| x.0.to_string()).unwrap_or_else(|| p.to_string())
}
fn ext_of(p: &str) -> String {
    let f = p.rsplit('\\').next().unwrap_or(p);
    f.rfind('.').map(|i| f[i..].to_lowercase()).unwrap_or_default()
}
fn primary() -> Option<&'static mut Mon> {
    let st = s();
    let i = st.mons.iter().position(|m| m.primary).unwrap_or(0);
    st.mons.get_mut(i)
}
fn sc() -> f32 {
    if let Some((_, _, k)) = s().foto {
        return k;
    }
    match primary() {
        Some(p) if !p.h.0.is_null() => unsafe { GetDpiForWindow(p.h) as f32 / 96.0 },
        _ => 1.0,
    }
}
fn pid_of(h: HWND) -> u32 {
    let mut p = 0;
    if !h.0.is_null() {
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    }
    p
}
fn class_of(h: HWND) -> String {
    shell::class_name(h)
}
// ------------------------------------------------------------------ Explorador
/// a janela da mesa do Explorador mais de cima (Progman ou WorkerW visível): a nossa fica logo acima dela
fn top_explorer_desk() -> HWND {
    unsafe {
        let me = GetCurrentProcessId();
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() {
            let c = class_of(h);
            if (c == "Progman" || c == "WorkerW") && pid_of(h) != me && IsWindowVisible(h).as_bool() {
                return h;
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    HWND::default()
}
fn explorer_progman() -> HWND {
    unsafe {
        let me = GetCurrentProcessId();
        let sh = GetShellWindow();
        if !sh.0.is_null() && pid_of(sh) != me && class_of(sh) == "Progman" {
            return sh;
        }
        let mut h = HWND::default();
        loop {
            h = FindWindowExW(None, h, w!("Progman"), None).unwrap_or_default();
            if h.0.is_null() || pid_of(h) != me {
                return h;
            }
        }
    }
}
fn explorer_tray_of(pid: u32) -> HWND {
    unsafe {
        let mut h = HWND::default();
        loop {
            h = FindWindowExW(None, h, w!("Shell_TrayWnd"), None).unwrap_or_default();
            if h.0.is_null() || pid_of(h) == pid {
                return h;
            }
        }
    }
}
fn ft64(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}
fn process_age_sec(pid: u32) -> f64 {
    unsafe {
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 1e9 };
        let (mut c, mut e, mut k, mut u) = Default::default();
        let mut age = 1e9;
        if GetProcessTimes(hp, &mut c, &mut e, &mut k, &mut u).is_ok() {
            age = (ft64(GetSystemTimeAsFileTime()) - ft64(c)) as f64 / 1e7;
        }
        let _ = CloseHandle(hp);
        age
    }
}
fn reg_str(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut cb = (buf.len() * 2) as u32;
    let (k, n) = (wz(key), wz(name));
    unsafe { RegGetValueW(root, pc(&k), pc(&n), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut cb)).ok().ok()? };
    Some(from_w(&buf))
}
/// o shell do Windows (Winlogon, valor Shell) é o WacOSShell?
fn winlogon_is_ours() -> bool {
    reg_str(HKEY_CURRENT_USER, WINLOGON, "Shell").is_some_and(|s| {
        let l = lower(&s);
        l.contains("wacosshell.exe") || l.contains("sequoiashell.exe")
    })
}
fn set_winlogon_shell(v: &str) {
    let (k, n, d) = (wz(WINLOGON), wz("Shell"), wz(v));
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, pc(&k), pc(&n), REG_SZ.0, Some(d.as_ptr() as *const _), (d.len() * 2) as u32);
    }
}
fn image_name(pid: u32) -> String {
    unsafe {
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut b = [0u16; 260];
        let mut n = 260u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(hp);
        if ok {
            String::from_utf16_lossy(&b[..n as usize])
        } else {
            String::new()
        }
    }
}
/// Explorador "fantasma": um explorer.exe com janelas de mesa (WorkerW) sem ser a mesa e sem janela visível. Todo
/// Explorador aberto depois dele travava ~3 s depois de nascer (08/11/2026). Só os que já rodam há `min_age` s.
fn close_ghost_explorers(min_age: f64, why: &str) {
    unsafe {
        let shell_pid = pid_of(GetShellWindow());
        let mut procs: HashMap<u32, (bool, bool)> = HashMap::new();
        unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
            let m = &mut *(l.0 as *mut HashMap<u32, (bool, bool)>);
            let e = m.entry(pid_of(h)).or_default();
            let c = class_of(h);
            if c == "WorkerW" || c == "Progman" {
                e.0 = true;
            } else if IsWindowVisible(h).as_bool() {
                e.1 = true;
            }
            TRUE
        }
        let _ = EnumWindows(Some(cb), LPARAM(&mut procs as *mut _ as isize));
        for (pid, (desk, visible)) in procs {
            if !desk || visible || pid == shell_pid || pid == GetCurrentProcessId() {
                continue;
            }
            if lower(&image_name(pid)).ends_with("explorer.exe") && process_age_sec(pid) >= min_age {
                if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let ok = TerminateProcess(hp, 0).is_ok();
                    let _ = CloseHandle(hp);
                    log!("mesa: Explorador fantasma encerrado (pid {pid}, {why}): {ok}");
                }
            }
        }
    }
}
// fundo = chamado pelo tick da thread da interface: a espera pela mesa do Explorador (até 16,5 s) vai para outra thread.
// Antes ela ficava na thread da interface e, no login com o Shell registrado, o WacOS ficava parado 16 s inteiros quando
// o Explorador demorava (issue #199: a sentinela pegou 16453 ms nesse sleep). Ao sair (e no vigia) continua esperando:
// o processo pode acabar antes de uma thread devolver o valor do Winlogon.
static TROCANDO_SHELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn start_explorer(why: &str) {
    start_explorer_em(why, false)
}
fn start_explorer_em(why: &str, fundo: bool) {
    if shell::foto() || !explorer_progman().0.is_null() {
        return;
    }
    if TROCANDO_SHELL.load(Ordering::SeqCst) {
        return; // outra abertura ainda está esperando a mesa dele
    }
    close_ghost_explorers(0.0, "antes de abrir o Explorador");
    // com o WacOSShell como shell do Windows, o explorer.exe se abre só como janela de pasta: por alguns segundos o
    // valor volta a ser explorer.exe (ele confere ao abrir) e depois é devolvido
    let saved = reg_str(HKEY_CURRENT_USER, WINLOGON, "Shell").unwrap_or_default();
    let swap = winlogon_is_ours();
    if swap {
        set_winlogon_shell("explorer.exe");
        log!("mesa: Winlogon Shell = explorer.exe por alguns segundos (era {saved})");
    }
    let mut win = [0u16; 260];
    unsafe { GetWindowsDirectoryW(Some(&mut win)) };
    let win = from_w(&win);
    match std::process::Command::new(format!("{win}\\explorer.exe")).current_dir(&win).spawn() {
        Ok(_) => log!("mesa: Explorador aberto de novo ({why})"),
        Err(e) => log!("mesa: ERRO abrindo o Explorador ({e})"),
    }
    if swap {
        let espera = move || {
            for _ in 0..60 {
                if !explorer_progman().0.is_null() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            std::thread::sleep(std::time::Duration::from_millis(1500));
            set_winlogon_shell(&saved);
            log!("mesa: Winlogon Shell devolvido ({saved}); Explorador {}", if explorer_progman().0.is_null() { "NÃO virou a mesa" } else { "é a mesa" });
            TROCANDO_SHELL.store(false, Ordering::SeqCst);
        };
        TROCANDO_SHELL.store(true, Ordering::SeqCst);
        if fundo {
            std::thread::spawn(espera);
        } else {
            espera();
        }
    }
}
fn call_user32(name: &str, h: HWND) -> bool {
    unsafe {
        let Ok(m) = GetModuleHandleW(w!("user32.dll")) else { return false };
        let n = std::ffi::CString::new(name).unwrap();
        match GetProcAddress(m, PCSTR(n.as_ptr() as *const u8)) {
            Some(f) => {
                let f: unsafe extern "system" fn(HWND) -> BOOL = std::mem::transmute(f);
                f(h).as_bool()
            }
            None => false,
        }
    }
}
// pulso: a thread da interface soma 1 numa memória com nome que o vigia lê; parado há 20 s, o vigia reinicia o Shell
static PULSE: AtomicIsize = AtomicIsize::new(0);
static PULSE_AT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn bump_pulse() {
    let p = PULSE.load(Ordering::Relaxed);
    if p != 0 {
        unsafe { (*(p as *const std::sync::atomic::AtomicI32)).fetch_add(1, Ordering::Relaxed) };
    }
}
unsafe extern "system" fn pulse_timer(_: HWND, _: u32, _: usize, _: u32) {
    bump_pulse();
}
fn start_watchdog() {
    let st = s();
    unsafe {
        if PULSE.load(Ordering::Relaxed) == 0 {
            let pn = wz(&format!("SequoiaShellPulso-{}", GetCurrentProcessId()));
            if let Ok(map) = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, 4, pc(&pn)) {
                let v = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, 4); // fica aberta até o Shell sair
                PULSE.store(v.Value as isize, Ordering::Relaxed);
            }
            SetTimer(None, 0, 1000, Some(pulse_timer));
        }
        if !st.end_event.is_invalid() {
            let _ = ResetEvent(st.end_event);
        } else {
            let n = wz(&format!("SequoiaMesaFim-{}", GetCurrentProcessId()));
            st.end_event = CreateEventW(None, true, false, pc(&n)).unwrap_or_default();
        }
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(&exe).arg("--mesa-vigia").arg(GetCurrentProcessId().to_string()).creation_flags(0x0800_0000).spawn();
    }
}
// ------------------------------------------------------------------ papel de parede
#[derive(Clone, Default)]
struct Wall {
    path: String,
    style: i32,
    tile: bool,
    bg: u32,
}
fn read_wall() -> Wall {
    let mut w = Wall { style: 10, ..Default::default() };
    let d = "Control Panel\\Desktop";
    w.path = reg_str(HKEY_CURRENT_USER, d, "WallPaper").unwrap_or_default();
    if let Some(v) = reg_str(HKEY_CURRENT_USER, d, "WallpaperStyle") {
        w.style = v.trim().parse().unwrap_or(10);
    }
    w.tile = reg_str(HKEY_CURRENT_USER, d, "TileWallpaper").is_some_and(|v| v.trim() != "0");
    w.bg = match reg_str(HKEY_CURRENT_USER, "Control Panel\\Colors", "Background") {
        Some(v) => {
            let n: Vec<u32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if n.len() == 3 {
                0xFF00_0000 | (n[0] << 16) | (n[1] << 8) | n[2]
            } else {
                0xFF00_0000
            }
        }
        None => 0xFF00_0000,
    };
    {
        // escolhido agora no Ajustes: vale até o Explorador gravar o mesmo no registro
        let mut g = WALL_NOW.lock().unwrap();
        if !g.is_empty() {
            if g.eq_ignore_ascii_case(&w.path) {
                g.clear();
            } else {
                w.path = g.clone();
            }
        }
    }
    if w.path.is_empty() || !std::path::Path::new(&w.path).exists() {
        let t = menubar::known_folder(&FOLDERID_RoamingAppData) + "\\Microsoft\\Windows\\Themes\\TranscodedWallpaper";
        if !w.path.is_empty() && std::path::Path::new(&t).exists() {
            w.path = t;
        }
    }
    w
}
/// o papel de parede montado na tela W × H (BGRA), no estilo do Windows (preencher, ajustar, esticar, centralizar, lado a lado)
fn build_wall_px(ww: i32, hh: i32, wl: &Wall) -> Vec<u32> {
    let mut px = vec![wl.bg; (ww * hh) as usize];
    if wl.path.is_empty() {
        return px;
    }
    unsafe {
        let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) else { return px };
        let r = (|| -> Result<()> {
            let dec = wic.CreateDecoderFromFilename(pc(&wz(&wl.path)), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let fr = dec.GetFrame(0)?;
            let cv = wic.CreateFormatConverter()?;
            cv.Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut iw, mut ih) = (0, 0);
            cv.GetSize(&mut iw, &mut ih)?;
            if iw == 0 || ih == 0 {
                return Ok(());
            }
            let (kx, ky) = (ww as f64 / iw as f64, hh as f64 / ih as f64);
            let tile = wl.style == 0 && wl.tile;
            let (mut sw, mut sh) = (iw as i32, ih as i32);
            match if tile { -1 } else { wl.style } {
                2 => (sw, sh) = (ww, hh),
                6 => {
                    let k = kx.min(ky);
                    (sw, sh) = ((iw as f64 * k).round() as i32, (ih as f64 * k).round() as i32);
                }
                0 | -1 => {}
                _ => {
                    let k = kx.max(ky);
                    (sw, sh) = ((iw as f64 * k).round() as i32, (ih as f64 * k).round() as i32);
                }
            }
            let src: IWICBitmapSource = if sw != iw as i32 || sh != ih as i32 {
                let scl = wic.CreateBitmapScaler()?;
                let mode = if ((sw * sh) as u32) < iw * ih { WICBitmapInterpolationModeFant } else { WICBitmapInterpolationModeHighQualityCubic };
                scl.Initialize(&cv, sw as u32, sh as u32, mode)?;
                scl.cast()?
            } else {
                cv.cast()?
            };
            let mut blit = |ox: i32, oy: i32| {
                let (x0, y0, x1, y1) = (ox.max(0), oy.max(0), ww.min(ox + sw), hh.min(oy + sh));
                if x1 <= x0 || y1 <= y0 {
                    return;
                }
                let rc = WICRect { X: x0 - ox, Y: y0 - oy, Width: x1 - x0, Height: y1 - y0 };
                let start = (y0 * ww + x0) as usize;
                let size = (((y1 - y0 - 1) * ww + (x1 - x0)) * 4) as usize;
                let dst = std::slice::from_raw_parts_mut(px.as_mut_ptr().add(start) as *mut u8, size);
                let _ = src.CopyPixels(&rc, (ww * 4) as u32, dst);
            };
            if tile {
                let mut y = 0;
                while y < hh {
                    let mut x = 0;
                    while x < ww {
                        blit(x, y);
                        x += sw;
                    }
                    y += sh;
                }
            } else {
                blit((ww - sw) / 2, (hh - sh) / 2);
            }
            Ok(())
        })();
        if r.is_err() {
            log!("mesa: papel de parede ilegível: {}", wl.path);
        }
    }
    px
}
fn build_wall(ww: i32, hh: i32, wl: &Wall, dc: HDC) -> HBITMAP {
    unsafe {
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: ww, biHeight: -hh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(hb) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return HBITMAP::default() };
        let px = build_wall_px(ww, hh, wl);
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
        hb
    }
}
fn load_wallpapers() {
    let wl = read_wall();
    for m in s().mons.iter_mut() {
        if m.wall_dc.is_invalid() {
            continue;
        }
        let (ww, hh) = (m.r.right - m.r.left, m.r.bottom - m.r.top);
        let nb = build_wall(ww, hh, &wl, m.wall_dc);
        if nb.is_invalid() {
            continue;
        }
        unsafe {
            SelectObject(m.wall_dc, nb);
            if !m.wall.is_invalid() {
                let _ = DeleteObject(m.wall);
            }
        }
        m.wall = nb;
        invalidate(m);
    }
    log!("mesa: papel de parede {} (estilo {}{})", wl.path, wl.style, if wl.tile { ", lado a lado" } else { "" });
    menubar::apply_theme(); // a barra (transparente no Tahoe) refaz a cor do texto
}

// ------------------------------------------------------------------ grade
/// a área de trabalho do monitor principal, em coordenadas da janela dele (a que o Shell reserva: barra e Dock)
fn work() -> RECT {
    let st = s();
    if let Some((w, h, k)) = st.foto {
        return RECT { left: 0, top: (menubar::bar_pt() * k).round() as i32, right: w, bottom: h - dock::reserved_height() };
    }
    let Some(p) = primary() else { return RECT::default() };
    let (w, h) = (p.r.right - p.r.left, p.r.bottom - p.r.top);
    let mon = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    RECT { left: 0, top: menubar::height_on(mon), right: w, bottom: h - dock::reserved_height() }
}
fn cols() -> i32 {
    let (w, k, m) = (work(), sc(), &s().m);
    (((w.right - w.left) as f32 - 2.0 * MARGIN_R * k) / (m.cell_w * k)).max(1.0) as i32
}
fn rows() -> i32 {
    let (w, k, m) = (work(), sc(), &s().m);
    (((w.bottom - w.top) as f32 - MARGIN_T * k) / (m.cell_h * k)).max(1.0) as i32
}
fn cell_rect(col: i32, row: i32) -> RectF {
    let (w, k, m) = (work(), sc(), &s().m);
    let x = w.right as f32 - MARGIN_R * k - (col + 1) as f32 * m.cell_w * k;
    let y = w.top as f32 + MARGIN_T * k + row as f32 * m.cell_h * k;
    rf(x, y, x + m.cell_w * k, y + m.cell_h * k)
}
fn cell_at(p: POINT) -> (i32, i32) {
    let (w, k, m) = (work(), sc(), &s().m);
    let c = ((w.right as f32 - MARGIN_R * k - p.x as f32) / (m.cell_w * k)).floor() as i32;
    let r = ((p.y as f32 - w.top as f32 - MARGIN_T * k) / (m.cell_h * k)).floor() as i32;
    (c.clamp(0, cols() - 1), r.clamp(0, rows() - 1))
}
/// issue #504: as casas embaixo dos widgets ficam bloqueadas (antes o ícone caía atrás do calendário e sumia)
fn read_blocked() {
    let st = s();
    st.blocked.clear();
    if st.foto.is_some() {
        return;
    }
    let Some(p) = primary() else { return };
    let (ox, oy) = (p.r.left, p.r.top);
    for r in crate::widgets::areas() {
        st.blocked.push(RECT { left: r.left - ox, top: r.top - oy, right: r.right - ox, bottom: r.bottom - oy });
    }
}
fn blocked(col: i32, row: i32) -> bool {
    let c = cell_rect(col, row);
    let rc = RECT { left: c.left as i32 + 4, top: c.top as i32 + 4, right: c.right as i32 - 4, bottom: c.bottom as i32 - 4 };
    s().blocked.iter().any(|b| rc.left < b.right && b.left < rc.right && rc.top < b.bottom && b.top < rc.bottom)
}
fn save_positions() {
    let st = s();
    if shell::foto() || st.pos_file.is_empty() {
        return;
    }
    // atômico (.tmp + troca): o Shell encerrado no meio deixava o mesa.txt vazio
    let mut t = String::from("\u{FEFF}");
    for (k, v) in &st.pos {
        match st.off.get(k).filter(|o| o.0 != 0.0 || o.1 != 0.0) {
            Some(o) => t += &format!("{},{},{:.1},{:.1}|{k}\n", v.0, v.1, o.0, o.1),
            None => t += &format!("{},{}|{k}\n", v.0, v.1),
        }
    }
    let tmp = format!("{}.tmp", st.pos_file);
    if std::fs::write(&tmp, t.as_bytes()).is_ok() && std::fs::rename(&tmp, &st.pos_file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}
fn load_positions() {
    let st = s();
    st.pos.clear();
    st.off.clear();
    let Ok(b) = std::fs::read(&st.pos_file) else { return };
    let txt = String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).into_owned();
    for line in txt.lines() {
        let Some((nums, k)) = line.split_once('|') else { continue };
        let n: Vec<&str> = nums.split(',').collect();
        if n.len() < 2 {
            continue;
        }
        let (Ok(c), Ok(r)) = (n[0].trim().parse(), n[1].trim().parse()) else { continue };
        st.pos.insert(k.to_string(), (c, r));
        if n.len() == 4 {
            if let (Ok(x), Ok(y)) = (n[2].trim().parse(), n[3].trim().parse()) {
                st.off.insert(k.to_string(), (x, y));
            }
        }
    }
}
// ---- Pilhas: o tipo de cada arquivo, pela extensão (pastas e atalhos ficam soltos)
const KIND_NAMES: [&str; 9] = ["Capturas de Tela", "Documentos", "Filmes", "Imagens", "Músicas", "PDFs", "Planilhas", "Apresentações", "Outros"];
fn kind_of(it: &Item) -> i32 {
    if it.dir || it.stack {
        return -1;
    }
    let x = ext_of(&it.path);
    let x = x.as_str();
    if matches!(x, ".lnk" | ".url" | ".appref-ms") {
        return -1;
    }
    if [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".webp", ".heic", ".tif", ".tiff", ".svg", ".ico", ".avif", ".raw", ".cr2", ".nef"].contains(&x) {
        let n = lower(&it.name);
        return if n.starts_with("captura de tela") || n.starts_with("screenshot") || n.starts_with("captura") { 0 } else { 3 };
    }
    if [".doc", ".docx", ".txt", ".rtf", ".odt", ".md", ".pages", ".log"].contains(&x) {
        1
    } else if [".mp4", ".mov", ".mkv", ".avi", ".wmv", ".webm", ".m4v", ".flv"].contains(&x) {
        2
    } else if [".mp3", ".wav", ".flac", ".aac", ".m4a", ".ogg", ".wma", ".aif", ".aiff", ".opus"].contains(&x) {
        4
    } else if x == ".pdf" {
        5
    } else if [".xls", ".xlsx", ".csv", ".ods", ".numbers"].contains(&x) {
        6
    } else if [".ppt", ".pptx", ".odp", ".key"].contains(&x) {
        7
    } else {
        8
    }
}
fn build_stacks() {
    let st = s();
    st.items.retain(|i| !i.stack);
    if !st.stacks {
        for it in st.items.iter_mut() {
            it.kind = -1;
        }
        return;
    }
    let mut has = [false; 9];
    for it in st.items.iter_mut() {
        it.kind = kind_of(it);
        if it.kind >= 0 {
            has[it.kind as usize] = true;
        }
    }
    let pilhas: Vec<Item> = (0..9).filter(|k| has[*k]).map(|k| Item { stack: true, kind: k as i32, name: tr(KIND_NAMES[k]), key: format!("pilha:{k}"), col: -1, row: -1, ..Default::default() }).collect();
    st.items.splice(0..0, pilhas);
    st.open_stacks.retain(|k| has[*k as usize]);
}
/// Pilhas ligadas: arrumação automática (as pilhas em ordem, cada aberta seguida do seu conteúdo, depois pastas e atalhos)
fn arrange_stacks() {
    read_blocked();
    let st = s();
    let (cc, rr) = (cols(), rows());
    let (mut c, mut r) = (0, 0);
    let mut next = |it: &mut Item| {
        while c < cc && blocked(c, r) {
            r += 1;
            if r >= rr {
                r = 0;
                c += 1;
            }
        }
        if c >= cc {
            (it.col, it.row) = (cc - 1, rr - 1);
            return;
        }
        (it.col, it.row) = (c, r);
        r += 1;
        if r >= rr {
            r = 0;
            c += 1;
        }
    };
    for it in st.items.iter_mut() {
        (it.col, it.row) = (-1, -1);
    }
    let n = st.items.len();
    for i in 0..n {
        if !st.items[i].stack {
            continue;
        }
        let k = st.items[i].kind;
        next(&mut st.items[i]);
        if !st.open_stacks.contains(&k) {
            continue;
        }
        for j in 0..n {
            if !st.items[j].stack && st.items[j].kind == k {
                next(&mut st.items[j]);
            }
        }
    }
    for it in st.items.iter_mut() {
        if !it.stack && it.kind < 0 {
            next(it);
        }
    }
}
fn arrange(forget_saved: bool) {
    let st = s();
    if st.stacks {
        arrange_stacks();
        return;
    }
    read_blocked();
    let (cc, rr) = (cols(), rows());
    let mut taken: BTreeSet<(i32, i32)> = BTreeSet::new();
    let ok = |c: i32, r: i32, t: &BTreeSet<(i32, i32)>| c >= 0 && r >= 0 && c < cc && r < rr && !t.contains(&(c, r)) && !blocked(c, r);
    let mut rest = Vec::new();
    // issue #504: quem tem lugar guardado mas não coube agora (casa embaixo de um widget, tela menor ao ligar, Dock ou
    // barra ainda sem o tamanho) vai para outro lugar só por enquanto: o lugar guardado não é apagado
    let mut provisorio: Vec<usize> = Vec::new();
    let lv = livre();
    for i in 0..st.items.len() {
        let it = &mut st.items[i];
        if forget_saved {
            (it.col, it.row, it.ox, it.oy) = (-1, -1, 0.0, 0.0);
            rest.push(i);
            continue;
        }
        // o lugar guardado manda (quem estava num lugar provisório volta quando o lugar dele fica livre)
        if it.col < 0 || st.pos.get(&it.key).is_some_and(|&p| p != (it.col, it.row)) {
            if let Some(&(c, r)) = st.pos.get(&it.key) {
                (it.col, it.row) = (c, r);
            }
            match st.off.get(&it.key) {
                Some(&(x, y)) if lv => (it.ox, it.oy) = (x, y),
                _ => (it.ox, it.oy) = (0.0, 0.0),
            }
        }
        let livre_ok = lv && (it.ox != 0.0 || it.oy != 0.0) && it.col >= 0 && it.row >= 0 && it.col < cc && it.row < rr;
        if livre_ok || ok(it.col, it.row, &taken) {
            taken.insert((it.col, it.row)); // solto à mão: fica onde está, mesmo perto de outro
        } else {
            if it.col >= 0 && st.pos.contains_key(&it.key) {
                provisorio.push(i);
            }
            (it.col, it.row) = (-1, -1);
            rest.push(i);
        }
    }
    let hint = st.drop_hint.x >= 0 && unsafe { GetTickCount() }.wrapping_sub(st.drop_hint_at) < 15000;
    for i in rest {
        let (mut bc, mut br) = (-1, -1);
        if hint {
            // perto de onde foi solto / onde a pasta foi criada
            let mut best = f64::MAX;
            for c in 0..cc {
                for r in 0..rr {
                    if !ok(c, r, &taken) {
                        continue;
                    }
                    let d = ((c - st.drop_hint.x).pow(2) + (r - st.drop_hint.y).pow(2)) as f64;
                    if d < best {
                        (best, bc, br) = (d, c, r);
                    }
                }
            }
        } else {
            'busca: for c in 0..cc {
                for r in 0..rr {
                    if ok(c, r, &taken) {
                        (bc, br) = (c, r);
                        break 'busca;
                    }
                }
            }
        }
        if bc < 0 {
            (bc, br) = (cc - 1, rr - 1); // mesa cheia: empilha no último lugar
        }
        let it = &mut st.items[i];
        (it.col, it.row, it.ox, it.oy) = (bc, br, 0.0, 0.0);
        taken.insert((bc, br));
    }
    let mut changed = forget_saved;
    for (i, it) in st.items.iter().enumerate() {
        if provisorio.contains(&i) {
            continue;
        }
        if st.pos.get(&it.key) != Some(&(it.col, it.row)) {
            st.pos.insert(it.key.clone(), (it.col, it.row));
            changed = true;
        }
        let off = (it.ox, it.oy);
        let differs = match st.off.get(&it.key) {
            None => it.ox != 0.0 || it.oy != 0.0,
            Some(o) => *o != off,
        };
        if differs {
            st.off.insert(it.key.clone(), off);
            changed = true;
        }
    }
    if changed {
        save_positions();
    }
}
// ------------------------------------------------------------------ itens
fn display_name(path: &str, fallback: &str) -> String {
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        if SHGetFileInfoW(pc(&wz(path)), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_DISPLAYNAME) != 0 {
            return from_w(&sfi.szDisplayName);
        }
    }
    fallback.to_string()
}
fn reload() {
    if primary().is_none() {
        return;
    }
    ler_medidas();
    let st = s();
    let mut old: HashMap<String, Item> = st.items.drain(..).map(|i| (i.key.clone(), i)).collect();
    for dir in [st.user_desk.clone(), st.public_desk.clone()] {
        if dir.is_empty() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            use std::os::windows::fs::MetadataExt;
            if md.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 {
                continue;
            }
            let fname = e.file_name().to_string_lossy().into_owned();
            let path = format!("{dir}\\{fname}");
            let mut it = Item { key: lower(&path), dir: md.is_dir(), mtime: md.last_write_time(), col: -1, row: -1, kind: -1, ..Default::default() };
            it.name = display_name(&path, &fname);
            it.path = path;
            if let Some(o) = old.get_mut(&it.key) {
                (it.col, it.row, it.sel, it.loading) = (o.col, o.row, o.sel, o.loading);
                if o.mtime == it.mtime {
                    it.px = std::mem::take(&mut o.px);
                    (it.iw, it.ih) = (o.iw, o.ih);
                    it.bmp = o.bmp.take();
                } else {
                    it.loading = false;
                }
            }
            st.items.push(it);
        }
    }
    old.clear();
    st.items.sort_by(|a, b| unsafe { StrCmpLogicalW(pc(&wz(&a.name)), pc(&wz(&b.name))) }.cmp(&0));
    st.stacks = shell::setting("mesa_pilhas", "0") == "1";
    build_stacks();
    arrange(false);
    queue_icons();
    redraw();
    if !st.rename_after.is_empty() {
        if let Some(i) = st.items.iter().position(|x| x.key == st.rename_after) {
            st.rename_after.clear();
            for x in st.items.iter_mut() {
                x.sel = false;
            }
            st.items[i].sel = true;
            begin_edit_at(i as i32);
        }
    }
}
fn queue_icons() {
    let st = s();
    let mut todo = Vec::new();
    for it in st.items.iter_mut() {
        if !it.stack && it.px.is_empty() && !it.loading {
            it.loading = true;
            todo.push(it.path.clone());
        }
    }
    if todo.is_empty() {
        return;
    }
    let gen = ICON_GEN.load(Ordering::Relaxed);
    let px = (st.m.icon * sc()).round() as i32;
    // issue #48: a pasta do tema (a mesma do Finder): Tahoe e Golden Gate com a do MacTahoe, Leopard com a azul do 10.5
    let mut pasta_tema = String::new();
    if liquid::leopard() || liquid::on() {
        let d = parent(&shell::dir());
        pasta_tema = format!("{d}\\icones\\{}\\folder default.png", if liquid::leopard() { "leopard" } else { "tahoe" });
        if !std::path::Path::new(&pasta_tema).exists() {
            pasta_tema.clear();
        }
    }
    // issue #306: no Sequoia também (antes só nos temas de vidro vinha a pasta do Mac; no resto, a amarela do Windows)
    if pasta_tema.is_empty() {
        pasta_tema = ui::pack_icon("folder default");
    }
    // o desktop.ini só conta quando ele troca o ícone (muitos só traduzem o nome)
    fn icone_proprio(pasta: &str) -> bool {
        let ini = format!("{pasta}\\desktop.ini");
        let Ok(t) = std::fs::read(&ini) else { return false };
        let s = if t.len() >= 2 && t[0] == 0xFF && t[1] == 0xFE {
            String::from_utf16_lossy(&t[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>())
        } else {
            String::from_utf8_lossy(&t).into_owned()
        };
        s.lines().any(|l| {
            let l = l.trim().to_lowercase();
            ["iconresource=", "iconfile=", "clsid="].iter().any(|k| l.starts_with(k) && l.len() > k.len())
        })
    }
    let job = move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        for (n, p) in todo.iter().enumerate() {
            if ICON_GEN.load(Ordering::Relaxed) != gen {
                break;
            }
            let is_dir_plain = !pasta_tema.is_empty() && std::path::Path::new(p).is_dir() && !icone_proprio(p);
            let img = if is_dir_plain { ui::load_png(&pasta_tema) } else { None }.or_else(|| ui::file_image(p, px));
            if let Some(i) = img {
                LOADED.lock().unwrap().push(Loaded { gen, key: lower(p), w: i.w, h: i.h, px: i.px });
            }
            if (n + 1) % 6 == 0 {
                post_ctl(WM_MS_ICONS);
            }
        }
        post_ctl(WM_MS_ICONS);
    };
    if st.foto.is_some() {
        job();
        take_icons();
    } else {
        std::thread::spawn(job);
    }
}
fn post_ctl(m: u32) {
    let h = CTL.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), m, WPARAM(0), LPARAM(0));
        }
    }
}
fn take_icons() {
    let got: Vec<Loaded> = std::mem::take(&mut *LOADED.lock().unwrap());
    let st = s();
    let mut any = false;
    for l in got {
        if l.gen != ICON_GEN.load(Ordering::Relaxed) {
            continue;
        }
        if let Some(it) = st.items.iter_mut().find(|i| i.key == l.key) {
            it.bmp = None;
            (it.px, it.iw, it.ih, it.loading) = (l.px, l.w, l.h, false);
            any = true;
        }
    }
    if any {
        redraw();
    }
}
/// escala, tema ou associações mudaram
fn forget_icons() {
    ICON_GEN.fetch_add(1, Ordering::Relaxed);
    for it in s().items.iter_mut() {
        it.bmp = None;
        it.px.clear();
        it.loading = false;
    }
}
// ------------------------------------------------------------------ desenho
fn item_cell(it: &Item) -> RectF {
    let mut c = cell_rect(it.col, it.row);
    if !s().stacks && (it.ox != 0.0 || it.oy != 0.0) {
        let k = sc();
        c = rf(c.left + it.ox * k, c.top + it.oy * k, c.right + it.ox * k, c.bottom + it.oy * k);
    }
    c
}
fn icon_box(it: &Item) -> RectF {
    let (c, k, ic) = (item_cell(it), sc(), s().m.icon);
    let (x, y) = ((c.left + c.right) / 2.0 - ic * k / 2.0, c.top + 4.0 * k);
    rf(x, y, x + ic * k, y + ic * k)
}
fn label_box(it: &Item) -> RectF {
    let (c, ib, k) = (item_cell(it), icon_box(it), sc());
    rf(c.left + 3.0 * k, ib.bottom + LABEL_GAP * k, c.right - 3.0 * k, ib.bottom + (LABEL_GAP + s().m.label_h) * k)
}
fn hit_client(p: POINT) -> i32 {
    if !icones_on() {
        return -1;
    }
    let k = sc();
    let (x, y) = (p.x as f32, p.y as f32);
    for i in (0..s().items.len()).rev() {
        let it = &s().items[i];
        if it.col < 0 {
            continue;
        }
        let (a, b) = (icon_box(it), label_box(it));
        if (x >= a.left - 4.0 * k && x < a.right + 4.0 * k && y >= a.top - 2.0 * k && y < a.bottom + 2.0 * k) || (x >= b.left + 6.0 * k && x < b.right - 6.0 * k && y >= b.top && y < b.bottom) {
            return i as i32;
        }
    }
    -1
}
fn hit_screen(p: POINT) -> i32 {
    let Some(m) = primary() else { return -1 };
    hit_client(POINT { x: p.x - m.r.left, y: p.y - m.r.top })
}
fn ensure_format() {
    let st = s();
    let key = (sc(), st.m.texto);
    if st.tf.is_some() && st.tf_key == key {
        return;
    }
    st.tf_key = key;
    st.tf = cjk::format(ui::dw(), &ui::family(), DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_STYLE_NORMAL, st.m.texto * key.0, "");
    if let Some(tf) = &st.tf {
        unsafe {
            let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = tf.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let dots = ui::dw().CreateEllipsisTrimmingSign(tf).ok();
            let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let _ = tf.SetTrimming(&t, dots.as_ref());
        }
    }
}
unsafe fn draw_icons(rt: &ID2D1RenderTarget) {
    ensure_format();
    let st = s();
    let key = rt.as_raw() as usize;
    if st.br_rt != key {
        st.br = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 1.0), None).ok();
        st.br_rt = key;
        for it in st.items.iter_mut() {
            it.bmp = None;
        }
    }
    let (Some(tf), Some(br)) = (st.tf.clone(), st.br.clone()) else { return };
    if !icones_on() {
        return; // "Ocultar Ícones da Mesa"
    }
    let k = sc();
    for i in 0..st.items.len() {
        if st.items[i].col < 0 {
            continue;
        }
        let hi = st.items[i].sel || i as i32 == st.drop_hi;
        let ib = icon_box(&st.items[i]);
        if hi {
            let r = comum::rr(rf(ib.left - 4.0 * k, ib.top - 4.0 * k, ib.right + 4.0 * k, ib.bottom + 4.0 * k), 6.0 * k, 6.0 * k);
            br.SetColor(&col(0.0, 0.0, 0.0, 0.28));
            rt.FillRoundedRectangle(&r, &br);
            br.SetColor(&col(1.0, 1.0, 1.0, 0.22));
            rt.DrawRoundedRectangle(&r, &br, 1.0, None);
        }
        if st.items[i].stack {
            // pilha: os três primeiros arquivos dela, um sobre o outro, os de trás um pouco girados
            let kind = st.items[i].kind;
            let mem: Vec<usize> = (0..st.items.len()).filter(|&j| !st.items[j].stack && st.items[j].kind == kind).take(3).collect();
            let mut old = Default::default();
            rt.GetTransform(&mut old);
            const ROT: [f32; 3] = [0.0, -8.0, 7.0];
            let (cx, cy, side) = ((ib.left + ib.right) / 2.0, (ib.top + ib.bottom) / 2.0, (ib.right - ib.left) * 0.86);
            for (kk, &j) in mem.iter().enumerate().rev() {
                let x = &mut st.items[j];
                if x.bmp.is_none() && !x.px.is_empty() {
                    x.bmp = ui::bitmap(rt, x.iw, x.ih, &x.px);
                }
                let Some(b) = &x.bmp else { continue };
                if x.iw == 0 || x.ih == 0 {
                    continue;
                }
                let f = (side / x.iw as f32).min(side / x.ih as f32);
                let (w, h) = (x.iw as f32 * f, x.ih as f32 * f);
                rt.SetTransform(&mat::mul(&mat::rot(ROT[kk], cx, cy), &old));
                let dy = kk as f32 * 2.0 * k;
                rt.DrawBitmap(b, Some(&rf(cx - w / 2.0, cy - h / 2.0 - dy, cx + w / 2.0, cy + h / 2.0 - dy)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            rt.SetTransform(&old);
            if st.open_stacks.contains(&kind) {
                br.SetColor(&col(1.0, 1.0, 1.0, 0.35));
                rt.DrawRoundedRectangle(&comum::rr(rf(ib.left - 4.0 * k, ib.top - 4.0 * k, ib.right + 4.0 * k, ib.bottom + 4.0 * k), 8.0 * k, 8.0 * k), &br, 1.5 * k, None);
            }
        } else {
            let it = &mut st.items[i];
            if it.bmp.is_none() && !it.px.is_empty() {
                it.bmp = ui::bitmap(rt, it.iw, it.ih, &it.px);
            }
            if let (Some(b), true) = (&it.bmp, it.iw > 0 && it.ih > 0) {
                let f = ((ib.right - ib.left) / it.iw as f32).min((ib.bottom - ib.top) / it.ih as f32);
                let (w, h) = (it.iw as f32 * f, it.ih as f32 * f);
                let (x, y) = ((ib.left + ib.right - w) / 2.0, ib.bottom - h - (ib.bottom - ib.top - h) / 2.0);
                rt.DrawBitmap(b, Some(&rf(x, y, x + w, y + h)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
        if i as i32 == st.edit_idx && !st.edit.0.is_null() {
            continue;
        }
        let it = &st.items[i];
        let lb = label_box(it);
        let Ok(lay) = ui::dw().CreateTextLayout(&w(&it.name), &tf, lb.right - lb.left, lb.bottom - lb.top) else { continue };
        let claro = !it.sel && label_on_light(&lb);
        if it.sel {
            let mut tm = DWRITE_TEXT_METRICS::default();
            let _ = lay.GetMetrics(&mut tm);
            let h = tm.height.min(lb.bottom - lb.top);
            br.SetColor(&col(0.04, 0.38, 0.88, 1.0));
            rt.FillRoundedRectangle(&comum::rr(rf(lb.left + tm.left - 4.0 * k, lb.top - k, lb.left + tm.left + tm.width + 4.0 * k, lb.top + h + k), 4.0 * k, 4.0 * k), &br);
        } else if !claro {
            // sombra do nome, como no Mac
            br.SetColor(&col(0.0, 0.0, 0.0, 0.30));
            rt.DrawTextLayout(pt(lb.left, lb.top + 1.5 * k), &lay, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            br.SetColor(&col(0.0, 0.0, 0.0, 0.55));
            rt.DrawTextLayout(pt(lb.left, lb.top + k), &lay, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        if claro {
            br.SetColor(&col(0.08, 0.08, 0.09, 1.0)); // papel de parede claro: nome escuro (issue #161)
        } else {
            br.SetColor(&col(1.0, 1.0, 1.0, 1.0));
        }
        rt.DrawTextLayout(pt(lb.left, lb.top), &lay, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }
    if st.band {
        let r = rf(st.band_a.x.min(st.band_b.x) as f32, st.band_a.y.min(st.band_b.y) as f32, st.band_a.x.max(st.band_b.x) as f32, st.band_a.y.max(st.band_b.y) as f32);
        br.SetColor(&col(1.0, 1.0, 1.0, 0.16));
        rt.FillRectangle(&r, &br);
        br.SetColor(&col(1.0, 1.0, 1.0, 0.55));
        rt.DrawRectangle(&r, &br, 1.0, None);
    }
}
/// Papel de parede claro (branco, por exemplo): o nome branco do ícone sumia (issue #161). Mede o brilho médio do papel
/// de parede atrás do nome: se for claro, o nome sai escuro. No papel de parede animado a mesa é transparente e o
/// papel não está aqui; fica o nome branco.
fn label_on_light(lb: &D2D_RECT_F) -> bool {
    struct Px {
        dc: HDC,
        bits: *mut u8,
    }
    static PX: Global<Option<Px>> = Global::new(None);
    unsafe {
        if s().live {
            // papel de parede animado: o papel de parede não está na mesa; vale a medida da tela (refresh_live_labels)
            return LIVE_LIGHT.get().get(&label_key(lb)).copied().unwrap_or(false);
        }
        let Some(p) = primary() else { return false };
        if p.wall_dc.is_invalid() || p.wall.is_invalid() {
            return false;
        }
        if PX.get().is_none() {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: 1, biHeight: -1, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return false;
            }
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
            if bits.is_null() {
                return false;
            }
            SelectObject(dc, bmp);
            SetStretchBltMode(dc, HALFTONE);
            *PX.get() = Some(Px { dc, bits: bits as *mut u8 });
        }
        let px = PX.get().as_ref().unwrap();
        let mut bm = BITMAP::default();
        if GetObjectW(p.wall, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return false;
        }
        let x = (lb.left as i32).clamp(0, bm.bmWidth - 1);
        let y = (lb.top as i32).clamp(0, bm.bmHeight - 1);
        let w = ((lb.right - lb.left) as i32).clamp(1, bm.bmWidth - x);
        let h = ((lb.bottom - lb.top) as i32).clamp(1, bm.bmHeight - y);
        if !StretchBlt(px.dc, 0, 0, 1, 1, p.wall_dc, x, y, w, h, SRCCOPY).as_bool() {
            return false;
        }
        let _ = GdiFlush();
        let b = std::slice::from_raw_parts(px.bits, 4); // BGRA
        let lum = (0.2126 * b[2] as f32 + 0.7152 * b[1] as f32 + 0.0722 * b[0] as f32) / 255.0;
        lum > 0.72
    }
}/// papel de parede animado (Lively e parecidos): uma janela de outro programa dentro da mesa do Windows
fn live_wallpaper_now() -> bool {
    unsafe {
        let pm = FindWindowW(w!("Progman"), None).unwrap_or_default();
        let ex_pid = pid_of(pm);
        let mut found = (ex_pid, false);
        unsafe extern "system" fn cb(c: HWND, l: LPARAM) -> BOOL {
            let st = &mut *(l.0 as *mut (u32, bool));
            let pid = pid_of(c);
            if pid != 0 && pid != st.0 && pid != GetCurrentProcessId() && IsWindowVisible(c).as_bool() {
                st.1 = true;
                return FALSE;
            }
            TRUE
        }
        let lp = LPARAM(&mut found as *mut _ as isize);
        if !pm.0.is_null() {
            let _ = EnumChildWindows(pm, Some(cb), lp);
        }
        let mut w_ = HWND::default();
        while !found.1 {
            w_ = FindWindowExW(None, w_, w!("WorkerW"), None).unwrap_or_default();
            if w_.0.is_null() {
                break;
            }
            if pid_of(w_) == ex_pid && IsWindowVisible(w_).as_bool() {
                let _ = EnumChildWindows(w_, Some(cb), lp);
            }
        }
        found.1
    }
}
fn paint_layered(m: &mut Mon) {
    let (ww, hh) = (m.r.right - m.r.left, m.r.bottom - m.r.top);
    if m.buf_bits == 0 || m.buf_dc.is_invalid() {
        return;
    }
    unsafe {
        std::slice::from_raw_parts_mut(m.buf_bits as *mut u32, (ww * hh) as usize).fill(0x0100_0000);
        if m.primary {
            if let Some(rt) = m.rt.clone() {
                let full = RECT { left: 0, top: 0, right: ww, bottom: hh };
                if rt.BindDC(m.buf_dc, &full).is_ok() {
                    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE); // ClearType não tem alfa
                    rt.BeginDraw();
                    draw_icons(&rt.cast().unwrap());
                    let _ = rt.EndDraw(None, None);
                }
            }
        }
        let pos = POINT { x: m.r.left, y: m.r.top };
        let size = SIZE { cx: ww, cy: hh };
        let zero = POINT::default();
        let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
        let _ = UpdateLayeredWindow(m.h, None, Some(&pos), Some(&size), m.buf_dc, Some(&zero), COLORREF(0), Some(&bf), ULW_ALPHA);
    }
}
/// no transparente cada desenho é a tela inteira (CPU): no máximo ~60 por segundo
fn invalidate(m: &mut Mon) {
    let st = s();
    if st.foto.is_some() {
        return;
    }
    if !st.live {
        unsafe {
            let _ = InvalidateRect(m.h, None, false);
        }
        return;
    }
    let now = unsafe { GetTickCount() };
    if now.wrapping_sub(st.live_last) < 15 {
        unsafe { SetTimer(m.h, 77, 16, None) };
        return;
    }
    st.live_last = now;
    paint_layered(m);
}
// Papel de parede animado (PRs #270 e #285): o papel de parede é uma janela de outro programa atrás da mesa
// transparente, então o brilho é medido na tela de verdade, atrás do nome. BitBlt da tela sem CAPTUREBLT não inclui
// janelas em camadas (a mesa transparente é uma): sai o papel de parede sem os nossos ícones. A cópia da tela espera o
// DWM e a placa de vídeo (com o Wallpaper Engine: até 1,5 s), por isso nada disso roda na thread da interface: uma
// thread própria copia, a cada ~2 s, só o retângulo que junta os nomes e guarda a mediana do brilho de cada nome. O
// tick só lê o resultado e decide a cor com folga (escurece acima de 0,72, volta abaixo de 0,62).
static LIVE_LIGHT: Global<BTreeMap<(i32, i32), bool>> = Global::new(BTreeMap::new()); // só a thread da interface
static LS_PEDIDO: Mutex<Vec<((i32, i32), RECT)>> = Mutex::new(Vec::new()); // os nomes a medir (na tela)
static LS_BRILHO: Mutex<BTreeMap<(i32, i32), f32>> = Mutex::new(BTreeMap::new()); // o último brilho de cada nome
static LS_RODANDO: AtomicBool = AtomicBool::new(false);
static LS_THREAD: AtomicBool = AtomicBool::new(false);
fn label_key(lb: &RectF) -> (i32, i32) {
    (lb.left.round() as i32, lb.top.round() as i32)
}
fn live_sampler() {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let (mut bmp, mut bits, mut bw, mut bh) = (HBITMAP::default(), std::ptr::null_mut::<u8>(), 0i32, 0i32);
        while LS_RODANDO.load(Ordering::SeqCst) {
            let pedido = LS_PEDIDO.lock().map(|g| g.clone()).unwrap_or_default();
            let mut u = RECT { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN };
            for (_, r) in &pedido {
                u.left = u.left.min(r.left);
                u.top = u.top.min(r.top);
                u.right = u.right.max(r.right);
                u.bottom = u.bottom.max(r.bottom);
            }
            let (w_, h) = (u.right.saturating_sub(u.left), u.bottom.saturating_sub(u.top));
            if !dc.is_invalid() && !pedido.is_empty() && w_ > 0 && h > 0 && w_ <= 16384 && h <= 16384 {
                if w_ != bw || h != bh {
                    if !bmp.is_invalid() {
                        let _ = DeleteObject(bmp);
                        bmp = HBITMAP::default();
                        bits = std::ptr::null_mut();
                    }
                    let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w_, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
                    let mut pb: *mut core::ffi::c_void = std::ptr::null_mut();
                    if let Ok(b) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut pb, None, 0) {
                        if !pb.is_null() {
                            SelectObject(dc, b);
                            bmp = b;
                            bits = pb as *mut u8;
                        }
                    }
                    (bw, bh) = if bits.is_null() { (0, 0) } else { (w_, h) };
                }
                if !bits.is_null() {
                    let scr = GetDC(None);
                    let ok = !scr.is_invalid() && BitBlt(dc, 0, 0, w_, h, scr, u.left, u.top, SRCCOPY).is_ok(); // sem CAPTUREBLT
                    if !scr.is_invalid() {
                        ReleaseDC(None, scr);
                    }
                    if ok {
                        let _ = GdiFlush();
                        let px = std::slice::from_raw_parts(bits, (w_ * h * 4) as usize);
                        let mut res = BTreeMap::new();
                        for (k, r) in &pedido {
                            let mut hist = [0u32; 256];
                            let mut n = 0u32;
                            for y in r.top.max(u.top)..r.bottom.min(u.bottom) {
                                for x in r.left.max(u.left)..r.right.min(u.right) {
                                    let i = (((y - u.top) * w_ + (x - u.left)) * 4) as usize; // BGRA
                                    let l = (0.2126 * px[i + 2] as f32 + 0.7152 * px[i + 1] as f32 + 0.0722 * px[i] as f32).round() as usize;
                                    hist[l.min(255)] += 1;
                                    n += 1;
                                }
                            }
                            if n == 0 {
                                continue;
                            }
                            let (mut acc, mut med) = (0u32, 0usize);
                            while med < 255 {
                                acc += hist[med];
                                if acc > n / 2 {
                                    break;
                                }
                                med += 1;
                            }
                            res.insert(*k, med as f32 / 255.0);
                        }
                        if let Ok(mut g) = LS_BRILHO.lock() {
                            *g = res;
                        }
                    }
                }
            }
            for _ in 0..20 {
                if !LS_RODANDO.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        if !bmp.is_invalid() {
            let _ = DeleteObject(bmp);
        }
        if !dc.is_invalid() {
            let _ = DeleteDC(dc);
        }
        if let Ok(mut g) = LS_BRILHO.lock() {
            g.clear();
        }
        LS_THREAD.store(false, Ordering::SeqCst);
    }
}
/// a cor de cada nome sobre o papel de parede animado: passa os nomes para a thread que mede, lê o que ela já mediu e
/// redesenha se alguma cor mudou. Nada de cópia da tela aqui (thread da interface).
fn refresh_live_labels() {
    let st = s();
    let Some(p) = primary() else { return };
    if !st.live {
        LS_RODANDO.store(false, Ordering::SeqCst);
        LIVE_LIGHT.get().clear();
        if let Ok(mut g) = LS_PEDIDO.lock() {
            g.clear();
        }
        return;
    }
    let (ml, mt) = (p.r.left, p.r.top);
    let mut pedido = Vec::new();
    for it in &st.items {
        if it.col < 0 && it.row < 0 {
            continue; // ainda sem lugar na mesa
        }
        let lb = label_box(it);
        let r = RECT { left: ml + lb.left as i32, top: mt + lb.top as i32, right: ml + lb.right as i32, bottom: mt + lb.bottom as i32 };
        if r.right > r.left && r.bottom > r.top {
            pedido.push((label_key(&lb), r));
        }
    }
    if let Ok(mut g) = LS_PEDIDO.lock() {
        *g = pedido.clone();
    }
    let brilho = LS_BRILHO.lock().map(|g| g.clone()).unwrap_or_default();
    LS_RODANDO.store(true, Ordering::SeqCst);
    if !LS_THREAD.swap(true, Ordering::SeqCst) {
        std::thread::spawn(live_sampler);
    }
    let antigo = LIVE_LIGHT.get();
    let mut novo = BTreeMap::new();
    let mut mudou = false;
    for (k, _) in &pedido {
        let antes = antigo.get(k).copied().unwrap_or(false);
        let claro = match brilho.get(k) {
            Some(&b) => {
                if antes {
                    b > 0.62
                } else {
                    b > 0.72
                }
            }
            None => antes,
        };
        novo.insert(*k, claro);
        if claro != antes {
            mudou = true;
        }
    }
    if novo.len() != antigo.len() {
        mudou = true;
    }
    *antigo = novo;
    if mudou {
        redraw();
    }
}
// Com o papel de parede animado a mesa fica transparente, e por baixo dela apareciam também os ícones da mesa do
// Explorador (SHELLDLL_DefView, filha da Progman ou da WorkerW). Enquanto a mesa está transparente a lista de ícones
// do Explorador fica escondida; a janela escondida leva a propriedade abaixo e só as marcadas voltam (ao sair do modo
// animado, ao fechar a mesa e no vigia, se o Shell cair).
const PROP_ICONES: PCWSTR = w!("WacOSEscondeuIcones");
fn for_each_explorer_icon_view(mut f: impl FnMut(HWND)) {
    unsafe {
        let me = GetCurrentProcessId();
        let mut em = |parent: HWND| {
            if parent.0.is_null() {
                return;
            }
            let mut dv = HWND::default();
            loop {
                dv = FindWindowExW(parent, dv, w!("SHELLDLL_DefView"), None).unwrap_or_default();
                if dv.0.is_null() {
                    break;
                }
                let pid = pid_of(dv);
                if pid != 0 && pid != me {
                    f(dv);
                }
            }
        };
        em(FindWindowW(w!("Progman"), None).unwrap_or_default());
        let mut w_ = HWND::default();
        loop {
            w_ = FindWindowExW(None, w_, w!("WorkerW"), None).unwrap_or_default();
            if w_.0.is_null() {
                break;
            }
            em(w_);
        }
    }
}
// Issue #352: escondendo a SHELLDLL_DefView inteira, o Lively Wallpaper achava que a mesa do Windows tinha sido refeita
// (ele procura a WorkerW pela DefView) e reiniciava o papel de parede sem parar. Agora só a lista de ícones dentro dela
// (SysListView32 "FolderView") some; a DefView continua como o Windows deixou.
fn icon_list(dv: HWND) -> Option<HWND> {
    unsafe { FindWindowExW(dv, None, w!("SysListView32"), None).ok().filter(|h| !h.0.is_null()) }
}
fn hide_explorer_icons() -> i32 {
    let mut n = 0;
    for_each_explorer_icon_view(|dv| unsafe {
        let Some(l) = icon_list(dv) else { return };
        if !IsWindowVisible(l).as_bool() {
            return;
        }
        let _ = SetPropW(l, PROP_ICONES, HANDLE(1 as _));
        let _ = ShowWindow(l, SW_HIDE);
        n += 1;
    });
    n
}
/// também roda no vigia (outro processo): sem log
fn restore_explorer_icons() -> i32 {
    let mut n = 0;
    for_each_explorer_icon_view(|dv| unsafe {
        for w_ in [Some(dv), icon_list(dv)].into_iter().flatten() {
            // dv: escondida pela build-60 (a DefView inteira)
            if GetPropW(w_, PROP_ICONES).0.is_null() {
                continue;
            }
            let _ = RemovePropW(w_, PROP_ICONES);
            let _ = ShowWindow(w_, SW_SHOWNA);
            n += 1;
        }
    });
    n
}
fn set_live(on: bool) {
    let st = s();
    if on == st.live {
        // o Explorador pode recriar a mesa com o modo animado ligado: a lista nova nasce visível
        if on && hide_explorer_icons() > 0 {
            log!("mesa: ícones da mesa do Explorador escondidos de novo (mesa recriada)");
        }
        return;
    }
    if on {
        if hide_explorer_icons() > 0 {
            log!("mesa: ícones da mesa do Explorador escondidos (papel de parede animado)");
        }
    } else if restore_explorer_icons() > 0 {
        log!("mesa: ícones da mesa do Explorador de volta");
    }
    st.live = on;
    PAPEL_ANIMADO.store(on, std::sync::atomic::Ordering::Relaxed);
    for m in st.mons.iter_mut() {
        unsafe {
            let ex = GetWindowLongW(m.h, GWL_EXSTYLE);
            SetWindowLongW(m.h, GWL_EXSTYLE, if on { ex | WS_EX_LAYERED.0 as i32 } else { ex & !(WS_EX_LAYERED.0 as i32) });
            if on {
                paint_layered(m);
            } else {
                if let Some(rt) = &m.rt {
                    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_DEFAULT);
                }
                let _ = RedrawWindow(m.h, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
            }
        }
    }
    log!("mesa: papel de parede animado {}", if on { "detectado: a mesa fica transparente (só os ícones)" } else { "saiu: a mesa volta a desenhar o papel de parede" });
    refresh_live_labels(); // já em camadas: a medida da tela não pega a própria mesa (desligado: só limpa)
}
fn paint(m: &mut Mon) {
    unsafe {
        if s().live {
            let _ = ValidateRect(m.h, None);
            paint_layered(m);
            return;
        }
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(m.h, &mut ps);
        let u = ps.rcPaint;
        if !m.buf_dc.is_invalid() && !m.wall_dc.is_invalid() {
            let _ = BitBlt(m.buf_dc, u.left, u.top, u.right - u.left, u.bottom - u.top, m.wall_dc, u.left, u.top, SRCCOPY);
            if m.primary {
                if let Some(rt) = m.rt.clone() {
                    // o desenho só no pedaço que mudou (o retângulo de seleção travava em telas grandes)
                    if rt.BindDC(m.buf_dc, &u).is_ok() {
                        rt.BeginDraw();
                        rt.SetTransform(&mat::trans(-u.left as f32, -u.top as f32));
                        rt.PushAxisAlignedClip(&rf(u.left as f32, u.top as f32, u.right as f32, u.bottom as f32), D2D1_ANTIALIAS_MODE_ALIASED);
                        draw_icons(&rt.cast().unwrap());
                        rt.PopAxisAlignedClip();
                        rt.SetTransform(&mat::ident());
                        if rt.EndDraw(None, None).is_err() {
                            for it in s().items.iter_mut() {
                                it.bmp = None;
                            }
                            s().br_rt = 0;
                            m.rt = new_dc_rt();
                            let _ = InvalidateRect(m.h, None, false);
                        }
                    }
                }
            }
            let _ = BitBlt(dc, u.left, u.top, u.right - u.left, u.bottom - u.top, m.buf_dc, u.left, u.top, SRCCOPY);
        } else {
            let b = CreateSolidBrush(COLORREF(0));
            FillRect(dc, &ps.rcPaint, b);
            let _ = DeleteObject(b);
        }
        let _ = EndPaint(m.h, &ps);
    }
}
fn new_dc_rt() -> Option<ID2D1DCRenderTarget> {
    let p = D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
    unsafe { ui::d2d().CreateDCRenderTarget(&p).ok() }
}
fn redraw() {
    if let Some(p) = primary() {
        invalidate(p);
    }
}

// ------------------------------------------------------------------ ações
/// só arquivos de verdade e à vista (pilhas e o conteúdo de pilha fechada nunca entram em copiar/apagar/abrir)
fn selected() -> Vec<usize> {
    s().items.iter().enumerate().filter(|(_, i)| i.sel && !i.stack && i.col >= 0).map(|(k, _)| k).collect()
}
fn toggle_stack(i: usize) {
    let st = s();
    let k = st.items[i].kind;
    if !st.open_stacks.remove(&k) {
        st.open_stacks.insert(k);
    }
    for it in st.items.iter_mut() {
        it.sel = false;
    }
    arrange(false);
}
fn set_stacks(on: bool) {
    shell::set_setting("mesa_pilhas", if on { "1" } else { "0" });
    let st = s();
    st.open_stacks.clear();
    for it in st.items.iter_mut() {
        (it.col, it.row) = (-1, -1); // desligando: cada um volta para a posição gravada
    }
    reload();
}
/// itens selecionados da mesma pasta que `anchor` (o menu e o arrastar trabalham numa pasta só)
fn sel_paths(anchor: i32) -> (Vec<String>, String) {
    let st = s();
    let anchor = if anchor < 0 {
        match selected().first() {
            Some(&a) => a,
            None => return (Vec::new(), String::new()),
        }
    } else {
        anchor as usize
    };
    let f = lower(&parent(&st.items[anchor].path));
    let mut r = vec![st.items[anchor].path.clone()];
    for i in selected() {
        if i != anchor && lower(&parent(&st.items[i].path)) == f {
            r.push(st.items[i].path.clone());
        }
    }
    (r, parent(&st.items[anchor].path))
}
/// um objeto do shell (IDataObject, IDropTarget, IContextMenu) para arquivos de uma mesma pasta
fn ui_object<T: Interface>(owner: HWND, paths: &[String]) -> Option<T> {
    if paths.is_empty() {
        return None;
    }
    unsafe {
        let folder = parent(&paths[0]);
        let desk = SHGetDesktopFolder().ok()?;
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        desk.ParseDisplayName(owner, None, pc(&wz(&folder)), None, &mut pidl, std::ptr::null_mut()).ok()?;
        let sf: Result<IShellFolder> = desk.BindToObject(pidl, None);
        CoTaskMemFree(Some(pidl as *const _));
        let sf = sf.ok()?;
        let mut kids: Vec<*mut ITEMIDLIST> = Vec::new();
        for p in paths {
            let name = p.rsplit('\\').next().unwrap_or(p);
            let mut c: *mut ITEMIDLIST = std::ptr::null_mut();
            if sf.ParseDisplayName(owner, None, pc(&wz(name)), None, &mut c, std::ptr::null_mut()).is_ok() {
                kids.push(c);
            }
        }
        let refs: Vec<*const ITEMIDLIST> = kids.iter().map(|k| *k as *const _).collect();
        let r: Option<T> = if refs.is_empty() { None } else { sf.GetUIObjectOf(owner, &refs, None).ok() };
        for k in kids {
            CoTaskMemFree(Some(k as *const _));
        }
        r
    }
}
/// o alvo de soltar de uma pasta (a própria pasta, não os itens dentro)
fn folder_drop_target(owner: HWND, folder: &str) -> Option<IDropTarget> {
    ui_object(owner, &[folder.trim_end_matches('\\').to_string()])
}
/// um verbo do Windows ("copy", "cut", "paste", "properties") nos arquivos (ou, sem arquivos, na pasta)
fn invoke_verb(owner: HWND, folder: &str, paths: &[String], verb: &str) {
    let alvo: Vec<String> = if paths.is_empty() { vec![folder.to_string()] } else { paths.to_vec() };
    let Some(cm) = ui_object::<IContextMenu>(owner, &alvo) else { return };
    unsafe {
        let v = std::ffi::CString::new(verb).unwrap();
        let ci = CMINVOKECOMMANDINFO { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: owner, lpVerb: PCSTR(v.as_ptr() as *const u8), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        if let Err(e) = cm.InvokeCommand(&ci) {
            log!("mesa: verbo {verb} falhou ({e})");
        }
    }
}
/// a dona das operações de arquivo da mesa: uma janela escondida do tamanho do monitor, livre na ordem das janelas
/// (a pergunta "substituir ou pular" nascia atrás de tudo, presa à mesa que fica sempre no fundo)
fn dono_operacoes() -> HWND {
    static DONO: AtomicIsize = AtomicIsize::new(0);
    unsafe {
        let p = primary().map(|p| p.r).unwrap_or(RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) });
        let h = HWND(DONO.load(Ordering::Relaxed) as *mut _);
        if !h.0.is_null() && IsWindow(h).as_bool() {
            let _ = SetWindowPos(h, None, p.left, p.top, p.right - p.left, p.bottom - p.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return h;
        }
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(def_proc), hInstance: s().hi, lpszClassName: w!("ShellMesaDono"), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("ShellMesaDono"), w!(""), WS_POPUP, p.left, p.top, p.right - p.left, p.bottom - p.top, None, None, s().hi, None).unwrap_or_default();
        DONO.store(h.0 as isize, Ordering::Relaxed);
        h
    }
}
unsafe extern "system" fn def_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}
fn lnk_target(path: &str) -> Option<String> {
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        sl.cast::<IPersistFile>().ok()?.Load(pc(&wz(path)), STGM_READ).ok()?;
        let mut t = [0u16; 260];
        sl.GetPath(&mut t, std::ptr::null_mut(), 0).ok()?;
        let t = from_w(&t);
        (!t.is_empty()).then_some(t)
    }
}
fn open_item(it: &Item) {
    let (mut target, mut dir) = (it.path.clone(), it.dir);
    if !dir && ext_of(&target) == ".lnk" {
        if let Some(t) = lnk_target(&it.path).filter(|t| std::path::Path::new(t).is_dir()) {
            target = t;
            dir = true;
        }
    }
    let finder = format!("{}\\{}", shell::dir(), nomes::EXE_FINDER);
    if dir && std::path::Path::new(&finder).exists() {
        shell::abrir(Some("open"), &finder, &format!("\"{target}\""), "", SW_SHOWNORMAL);
        return;
    }
    if shell::open_calculator(&it.path) || nomes::abrir_no_app_mac(&it.path) {
        return;
    }
    shell::abrir(None, &it.path, "", &parent(&it.path), SW_SHOWNORMAL);
}
fn open_selection() {
    for i in selected().into_iter().take(20) {
        let it = s().items[i].clone();
        open_item(&it);
    }
}
fn file_op(f: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<bool> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(dono_operacoes())?;
        f(&op)?;
        op.PerformOperations()?;
        Ok(!op.GetAnyOperationsAborted()?.as_bool())
    }
}
fn delete_selection(permanent: bool) {
    let sel = selected();
    if sel.is_empty() {
        return;
    }
    // issue #100: pasta especial ou raiz de disco (atalhos na mesa apontam para o próprio atalho, que pode ir) não vai
    let paths: Vec<String> = sel
        .iter()
        .map(|&i| s().items[i].path.clone())
        .filter(|p| {
            if shell::pasta_protegida(p) {
                log!("mesa: '{p}' é uma pasta do sistema: não vai para a Lixeira");
                return false;
            }
            log!("mesa: para a Lixeira: {p}");
            true
        })
        .collect();
    if paths.is_empty() {
        return;
    }
    let r = file_op(|op| unsafe {
        op.SetOperationFlags(if permanent { FOF_WANTNUKEWARNING } else { FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0 | FOFX_RECYCLEONDELETE.0 | FOF_NOCONFIRMATION.0) })?;
        for p in &paths {
            if let Ok(si) = SHCreateItemFromParsingName::<_, _, IShellItem>(pc(&wz(p)), None) {
                op.DeleteItem(&si, None)?;
            }
        }
        Ok(())
    });
    if r.is_ok() && !permanent {
        shell::sound("move_to_trash");
    }
    log!("mesa: {} item(ns) {} ({:?})", paths.len(), if permanent { "apagados" } else { "para a Lixeira" }, r.map(|_| ()));
}
fn new_folder(client: POINT) {
    let st = s();
    let base = format!("{}\\{}", st.user_desk, tr("pasta sem título"));
    let mut p = base.clone();
    let mut k = 2;
    while std::path::Path::new(&p).exists() && k < 500 {
        p = format!("{base} {k}");
        k += 1;
    }
    if let Err(e) = std::fs::create_dir(&p) {
        log!("mesa: ERRO criando pasta ({e})");
        return;
    }
    let (c, r) = cell_at(client);
    st.drop_hint = POINT { x: c, y: r };
    st.drop_hint_at = unsafe { GetTickCount() };
    st.rename_after = lower(&p);
    reload();
}
/// Novo Arquivo › (issue #454): o arquivo do tipo escolhido no lugar do clique, já com o nome em edição
fn new_file(client: POINT, t: &comum::novoarq::Tipo) {
    let st = s();
    match comum::novoarq::criar(&st.user_desk, t) {
        Ok(p) => {
            let (c, r) = cell_at(client);
            st.drop_hint = POINT { x: c, y: r };
            st.drop_hint_at = unsafe { GetTickCount() };
            st.rename_after = lower(&p);
            reload();
        }
        Err(e) => log!("mesa: ERRO criando {} ({e})", t.ext),
    }
}
// ---- renomear no lugar (F2)
fn end_edit(commit: bool) {
    let st = s();
    if st.edit.0.is_null() || st.edit_ending {
        return;
    }
    st.edit_ending = true;
    let mut text = unsafe {
        let n = GetWindowTextLengthW(st.edit);
        let mut b = vec![0u16; n as usize + 1];
        GetWindowTextW(st.edit, &mut b);
        from_w(&b)
    };
    let e = std::mem::take(&mut st.edit);
    let idx = st.edit_idx;
    st.edit_idx = -1;
    unsafe {
        let _ = DestroyWindow(e);
    }
    st.edit_ending = false;
    text = text.trim_end_matches(' ').to_string();
    if commit && idx >= 0 && (idx as usize) < st.items.len() && !text.is_empty() && text != st.items[idx as usize].name {
        let it = st.items[idx as usize].clone();
        // nome sem a extensão ("ocultar extensões" ligado): a extensão continua no arquivo, como no Mac
        if !it.dir {
            let real = it.path.rsplit('\\').next().unwrap_or(&it.path).to_string();
            let ext = ext_of(&real);
            let escondida = !ext.is_empty() && !it.name.eq_ignore_ascii_case(&real) && it.name.chars().count() + ext.chars().count() == real.chars().count();
            if escondida && !lower(&text).ends_with(&ext) {
                text += &real[real.len() - ext.len()..];
            }
        }
        let r = file_op(|op| unsafe {
            op.SetOperationFlags(FOF_ALLOWUNDO)?;
            let si: IShellItem = SHCreateItemFromParsingName(pc(&wz(&it.path)), None)?;
            op.RenameItem(&si, pc(&wz(&text)), None)
        });
        log!("mesa: renomeado para \"{text}\" ({:?})", r);
        if r == Ok(true) {
            // a posição acompanha o nome novo (o vigia de pasta relê)
            st.drop_hint = POINT { x: it.col, y: it.row };
            st.drop_hint_at = unsafe { GetTickCount() };
        }
    }
    redraw();
}
unsafe extern "system" fn edit_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_GETDLGCODE {
        return LRESULT(DLGC_WANTALLKEYS as isize);
    }
    if m == WM_KEYDOWN && wp.0 == VK_RETURN.0 as usize {
        end_edit(true);
        return LRESULT(0);
    }
    if m == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize {
        end_edit(false);
        return LRESULT(0);
    }
    if m == WM_CHAR && (wp.0 == 13 || wp.0 == 27) {
        return LRESULT(0);
    }
    if m == WM_KILLFOCUS {
        if let Some(p) = primary() {
            let _ = PostMessageW(p.h, WM_MS_ENDEDIT, WPARAM(1), LPARAM(0));
        }
    }
    CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(s().edit_old), h, m, wp, l)
}
fn begin_edit_at(idx: i32) {
    let st = s();
    let Some(p) = primary() else { return };
    if idx < 0 || idx as usize >= st.items.len() || st.items[idx as usize].col < 0 || st.items[idx as usize].stack || st.foto.is_some() {
        return;
    }
    end_edit(true);
    let k = sc();
    let it = st.items[idx as usize].clone();
    let lb = label_box(&it);
    unsafe {
        if !st.edit_font.is_invalid() {
            let _ = DeleteObject(st.edit_font);
        }
        st.edit_font = CreateFontW(-((12.0 * k).round() as i32), 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32, 0, 0, CLEARTYPE_QUALITY.0 as u32, 0, w!("Segoe UI"));
        let (x, ww, hh) = (lb.left as i32 - (4.0 * k) as i32, (lb.right - lb.left + 8.0 * k) as i32, (20.0 * k) as i32);
        st.edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), pc(&wz(&it.name)), WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE((ES_CENTER | ES_AUTOHSCROLL) as u32), x, lb.top as i32 - (2.0 * k) as i32, ww, hh, p.h, None, st.hi, None).unwrap_or_default();
        if st.edit.0.is_null() {
            return;
        }
        st.edit_idx = idx;
        SendMessageW(st.edit, WM_SETFONT, WPARAM(st.edit_font.0 as usize), LPARAM(1));
        st.edit_old = SetWindowLongPtrW(st.edit, GWLP_WNDPROC, edit_proc as *const () as usize as isize);
        let n = it.name.encode_utf16().count();
        let dot = if it.dir { None } else { it.name.rfind('.').map(|d| it.name[..d].encode_utf16().count()) };
        let fim = match dot {
            Some(d) if d > 0 => d,
            _ => n,
        };
        SendMessageW(st.edit, EM_SETSEL, WPARAM(0), LPARAM(fim as isize));
        let _ = SetForegroundWindow(p.h);
        let _ = SetFocus(st.edit);
    }
    redraw();
}
/// solta o arrasto (nosso): "Ordenar Por > Nenhum" deixa onde foi solto; na grade, cada um vai para a casa livre mais perto
fn reposition(client: POINT) {
    let st = s();
    if st.stacks || st.drag_anchor < 0 || st.drag_anchor as usize >= st.items.len() {
        return;
    }
    let k = sc();
    let ic = st.m.icon;
    if livre() {
        let a = icon_box(&st.items[st.drag_anchor as usize]);
        let grab = if st.grab.x >= 0 { st.grab } else { POINT { x: (ic * k / 2.0) as i32, y: (ic * k / 2.0) as i32 } };
        let (dx, dy) = ((client.x - grab.x) as f32 - a.left, (client.y - grab.y) as f32 - a.top);
        if dx.abs() < 1.0 && dy.abs() < 1.0 {
            return;
        }
        let w = work();
        for i in selected() {
            let ib = icon_box(&st.items[i]);
            // dentro da área de trabalho (não some atrás da barra de menus nem do Dock)
            let cx = ((ib.left + ib.right) / 2.0 + dx).clamp(w.left as f32 + ic * k / 2.0, w.right as f32 - ic * k / 2.0);
            let cy = ((ib.top + ib.bottom) / 2.0 + dy).clamp(w.top as f32 + ic * k / 2.0, w.bottom as f32 - (ic + st.m.label_h) * k);
            let (c, r) = cell_at(POINT { x: cx as i32, y: cy as i32 });
            let it = &mut st.items[i];
            (it.col, it.row, it.ox, it.oy) = (c, r, 0.0, 0.0);
            let base = icon_box(it);
            let it = &mut st.items[i];
            it.ox = (cx - (base.left + base.right) / 2.0) / k;
            it.oy = (cy - (base.top + base.bottom) / 2.0) / k;
            if it.ox == 0.0 && it.oy == 0.0 {
                it.ox = 0.01; // marca "solto à mão"
            }
            st.pos.insert(it.key.clone(), (c, r));
            st.off.insert(it.key.clone(), (it.ox, it.oy));
        }
        save_positions();
        redraw();
        return;
    }
    let (tc, tr_) = cell_at(client);
    let anchor = st.drag_anchor as usize;
    let (dc, dr) = (tc - st.items[anchor].col, tr_ - st.items[anchor].row);
    if dc == 0 && dr == 0 {
        return;
    }
    read_blocked();
    let (cc, rr) = (cols(), rows());
    let mut taken: BTreeSet<(i32, i32)> = st.items.iter().filter(|i| !i.sel && i.col >= 0).map(|i| (i.col, i.row)).collect();
    let mut moving = selected();
    moving.sort_by_key(|&i| (i != anchor, i));
    for i in moving {
        let (mut c, mut r) = ((st.items[i].col + dc).clamp(0, cc - 1), (st.items[i].row + dr).clamp(0, rr - 1));
        if taken.contains(&(c, r)) || blocked(c, r) {
            // ocupada: a livre mais perto
            let mut best = f64::MAX;
            let (mut bc, mut br) = (c, r);
            for x in 0..cc {
                for y in 0..rr {
                    if taken.contains(&(x, y)) || blocked(x, y) {
                        continue;
                    }
                    let d = ((x - c).pow(2) + (y - r).pow(2)) as f64;
                    if d < best {
                        (best, bc, br) = (d, x, y);
                    }
                }
            }
            (c, r) = (bc, br);
        }
        let it = &mut st.items[i];
        (it.col, it.row, it.ox, it.oy) = (c, r, 0.0, 0.0);
        taken.insert((c, r));
        st.pos.insert(it.key.clone(), (c, r));
        st.off.remove(&it.key);
    }
    save_positions();
    redraw();
}
/// soltar: reposiciona (arrasto nosso), entrega à pasta embaixo do cursor ou à pasta da Área de Trabalho
#[implement(IDropTarget)]
struct DeskDrop {
    inner: std::cell::RefCell<DropState>,
}
#[derive(Default)]
struct DropState {
    obj: Option<IDataObject>,
    fwd: Option<IDropTarget>,
    /// -1 pasta da mesa, >= 0 pasta da mesa embaixo do cursor, -3 reposicionar, -2 nada ainda
    fwd_idx: i32,
    helper: Option<IDropTargetHelper>,
    hwnd: HWND,
}
impl DeskDrop {
    /// true se acabou de chamar DragEnter no alvo novo
    fn retarget(&self, keys: MODIFIERKEYS_FLAGS, p: &POINTL, eff: *mut DROPEFFECT) -> bool {
        let st = s();
        let mut d = self.inner.borrow_mut();
        let idx = hit_screen(POINT { x: p.x, y: p.y });
        let want = if idx >= 0 && (st.items[idx as usize].dir || ext_of(&st.items[idx as usize].path) == ".exe") && !(st.drag_src && st.items[idx as usize].sel) {
            idx
        } else if st.drag_src {
            -3
        } else {
            -1
        };
        if want == d.fwd_idx {
            return false;
        }
        if let Some(f) = d.fwd.take() {
            unsafe {
                let _ = f.DragLeave();
            }
        }
        d.fwd_idx = want;
        st.drop_hi = want.max(-1);
        redraw();
        if want == -3 {
            return false;
        }
        let path = if want >= 0 { st.items[want as usize].path.clone() } else { st.user_desk.clone() };
        // dona livre: a pergunta de substituir não vai para o fundo
        d.fwd = if want >= 0 { ui_object::<IDropTarget>(dono_operacoes(), &[path]) } else { folder_drop_target(dono_operacoes(), &path) };
        unsafe {
            match (&d.fwd, &d.obj) {
                (Some(f), Some(o)) => {
                    let _ = f.DragEnter(o, keys, *p, eff);
                }
                _ => *eff = DROPEFFECT_NONE,
            }
        }
        true
    }
    fn clear(&self) {
        let mut d = self.inner.borrow_mut();
        d.fwd = None;
        d.obj = None;
        d.fwd_idx = -2;
        s().drop_hi = -1;
        redraw();
    }
}
impl IDropTarget_Impl for DeskDrop_Impl {
    fn DragEnter(&self, o: Option<&IDataObject>, keys: MODIFIERKEYS_FLAGS, p: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        {
            let mut d = self.inner.borrow_mut();
            d.obj = o.cloned();
            d.fwd_idx = -2;
        }
        let allowed = unsafe { *eff };
        if !self.retarget(keys, p, eff) && self.inner.borrow().fwd_idx == -3 {
            unsafe { *eff = DROPEFFECT(allowed.0 & DROPEFFECT_MOVE.0) };
        }
        let d = self.inner.borrow();
        if let (Some(h), Some(o)) = (&d.helper, o) {
            unsafe {
                let _ = h.DragEnter(d.hwnd, o, &POINT { x: p.x, y: p.y }, *eff);
            }
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, p: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let allowed = unsafe { *eff };
        if !self.retarget(keys, p, eff) {
            let d = self.inner.borrow();
            unsafe {
                if d.fwd_idx == -3 {
                    *eff = DROPEFFECT(allowed.0 & DROPEFFECT_MOVE.0);
                } else if let Some(f) = &d.fwd {
                    let _ = f.DragOver(keys, *p, eff);
                } else {
                    *eff = DROPEFFECT_NONE;
                }
            }
        }
        if let Some(h) = &self.inner.borrow().helper {
            unsafe {
                let _ = h.DragOver(&POINT { x: p.x, y: p.y }, *eff);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        {
            let d = self.inner.borrow();
            unsafe {
                if let Some(f) = &d.fwd {
                    let _ = f.DragLeave();
                }
                if let Some(h) = &d.helper {
                    let _ = h.DragLeave();
                }
            }
        }
        self.clear();
        Ok(())
    }
    fn Drop(&self, o: Option<&IDataObject>, keys: MODIFIERKEYS_FLAGS, p: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let allowed = unsafe { *eff };
        let entered = self.retarget(keys, p, eff);
        let pt_ = POINT { x: p.x, y: p.y };
        let (idx, fwd, helper) = {
            let d = self.inner.borrow();
            (d.fwd_idx, d.fwd.clone(), d.helper.clone())
        };
        unsafe {
            if idx == -3 {
                *eff = DROPEFFECT_NONE; // o arquivo fica onde está; só a casa muda
                if let (Some(h), Some(o)) = (&helper, o) {
                    let _ = h.Drop(o, &pt_, DROPEFFECT(allowed.0 & DROPEFFECT_MOVE.0));
                }
                if let Some(m) = primary() {
                    reposition(POINT { x: pt_.x - m.r.left, y: pt_.y - m.r.top });
                }
            } else if let (Some(f), Some(o)) = (&fwd, o) {
                if !entered {
                    let _ = f.DragOver(keys, *p, eff);
                }
                if let Some(h) = &helper {
                    let _ = h.Drop(o, &pt_, *eff);
                }
                if idx == -1 {
                    // arquivos novos entram onde foram soltos
                    if let Some(m) = primary() {
                        let (c, r) = cell_at(POINT { x: pt_.x - m.r.left, y: pt_.y - m.r.top });
                        s().drop_hint = POINT { x: c, y: r };
                        s().drop_hint_at = GetTickCount();
                    }
                }
                let _ = f.Drop(o, keys, *p, eff);
            } else {
                *eff = DROPEFFECT_NONE;
                if let Some(h) = &helper {
                    let _ = h.DragLeave();
                }
            }
        }
        self.clear();
        Ok(())
    }
}
fn start_drag(idx: usize) {
    let st = s();
    let Some(p) = primary() else { return };
    let (paths, _) = sel_paths(idx as i32);
    let Some(obj) = ui_object::<IDataObject>(p.h, &paths) else { return };
    st.drag_src = true;
    st.drag_anchor = idx as i32;
    unsafe {
        // o ponto do ícone que está sob o cursor: ao soltar, esse ponto fica sob o cursor (sem pulo)
        let mut c = POINT::default();
        let _ = GetCursorPos(&mut c);
        let ib = icon_box(&st.items[idx]);
        st.grab = POINT { x: c.x - p.r.left - ib.left as i32, y: c.y - p.r.top - ib.top as i32 };
        let _ = SHDoDragDrop(p.h, &obj, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
    }
    st.drag_src = false;
    st.drag_anchor = -1;
    st.grab = POINT { x: -1, y: -1 };
    redraw();
}
// ---- menus
fn item_menu(h: HWND, screen: POINT, idx: usize) {
    let (paths, folder) = sel_paths(idx as i32);
    if paths.is_empty() {
        return;
    }
    // o menu do shell do Windows (extensões, Abrir com, Enviar para...) no visual do Mac, como no C++
    let shift = unsafe { comum::windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) } < 0;
    // issue #556: "Adicionar ao Dock" também para programas e atalhos (.exe, .lnk), não só pastas
    let progs = paths.iter().all(|p| apps::is_program_file(p));
    let pastas = paths.iter().all(|p| std::path::Path::new(p).is_dir());
    if progs || pastas {
        ctxmenu::extra_next(vec![MItem::new(tr("Adicionar ao Dock"), 1).icon(0xE718)]);
    }
    let r = ctxmenu::show(h, screen, &folder, &paths, shift);
    ctxmenu::extra_next(Vec::new());
    if r.extra == 1 {
        let n = if progs { paths.iter().filter(|p| apps::pin_path(p, -1)).count() } else { dock::fixar_pastas(&paths) };
        log!("mesa: {n} de {} itens adicionados ao Dock", paths.len());
        dock::update();
        return;
    }
    if r.chosen || r.rename {
        if r.rename {
            if let Some(i) = s().items.iter().position(|it| it.path == paths[0]) {
                begin_edit_at(i as i32);
            }
        }
        return;
    }
    if r.hr >= 0 {
        return; // fechou sem escolher
    }
    // o shell não deu o menu: o menu próprio
    let items = vec![
        MItem::new(tr("Abrir"), 1),
        MItem::sep(),
        MItem::new(tr("Mover para o Lixo"), 2).shortcut("Delete"),
        MItem::sep(),
        MItem::new(tr("Obter Informações"), 3).shortcut("Ctrl+I"),
        MItem::new(tr("Renomear"), 4).shortcut("F2").disabled(paths.len() > 1),
        MItem::new(tr("Visualização Rápida"), 5).shortcut("Espaço"),
        MItem::sep(),
        MItem::new(tr("Copiar"), 6).shortcut("Ctrl+C"),
        MItem::new(tr("Recortar"), 7).shortcut("Ctrl+X"),
    ];
    match ctxmenu::show_items(h, screen, &items) {
        1 => open_selection(),
        2 => delete_selection(false),
        3 => invoke_verb(h, &folder, &paths, "properties"),
        4 => begin_edit_at(idx as i32),
        5 => quicklook::toggle(&paths[0]),
        6 => invoke_verb(h, &folder, &paths, "copy"),
        7 => invoke_verb(h, &folder, &paths, "cut"),
        _ => {}
    }
}
fn can_paste() -> bool {
    unsafe { IsClipboardFormatAvailable(15).is_ok() || IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("Shell IDList Array"))).is_ok() }
}
fn background_menu(h: HWND, screen: POINT) {
    let st = s();
    let novos = comum::novoarq::tipos();
    let mut items = vec![MItem::new(tr("Nova Pasta"), 1).shortcut("Ctrl+Shift+N")];
    if !novos.is_empty() {
        // Novo Arquivo ›: os tipos do Novo do Windows (issue #454)
        items.push(MItem::new(tr("Novo Arquivo"), 0).sub(novos.iter().enumerate().map(|(k, t)| MItem::new(format!("{} ({})", t.nome, t.ext), 1000 + k as i32)).collect()));
    }
    items.extend([
        MItem::sep(),
        MItem::new(tr("Obter Informações"), 2),
        MItem::new(tr("Colar"), 3).shortcut("Ctrl+V").disabled(!can_paste()),
        MItem::sep(),
        MItem::new(tr("Alterar Fundo da Mesa…"), 4),
        MItem::new(tr("Editar Widgets…"), 16),
        MItem::sep(),
        MItem::new(if icones_on() { tr("Ocultar Ícones da Mesa") } else { tr("Mostrar Ícones na Mesa") }, 17),
        MItem::new(tr("Usar Pilhas"), 13).checked(st.stacks),
    ]);
    if !st.stacks {
        items.push(MItem::new(tr("Ordenar Por"), 0).sub(vec![MItem::new(tr("Nenhum"), 14).checked(livre()), MItem::new(tr("Alinhar à Grade"), 15).checked(!livre())]));
        items.push(MItem::new(tr_pick("Limpar", "Clean Up"), 5));
        items.push(MItem::new(tr("Limpar Por"), 0).sub(vec![MItem::new(tr("Nome"), 6), MItem::new(tr("Tipo"), 7), MItem::new(tr("Data de Modificação"), 8), MItem::new(tr("Tamanho"), 9)]));
    }
    items.push(MItem::sep());
    items.push(MItem::new(tr("Configurações de Tela…"), 11));
    // issue #453: o Gerenciador de Tarefas do clique direito na barra do Windows (aqui, o Monitor de Atividade)
    items.push(MItem::new(tr("Monitor de Atividade"), 18).shortcut("Ctrl+Shift+Esc"));
    items.push(MItem::new(tr("Personalizar…"), 12));
    items.push(MItem::sep());
    items.push(MItem::new(tr("Mais Opções do Windows…"), 10));
    let id = ctxmenu::show_items(h, screen, &items);
    let p0 = primary().map(|p| (p.r.left, p.r.top)).unwrap_or((0, 0));
    let client = POINT { x: screen.x - p0.0, y: screen.y - p0.1 };
    let desk = st.user_desk.clone();
    match id {
        1 => new_folder(client),
        _ if id >= 1000 && ((id - 1000) as usize) < novos.len() => new_file(client, &novos[(id - 1000) as usize]),
        2 => invoke_verb(h, &parent(&desk), &[desk.clone()], "properties"),
        3 => {
            let (c, r) = cell_at(client);
            st.drop_hint = POINT { x: c, y: r };
            st.drop_hint_at = unsafe { GetTickCount() };
            invoke_verb(dono_operacoes(), &desk, &[], "paste");
        }
        4 | 12 => shell::open_settings("fundo"),
        16 => widgets::edit_menu(screen),
        17 => {
            shell::set_setting("mesa_icones", if icones_on() { "0" } else { "1" });
            for it in st.items.iter_mut() {
                it.sel = false;
            }
            redraw();
        }
        13 => set_stacks(!st.stacks),
        14 => {
            shell::set_setting("mesa_grade", "0");
            redraw();
        }
        15 => {
            // encaixa todos nas casas (a mais perto de onde cada um está)
            shell::set_setting("mesa_grade", "1");
            st.off.clear();
            for it in st.items.iter_mut() {
                (it.ox, it.oy) = (0.0, 0.0);
            }
            arrange(false);
            save_positions();
            redraw();
        }
        5 => {
            arrange(true);
            redraw();
        }
        6..=9 => {
            let size = |i: &Item| std::fs::metadata(&i.path).map(|m| m.len()).unwrap_or(0);
            let kind = |i: &Item| if i.dir { String::new() } else { ext_of(&i.path) };
            st.items.sort_by(|a, b| {
                let o = match id {
                    7 => kind(a).cmp(&kind(b)),
                    8 => b.mtime.cmp(&a.mtime),
                    9 => size(b).cmp(&size(a)),
                    _ => std::cmp::Ordering::Equal,
                };
                o.then_with(|| unsafe { StrCmpLogicalW(pc(&wz(&a.name)), pc(&wz(&b.name))) }.cmp(&0))
            });
            arrange(true);
            redraw();
        }
        11 => shell::open_settings("telas"),
        18 => shell::open_monitor(),
        10 => {
            // o menu da mesa do Windows (Novo, Exibir...), no visual do Mac
            let _ = ctxmenu::show(h, screen, &desk, &[], true);
        }
        _ => {}
    }
}
fn mon_of(h: HWND) -> Option<&'static mut Mon> {
    s().mons.iter_mut().find(|m| m.h == h)
}
fn lp_point(l: LPARAM) -> POINT {
    POINT { x: get_x_lparam(l), y: get_y_lparam(l) }
}
unsafe extern "system" fn desk_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        // o menu do shell (enviado para, novo...) precisa das mensagens do dono
        if let Some(r) = ctxmenu::forward_owner_msg(m, wp, l) {
            return r;
        }
    }
    let st = s();
    let mon = mon_of(h);
    let is_primary = mon.as_ref().is_some_and(|x| x.primary);
    match m {
        WM_PAINT => {
            match mon {
                Some(x) => paint(x),
                None => {
                    let _ = ValidateRect(h, None);
                }
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER if wp.0 == 77 => {
            let _ = KillTimer(h, 77);
            if let Some(x) = mon {
                if st.live {
                    paint_layered(x);
                }
            }
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING => {
            // sempre no fundo, como a mesa do Windows
            let wpos = &mut *(l.0 as *mut WINDOWPOS);
            if wpos.flags.0 & SWP_NOZORDER.0 == 0 {
                wpos.hwndInsertAfter = HWND_BOTTOM;
                if FUNDO.load(Ordering::Relaxed) {
                    // Explorador no fundo: logo acima da mesa dele (abaixo de todas as janelas)
                    let ed = top_explorer_desk();
                    if !ed.0.is_null() {
                        let above = GetWindow(ed, GW_HWNDPREV).unwrap_or_default();
                        if above == h {
                            wpos.flags |= SWP_NOZORDER;
                        } else {
                            wpos.hwndInsertAfter = if above.0.is_null() { HWND_TOP } else { above };
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_ACTIVATE as isize),
        WM_SETTINGCHANGE => {
            if wp.0 == SPI_SETDESKWALLPAPER.0 as usize && is_primary {
                load_wallpapers();
            }
            if wp.0 == SPI_SETWORKAREA.0 as usize && is_primary {
                arrange(false);
                redraw();
            }
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let _ = PostMessageW(st.ctl, WM_MS_REBUILD, WPARAM(0), LPARAM((m == WM_DPICHANGED) as isize));
            return LRESULT(0);
        }
        WM_MS_ENDEDIT => {
            if !st.edit.0.is_null() && GetFocus() != st.edit {
                end_edit(wp.0 != 0);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let p = lp_point(l);
            if !st.edit.0.is_null() {
                end_edit(true);
            }
            let _ = SetFocus(h);
            if !is_primary {
                return LRESULT(0);
            }
            let ctrl = wp.0 & 8 != 0;
            let i = hit_client(p);
            if i >= 0 && st.items[i as usize].stack {
                toggle_stack(i as usize); // pilha: um clique abre/fecha
                redraw();
                return LRESULT(0);
            }
            if i >= 0 {
                let iu = i as usize;
                if ctrl {
                    st.items[iu].sel = !st.items[iu].sel;
                } else if !st.items[iu].sel {
                    for it in st.items.iter_mut() {
                        it.sel = false;
                    }
                    st.items[iu].sel = true;
                }
                (st.press, st.press_pt, st.press_ctrl) = (i, p, ctrl);
            } else {
                st.band_orig.clear();
                for it in st.items.iter_mut() {
                    if !ctrl {
                        it.sel = false;
                    }
                    st.band_orig.push(it.sel);
                }
                st.band = true;
                (st.band_a, st.band_b) = (p, p);
            }
            SetCapture(h);
            redraw();
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let p = lp_point(l);
            if st.press >= 0 && wp.0 & 1 != 0 && ((p.x - st.press_pt.x).abs() > GetSystemMetrics(SM_CXDRAG) || (p.y - st.press_pt.y).abs() > GetSystemMetrics(SM_CYDRAG)) {
                let i = st.press as usize;
                st.press = -1;
                let _ = ReleaseCapture();
                st.items[i].sel = true;
                start_drag(i);
            } else if st.band {
                let antes = RECT { left: st.band_a.x.min(st.band_b.x), top: st.band_a.y.min(st.band_b.y), right: st.band_a.x.max(st.band_b.x), bottom: st.band_a.y.max(st.band_b.y) };
                st.band_b = p;
                let b = RECT { left: st.band_a.x.min(p.x), top: st.band_a.y.min(p.y), right: st.band_a.x.max(p.x), bottom: st.band_a.y.max(p.y) };
                let mut sujo = RECT::default();
                let _ = UnionRect(&mut sujo, &antes, &b);
                for i in 0..st.items.len() {
                    if st.items[i].col < 0 {
                        continue;
                    }
                    let (a, lb) = (icon_box(&st.items[i]), label_box(&st.items[i]));
                    let r = RECT { left: a.left as i32, top: a.top as i32, right: a.right as i32, bottom: lb.bottom as i32 };
                    let inn = r.left < b.right && b.left < r.right && r.top < b.bottom && b.top < r.bottom;
                    let orig = st.band_orig.get(i).copied().unwrap_or(false);
                    let sel = orig != inn;
                    if sel != st.items[i].sel {
                        let ir = RECT { left: a.left.min(lb.left).floor() as i32, top: a.top.floor() as i32, right: a.right.max(lb.right).ceil() as i32, bottom: lb.bottom.ceil() as i32 };
                        let s0 = sujo;
                        let _ = UnionRect(&mut sujo, &s0, &ir);
                    }
                    st.items[i].sel = sel;
                }
                if st.live {
                    redraw();
                } else if let Some(pm) = primary() {
                    let _ = InflateRect(&mut sujo, 10, 10);
                    let _ = InvalidateRect(pm.h, Some(&sujo), false);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if GetCapture() == h {
                let _ = ReleaseCapture();
            }
            // papel de parede animado: clique num lugar vazio devolve o primeiro plano à mesa do Windows (o Lively achava
            // que um app em tela cheia estava aberto e pausava)
            if st.live && st.band && (st.band_b.x - st.band_a.x).abs() < 4 && (st.band_b.y - st.band_a.y).abs() < 4 {
                if let Ok(pm) = FindWindowW(w!("Progman"), None) {
                    let _ = SetForegroundWindow(pm);
                }
            }
            if st.press >= 0 && !st.press_ctrl {
                let pr = st.press as usize;
                for (i, it) in st.items.iter_mut().enumerate() {
                    it.sel = i == pr;
                }
            }
            st.press = -1;
            st.band = false;
            redraw();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if st.band {
                st.band = false;
                redraw();
            }
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            if !is_primary {
                return LRESULT(0);
            }
            let i = hit_client(lp_point(l));
            if i >= 0 && !st.items[i as usize].stack {
                if !st.items[i as usize].sel {
                    for it in st.items.iter_mut() {
                        it.sel = false;
                    }
                    st.items[i as usize].sel = true;
                }
                open_selection();
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            if !st.edit.0.is_null() {
                end_edit(true);
            }
            let _ = SetFocus(h);
            if !is_primary {
                return LRESULT(0);
            }
            let i = hit_client(lp_point(l));
            if i < 0 || !st.items[i as usize].sel {
                for it in st.items.iter_mut() {
                    it.sel = false;
                }
            }
            if i >= 0 {
                st.items[i as usize].sel = true;
            }
            redraw();
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            let mut sp = lp_point(l);
            let sel = selected();
            let teclado = sp.x == -1 && sp.y == -1;
            if teclado {
                // Shift+F10 / tecla de menu
                match (is_primary, sel.first(), primary()) {
                    (true, Some(&f), Some(pm)) => {
                        let b = icon_box(&st.items[f]);
                        sp = POINT { x: b.right as i32 + pm.r.left, y: b.top as i32 + pm.r.top };
                    }
                    _ => {
                        let _ = GetCursorPos(&mut sp);
                    }
                }
            }
            let mut i = if is_primary { hit_screen(sp) } else { -1 };
            if i < 0 && is_primary && teclado {
                i = sel.first().map(|x| *x as i32).unwrap_or(-1);
            }
            if i >= 0 && st.items[i as usize].stack {
                i = -1; // pilha: o menu da mesa (com "Usar Pilhas")
            }
            if i >= 0 {
                item_menu(h, sp, i as usize);
            } else {
                background_menu(h, sp);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if !is_primary {
                return LRESULT(0);
            }
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let sel = selected();
            let vk = VIRTUAL_KEY(wp.0 as u16);
            match vk {
                VK_RETURN => open_selection(),
                VK_SPACE => {
                    if let Some(&f) = sel.first() {
                        quicklook::toggle(&st.items[f].path.clone()); // Quick Look, como no Mac
                    }
                }
                VK_F2 => {
                    if let Some(&f) = sel.first() {
                        begin_edit_at(f as i32);
                    }
                }
                VK_DELETE => delete_selection(shift),
                VK_F5 => reload(),
                VK_ESCAPE => {
                    for it in st.items.iter_mut() {
                        it.sel = false;
                    }
                    redraw();
                }
                _ => match (vk.0 as u8 as char, ctrl) {
                    ('A', true) => {
                        for it in st.items.iter_mut() {
                            it.sel = true;
                        }
                        redraw();
                    }
                    ('C' | 'X', true) if !sel.is_empty() => {
                        let (ps, f) = sel_paths(-1);
                        invoke_verb(h, &f, &ps, if vk.0 == 'C' as u16 { "copy" } else { "cut" });
                    }
                    ('V', true) => invoke_verb(dono_operacoes(), &st.user_desk.clone(), &[], "paste"),
                    ('N', true) if shift => {
                        let mut cl = POINT::default();
                        let _ = GetCursorPos(&mut cl);
                        if let Some(pm) = primary() {
                            cl.x -= pm.r.left;
                            cl.y -= pm.r.top;
                        }
                        new_folder(cl);
                    }
                    ('I', true) if !sel.is_empty() => {
                        let (ps, f) = sel_paths(-1);
                        invoke_verb(h, &f, &ps, "properties");
                    }
                    _ => {}
                },
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            if is_primary {
                let _ = RevokeDragDrop(h);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, l)
}

// ------------------------------------------------------------------ janelas da mesa
fn free_mon(m: &mut Mon) {
    unsafe {
        m.rt = None;
        if !m.wall_dc.is_invalid() {
            SelectObject(m.wall_dc, m.wall_old);
            let _ = DeleteDC(m.wall_dc);
        }
        if !m.buf_dc.is_invalid() {
            SelectObject(m.buf_dc, m.buf_old);
            let _ = DeleteDC(m.buf_dc);
        }
        if !m.wall.is_invalid() {
            let _ = DeleteObject(m.wall);
        }
        if !m.buf.is_invalid() {
            let _ = DeleteObject(m.buf);
        }
        if !m.h.0.is_null() {
            let _ = DestroyWindow(m.h);
        }
    }
    *m = Mon::default();
}
fn stop_watch() {
    let st = s();
    unsafe {
        if !st.watch_stop.is_invalid() {
            let _ = SetEvent(st.watch_stop); // a thread fecha o próprio evento
            st.watch_stop = HANDLE::default();
        }
        if st.shn_id != 0 {
            let _ = SHChangeNotifyDeregister(st.shn_id);
            st.shn_id = 0;
        }
    }
}
fn start_watch() {
    stop_watch();
    let st = s();
    unsafe {
        let Ok(stop) = CreateEventW(None, true, false, None) else { return };
        st.watch_stop = stop;
        let dirs = [st.user_desk.clone(), st.public_desk.clone()];
        let stop_v = stop.0 as isize;
        std::thread::spawn(move || {
            let mut hs = vec![HANDLE(stop_v as *mut _)];
            for d in dirs.iter().filter(|d| !d.is_empty()) {
                if let Ok(c) = FindFirstChangeNotificationW(pc(&wz(d)), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES) {
                    hs.push(c);
                }
            }
            loop {
                let r = WaitForMultipleObjects(&hs, false, INFINITE).0;
                if r == 0 || r as usize >= hs.len() {
                    break;
                }
                post_ctl(WM_MS_CHANGED);
                let _ = FindNextChangeNotification(hs[r as usize]);
            }
            for h in &hs[1..] {
                let _ = FindCloseChangeNotification(*h);
            }
            let _ = CloseHandle(hs[0]);
        });
        if let Ok(pidl) = SHGetKnownFolderIDList(&FOLDERID_Desktop, KF_FLAG_DEFAULT.0 as u32, None) {
            let e = SHChangeNotifyEntry { pidl, fRecursive: false.into() };
            st.shn_id = SHChangeNotifyRegister(st.ctl, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery, SHCNE_ALLEVENTS.0 as i32, WM_MS_SHN, 1, &e);
            CoTaskMemFree(Some(pidl as *const _));
        }
    }
}
fn desk_exists() -> bool {
    !s().mons.is_empty()
}
fn destroy_desk() {
    if !desk_exists() {
        return;
    }
    if restore_explorer_icons() > 0 {
        log!("mesa: ícones da mesa do Explorador de volta");
    }
    let st = s();
    if !st.edit.0.is_null() {
        end_edit(false);
    }
    stop_watch();
    ICON_GEN.fetch_add(1, Ordering::Relaxed);
    st.items.clear();
    st.br = None;
    st.br_rt = 0;
    for m in st.mons.iter_mut() {
        free_mon(m);
    }
    st.mons.clear();
    log!("mesa: janelas da mesa fechadas");
    st.live = false; // as janelas novas nascem opacas; o Tick confere de novo
    PAPEL_ANIMADO.store(false, std::sync::atomic::Ordering::Relaxed);
}
fn monitor_rects() -> Vec<(RECT, bool)> {
    let mut v: Vec<(RECT, bool)> = Vec::new();
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(hm, &mut mi);
        (*(l.0 as *mut Vec<(RECT, bool)>)).push((mi.rcMonitor, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
        TRUE
    }
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
/// os monitores de agora são outros que os da mesa?
fn monitors_changed() -> bool {
    let now = monitor_rects();
    let st = s();
    now.len() != st.mons.len() || now.iter().any(|(r, _)| !st.mons.iter().any(|m| m.r == *r))
}
fn create_desk() {
    if desk_exists() || s().foto.is_some() {
        return;
    }
    let st = s();
    unsafe {
        let screen = GetDC(None);
        for (r, primary_) in monitor_rects() {
            let (ww, hh) = (r.right - r.left, r.bottom - r.top);
            let mut m = Mon { r, primary: primary_, ..Default::default() };
            m.h = CreateWindowExW(WS_EX_TOOLWINDOW, DESK_CLASS, w!("Mesa"), WS_POPUP | WS_CLIPCHILDREN, r.left, r.top, ww, hh, None, None, st.hi, None).unwrap_or_default();
            m.wall_dc = CreateCompatibleDC(screen);
            m.buf_dc = CreateCompatibleDC(screen);
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: ww, biHeight: -hh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            m.buf = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            m.buf_bits = bits as usize;
            m.wall = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            m.buf_old = SelectObject(m.buf_dc, m.buf);
            m.wall_old = SelectObject(m.wall_dc, m.wall);
            if m.primary {
                m.rt = new_dc_rt();
            }
            st.mons.push(m);
        }
        ReleaseDC(None, screen);
    }
    load_wallpapers();
    unsafe {
        for m in &st.mons {
            let _ = SetWindowPos(m.h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = UpdateWindow(m.h);
        }
        if let Some(p) = primary() {
            let helper: Option<IDropTargetHelper> = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
            let dt: IDropTarget = DeskDrop { inner: std::cell::RefCell::new(DropState { fwd_idx: -2, helper, hwnd: p.h, ..Default::default() }) }.into();
            let _ = RegisterDragDrop(p.h, &dt);
        }
    }
    load_positions();
    reload();
    start_watch();
    log!("mesa: janelas da mesa criadas ({} monitor(es), {} ícones)", st.mons.len(), st.items.len());
}
// ------------------------------------------------------------------ modo sem Explorador
fn become_shell() {
    let st = s();
    if STANDALONE.load(Ordering::Relaxed) {
        return;
    }
    let Some(p) = primary() else { return };
    let sw = call_user32("SetShellWindow", p.h);
    let tm = call_user32("SetTaskmanWindow", st.msg_wnd);
    unsafe {
        st.orig_min.cbSize = std::mem::size_of::<MINIMIZEDMETRICS>() as u32;
        if SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, st.orig_min.cbSize, Some(&mut st.orig_min as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && st.orig_min.iArrange.0 & ARW_HIDE == 0 {
            let mut mm = st.orig_min;
            mm.iArrange = MINIMIZEDMETRICS_ARRANGE(mm.iArrange.0 | ARW_HIDE); // minimizadas não viram barrinhas no canto
            st.min_changed = SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, mm.cbSize, Some(&mut mm as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok();
        }
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
    }
    STANDALONE.store(true, Ordering::Relaxed);
    for m in &st.mons {
        unsafe {
            let _ = SetWindowPos(m.h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    crate::apply_work_area();
    log!("mesa: Shell sem o Explorador (SetShellWindow {sw}, SetTaskmanWindow {tm}, minimizadas escondidas {})", st.min_changed);
}
fn restore_min() {
    let st = s();
    if st.min_changed {
        unsafe {
            let _ = SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, st.orig_min.cbSize, Some(&mut st.orig_min as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        st.min_changed = false;
    }
}
fn leave_shell() {
    if !STANDALONE.load(Ordering::Relaxed) {
        return;
    }
    call_user32("SetTaskmanWindow", HWND::default());
    restore_min();
    STANDALONE.store(false, Ordering::Relaxed);
}
/// alguma janela de app da Loja antigo aberta (a moldura do ApplicationFrameHost ou a janela do app)
fn any_uwp_window() -> bool {
    let mut any = false;
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        if !IsWindowVisible(h).as_bool() {
            return TRUE;
        }
        let c = class_of(h);
        if c != "ApplicationFrameWindow" && c != "Windows.UI.Core.CoreWindow" {
            return TRUE;
        }
        let mut cloak = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as *mut _, 4);
        if cloak != 0 {
            return TRUE;
        }
        *(l.0 as *mut bool) = true;
        FALSE
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut any as *mut _ as isize));
    }
    any
}
fn wall_key(wl: &Wall) -> String {
    let mt = std::fs::metadata(&wl.path).and_then(|m| m.modified()).map(|t| format!("{t:?}")).unwrap_or_default();
    format!("{}|{}|{}|{mt}", wl.path, wl.style, wl.tile)
}
/// máquina de estados, a cada 500 ms
/// PR #293: a cerca do PecoFence ficava coberta pela nossa mesa. Com pecofence_compat=1 (e o Explorador no fundo), uma
/// cerca visível atrás da nossa mesa faz o Explorador dar a mesa até o PecoFence sair. Dock e barra seguem do WacOS.
fn pecofence_coberto(pid: u32) -> bool {
    unsafe {
        for m in s().mons.iter() {
            if !IsWindowVisible(m.h).as_bool() {
                continue;
            }
            let mut h = GetWindow(m.h, GW_HWNDNEXT).unwrap_or_default();
            while !h.0.is_null() {
                if pid_of(h) == pid && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && class_of(h) == "PecoFence.Fence" {
                    let mut fence = RECT::default();
                    let mut ov = RECT::default();
                    if GetWindowRect(h, &mut fence).is_ok() && IntersectRect(&mut ov, &fence, &m.r).as_bool() {
                        let mut cloaked = 0u32;
                        let ok = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok();
                        if !ok || cloaked == 0 {
                            return true;
                        }
                    }
                }
                h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
            }
        }
    }
    false
}
fn pecofence_precisa_explorer(fundo: bool, explorer: HWND) -> bool {
    static ACTIVE: AtomicIsize = AtomicIsize::new(0);
    let control = if fundo && !explorer.0.is_null() && !shell::NATIVO { unsafe { FindWindowW(w!("PecoFence.Control"), None).unwrap_or_default() } } else { HWND::default() };
    let active = ACTIVE.load(Ordering::Relaxed);
    if active == control.0 as isize {
        return active != 0;
    }
    // a cerca pode estar atrás da nossa mesa sem piscar: a compatibilidade fica enquanto a mesma instância estiver
    // aberta, mesmo se o usuário esconder as cercas por um tempo
    let pid = if control.0.is_null() { 0 } else { pid_of(control) };
    let next = if pid != 0 && pecofence_coberto(pid) { control.0 as isize } else { 0 };
    if next != active {
        log!("mesa: compatibilidade PecoFence {}", if next != 0 { "ligada (cerca coberta)" } else { "desligada" });
    }
    ACTIVE.store(next, Ordering::Relaxed);
    next != 0
}
fn tick() {
    let st = s();
    st.tick_n += 1;
    if st.tick_n % 4 == 0 && !st.mons.is_empty() {
        set_live(live_wallpaper_now()); // papel de parede animado entrou ou saiu (a cada ~2 s)
        // issue #436: a Visão de Tarefas do Windows (Win+Tab do Windows, quatro dedos) mostra a mesa do Explorador por
        // trás das janelas, com os ícones dela empilhados; com a mesa do WacOS por cima eles nunca aparecem de outro jeito
        if !s().live && hide_explorer_icons() > 0 {
            log!("mesa: ícones da mesa do Explorador escondidos (a mesa do WacOS mostra os dela)");
        }
        refresh_live_labels(); // com ele, a cor dos nomes acompanha o papel de parede (PR #270)
        // issue #504: um widget apareceu, sumiu ou mudou de lugar: os ícones saem de baixo dele (e voltam quando ele sai)
        let w = crate::widgets::areas();
        if w != s().widgets_vistos && !s().items.is_empty() {
            s().widgets_vistos = w;
            arrange(false);
            redraw();
        }
    }
    // sem o ajuste: fundo (o padrão). Sem Explorador nenhum na sessão o Windows não liga o desfoque
    let mut opt = shell::setting("explorer", "");
    if shell::so_dock() {
        opt = "1".into(); // só Dock e barra: a área de trabalho e os ícones são os do Windows
    }
    let registered = winlogon_is_ours();
    let fundo = opt == "fundo" || opt.is_empty();
    let mut want0 = opt == "0" && !fundo;
    let ex = explorer_progman();
    let peco = pecofence_precisa_explorer(fundo && shell::setting("pecofence_compat", "0") == "1", ex);
    let fundo = fundo && !peco; // PR #293: o PecoFence coberto pede a mesa do Explorador
    FUNDO.store(fundo, Ordering::Relaxed);
    let now = unsafe { GetTickCount() };
    if desk_exists() && now.wrapping_sub(st.last_wall_check) > 1000 {
        // papel de parede trocado sem aviso (o Ajustes troca pelo Explorador): confere o registro
        st.last_wall_check = now;
        let key = wall_key(&read_wall());
        if st.last_wall.is_empty() {
            st.last_wall = key;
        } else if key != st.last_wall {
            st.last_wall = key;
            log!("mesa: papel de parede mudou; recarregando");
            load_wallpapers();
        }
    }
    if UWP_WANT.load(Ordering::Relaxed) {
        // app da Loja antigo aberto: o Explorador fica (escondido)
        want0 = false;
        if !ex.0.is_null() && process_age_sec(pid_of(ex)) > 3.0 {
            let p = std::mem::take(&mut *UWP_PENDING.lock().unwrap());
            if !p.is_empty() {
                log!("mesa: Explorador pronto; abrindo de novo {p}");
                apps::activate_packaged(&format!("shell:AppsFolder\\{p}"), "");
            }
            if process_age_sec(pid_of(ex)) > 20.0 {
                let idle = UWP_IDLE_SINCE.load(Ordering::Relaxed);
                if any_uwp_window() {
                    UWP_IDLE_SINCE.store(0, Ordering::Relaxed);
                } else if idle == 0 {
                    UWP_IDLE_SINCE.store(now, Ordering::Relaxed);
                } else if now.wrapping_sub(idle) > 15000 {
                    UWP_WANT.store(false, Ordering::Relaxed);
                    UWP_IDLE_SINCE.store(0, Ordering::Relaxed);
                    st.close_tries = 0;
                    st.close_asked_at = 0;
                    log!("mesa: nenhum app da Loja aberto há 15 s; voltando ao modo sem Explorador");
                }
            }
        }
    }
    let standalone = STANDALONE.load(Ordering::Relaxed);
    let state = want0 as i32 | (!ex.0.is_null() as i32) << 1 | (desk_exists() as i32) << 2 | (standalone as i32) << 3;
    if state != st.last_state {
        st.last_state = state;
        log!("mesa: estado explorer={}, Explorador {} (pid {}), mesa própria {}, sem Explorador {}", if want0 { 0 } else { 1 }, if ex.0.is_null() { "fechado" } else { "aberto" }, pid_of(ex), if desk_exists() { "sim" } else { "não" }, if standalone { "sim" } else { "não" });
    }
    if want0 && st.close_tries < 3 {
        if !ex.0.is_null() {
            let pid = pid_of(ex);
            if st.close_asked_at == 0 {
                // logo depois do login o Explorador ainda abre os apps de inicialização: deixa ele terminar
                if process_age_sec(pid) < 30.0 {
                    return;
                }
                create_desk(); // a nossa já está embaixo quando a dele sumir
                let tray = explorer_tray_of(pid);
                if !tray.0.is_null() {
                    unsafe {
                        let _ = PostMessageW(tray, EXPLORER_EXIT, WPARAM(0), LPARAM(0));
                    }
                }
                st.close_asked_at = now;
                st.close_tries += 1;
                log!("mesa: pedindo para o Explorador sair (pid {pid}, tentativa {})", st.close_tries);
            } else if now.wrapping_sub(st.close_asked_at) > 8000 {
                let ok = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid).map(|hp| {
                    let r = TerminateProcess(hp, 0).is_ok();
                    let _ = CloseHandle(hp);
                    r
                }) }
                .unwrap_or(false);
                log!("mesa: o Explorador não saiu em 8 s: encerrado à força ({ok})");
                st.close_asked_at = 0;
            }
            return;
        }
        st.close_asked_at = 0;
        if !desk_exists() {
            create_desk();
        }
        if !STANDALONE.load(Ordering::Relaxed) {
            st.we_closed = true;
            become_shell();
        }
        if STANDALONE.load(Ordering::Relaxed) && now.wrapping_sub(st.last_ghost_check) > 5000 {
            st.last_ghost_check = now;
            close_ghost_explorers(10.0, "a mesa é do Shell");
        }
        return;
    }
    if want0 && st.close_tries >= 3 && !ex.0.is_null() && !standalone && !st.told {
        st.told = true;
        log!("mesa: o Explorador voltou 3 vezes; desisti de fechar (fica com ele)");
    }
    // o Explorador é a mesa (ou fica no fundo)
    if !ex.0.is_null() {
        leave_shell();
        if fundo {
            // Explorador no fundo: a nossa mesa por cima da dele
            if !desk_exists() {
                create_desk();
                log!("mesa: Explorador no fundo; a mesa do Shell fica por cima da dele");
            }
            let ed = top_explorer_desk();
            if let Some(p) = primary() {
                // a dele passou para cima (Win+D...): a nossa volta. Só quando a nossa ficou ABAIXO da dele (porte do
                // 7a52506): antes bastava outra janela entre as duas (as cercas do PecoFence/Fences, que ficam logo acima
                // da mesa) para a nossa subir a cada 500 ms, e o PecoFence subia de volta, sem fim (Discord 27/11/2026)
                let acima = |ed: HWND, nossa: HWND| -> bool {
                    let mut h = unsafe { GetWindow(ed, GW_HWNDPREV) }.unwrap_or_default();
                    while !h.0.is_null() {
                        if h == nossa {
                            return true;
                        }
                        h = unsafe { GetWindow(h, GW_HWNDPREV) }.unwrap_or_default();
                    }
                    false
                };
                if !ed.0.is_null() && !acima(ed, p.h) {
                    for m in &st.mons {
                        unsafe {
                            let _ = SetWindowPos(m.h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        }
                    }
                }
            }
        } else if desk_exists() {
            destroy_desk();
        }
        st.explorer_gone_at = 0;
        return;
    }
    if standalone {
        // estava sem o Explorador e o ajuste voltou para 1: devolve a mesa a ele
        leave_shell();
        destroy_desk();
        start_explorer_em("ajuste explorer=1", true);
        st.we_closed = false;
        return;
    }
    // sem Explorador e sem termos fechado (ele caiu, ou foi fechado à mão): a nossa mesa cobre o buraco
    if st.explorer_gone_at == 0 {
        st.explorer_gone_at = now;
    }
    if (registered || fundo || shell::so_dock()) && now.wrapping_sub(st.explorer_gone_at) > 2000 && (st.last_start == 0 || now.wrapping_sub(st.last_start) > 30000) {
        st.last_start = now;
        if desk_exists() {
            destroy_desk();
        }
        start_explorer_em("explorer=1 com o Shell registrado", true);
        return;
    }
    if !desk_exists() && now.wrapping_sub(st.explorer_gone_at) > 3000 {
        log!("mesa: Explorador ausente; mostrando a mesa do Shell");
        create_desk();
    }
}
unsafe extern "system" fn ctl_proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    let st = s();
    match m {
        WM_TIMER => {
            match wp.0 {
                1 => tick(),
                2 => {
                    let _ = KillTimer(h, 2);
                    if desk_exists() {
                        reload();
                    }
                }
                7 => {
                    let _ = KillTimer(h, 7);
                    let _ = PostMessageW(h, WM_MS_REBUILD, WPARAM(1), LPARAM(0)); // a tela assentou: confere e refaz
                }
                3 if desk_exists() => {
                    // a área de trabalho mudou (Dock mudou de tamanho)?
                    let now = vec![work()];
                    if now != st.widgets_last {
                        st.widgets_last = now;
                        arrange(false);
                        redraw();
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_MS_CHANGED => {
            SetTimer(h, 2, 250, None);
            return LRESULT(0);
        }
        WM_MS_SHN => {
            let mut pidls: *mut *mut ITEMIDLIST = std::ptr::null_mut();
            let mut ev = 0i32;
            let lock = SHChangeNotification_Lock(HANDLE(wp.0 as *mut _), l.0 as u32, Some(&mut pidls), Some(&mut ev));
            if !lock.is_invalid() {
                let _ = SHChangeNotification_Unlock(lock);
            }
            if ev & (SHCNE_ASSOCCHANGED.0 | SHCNE_UPDATEIMAGE.0) as i32 != 0 {
                forget_icons();
                queue_icons();
                redraw();
            }
            SetTimer(h, 2, 250, None);
            return LRESULT(0);
        }
        WM_MS_ICONS => {
            take_icons();
            return LRESULT(0);
        }
        WM_MS_WALLNOW => {
            if desk_exists() {
                log!("mesa: papel de parede escolhido no Ajustes; mostrando já");
                load_wallpapers();
            }
            return LRESULT(0);
        }
        WM_MS_REBUILD => {
            // espera a tela assentar (1,2 s), só refaz se os monitores mudaram mesmo, e não no meio de um jogo
            if wp.0 != 1 {
                if l.0 != 0 {
                    st.force_rebuild = true;
                }
                SetTimer(h, 7, 1200, None);
                return LRESULT(0);
            }
            if jogo::ativo() {
                st.rebuild_later = true;
                return LRESULT(0);
            }
            if !st.force_rebuild && !monitors_changed() {
                log!("mesa: aviso de tela sem mudança nos monitores; mesa mantida");
                return LRESULT(0);
            }
            st.force_rebuild = false;
            if desk_exists() {
                let shell_was = STANDALONE.load(Ordering::Relaxed);
                if shell_was {
                    call_user32("SetShellWindow", HWND::default());
                }
                destroy_desk();
                forget_icons();
                create_desk();
                if shell_was {
                    if let Some(p) = primary() {
                        call_user32("SetShellWindow", p.h);
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, l)
}
/// Win+D sem o Explorador: minimiza as janelas dos apps; de novo, devolve
fn show_desktop_toggle() {
    let st = s();
    unsafe {
        if !st.shown.iter().any(|h| IsWindow(*h).as_bool() && IsIconic(*h).as_bool()) {
            st.shown.clear();
        }
        if !st.shown.is_empty() {
            // devolve de trás para a frente: a que estava na frente termina na frente
            for h in st.shown.iter().rev() {
                if IsWindow(*h).as_bool() && IsIconic(*h).as_bool() {
                    let _ = ShowWindowAsync(*h, SW_RESTORE);
                }
            }
            st.shown.clear();
            // issue #297: cada ShowWindowAsync roda na thread do próprio app e a ordem de chegada não é garantida; uma
            // maximizada de outro app podia terminar na frente da janela pequena que estava ativa
            let f = std::mem::take(&mut st.frente_antes);
            if f != 0 && IsWindow(HWND(f as _)).as_bool() {
                std::thread::spawn(move || {
                    let h = HWND(f as _);
                    for _ in 0..10 {
                        if !IsIconic(h).as_bool() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    if IsWindow(h).as_bool() && !IsIconic(h).as_bool() && GetForegroundWindow() != h {
                        let _ = SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
                        crate::shell::traz_pra_frente(h);
                    }
                });
            }
            return;
        }
        {
            // a janela da frente (a dona, se for um diálogo): é ela que volta para a frente
            let f = GetForegroundWindow();
            let f = if f.0.is_null() { f } else { GetAncestor(f, GA_ROOTOWNER) };
            st.frente_antes = if !f.0.is_null() && !apps::is_shell_window(f) { f.0 as isize } else { 0 };
        }
        unsafe extern "system" fn cb(h: HWND, _: LPARAM) -> BOOL {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || apps::is_shell_window(h) {
                return TRUE;
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0) || (!GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() && ex & WS_EX_APPWINDOW.0 == 0) {
                return TRUE;
            }
            if GetWindowLongW(h, GWL_STYLE) as u32 & WS_MINIMIZEBOX.0 == 0 || GetWindowTextLengthW(h) == 0 {
                return TRUE;
            }
            let c = class_of(h);
            if is_desk_class(&c) || c == "Shell_TrayWnd" {
                return TRUE;
            }
            s().shown.push(h);
            crate::genio::pause(1200); // todas de uma vez, sem o gênio (várias animações juntas travavam com Win+D repetido)
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
            TRUE
        }
        let _ = EnumWindows(Some(cb), LPARAM(0));
    }
}
// ================================================================== API
pub fn is_desk_class(cls: &str) -> bool {
    cls == "Progman" || cls == "WorkerW" || cls == "SequoiaMesa"
}
pub fn is_desk_window(h: HWND) -> bool {
    !h.0.is_null() && is_desk_class(&class_of(unsafe { GetAncestor(h, GA_ROOT) }))
}
/// papel de parede animado atrás da mesa transparente (qualquer thread): o ritmo do vidro real (issues #348/#350)
static PAPEL_ANIMADO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn papel_animado() -> bool {
    PAPEL_ANIMADO.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn standalone() -> bool {
    STANDALONE.load(Ordering::Relaxed)
}
pub fn hwnd() -> HWND {
    primary().map(|p| p.h).unwrap_or_default()
}
/// a faixa do papel de parede atrás da barra de menus (cor média; `baixo`: a faixa de baixo), como a mesa a desenhou
pub fn top_color(bar_px: i32, baixo: bool) -> Option<(f32, f32, f32)> {
    let p = primary()?;
    if p.wall.is_invalid() || p.wall_dc.is_invalid() {
        return None;
    }
    static CACHE: Mutex<(isize, i32, bool, (f32, f32, f32))> = Mutex::new((0, 0, false, (0.0, 0.0, 0.0)));
    let mut c = CACHE.lock().unwrap();
    if c.0 == p.wall.0 as isize && c.1 == bar_px && c.2 == baixo {
        return Some(c.3);
    }
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(p.wall, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return None;
        }
        let rows = bar_px.clamp(1, bm.bmHeight);
        let lidas = if baixo { bm.bmHeight } else { rows };
        let ini = lidas - rows;
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: bm.bmWidth, biHeight: -lidas, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (bm.bmWidth * lidas * 4) as usize];
        if GetDIBits(p.wall_dc, p.wall, 0, lidas as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) <= 0 {
            return None;
        }
        let (mut sr, mut sg, mut sb, mut n) = (0f64, 0f64, 0f64, 0f64);
        for y in (ini..lidas).step_by(2) {
            for x in (0..bm.bmWidth).step_by(6) {
                let q = ((y * bm.bmWidth + x) * 4) as usize;
                sb += px[q] as f64;
                sg += px[q + 1] as f64;
                sr += px[q + 2] as f64;
                n += 1.0;
            }
        }
        if n == 0.0 {
            return None;
        }
        let r = ((sr / n / 255.0) as f32, (sg / n / 255.0) as f32, (sb / n / 255.0) as f32);
        *c = (p.wall.0 as isize, bar_px, baixo, r);
        Some(r)
    }
}
pub fn pulse() {
    let now = unsafe { GetTickCount() };
    if now.wrapping_sub(PULSE_AT.load(Ordering::Relaxed)) >= 500 {
        PULSE_AT.store(now, Ordering::Relaxed);
        bump_pulse();
    }
}
pub fn wallpaper_now(path: &str) {
    *WALL_NOW.lock().unwrap() = path.into();
    post_ctl(WM_MS_WALLNOW);
}
pub fn need_explorer(aumid: &str) {
    *UWP_PENDING.lock().unwrap() = aumid.into();
    if !UWP_WANT.swap(true, Ordering::Relaxed) {
        log!("mesa: {aumid} precisa do Explorador; abrindo ele escondido");
    }
}
pub fn icon_at(screen: POINT) -> bool {
    let w_ = unsafe { WindowFromPoint(screen) };
    class_of(unsafe { GetAncestor(w_, GA_ROOT) }) == "SequoiaMesa" && hit_screen(screen) >= 0
}
pub fn start(hi: HINSTANCE, msg_wnd: HWND) {
    comum::novoarq::preparar(); // a lista do Novo Arquivo (issue #454), fora da interface
    let st = s();
    st.hi = hi;
    st.msg_wnd = msg_wnd;
    st.explorer_at_start = !explorer_progman().0.is_null();
    st.user_desk = menubar::known_folder(&FOLDERID_Desktop);
    st.public_desk = menubar::known_folder(&FOLDERID_PublicDesktop);
    st.pos_file = menubar::known_folder(&FOLDERID_RoamingAppData) + "\\Shell\\mesa.txt";
    unsafe {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(desk_proc), hInstance: hi, lpszClassName: DESK_CLASS, style: CS_DBLCLKS, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ctl_proc), hInstance: hi, lpszClassName: CTL_CLASS, ..Default::default() });
        st.ctl = CreateWindowExW(WINDOW_EX_STYLE(0), CTL_CLASS, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, hi, None).unwrap_or_default();
        CTL.store(st.ctl.0 as isize, Ordering::Relaxed);
        SetTimer(st.ctl, 1, 500, None);
        SetTimer(st.ctl, 3, 1500, None);
    }
    log!("mesa: ajuste explorer={}, Shell registrado como shell do Windows: {}", shell::setting("explorer", "(vazio)"), if winlogon_is_ours() { "sim" } else { "não" });
    start_watchdog(); // Ctrl+Alt+Shift+F11 e Shell travado devolvem o Explorador; Shell caído também
    tick();
}
/// o jogo fechou: a troca de tela que ficou para depois
pub fn depois_do_jogo() {
    let st = s();
    if st.rebuild_later && !st.ctl.0.is_null() {
        st.rebuild_later = false;
        unsafe {
            let _ = PostMessageW(st.ctl, WM_MS_REBUILD, WPARAM(1), LPARAM(0));
        }
    }
}
pub fn settings_changed() {
    let st = s();
    log!("mesa: ajustes mudaram (explorer={})", shell::setting("explorer", "1"));
    if !st.ctl.0.is_null() {
        st.close_tries = 0;
        tick();
    }
    let on = icones_on() as i32;
    if st.last_icons >= 0 && on != st.last_icons && primary().is_some() {
        redraw();
    }
    st.last_icons = on;
    if ler_medidas() && primary().is_some() {
        forget_icons();
        queue_icons();
        redraw();
    }
    // issue #48: trocou o tema: as pastas da mesa trocam junto
    let tema = if liquid::leopard() { 2 } else { liquid::on() as i32 };
    if st.tema_antes >= 0 && tema != st.tema_antes && primary().is_some() {
        forget_icons();
        queue_icons();
        redraw();
    }
    st.tema_antes = tema;
    if (shell::setting("mesa_pilhas", "0") == "1") != st.stacks && primary().is_some() {
        st.open_stacks.clear();
        for it in st.items.iter_mut() {
            (it.col, it.row) = (-1, -1);
        }
        reload();
    }
}
pub fn no_explorer_on_exit() {
    s().no_explorer_on_exit = true;
}
pub fn stop(restart_explorer: bool) {
    let st = s();
    restore_explorer_icons(); // os ícones do Explorador escondidos pela mesa voltam (só os marcados por ela)
    let was = standalone() || (desk_exists() && explorer_progman().0.is_null());
    if !st.ctl.0.is_null() {
        unsafe {
            let _ = KillTimer(st.ctl, 1);
        }
    }
    if !restart_explorer {
        restore_min(); // caiu / fim da sessão: só o que é seguro aqui; o vigia abre o Explorador
        return;
    }
    if !st.end_event.is_invalid() {
        unsafe {
            let _ = SetEvent(st.end_event); // saída normal: o vigia não faz nada
        }
    }
    leave_shell();
    destroy_desk();
    if was && !st.no_explorer_on_exit && unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
        start_explorer("Shell saindo");
    }
}
pub fn win_key(vk: u16) {
    match vk as u8 as char {
        'E' => {
            let finder = format!("{}\\{}", shell::dir(), nomes::EXE_FINDER);
            let usa = shell::setting("finder_padrao", "1") == "1" && std::path::Path::new(&finder).exists();
            // finder_win_e=computador: abre "Este Computador" (os discos), como o "Ce PC" do Windows; senão a pasta de sempre
            let onde = if shell::setting("finder_win_e", "") == "computador" { "shell:MyComputerFolder" } else { "" };
            if !usa && !standalone() {
                shell::abrir(Some("open"), "explorer.exe", onde, "", SW_SHOWNORMAL);
                return;
            }
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            shell::abrir(Some("open"), &finder, onde, "", SW_SHOWNORMAL);
        }
        'R' => unsafe {
            // Executar (shell32 #61), no próprio Shell
            if let Ok(m) = GetModuleHandleW(w!("shell32.dll")) {
                if let Some(f) = GetProcAddress(m, PCSTR(61 as *const u8)) {
                    let f: unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32) = std::mem::transmute(f);
                    f(hwnd(), HICON::default(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), 0);
                }
            }
        },
        'D' => show_desktop_toggle(),
        'S' => shell::abrir(Some("open"), "ms-screenclip:", "", "", SW_SHOWNORMAL), // Win+Shift+S: o recorte
        _ => {}
    }
}
pub fn is_windows_shell() -> bool {
    winlogon_is_ours()
}
/// apps de inicialização: com o WacOSShell como shell do Windows, quem roda Run e as pastas Inicializar é o Shell. Uma
/// vez por sessão (átomo global), respeitando o que foi desligado no Gerenciador de Tarefas (StartupApproved)
pub fn run_startup_apps() {
    if !winlogon_is_ours() || shell::foto() {
        return;
    }
    if shell::setting("explorer", "") == "1" {
        log!("inicialização: explorer=1 (o Explorador abre os apps)");
        return;
    }
    // Explorador no fundo (o padrão, ajuste vazio ou "fundo"; e o nativo): o Shell abre o explorer.exe como shell do
    // Windows logo depois (o Winlogon trocado por uns segundos), e ele mesmo roda Run e Inicializar. Rodar aqui também
    // abria cada app duas vezes (issue #207: SuperCopier, LocalSend, AMD Software, OneDrive)
    {
        let ex = shell::setting("explorer", "");
        if ex.is_empty() || ex == "fundo" || shell::NATIVO {
            log!("inicialização: Explorador no fundo (ele abre os apps)");
            return;
        }
    }
    unsafe {
        if GlobalFindAtomW(w!("SequoiaShellInicializacao")) != 0 {
            log!("inicialização: já rodou nesta sessão");
            return;
        }
        GlobalAddAtomW(w!("SequoiaShellInicializacao"));
    }
    if s().explorer_at_start {
        log!("inicialização: o Explorador já estava aberto (ele abriu os apps)");
        return;
    }
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let approved = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\";
        let disabled = |sub: &str, name: &str| {
            [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|root| {
                let mut d = [0u8; 16];
                let mut cb = 16u32;
                let (k, n) = (wz(&format!("{approved}{sub}")), wz(name));
                RegGetValueW(*root, pc(&k), pc(&n), RRF_RT_REG_BINARY, None, Some(d.as_mut_ptr() as *mut _), Some(&mut cb)).is_ok() && cb > 0 && d[0] & 1 != 0
            })
        };
        let mut n = 0;
        let run = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
        for (root, view, ap) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "Run"), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "Run32"), (HKEY_CURRENT_USER, REG_SAM_FLAGS(0), "Run")] {
            let mut k = HKEY::default();
            if RegOpenKeyExW(root, pc(&wz(run)), 0, KEY_READ | view, &mut k).is_err() {
                continue;
            }
            for i in 0.. {
                let mut name = [0u16; 256];
                let mut nn = 256u32;
                let mut data = [0u16; 2048];
                let mut cb = 4096u32;
                let mut ty = 0u32;
                if RegEnumValueW(k, i, PWSTR(name.as_mut_ptr()), &mut nn, None, Some(&mut ty), Some(data.as_mut_ptr() as *mut u8), Some(&mut cb)).is_err() {
                    break;
                }
                if ty != REG_SZ.0 && ty != REG_EXPAND_SZ.0 {
                    continue;
                }
                let nm = String::from_utf16_lossy(&name[..nn as usize]);
                if disabled(ap, &nm) {
                    log!("inicialização: {nm} desligado");
                    continue;
                }
                let mut cmd = [0u16; 4096];
                let len = comum::windows::Win32::System::Environment::ExpandEnvironmentStringsW(PCWSTR(data.as_ptr()), Some(&mut cmd));
                let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
                let mut pi = PROCESS_INFORMATION::default();
                if len > 0 && CreateProcessW(None, PWSTR(cmd.as_mut_ptr()), None, None, false, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi).is_ok() {
                    let _ = CloseHandle(pi.hThread);
                    let _ = CloseHandle(pi.hProcess);
                    n += 1;
                } else {
                    log!("inicialização: ERRO abrindo {nm}");
                }
            }
            let _ = RegCloseKey(k);
        }
        for id in [&FOLDERID_Startup, &FOLDERID_CommonStartup] {
            let dir = menubar::known_folder(id);
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let f = e.file_name().to_string_lossy().into_owned();
                use std::os::windows::fs::MetadataExt;
                let at = e.metadata().map(|m| m.file_attributes()).unwrap_or(0);
                if at & (FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 || f.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                if disabled("StartupFolder", &f) {
                    log!("inicialização: {f} desligado");
                    continue;
                }
                shell::abrir(None, &format!("{dir}\\{f}"), "", &dir, SW_SHOWNORMAL);
                n += 1;
            }
        }
        log!("inicialização: {n} app(s) abertos pelo Shell");
        CoUninitialize();
    });
}
/// WacOSShell.exe --mesa-vigia <pid>: se o Shell sumir sem sair direito, abre o Explorador; travado, reinicia
pub fn watchdog(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--mesa-vigia") else { return false };
    let pid: u32 = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(0);
    unsafe {
        let proc_ = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid).or_else(|_| OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)).unwrap_or_default();
        let ev = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, pc(&wz(&format!("SequoiaMesaFim-{pid}")))).unwrap_or_default();
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let log_path = format!("{}\\shell.log", parent(&exe));
        let vlog = |t: &str| {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&log_path) {
                let st = GetLocalTime();
                let _ = writeln!(f, "{:02}:{:02}:{:02} vigia da mesa: {t}", st.wHour, st.wMinute, st.wSecond);
            }
        };
        let shell_window = || {
            let mut h = HWND::default();
            loop {
                h = FindWindowExW(None, h, w!("ShellMensagens"), None).unwrap_or_default();
                if h.0.is_null() || pid_of(h) == pid {
                    return h;
                }
            }
        };
        let mut done = false;
        // Shell travado: encerra e abre ele de novo (no lugar de devolver o Explorador)
        let restart = |why: &str, done: &mut bool| {
            vlog(why);
            let killed = TerminateProcess(proc_, 1).is_ok();
            WaitForSingleObject(proc_, 5000);
            if !killed {
                vlog("não consegui encerrar o Shell travado");
                return;
            }
            let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); // o ponteiro pode ter ficado grande
            std::thread::sleep(std::time::Duration::from_millis(500));
            if std::process::Command::new(&exe).current_dir(parent(&exe)).spawn().is_ok() {
                vlog("Shell aberto de novo");
            } else {
                vlog("não consegui abrir o Shell de novo; abrindo o Explorador");
                start_explorer("vigia: Shell não reabriu");
            }
            *done = true;
        };
        let mostra_barras = || {
            unsafe extern "system" fn cb(h: HWND, _: LPARAM) -> BOOL {
                let c = class_of(h);
                if (c == "Shell_TrayWnd" || c == "Shell_SecondaryTrayWnd") && !IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
                TRUE
            }
            let _ = EnumWindows(Some(cb), LPARAM(0));
        };
        let emergency = |why: &str, done: &mut bool| {
            vlog(why);
            let sw = shell_window();
            let mut r = 0usize;
            if !sw.0.is_null() && SendMessageTimeoutW(sw, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut r)).0 != 0 {
                let _ = PostMessageW(sw, WM_HOTKEY, WPARAM(1), LPARAM(0)); // o "sair do Shell"
                if WaitForSingleObject(proc_, 20000) == WAIT_OBJECT_0 {
                    vlog("o Shell saiu e devolveu o Explorador");
                    *done = true;
                    return;
                }
            }
            let killed = TerminateProcess(proc_, 1).is_ok();
            WaitForSingleObject(proc_, 5000);
            vlog(if killed { "o Shell travado foi encerrado; abrindo o Explorador" } else { "não consegui encerrar o Shell; abrindo o Explorador mesmo assim" });
            std::thread::sleep(std::time::Duration::from_millis(500));
            start_explorer("emergência");
            mostra_barras();
            *done = true;
        };
        let pn = wz(&format!("SequoiaShellPulso-{pid}"));
        let mut pulse_map = HANDLE::default();
        let mut pulse: *const i32 = std::ptr::null();
        let mut last_pulse = -1i32;
        // (01/12/2026: um travamento sem rastro) travado há 4 s: grava um minidump do Shell em bin\travou-HHMMSS.dmp, uma
        // vez por travamento, para ver depois onde a interface parou (cdb -z ... -c "~*kb"). Ficam os 3 mais novos
        let mut despejou = false;
        let despeja = |motivo: &str| {
            use comum::windows::Win32::System::Diagnostics::Debug::{MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules, MiniDumpWriteDump, MINIDUMP_TYPE};
            let dir = parent(&exe);
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut v: Vec<_> = rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("travou-")).collect();
                v.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
                while v.len() >= 3 {
                    let _ = std::fs::remove_file(v.remove(0).path());
                }
            }
            let st = GetLocalTime();
            let caminho = format!("{dir}\travou-{:02}{:02}{:02}.dmp", st.wHour, st.wMinute, st.wSecond);
            let Ok(hp) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else { return };
            if let Ok(hf) = CreateFileW(pc(&wz(&caminho)), FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None) {
                let ok = MiniDumpWriteDump(hp, pid, hf, MINIDUMP_TYPE(MiniDumpWithThreadInfo.0 | MiniDumpWithUnloadedModules.0), None, None, None).is_ok();
                let _ = CloseHandle(hf);
                vlog(&format!("{motivo}: {} {caminho}", if ok { "minidump gravado em" } else { "minidump falhou em" }));
            }
            let _ = CloseHandle(hp);
        };
        let (mut pulse_since, mut last_loop) = (GetTickCount(), GetTickCount());
        let mut r: WAIT_EVENT;
        if !proc_.is_invalid() && !ev.is_invalid() {
            let _ = RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, VK_F11.0 as u32);
            let hs = [ev, proc_];
            let mut hung_since = 0u32;
            loop {
                r = MsgWaitForMultipleObjects(Some(&hs), false, 1000, QS_ALLINPUT);
                if r == WAIT_OBJECT_0 || r.0 == WAIT_OBJECT_0.0 + 1 {
                    break;
                }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_HOTKEY && m.wParam.0 == 1 {
                        emergency("Ctrl+Alt+Shift+F11: devolvendo o Explorador", &mut done);
                    }
                }
                if done {
                    break;
                }
                let now = GetTickCount();
                if now.wrapping_sub(last_loop) > 5000 {
                    pulse_since = now; // o PC dormiu: não conta como travado
                    hung_since = 0;
                }
                last_loop = now;
                // pulso parado há 20 s: a interface está presa, mesmo respondendo a mensagens
                if pulse.is_null() {
                    if pulse_map.is_invalid() {
                        pulse_map = OpenFileMappingW(FILE_MAP_READ.0, false, pc(&pn)).unwrap_or_default();
                    }
                    if !pulse_map.is_invalid() {
                        pulse = MapViewOfFile(pulse_map, FILE_MAP_READ, 0, 0, 4).Value as *const i32;
                    }
                }
                if !pulse.is_null() {
                    let v = std::ptr::read_volatile(pulse);
                    if v != last_pulse {
                        last_pulse = v;
                        pulse_since = now;
                        despejou = false;
                    } else if now.wrapping_sub(pulse_since) > 4000 && !despejou {
                        despejou = true;
                        despeja("a interface do Shell parou há 4 s");
                    }
                    if v == last_pulse && now.wrapping_sub(pulse_since) > 20000 {
                        restart("o Shell parou (sem pulso há 20 s); reiniciando", &mut done);
                    }
                    if done {
                        break;
                    }
                }
                // a janela do Shell não responde há 15 s: reinicia
                let sw = shell_window();
                let mut res = 0usize;
                let hung = !sw.0.is_null() && SendMessageTimeoutW(sw, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut res)).0 == 0;
                if !hung {
                    hung_since = 0;
                    continue;
                }
                if hung_since == 0 {
                    hung_since = GetTickCount();
                }
                if GetTickCount().wrapping_sub(hung_since) > 4000 && !despejou {
                    despejou = true;
                    despeja("a janela do Shell não responde há 4 s");
                }
                if GetTickCount().wrapping_sub(hung_since) > 15000 {
                    restart("o Shell não responde há 15 s; reiniciando", &mut done);
                }
                if done {
                    break;
                }
            }
            let _ = UnregisterHotKey(None, 1);
            let saiu_direito = WaitForSingleObject(ev, 0) == WAIT_OBJECT_0;
            if !saiu_direito {
                let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            }
            if !done && r.0 == WAIT_OBJECT_0.0 + 1 && !saiu_direito {
                // o código de saída diz o porquê (issue #233): 0xC0000409 = falha rápida (pânico com abort, estouro de
                // buffer), 0xC0000374 = heap corrompida, 0xC00000FD = pilha cheia, 3 = abort, número pequeno = encerrado
                // por outro programa (TerminateProcess)
                let mut codigo = 0u32;
                if GetExitCodeProcess(proc_, &mut codigo).is_ok() {
                    vlog(&format!("o Shell sumiu sem sair direito (código de saída 0x{codigo:08X})"));
                } else {
                    vlog("o Shell sumiu sem sair direito");
                }
                mostra_barras(); // issue #37: sem barra de tarefas nenhuma
                // os ícones da mesa do Explorador que o Shell escondeu (papel de parede animado) voltam
                if restore_explorer_icons() > 0 {
                    vlog("ícones da mesa do Explorador devolvidos");
                }
                let (mut c, mut e, mut k, mut u) = Default::default();
                let lived = if GetProcessTimes(proc_, &mut c, &mut e, &mut k, &mut u).is_ok() { (ft64(e) - ft64(c)) as f64 / 1e7 } else { 0.0 };
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if GetSystemMetrics(SM_SHUTTINGDOWN) == 0 && GetShellWindow().0.is_null() {
                    if winlogon_is_ours() && lived > 30.0 {
                        let _ = std::process::Command::new(&exe).current_dir(parent(&exe)).spawn();
                    } else {
                        start_explorer("vigia: o Shell caiu");
                    }
                }
            }
        }
        if !pulse.is_null() {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: pulse as *mut _ });
        }
        for h in [pulse_map, proc_, ev] {
            if !h.is_invalid() {
                let _ = CloseHandle(h);
            }
        }
    }
    true
}
/// modo foto: os ícones da Área de Trabalho do usuário por cima do papel de parede (lê a pasta e o mesa.txt, nunca grava)
pub fn foto(tela_w: i32, tela_h: i32, escala: f32) {
    let st = s();
    st.foto = Some((tela_w, tela_h, escala));
    st.user_desk = menubar::known_folder(&FOLDERID_Desktop);
    st.public_desk = menubar::known_folder(&FOLDERID_PublicDesktop);
    st.pos_file = menubar::known_folder(&FOLDERID_RoamingAppData) + "\\Shell\\mesa.txt";
    st.mons = vec![Mon { r: RECT { left: 0, top: 0, right: tela_w, bottom: tela_h }, primary: true, ..Default::default() }];
    load_positions();
    reload();
    // o desenho em px (a escala já está nas medidas)
    st.fs.foto_pos = (0.0, 0.0);
    let Some(dc) = ui::gpu_begin(&mut st.fs, tela_w, tela_h, escala) else { return };
    unsafe {
        let mut old = Default::default();
        dc.GetTransform(&mut old);
        dc.SetTransform(&mat::mul(&mat::scale(1.0 / escala, 1.0 / escala, 0.0, 0.0), &old));
        draw_icons(&dc.cast().unwrap());
        dc.SetTransform(&old);
    }
    ui::gpu_end(&mut st.fs);
}
// ---------------------------------------------------------------------------
// O papel de parede para o vidro real (issue #31): o fundo começa por ele, em vez de preto. A mesa própria já tem o
// bitmap; sem ela (só Dock e barra), ele é montado numa thread a partir do Registro, como a mesa faria.
struct PapelW {
    px: Vec<u32>,
    w: i32,
    h: i32,
    ver: usize,
    sinal: String,
    montando: bool,
    conferido: u32,
}
static PAPEL_W: Mutex<PapelW> = Mutex::new(PapelW { px: Vec::new(), w: 0, h: 0, ver: 0, sinal: String::new(), montando: false, conferido: 0 });
fn papel_do_windows(key: &mut usize) -> Option<(RECT, Option<(i32, i32, Vec<u8>)>)> {
    let tela = unsafe {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), &mut mi).as_bool() {
            return None;
        }
        mi.rcMonitor
    };
    let (ww, hh) = (tela.right - tela.left, tela.bottom - tela.top);
    let agora = unsafe { comum::windows::Win32::System::SystemInformation::GetTickCount() };
    {
        let mut p = PAPEL_W.lock().unwrap();
        if (p.conferido == 0 || agora.wrapping_sub(p.conferido) > 3000) && !p.montando {
            p.conferido = agora | 1;
            p.montando = true;
            std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                }
                let wl = read_wall(); // Registro e disco: fora da interface
                let mut fa = WIN32_FILE_ATTRIBUTE_DATA::default();
                unsafe {
                    let _ = GetFileAttributesExW(pc(&wz(&wl.path)), GetFileExInfoStandard, &mut fa as *mut _ as *mut _);
                }
                let sinal = format!("{}|{}|{}|{}|{}|{ww}x{hh}", wl.path, wl.style, wl.tile as i32, fa.ftLastWriteTime.dwLowDateTime, wl.bg);
                let igual = PAPEL_W.lock().unwrap().sinal == sinal;
                let v = if igual { Vec::new() } else { build_wall_px(ww, hh, &wl).into_iter().map(|c| c | 0xFF00_0000).collect() };
                let mut p = PAPEL_W.lock().unwrap();
                if !v.is_empty() {
                    p.px = v;
                    (p.w, p.h) = (ww, hh);
                    p.ver += 1;
                    p.sinal = sinal;
                }
                p.montando = false;
                drop(p);
                unsafe { CoUninitialize() };
            });
        }
    }
    let p = PAPEL_W.lock().unwrap();
    if p.px.is_empty() {
        return None;
    }
    let k = 0x100_0000 + p.ver; // não colide com um HBITMAP da mesa
    if *key == k {
        return Some((tela, None));
    }
    *key = k;
    let bytes: Vec<u8> = p.px.iter().flat_map(|c| c.to_le_bytes()).collect();
    Some((tela, Some((p.w, p.h, bytes))))
}
/// mesa::Papel do C++: o papel de parede da tela principal (BGRA opaco). `key` diz qual já foi entregue: igual, só a
/// tela volta (sem os pixels)
pub fn papel(key: &mut usize) -> Option<(RECT, Option<(i32, i32, Vec<u8>)>)> {
    let Some(p) = primary() else { return papel_do_windows(key) };
    if p.wall.is_invalid() || p.wall_dc.is_invalid() {
        return papel_do_windows(key);
    }
    let tela = p.r;
    if *key == p.wall.0 as usize {
        return Some((tela, None));
    }
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(p.wall, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return None;
        }
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: bm.bmWidth, biHeight: -bm.bmHeight, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (bm.bmWidth * bm.bmHeight * 4) as usize];
        if GetDIBits(p.wall_dc, p.wall, 0, bm.bmHeight as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) <= 0 {
            return None;
        }
        for a in px.iter_mut().skip(3).step_by(4) {
            *a = 255; // o papel de parede é sempre opaco
        }
        *key = p.wall.0 as usize;
        Some((tela, Some((bm.bmWidth, bm.bmHeight, px))))
    }
}
