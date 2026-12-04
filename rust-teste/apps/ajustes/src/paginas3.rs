//! paginas.cpp (3ª parte): Mesa e Dock, Telas, Protetor, Spotlight, Imagem de Fundo, Notificações, Som, Foco, Tela
//! Bloqueada, Privacidade, Senha, Usuários, Contas, Jogos, iCloud, Teclado, Mouse, Trackpad, Impressoras, Experimental
//! e a lista da barra lateral.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::rc::Rc;

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::Registry::*;
use comum::windows::Win32::System::SystemInformation::GetTickCount;
use comum::windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::modelo::*;
use crate::paginas::*;
use crate::paginas2::*;
use crate::sistema as sys;
use crate::{bitmap_from_file, button_face, menu, open_uri, popup_badge, push, rebuild, set_setting, setting, text, window};

fn num_setting(k: &str, def: f32) -> f32 {
    let v = setting(k, "");
    if v.is_empty() {
        def
    } else {
        v.trim().parse().unwrap_or(def)
    }
}
fn set_num(k: &'static str) -> impl Fn(f32) {
    move |v| set_setting(k, &(v.round() as i32).to_string())
}
fn flag(label: &str, k: &'static str, def: &'static str, detail: &str) -> Row {
    toggle(label, move || setting(k, def) != "0", move |on| set_setting(k, if on { "1" } else { "0" }), detail)
}
fn flag1(label: &str, k: &'static str, def: &'static str) -> Row {
    toggle(label, move || setting(k, def) == "1", move |on| set_setting(k, if on { "1" } else { "0" }), "")
}
fn def(mut r: Row, d: f32) -> Row {
    r.has_def = true;
    r.def = d;
    r
}
fn icones_dock_dir() -> String {
    sys::known_folder(&FOLDERID_RoamingAppData).map(|p| format!("{p}\\Shell\\icones-dock")).unwrap_or_default()
}
fn reg_sz(key: &str, name: &str) -> String {
    let mut b = [0u16; 260];
    let mut cb = 520u32;
    let (k, n) = (wz(key), wz(name));
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, pc(&k), pc(&n), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut cb));
    }
    from_w(&b)
}
fn reg_set_sz(key: &str, name: &str, v: &str) {
    let (k, n, d) = (wz(key), wz(name), wz(v));
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, pc(&k), pc(&n), REG_SZ.0, Some(d.as_ptr() as *const c_void), (d.len() * 2) as u32);
    }
}
fn file_stem(f: &str) -> String {
    std::path::Path::new(f).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

// ================= Personalizar o Dock / a Mesa (pedido de 20/11/2026, na linha do MyDockFinder)
pub fn personalizar_dock() -> Page {
    let mut p = Page::default();
    let tahoe = setting("liquid_glass", "0") == "1";
    let esp = def(slider("Espaço entre os ícones", 0.0, 32.0, || num_setting("dock_espaco", 0.0), set_num("dock_espaco"), "Juntos", "Separados"), 0.0);
    let marg = def(slider("Distância da borda da tela", 0.0, 40.0, || num_setting("dock_margem", 5.0), set_num("dock_margem"), "Encostado", "Longe"), 5.0);
    // no Mac a janela maximizada encosta no Dock; quem quiser um respiro entre os dois escolhe aqui (issue #8)
    let folga = def(slider("Espaço acima das janelas maximizadas", 0.0, 24.0, || num_setting("dock_folga", 0.0), set_num("dock_folga"), "Encostado", "Longe"), 0.0);
    p.groups.push(g(vec![esp, marg, folga], "Tamanho e Espaço", ""));
    let (raio_def, opac_def) = if tahoe { (61.0, 39.0) } else { (43.0, 45.0) };
    let raio = def(slider("Arredondamento dos cantos", 0.0, 100.0, move || num_setting("dock_raio", raio_def), set_num("dock_raio"), "Reto", "Pílula"), raio_def);
    const CORES: [&str; 4] = ["auto", "clara", "escura", "destaque"];
    let cor = popup("Cor do vidro", &["Automática", "Clara", "Escura", "Cor de destaque"], || {
        let v = setting("dock_cor", "auto");
        CORES.iter().position(|c| *c == v).unwrap_or(0) as i32
    }, |i| set_setting("dock_cor", CORES[i.clamp(0, 3) as usize]));
    let opac = def(slider("Opacidade do vidro", 0.0, 100.0, move || num_setting("dock_opacidade", opac_def), set_num("dock_opacidade"), "Transparente", "Sólido"), opac_def);
    p.groups.push(g(vec![raio, cor, opac], "Fundo", ""));
    let ind = popup("Indicador de app aberto", &["Ponto", "Traço"], || (setting("dock_indicador", "ponto") == "traco") as i32, |i| set_setting("dock_indicador", if i == 1 { "traco" } else { "ponto" }));
    // issue #40: ícones do Launchpad menores (a grade continua a mesma)
    let lp = popup("Tamanho dos ícones do Launchpad", &["Grande", "Médio", "Pequeno"], || {
        let v: f64 = setting("launchpad_icones", "1").trim().parse().unwrap_or(1.0);
        if v < 0.78 {
            2
        } else if v < 0.93 {
            1
        } else {
            0
        }
    }, |i| set_setting("launchpad_icones", match i {
        2 => "0.7",
        1 => "0.85",
        _ => "1",
    }));
    p.groups.push(g(vec![
        flag("Mostrar o Finder", "dock_finder", "1", "Desligado, o Finder só aparece no Dock com uma janela aberta."),
        flag("Mostrar o Launchpad", "dock_launchpad", "1", ""),
        lp,
        flag("Mostrar a divisória", "dock_separador", "1", ""),
        flag("Separar os apps abertos que não estão no Dock", "dock_separar_abertos", "1", ""),
        flag("Pôr os ícones fora do formato num quadrado cinza (Tahoe e Golden Gate)", "dock_icones_cinza", "1", ""),
        flag("Mostrar o nome ao passar o ponteiro", "dock_rotulos", "1", ""),
        ind,
        // issue #444: o ponto do Mac é pequeno demais para alguns
        popup("Tamanho do indicador", &["Normal", "Grande"], || (setting("dock_indicador_tamanho", "normal") == "grande") as i32, |i| set_setting("dock_indicador_tamanho", if i == 1 { "grande" } else { "normal" })),
        flag("Mostrar indicadores de aplicativos abertos", "indicadores", "1", ""),
        flag("Animar aplicativos ao abrir", "animar_abertura", "1", ""),
        flag("Pular quando chega uma notificação", "pulo_notificacao", "1", ""),
    ], "Itens e Animações", ""));
    p.groups.push(g(vec![button("Ícones próprios", "Abrir a Pasta…", || {
        let d = icones_dock_dir();
        if d.is_empty() {
            return;
        }
        let _ = std::fs::create_dir_all(&d);
        shell_open(&d, None);
    }, "Ponha um PNG com o nome do .exe (chrome.png, discord.png) ou do app (Google Chrome.png) nesta pasta para trocar o ícone dele no Dock. Imagens de 512 × 512 com a margem do Mac ficam melhores.")], "Ícones", ""));
    p.groups.push(plain(buttons(vec![("Restaurar o Padrão", f0(|| {
        for k in ["dock_espaco", "dock_margem", "dock_folga", "dock_raio", "dock_opacidade"] {
            set_setting(k, "");
        }
        set_setting("dock_cor", "auto");
        set_setting("dock_indicador", "ponto");
        for k in ["dock_launchpad", "dock_separador", "dock_separar_abertos", "dock_rotulos"] {
            set_setting(k, "1");
        }
        rebuild();
    }))])));
    p
}
pub fn personalizar_mesa() -> Page {
    let mut p = Page::default();
    let tam = def(slider("Tamanho dos ícones", 16.0, 128.0, || num_setting("mesa_icone_tamanho", 64.0), set_num("mesa_icone_tamanho"), "Pequeno", "Grande"), 64.0);
    let esp = def(slider("Espaço da grade", -20.0, 80.0, || num_setting("mesa_espaco", 0.0), set_num("mesa_espaco"), "Junto", "Separado"), 0.0);
    let txt = def(slider("Tamanho do texto", 10.0, 16.0, || num_setting("mesa_texto", 12.0), set_num("mesa_texto"), "10", "16"), 12.0);
    p.groups.push(g(vec![
        flag("Mostrar ícones na mesa", "mesa_icones", "1", ""),
        tam,
        esp,
        txt,
        flag1("Alinhar à grade", "mesa_grade", "0"),
        toggle("Usar Pilhas", || setting("mesa_pilhas", "0") == "1", |on| set_setting("mesa_pilhas", if on { "1" } else { "0" }), "Agrupa os arquivos da mesa por tipo."),
    ], "Ícones da Mesa", ""));
    p.groups.push(g(vec![
        flag("Tempo", "widget.tempo.on", "1", ""),
        flag("Relógio", "widget.relogio.on", "1", ""),
        flag("Calendário", "widget.calendario.on", "1", ""),
        flag("Relógio Mundial", "widget.mundial.on", "1", ""),
        flag("Nascer do Sol", "widget.sol.on", "1", ""),
    ], "Widgets na Mesa", ""));
    p.groups.push(plain(buttons(vec![("Restaurar o Padrão", f0(|| {
        for k in ["mesa_icone_tamanho", "mesa_espaco", "mesa_texto"] {
            set_setting(k, "");
        }
        rebuild();
    }))])));
    p
}

// ================= Mesa e Dock
unsafe extern "system" fn mon_cb(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<(String, String)>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(hm, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() || mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 {
        return TRUE;
    }
    let dev = from_w(&mi.szDevice);
    let mut name = dev.strip_prefix("\\\\.\\").unwrap_or(&dev).to_string(); // \\.\DISPLAY2 -> DISPLAY2
    let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    if EnumDisplayDevicesW(PCWSTR(mi.szDevice.as_ptr()), 0, &mut dd, 0).as_bool() && dd.DeviceString[0] != 0 {
        name += &format!(" ({})", from_w(&dd.DeviceString));
    }
    v.push((dev, name));
    TRUE
}
pub fn mesa_dock() -> Page {
    let mut p = Page::default();
    let numf = |k: &str, d: &str| setting(k, d).trim().parse::<f32>().unwrap_or(0.0);
    let size = def(slider("Tamanho", 16.0, 128.0, move || numf("tamanho", "48"), set_num("tamanho"), "Pequeno", "Grande"), 48.0);
    let mag = flag1("Ampliação", "ampliacao", "0");
    let mut mag_size = def(slider("Tamanho da ampliação", 16.0, 256.0, move || numf("ampliacao_tamanho", "128"), set_num("ampliacao_tamanho"), "Pequeno", "Grande"), 128.0);
    mag_size.enabled = setting("ampliacao", "0") == "1";
    // dock_posicao = baixo | esquerda | direita
    let pos = popup("Posição na tela", &["Esquerda", "Embaixo", "Direita"], || match setting("dock_posicao", "baixo").as_str() {
        "esquerda" => 0,
        "direita" => 2,
        _ => 1,
    }, |i| set_setting("dock_posicao", match i {
        0 => "esquerda",
        2 => "direita",
        _ => "baixo",
    }));
    // Monitor do Dock (dock_monitor = nome do monitor, ex. \\.\DISPLAY2; vazio = o principal)
    // PR #355: "todos" = um Dock em cada monitor
    let mut mons: Vec<(String, String)> = vec![(String::new(), "Tela principal".into()), ("todos".into(), "Todos os monitores".into())];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut mons as *mut _ as isize));
    }
    let devs: Vec<String> = mons.iter().map(|m| m.0.clone()).collect();
    let (d1, d2) = (devs.clone(), devs.clone());
    let mut mon_row = popup_v("Monitor do Dock", mons.iter().map(|m| m.1.clone()).collect(), move || {
        let v = setting("dock_monitor", "");
        d1.iter().position(|d| d.eq_ignore_ascii_case(&v)).unwrap_or(0) as i32
    }, move |i| set_setting("dock_monitor", &d2[(i.max(0) as usize).min(d2.len() - 1)]));
    mon_row.enabled = devs.len() > 2;
    // Inteligente: só esconde quando uma janela encosta no Dock (pedido de um usuário no Reddit)
    // issue #179 (PR #187): "Desligado" tira o Dock de vez (para usar outro, como o MyDockFinder), sem reservar espaço
    let hide = popup("Ocultar o Dock", &["Nunca", "Automaticamente", "Quando uma janela encostar nele", "Desligado (nunca aparece)"], || match setting("ocultar", "0").as_str() {
        "1" => 1,
        "inteligente" => 2,
        "desligado" => 3,
        _ => 0,
    }, |i| set_setting("ocultar", match i {
        1 => "1",
        2 => "inteligente",
        3 => "desligado",
        _ => "0",
    }));
    // barrinha na borda onde o Dock oculto fica (sugestão do Discord)
    let mut barra = flag1("Mostrar barra quando o Dock estiver oculto", "dock_barra_oculto", "1");
    barra.enabled = matches!(setting("ocultar", "0").as_str(), "1" | "inteligente");
    // Dock sempre visível sem reservar espaço: as janelas maximizadas usam a tela inteira e passam por baixo do Dock
    let reserva = flag1("Reservar espaço para o Dock", "dock_reservar", "1");
    // issue #8: a janela minimizada vai para o ícone do app
    let min_icon = flag1("Minimizar janelas no ícone do aplicativo", "dock_minimizar_no_icone", "0");
    let anim = flag1("Animar aplicativos ao abrir", "animar_abertura", "1");
    let ind = flag1("Mostrar indicadores de aplicativos abertos", "indicadores", "1");
    // os números dos apps como na barra de tarefas do Windows: badge do WhatsApp e afins, texto da bandeja do Telegram
    let cont = flag("Mostrar os contadores dos apps", "dock_contadores", "0", "O número de mensagens que o app mostra na barra de tarefas do Windows (WhatsApp, Telegram e outros).");
    let dl = flag1("Mostrar a pasta Downloads no Dock", "dock_downloads", "1");
    let previa = flag1("Mostrar a prévia das janelas ao parar o ponteiro", "dock_previa", "0"); // issue #467
    // issue #548: a prévia era grande demais e demorava para abrir: tamanho e espera ajustáveis
    let previa_tam = popup("Tamanho da prévia", &["Pequeno", "Médio", "Grande"], || match setting("dock_previa_tamanho", "m").as_str() {
        "p" => 0,
        "g" => 2,
        _ => 1,
    }, |i| set_setting("dock_previa_tamanho", ["p", "m", "g"][i.min(2) as usize]));
    let previa_atraso = popup("Abrir a prévia", &["Na hora", "Depois de um instante", "Devagar"], || match setting("dock_previa_atraso", "250").as_str() {
        "80" => 0,
        "600" => 2,
        _ => 1,
    }, |i| set_setting("dock_previa_atraso", ["80", "250", "600"][i.min(2) as usize]));
    // issue #452: as janelas voltam para dentro ao soltar por cima da barra de menus ou do Dock (como no Mac)
    let limites = flag1("Manter as janelas entre a barra de menus e o Dock", "limitar_janelas", "1");
    let pers = link("Personalizar o Dock…", || push_page("Personalizar o Dock", personalizar_dock), 0, 0);
    p.groups.push(g(vec![size, mag, mag_size, pos, mon_row, hide, barra, reserva, min_icon, anim, ind, cont, previa, previa_tam, previa_atraso, limites, dl, pers], "Dock", ""));
    // como no macOS 15/26 (Mesa e Dock > Área de Trabalho e Organizador Visual)
    let icons = toggle("Mostrar ícones na mesa", || setting("mesa_icones", "1") != "0", |v| set_setting("mesa_icones", if v { "1" } else { "0" }), "");
    let pers_mesa = link("Personalizar a Mesa…", || push_page("Personalizar a Mesa", personalizar_mesa), 0, 0);
    p.groups.push(g(vec![icons, pers_mesa, popup("Clicar no papel de parede para mostrar a mesa", &["Sempre", "Só no Organizador Visual", "Nunca"], || match setting("clique_mostra_mesa", "palco").as_str() {
        "1" => 0,
        "0" => 2,
        _ => 1,
    }, |i| set_setting("clique_mostra_mesa", match i {
        0 => "1",
        2 => "0",
        _ => "palco",
    }))], "Área de Trabalho", ""));
    let spi_arranging = |on: bool| unsafe {
        let _ = SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(0x0083), on as u32, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    };
    p.groups.push(g(vec![
        toggle("Arrastar janelas para as bordas da tela para organizar", sys::snap_enabled, move |on| {
            sys::set_snap_enabled(on);
            if on && setting("encaixe_windows", "0") == "1" {
                spi_arranging(true);
            }
        }, ""),
        // o Snap do Windows no lugar do nosso (PR #14)
        toggle("Usar o encaixe do Windows (Snap)", || setting("encaixe_windows", "0") == "1", move |v| {
            set_setting("encaixe_windows", if v { "1" } else { "0" });
            if v && sys::snap_enabled() {
                spi_arranging(true);
            } else if !v && find_window("ShellMensagens").is_some() {
                spi_arranging(false);
            }
        }, ""),
        // issue #4: como no Mac, o Finder fica no Alt+Tab mesmo sem janela
        flag("Mostrar o Finder no Alt+Tab mesmo sem janelas", "seletor_finder", "1", ""),
        uri("Navegador padrão", "ms-settings:defaultapps", 0, 0),
    ], "Janelas", ""));
    // Organizador Visual (Stage Manager)
    p.groups.push(g(vec![flag1("Organizador Visual", "organizador", "0")], "", "Os outros apps ficam numa faixa à esquerda; clique numa miniatura para trazer o app."));
    // Cantos Ativos (como no Mac): uma ação por canto da tela; o Shell lê canto_se/sd/ie/id
    const VALS: [&str; 11] = ["nada", "mission", "janelas", "mesa", "launchpad", "notificacoes", "central", "spotlight", "bloquear", "tela", "nota"];
    const NAMES: [&str; 11] = ["Nada", "Mission Control", "Janelas do Aplicativo", "Mesa", "Launchpad", "Central de Notificações", "Central de Controle", "Spotlight", "Bloquear Tela", "Descansar a Tela", "Nota Rápida"];
    let corner = |label: &str, k: &'static str, d: &'static str| popup(label, &NAMES, move || {
        let v = setting(k, d);
        VALS.iter().position(|x| *x == v).unwrap_or(0) as i32
    }, move |i| set_setting(k, VALS[i.clamp(0, 10) as usize]));
    p.groups.push(g(vec![
        corner("Canto superior esquerdo", "canto_se", "nada"),
        corner("Canto superior direito", "canto_sd", "nada"),
        corner("Canto inferior esquerdo", "canto_ie", "nada"),
        corner("Canto inferior direito", "canto_id", "nada"), // issue #439
        note("Leve o ponteiro até um canto da tela para fazer a ação. Não funciona arrastando nem com um app em tela cheia."),
    ], "Cantos Ativos", ""));
    p
}

// ================= Telas
static ALL_RES: Global<bool> = Global::new(false);
pub unsafe fn draw_cover(c: &Ctx, b: &ID2D1Bitmap, area: RectF, rad: f32) {
    let s2 = b.GetSize();
    let k = ((area.right - area.left) / s2.width).max((area.bottom - area.top) / s2.height);
    let (w_, h) = (s2.width * k, s2.height * k);
    let (cx, cy) = ((area.left + area.right) / 2.0, (area.top + area.bottom) / 2.0);
    let pushed = if rad > 0.0 {
        push_round(c, area, rad)
    } else {
        c.rt.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        false
    };
    c.rt.DrawBitmap(b, Some(&rf(cx - w_ / 2.0, cy - h / 2.0, cx + w_ / 2.0, cy + h / 2.0)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
    if pushed {
        c.rt.PopLayer();
    } else if rad <= 0.0 {
        c.rt.PopAxisAlignedClip();
    }
}
pub fn telas() -> Page {
    let mut p = Page::default();
    let mut name = "Tela".to_string();
    unsafe {
        let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        let mut k = 0;
        while EnumDisplayDevicesW(PCWSTR::null(), k, &mut dd, 0).as_bool() {
            k += 1;
            if dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0 {
                let mut mon = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                if EnumDisplayDevicesW(PCWSTR(dd.DeviceName.as_ptr()), 0, &mut mon, 0).as_bool() && mon.DeviceString[0] != 0 {
                    name = from_w(&mon.DeviceString);
                }
                break;
            }
        }
    }
    let mode = sys::current_resolution();
    let wall = sys::wallpaper();
    // monitor com a imagem de fundo na tela e o pé, como no macOS 26; nome embaixo
    let head = custom(150.0, move |c, rr| unsafe {
        let cx = (rr.left + rr.right) / 2.0;
        let ar = if mode.h > 0 { mode.w as f32 / mode.h as f32 } else { 1.6 };
        let h = 78.0;
        let w_ = 220f32.min(h * ar);
        let scr = rf(cx - w_ / 2.0, rr.top + 14.0, cx + w_ / 2.0, rr.top + 14.0 + h);
        fill_rr(c, scr, 5.0, col(0.08, 0.08, 0.09, 1.0));
        let inn = inflate(scr, -3.0);
        if let Some(b) = bitmap_from_file(&wall, 480) {
            draw_cover(c, &b, inn, 0.0);
        } else {
            c.br.SetColor(&c.accent);
            c.rt.FillRectangle(&inn, &c.br);
        }
        fill_rr(c, rf(cx - 22.0, scr.bottom, cx + 22.0, scr.bottom + 6.0), 1.5, col(0.55, 0.55, 0.57, 1.0)); // pé
        text(c, &name, rf(rr.left, scr.bottom + 14.0, rr.right, scr.bottom + 34.0), &c.center, c.text);
        c.br.SetColor(&if c.dark { col(1.0, 1.0, 1.0, 0.1) } else { col(0.0, 0.0, 0.0, 0.08) });
        c.rt.FillRectangle(&rf(rr.left - 20.0, rr.bottom - 1.0, rr.right + 20.0, rr.bottom), &c.br);
    });
    p.groups.push(plain(head));
    // resoluções numa lista dentro da caixa (a atual destacada); "Mostrar todas" abre as de outras proporções
    let all = *ALL_RES.get();
    let cur_ar = if mode.h > 0 { mode.w as f32 / mode.h as f32 } else { 0.0 };
    let mut shown: Vec<sys::Mode> = Vec::new();
    for m in sys::resolutions() {
        if shown.contains(&m) {
            continue;
        }
        if !all && m.h > 0 && (m.w as f32 / m.h as f32 - cur_ar).abs() > 0.02 {
            continue;
        }
        shown.push(m);
    }
    shown.sort_by(|a, b| (b.w * b.h).cmp(&(a.w * a.h)));
    if !all && shown.len() > 6 {
        // as 6 em volta da atual
        let ci = shown.iter().position(|m| *m == mode).unwrap_or(0) as i32;
        let from = (ci - 2).clamp(0, shown.len() as i32 - 6) as usize;
        shown = shown[from..from + 6].to_vec();
    }
    let mut rg = g0(vec![]);
    if !shown.is_empty() {
        let (s1, s2) = (shown.clone(), shown.clone());
        let list = custom(8.0 + shown.len() as f32 * 34.0, move |c, rr| unsafe {
            for (k, m) in s1.iter().enumerate() {
                let r = rf(rr.left + 8.0, rr.top + 4.0 + k as f32 * 34.0, rr.right - 8.0, rr.top + 4.0 + (k + 1) as f32 * 34.0);
                let cur = *m == mode;
                if cur {
                    fill_rr(c, r, 6.0, if c.dark { col(1.0, 1.0, 1.0, 0.16) } else { col(0.0, 0.0, 0.0, 0.08) });
                } else if k > 0 && s1[k - 1] != mode {
                    c.br.SetColor(&c.line);
                    c.rt.FillRectangle(&rf(r.left + 10.0, r.top - 0.5, r.right - 10.0, r.top + 0.5), &c.br);
                }
                text(c, &format!("{} × {}", m.w, m.h), rf(r.left + 10.0, r.top, r.right - 10.0, r.bottom), &c.body, c.text);
            }
        });
        rg.rows.push(on_click_at(list, move |p, rr| {
            let k = ((p.y - rr.top - 4.0) / 34.0) as i32;
            if k >= 0 && (k as usize) < s2.len() {
                sys::set_resolution(s2[k as usize]);
                rebuild();
            }
        }));
    }
    rg.rows.push(toggle("Mostrar todas as resoluções", || *ALL_RES.get(), |on| {
        *ALL_RES.get() = on;
        rebuild();
    }, ""));
    p.groups.push(rg);
    if sys::brightness() >= 0.0 {
        p.groups.push(g0(vec![slider("Brilho", 0.0, 1.0, || sys::brightness().max(0.0), sys::set_brightness, &g1(0xE706), &g1(0xE706))]));
    }
    let rates = sys::refresh_rates();
    if rates.len() > 1 {
        let cr = sys::refresh_rate();
        let ci = rates.iter().position(|r| *r == cr).unwrap_or(0) as i32;
        let ol: Vec<String> = rates.iter().map(|r| format!("{r} Hertz")).collect();
        p.groups.push(g0(vec![popup_v("Taxa de atualização", ol, move || ci, move |k| {
            sys::set_refresh_rate(rates[k as usize]);
        })]));
    }
    p.groups.push(g0(vec![link_v("Escala", || open_uri("ms-settings:display"), 0, 0, || cf!(tr("%d%%"), (sys::scale_factor() * 100.0).round() as i32))]));
    p.groups.push(plain(buttons(vec![("Avançado…", f0(|| open_uri("ms-settings:display-advanced"))), ("Night Shift…", f0(|| open_uri("ms-settings:nightlight")))])));
    p
}

// ================= Protetor de Tela
const SAVER_FILES: [&str; 7] = ["", "scrnsave.scr", "Bubbles.scr", "Ribbons.scr", "Mystify.scr", "PhotoScreensaver.scr", "ssText3d.scr"];
const SAVER_NAMES: [&str; 7] = ["Nenhum", "Em Branco", "Bolhas", "Fitas", "Mistificar", "Fotos", "Texto 3D"];
fn spi(a: SYSTEM_PARAMETERS_INFO_ACTION, ui: u32) {
    unsafe {
        let _ = SystemParametersInfoW(a, ui, None, SPIF_UPDATEINIFILE | SPIF_SENDWININICHANGE);
    }
}
pub fn protetor() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![
        popup("Protetor de tela", &SAVER_NAMES, || {
            let f = reg_sz("Control Panel\\Desktop", "SCRNSAVE.EXE");
            let f = std::path::Path::new(&f).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            (1..7).find(|&i| f.eq_ignore_ascii_case(SAVER_FILES[i])).unwrap_or(0) as i32
        }, |i| unsafe {
            if i == 0 {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), w!("SCRNSAVE.EXE"));
                spi(SPI_SETSCREENSAVEACTIVE, 0);
                return;
            }
            let s = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
            reg_set_sz("Control Panel\\Desktop", "SCRNSAVE.EXE", &format!("{s}\\System32\\{}", SAVER_FILES[i as usize]));
            spi(SPI_SETSCREENSAVEACTIVE, 1);
        }),
        popup_v("Iniciar o protetor de tela quando inativo", minute_labels("Após "), || unsafe {
            let (mut s, mut on) = (0u32, BOOL(0));
            let _ = SystemParametersInfoW(SPI_GETSCREENSAVETIMEOUT, 0, Some(&mut s as *mut u32 as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let _ = SystemParametersInfoW(SPI_GETSCREENSAVEACTIVE, 0, Some(&mut on as *mut BOOL as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            minute_index(if on.as_bool() { (s / 60) as i32 } else { 0 })
        }, |i| {
            let m = MINUTES[i as usize];
            if m != 0 {
                spi(SPI_SETSCREENSAVETIMEOUT, (m * 60) as u32);
            } else {
                spi(SPI_SETSCREENSAVEACTIVE, 0);
            }
        }),
    ]));
    p.groups.push(plain(buttons(vec![("Pré-visualizar", f0(|| {
        let f = reg_sz("Control Panel\\Desktop", "SCRNSAVE.EXE");
        if !f.is_empty() {
            shell_open(&f, Some("/s"));
        }
    }))])));
    p
}

// ================= Spotlight
pub fn spotlight() -> Page {
    let mut p = Page::default();
    // issue #50: o atalho que abre o Spotlight
    let atalho = popup("Atalho do Spotlight", &["Win+Espaço", "Alt+Espaço", "Ctrl+Espaço"], || match setting("atalho_spotlight", "win").as_str() {
        "alt" => 1,
        "ctrl" => 2,
        _ => 0,
    }, |i| set_setting("atalho_spotlight", match i {
        1 => "alt",
        2 => "ctrl",
        _ => "win",
    }));
    p.groups.push(g(vec![atalho], "Teclado", "Com Alt+Espaço ou Ctrl+Espaço, o Win+Espaço volta a trocar o idioma do teclado no Windows."));
    p.groups.push(g(vec![uri("Permissões de Pesquisa", "ms-settings:search-permissions", 0xE721, C_GRAY), uri("Pesquisa no Windows (Indexação)", "ms-settings:cortana-windowssearch", 0xE8B7, C_BLUE)], "Resultados da Pesquisa", "O Spotlight usa o índice de pesquisa do Windows para achar arquivos."));
    p
}

// ================= Imagem de Fundo
const FIT_NAMES: [&str; 6] = ["Centralizar", "Lado a Lado", "Esticar", "Ajustar à Tela", "Preencher Tela", "Estender"];
fn add_photo() {
    unsafe {
        if let Ok(d) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_ALL) {
            let (n, f) = (wz(&tr("Imagens")), wz("*.jpg;*.jpeg;*.png;*.bmp"));
            let spec = [COMDLG_FILTERSPEC { pszName: pc(&n), pszSpec: pc(&f) }];
            let _ = d.SetFileTypes(&spec);
            if d.Show(window()).is_ok() {
                if let Ok(it) = d.GetResult() {
                    if let Ok(p) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                        sys::set_wallpaper(&from_w(p.as_wide()));
                        CoTaskMemFree(Some(p.0 as *const c_void));
                    }
                }
            }
        }
    }
    rebuild();
}
#[derive(Clone)]
struct Item {
    path: String,
    label: String,
}
#[derive(Clone)]
struct Sec {
    title: String,
    items: Rc<Vec<Item>>,
}
static SECS: Global<Option<(Vec<Sec>, u32)>> = Global::new(None);
static OPEN_SECS: Global<BTreeSet<String>> = Global::new(BTreeSet::new());
fn list_images(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.path())
                .filter(|p| p.extension().map(|x| ["jpg", "jpeg", "png"].contains(&x.to_string_lossy().to_lowercase().as_str())).unwrap_or(false))
                .map(|p| p.to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}
fn build_secs() -> Vec<Sec> {
    // na pasta Pictures do perfil (fora do OneDrive); se não existir, na pasta Imagens do Windows
    let mut mac_dir = std::env::var("USERPROFILE").map(|p| format!("{p}\\Pictures\\Wallpapers macOS")).unwrap_or_default();
    if mac_dir.is_empty() || !std::path::Path::new(&mac_dir).exists() {
        mac_dir = sys::known_folder(&FOLDERID_Pictures).map(|p| format!("{p}\\Wallpapers macOS")).unwrap_or_default();
    }
    let mut secs = Vec::new();
    // dinâmicos: o primeiro de cada versão vem antes (a fileira fechada mostra Tahoe, Sequoia, Sonoma…)
    const VERS: [&str; 22] = ["Tahoe", "macOS 27", "Sequoia", "Sonoma", "Ventura", "Monterey", "Big Sur", "Catalina", "Mojave", "High Sierra", "Sierra", "El Capitan", "Yosemite", "Mavericks", "Mountain Lion", "Lion", "Snow Leopard", "Leopard", "Tiger", "Panther", "Jaguar", "Cheetah"];
    let (mut dyn_, mut rest) = (Vec::new(), Vec::new());
    for v in VERS {
        for (k, f) in list_images(&format!("{mac_dir}\\{v}")).into_iter().enumerate() {
            let it = Item { path: f, label: v.into() };
            if k == 0 {
                dyn_.push(it);
            } else {
                rest.push(it);
            }
        }
    }
    dyn_.extend(rest);
    if !dyn_.is_empty() {
        secs.push(Sec { title: "Papéis de Parede Dinâmicos".into(), items: Rc::new(dyn_) });
    }
    // suas fotos: as outras pastas de papel de parede (sem as do macOS); "Adicionar Foto…" é o primeiro quadro
    let mut mine = vec![Item { path: "*adicionar*".into(), label: "Adicionar Foto…".into() }];
    let md = mac_dir.to_lowercase();
    for f in sys::wallpaper_choices() {
        if mac_dir.is_empty() || !f.to_lowercase().starts_with(&md) {
            mine.push(Item { label: file_stem(&f), path: f });
        }
    }
    secs.push(Sec { title: "Suas Fotos".into(), items: Rc::new(mine) });
    for c in ["Paisagem", "Cidades", "Debaixo d'Água", "Terra"] {
        let a: Vec<Item> = list_images(&format!("{mac_dir}\\Aerials\\{c}")).into_iter().map(|f| Item { label: file_stem(&f), path: f }).collect();
        if !a.is_empty() {
            secs.push(Sec { title: c.into(), items: Rc::new(a) });
        }
    }
    let mut mac = Vec::new();
    for f in list_images(&format!("{mac_dir}\\Mac")) {
        // nome do arquivo do site sem resolução e número
        let n = file_stem(&f);
        let mut parts: Vec<String> = n.split(['-', '_']).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
        while parts.last().map(|p| p.chars().next().unwrap().is_ascii_digit()).unwrap_or(false) {
            parts.pop();
        }
        let nice: Vec<String> = parts
            .iter()
            .take(3)
            .map(|w2| match w2.as_str() {
                "macos" => "macOS".into(),
                "imac" => "iMac".into(),
                "macbook" => "MacBook".into(),
                _ => idioma::cap(w2),
            })
            .collect();
        mac.push(Item { path: f, label: nice.join(" ") });
    }
    if !mac.is_empty() {
        secs.push(Sec { title: "Mac".into(), items: Rc::new(mac) });
    }
    secs
}
fn fundo_layout(rr: RectF) -> (RectF, RectF, RectF, RectF) {
    let t = rf(rr.left, rr.top + 6.0, rr.left + 190.0, rr.top + 6.0 + 112.0);
    let bx = rf(t.right + 16.0, rr.top + 6.0, rr.right, rr.top + 6.0 + 50.0);
    // botões embaixo da caixa, alinhados à direita dela (sem passar por cima da imagem em janela estreita)
    let bw = 146f32.min((bx.right - bx.left - 10.0) / 2.0);
    let b2 = rf(bx.right - bw, bx.bottom + 12.0, bx.right, bx.bottom + 38.0);
    let b1 = rf(b2.left - 10.0 - bw, bx.bottom + 12.0, b2.left - 10.0, bx.bottom + 38.0);
    (t, bx, b1, b2)
}
pub fn fundo() -> Page {
    let mut p = Page::default();
    let cur = sys::wallpaper();
    // o ajuste (Preencher, Ajustar...) lido aqui, ao montar a página: no desenho ele era uma chamada COM ao Explorador
    // (IDesktopWallpaper) a cada quadro, que processa mensagens enquanto espera e deixava outro desenho começar no meio
    // deste: a página Papel de Parede piscava (02/12/2026)
    let fit_atual = sys::wallpaper_fit();
    // como no macOS 26: a imagem atual à esquerda; à direita, numa caixa, o nome e o ajuste (menu), e embaixo os botões
    let c1 = cur.clone();
    let head = custom(128.0, move |c, rr| unsafe {
        let (t, bx, b1, b2) = fundo_layout(rr);
        fill_rr(c, t, 8.0, if c.dark { col(1.0, 1.0, 1.0, 0.08) } else { col(0.0, 0.0, 0.0, 0.06) });
        if let Some(b) = bitmap_from_file(&c1, 400) {
            draw_cover(c, &b, t, 8.0);
        }
        fill_rr(c, bx, 12.0, c.group);
        let n = file_stem(&c1);
        let fit = FIT_NAMES[fit_atual.clamp(0, 5) as usize];
        let fw = crate::text_width(fit, &c.body);
        text(c, if n.is_empty() { "Imagem de fundo" } else { &n }, rf(bx.left + 12.0, bx.top, bx.right - fw - 50.0, bx.bottom), &c.body, c.text);
        text(c, fit, rf(bx.right - 38.0 - fw, bx.top, bx.right - 30.0, bx.bottom), &c.body, c.text);
        popup_badge(c, bx.right - 18.0, (bx.top + bx.bottom) / 2.0);
        button_face(c, b1, "Protetor de Tela…");
        button_face(c, b2, "Adicionar Foto…");
    });
    let head = on_click_at(head, |p, rr| {
        let (_, bx, b1, b2) = fundo_layout(rr);
        let inn = |r: RectF| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
        if inn(bx) {
            let opts: Vec<String> = FIT_NAMES.iter().map(|s| s.to_string()).collect();
            let k = menu(rf(bx.right - 160.0, bx.top, bx.right, bx.bottom), &opts, sys::wallpaper_fit());
            if k >= 0 {
                sys::set_wallpaper_fit(k);
                rebuild();
            }
        } else if inn(b1) {
            push_page("Protetor de Tela", protetor);
        } else if inn(b2) {
            add_photo();
        }
    });
    p.groups.push(plain(head));
    // seções como no Ajustes do macOS 26: Papéis de Parede Dinâmicos, Suas Fotos, os Aerials por categoria e Mac
    let now = unsafe { GetTickCount() };
    let fresh = matches!(SECS.get(), Some((_, at)) if now.wrapping_sub(*at) <= 30000);
    if !fresh {
        *SECS.get() = Some((build_secs(), now));
    }
    let secs = SECS.get().as_ref().unwrap().0.clone();
    const TW: f32 = 104.0;
    const TH: f32 = 64.0;
    const LABEL: f32 = 20.0;
    const GAP: f32 = 12.0;
    const HEAD: f32 = 30.0;
    for s in secs {
        let per_row = 4usize;
        let open = OPEN_SECS.get().contains(&s.title);
        let count = if open { s.items.len() } else { s.items.len().min(per_row) };
        let (items, title, cur2) = (s.items.clone(), s.title.clone(), cur.clone());
        let grid = custom(HEAD + count.div_ceil(per_row) as f32 * (TH + LABEL + GAP) + 10.0, move |c, rr| unsafe {
            text(c, &title, rf(rr.left + 2.0, rr.top, rr.right - 160.0, rr.top + 24.0), &c.bold, c.text);
            if items.len() > 4 {
                let _ = c.body.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                text(c, &if open { tr("Mostrar Menos") } else { cf!(tr("Mostrar Todas (%d)"), items.len() as i32) }, rf(rr.right - 200.0, rr.top, rr.right, rr.top + 24.0), &c.body, c.text2);
                let _ = c.body.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            }
            let top = rr.top + HEAD;
            let per = (((rr.right - rr.left + GAP) / (TW + GAP)) as usize).max(1);
            let tw = (rr.right - rr.left - (per - 1) as f32 * GAP) / per as f32;
            let th = tw * TH / TW;
            for (i, it) in items.iter().take(count).enumerate() {
                let x = rr.left + (i % per) as f32 * (tw + GAP);
                let y = top + (i / per) as f32 * (th + LABEL + GAP);
                let t = rf(x, y, x + tw, y + th);
                fill_rr(c, t, 6.0, if c.dark { col(1.0, 1.0, 1.0, 0.06) } else { col(0.0, 0.0, 0.0, 0.05) });
                if it.path == "*adicionar*" {
                    // quadro "Adicionar Foto…": foto com um + no meio
                    let (cx, cy) = ((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
                    stroke_rr(c, rf(cx - 13.0, cy - 10.0, cx + 11.0, cy + 8.0), 3.0, c.text2, 1.5);
                    fill_ellipse(c, pt(cx + 11.0, cy + 8.0), 7.0, c.text2);
                    c.br.SetColor(&if c.dark { col(0.2, 0.2, 0.21, 1.0) } else { col(1.0, 1.0, 1.0, 1.0) });
                    c.rt.FillRectangle(&rf(cx + 10.2, cy + 4.5, cx + 11.8, cy + 11.5), &c.br);
                    c.rt.FillRectangle(&rf(cx + 7.5, cy + 7.2, cx + 14.5, cy + 8.8), &c.br);
                    text(c, &it.label, rf(t.left, t.bottom + 3.0, t.right, t.bottom + LABEL), &c.note_center, c.text);
                    continue;
                }
                if let Some(b) = bitmap_from_file(&it.path, 256) {
                    draw_cover(c, &b, t, 6.0);
                }
                if it.path.eq_ignore_ascii_case(&cur2) {
                    stroke_rr(c, inflate(t, 2.5), 8.0, c.accent, 2.5);
                }
                text(c, &it.label, rf(t.left, t.bottom + 3.0, t.right, t.bottom + LABEL), &c.note_center, c.text);
            }
        });
        let (items, title) = (s.items.clone(), s.title.clone());
        let grid = on_click_at(grid, move |p, rr| {
            if p.y < rr.top + HEAD {
                if p.x > rr.right - 200.0 && items.len() > 4 {
                    let o = OPEN_SECS.get();
                    if !o.remove(&title) {
                        o.insert(title.clone());
                    }
                    rebuild();
                }
                return;
            }
            let top = rr.top + HEAD;
            let per = (((rr.right - rr.left + GAP) / (TW + GAP)) as usize).max(1);
            let tw = (rr.right - rr.left - (per - 1) as f32 * GAP) / per as f32;
            let th = tw * TH / TW;
            let colx = ((p.x - rr.left) / (tw + GAP)).floor() as i32;
            let row = ((p.y - top) / (th + LABEL + GAP)).floor() as i32;
            if colx < 0 || colx as usize >= per || row < 0 {
                return;
            }
            let i = row as usize * per + colx as usize;
            if i >= count {
                return;
            }
            if items[i].path == "*adicionar*" {
                add_photo();
                return;
            }
            sys::set_wallpaper(&items[i].path);
            rebuild();
        });
        p.groups.push(Group { rows: vec![grid], boxed: false, ..Default::default() });
    }
    p
}

// ================= Notificações
pub fn notificacoes() -> Page {
    let mut p = Page::default();
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications";
    p.groups.push(g0(vec![toggle("Permitir notificações", || {
        let (mut v, mut cb) = (1u32, 4u32);
        let k = wz(KEY);
        unsafe {
            let _ = RegGetValueW(HKEY_CURRENT_USER, pc(&k), w!("ToastEnabled"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut c_void), Some(&mut cb));
        }
        v != 0
    }, |on| {
        let v = on as u32;
        let k = wz(KEY);
        unsafe {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, pc(&k), w!("ToastEnabled"), REG_DWORD.0, Some(&v as *const u32 as *const c_void), 4);
        }
    }, "Desligado, os aplicativos não mostram avisos (pode ser preciso reiniciar a sessão).")]));
    p.groups.push(g(vec![uri("Notificações por Aplicativo", "ms-settings:notifications", 0xEA8F, C_RED)], "Notificações dos Aplicativos", ""));
    // banners e Central de Notificações do WacOS (notificacoes.cpp)
    let dur = def(slider("Tempo do banner na tela", 2.0, 30.0, || num_setting("notif_duracao", 5.0), set_num("notif_duracao"), "2 s", "30 s"), 5.0);
    p.groups.push(g(vec![
        flag("Banners do Mac", "banners_mac", "1", "Os avisos dos aplicativos aparecem no canto de cima, no visual do Mac."),
        dur,
        flag("Calendário na Central de Notificações", "central_calendario", "1", ""),
        flag("Relógio na Central de Notificações", "central_relogio", "1", ""),
    ], "Central de Notificações", ""));
    p
}

// ================= Som
static SOUND_TAB: Global<i32> = Global::new(0);
pub fn som() -> Page {
    let mut p = Page::default();
    p.groups.push(g(vec![link("Sons de alerta", || {
        shell_open("control.exe", Some("mmsys.cpl,,2"));
    }, 0, 0)], "Efeitos Sonoros", ""));
    let tabs = custom(44.0, |c, rr| unsafe {
        let (w_, cx) = (160.0, (rr.left + rr.right) / 2.0);
        let seg = rf(cx - w_ / 2.0, rr.top + 10.0, cx + w_ / 2.0, rr.top + 34.0);
        fill_rr(c, seg, 6.0, if c.dark { col(1.0, 1.0, 1.0, 0.08) } else { col(0.0, 0.0, 0.0, 0.06) });
        let on = if *SOUND_TAB.get() == 0 { rf(seg.left + 2.0, seg.top + 2.0, cx - 1.0, seg.bottom - 2.0) } else { rf(cx + 1.0, seg.top + 2.0, seg.right - 2.0, seg.bottom - 2.0) };
        fill_rr(c, on, 5.0, if c.dark { col(1.0, 1.0, 1.0, 0.22) } else { col(1.0, 1.0, 1.0, 1.0) });
        text(c, "Saída", rf(seg.left, seg.top, cx, seg.bottom), &c.center, c.text);
        text(c, "Entrada", rf(cx, seg.top, seg.right, seg.bottom), &c.center, c.text);
    });
    let tabs = on_click_at(tabs, |p, rr| {
        *SOUND_TAB.get() = if p.x < (rr.left + rr.right) / 2.0 { 0 } else { 1 };
        rebuild();
    });
    let mut io = g(vec![tabs], "Saída e Entrada", "");
    let out = *SOUND_TAB.get() == 0;
    for d in sys::audio_devices(out) {
        let (id, name, isdef) = (d.id.clone(), d.name.clone(), d.is_default);
        let r = custom(34.0, move |c, rr| unsafe {
            let b = rf(rr.left + 6.0, rr.top + 2.0, rr.right - 6.0, rr.bottom - 2.0);
            if isdef {
                fill_rr(c, b, 5.0, c.accent);
            }
            text(c, &name, rf(b.left + 10.0, b.top, b.right - 10.0, b.bottom), &c.body, if isdef { col(1.0, 1.0, 1.0, 1.0) } else { c.text });
        });
        io.rows.push(on_click_at(r, move |_, _| {
            sys::set_default_audio(&id);
            rebuild();
        }));
    }
    if out {
        io.rows.push(slider("Volume de saída", 0.0, 1.0, sys::volume, sys::set_volume, &g1(0xE993), &g1(0xE995)));
        io.rows.push(toggle("Mudo", sys::muted, sys::set_muted, ""));
    } else if sys::input_volume() >= 0.0 {
        io.rows.push(slider("Volume de entrada", 0.0, 1.0, || sys::input_volume().max(0.0), sys::set_input_volume, &g1(0xE720), &g1(0xE720)));
    }
    p.groups.push(io);
    p.groups.push(plain(buttons(vec![("Mais Ajustes de Som…", f0(|| open_uri("ms-settings:sound")))])));
    p
}

// ================= Foco, Tempo de Uso, Tela Bloqueada, Privacidade, Senha, Usuários, Contas, Jogos, iCloud
pub fn foco() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE708, C_INDIGO, "Foco", "O Foco silencia notificações enquanto você trabalha. No Windows ele se chama Não Incomodar e Sessões de Foco.")));
    p.groups.push(g0(vec![uri("Não Incomodar", "ms-settings:notifications", 0xE708, C_INDIGO), uri("Sessões de Foco", "ms-clock:", 0xE916, C_INDIGO)]));
    p
}
pub fn tempo_uso() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE916, C_INDIGO, "Tempo de Uso", "O tempo de uso e os limites ficam no Microsoft Family Safety.")));
    p.groups.push(g0(vec![uri("Família e Limites", "ms-settings:family-group", 0xE716, C_INDIGO), uri("Histórico de Atividades", "ms-settings:privacy-activityhistory", 0xE81C, C_GRAY)]));
    p
}
pub fn tela_bloqueada() -> Page {
    let mut p = Page::default();
    // a imagem de fundo da tela de bloqueio do WacOS saiu junto com ela (21/11/2026); fica o que é do Windows
    p.groups.push(g0(vec![
        popup_v("Desligar a tela quando inativo", minute_labels("Após "), || minute_index(sys::display_off_minutes()), |i| sys::set_display_off_minutes(MINUTES[i as usize])),
        toggle("Exigir senha ao sair do protetor de tela", || reg_sz("Control Panel\\Desktop", "ScreenSaverIsSecure").starts_with('1'), |on| reg_set_sz("Control Panel\\Desktop", "ScreenSaverIsSecure", if on { "1" } else { "0" }), ""),
    ]));
    p
}
pub fn privacidade() -> Page {
    let mut p = Page::default();
    p.groups.push(g(vec![
        uri("Serviços de Localização", "ms-settings:privacy-location", 0xE707, C_BLUE),
        uri("Câmera", "ms-settings:privacy-webcam", 0xE722, C_GRAY),
        uri("Microfone", "ms-settings:privacy-microphone", 0xE720, C_ORANGE),
        uri("Contatos", "ms-settings:privacy-contacts", 0xE77B, C_GRAY),
        uri("Calendários", "ms-settings:privacy-calendar", 0xE787, C_RED),
        uri("Fotos", "ms-settings:privacy-pictures", 0xE8B9, C_PINK),
        uri("Arquivos e Pastas", "ms-settings:privacy-documents", 0xE8B7, C_BLUE),
        uri("Acesso Total ao Disco", "ms-settings:privacy-broadfilesystemaccess", 0xEDA2, C_GRAY),
    ], "Privacidade", ""));
    p.groups.push(g0(vec![uri("Análise e Melhorias", "ms-settings:privacy-feedback", 0xE9D9, C_BLUE), uri("Publicidade", "ms-settings:privacy-general", 0xE789, C_BLUE)]));
    p.groups.push(g(vec![uri("Segurança do Windows", "windowsdefender:", 0xE83D, C_BLUE), uri("Encontrar Meu Dispositivo", "ms-settings:findmydevice", 0xE707, C_GREEN)], "Segurança", ""));
    p
}
pub fn senha() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE928, C_PINK, "Windows Hello e Senha", "Digital, rosto, PIN e a senha de início de sessão.")));
    p.groups.push(g0(vec![uri("Opções de Início de Sessão", "ms-settings:signinoptions", 0xE928, C_PINK), uri("Configurar Digital", "ms-settings:signinoptions-launchfingerprintenrollment", 0xE928, C_PINK), uri("Configurar Rosto", "ms-settings:signinoptions-launchfaceenrollment", 0xE77B, C_GRAY)]));
    p
}
pub fn usuarios() -> Page {
    let mut p = Page::default();
    let inf = sys::about();
    let mut gr = g0(vec![]);
    for u in sys::local_users() {
        let mut r = value_s(&u, if u.eq_ignore_ascii_case(&inf.user) { "Você" } else { "" });
        r.icon = 0xE77B;
        r.icon_color = C_GRAY;
        gr.rows.push(r);
    }
    if gr.rows.is_empty() {
        gr.rows.push(value_s(&inf.full_name, "Você"));
    }
    p.groups.push(gr);
    p.groups.push(plain(buttons(vec![("Adicionar Usuário…", f0(|| open_uri("ms-settings:otherusers")))])));
    p
}
pub fn contas_internet() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![uri("E-mail e Contas", "ms-settings:emailandaccounts", '@' as u16, C_BLUE), uri("Contas de Trabalho ou Escola", "ms-settings:workplace", 0xE821, C_GRAY)]));
    p
}
pub fn jogos() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![uri("Barra de Jogo", "ms-settings:gaming-gamebar", 0xE7FC, C_GREEN), uri("Capturas", "ms-settings:gaming-gamedvr", 0xE714, C_GRAY), uri("Modo de Jogo", "ms-settings:gaming-gamemode", 0xE945, C_GREEN)]));
    p
}
pub fn nuvem() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE753, C_CYAN, "OneDrive", "No Windows, a nuvem dos seus arquivos e fotos é o OneDrive.")));
    p.groups.push(g0(vec![uri("Backup do Windows", "ms-settings:backup", 0xE753, C_CYAN)]));
    p
}

// ================= Teclado, Mouse, Trackpad, Impressoras
// Captura de Tela: onde as capturas vão (issue #8). O app de captura guarda as opções em %APPDATA%\Shell\captura.txt
// (destino=0 Mesa, 1 Documentos, 2 Área de Transferência, 3 Imagens › Capturas de Tela (o padrão), 4 Outro Local)
fn captura_txt() -> std::path::PathBuf {
    data_path("captura.txt")
}
fn captura_linhas() -> Vec<String> {
    app2d::read_lines(&captura_txt()).into_iter().map(|l| l.trim_start_matches('\u{feff}').to_string()).filter(|l| !l.is_empty()).collect()
}
fn captura_valor(k: &str, d: &str) -> String {
    let k = format!("{k}=");
    captura_linhas().iter().find_map(|l| l.strip_prefix(&k).map(|v| v.to_string())).unwrap_or(d.to_string())
}
fn captura_gravar(dest: i32, outro: Option<&str>) {
    let mut v: Vec<String> = captura_linhas().into_iter().filter(|l| !l.starts_with("destino=") && !(outro.is_some() && l.starts_with("outro="))).collect();
    v.push(format!("destino={dest}"));
    if let Some(o) = outro {
        v.push(format!("outro={o}"));
    }
    let p = captura_txt();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    app2d::write_lines(&p, &v);
}
fn escolher_pasta_captura() -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let o = d.GetOptions().unwrap_or_default();
        let _ = d.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let t = wz(&tr("Salvar Capturas de Tela em"));
        let _ = d.SetTitle(pc(&t));
        d.Show(window()).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = from_w(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const c_void));
        Some(s)
    }
}
pub fn teclado() -> Page {
    let mut p = Page::default();
    {
        // ordem do menu: Mesa, Documentos, Imagens › Capturas de Tela, Área de Transferência, Outro Local
        const K_DEST: [i32; 5] = [0, 1, 3, 2, 4];
        let outro = captura_valor("outro", "");
        let outro_nome = if outro.is_empty() { tr("Outro Local…") } else { std::path::Path::new(&outro).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(outro.clone()) };
        p.groups.push(g(vec![
            popup_v("Salvar em", vec!["Mesa".into(), "Documentos".into(), "Imagens › Capturas de Tela".into(), "Área de Transferência".into(), outro_nome], || {
                let d: i32 = captura_valor("destino", "3").trim().parse().unwrap_or(3);
                K_DEST.iter().position(|x| *x == d).unwrap_or(2) as i32
            }, |i| {
                let d = K_DEST[i.clamp(0, 4) as usize];
                if d == 4 {
                    match escolher_pasta_captura() {
                        Some(pasta) => captura_gravar(4, Some(&pasta)),
                        None => {
                            rebuild();
                            return;
                        }
                    }
                } else {
                    captura_gravar(d, None);
                }
                rebuild();
            }),
            note("Win+Shift+3 tela inteira, Win+Shift+4 região, Win+Shift+5 a barra de Captura de Tela (com as mesmas opções em Opções). Segure Ctrl para copiar em vez de salvar."),
        ], "Capturas de Tela", ""));
    }
    p.groups.push(g0(vec![
        slider("Repetição de tecla", 0.0, 31.0, || sys::key_repeat() as f32, |v| sys::set_key_repeat(v.round() as i32), "Lenta", "Rápida"),
        slider("Atraso até repetir", 0.0, 3.0, || (3 - sys::key_delay()) as f32, |v| sys::set_key_delay(3 - v.round() as i32), "Longo", "Curto"),
    ]));
    p.groups.push(g(vec![uri("Fontes de Entrada", "ms-settings:keyboard", 0xE765, C_GRAY), uri("Ditado", "ms-settings:speech", 0xE720, C_GRAY), uri("Digitação", "ms-settings:typing", 0xE765, C_GRAY)], "Entrada de Texto", ""));
    p.groups.push(g(vec![
        flag1("Atalhos do Mac para apps", "atalhos_mac", "1"),
        flag("Alt+Tab: seletor de apps do Mac", "seletor_mac", "1", ""),
        popup("Win+H", &["Ocultar o app", "Digitação por voz do Windows"], || (setting("atalho_win_h", "ocultar") == "voz") as i32, |i| set_setting("atalho_win_h", if i == 1 { "voz" } else { "ocultar" })),
        note("Win+Q encerra o app, Win+H oculta o app e Win+W fecha a janela, como Command no Mac. Desligado, esses atalhos voltam ao Windows."),
    ], "Atalhos", ""));
    // issue #568: qualquer tecla para o Launchpad, o Spotlight e os outros recursos (pedido de 02/12/2026)
    {
        let mut rows = vec![popup("Tecla Windows sozinha", &["Launchpad", "Spotlight", "Mission Control", "Siri", "Assistente da Ilha", "Central de Controle", "Central de Notificações", "Nada", "Menu Iniciar do Windows"], || {
            if setting("tecla_windows_launchpad", "1") == "0" {
                return 8;
            }
            match setting("tecla_win_sozinha", "launchpad").as_str() {
                "spotlight" => 1,
                "mission" => 2,
                "siri" => 3,
                "ilha_ia" => 4,
                "central" => 5,
                "notificacoes" => 6,
                "nada" => 7,
                _ => 0,
            }
        }, |i| {
            set_setting("tecla_windows_launchpad", if i == 8 { "0" } else { "1" });
            if i < 8 {
                set_setting("tecla_win_sozinha", ["launchpad", "spotlight", "mission", "siri", "ilha_ia", "central", "notificacoes", "nada"][i.clamp(0, 7) as usize]);
            }
        })];
        for (i, (id, nome, padrao)) in ATALHOS.iter().enumerate() {
            let atual = setting(&format!("atalho_{id}"), "");
            let texto = if atual.is_empty() { padrao.to_string() } else { atalho_nome(&atual) };
            let _ = i;
            rows.push(button(nome, &texto, move || grava_atalho(id), ""));
        }
        rows.push(button("Atalhos de Teclado", "Restaurar Padrões", || {
            for (id, _, _) in ATALHOS.iter() {
                set_setting(&format!("atalho_{id}"), "");
            }
            set_setting("tecla_win_sozinha", "launchpad");
            set_setting("tecla_windows_launchpad", "1");
            rebuild();
        }, ""));
        rows.push(note("Clique num atalho e aperte as teclas novas (Esc cancela). O atalho escolhido vale antes dos atalhos fixos do WacOS e dos apps."));
        p.groups.push(g(rows, "Atalhos de Teclado", ""));
    }
    // PR #339: mapeamento do teclado ao estilo Mac
    p.groups.push(g(vec![
        flag1("Trocar Alt e Ctrl esquerdos", "trocar_alt_ctrl_esquerdos", "0"),
        flag1("Atalhos de Espaço do Mac", "atalhos_espaco_mac", "0"),
        note("Alt esquerdo + Espaço abre o Spotlight. Ctrl esquerdo + Espaço alterna o idioma de entrada."),
        flag1("Evitar conflitos com outros mapeadores", "parar_mapeamentos_externos", "0"),
        note("Encerra o Keyboard Manager do PowerToys enquanto o mapeamento do WacOS está ativo. Para reativá-lo, desligue esta opção e reative o módulo no PowerToys. Saia dos scripts do AutoHotkey antes de usar o mapeamento do WacOS."),
    ], "Mapeamento do Teclado", ""));
    p
}
/// issue #568: as ações com atalho próprio (a mesma lista e ordem do shell/src/teclas.rs) e o atalho fixo de cada uma
const ATALHOS: [(&str, &str, &str); 13] = [
    ("launchpad", "Launchpad", "Win"),
    ("spotlight", "Spotlight", "Win+Espaço"),
    ("mission", "Mission Control", "Win+Tab"),
    ("siri", "Siri", "Win+S"),
    ("ilha_ia", "Assistente da Ilha", "Win+J"),
    ("central", "Central de Controle", "Win+A"),
    ("notificacoes", "Central de Notificações", "Win+N"),
    ("ajustes", "Ajustes do Sistema", "Win+I"),
    ("finder", "Finder", "Win+E"),
    ("mesa", "Mostrar a Mesa", "Win+D"),
    ("captura", "Captura de Tela", "Win+Shift+5"),
    ("monitor", "Monitor de Atividade", "Ctrl+Shift+Esc"),
    ("bloquear", "Bloquear Tela", "Ctrl+Win+Q"),
];
/// "ctrl+win+75" → "Ctrl+Win+K" (o nome da tecla vem do Windows, no idioma do teclado)
fn atalho_nome(s: &str) -> String {
    let mut out = String::new();
    for p in s.split('+') {
        match p {
            "ctrl" => out += "Ctrl+",
            "alt" => out += "Alt+",
            "shift" => out += "Shift+",
            "win" => out += "Win+",
            n => {
                let vk: u32 = n.parse().unwrap_or(0);
                out += &tecla_nome(vk);
            }
        }
    }
    out
}
fn tecla_nome(vk: u32) -> String {
    use comum::windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyNameTextW, MapVirtualKeyW, MAPVK_VK_TO_VSC};
    unsafe {
        let sc = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        // setas, Insert/Delete/Home/End/PgUp/PgDn e a barra do teclado numérico são "estendidas"
        let ext = [0x21u32, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x6F].contains(&vk);
        let mut b = [0u16; 64];
        let n = GetKeyNameTextW(((sc << 16) | if ext { 1 << 24 } else { 0 }) as i32, &mut b);
        if n > 0 {
            from_w(&b[..n as usize])
        } else {
            format!("#{vk}")
        }
    }
}
static GRAVANDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GRAVA_MODS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static GRAVADO: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// enquanto grava, este gancho (o mais novo, então o primeiro a ver as teclas) come tudo: nem o shell nem o Windows
/// abrem nada com as teclas apertadas
unsafe extern "system" fn grava_hook(code: i32, w_: WPARAM, l: LPARAM) -> LRESULT {
    use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
    use std::sync::atomic::Ordering;
    if code == HC_ACTION as i32 && GRAVANDO.load(Ordering::Relaxed) {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let vk = k.vkCode;
        let down = w_.0 == WM_KEYDOWN as usize || w_.0 == WM_SYSKEYDOWN as usize;
        let bit = match VIRTUAL_KEY(vk as u16) {
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => 1,
            VK_LMENU | VK_RMENU | VK_MENU => 2,
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => 4,
            VK_LWIN | VK_RWIN => 8,
            _ => 0,
        };
        if bit != 0 {
            let m = GRAVA_MODS.load(Ordering::Relaxed);
            GRAVA_MODS.store(if down { m | bit } else { m & !bit }, Ordering::Relaxed);
        } else if down {
            let m = GRAVA_MODS.load(Ordering::Relaxed);
            if vk != VK_ESCAPE.0 as u32 || m != 0 {
                let mut s = String::new();
                for (b, n) in [(1u8, "ctrl"), (2, "alt"), (4, "shift"), (8, "win")] {
                    if m & b != 0 {
                        s += n;
                        s += "+";
                    }
                }
                s += &vk.to_string();
                *GRAVADO.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
            }
            GRAVANDO.store(false, Ordering::Relaxed);
        }
        return LRESULT(1);
    }
    CallNextHookEx(None, code, w_, l)
}
/// issue #568: grava o próximo atalho apertado para a ação (Esc cancela; 15 s sem nada, desiste)
fn grava_atalho(id: &str) {
    use std::sync::atomic::Ordering;
    unsafe {
        *GRAVADO.lock().unwrap_or_else(|e| e.into_inner()) = None;
        GRAVA_MODS.store(0, Ordering::Relaxed);
        GRAVANDO.store(true, Ordering::Relaxed);
        let hi = comum::windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default();
        let Ok(hk) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(grava_hook), hi, 0) else {
            GRAVANDO.store(false, Ordering::Relaxed);
            return;
        };
        // o aviso: uma janelinha centrada sobre os Ajustes
        let mut wr = RECT::default();
        let _ = GetWindowRect(window(), &mut wr);
        let (ww, wh) = (420, 64);
        let t = wz(&format!("{}\n{}", tr("Aperte o novo atalho…"), tr("Esc cancela")));
        let aviso = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("STATIC"), pc(&t), WS_POPUP | WS_BORDER | WS_VISIBLE | WINDOW_STYLE(1), (wr.left + wr.right - ww) / 2, (wr.top + wr.bottom - wh) / 2, ww, wh, window(), None, hi, None).unwrap_or_default();
        let t0 = GetTickCount();
        let mut m = MSG::default();
        while GRAVANDO.load(Ordering::Relaxed) && GetTickCount().wrapping_sub(t0) < 15000 {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        GRAVANDO.store(false, Ordering::Relaxed);
        let _ = UnhookWindowsHookEx(hk);
        if !aviso.0.is_null() {
            let _ = DestroyWindow(aviso);
        }
    }
    let novo = GRAVADO.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(s) = novo {
        // o mesmo atalho em outra ação sai de lá
        for (outro, _, _) in ATALHOS.iter() {
            if *outro != id && setting(&format!("atalho_{outro}"), "") == s {
                set_setting(&format!("atalho_{outro}"), "");
            }
        }
        set_setting(&format!("atalho_{id}"), &s);
    }
    rebuild();
}
pub fn mouse() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![
        slider("Velocidade de rastreamento", 1.0, 20.0, || sys::mouse_speed() as f32, |v| sys::set_mouse_speed(v.round() as i32), "Lenta", "Rápida"),
        slider("Velocidade do clique duplo", 200.0, 900.0, || (1100 - sys::double_click_ms()) as f32, |v| sys::set_double_click_ms(1100 - v.round() as i32), "Lenta", "Rápida"),
        slider("Velocidade de rolagem", 1.0, 20.0, || sys::wheel_lines() as f32, |v| sys::set_wheel_lines(v.round() as i32), "Lenta", "Rápida"),
        popup("Clique secundário", &["Clicar no Lado Direito", "Clicar no Lado Esquerdo"], || sys::buttons_swapped() as i32, |i| sys::set_buttons_swapped(i == 1)),
    ]));
    p.groups.push(plain(buttons(vec![("Avançado…", f0(|| open_uri("ms-settings:mousetouchpad")))])));
    p
}
pub fn trackpad() -> Page {
    let mut p = Page::default();
    p.groups.push(g0(vec![uri("Toque e Gestos", "ms-settings:devices-touchpad", 0xEFA5, C_GRAY)]));
    p
}
pub fn impressoras() -> Page {
    let mut p = Page::default();
    let list = sys::printers();
    if !list.is_empty() {
        let (l1, l2) = (list.clone(), list.clone());
        p.groups.push(g0(vec![popup_v("Impressora padrão", list.clone(), move || {
            let d = sys::default_printer();
            l1.iter().position(|x| *x == d).map(|x| x as i32).unwrap_or(-1)
        }, move |i| sys::set_printer_default(&l2[i as usize]))]));
        let mut gr = g(vec![], "Impressoras", "");
        for n in &list {
            let mut r = value_s(n, "");
            r.icon = 0xE749;
            r.icon_color = C_GRAY;
            gr.rows.push(r);
        }
        p.groups.push(gr);
    } else {
        p.groups.push(g0(vec![note("Nenhuma impressora.")]));
    }
    p.groups.push(plain(buttons(vec![("Adicionar Impressora, Scanner ou Fax…", f0(|| open_uri("ms-settings:printers")))])));
    p
}

// ================= Experimental: o que ainda está em teste, num lugar só (pedido do usuário, 23/11/2026)
pub fn experimental() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE945, C_ORANGE, "Experimental", "Recursos que ainda estão em teste. Podem mudar ou ter falhas: ligue para experimentar e conte o que achou no GitHub do WacOS.")));
    // a barra de título do Mac nos programas do Windows (WacOSWindow.dll): ligada por padrão; desligar reinicia o Shell
    let tit = toggle("Barra de título do Mac em todos os apps", || setting("janelas_mac", "1") != "0", |v| {
        set_setting("janelas_mac", if v { "1" } else { "0" });
        if let Some(sh) = shell_msg_window() {
            unsafe {
                let _ = PostMessageW(sh, reg_msg("ShellReiniciar"), WPARAM(0), LPARAM(0));
            }
        }
    }, "Os programas do Windows ganham a barra de título e os três botões do Mac. Ao mudar, o WacOS reinicia (os apps continuam abertos).");
    let propria = flag1("Botões do Mac nos apps com barra própria", "barra_mac_propria", "0");
    let mut propria = propria;
    propria.detail = "Edge, Chrome, Figma, Discord, VS Code e outros apps que desenham a própria barra ganham os botões do Mac no lugar dos do Windows. Vale para as janelas abertas depois de mudar.".into();
    p.groups.push(g(vec![tit, propria], "Janelas", ""));
    let shell_win = toggle("Abrir no lugar da área de trabalho do Windows", crate::paginas::shell_do_windows, |on| {
        crate::paginas::set_shell_do_windows(on);
        rebuild();
    }, "O WacOS abre já no login, sem a área de trabalho do Windows piscar antes. Vale no próximo login.");
    // issue #159: esconde o nome do Windows no Sobre deste Mac (Ajustes e a janela "Sobre Este Mac")
    let sem_win = toggle(
        "Ocultar menções ao Windows",
        || setting("ocultar_windows", "0") == "1",
        |v| {
            set_setting("ocultar_windows", if v { "1" } else { "0" });
            rebuild();
        },
        "Tira a versão e a compilação do Windows do Sobre. Reabra a janela \"Sobre Este Mac\" para ver a mudança.",
    );
    p.groups.push(g(vec![shell_win, sem_win], "Sistema", ""));
    // build-63: a tela de bloqueio e de login do Mac (AuthUX), EXPERIMENTAL e desligada por padrão. Só aparece com a pasta
    // tools\authux do pacote; ligar roda o instalar.ps1 dela como administrador (com as proteções do AuthUX), desligar o
    // desinstalar.ps1, que devolve a tela do Windows
    let pasta_authux = {
        let b = crate::paginas::bin_dir();
        let raiz = b.rsplit_once('\\').map(|x| x.0.to_string()).unwrap_or(b);
        format!("{raiz}\\tools\\authux")
    };
    if std::path::Path::new(&format!("{pasta_authux}\\instalar.ps1")).exists() {
        let pa = pasta_authux.clone();
        let lock = toggle(
            "Tela de bloqueio e de login do Mac (AuthUX)",
            authux_instalado,
            move |on| {
                if on {
                    // dois avisos antes de ativar (pedido do usuário): pode dar problema no login, e como desfazer
                    let aviso1 = format!(
                        "{}\n\n{}\n\n{}",
                        tr("ATENÇÃO: isto é experimental e pode dar problema na tela de login do Windows (tela preta, login travado, não aparecer a senha). Use por sua conta e risco."),
                        tr("Só funciona no Windows 11 24H2/25H2 (64 bits); uma atualização grande do Windows pode quebrar. Se o PC usa BitLocker, tenha a chave de recuperação à mão antes."),
                        atalhos_authux()
                    );
                    if app2d::message_box(&aviso1, &tr("Tela de bloqueio do Mac (experimental)"), MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2) != IDOK {
                        rebuild();
                        return;
                    }
                    let aviso2 = tr("Último aviso: a tela de bloqueio e de login do Windows será trocada pela do Mac. Se algo der errado, você pode ficar sem conseguir entrar até usar um dos atalhos de saída. O Windows vai pedir permissão de administrador e um ponto de restauração é criado antes. Instalar mesmo assim?");
                    if app2d::message_box(&aviso2, &tr("Instalar a tela de bloqueio do Mac?"), MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2) != IDOK {
                        rebuild();
                        return;
                    }
                } else if app2d::message_box(&tr("A tela de bloqueio e de login do Windows volta. O Windows pede permissão de administrador."), &tr("Voltar à tela do Windows?"), MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2) != IDOK {
                    rebuild();
                    return;
                }
                let script = format!("{pa}\\{}", if on { "instalar.ps1" } else { "desinstalar.ps1" });
                // issue #543: o instalador recusava a versão do Windows (código 2) e a janela fechava sem dizer o porquê.
                // Agora o código de saída é lido e, se não for 0, o fim do C:\AuthUX-backup\install.log aparece num aviso
                std::thread::spawn(move || unsafe {
                    use comum::windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
                    use comum::windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
                    let args = wz(&format!("-NoProfile -ExecutionPolicy Bypass -File \"{script}\""));
                    let mut sei = SHELLEXECUTEINFOW { cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS, lpVerb: w!("runas"), lpFile: w!("powershell.exe"), lpParameters: pc(&args), nShow: SW_SHOWNORMAL.0, ..Default::default() };
                    if ShellExecuteExW(&mut sei).is_err() || sei.hProcess.is_invalid() {
                        return; // UAC recusado: nada mudou
                    }
                    WaitForSingleObject(sei.hProcess, INFINITE);
                    let mut code = 0u32;
                    let _ = GetExitCodeProcess(sei.hProcess, &mut code);
                    let _ = CloseHandle(sei.hProcess);
                    if code == 0 {
                        return;
                    }
                    let log = std::fs::read("C:\\AuthUX-backup\\install.log").map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                    let fim: Vec<&str> = log.lines().rev().take(8).collect();
                    let fim = fim.into_iter().rev().collect::<Vec<_>>().join("\n");
                    let txt = format!("{} {code}\n\n{fim}", tr("A tela de bloqueio do Mac não foi instalada (nada foi mudado). Código de saída:"));
                    let t = wz(&txt);
                    let c = wz(&tr("Tela de bloqueio do Mac"));
                    MessageBoxW(None, pc(&t), pc(&c), MB_OK | MB_ICONWARNING | MB_TOPMOST);
                });
            },
            "Experimental. Troca a tela de bloqueio e de login do Windows pela do Mac. Precisa de administrador e só funciona nas versões do Windows testadas.",
        );
        // as saídas sempre à vista, para lembrar como desativar
        // crédito aos autores do AuthUX (GPL-3.0), pedido do usuário
        // o fundo da tela de bloqueio do Mac: o AuthUX lê C:\Windows\Web\Screen\macOS\personalizado.jpg (sem ele, o
        // papel do tema). A pasta é do Windows: cada troca pede administrador
        let fundo = vec![
            button("Fundo da tela de bloqueio", "Escolher Imagem…", || {
                if let Some(f) = app2d::pick_file(false, &[("Imagens", "*.jpg;*.jpeg;*.png;*.bmp;*.webp")], None, None) {
                    papel_bloqueio(Some(f));
                }
            }, "A imagem aparece na tela de bloqueio e de login do Mac (AuthUX). O Windows pede permissão de administrador."),
            button("Usar o papel de parede da mesa", "Usar", || {
                let mut b = [0u16; 520];
                unsafe {
                    let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, b.len() as u32, Some(b.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                }
                let f = from_w(&b);
                if !f.is_empty() && std::path::Path::new(&f).exists() {
                    papel_bloqueio(Some(f));
                }
            }, ""),
            button("Voltar ao fundo padrão", "Usar o Padrão", || papel_bloqueio(None), ""),
        ];
        p.groups.push(g(vec![lock, note(&atalhos_authux()), note(&tr("Feita sobre o AuthUX, projeto de código aberto da World Windows Federation e seus contribuidores (GPL-3.0), baseado no ConsoleLogon. O código-fonte vem junto de cada versão do WacOS no GitHub."))], "Tela de Bloqueio", ""));
        p.groups.push(g(fundo, "", ""));
    }
    // BETA-TEST (27/11/2026): trocar entre o WacOS do C++ e a edição em Rust (WacOSTroca.exe). Aqui é a edição em Rust:
    // a opção aparece ligada, e desligá-la volta para o C++ (só se o C++ estiver instalado)
    let cpp = format!("{}\\Programs\\WacOS\\bin\\WacOSShell.exe", std::env::var("LOCALAPPDATA").unwrap_or_default());
    if !comum::edicao::UNICA && std::path::Path::new(&cpp).exists() {  // na edição única não há outra para onde voltar
        let beta = toggle(
            "Usar a edição em Rust",
            || true,
            |on| {
                if on {
                    return;
                }
                let r = app2d::message_box(
                    &tr("O WacOS em Rust vai fechar e o WacOS de sempre abre no lugar dele, com os mesmos ajustes. Ele também passa a abrir no login."),
                    &tr("Voltar para o WacOS de sempre?"),
                    MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                );
                if r != IDOK {
                    rebuild();
                    return;
                }
                let troca = format!("{}\\WacOSTroca.exe", crate::paginas::bin_dir());
                let _ = std::process::Command::new(&troca).arg("--para-cpp").spawn();
            },
            "Versão nova do WacOS, reescrita em Rust: mais leve e em teste. Desligue para voltar ao WacOS de sempre. Se ela não abrir direito, ou fechar sozinha duas vezes em 10 minutos, o WacOS de sempre volta sozinho.",
        );
        let mut linhas = vec![beta];
        let ultima = std::fs::read_to_string(std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("Shell").join("beta.txt")).unwrap_or_default();
        if let Some(m) = ultima.lines().find_map(|l| l.strip_prefix("ultima_volta=")).filter(|m| !m.is_empty() && *m != "pedido do usuário") {
            linhas.push(note(&format!("{} {}.", tr("Da última vez, o WacOS voltou sozinho para a versão de sempre:"), tr(m))));
        }
        p.groups.push(g(linhas, "BETA-TEST", ""));
    }
    p
}

// ================= a barra lateral
static ITEMS: Global<Vec<SideItem>> = Global::new(Vec::new());
pub fn sidebar_items() -> &'static mut Vec<SideItem> {
    let items = ITEMS.get();
    if !items.is_empty() {
        return items;
    }
    let battery = sys::has_battery().is_some();
    let it = |name: &str, glyph: u16, color: u32, b: fn() -> Page, group: i32, kw: &str, id: &str| SideItem { name: name.into(), glyph, color, build: Rc::new(b), group, keywords: kw.into(), id: id.into() };
    *items = vec![
        it("Wi\u{2011}Fi", 0xE701, C_BLUE, wifi, 0, "wifi rede sem fio internet", "wifi"),
        it("Bluetooth", 0xE702, C_BLUE, bluetooth, 0, "fone mouse teclado dispositivos", "bluetooth"),
        it("Rede", 0xE774, C_BLUE, rede, 0, "ethernet internet ip firewall vpn proxy", "rede"),
        it(if battery { "Bateria" } else { "Energia" }, if battery { 0xE83F } else { 0xE945 }, C_GREEN, energia, 0, "energia bateria repouso suspender modo desempenho", "energia"),
        it("Geral", 0xE713, C_GRAY, geral, 1, "sobre atualização armazenamento data hora idioma início", "geral"),
        it("Acessibilidade", 0xE776, C_BLUE, acessibilidade, 1, "narrador lupa legendas", "acessibilidade"),
        it("Aparência", 1, 0x1C1C1E, aparencia, 1, "tema escuro claro destaque cor", "aparencia"),
        it("Apple Intelligence e Siri", 0xE720, C_PURPLE, inteligencia, 1, "copilot fala voz assistente", "inteligencia"),
        it("Central de Controle", 0xE9E9, C_GRAY, central_controle, 1, "barra de menus relógio ícones microfone câmera", "central"),
        it("Ilha Dinâmica", 0xE7F4, 0x1C1C1E, ilha_dinamica, 1, "notch ilha dinâmica música timer copiado estante", "ilha"),
        it("Mesa e Dock", 0xE7F4, 0x1C1C1E, mesa_dock, 1, "dock tamanho ampliação ocultar janelas", "dock"),
        it("Telas", 0xE706, C_BLUE, telas, 1, "monitor brilho resolução escala night shift", "telas"),
        it("Protetor de Tela", 0xE8B9, C_CYAN, protetor, 1, "proteção de tela", "protetor"),
        it("Spotlight", 0xE721, C_GRAY, spotlight, 1, "pesquisa busca índice", "spotlight"),
        it("Imagem de Fundo", 0xE771, C_TEAL, fundo, 1, "papel de parede wallpaper", "fundo"),
        it("Notificações", 0xEA8F, C_RED, notificacoes, 2, "avisos alertas", "notificacoes"),
        it("Som", 0xE767, C_PINK, som, 2, "volume saída entrada alto-falante microfone", "som"),
        it("Foco", 0xE708, C_INDIGO, foco, 2, "não incomodar", "foco"),
        it("Tempo de Uso", 0xE916, C_INDIGO, tempo_uso, 2, "família limites", "tempo"),
        it("Tela Bloqueada", 0xE72E, 0x1C1C1E, tela_bloqueada, 3, "bloqueio senha protetor", "bloqueio"),
        it("Privacidade e Segurança", 0xE8D7, C_BLUE, privacidade, 3, "localização câmera microfone permissões segurança", "privacidade"),
        it("Touch ID e Senha", 0xE928, C_PINK, senha, 3, "windows hello digital pin senha", "senha"),
        it("Usuários e Grupos", 0xE716, C_BLUE, usuarios, 3, "contas usuários", "usuarios"),
        it("Contas de Internet", '@' as u16, C_BLUE, contas_internet, 4, "email e-mail contas", "contas"),
        it("Game Center", 0xE7FC, C_GREEN, jogos, 4, "jogos xbox", "jogos"),
        it("iCloud", 0xE753, C_CYAN, nuvem, 4, "onedrive nuvem backup", "nuvem"),
        it("Teclado", 0xE765, C_GRAY, teclado, 5, "repetição teclas digitação", "teclado"),
        it("Mouse", 0xE962, C_GRAY, mouse, 5, "rastreamento clique rolagem", "mouse"),
        it("Trackpad", 0xEFA5, C_GRAY, trackpad, 5, "touchpad gestos", "trackpad"),
        it("Impressoras e Scanners", 0xE749, C_GRAY, impressoras, 5, "imprimir scanner", "impressoras"),
        it("Experimental", 0xE945, C_ORANGE, experimental, 6, "experimental teste beta barra de título botões shell login", "experimental"),
        it("Conta", 0xE77B, C_GRAY, conta, 9, "conta usuário perfil", "conta"),
    ];
    items
}
/// SF Symbol usado no Ajustes do Sequoia para cada item (nome do .svg em icones\simbolos)
pub fn symbol_for(label: &str) -> String {
    const M: &[(&str, &str)] = &[
        ("Wi\u{2011}Fi", "wifi"), ("Rede", "globe"), ("Energia", "bolt.fill"), ("Bateria", "battery.100percent"),
        ("Geral", "gearshape.fill"), ("Experimental", "sparkles"), ("Acessibilidade", "accessibility"), ("Aparência", "circle.lefthalf.filled"),
        ("Apple Intelligence e Siri", "apple.intelligence"), ("Siri", "apple.intelligence"), ("Assistente e Fala", "apple.intelligence"), ("Central de Controle", "switch.2"),
        ("Ilha Dinâmica", "menubar.dock.rectangle"), ("Mostrar o uso do microfone e da câmera", "microphone.fill"),
        ("Mesa e Dock", "dock.rectangle"), ("Telas", "sun.max.fill"), ("Protetor de Tela", "photo.on.rectangle.angled"),
        ("Spotlight", "magnifyingglass"), ("Imagem de Fundo", "camera.macro"), ("Notificações", "bell.badge.fill"),
        ("Som", "speaker.wave.3.fill"), ("Foco", "moon.fill"), ("Tempo de Uso", "hourglass"), ("Tela Bloqueada", "lock.fill"),
        ("Privacidade e Segurança", "hand.raised.fill"), ("Touch ID e Senha", "touchid"), ("Windows Hello e Senha", "touchid"),
        ("Usuários e Grupos", "person.2.fill"), ("Contas de Internet", "at"), ("Game Center", "gamecontroller.fill"),
        ("iCloud", "icloud.fill"), ("OneDrive", "icloud.fill"), ("Teclado", "keyboard.fill"), ("Mouse", "computermouse.fill"),
        ("Trackpad", "rectangle.and.hand.point.up.left.fill"), ("Impressoras e Scanners", "printer.fill"),
        ("Sobre", "desktopcomputer"), ("Atualização de Software", "gear.badge"), ("Armazenamento", "internaldrive.fill"),
        ("Compartilhamento por Proximidade", "airplay.audio"), ("Itens de Início", "list.bullet"), ("Idioma e Região", "globe"),
        ("Data e Hora", "calendar.badge.clock"), ("Compartilhamento", "square.and.arrow.up.fill"),
        ("Histórico de Arquivos", "clock.arrow.trianglehead.counterclockwise.rotate.90"), ("Transferir ou Redefinir", "arrow.counterclockwise"),
        ("Narrador", "person.wave.2.fill"), ("Lupa", "plus.magnifyingglass"), ("Tela", "display"), ("Tamanho do Texto", "textformat.size"),
        ("Filtros de Cor", "camera.filters"), ("Áudio", "speaker.wave.2.fill"), ("Legendas", "captions.bubble.fill"),
        ("Controle por Voz", "microphone.fill"), ("Ponteiro do Mouse", "cursorarrow.rays"),
        ("Transparência e Efeitos", "sparkles"), ("Copilot", "apple.intelligence"), ("Fala", "microphone.fill"),
        ("Spotlight ", "magnifyingglass"), ("Ícones dos aplicativos", "square.grid.2x2.fill"), ("Relógio", "clock.arrow.trianglehead.counterclockwise.rotate.90"),
        ("Firewall", "shield.lefthalf.filled"), ("VPN", "network"), ("Proxies", "network"),
        ("Informações Pessoais", "person.fill"), ("Início de Sessão e Segurança", "lock.shield.fill"), ("E-mail e Contas", "at"),
        ("Família", "person.2.fill"), ("Backup do Windows (OneDrive)", "icloud.fill"), ("Backup do Windows", "icloud.fill"),
        ("Serviços de Localização", "location.fill"), ("Câmera", "camera.fill"), ("Microfone", "microphone.fill"),
        ("Contatos", "person.crop.circle"), ("Calendários", "calendar"), ("Fotos", "photo.fill"), ("Arquivos e Pastas", "folder.fill"),
        ("Acesso Total ao Disco", "externaldrive.fill"), ("Análise e Melhorias", "chart.bar.fill"), ("Publicidade", "megaphone.fill"),
        ("Segurança do Windows", "lock.shield.fill"), ("Encontrar Meu Dispositivo", "location.circle.fill"),
        ("Opções de Início de Sessão", "touchid"), ("Configurar Digital", "touchid"), ("Configurar Rosto", "faceid"),
        ("Imagem e Mensagem da Tela de Bloqueio", "lock.rectangle.fill"), ("Notificações por Aplicativo", "bell.badge.fill"),
        ("Não Incomodar", "moon.fill"), ("Sessões de Foco", "timer"), ("Família e Limites", "hourglass"),
        ("Histórico de Atividades", "clock.arrow.trianglehead.counterclockwise.rotate.90"),
        ("Contas de Trabalho ou Escola", "briefcase.fill"), ("Barra de Jogo", "gamecontroller.fill"), ("Capturas", "record.circle.fill"),
        ("Modo de Jogo", "bolt.fill"), ("Fontes de Entrada", "keyboard.fill"), ("Ditado", "microphone.fill"), ("Digitação", "keyboard"),
        ("Toque e Gestos", "rectangle.and.hand.point.up.left.fill"),
    ];
    M.iter().find(|(k, _)| *k == label).map(|(_, v)| v.to_string()).unwrap_or_default()
}
/// --pagina=atualizacao (o aviso de versão nova do Shell): Geral > Atualização de Software
pub fn open_update_page() {
    push_page("Atualização de Software", atualizacao);
}
pub fn sidebar_index_for(id_or_uri: &str) -> i32 {
    let mut id = id_or_uri.to_string();
    // links ms-settings: → página equivalente
    const URIS: &[(&str, &str)] = &[
        ("ms-settings:network-wifi", "wifi"), ("ms-settings:bluetooth", "bluetooth"), ("ms-settings:network", "rede"),
        ("ms-settings:powersleep", "energia"), ("ms-settings:batterysaver", "energia"), ("ms-settings:about", "geral"),
        ("ms-settings:easeofaccess", "acessibilidade"), ("ms-settings:colors", "aparencia"), ("ms-settings:personalization-colors", "aparencia"),
        ("ms-settings:taskbar", "dock"), ("ms-settings:display", "telas"), ("ms-settings:lockscreen", "bloqueio"),
        ("ms-settings:personalization-background", "fundo"), ("ms-settings:personalization", "fundo"), ("ms-settings:notifications", "notificacoes"),
        ("ms-settings:sound", "som"), ("ms-settings:quiethours", "foco"), ("ms-settings:privacy", "privacidade"),
        ("ms-settings:signinoptions", "senha"), ("ms-settings:otherusers", "usuarios"), ("ms-settings:yourinfo", "conta"),
        ("ms-settings:emailandaccounts", "contas"), ("ms-settings:gaming", "jogos"), ("ms-settings:typing", "teclado"),
        ("ms-settings:keyboard", "teclado"), ("ms-settings:mousetouchpad", "mouse"), ("ms-settings:devices-touchpad", "trackpad"),
        ("ms-settings:printers", "impressoras"), ("ms-settings:dateandtime", "geral"), ("ms-settings:windowsupdate", "geral"),
        ("ms-settings:storagesense", "geral"), ("ms-settings:search", "spotlight"),
    ];
    if id.starts_with("ms-settings:") {
        let best = URIS.iter().filter(|(u, _)| id.starts_with(u)).max_by_key(|(u, _)| u.len()).map(|(_, p)| *p);
        id = best.unwrap_or("geral").to_string();
    }
    sidebar_items().iter().position(|i| i.id == id).map(|x| x as i32).unwrap_or(-1)
}
#[allow(unused)]
fn _uso() {
    let _ = push;
}

/// o AuthUX está instalado: a tela de logon do Windows aponta para ele (HKLM ... LogonUX, DllPath)
fn authux_instalado() -> bool {
    use comum::windows::Win32::System::Registry::*;
    let mut b = [0u16; 520];
    let mut n = (b.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Internal.UI.Logon.Controller.LogonUX"), w!("DllPath"), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)).is_ok()
    };
    ok && from_w(&b).to_lowercase().contains("authux")
}

/// como desativar o AuthUX (as saídas do pacote dele): no aviso de ativar e sempre embaixo da opção
fn atalhos_authux() -> String {
    [
        tr("Como desativar, se der problema:"),
        tr("• Na tela de bloqueio do Mac: Ctrl+Alt+Shift+W duas vezes seguidas volta a tela do Windows."),
        tr("• Se a tela ficar preta ou travada: espere 10 minutos, a tela do Windows volta sozinha (e o PC reinicia)."),
        tr("• Com o Windows funcionando: Menu Iniciar > AuthUX > Tela de logon padrão do Windows, ou desligue esta opção."),
        tr("• Sem conseguir entrar: Shift + Reiniciar na tela de login > Solução de problemas > Prompt de Comando > C:\\AuthUX-backup\\restaurar.cmd"),
    ]
    .join("\n")
}

/// troca o fundo da tela de bloqueio do Mac (AuthUX): copia a imagem para C:\Windows\Web\Screen\macOS\personalizado.jpg
/// (None = apaga, volta o papel do tema). Roda um script como administrador (a pasta é do Windows).
fn papel_bloqueio(src: Option<String>) {
    let dir = r"C:\Windows\Web\Screen\macOS";
    let corpo = match &src {
        Some(f) => format!(
            "New-Item -ItemType Directory -Force '{dir}' | Out-Null\r\nCopy-Item -LiteralPath '{}' '{dir}\\personalizado.jpg' -Force\r\nRemove-Item '{dir}\\personalizado.mp4' -Force -ErrorAction SilentlyContinue\r\n",
            f.replace('\'', "''")
        ),
        None => format!("Remove-Item '{dir}\\personalizado.jpg', '{dir}\\personalizado.mp4' -Force -ErrorAction SilentlyContinue\r\n"),
    };
    let script = std::env::temp_dir().join("wacos-fundo-bloqueio.ps1");
    if std::fs::write(&script, format!("\u{feff}{corpo}")).is_err() {
        return;
    }
    runas_powershell(format!("-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"", script.display()), SW_HIDE);
}
/// powershell como administrador numa thread à parte (issue #508): o ShellExecute "runas" só volta depois do UAC, e na
/// thread da janela o Ajustes ficava parado (sem responder) enquanto o pedido de administrador estava na tela
fn runas_powershell(args: String, mostrar: SHOW_WINDOW_CMD) {
    std::thread::spawn(move || unsafe {
        use comum::windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let a = wz(&args);
        let _ = comum::windows::Win32::UI::Shell::ShellExecuteW(None, w!("runas"), w!("powershell.exe"), pc(&a), None, mostrar);
        crate::rebuild(); // a opção mostra o estado novo
    });
}
