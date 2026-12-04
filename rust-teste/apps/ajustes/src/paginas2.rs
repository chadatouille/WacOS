//! paginas.cpp (2ª parte): Transparência e Efeitos, Apple Intelligence e Siri, Central de Controle e Ilha Dinâmica.
#![allow(dead_code)]

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use comum::windows::Win32::System::Power::*;
use comum::windows::Win32::System::SystemInformation::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::modelo::*;
use crate::paginas::*;
use crate::{na_interface, rebuild, set_setting, setting, text};

fn flag_set(k: &'static str) -> impl Fn(bool) {
    move |v| set_setting(k, if v { "1" } else { "0" })
}
fn flag_set_rb(k: &'static str) -> impl Fn(bool) {
    move |v| {
        set_setting(k, if v { "1" } else { "0" });
        rebuild();
    }
}
fn is1(k: &'static str, d: &'static str) -> impl Fn() -> bool {
    move || setting(k, d) == "1"
}
fn not0(k: &'static str, d: &'static str) -> impl Fn() -> bool {
    move || setting(k, d) != "0"
}
fn num(k: &str, d: &str) -> f32 {
    setting(k, d).trim().parse().unwrap_or(0.0)
}
pub fn set_num2(k: &'static str) -> impl Fn(f32) {
    move |v| set_setting(k, &format!("{v:.2}"))
}

// ================= Aparência > Transparência e Efeitos
// O vidro do Shell (Dock, barra de menus, menus, Central de Controle, Spotlight e painéis): o do Sequoia, ou o Liquid
// Glass do macOS Tahoe em "Nítido" ou "Tingido". Tudo vai para ajustes.txt e o Shell reaplica na hora.
pub fn transparencia_efeitos() -> Page {
    let mut p = Page::default();
    let liquid = setting("liquid_glass", "0") == "1";
    let reduce = setting("reduzir_transparencia", "0") == "1";
    // modo leve ligado (a mesma conta do src/shell/leve.cpp): o vidro fica fosco mesmo com o botão ligado (issue #31)
    let leve_on = {
        let m = setting("modo_leve", "auto");
        if m == "1" {
            true
        } else if m == "0" {
            false
        } else {
            unsafe {
                let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
                let _ = GlobalMemoryStatusEx(&mut ms);
                let mut si = SYSTEM_INFO::default();
                GetNativeSystemInfo(&mut si);
                let mut ps = SYSTEM_POWER_STATUS::default();
                let bat = GetSystemPowerStatus(&mut ps).is_ok() && ps.ACLineStatus == 0;
                bat || ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0) <= 10.0 || si.dwNumberOfProcessors <= 4
            }
        }
    };
    // material: três miniaturas (papel de parede com um Dock de vidro em cima)
    let current = || {
        if setting("liquid_glass", "0") != "1" {
            0
        } else if setting("liquid_estilo", "nitido") == "tingido" {
            2
        } else {
            1
        }
    };
    let mat = custom(112.0, move |c, rr| unsafe {
        text(c, "Material", rf(rr.left + 10.0, rr.top, rr.left + 160.0, rr.top + 38.0), &c.body, c.text);
        let names = ["Sequoia", "Nítido", "Tingido"];
        let cur = current();
        let (w_, h, gap) = (92.0, 58.0, 16.0);
        let mut x = rr.right - 10.0 - 3.0 * w_ - 2.0 * gap;
        for k in 0..3 {
            let t = rf(x, rr.top + 12.0, x + w_, rr.top + 12.0 + h);
            // papel de parede: degradê com duas manchas de cor
            let st = if c.dark { [(0.0, col(0.1, 0.16, 0.38, 1.0)), (0.55, col(0.3, 0.12, 0.4, 1.0)), (1.0, col(0.55, 0.2, 0.25, 1.0))] } else { [(0.0, col(0.38, 0.62, 0.98, 1.0)), (0.55, col(0.78, 0.52, 0.95, 1.0)), (1.0, col(1.0, 0.62, 0.45, 1.0))] };
            if let Some(lg) = gradient(c, &st, pt(t.left, t.top), pt(t.right, t.bottom)) {
                c.rt.FillRoundedRectangle(&comum::rr(t, 6.0, 6.0), &lg);
            }
            fill_ellipse(c, pt(t.left + 30.0, t.bottom - 14.0), 10.0, col(1.0, 0.85, 0.35, 0.85));
            fill_ellipse(c, pt(t.right - 24.0, t.bottom - 20.0), 8.0, col(0.2, 0.85, 0.75, 0.8));
            // "Dock" de vidro
            let d = rf(t.left + 12.0, t.bottom - 22.0, t.right - 12.0, t.bottom - 7.0);
            let rad = if k == 0 { 3.5 } else { 7.5 };
            let a = [0.42, 0.16, 0.62][k];
            fill_rr(c, d, rad, if c.dark { col(0.13, 0.14, 0.15, a + 0.1) } else { col(1.0, 1.0, 1.0, a) });
            if k == 0 {
                stroke_rr(c, d, rad, col(1.0, 1.0, 1.0, 0.5), 0.6);
            } else {
                // contorno especular (claro em cima à esquerda e embaixo à direita)
                if let Some(lg) = gradient(c, &[(0.0, col(1.0, 1.0, 1.0, 0.95)), (0.5, col(1.0, 1.0, 1.0, 0.15)), (1.0, col(1.0, 1.0, 1.0, 0.7))], pt(d.left, d.top), pt(d.right, d.bottom)) {
                    c.rt.DrawRoundedRectangle(&comum::rr(inflate(d, -0.5), rad - 0.5, rad - 0.5), &lg, 1.0, None);
                }
                fill_rr(c, rf(d.left + 3.0, d.top + 1.5, d.right - 3.0, d.top + 4.5), 1.5, col(1.0, 1.0, 1.0, 0.22));
            }
            for (i, cl) in [0x0A84FFu32, 0x34C759, 0xFF9500, 0xFF2D55].iter().enumerate() {
                let ix = d.left + 7.0 + i as f32 * ((d.right - d.left - 14.0 - 9.0) / 3.0);
                fill_rr(c, rf(ix, d.top + 3.0, ix + 9.0, d.top + 12.0), 2.2, gg_rgb(*cl));
            }
            if k == cur {
                stroke_rr(c, inflate(t, 3.0), 8.0, c.accent, 2.5);
            }
            text(c, names[k], rf(t.left - 10.0, t.bottom + 6.0, t.right + 10.0, t.bottom + 24.0), &c.note_center, if k == cur { c.text } else { c.text2 });
            x += w_ + gap;
        }
    });
    let mat = on_click_at(mat, |p, rr| {
        let (w_, gap) = (92.0, 16.0);
        let mut x = rr.right - 10.0 - 3.0 * w_ - 2.0 * gap;
        for k in 0..3 {
            if p.x >= x - 6.0 && p.x <= x + w_ + 6.0 {
                if k == 0 {
                    // Sequoia: sai do Golden Gate e do Leopard também
                    set_setting("liquid_glass", "0");
                    set_setting("golden_gate", "0");
                    set_setting("leopard", "0");
                } else {
                    set_setting("liquid_estilo", if k == 1 { "nitido" } else { "tingido" });
                    set_setting("liquid_glass", "1");
                }
                rebuild();
            }
            x += w_ + gap;
        }
    });
    let mut lg = toggle("Liquid Glass", is1("liquid_glass", "0"), |v| {
        set_setting("liquid_glass", if v { "1" } else { "0" });
        if !v {
            set_setting("golden_gate", "0");
        } else {
            set_setting("leopard", "0");
        }
        rebuild();
    }, "O vidro do macOS Tahoe: pouco fosco e mais vivo, com brilho nas bordas e cantos mais redondos.");
    lg.enabled = !reduce;
    // vidro real: a tela por baixo, com refração de verdade na borda (como o Tahoe); desligado, o vidro fosco
    let mut real = toggle("Vidro real (refração)", is1("vidro_real", "1"), flag_set_rb("vidro_real"), "O fundo aparece através do vidro e dobra nas bordas, com o brilho da luz na borda, como no Tahoe. Desligado, o vidro fica fosco.");
    real.enabled = liquid && !reduce && !leve_on;
    let mut refr = slider("Refração nas bordas", 0.0, 1.0, || num("liquid_refracao", "0.6"), set_num2("liquid_refracao"), "Nenhum", "Forte");
    refr.enabled = liquid && !reduce;
    refr.has_def = true;
    refr.def = 0.6;
    let mut redo = button("Se o vidro ficar fosco, preto ou parado, refaz o Liquid Glass sem reiniciar o Shell.", "Reiniciar o Liquid Glass", || {
        let msg = reg_msg("ShellReiniciarVidro");
        if let Some(sh) = shell_msg_window() {
            unsafe {
                let _ = PostMessageW(sh, msg, WPARAM(0), LPARAM(0));
            }
        }
    }, "");
    redo.enabled = liquid && !reduce;
    let sub = "Vale para o Dock, a barra de menus, os menus, a Central de Controle, o Spotlight e os painéis do Shell.";
    // issues #138 e #140: "Efeitos de transparência" do Windows desligado deixa o desfoque do Windows sólido, e com ele o
    // vidro fosco do WacOS (Dock, barra, notificações, segundo monitor). Diz isso aqui e liga com um clique.
    {
        use comum::windows::Win32::System::Registry::*;
        let (mut v, mut n) = (1u32, 4u32);
        let sem_transp = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, comum::windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), comum::windows::core::w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)).is_ok() && v == 0
        };
        if sem_transp && !reduce {
            let liga = button(
                "\"Efeitos de transparência\" está desligado nas Configurações do Windows (Personalização > Cores). Com ele desligado, o vidro fosco fica sólido.",
                "Ligar",
                || unsafe {
                    let um = 1u32;
                    let _ = RegSetKeyValueW(HKEY_CURRENT_USER, comum::windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), comum::windows::core::w!("EnableTransparency"), REG_DWORD.0, Some(&um as *const _ as *const _), 4);
                    let mut r = 0usize;
                    let _ = comum::windows::Win32::UI::WindowsAndMessaging::SendMessageTimeoutW(
                        comum::windows::Win32::UI::WindowsAndMessaging::HWND_BROADCAST,
                        comum::windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE,
                        comum::windows::Win32::Foundation::WPARAM(0),
                        comum::windows::Win32::Foundation::LPARAM(comum::windows::core::w!("ImmersiveColorSet").as_ptr() as isize),
                        comum::windows::Win32::UI::WindowsAndMessaging::SMTO_ABORTIFHUNG,
                        500,
                        Some(&mut r),
                    );
                    rebuild();
                },
                "",
            );
            p.groups.push(g(vec![liga], "Transparência do Windows", ""));
        }
        // issue #174: a Economia de energia do Windows também desliga o desfoque do Windows (sem mexer no ajuste acima)
        let mut ps = comum::windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
        if !sem_transp && !reduce && unsafe { comum::windows::Win32::System::Power::GetSystemPowerStatus(&mut ps) }.is_ok() && ps.SystemStatusFlag == 1 {
            p.groups.push(g(
                vec![note("A Economia de energia do Windows está ligada e desliga a transparência do Windows: o vidro fosco fica sólido até ela desligar (Configurações do Windows > Sistema > Energia e bateria).")],
                "Transparência do Windows",
                "",
            ));
        }
    }
    if liquid && !reduce && leve_on {
        p.groups.push(g(vec![mat, lg, real, note("O Modo leve está ligado e deixa o vidro fosco. Para usar o vidro real, mude o Modo leve para Desligado, em Desempenho, mais abaixo."), refr, redo], "Vidro", sub));
    } else if reduce {
        // issue #140: as opções de vidro ficam cinza; aqui diz por quê
        p.groups.push(g(vec![mat, lg, note("\"Reduzir transparência\" está ligado, mais abaixo: ele deixa o vidro quase opaco e trava o Liquid Glass e o vidro real. Desligue para mudar estas opções."), real, refr, redo], "Vidro", sub));
    } else {
        p.groups.push(g(vec![mat, lg, real, refr, redo], "Vidro", sub));
    }
    let red = toggle("Reduzir transparência", is1("reduzir_transparencia", "0"), flag_set_rb("reduzir_transparencia"), "Deixa o vidro quase opaco (e desliga o Liquid Glass).");
    let mut tint = slider("Transparência do vidro", 0.0, 1.0, || num("vidro_tinta", "0.5"), set_num2("vidro_tinta"), "Transparente", "Opaco");
    tint.enabled = !reduce;
    tint.has_def = true;
    tint.def = 0.5;
    let mut bar = toggle("Mostrar fundo da barra de menus", not0("barra_fundo", "1"), flag_set("barra_fundo"), "Desligado, a barra fica sem fundo, só com o papel de parede atrás (como no Tahoe).");
    bar.enabled = !reduce && !liquid; // no Tahoe a barra nunca tem fundo, como no macOS 26
    let mut bar_glass = toggle("Barra de menus de vidro (Liquid Glass)", is1("barra_vidro", "0"), flag_set("barra_vidro"), "O vidro do Dock atrás da barra de menus: as letras ficam legíveis em qualquer papel de parede.");
    bar_glass.enabled = !reduce && liquid;
    let mut menu_glass = toggle("Menus de vidro (Liquid Glass)", is1("menu_vidro", "0"), flag_set("menu_vidro"), "Os menus (clique direito, barra de menus e Dock) ficam com o vidro claro do Dock, com refração na borda.");
    menu_glass.enabled = !reduce && liquid;
    // macOS 26: "Permitir tingir janelas com o papel de parede"
    let wtint = toggle("Permitir tingir janelas com o papel de parede", not0("tingir_janelas", "1"), flag_set("tingir_janelas"), "A barra lateral dos apps (Lembretes, Calendário, Contatos, Fotos, Música) ganha um pouco da cor do papel de parede. Vale ao abrir o app de novo.");
    p.groups.push(g(vec![red, tint, bar, bar_glass, menu_glass, wtint], "Transparência", ""));
    let genie = toggle("Efeito gênio ao minimizar", is1("genio", "1"), flag_set("genio"), "");
    let anim = toggle("Animar aplicativos ao abrir", is1("animar_abertura", "1"), flag_set("animar_abertura"), "");
    p.groups.push(g(vec![genie, anim], "Efeitos", ""));
    // Modo leve (src/shell/leve.cpp): PC fraco ou notebook na bateria
    let leve = popup("Modo leve", &["Automático", "Ligado", "Desligado"], || match setting("modo_leve", "auto").as_str() {
        "1" => 1,
        "0" => 2,
        _ => 0,
    }, |i| {
        set_setting("modo_leve", match i {
            1 => "1",
            2 => "0",
            _ => "auto",
        });
        rebuild();
    });
    // issue #541: o vidro some na Economia de Energia do Windows; o vidro real do Liquid Glass pode continuar
    let mut eco = toggle("Manter o vidro na Economia de Energia", is1("vidro_economia", "0"), flag_set("vidro_economia"), "Com o Liquid Glass, o vidro continua transparente na bateria e com a Economia de Energia do Windows ligada, em vez da cor sólida. Gasta um pouco mais de bateria.");
    eco.enabled = liquid && !reduce;
    p.groups.push(g(vec![leve, note("Menos vidro e animações a 60 quadros por segundo, para PCs com vídeo integrado ou pouca memória. No Automático, liga na bateria e em PCs com até 8 GB de memória ou 4 núcleos."), eco], "Desempenho", ""));
    p
}
pub fn shell_msg_window() -> Option<HWND> {
    unsafe { FindWindowExW(HWND_MESSAGE, None, comum::windows::core::w!("ShellMensagens"), comum::windows::core::PCWSTR::null()).ok().or_else(|| find_window("ShellMensagens")) }
}

// ================= Apple Intelligence e Siri → Copilot e Fala
// Siri com a chave do próprio usuário (issue #39). A chave e um modelo fora da lista entram pela área de transferência.
fn texto_copiado() -> String {
    clipboard_get_text(HWND::default()).unwrap_or_default().trim().to_string()
}
static SIRI_BUSCANDO: AtomicUsize = AtomicUsize::new(0);
static SIRI_ERRO: Global<String> = Global::new(String::new());
fn siri_busca_modelos(prov: usize) {
    if SIRI_BUSCANDO.swap(prov, Ordering::SeqCst) != 0 {
        return;
    }
    rebuild();
    std::thread::spawn(move || {
        let mut erro = String::new();
        let l = siri::lista_modelos(prov, &mut erro);
        // o resultado vale na thread da interface (Setting/SetSetting não são para duas threads)
        na_interface(Box::new(move || {
            if !l.is_empty() {
                set_setting(&format!("siri_modelos_{prov}"), &l.join("|"));
                let atual = setting("siri_modelo", "");
                if setting("siri_provedor", "0").trim().parse::<usize>().unwrap_or(0) == prov && !l.contains(&atual) {
                    set_setting("siri_modelo", &l[0]);
                }
                SIRI_ERRO.get().clear();
            } else {
                *SIRI_ERRO.get() = erro.clone();
            }
            SIRI_BUSCANDO.store(0, Ordering::SeqCst);
            rebuild();
        }));
    });
}
pub fn inteligencia() -> Page {
    let mut p = Page::default();
    p.groups.push(plain(hero(0xE720, C_PURPLE, "Siri", "Pergunte pelo Spotlight: digite a pergunta e escolha \"Perguntar à Siri\". A Siri usa um serviço de IA com a sua própria chave, um modelo no próprio PC ou um app de IA que já está instalado.")));
    let provs = &siri::PROVEDORES;
    let prov = setting("siri_provedor", "0").trim().parse::<usize>().unwrap_or(0).min(provs.len() - 1);
    let nomes: Vec<String> = provs.iter().map(|pv| pv.nome.to_string()).collect();
    let rp = popup_v("Serviço", nomes, move || prov as i32, |i| {
        set_setting("siri_provedor", &i.to_string());
        let v = &siri::PROVEDORES;
        if i <= 0 || i as usize >= v.len() {
            rebuild();
            return;
        }
        let i = i as usize;
        // o modelo: o primeiro da última lista que o serviço deu, ou a sugestão
        let lista = setting(&format!("siri_modelos_{i}"), "");
        let primeiro = lista.split('|').next().unwrap_or("").to_string();
        set_setting("siri_modelo", &if !primeiro.is_empty() { primeiro } else { v[i].modelos.first().map(|s| s.to_string()).unwrap_or_default() });
        // sem chave a pedir (local) ou com a chave já colada: busca a lista atual
        if !v[i].caminho_modelos.is_empty() && (!v[i].precisa_chave || !siri::le_chave(i).is_empty()) {
            siri_busca_modelos(i);
        }
        rebuild();
    });
    let mut rows = vec![rp];
    let mut nota = String::new();
    if prov > 0 {
        let pv = &provs[prov];
        if pv.fmt == siri::Formato::Cli {
            nota = format!("{} {}", tr("Usa o app instalado neste PC, com a conta que já está entrada nele (sem chave aqui). As respostas demoram um pouco mais."), pv.site);
        } else {
            // a lista do serviço (a última que veio) ou as sugestões
            let lista = setting(&format!("siri_modelos_{prov}"), "");
            let mut ms: Vec<String> = lista.split('|').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
            if ms.is_empty() {
                ms = pv.modelos.iter().map(|s| s.to_string()).collect();
            }
            // o OpenRouter tem centenas: só os que cabem na tela (issue #503, 02/12/2026: 60 itens passavam da tela e o
            // menu não rola); o preferido vem antes, e "Colar nome" abaixo usa qualquer outro
            let cabem = unsafe {
                let mut wa = RECT::default();
                let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                let alt = (wa.bottom - wa.top) as f32 / (comum::windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32 / 96.0);
                ((alt * 0.45 / 22.0) as usize).clamp(8, 60)
            };
            ms.truncate(cabem);
            let atual = setting("siri_modelo", ms.first().map(|s| s.as_str()).unwrap_or(""));
            if !atual.is_empty() && !ms.contains(&atual) {
                ms.insert(0, atual.clone());
            }
            if !ms.is_empty() {
                let sel = ms.iter().position(|m| *m == atual).unwrap_or(0) as i32;
                let ms2 = ms.clone();
                rows.push(popup_v("Modelo", ms, move || sel, move |i| {
                    if let Some(m) = ms2.get(i as usize) {
                        set_setting("siri_modelo", m);
                    }
                    rebuild();
                }));
            }
            let det = if SIRI_BUSCANDO.load(Ordering::SeqCst) != 0 {
                tr("Buscando os modelos…")
            } else if !SIRI_ERRO.get().is_empty() {
                format!("{} {}", tr("Não deu para buscar:"), SIRI_ERRO.get())
            } else {
                tr("Busca no serviço os modelos que a sua conta pode usar agora.")
            };
            rows.push(button("Lista de modelos", "Atualizar", move || siri_busca_modelos(prov), &det));
            if pv.fmt == siri::Formato::Gemini {
                // issue #42: respostas com a pesquisa do Google
                rows.push(toggle("Pesquisar na web", not0("siri_web", "1"), flag_set("siri_web"), "Para notícias, clima e o que aconteceu hoje, o Gemini pesquisa no Google antes de responder."));
            }
            rows.push(button("Usar outro modelo", "Colar nome", || {
                let t = texto_copiado();
                if !t.is_empty() && t.chars().count() < 120 && !t.contains([' ', '\r', '\n', '\t', '"']) {
                    set_setting("siri_modelo", &t);
                }
                rebuild();
            }, "Copie o nome do modelo no site do serviço e cole aqui."));
            if pv.precisa_chave {
                let k = siri::le_chave(prov);
                rows.push(button("Chave da API", "Colar chave", move || {
                    let t = texto_copiado();
                    if !t.is_empty() && t.len() < 400 && !t.contains([' ', '\r', '\n', '\t']) && siri::grava_chave(prov, &t) {
                        siri_busca_modelos(prov);
                    }
                    rebuild();
                }, &if k.is_empty() { tr("Nenhuma chave. Copie a chave e clique em Colar chave.") } else { siri::chave_mascarada(&k) }));
                if !k.is_empty() {
                    rows.push(button("Apagar a chave deste PC", "Apagar", move || {
                        siri::grava_chave(prov, "");
                        rebuild();
                    }, ""));
                }
                nota = format!("{} {}", tr("Pegue a chave no site do serviço e use \"Colar chave\". A chave fica cifrada nesta conta do Windows, e as perguntas vão direto do PC para o serviço."), pv.site);
            } else {
                nota = format!("{} {}", tr("Roda no próprio PC: as perguntas não saem dele. Abra o app antes de perguntar."), pv.site);
            }
        }
    }
    p.groups.push(g(rows, "Siri", &nota));
    {
        // issue #38: instruções personalizadas (o que a Siri sabe sobre você e como responder), num .txt editável
        let ins = siri::instrucoes();
        let det = if ins.is_empty() {
            tr("Nenhuma. Escreva o que a Siri deve saber sobre você e como ela deve responder.")
        } else if ins.chars().count() > 90 {
            format!("{}…", ins.chars().take(90).collect::<String>())
        } else {
            ins
        }
        .replace(['\r', '\n'], " ");
        p.groups.push(g(vec![button("Instruções personalizadas", "Editar…", || {
            let f = siri::arquivo_instrucoes();
            if !f.exists() {
                let _ = std::fs::write(&f, format!("{}\n{}\n\n", tr("# Instruções personalizadas da Siri: escreva abaixo o que ela deve saber sobre você e como deve responder."), tr("# Linhas que começam com # são ignoradas. Salve o arquivo; vale já na próxima pergunta.")));
            }
            shell_open(&f.to_string_lossy(), None);
        }, &det)], "", &tr("Vão junto com cada pergunta, em qualquer serviço (inclusive os modelos no PC).")));
    }
    p.groups.push(plain(hero(0xE720, C_PURPLE, "Assistente e Fala", "No Windows, o assistente é o Copilot e o reconhecimento de fala fica nos ajustes de Fala.")));
    p.groups.push(g0(vec![uri("Copilot", "ms-copilot:", 0xE99A, C_PURPLE), uri("Fala", "ms-settings:speech", 0xE720, C_GRAY)]));
    p
}

// ================= Central de Controle (a nossa barra de menus)
fn show_hide(label: &str, key: &'static str, def: &'static str, icon: u16, color: u32) -> Row {
    let mut r = popup(label, &["Mostrar na Barra de Menus", "Não Mostrar na Barra de Menus"], move || if setting(key, def) == "1" { 0 } else { 1 }, move |i| set_setting(key, if i == 0 { "1" } else { "0" }));
    r.icon = icon;
    r.icon_color = color;
    r
}
fn with_icon(mut r: Row, icon: u16, color: u32) -> Row {
    r.icon = icon;
    r.icon_color = color;
    r
}
pub fn central_controle() -> Page {
    let mut p = Page::default();
    // som e Bluetooth: fora da barra por padrão, como no Mac; a Siri no canto da barra
    p.groups.push(g(vec![
        show_hide("Wi\u{2011}Fi", "barra_wifi", "1", 0xE701, C_BLUE),
        show_hide("Bluetooth", "barra_bluetooth", "0", 0xE702, C_BLUE),
        show_hide("Som", "barra_som", "0", 0xE767, C_PURPLE),
        show_hide("Spotlight", "barra_spotlight", "1", 0xE721, C_GRAY),
        show_hide("Siri", "barra_siri", "1", 0xE720, C_PURPLE),
    ], "Módulos da Central de Controle", "Estes módulos ficam na Central de Controle. Você pode escolher quando eles também aparecem na barra de menus."));
    // ícones da bandeja: guardados, na setinha » ou todos na barra
    let tray = with_icon(popup("Ícones dos aplicativos", &["Guardados (botão direito na Central de Controle)", "Agrupados no menu »", "Sempre na barra de menus"], || {
        if setting("barra_icones_todos", "0") == "1" {
            2
        } else if setting("barra_seta", "0") == "1" {
            1
        } else {
            0
        }
    }, |i| {
        set_setting("barra_icones_todos", if i == 2 { "1" } else { "0" });
        set_setting("barra_seta", if i == 1 { "1" } else { "0" });
    }), 0xE71D, C_GRAY);
    let mut bar_glass = with_icon(toggle("Barra de menus de vidro (Liquid Glass)", is1("barra_vidro", "0"), flag_set("barra_vidro"), "O vidro do Dock atrás da barra de menus: as letras ficam legíveis em qualquer papel de parede."), 0xE790, C_BLUE);
    bar_glass.enabled = setting("liquid_glass", "0") == "1" && setting("reduzir_transparencia", "0") != "1" && setting("leopard", "0") != "1";
    // PR #358: os ícones mínimos embutidos (por app compatível) e o filtro cinza dos originais
    let tray_style = with_icon(popup("Estilo dos ícones da barra de menus", &["Original", "Minimal"], || if setting("barra_icone_estilo", "minimal") == "original" { 0 } else { 1 }, |i| set_setting("barra_icone_estilo", if i == 0 { "original" } else { "minimal" })), 0xE790, C_GRAY);
    let tray_gray = with_icon(toggle("Filtro em tons de cinza para ícones originais", || setting("barra_icone_cinza", "1") != "0", |v| set_setting("barra_icone_cinza", if v { "1" } else { "0" }), "Aplica um filtro monocromático aos ícones originais na barra de menus. O estilo Minimal usa ícones macOS integrados apenas para aplicativos compatíveis."), 0xE771, C_GRAY);
    p.groups.push(g(vec![tray, tray_style, tray_gray, bar_glass], "Barra de Menus", "Ícones que os aplicativos põem na área de notificação do Windows."));
    // issue #44: uso do sistema na barra (como o Stats e o iStat Menus no Mac)
    let uso = |rotulo: &str, chave: &'static str, icone: u16| with_icon(toggle(rotulo, is1(chave, "0"), flag_set(chave), ""), icone, C_GRAY);
    p.groups.push(g(vec![uso("CPU", "barra_cpu", 0xE950), uso("GPU", "barra_gpu", 0xE7F4), uso("Memória", "barra_memoria", 0xE964), uso("Disco", "barra_disco", 0xEDA2)], "Uso do Sistema", "Mostra o uso em porcentagem na barra de menus, atualizado a cada segundo. O disco é o espaço ocupado no disco do Windows. Clique para abrir o Monitor de Atividade."));
    let clock = with_icon(popup("Relógio", &["Dia, data e hora", "Só a hora"], || (setting("relogio_curto", "0") == "1") as i32, |i| set_setting("relogio_curto", if i == 1 { "1" } else { "0" })), 0xE787, C_GRAY);
    // issue #43: 24 horas ou 12 horas (AM/PM); Automático segue o formato de hora do Windows
    let formato = with_icon(popup("Formato da hora", &["Automático", "24 horas", "12 horas (AM/PM)"], || match setting("relogio_formato", "auto").as_str() {
        "24" => 1,
        "12" => 2,
        _ => 0,
    }, |i| set_setting("relogio_formato", match i {
        1 => "24",
        2 => "12",
        _ => "auto",
    })), 0xE916, C_GRAY);
    // issues #247 e #264: Celsius ou Fahrenheit (widgets, app Tempo); Automático segue a região do Windows
    let temp = with_icon(popup("Temperatura", &["Automático", "Celsius (°C)", "Fahrenheit (°F)"], || match setting("temperatura", "auto").as_str() {
        "c" => 1,
        "f" => 2,
        _ => 0,
    }, |i| set_setting("temperatura", match i {
        1 => "c",
        2 => "f",
        _ => "auto",
    })), 0xE9CA, C_GRAY);
    let segundos = with_icon(toggle("Mostrar os segundos", is1("relogio_segundos", "0"), flag_set("relogio_segundos"), ""), 0xE916, C_GRAY);
    let todos = with_icon(toggle("Mostrar a barra de menus em todos os monitores", not0("barra_todos_monitores", "1"), flag_set("barra_todos_monitores"), "Desligado, a barra de menus fica só no monitor principal e os outros usam a tela inteira."), 0xE7F4, C_GRAY);
    let priv_ = with_icon(toggle("Mostrar o uso do microfone e da câmera", not0("barra_privacidade", "1"), flag_set("barra_privacidade"), "Uma bolinha laranja (microfone) ou verde (câmera) aparece ao lado da data enquanto um app usa um deles."), 0xE720, C_ORANGE);
    let baixo = with_icon(toggle("Barra de menus embaixo, junto do Dock", is1("barra_embaixo", "0"), flag_set("barra_embaixo"), "Os menus ficam à esquerda do Dock e os ícones e o relógio à direita. Precisa do Dock embaixo, no monitor principal; não vale no tema Leopard."), 0xE90E, C_GRAY);
    let ocultar = with_icon(toggle("Ocultar e mostrar a barra de menus automaticamente", is1("barra_ocultar", "0"), flag_set("barra_ocultar"), "As janelas usam a tela inteira. Leve o ponteiro até o topo da tela para a barra aparecer."), 0xE8A7, C_GRAY);
    let tela_cheia = with_icon(toggle("Mostrar a barra de menus em tela cheia", is1("barra_tela_cheia", "1"), flag_set("barra_tela_cheia"), "Com um app em tela cheia, leve o ponteiro até o topo da tela para a barra aparecer. Nunca em jogos."), 0xE740, C_GRAY);
    // issue #68: a altura da barra (a do tema, menos 3 ou mais 6 pt)
    let altura = with_icon(
        popup(
            "Altura da barra de menus",
            &["Menor", "Padrão", "Maior"],
            || {
                let a = setting("barra_altura", "padrao");
                if a == "menor" {
                    0
                } else if a == "maior" {
                    2
                } else {
                    1
                }
            },
            |i| set_setting("barra_altura", if i == 0 { "menor" } else if i == 2 { "maior" } else { "padrao" }),
        ),
        0xE8A7,
        C_GRAY,
    );
    // issue #150: o logo do Windows no lugar da maçã, no canto da barra
    let logo = with_icon(
        popup("Logo da barra de menus", &["Maçã", "Windows"], || (setting("logo_barra", "apple") == "windows") as i32, |i| set_setting("logo_barra", if i == 1 { "windows" } else { "apple" })),
        0xE782,
        C_GRAY,
    );
    // issue #179 (PR #187): tira a barra de menus de vez (para usar outra, como a YASB); volta desligando aqui
    let desligar = with_icon(toggle("Desligar a barra de menus", is1("barra_desligada", "0"), flag_set("barra_desligada"), "A barra de menus não aparece e as janelas usam o topo da tela. Para ela voltar, desligue esta opção aqui (abra o Ajustes pelo Spotlight ou por Win+I)."), 0xE8A7, C_GRAY);
    p.groups.push(g0(vec![clock, formato, segundos, temp, desligar, ocultar, tela_cheia, altura, logo, baixo, todos, priv_]));
    p
}

// ================= Ilha Dinâmica (issue #8: página própria)
pub fn ilha_dinamica() -> Page {
    let mut p = Page::default();
    let mut ilha = vec![toggle("Ilha Dinâmica", is1("ilha", "0"), flag_set_rb("ilha"), "Mostra no topo da tela a música tocando, timers, notificações, downloads, o volume e uma estante de arquivos. Passe o ponteiro sobre ela para abrir.")];
    let on = setting("ilha", "0") == "1";
    if on {
        // estilo: notch (entalhe grudado no topo), ilha (pílula sempre na barra) ou só quando acontece algo
        ilha.push(popup("Estilo", &["Notch", "Ilha", "Só quando houver algo"], || match setting("ilha_estilo", "notch").as_str() {
            "ilha" => 1,
            "notificacao" => 2,
            _ => 0,
        }, |i| set_setting("ilha_estilo", match i {
            1 => "ilha",
            2 => "notificacao",
            _ => "notch",
        })));
        // no topo ao centro (padrão) ou no canto de baixo à direita (acima da barra de menus quando ela fica embaixo)
        ilha.push(popup("Posição da ilha", &["No topo, ao centro", "Embaixo, à direita"], || if setting("ilha_posicao", "topo") == "baixo_direita" { 1 } else { 0 }, |i| {
            set_setting("ilha_posicao", if i == 1 { "baixo_direita" } else { "topo" })
        }));
        // a ilha inteira maior (100 a 250 %): textos, ícones e notificações junto, para ser notada no canto da tela
        ilha.push(slider("Escala da ilha", 100.0, 250.0, || num("ilha_escala", "100"), set_num2("ilha_escala"), "Normal", "Muito grande"));
        if setting("ilha_estilo", "notch") == "notch" || setting("ilha_posicao", "topo") == "baixo_direita" {
            ilha.push(toggle("Notch maior", is1("ilha_grande", "0"), flag_set_rb("ilha_grande"), ""));
            ilha.push(toggle("Esconder o notch até o ponteiro chegar perto", is1("ilha_auto_ocultar", "0"), flag_set_rb("ilha_auto_ocultar"), "Ele aparece com o ponteiro perto dele, com uma notificação, o volume ou o Caps Lock."));
        }
        // o tamanho da ilha aberta (pedido de 01/12/2026): a de sempre ou o painel do assistente, como o app do vídeo
        ilha.push(popup("Tamanho ao abrir", &["Normal", "Grande (painel com barra lateral)"], || if setting("ilha_tamanho", "normal") == "grande" { 1 } else { 0 }, |i| {
            set_setting("ilha_tamanho", if i == 1 { "grande" } else { "normal" })
        }));
        ilha.push(toggle("Abrir ao passar o ponteiro", is1("ilha_passar", "1"), flag_set_rb("ilha_passar"), ""));
        // issue #468: o fundo de vidro (já existia no WacOS em C++)
        ilha.push(toggle("Fundo de vidro", is1("ilha_vidro", "0"), flag_set_rb("ilha_vidro"), "O fundo da ilha fica translúcido, com o desfoque do que está atrás, em vez de preto."));
        ilha.push(toggle("Mostrar notificações na ilha", is1("ilha_notificacoes", "1"), flag_set_rb("ilha_notificacoes"), ""));
        ilha.push(toggle("Também mostrar o banner no canto", is1("ilha_notificacoes_banner", "0"), flag_set_rb("ilha_notificacoes_banner"), "A notificação aparece na ilha e no banner do canto, também por cima de vídeos em tela cheia."));
        ilha.push(toggle("Sons da Ilha", is1("ilha_sons", "1"), flag_set_rb("ilha_sons"), "Um tique ao girar as rodas do timer, um som quando o assistente responde e nas notificações da ilha."));
        ilha.push(toggle("Mostrar o volume na ilha", is1("ilha_volume", "1"), flag_set_rb("ilha_volume"), ""));
        // a capa pela internet (01/12/2026: o Spotify às vezes não manda a capa para o Windows)
        ilha.push(toggle("Buscar a capa na internet", is1("ilha_capa_busca", "1"), flag_set_rb("ilha_capa_busca"), "Quando o app não manda a capa da música, a ilha procura pelo nome da faixa e do artista na busca do iTunes."));
        ilha.push(toggle("Avisar “Copiado” ao copiar", is1("ilha_copiado", "1"), flag_set_rb("ilha_copiado"), "Um aviso rápido na ilha quando você copia um texto, uma imagem ou arquivos."));
        ilha.push(toggle("Mascote na ilha", is1("ilha_mascote", "0"), flag_set_rb("ilha_mascote"), "Um bichinho que mora na ilha: pisca e olha em volta quando ela está parada e, com o assistente de voz, ouve, pensa e fala junto com a resposta."));
    }
    // issue #40: com a ilha desligada (ou "Só quando houver algo"), aparece na Estante ao arrastar um arquivo até o topo
    if !on || setting("ilha_estilo", "notch") == "notificacao" {
        ilha.push(toggle("Mostrar ao arrastar arquivos", is1("ilha_arrastar", "1"), flag_set_rb("ilha_arrastar"), "Arraste um arquivo até o topo da tela e a ilha aparece aberta na Estante, mesmo quando ela não fica à mostra."));
    }
    p.groups.push(g(ilha, "Ilha Dinâmica", ""));
    // a aparência do mascote (também em Personalizar, no painel da ilha): as mudanças aparecem na hora no topo da tela
    if setting("ilha_mascote", "0") == "1" && (on || setting("ilha_ia", "0") == "1") {
        const TIPOS: [&str; 10] = ["feijao", "jarvis", "gato", "cachorro", "coelho", "panda", "raposa", "crocodilo", "peixe", "sapo"];
        const CORES: [&str; 9] = ["destaque", "azul", "verde", "rosa", "laranja", "roxo", "amarelo", "branco", "grafite"];
        const OLHOS: [&str; 5] = ["redondos", "ovais", "pixel", "grandes", "tracinho"];
        const ACESS: [&str; 13] = ["broto", "nenhum", "festa", "coroa", "fones", "laco", "gorro", "bone", "oculos", "aureola", "chifrinhos", "flor", "natal"];
        fn escolha(chave: &'static str, v: &'static [&'static str], titulo: &str, nomes: &[&str]) -> Row {
            popup(titulo, nomes, move || {
                let x = setting(chave, v[0]);
                v.iter().position(|y| *y == x).unwrap_or(0) as i32
            }, move |i| set_setting(chave, v[(i.max(0) as usize).min(v.len() - 1)]))
        }
        let m = vec![
            escolha("ilha_mascote_tipo", &TIPOS, "Personagem", &["Feijãozinho", "Robô (Jarvis)", "Gato", "Cachorro", "Coelho", "Panda", "Raposa", "Crocodilo", "Peixe", "Sapo"]),
            escolha("ilha_mascote_cor", &CORES, "Cor", &["Natural (ou a de destaque)", "Azul", "Verde", "Rosa", "Laranja", "Roxo", "Amarelo", "Branco", "Grafite"]),
            escolha("ilha_mascote_olhos", &OLHOS, "Olhos", &["Redondos", "Ovais", "Pixel", "Grandões", "Tracinho"]),
            escolha("ilha_mascote_acessorio", &ACESS, "Acessório", &["Broto", "Nenhum", "Chapéu de festa", "Coroa", "Fones", "Laço", "Gorro", "Boné", "Óculos", "Auréola", "Chifrinhos", "Florzinha", "Gorro de Natal"]),
            note("Com a ilha no tamanho Grande, o painel tem a seção Personalizar: o mascote grande com as expressões (rindo, carinho, surpreso, bravo, dormindo...) e as mesmas escolhas."),
        ];
        p.groups.push(g(m, "Mascote", ""));
    }
    // a IA da Ilha (shell/src/ilha.rs, pedido de 01/12/2026): Win+J, ouve, responde em voz alta e faz ações simples.
    // Funciona mesmo com a ilha desligada (aparece só enquanto conversa). O serviço de IA é o da Siri.
    {
        let mut ia = vec![toggle("Assistente de voz", is1("ilha_ia", "0"), flag_set_rb("ilha_ia"), "Aperte Win+J e fale: a ilha ouve, responde em voz alta e pode abrir apps e sites, pesquisar no Google e controlar a música, o volume e o timer. Usa o serviço de IA escolhido em Apple Intelligence e Siri.")];
        if setting("ilha_ia", "0") == "1" {
            ia.push(toggle("Ler a resposta em voz alta", is1("ilha_ia_voz", "1"), flag_set_rb("ilha_ia_voz"), ""));
            if setting("ilha_ia_voz", "1") == "1" {
                // o motor da voz: a do Windows (no PC) ou uma realista na nuvem com a chave já colada para a Siri
                const MOTORES: [&str; 7] = ["windows", "gemini", "openai", "piper", "azure", "fish", "eleven"];
                ia.push(popup("Voz", &["Windows (no PC, grátis)", "Gemini (realista)", "OpenAI (realista)", "Local natural (Piper, no PC, grátis)", "Azure (Microsoft, realista)", "Fish Audio (realista)", "ElevenLabs (realista)"], || {
                    let v = setting("ilha_ia_motor", "windows");
                    MOTORES.iter().position(|x| *x == v).unwrap_or(0) as i32
                }, |i| {
                    set_setting("ilha_ia_motor", MOTORES[(i.max(0) as usize).min(MOTORES.len() - 1)]);
                    rebuild();
                }));
                let motor = setting("ilha_ia_motor", "windows");
                if motor == "azure" {
                    // 01/12/2026: as vozes neurais da Microsoft pela API oficial (Azure Speech); o plano F0 é grátis
                    const VOZES_AZ: [(&str, &str); 8] = [
                        ("pt-BR-FranciscaNeural", "Francisca (português)"),
                        ("pt-BR-AntonioNeural", "Antonio (português)"),
                        ("pt-BR-ThalitaMultilingualNeural", "Thalita (português, multilíngue)"),
                        ("pt-BR-MacerioMultilingualNeural", "Macerio (português, multilíngue)"),
                        ("en-US-AvaMultilingualNeural", "Ava (inglês, multilíngue)"),
                        ("en-US-AndrewMultilingualNeural", "Andrew (inglês, multilíngue)"),
                        ("es-ES-ElviraNeural", "Elvira (espanhol)"),
                        ("fr-FR-DeniseNeural", "Denise (francês)"),
                    ];
                    ia.push(popup_v("Voz do Azure", VOZES_AZ.iter().map(|v| tr(v.1)).collect(), || {
                        let n = setting("ilha_ia_voz_azure", VOZES_AZ[0].0);
                        VOZES_AZ.iter().position(|v| v.0 == n).unwrap_or(0) as i32
                    }, |i| set_setting("ilha_ia_voz_azure", VOZES_AZ[(i.max(0) as usize).min(VOZES_AZ.len() - 1)].0)));
                    const REGIOES: [&str; 10] = ["eastus", "eastus2", "westus2", "centralus", "southcentralus", "brazilsouth", "westeurope", "northeurope", "uksouth", "southeastasia"];
                    ia.push(popup("Região do recurso", &REGIOES, || {
                        let r = setting("ilha_ia_azure_regiao", "eastus");
                        REGIOES.iter().position(|x| *x == r).unwrap_or(0) as i32
                    }, |i| set_setting("ilha_ia_azure_regiao", REGIOES[(i.max(0) as usize).min(REGIOES.len() - 1)])));
                    let k = comum::siri::le_chave(100);
                    let rot = if k.is_empty() { tr("Nenhuma chave") } else { comum::siri::chave_mascarada(&k) };
                    ia.push(button("Chave do Azure", "Colar chave", || {
                        let t = texto_copiado();
                        if !t.is_empty() && t.len() < 200 && !t.contains(char::is_whitespace) {
                            comum::siri::grava_chave(100, &t);
                        }
                        rebuild();
                    }, &rot));
                    ia.push(note("Crie grátis um recurso \"Fala\" (Speech) no portal.azure.com, no plano F0 (500 mil caracteres por mês sem custo). Copie a CHAVE 1 e escolha aqui a mesma região do recurso; depois aperte Colar chave. A chave fica cifrada neste PC."));
                } else if motor == "fish" || motor == "eleven" {
                    voz_api_ajustes(&mut ia, motor == "fish");
                } else if motor == "piper" {
                    // 02/12/2026: as vozes do Piper agora se escolhem na própria Ilha (página Vozes do painel): o catálogo
                    // inteiro, com amostra, download conferido e remoção. Aqui fica só a voz em uso e o caminho
                    let id = setting("ilha_ia_voz_piper", VOZES_LOCAIS[0].0);
                    ia.push(note(&format!("{} {}", tr("Voz em uso:"), id)));
                    ia.push(note("Para ouvir, baixar e trocar entre as mais de 190 vozes do Piper, abra o painel da Ilha Dinâmica e vá em Vozes. Elas rodam no seu PC, sem internet e sem custo."));
                } else if motor == "gemini" || motor == "openai" {
                    let gem = motor == "gemini";
                    // as vozes prontas de cada serviço (a primeira é a padrão)
                    let vozes: Vec<String> = if gem {
                        ["Kore", "Aoede", "Leda", "Zephyr", "Sulafat", "Puck", "Charon", "Fenrir", "Orus", "Enceladus"].iter().map(|s| s.to_string()).collect()
                    } else {
                        ["marin", "cedar", "coral", "sage", "shimmer", "alloy", "ash", "ballad", "echo", "verse", "nova", "onyx", "fable"].iter().map(|s| s.to_string()).collect()
                    };
                    let chave_aj: &'static str = if gem { "ilha_ia_voz_gemini" } else { "ilha_ia_voz_openai" };
                    let (v1, v2) = (vozes.clone(), vozes.clone());
                    ia.push(popup_v(
                        if gem { "Voz do Gemini" } else { "Voz da OpenAI" },
                        vozes,
                        move || {
                            let n = setting(chave_aj, "");
                            v1.iter().position(|v| *v == n).unwrap_or(0) as i32
                        },
                        move |i| set_setting(chave_aj, &v2[(i.max(0) as usize).min(v2.len() - 1)]),
                    ));
                    let tem_chave = !comum::siri::le_chave(if gem { 1 } else { 3 }).is_empty();
                    ia.push(note(match (gem, tem_chave) {
                        (true, false) => "Falta a chave do Google Gemini: cole em Apple Intelligence e Siri (escolha o Gemini, cole a chave e volte ao serviço de antes, se quiser). Sem a chave, a voz do Windows lê.",
                        (false, false) => "Falta a chave da OpenAI: cole em Apple Intelligence e Siri (escolha a OpenAI, cole a chave e volte ao serviço de antes, se quiser). Sem a chave, a voz do Windows lê.",
                        (true, true) => "A voz é gerada pelo Gemini com a sua chave. O plano grátis do AI Studio tem um limite de pedidos por dia; passou dele, a voz do Windows lê. A primeira frase começa a tocar enquanto o resto é gerado.",
                        (false, true) => "A voz é gerada pela OpenAI (gpt-4o-mini-tts) com a sua chave e é cobrada por uso, alguns centavos por resposta. A primeira frase começa a tocar enquanto o resto é gerado.",
                    }));
                } else {
                    let vozes = vozes_do_windows();
                    let mut opts = vec![tr("Automática")];
                    opts.extend(vozes.iter().cloned());
                    let nome_de = |v: &str| -> String { v.rsplit_once(" (").map(|(a, _)| a.to_string()).unwrap_or_else(|| v.to_string()) };
                    let (v1, v2) = (vozes.clone(), vozes);
                    ia.push(popup_v(
                        "Voz do Windows",
                        opts,
                        move || {
                            let n = setting("ilha_ia_voz_nome", "");
                            v1.iter().position(|v| nome_de(v) == n).map(|i| i as i32 + 1).unwrap_or(0)
                        },
                        move |i| set_setting("ilha_ia_voz_nome", &if i <= 0 || i as usize > v2.len() { String::new() } else { nome_de(&v2[i as usize - 1]) }),
                    ));
                }
            }
            // o nome é livre (pedido de 01/12/2026): é o que aparece na ilha, o que ela escuta e como a IA se apresenta
            let nome_ia = setting("ilha_ia_nome", "Hey Siri");
            let n2 = nome_ia.clone();
            ia.push(button("Nome do assistente", "Mudar", move || {
                crate::ask_text(
                    &tr("Nome do assistente"),
                    &tr("Como você quer chamar a sua IA (ex.: Hey Siri, Jarvis, Sexta-feira). Com \"Chamar pelo nome\" ligado, é o que ela escuta."),
                    "Salvar",
                    false,
                    Rc::new(|t: String| {
                        let n = t.trim();
                        set_setting("ilha_ia_nome", if (2..=40).contains(&n.chars().count()) { n } else { "Hey Siri" });
                        rebuild();
                    }),
                    &n2,
                );
            }, &nome_ia));
            // como entender o que a pessoa fala (01/12/2026: o reconhecimento do Windows voltava vazio no PC do usuário;
            // 02/12/2026, build-63: a OpenAI sem crédito. Agora o padrão é grátis: o Whisper no PC e o Groq de reserva)
            const OUVIR: [&str; 6] = ["auto", "whisper", "groq", "openai", "gemini", "windows"];
            ia.push(popup("Entender a fala", &["Automático (Whisper no PC, depois Groq)", "Whisper (no PC, grátis)", "Groq (nuvem, grátis)", "OpenAI", "Gemini", "Reconhecimento do Windows"], || {
                let v = setting("ilha_ia_ouvir", "auto");
                OUVIR.iter().position(|x| *x == v).unwrap_or(0) as i32
            }, |i| {
                set_setting("ilha_ia_ouvir", OUVIR[(i.max(0) as usize).min(OUVIR.len() - 1)]);
                rebuild();
            }));
            let ouvir = setting("ilha_ia_ouvir", "auto");
            if ouvir != "windows" {
                // o Whisper no PC: o modelo, o download e o estado
                use comum::whisper as wh;
                let padrao = wh::modelo_padrao();
                ia.push(popup_v("Modelo do Whisper", wh::MODELOS.iter().map(|m| format!("{} · {:.1} GB", tr(m.nome), m.bytes as f64 / 1e9)).collect(), move || {
                    let v = setting("ilha_whisper_modelo", padrao);
                    wh::MODELOS.iter().position(|m| m.id == v).unwrap_or(0) as i32
                }, |i| {
                    set_setting("ilha_whisper_modelo", wh::MODELOS[(i.max(0) as usize).min(wh::MODELOS.len() - 1)].id);
                    rebuild();
                }));
                let mid = setting("ilha_whisper_modelo", padrao);
                let fase = wh::FASE.load(std::sync::atomic::Ordering::SeqCst);
                if fase == 1 || fase == 2 {
                    let (f, t) = (wh::FEITO.load(std::sync::atomic::Ordering::Relaxed), wh::TOTAL.load(std::sync::atomic::Ordering::Relaxed).max(1));
                    let pct = (f as f64 * 100.0 / t as f64).round();
                    let txt = if fase == 2 { tr("Conferindo o arquivo baixado…") } else { format!("{} {pct}% ({:.0} / {:.0} MB)", tr("Baixando o Whisper…"), f as f64 / 1e6, t as f64 / 1e6) };
                    ia.push(button(&txt, "Cancelar", || {
                        wh::CANCELA.store(true, std::sync::atomic::Ordering::SeqCst);
                    }, &tr("Cancelar")));
                } else if wh::pronto(&mid) {
                    let gpu = if wh::motores().iter().any(|m| m.0 == "cuda") { tr("na placa de vídeo (CUDA)") } else { tr("no processador") };
                    ia.push(note(&format!("{} {gpu}. {}", tr("O Whisper está instalado e roda"), tr("Uma frase volta em cerca de 1 segundo, sem internet e sem custo."))));
                    let mid2 = mid.clone();
                    ia.push(button("Modelo baixado", "Remover", move || {
                        wh::remove_modelo(&mid2);
                        rebuild();
                    }, &tr("Remover")));
                } else {
                    if fase == 3 {
                        ia.push(note(&format!("{} {}", tr("O download parou:"), tr(&wh::ERRO.lock().unwrap().clone()))));
                    }
                    let falta = wh::falta_baixar(&mid);
                    let rot = format!("{} ({:.0} MB)", tr("Baixar"), falta as f64 / 1e6);
                    let mid2 = mid.clone();
                    ia.push(button("Whisper não instalado", "Baixar", move || {
                        wh::baixa(&mid2, rebuild);
                        // a página mostra o progresso enquanto baixa
                        std::thread::spawn(|| {
                            while matches!(wh::FASE.load(std::sync::atomic::Ordering::SeqCst), 1 | 2) {
                                std::thread::sleep(std::time::Duration::from_millis(700));
                                rebuild();
                            }
                        });
                        rebuild();
                    }, &rot));
                    ia.push(note(if wh::tem_nvidia() {
                        "Baixa o whisper.cpp oficial (motor da placa de vídeo NVIDIA e o de reserva no processador, do GitHub do projeto) e o modelo (do Hugging Face). Tudo é conferido pelo SHA-256 publicado antes de valer."
                    } else {
                        "Baixa o whisper.cpp oficial (do GitHub do projeto) e o modelo (do Hugging Face). Tudo é conferido pelo SHA-256 publicado antes de valer. Sem placa da NVIDIA, roda no processador: o modelo Base é o mais leve."
                    }));
                }
                // o Groq: a reserva na nuvem (grátis com conta)
                let k = comum::siri::le_chave(101);
                let rot = if k.is_empty() { tr("Nenhuma chave") } else { comum::siri::chave_mascarada(&k) };
                ia.push(button("Chave do Groq", "Colar chave", || {
                    let t = texto_copiado();
                    if !t.is_empty() && t.len() < 200 && !t.contains(char::is_whitespace) {
                        comum::siri::grava_chave(101, t.trim());
                    }
                    rebuild();
                }, &rot));
                ia.push(note("O Groq transcreve com o Whisper na nuvem, de graça com uma conta em console.groq.com (API Keys). Copie a chave e aperte Colar chave; ela fica cifrada neste PC. Se o escolhido falhar (sem crédito, limite ou sem internet), a Ilha passa para o próximo grátis e avisa."));
            }
            ia.push(toggle("Conversa contínua", is1("ilha_ia_continuo", "0"), flag_set_rb("ilha_ia_continuo"), "Depois de responder, a Ilha volta a ouvir sozinha: dá para conversar sem chamar de novo. Ela para quando você fica em silêncio, diz \"pode parar\", \"tchau\" ou \"é só isso\", ou fecha a Ilha."));
            ia.push(toggle("Interromper falando", is1("ilha_ia_interromper", "1"), flag_set_rb("ilha_ia_interromper"), "Enquanto a Ilha fala, fale por cima e ela se cala na hora e ouve o que você disse. Com caixa de som alta, um fone de ouvido evita que a própria voz dela interrompa."));
            ia.push(toggle("Modo agente", is1("ilha_ia_agente", "0"), flag_set_rb("ilha_ia_agente"), "Com o Claude Code ou o Codex escolhidos, a IA pode rodar comandos, abrir programas e criar ou editar arquivos neste PC para fazer o que você pede. Antes de algo destrutivo (apagar, desinstalar, enviar, comprar), ela descreve e pede confirmação. Ligue só se confiar no que pede: ela age com a sua conta do Windows."));
            ia.push(toggle("Chamar pelo nome", is1("ilha_ia_palavra", "0"), flag_set_rb("ilha_ia_palavra"), "Diga o nome do assistente e o pedido, juntos (\"Jarvis, como está o tempo?\") ou separados. O microfone fica ligado o tempo todo (a bolinha laranja acende); com o Whisper baixado, é ele que reconhece o nome, no próprio PC."));
            if setting("ilha", "0") != "1" {
                // com a ilha ligada, a opção fica no grupo dela
                ia.push(toggle("Mascote na ilha", is1("ilha_mascote", "0"), flag_set_rb("ilha_mascote"), "Um bichinho que mora na ilha: pisca e olha em volta quando ela está parada e, com o assistente de voz, ouve, pensa e fala junto com a resposta."));
            }
            ia.push(note("Na ilha aberta, a aba Assistente mostra a conversa, as tarefas, os lembretes, os hábitos e o que a IA guardou na memória (com as rotinas). Peça pela voz: “anota comprar pão”, “me lembra às 15h de ligar pro João”, “marca o hábito de ler”, “lembra que eu sou vegetariano”, “quando eu disser bom dia, toca minha playlist”. Clique no círculo para marcar; botão direito apaga."));
            ia.push(note("O que você fala é transcrito pelo reconhecimento de fala do Windows e enviado ao serviço de IA escolhido em Apple Intelligence e Siri (Gemini e Groq têm uso grátis; Ollama fica só no PC). A conversa não é guardada."));
        }
        p.groups.push(g(ia, "Assistente de voz", ""));
    }
    if on {
        p.groups.push(g0(vec![note("Na ilha também ficam a bolinha laranja (microfone) ou verde (câmera) em uso, o timer (aba Timer: pausar, parar, ±1 minuto) e o histórico do que você copiou (aba Transferência).")]));
    }
    p
}
#[allow(unused)]
fn _uso(_: &ID2D1RenderTarget, _: Rc<()>) {}

/// as vozes de fala do Windows ("Nome (pt-BR)"), para a voz da IA da Ilha; lidas uma vez, numa thread MTA
fn vozes_do_windows() -> Vec<String> {
    static V: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        std::thread::spawn(|| {
            unsafe {
                let _ = comum::windows::Win32::System::Com::CoInitializeEx(None, comum::windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let mut v = Vec::new();
            if let Ok(l) = comum::windows::Media::SpeechSynthesis::SpeechSynthesizer::AllVoices() {
                for x in l {
                    if let (Ok(n), Ok(g)) = (x.DisplayName(), x.Language()) {
                        v.push(format!("{n} ({g})"));
                    }
                }
            }
            v
        })
        .join()
        .unwrap_or_default()
    })
    .clone()
}

// ---- a voz local (Piper, pedido de 01/12/2026: "essa voz está muito feia, tem algum TTS para instalar localmente?"):
// o motor de voz neural Piper (MIT) e um modelo de voz, baixados só quando a pessoa pede (curl.exe e tar.exe do Windows),
// para %LOCALAPPDATA%\WacOS\voz-local (piper\piper.exe e vozes\<voz>.onnx). O Shell (voz.rs) toca o áudio do piper.exe.
/// (id, nome, caminho no Hugging Face, MB)
const VOZES_LOCAIS: [(&str, &str, &str, u32); 6] = [
    ("pt_BR-faber-medium", "Faber (português, masculina)", "pt/pt_BR/faber/medium/", 63),
    ("pt_BR-cadu-medium", "Cadu (português, masculina)", "pt/pt_BR/cadu/medium/", 63),
    ("pt_BR-jeff-medium", "Jeff (português, masculina)", "pt/pt_BR/jeff/medium/", 63),
    ("en_US-lessac-high", "Lessac (inglês, feminina)", "en/en_US/lessac/high/", 114),
    ("en_US-ryan-high", "Ryan (inglês, masculina)", "en/en_US/ryan/high/", 121),
    ("es_MX-claude-high", "Claude (espanhol, masculina)", "es/es_MX/claude/high/", 63),
];
/// 1 = baixando; 2 = falhou
static BAIXANDO: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
fn pasta_voz_local() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("WacOS").join("voz-local")
}
fn voz_local_instalada(id: &str) -> bool {
    let d = pasta_voz_local();
    d.join("piper").join("piper.exe").exists() && d.join("vozes").join(format!("{id}.onnx")).exists() && d.join("vozes").join(format!("{id}.onnx.json")).exists()
}
/// roda sem janela e espera; true = saiu com 0
fn roda_escondido(exe: &str, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    std::process::Command::new(format!("{sys}\\System32\\{exe}")).args(args).creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false)
}
fn baixa_voz_local(id: &str) {
    let Some(vz) = VOZES_LOCAIS.iter().find(|x| x.0 == id) else { return };
    if BAIXANDO.swap(1, std::sync::atomic::Ordering::SeqCst) == 1 {
        return;
    }
    let (id, base) = (id.to_string(), format!("https://huggingface.co/rhasspy/piper-voices/resolve/main/{}{}", vz.2, id));
    std::thread::spawn(move || {
        let d = pasta_voz_local();
        let _ = std::fs::create_dir_all(d.join("vozes"));
        let mut ok = true;
        if !d.join("piper").join("piper.exe").exists() {
            // o zip traz a pasta piper\ (piper.exe, espeak-ng-data)
            let zip = d.join("piper.zip");
            let z = zip.to_string_lossy().to_string();
            ok = roda_escondido("curl.exe", &["-L", "-f", "-s", "-o", &z, "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip"])
                && roda_escondido("tar.exe", &["-xf", &z, "-C", &d.to_string_lossy()]);
            let _ = std::fs::remove_file(&zip);
        }
        for ext in [".onnx.json", ".onnx"] {
            if !ok {
                break;
            }
            let dest = d.join("vozes").join(format!("{id}{ext}"));
            let tmp = d.join("vozes").join(format!("{id}{ext}.baixando"));
            ok = roda_escondido("curl.exe", &["-L", "-f", "-s", "-o", &tmp.to_string_lossy(), &format!("{base}{ext}")]) && std::fs::rename(&tmp, &dest).is_ok();
            if !ok {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        ok = ok && voz_local_instalada(&id);
        BAIXANDO.store(if ok { 0 } else { 2 }, std::sync::atomic::Ordering::SeqCst);
        crate::rebuild();
    });
}

// ---- Fish Audio e ElevenLabs (02/12/2026): a chave colada (cifrada, 102 e 103), a voz (as da conta, buscadas ao colar
// a chave, ou um ID colado) e, no ElevenLabs, o modelo. O Shell (voz_fish_eleven.rs) fala com elas
fn voz_api_ajustes(ia: &mut Vec<Row>, fish: bool) {
    let (idx, ch_vozes, ch_voz) = if fish { (102usize, "ilha_ia_fish_vozes", "ilha_ia_voz_fish") } else { (103usize, "ilha_ia_eleven_vozes", "ilha_ia_voz_eleven") };
    let k = comum::siri::le_chave(idx);
    let rot = if k.is_empty() { tr("Nenhuma chave") } else { comum::siri::chave_mascarada(&k) };
    ia.push(button(if fish { "Chave do Fish Audio" } else { "Chave do ElevenLabs" }, "Colar chave", move || {
        let t = texto_copiado();
        if !t.is_empty() && t.len() < 200 && !t.contains(char::is_whitespace) {
            comum::siri::grava_chave(idx, t.trim());
            busca_vozes_api(fish);
        }
        rebuild();
    }, &rot));
    // (02/12/2026: antes buscava de novo a cada vez que a página era montada, e a busca refazia a página: com a lista
    // vazia virava um laço que deixava tudo lento) uma busca por abertura dos Ajustes; colar a chave busca de novo
    static BUSCOU: [std::sync::atomic::AtomicBool; 2] = [std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicBool::new(false)];
    if !k.is_empty() && setting(ch_vozes, "").is_empty() && !BUSCOU[fish as usize].swap(true, std::sync::atomic::Ordering::SeqCst) {
        busca_vozes_api(fish);
    }
    drop(k);
    // a voz: a padrão (Fish), as da conta e a colada
    let lista: Vec<(String, String)> = setting(ch_vozes, "").split(';').filter_map(|x| x.split_once('|')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let mut ids: Vec<String> = Vec::new();
    let mut nomes: Vec<String> = Vec::new();
    if fish {
        ids.push(String::new());
        nomes.push(tr("Padrão do Fish Audio"));
    }
    for (id, nome) in &lista {
        ids.push(id.clone());
        nomes.push(nome.clone());
    }
    let atual = setting(ch_voz, "");
    if !atual.is_empty() && !ids.contains(&atual) {
        ids.push(atual.clone());
        nomes.push(format!("{} {}", tr("ID colado:"), atual.chars().take(10).collect::<String>()));
    }
    if !nomes.is_empty() {
        let ids2 = ids.clone();
        let ids3 = ids.clone();
        ia.push(popup_v(if fish { "Voz do Fish Audio" } else { "Voz do ElevenLabs" }, nomes, move || {
            let a = setting(ch_voz, "");
            ids2.iter().position(|x| *x == a).unwrap_or(0) as i32
        }, move |i| set_setting(ch_voz, &ids3[(i.max(0) as usize).min(ids3.len() - 1)])));
    }
    ia.push(button("Outra voz", "Colar ID da voz", move || {
        // o ID sozinho ou o endereço da página da voz (o ID é o último pedaço alfanumérico longo)
        let t = texto_copiado();
        let id = t.trim().split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| p.len() >= 16).last().unwrap_or("").to_string();
        if !id.is_empty() {
            set_setting(ch_voz, &id);
        }
        rebuild();
    }, &tr("Colar ID da voz")));
    if !fish {
        const MODELOS: [(&str, &str); 3] = [("eleven_flash_v2_5", "Flash v2.5 (mais rápido)"), ("eleven_multilingual_v2", "Multilingual v2 (mais natural)"), ("eleven_v3", "v3 (mais expressivo)")];
        ia.push(popup_v("Modelo do ElevenLabs", MODELOS.iter().map(|m| tr(m.1)).collect(), || {
            let v = setting("ilha_ia_eleven_modelo", MODELOS[0].0);
            MODELOS.iter().position(|m| m.0 == v).unwrap_or(0) as i32
        }, |i| set_setting("ilha_ia_eleven_modelo", MODELOS[(i.max(0) as usize).min(2)].0)));
    }
    ia.push(note(if fish {
        "Crie a chave em fish.audio/app/api-keys e aperte Colar chave (fica cifrada neste PC). Para usar uma voz da biblioteca, abra a voz em fish.audio, copie o endereço da página e aperte Colar ID da voz. A API do Fish Audio cobra por uso."
    } else {
        "Crie a chave em elevenlabs.io (Developers > API Keys) e aperte Colar chave (fica cifrada neste PC); as vozes da sua conta aparecem na lista. O plano grátis dá 10 mil caracteres por mês. Para outra voz, copie o ID dela e aperte Colar ID da voz."
    }));
}
/// busca as vozes da conta (ElevenLabs: /v2/voices; Fish: os modelos da própria conta) e guarda "id|nome;..."
fn busca_vozes_api(fish: bool) {
    std::thread::spawn(move || {
        let idx = if fish { 102 } else { 103 };
        let chave = comum::siri::le_chave(idx);
        if chave.is_empty() {
            return;
        }
        // o cabeçalho com a chave vai num arquivo (não na linha de comando)
        let cab = std::env::temp_dir().join(format!("wacos-cab-{}.txt", std::process::id()));
        let linha = if fish { format!("Authorization: Bearer {chave}") } else { format!("xi-api-key: {chave}") };
        drop(chave);
        if std::fs::write(&cab, linha).is_err() {
            return;
        }
        let url = if fish { "https://api.fish.audio/model?self=true&page_size=50" } else { "https://api.elevenlabs.io/v2/voices?page_size=100" };
        let saida = {
            use std::os::windows::process::CommandExt;
            let sys = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            std::process::Command::new(format!("{sys}\\System32\\curl.exe")).args(["-s", "-f", "--max-time", "15", "-H", &format!("@{}", cab.display()), url]).creation_flags(0x0800_0000).output()
        };
        let _ = std::fs::remove_file(&cab);
        let Ok(o) = saida else { return };
        let j = String::from_utf8_lossy(&o.stdout).to_string();
        let (k_id, k_nome) = if fish { ("\"_id\":\"", "\"title\":\"") } else { ("\"voice_id\":\"", "\"name\":\"") };
        let mut v: Vec<String> = Vec::new();
        let mut resto = j.as_str();
        while let Some(a) = resto.find(k_id) {
            resto = &resto[a + k_id.len()..];
            let id: String = resto.chars().take_while(|c| *c != '"').collect();
            // no Fish, o "_id" do autor também aparece: o do modelo vem seguido de "type":"tts"
            if fish && !resto[id.len()..].starts_with("\",\"type\":\"tts\"") {
                continue;
            }
            let nome = resto.find(k_nome).map(|b| resto[b + k_nome.len()..].chars().take_while(|c| *c != '"').collect::<String>()).unwrap_or_default();
            let nome: String = nome.replace(['|', ';'], " ").chars().take(40).collect();
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) && !v.iter().any(|x| x.starts_with(&id)) {
                v.push(format!("{id}|{}", if nome.is_empty() { id.clone() } else { nome }));
            }
        }
        let ch = if fish { "ilha_ia_fish_vozes" } else { "ilha_ia_eleven_vozes" };
        let val = v.join(";");
        // só grava e remonta a página quando a lista mudou
        crate::na_interface(Box::new(move || {
            if setting(ch, "") != val {
                set_setting(ch, &val);
                rebuild();
            }
        }));
    });
}
