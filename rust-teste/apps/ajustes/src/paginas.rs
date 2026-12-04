//! paginas.cpp (1ª parte): as páginas do Ajustes do Sistema, na ordem e com os nomes do macOS Sequoia (pt-BR). Cada uma
//! mostra e muda o equivalente do Windows; o que não tem como ser feito aqui abre a página do Windows.
#![allow(dead_code)]

use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use comum::cf;
use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::System::Registry::*;
use comum::windows::Win32::System::SystemInformation::GetLocalTime;
use comum::windows::Win32::System::Threading::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::modelo::*;
static ESTILO_PASSO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Sempre/Automático do estilo Escuro: distância das bolinhas à borda direita (x2, 16 bits cada), para o clique
static RADIOS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
use crate::sistema as sys;
use crate::{ask_text, bitmap_from_file, button_face, open_uri, push, rebuild, redraw, set_setting, setting, text, tile, window};

// cores dos quadradinhos (as do Ajustes do Mac)
pub const C_BLUE: u32 = 0x0A84FF;
pub const C_GREEN: u32 = 0x34C759;
pub const C_GRAY: u32 = 0x8E8E93;
pub const C_DARK: u32 = 0x2C2C2E;
pub const C_RED: u32 = 0xFF3B30;
pub const C_PINK: u32 = 0xFF2D55;
pub const C_INDIGO: u32 = 0x5856D6;
pub const C_PURPLE: u32 = 0xAF52DE;
pub const C_CYAN: u32 = 0x32ADE6;
pub const C_ORANGE: u32 = 0xFF9500;
pub const C_TEAL: u32 = 0x30B0C7;

pub fn gg_rgb(c: u32) -> Cor {
    col(((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0)
}
pub fn size_txt(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1000.0 {
        cf!(tr("%.2f TB"), gb / 1000.0)
    } else if gb >= 10.0 {
        cf!(tr("%.0f GB"), gb)
    } else {
        cf!(tr("%.1f GB"), gb)
    }
}
pub fn g1(c: u16) -> String {
    String::from_utf16_lossy(&[c])
}
/// fonte de título (SF Pro Display se houver)
pub fn display_fmt(size: f32, weight: DWRITE_FONT_WEIGHT) -> Option<IDWriteTextFormat> {
    let f = cjk::format(app2d::dw(), "SF Pro Display", weight, DWRITE_FONT_STYLE_NORMAL, size, "pt-br")?;
    unsafe {
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    }
    Some(f)
}

// ---- construtores de linhas
pub fn value(label: &str, v: impl Fn() -> String + 'static) -> Row {
    Row { kind: Kind::Value, label: label.into(), value: Some(Rc::new(v)), ..Default::default() }
}
pub fn value_s(label: &str, v: &str) -> Row {
    let v = v.to_string();
    value(label, move || v.clone())
}
pub fn toggle(label: &str, get: impl Fn() -> bool + 'static, set: impl Fn(bool) + 'static, detail: &str) -> Row {
    Row { kind: Kind::Toggle, label: label.into(), get: Some(Rc::new(get)), set: Some(Rc::new(set)), detail: detail.into(), ..Default::default() }
}
pub fn popup_v(label: &str, opts: Vec<String>, get: impl Fn() -> i32 + 'static, set: impl Fn(i32) + 'static) -> Row {
    Row { kind: Kind::Popup, label: label.into(), options: opts, get_idx: Some(Rc::new(get)), set_idx: Some(Rc::new(set)), ..Default::default() }
}
pub fn popup(label: &str, opts: &[&str], get: impl Fn() -> i32 + 'static, set: impl Fn(i32) + 'static) -> Row {
    popup_v(label, opts.iter().map(|s| s.to_string()).collect(), get, set)
}
pub fn slider(label: &str, mn: f32, mx: f32, get: impl Fn() -> f32 + 'static, set: impl Fn(f32) + 'static, min_g: &str, max_g: &str) -> Row {
    Row { kind: Kind::Slider, label: label.into(), min: mn, max: mx, get_f: Some(Rc::new(get)), set_f: Some(Rc::new(set)), min_glyph: min_g.into(), max_glyph: max_g.into(), ..Default::default() }
}
pub fn link(label: &str, click: impl Fn() + 'static, icon: u16, color: u32) -> Row {
    Row { kind: Kind::Link, label: label.into(), click: Some(Rc::new(click)), icon, icon_color: color, ..Default::default() }
}
pub fn link_v(label: &str, click: impl Fn() + 'static, icon: u16, color: u32, v: impl Fn() -> String + 'static) -> Row {
    Row { value: Some(Rc::new(v)), ..link(label, click, icon, color) }
}
pub fn uri(label: &str, u: &str, icon: u16, color: u32) -> Row {
    let u = u.to_string();
    link(label, move || open_uri(&u), icon, color)
}
pub fn button(label: &str, button: &str, click: impl Fn() + 'static, detail: &str) -> Row {
    Row { kind: Kind::Button, label: label.into(), button: button.into(), click: Some(Rc::new(click)), detail: detail.into(), ..Default::default() }
}
/// linha só de texto cinza (explicação)
pub fn note(t: &str) -> Row {
    let t = t.to_string();
    Row {
        kind: Kind::Custom,
        height: 38.0,
        draw: Some(Rc::new(move |c: &Ctx, rr: RectF| unsafe {
            let _ = c.note.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            text(c, &t, rf(rr.left + 10.0, rr.top + 9.0, rr.right - 10.0, rr.bottom), &c.note, c.text2);
            let _ = c.note.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        })),
        ..Default::default()
    }
}
pub fn g(rows: Vec<Row>, title: &str, sub: &str) -> Group {
    Group { rows, title: title.into(), subtitle: sub.into(), boxed: true }
}
pub fn g0(rows: Vec<Row>) -> Group {
    g(rows, "", "")
}
pub fn plain(r: Row) -> Group {
    Group { rows: vec![r], boxed: false, ..Default::default() }
}
fn btn_w(label: &str, tf: &IDWriteTextFormat) -> f32 {
    (crate::text_width(label, tf) + if crate::tahoe_on() { 28.0 } else { 22.0 }).max(60.0)
}
/// botões alinhados à direita, fora das caixas (ex.: "Avançado…", "Relatório do Sistema…")
pub fn buttons(bs: Vec<(&str, F0)>) -> Row {
    let bs: Rc<Vec<(String, F0)>> = Rc::new(bs.into_iter().map(|(a, b)| (a.to_string(), b)).collect());
    let b2 = bs.clone();
    Row {
        kind: Kind::Custom,
        height: 34.0,
        draw: Some(Rc::new(move |c: &Ctx, rr: RectF| {
            let mut right = rr.right;
            for (l, _) in bs.iter().rev() {
                let w_ = btn_w(l, &c.center);
                let b = if crate::tahoe_on() { rf(right - w_, rr.top + 4.0, right, rr.top + 30.0) } else { rf(right - w_, rr.top + 6.0, right, rr.top + 28.0) };
                button_face(c, b, l);
                right = b.left - 10.0;
            }
        })),
        click_at: Some(Rc::new(move |p: Ponto, rr: RectF| {
            let tf = crate::fmt_center();
            let mut right = rr.right;
            for (l, f) in b2.iter().rev() {
                let w_ = btn_w(l, &tf);
                if p.x >= right - w_ && p.x <= right && p.y >= rr.top + 4.0 && p.y <= rr.top + 30.0 {
                    f();
                    return;
                }
                right -= w_ + 10.0;
            }
        })),
        ..Default::default()
    }
}
pub fn f0(f: impl Fn() + 'static) -> F0 {
    Rc::new(f)
}
/// cabeçalho grande no topo de páginas como Wi-Fi e Bluetooth (ícone + título + descrição)
pub fn hero(glyph: u16, color: u32, title: &str, txt: &str) -> Row {
    let (title, txt) = (title.to_string(), txt.to_string());
    Row {
        kind: Kind::Custom,
        height: 112.0,
        draw: Some(Rc::new(move |c: &Ctx, rr: RectF| unsafe {
            let cx = (rr.left + rr.right) / 2.0;
            tile(c, rf(cx - 24.0, rr.top + 14.0, cx + 24.0, rr.top + 62.0), glyph, color, &symbol_for(&title));
            if let Some(tf) = display_fmt(15.0, DWRITE_FONT_WEIGHT_BOLD) {
                let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                text(c, &title, rf(rr.left + 10.0, rr.top + 66.0, rr.right - 10.0, rr.top + 86.0), &tf, c.text);
            }
            let _ = c.note.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = c.note.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            text(c, &txt, rf(rr.left + 40.0, rr.top + 87.0, rr.right - 40.0, rr.bottom), &c.note, c.text2);
            let _ = c.note.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = c.note.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        })),
        ..Default::default()
    }
}
pub fn custom(height: f32, draw: impl Fn(&Ctx, RectF) + 'static) -> Row {
    Row { kind: Kind::Custom, height, draw: Some(Rc::new(draw)), ..Default::default() }
}
pub fn on_click_at(mut r: Row, f: impl Fn(Ponto, RectF) + 'static) -> Row {
    r.click_at = Some(Rc::new(f));
    r
}
pub fn builder(f: fn() -> Page) -> Builder {
    Rc::new(f)
}
pub fn push_page(title: &str, f: fn() -> Page) {
    push(title, builder(f));
}
pub unsafe fn fill_ellipse(c: &Ctx, m: Ponto, r: f32, cor: Cor) {
    c.br.SetColor(&cor);
    c.rt.FillEllipse(&ell(m, r, r), &c.br);
}
pub unsafe fn fill_rr(c: &Ctx, r: RectF, rad: f32, cor: Cor) {
    c.br.SetColor(&cor);
    c.rt.FillRoundedRectangle(&comum::rr(r, rad, rad), &c.br);
}
pub unsafe fn stroke_rr(c: &Ctx, r: RectF, rad: f32, cor: Cor, w_: f32) {
    c.br.SetColor(&cor);
    c.rt.DrawRoundedRectangle(&comum::rr(r, rad, rad), &c.br, w_, None);
}
pub unsafe fn gradient(c: &Ctx, stops: &[(f32, Cor)], a: Ponto, b: Ponto) -> Option<ID2D1LinearGradientBrush> {
    let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: *c }).collect();
    let gs = c.rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
    c.rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b }, None, &gs).ok()
}
/// camada recortada num retângulo arredondado (PushLayer com a geometria)
pub unsafe fn push_round(c: &Ctx, r: RectF, rad: f32) -> bool {
    let Ok(g) = app2d::d2d().CreateRoundedRectangleGeometry(&comum::rr(r, rad, rad)) else { return false };
    let lp = D2D1_LAYER_PARAMETERS {
        contentBounds: rf(-1e7, -1e7, 1e7, 1e7),
        geometricMask: std::mem::ManuallyDrop::new(Some(g.cast().unwrap())),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: mat::ident(),
        opacity: 1.0,
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS_NONE,
    };
    c.rt.PushLayer(&lp, None);
    let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
    true
}
pub unsafe fn push_ellipse(c: &Ctx, m: Ponto, r: f32) -> bool {
    let Ok(g) = app2d::d2d().CreateEllipseGeometry(&ell(m, r, r)) else { return false };
    let lp = D2D1_LAYER_PARAMETERS {
        contentBounds: rf(-1e7, -1e7, 1e7, 1e7),
        geometricMask: std::mem::ManuallyDrop::new(Some(g.cast().unwrap())),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: mat::ident(),
        opacity: 1.0,
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS_NONE,
    };
    c.rt.PushLayer(&lp, None);
    let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
    true
}

// ---- reaproveitados por várias páginas
pub const MINUTES: [i32; 14] = [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 120, 180, 300, 0];
pub fn minute_labels(prefix: &str) -> Vec<String> {
    MINUTES
        .iter()
        .map(|&m| {
            if m == 0 {
                "Nunca".to_string()
            } else if m < 60 {
                cf!(tr("%ls%d minuto%ls"), tr(prefix), m, if m > 1 { "s" } else { "" })
            } else {
                cf!(tr("%ls%d hora%ls"), tr(prefix), m / 60, if m >= 120 { "s" } else { "" })
            }
        })
        .collect()
}
pub fn minute_index(m: i32) -> i32 {
    if m == 0 {
        return MINUTES.len() as i32 - 1;
    }
    MINUTES[..MINUTES.len() - 1].iter().position(|&x| x >= m).map(|x| x as i32).unwrap_or(MINUTES.len() as i32 - 2)
}
pub fn account_picture() -> Option<ID2D1Bitmap> {
    let p = sys::account_picture_path();
    if p.is_empty() {
        None
    } else {
        bitmap_from_file(p, 128)
    }
}

// ================= Conta
pub fn conta() -> Page {
    let mut p = Page::default();
    let head = custom(150.0, |c, rr| unsafe {
        let inf = sys::about();
        let cx = (rr.left + rr.right) / 2.0;
        let m = pt(cx, rr.top + 52.0);
        if let Some(pic) = account_picture() {
            if push_ellipse(c, m, 40.0) {
                c.rt.DrawBitmap(&pic, Some(&rf(m.x - 40.0, m.y - 40.0, m.x + 40.0, m.y + 40.0)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                c.rt.PopLayer();
            }
        } else {
            fill_ellipse(c, m, 40.0, col(0.6, 0.6, 0.63, 1.0));
        }
        if let Some(tf) = display_fmt(20.0, DWRITE_FONT_WEIGHT_BOLD) {
            let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            text(c, &inf.full_name, rf(rr.left, rr.top + 100.0, rr.right, rr.top + 126.0), &tf, c.text);
        }
        let _ = c.note.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        text(c, &format!("{} · {}", inf.user, inf.computer), rf(rr.left, rr.top + 126.0, rr.right, rr.top + 144.0), &c.note, c.text2);
        let _ = c.note.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    });
    p.groups.push(plain(head));
    p.groups.push(g0(vec![uri("Informações Pessoais", "ms-settings:yourinfo", 0xE77B, C_GRAY), uri("Início de Sessão e Segurança", "ms-settings:signinoptions", 0xE72E, C_GRAY), uri("E-mail e Contas", "ms-settings:emailandaccounts", '@' as u16, C_BLUE)]));
    p.groups.push(g0(vec![uri("Família", "ms-settings:family-group", 0xE716, C_BLUE), uri("Backup do Windows (OneDrive)", "ms-settings:backup", 0xE753, C_CYAN)]));
    p
}

// ================= Wi-Fi
unsafe fn wifi_marks(c: &Ctx, rr: RectF, x: f32, signal: i32, secure: bool, strong: f32, mid: f32) {
    let mut wk = c.text;
    wk.a *= if signal > 66 {
        1.0
    } else if signal > 33 {
        strong
    } else {
        mid
    };
    text(c, &g1(0xE701), rf(x - 18.0, rr.top, x, rr.bottom), &c.glyph_small, wk);
    if secure {
        text(c, &g1(0xE72E), rf(x - 40.0, rr.top, x - 22.0, rr.bottom), &c.glyph_small, c.text);
    }
}
pub fn wifi() -> Page {
    let mut p = Page::default();
    let st = sys::radio_state(sys::RADIO_WIFI);
    if !sys::wifi_present() && st == -1 {
        p.groups.push(plain(hero(0xE701, C_BLUE, "Wi\u{2011}Fi", "Nenhum adaptador de Wi\u{2011}Fi foi encontrado neste computador. A conexão de rede está em Rede.")));
        p.groups.push(g0(vec![link("Rede", || open_uri("ms-settings:network"), 0xE774, C_BLUE)]));
        return p;
    }
    // como no macOS 26: ícone, título com a explicação embaixo e a chave à direita
    let mut t = toggle("Wi\u{2011}Fi", || sys::radio_state(sys::RADIO_WIFI) == 1, |on| sys::set_radio(sys::RADIO_WIFI, on), "Configure o Wi\u{2011}Fi para conectar este computador à internet sem fio. Ligue o Wi\u{2011}Fi e escolha uma rede.");
    t.icon = 0xE701;
    t.icon_color = C_BLUE;
    t.height = 64.0;
    let cur = sys::wifi_current();
    let mut top = g0(vec![t]);
    if !cur.is_empty() && st != 0 {
        // rede atual: nome, "● Conectado" em verde, cadeado, sinal e Detalhes…
        let (mut sig, mut sec) = (100, true);
        for n in sys::wifi_networks() {
            if n.connected {
                sig = n.signal;
                sec = n.secure;
            }
        }
        let cur2 = cur.clone();
        let r = custom(54.0, move |c, rr| unsafe {
            text(c, &cur2, rf(rr.left + 10.0, rr.top + 7.0, rr.right - 160.0, rr.top + 27.0), &c.body, c.text);
            fill_ellipse(c, pt(rr.left + 15.0, rr.top + 37.0), 4.5, col(0.2, 0.78, 0.35, 1.0));
            text(c, "Conectado", rf(rr.left + 25.0, rr.top + 27.0, rr.right - 160.0, rr.top + 47.0), &c.note, c.text2);
            let cy = (rr.top + rr.bottom) / 2.0;
            let b = rf(rr.right - 10.0 - 96.0, cy - 13.0, rr.right - 10.0, cy + 13.0);
            button_face(c, b, "Detalhes…");
            wifi_marks(c, rr, b.left - 12.0, sig, sec, 0.75, 0.5);
        });
        top.rows.push(on_click_at(r, |p, rr| {
            if p.x > rr.right - 110.0 {
                open_uri("ms-settings:network-wifi");
            }
        }));
    }
    p.groups.push(top);
    if st == 0 {
        return p;
    }
    let (mut known, mut other) = (g(vec![], "Redes Conhecidas", ""), g(vec![], "Outras Redes", ""));
    for n in sys::wifi_networks() {
        if n.connected {
            continue;
        }
        let (ssid, secure, is_known, signal) = (n.ssid.clone(), n.secure, n.known, n.signal);
        let s2 = ssid.clone();
        let r = custom(42.0, move |c, rr| unsafe {
            text(c, &s2, rf(rr.left + 30.0, rr.top, rr.right - 80.0, rr.bottom), &c.body, c.text);
            wifi_marks(c, rr, rr.right - 12.0, signal, secure, 0.7, 0.45);
        });
        let r = on_click_at(r, move |_, _| {
            if is_known || !secure {
                sys::wifi_connect(&ssid, "", secure);
                rebuild();
                return;
            }
            let s3 = ssid.clone();
            ask_text(&format!("{}{}{}", tr("A rede Wi\u{2011}Fi “"), ssid, tr("” requer uma senha.")), "", "Conectar", true, Rc::new(move |pw: String| {
                sys::wifi_connect(&s3, &pw, true);
                rebuild();
            }), "");
        });
        if is_known {
            known.rows.push(r);
        } else {
            other.rows.push(r);
        }
    }
    if !known.rows.is_empty() {
        p.groups.push(known);
    }
    if !other.rows.is_empty() {
        p.groups.push(other);
    }
    if !cur.is_empty() {
        p.groups.push(g0(vec![button(&format!("{}{}”", tr("Desconectar de “"), cur), "Desconectar", || {
            sys::wifi_disconnect();
            rebuild();
        }, "")]));
    }
    p.groups.push(plain(buttons(vec![("Avançado…", f0(|| open_uri("ms-settings:network-wifisettings")))])));
    p
}

// ================= Bluetooth
pub fn bluetooth() -> Page {
    let mut p = Page::default();
    let st = sys::radio_state(sys::RADIO_BT);
    if st == -1 {
        p.groups.push(plain(hero(0xE702, C_BLUE, "Bluetooth", "Nenhum adaptador Bluetooth foi encontrado neste computador.")));
        return p;
    }
    let name = sys::about().computer.clone();
    let mut t = toggle("Bluetooth", || sys::radio_state(sys::RADIO_BT) == 1, |on| sys::set_radio(sys::RADIO_BT, on), "Conecte acessórios para ouvir música, digitar e jogar.");
    t.icon = 0xE702;
    t.icon_color = C_BLUE;
    let mut top = g0(vec![t]);
    if st == 1 {
        top.rows.push(note(&format!("{}{}{}", tr("Este computador está detectável como “"), name, tr("” enquanto os ajustes do Bluetooth estão abertos."))));
    }
    p.groups.push(top);
    if st == 0 {
        return p;
    }
    let mut mine = g(vec![], "Meus Dispositivos", "");
    for d in sys::bluetooth_devices() {
        // ícone pelo tipo (classe Bluetooth: periférico = mouse/teclado, áudio = fone), nome e o estado embaixo, (i) à direita
        let (nm, con, cls) = (d.name.clone(), d.connected, d.cls);
        let r = custom(52.0, move |c, rr| unsafe {
            let (major, minor) = ((cls >> 8) & 0x1F, (cls >> 2) & 0x3F);
            let gl = match major {
                4 => 0xE7F6,
                5 => {
                    if minor & 0x10 != 0 {
                        0xE765
                    } else {
                        0xE962
                    }
                }
                2 => 0xE8EA,
                _ => 0xE702,
            };
            text(c, &g1(gl), rf(rr.left + 10.0, rr.top, rr.left + 36.0, rr.bottom), &c.glyph, c.text2);
            text(c, &nm, rf(rr.left + 46.0, rr.top + 7.0, rr.right - 50.0, rr.top + 27.0), &c.body, c.text);
            text(c, if con { "Conectado" } else { "Não Conectado" }, rf(rr.left + 46.0, rr.top + 27.0, rr.right - 50.0, rr.top + 45.0), &c.note, c.text2);
            let (cx, cy) = (rr.right - 22.0, (rr.top + rr.bottom) / 2.0);
            c.br.SetColor(&c.text2);
            c.rt.DrawEllipse(&ell(pt(cx, cy), 9.0, 9.0), &c.br, 1.2, None);
            text(c, "i", rf(cx - 9.0, cy - 9.0, cx + 9.0, cy + 9.0), &c.center, c.text2);
        });
        mine.rows.push(on_click_at(r, |_, _| open_uri("ms-settings:bluetooth")));
    }
    if mine.rows.is_empty() {
        mine.rows.push(note("Nenhum dispositivo emparelhado."));
    }
    p.groups.push(mine);
    p.groups.push(g(vec![button("Novo dispositivo", "Adicionar…", || {
        let s = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
        shell_open(&format!("{s}\\System32\\DevicePairingWizard.exe"), None);
    }, "")], "Dispositivos Próximos", ""));
    p.groups.push(plain(buttons(vec![("Avançado…", f0(|| open_uri("ms-settings:bluetooth")))])));
    p
}

// ================= Rede
fn rede_detalhe(n: &sys::NetIf) -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![value_s("Status", if n.up { "Conectado" } else { "Não conectado" }), value_s("Tipo", &n.kind), value_s("Endereço IP", if n.ip.is_empty() { "—" } else { &n.ip })]));
    p.groups.push(plain(buttons(vec![("Ajustes do Adaptador…", f0(|| open_uri("ms-settings:network-advancedsettings")))])));
    p
}
pub fn rede() -> Page {
    let mut p = Page::default();
    let mut ifs = g0(vec![]);
    for n in sys::interfaces() {
        let (n1, up) = (n.clone(), n.up);
        let gl = if n.kind == "Ethernet" { 0xE839 } else { 0xE701 };
        ifs.rows.push(link_v(&n.name, move || {
            let n2 = n1.clone();
            push(&n1.name, Rc::new(move || rede_detalhe(&n2)));
        }, gl, C_BLUE, move || if up { "Conectado".into() } else { "Não conectado".into() }));
    }
    if ifs.rows.is_empty() {
        ifs.rows.push(note("Nenhum adaptador de rede encontrado."));
    }
    p.groups.push(ifs);
    p.groups.push(g(vec![uri("Firewall", "windowsdefender://network", 0xE83D, C_RED), uri("VPN", "ms-settings:network-vpn", 0xE705, C_BLUE), uri("Proxies", "ms-settings:network-proxy", 0xE774, C_GRAY)], "Outros Serviços", ""));
    p
}

// ================= Energia / Bateria
fn set_toggle(k: &'static str, def: &'static str) -> (impl Fn() -> bool, impl Fn(bool)) {
    (move || setting(k, def) != "0", move |v: bool| set_setting(k, if v { "1" } else { "0" }))
}
pub fn energia() -> Page {
    let mut p = Page::default();
    if let Some((pct, charging)) = sys::has_battery() {
        p.groups.push(g0(vec![value_s("Nível da Bateria", &cf!(tr("%d%%%ls"), pct, if charging { tr(" (carregando)") } else { String::new() }))]));
    }
    p.groups.push(g0(vec![popup("Modo de Energia", &["Economia de Energia", "Equilibrado", "Melhor Desempenho"], sys::power_mode, sys::set_power_mode)]));
    p.groups.push(g0(vec![
        popup_v("Desligar a tela quando inativo", minute_labels("Após "), || minute_index(sys::display_off_minutes()), |i| sys::set_display_off_minutes(MINUTES[i as usize])),
        popup_v("Repousar quando inativo", minute_labels("Após "), || minute_index(sys::sleep_minutes()), |i| sys::set_sleep_minutes(MINUTES[i as usize])),
    ]));
    // App Nap do Mac (shell\memoria.cpp): o Shell põe no modo eficiência do Windows quem está fora de vista
    let (a, b) = set_toggle("app_nap", "1");
    p.groups.push(g0(vec![toggle("Soneca de Apps", a, b, "Programas com todas as janelas escondidas, minimizadas ou cobertas por 30 segundos passam a gastar menos processador, como o App Nap do Mac. Voltam ao normal assim que aparecem. Não vale para o que está tocando ou gravando som.")]));
    // Modo Jogo do Mac (shell\jogo.cpp): jogo na frente → o Shell desliga o que mais pesa até o jogo fechar
    let (a, b) = set_toggle("modo_jogo", "1");
    p.groups.push(g0(vec![toggle("Modo Jogo", a, b, "Quando um jogo vem para a frente, o WacOS desliga o vidro real, os efeitos que acompanham o mouse e os Cantos Ativos e passa a usar menos processador, até o jogo fechar. Jogos que não forem reconhecidos podem ser postos em jogos.txt, na pasta de ajustes.")]));
    p.groups.push(plain(buttons(vec![("Opções de Energia…", f0(|| open_uri("ms-settings:powersleep")))])));
    p
}

// ================= Geral
pub fn sobre() -> Page {
    let i = sys::about();
    let mut p = Page::default();
    let model = if i.model.is_empty() { "PC".to_string() } else { i.model.clone() };
    let head = custom(150.0, move |c, rr| unsafe {
        let cx = (rr.left + rr.right) / 2.0;
        // monitor desenhado (no lugar da foto do Mac)
        let scr = rf(cx - 52.0, rr.top + 14.0, cx + 52.0, rr.top + 80.0);
        fill_rr(c, scr, 5.0, col(0.12, 0.12, 0.13, 1.0));
        if let Some(lg) = gradient(c, &[(0.0, col(0.24, 0.55, 0.95, 1.0)), (1.0, col(0.55, 0.32, 0.85, 1.0))], pt(scr.left, scr.top), pt(scr.right, scr.bottom)) {
            c.rt.FillRoundedRectangle(&comum::rr(rf(scr.left + 3.0, scr.top + 3.0, scr.right - 3.0, scr.bottom - 3.0), 3.0, 3.0), &lg);
        }
        c.br.SetColor(&if c.dark { col(0.6, 0.6, 0.62, 1.0) } else { col(0.72, 0.72, 0.74, 1.0) });
        c.rt.FillRectangle(&rf(cx - 8.0, scr.bottom, cx + 8.0, scr.bottom + 12.0), &c.br);
        c.rt.FillRoundedRectangle(&comum::rr(rf(cx - 24.0, scr.bottom + 11.0, cx + 24.0, scr.bottom + 15.0), 2.0, 2.0), &c.br);
        if let Some(tf) = display_fmt(20.0, DWRITE_FONT_WEIGHT_BOLD) {
            let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            text(c, &model, rf(rr.left, rr.top + 102.0, rr.right, rr.top + 128.0), &tf, c.text);
        }
    });
    p.groups.push(plain(head));
    p.groups.push(g0(vec![value_s("Nome", &i.computer), value_s("Processador", &i.cpu), value_s("Memória", &i.ram), value_s("Gráficos", &i.gpu)]));
    // Experimental > "Ocultar menções ao Windows" (issue #159): sem a linha do Windows e da compilação
    if crate::setting("ocultar_windows", "0") != "1" {
        p.groups.push(g(vec![value_s("Windows", &i.windows), value_s("Compilação", &i.build)], "Sistema", ""));
    }
    let mode = sys::current_resolution();
    p.groups.push(g(vec![button("Tela", "Ajustes de Telas…", || crate::select_side_id("telas"), &cf!("%d × %d", mode.w, mode.h))], "Telas", ""));
    let mut disks = Vec::new();
    for d in sys::disks() {
        let name = if d.label.is_empty() { d.root.clone() } else { format!("{} ({})", d.label, &d.root[..2]) };
        disks.push(button(&name, "Ajustes de Armazenamento…", || push_page("Armazenamento", armazenamento), &format!("{}{}{}", size_txt(d.free), tr(" disponíveis de "), size_txt(d.total))));
    }
    if !disks.is_empty() {
        p.groups.push(g(disks, "Armazenamento", ""));
    }
    // o que o "Sobre Este Mac" do menu da Apple mostra (sobre_mac=, src\shell\sobre.cpp): este PC ou o Mac Studio de enfeite
    p.groups.push(g(vec![
        popup("Sobre Este Mac mostra", &["Este PC", "Mac Studio"], || (setting("sobre_mac", "pc") == "macstudio") as i32, |i| set_setting("sobre_mac", if i == 1 { "macstudio" } else { "pc" })),
        note("A janela do menu da Apple: os dados reais deste computador ou um Mac Studio de enfeite."),
    ], "Menu da Apple", ""));
    p.groups.push(plain(buttons(vec![("Relatório do Sistema…", f0(|| {
        shell_open("msinfo32.exe", None);
    }))])));
    p
}
pub fn armazenamento() -> Page {
    let mut p = Page::default();
    for d in sys::disks() {
        let name = format!("{} ({})", if d.label.is_empty() { tr("Disco Local") } else { d.label.clone() }, &d.root[..2]);
        let (total, free) = (d.total, d.free);
        let r = custom(84.0, move |c, rr| unsafe {
            text(c, &name, rf(rr.left + 12.0, rr.top + 10.0, rr.right - 12.0, rr.top + 28.0), &c.bold, c.text);
            text(c, &format!("{}{}{}", size_txt(total - free), tr(" usados de "), size_txt(total)), rf(rr.left + 12.0, rr.top + 28.0, rr.right - 12.0, rr.top + 44.0), &c.note, c.text2);
            let bar = rf(rr.left + 12.0, rr.top + 52.0, rr.right - 12.0, rr.top + 66.0);
            fill_rr(c, bar, 4.0, if c.dark { col(1.0, 1.0, 1.0, 0.1) } else { col(0.0, 0.0, 0.0, 0.07) });
            let k = if total > 0 { (total - free) as f32 / total as f32 } else { 0.0 };
            fill_rr(c, rf(bar.left, bar.top, bar.left + (bar.right - bar.left) * k, bar.bottom), 4.0, col(1.0, 0.62, 0.04, 1.0));
        });
        p.groups.push(g0(vec![r]));
    }
    p.groups.push(plain(buttons(vec![("Recomendações…", f0(|| open_uri("ms-settings:storagesense")))])));
    p
}

// ---- Atualização do WacOS pelo GitHub (tools\atualizar-github.ps1). Ao abrir a página o Ajustes confere sozinho,
// numa thread, a versão instalada (bin\versao.txt), a mais nova publicada e os commits que faltam; o botão só
// aparece quando há o que instalar e roda o mesmo script, que baixa e troca só o que mudou.
#[derive(Clone, Default)]
struct Upd {
    state: i32, // 0 nada, 1 procurando, 2 pronto
    atual: String,
    novo: String,
    data: String,
    erro: String,
    faltam: Vec<String>,
}
static UPD: Mutex<Option<Upd>> = Mutex::new(None);
pub fn bin_dir() -> String {
    exe_dir().to_string_lossy().to_string()
}
/// a instalação que o GitHub atualiza. A edição em Rust (Programs\WacOS-Rust) não tem tools\: quem atualiza é a
/// instalação normal (Programs\WacOS), que traz as duas edições na mesma release; o WacOSSetup --atualizar dela volta
/// para o C++, atualiza, atualiza o Rust e troca de volta (issue #238: aqui ficava "desconhecida" e "não deu para conferir")
fn upd_root() -> String {
    let b = bin_dir();
    let root = b.rsplit_once('\\').map(|x| x.0.to_string()).unwrap_or(b);
    if std::path::Path::new(&format!("{root}\\tools\\atualizar-github.ps1")).exists() {
        return root;
    }
    match std::env::var("LOCALAPPDATA") {
        Ok(l) if std::path::Path::new(&format!("{l}\\Programs\\WacOS\\tools\\atualizar-github.ps1")).exists() => format!("{l}\\Programs\\WacOS"),
        _ => root,
    }
}
fn upd_script() -> String {
    format!("{}\\tools\\atualizar-github.ps1", upd_root())
}
/// roda escondido e espera (código de saída)
pub fn run_hidden(cmd: &str, wait_ms: u32) -> u32 {
    let mut c = wz(cmd);
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        if CreateProcessW(PCWSTR::null(), PWSTR(c.as_mut_ptr()), None, None, false, CREATE_NO_WINDOW, None, PCWSTR::null(), &si, &mut pi).is_err() {
            return 1;
        }
        let r = WaitForSingleObject(pi.hProcess, wait_ms);
        if r == WAIT_TIMEOUT && wait_ms >= 45000 {
            let _ = TerminateProcess(pi.hProcess, 1);
        }
        let mut code = 1u32;
        let _ = GetExitCodeProcess(pi.hProcess, &mut code);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        code
    }
}
fn upd_check() {
    {
        let mut u = UPD.lock().unwrap();
        let st = u.get_or_insert_with(Upd::default);
        if st.state == 1 {
            return;
        }
        st.state = 1;
    }
    std::thread::spawn(|| {
        let mut u = Upd { state: 2, ..Default::default() };
        if !std::path::Path::new(&upd_script()).exists() {
            // issue #326: só a edição em Rust instalada (sem a instalação normal e o script dela): a versão vem do
            // bin\versao.txt e a mais nova direto do GitHub
            let versao = std::fs::read_to_string(format!("{}\\versao.txt", bin_dir())).unwrap_or_default();
            u.atual = versao.trim_start_matches('\u{feff}').lines().next().unwrap_or("").trim().to_string();
            match comum::rede::get("api.github.com", "/repos/renzyxx/WacOS/releases/latest", "WacOS", 4 << 20) {
                Some(b) => {
                    let j = String::from_utf8_lossy(&b).to_string();
                    u.novo = comum::rede::json_field(&j, "tag_name");
                    let d = comum::rede::json_field(&j, "published_at");
                    if d.len() >= 10 {
                        u.data = format!("{}/{}/{}", &d[8..10], &d[5..7], &d[0..4]);
                    }
                }
                None => u.erro = tr("não deu para conferir agora"),
            }
            if u.novo.is_empty() && u.erro.is_empty() {
                u.erro = tr("não deu para conferir agora");
            }
            *UPD.lock().unwrap() = Some(u);
            rebuild();
            return;
        }
        let f = std::env::temp_dir().join(format!("wac{:x}.tmp", unsafe { GetTickCount() }));
        let f = f.to_string_lossy().to_string();
        let cmd = format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\" -Verificar -Saida \"{f}\" -Bin \"{}\\bin\"", upd_script(), upd_root());
        run_hidden(&cmd, 45000); // rede parada: encerra o script
        match std::fs::read(&f) {
            Ok(b) => {
                let s = String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string();
                for l in s.lines() {
                    let l = l.trim_end_matches('\r').trim_start_matches('\u{feff}');
                    if let Some(v) = l.strip_prefix("atual=") {
                        u.atual = v.into();
                    } else if let Some(v) = l.strip_prefix("novo=") {
                        u.novo = v.into();
                    } else if let Some(v) = l.strip_prefix("data=") {
                        u.data = v.into();
                    } else if let Some(v) = l.strip_prefix("erro=") {
                        u.erro = v.into();
                    } else if let Some(v) = l.strip_prefix("commit=") {
                        u.faltam.push(v.into());
                    }
                }
            }
            Err(_) => u.erro = tr("não deu para conferir agora"),
        }
        let _ = std::fs::remove_file(&f);
        if u.novo.is_empty() && u.erro.is_empty() {
            u.erro = tr("não deu para conferir agora");
        }
        *UPD.lock().unwrap() = Some(u);
        rebuild();
    });
}
use comum::windows::Win32::System::SystemInformation::GetTickCount;
pub fn atualizacao() -> Page {
    let i = sys::about();
    let mut p = Page::default();
    let mut u = UPD.lock().unwrap().clone().unwrap_or_default();
    if u.state == 0 {
        if crate::modo_foto() {
            u = Upd { state: 2, atual: "build-32".into(), novo: "build-32".into(), data: "23/11/2026".into(), ..Default::default() }; // a foto não sai para a rede
        } else {
            upd_check();
            u.state = 1;
        }
    }
    let tem = u.state == 2 && !u.novo.is_empty() && u.novo != u.atual;
    let mut rows = vec![
        value_s("Versão instalada", &if u.atual.is_empty() { tr(if u.state == 2 { "desconhecida" } else { "Procurando…" }) } else { u.atual.clone() }),
        value_s("Versão mais nova", &if u.state == 1 {
            tr("Procurando…")
        } else if !u.erro.is_empty() {
            u.erro.clone()
        } else {
            format!("{}{}", u.novo, if u.data.is_empty() { String::new() } else { format!(" ({})", u.data) })
        }),
    ];
    if tem {
        let label = if u.faltam.is_empty() { tr("Há uma versão nova do WacOS.") } else { format!("{}{}", u.faltam.len(), tr(if u.faltam.len() == 1 { " mudança para instalar." } else { " mudanças para instalar." })) };
        rows.push(button(&label, "Atualizar Agora", || {
            // o instalador do WacOS (WacOSSetup.exe, na pasta da instalação): baixa, confere e instala, com janela própria
            let setup = format!("{}\\WacOSSetup.exe", upd_root());
            if !std::path::Path::new(&upd_script()).exists() {
                // issue #326: sem a instalação normal, a página da versão nova (o WacOS-Rust.zip está nela)
                shell_open("https://github.com/renzyxx/WacOS/releases/latest", None);
                return;
            }
            if std::path::Path::new(&setup).exists() {
                shell_open(&setup, Some("--atualizar"));
                return;
            }
            let mut c = wz(&format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"", upd_script()));
            let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            unsafe {
                if CreateProcessW(PCWSTR::null(), PWSTR(c.as_mut_ptr()), None, None, false, CREATE_NEW_CONSOLE, None, PCWSTR::null(), &si, &mut pi).is_ok() {
                    let _ = CloseHandle(pi.hThread);
                    let _ = CloseHandle(pi.hProcess);
                }
            }
        }, ""));
    } else if u.state == 2 && u.erro.is_empty() {
        rows.push(note(&tr("O WacOS está atualizado.")));
    }
    rows.push(button("Confere de novo no GitHub.", "Procurar Atualizações", || {
        if let Some(u) = UPD.lock().unwrap().as_mut() {
            u.state = 0;
        }
        rebuild();
    }, ""));
    p.groups.push(g(rows, "WacOS", ""));
    let (a, b) = set_toggle("avisar_atualizacao", "1");
    let (a2, b2) = set_toggle("atualizacao_automatica", "0");
    p.groups.push(g0(vec![
        toggle("Avisar quando houver atualização", a, b, "O WacOS confere o GitHub ao entrar e a cada 6 horas e mostra uma notificação quando sai uma versão nova."),
        toggle("Instalar atualizações automaticamente", a2, b2, "Quando sai uma versão nova no GitHub, o WacOS baixa e instala sozinho, mantendo seus ajustes. Ele fecha e abre de novo para aplicar."),
    ]));
    if tem && !u.faltam.is_empty() {
        let mut ch: Vec<Row> = u.faltam.iter().take(15).map(|f| note(&format!("• {f}"))).collect();
        if u.faltam.len() > 15 {
            ch.push(note(&format!("… +{}", u.faltam.len() - 15)));
        }
        p.groups.push(g(ch, "O que falta", ""));
    }
    p.groups.push(g(vec![button("O Windows Update cuida das atualizações deste computador.", "Abrir o Windows Update…", || open_uri("ms-settings:windowsupdate"), "")], "Windows", ""));
    p.groups.push(g0(vec![value_s("Instalado", &format!("{} ({})", i.windows, i.build)), link("Atualizações Automáticas", || open_uri("ms-settings:windowsupdate-options"), 0, 0)]));
    p
}
pub fn inicio() -> Page {
    let mut p = Page::default();
    let mut gr = g(vec![], "Abrir ao Iniciar Sessão", "Estes itens abrem automaticamente quando você inicia a sessão.");
    for s in sys::startup_items() {
        let (n1, n2) = (s.name.clone(), s.name.clone());
        gr.rows.push(toggle(&s.name, move || sys::startup_items().iter().find(|x| x.name == n1).map(|x| x.enabled).unwrap_or(false), move |on| sys::set_startup_enabled(&n2, on), ""));
    }
    if gr.rows.is_empty() {
        gr.rows.push(note("Nenhum item."));
    }
    p.groups.push(gr);
    p.groups.push(plain(buttons(vec![("Mais Itens…", f0(|| open_uri("ms-settings:startupapps")))])));
    p
}
pub fn data_hora() -> Page {
    use comum::windows::Win32::Globalization::*;
    use comum::windows::Win32::System::Time::*;
    let mut p = Page::default();
    let mut tz = TIME_ZONE_INFORMATION::default();
    unsafe {
        GetTimeZoneInformation(&mut tz);
    }
    let zone = from_w(&tz.StandardName);
    p.groups.push(g0(vec![
        value("Data e hora", || unsafe {
            let st = GetLocalTime();
            let (mut d, mut t) = ([0u16; 64], [0u16; 32]);
            GetDateFormatEx(PCWSTR::null(), DATE_LONGDATE, Some(&st), PCWSTR::null(), Some(&mut d), PCWSTR::null());
            GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut t));
            format!("{}, {}", from_w(&d), from_w(&t))
        }),
        value_s("Fuso horário", &zone),
    ]));
    p.groups.push(plain(buttons(vec![("Ajustar…", f0(|| open_uri("ms-settings:dateandtime")))])));
    p
}

// ================= O próprio WacOS (Geral): abrir ao entrar no Windows, pastas no Finder, desligar
// A tarefa agendada "WacOS" (a mesma do instalador e do docs\iniciar-com-windows.ps1) abre o Shell no login.
fn shell_auto_start() -> bool {
    run_hidden("schtasks.exe /Query /TN WacOS", 5000) == 0
}
/// lido uma vez, numa thread (o schtasks a cada desenho travava a rolagem); o clique muda o guardado na hora
static AUTO_START: AtomicI32 = AtomicI32::new(-1); // -1 não lido, -2 lendo, 0/1
fn shell_auto_start_cached() -> bool {
    if crate::modo_foto() {
        return true;
    }
    if AUTO_START.compare_exchange(-1, -2, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        std::thread::spawn(|| {
            AUTO_START.store(shell_auto_start() as i32, Ordering::SeqCst);
            rebuild();
        });
    }
    AUTO_START.load(Ordering::SeqCst) == 1
}
fn set_shell_auto_start_async(on: bool) {
    AUTO_START.store(on as i32, Ordering::SeqCst);
    std::thread::spawn(move || {
        set_shell_auto_start(on);
        AUTO_START.store(shell_auto_start() as i32, Ordering::SeqCst);
        rebuild();
    });
}
fn b64(bytes: &[u8]) -> String {
    const B: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for ch in bytes.chunks(3) {
        let v = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        s.push(B[(v >> 18 & 63) as usize] as char);
        s.push(B[(v >> 12 & 63) as usize] as char);
        s.push(if ch.len() > 1 { B[(v >> 6 & 63) as usize] as char } else { '=' });
        s.push(if ch.len() > 2 { B[(v & 63) as usize] as char } else { '=' });
    }
    s
}
fn set_shell_auto_start(on: bool) {
    if !on {
        run_hidden("schtasks.exe /Delete /TN WacOS /F", 15000);
        return;
    }
    // texto entre aspas simples do PowerShell: a aspa simples dobra (pasta de um usuário como O'Brien)
    let lit = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let exe = format!("{}\\WacOSShell.exe", bin_dir());
    // ao fazer logon, só para este usuário, sem administrador
    let ps = format!("$u = $env:USERDOMAIN + '\\' + $env:USERNAME; Register-ScheduledTask -TaskName WacOS -Force -Action (New-ScheduledTaskAction -Execute {} -WorkingDirectory {}) -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $u) -Settings (New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 4 -MultipleInstances IgnoreNew) -Principal (New-ScheduledTaskPrincipal -UserId $u -LogonType Interactive -RunLevel Limited) | Out-Null", lit(&exe), lit(&bin_dir()));
    // codificado (-EncodedCommand: UTF-16 em base64), sem aspas na linha de comando (PR #17)
    let bytes: Vec<u8> = ps.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    run_hidden(&format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -EncodedCommand {}", b64(&bytes)), 30000);
}
// "Abrir no lugar da área de trabalho do Windows" (issue #39): o WacOSShell vira o shell do Windows deste usuário
const WINLOGON_K: &str = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon";
fn reg_get_sz(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut cb = 2048u32;
    let (k, n) = (wz(key), wz(name));
    unsafe {
        RegGetValueW(root, pc(&k), pc(&n), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut cb)).ok().ok()?;
    }
    Some(from_w(&b))
}
fn reg_set_sz(root: HKEY, key: &str, name: &str, v: &str) {
    let (k, n, d) = (wz(key), wz(name), wz(v));
    unsafe {
        let _ = RegSetKeyValueW(root, pc(&k), pc(&n), REG_SZ.0, Some(d.as_ptr() as *const c_void), (d.len() * 2) as u32);
    }
}
pub fn shell_do_windows() -> bool {
    reg_get_sz(HKEY_CURRENT_USER, WINLOGON_K, "Shell").map(|v| {
        let v = v.to_lowercase();
        v.contains("wacosshell.exe") || v.contains("sequoiashell.exe")
    }) == Some(true)
}
pub fn set_shell_do_windows(on: bool) {
    if !on {
        if !shell_do_windows() {
            return;
        }
        let antes = setting("winlogon_shell_antes", "");
        if antes.is_empty() {
            let (k, n) = (wz(WINLOGON_K), wz("Shell"));
            unsafe {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, pc(&k), pc(&n));
            }
        } else {
            reg_set_sz(HKEY_CURRENT_USER, WINLOGON_K, "Shell", &antes);
        }
        set_setting("winlogon_shell_antes", "");
        return;
    }
    let exe = format!("{}\\WacOSShell.exe", bin_dir());
    if !std::path::Path::new(&exe).exists() {
        return;
    }
    let r = app2d::message_box(&tr("No próximo login, o WacOS abre no lugar da área de trabalho do Windows, antes do Explorador, sem a tela do Windows aparecer antes. O Explorador continua rodando no fundo.\n\nSe algo der errado, aperte Ctrl+Alt+Shift+F11 para voltar ao Explorador, ou desligue esta opção. Desinstalar o WacOS também desfaz isso."), &tr("Abrir no lugar da área de trabalho do Windows?"), MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2);
    if r != IDOK {
        return;
    }
    if !shell_do_windows() {
        set_setting("winlogon_shell_antes", &reg_get_sz(HKEY_CURRENT_USER, WINLOGON_K, "Shell").unwrap_or_default());
    }
    reg_set_sz(HKEY_CURRENT_USER, WINLOGON_K, "Shell", &format!("\"{exe}\""));
}
fn turn_shell_off() {
    let r = app2d::message_box(&tr("O WacOS vai fechar agora e não vai mais abrir ao entrar no Windows. A barra de tarefas e o Explorador do Windows voltam como antes, e as pastas voltam a abrir no Explorador.\n\nPara usar de novo: abra \"WacOS\" no Menu Iniciar."), &tr("Desligar o WacOS?"), MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2);
    if r != IDOK {
        return;
    }
    set_shell_auto_start(false);
    AUTO_START.store(0, Ordering::SeqCst);
    set_shell_do_windows(false); // o próximo login volta a abrir o Explorador
    run_hidden(&format!("\"{}\\WacOSFinder.exe\" --padrao off --quieto", bin_dir()), 15000); // pastas voltam para o Explorador
    set_setting("finder_padrao", "0");
    set_setting("finder_volta", "1"); // o Shell, ao abrir de novo, religa o Finder (issue #1)
    if let Some(h) = find_window("ShellMensagens") {
        unsafe {
            let _ = PostMessageW(h, WM_HOTKEY, WPARAM(1), LPARAM(0)); // o mesmo do "sair do Shell"
        }
    }
}
pub fn shell_reiniciar() {
    let msg = reg_msg("ShellReiniciar");
    unsafe {
        let sh = FindWindowExW(HWND_MESSAGE, None, w!("ShellMensagens"), PCWSTR::null()).ok().or_else(|| find_window("ShellMensagens"));
        if let Some(sh) = sh {
            let _ = PostMessageW(sh, msg, WPARAM(0), LPARAM(0));
        } else {
            shell_open(&format!("{}\\WacOSShell.exe", bin_dir()), None); // o Shell não está rodando: abre
        }
    }
}
/// a janela "Novidades do WacOS" do Shell (ShellAbrirPainel 19)
fn abrir_novidades() {
    if let Some(sh) = crate::paginas2::shell_msg_window() {
        unsafe {
            let _ = PostMessageW(sh, reg_msg("ShellAbrirPainel"), WPARAM(19), LPARAM(0));
        }
    }
}
pub fn geral() -> Page {
    let mut p = Page::default();
    if setting("liquid_glass", "0") == "1" && setting("golden_gate", "0") == "1" {
        // macOS 27: cartão de 163,5 no alto com o ícone de 50 (centro a 50), "Geral" em negrito de 22 e a descrição
        let hero = custom(163.5, |c, rr| unsafe {
            let cx = (rr.left + rr.right) / 2.0;
            tile(c, rf(cx - 25.0, rr.top + 25.0, cx + 25.0, rr.top + 75.0), 0xE713, C_GRAY, "gearshape.fill");
            if let Some(tf) = display_fmt(22.0, DWRITE_FONT_WEIGHT_BOLD) {
                let _ = tf.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                text(c, "Geral", rf(rr.left, rr.top + 85.0, rr.right, rr.top + 113.0), &tf, c.text);
            }
            let ww = c.note_center.GetWordWrapping();
            let _ = c.note_center.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            text(c, "Gerencie a configuração geral e as preferências do computador, como atualizações de software, idioma, compartilhamento e mais.", rf(rr.left + 30.0, rr.top + 106.0, rr.right - 30.0, rr.top + 146.0), &c.note_center, c.text2);
            let _ = c.note_center.SetWordWrapping(ww);
        });
        p.groups.push(g0(vec![hero]));
    }
    p.groups.push(g0(vec![link("Sobre", || push_page("Sobre", sobre), 0xE7F4, C_GRAY), link("Atualização de Software", || push_page("Atualização de Software", atualizacao), 0xE895, C_GRAY), link("Novidades desta versão", abrir_novidades, 0xE734, C_ORANGE)]));
    p.groups.push(g0(vec![link("Armazenamento", || push_page("Armazenamento", armazenamento), 0xEDA2, C_GRAY)]));
    p.groups.push(g0(vec![uri("Compartilhamento por Proximidade", "ms-settings:crossdevice", 0xE72D, C_BLUE), link("Itens de Início", || push_page("Itens de Início", inicio), 0xE8FD, C_GRAY)]));
    // Idioma do WacOS (idioma=<código> no ajustes.txt): o Shell troca na hora; este app também; os outros ao abrir
    let langs: Vec<String> = idioma::MENU_ORDER.iter().map(|&l| idioma::INFO[l].native.to_string()).collect();
    let mut lang = popup_v("Idioma", langs, || {
        let cur = idioma::from_code(&setting("idioma", "en"));
        idioma::MENU_ORDER.iter().position(|&x| x == cur).unwrap_or(0) as i32
    }, |i| {
        let l = idioma::MENU_ORDER[(i.max(0) as usize).min(idioma::COUNT - 1)];
        set_setting("idioma", idioma::INFO[l].code);
        idioma::set(l);
        let t = wz(&tr_pick("Ajustes do Sistema", "System Settings"));
        unsafe {
            let _ = SetWindowTextW(window(), pc(&t));
        }
        rebuild();
    });
    lang.icon = 0xE774;
    lang.icon_color = C_BLUE;
    p.groups.push(g(vec![lang, note("O Shell muda na hora. Os apps abertos (Finder, Notas, Terminal…) mudam ao serem reabertos.")], "Idioma do WacOS", ""));
    p.groups.push(g0(vec![uri("Idioma e Região", "ms-settings:regionlanguage", 0xE774, C_BLUE), link("Data e Hora", || push_page("Data e Hora", data_hora), 0xE787, C_BLUE)]));
    p.groups.push(g0(vec![uri("Compartilhamento", "ms-settings:sharedexperiences", 0xE72D, C_GRAY), uri("Histórico de Arquivos", "control.exe /name Microsoft.FileHistory", 0xE81C, C_GREEN), uri("Transferir ou Redefinir", "ms-settings:recovery", 0xE777, C_GRAY)]));
    p.groups.push(g(vec![
        toggle("Abrir ao entrar no Windows", shell_auto_start_cached, set_shell_auto_start_async, ""),
        toggle("Abrir pastas no Finder", || setting("finder_padrao", "1") == "1", |on| {
            set_setting("finder_padrao", if on { "1" } else { "0" });
            // numa thread: o Finder grava no Registro e o Ajustes esperava até 15 s parado
            std::thread::spawn(move || run_hidden(&format!("\"{}\\WacOSFinder.exe\" --quieto --padrao {}", bin_dir(), if on { "on" } else { "off" }), 15000));
        }, "Downloads do navegador, \"Mostrar na pasta\" e o Win+E também"),
        // Win+E em "Este Computador" (os discos), como o "Ce PC" do Explorador
        toggle("Win+E abre Este Computador", || setting("finder_win_e", "") == "computador", |on| set_setting("finder_win_e", if on { "computador" } else { "" }), ""),
        // Só o Dock e a barra de menus (modo=dock): o resto fica com o Windows. Reinicia o Shell.
        popup("Modo do WacOS", &["Completo", "Só o Dock e a barra de menus"], || (setting("modo", "completo") == "dock") as i32, |i| {
            let dock = i == 1;
            if dock == (setting("modo", "completo") == "dock") {
                return;
            }
            if dock {
                set_setting("finder_padrao_antes", &setting("finder_padrao", "1"));
                set_setting("finder_padrao", "0");
                run_hidden(&format!("\"{}\\WacOSFinder.exe\" --quieto --padrao off", bin_dir()), 15000);
            } else if setting("finder_padrao_antes", "1") == "1" {
                set_setting("finder_padrao", "1");
                run_hidden(&format!("\"{}\\WacOSFinder.exe\" --quieto --padrao on", bin_dir()), 15000);
            }
            set_setting("modo", if dock { "dock" } else { "completo" });
            shell_reiniciar();
        }),
        // reinicia só o Shell (barra, Dock, mesa, vidro): o mesmo do "ShellReiniciar" que a atualização usa
        button("Reiniciar o WacOS", "Reiniciar", shell_reiniciar, "Fecha e abre de novo a barra de menus, o Dock, a mesa e o vidro, sem sair do Windows. Os seus apps continuam abertos."),
        button("Parar de usar o WacOS", "Desligar…", turn_shell_off, "Fecha o Shell e devolve a barra de tarefas e o Explorador do Windows"),
    ], "WacOS", "Só o Dock e a barra de menus: a área de trabalho, as pastas, o Alt+Tab, a tecla Windows, a captura de tela e as barras de título ficam com o Windows."));
    let _ = set_shell_do_windows;
    p
}

// ================= Acessibilidade
pub fn acessibilidade() -> Page {
    let mut p = Page::default();
    p.groups.push(g(vec![
        uri("Narrador", "ms-settings:easeofaccess-narrator", 0xE7F5, C_DARK),
        uri("Lupa", "ms-settings:easeofaccess-magnifier", 0xE71E, C_DARK),
        uri("Tela", "ms-settings:easeofaccess-display", 0xE7F4, C_BLUE),
        uri("Tamanho do Texto", "ms-settings:easeofaccess-display", 0xE8D2, C_BLUE),
        uri("Filtros de Cor", "ms-settings:easeofaccess-colorfilter", 0xE790, C_ORANGE),
    ], "Visão", ""));
    p.groups.push(g(vec![uri("Áudio", "ms-settings:easeofaccess-audio", 0xE767, C_PINK), uri("Legendas", "ms-settings:easeofaccess-closedcaptioning", 0xE7F0, C_GRAY)], "Audição", ""));
    p.groups.push(g(vec![uri("Controle por Voz", "ms-settings:easeofaccess-speechrecognition", 0xE720, C_BLUE), uri("Teclado", "ms-settings:easeofaccess-keyboard", 0xE765, C_GRAY), uri("Ponteiro do Mouse", "ms-settings:easeofaccess-mousepointer", 0xE962, C_GRAY)], "Motor", ""));
    // Reduzir Movimento do Mac (Acessibilidade > Tela)
    p.groups.push(g(vec![toggle("Reduzir movimento", || setting("reduzir_movimento", "0") == "1", |v| {
        set_setting("reduzir_movimento", if v { "1" } else { "0" });
        rebuild();
    }, "Troca os movimentos e as mudanças de tamanho por cortes secos ou fades curtos.")], "Movimento", ""));
    p
}

// ================= Aparência
/// Tema: Golden Gate (liquid_glass=1 + golden_gate=1), Tahoe (liquid_glass=1), Sequoia, Leopard (leopard=1 sem o liquid_glass)
pub fn tema_row() -> Row {
    popup("Tema", &["macOS Golden Gate", "macOS Tahoe", "macOS Sequoia", "Mac OS X Leopard"], || {
        if setting("liquid_glass", "0") != "1" {
            return if setting("leopard", "0") == "1" { 3 } else { 2 };
        }
        if setting("golden_gate", "0") == "1" {
            0
        } else {
            1
        }
    }, |i| {
        if i == 0 {
            set_setting("liquid_estilo", "nitido"); // o vidro do Golden Gate é o controle deslizante
        }
        set_setting("leopard", if i == 3 { "1" } else { "0" });
        set_setting("golden_gate", if i == 0 { "1" } else { "0" });
        set_setting("liquid_glass", if i == 0 || i == 1 { "1" } else { "0" });
        rebuild(); // o papel de parede do usuário nunca muda ao trocar de tema (o usuário pediu)
    })
}
/// title = false: embaixo da foto da página nova, que já tem o título
pub fn glass_estilo_row(title: bool) -> Row {
    let mut glass = custom(96.0, move |c, rr| unsafe {
        if title {
            text(c, "Liquid Glass", rf(rr.left + 10.0, rr.top + 8.0, rr.left + 160.0, rr.top + 28.0), &c.body, c.text);
        }
        let names = ["Transparente", "Tingido"];
        let cur = (setting("liquid_estilo", "nitido") == "tingido") as usize;
        let (w_, h, gap) = (66.0, 44.0, 16.0);
        let mut x = rr.right - 10.0 - 2.0 * w_ - gap;
        for k in 0..2 {
            let t = rf(x, rr.top + 12.0, x + w_, rr.top + 12.0 + h);
            // papel de parede colorido atrás e uma placa de vidro por cima: clara (transparente) ou fosca (tingida)
            if let Some(lg) = gradient(c, &[(0.0, col(0.3, 0.55, 0.98, 1.0)), (1.0, col(0.95, 0.5, 0.55, 1.0))], pt(t.left, t.top), pt(t.right, t.bottom)) {
                c.rt.FillRoundedRectangle(&comum::rr(t, 6.0, 6.0), &lg);
            }
            let pl = rf(t.left + 9.0, t.top + 9.0, t.right - 9.0, t.bottom - 9.0);
            fill_rr(c, pl, 8.0, if k == 0 {
                col(1.0, 1.0, 1.0, 0.18)
            } else if c.dark {
                col(0.16, 0.16, 0.17, 0.82)
            } else {
                col(0.97, 0.97, 0.98, 0.85)
            });
            stroke_rr(c, pl, 8.0, col(1.0, 1.0, 1.0, 0.75), 0.8);
            if k == cur {
                stroke_rr(c, inflate(t, 3.0), 8.0, c.accent, 2.5);
            }
            text(c, names[k], rf(t.left - 12.0, t.bottom + 6.0, t.right + 12.0, t.bottom + 24.0), &c.note_center, if k == cur { c.text } else { c.text2 });
            x += w_ + gap;
        }
    });
    glass.enabled = setting("reduzir_transparencia", "0") != "1";
    on_click_at(glass, |p, rr| {
        let (w_, gap) = (66.0, 16.0);
        let mut x = rr.right - 10.0 - 2.0 * w_ - gap;
        for k in 0..2 {
            if p.x >= x - 6.0 && p.x <= x + w_ + 6.0 {
                set_setting("liquid_estilo", if k == 0 { "nitido" } else { "tingido" });
                rebuild();
            }
            x += w_ + gap;
        }
    })
}
pub const GG_REALCE: [u32; 9] = [0, 0x007AFF, 0x953D96, 0xF74F9E, 0xE0383E, 0xF7821B, 0xFFC726, 0x62BA46, 0x989898];
/// Cor do realce do texto: a cor de seleção do Windows (HKCU\Control Panel\Colors\Hilight + SetSysColors). A original é
/// guardada em realce_original na 1ª troca e volta com "Automática".
pub fn gg_aplica_realce(i: i32) {
    let cur = reg_get_sz(HKEY_CURRENT_USER, "Control Panel\\Colors", "Hilight").unwrap_or_default();
    let orig = setting("realce_original", "");
    let aplica = |r: i32, g_: i32, b: i32| unsafe {
        let el = [COLOR_HIGHLIGHT.0];
        let cr = [COLORREF((r | g_ << 8 | b << 16) as u32)];
        let _ = SetSysColors(1, el.as_ptr(), cr.as_ptr());
    };
    if i <= 0 {
        if orig.is_empty() {
            set_setting("realce_texto", "0");
            return;
        }
        let n: Vec<i32> = orig.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if n.len() == 3 {
            reg_set_sz(HKEY_CURRENT_USER, "Control Panel\\Colors", "Hilight", &orig);
            aplica(n[0], n[1], n[2]);
        }
        set_setting("realce_original", "");
        set_setting("realce_texto", "0");
        return;
    }
    if orig.is_empty() && !cur.is_empty() {
        set_setting("realce_original", &cur);
    }
    let c = GG_REALCE[i as usize];
    let (r, g_, b) = ((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32);
    reg_set_sz(HKEY_CURRENT_USER, "Control Panel\\Colors", "Hilight", &format!("{r} {g_} {b}"));
    aplica(r, g_, b);
    set_setting("realce_texto", &i.to_string());
}
/// "Usar o Aurora": o da coleção do usuário (Imagens\Wallpapers macOS\Leopard) ou o que vem com o WacOS
pub fn usar_aurora() {
    let nome = "\\Wallpapers macOS\\Leopard\\os-x-leopard-aurora-5120x3200-24048.jpg";
    let mut cands = Vec::new();
    if let Ok(prof) = std::env::var("USERPROFILE") {
        cands.push(format!("{prof}\\Pictures{nome}"));
    }
    if let Some(pics) = sys::known_folder(&FOLDERID_Pictures) {
        cands.push(format!("{pics}{nome}"));
    }
    cands.push(install_dir().join("icones\\leopard\\aurora.jpg").to_string_lossy().to_string());
    if let Some(f) = cands.iter().find(|f| std::path::Path::new(f).exists()) {
        sys::set_wallpaper(f);
    }
    rebuild();
}
fn barras_rolagem_row() -> Row {
    popup("Mostrar barras de rolagem", &["Ao rolar", "Sempre"], || {
        let (mut v, mut cb) = (1u32, 4u32);
        unsafe {
            let _ = RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Accessibility"), w!("DynamicScrollbars"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut c_void), Some(&mut cb));
        }
        if v != 0 {
            0
        } else {
            1
        }
    }, |i| unsafe {
        let v: u32 = (i == 0) as u32;
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, w!("Control Panel\\Accessibility"), w!("DynamicScrollbars"), REG_DWORD.0, Some(&v as *const u32 as *const c_void), 4);
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("Accessibility").as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
    })
}
pub fn aparencia() -> Page {
    // Mac OS X Leopard: o painel Aparência do 10.5 (pop-ups Aqua em vez das miniaturas do macOS moderno)
    if setting("leopard", "0") == "1" && setting("liquid_glass", "0") != "1" {
        return aparencia_leopard();
    }
    // a página do macOS 27 vale para os três temas (o usuário pediu)
    aparencia_golden()
}
const GG_COLS: [u32; 10] = [0, 0x007AFF, 0x953D96, 0xF74F9E, 0xE0383E, 0xF7821B, 0xFFC726, 0x62BA46, 0x989898, 0x98A8D9];
const GG_KEYS: [&str; 10] = ["multicor", "azul", "roxo", "rosa", "vermelho", "laranja", "amarelo", "verde", "grafite", "lavanda"];
const GG_NAMES: [&str; 10] = ["Multicor", "Azul", "Roxo", "Rosa", "Vermelho", "Laranja", "Amarelo", "Verde", "Grafite", "Lavanda"];
const ESTILOS: [&str; 4] = ["padrao", "escuro", "transparente", "tingido"];
const GG_PASTAS: [u32; 9] = [0xFF453A, 0xFF9F0A, 0xFFD60A, 0x30D158, 0x64D2FF, 0x0A84FF, 0xBF5AF2, 0xFF375F, 0x8E8E93];
fn wtof(s: &str) -> f32 {
    s.trim().parse().unwrap_or(0.0)
}
pub fn aparencia_golden() -> Page {
    let mut p = Page::default();
    // ---- Aparência: Claro, Escuro, Automático
    let mode_idx = || if setting("aparencia_auto", "0") == "1" { 2 } else if sys::theme() == 0 { 0 } else { 1 };
    let modes = custom(85.5, move |c, rr| unsafe {
        text(c, "Aparência", rf(rr.left + 10.0, rr.top + 8.0, rr.left + 160.0, rr.top + 28.0), &c.body, c.text);
        let names = ["Claro", "Escuro", "Automático"];
        let cur = mode_idx();
        let (w_, h, pitch) = (71.5, 48.5, 82.0);
        let mut x = rr.right - 11.0 - w_ - 2.0 * pitch;
        for k in 0..3 {
            let t = rf(x, rr.top + 10.5, x + w_, rr.top + 10.5 + h);
            let pushed = push_round(c, t, 7.0);
            let mini = |dark: bool, clip: RectF| {
                c.rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                // o papel de parede azul das miniaturas do macOS 27
                let st = if dark { [(0.0, col(0.33, 0.33, 0.72, 1.0)), (0.55, col(0.14, 0.16, 0.52, 1.0)), (1.0, col(0.05, 0.07, 0.28, 1.0))] } else { [(0.0, col(0.8, 0.82, 0.86, 1.0)), (0.55, col(0.35, 0.58, 0.92, 1.0)), (1.0, col(0.1, 0.36, 0.85, 1.0))] };
                if let Some(lb) = gradient(c, &st, pt(t.left, t.top), pt(t.right, t.bottom)) {
                    c.rt.FillRectangle(&t, &lb);
                }
                // janelinha de cima à esquerda com a barra na cor de destaque
                let top = rf(t.left + 3.0, t.top + 3.0, t.left + 44.0, t.top + 21.0);
                fill_rr(c, top, 3.5, if dark { col(0.1, 0.1, 0.22, 0.85) } else { col(1.0, 1.0, 1.0, 0.72) });
                fill_rr(c, rf(top.left + 3.0, top.top + 8.0, top.right - 3.0, top.top + 14.0), 1.5, c.accent);
                // janela de baixo à direita com os três botões
                let win = rf(t.left + 19.0, t.top + 26.0, t.right + 6.0, t.bottom + 6.0);
                fill_rr(c, win, 5.0, if dark { col(0.07, 0.07, 0.09, 1.0) } else { col(0.97, 0.97, 0.97, 1.0) });
                for (d, l) in [0xFF6159u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
                    fill_ellipse(c, pt(win.left + 11.0 + d as f32 * 7.5, win.top + 11.0), 2.6, gg_rgb(*l));
                }
                c.rt.PopAxisAlignedClip();
            };
            if k == 2 {
                mini(false, rf(t.left, t.top, (t.left + t.right) / 2.0, t.bottom));
                mini(true, rf((t.left + t.right) / 2.0, t.top, t.right, t.bottom));
            } else {
                mini(k == 1, t);
            }
            if pushed {
                c.rt.PopLayer();
            }
            stroke_rr(c, rf(t.left + 0.25, t.top + 0.25, t.right - 0.25, t.bottom - 0.25), 7.0, if c.dark { col(1.0, 1.0, 1.0, 0.12) } else { col(0.0, 0.0, 0.0, 0.1) }, 0.5);
            if k == cur {
                stroke_rr(c, inflate(t, 2.0), 9.0, c.accent, 3.0);
            }
            // rótulo de 11 pt (escolhido em negrito), centrado a 69 do alto da linha
            text(c, names[k as usize], rf(t.left - 20.0, rr.top + 61.0, t.right + 20.0, rr.top + 77.0), if k == cur { &c.note_bold_center } else { &c.note_center }, if k == cur { c.text } else { c.text2 });
            x += pitch;
        }
    });
    let modes = on_click_at(modes, |p, rr| {
        let (w_, pitch) = (71.5, 82.0);
        let mut x = rr.right - 11.0 - w_ - 2.0 * pitch;
        for k in 0..3 {
            if p.x >= x - 4.0 && p.x <= x + w_ + 4.0 {
                if k == 2 {
                    // automático: claro de dia, escuro à noite (o Shell troca na hora certa)
                    set_setting("aparencia_auto", "1");
                    let st = unsafe { GetLocalTime() };
                    sys::set_theme(if st.wHour >= 7 && st.wHour < 19 { 0 } else { 1 });
                } else {
                    set_setting("aparencia_auto", "0");
                    sys::set_theme(if k == 0 { 0 } else { 1 });
                }
                set_setting("tema", "auto");
                rebuild();
            }
            x += pitch;
        }
    });
    // ---- Liquid Glass: a foto com a barra de vidro de exemplo e o controle embaixo
    let reduce = setting("reduzir_transparencia", "0") == "1";
    let liquid_on = setting("liquid_glass", "0") == "1";
    let golden_on = liquid_on && setting("golden_gate", "0") == "1";
    // issue #33: a foto é lida uma vez, ao montar a página (não a cada quadro)
    let mut photo = std::env::var("USERPROFILE").map(|p| format!("{p}\\Pictures\\Wallpapers macOS\\macOS 27\\macos-27-golden-4096x2160-27635.jpg")).unwrap_or_default();
    if photo.is_empty() || !std::path::Path::new(&photo).exists() {
        photo = sys::wallpaper();
    }
    let mut prev = custom(196.0, move |c, rr| unsafe {
        text(c, "Liquid Glass", rf(rr.left + 10.0, rr.top + 9.5, rr.left + 160.0, rr.top + 29.5), &c.body, c.text);
        let (w_, h) = (267.5, 179.5);
        let t = rf(rr.right - 10.0 - w_, rr.top + 11.0, rr.right - 10.0, rr.top + 11.0 + h);
        let pushed = push_round(c, t, 14.0);
        c.br.SetColor(&col(0.45, 0.62, 0.8, 1.0));
        c.rt.FillRectangle(&t, &c.br);
        let card = rf(t.left, t.bottom - 34.5, t.right, t.bottom);
        if let Some(b) = bitmap_from_file(&photo, 640) {
            // a foto ocupa o que fica acima do cartão
            let s2 = b.GetSize();
            let ph = card.top - t.top;
            let k = (w_ / s2.width).max(ph / s2.height);
            let (bw, bh, cx, cy) = (s2.width * k, s2.height * k, (t.left + t.right) / 2.0, t.top + ph / 2.0);
            c.rt.PushAxisAlignedClip(&rf(t.left, t.top, t.right, card.top), D2D1_ANTIALIAS_MODE_ALIASED);
            c.rt.DrawBitmap(&b, Some(&rf(cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            c.rt.PopAxisAlignedClip();
        }
        // cartão de baixo (medido: 234,230,224 no claro) com o título em negrito, cortado pela borda como na referência
        c.br.SetColor(&if c.dark { col(0.16, 0.16, 0.17, 1.0) } else { gg_rgb(0xEAE6E0) });
        c.rt.FillRectangle(&card, &c.br);
        text(c, "Golden Gate Bridge", rf(card.left + 16.5, card.top + 9.0, card.right - 10.0, card.top + 42.0), &c.title, if c.dark { c.text } else { col(0.0, 0.0, 0.0, 0.85) });
        // barra de vidro: quanto mais para a direita o controle, mais opaco o vidro
        let v = if setting("golden_gate", "0") == "1" {
            wtof(&setting("vidro_tinta", "0.5")).clamp(0.0, 1.0)
        } else if setting("liquid_estilo", "nitido") == "tingido" {
            0.85
        } else {
            0.15
        };
        let fill = if c.dark { col(0.2, 0.2, 0.21, 0.18 + 0.72 * v) } else { col(1.0, 1.0, 1.0, 0.28 + 0.66 * v) };
        let ink = if c.dark { col(1.0, 1.0, 1.0, 0.9) } else { col(0.0, 0.0, 0.0, 0.82) };
        let pill = |q: RectF| {
            let rad = (q.bottom - q.top) / 2.0;
            fill_rr(c, rf(q.left, q.top + 1.0, q.right, q.bottom + 1.5), rad, col(0.0, 0.0, 0.0, 0.08));
            fill_rr(c, q, rad, fill);
            stroke_rr(c, rf(q.left + 0.5, q.top + 0.5, q.right - 0.5, q.bottom - 0.5), rad - 0.5, col(1.0, 1.0, 1.0, if c.dark { 0.25 } else { 0.8 }), 0.8);
        };
        let (y0, hh) = (t.top + 8.0, 36.0);
        let g1r = rf(t.left + 8.0, y0, t.left + 8.0 + 73.5, y0 + hh);
        let g2r = rf(g1r.right + 7.5, y0, g1r.right + 7.5 + hh, y0 + hh);
        let g3r = rf(g2r.right + 7.5, y0, t.right - 8.5, y0 + hh);
        pill(g1r);
        pill(g2r);
        pill(g3r);
        c.br.SetColor(&ink);
        let bb: ID2D1Brush = c.br.cast().unwrap();
        simbolo::draw(&c.rt, "square.and.arrow.up", rf(g1r.left + 11.0, y0 + 8.0, g1r.left + 29.0, y0 + 28.0), &bb);
        for k in 0..3 {
            c.rt.FillEllipse(&ell(pt(g1r.left + 49.5 + k as f32 * 5.5, y0 + hh / 2.0), 1.5, 1.5), &c.br);
        }
        c.rt.DrawRoundedRectangle(&comum::rr(rf(g2r.left + 13.0, y0 + 13.0, g2r.right - 8.0, y0 + 27.0), 3.0, 3.0), &c.br, 1.5, None);
        c.rt.DrawRoundedRectangle(&comum::rr(rf(g2r.left + 9.0, y0 + 9.0, g2r.right - 12.0, y0 + 23.0), 3.0, 3.0), &c.br, 1.5, None);
        simbolo::draw(&c.rt, "magnifyingglass", rf(g3r.left + 10.0, y0 + 11.0, g3r.left + 24.0, y0 + 25.0), &bb);
        text(c, "Buscar", rf(g3r.left + 32.0, y0, g3r.right - 6.0, y0 + hh), &c.body, if c.dark { col(1.0, 1.0, 1.0, 0.6) } else { col(0.0, 0.0, 0.0, 0.5) });
        if pushed {
            c.rt.PopLayer();
        }
    });
    prev.enabled = !reduce;
    let mut gg = slider("", 0.0, 1.0, || wtof(&setting("vidro_tinta", "0.5")), |v| {
        set_setting("vidro_tinta", &format!("{v:.2}"));
        redraw();
    }, "", "");
    gg.height = 36.0;
    gg.no_line = true;
    gg.gg = true;
    gg.enabled = !reduce;
    if golden_on {
        p.groups.push(g0(vec![modes, prev, gg]));
    } else if liquid_on {
        let mut ge = glass_estilo_row(false);
        ge.no_line = true;
        p.groups.push(g0(vec![modes, prev, ge]));
    } else {
        p.groups.push(g0(vec![modes]));
    }

    // ---- Tema: cor de destaque (Multicor + 10 cores) e cor do realce do texto
    let color = custom(61.0, |c, rr| unsafe {
        text(c, "Cor", rf(rr.left + 10.0, rr.top + 8.0, rr.left + 120.0, rr.top + 28.0), &c.body, c.text);
        let cur = setting("destaque", "azul");
        let sel = GG_KEYS.iter().position(|k| *k == cur).unwrap_or(1);
        for k in 0..10 {
            let m = pt(rr.right - 21.75 - (9 - k) as f32 * 36.0, rr.top + 21.25);
            if k == 0 {
                // multicor: disco de cores feito em fatias
                for s in 0..36 {
                    let (a0, a1) = ((s as f32 * 10.0).to_radians(), ((s as f32 + 1.2) * 10.0).to_radians());
                    let hue = s as f32 / 36.0;
                    let r = ((hue * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0);
                    let gg_ = (2.0 - (hue * 6.0 - 2.0).abs()).clamp(0.0, 1.0);
                    let b = (2.0 - (hue * 6.0 - 4.0).abs()).clamp(0.0, 1.0);
                    let Ok(pg) = app2d::d2d().CreatePathGeometry() else { continue };
                    if let Ok(sk) = pg.Open() {
                        sk.BeginFigure(m, D2D1_FIGURE_BEGIN_FILLED);
                        sk.AddLine(pt(m.x + 11.75 * a0.cos(), m.y + 11.75 * a0.sin()));
                        sk.AddLine(pt(m.x + 11.75 * a1.cos(), m.y + 11.75 * a1.sin()));
                        sk.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sk.Close();
                    }
                    c.br.SetColor(&col(r, gg_, b, 1.0));
                    c.rt.FillGeometry(&pg, &c.br, None);
                }
            } else {
                fill_ellipse(c, m, 11.75, gg_rgb(GG_COLS[k]));
            }
            if k == sel {
                // anel na cor de destaque, com um respiro da cor da caixa
                c.br.SetColor(&if c.dark { col(0.19, 0.19, 0.19, 1.0) } else { col(0.97, 0.97, 0.97, 1.0) });
                c.rt.DrawEllipse(&ell(m, 12.9, 12.9), &c.br, 1.5, None);
                c.br.SetColor(&c.accent);
                c.rt.DrawEllipse(&ell(m, 14.5, 14.5), &c.br, 2.5, None);
                text(c, GG_NAMES[k], rf(m.x - 50.0, rr.top + 36.0, m.x + 50.0, rr.top + 52.0), &c.note_center, c.text2);
            }
        }
    });
    let color = on_click_at(color, |p, rr| {
        for k in 0..10 {
            let x = rr.right - 21.75 - (9 - k) as f32 * 36.0;
            if (p.x - x).abs() <= 15.0 && (p.y - (rr.top + 21.25)).abs() <= 15.0 {
                set_setting("destaque", GG_KEYS[k]); // multicor fica multicor (issue #240); a cor é o azul
                rebuild();
            }
        }
    });
    let mut hl = popup("Cor do realce do texto", &["Automática", "Azul", "Roxo", "Rosa", "Vermelho", "Laranja", "Amarelo", "Verde", "Grafite"], || setting("realce_texto", "0").trim().parse::<i32>().unwrap_or(0).clamp(0, 8), |i| {
        gg_aplica_realce(i);
        rebuild();
    });
    hl.gg = true;
    hl.height = 37.5;
    hl.dot = Some(Rc::new(|i| if i <= 0 { col(0.0, 0.0, 0.0, -1.0) } else { gg_rgb(GG_REALCE[i.clamp(0, 8) as usize]) }));
    p.groups.push(g(vec![color, hl], "Tema", ""));

    // ---- Estilo de ícones e widgets (o símbolo do Tempo em cada estilo) e cor das pastas
    let icons_h = if setting("estilo_icones", "padrao") == "escuro" { 102.5 } else { 87.5 };
    let icons = custom(icons_h, |c, rr| unsafe {
        text(c, "Estilo de ícones e widgets", rf(rr.left + 10.0, rr.top + 8.0, rr.left + 220.0, rr.top + 28.0), &c.body, c.text);
        let names = ["Padrão", "Escuro", "Transparente", "Tingido"];
        let v = setting("estilo_icones", "padrao");
        let cur = ESTILOS.iter().position(|e| *e == v).unwrap_or(0);
        // issue #346: os nomes passavam um por cima do outro nos idiomas de palavras compridas (vietnamita): o espaço
        // entre as miniaturas cresce com o nome mais largo
        let mut pitch: f32 = 51.5;
        for k in 0..4 {
            pitch = pitch.max(crate::text_width(names[k], if k == cur { &c.note_bold_center } else { &c.note_center }) + 6.0);
        }
        ESTILO_PASSO.store(pitch.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let s = 29.5;
        for k in 0..4 {
            let x = rr.right - 13.0 - s - (3 - k) as f32 * pitch;
            let t = rf(x, rr.top + 13.0, x + s, rr.top + 13.0 + s);
            let a = c.accent;
            let (top, bot) = match k {
                0 => (gg_rgb(0x5AB8F5), gg_rgb(0x1E7AE6)),
                1 => (gg_rgb(0x2A2A2C), gg_rgb(0x0E0E10)),
                2 => (gg_rgb(0xA9A9AE), gg_rgb(0x7E7E84)),
                _ => (col((a.r + 0.25).min(1.0), (a.g + 0.25).min(1.0), (a.b + 0.25).min(1.0), 1.0), a),
            };
            if let Some(lb) = gradient(c, &[(0.0, top), (1.0, bot)], pt(t.left, t.top), pt(t.left, t.bottom)) {
                c.rt.FillRoundedRectangle(&comum::rr(t, 7.0, 7.0), &lb);
            }
            // nuvem com o sol atrás (o ícone do Tempo da referência)
            let (cx, cy) = ((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
            if k <= 1 {
                fill_ellipse(c, pt(cx + 4.5, cy - 4.0), 5.5, gg_rgb(0xFFC52E));
            }
            c.br.SetColor(&if k == 2 { col(0.93, 0.93, 0.95, 1.0) } else { col(1.0, 1.0, 1.0, 1.0) });
            c.rt.FillEllipse(&ell(pt(cx - 4.0, cy + 2.5), 5.0, 4.5), &c.br);
            c.rt.FillEllipse(&ell(pt(cx + 1.0, cy), 5.5, 5.5), &c.br);
            c.rt.FillRoundedRectangle(&comum::rr(rf(cx - 9.0, cy + 1.5, cx + 9.0, cy + 7.5), 3.0, 3.0), &c.br);
            if k == cur {
                stroke_rr(c, inflate(t, 2.5), 9.0, c.accent, 3.0);
            }
            text(c, names[k], rf((t.left + t.right) / 2.0 - pitch / 2.0, rr.top + 46.0, (t.left + t.right) / 2.0 + pitch / 2.0, rr.top + 62.0), if k == cur { &c.note_bold_center } else { &c.note_center }, if k == cur { c.text } else { c.text2 });
        }
        if cur == 1 {
            // medido: bolinhas a 123,5 e 52,5 da borda, textos a 13 delas, centro a 85,5 do alto
            let auto_on = setting("estilo_escuro_auto", "0") == "1";
            let cy = rr.top + 85.5;
            // issue #515: em vietnamita "Luôn luôn" passava por cima de "Tự động": as bolinhas abrem espaço pelo nome
            let (w_sem, w_auto) = (crate::text_width("Sempre", &c.body), crate::text_width("Automático", &c.body));
            let x_auto = (rr.right - 14.0 - w_auto - 13.0).min(rr.right - 52.5);
            let x_sem = (x_auto - 7.0 - 18.0 - w_sem - 13.0).min(rr.right - 123.5);
            RADIOS.store(((((rr.right - x_sem) * 2.0) as u32) << 16) | ((rr.right - x_auto) * 2.0) as u32, std::sync::atomic::Ordering::Relaxed);
            for (k, (l, x, tw)) in [("Sempre", x_sem, w_sem), ("Automático", x_auto, w_auto)].iter().enumerate() {
                let on = (k == 1) == auto_on;
                let m = pt(*x, cy);
                if on {
                    fill_ellipse(c, m, 7.0, c.accent);
                    fill_ellipse(c, m, 2.8, col(1.0, 1.0, 1.0, 1.0));
                } else {
                    fill_ellipse(c, m, 7.0, if c.dark { col(1.0, 1.0, 1.0, 0.16) } else { col(0.0, 0.0, 0.0, 0.08) });
                }
                text(c, l, rf(m.x + 13.0, cy - 10.0, m.x + 13.0 + tw.max(67.0) + 6.0, cy + 10.0), &c.body, c.text);
            }
        }
    });
    let icons = on_click_at(icons, |p, rr| {
        let (s, pitch) = (29.5, f32::from_bits(ESTILO_PASSO.load(std::sync::atomic::Ordering::Relaxed)).max(51.5));
        for k in 0..4 {
            let x = rr.right - 13.0 - s - (3 - k) as f32 * pitch;
            if p.x >= x - 10.0 && p.x <= x + s + 10.0 && p.y >= rr.top + 8.0 && p.y <= rr.top + 64.0 {
                set_setting("estilo_icones", ESTILOS[k]);
                rebuild();
            }
        }
        if setting("estilo_icones", "padrao") == "escuro" && (p.y - (rr.top + 85.5)).abs() <= 10.0 {
            let rd = RADIOS.load(std::sync::atomic::Ordering::Relaxed);
            let (d_sem, d_auto) = if rd == 0 { (123.5, 52.5) } else { ((rd >> 16) as f32 / 2.0, (rd & 0xFFFF) as f32 / 2.0) };
            if p.x >= rr.right - d_sem - 9.0 && p.x < rr.right - d_auto - 8.0 {
                set_setting("estilo_escuro_auto", "0");
                rebuild();
            } else if p.x >= rr.right - d_auto - 8.0 {
                set_setting("estilo_escuro_auto", "1");
                rebuild();
            }
        }
    });
    // Cor das pastas: "Automática" segue a cor de destaque; as outras retingem as pastas comuns do Finder
    let mut folder = popup("Cor das pastas", &["Automática", "Vermelho", "Laranja", "Amarelo", "Verde", "Menta", "Azul", "Roxo", "Rosa", "Cinza"], || (setting("cor_pastas", "-1").trim().parse::<i32>().unwrap_or(-1) + 1).clamp(0, 9), |i| {
        set_setting("cor_pastas", &(i - 1).to_string());
        rebuild();
    });
    folder.gg = true;
    folder.height = 40.0;
    folder.dot = Some(Rc::new(|i| if i <= 0 { crate::accent() } else { gg_rgb(GG_PASTAS[(i - 1).clamp(0, 8) as usize]) }));
    p.groups.push(g0(vec![icons, folder]));

    // ---- Janelas (barras de rolagem), Transparência e Efeitos e o tema do WacOS
    p.groups.push(g(vec![barras_rolagem_row()], "Janelas", ""));
    p.groups.push(g0(vec![link("Transparência e Efeitos", || push_page("Transparência e Efeitos", crate::paginas2::transparencia_efeitos), 0xE790, C_BLUE)]));
    let mut tema = tema_row();
    tema.label = "Estilo do WacOS".into();
    if setting("leopard", "0") == "1" && setting("liquid_glass", "0") != "1" {
        let aurora = button("Papel de parede do Leopard", "Usar o Aurora", usar_aurora, "Aurora, o papel de parede original do Mac OS X Leopard. Trocar de tema não muda o seu papel de parede.");
        p.groups.push(g0(vec![tema, aurora]));
    } else {
        p.groups.push(g0(vec![tema]));
    }
    p
}
/// o painel "Aparência" das Preferências do Sistema do 10.5
pub fn aparencia_leopard() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![
        popup("Aparência", &["Azul", "Grafite"], || (setting("destaque", "azul") == "grafite") as i32, |i| {
            set_setting("destaque", if i == 1 { "grafite" } else { "azul" });
            rebuild();
        }),
        popup("Cor de realce", &["Automática", "Azul", "Roxo", "Rosa", "Vermelho", "Laranja", "Amarelo", "Verde", "Grafite"], || setting("realce_texto", "0").trim().parse::<i32>().unwrap_or(0).clamp(0, 8), |i| {
            gg_aplica_realce(i);
            rebuild();
        }),
        note("A aparência vale para os botões, menus e janelas."),
    ]));
    p.groups.push(g0(vec![
        barras_rolagem_row(),
        toggle("Barra de menus translúcida", || setting("barra_translucida", "1") == "1", |v| {
            set_setting("barra_translucida", if v { "1" } else { "0" });
            rebuild();
        }, ""),
    ]));
    let mut tema = tema_row();
    tema.label = "Estilo do WacOS".into();
    let aurora = button("Papel de parede do Leopard", "Usar o Aurora", usar_aurora, "Aurora, o papel de parede original do Mac OS X Leopard. Trocar de tema não muda o seu papel de parede.");
    p.groups.push(g0(vec![tema, aurora]));
    p
}
pub use crate::paginas3::symbol_for;
