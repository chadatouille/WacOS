//! widgets.cpp: os widgets da mesa, como no macOS Sequoia: Relógio Mundial, Tempo, Relógio, Calendário e Nascer do Sol.
//! Ficam logo acima da área de trabalho (abaixo de todas as janelas), arrastáveis; posições em ajustes.txt.
//! Medidas da referência (Sequoia, 0,72 px por pt): pequeno 170 × 170 pt, médio 356 × 170 pt, 16 pt entre eles,
//! canto de 21 pt. Claro: as cores de cada widget (Tempo em degradê do céu, Calendário branco, Relógio Mundial preto,
//! Relógio em vidro). Escuro: todos em vidro desfocado da mesa, com texto e símbolos brancos.
//! O tempo vem do Open-Meteo (sem chave), a cada 15 min, para a cidade em ajustes.txt (padrão: a do fuso do Windows);
//! a última resposta fica em %APPDATA%\Shell\tempo.json para aparecer já ao ligar.
//! Modo foto: --painel=widgets (lê o tempo.json, não busca nada nem grava).
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Dwm::*;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime, GetTickCount64};
use comum::windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use comum::windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use comum::windows::Win32::System::Time::*;
use comum::windows::Win32::UI::Accessibility::*;
use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::{anim, apps, backdrop, liquid, log, mesa, shell, ui};

const SMALL: f32 = 170.0;
const MEDIUM: f32 = 356.0;
const LARGE: f32 = MEDIUM;
const GAP: f32 = 16.0;
const RADIUS_SEQ: f32 = 21.0;
const MARGIN: f32 = 16.0;
const WM_WX_READY: u32 = WM_APP + 60;
const WM_WG_FRAME: u32 = WM_APP + 61;
const WM_WG_DESK: u32 = WM_APP + 62;
const PI: f32 = std::f32::consts::PI;
const PITCH: f32 = SMALL + GAP;
const SPRING_RESPONSE: f32 = 0.40;
const SPRING_DAMPING: f32 = 0.86;

/// Tahoe: mais redondos
fn widget_radius() -> f32 {
    if liquid::on() {
        26.0
    } else {
        RADIUS_SEQ
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    World,
    Weather,
    Clock,
    Calendar,
    Sun,
    Battery,
}
struct Widget {
    kind: Kind,
    id: &'static str,
    name: &'static str,
    w: f32,
    h: f32,
    wnd: HWND,
    back: HWND,
    glass: bool,
    on: bool,
    /// casa na grade (rc: coluna da borda direita, contando da direita)
    rc: i32,
    row: i32,
    s: ui::GpuSurface,
}
impl Widget {
    fn new(kind: Kind, id: &'static str, name: &'static str, w: f32, h: f32) -> Self {
        Widget { kind, id, name, w, h, wnd: HWND::default(), back: HWND::default(), glass: false, on: true, rc: -1, row: -1, s: ui::GpuSurface::default() }
    }
}
struct Move {
    w: usize,
    from: POINT,
    to: POINT,
    t0: f64,
}
#[derive(Default)]
struct S {
    w: Vec<Widget>,
    /// dono invisível do menu de contexto (o menu precisa de um dono em primeiro plano)
    menu_owner: HWND,
    /// sombra da casa de destino ao arrastar
    ghost: HWND,
    /// janela que recebe os relógios e a chegada do tempo
    timer: HWND,
    dark: bool,
    placing: bool,
    last_minute: i32,
    drag: Option<usize>,
    drag_start: POINT,
    win_start: POINT,
    dragging: bool,
    moves: Vec<Move>,
    ghost_s: ui::Surface,
    gx: f64,
    gy: f64,
    last_frame: f64,
    ghost_to: POINT,
    target_rc: i32,
    target_row: i32,
    /// Tahoe "Estilo de ícones e widgets" Transparente ou Tingido: o widget vira vidro claro e tudo por cima fica branco
    vidro_widgets: bool,
    last_work: RECT,
    last_place: String,
    /// modo foto: escala e a área de trabalho imaginada
    foto_k: f32,
    foto_work: RECT,
}
static SS: Global<Option<S>> = Global::new(None);
fn s() -> &'static mut S {
    SS.get().get_or_insert_with(|| S { last_minute: -1, target_rc: -1, target_row: -1, ..Default::default() })
}
// ---------------------------------------------------------------- tempo (Open-Meteo)
#[derive(Clone, Copy, Default)]
struct Hour {
    t: f64,
    temp: f32,
    code: i32,
    day: bool,
}
#[derive(Clone)]
struct Weather {
    ok: bool,
    temp: f32,
    code: i32,
    day: bool,
    hi: f32,
    lo: f32,
    sunrise: [f64; 2],
    sunset: [f64; 2],
    utc_offset: i32,
    hours: Vec<Hour>,
}
impl Default for Weather {
    fn default() -> Self {
        Weather { ok: false, temp: 0.0, code: 0, day: true, hi: 0.0, lo: 0.0, sunrise: [0.0; 2], sunset: [0.0; 2], utc_offset: -3 * 3600, hours: Vec::new() }
    }
}
static WX: Mutex<Option<Weather>> = Mutex::new(None);
static FETCHING: AtomicBool = AtomicBool::new(false);
fn wx() -> Weather {
    WX.lock().unwrap().clone().unwrap_or_default()
}
/// cidade::Padrao: a do fuso do Windows (a mesma tabela do app Clima)
fn cidade_padrao() -> (String, String, String) {
    const T: [(&str, &str, &str, &str); 52] = [
        ("E. South America Standard Time", "Campinas", "-22.9056", "-47.0608"),
        ("SA Eastern Standard Time", "Fortaleza", "-3.7319", "-38.5267"),
        ("Bahia Standard Time", "Salvador", "-12.9777", "-38.5016"),
        ("Tocantins Standard Time", "Palmas", "-10.1844", "-48.3336"),
        ("SA Western Standard Time", "Manaus", "-3.1190", "-60.0217"),
        ("Central Brazilian Standard Time", "Cuiabá", "-15.6014", "-56.0979"),
        ("Argentina Standard Time", "Buenos Aires", "-34.6037", "-58.3816"),
        ("Pacific SA Standard Time", "Santiago", "-33.4489", "-70.6693"),
        ("SA Pacific Standard Time", "Bogotá", "4.7110", "-74.0721"),
        ("Venezuela Standard Time", "Caracas", "10.4806", "-66.9036"),
        ("Central Standard Time (Mexico)", "Ciudad de México", "19.4326", "-99.1332"),
        ("Eastern Standard Time", "New York", "40.7128", "-74.0060"),
        ("Central Standard Time", "Chicago", "41.8781", "-87.6298"),
        ("Mountain Standard Time", "Denver", "39.7392", "-104.9903"),
        ("US Mountain Standard Time", "Phoenix", "33.4484", "-112.0740"),
        ("Pacific Standard Time", "Los Angeles", "34.0522", "-118.2437"),
        ("Alaskan Standard Time", "Anchorage", "61.2181", "-149.9003"),
        ("Hawaiian Standard Time", "Honolulu", "21.3069", "-157.8583"),
        ("Atlantic Standard Time", "Halifax", "44.6488", "-63.5752"),
        ("GMT Standard Time", "London", "51.5072", "-0.1276"),
        ("Greenwich Standard Time", "Reykjavík", "64.1466", "-21.9426"),
        ("W. Europe Standard Time", "Berlin", "52.5200", "13.4050"),
        ("Romance Standard Time", "Paris", "48.8566", "2.3522"),
        ("Central Europe Standard Time", "Budapest", "47.4979", "19.0402"),
        ("Central European Standard Time", "Warszawa", "52.2297", "21.0122"),
        ("GTB Standard Time", "Athens", "37.9838", "23.7275"),
        ("FLE Standard Time", "Kyiv", "50.4501", "30.5234"),
        ("E. Europe Standard Time", "Chișinău", "47.0105", "28.8638"),
        ("Turkey Standard Time", "İstanbul", "41.0082", "28.9784"),
        ("Russian Standard Time", "Moscow", "55.7558", "37.6173"),
        ("Israel Standard Time", "Jerusalem", "31.7683", "35.2137"),
        ("Egypt Standard Time", "Cairo", "30.0444", "31.2357"),
        ("South Africa Standard Time", "Johannesburg", "-26.2041", "28.0473"),
        ("W. Central Africa Standard Time", "Lagos", "6.5244", "3.3792"),
        ("E. Africa Standard Time", "Nairobi", "-1.2921", "36.8219"),
        ("Arab Standard Time", "Riyadh", "24.7136", "46.6753"),
        ("Arabian Standard Time", "Dubai", "25.2048", "55.2708"),
        ("Iran Standard Time", "Tehran", "35.6892", "51.3890"),
        ("Pakistan Standard Time", "Karachi", "24.8607", "67.0011"),
        ("India Standard Time", "Mumbai", "19.0760", "72.8777"),
        ("Bangladesh Standard Time", "Dhaka", "23.8103", "90.4125"),
        ("SE Asia Standard Time", "Bangkok", "13.7563", "100.5018"),
        ("Singapore Standard Time", "Singapore", "1.3521", "103.8198"),
        ("China Standard Time", "Beijing", "39.9042", "116.4074"),
        ("Taipei Standard Time", "Taipei", "25.0330", "121.5654"),
        ("Korea Standard Time", "Seoul", "37.5665", "126.9780"),
        ("Tokyo Standard Time", "Tokyo", "35.6762", "139.6503"),
        ("W. Australia Standard Time", "Perth", "-31.9505", "115.8605"),
        ("AUS Eastern Standard Time", "Sydney", "-33.8688", "151.2093"),
        ("E. Australia Standard Time", "Brisbane", "-27.4698", "153.0251"),
        ("New Zealand Standard Time", "Auckland", "-36.8485", "174.7633"),
        ("UTC", "London", "51.5072", "-0.1276"),
    ];
    let mut d = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let r = unsafe { GetDynamicTimeZoneInformation(&mut d) };
    if r != u32::MAX {
        let k = from_w(&d.TimeZoneKeyName);
        if let Some(t) = T.iter().find(|t| t.0 == k) {
            return (t.1.into(), t.2.into(), t.3.into());
        }
    }
    ("London".into(), "51.5072".into(), "-0.1276".into())
}
/// sem cidade: a do fuso do Windows
fn city() -> String {
    shell::setting("tempoCidade", &cidade_padrao().0)
}
/// Para a Siri (issue #38: ela não sabia nada do PC): o tempo de agora em uma frase, em inglês (o modelo responde no
/// idioma da pergunta), pela condição do código WMO do Open-Meteo; "" se ainda não chegou
/// a temperatura na unidade escolhida (Ajustes > Barra de menus > Temperatura; issues #247 e #264)
fn unidade_f() -> bool {
    comum::temperatura::fahrenheit(&shell::setting("temperatura", "auto"))
}
fn tf_(c: f32) -> f32 {
    comum::temperatura::mostra(c, unidade_f())
}
/// o tempo agora para o Início do painel da Ilha (temperatura na unidade escolhida, código WMO, dia, máxima, mínima);
/// None se o tempo ainda não chegou
pub fn clima_agora() -> Option<(f32, i32, bool, f32, f32, String)> {
    let w = wx();
    w.ok.then(|| (tf_(w.temp), w.code, w.day, tf_(w.hi), tf_(w.lo), city()))
}
/// modo foto da Ilha: um tempo de exemplo (nada é buscado nem gravado)
pub fn clima_exemplo(code: i32, dia: bool) {
    *WX.lock().unwrap() = Some(Weather { ok: true, temp: 23.0, code, day: dia, hi: 27.0, lo: 18.0, ..Default::default() });
}
pub fn resumo_tempo() -> String {
    let w = wx();
    if !w.ok {
        return String::new();
    }
    let c = w.code;
    let cond = if c == 0 {
        "clear sky"
    } else if c <= 2 {
        "partly cloudy"
    } else if c == 3 {
        "overcast"
    } else if c <= 48 {
        "fog"
    } else if c <= 57 {
        "drizzle"
    } else if c <= 67 {
        "rain"
    } else if c <= 77 {
        "snow"
    } else if c <= 82 {
        "rain showers"
    } else if c <= 86 {
        "snow showers"
    } else {
        "thunderstorm"
    };
    let u = if unidade_f() { "°F" } else { "°C" };
    format!("Weather now in {}: {:.0}{u}, {cond}; today's high {:.0}{u}, low {:.0}{u}.", city(), tf_(w.temp), tf_(w.hi), tf_(w.lo))
}
fn section(j: &str, key: &str) -> String {
    let Some(p) = j.find(&format!("\"{key}\":{{")) else { return String::new() };
    let Some(p) = j[p..].find('{').map(|x| x + p) else { return String::new() };
    let mut depth = 0;
    for (i, c) in j[p..].char_indices() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return j[p..p + i + 1].to_string();
            }
        }
    }
    String::new()
}
fn parse_num(s: &str) -> (f64, usize) {
    let e = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E')).unwrap_or(s.len());
    (s[..e].parse().unwrap_or(f64::NAN), e)
}
fn number(s: &str, key: &str) -> f64 {
    let Some(p) = s.find(&format!("\"{key}\":")) else { return f64::NAN };
    let r = s[p + key.len() + 3..].trim_start();
    if r.starts_with("null") {
        return f64::NAN;
    }
    parse_num(r).0
}
fn array(s: &str, key: &str) -> Vec<f64> {
    let mut v = Vec::new();
    let Some(p) = s.find(&format!("\"{key}\":[")) else { return v };
    let mut r = &s[s[p..].find('[').unwrap() + p + 1..];
    loop {
        r = r.trim_start_matches([' ', ',']);
        if r.is_empty() || r.starts_with(']') {
            break;
        }
        if let Some(x) = r.strip_prefix("null") {
            v.push(f64::NAN);
            r = x;
            continue;
        }
        let (n, e) = parse_num(r);
        if e == 0 {
            break;
        }
        v.push(n);
        r = &r[e..];
    }
    v
}
fn parse(j: &str) -> Option<Weather> {
    let (cur, hr, dl) = (section(j, "current"), section(j, "hourly"), section(j, "daily"));
    if cur.is_empty() || hr.is_empty() || dl.is_empty() {
        return None;
    }
    let mut w = Weather::default();
    let off = number(j, "utc_offset_seconds");
    if !off.is_nan() {
        w.utc_offset = off as i32;
    }
    w.temp = number(&cur, "temperature_2m") as f32;
    w.code = number(&cur, "weather_code") as i32;
    w.day = number(&cur, "is_day") > 0.5;
    let (t, tp, c, d) = (array(&hr, "time"), array(&hr, "temperature_2m"), array(&hr, "weather_code"), array(&hr, "is_day"));
    for i in 0..t.len().min(tp.len()).min(c.len()).min(d.len()) {
        w.hours.push(Hour { t: t[i], temp: tp[i] as f32, code: c[i] as i32, day: d[i] > 0.5 });
    }
    let (mx, mn, sr, ss) = (array(&dl, "temperature_2m_max"), array(&dl, "temperature_2m_min"), array(&dl, "sunrise"), array(&dl, "sunset"));
    if mx.is_empty() || mn.is_empty() || sr.len() < 2 || ss.len() < 2 || w.temp.is_nan() {
        return None;
    }
    w.hi = mx[0] as f32;
    w.lo = mn[0] as f32;
    for i in 0..2 {
        w.sunrise[i] = sr[i];
        w.sunset[i] = ss[i];
    }
    w.ok = true;
    Some(w)
}
fn cache_path() -> String {
    format!("{}\\Shell\\tempo.json", std::env::var("APPDATA").unwrap_or_default())
}
fn fetch() {
    if FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let (_, dlat, dlon) = cidade_padrao();
    let (lat, lon) = (shell::setting("tempoLat", &dlat), shell::setting("tempoLon", &dlon));
    let timer = s().timer.0 as isize;
    std::thread::spawn(move || {
        let path = format!("/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day&hourly=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min,sunrise,sunset&timezone=auto&forecast_days=3&timeformat=unixtime");
        let body = comum::rede::get("api.open-meteo.com", &path, "ShellProprio/1.0", 256 * 1024).unwrap_or_default();
        let txt = String::from_utf8_lossy(&body).to_string();
        match parse(&txt) {
            Some(w) => {
                log!("widgets: tempo atualizado ({:.1}°, código {})", w.temp, w.code);
                *WX.lock().unwrap() = Some(w);
                let _ = std::fs::write(cache_path(), &body);
                unsafe {
                    let _ = PostMessageW(HWND(timer as *mut _), WM_WX_READY, WPARAM(0), LPARAM(0));
                }
            }
            None => log!("widgets: não deu para buscar o tempo ({} bytes)", body.len()),
        }
        FETCHING.store(false, Ordering::SeqCst);
    });
}
fn load_cache() {
    if let Ok(b) = std::fs::read(cache_path()) {
        if let Some(w) = parse(&String::from_utf8_lossy(&b)) {
            *WX.lock().unwrap() = Some(w);
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Sun,
    Moon,
    Partly,
    PartlyNight,
    Cloud,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}
fn icon_of(code: i32, day: bool) -> Icon {
    match code {
        0 => {
            if day {
                Icon::Sun
            } else {
                Icon::Moon
            }
        }
        1 | 2 => {
            if day {
                Icon::Partly
            } else {
                Icon::PartlyNight
            }
        }
        3 => Icon::Cloud,
        45 | 48 => Icon::Fog,
        51..=57 => Icon::Drizzle,
        61..=67 | 80..=82 => Icon::Rain,
        71..=77 | 85 | 86 => Icon::Snow,
        c if c >= 95 => Icon::Thunder,
        _ => Icon::Cloud,
    }
}
fn condition_of(code: i32, day: bool) -> String {
    tr(match code {
        0 => {
            if day {
                "Ensolarado"
            } else {
                "Céu Limpo"
            }
        }
        1 => {
            if day {
                "Predom. Ensolarado"
            } else {
                "Predom. Limpo"
            }
        }
        2 => "Parcialmente Nublado",
        3 => "Nublado",
        45 | 48 => "Neblina",
        51..=57 => "Garoa",
        65 | 82 => "Chuva Forte",
        66 | 67 => "Chuva Congelada",
        61..=63 | 80 | 81 => "Chuva",
        71..=77 | 85 | 86 => "Neve",
        c if c >= 95 => "Tempestades",
        _ => "Nublado",
    })
}
/// hora local da cidade do tempo, a partir de um instante unix
fn local_minute_of_day(t: f64, off: i32) -> i32 {
    let s = (t as i64 + off as i64).rem_euclid(86400);
    (s / 60) as i32
}
fn hour_min(t: f64, off: i32) -> String {
    let m = local_minute_of_day(t, off);
    format!("{:02}:{:02}", m / 60, m % 60)
}
fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
// ---------------------------------------------------------------- desenho
fn c(r: f32, g: f32, b: f32, a: f32) -> Cor {
    col(r, g, b, a)
}
const WHITE: Cor = Cor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
const ORANGE: Cor = Cor { r: 1.0, g: 0.584, b: 0.0, a: 1.0 };
const RED: Cor = Cor { r: 1.0, g: 0.231, b: 0.188, a: 1.0 };

type Dc = ID2D1DeviceContext;
type Br = ID2D1SolidColorBrush;

#[allow(clippy::too_many_arguments)]
unsafe fn txt(dc: &Dc, br: &Br, s_: &str, size: f32, wgt: DWRITE_FONT_WEIGHT, al: DWRITE_TEXT_ALIGNMENT, r: RectF, cl: Cor, display: bool) {
    let fam = if display { "SF Pro Display".to_string() } else { ui::family() };
    let Some(tf) = cjk::format(ui::dw(), &fam, wgt, DWRITE_FONT_STYLE_NORMAL, size, "pt-br") else { return };
    let _ = tf.SetTextAlignment(al);
    let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = tf.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    br.SetColor(&cl);
    dc.DrawText(&w(s_), &tf, &r, br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
}
fn width(s_: &str, size: f32, wgt: DWRITE_FONT_WEIGHT) -> f32 {
    cjk::format(ui::dw(), &ui::family(), wgt, DWRITE_FONT_STYLE_NORMAL, size, "pt-br").map(|tf| ui::text_width(&tf, s_)).unwrap_or(0.0)
}
fn round_caps() -> Option<ID2D1StrokeStyle> {
    unsafe { ui::d2d().CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, ..Default::default() }, None).ok() }
}
fn combine(a: Option<ID2D1Geometry>, b: Option<ID2D1Geometry>, mode: D2D1_COMBINE_MODE) -> Option<ID2D1Geometry> {
    let (a, b) = (a?, b?);
    unsafe {
        let p = ui::d2d().CreatePathGeometry().ok()?;
        let sk = p.Open().ok()?;
        let _ = a.CombineWithGeometry(&b, mode, None, 0.25, &sk);
        let _ = sk.Close();
        p.cast().ok()
    }
}
fn circle(x: f32, y: f32, r: f32) -> Option<ID2D1Geometry> {
    unsafe { ui::d2d().CreateEllipseGeometry(&ell(pt(x, y), r, r)).ok().and_then(|e| e.cast().ok()) }
}
/// nuvem do SF Symbols: três bolhas sobre uma base arredondada (s = tamanho do símbolo)
fn cloud(cx: f32, cy: f32, s_: f32) -> Option<ID2D1Geometry> {
    let base: Option<ID2D1Geometry> = unsafe { ui::d2d().CreateRoundedRectangleGeometry(&rr(rf(cx - 0.40 * s_, cy + 0.02 * s_, cx + 0.44 * s_, cy + 0.25 * s_), 0.115 * s_, 0.115 * s_)).ok().and_then(|g| g.cast().ok()) };
    let g = combine(circle(cx - 0.19 * s_, cy + 0.05 * s_, 0.20 * s_), circle(cx + 0.04 * s_, cy - 0.06 * s_, 0.27 * s_), D2D1_COMBINE_MODE_UNION);
    let g = combine(g, circle(cx + 0.26 * s_, cy + 0.08 * s_, 0.17 * s_), D2D1_COMBINE_MODE_UNION);
    combine(g, base, D2D1_COMBINE_MODE_UNION)
}
fn moon(cx: f32, cy: f32, s_: f32) -> Option<ID2D1Geometry> {
    combine(circle(cx, cy, 0.32 * s_), circle(cx + 0.19 * s_, cy - 0.13 * s_, 0.27 * s_), D2D1_COMBINE_MODE_EXCLUDE)
}
unsafe fn sun(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, cx: f32, cy: f32, s_: f32, cl: Cor) {
    br.SetColor(&cl);
    dc.FillEllipse(&ell(pt(cx, cy), 0.2 * s_, 0.2 * s_), br);
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let (dx, dy) = (a.sin(), -a.cos());
        dc.DrawLine(pt(cx + dx * 0.31 * s_, cy + dy * 0.31 * s_), pt(cx + dx * 0.44 * s_, cy + dy * 0.44 * s_), br, 0.075 * s_, st);
    }
}
unsafe fn poly(pts: &[Ponto]) -> Option<ID2D1PathGeometry> {
    let p = ui::d2d().CreatePathGeometry().ok()?;
    let sk = p.Open().ok()?;
    sk.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
    sk.AddLines(&pts[1..]);
    sk.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sk.Close();
    Some(p)
}
/// símbolos do tempo no estilo multicolorido do SF Symbols (mono: tudo branco, para o vidro do modo escuro)
unsafe fn draw_icon(dc: &Dc, br: &Br, ic: Icon, cx: f32, cy: f32, s_: f32, mono: bool) {
    let st = round_caps();
    let st = st.as_ref();
    let yellow = if mono { WHITE } else { c(1.0, 0.84, 0.04, 1.0) };
    let drop = if mono { WHITE } else { c(0.39, 0.78, 1.0, 1.0) };
    let fill = |g: Option<ID2D1Geometry>, cl: Cor| {
        if let Some(g) = g {
            br.SetColor(&cl);
            dc.FillGeometry(&g, br, None);
        }
    };
    let ccy = cy - 0.12 * s_; // nuvem mais alta quando tem algo caindo embaixo
    match ic {
        Icon::Sun => sun(dc, br, st, cx, cy, s_, yellow),
        Icon::Moon => fill(moon(cx, cy, s_), WHITE),
        Icon::Partly => {
            sun(dc, br, st, cx - 0.14 * s_, cy - 0.14 * s_, 0.78 * s_, yellow);
            fill(cloud(cx + 0.08 * s_, cy + 0.06 * s_, 0.82 * s_), WHITE);
        }
        Icon::PartlyNight => {
            fill(moon(cx - 0.14 * s_, cy - 0.16 * s_, 0.72 * s_), WHITE);
            fill(cloud(cx + 0.08 * s_, cy + 0.06 * s_, 0.82 * s_), WHITE);
        }
        Icon::Cloud => fill(cloud(cx, cy, s_), WHITE),
        Icon::Fog => {
            fill(cloud(cx, cy - 0.1 * s_, 0.88 * s_), WHITE);
            br.SetColor(&c(1.0, 1.0, 1.0, if mono { 1.0 } else { 0.85 }));
            dc.DrawLine(pt(cx - 0.36 * s_, cy + 0.28 * s_), pt(cx + 0.36 * s_, cy + 0.28 * s_), br, 0.07 * s_, st);
            dc.DrawLine(pt(cx - 0.26 * s_, cy + 0.40 * s_), pt(cx + 0.30 * s_, cy + 0.40 * s_), br, 0.07 * s_, st);
        }
        Icon::Drizzle | Icon::Rain | Icon::Snow | Icon::Thunder => {
            fill(cloud(cx, ccy, 0.92 * s_), WHITE);
            br.SetColor(&if ic == Icon::Snow { WHITE } else { drop });
            if ic == Icon::Thunder {
                let pts = [pt(cx + 0.02 * s_, cy + 0.12 * s_), pt(cx - 0.12 * s_, cy + 0.33 * s_), pt(cx - 0.01 * s_, cy + 0.33 * s_), pt(cx - 0.06 * s_, cy + 0.50 * s_), pt(cx + 0.12 * s_, cy + 0.26 * s_), pt(cx + 0.01 * s_, cy + 0.26 * s_)];
                if let Some(p) = poly(&pts) {
                    br.SetColor(&yellow);
                    dc.FillGeometry(&p, br, None);
                }
                return;
            }
            for i in -1..=1 {
                let (x, y) = (cx + i as f32 * 0.19 * s_, cy + 0.22 * s_);
                match ic {
                    Icon::Rain => dc.DrawLine(pt(x + 0.04 * s_, y), pt(x - 0.04 * s_, y + 0.2 * s_), br, 0.075 * s_, st),
                    Icon::Drizzle => {
                        dc.FillEllipse(&ell(pt(x, y + 0.06 * s_), 0.045 * s_, 0.045 * s_), br);
                        dc.FillEllipse(&ell(pt(x - 0.04 * s_, y + 0.2 * s_), 0.045 * s_, 0.045 * s_), br);
                    }
                    _ => dc.FillEllipse(&ell(pt(x, y + 0.12 * s_ + if i == 0 { 0.06 * s_ } else { 0.0 }), 0.06 * s_, 0.06 * s_), br),
                }
            }
        }
    }
}
unsafe fn gradient(dc: &Dc, y0: f32, y1: f32, a: Cor, b: Cor) -> Option<ID2D1LinearGradientBrush> {
    let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: a }, D2D1_GRADIENT_STOP { position: 1.0, color: b }];
    let rt: ID2D1RenderTarget = dc.cast().ok()?;
    let sc = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
    dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(0.0, y0), endPoint: pt(0.0, y1) }, None, &sc).ok()
}
/// céu do app Tempo: azul de dia, noite escura, cinza com nuvem ou chuva
unsafe fn sky(dc: &Dc, w_: f32, h: f32, code: i32, day: bool) {
    let rain = code >= 51;
    let cloudy = code == 3 || code == 45 || code == 48;
    let (a, b) = if day {
        if rain {
            (c(0.29, 0.35, 0.43, 1.0), c(0.45, 0.51, 0.59, 1.0))
        } else if cloudy {
            (c(0.40, 0.49, 0.60, 1.0), c(0.58, 0.66, 0.75, 1.0))
        } else {
            (c(0.16, 0.40, 0.74, 1.0), c(0.36, 0.60, 0.88, 1.0))
        }
    } else if rain || cloudy {
        (c(0.12, 0.14, 0.19, 1.0), c(0.24, 0.27, 0.33, 1.0))
    } else {
        (c(0.03, 0.06, 0.16, 1.0), c(0.12, 0.19, 0.35, 1.0))
    };
    if let Some(lb) = gradient(dc, 0.0, h, a, b) {
        dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, w_, h), widget_radius(), widget_radius()), &lb);
    }
}
/// mostrador analógico (relógio e relógio mundial)
#[allow(clippy::too_many_arguments)]
unsafe fn face(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, cx: f32, cy: f32, r: f32, mut fc: Cor, mut ink: Cor, num_size: f32, ticks: bool, t: &SYSTEMTIME) {
    if s().vidro_widgets {
        fc = c(1.0, 1.0, 1.0, 0.14);
        ink = WHITE;
    }
    br.SetColor(&fc);
    dc.FillEllipse(&ell(pt(cx, cy), r, r), br);
    if ticks {
        let mut tc = ink;
        tc.a *= 0.35;
        br.SetColor(&tc);
        for i in 0..60 {
            if i % 5 == 0 {
                continue;
            }
            let a = i as f32 * PI / 30.0;
            let (dx, dy) = (a.sin(), -a.cos());
            dc.DrawLine(pt(cx + dx * r * 0.93, cy + dy * r * 0.93), pt(cx + dx * r * 0.97, cy + dy * r * 0.97), br, (r * 0.012).max(0.8), None);
        }
    }
    let nr = r * if ticks { 0.79 } else { 0.74 };
    for i in 1..=12 {
        let a = i as f32 * PI / 6.0;
        let (x, y) = (cx + a.sin() * nr, cy - a.cos() * nr);
        txt(dc, br, &i.to_string(), num_size, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(x - num_size, y - num_size * 0.75, x + num_size, y + num_size * 0.75), ink, false);
    }
    let sec = t.wSecond as f32 + t.wMilliseconds as f32 / 1000.0;
    let mn = t.wMinute as f32 + sec / 60.0;
    let hr = (t.wHour % 12) as f32 + mn / 60.0;
    let hand = |frac: f32, from: f32, to: f32, width: f32| {
        let a = frac * 2.0 * PI;
        let (dx, dy) = (a.sin(), -a.cos());
        dc.DrawLine(pt(cx + dx * from, cy + dy * from), pt(cx + dx * to, cy + dy * to), br, width, st);
    };
    br.SetColor(&ink);
    hand(hr / 12.0, 0.0, r * 0.14, (r * 0.028).max(1.2));
    hand(hr / 12.0, r * 0.14, r * 0.50, r * 0.075);
    hand(mn / 60.0, 0.0, r * 0.14, (r * 0.028).max(1.2));
    hand(mn / 60.0, r * 0.14, r * 0.84, r * 0.075);
    dc.FillEllipse(&ell(pt(cx, cy), r * 0.06, r * 0.06), br);
    br.SetColor(&ORANGE);
    hand(sec / 60.0, -r * 0.16, r * 0.90, (r * 0.018).max(1.0));
    dc.FillEllipse(&ell(pt(cx, cy), r * 0.045, r * 0.045), br);
    br.SetColor(&fc);
    dc.FillEllipse(&ell(pt(cx, cy), r * 0.017, r * 0.017), br);
}
// ---------------------------------------------------------------- relógio mundial
/// widget.relogio.digital / widget.mundial.digital = 1: números no lugar dos ponteiros (menu do widget > Digital)
fn digital(id: &str) -> bool {
    shell::setting(&format!("widget.{id}.digital"), "0") == "1"
}
/// cidades que o menu do Relógio Mundial oferece, por região (nome em português, traduzido por tr; fuso do Windows)
const REGIOES: [(&str, &[(&str, &str)]); 4] = [
    ("Américas", &[("Anchorage", "Alaskan Standard Time"), ("Bogotá", "SA Pacific Standard Time"), ("Buenos Aires", "Argentina Standard Time"), ("Chicago", "Central Standard Time"), ("Cidade do México", "Central Standard Time (Mexico)"), ("Cupertino", "Pacific Standard Time"), ("Denver", "Mountain Standard Time"), ("Honolulu", "Hawaiian Standard Time"), ("Lima", "SA Pacific Standard Time"), ("Los Angeles", "Pacific Standard Time"), ("Montreal", "Eastern Standard Time"), ("Nova York", "Eastern Standard Time"), ("Santiago", "Pacific SA Standard Time"), ("São Paulo", "E. South America Standard Time"), ("Toronto", "Eastern Standard Time"), ("Vancouver", "Pacific Standard Time")]),
    ("Europa", &[("Amsterdã", "W. Europe Standard Time"), ("Atenas", "GTB Standard Time"), ("Berlim", "W. Europe Standard Time"), ("Bruxelas", "Romance Standard Time"), ("Genebra", "W. Europe Standard Time"), ("Istambul", "Turkey Standard Time"), ("Kiev", "FLE Standard Time"), ("Lisboa", "GMT Standard Time"), ("Londres", "GMT Standard Time"), ("Madri", "Romance Standard Time"), ("Moscou", "Russian Standard Time"), ("Paris", "Romance Standard Time"), ("Reykjavík", "Greenwich Standard Time"), ("Roma", "W. Europe Standard Time"), ("Varsóvia", "Central European Standard Time")]),
    ("África e Oriente Médio", &[("Abidjan", "Greenwich Standard Time"), ("Argel", "W. Central Africa Standard Time"), ("Cairo", "Egypt Standard Time"), ("Casablanca", "Morocco Standard Time"), ("Dakar", "Greenwich Standard Time"), ("Dubai", "Arabian Standard Time"), ("Joanesburgo", "South Africa Standard Time"), ("Lagos", "W. Central Africa Standard Time"), ("Nairóbi", "E. Africa Standard Time"), ("Riad", "Arab Standard Time"), ("Tel Aviv", "Israel Standard Time"), ("Teerã", "Iran Standard Time"), ("Tunes", "W. Central Africa Standard Time")]),
    ("Ásia e Oceania", &[("Auckland", "New Zealand Standard Time"), ("Bangcoc", "SE Asia Standard Time"), ("Carachi", "Pakistan Standard Time"), ("Hong Kong", "China Standard Time"), ("Jacarta", "SE Asia Standard Time"), ("Manila", "Singapore Standard Time"), ("Mumbai", "India Standard Time"), ("Nova Délhi", "India Standard Time"), ("Pequim", "China Standard Time"), ("Perth", "W. Australia Standard Time"), ("Seul", "Korea Standard Time"), ("Singapura", "Singapore Standard Time"), ("Sydney", "AUS Eastern Standard Time"), ("Tóquio", "Tokyo Standard Time"), ("Xangai", "China Standard Time")]),
];
struct CityTz {
    name: String,
    tz: String,
}
fn cities() -> Vec<CityTz> {
    // ajustes.txt: relogioCidades=Cupertino|Pacific Standard Time;Tóquio|Tokyo Standard Time;...
    let s_ = shell::setting("relogioCidades", "Cupertino|Pacific Standard Time;Tóquio|Tokyo Standard Time;Sydney|AUS Eastern Standard Time;Paris|Romance Standard Time");
    s_.split(';').filter_map(|it| it.split_once('|').map(|(n, t)| CityTz { name: n.into(), tz: t.into() })).take(4).collect()
}
static TZ_CACHE: Mutex<Vec<(String, DYNAMIC_TIME_ZONE_INFORMATION)>> = Mutex::new(Vec::new());
fn time_in(key: &str, utc: &SYSTEMTIME) -> Option<SYSTEMTIME> {
    let mut cache = TZ_CACHE.lock().unwrap();
    let d = match cache.iter().find(|x| x.0 == key) {
        Some(x) => x.1,
        None => {
            let mut found = None;
            let mut i = 0u32;
            loop {
                let mut d = DYNAMIC_TIME_ZONE_INFORMATION::default();
                if unsafe { EnumDynamicTimeZoneInformation(i, &mut d) } != 0 {
                    break;
                }
                if from_w(&d.TimeZoneKeyName).eq_ignore_ascii_case(key) {
                    found = Some(d);
                    break;
                }
                i += 1;
            }
            let d = found?;
            cache.push((key.to_string(), d));
            d
        }
    };
    let mut out = SYSTEMTIME::default();
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&d), utc, &mut out) }.ok().map(|_| out)
}
fn minutes(t: &SYSTEMTIME) -> i64 {
    let mut f = FILETIME::default();
    unsafe {
        let _ = SystemTimeToFileTime(t, &mut f);
    }
    ((((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) / 600_000_000) as i64
}
/// uma cidade: o mostrador, o nome e, embaixo, "Hoje"/"Amanhã" e a diferença de horas (numa linha só se `junto`)
#[allow(clippy::too_many_arguments)]
unsafe fn world_one(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, cy_: &CityTz, utc: &SYSTEMTIME, local: &SYSTEMTIME, cx: f32, cy: f32, r: f32, colw: f32, dark: bool, junto: bool) {
    let Some(mut t) = time_in(&cy_.tz, utc) else { return };
    t.wMilliseconds = local.wMilliseconds;
    let night = t.wHour < 6 || t.wHour >= 18;
    let (fc, ink) = if dark {
        (if night { c(0.0, 0.0, 0.0, 0.30) } else { c(1.0, 1.0, 1.0, 0.88) }, if night { WHITE } else { c(0.0, 0.0, 0.0, 1.0) })
    } else {
        (if night { c(0.23, 0.23, 0.24, 1.0) } else { WHITE }, if night { WHITE } else { c(0.0, 0.0, 0.0, 1.0) })
    };
    if digital("mundial") {
        // a hora em números, num cartão claro de dia e escuro à noite
        let (hw, hh) = (r * 0.98, r * 0.62);
        br.SetColor(&fc);
        dc.FillRoundedRectangle(&rr(rf(cx - hw, cy - hh, cx + hw, cy + hh), r * 0.22, r * 0.22), br);
        txt(dc, br, &format!("{}:{:02}", t.wHour, t.wMinute), r * 0.62, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - hw, cy - hh, cx + hw, cy + hh), ink, true);
    } else {
        face(dc, br, st, cx, cy, r, fc, ink, r * 0.26, false, &t);
    }
    let y = cy + r + 6.0;
    txt(dc, br, &tr(&cy_.name), 12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - colw / 2.0, y, cx + colw / 2.0, y + 18.0), WHITE, false);
    let diff = minutes(&t) - minutes(local);
    let k = |x: &SYSTEMTIME| x.wYear as i32 * 10000 + x.wMonth as i32 * 100 + x.wDay as i32;
    let day_diff = (k(&t) > k(local)) as i32 - (k(&t) < k(local)) as i32;
    let sub = c(1.0, 1.0, 1.0, 0.55);
    let dia = tr(if day_diff > 0 {
        "Amanhã"
    } else if day_diff < 0 {
        "Ontem"
    } else {
        "Hoje"
    });
    let ad = diff.abs();
    let sinal = if diff < 0 { "−" } else { "+" };
    let b = if ad % 60 != 0 { format!("{sinal}{}:{:02} H", ad / 60, ad % 60) } else { format!("{sinal}{} H", ad / 60) };
    if junto {
        txt(dc, br, &format!("{dia}, {b}"), 10.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - colw / 2.0, y + 18.0, cx + colw / 2.0, y + 33.0), sub, false);
    } else {
        txt(dc, br, &dia, 10.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - colw / 2.0, y + 18.0, cx + colw / 2.0, y + 33.0), sub, false);
        txt(dc, br, &b, 10.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - colw / 2.0, y + 32.0, cx + colw / 2.0, y + 47.0), sub, false);
    }
}
/// pequeno: a primeira cidade grande; médio: as quatro numa fileira; grande: as quatro em 2 × 2
unsafe fn paint_world(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, w_: f32, h: f32, dark: bool) {
    if !dark {
        br.SetColor(&c(0.11, 0.11, 0.118, 1.0));
        dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, w_, h), widget_radius(), widget_radius()), br);
    }
    let (utc, local) = (GetSystemTime(), GetLocalTime());
    let cs = cities();
    if cs.is_empty() {
        return;
    }
    if w_ < SMALL + 1.0 {
        world_one(dc, br, st, &cs[0], &utc, &local, w_ / 2.0, 64.0, 46.0, w_, dark, true);
        return;
    }
    if h > SMALL + 1.0 {
        for (i, cz) in cs.iter().enumerate().take(4) {
            let (cx, cy) = (w_ / 4.0 + (i % 2) as f32 * w_ / 2.0, 72.0 + (i / 2) as f32 * (h / 2.0));
            world_one(dc, br, st, cz, &utc, &local, cx, cy, 50.0, w_ / 2.0, dark, true);
        }
        return;
    }
    let colw = w_ / 4.0;
    for (i, cz) in cs.iter().enumerate() {
        world_one(dc, br, st, cz, &utc, &local, colw * (i as f32 + 0.5), 60.0, 33.0, colw, dark, false);
    }
}
// ---------------------------------------------------------------- tempo
unsafe fn paint_weather(dc: &Dc, br: &Br, w_: f32, h: f32, dark: bool) {
    let wx = wx();
    if !dark {
        sky(dc, w_, h, if wx.ok { wx.code } else { 0 }, if wx.ok { wx.day } else { true });
    }
    let city = city();
    let deg = |v: f32| format!("{}°", tf_(v).round() as i64);
    let temp = if wx.ok { deg(wx.temp) } else { "--°".to_string() };
    let maxmin = || tr("Máx.: %ld° Mín.: %ld°").replacen("%ld", &(tf_(wx.hi).round() as i64).to_string(), 1).replacen("%ld", &(tf_(wx.lo).round() as i64).to_string(), 1);
    if w_ < SMALL + 1.0 {
        // pequeno: a cidade, a temperatura grande e, embaixo, o ícone, a condição e a máxima/mínima
        dc.PushAxisAlignedClip(&rf(0.0, 0.0, w_ - 12.0, h), D2D1_ANTIALIAS_MODE_ALIASED);
        txt(dc, br, &city, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(16.0, 12.0, 400.0, 30.0), WHITE, false);
        dc.PopAxisAlignedClip();
        txt(dc, br, &temp, 40.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, rf(13.0, 30.0, w_, 80.0), WHITE, true);
        if !wx.ok {
            return;
        }
        draw_icon(dc, br, icon_of(wx.code, wx.day), 27.0, 104.0, 18.0, dark);
        txt(dc, br, &condition_of(wx.code, wx.day), 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(16.0, 118.0, w_ - 10.0, 136.0), WHITE, false);
        txt(dc, br, &maxmin(), 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(16.0, 136.0, w_ - 10.0, 154.0), WHITE, false);
        return;
    }
    txt(dc, br, &city, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(17.0, 12.0, 250.0, 32.0), WHITE, false);
    {
        // seta de localização (location.fill)
        let (x, y) = (17.0 + width(&city, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD) + 5.0, 22.0);
        if let Some(p) = poly(&[pt(x + 9.0, y - 5.0), pt(x + 5.0, y + 5.0), pt(x + 4.0, y + 1.0), pt(x, y)]) {
            br.SetColor(&WHITE);
            dc.FillGeometry(&p, br, None);
        }
    }
    txt(dc, br, &temp, 44.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, rf(14.0, 32.0, 200.0, 86.0), WHITE, true);
    if !wx.ok {
        txt(dc, br, &tr("Buscando o tempo…"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(0.0, 110.0, w_, 140.0), c(1.0, 1.0, 1.0, 0.7), false);
        return;
    }
    draw_icon(dc, br, icon_of(wx.code, wx.day), w_ - 26.0, 24.0, 22.0, dark);
    txt(dc, br, &condition_of(wx.code, wx.day), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING, rf(120.0, 38.0, w_ - 17.0, 56.0), WHITE, false);
    txt(dc, br, &maxmin(), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING, rf(120.0, 57.0, w_ - 17.0, 75.0), WHITE, false);
    // próximas horas: 6 no médio, 18 (três fileiras) no grande
    let now = unix_now();
    let first = wx.hours.iter().position(|hr| hr.t > now).unwrap_or(wx.hours.len());
    let pitch = (w_ - 34.0) / 6.0;
    let fileiras = if h > SMALL + 1.0 { 3 } else { 1 };
    for f in 0..fileiras {
        let dy = f as f32 * 86.0;
        if f > 0 {
            br.SetColor(&c(1.0, 1.0, 1.0, 0.18));
            dc.DrawLine(pt(17.0, 86.0 + dy), pt(w_ - 17.0, 86.0 + dy), br, 1.0, None);
        }
        for i in 0..6 {
            let Some(hr) = wx.hours.get(first + f * 6 + i) else { break };
            let cx = 17.0 + pitch * (i as f32 + 0.5);
            txt(dc, br, &format!("{}h", local_minute_of_day(hr.t, wx.utc_offset) / 60), 11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - 30.0, 92.0 + dy, cx + 30.0, 108.0 + dy), c(1.0, 1.0, 1.0, 0.75), false);
            draw_icon(dc, br, icon_of(hr.code, hr.day), cx, 125.0 + dy, 21.0, dark);
            txt(dc, br, &deg(hr.temp), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - 30.0, 144.0 + dy, cx + 30.0, 162.0 + dy), WHITE, false);
        }
    }
}
// ---------------------------------------------------------------- relógio
/// pequeno: o mostrador; grande: o mostrador maior; médio: o mostrador à esquerda e a hora e a data à direita
/// relógio digital: a hora em números grandes, os segundos menores ao lado e o dia e a data embaixo
unsafe fn paint_clock_digital(dc: &Dc, br: &Br, w_: f32, h: f32, dark: bool, t: &SYSTEMTIME) {
    let (tx, sub) = if dark { (WHITE, c(1.0, 1.0, 1.0, 0.6)) } else { (c(0.0, 0.0, 0.0, 0.85), c(0.0, 0.0, 0.0, 0.5)) };
    let big = if h > SMALL + 1.0 { 120.0 } else if w_ > SMALL + 1.0 { 84.0 } else { 50.0 };
    let hm = format!("{}:{:02}", t.wHour, t.wMinute);
    let ss = format!("{:02}", t.wSecond);
    let (w_hm, w_ss) = (width(&hm, big, DWRITE_FONT_WEIGHT_SEMI_BOLD), width(&ss, big * 0.36, DWRITE_FONT_WEIGHT_MEDIUM));
    let x = (w_ - w_hm - w_ss - big * 0.08) / 2.0;
    let cy = h / 2.0 - big * 0.22;
    txt(dc, br, &hm, big, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(x, cy - big * 0.7, w_, cy + big * 0.7), tx, true);
    txt(dc, br, &ss, big * 0.36, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_LEADING, rf(x + w_hm + big * 0.08, cy - big * 0.05, w_, cy + big * 0.45), ORANGE, true);
    let dia = format!("{} {}", idioma::cap(&idioma::day_name(t.wDayOfWeek as i32, 0)), idioma::date(t, 1));
    let fs = if big > 60.0 { 17.0 } else { 13.0 };
    let y = cy + big * 0.55;
    txt(dc, br, &dia, fs, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(8.0, y, w_ - 8.0, y + fs * 1.6), sub, false);
}
unsafe fn paint_clock(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, w_: f32, h: f32, dark: bool) {
    let t = GetLocalTime();
    if digital("relogio") {
        paint_clock_digital(dc, br, w_, h, dark, &t);
        return;
    }
    let (fc, ink) = if dark { (c(0.07, 0.07, 0.08, 0.92), WHITE) } else { (WHITE, c(0.0, 0.0, 0.0, 1.0)) };
    if h > SMALL + 1.0 {
        face(dc, br, st, w_ / 2.0, h / 2.0, 160.0, fc, ink, 40.0, true, &t);
        return;
    }
    if w_ < SMALL + 1.0 {
        face(dc, br, st, w_ / 2.0, h / 2.0, 75.0, fc, ink, 20.0, true, &t);
        return;
    }
    face(dc, br, st, h / 2.0, h / 2.0, 75.0, fc, ink, 20.0, true, &t);
    let (tx, sub) = if dark { (WHITE, c(1.0, 1.0, 1.0, 0.6)) } else { (c(0.0, 0.0, 0.0, 0.85), c(0.0, 0.0, 0.0, 0.5)) };
    txt(dc, br, &format!("{}:{:02}", t.wHour, t.wMinute), 44.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(h + 4.0, 42.0, w_ - 12.0, 96.0), tx, true);
    txt(dc, br, &idioma::cap(&idioma::day_name(t.wDayOfWeek as i32, 0)), 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(h + 6.0, 98.0, w_ - 12.0, 116.0), sub, false);
    txt(dc, br, &idioma::date(&t, 1), 13.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_LEADING, rf(h + 6.0, 116.0, w_ - 12.0, 134.0), sub, false);
}

// ---------------------------------------------------------------- baterias
// Widget Baterias, como o do Mac: o nível de cada aparelho, lido numa thread a cada 60 s (só com o widget ligado):
//  - o Bluetooth do Windows (a lista que a Central de Controle já lê, PR #178) e a bateria do PC;
//  - o BatteryHub (github.com/ferloom/Wireless-Device-Battery-Monitor, GPL-3.0), se o batteryhub-json.exe estiver na
//    pasta do WacOS ou na do BatteryHub: só é executado, nada do código dele vem para cá;
//  - o iPhone pelo serviço da Apple (iphone.rs), no cabo ou com "Sincronizar via Wi-Fi".
#[derive(Clone)]
struct Bat {
    name: String,
    kind: String,
    pct: i32,
    charging: bool,
}
static BATS: Mutex<(Vec<Bat>, bool)> = Mutex::new((Vec::new(), false)); // (lista, já leu uma vez)
fn battery_hub_exe() -> Option<String> {
    let a = format!("{}\\batteryhub-json.exe", shell::dir());
    if std::path::Path::new(&a).exists() {
        return Some(a);
    }
    let b = format!("{}\\Programs\\BatteryHub\\Taskbar\\batteryhub-json.exe", std::env::var("LOCALAPPDATA").ok()?);
    std::path::Path::new(&b).exists().then_some(b)
}
/// roda o programa escondido e devolve a saída; desiste em 25 s
fn run_capture(exe: &str) -> String {
    use std::os::windows::process::CommandExt;
    let dir = std::path::Path::new(exe).parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let Ok(mut ch) = std::process::Command::new(exe).current_dir(dir).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).creation_flags(0x0800_0000 | 0x0000_4000).spawn() else { return String::new() };
    let mut out = ch.stdout.take();
    let leitor = std::thread::spawn(move || {
        let mut s_ = String::new();
        if let Some(o) = out.as_mut() {
            let _ = std::io::Read::read_to_string(o, &mut s_);
        }
        s_
    });
    let t0 = std::time::Instant::now();
    loop {
        if let Ok(Some(_)) = ch.try_wait() {
            break;
        }
        if t0.elapsed().as_secs() > 25 {
            let _ = ch.kill();
            log!("baterias: batteryhub-json demorou demais");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    leitor.join().unwrap_or_default()
}
/// a lista do batteryhub-json: [{"name":"...","kind":"mouse","percent":80,"charging":false,"connected":true,...},...]
fn parse_battery_hub(j: &str) -> Vec<Bat> {
    let mut out = Vec::new();
    for obj in j.split('{').skip(1) {
        let obj = obj.split('}').next().unwrap_or("");
        let campo = |k: &str| -> Option<String> {
            let p = obj.find(&format!("\"{k}\""))?;
            let r = obj[p + k.len() + 2..].trim_start().strip_prefix(':')?.trim_start();
            if let Some(r) = r.strip_prefix('"') {
                let e = r.find('"')?;
                Some(r[..e].to_string())
            } else {
                Some(r.split([',', '}']).next().unwrap_or("").trim().to_string())
            }
        };
        let name = campo("name").unwrap_or_default();
        let pct: i32 = campo("percent").and_then(|v| v.parse().ok()).unwrap_or(-1);
        let connected = campo("connected").map(|v| v == "true").unwrap_or(true);
        let asleep = campo("asleep").map(|v| v == "true").unwrap_or(false);
        if !name.is_empty() && (0..=100).contains(&pct) && (connected || asleep) {
            out.push(Bat { name, kind: campo("kind").unwrap_or_default(), pct, charging: campo("charging").map(|v| v == "true").unwrap_or(false) });
        }
    }
    out
}
fn battery_thread() {
    let mut ultimo_iphone: Vec<(Bat, u64)> = Vec::new();
    let mut last_n = usize::MAX;
    loop {
        let on = shell::setting("widget.baterias.on", "0") == "1";
        if on {
            // o Bluetooth: a Central relê (na interface) e a lista fica pronta logo depois
            shell::na_interface(Box::new(crate::central::refresh_bluetooth_batteries));
            std::thread::sleep(std::time::Duration::from_secs(3));
            let mut list: Vec<Bat> = crate::central::bluetooth_batteries().into_iter().map(|d| Bat { name: d.name, kind: "headset".into(), pct: d.battery, charging: false }).collect();
            let mut ps = SYSTEM_POWER_STATUS::default();
            if unsafe { GetSystemPowerStatus(&mut ps) }.is_ok() && ps.BatteryFlag & 128 == 0 && ps.BatteryFlag != 255 && ps.BatteryLifePercent <= 100 {
                list.insert(0, Bat { name: tr("Este PC"), kind: "pc".into(), pct: ps.BatteryLifePercent as i32, charging: ps.ACLineStatus == 1 && ps.BatteryLifePercent < 100 });
            }
            let exe = battery_hub_exe();
            if let Some(exe) = &exe {
                for h in parse_battery_hub(&run_capture(exe)) {
                    // o mesmo aparelho visto pelo Windows e pelo BatteryHub: fica o do BatteryHub (sabe se carrega)
                    let hn = h.name.to_lowercase();
                    list.retain(|b| b.kind == "pc" || !(hn.contains(&b.name.to_lowercase()) || b.name.to_lowercase().contains(&hn)));
                    list.push(h);
                }
            }
            // iPhone: no Wi-Fi ele some quando dorme; o último nível lido continua na lista por até 6 horas, com a idade
            let agora = unsafe { GetTickCount64() };
            for ip in crate::iphone::ler() {
                ultimo_iphone.retain(|(b, _)| b.name != ip.nome);
                ultimo_iphone.push((Bat { name: ip.nome, kind: "phone".into(), pct: ip.pct, charging: ip.carregando }, agora));
            }
            ultimo_iphone.retain(|(_, t0)| agora - t0 <= 6 * 3600 * 1000);
            for (b, t0) in &ultimo_iphone {
                let nm = b.name.to_lowercase();
                list.retain(|x| x.kind == "pc" || !x.name.to_lowercase().contains(&nm)); // o mesmo iPhone pelo Bluetooth
                let mut b = b.clone();
                let min = (agora - t0) / 60000;
                if min >= 3 {
                    b.name += &if min < 60 { format!(" · {min} min") } else { format!(" · {} h", min / 60) };
                }
                list.push(b);
            }
            if list.len() != last_n {
                last_n = list.len();
                log!("baterias: {} aparelhos (BatteryHub {})", list.len(), if exe.is_some() { "ok" } else { "não encontrado" });
            }
            *BATS.lock().unwrap() = (list, true);
            shell::na_interface(Box::new(|| {
                for i in 0..s().w.len() {
                    if s().w[i].kind == Kind::Battery && s().w[i].on {
                        paint(i);
                    }
                }
            }));
        }
        std::thread::sleep(std::time::Duration::from_secs(if on { 57 } else { 5 }));
    }
}
/// glifos da Segoe Fluent Icons por tipo de aparelho
fn bat_glyph(k: &str) -> char {
    match k {
        "mouse" => '\u{E962}',
        "keyboard" => '\u{E765}',
        "gamepad" => '\u{E7FC}',
        "phone" => '\u{E8EA}',
        "pc" => '\u{E7F8}',
        _ => '\u{E7F6}',
    }
}
unsafe fn glyph(dc: &Dc, br: &Br, g: char, size: f32, r: RectF, cl: Cor) {
    let tf = cjk::format(ui::dw(), "Segoe Fluent Icons", DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, size, "").or_else(|| cjk::format(ui::dw(), "Segoe MDL2 Assets", DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, size, ""));
    let Some(tf) = tf else { return };
    let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    br.SetColor(&cl);
    dc.DrawText(&w(&g.to_string()), &tf, &r, br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
}
/// cor do nível: verde carregando, vermelho até 10 %, laranja até 20 %, senão a do texto
fn bat_color(b: &Bat, dark: bool) -> Cor {
    if b.charging {
        c(0.20, 0.84, 0.29, 1.0)
    } else if b.pct <= 10 {
        RED
    } else if b.pct <= 20 {
        ORANGE
    } else if dark {
        WHITE
    } else {
        c(0.0, 0.0, 0.0, 0.8)
    }
}
unsafe fn paint_battery(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, w_: f32, h: f32, dark: bool) {
    let (list, ok) = BATS.lock().unwrap().clone();
    if !dark {
        br.SetColor(&WHITE);
        dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, w_, h), widget_radius(), widget_radius()), br);
    }
    let ink = if dark { WHITE } else { c(0.0, 0.0, 0.0, 0.85) };
    let sub = if dark { c(1.0, 1.0, 1.0, 0.55) } else { c(0.0, 0.0, 0.0, 0.45) };
    let track = if dark { c(1.0, 1.0, 1.0, 0.16) } else { c(0.0, 0.0, 0.0, 0.10) };
    if list.is_empty() {
        glyph(dc, br, '\u{EBA7}', 30.0, rf(0.0, h / 2.0 - 44.0, w_, h / 2.0 - 4.0), sub);
        txt(dc, br, &tr(if ok { "Nenhum aparelho" } else { "Procurando…" }), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(8.0, h / 2.0, w_ - 8.0, h / 2.0 + 20.0), sub, false);
        return;
    }
    if w_ < SMALL + 1.0 {
        // pequeno: até quatro anéis, dois por linha (um só: o anel grande com o nome)
        let n = list.len().min(4);
        let cw = if n == 1 { w_ } else { w_ / 2.0 };
        let ch = if n <= 2 { h } else { h / 2.0 };
        let r = if n == 1 { 40.0 } else { 24.0 };
        let espessura = if n == 1 { 6.0 } else { 4.0 };
        for (i, b) in list.iter().take(n).enumerate() {
            let cx = if n == 1 { w_ / 2.0 } else { cw * (i % 2) as f32 + cw / 2.0 };
            let cy = if n == 1 { h / 2.0 - 12.0 } else if n == 2 { h / 2.0 - 10.0 } else { ch * (i / 2) as f32 + ch / 2.0 - 6.0 };
            br.SetColor(&track);
            dc.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, br, espessura, None);
            if b.pct > 0 {
                if let Ok(f) = dc.GetFactory() {
                    if let Ok(arc) = f.CreatePathGeometry() {
                        if let Ok(sk) = arc.Open() {
                            // o arco do nível, de cima, no sentido do relógio
                            let a = 2.0 * PI * b.pct.min(99) as f32 / 100.0;
                            sk.BeginFigure(D2D_POINT_2F { x: cx, y: cy - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                            sk.AddArc(&D2D1_ARC_SEGMENT {
                                point: D2D_POINT_2F { x: cx + r * a.sin(), y: cy - r * a.cos() },
                                size: D2D_SIZE_F { width: r, height: r },
                                rotationAngle: 0.0,
                                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                                arcSize: if a > PI { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                            });
                            sk.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = sk.Close();
                            let cl = bat_color(b, dark);
                            br.SetColor(&if cl.r > 0.9 && cl.g > 0.9 { c(0.20, 0.84, 0.29, 1.0) } else { cl });
                            dc.DrawGeometry(&arc, br, espessura, st);
                        }
                    }
                }
            }
            glyph(dc, br, bat_glyph(&b.kind), if n == 1 { 26.0 } else { 16.0 }, rf(cx - r, cy - r, cx + r, cy + r), ink);
            let ty = cy + r + if n == 1 { 6.0 } else { 3.0 };
            txt(dc, br, &format!("{}%", b.pct), if n == 1 { 18.0 } else { 12.0 }, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - cw / 2.0, ty, cx + cw / 2.0, ty + if n == 1 { 22.0 } else { 15.0 }), bat_color(b, dark), false);
            if n == 1 {
                txt(dc, br, &b.name, 11.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_CENTER, rf(8.0, ty + 22.0, w_ - 8.0, ty + 38.0), sub, false);
            }
        }
        return;
    }
    // médio e grande: a lista com o nome, a barra e o número (4 linhas no médio, 8 no grande)
    let max_rows = if h > SMALL + 1.0 { 8 } else { 4 };
    let pad = 14.0;
    let row_h = (h - 2.0 * pad) / max_rows as f32;
    for (i, b) in list.iter().take(max_rows).enumerate() {
        let y = pad + row_h * i as f32;
        glyph(dc, br, bat_glyph(&b.kind), 17.0, rf(14.0, y, 40.0, y + row_h), ink);
        let pw = 52.0;
        txt(dc, br, &b.name, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(48.0, y + 2.0, w_ - pw - 16.0, y + row_h * 0.58), ink, false);
        if b.charging {
            glyph(dc, br, '\u{E945}', 11.0, rf(w_ - pw - 14.0, y + 2.0, w_ - pw + 2.0, y + row_h * 0.58), bat_color(b, dark));
        }
        txt(dc, br, &format!("{}%", b.pct), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING, rf(w_ - pw - 14.0, y + 2.0, w_ - 16.0, y + row_h * 0.58), bat_color(b, dark), false);
        let (by, bl, br2) = (y + row_h * 0.70, 48.0, w_ - 16.0);
        br.SetColor(&track);
        dc.FillRoundedRectangle(&rr(rf(bl, by, br2, by + 4.0), 2.0, 2.0), br);
        let mut cl = bat_color(b, dark);
        if !b.charging && b.pct > 20 {
            cl = if dark { c(1.0, 1.0, 1.0, 0.75) } else { c(0.0, 0.0, 0.0, 0.45) };
        }
        br.SetColor(&cl);
        dc.FillRoundedRectangle(&rr(rf(bl, by, bl + ((br2 - bl) * b.pct as f32 / 100.0).max(4.0), by + 4.0), 2.0, 2.0), br);
    }
}
// ---------------------------------------------------------------- calendário
unsafe fn paint_calendar(dc: &Dc, br: &Br, w_: f32, h: f32, dark: bool) {
    if !dark {
        br.SetColor(&WHITE);
        dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, w_, h), widget_radius(), widget_radius()), br);
    }
    const MONTHS: [&str; 12] = ["JANEIRO", "FEVEREIRO", "MARÇO", "ABRIL", "MAIO", "JUNHO", "JULHO", "AGOSTO", "SETEMBRO", "OUTUBRO", "NOVEMBRO", "DEZEMBRO"];
    let t = GetLocalTime();
    // médio: o dia da semana e o número grande à esquerda, o mês à direita; grande: o mês com tudo em dobro
    let k = if h > SMALL + 1.0 { 2.0 } else { 1.0 };
    let ox = if w_ > SMALL + 1.0 && h < SMALL + 1.0 { w_ - SMALL } else { (w_ - SMALL * k) / 2.0 };
    let ink = if dark { WHITE } else { c(0.0, 0.0, 0.0, 1.0) };
    if k == 1.0 && w_ > SMALL + 1.0 {
        txt(dc, br, &idioma::cap(&idioma::day_name(t.wDayOfWeek as i32, 0)), 13.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(18.0, 16.0, ox, 34.0), RED, false);
        txt(dc, br, &t.wDay.to_string(), 72.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, rf(14.0, 30.0, ox, 120.0), ink, true);
        br.SetColor(&if dark { c(1.0, 1.0, 1.0, 0.15) } else { c(0.0, 0.0, 0.0, 0.10) });
        dc.DrawLine(pt(ox, 18.0), pt(ox, h - 18.0), br, 1.0, None);
    }
    txt(dc, br, &tr(MONTHS[t.wMonth as usize - 1]), 11.0 * k, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(ox + 16.0 * k, 16.0 * k, w_, 33.0 * k), RED, false);
    let mut f = t;
    f.wDay = 1;
    f.wHour = 12;
    let mut ft = FILETIME::default();
    let _ = SystemTimeToFileTime(&f, &mut ft);
    let _ = FileTimeToSystemTime(&ft, &mut f);
    let start_dow = f.wDayOfWeek as i32;
    const DIM: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let y = t.wYear as i32;
    let days = DIM[t.wMonth as usize - 1] + (t.wMonth == 2 && ((y % 4 == 0 && y % 100 != 0) || y % 400 == 0)) as i32;
    let rows = (start_dow + days + 6) / 7;
    let weekend = if dark { c(1.0, 1.0, 1.0, 0.45) } else { c(0.0, 0.0, 0.0, 0.40) };
    let heads: Vec<char> = if idioma::en() {
        "SMTWTFS".chars().collect()
    } else if idioma::pt() {
        "DSTQQSS".chars().collect()
    } else {
        // os outros idiomas: a inicial do nome mais curto do Windows
        (0..7).map(|d| idioma::cap(&idioma::day_name(d, 2)).chars().next().unwrap_or('?')).collect()
    };
    let (pitch_x, x0, top) = (21.2 * k, ox + 21.0 * k, 44.0 * k);
    let pitch_y = if rows > 5 { 17.0 } else { 19.8 } * k;
    for (cc, hd) in heads.iter().enumerate() {
        let x = x0 + cc as f32 * pitch_x;
        txt(dc, br, &hd.to_string(), 10.0 * k, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(x - 10.0 * k, top - 8.0 * k, x + 10.0 * k, top + 8.0 * k), if dark { c(1.0, 1.0, 1.0, 0.55) } else { c(0.0, 0.0, 0.0, 0.45) }, false);
    }
    for d in 1..=days {
        let cell = start_dow + d - 1;
        let (cc, r) = (cell % 7, cell / 7);
        let (cx, cy) = (x0 + cc as f32 * pitch_x, top + 20.0 * k + r as f32 * pitch_y);
        let today = d == t.wDay as i32;
        if today {
            br.SetColor(&RED);
            dc.FillEllipse(&ell(pt(cx, cy), 9.0 * k, 9.0 * k), br);
        }
        txt(dc, br, &d.to_string(), 11.0 * k, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, rf(cx - 11.0 * k, cy - 8.0 * k, cx + 11.0 * k, cy + 8.0 * k), if today { WHITE } else if cc == 0 || cc == 6 { weekend } else { ink }, false);
    }
}
// ---------------------------------------------------------------- nascer e pôr do sol
unsafe fn paint_sun(dc: &Dc, br: &Br, st: Option<&ID2D1StrokeStyle>, w_: f32, h: f32, dark: bool) {
    let wx = wx();
    if !dark {
        sky(dc, w_, h, 0, if wx.ok { wx.day } else { true });
    }
    let now = unix_now();
    let (mut to_sunset, mut ev, mut other) = (false, 0.0, 0.0);
    if wx.ok {
        if now < wx.sunrise[0] {
            ev = wx.sunrise[0];
            other = wx.sunset[0];
        } else if now < wx.sunset[0] {
            to_sunset = true;
            ev = wx.sunset[0];
            other = wx.sunrise[1];
        } else {
            ev = wx.sunrise[1];
            other = wx.sunset[1];
        }
    }
    // cabeçalho
    let hx = 16.0;
    sun(dc, br, st, hx + 6.0, 22.0, 13.0, WHITE);
    txt(dc, br, &tr(if to_sunset { "PÔR DO SOL" } else { "NASCER DO SOL" }), 11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(hx + 16.0, 14.0, w_, 30.0), c(1.0, 1.0, 1.0, 0.92), false);
    txt(dc, br, &if wx.ok { hour_min(ev, wx.utc_offset) } else { "--:--".into() }, 30.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, rf(hx - 1.0, 32.0, w_, 68.0), WHITE, true);
    // curva do dia: meia-noite embaixo, meio-dia em cima; a linha do horizonte passa no nascer do sol
    let (cy, a) = (104.0f32, 18.0f32);
    let y_of = |u: f32| cy + a * (2.0 * PI * u).cos();
    let horizon = if wx.ok { y_of(local_minute_of_day(wx.sunrise[0], wx.utc_offset) as f32 / 1440.0) } else { cy };
    br.SetColor(&c(1.0, 1.0, 1.0, 0.35));
    dc.DrawLine(pt(0.0, horizon), pt(w_, horizon), br, 1.0, None);
    for pass in 0..2 {
        // abaixo do horizonte apagada, acima clara
        let Ok(p) = ui::d2d().CreatePathGeometry() else { break };
        let Ok(sk) = p.Open() else { break };
        sk.BeginFigure(pt(0.0, y_of(0.0)), D2D1_FIGURE_BEGIN_HOLLOW);
        for i in 1..=96 {
            sk.AddLine(pt(w_ * i as f32 / 96.0, y_of(i as f32 / 96.0)));
        }
        sk.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sk.Close();
        let clip = if pass == 0 { rf(0.0, horizon, w_, h) } else { rf(0.0, 0.0, w_, horizon) };
        dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
        br.SetColor(&c(1.0, 1.0, 1.0, if pass == 0 { 0.30 } else { 0.85 }));
        dc.DrawGeometry(&p, br, 2.0, st);
        dc.PopAxisAlignedClip();
    }
    if wx.ok {
        let u = local_minute_of_day(now, wx.utc_offset) as f32 / 1440.0;
        let (x, y) = (w_ * u, y_of(u));
        br.SetColor(&c(1.0, 1.0, 1.0, 0.25));
        dc.FillEllipse(&ell(pt(x, y), 8.0, 8.0), br);
        br.SetColor(&WHITE);
        dc.FillEllipse(&ell(pt(x, y), 5.0, 5.0), br);
        let bottom = format!("{}{}", tr(if to_sunset { "Nascer do sol: " } else { "Pôr do sol: " }), hour_min(other, wx.utc_offset));
        txt(dc, br, &bottom, 11.0, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_LEADING, rf(hx, 138.0, w_, 156.0), c(1.0, 1.0, 1.0, 0.85), false);
    }
}
// ---------------------------------------------------------------- janelas
fn scale_of(h: HWND) -> f32 {
    if s().foto_k > 0.0 {
        s().foto_k
    } else {
        ui::scale(h)
    }
}
/// o desenho do widget (dc já na escala, em DIPs a partir de 0,0); devolve a tinta do vidro de trás
unsafe fn draw_widget(dc: &Dc, kind: Kind, w_: f32, h: f32, glass: bool) -> (bool, Cor) {
    let st = s();
    let Ok(br) = dc.CreateSolidColorBrush(&WHITE, None) else { return (false, WHITE) };
    let caps = round_caps();
    let caps = caps.as_ref();
    let est = ui::icon_style(); // Tahoe/Golden Gate: Aparência > Estilo de ícones e widgets
    // só há vidro de verdade com o backdrop ligado e sem "Reduzir transparência" (com ela a tinta vira cor sólida e o
    // vidro claro saía branco, com o conteúdo branco por cima)
    st.vidro_widgets = (est == "transparente" || est == "tingido") && glass && !backdrop::current().reduce;
    let dark = st.dark || st.vidro_widgets; // vidro: o conteúdo em branco, como no modo escuro
    if st.vidro_widgets && !st.dark && est == "transparente" {
        // vidro claro sobre papel de parede claro: uma sombra fixa mantém o conteúdo legível
        br.SetColor(&c(0.0, 0.0, 0.0, 0.16));
        dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, w_, h), widget_radius(), widget_radius()), &br);
    }
    match kind {
        Kind::World => paint_world(dc, &br, caps, w_, h, dark),
        Kind::Weather => paint_weather(dc, &br, w_, h, dark),
        Kind::Clock => paint_clock(dc, &br, caps, w_, h, dark),
        Kind::Calendar => paint_calendar(dc, &br, w_, h, dark),
        Kind::Sun => paint_sun(dc, &br, caps, w_, h, dark),
        Kind::Battery => paint_battery(dc, &br, caps, w_, h, dark),
    }
    if liquid::on() {
        liquid::rim(&dc.cast().unwrap(), rf(0.0, 0.0, w_, h), widget_radius(), dark, 0.9, 1.0, -1.0, -1.0); // Tahoe: contorno especular
    } else if dark {
        // borda clarinha do vidro
        br.SetColor(&c(1.0, 1.0, 1.0, 0.10));
        dc.DrawRoundedRectangle(&rr(rf(0.5, 0.5, w_ - 0.5, h - 0.5), widget_radius() - 0.5, widget_radius() - 0.5), &br, 1.0, None);
    }
    let mut tint = if dark {
        c(0.10, 0.10, 0.11, 0.38)
    } else if kind == Kind::Clock {
        c(0.96, 0.95, 1.0, 0.30)
    } else {
        c(1.0, 1.0, 1.0, 0.0)
    };
    if st.vidro_widgets {
        // vidro claro (Transparente) ou na cor de destaque (Tingido), o papel de parede aparece
        if est == "tingido" {
            let a = ui::accent();
            tint = c(a.r, a.g, a.b, 0.42);
        } else {
            tint = c(1.0, 1.0, 1.0, if st.dark { 0.12 } else { 0.22 });
        }
    }
    (dark, tint)
}
fn paint(i: usize) {
    let st = s();
    let wd = &mut st.w[i];
    if !wd.on || wd.wnd.0.is_null() {
        return;
    }
    let sc = ui::scale(wd.wnd);
    let (wpx, hpx) = ((wd.w * sc).round() as i32, (wd.h * sc).round() as i32);
    let Some(dc) = ui::gpu_begin(&mut wd.s, wpx, hpx, sc) else { return };
    let (kind, ww_, hh_, glass, back) = (wd.kind, wd.w, wd.h, wd.glass, wd.back);
    let (_, tint) = unsafe { draw_widget(&dc, kind, ww_, hh_, glass) };
    ui::gpu_end(&mut s().w[i].s);
    if glass {
        backdrop::set(back, wpx as f32, hpx as f32, widget_radius() * sc, tint);
    }
}
fn paint_all() {
    for i in 0..s().w.len() {
        paint(i);
    }
}
fn class_of(h: HWND) -> String {
    let mut c_ = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut c_) };
    String::from_utf16_lossy(&c_[..n.max(0) as usize])
}
/// a janela mais alta da área de trabalho (Progman / WorkerW): os widgets ficam logo acima dela
fn desktop_top() -> HWND {
    unsafe {
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() {
            if mesa::is_desk_class(&class_of(h)) && IsWindowVisible(h).as_bool() {
                return h;
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    HWND::default()
}
fn is_ours(h: HWND) -> bool {
    let st = s();
    !h.0.is_null() && (h == st.ghost || st.w.iter().any(|w| w.wnd == h || w.back == h))
}
fn place_at_desktop(i: usize) {
    let st = s();
    unsafe {
        let desk = desktop_top();
        let mut above = if desk.0.is_null() { HWND::default() } else { GetWindow(desk, GW_HWNDPREV).unwrap_or_default() };
        while !above.0.is_null() && is_ours(above) {
            above = GetWindow(above, GW_HWNDPREV).unwrap_or_default(); // acima dos outros widgets também
        }
        st.placing = true;
        let _ = SetWindowPos(st.w[i].wnd, if above.0.is_null() { HWND_TOP } else { above }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetWindowPos(st.w[i].back, st.w[i].wnd, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        st.placing = false;
    }
}
/// alguém (o Explorer, "mostrar a mesa") pôs a mesa por cima dos widgets?
fn below_desktop(i: usize) -> bool {
    let me = s().w[i].wnd;
    unsafe {
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() {
            if h == me {
                return false;
            }
            if mesa::is_desk_class(&class_of(h)) && IsWindowVisible(h).as_bool() {
                return true;
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    false
}
// ---------------------------------------------------------------- grade
// Como no Mac: os widgets se encaixam em casas de 170 pt com 16 pt entre elas, contadas a partir do canto superior
// direito da tela (o médio ocupa duas casas). Arrastando, uma sombra mostra a casa livre mais perto e desliza até ela;
// ao soltar, o widget vai para a casa com a mola do sistema.
#[derive(Clone, Copy)]
struct Grid {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    sc: f32,
}
fn primary() -> HMONITOR {
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
}
fn grid_now(h: HWND) -> Grid {
    let sc = scale_of(h);
    let r = if s().foto_k > 0.0 { s().foto_work } else { crate::principal::work_area_for(primary()) }; // a do Shell (issue #1)
    Grid { left: r.left as f32 / sc, top: r.top as f32 / sc, right: r.right as f32 / sc, bottom: r.bottom as f32 / sc, sc }
}
fn cols(w: &Widget) -> i32 {
    if w.w > SMALL + 1.0 {
        2
    } else {
        1
    }
}
/// o grande ocupa 2 × 2 casas
fn rows(w: &Widget) -> i32 {
    if w.h > SMALL + 1.0 {
        2
    } else {
        1
    }
}
/// issue #47: o passo na horizontal se estica um pouco (as colunas cobrem a largura toda, de margem a margem)
fn colunas(g: &Grid) -> i32 {
    1.max(((g.right - g.left - 2.0 * MARGIN - SMALL) / PITCH).floor() as i32 + 1)
}
fn passo_x(g: &Grid) -> f32 {
    let n = colunas(g);
    if n > 1 {
        (g.right - g.left - 2.0 * MARGIN - SMALL) / (n - 1) as f32
    } else {
        PITCH
    }
}
fn max_rc(g: &Grid, w: &Widget) -> i32 {
    0.max(colunas(g) - cols(w))
}
fn max_row(g: &Grid, w: &Widget) -> i32 {
    0.max(((g.bottom - g.top - 2.0 * MARGIN - w.h) / PITCH).floor() as i32)
}
/// rc: casa da borda direita do widget, contando da direita
fn cell_px(g: &Grid, w: &Widget, rc: i32, row: i32) -> POINT {
    let x = g.right - MARGIN - w.w - rc as f32 * passo_x(g);
    let y = g.top + MARGIN + row as f32 * PITCH;
    POINT { x: (x * g.sc).round() as i32, y: (y * g.sc).round() as i32 }
}
fn overlaps(i: usize, rc: i32, row: i32) -> bool {
    let st = s();
    let w = &st.w[i];
    let (a0, a1, r0, r1) = (rc, rc + cols(w) - 1, row, row + rows(w) - 1);
    st.w.iter().enumerate().any(|(j, o)| {
        if j == i || !o.on || o.rc < 0 {
            return false;
        }
        let (b0, b1, s0, s1) = (o.rc, o.rc + cols(o) - 1, o.row, o.row + rows(o) - 1);
        a0 <= b1 && b0 <= a1 && r0 <= s1 && s0 <= r1
    })
}
/// a casa livre mais perto de px (canto superior esquerdo do widget, em px)
fn nearest(g: &Grid, i: usize, px: POINT) -> (i32, i32) {
    let w = &s().w[i];
    let (mut best, mut rc, mut row) = (f64::MAX, 0, 0);
    for r in 0..=max_row(g, w) {
        for cc in 0..=max_rc(g, w) {
            if overlaps(i, cc, r) {
                continue;
            }
            let p = cell_px(g, w, cc, r);
            let (dx, dy) = ((p.x - px.x) as f64, (p.y - px.y) as f64);
            let d = dx * dx + dy * dy;
            if d < best {
                best = d;
                rc = cc;
                row = r;
            }
        }
    }
    (rc, row)
}
fn default_cell(k: Kind) -> (i32, i32) {
    match k {
        Kind::Weather => (0, 0),
        Kind::World => (2, 0),
        Kind::Clock => (1, 1),
        Kind::Calendar => (0, 1),
        Kind::Sun => (2, 1),
        Kind::Battery => (0, 2),
    }
}
fn move_win(i: usize, x: i32, y: i32) {
    let st = s();
    st.placing = true;
    unsafe {
        if let Ok(d) = BeginDeferWindowPos(2) {
            let d = DeferWindowPos(d, st.w[i].back, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).ok();
            let d = d.and_then(|d| DeferWindowPos(d, st.w[i].wnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).ok());
            if let Some(d) = d {
                let _ = EndDeferWindowPos(d);
            }
        }
    }
    st.placing = false;
}
fn animate(on: bool) {
    ui::frame_clock(s().timer, WM_WG_FRAME, on);
    s().last_frame = anim::now();
}
fn animate_to(i: usize, to: POINT) {
    let st = s();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(st.w[i].wnd, &mut r);
    }
    st.moves.retain(|m| m.w != i);
    if r.left == to.x && r.top == to.y {
        return;
    }
    st.moves.push(Move { w: i, from: POINT { x: r.left, y: r.top }, to, t0: anim::now() });
    animate(true);
}
fn paint_ghost(i: usize) {
    let st = s();
    let (ww_, hh_) = (st.w[i].w, st.w[i].h);
    let sc = ui::scale(st.w[i].wnd);
    let (wpx, hpx) = ((ww_ * sc).round() as i32, (hh_ * sc).round() as i32);
    let Some(rt) = ui::begin(&mut st.ghost_s, wpx, hpx, sc) else { return };
    unsafe {
        rt.Clear(Some(&c(0.0, 0.0, 0.0, 0.0)));
        if let Ok(br) = rt.CreateSolidColorBrush(&c(1.0, 1.0, 1.0, if st.dark { 0.10 } else { 0.22 }), None) {
            let r = rr(rf(1.0, 1.0, ww_ - 1.0, hh_ - 1.0), widget_radius() - 1.0, widget_radius() - 1.0);
            rt.FillRoundedRectangle(&r, &br);
            br.SetColor(&c(1.0, 1.0, 1.0, if st.dark { 0.30 } else { 0.55 }));
            rt.DrawRoundedRectangle(&r, &br, 1.5, None);
        }
    }
    ui::end(&mut st.ghost_s, true, POINT { x: st.gx as i32, y: st.gy as i32 });
}
fn frame() {
    let st = s();
    let now = anim::now();
    let dur = anim::spring_duration(SPRING_RESPONSE, SPRING_DAMPING);
    let mut i = 0;
    while i < st.moves.len() {
        let (w, from, to, t0) = (st.moves[i].w, st.moves[i].from, st.moves[i].to, st.moves[i].t0);
        let t = ((now - t0) / 1000.0) as f32;
        if t >= dur {
            move_win(w, to.x, to.y);
            st.moves.remove(i);
            continue;
        }
        let p = anim::spring(t, SPRING_RESPONSE, SPRING_DAMPING);
        move_win(w, (from.x as f32 + (to.x - from.x) as f32 * p).round() as i32, (from.y as f32 + (to.y - from.y) as f32 * p).round() as i32);
        i += 1;
    }
    unsafe {
        if !st.ghost.0.is_null() && IsWindowVisible(st.ghost).as_bool() {
            // a sombra segue a casa de destino, suave (sem degrau)
            let dt = 50f64.min(now - st.last_frame);
            let k = 1.0 - (-dt / 55.0).exp();
            st.gx += (st.ghost_to.x as f64 - st.gx) * k;
            st.gy += (st.ghost_to.y as f64 - st.gy) * k;
            let _ = SetWindowPos(st.ghost, None, st.gx.round() as i32, st.gy.round() as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            if !st.dragging && (st.ghost_to.x as f64 - st.gx).abs() < 0.5 && (st.ghost_to.y as f64 - st.gy).abs() < 0.5 && st.moves.is_empty() {
                let _ = ShowWindow(st.ghost, SW_HIDE);
            }
        }
        st.last_frame = now;
        if st.moves.is_empty() && !st.dragging && !(!st.ghost.0.is_null() && IsWindowVisible(st.ghost).as_bool()) {
            animate(false);
        }
    }
}
fn save_cell(i: usize) {
    let w = &s().w[i];
    shell::set_setting(&format!("widget.{}", w.id), &format!("g:{},{}", w.rc, w.row));
}
fn parse2(s_: &str) -> Option<(i32, i32)> {
    let (a, b) = s_.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}
fn position(i: usize, reset: bool, animate_: bool) {
    let st = s();
    let g = grid_now(st.w[i].wnd);
    // PR #291: um widget largo ocupa duas colunas reais, incluindo o espaço extra de passo_x; assim as bordas dele
    // continuam alinhadas às de dois widgets pequenos na mesma grade
    st.w[i].w = if cols(&st.w[i]) == 2 { SMALL + passo_x(&g) } else { SMALL };
    let saved = if reset { String::new() } else { shell::setting(&format!("widget.{}", st.w[i].id), "") };
    st.w[i].rc = -1;
    let (mut rc, mut row) = if let Some(x) = saved.strip_prefix("g:").and_then(parse2) {
        x
    } else if let Some((a, b)) = parse2(&saved) {
        nearest(&g, i, POINT { x: a, y: b }) // posição antiga, em px
    } else {
        default_cell(st.w[i].kind)
    };
    rc = rc.clamp(0, max_rc(&g, &st.w[i]));
    row = row.clamp(0, max_row(&g, &st.w[i]));
    if overlaps(i, rc, row) {
        (rc, row) = nearest(&g, i, cell_px(&g, &st.w[i], rc, row));
    }
    st.w[i].rc = rc;
    st.w[i].row = row;
    if st.foto_k > 0.0 {
        return;
    }
    let p = cell_px(&g, &st.w[i], rc, row);
    let (wpx, hpx) = ((st.w[i].w * g.sc).round() as i32, (st.w[i].h * g.sc).round() as i32);
    st.placing = true;
    let fl = SWP_NOZORDER | SWP_NOACTIVATE | if animate_ { SWP_NOMOVE } else { SET_WINDOW_POS_FLAGS(0) };
    unsafe {
        let _ = SetWindowPos(st.w[i].back, None, p.x, p.y, wpx, hpx, fl);
        let _ = SetWindowPos(st.w[i].wnd, None, p.x, p.y, wpx, hpx, fl);
    }
    st.placing = false;
    if animate_ {
        animate_to(i, p);
    }
}
fn show(i: usize, on: bool) {
    let st = s();
    st.w[i].on = on;
    if !on {
        st.w[i].rc = -1; // a casa fica livre
    }
    unsafe {
        if on {
            position(i, false, false);
            let _ = ShowWindow(st.w[i].back, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(st.w[i].wnd, SW_SHOWNOACTIVATE);
            place_at_desktop(i);
            paint(i);
        } else {
            let _ = ShowWindow(st.w[i].wnd, SW_HIDE);
            let _ = ShowWindow(st.w[i].back, SW_HIDE);
        }
    }
}
/// tamanho (issue #39): widget.<id>.tam = p, m ou g. O Nascer do Sol não tem o grande.
fn tem_tamanho(k: Kind, t: char) -> bool {
    !(k == Kind::Sun && t == 'g')
}
fn tamanho_padrao(k: Kind) -> char {
    if k == Kind::Weather || k == Kind::World || k == Kind::Battery {
        'm'
    } else {
        'p'
    }
}
/// o widget Baterias começa desligado (Editar Widgets liga)
fn ligado_padrao(k: Kind) -> &'static str {
    if k == Kind::Battery {
        "0"
    } else {
        "1"
    }
}
fn aplica_tamanho(i: usize, mut t: char) {
    let w = &mut s().w[i];
    if !tem_tamanho(w.kind, t) {
        t = tamanho_padrao(w.kind);
    }
    w.w = if t == 'p' { SMALL } else { MEDIUM };
    w.h = if t == 'g' { LARGE } else { SMALL };
}
fn tamanho_de(w: &Widget) -> char {
    if w.h > SMALL + 1.0 {
        'g'
    } else if w.w > SMALL + 1.0 {
        'm'
    } else {
        'p'
    }
}
fn of(h: HWND) -> Option<usize> {
    s().w.iter().position(|w| w.wnd == h || w.back == h)
}
fn click(i: usize) {
    let target: String = match s().w[i].kind {
        Kind::Weather | Kind::Sun => {
            // como no Mac: o widget abre o app Tempo
            let app = format!("{}\\{}", shell::dir(), comum::nomes::EXE_WEATHER);
            if std::path::Path::new(&app).exists() {
                shell::abrir(Some("open"), &app, "", &shell::dir(), SW_SHOWNORMAL);
                return;
            }
            format!("https://www.google.com/search?q=tempo+{}", city()).replace(' ', "+")
        }
        Kind::Clock | Kind::World => "ms-clock:".into(),
        Kind::Battery => "ms-settings:bluetooth".into(), // os aparelhos no Windows
        Kind::Calendar => {
            // o app Calendário do WacOS (o "outlookcal:" dá erro sem o Outlook; PR #262)
            let app = format!("{}\\{}", shell::dir(), comum::nomes::EXE_CALENDAR);
            if std::path::Path::new(&app).exists() {
                shell::abrir(Some("open"), &app, "", &shell::dir(), SW_SHOWNORMAL);
                return;
            }
            "outlookcal:".into()
        }
    };
    shell::abrir(Some("open"), &target, "", "", SW_SHOWNORMAL);
}
/// wd nulo: "Editar Widgets…" da mesa (só ligar/desligar e organizar)
fn menu(wd: Option<usize>, p: POINT) {
    let st = s();
    let mut items: Vec<ctxmenu::Item> = st.w.iter().enumerate().map(|(i, w)| ctxmenu::Item { label: tr(w.name), id: 10 + i as i32, checked: w.on, ..Default::default() }).collect();
    items.push(ctxmenu::Item::sep());
    // Tempo e Nascer do Sol: o local é o "Meu Local" do app Tempo; daqui abre o Tempo já na busca
    if let Some(i) = wd {
        if st.w[i].kind == Kind::Weather || st.w[i].kind == Kind::Sun {
            items.push(ctxmenu::Item::new(tr("Editar Local…"), 3));
        }
        // Relógio e Relógio Mundial: ponteiros ou números; no Mundial, as quatro cidades (cada uma num submenu por região)
        if st.w[i].kind == Kind::Clock || st.w[i].kind == Kind::World {
            items.push(ctxmenu::Item::new(tr("Digital"), 4).checked(digital(st.w[i].id)));
        }
        if st.w[i].kind == Kind::World {
            let cs = cities();
            for slot in 0..4usize {
                let mut label = format!("{} {}", tr("Cidade"), slot + 1);
                if let Some(c_) = cs.get(slot) {
                    label += &format!(" : {}", tr(&c_.name));
                }
                let sub: Vec<ctxmenu::Item> = REGIOES
                    .iter()
                    .enumerate()
                    .map(|(r, (reg, lista))| {
                        let cid: Vec<ctxmenu::Item> = lista.iter().enumerate().map(|(k, (nome, _))| ctxmenu::Item::new(tr(nome), 1000 + slot as i32 * 1000 + (r * 100 + k) as i32).checked(cs.get(slot).map(|x| x.name == *nome).unwrap_or(false))).collect();
                        ctxmenu::Item::new(tr(reg), 0).sub(cid)
                    })
                    .collect();
                items.push(ctxmenu::Item::new(label, 0).sub(sub));
            }
        }
        for (k, (nome, t)) in [("Pequeno", 'p'), ("Médio", 'm'), ("Grande", 'g')].iter().enumerate() {
            if !tem_tamanho(st.w[i].kind, *t) {
                continue;
            }
            items.push(ctxmenu::Item { label: tr(nome), id: 20 + k as i32, checked: tamanho_de(&st.w[i]) == *t, ..Default::default() });
        }
        items.push(ctxmenu::Item::sep());
        items.push(ctxmenu::Item::new(tr("Remover Widget"), 1));
    }
    items.push(ctxmenu::Item::new(tr("Organizar Widgets"), 2));
    let id = unsafe {
        let fg = GetForegroundWindow();
        let ft = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let me = GetCurrentThreadId();
        let att = ft != 0 && ft != me && AttachThreadInput(me, ft, true).as_bool();
        // visível só enquanto o menu está aberto: sempre visível, o Windows passava o foco para ela ao
        // minimizar a janela da frente, e o teclado ia para uma janela invisível (#199)
        let _ = ShowWindow(st.menu_owner, SW_SHOWNA);
        let _ = SetForegroundWindow(st.menu_owner);
        if att {
            let _ = AttachThreadInput(me, ft, false);
        }
        let id = ctxmenu::show_items(st.menu_owner, p, &items);
        let _ = ShowWindow(st.menu_owner, SW_HIDE);
        id
    };
    if id == 4 && wd.is_some() {
        let i = wd.unwrap();
        let k = format!("widget.{}.digital", st.w[i].id);
        shell::set_setting(&k, if digital(st.w[i].id) { "0" } else { "1" });
        paint(i);
        return;
    }
    if (1000..5000).contains(&id) && wd.is_some() {
        // Relógio Mundial: troca a cidade do lugar `slot`
        let (slot, r, k) = ((id / 1000 - 1) as usize, (id % 1000 / 100) as usize, (id % 100) as usize);
        if let Some((nome, tz)) = REGIOES.get(r).and_then(|(_, l)| l.get(k)) {
            let mut cs = cities();
            while cs.len() <= slot {
                cs.push(cs.last().map(|x| CityTz { name: x.name.clone(), tz: x.tz.clone() }).unwrap_or(CityTz { name: "Paris".into(), tz: "Romance Standard Time".into() }));
            }
            cs[slot] = CityTz { name: (*nome).into(), tz: (*tz).into() };
            let v: Vec<String> = cs.iter().map(|x| format!("{}|{}", x.name, x.tz)).collect();
            shell::set_setting("relogioCidades", &v.join(";"));
            paint(wd.unwrap());
        }
        return;
    }
    if id == 3 {
        let exe = format!("{}\\{}", shell::dir(), comum::nomes::EXE_WEATHER);
        shell::abrir(Some("open"), &exe, "--meu-local", &shell::dir(), SW_SHOWNORMAL);
    } else if (20..=22).contains(&id) && wd.is_some() {
        // outro tamanho: a mesma casa, ou a livre mais perto se não couber
        let i = wd.unwrap();
        let t = ['p', 'm', 'g'][(id - 20) as usize];
        if t != tamanho_de(&st.w[i]) {
            aplica_tamanho(i, t);
            shell::set_setting(&format!("widget.{}.tam", st.w[i].id), &t.to_string());
            position(i, false, false);
            save_cell(i);
            place_at_desktop(i);
            paint(i);
        }
    } else if id == 1 && wd.is_some() {
        let i = wd.unwrap();
        show(i, false);
        shell::set_setting(&format!("widget.{}.on", st.w[i].id), "0");
    } else if id == 2 {
        for w in st.w.iter_mut() {
            w.rc = -1;
        }
        for i in 0..st.w.len() {
            shell::set_setting(&format!("widget.{}", st.w[i].id), "");
            if st.w[i].on {
                position(i, true, true);
            }
        }
    } else if id >= 10 && ((id - 10) as usize) < st.w.len() {
        let i = (id - 10) as usize;
        let on = !st.w[i].on;
        show(i, on);
        shell::set_setting(&format!("widget.{}.on", st.w[i].id), if on { "1" } else { "0" });
    }
}
unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let st = s();
    let wd = of(h);
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            if let Some(i) = wd {
                if st.w[i].wnd == h {
                    paint(i);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_WINDOWPOSCHANGING => {
            // só nós mexemos na ordem: ficam sempre logo acima da mesa
            if !st.placing {
                let p = lp.0 as *mut WINDOWPOS;
                (*p).flags |= SWP_NOZORDER;
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_LBUTTONDOWN => {
            if let Some(i) = wd {
                st.drag = Some(i);
                let _ = GetCursorPos(&mut st.drag_start);
                let mut r = RECT::default();
                let _ = GetWindowRect(st.w[i].wnd, &mut r);
                st.win_start = POINT { x: r.left, y: r.top };
                st.dragging = false;
                SetCapture(h);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(d) = st.drag {
                if GetCapture() == h {
                    let mut cp = POINT::default();
                    let _ = GetCursorPos(&mut cp);
                    let (dx, dy) = (cp.x - st.drag_start.x, cp.y - st.drag_start.y);
                    // só vira arrastar depois de ~8 px: um clique com a mão tremendo mudava o widget de casa
                    let lim = 8.max(GetSystemMetrics(SM_CXDRAG) * 2);
                    if !st.dragging && (dx.abs() > lim || dy.abs() > lim) {
                        // começou a arrastar: por cima dos outros, sombra na casa atual
                        st.dragging = true;
                        st.moves.retain(|mv| mv.w != d);
                        place_at_desktop(d);
                        let g = grid_now(st.w[d].wnd);
                        st.target_rc = st.w[d].rc;
                        st.target_row = st.w[d].row;
                        st.w[d].rc = -1; // a casa dele fica livre enquanto arrasta
                        if st.target_rc < 0 {
                            (st.target_rc, st.target_row) = nearest(&g, d, st.win_start);
                        }
                        st.ghost_to = cell_px(&g, &st.w[d], st.target_rc, st.target_row);
                        st.gx = st.ghost_to.x as f64;
                        st.gy = st.ghost_to.y as f64;
                        paint_ghost(d);
                        st.placing = true;
                        let _ = SetWindowPos(st.ghost, st.w[d].back, st.gx as i32, st.gy as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                        st.placing = false;
                        animate(true);
                    }
                    if st.dragging {
                        let p = POINT { x: st.win_start.x + dx, y: st.win_start.y + dy };
                        move_win(d, p.x, p.y);
                        let g = grid_now(st.w[d].wnd);
                        (st.target_rc, st.target_row) = nearest(&g, d, p);
                        st.ghost_to = cell_px(&g, &st.w[d], st.target_rc, st.target_row);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if let Some(d) = st.drag {
                if m == WM_CAPTURECHANGED || GetCapture() == h {
                    st.drag = None;
                    let dragged = st.dragging;
                    st.dragging = false;
                    if m == WM_LBUTTONUP {
                        let _ = ReleaseCapture();
                    }
                    if dragged {
                        // encaixa na casa com a mola
                        st.w[d].rc = st.target_rc;
                        st.w[d].row = st.target_row;
                        save_cell(d);
                        let g = grid_now(st.w[d].wnd);
                        let to = cell_px(&g, &st.w[d], st.w[d].rc, st.w[d].row);
                        animate_to(d, to);
                        animate(true);
                    } else if m == WM_LBUTTONUP {
                        click(d);
                    }
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some(i) = wd {
                let mut cp = POINT::default();
                let _ = GetCursorPos(&mut cp);
                menu(Some(i), cp);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}
/// a mesa veio para a frente (Win+D, "mostrar a área de trabalho", clique na mesa): os widgets sobem na hora
unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW.0 || h.0.is_null() {
        return;
    }
    if mesa::is_desk_class(&class_of(h)) {
        let _ = PostMessageW(s().timer, WM_WG_DESK, WPARAM(0), LPARAM(0));
    }
}
fn reposition_all() {
    for i in 0..s().w.len() {
        if s().w[i].on {
            position(i, false, false);
            paint(i);
        }
    }
}
unsafe extern "system" fn timer_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let st = s();
    match m {
        WM_WG_FRAME => {
            ui::frame_ack(h, WM_WG_FRAME);
            frame();
            LRESULT(0)
        }
        WM_WG_DESK => {
            if st.drag.is_none() && (0..st.w.len()).any(|i| st.w[i].on && below_desktop(i)) {
                for i in 0..st.w.len() {
                    if st.w[i].on {
                        place_at_desktop(i);
                    }
                }
            }
            LRESULT(0)
        }
        WM_WX_READY => {
            for i in 0..st.w.len() {
                if st.w[i].kind == Kind::Weather || st.w[i].kind == Kind::Sun {
                    paint(i);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 1 => {
            let t = GetLocalTime();
            SetTimer(h, 1, 1000 - t.wMilliseconds as u32 + 5, None); // na virada do segundo
            let dark = ui::dark();
            let all = dark != st.dark || t.wMinute as i32 != st.last_minute;
            st.dark = dark;
            st.last_minute = t.wMinute as i32;
            // área de trabalho mudou (a barra de menus reservou a faixa de cima depois, ou o Dock mudou): reposiciona.
            // O Shell muda a área sem avisar todo mundo (os widgets ficavam por cima da barra de menus, 17/11/2026)
            let work = crate::principal::work_area_for(primary());
            if work != st.last_work && st.drag.is_none() && st.moves.is_empty() {
                st.last_work = work;
                reposition_all();
            }
            // ordem das janelas: todo segundo, só pelo primeiro widget ligado (barato: para no primeiro achado)
            let below = (0..st.w.len()).find(|&i| st.w[i].on).is_some_and(below_desktop);
            for i in 0..st.w.len() {
                if !st.w[i].on {
                    continue;
                }
                if below {
                    place_at_desktop(i);
                }
                if all || st.w[i].kind == Kind::Clock || st.w[i].kind == Kind::World {
                    paint(i);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 2 => {
            fetch();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            reposition_all();
            LRESULT(0)
        }
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETWORKAREA.0 => {
            reposition_all();
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}
unsafe extern "system" fn back_proc(h: HWND, m: u32, w_: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if m == WM_WINDOWPOSCHANGING && !s().placing {
        (*(l.0 as *mut WINDOWPOS)).flags |= SWP_NOZORDER;
    }
    DefWindowProcW(h, m, w_, l)
}
/// "Editar Widgets…" (menu da mesa e da Central): a lista dos widgets para ligar ou desligar, mesmo sem nenhum na tela
pub fn edit_menu(p: POINT) {
    if !s().w.is_empty() {
        menu(None, p);
    }
}
/// Ajustes > Mesa e Dock > Personalizar a Mesa liga/desliga cada widget (widget.<id>.on): segue o arquivo
pub fn settings_changed() {
    let st = s();
    // a cidade do tempo mudou (Tempo > Usar como Meu Local, ou "Editar Local…" do widget): busca já
    let (_, dlat, dlon) = cidade_padrao();
    let place = format!("{},{}", shell::setting("tempoLat", &dlat), shell::setting("tempoLon", &dlon));
    if place != st.last_place {
        let first = st.last_place.is_empty();
        st.last_place = place;
        if !first {
            fetch();
        }
    }
    for i in 0..st.w.len() {
        if st.w[i].wnd.0.is_null() {
            continue;
        }
        let want = shell::setting(&format!("widget.{}.on", st.w[i].id), ligado_padrao(st.w[i].kind)) != "0";
        if want != st.w[i].on {
            show(i, want);
        }
    }
}
fn lista() -> Vec<Widget> {
    vec![
        Widget::new(Kind::Weather, "tempo", "Tempo", MEDIUM, SMALL),
        Widget::new(Kind::Clock, "relogio", "Relógio", SMALL, SMALL),
        Widget::new(Kind::Calendar, "calendario", "Calendário", SMALL, SMALL),
        Widget::new(Kind::World, "mundial", "Relógio Mundial", MEDIUM, SMALL),
        Widget::new(Kind::Battery, "baterias", "Baterias", MEDIUM, SMALL),
        Widget::new(Kind::Sun, "sol", "Nascer do Sol", SMALL, SMALL),
    ]
}
pub fn create(hi: HINSTANCE) -> bool {
    let st = s();
    unsafe {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(back_proc), hInstance: hi, lpszClassName: w!("ShellWidgetFundo"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: hi, lpszClassName: w!("ShellWidget"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(timer_proc), hInstance: hi, lpszClassName: w!("ShellWidgetsRelogio"), ..Default::default() });
        st.timer = CreateWindowExW(WS_EX_TOOLWINDOW, w!("ShellWidgetsRelogio"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, hi, None).unwrap_or_default(); // recebe WM_DISPLAYCHANGE
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(back_proc), hInstance: hi, lpszClassName: w!("ShellWidgetSombra"), ..Default::default() });
        st.ghost = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("ShellWidgetSombra"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
        st.ghost_s.hwnd = st.ghost;
        st.menu_owner = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("ShellWidgetsRelogio"), w!(""), WS_POPUP, -32000, -32000, 1, 1, None, None, hi, None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(st.menu_owner, COLORREF(0), 0, LWA_ALPHA);
        apps::ours().push(st.menu_owner);
        apps::ours().push(st.ghost);
    }
    st.w = lista();
    st.dark = ui::dark();
    load_cache();
    for i in 0..st.w.len() {
        unsafe {
            let mut back = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("ShellWidgetFundo"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
            if back.0.is_null() {
                continue;
            }
            let glass = backdrop::attach(back);
            if !glass {
                let _ = DestroyWindow(back);
                back = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("ShellWidgetFundo"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, hi, None).unwrap_or_default();
                let corner = 2u32;
                let _ = DwmSetWindowAttribute(back, DWMWINDOWATTRIBUTE(33), &corner as *const _ as *const _, 4);
                ui::acrylic(back, if st.dark { 0x60201E1E } else { 0x30F6F6F6 });
            } else {
                let corner = 1u32;
                let _ = DwmSetWindowAttribute(back, DWMWINDOWATTRIBUTE(33), &corner as *const _ as *const _, 4);
            }
            let none = 0xFFFFFFFEu32;
            let _ = DwmSetWindowAttribute(back, DWMWINDOWATTRIBUTE(34), &none as *const _ as *const _, 4);
            let off: i32 = 1;
            let _ = DwmSetWindowAttribute(back, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
            let wnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("ShellWidget"), pc(&wz(st.w[i].name)), WS_POPUP, 0, 0, 10, 10, back, None, hi, None).unwrap_or_default();
            st.w[i].back = back;
            st.w[i].glass = glass;
            if wnd.0.is_null() {
                continue;
            }
            let _ = DwmSetWindowAttribute(wnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
            apps::ours().push(wnd);
            apps::ours().push(back);
            st.w[i].wnd = wnd;
            st.w[i].s.hwnd = wnd;
        }
        let t = shell::setting(&format!("widget.{}.tam", st.w[i].id), "");
        if let Some(ch) = t.chars().next() {
            aplica_tamanho(i, ch);
        }
        show(i, shell::setting(&format!("widget.{}.on", st.w[i].id), ligado_padrao(st.w[i].kind)) != "0");
    }
    unsafe {
        SetTimer(st.timer, 1, 1000, None);
        SetTimer(st.timer, 2, 15 * 60 * 1000, None);
        let _ = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
    }
    settings_changed(); // guarda o lugar atual do tempo
    fetch();
    std::thread::spawn(battery_thread); // só lê com o widget Baterias ligado
    log!("widgets: {} na mesa (tempo de {})", st.w.len(), city());
    true
}
pub fn areas() -> Vec<RECT> {
    s().w
        .iter()
        .filter(|w| w.on && !w.wnd.0.is_null() && unsafe { IsWindowVisible(w.wnd) }.as_bool())
        .map(|w| {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(w.wnd, &mut r);
            }
            r
        })
        .collect()
}
/// modo foto: os widgets ligados nas casas guardadas (ajustes.txt, só leitura), com o tempo do tempo.json. O vidro de
/// trás vira um véu translúcido (na foto não há o desfoque do DWM). `todos`: também os desligados.
pub fn foto(tela_w: f32, tela_h: f32, barra_h: f32, dock_h: f32, todos: bool) {
    let st = s();
    let k = ui::foto_scale();
    st.foto_k = k;
    st.foto_work = RECT { left: 0, top: (barra_h * k) as i32, right: (tela_w * k) as i32, bottom: ((tela_h - dock_h) * k) as i32 };
    st.w = lista();
    st.dark = ui::dark();
    load_cache();
    for i in 0..st.w.len() {
        let t = shell::setting(&format!("widget.{}.tam", st.w[i].id), "");
        if let Some(ch) = t.chars().next() {
            aplica_tamanho(i, ch);
        }
        st.w[i].on = todos || shell::setting(&format!("widget.{}.on", st.w[i].id), ligado_padrao(st.w[i].kind)) != "0"; // todos: mesmo os desligados
        if st.w[i].on {
            position(i, false, false);
        }
    }
    let g = grid_now(HWND::default());
    for i in 0..st.w.len() {
        if !st.w[i].on {
            continue;
        }
        let p = cell_px(&g, &st.w[i], st.w[i].rc, st.w[i].row);
        let (ww_, hh_, kind) = (st.w[i].w, st.w[i].h, st.w[i].kind);
        let mut surf = ui::GpuSurface { foto_pos: (p.x as f32, p.y as f32), ..Default::default() };
        let Some(dc) = ui::gpu_begin(&mut surf, (ww_ * k) as i32, (hh_ * k) as i32, k) else { continue };
        unsafe {
            // o vidro de trás (no Shell é o desfoque do DWM): um véu na tinta dele
            let est = ui::icon_style();
            let vidro = (est == "transparente" || est == "tingido") && !backdrop::current().reduce;
            let veu = if st.dark || vidro { c(0.12, 0.12, 0.13, 0.55) } else if kind == Kind::Clock { c(0.96, 0.95, 1.0, 0.55) } else { c(1.0, 1.0, 1.0, 0.0) };
            if let Ok(br) = dc.CreateSolidColorBrush(&veu, None) {
                dc.FillRoundedRectangle(&rr(rf(0.0, 0.0, ww_, hh_), widget_radius(), widget_radius()), &br);
            }
            draw_widget(&dc, kind, ww_, hh_, true);
        }
        ui::gpu_end(&mut surf);
    }
}
