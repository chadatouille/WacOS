//! menubar.cpp: a barra de menus no topo, como no macOS: logo (menu do sistema), nome do app ativo em negrito, menus do
//! app (os do menu Win32 real dele, ou os próprios para apps sem menu); à direita relógio, Central de Controle,
//! Spotlight, fonte de entrada, Wi-Fi, bateria, som, Bluetooth, uso do sistema e os ícones fixados da bandeja. Uma barra
//! em cada monitor; ocultar automaticamente; barra embaixo (na linha do Dock); barra de vidro.
#![allow(dead_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::Mutex;

use comum::ctxmenu::Item;
use comum::windows::core::*;
use comum::windows::Win32::Devices::Bluetooth::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Globalization::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Dwm::*;
use comum::windows::Win32::Graphics::Gdi::*;
use comum::windows::Win32::Graphics::Imaging::*;
use comum::windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use comum::windows::Win32::Media::Audio::*;
use comum::windows::Win32::NetworkManagement::IpHelper::*;
use comum::windows::Win32::NetworkManagement::WiFi::*;
use comum::windows::Win32::Security::*;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::Performance::*;
use comum::windows::Win32::System::Power::*;
use comum::windows::Win32::System::Registry::*;
use comum::windows::Win32::System::Shutdown::*;
use comum::windows::Win32::System::SystemInformation::*;
use comum::windows::Win32::System::Threading::*;
use comum::windows::Win32::System::WindowsProgramming::GetUserNameW;
use comum::windows::Win32::UI::HiDpi::*;
use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
use comum::windows::Win32::UI::Shell::PropertiesSystem::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::apps::{self, App};
use crate::bloqueio;
use crate::alertas;
use crate::siri;
use crate::som;
use crate::sobre;
use crate::ilha;
use crate::spotlight;
use crate::central;
use crate::notificacoes;
use comum::windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use crate::tray::{self, TrayIcon};
use crate::{backdrop, liquid, log, shell, ui};

const BAR_PT_SEQUOIA: f32 = 26.0;
/// issue #68: Ajustes > Central de Controle > "Altura da barra de menus" (barra_altura = menor | padrao | maior): -3 ou
/// +6 pt sobre a do tema. Lida no máximo uma vez por segundo (a altura é usada a cada desenho).
fn bar_extra() -> f32 {
    static V: Global<(f32, u64)> = Global::new((0.0, 0));
    let v = V.get();
    let agora = unsafe { comum::windows::Win32::System::SystemInformation::GetTickCount64() };
    if v.1 == 0 || agora - v.1 > 1000 {
        v.1 = agora;
        let a = shell::setting("barra_altura", "padrao");
        v.0 = if a == "maior" {
            6.0
        } else if a == "menor" {
            -3.0
        } else {
            0.0
        };
    }
    v.0
}
/// altura da barra: Tahoe 30 pt (medido no macOS 26), Leopard 22 pt, Sequoia 26 (mais a escolha do issue #68)
pub fn bar_pt() -> f32 {
    (if liquid::on() {
        30.0
    } else if liquid::leopard() {
        22.0
    } else {
        BAR_PT_SEQUOIA
    }) + bar_extra()
}
/// espaço de cada lado de um ícone de status (Mac: ~10 pt; Tahoe ~8)
fn pad() -> f32 {
    if liquid::on() {
        8.0
    } else {
        10.0
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Logo,
    App,
    Menu,
    Tray,
    Net,
    Spot,
    Cc,
    Clock,
    Letra,
    More,
    Batt,
    Sound,
    Bt,
    Input,
    Siri,
    Stats,
}
#[derive(Clone, Copy)]
struct Hit {
    r: RectF,
    kind: Kind,
    index: i32,
}
#[derive(Default)]
struct BarState {
    s: ui::Surface,
    hits: Vec<Hit>,
}
/// o estado (globais g_* do C++), só da thread da interface
struct St {
    bar: HWND,
    owner: HWND,
    state: HashMap<isize, BarState>,
    extras: Vec<HWND>,
    cur: HWND,
    open_bar: HWND,
    open: i32,
    vao_e: i32,
    vao_d: i32,
    fg: HWND,
    app_name: String,
    titles: Vec<String>,
    hmenu: HMENU,
    finder_active: bool,
    tf: Option<IDWriteTextFormat>,
    tf_bold: Option<IDWriteTextFormat>,
    tf_icon: Option<IDWriteTextFormat>,
    tf_badge: Option<IDWriteTextFormat>,
    overflow: bool,
    st: Status,
    closed_hit: i32,
    closed_hit_at: u32,
    trocando: bool,
    top: (f32, f32, f32),
    icon_cache: Vec<(isize, u32, Vec<u8>)>,
    vidro: HashMap<isize, HWND>,
    vidro_ult: HashMap<isize, (RECT, bool, bool)>,
    fs_on: bool,
    fs_mon: HMONITOR,
    fs_revela: bool,
    revelada: bool,
    last_sig: String,
    /// modo foto: largura e altura da barra (DIP)
    foto: Option<(f32, f32)>,
}
static ST: Global<Option<St>> = Global::new(None);
fn s() -> &'static mut St {
    ST.get().get_or_insert_with(|| St {
        bar: HWND::default(),
        owner: HWND::default(),
        state: HashMap::new(),
        extras: Vec::new(),
        cur: HWND::default(),
        open_bar: HWND::default(),
        open: -1,
        vao_e: 0,
        vao_d: 0,
        fg: HWND::default(),
        app_name: "Finder".into(),
        titles: Vec::new(),
        hmenu: HMENU::default(),
        finder_active: true,
        tf: None,
        tf_bold: None,
        tf_icon: None,
        tf_badge: None,
        overflow: false,
        st: Status::default(),
        closed_hit: -1,
        closed_hit_at: 0,
        trocando: false,
        top: (0.5, 0.5, 0.5),
        icon_cache: Vec::new(),
        vidro: HashMap::new(),
        vidro_ult: HashMap::new(),
        fs_on: false,
        fs_mon: HMONITOR::default(),
        fs_revela: false,
        revelada: false,
        last_sig: String::new(),
        foto: None,
    })
}
fn cur() -> HWND {
    if s().cur.0.is_null() {
        s().bar
    } else {
        s().cur
    }
}
fn bs() -> &'static mut BarState {
    let k = cur().0 as isize;
    s().state.entry(k).or_default()
}
fn tr_(t: &str) -> String {
    tr(t)
}
// ---- ícones da bandeja que aparecem na barra (só os fixados, como no Mac)
fn shown() -> Vec<String> {
    shell::setting("barra_icones", "").split('|').filter(|x| !x.is_empty()).map(String::from).collect()
}
/// sem dica, o nome do programa dono (Discord.exe -> Discord; issue #30)
pub fn programa_do_icone(h: HWND) -> String {
    static NOMES: Global<Option<HashMap<(isize, u32), String>>> = Global::new(None);
    let mut pid = 0;
    if h.0.is_null() || unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) } == 0 || pid == 0 {
        return String::new();
    }
    let m = NOMES.get().get_or_insert_with(HashMap::new);
    if let Some(n) = m.get(&(h.0 as isize, pid)) {
        return n.clone();
    }
    let mut nome = crate::apps::exe_of_pid(pid);
    nome = nome.rsplit('\\').next().unwrap_or("").to_string();
    if nome.to_lowercase().ends_with(".exe") {
        nome.truncate(nome.len() - 4);
    }
    let mut c = nome.chars();
    if let Some(f) = c.next() {
        nome = f.to_uppercase().collect::<String>() + c.as_str();
    }
    if m.len() > 256 {
        m.clear();
    }
    m.insert((h.0 as isize, pid), nome.clone());
    nome
}
/// nome estável: a dica até a primeira quebra de linha ou ":"; sem dica, o programa
pub fn tray_key(t: &TrayIcon) -> String {
    let k: String = t.tip.split(['\r', '\n', ':']).next().unwrap_or("").trim_end().to_string();
    if k.is_empty() {
        programa_do_icone(t.hwnd)
    } else {
        k
    }
}
/// a chave que se guarda desde o issue #237: "@programa" (mais "#{GUID}" quando o ícone tem GUID). Apps que trocam a dica
/// enquanto rodam (Vikey: "Vikey", "Vikey – Tiếng Việt", "Vikey – English") voltavam para a setinha a cada troca, porque a
/// chave era a dica. O uid fica de fora: alguns apps sorteiam um a cada vez que abrem (MSI Afterburner). As chaves antigas
/// (a dica) continuam valendo até o ícone ser fixado de novo. O GUID sai no formato do StringFromGUID2 do C++ (as duas
/// edições leem o mesmo ajustes.txt).
fn tray_id(t: &TrayIcon) -> String {
    let p = programa_do_icone(t.hwnd);
    if p.is_empty() {
        return String::new();
    }
    let g = &t.guid;
    if g.data1 != 0 || g.data2 != 0 || g.data3 != 0 || g.data4 != [0u8; 8] {
        let d = g.data4;
        return format!(
            "@{p}#{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        );
    }
    format!("@{p}")
}
pub fn is_shown(t: &TrayIcon) -> bool {
    if shell::setting("barra_icones_todos", "0") == "1" {
        return true; // Central de Controle: "Sempre na barra de menus"
    }
    let k = tray_key(t).to_lowercase();
    let id = tray_id(t).to_lowercase();
    shown().iter().any(|s| {
        let s = s.to_lowercase();
        s == k || (!id.is_empty() && s == id)
    })
}
fn set_shown(t: &TrayIcon, on: bool) {
    let k = tray_key(t).to_lowercase();
    let id = tray_id(t);
    let idl = id.to_lowercase();
    let mut v: Vec<String> = shown()
        .into_iter()
        .filter(|x| {
            let x = x.to_lowercase();
            x != k && (idl.is_empty() || x != idl)
        })
        .collect();
    if on {
        v.push(if id.is_empty() { tray_key(t) } else { id });
    }
    shell::set_setting("barra_icones", &v.join("|"));
}
/// tira os & e separa o atalho depois do Tab
fn clean(s: &str) -> (String, String) {
    let (mut out, mut atalho) = (String::new(), String::new());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\t' {
            atalho = it.collect();
            break;
        }
        if c == '&' {
            if it.peek() == Some(&'&') {
                out.push('&');
                it.next();
            }
            continue;
        }
        out.push(c);
    }
    (out, atalho)
}
// ---- teclas para os menus genéricos (apps sem menu Win32): mandadas ao app ativo
fn send_keys(keys: &[u16]) {
    let mut v: Vec<INPUT> = Vec::new();
    for &k in keys {
        v.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(k), ..Default::default() } } });
    }
    for &k in keys.iter().rev() {
        v.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(k), dwFlags: KEYEVENTF_KEYUP, ..Default::default() } } });
    }
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}
struct KeyCmd {
    id: i32,
    label: &'static str,
    shortcut: &'static str,
    keys: &'static [u16],
}
const CTRL: u16 = 0x11;
const SHIFT: u16 = 0x10;
const ALT: u16 = 0x12;
const fn k(c: u8) -> u16 {
    c as u16
}
/// ids 1000+: atalhos de teclado mandados ao app
static KEY_CMDS: &[KeyCmd] = &[
    KeyCmd { id: 1001, label: "Nova Janela", shortcut: "Ctrl+N", keys: &[CTRL, k(b'N')] },
    KeyCmd { id: 1002, label: "Abrir…", shortcut: "Ctrl+O", keys: &[CTRL, k(b'O')] },
    KeyCmd { id: 1003, label: "Fechar Janela", shortcut: "Ctrl+W", keys: &[CTRL, k(b'W')] },
    KeyCmd { id: 1004, label: "Salvar", shortcut: "Ctrl+S", keys: &[CTRL, k(b'S')] },
    KeyCmd { id: 1005, label: "Imprimir…", shortcut: "Ctrl+P", keys: &[CTRL, k(b'P')] },
    KeyCmd { id: 1010, label: "Desfazer", shortcut: "Ctrl+Z", keys: &[CTRL, k(b'Z')] },
    KeyCmd { id: 1011, label: "Refazer", shortcut: "Ctrl+Y", keys: &[CTRL, k(b'Y')] },
    KeyCmd { id: 1012, label: "Recortar", shortcut: "Ctrl+X", keys: &[CTRL, k(b'X')] },
    KeyCmd { id: 1013, label: "Copiar", shortcut: "Ctrl+C", keys: &[CTRL, k(b'C')] },
    KeyCmd { id: 1014, label: "Colar", shortcut: "Ctrl+V", keys: &[CTRL, k(b'V')] },
    KeyCmd { id: 1015, label: "Selecionar Tudo", shortcut: "Ctrl+A", keys: &[CTRL, k(b'A')] },
    KeyCmd { id: 1016, label: "Buscar", shortcut: "Ctrl+F", keys: &[CTRL, k(b'F')] },
    KeyCmd { id: 1020, label: "Nova Aba", shortcut: "Ctrl+T", keys: &[CTRL, k(b'T')] },
    KeyCmd { id: 1021, label: "Nova Pasta", shortcut: "Ctrl+Shift+N", keys: &[CTRL, SHIFT, k(b'N')] },
    KeyCmd { id: 1022, label: "Obter Informações", shortcut: "Ctrl+I", keys: &[CTRL, k(b'I')] },
    KeyCmd { id: 1023, label: "Mover para o Lixo", shortcut: "Delete", keys: &[0x2E] },
    KeyCmd { id: 1030, label: "como Ícones", shortcut: "Ctrl+1", keys: &[CTRL, k(b'1')] },
    KeyCmd { id: 1031, label: "como Lista", shortcut: "Ctrl+2", keys: &[CTRL, k(b'2')] },
    KeyCmd { id: 1032, label: "como Colunas", shortcut: "Ctrl+3", keys: &[CTRL, k(b'3')] },
    KeyCmd { id: 1033, label: "como Galeria", shortcut: "Ctrl+4", keys: &[CTRL, k(b'4')] },
    KeyCmd { id: 1034, label: "Mostrar Opções de Visualização", shortcut: "Ctrl+J", keys: &[CTRL, k(b'J')] },
    KeyCmd { id: 1040, label: "Voltar", shortcut: "Alt+←", keys: &[ALT, 0x25] },
    KeyCmd { id: 1041, label: "Avançar", shortcut: "Alt+→", keys: &[ALT, 0x27] },
    KeyCmd { id: 1042, label: "Pasta Superior", shortcut: "Ctrl+↑", keys: &[CTRL, 0x26] },
    KeyCmd { id: 1043, label: "Ir para a Pasta…", shortcut: "Ctrl+Shift+G", keys: &[CTRL, SHIFT, k(b'G')] },
    KeyCmd { id: 1050, label: "Ajuda", shortcut: "F1", keys: &[0x70] },
    KeyCmd { id: 1051, label: "Ajustes…", shortcut: "Ctrl+,", keys: &[CTRL, 0xBC] },
    // menus próprios dos apps sem menu Win32 (app_menus): os atalhos do Windows de cada um
    KeyCmd { id: 5001, label: "Nova Janela Anônima", shortcut: "Ctrl+Shift+N", keys: &[CTRL, SHIFT, k(b'N')] },
    KeyCmd { id: 5002, label: "Reabrir Aba Fechada", shortcut: "Ctrl+Shift+T", keys: &[CTRL, SHIFT, k(b'T')] },
    KeyCmd { id: 5003, label: "Abrir Arquivo…", shortcut: "Ctrl+O", keys: &[CTRL, k(b'O')] },
    KeyCmd { id: 5004, label: "Abrir Local…", shortcut: "Ctrl+L", keys: &[CTRL, k(b'L')] },
    KeyCmd { id: 5005, label: "Fechar Janela", shortcut: "Ctrl+Shift+W", keys: &[CTRL, SHIFT, k(b'W')] },
    KeyCmd { id: 5006, label: "Fechar Aba", shortcut: "Ctrl+W", keys: &[CTRL, k(b'W')] },
    KeyCmd { id: 5007, label: "Salvar Página Como…", shortcut: "Ctrl+S", keys: &[CTRL, k(b'S')] },
    KeyCmd { id: 5010, label: "Sempre Mostrar a Barra de Favoritos", shortcut: "Ctrl+Shift+B", keys: &[CTRL, SHIFT, k(b'B')] },
    KeyCmd { id: 5011, label: "Parar", shortcut: "Esc", keys: &[0x1B] },
    KeyCmd { id: 5012, label: "Recarregar Esta Página", shortcut: "Ctrl+R", keys: &[CTRL, k(b'R')] },
    KeyCmd { id: 5013, label: "Forçar Recarregamento", shortcut: "Ctrl+Shift+R", keys: &[CTRL, SHIFT, k(b'R')] },
    KeyCmd { id: 5014, label: "Entrar em Tela Cheia", shortcut: "F11", keys: &[0x7A] },
    KeyCmd { id: 5015, label: "Tamanho Real", shortcut: "Ctrl+0", keys: &[CTRL, k(b'0')] },
    KeyCmd { id: 5016, label: "Ampliar", shortcut: "Ctrl+=", keys: &[CTRL, 0xBB] },
    KeyCmd { id: 5017, label: "Reduzir", shortcut: "Ctrl+-", keys: &[CTRL, 0xBD] },
    KeyCmd { id: 5018, label: "Ferramentas do Desenvolvedor", shortcut: "Ctrl+Shift+I", keys: &[CTRL, SHIFT, k(b'I')] },
    KeyCmd { id: 5019, label: "Ver Código-Fonte", shortcut: "Ctrl+U", keys: &[CTRL, k(b'U')] },
    KeyCmd { id: 5020, label: "Página Inicial", shortcut: "Alt+Home", keys: &[ALT, 0x24] },
    KeyCmd { id: 5021, label: "Mostrar Histórico Completo", shortcut: "Ctrl+H", keys: &[CTRL, k(b'H')] },
    KeyCmd { id: 5022, label: "Limpar Dados de Navegação…", shortcut: "Ctrl+Shift+Del", keys: &[CTRL, SHIFT, 0x2E] },
    KeyCmd { id: 5030, label: "Gerenciador de Favoritos", shortcut: "Ctrl+Shift+O", keys: &[CTRL, SHIFT, k(b'O')] },
    KeyCmd { id: 5031, label: "Adicionar Esta Página aos Favoritos…", shortcut: "Ctrl+D", keys: &[CTRL, k(b'D')] },
    KeyCmd { id: 5032, label: "Adicionar Todas as Abas aos Favoritos…", shortcut: "Ctrl+Shift+D", keys: &[CTRL, SHIFT, k(b'D')] },
    KeyCmd { id: 5040, label: "Selecionar Próxima Aba", shortcut: "Ctrl+Tab", keys: &[CTRL, 0x09] },
    KeyCmd { id: 5041, label: "Selecionar Aba Anterior", shortcut: "Ctrl+Shift+Tab", keys: &[CTRL, SHIFT, 0x09] },
    KeyCmd { id: 5050, label: "Downloads", shortcut: "Ctrl+J", keys: &[CTRL, k(b'J')] },
    KeyCmd { id: 5051, label: "Gerenciador de Tarefas", shortcut: "Shift+Esc", keys: &[SHIFT, 0x1B] },
    KeyCmd { id: 5060, label: "Central de Ajuda", shortcut: "F1", keys: &[0x70] },
    KeyCmd { id: 5070, label: "Refazer", shortcut: "Ctrl+Shift+Z", keys: &[CTRL, SHIFT, k(b'Z')] },
    KeyCmd { id: 5071, label: "Recarregar", shortcut: "Ctrl+R", keys: &[CTRL, k(b'R')] },
    KeyCmd { id: 5072, label: "Busca Rápida", shortcut: "Ctrl+K", keys: &[CTRL, k(b'K')] },
    KeyCmd { id: 5073, label: "Atalhos de Teclado", shortcut: "Ctrl+/", keys: &[CTRL, 0x6F] },
    KeyCmd { id: 5080, label: "Nova Conversa", shortcut: "Ctrl+N", keys: &[CTRL, k(b'N')] },
    KeyCmd { id: 5081, label: "Novo Grupo", shortcut: "Ctrl+Shift+N", keys: &[CTRL, SHIFT, k(b'N')] },
    // Spotify
    KeyCmd { id: 5100, label: "Nova Playlist", shortcut: "Ctrl+N", keys: &[CTRL, k(b'N')] },
    KeyCmd { id: 5101, label: "Reproduzir/Pausar", shortcut: "Espaço", keys: &[0x20] },
    KeyCmd { id: 5102, label: "Próxima", shortcut: "Ctrl+→", keys: &[CTRL, 0x27] },
    KeyCmd { id: 5103, label: "Anterior", shortcut: "Ctrl+←", keys: &[CTRL, 0x25] },
    KeyCmd { id: 5104, label: "Aumentar Volume", shortcut: "Ctrl+↑", keys: &[CTRL, 0x26] },
    KeyCmd { id: 5105, label: "Diminuir Volume", shortcut: "Ctrl+↓", keys: &[CTRL, 0x28] },
    KeyCmd { id: 5106, label: "Repetir", shortcut: "Ctrl+R", keys: &[CTRL, k(b'R')] },
    KeyCmd { id: 5107, label: "Aleatório", shortcut: "Ctrl+S", keys: &[CTRL, k(b'S')] },
    KeyCmd { id: 5108, label: "Buscar", shortcut: "Ctrl+K", keys: &[CTRL, k(b'K')] },
    // VS Code
    KeyCmd { id: 5120, label: "Novo Arquivo", shortcut: "Ctrl+N", keys: &[CTRL, k(b'N')] },
    KeyCmd { id: 5121, label: "Nova Janela", shortcut: "Ctrl+Shift+N", keys: &[CTRL, SHIFT, k(b'N')] },
    KeyCmd { id: 5122, label: "Salvar Como…", shortcut: "Ctrl+Shift+S", keys: &[CTRL, SHIFT, k(b'S')] },
    KeyCmd { id: 5123, label: "Fechar Editor", shortcut: "Ctrl+W", keys: &[CTRL, k(b'W')] },
    KeyCmd { id: 5124, label: "Substituir", shortcut: "Ctrl+H", keys: &[CTRL, k(b'H')] },
    KeyCmd { id: 5125, label: "Buscar nos Arquivos", shortcut: "Ctrl+Shift+F", keys: &[CTRL, SHIFT, k(b'F')] },
    KeyCmd { id: 5126, label: "Paleta de Comandos…", shortcut: "Ctrl+Shift+P", keys: &[CTRL, SHIFT, k(b'P')] },
    KeyCmd { id: 5127, label: "Explorador", shortcut: "Ctrl+Shift+E", keys: &[CTRL, SHIFT, k(b'E')] },
    KeyCmd { id: 5128, label: "Controle do Código-Fonte", shortcut: "Ctrl+Shift+G", keys: &[CTRL, SHIFT, k(b'G')] },
    KeyCmd { id: 5129, label: "Extensões", shortcut: "Ctrl+Shift+X", keys: &[CTRL, SHIFT, k(b'X')] },
    KeyCmd { id: 5130, label: "Ir para Arquivo…", shortcut: "Ctrl+P", keys: &[CTRL, k(b'P')] },
    KeyCmd { id: 5131, label: "Ir para Linha…", shortcut: "Ctrl+G", keys: &[CTRL, k(b'G')] },
    KeyCmd { id: 5132, label: "Iniciar Depuração", shortcut: "F5", keys: &[0x74] },
    KeyCmd { id: 5133, label: "Executar sem Depurar", shortcut: "Ctrl+F5", keys: &[CTRL, 0x74] },
    KeyCmd { id: 5134, label: "Barra Lateral", shortcut: "Ctrl+B", keys: &[CTRL, k(b'B')] },
];
fn kc(id: i32) -> Item {
    KEY_CMDS.iter().find(|k| k.id == id).map(|k| Item::new(tr(k.label), id).shortcut(k.shortcut)).unwrap_or_default()
}
fn it(label: &str, id: i32) -> Item {
    Item::new(label, id)
}
fn sep() -> Item {
    Item::sep()
}
/// menu Win32 real do app → itens do nosso menu
// issue #115: esta leitura faz SendMessageTimeoutW e laços de espera para o app dono do menu; na thread da barra (que é a
// do Dock também) um app lento ou travado congelava a barra por segundos a cada clique. Ela roda numa thread auxiliar
// com prazo (3 s): estourado o prazo, o que já foi lido é devolvido.
// Cada item lido do menu do app guarda onde está (menu e posição): o ID do nosso menu é ID_DO_APP + o índice aqui.
// Nos menus "por posição" (MNS_NOTIFYBYPOS) os IDs dos itens costumam ser 0 ou repetidos.
#[derive(Clone, Copy)]
struct ItemDoApp {
    menu: isize,
    pos: i32,
    id: u32,
}
static ITENS_DO_APP: Mutex<Vec<ItemDoApp>> = Mutex::new(Vec::new());
const ID_DO_APP: i32 = 0x4000_0000;
/// Item escolhido no menu de um app: o que o Windows faz quando o menu é dele. Issue #144 (After Effects: o menu
/// abria, mas o item não fazia nada): o menu com MNS_NOTIFYBYPOS recebe WM_MENUCOMMAND (posição + menu), não
/// WM_COMMAND, e há apps que só agem depois de ver o item destacado (WM_MENUSELECT) e o menu fechado. Numa thread:
/// o app pode demorar a responder.
fn manda_comando(target: HWND, nosso: i32) {
    let k = nosso - ID_DO_APP;
    let it = {
        let l = ITENS_DO_APP.lock().unwrap_or_else(|e| e.into_inner());
        if k < 0 || k as usize >= l.len() {
            return;
        }
        l[k as usize]
    };
    let alvo = target.0 as isize;
    std::thread::spawn(move || unsafe {
        let (target, menu) = (HWND(alvo as *mut _), HMENU(it.menu as *mut _));
        let mut mi = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
        let por_pos = IsMenu(menu).as_bool() && GetMenuInfo(menu, &mut mi).is_ok() && (mi.dwStyle.0 & MNS_NOTIFYBYPOS.0) != 0;
        let mut r = 0usize;
        // issue #359 (After Effects): o app só aceita o comando dentro do "laço do menu", como quando o menu dele é
        // aberto de verdade: entra no laço, abre a barra e o submenu, destaca o item, fecha e sai; o comando por último
        let mut envia = |m: u32, w: usize, l: isize| {
            SendMessageTimeoutW(target, m, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 200, Some(&mut r));
        };
        let barra = GetMenu(target);
        envia(WM_ENTERMENULOOP, 0, 0);
        if IsMenu(barra).as_bool() {
            envia(WM_INITMENU, barra.0 as usize, 0);
        }
        if IsMenu(menu).as_bool() {
            envia(WM_INITMENUPOPUP, it.menu as usize, 0);
            let sel = if por_pos { it.pos as u32 } else { it.id } & 0xFFFF;
            envia(WM_MENUSELECT, sel as usize, it.menu);
        }
        envia(WM_MENUSELECT, 0xFFFF << 16, 0); // o menu fechou
        if IsMenu(menu).as_bool() {
            envia(WM_UNINITMENUPOPUP, it.menu as usize, 0);
        }
        envia(WM_EXITMENULOOP, 0, 0);
        if por_pos {
            let _ = PostMessageW(target, WM_MENUCOMMAND, WPARAM(it.pos as usize), LPARAM(it.menu));
        } else {
            let _ = PostMessageW(target, WM_COMMAND, WPARAM((it.id & 0xFFFF) as usize), LPARAM(0));
        }
        log!("menu do app: item {} (posição {}) -> {}", it.id, it.pos, if por_pos { "WM_MENUCOMMAND" } else { "WM_COMMAND" });
    });
}
fn from_hmenu(m: HMENU, depth: i32, fg: HWND, prazo: u32) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let estourou = || (unsafe { GetTickCount() }.wrapping_sub(prazo) as i32) >= 0;
    unsafe {
        let n = GetMenuItemCount(m);
        for k in 0..n.max(0) {
            if estourou() {
                break; // prazo estourado: fica o que já foi lido
            }
            let mut buf = [0u16; 256];
            let mut mi = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_STRING | MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU, dwTypeData: PWSTR(buf.as_mut_ptr()), cch: 255, ..Default::default() };
            if GetMenuItemInfoW(m, k as u32, true, &mut mi).is_err() {
                continue;
            }
            if mi.fType.0 & MFT_SEPARATOR.0 != 0 {
                if out.last().is_some_and(|x| !x.separator) {
                    out.push(sep());
                }
                continue;
            }
            if mi.fType.0 & MFT_OWNERDRAW.0 != 0 || buf[0] == 0 {
                continue;
            }
            let (label, atalho) = clean(&from_w(&buf));
            // o ID do nosso menu aponta para o item de verdade (manda_comando)
            let nosso = {
                let mut l = ITENS_DO_APP.lock().unwrap_or_else(|e| e.into_inner());
                l.push(ItemDoApp { menu: m.0 as isize, pos: k, id: mi.wID });
                ID_DO_APP + (l.len() - 1) as i32
            };
            let mut item = Item::new(label, nosso).shortcut(atalho);
            item.disabled = mi.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0;
            item.checked = mi.fState.0 & MFS_CHECKED.0 != 0;
            if !mi.hSubMenu.0.is_null() {
                if !fg.0.is_null() {
                    // alguns apps só preenchem o submenu quando o item dele é destacado (o Ableton deixa "*" nos recentes)
                    let mut r = 0usize;
                    SendMessageTimeoutW(fg, WM_MENUSELECT, WPARAM(((MF_POPUP.0 | MF_HILITE.0) as usize) << 16 | k as usize), LPARAM(m.0 as isize), SMTO_ABORTIFHUNG, 200, Some(&mut r));
                    SendMessageTimeoutW(fg, WM_INITMENUPOPUP, WPARAM(mi.hSubMenu.0 as usize), LPARAM(k as isize), SMTO_ABORTIFHUNG, 200, Some(&mut r));
                    for _ in 0..12 {
                        if estourou() {
                            break;
                        }
                        let mut first = [0u16; 8];
                        GetMenuStringW(mi.hSubMenu, 0, Some(&mut first), MF_BYPOSITION);
                        if from_w(&first) != "*" {
                            break;
                        }
                        SendMessageTimeoutW(fg, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut r));
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                }
                if depth == 0 {
                    item.sub = from_hmenu(mi.hSubMenu, 1, fg, prazo);
                } else {
                    // nosso menu tem um nível de submenu: os mais fundos entram achatados
                    out.push(sep());
                    out.extend(from_hmenu(mi.hSubMenu, 2, fg, prazo));
                    out.push(sep());
                    continue;
                }
            }
            out.push(item);
        }
    }
    while out.last().is_some_and(|x| x.separator) {
        out.pop();
    }
    out
}
fn active_app() -> Option<&'static mut App> {
    if s().finder_active || s().fg.0.is_null() {
        if let Some(a) = apps::list().iter_mut().find(|a| a.finder) {
            return Some(a);
        }
    }
    if s().fg.0.is_null() {
        None
    } else {
        apps::of_window(s().fg)
    }
}
// ---- estado do sistema para a direita da barra
#[derive(Clone, Default, PartialEq)]
struct Status {
    wlan: bool,
    wifi_on: bool,
    wired: bool,
    batt: bool,
    charging: bool,
    pct: i32,
    bt: bool,
    sound: bool,
    muted: bool,
    phones: bool,
    vol: f32,
    hkl: isize,
    ssid: String,
    /// issue #44: uso em % (-1 = não lido)
    cpu: i32,
    gpu: i32,
    ram: i32,
    disk: i32,
}
/// o Wi-Fi está conectado? (o nome da rede só sai com a permissão de localização; issue #40)
fn wifi_name() -> Option<String> {
    unsafe {
        let (mut ver, mut h) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return None;
        }
        let mut ok = None;
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            let l = &*list;
            let items = std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
            for info in items {
                if info.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut ssid = String::new();
                let (mut sz, mut ca) = (0u32, std::ptr::null_mut::<c_void>());
                if WlanQueryInterface(h, &info.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut sz, &mut ca, None) == 0 && !ca.is_null() {
                    let c = &*(ca as *const WLAN_CONNECTION_ATTRIBUTES);
                    let s_ = &c.wlanAssociationAttributes.dot11Ssid;
                    ssid = String::from_utf8_lossy(&s_.ucSSID[..s_.uSSIDLength as usize]).into_owned();
                    WlanFreeMemory(ca);
                }
                ok = Some(ssid);
                break;
            }
            WlanFreeMemory(list as *const c_void);
        }
        WlanCloseHandle(h, None);
        ok
    }
}
/// o que a barra mostra do uso do sistema (bits: 1 CPU, 2 GPU, 4 memória, 8 disco)
static USO_QUER: AtomicI32 = AtomicI32::new(0);
struct Uso {
    ocioso0: u64,
    total0: u64,
    pdh: Option<(isize, isize)>,
    pdh_tentou: bool,
    disco_at: u32,
}
fn ler_uso(st: &mut Status, u: &mut Uso) {
    let q = USO_QUER.load(Ordering::Relaxed);
    unsafe {
        if q & 1 != 0 {
            // CPU: tempo ocupado entre duas leituras
            let (mut fi, mut fk, mut fu) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut fi), Some(&mut fk), Some(&mut fu)).is_ok() {
                let v = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
                let (ocioso, total) = (v(fi), v(fk) + v(fu));
                if u.total0 != 0 && total > u.total0 {
                    st.cpu = (100.0 * (1.0 - (ocioso - u.ocioso0) as f64 / (total - u.total0) as f64)).round() as i32;
                }
                st.cpu = st.cpu.clamp(-1, 100);
                u.ocioso0 = ocioso;
                u.total0 = total;
            }
        } else {
            st.cpu = -1;
            u.total0 = 0;
        }
        if q & 2 != 0 {
            // GPU: o contador "GPU Engine" do Windows (o do Gerenciador de Tarefas), motor 3D de todos os apps
            if !u.pdh_tentou {
                u.pdh_tentou = true;
                let mut pq = 0isize;
                let mut pcn = 0isize;
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut pq) == 0 && PdhAddEnglishCounterW(pq, w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"), 0, &mut pcn) == 0 {
                    PdhCollectQueryData(pq);
                    u.pdh = Some((pq, pcn));
                }
            } else if let Some((pq, pcn)) = u.pdh {
                if PdhCollectQueryData(pq) == 0 {
                    let (mut sz, mut n) = (0u32, 0u32);
                    if PdhGetFormattedCounterArrayW(pcn, PDH_FMT_DOUBLE, &mut sz, &mut n, None) == PDH_MORE_DATA && sz > 0 {
                        let mut buf = vec![0u8; sz as usize];
                        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                        if PdhGetFormattedCounterArrayW(pcn, PDH_FMT_DOUBLE, &mut sz, &mut n, Some(items)) == 0 {
                            let mut soma = 0.0;
                            for i in 0..n as usize {
                                let v = &(*items.add(i)).FmtValue;
                                if v.CStatus == PDH_CSTATUS_VALID_DATA || v.CStatus == PDH_CSTATUS_NEW_DATA {
                                    soma += v.Anonymous.doubleValue;
                                }
                            }
                            st.gpu = (soma.round() as i32).clamp(0, 100);
                        }
                    }
                }
            }
        } else {
            st.gpu = -1;
        }
        // memória: a carga que o Windows informa
        st.ram = if q & 4 != 0 {
            let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut ms).is_ok() {
                ms.dwMemoryLoad as i32
            } else {
                -1
            }
        } else {
            -1
        };
        // disco: quanto do disco do Windows está ocupado (a cada 30 s)
        if q & 8 != 0 {
            if u.disco_at == 0 || st.disk < 0 || GetTickCount().wrapping_sub(u.disco_at) > 30000 {
                u.disco_at = GetTickCount();
                let mut win = [0u16; 260];
                let n = GetWindowsDirectoryW(Some(&mut win));
                if n >= 3 {
                    win[3] = 0;
                }
                let (mut livre, mut total) = (0u64, 0u64);
                st.disk = if GetDiskFreeSpaceExW(PCWSTR(win.as_ptr()), None, Some(&mut total), Some(&mut livre)).is_ok() && total > 0 { (100.0 * (1.0 - livre as f64 / total as f64)).round() as i32 } else { -1 };
            }
        } else {
            st.disk = -1;
            u.disco_at = 0;
        }
    }
}
static AUDIO_STALE: AtomicBool = AtomicBool::new(false);
struct Leitor {
    wifi_at: u32,
    audio_at: u32,
    bt_at: u32,
    vol: Option<IAudioEndpointVolume>,
    uso: Uso,
}
fn ler_status(st: &mut Status, l: &mut Leitor) {
    unsafe {
        let now = GetTickCount();
        // Wi-Fi: existe placa? está conectada? (a cada 5 s)
        if l.wifi_at == 0 || now.wrapping_sub(l.wifi_at) > 5000 {
            l.wifi_at = now;
            st.wlan = false;
            let (mut ver, mut h) = (0u32, HANDLE::default());
            if WlanOpenHandle(2, None, &mut ver, &mut h) == 0 {
                let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
                if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
                    st.wlan = (*list).dwNumberOfItems > 0;
                    WlanFreeMemory(list as *const c_void);
                }
                WlanCloseHandle(h, None);
            }
            st.ssid.clear();
            st.wifi_on = false;
            if st.wlan {
                if let Some(n) = wifi_name() {
                    st.ssid = n;
                    st.wifi_on = true;
                }
            }
            // cabo ligado (placa Ethernet com gateway)? Aí o Wi-Fi desconectado não aparece na barra
            st.wired = false;
            let mut sz = 16 * 1024u32;
            let mut buf = vec![0u8; sz as usize];
            let mut rc = GetAdaptersInfo(Some(buf.as_mut_ptr() as *mut IP_ADAPTER_INFO), &mut sz);
            if rc == ERROR_BUFFER_OVERFLOW.0 {
                buf.resize(sz as usize, 0);
                rc = GetAdaptersInfo(Some(buf.as_mut_ptr() as *mut IP_ADAPTER_INFO), &mut sz);
            }
            if rc == 0 {
                let mut a = buf.as_ptr() as *const IP_ADAPTER_INFO;
                while !a.is_null() {
                    let ad = &*a;
                    let gw = std::ffi::CStr::from_ptr(ad.GatewayList.IpAddress.String.as_ptr() as *const i8).to_string_lossy();
                    if ad.Type == MIB_IF_TYPE_ETHERNET && !gw.is_empty() && gw != "0.0.0.0" {
                        st.wired = true;
                        break;
                    }
                    a = ad.Next;
                }
            }
        }
        // bateria (só em quem tem)
        let mut ps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut ps).is_ok() && ps.BatteryFlag & 128 == 0 && ps.BatteryFlag != 255 && ps.BatteryLifePercent <= 100 {
            st.batt = true;
            st.pct = ps.BatteryLifePercent as i32;
            st.charging = ps.ACLineStatus == 1;
        } else {
            st.batt = false;
        }
        // Bluetooth: tem rádio? (a cada 10 s)
        if l.bt_at == 0 || now.wrapping_sub(l.bt_at) > 10000 {
            l.bt_at = now;
            let fp = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
            let mut radio = HANDLE::default();
            match BluetoothFindFirstRadio(&fp, &mut radio) {
                Ok(f) => {
                    st.bt = true;
                    let _ = CloseHandle(radio);
                    let _ = BluetoothFindRadioClose(f);
                }
                Err(_) => st.bt = false,
            }
        }
        ler_uso(st, &mut l.uso);
        // som: volume e mudo a cada segundo (no objeto guardado); a saída padrão e se é um fone a cada 10 s
        let mut fresh = false;
        if AUDIO_STALE.swap(false, Ordering::Relaxed) {
            l.audio_at = 0;
        }
        if let Some(v) = &l.vol {
            if l.audio_at != 0 && now.wrapping_sub(l.audio_at) < 10000 {
                if let (Ok(m), Ok(vl)) = (v.GetMute(), v.GetMasterVolumeLevelScalar()) {
                    st.muted = m.as_bool();
                    st.vol = vl;
                    fresh = true;
                }
            }
        }
        if !fresh {
            l.audio_at = now;
            l.vol = None;
            st.sound = false;
            if let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                if let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                    if let Ok(v) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        st.muted = v.GetMute().map(|m| m.as_bool()).unwrap_or(false);
                        st.vol = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        st.sound = true;
                        l.vol = Some(v);
                    }
                    st.phones = false;
                    if let Ok(ps2) = dev.OpenPropertyStore(STGM_READ) {
                        let form_factor = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
                        if let Ok(v) = ps2.GetValue(&form_factor) {
                            if let Ok(x) = u32::try_from(&v) {
                                st.phones = x == 3 || x == 5; // fone / headset
                            }
                        }
                    }
                }
            }
        }
    }
}
/// tudo acima pergunta a serviços do Windows e espera: uma thread só lê; a interface pega a última resposta
const WM_BARSTATUS: u32 = WM_APP + 42;
static ST_LIDO: Mutex<Option<Status>> = Mutex::new(None);
static PEDIDO: AtomicIsize = AtomicIsize::new(0);
fn pede_status() {
    if shell::foto() {
        // a foto lê na hora (sem a thread)
        let mut l = Leitor { wifi_at: 0, audio_at: 0, bt_at: 0, vol: None, uso: Uso { ocioso0: 0, total0: 0, pdh: None, pdh_tentou: false, disco_at: 0 } };
        let mut st = Status { cpu: -1, gpu: -1, ram: -1, disk: -1, ..Default::default() };
        ler_status(&mut st, &mut l);
        *ST_LIDO.lock().unwrap() = Some(st);
        return;
    }
    static UMA: std::sync::Once = std::sync::Once::new();
    UMA.call_once(|| unsafe {
        let ev = CreateEventW(None, false, false, PCWSTR::null()).unwrap_or_default();
        PEDIDO.store(ev.0 as isize, Ordering::Relaxed);
        let bar = s().bar.0 as isize;
        std::thread::spawn(move || {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut l = Leitor { wifi_at: 0, audio_at: 0, bt_at: 0, vol: None, uso: Uso { ocioso0: 0, total0: 0, pdh: None, pdh_tentou: false, disco_at: 0 } };
            let mut st = Status { cpu: -1, gpu: -1, ram: -1, disk: -1, ..Default::default() };
            let ev = HANDLE(PEDIDO.load(Ordering::Relaxed) as *mut c_void);
            while WaitForSingleObject(ev, INFINITE) == WAIT_OBJECT_0 {
                ler_status(&mut st, &mut l);
                let mudou = {
                    let mut g = ST_LIDO.lock().unwrap();
                    let m = g.as_ref() != Some(&st);
                    *g = Some(st.clone());
                    m
                };
                if mudou && bar != 0 {
                    let _ = PostMessageW(HWND(bar as *mut c_void), WM_BARSTATUS, WPARAM(0), LPARAM(0));
                }
            }
        });
    });
    // issue #44: o que ler do uso do sistema (os ajustes só são lidos aqui, na thread da interface)
    let b = |k: &str, v: i32| if shell::setting(k, "0") == "1" { v } else { 0 };
    USO_QUER.store(b("barra_cpu", 1) | b("barra_gpu", 2) | b("barra_memoria", 4) | b("barra_disco", 8), Ordering::Relaxed);
    unsafe {
        let _ = SetEvent(HANDLE(PEDIDO.load(Ordering::Relaxed) as *mut c_void));
    }
}
fn pega_status() {
    if let Some(st) = ST_LIDO.lock().unwrap().clone() {
        s().st = st;
    }
    // fonte de entrada (teclado) do app da frente
    unsafe {
        let fg = GetForegroundWindow();
        s().st.hkl = GetKeyboardLayout(if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) }).0 as isize;
    }
}
fn refresh_status() {
    // PR #178: a bateria dos dispositivos Bluetooth escolhidos para a barra
    if shell::setting("barra_bluetooth", "0") == "1" || !shell::setting("barra_baterias_bt", "").is_empty() {
        central::refresh_bluetooth_batteries();
    }
    pede_status();
    pega_status();
}
fn locale_name(lcid: u32) -> String {
    let mut name = [0u16; 85];
    unsafe {
        if LCIDToLocaleName(lcid, Some(&mut name), 0) > 0 {
            return from_w(&name);
        }
    }
    String::new()
}
/// "A" para o teclado americano (o "ABC" do Mac), senão a sigla do país do layout (BR, PT, ES…)
fn input_badge(hkl: isize) -> String {
    let mut layout = ((hkl as usize >> 16) & 0xFFFF) as u32;
    let lang = (hkl as usize & 0xFFFF) as u32;
    if layout & 0xF000 == 0xF000 {
        layout = lang; // layout alternativo: usa o idioma
    }
    if layout == 0x0409 {
        return "A".into();
    }
    let mut n = locale_name(layout);
    if n.is_empty() {
        n = locale_name(lang);
    }
    if n.is_empty() {
        return "?".into();
    }
    match n.find('-') {
        Some(d) => n[d + 1..].chars().take(2).collect::<String>().to_uppercase(),
        None => n.chars().take(2).collect::<String>().to_uppercase(),
    }
}
fn layout_name(hkl: isize) -> String {
    let name = locale_name((hkl as usize & 0xFFFF) as u32);
    let nw = wz(&name);
    let mut disp = [0u16; 128];
    unsafe { GetLocaleInfoEx(pc(&nw), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut disp)) };
    let mut r = if disp[0] != 0 { from_w(&disp) } else { name };
    if (hkl as usize >> 16) & 0xFFFF == 0x0416 {
        r += " (ABNT2)";
    }
    r
}
fn clock_text() -> String {
    unsafe {
        let st = GetLocalTime();
        let loc = wz(idioma::locale());
        let fmt = |p: &str| {
            let pw = wz(p);
            let mut b = [0u16; 16];
            GetDateFormatEx(pc(&loc), ENUM_DATE_FORMATS_FLAGS(0), Some(&st), pc(&pw), Some(&mut b), None);
            from_w(&b)
        };
        let (mut d, mut m) = (fmt("ddd"), fmt("MMM"));
        if idioma::pt() && !d.is_empty() && !d.ends_with('.') {
            d.push('.');
        }
        if idioma::pt() && !m.is_empty() && !m.ends_with('.') {
            m.push('.');
        }
        if liquid::leopard() {
            // Leopard: só o dia da semana e a hora ("Mon 6:45 PM" na captura do 10.5)
            let mut tm = [0u16; 32];
            GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut tm));
            let mut dd = d.trim_end_matches('.').to_string();
            let mut c = dd.chars();
            if let Some(f) = c.next() {
                dd = f.to_uppercase().collect::<String>() + c.as_str();
            }
            return format!("{dd} {}", from_w(&tm));
        }
        // relogio_segundos (issue #38), relogio_formato (issue #43)
        let hm = shell::hora(&st, shell::setting("relogio_segundos", "0") == "1", true);
        if shell::setting("relogio_curto", "0") == "1" {
            hm
        } else if idioma::en() {
            format!("{d} {m} {}  {hm}", st.wDay) // Tue Nov 10
        } else if idioma::pt() {
            format!("{d} {} de {m}  {hm}", st.wDay)
        } else {
            format!("{}  {hm}", idioma::date(&st, 1)) // ven. 20 nov., 11月20日(金)
        }
    }
}
/// o tamanho de verdade do HICON (16, 20, 24, 32...): a largura do bitmap colorido ou, nos monocromáticos, da máscara
fn icone_tamanho(ic: HICON) -> u32 {
    unsafe {
        let mut ii = ICONINFO::default();
        if GetIconInfo(ic, &mut ii).is_err() {
            return 0;
        }
        let mut bm = BITMAP::default();
        let alvo = if !ii.hbmColor.is_invalid() { ii.hbmColor } else { ii.hbmMask };
        let n = if !alvo.is_invalid() && GetObjectW(alvo, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) != 0 { bm.bmWidth.max(0) as u32 } else { 0 };
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask);
        }
        n
    }
}
/// ícones de status: HICON → BGRA pré-multiplicado (desenhado sobre preto e sobre branco, 4× maior e reduzido)
pub fn icon_pixels(ic: HICON, px: u32) -> Vec<u8> {
    if let Some(c) = s().icon_cache.iter().find(|c| c.0 == ic.0 as isize && c.1 == px) {
        return c.2.clone();
    }
    if s().icon_cache.len() > 64 {
        s().icon_cache.clear();
    }
    // PR #459 (Enesuygurs): o ícone pequeno da bandeja (16 px a 100%, 20/24/32 nas outras escalas) só um pouco menor
    // que px era esticado 16→17 e cada pixel virava a mistura de dois (borrado). Esse vai 1:1, centrado, sem esticar
    let nat = icone_tamanho(ic);
    let exato = nat != 0 && nat <= px && nat + 4 >= px;
    let ss: u32 = if exato { 1 } else { 4 };
    let r = px * ss;
    let off = if exato { ((px - nat) / 2) as i32 } else { 0 };
    let dsz = if exato { nat as i32 } else { r as i32 };
    let mut out = vec![0u8; (px * px * 4) as usize];
    unsafe {
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: r as i32, biHeight: -(r as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let (mut pb, mut pw) = (std::ptr::null_mut(), std::ptr::null_mut());
        let b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut pb, None, 0);
        let w = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut pw, None, 0);
        if let (Ok(b), Ok(w)) = (b, w) {
            if !pb.is_null() && !pw.is_null() {
                std::ptr::write_bytes(pw as *mut u8, 0xFF, (r * r * 4) as usize);
                let old = SelectObject(dc, b);
                let _ = DrawIconEx(dc, off, off, ic, dsz, dsz, 0, None, DI_NORMAL);
                SelectObject(dc, w);
                let _ = DrawIconEx(dc, off, off, ic, dsz, dsz, 0, None, DI_NORMAL);
                SelectObject(dc, old);
                let bb = std::slice::from_raw_parts(pb as *const u8, (r * r * 4) as usize);
                let ww = std::slice::from_raw_parts(pw as *const u8, (r * r * 4) as usize);
                for y in 0..px {
                    for x in 0..px {
                        let (mut sb, mut sg, mut sr, mut sa) = (0u32, 0u32, 0u32, 0u32);
                        for dy in 0..ss {
                            for dx in 0..ss {
                                let i = (((y * ss + dy) * r + (x * ss + dx)) * 4) as usize;
                                let a = 255 - (ww[i + 1] as i32 - bb[i + 1] as i32).clamp(0, 255); // alfa = 1 - (branco - preto)
                                sb += bb[i] as u32;
                                sg += bb[i + 1] as u32;
                                sr += bb[i + 2] as u32;
                                sa += a as u32;
                            }
                        }
                        let n = ss * ss;
                        let o = ((y * px + x) * 4) as usize;
                        out[o + 3] = ((sa + n / 2) / n) as u8;
                        out[o] = ((sb + n / 2) / n).min(out[o + 3] as u32) as u8;
                        out[o + 1] = ((sg + n / 2) / n).min(out[o + 3] as u32) as u8;
                        out[o + 2] = ((sr + n / 2) / n).min(out[o + 3] as u32) as u8;
                    }
                }
            }
            let _ = DeleteObject(b);
            let _ = DeleteObject(w);
        }
        let _ = DeleteDC(dc);
    }
    s().icon_cache.push((ic.0 as isize, px, out.clone()));
    out
}
// ---- desenho
/// logo próprio (não usamos a marca da Apple): quatro quadradinhos arredondados
unsafe fn draw_logo(rt: &ID2D1RenderTarget, br: &ID2D1SolidColorBrush, cx: f32, cy: f32) {
    let (sz, g) = (5.4f32, 1.6f32);
    for i in 0..4 {
        let x = cx - sz - g / 2.0 + (i % 2) as f32 * (sz + g);
        let y = cy - sz - g / 2.0 + (i / 2) as f32 * (sz + g);
        rt.FillRoundedRectangle(&comum::rr(rf(x, y, x + sz, y + sz), 1.5, 1.5), br);
    }
}
/// Central de Controle: duas chavinhas
unsafe fn draw_cc(rt: &ID2D1RenderTarget, br: &ID2D1SolidColorBrush, cx: f32, cy: f32) {
    for k in 0..2 {
        let y = cy - 3.6 + k as f32 * 7.2;
        rt.DrawRoundedRectangle(&comum::rr(rf(cx - 7.5, y - 2.8, cx + 7.5, y + 2.8), 2.8, 2.8), br, 1.2, None);
        let kx = if k == 0 { cx - 4.7 } else { cx + 4.7 };
        rt.FillEllipse(&ell(pt(kx, y), 2.0, 2.0), br);
    }
}
/// Ajustes > Transparência > "Mostrar fundo da barra de menus" (no Tahoe não tem fundo)
fn bar_background() -> bool {
    if backdrop::current().reduce || liquid::leopard() {
        return true; // Leopard: a barra translúcida clara sempre tem fundo
    }
    if embaixo() || backdrop::liquid() {
        return false;
    }
    shell::setting("barra_fundo", "1") != "0"
}
fn bar_glass(bar: HWND) {
    if bar.0.is_null() {
        return;
    }
    let leo_clear = liquid::leopard() && shell::setting("barra_translucida", "1") == "1";
    if liquid::leopard() && !leo_clear {
        ui::acrylic(bar, 0xFFE6_E6E6);
        return;
    }
    if !leo_clear && bar_background() {
        ui::acrylic(bar, if ui::dark() { 0x4014_1414 } else { 0x55F4_F4F4 }); // vidro bem claro, como no Mac
        return;
    }
    // sem fundo: o DWM só respeita o alfa do que a barra desenha (nada de desfoque)
    #[repr(C)]
    struct AccentPolicy {
        state: i32,
        flags: i32,
        gradient: u32,
        anim: i32,
    }
    #[repr(C)]
    struct WcaData {
        attr: i32,
        data: *mut c_void,
        size: usize,
    }
    unsafe {
        let Ok(u) = comum::windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = comum::windows::Win32::System::LibraryLoader::GetProcAddress(u, s!("SetWindowCompositionAttribute")) else { return };
        let f: unsafe extern "system" fn(HWND, *mut WcaData) -> BOOL = std::mem::transmute(f);
        let mut ap = AccentPolicy { state: 2, flags: 2, gradient: 0, anim: 0 }; // ACCENT_ENABLE_TRANSPARENTGRADIENT
        let mut d = WcaData { attr: 19, data: &mut ap as *mut _ as *mut c_void, size: std::mem::size_of::<AccentPolicy>() };
        let _ = f(bar, &mut d);
    }
}
/// a claridade do que está atrás da barra: a faixa que a mesa desenhou; sem ela, o arquivo do papel de parede
fn wallpaper_top_dark(fallback: bool) -> bool {
    let baixo = embaixo();
    let prim = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let faixa = if baixo { reserved_bottom(prim) } else { height() };
    let Some((r, g, b)) = crate::mesa::top_color(faixa, baixo) else { return wallpaper_top_dark_file(fallback) };
    s().top = (r, g, b);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    static ADAPT: AtomicI32 = AtomicI32::new(-1);
    if liquid::on() {
        // histerese 0,40/0,60 (guia, seção 2.1)
        if luma > 0.60 {
            ADAPT.store(1, Ordering::Relaxed);
        } else if luma < 0.40 {
            ADAPT.store(0, Ordering::Relaxed);
        } else if ADAPT.load(Ordering::Relaxed) < 0 {
            ADAPT.store((luma >= 0.5) as i32, Ordering::Relaxed);
        }
        ADAPT.load(Ordering::Relaxed) == 0
    } else {
        luma < 0.72
    }
}
static ARQ_ESCURO: AtomicI32 = AtomicI32::new(-1);
static ARQ_RODANDO: AtomicBool = AtomicBool::new(false);
static ARQ_QUANDO: AtomicI32 = AtomicI32::new(0);
/// o arquivo do papel de parede numa thread (issue #32: o GetFileAttributes chegou a segurar a interface 11 s)
fn wallpaper_top_dark_file(fallback: bool) -> bool {
    let agora = unsafe { GetTickCount() } as i32;
    if shell::foto() {
        // a foto lê na hora
        let (d, rgb) = le_topo_do_arquivo(fallback);
        if let Some(c) = rgb {
            s().top = c;
        }
        return d;
    }
    let q = ARQ_QUANDO.load(Ordering::Relaxed);
    if !ARQ_RODANDO.load(Ordering::Relaxed) && (q == 0 || agora.wrapping_sub(q) > 4000) {
        ARQ_QUANDO.store(agora, Ordering::Relaxed);
        ARQ_RODANDO.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let ci = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let (d, rgb) = le_topo_do_arquivo(fallback);
            if ci.is_ok() {
                unsafe { CoUninitialize() };
            }
            shell::na_interface(Box::new(move || {
                ARQ_RODANDO.store(false, Ordering::Relaxed);
                let mut mudou = ARQ_ESCURO.swap(d as i32, Ordering::Relaxed) != d as i32;
                if let Some(c) = rgb {
                    if c != s().top {
                        s().top = c;
                        mudou = true;
                    }
                }
                if mudou {
                    render();
                }
            }));
        });
    }
    match ARQ_ESCURO.load(Ordering::Relaxed) {
        -1 => fallback,
        x => x == 1,
    }
}
/// o caminho do papel de parede do Windows (o que a mesa desenha)
pub fn papel_de_parede() -> String {
    unsafe {
        let mut path = [0u16; 260];
        let mut cb = (path.len() * 2) as u32;
        let ok = RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), w!("WallPaper"), RRF_RT_REG_SZ, None, Some(path.as_mut_ptr() as *mut c_void), Some(&mut cb)).is_ok();
        let mut p = from_w(&path);
        if !ok || p.is_empty() || !std::path::Path::new(&p).exists() {
            let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, 260, Some(path.as_mut_ptr() as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            p = from_w(&path);
        }
        p
    }
}
/// roda numa thread (uma por vez): a claridade das 3 linhas de cima do papel de parede e a cor média
fn le_topo_do_arquivo(fallback: bool) -> (bool, Option<(f32, f32, f32)>) {
    static ULT: Mutex<(String, bool, Option<(f32, f32, f32)>)> = Mutex::new((String::new(), true, None));
    static ADAPT: AtomicI32 = AtomicI32::new(-1);
    let path = papel_de_parede();
    let Ok(md) = std::fs::metadata(&path) else {
        return (fallback, None);
    };
    let key = format!("{path}|{:?}", md.modified().ok());
    {
        let u = ULT.lock().unwrap();
        if u.0 == key {
            return (u.1, u.2);
        }
    }
    let mut dark = fallback;
    let mut rgb = None;
    unsafe {
        let r = (|| -> Result<()> {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let pw = wz(&path);
            let dec = wic.CreateDecoderFromFilename(pc(&pw), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let fr = dec.GetFrame(0)?;
            let sc = wic.CreateBitmapScaler()?;
            const W: u32 = 96;
            const H: u32 = 54;
            sc.Initialize(&fr, W, H, WICBitmapInterpolationModeFant)?;
            let cv = wic.CreateFormatConverter()?;
            cv.Initialize(&sc, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut px = vec![0u8; (W * 3 * 4) as usize]; // as 3 primeiras linhas (~5% de cima, onde fica a barra)
            let top = WICRect { X: 0, Y: 0, Width: W as i32, Height: 3 };
            cv.CopyPixels(&top, W * 4, &mut px)?;
            let (mut sum, mut sr, mut sg, mut sb) = (0f64, 0f64, 0f64, 0f64);
            for i in 0..(W * 3) as usize {
                sum += (0.0722 * px[i * 4] as f64 + 0.7152 * px[i * 4 + 1] as f64 + 0.2126 * px[i * 4 + 2] as f64) / 255.0;
                sb += px[i * 4] as f64 / 255.0;
                sg += px[i * 4 + 1] as f64 / 255.0;
                sr += px[i * 4 + 2] as f64 / 255.0;
            }
            let n = (W * 3) as f64;
            let luma = sum / n;
            rgb = Some(((sr / n) as f32, (sg / n) as f32, (sb / n) as f32));
            // Tahoe: histerese 0,40/0,60; Sequoia: limiar 0,72
            if liquid::on() {
                if luma > 0.60 {
                    ADAPT.store(1, Ordering::Relaxed);
                } else if luma < 0.40 {
                    ADAPT.store(0, Ordering::Relaxed);
                } else if ADAPT.load(Ordering::Relaxed) < 0 {
                    ADAPT.store((luma >= 0.5) as i32, Ordering::Relaxed);
                }
                dark = ADAPT.load(Ordering::Relaxed) == 0;
            } else {
                dark = luma < 0.72;
            }
            log!("barra de menus: topo do papel de parede com claridade {luma:.2} -> texto {}", if dark { "branco" } else { "preto" });
            Ok(())
        })();
        if let Err(e) = r {
            log!("barra de menus: não deu para ler o papel de parede ({:08X})", e.code().0 as u32);
        }
    }
    *ULT.lock().unwrap() = (key, dark, rgb);
    (dark, rgb)
}
unsafe fn gradient(rt: &ID2D1RenderTarget, stops: &[(f32, Cor)], a: Ponto, b: Ponto) -> Option<ID2D1LinearGradientBrush> {
    let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: *c }).collect();
    let sc = rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
    rt.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b }, None, &sc).ok()
}
unsafe fn txt(rt: &ID2D1RenderTarget, t: &str, tf: &IDWriteTextFormat, r: RectF, b: &ID2D1SolidColorBrush) {
    let w_ = w(t);
    rt.DrawText(&w_, tf, &r, b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
}
fn bar_size(bar: HWND) -> (f32, f32, f32) {
    if let Some((w_, h)) = s().foto {
        let sc = ui::foto_scale();
        return (w_ * sc, h * sc, sc);
    }
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(bar, &mut rc);
    }
    (rc.right as f32, rc.bottom as f32, ui::scale(bar))
}
pub fn render() {
    if s().bar.0.is_null() && s().foto.is_none() {
        return;
    }
    let bar = cur();
    bs().s.hwnd = bar;
    let (rw, rh, sc) = bar_size(bar);
    let Some(rt) = ui::begin(&mut bs().s, rw as i32, rh as i32, sc) else { return };
    unsafe {
        render_on(&rt, bar, rw / sc, rh / sc, sc);
    }
    ui::end(&mut bs().s, false, POINT::default());
}
unsafe fn render_on(rt: &ID2D1RenderTarget, bar: HWND, wd: f32, hd: f32, sc: f32) {
    let (ww, hh) = (wd, hd);
    let mut dark = ui::dark();
    // sem fundo, ou no Tahoe: a cor do texto e dos ícones segue o papel de parede atrás
    let bg_on0 = bar_background();
    if !bg_on0 || liquid::on() {
        dark = wallpaper_top_dark(dark);
    }
    let leo = liquid::leopard();
    // Leopard: Lucida Grande 14 px no Mac; no Windows, a Lucida Sans Unicode
    thread_local! {
        static TF_LEO: (IDWriteTextFormat, IDWriteTextFormat) = (ui::format_face("Lucida Sans Unicode", 14.0, DWRITE_FONT_WEIGHT_NORMAL), ui::format_face("Lucida Sans Unicode", 14.0, DWRITE_FONT_WEIGHT_BOLD));
    }
    let (tf_n, tf_b) = if leo { TF_LEO.with(|t| (t.0.clone(), t.1.clone())) } else { (s().tf.clone().unwrap(), s().tf_bold.clone().unwrap()) };
    if leo {
        dark = false; // Leopard: a barra é sempre clara, com texto preto
    }
    // Menubar Image do macOS 26: branco 90 % no escuro, preto 85 % no claro
    let mut fgc = if dark { col(1.0, 1.0, 1.0, if liquid::on() { 0.90 } else { 0.92 }) } else { col(0.0, 0.0, 0.0, 0.85) };
    if liquid::on() && !bg_on0 {
        fgc = if dark { col(1.0, 1.0, 1.0, 0.96) } else { col(0.0, 0.0, 0.0, 0.90) };
    }
    let liq = backdrop::liquid();
    let bg_on = bar_background();
    let mut veil = if dark { col(0.06, 0.06, 0.07, 0.18) } else { col(1.0, 1.0, 1.0, 0.26) };
    if liq && !backdrop::current().tinted {
        veil.a *= 0.35;
    }
    if !bg_on || leo {
        veil.a = 0.0;
    }
    let Ok(br) = rt.CreateSolidColorBrush(&veil, None) else { return };
    // na foto, o fundo da barra é o acrílico do DWM: uma faixa do papel de parede desfocado com a tinta
    if ui::em_foto() && bg_on && !leo {
        if let Ok(dc) = rt.cast::<ID2D1DeviceContext>() {
            crate::backdrop::foto_vidro(&dc, rf(0.0, 0.0, ww, hh), 0.0, if ui::dark() { col(0.08, 0.08, 0.08, 0.25) } else { col(0.96, 0.96, 0.96, 0.33) });
        }
    }
    rt.FillRectangle(&rf(0.0, 0.0, ww, hh), &br); // tinta leve por cima do acrílico
    if leo {
        // Leopard: a barra translúcida do 10.5 — 248 no alto -> 214 embaixo, o fio de luz e a linha escura embaixo
        let px = 1.0 / sc;
        let op = if shell::setting("barra_translucida", "1") == "1" { 1.0 } else { 1.12 };
        let (a0, a1) = if op > 1.0 { (1.0, 1.0) } else { (0.74, 0.70) };
        if let Some(lb) = gradient(rt, &[(0.0, col(248.0 / 255.0, 248.0 / 255.0, 248.0 / 255.0, a0)), (1.0, col(214.0 / 255.0, 214.0 / 255.0, 214.0 / 255.0, a1))], pt(0.0, 0.0), pt(0.0, hh)) {
            rt.FillRectangle(&rf(0.0, 0.0, ww, hh), &lb);
        }
        br.SetColor(&col(1.0, 1.0, 1.0, 0.75));
        rt.FillRectangle(&rf(0.0, 0.0, ww, px), &br);
        br.SetColor(&col(0.0, 0.0, 0.0, 0.62));
        rt.FillRectangle(&rf(0.0, hh - px, ww, hh), &br);
    }
    if liq && bg_on {
        // Liquid Glass: só um fio fraco embaixo, como no Tahoe
        br.SetColor(&col(1.0, 1.0, 1.0, if dark { 0.08 } else { 0.18 }));
        rt.FillRectangle(&rf(0.0, hh - 1.0 / sc, ww, hh), &br);
    }
    bs().hits.clear();
    // embaixo, o meio da linha é do Dock: a esquerda acaba em lim_e e a direita começa em lim_d
    let (mut lim_e, mut lim_d) = (ww, 0.0f32);
    if s().vao_d > s().vao_e && bar == s().bar {
        lim_e = s().vao_e as f32 / sc - 6.0;
        lim_d = s().vao_d as f32 / sc + 6.0;
    }
    let lit_now = std::cell::Cell::new(false);
    let highlight = |r: RectF| {
        if leo {
            // Leopard: o destaque azul do Aqua de ponta a ponta na altura da barra
            lit_now.set(true);
            if let Some(lb) = gradient(rt, &[(0.0, col(0.39, 0.56, 0.95, 1.0)), (1.0, col(0.13, 0.35, 0.86, 1.0))], pt(0.0, 0.0), pt(0.0, hh)) {
                rt.FillRectangle(&rf(r.left, 0.0, r.right, hh - 1.0 / sc), &lb);
            }
            return;
        }
        if liquid::on() {
            // Tahoe: o item aberto ganha uma cápsula de vidro clara
            br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.24) } else { col(1.0, 1.0, 1.0, 0.55) });
            let rad = (hh - 4.0) / 2.0;
            rt.FillRoundedRectangle(&comum::rr(rf(r.left + 1.0, 2.0, r.right - 1.0, hh - 2.0), rad, rad), &br);
            br.SetColor(&col(1.0, 1.0, 1.0, if dark { 0.18 } else { 0.45 }));
            rt.DrawRoundedRectangle(&comum::rr(rf(r.left + 1.5, 2.5, r.right - 1.5, hh - 2.5), rad - 0.5, rad - 0.5), &br, 0.8, None);
            return;
        }
        br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.20) } else { col(0.0, 0.0, 0.0, 0.10) });
        rt.FillRoundedRectangle(&comum::rr(rf(r.left, 2.0, r.right, hh - 2.0), 4.0, 4.0), &br);
    };
    let add = |r: RectF, k: Kind, i: i32| {
        lit_now.set(false);
        bs().hits.push(Hit { r, kind: k, index: i });
        let lit = (k == Kind::Sound && (som::is_open() || som::hud_lit()))
            || (k == Kind::Cc && central::is_open())
            || (k == Kind::Clock && (notificacoes::is_open() || (liquid::on() && notificacoes::banner_visible())))
            || (k == Kind::Spot && spotlight::is_open())
            || (k == Kind::Siri && siri::aberta());
        if lit || (bs().hits.len() as i32 - 1 == s().open && bar == s().open_bar) {
            highlight(r);
        }
    };
    let white = col(1.0, 1.0, 1.0, 1.0);
    let fg_or_lit = || if lit_now.get() { white } else { fgc };
    // esquerda (Tahoe: o menu Apple em x 10, com 34 de largura)
    let mut x = if liquid::on() { 10.0 } else { 8.0 };
    add(rf(x, 0.0, x + 34.0, hh), Kind::Logo, 0);
    br.SetColor(&fg_or_lit());
    let maca = rf(x + 10.0, hh / 2.0 - 7.5, x + 24.0, hh / 2.0 + 6.5);
    if shell::setting("logo_barra", "apple") == "windows" {
        // issue #150: logo do Windows no lugar da maçã: quatro quadrados retos
        let (cx, cy, sq, gp) = (x + 17.0, hh / 2.0, 6.2f32, 1.2f32);
        for i in 0..4 {
            let qx = cx - sq - gp / 2.0 + (i % 2) as f32 * (sq + gp);
            let qy = cy - sq - gp / 2.0 + (i / 2) as f32 * (sq + gp);
            rt.FillRectangle(&rf(qx, qy, qx + sq, qy + sq), &br);
        }
    } else if leo && !lit_now.get() {
        // Leopard: a maçã grafite brilhante do 10.5
        let ok = gradient(rt, &[(0.0, col(0.62, 0.62, 0.63, 1.0)), (0.45, col(0.36, 0.36, 0.37, 1.0)), (1.0, col(0.16, 0.16, 0.17, 1.0))], pt(0.0, hh / 2.0 - 7.5), pt(0.0, hh / 2.0 + 6.5)).map(|lb| simbolo::draw(rt, "apple.logo", maca, &lb.cast().unwrap())).unwrap_or(false);
        if !ok {
            br.SetColor(&col(0.30, 0.30, 0.31, 1.0));
            draw_logo(rt, &br, x + 17.0, hh / 2.0);
        }
    } else if !simbolo::draw(rt, "apple.logo", maca, &br.cast().unwrap()) {
        draw_logo(rt, &br, x + 17.0, hh / 2.0);
    }
    x += 34.0;
    let app_name = s().app_name.clone();
    let aw = ui::text_width(&tf_b, &app_name) + 20.0;
    if x + aw <= lim_e {
        add(rf(x, 0.0, x + aw, hh), Kind::App, 0);
        br.SetColor(&fg_or_lit());
        txt(rt, &app_name, &tf_b, rf(x + 10.0, 0.0, x + aw, hh), &br);
        x += aw;
    }
    let left_end = x;
    // direita (da borda para dentro), na ordem do Mac
    let mut r = ww - 10.0;
    let padd = pad();
    // inset: a folga à direita do símbolo (padrão: padd); o grupo do Bluetooth com baterias encosta na fonte de entrada
    let slot_in = |icon_w: f32, k: Kind, i: i32, r: &mut f32, inset: f32| -> RectF {
        let w_ = icon_w + padd + inset;
        if *r - w_ < lim_d {
            return rf(-1000.0, 0.0, -1000.0 + icon_w, hh); // o Dock ocupa o lugar: fica de fora
        }
        add(rf(*r - w_, 0.0, *r, hh), k, i);
        let bx = rf(*r - w_ + padd, 0.0, *r - inset, hh);
        *r -= w_;
        br.SetColor(&fg_or_lit());
        bx
    };
    let slot = |icon_w: f32, k: Kind, i: i32, r: &mut f32| -> RectF { slot_in(icon_w, k, i, r, padd) };
    let bb: ID2D1Brush = br.cast().unwrap();
    let sym = |name: &str, bx: RectF, h: f32| simbolo::draw(rt, name, rf(bx.left, hh / 2.0 - h / 2.0, bx.right, hh / 2.0 + h / 2.0), &bb);
    let tf_icon = s().tf_icon.clone().unwrap();
    let glyph = |g: u16, bx: RectF| {
        let gg = [g];
        rt.DrawText(&gg, &tf_icon, &bx, &br, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    };
    // Leopard (captura do 10.5): a lupa do Spotlight é o último item, na ponta direita
    if leo && shell::setting("barra_spotlight", "1") == "1" {
        let bx = slot(15.0, Kind::Spot, 0, &mut r);
        if !sym("magnifyingglass", bx, 15.0) {
            glyph(0xE721, bx);
        }
    }
    {
        let mut t = clock_text();
        let mut w_ = ui::text_width(&tf_n, &t) + 2.0 * padd;
        if r - w_ - (18.0 + 2.0 * padd) < lim_d {
            // embaixo com pouco espaço: só a hora, para a Central de Controle caber
            t = shell::hora(&GetLocalTime(), false, true);
            w_ = ui::text_width(&tf_n, &t) + 2.0 * padd;
        }
        add(rf(r - w_, 0.0, r, hh), Kind::Clock, 0);
        br.SetColor(&fg_or_lit());
        txt(rt, &t, &tf_n, rf(r - w_ + padd, 0.0, r, hh), &br);
        r -= w_;
    }
    // #342: a letra da música à esquerda do relógio (a linha que está tocando, cortada se for longa). Sem faixa ou sem
    // letra nada ocupa o lugar; barra_letra=0 tira
    if shell::setting("barra_letra", "1") != "0" {
        let mut t = ilha::letra_texto();
        if !t.is_empty() {
            const MAX_W: f32 = 260.0;
            if ui::text_width(&tf_n, &t) > MAX_W {
                let mut corte: Vec<char> = t.chars().collect();
                while !corte.is_empty() && ui::text_width(&tf_n, &format!("{}…", corte.iter().collect::<String>())) > MAX_W {
                    corte.pop();
                }
                t = format!("{}…", corte.iter().collect::<String>());
            }
            let w_ = ui::text_width(&tf_n, &t).min(MAX_W) + 2.0 * padd;
            if r - w_ > lim_d {
                add(rf(r - w_, 0.0, r, hh), Kind::Letra, 0);
                br.SetColor(&fg_or_lit());
                txt(rt, &t, &tf_n, rf(r - w_ + padd, 0.0, r - padd, hh), &br);
                r -= w_;
            }
        }
    }
    // microfone/câmera em uso (issue #8): a bolinha laranja (microfone) ou verde (câmera) no vão antes da data/hora
    if shell::setting("barra_privacidade", "1") != "0" {
        let pv = ilha::privacidade();
        if pv != 0 {
            let antes = br.GetColor();
            br.SetColor(&if pv & 2 != 0 { col(0.20, 0.78, 0.35, 1.0) } else { col(1.0, 0.58, 0.0, 1.0) });
            rt.FillEllipse(&ell(pt(r, hh / 2.0), 3.0, 3.0), &br);
            br.SetColor(&antes);
        }
    }
    // a Siri entre o relógio e a Central de Controle (só com um serviço escolhido; barra_siri=0 tira)
    if siri::pronta() && shell::setting("barra_siri", "1") != "0" {
        let bx = slot(16.0, Kind::Siri, 0, &mut r);
        if !sym("apple.intelligence", bx, 16.0) {
            rt.DrawEllipse(&ell(pt((bx.left + bx.right) / 2.0, hh / 2.0), 6.5, 6.5), &br, 1.6, None);
        }
    }
    {
        let bx = slot(18.0, Kind::Cc, 0, &mut r);
        if !sym("switch.2", bx, 14.0) {
            draw_cc(rt, &br, (bx.left + bx.right) / 2.0, hh / 2.0);
        }
    }
    if !leo && shell::setting("barra_spotlight", "1") == "1" {
        let bx = slot(15.0, Kind::Spot, 0, &mut r);
        if !sym("magnifyingglass", bx, 15.0) {
            glyph(0xE721, bx);
        }
    }
    let st = s().st.clone();
    if shell::setting("barra_teclado", "1") == "1" {
        // fonte de entrada: a sigla num quadradinho (como o "A" do ABC)
        let t = input_badge(st.hkl);
        let tfb = s().tf_badge.clone().unwrap();
        let tw = 15f32.max(ui::text_width(&tfb, &t) + 7.0);
        let bx = slot(tw, Kind::Input, 0, &mut r);
        let kk = rf(bx.left, hh / 2.0 - 7.5, bx.right, hh / 2.0 + 7.5);
        rt.FillRoundedRectangle(&comum::rr(kk, 3.5, 3.5), &br);
        br.SetColor(&if dark { col(0.13, 0.13, 0.14, 1.0) } else { col(0.96, 0.96, 0.96, 1.0) });
        txt(rt, &t, &tfb, rf(kk.left, kk.top - 0.5, kk.right, kk.bottom - 0.5), &br);
    }
    // PR #178: o Bluetooth e a bateria dos dispositivos escolhidos (menu do Bluetooth > "Mostrar na barra de menus");
    // com baterias o grupo fica logo depois da fonte de entrada; sem elas, o símbolo fica no lugar de antes
    let show_bt = st.bt && shell::setting("barra_bluetooth", "0") == "1";
    struct Bateria {
        simbolo: Option<&'static str>,
        reserva: u16,
        pct: String,
        w: f32,
    }
    let (icon_w, icon_gap, device_gap, bt_gap) = (14.0f32, 3.0f32, 7.0f32, 4.0f32);
    let mut baterias: Vec<Bateria> = Vec::new();
    let mut bt_w = if show_bt { 9.0f32 } else { 0.0 };
    let escolhidos = shell::setting("barra_baterias_bt", "");
    let bt_inset = if bs().hits.last().map(|h| h.kind == Kind::Input).unwrap_or(false) { padd.min(2.0) } else { padd };
    if !escolhidos.is_empty() {
        for d in central::bluetooth_batteries() {
            if !escolhidos.contains(&format!("|{}|", d.address)) {
                continue;
            }
            let nome = d.name.to_lowercase();
            let (mut simbolo, mut reserva) = (Some("battery.100percent"), 0xE850u16);
            if ["headphone", "headset", "earbud", "airpods"].iter().any(|n| nome.contains(n)) {
                (simbolo, reserva) = (Some("headphones"), 0xE7F6);
            } else if ["controller", "gamepad", "xbox", "dualsense"].iter().any(|n| nome.contains(n)) {
                (simbolo, reserva) = (Some("gamecontroller.fill"), 0xE7FC);
            } else if nome.contains("phone") || nome.contains("galaxy") {
                (simbolo, reserva) = (None, 0xE8EA);
            } else if nome.contains("keyboard") {
                simbolo = Some("keyboard.fill");
            } else if nome.contains("mouse") {
                simbolo = Some("computermouse.fill");
            }
            let pct = format!("{}%", d.battery);
            let w = icon_w + icon_gap + ui::text_width(&tf_n, &pct) + 1.0;
            let gap = if baterias.is_empty() { if show_bt { bt_gap } else { 0.0 } } else { device_gap };
            if r - bt_w - gap - w - padd - bt_inset < lim_d.max(left_end) {
                continue;
            }
            bt_w += gap + w;
            baterias.push(Bateria { simbolo, reserva, pct, w });
        }
    }
    // o rádio e as baterias abrem o mesmo menu e dividem a mesma área de clique
    let draw_bluetooth = |r: &mut f32| {
        let grupo = slot_in(bt_w, Kind::Bt, 0, r, if baterias.is_empty() { padd } else { bt_inset });
        let mut x = grupo.left;
        if show_bt {
            // o símbolo do Bluetooth do Mac (não está no SF Symbols público)
            let (cx, cy, h2, w2) = (x + 4.5, hh / 2.0, 7.2f32, 3.9f32);
            if let Ok(g) = ui::d2d().CreatePathGeometry() {
                if let Ok(sk) = g.Open() {
                    sk.BeginFigure(pt(cx - w2, cy - h2 * 0.48), D2D1_FIGURE_BEGIN_HOLLOW);
                    sk.AddLines(&[pt(cx + w2, cy + h2 * 0.48), pt(cx, cy + h2), pt(cx, cy - h2), pt(cx + w2, cy - h2 * 0.48), pt(cx - w2, cy + h2 * 0.48)]);
                    sk.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sk.Close();
                    let props = D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() };
                    let stroke = ui::d2d().CreateStrokeStyle(&props, None).ok();
                    rt.DrawGeometry(&g, &br, 1.5, stroke.as_ref());
                }
            }
            x += 9.0 + bt_gap;
        }
        for b in &baterias {
            let icon = rf(x, 0.0, x + icon_w, hh);
            if !b.simbolo.map(|s| sym(s, icon, 12.0)).unwrap_or(false) {
                glyph(b.reserva, icon);
            }
            txt(rt, &b.pct, &tf_n, rf(icon.right + icon_gap, 0.0, x + b.w, hh), &br);
            x += b.w + device_gap;
        }
    };
    if !baterias.is_empty() {
        draw_bluetooth(&mut r);
    }
    // PR #458 (Enesuygurs, issue #409): o ícone de rede aparece sempre com "Mostrar na Barra de Menus" ligado. Antes sumia
    // no cabo com o Wi-Fi desconectado e em quem não tem placa Wi-Fi, e não havia ícone de Ethernet.
    // Wi-Fi conectado > cabo (Ethernet) > Wi-Fi riscado
    if shell::setting("barra_wifi", "1") == "1" {
        let bx = slot(18.0, Kind::Net, 0, &mut r);
        if st.wired && !st.wifi_on {
            glyph(0xE839, bx); // Ethernet (Segoe Fluent Icons e MDL2 Assets)
        } else if !sym(if st.wifi_on { "wifi" } else { "wifi.slash" }, bx, 14.0) {
            glyph(0xE701, bx);
        }
    }
    if st.batt && shell::setting("barra_bateria", "1") == "1" {
        let name = if st.charging {
            "battery.100percent.bolt"
        } else if st.pct > 87 {
            "battery.100percent"
        } else if st.pct > 62 {
            "battery.75percent"
        } else if st.pct > 37 {
            "battery.50percent"
        } else if st.pct > 12 {
            "battery.25percent"
        } else {
            "battery.0percent"
        };
        if liquid::golden() {
            // macOS 27: a porcentagem DENTRO do ícone (corpo cheio 25 × 12, número vazado, raio quando carrega)
            let bx = slot(29.0, Kind::Batt, 0, &mut r);
            let cy = hh / 2.0;
            let body = rf(bx.left, cy - 6.0, bx.left + 25.0, cy + 6.0);
            rt.FillRoundedRectangle(&comum::rr(body, 4.0, 4.0), &br);
            rt.FillRoundedRectangle(&comum::rr(rf(body.right + 1.0, cy - 2.5, body.right + 2.8, cy + 2.5), 1.0, 1.0), &br);
            let tfb = ui::format(9.5, DWRITE_FONT_WEIGHT_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER);
            br.SetColor(&if dark { col(0.15, 0.13, 0.12, 0.92) } else { col(1.0, 1.0, 1.0, 0.95) });
            let trr = rf(body.left, body.top - 0.5, body.right - if st.charging { 6.0 } else { 0.0 }, body.bottom - 0.5);
            txt(rt, &st.pct.clamp(0, 100).to_string(), &tfb, trr, &br);
            if st.charging {
                let bx0 = body.right - 6.5;
                if let Ok(g) = ui::d2d().CreatePathGeometry() {
                    if let Ok(sk) = g.Open() {
                        sk.BeginFigure(pt(bx0 + 2.6, cy - 4.5), D2D1_FIGURE_BEGIN_FILLED);
                        sk.AddLines(&[pt(bx0, cy + 0.6), pt(bx0 + 1.9, cy + 0.6), pt(bx0 + 1.1, cy + 4.5), pt(bx0 + 3.8, cy - 0.8), pt(bx0 + 1.9, cy - 0.8)]);
                        sk.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sk.Close();
                        rt.FillGeometry(&g, &br, None);
                    }
                }
            }
            br.SetColor(&fg_or_lit());
        } else {
            let bx = slot(27.0, Kind::Batt, 0, &mut r);
            sym(name, bx, 13.0);
        }
    }
    // Som e Bluetooth: no Mac ficam fora da barra por padrão
    if st.sound && shell::setting("barra_som", "0") == "1" {
        let name = if st.muted {
            "speaker.slash.fill"
        } else if st.phones {
            "headphones"
        } else if st.vol < 0.01 {
            "speaker.fill"
        } else if st.vol < 0.34 {
            "speaker.wave.1.fill"
        } else if st.vol < 0.67 {
            "speaker.wave.2.fill"
        } else {
            "speaker.wave.3.fill"
        };
        let bx = slot(if st.phones { 16.0 } else { 21.0 }, Kind::Sound, 0, &mut r);
        sym(name, bx, if st.phones { 16.0 } else { 14.0 });
    }
    if baterias.is_empty() && show_bt {
        draw_bluetooth(&mut r);
    }
    // issue #44: uso do sistema, como os apps de monitor do Mac (o nome pequeno em cima e a porcentagem embaixo)
    {
        let usos = [("barra_cpu", "CPU", st.cpu), ("barra_gpu", "GPU", st.gpu), ("barra_memoria", "MEM", st.ram), ("barra_disco", "SSD", st.disk)];
        let n = usos.iter().filter(|u| shell::setting(u.0, "0") == "1").count();
        if n > 0 {
            let tf_nome = ui::format(7.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER);
            let tf_valor = ui::format(10.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER);
            let (cw, gap) = (30.0f32, 4.0f32);
            let bx = slot(n as f32 * cw + (n - 1) as f32 * gap, Kind::Stats, 0, &mut r);
            let (mut ux, cy) = (bx.left, hh / 2.0);
            for u in usos.iter().filter(|u| shell::setting(u.0, "0") == "1") {
                let val = if u.2 < 0 { "–".to_string() } else { format!("{}%", u.2) };
                txt(rt, &tr(u.1), &tf_nome, rf(ux - 4.0, cy - 10.5, ux + cw + 4.0, cy), &br);
                txt(rt, &val, &tf_valor, rf(ux - 4.0, cy - 2.5, ux + cw + 4.0, cy + 11.0), &br);
                ux += cw + gap;
            }
        }
    }
    let px = (17.0 * sc).round() as u32;
    let icons = tray::icons();
    let vis_tray = crate::barraicones::ordered_visible(&icons); // PR #358: a ordem do Ctrl + arrastar
    for &i in vis_tray.iter().rev() {
        let t = icons[i].clone();
        if r - 37.0 < if lim_d > 0.0 { lim_d + 34.0 } else { left_end + 60.0 } {
            s().overflow = true; // sem espaço: some, como no Mac (macOS 27: aparece a »)
            break;
        }
        let bx = slot(17.0, Kind::Tray, i as i32, &mut r);
        if i as i32 == DRAG.get().0 {
            // PR #358: o ícone sendo arrastado (Ctrl + arrastar) ganha um fundo
            let (dcx, dcy, dsz) = ((bx.left + bx.right) * 0.5, hh * 0.5, (hh - 6.0).min(22.0));
            let antes = br.GetColor();
            br.SetColor(&if dark { col(1.0, 1.0, 1.0, 0.24) } else { col(0.0, 0.0, 0.0, 0.16) });
            rt.FillRoundedRectangle(&comum::rr(rf(dcx - dsz * 0.5, dcy - dsz * 0.5, dcx + dsz * 0.5, dcy + dsz * 0.5), 5.0, 5.0), &br);
            br.SetColor(&antes);
        }
        // PR #358: o ícone mínimo embutido, o escolhido pela pessoa ou o original (com o filtro cinza, se ligado)
        let mono = crate::barraicones::resolve(&t, px, dark, false);
        if let Some(bmp) = ui::bitmap(rt, px, px, &mono) {
            // no pixel inteiro (1:1 com o bitmap)
            let (cxp, cyp) = ((bx.left + bx.right) / 2.0 * sc, hh / 2.0 * sc);
            let (l0, t0) = ((cxp - px as f32 / 2.0).round() / sc, (cyp - px as f32 / 2.0).round() / sc);
            rt.DrawBitmap(&bmp, Some(&rf(l0, t0, l0 + px as f32 / sc, t0 + px as f32 / sc)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
        }
    }
    let mut any_hidden = icons.iter().any(|t| !t.hidden && !t.icon.0.is_null() && !is_shown(t) && !tray::is_privacy(t));
    if liquid::golden() && (s().overflow || any_hidden) {
        // macOS 27: quando os ícones não cabem, uma seta dupla » mostra os escondidos
        let bx = slot(14.0, Kind::More, 0, &mut r);
        let (cx, cy) = ((bx.left + bx.right) / 2.0, hh / 2.0);
        for k in 0..2 {
            let ox = cx - 3.5 + k as f32 * 5.5;
            rt.DrawLine(pt(ox - 2.2, cy - 4.5), pt(ox + 2.2, cy), &br, 1.5, None);
            rt.DrawLine(pt(ox + 2.2, cy), pt(ox - 2.2, cy + 4.5), &br, 1.5, None);
        }
        any_hidden = false;
    }
    s().overflow = false;
    // setinha dos ícones guardados: não existe no Mac, desligada por padrão (barra_seta=1 liga)
    if any_hidden && shell::setting("barra_seta", "0") == "1" {
        let bx = slot(8.0, Kind::More, 0, &mut r);
        if !sym("chevron.left", bx, 12.0) {
            let (cx, cy) = ((bx.left + bx.right) / 2.0, hh / 2.0);
            rt.DrawLine(pt(cx + 2.0, cy - 5.0), pt(cx - 2.5, cy), &br, 1.6, None);
            rt.DrawLine(pt(cx - 2.5, cy), pt(cx + 2.0, cy + 5.0), &br, 1.6, None);
        }
    }
    // menus do app (entre o nome e os ícones)
    for (i, t) in s().titles.clone().iter().enumerate() {
        let w_ = ui::text_width(&tf_n, t) + 20.0;
        if x + w_ > (r - 8.0).min(lim_e) {
            break;
        }
        add(rf(x, 0.0, x + w_, hh), Kind::Menu, i as i32);
        br.SetColor(&fg_or_lit());
        txt(rt, t, &tf_n, rf(x + 10.0, 0.0, x + w_, hh), &br);
        x += w_;
    }
}
// ---- menus
/// menus próprios para os apps sem menu Win32 (os itens mandam o atalho do Windows do app); 0 = separador
struct MenuDef {
    title: &'static str,
    ids: &'static [i32],
}
static BROWSER: &[MenuDef] = &[
    MenuDef { title: "Arquivo", ids: &[1020, 1001, 5001, 5002, 0, 5003, 5004, 0, 5005, 5006, 5007, 0, 1005] },
    MenuDef { title: "Editar", ids: &[1010, 5070, 0, 1012, 1013, 1014, 1015, 0, 1016] },
    MenuDef { title: "Visualizar", ids: &[5010, 0, 5011, 5012, 5013, 0, 5014, 5015, 5016, 5017, 0, 5018, 5019] },
    MenuDef { title: "Histórico", ids: &[5020, 1040, 1041, 0, 5021, 5022] },
    MenuDef { title: "Favoritos", ids: &[5030, 0, 5031, 5032] },
    MenuDef { title: "Aba", ids: &[5040, 5041] },
    MenuDef { title: "Janela", ids: &[5050, 5051] },
    MenuDef { title: "Ajuda", ids: &[5060] },
];
static DISCORD: &[MenuDef] = &[MenuDef { title: "Editar", ids: &[1010, 5070, 0, 1012, 1013, 1014, 1015] }, MenuDef { title: "Visualizar", ids: &[5071, 5072, 0, 5015, 5016, 5017] }, MenuDef { title: "Janela", ids: &[] }, MenuDef { title: "Ajuda", ids: &[5073] }];
static WHATSAPP: &[MenuDef] = &[
    MenuDef { title: "Arquivo", ids: &[5080, 5081, 0, 1003] },
    MenuDef { title: "Editar", ids: &[1010, 1011, 0, 1012, 1013, 1014, 1015, 0, 1016] },
    MenuDef { title: "Visualizar", ids: &[5015, 5016, 5017] },
    MenuDef { title: "Janela", ids: &[] },
    MenuDef { title: "Ajuda", ids: &[] },
];
static ELECTRON: &[MenuDef] = &[
    MenuDef { title: "Arquivo", ids: &[1001, 0, 1003] },
    MenuDef { title: "Editar", ids: &[1010, 5070, 0, 1012, 1013, 1014, 1015] },
    MenuDef { title: "Visualizar", ids: &[5071, 0, 5015, 5016, 5017] },
    MenuDef { title: "Janela", ids: &[] },
    MenuDef { title: "Ajuda", ids: &[] },
];
static SPOTIFY: &[MenuDef] = &[
    MenuDef { title: "Arquivo", ids: &[5100, 0, 1003] },
    MenuDef { title: "Editar", ids: &[1010, 1011, 0, 1012, 1013, 1014, 1015, 0, 5108] },
    MenuDef { title: "Visualizar", ids: &[5015, 5016, 5017] },
    MenuDef { title: "Reprodução", ids: &[5101, 5102, 5103, 0, 5104, 5105, 0, 5106, 5107] },
    MenuDef { title: "Janela", ids: &[] },
    MenuDef { title: "Ajuda", ids: &[] },
];
static VSCODE: &[MenuDef] = &[
    MenuDef { title: "Arquivo", ids: &[5120, 5121, 0, 1002, 0, 1004, 5122, 0, 5123] },
    MenuDef { title: "Editar", ids: &[1010, 1011, 0, 1012, 1013, 1014, 0, 1016, 5124, 0, 5125] },
    MenuDef { title: "Seleção", ids: &[1015] },
    MenuDef { title: "Visualizar", ids: &[5126, 0, 5127, 5125, 5128, 5129, 0, 5134, 0, 5016, 5017, 5015] },
    MenuDef { title: "Ir", ids: &[5130, 5131] },
    MenuDef { title: "Executar", ids: &[5132, 5133] },
    MenuDef { title: "Janela", ids: &[] },
    MenuDef { title: "Ajuda", ids: &[] },
];
fn app_menus(app: Option<&App>) -> Option<&'static [MenuDef]> {
    // o programa da janela ativa (o App do Chrome casa pelo AUMID e pode vir sem o .exe)
    static CACHE: Global<(isize, String)> = Global::new((0, String::new()));
    let c = CACHE.get();
    let mut path = app.map(|a| a.exe.clone()).unwrap_or_default();
    let fg = s().fg;
    if !fg.0.is_null() && fg.0 as isize == c.0 {
        if !c.1.is_empty() {
            path = c.1.clone();
        }
    } else if !fg.0.is_null() {
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) } != 0 && pid != 0 {
            *c = (fg.0 as isize, crate::apps::exe_of_pid(pid));
            if !c.1.is_empty() {
                path = c.1.clone();
            }
        }
    }
    if path.is_empty() {
        return None;
    }
    let n = path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    match n.as_str() {
        "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe" => Some(BROWSER),
        "discord.exe" | "discordptb.exe" | "discordcanary.exe" => Some(DISCORD),
        "claude.exe" => Some(ELECTRON),
        "spotify.exe" => Some(SPOTIFY),
        "code.exe" | "cursor.exe" | "code - insiders.exe" => Some(VSCODE),
        _ if n.contains("whatsapp") => Some(WHATSAPP),
        _ => None,
    }
}
fn generic_titles(app: Option<&App>) -> Vec<String> {
    if !s().finder_active {
        if let Some(defs) = app_menus(app) {
            return defs.iter().map(|d| tr(d.title)).collect();
        }
    }
    if s().finder_active {
        return ["Arquivo", "Editar", "Visualizar", "Ir", "Janela", "Ajuda"].iter().map(|t| tr(t)).collect();
    }
    ["Arquivo", "Editar", "Janela", "Ajuda"].iter().map(|t| tr(t)).collect()
}
fn generic_menu(title: &str, app: Option<&App>) -> Vec<Item> {
    let mut pre: Vec<Item> = Vec::new(); // Janela: itens do app antes dos comuns
    if !s().finder_active {
        if let Some(defs) = app_menus(app) {
            if let Some(d) = defs.iter().find(|d| tr(d.title) == title) {
                let mut v: Vec<Item> = d.ids.iter().map(|&id| if id != 0 { kc(id) } else { sep() }).collect();
                if title != tr("Janela") {
                    if v.is_empty() {
                        v.push(it(&tr("Nenhum item"), 0).disabled(true));
                    }
                    return v;
                }
                if !v.is_empty() {
                    pre = v;
                    pre.push(sep());
                }
            }
        }
    }
    if title == tr("Arquivo") {
        if s().finder_active {
            return vec![kc(1001), kc(1020), kc(1021), sep(), kc(1002), kc(1003), sep(), kc(1022), sep(), kc(1023)];
        }
        return vec![kc(1001), kc(1002), sep(), kc(1003), kc(1004), sep(), kc(1005)];
    }
    if title == tr("Editar") {
        return vec![kc(1010), kc(1011), sep(), kc(1012), kc(1013), kc(1014), kc(1015), sep(), kc(1016)];
    }
    if title == tr("Visualizar") {
        return vec![kc(1030), kc(1031), kc(1032), kc(1033), sep(), kc(1034)];
    }
    if title == tr("Ir") {
        return vec![kc(1040), kc(1041), kc(1042), sep(), kc(1043), sep(), it(&tr("Recentes"), 1100), it(&tr("Documentos"), 1101), it(&tr("Mesa"), 1102), it(&tr("Downloads"), 1103), it(&tr("Início"), 1104), it(&tr("Este Computador"), 1105), it(&tr("Aplicativos"), 1106)];
    }
    if title == tr("Janela") {
        let mut v = pre;
        v.extend([it(&tr("Minimizar"), 1200), it(&tr("Zoom"), 1201), sep(), it(&tr("Trazer Tudo para a Frente"), 1202)]);
        if let Some(a) = app {
            if !a.wins.is_empty() {
                v.push(sep());
                for (k, w_) in a.wins.iter().enumerate().take(20) {
                    v.push(it(&w_.title, 3000 + k as i32).checked(w_.hwnd == s().fg));
                }
            }
        }
        return v;
    }
    if title == tr("Ajuda") {
        return vec![kc(1050)];
    }
    Vec::new()
}
/// os atalhos mais novos de shell:Recent
fn recentes() -> Vec<String> {
    let dir = known_folder(&FOLDERID_Recent);
    let mut files: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&dir)
        .map(|rd| rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))).map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path().to_string_lossy().into_owned())).collect())
        .unwrap_or_default();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().map(|x| x.1).collect()
}
pub fn known_folder(id: &GUID) -> String {
    unsafe {
        match SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let r = from_w(p.as_wide());
                CoTaskMemFree(Some(p.0 as *const c_void));
                r
            }
            Err(_) => String::new(),
        }
    }
}
fn logo_menu() -> Vec<Item> {
    let mut recent: Vec<Item> = recentes().iter().take(10).enumerate().map(|(k, f)| {
        let n = f.rsplit('\\').next().unwrap_or("").trim_end_matches(".lnk").to_string();
        it(&n, 4000 + k as i32)
    }).collect();
    if recent.is_empty() {
        recent.push(it(&tr("Nenhum item"), 0).disabled(true));
    }
    let mut user = [0u16; 128];
    let mut n = 128u32;
    unsafe {
        let _ = GetUserNameW(PWSTR(user.as_mut_ptr()), &mut n);
    }
    vec![
        it(&tr("Sobre Este Mac"), 100),
        it(&tr("Novidades do WacOS"), 110),
        sep(),
        it(&tr("Ajustes do Sistema…"), 101),
        it(&tr("Microsoft Store…"), 102),
        sep(),
        it(&tr("Itens Recentes"), 0).sub(recent),
        sep(),
        it(&tr("Forçar Encerrar…"), 103),
        sep(),
        it(&tr("Repousar"), 104),
        it(&tr("Reiniciar…"), 105),
        it(&tr("Desligar…"), 106),
        sep(),
        it(&tr("Bloquear Tela"), 107),
        it(&format!("{}{}…", tr("Encerrar Sessão de "), from_w(&user)), 108),
        sep(),
        it(&tr("Sair do Shell (voltar à barra do Windows)"), 109),
    ]
}
fn app_menu(a: Option<&App>) -> Vec<Item> {
    let n = a.map(|a| a.name.clone()).unwrap_or_else(|| s().app_name.clone());
    vec![it(&format!("{}{n}", tr("Sobre ")), 200), sep(), kc(1051), sep(), it(&format!("{}{n}", tr("Ocultar ")), 201), it(&tr("Ocultar Outros"), 202), it(&tr("Mostrar Tudo"), 203), sep(), it(&format!("{}{n}", tr("Encerrar ")), 204)]
}
fn shutdown(how: EXIT_WINDOWS_FLAGS) {
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok).is_ok() {
            let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
            let _ = LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut tp.Privileges[0].Luid);
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = AdjustTokenPrivileges(tok, false, Some(&tp), 0, None, None);
            let _ = CloseHandle(tok);
        }
        let _ = ExitWindowsEx(how, SHTDN_REASON_FLAG_PLANNED);
    }
}
fn open(what: &str, args: &str) {
    if what.starts_with("ms-settings:") {
        shell::open_settings(what); // o nosso Ajustes do Sistema
        return;
    }
    shell::abrir(Some("open"), what, args, "", SW_SHOWNORMAL);
}
fn open_finder(args: &str) {
    if let Some(a) = apps::list().iter().find(|a| a.finder) {
        shell::abrir(Some("open"), &a.launch, args, "", SW_SHOWNORMAL);
    }
}
fn icone_pc() -> &'static str {
    if shell::setting("sobre_mac", "pc") == "macstudio" {
        "pack:macstudio"
    } else {
        "sym:pc"
    }
}
fn run(id: i32, app: Option<&mut App>) {
    if let Some(k) = KEY_CMDS.iter().find(|k| k.id == id) {
        // atalho de teclado para o app ativo
        unsafe {
            if !s().fg.0.is_null() {
                let _ = SetForegroundWindow(s().fg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        send_keys(k.keys);
        return;
    }
    if (1000..1100).contains(&id) {
        return;
    }
    let fg = s().fg;
    unsafe {
        match id {
            100 => sobre::show(),
            110 => crate::novidades::show(),
            101 => shell::open_settings(""),
            102 => open("ms-windows-store:", ""),
            103 => shell::open_force_quit(false),
            104 => {
                let _ = SetSuspendState(false, false, false);
            }
            // como no Mac: alerta com o ícone do computador, Cancelar | Reiniciar/Desligar
            105 => alertas::confirm(&tr("Tem certeza de que deseja reiniciar o computador agora?"), "", &tr("Reiniciar"), Box::new(|| shutdown(EWX_REBOOT)), icone_pc()),
            106 => alertas::confirm(&tr("Tem certeza de que deseja desligar o computador agora?"), "", &tr("Desligar"), Box::new(|| shutdown(EWX_POWEROFF)), icone_pc()),
            107 => bloqueio::lock(),
            108 => alertas::confirm(&tr("Tem certeza de que deseja encerrar todos os aplicativos e sair agora?"), "", &tr("Encerrar Sessão"), Box::new(|| {
                let _ = ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON(0));
            }), icone_pc()),
            109 => crate::quit("menu do logo"),
            200 => {
                // issue #548: o Sobre do Finder (e dos apps do WacOS) abria as Propriedades do Windows do .exe, uma
                // folha que ficava presa na tela. Agora é um aviso próprio com o ícone, o nome e a versão do WacOS
                let dir = shell::dir().to_lowercase();
                let proprio = app.as_ref().is_none_or(|a| a.finder || a.exe.is_empty() || a.exe.to_lowercase().starts_with(&dir));
                if proprio {
                    let nome = app.as_ref().map(|a| if a.finder { "Finder".to_string() } else { a.name.clone() }).unwrap_or_else(|| "Finder".into());
                    let exe = app.as_ref().filter(|a| !a.finder && !a.exe.is_empty()).map(|a| a.exe.clone()).unwrap_or_else(|| format!("{}\\{}", shell::dir(), comum::nomes::EXE_FINDER));
                    let v = crate::novidades::versao();
                    let texto = format!("{} {}\nWacOS", tr("Versão"), if v.is_empty() { "dev".to_string() } else { v });
                    crate::alertas::informar(&nome, &texto, &exe);
                } else if let Some(a) = &app {
                    shell::abrir(Some("properties"), &a.exe, "", "", SW_SHOWNORMAL);
                }
            }
            201 => {
                if let Some(a) = app {
                    apps::hide(a);
                }
                return;
            }
            202 => {
                let me = app.map(|a| a.id.clone());
                for a in apps::list().iter_mut() {
                    if Some(&a.id) != me.as_ref() {
                        apps::hide(a);
                    }
                }
                return;
            }
            203 => {
                for a in apps::list().iter() {
                    for w_ in &a.wins {
                        if w_.minimized {
                            let _ = ShowWindow(w_.hwnd, SW_SHOWNOACTIVATE);
                        }
                    }
                }
            }
            204 => {
                if let Some(a) = app {
                    apps::quit(a);
                }
                return;
            }
            1100 => open_finder("shell:Recent"),
            1101 => open_finder("shell:Personal"),
            1102 => open_finder("shell:Desktop"),
            1103 => open_finder("shell:Downloads"),
            1104 => open_finder("shell:Profile"),
            1105 => open_finder("shell:MyComputerFolder"),
            1106 => open_finder("shell:Common Programs"),
            1200 => {
                if !fg.0.is_null() {
                    let _ = ShowWindow(fg, SW_MINIMIZE);
                }
            }
            1201 => {
                if !fg.0.is_null() {
                    let _ = ShowWindow(fg, if IsZoomed(fg).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
            }
            1202 => {
                if let Some(a) = app {
                    apps::activate(a);
                }
                return;
            }
            _ => {}
        }
        if (3000..3100).contains(&id) {
            if let Some(a) = app {
                if let Some(w_) = a.wins.get((id - 3000) as usize) {
                    if IsIconic(w_.hwnd).as_bool() {
                        shell::restaurar(w_.hwnd);
                    }
                    let _ = SetForegroundWindow(w_.hwnd);
                }
            }
        }
    }
}
fn show_at(hit: i32, items: &[Item]) -> i32 {
    s().open = hit;
    s().open_bar = cur();
    render();
    let sc = ui::scale(cur());
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(cur(), &mut wr);
    }
    let h = bs().hits[hit as usize];
    let mut p = POINT { x: wr.left + (h.r.left * sc).round() as i32, y: wr.bottom };
    // Tahoe: o menu abre 1 pt abaixo da barra e 4 pt à esquerda do título
    if liquid::on() {
        p = POINT { x: wr.left + ((h.r.left + 6.0) * sc).round() as i32, y: wr.bottom + sc.round() as i32 };
    }
    if cur() == s().bar && embaixo() {
        // na linha do Dock os menus sobem, centrados no item
        p = POINT { x: wr.left + ((h.r.left + h.r.right) / 2.0 * sc).round() as i32, y: wr.top - (4.0 * sc).round() as i32 };
        ctxmenu::above_next();
    }
    unsafe {
        let _ = ShowWindow(s().owner, SW_SHOWNA); // escondida fora do menu: visível, recebia o foco ao minimizar a janela da frente (#199)
        let _ = SetForegroundWindow(s().owner); // o menu fecha se a janela dona não estiver na frente
    }
    let id = ctxmenu::show_items(s().owner, p, items);
    unsafe {
        let _ = ShowWindow(s().owner, SW_HIDE);
    }
    s().closed_hit = hit;
    s().closed_hit_at = unsafe { GetTickCount() };
    s().open = -1;
    render();
    if s().trocando {
        s().trocando = false;
    } else if !s().fg.0.is_null() && unsafe { IsWindow(s().fg).as_bool() } {
        unsafe {
            let _ = SetForegroundWindow(s().fg);
        }
    }
    id
}
fn click(p: Ponto, right: bool) {
    let achado = bs().hits.iter().position(|h| p.x >= h.r.left && p.x < h.r.right);
    // PR #552 (Enesuygurs): clicar na barra fecha os painéis abertos pelos outros botões (Som, Central de Controle,
    // Notificações): a barra não ativa, então eles não percebiam o clique. O botão do próprio painel continua alternando
    let tipo = achado.map(|i| bs().hits[i].kind);
    if tipo != Some(Kind::Sound) && som::is_open() {
        som::toggle(RECT::default());
    }
    if !(tipo == Some(Kind::Cc) && !right) && central::is_open() {
        central::toggle();
    }
    if !(tipo == Some(Kind::Clock) && !right) && notificacoes::is_open() {
        notificacoes::toggle();
    }
    let Some(hit) = achado else { return };
    let hit = hit as i32;
    if !right && hit == s().closed_hit && unsafe { GetTickCount() }.wrapping_sub(s().closed_hit_at) < 400 {
        s().closed_hit = -1; // clique no mesmo título: só fechou
        return;
    }
    s().closed_hit = -1;
    let h = bs().hits[hit as usize];
    let sc = ui::scale(cur());
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(cur(), &mut wr);
    }
    let spt = POINT { x: wr.left + ((h.r.left + h.r.right) / 2.0 * sc).round() as i32, y: wr.bottom };
    match h.kind {
        Kind::Logo => {
            let id = show_at(hit, &logo_menu());
            if (4000..4010).contains(&id) {
                if let Some(f) = recentes().get((id - 4000) as usize) {
                    open(f, "");
                }
            } else if id != 0 {
                run(id, active_app());
            }
        }
        Kind::App => {
            let items = app_menu(active_app().as_deref());
            let id = show_at(hit, &items);
            if id != 0 {
                run(id, active_app());
            }
        }
        Kind::Menu => unsafe {
            let hm = s().hmenu;
            if !hm.0.is_null() && IsMenu(hm).as_bool() {
                let sub = GetSubMenu(hm, h.index);
                if sub.0.is_null() {
                    return;
                }
                // a leitura vai para uma thread (issue #115); o resultado volta pela WM_BARMENU
                if LENDO_MENU.swap(true, Ordering::SeqCst) {
                    return; // já lendo outro menu
                }
                let (target, bar, top, sub_, idx) = (s().fg.0 as isize, cur().0 as isize, hm.0 as isize, sub.0 as isize, h.index);
                std::thread::spawn(move || {
                    let (target, sub) = (HWND(target as *mut _), HMENU(sub_ as *mut _));
                    let mut r = 0usize;
                    SendMessageTimeoutW(target, WM_INITMENU, WPARAM(top as usize), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&mut r));
                    SendMessageTimeoutW(target, WM_INITMENUPOPUP, WPARAM(sub_ as usize), LPARAM(idx as isize), SMTO_ABORTIFHUNG, 200, Some(&mut r));
                    ITENS_DO_APP.lock().unwrap_or_else(|e| e.into_inner()).clear(); // um menu aberto por vez
                    let items = if IsMenu(sub).as_bool() { from_hmenu(sub, 0, target, GetTickCount().wrapping_add(3000)) } else { Vec::new() };
                    let lido = Box::into_raw(Box::new(MenuLido { items, hit, target: target.0 as isize }));
                    if PostMessageW(HWND(bar as *mut _), WM_BARMENU, WPARAM(0), LPARAM(lido as isize)).is_err() {
                        drop(Box::from_raw(lido)); // a barra já morreu
                        LENDO_MENU.store(false, Ordering::SeqCst);
                    }
                });
            } else {
                let t = s().titles.get(h.index as usize).cloned().unwrap_or_default();
                let items = generic_menu(&t, active_app().as_deref());
                let id = show_at(hit, &items);
                if id != 0 {
                    run(id, active_app());
                }
            }
        },
        Kind::Tray => tray::click(h.index as usize, if right { WM_RBUTTONUP } else { WM_LBUTTONUP }, spt),
        Kind::Cc | Kind::More if h.kind == Kind::More || right => {
            // lista dos ícones guardados: abrir, menu do app, mostrar na barra (botão direito da Central também)
            let icons = tray::icons();
            let mut items = Vec::new();
            // PR #517 (Enesuygurs): os ícones já desenhados na barra vão para um submenu "Barra de Menus", para não
            // aparecerem duas vezes na lista (a » mostra primeiro os que não couberam)
            let na_barra: Vec<i32> = bs().hits.iter().filter(|x| x.kind == Kind::Tray).map(|x| x.index).collect();
            let mut da_barra = Vec::new();
            for (i, t) in icons.iter().enumerate() {
                if t.hidden || t.icon.0.is_null() || tray::is_privacy(t) {
                    continue;
                }
                let mut name = tray_key(t);
                if name.is_empty() {
                    name = tr("(sem nome)");
                }
                let mut item = it(&name, 0);
                // o ícone do app na linha; os de uma cor só saem na cor do texto do menu
                item.img = 32;
                item.img_px = crate::barraicones::resolve(t, 32, ui::dark() && !liquid::leopard(), true);
                let i = i as i32;
                // PR #358: também o ícone estilizado, um ícone próprio e voltar ao padrão
                let (embutido, estilizado, restaurar) = crate::barraicones::menu_flags(t);
                item.sub = vec![it(&tr("Abrir"), 1000 + i * 8), it(&tr("Menu do App"), 1001 + i * 8), sep(), it(&tr("Mostrar na barra de menus"), 1002 + i * 8).checked(is_shown(t)), sep()];
                if embutido {
                    item.sub.push(it(&tr("Usar Ícone Estilizado"), 1003 + i * 8).checked(estilizado));
                }
                item.sub.push(it(&tr("Alterar Ícone…"), 1004 + i * 8));
                item.sub.push(it(&tr("Restaurar Ícone Padrão"), 1005 + i * 8).disabled(!restaurar));
                // issue #447: fechar o app de segundo plano direto daqui (antes só pelo "Menu do App", achando o Sair dele)
                item.sub.push(sep());
                item.sub.push(it(&tr("Encerrar"), 1006 + i * 8));
                item.sub.push(it(&tr("Forçar Encerramento"), 1007 + i * 8));
                if na_barra.contains(&i) {
                    da_barra.push(item);
                } else {
                    items.push(item);
                }
            }
            if !da_barra.is_empty() {
                if !items.is_empty() {
                    items.push(sep());
                }
                let mut barra = it(&tr("Barra de Menus"), 0);
                barra.sub = da_barra;
                items.push(barra);
            }
            let id = show_at(hit, &items);
            if id >= 1000 {
                let (i, op) = (((id - 1000) / 8) as usize, (id - 1000) % 8);
                if let Some(t) = tray::icons().get(i).cloned() {
                    match op {
                        2 => set_shown(&t, !is_shown(&t)),
                        3 => crate::barraicones::toggle_stylized(&t),
                        4 => {
                            let mut name = tray_key(&t);
                            if name.is_empty() {
                                name = tr("(sem nome)");
                            }
                            crate::barraicones::choose(&name, &crate::barraicones::file_key(&t));
                        }
                        5 => crate::barraicones::restore(&t),
                        6 => encerra_bandeja(&t, false),
                        7 => encerra_bandeja(&t, true),
                        _ => tray::click(i, if op == 1 { WM_RBUTTONUP } else { WM_LBUTTONUP }, spt),
                    }
                }
            }
        }
        Kind::Cc => central::toggle(),
        Kind::Spot => spotlight::toggle(),
        Kind::Siri => siri::abrir(false),
        Kind::Stats => shell::open_monitor(), // issue #44
        Kind::Net => {
            let st = s().st.clone();
            let ssid = if st.ssid.is_empty() { tr("Conectado") } else { st.ssid };
            // o ícone aparece também sem conexão nenhuma: aí o menu diz que o Wi-Fi não está conectado (PR #458)
            let t = if st.wifi_on { format!("Wi-Fi: {ssid}") } else if st.wired { "Ethernet".into() } else { tr("Wi-Fi: Não conectado") };
            if show_at(hit, &[it(&t, 0).disabled(true), sep(), it(&tr("Ajustes de Rede…"), 1)]) != 0 {
                open("ms-settings:network", "");
            }
        }
        Kind::Sound => {
            let ir = RECT { left: wr.left + (h.r.left * sc).round() as i32, top: wr.top, right: wr.left + (h.r.right * sc).round() as i32, bottom: wr.bottom };
            som::toggle(ir);
        }
        Kind::Bt => {
            // PR #178: os dispositivos com bateria, para escolher quais aparecem na barra
            central::refresh_bluetooth_batteries();
            let devices = central::bluetooth_batteries();
            let mut escolhidos = shell::setting("barra_baterias_bt", "");
            let mut items = vec![it(&tr("Bluetooth"), 0).disabled(true)];
            if !devices.is_empty() {
                items.push(sep());
                items.push(it(&tr("Mostrar na barra de menus"), 0).disabled(true));
                for (i, d) in devices.iter().enumerate() {
                    let chave = format!("|{}|", d.address);
                    items.push(it(&format!("{} {}%", d.name, d.battery), i as i32 + 3).checked(escolhidos.contains(&chave)));
                }
            }
            if !escolhidos.is_empty() {
                items.push(it(&tr("Limpar"), 2));
            }
            items.push(sep());
            items.push(it(&tr("Ajustes de Bluetooth…"), 1));
            let id = show_at(hit, &items);
            if id == 1 {
                shell::open_settings("bluetooth");
            } else if id == 2 {
                shell::set_setting("barra_baterias_bt", "");
            } else if id >= 3 && ((id - 3) as usize) < devices.len() {
                let chave = format!("|{}|", devices[(id - 3) as usize].address);
                if let Some(p) = escolhidos.find(&chave) {
                    escolhidos.replace_range(p..p + chave.len(), "");
                } else {
                    escolhidos.push_str(&chave);
                }
                shell::set_setting("barra_baterias_bt", &escolhidos);
            }
        }
        Kind::Batt => {
            let st = s().st.clone();
            let b = tr("Bateria: %d%%").replace("%d%%", &format!("{}%", st.pct));
            let fonte = tr(if st.charging { "Fonte de Energia: Carregador" } else { "Fonte de Energia: Bateria" });
            if show_at(hit, &[it(&b, 0).disabled(true), it(&fonte, 0).disabled(true), sep(), it(&tr("Ajustes de Bateria…"), 1)]) != 0 {
                shell::open_settings("energia");
            }
        }
        Kind::Input => unsafe {
            // as fontes de entrada instaladas; a escolhida vai para o app da frente
            let mut list = [HKL::default(); 32];
            let n = GetKeyboardLayoutList(Some(&mut list)) as usize;
            let mut items: Vec<Item> = (0..n).map(|i| it(&format!("{}   {}", input_badge(list[i].0 as isize), layout_name(list[i].0 as isize)), 100 + i as i32).checked(list[i].0 as isize == s().st.hkl)).collect();
            items.push(sep());
            items.push(it(&tr("Abrir Ajustes de Teclado…"), 1));
            let target = s().fg;
            let id = show_at(hit, &items);
            if id == 1 {
                shell::open_settings("teclado");
                return;
            }
            if id >= 100 && ((id - 100) as usize) < n && !target.0.is_null() {
                let _ = PostMessageW(target, WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(list[(id - 100) as usize].0 as isize));
            }
            refresh_status();
            render();
        },
        Kind::Letra => ilha::letra_toggle(), // #342: liga/desliga a letra (na ilha e aqui em cima)
        Kind::Clock => {
            if !right {
                notificacoes::toggle(); // clique: Central de Notificações; botão direito: data e ajustes
                return;
            }
            let full = unsafe {
                let st = GetLocalTime();
                let loc = wz(idioma::locale());
                let mut b = [0u16; 128];
                GetDateFormatEx(pc(&loc), DATE_LONGDATE, Some(&st), PCWSTR::null(), Some(&mut b), None);
                from_w(&b)
            };
            if show_at(hit, &[it(&full, 0).disabled(true), sep(), it(&tr("Ajustes de Data e Hora…"), 1)]) != 0 {
                open("ms-settings:dateandtime", "");
            }
        }
        Kind::More => {}
    }
}
/// desenha todas as barras (a principal por último)
/// PR #358: o ícone da bandeja sendo arrastado com Ctrl (índice, barra); -1 = nenhum
static DRAG: Global<(i32, isize)> = Global::new((-1, 0));
pub fn render_all() {
    let keep = s().cur;
    for b in s().extras.clone() {
        if unsafe { IsWindowVisible(b).as_bool() } {
            s().cur = b;
            render();
        }
    }
    s().cur = HWND::default();
    render();
    s().cur = keep;
}
/// redesenha só quando algo visível mudou
fn render_if_changed() {
    let st = &s().st;
    let mut sig = format!("{}|{}|{}|{}", s().app_name, clock_text(), ui::dark() as i32, s().titles.join(""));
    sig += &format!("|{}{}{}{}{}{}{}{}|{}|{}|{}|{}", st.wlan as i32, st.wifi_on as i32, st.wired as i32, st.batt as i32, st.charging as i32, st.bt as i32, st.sound as i32, st.muted as i32, st.pct, (st.vol * 3.0).round(), st.hkl, st.phones as i32);
    for t in tray::icons() {
        sig += &format!("|{}{}{}", t.icon.0 as isize, t.hidden as i32, is_shown(&t) as i32);
    }
    sig += &format!("|{}|{}", crate::barraicones::assinatura(), DRAG.get().0);
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(s().bar, &mut rc);
    }
    sig += &format!("{}x{}", rc.right, rc.bottom);
    for b in &s().extras {
        unsafe {
            let _ = GetClientRect(*b, &mut rc);
            sig += &format!("|{}x{}", rc.right, IsWindowVisible(*b).as_bool() as i32);
        }
    }
    sig += &format!("|{}-{}", s().vao_e, s().vao_d);
    if sig == s().last_sig {
        return;
    }
    s().last_sig = sig;
    render_all();
}
const WM_BARDISPLAYS: u32 = WM_APP + 41;
/// estado da leitura assíncrona do menu do app (issue #115): um clique por vez; o resultado volta pela WM_BARMENU.
/// Enquanto uma leitura está no ar, outro clique em título de menu é ignorado (a barra e o Dock seguem respondendo).
const WM_BARMENU: u32 = WM_APP + 46; // lParam: Box<MenuLido>
struct MenuLido {
    items: Vec<Item>,
    hit: i32,
    target: isize,
}
static LENDO_MENU: AtomicBool = AtomicBool::new(false);
/// a barra principal no lugar dela: o topo do monitor, ou (barra_embaixo, issue #29) o meio da linha do Dock, com um
/// buraco na janela onde o Dock está
fn assenta() {
    if s().bar.0.is_null() {
        return;
    }
    static ERA: Global<(bool, RECT)> = Global::new((false, RECT { left: 0, top: 0, right: 0, bottom: 0 }));
    let baixo = embaixo();
    unsafe {
        let hm = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(hm, &mut mi).as_bool() {
            return;
        }
        let mut q = mi.rcMonitor;
        let alt = height_on(hm);
        if baixo {
            q.top = q.bottom - reserved_bottom(hm) / 2 - alt / 2;
        }
        q.bottom = q.top + alt;
        let era = ERA.get();
        let mudou = baixo != era.0;
        let moveu = baixo && q != era.1;
        let (mut e, mut d) = (0, 0);
        if baixo {
            // com o ponteiro em cima, o Dock está ampliado: o vão fica como estava
            if let Some(v) = crate::dock::vidro() {
                if v.bottom > q.top && v.top < q.bottom {
                    e = (v.left - q.left).max(0);
                    d = (q.right - q.left).min(v.right - q.left);
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    if !mudou && !moveu && s().vao_d > s().vao_e && PtInRect(&v, p).as_bool() {
                        e = s().vao_e;
                        d = s().vao_d;
                    }
                }
            }
        }
        if !mudou && !moveu && e == s().vao_e && d == s().vao_d {
            return;
        }
        *era = (baixo, q);
        s().vao_e = e;
        s().vao_d = d;
        let _ = SetWindowPos(s().bar, HWND_TOPMOST, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOACTIVATE);
        let mut rg = HRGN::default();
        if d > e {
            rg = CreateRectRgn(0, 0, q.right - q.left, q.bottom - q.top);
            let furo = CreateRectRgn(e, 0, d, q.bottom - q.top);
            CombineRgn(rg, rg, furo, RGN_DIFF);
            let _ = DeleteObject(furo);
        }
        SetWindowRgn(s().bar, rg, true); // a janela fica dona da região
        if mudou {
            bar_glass(s().bar);
            log!("barra de menus: {}", if baixo { "embaixo, na linha do Dock" } else { "em cima" });
            displays();
            return;
        }
        render_all();
        if moveu {
            crate::apply_work_area();
        }
    }
}
// ---- barra de vidro (barra_vidro=1, só no Liquid Glass): uma janela logo atrás de cada barra com o vidro do backdrop
fn glass_bar_on() -> bool {
    backdrop::liquid() && !liquid::leopard() && shell::setting("barra_vidro", "0") == "1"
}
unsafe extern "system" fn vidro_proc(h: HWND, m: u32, w_: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w_, l),
    }
}
fn sync_vidro(bar: HWND) {
    let key = bar.0 as isize;
    let v = s().vidro.get(&key).copied();
    unsafe {
        if !glass_bar_on() || !IsWindow(bar).as_bool() || !IsWindowVisible(bar).as_bool() {
            if let Some(v) = v {
                if !v.0.is_null() && IsWindowVisible(v).as_bool() {
                    let _ = ShowWindow(v, SW_HIDE);
                }
            }
            s().vidro_ult.remove(&key);
            return;
        }
        let v = match v {
            Some(v) if v.0.is_null() => return, // já falhou nesta barra
            Some(v) => v,
            None => {
                static REG: AtomicBool = AtomicBool::new(false);
                if !REG.swap(true, Ordering::Relaxed) {
                    let c = WNDCLASSW { lpfnWndProc: Some(vidro_proc), hInstance: shell::inst(), lpszClassName: w!("ShellBarraVidro"), ..Default::default() };
                    RegisterClassW(&c);
                }
                let v = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP, w!("ShellBarraVidro"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, shell::inst(), None).unwrap_or_default();
                if v.0.is_null() || !backdrop::attach(v) {
                    if !v.0.is_null() {
                        let _ = DestroyWindow(v);
                    }
                    s().vidro.insert(key, HWND::default());
                    log!("barra de menus: vidro indisponível");
                    return;
                }
                apps::ours().push(v);
                s().vidro.insert(key, v);
                v
            }
        };
        let mut r = RECT::default();
        let _ = GetWindowRect(bar, &mut r);
        let (w_, h) = (r.right - r.left, r.bottom - r.top);
        if w_ <= 0 || h <= 0 {
            let _ = ShowWindow(v, SW_HIDE);
            s().vidro_ult.remove(&key);
            return;
        }
        // tinta pela cor do texto: letras pretas -> vidro claro; brancas -> vidro escuro
        let white = wallpaper_top_dark(ui::dark());
        let same = s().vidro_ult.get(&key).is_some_and(|u| u.0 == r && u.1 == white) && IsWindowVisible(v).as_bool();
        if !same || GetWindow(bar, GW_HWNDNEXT).unwrap_or_default() != v {
            let _ = SetWindowPos(v, bar, r.left, r.top, w_, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if same {
            return;
        }
        let tint = if white { col(0.12, 0.12, 0.13, 0.26) } else { col(0.98, 0.98, 0.99, 0.34) };
        backdrop::set(v, w_ as f32, h as f32, 0.0, tint);
        s().vidro_ult.insert(key, (r, white, true));
    }
}
fn drop_vidro(bar: HWND) {
    if let Some(v) = s().vidro.remove(&(bar.0 as isize)) {
        if !v.0.is_null() {
            backdrop::detach(v);
            unsafe {
                let _ = DestroyWindow(v);
            }
        }
    }
    s().vidro_ult.remove(&(bar.0 as isize));
}
fn lp_dip(h: HWND, l: LPARAM) -> Ponto {
    let sc = ui::scale(h);
    pt(get_x_lparam(l) as f32 / sc, get_y_lparam(l) as f32 / sc)
}
unsafe extern "system" fn bar_proc(h: HWND, m: u32, w_: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            let keep = s().cur;
            s().cur = h;
            render();
            s().cur = keep;
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONUP => {
            let keep = s().cur;
            s().cur = h; // os menus abrem embaixo da barra clicada (no monitor dela)
            let p = lp_dip(h, l);
            if m == WM_LBUTTONDOWN && GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 {
                // PR #358: Ctrl + arrastar muda a ordem dos ícones da bandeja
                let hits = s().state.get(&(h.0 as isize)).map(|b| b.hits.clone()).unwrap_or_default();
                if let Some(t) = hits.iter().find(|t| t.kind == Kind::Tray && p.x >= t.r.left && p.x < t.r.right && p.y >= t.r.top && p.y < t.r.bottom) {
                    *DRAG.get() = (t.index, h.0 as isize);
                    SetCapture(h);
                    render_all();
                    s().cur = keep;
                    return LRESULT(0);
                }
            }
            click(p, m == WM_RBUTTONUP);
            s().cur = keep;
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED if DRAG.get().0 >= 0 => {
            if m == WM_LBUTTONUP && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            *DRAG.get() = (-1, 0);
            render_all();
            return LRESULT(0);
        }
        WM_MOUSEMOVE if DRAG.get().0 >= 0 && DRAG.get().1 == h.0 as isize => {
            let px_ = lp_dip(h, l).x;
            let drag = DRAG.get().0;
            let hits = s().state.get(&(h.0 as isize)).map(|b| b.hits.clone()).unwrap_or_default();
            let alvo = hits.iter().find(|t| t.kind == Kind::Tray && t.index != drag && px_ >= t.r.left && px_ < t.r.right).map(|t| t.index);
            if let Some(alvo) = alvo {
                let icons = tray::icons();
                let orig = crate::barraicones::ordered_visible(&icons);
                let (Some(pd), Some(pa)) = (orig.iter().position(|&x| x as i32 == drag), orig.iter().position(|&x| x as i32 == alvo)) else { return LRESULT(0) };
                let mut v = orig.clone();
                let val = v.remove(pd);
                let pa2 = v.iter().position(|&x| x as i32 == alvo).unwrap_or(0);
                // a barra desenha da direita para a esquerda: a posição na lista segue a direção do arrasto
                v.insert(if pd < pa { pa2 + 1 } else { pa2 }, val);
                crate::barraicones::save_order(&v.iter().map(|&k| crate::barraicones::file_key(&icons[k])).collect::<Vec<_>>());
                render_all();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            // issue #58: com um menu da barra aberto, passar o ponteiro por outro título abre o menu dele, como no Mac
            let open = s().open;
            if open < 0 || h != s().open_bar || !ctxmenu::is_open() {
                return LRESULT(0);
            }
            let hits = s().state.get(&(h.0 as isize)).map(|b| b.hits.clone()).unwrap_or_default();
            let Some(ho) = hits.get(open as usize) else { return LRESULT(0) };
            let menu_k = |k: Kind| matches!(k, Kind::Logo | Kind::App | Kind::Menu);
            if !menu_k(ho.kind) {
                return LRESULT(0);
            }
            let p = lp_dip(h, l);
            let sc = ui::scale(h);
            for (i, t) in hits.iter().enumerate() {
                if i as i32 == open || !menu_k(t.kind) || p.x < t.r.left || p.x >= t.r.right || p.y < t.r.top || p.y >= t.r.bottom {
                    continue;
                }
                s().trocando = true;
                ctxmenu::close();
                let (cx, cy) = (((t.r.left + t.r.right) / 2.0 * sc).round() as i32, ((t.r.top + t.r.bottom) / 2.0 * sc).round() as i32);
                let _ = PostMessageW(h, WM_LBUTTONDOWN, WPARAM(1), makelparam(cx, cy));
                break;
            }
            return LRESULT(0);
        }
        WM_BARDISPLAYS => {
            displays();
            return LRESULT(0);
        }
        WM_BARMENU => {
            // menu do app lido pela thread auxiliar (issue #115)
            let r = Box::from_raw(l.0 as *mut MenuLido);
            LENDO_MENU.store(false, Ordering::SeqCst);
            let target = HWND(r.target as *mut _);
            if r.items.is_empty() || !IsWindow(target).as_bool() {
                return LRESULT(0);
            }
            if r.hit < 0 || r.hit as usize >= bs().hits.len() || bs().hits[r.hit as usize].kind != Kind::Menu {
                return LRESULT(0); // a barra mudou durante a leitura
            }
            let id = show_at(r.hit, &r.items);
            if id != 0 {
                manda_comando(target, id);
            }
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            if w_.0 == 2 {
                tique_ocultar();
                return LRESULT(0);
            }
            if desligada() {
                // issue #179 (PR #187): some a barra (e as dos outros monitores) mesmo depois de ligar a opção
                DESLIGOU_BARRA.store(true, Ordering::Relaxed);
                for b in todas() {
                    if IsWindowVisible(b).as_bool() {
                        let _ = ShowWindow(b, SW_HIDE);
                    }
                }
                crate::apply_work_area();
                return LRESULT(0);
            }
            barra_volta();
            // issue #489: monitor ligado depois do Shell (dock, cabo, a tela acordando no login) ou o aviso do Windows
            // perdido: o segundo monitor ficava sem barra; confere a cada segundo
            static REFEZ_AT: AtomicI32 = AtomicI32::new(0);
            let agora = GetTickCount() as i32;
            if agora.wrapping_sub(REFEZ_AT.load(Ordering::Relaxed)) > 10000 && monitores_mudaram() {
                REFEZ_AT.store(agora, Ordering::Relaxed); // no máximo a cada 10 s (se um monitor nunca bater, não refaz sem parar)
                log!("barra de menus: os monitores mudaram sem aviso; refazendo");
                displays();
            }
            refresh_status();
            assenta();
            update();
            sync_vidro(s().bar);
            for b in s().extras.clone() {
                sync_vidro(b);
            }
            if shell::setting("relogio_segundos", "0") == "1" {
                // com segundos: o tique cai logo depois da virada do segundo
                let agora = GetLocalTime();
                SetTimer(h, 1, 1000 - agora.wMilliseconds as u32 + 15, None);
            }
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGED => sync_vidro(h),
        WM_DESTROY => drop_vidro(h),
        WM_BARSTATUS => {
            pega_status();
            update();
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            if l.0 != 0 && PCWSTR(l.0 as *const u16).to_string().unwrap_or_default().eq_ignore_ascii_case("ImmersiveColorSet") {
                apply_theme();
                crate::dock::apply_theme();
            }
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            // todas as barras recebem o aviso: só a principal refaz (depois, fora deste WndProc)
            let _ = PostMessageW(s().bar, WM_BARDISPLAYS, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, w_, l)
}
pub fn hwnd() -> HWND {
    s().bar
}
/// volume/mudo (ou, com device, a saída padrão) mudou, ou o menu Som abriu/fechou: redesenha
pub fn sound_changed(device: bool) {
    if s().bar.0.is_null() {
        return;
    }
    if device {
        AUDIO_STALE.store(true, Ordering::Relaxed);
    }
    refresh_status();
    if s().open < 0 {
        render_all();
    }
}
/// onde está o ícone de som (tela); None se não está na barra
pub fn sound_icon() -> Option<RECT> {
    if s().bar.0.is_null() || !unsafe { IsWindowVisible(cur()).as_bool() } {
        return None;
    }
    let h = bs().hits.iter().find(|h| h.kind == Kind::Sound)?;
    let sc = ui::scale(cur());
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(cur(), &mut wr);
    }
    Some(RECT { left: wr.left + (h.r.left * sc).round() as i32, top: wr.top, right: wr.left + (h.r.right * sc).round() as i32, bottom: wr.bottom })
}
pub fn apply_theme() {
    if s().bar.0.is_null() {
        return;
    }
    static LAST_PT: Global<f32> = Global::new(0.0);
    let lp = LAST_PT.get();
    if *lp != 0.0 && *lp != bar_pt() {
        displays(); // tema trocado: a barra muda de altura
    }
    *lp = bar_pt();
    bar_glass(s().bar);
    unsafe {
        let _ = InvalidateRect(s().bar, None, false);
        for b in s().extras.clone() {
            bar_glass(b);
            let _ = InvalidateRect(b, None, false);
        }
    }
}
// ---- tela cheia e ocultar automaticamente
fn ocultar() -> bool {
    shell::setting("barra_ocultar", "0") == "1" && !embaixo()
}
/// barra de menus desligada (barra_desligada=1, PR #187 / issue #179): nunca aparece e não reserva o topo
fn desligada() -> bool {
    shell::setting("barra_desligada", "0") == "1"
}
/// a barra foi escondida pelo barra_desligada (barra_volta só devolve nesse caso)
static DESLIGOU_BARRA: AtomicBool = AtomicBool::new(false);
/// opção desligada de novo: a barra volta. Só quando foi ela que escondeu (a barra também some por outros motivos, como
/// a tela cheia e o ocultar automático, e esses cuidam da volta)
fn barra_volta() {
    if !DESLIGOU_BARRA.swap(false, Ordering::Relaxed) {
        return;
    }
    unsafe {
        if IsWindowVisible(s().bar).as_bool() || s().fs_on || ocultar() {
            crate::apply_work_area();
            return;
        }
        for b in todas() {
            let _ = ShowWindow(b, SW_SHOWNOACTIVATE);
        }
    }
    crate::apply_work_area();
}
fn escondida(_b: HWND, hm: HMONITOR) -> bool {
    if desligada() {
        return true;
    }
    if s().fs_on && (s().fs_mon.0.is_null() || s().fs_mon == hm) {
        return !(s().fs_revela && s().revelada);
    }
    ocultar() && !s().revelada
}
fn todas() -> Vec<HWND> {
    let mut all = vec![s().bar];
    all.extend(s().extras.iter().copied());
    all
}
fn revela(on: bool) {
    if on == s().revelada {
        return;
    }
    s().revelada = on;
    let alheias = shell::alheias_no_topo();
    unsafe {
        for b in todas() {
            let hide = escondida(b, MonitorFromWindow(b, MONITOR_DEFAULTTONEAREST));
            if hide == !IsWindowVisible(b).as_bool() {
                continue;
            }
            let _ = ShowWindow(b, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE });
            if !hide {
                let _ = SetWindowPos(b, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
    shell::devolve_alheias(&alheias);
}
/// ponteiro no topo de um monitor com barra por ~120 ms: mostra; fora dela por ~400 ms: esconde
fn tique_ocultar() {
    static T: Global<(u32, u32)> = Global::new((0, 0));
    if desligada() {
        return;
    }
    if !ocultar() && !(s().fs_on && s().fs_revela) {
        revela(true);
        unsafe {
            let _ = KillTimer(s().bar, 2);
        }
        return;
    }
    unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() {
            return;
        }
        let hm = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(hm, &mut mi).as_bool() {
            return;
        }
        let tem_barra = mi.dwFlags & MONITORINFOF_PRIMARY != 0 || !s().extras.is_empty();
        let (no_topo, fora) = T.get();
        let agora = GetTickCount();
        let botao = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0;
        if !s().revelada {
            let topo = tem_barra && p.y <= mi.rcMonitor.top + 1 && !botao && !(s().fs_on && !s().fs_revela && (s().fs_mon.0.is_null() || s().fs_mon == hm));
            if !topo {
                *no_topo = 0;
                return;
            }
            if *no_topo == 0 {
                *no_topo = agora;
            }
            if agora.wrapping_sub(*no_topo) >= 120 {
                *no_topo = 0;
                *fora = 0;
                revela(true);
            }
            return;
        }
        let perto = p.y <= mi.rcMonitor.top + height_on(hm) + 12 || s().open >= 0 || ctxmenu::is_open();
        if perto {
            *fora = 0;
            return;
        }
        if *fora == 0 {
            *fora = agora;
        }
        if agora.wrapping_sub(*fora) >= 400 {
            *fora = 0;
            revela(false);
        }
    }
}
/// app em tela cheia na frente: some (só no monitor dele; None = todos). issue #53: fora de jogos, aparece com o
/// ponteiro encostado no topo (barra_tela_cheia=1)
pub fn set_fullscreen(on: bool, mon: HMONITOR, janela: HWND) {
    if s().bar.0.is_null() {
        return;
    }
    let mut rev = false;
    unsafe {
        if on && !mon.0.is_null() && !bloqueio::active() && shell::setting("barra_tela_cheia", "1") == "1" {
            let d3d = SHQueryUserNotificationState().map(|q| q == QUNS_RUNNING_D3D_FULL_SCREEN).unwrap_or(false);
            // o app em tela cheia, mesmo com o foco em outro monitor (issue #126)
            let fg = if janela.0.is_null() { GetForegroundWindow() } else { janela };
            let cls = shell::class_name(fg);
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            let path = crate::apps::exe_of_pid(pid);
            rev = !d3d && !crate::jogos::classe_de_jogo(&cls) && !path.is_empty() && !crate::jogos::programa_de_jogo(&path);
        }
        if on && (!s().fs_on || s().fs_mon != mon || rev != s().fs_revela) {
            s().revelada = false; // entrou em tela cheia: começa escondida
        }
        if !on && s().fs_on && !ocultar() {
            s().revelada = true;
        }
        s().fs_on = on;
        s().fs_mon = mon;
        s().fs_revela = rev;
        if rev {
            SetTimer(s().bar, 2, 50, None);
        }
        let alheias = shell::alheias_no_topo(); // as "sempre por cima" de outros apps (issue #33) voltam por cima no fim
        for b in todas() {
            let hide = escondida(b, MonitorFromWindow(b, MONITOR_DEFAULTTONEAREST));
            if hide == !IsWindowVisible(b).as_bool() {
                continue;
            }
            let _ = ShowWindow(b, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE });
            if !hide {
                let _ = SetWindowPos(b, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        shell::devolve_alheias(&alheias);
    }
}
pub fn height() -> i32 {
    if !s().bar.0.is_null() {
        (bar_pt() * ui::scale(s().bar)).round() as i32
    } else {
        (bar_pt() * unsafe { GetDpiForSystem() } as f32 / 96.0).round() as i32
    }
}
/// px da barra naquele monitor
pub fn height_on(mon: HMONITOR) -> i32 {
    let (mut dx, mut dy) = (96u32, 96u32);
    unsafe {
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() {
            dx = GetDpiForSystem();
        }
    }
    (bar_pt() * dx as f32 / 96.0).round() as i32
}
fn all_monitors() -> bool {
    shell::setting("barra_todos_monitores", "1") != "0"
}
/// o que a barra ocupa no topo do monitor (0: secundário sem barra, ocultar, ou barra embaixo)
pub fn reserved_on(mon: HMONITOR) -> i32 {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let prim = unsafe { GetMonitorInfoW(mon, &mut mi).as_bool() } && mi.dwFlags & MONITORINFOF_PRIMARY != 0;
    if desligada() || embaixo() || ocultar() {
        return 0;
    }
    if prim {
        return height();
    }
    if all_monitors() {
        height_on(mon)
    } else {
        0
    }
}
/// barra_embaixo: a barra está na linha do Dock (Dock embaixo no monitor principal, fora do Leopard). Dock largo demais
/// (sem lugar dos lados): volta para cima até o Dock encolher (issue #29), com 30 pt de folga
pub fn embaixo() -> bool {
    if shell::setting("barra_embaixo", "0") != "1" || liquid::leopard() {
        return false;
    }
    if crate::dock::hwnd().0.is_null() || crate::dock::posicao() != 0 {
        return false;
    }
    unsafe {
        let prim = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        if crate::dock::monitor_handle() != prim {
            return false;
        }
        static CABIA: AtomicBool = AtomicBool::new(true);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        if let Some(v) = crate::dock::vidro_principal() {
            if !PtInRect(&v, p).as_bool() && GetMonitorInfoW(prim, &mut mi).as_bool() {
                let sc = GetDpiForWindow(crate::dock::hwnd()) as f32 / 96.0;
                let (esq, dir) = ((v.left - mi.rcMonitor.left) as f32 / sc, (mi.rcMonitor.right - v.right) as f32 / sc);
                let precisa = if CABIA.load(Ordering::Relaxed) { 150.0 } else { 180.0 };
                CABIA.store(esq >= precisa && dir >= precisa, Ordering::Relaxed);
            }
        }
        CABIA.load(Ordering::Relaxed)
    }
}
/// px que a linha do Dock ocupa embaixo com a barra nela (0 = barra em cima)
pub fn reserved_bottom(mon: HMONITOR) -> i32 {
    if !embaixo() || mon != unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) } {
        return 0;
    }
    crate::dock::reserved_height_principal().max(height_on(mon)) // com o Dock oculto sobra a altura da barra
}
/// px da barra no topo do monitor principal (0 com ela embaixo): de onde descem os painéis
pub fn top_inset() -> i32 {
    if embaixo() {
        0
    } else {
        height()
    }
}
/// quantas barras dos outros monitores faltam ou sobram (só a contagem: a posição é do WM_DISPLAYCHANGE; comparar a
/// posição refazia as barras a cada 10 s se uma nunca batesse, e cada refazer as punha por cima de tudo: #536)
fn monitores_mudaram() -> bool {
    let n = unsafe { GetSystemMetrics(SM_CMONITORS) }.max(1) as usize;
    let quer = if all_monitors() && !embaixo() { n - 1 } else { 0 };
    s().extras.len() != quer
}
/// uma barra em cada monitor (como no Mac)
pub fn displays() {
    if s().bar.0.is_null() {
        return;
    }
    unsafe {
        let mut mons: Vec<(HMONITOR, RECT, bool)> = Vec::new();
        unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
            let v = &mut *(l.0 as *mut Vec<(HMONITOR, RECT, bool)>);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(hm, &mut mi).as_bool() {
                v.push((hm, mi.rcMonitor, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
            TRUE
        }
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut mons as *mut _ as isize));
        let prim = mons.iter().find(|m| m.2).map(|m| (m.0, m.1)).unwrap_or_else(|| {
            let hm = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(hm, &mut mi);
            (hm, mi.rcMonitor)
        });
        let mut others: Vec<(HMONITOR, RECT)> = mons.iter().filter(|m| !m.2).map(|m| (m.0, m.1)).collect();
        let baixo = embaixo();
        if !all_monitors() || baixo {
            others.clear();
        }
        assenta();
        if !baixo {
            let alheias = shell::alheias_no_topo();
            let _ = SetWindowPos(s().bar, HWND_TOPMOST, prim.1.left, prim.1.top, prim.1.right - prim.1.left, height_on(prim.0), SWP_NOACTIVATE);
            shell::devolve_alheias(&alheias);
        }
        // sobrando (monitor desligado): fecha
        while s().extras.len() > others.len() {
            let b = s().extras.pop().unwrap();
            apps::ours().retain(|x| *x != b);
            if s().cur == b {
                s().cur = HWND::default();
            }
            if s().open_bar == b {
                s().open_bar = HWND::default();
            }
            let _ = DestroyWindow(b);
            s().state.remove(&(b.0 as isize));
        }
        // faltando (monitor novo): cria
        while s().extras.len() < others.len() {
            let Ok(b) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("ShellBarraDeMenus"), w!("Barra de menus"), WS_POPUP, 0, 0, 100, 20, None, None, shell::inst(), None) else { break };
            s().extras.push(b);
            apps::ours().push(b);
            s().state.entry(b.0 as isize).or_default().s.hwnd = b;
            let corner = 1u32;
            let _ = DwmSetWindowAttribute(b, DWMWINDOWATTRIBUTE(33), &corner as *const _ as *const c_void, 4);
            bar_glass(b);
        }
        for (i, b) in s().extras.clone().iter().enumerate() {
            let r = others[i].1;
            let hide = escondida(*b, others[i].0);
            let _ = SetWindowPos(*b, HWND_TOPMOST, r.left, r.top, r.right - r.left, height_on(others[i].0), SWP_NOACTIVATE | if hide { SWP_HIDEWINDOW } else { SWP_SHOWWINDOW });
        }
        if ocultar() {
            s().revelada = false;
            for b in todas() {
                let _ = ShowWindow(b, SW_HIDE);
            }
            SetTimer(s().bar, 2, 50, None);
        } else {
            let _ = KillTimer(s().bar, 2);
            s().revelada = false;
            if !IsWindowVisible(s().bar).as_bool() && !escondida(s().bar, prim.0) {
                let _ = ShowWindow(s().bar, SW_SHOWNOACTIVATE);
            }
        }
        let lista: Vec<String> = mons.iter().map(|m| format!("{},{} {}x{}{}", m.1.left, m.1.top, m.1.right - m.1.left, m.1.bottom - m.1.top, if m.2 { " principal" } else { "" })).collect();
        log!("barra de menus: {} monitor(es) a mais ({}){}", s().extras.len(), lista.join("; "), if !all_monitors() { ", barra_todos_monitores=0" } else if baixo { ", barra embaixo" } else { "" });
    }
    render_all();
    crate::apply_work_area();
}
fn formats() {
    // o Mac desenha a barra com vibrância: as letras parecem mais cheias
    s().tf = Some(ui::fmt(13.5, DWRITE_FONT_WEIGHT_MEDIUM));
    s().tf_bold = Some(ui::fmt(13.5, DWRITE_FONT_WEIGHT_BOLD));
    s().tf_badge = Some(ui::format(10.0, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_CENTER)); // sem negrito (issue #8)
    s().tf_icon = Some(ui::format(14.0, DWRITE_FONT_WEIGHT_NORMAL, true, DWRITE_TEXT_ALIGNMENT_CENTER));
}
unsafe extern "system" fn def_proc(h: HWND, m: u32, w_: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w_, l)
}
pub fn create(hi: HINSTANCE) -> bool {
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(bar_proc), hInstance: hi, lpszClassName: w!("ShellBarraDeMenus"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let oc = WNDCLASSW { lpfnWndProc: Some(def_proc), hInstance: hi, lpszClassName: w!("ShellDonoDosMenus"), ..Default::default() };
        RegisterClassW(&oc);
        s().owner = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("ShellDonoDosMenus"), w!(""), WS_POPUP, -32000, -32000, 1, 1, None, None, hi, None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(s().owner, COLORREF(0), 0, LWA_ALPHA);
        let Ok(bar) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("ShellBarraDeMenus"), w!("Barra de menus"), WS_POPUP, 0, 0, GetSystemMetrics(SM_CXSCREEN), height(), None, None, hi, None) else { return false };
        s().bar = bar;
        apps::ours().push(bar);
        apps::ours().push(s().owner);
        bs().s.hwnd = bar;
        let corner = 1u32; // sem cantos arredondados
        let _ = DwmSetWindowAttribute(bar, DWMWINDOWATTRIBUTE(33), &corner as *const _ as *const c_void, 4);
        bar_glass(bar);
        formats();
        refresh_status();
        let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
        SetTimer(bar, 1, 1000, None);
    }
    update();
    displays(); // uma barra igual em cada um dos outros monitores
    true
}
/// app ativo mudou, relógio, ícones
pub fn update() {
    unsafe {
        // na foto a janela da frente é a mesa (o Finder ativo), sem olhar o PC
        let mut fg = if shell::foto() { HWND::default() } else { GetForegroundWindow() };
        if !fg.0.is_null() && !apps::is_shell_window(fg) {
            let root = GetAncestor(fg, GA_ROOTOWNER);
            if !root.0.is_null() {
                fg = root;
            }
            let cls = shell::class_name(fg);
            let desktop = crate::mesa::is_desk_class(&cls) || cls == "Shell_TrayWnd";
            if desktop {
                s().finder_active = true;
                s().fg = HWND::default();
            } else if fg != s().fg {
                s().fg = fg;
                s().finder_active = apps::of_window(fg).is_some_and(|a| a.finder);
            }
        }
        let a = active_app();
        s().app_name = match &a {
            Some(a) if a.finder => a.name.clone(),
            Some(a) => apps::nome_visivel(&a.name, if a.exe.is_empty() { &a.id } else { &a.exe }),
            None => "Finder".into(),
        };
        if !s().fg.0.is_null() && shell::class_name(s().fg) == "AjustesJanela" {
            s().app_name = idioma::tr_pick("Ajustes do Sistema", "System Settings");
        }
        let fg = s().fg;
        s().hmenu = if !fg.0.is_null() && !s().finder_active { GetMenu(fg) } else { HMENU::default() };
        if s().hmenu.0.is_null() && !fg.0.is_null() && !s().finder_active {
            s().hmenu = HMENU(GetPropW(fg, w!("MacJanelaMenu")).0); // tirada da janela pela MacJanela.dll
        }
        s().titles.clear();
        let hm = s().hmenu;
        // menu desenhado pelo próprio app (owner-draw, sem texto: Adobe Acrobat, issue #486): os títulos saíam todos "?";
        // fica o menu genérico e o do app continua na janela dele
        let mut sem_texto = false;
        if !hm.0.is_null() && IsMenu(hm).as_bool() {
            let n = GetMenuItemCount(hm);
            for k in 0..n.max(0) {
                let mut buf = [0u16; 128];
                GetMenuStringW(hm, k as u32, Some(&mut buf), MF_BYPOSITION);
                if buf[0] == 0 {
                    let mut mi = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, ..Default::default() };
                    if GetMenuItemInfoW(hm, k as u32, true, &mut mi).is_ok() && mi.fType.0 & MFT_OWNERDRAW.0 != 0 {
                        sem_texto = true;
                    }
                }
                let t = if buf[0] != 0 { clean(&from_w(&buf)).0 } else { "?".into() };
                s().titles.push(t);
            }
        }
        if hm.0.is_null() || !IsMenu(hm).as_bool() || sem_texto {
            s().hmenu = HMENU::default();
            s().titles = generic_titles(a.as_deref());
        }
    }
    if s().open < 0 && s().foto.is_none() {
        render_if_changed();
    }
}
/// modo foto: a barra do monitor principal desenhada no topo da tela da foto (w × h DIP)
pub fn foto(w_: f32) {
    formats();
    s().foto = Some((w_, bar_pt()));
    refresh_status();
    update();
    bs().s.foto_pos = (0.0, 0.0);
    render();
}
fn _uso(_: &Mutex<()>, _: HKEY) {}

/// "Encerrar" de um app da bandeja (issue #447): pede às janelas do processo dono do ícone para fechar (WM_CLOSE, como o
/// X); "Forçar Encerramento" termina o processo. O Explorador, o próprio Shell e os processos do sistema ficam de fora.
fn encerra_bandeja(t: &tray::TrayIcon, forcar: bool) {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(t.hwnd, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return;
        }
        let exe = crate::apps::exe_of_pid(pid).to_lowercase();
        let nome = exe.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        if nome.is_empty() || ["explorer.exe", "dwm.exe", "csrss.exe", "winlogon.exe", "svchost.exe", "sihost.exe", "taskhostw.exe"].contains(&nome.as_str()) || exe.contains("\\windows\\system32\\") {
            log!("bandeja: {nome} é do sistema; não é encerrado");
            return;
        }
        if !forcar {
            // as janelas de cima do processo (sem dono): cada uma recebe o pedido de fechar
            unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
                let mut p = 0u32;
                GetWindowThreadProcessId(h, Some(&mut p));
                if p == l.0 as u32 && GetWindow(h, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true) {
                    let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                TRUE
            }
            let _ = EnumWindows(Some(cb), LPARAM(pid as isize));
            log!("bandeja: pedido para fechar {nome} (pid {pid})");
            return;
        }
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
            log!("bandeja: {nome} encerrado (pid {pid})");
        }
    }
}
