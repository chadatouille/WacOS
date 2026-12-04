//! main.cpp (1ª parte): itens, utilidades, visões, ordem e grupos, e o layout (grade, lista, colunas, galeria,
//! barra lateral).
#![allow(dead_code)]

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use comum::windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use comum::windows::Win32::System::Time::*;
use comum::windows::Win32::UI::Shell::*;
use comum::*;

use crate::estado::*;
use crate::tags;

#[derive(Clone, Default)]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// o que aparece: atalhos sem ".lnk", como no Windows
    pub label: String,
    pub dir: bool,
    /// símbolo gravado na pasta (Mesa, Documentos...)
    pub emblem: u16,
    pub mtime: u64,
    pub size: u64,
    /// data de criação
    pub ctime: u64,
    /// etiquetas (bit n = cor n)
    pub tags: u32,
    /// Este Computador: disco de rede (vai para a seção "Locais Remotos")
    pub remote: bool,
    pub sel: bool,
    /// Lixeira: pasta de onde o item saiu
    pub origin: String,
}
impl Entry {
    /// muda se o arquivo mudar
    pub fn key(&self) -> String {
        format!("{}|{}", self.path, self.mtime)
    }
}
#[derive(Clone, Default)]
pub struct SideEntry {
    pub label: String,
    pub path: String,
    pub glyph: u16,
    pub header: bool,
    /// só para cabeçalhos
    pub collapsed: bool,
    /// item de uma seção recolhida
    pub hidden: bool,
    /// etiqueta: bolinha colorida (0xRRGGBB) no lugar do ícone
    pub tag_color: u32,
    /// etiqueta: índice da cor
    pub tag: i32,
    /// favorito: posição em favs (editável)
    pub fav: i32,
    /// PR #343: serviço de nuvem (0 nenhum, 1 OneDrive, 2 iCloud Drive, 3 Google Drive): o ícone da marca
    pub cloud: u8,
}

pub mod lay {
    pub const SIDEBAR_MIN: f32 = 120.0;
    pub const SIDEBAR_MAX: f32 = 360.0;
    pub const PATH_H: f32 = 26.0;
    pub const GRID_PAD: f32 = 20.0;
    pub const GRID_PAD_X: f32 = 15.5;
    pub const LABEL_H: f32 = 32.0;
    pub const SEARCH_W: f32 = 190.0;
    pub const BTN: f32 = 28.0;
    pub const ICON_MIN: f32 = 32.0;
    pub const ICON_MAX: f32 = 160.0;
    pub const SLIDER_W: f32 = 70.0;
}
/// Tahoe: o conteúdo rola por baixo da barra de ferramentas (desenhado numa cena)
pub static ITEMS_SCENE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn items_scene() -> bool {
    ITEMS_SCENE.load(std::sync::atomic::Ordering::Relaxed)
}
/// Tahoe (cena): a lista lateral rola até o alto do painel, por baixo dos botões (None: side_top)
pub static SIDE_CLIP_TOP: Global<Option<f32>> = Global::new(None);
pub mod col_lay {
    use std::sync::atomic::{AtomicU32, Ordering};
    /// largura das colunas: arrastando a divisória entre colunas (issue #60: não dava para mudar a largura); todas
    /// juntas, como o Option+arrastar do Mac. Guardada em opcoes.txt (larguraColuna).
    static COL_W_BITS: AtomicU32 = AtomicU32::new(0x4366_0000); // 230.0
    pub const COL_W_PADRAO: f32 = 230.0;
    pub const COL_MIN: f32 = 140.0;
    pub const COL_MAX: f32 = 600.0;
    pub fn col_w() -> f32 {
        f32::from_bits(COL_W_BITS.load(Ordering::Relaxed))
    }
    pub fn set_col_w(v: f32) {
        COL_W_BITS.store(v.clamp(COL_MIN, COL_MAX).to_bits(), Ordering::Relaxed);
    }
    pub const ROW_H: f32 = 24.0;
    pub const ICON: f32 = 16.0;
    pub const PREVIEW_W: f32 = 280.0;
}
pub mod gal_lay {
    pub const STRIP_H: f32 = 108.0;
    pub const THUMB: f32 = 64.0;
    pub const STEP: f32 = 78.0;
}
pub mod list_lay {
    pub const GROUP_H: f32 = 40.0;
    pub const SIZE_W: f32 = 90.0;
    pub const KIND_W: f32 = 160.0;
    pub const DATE_W: f32 = 190.0;
}
pub const VIEW_COMPUTER: i32 = tags::COUNT as i32;
pub const VIEW_TRASH: i32 = tags::COUNT as i32 + 1;
pub const VIEW_SMART: i32 = tags::COUNT as i32 + 2;
pub const SMART_NAMES: [&str; 6] = ["Hoje", "Ontem", "Semana Passada", "Todas as Imagens", "Todos os Filmes", "Todos os Documentos"];
pub const SCOPE_H: f32 = 30.0;
pub const TAB_H: f32 = 30.0;
pub const TRASH_BAR_H: f32 = 38.0;

pub fn icon() -> f32 {
    s().icon
}
pub fn cell_min_w() -> f32 {
    96f32.max(s().icon + 38.0)
}
pub fn cell_h() -> f32 {
    s().icon + 56.5
}
pub fn label_w() -> f32 {
    98f32.max(s().icon + 34.0)
}
pub fn virtual_name(v: i32) -> String {
    if (VIEW_SMART..VIEW_SMART + 6).contains(&v) {
        return tr(SMART_NAMES[(v - VIEW_SMART) as usize]);
    }
    if v == VIEW_COMPUTER {
        tr("Este Computador")
    } else if v == VIEW_TRASH {
        tr("Lixeira")
    } else {
        tr(tags::NAMES[v as usize])
    }
}
pub fn same_path(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}
pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}
pub fn parent(p: &str) -> String {
    if p.chars().count() <= 3 {
        return String::new();
    }
    match p.rfind('\\') {
        None => String::new(),
        Some(k) => {
            let mut r = p[..k].to_string();
            if r.chars().count() == 2 {
                r.push('\\');
            }
            r
        }
    }
}
pub fn file_name(p: &str) -> String {
    p.rsplit('\\').next().unwrap_or(p).to_string()
}
pub fn sh_display_name(path: &str) -> String {
    let mut sfi = SHFILEINFOW::default();
    let pw = wz(path);
    unsafe {
        if SHGetFileInfoW(pc(&pw), Default::default(), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_DISPLAYNAME) != 0 {
            return from_w(&sfi.szDisplayName);
        }
    }
    path.to_string()
}
pub fn display_name(path: &str) -> String {
    if path.chars().count() <= 3 {
        return sh_display_name(path); // raiz de disco: "Disco Local (C:)"
    }
    if let Some(e) = s().side.iter().find(|e| !e.header && same_path(&e.path, path)) {
        return e.label.clone();
    }
    file_name(path)
}
pub fn current_title() -> String {
    if s().searching {
        return format!("{}{}\u{201D}", tr("Buscando \u{201C}"), s().search.string());
    }
    if s().tag_view >= 0 {
        virtual_name(s().tag_view)
    } else {
        display_name(&s().folder)
    }
}
/// Na visão de etiqueta os itens podem estar em pastas diferentes; ações do Windows pedem uma pasta só.
pub fn same_folder_as(paths: &[String]) -> Vec<String> {
    let Some(p0) = paths.first() else { return Vec::new() };
    let par = parent(p0);
    paths.iter().filter(|p| same_path(&parent(p), &par)).cloned().collect()
}
pub fn is_dark_mode() -> bool {
    if crate::leopard_theme() {
        return false; // Leopard: o 10.5 não tinha modo escuro
    }
    if let Some(d) = crate::foto_escuro() {
        return d;
    }
    comum::app2d::dark()
}
pub fn flash(t: &str) {
    s().flash = t.into();
    s().flash_at = unsafe { comum::windows::Win32::System::SystemInformation::GetTickCount() };
    crate::invalidate();
}
pub fn inr(r: &RectF, p: Ponto) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
pub fn now_ft() -> u64 {
    let f = unsafe { GetSystemTimeAsFileTime() };
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

// ---- visões, ordem e grupos
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum View {
    #[default]
    Icons,
    List,
    Columns,
    Gallery,
}
#[derive(Clone, Copy, PartialEq, Default)]
pub enum SortCol {
    #[default]
    Name,
    Size,
    Kind,
    Date,
    Created,
    /// só em "Este Computador": as unidades de A a Z (PR #294)
    Letter,
}
#[derive(Clone, Copy, PartialEq, Default)]
pub enum GroupBy {
    #[default]
    None,
    Kind,
    Date,
    Size,
    Added,
}
pub fn ext_of(e: &Entry) -> String {
    if e.dir {
        return String::new();
    }
    match e.name.rfind('.') {
        Some(d) => e.name[d + 1..].to_lowercase(),
        None => String::new(),
    }
}
/// Nome do tipo como o Windows descreve ("Imagem PNG", "Arquivo ZIP"...), guardado por extensão.
pub fn kind_name(e: &Entry) -> String {
    if e.dir {
        return tr("Pasta");
    }
    let ext = ext_of(e);
    if let Some(v) = s().kind_cache.get(&ext) {
        return v.clone();
    }
    let mut sfi = SHFILEINFOW::default();
    let nm = wz(&format!("x.{ext}"));
    let r = unsafe {
        if SHGetFileInfoW(pc(&nm), FILE_ATTRIBUTE_NORMAL, Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) != 0 && sfi.szTypeName[0] != 0 {
            from_w(&sfi.szTypeName)
        } else if ext.is_empty() {
            tr("Documento")
        } else {
            format!("{}{ext}", tr("Arquivo "))
        }
    };
    s().kind_cache.insert(ext, r.clone());
    r
}
/// Leopard: o Finder do 10.5 não tinha grupos (a preferência do usuário fica guardada para os outros temas)
pub fn group_by() -> GroupBy {
    if crate::leopard_theme() {
        GroupBy::None
    } else {
        s().group_by
    }
}
fn day_num(st: &SYSTEMTIME) -> i64 {
    let mut s0 = *st;
    s0.wHour = 0;
    s0.wMinute = 0;
    s0.wSecond = 0;
    s0.wMilliseconds = 0;
    let mut f = FILETIME::default();
    unsafe {
        let _ = SystemTimeToFileTime(&s0, &mut f);
    }
    (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 864_000_000_000) as i64
}
pub fn local_st(ft: u64) -> SYSTEMTIME {
    let f = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    let (mut l, mut st) = (FILETIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = comum::windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime(&f, &mut l);
        let _ = FileTimeToSystemTime(&l, &mut st);
    }
    st
}
/// Disco de rede: mapeado (\\servidor\pasta) ou montado por WinFsp/FUSE (rclone, SSHFS), que o Windows às vezes
/// declara como disco fixo mas cujo sistema de arquivos se chama "FUSE-...".
pub fn disco_rede(root: &str, tipo: u32) -> bool {
    if tipo == 4 {
        return true; // DRIVE_REMOTE
    }
    if tipo != 3 {
        return false; // só um "fixo" pode ser FUSE
    }
    let rw = wz(root);
    let mut fs = [0u16; 64];
    unsafe {
        let _ = comum::windows::Win32::Storage::FileSystem::GetVolumeInformationW(pc(&rw), None, None, None, None, Some(&mut fs));
    }
    let n = fs.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&fs[..n]).to_uppercase().starts_with("FUSE")
}
/// Este Computador com discos locais e de rede: duas seções, como na barra lateral ("Locais" / "Locais Remotos")
pub fn secoes_pc() -> bool {
    if s().tag_view != VIEW_COMPUTER || matches!(s().view, View::Columns | View::Gallery) {
        return false;
    }
    let (mut loc, mut rem) = (false, false);
    for e in &s().items {
        if e.remote { rem = true } else { loc = true }
    }
    loc && rem
}
/// índice do primeiro disco de rede (vêm depois dos locais)
pub fn primeiro_remoto() -> usize {
    s().items.iter().position(|e| e.remote).unwrap_or(s().items.len())
}
/// ícones em "Este Computador" com seções: um título em cima dos locais e outro antes dos de rede (numa linha nova)
pub const SECAO_H: f32 = 30.0;
pub fn grid_secoes() -> bool {
    s().view == View::Icons && secoes_pc()
}
/// Grupo de um item: (ordem, título). Os títulos seguem o Finder em português.
pub fn group_of(e: &Entry) -> (i32, String) {
    if secoes_pc() {
        return if e.remote { (1, tr("Locais Remotos")) } else { (0, tr("Locais")) };
    }
    match group_by() {
        GroupBy::Kind => {
            if e.dir {
                return (0, tr("Pastas"));
            }
            let x = ext_of(e);
            let is = |l: &[&str]| l.contains(&x.as_str());
            if is(&["exe", "msi", "lnk", "url", "appref-ms", "bat", "cmd", "com"]) {
                (1, tr("Aplicativos"))
            } else if is(&["png", "jpg", "jpeg", "gif", "bmp", "webp", "heic", "tif", "tiff", "svg", "ico", "raw"]) {
                (2, tr("Imagens"))
            } else if is(&["mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v"]) {
                (3, tr("Filmes"))
            } else if is(&["wav", "mp3", "flac", "aac", "m4a", "ogg", "aif", "aiff", "wma", "mid", "midi"]) {
                (4, tr("Músicas"))
            } else if x == "pdf" {
                (5, tr("Documentos PDF"))
            } else if is(&["txt", "md", "rtf", "doc", "docx", "odt", "log", "csv", "json", "xml"]) {
                (6, tr("Documentos"))
            } else if is(&["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "cab", "iso"]) {
                (7, tr("Arquivos compactados"))
            } else {
                (8, tr("Outros"))
            }
        }
        GroupBy::Date => {
            let n = now_ft();
            let days = (n - n.min(e.mtime)) as f64 / (10_000_000.0 * 86400.0);
            if days < 1.0 {
                (0, tr("Hoje"))
            } else if days < 2.0 {
                (1, tr("Ontem"))
            } else if days < 7.0 {
                (2, tr("Últimos 7 dias"))
            } else if days < 30.0 {
                (3, tr("Últimos 30 dias"))
            } else if days < 365.0 {
                (4, tr("Este ano"))
            } else {
                (5, tr("Mais antigos"))
            }
        }
        GroupBy::Added => {
            // a data em que o arquivo chegou na pasta (criação; sem ela, a modificação)
            let t = if e.ctime != 0 { e.ctime } else { e.mtime };
            let st = local_st(t);
            let now = unsafe { GetLocalTime() };
            let d = day_num(&now) - day_num(&st);
            if d <= 0 {
                (0, tr("Hoje"))
            } else if d == 1 {
                (1, tr("Ontem"))
            } else if d < 7 {
                (2, tr("Últimos 7 Dias"))
            } else if d < 30 {
                (3, tr("Últimos 30 Dias"))
            } else if st.wYear == now.wYear {
                // este ano: um grupo por mês ("Outubro"), o mais novo primeiro
                (4 + (now.wMonth as i32 - st.wMonth as i32), idioma::cap(&idioma::month_name(st.wMonth as i32, false)))
            } else {
                (100 + (now.wYear as i32 - st.wYear as i32), st.wYear.to_string())
            }
        }
        GroupBy::Size => {
            if e.dir {
                (0, tr("Pastas"))
            } else if e.size < 1_000_000 {
                (1, tr("Pequenos (menos de 1 MB)"))
            } else if e.size < 100_000_000 {
                (2, tr("Médios (1 a 100 MB)"))
            } else if e.size < 1_000_000_000 {
                (3, tr("Grandes (100 MB a 1 GB)"))
            } else {
                (4, tr("Enormes (mais de 1 GB)"))
            }
        }
        GroupBy::None => (0, String::new()),
    }
}
/// comparação "lógica" do Windows (números em ordem numérica), como no Explorador
pub fn cmp_logical(a: &str, b: &str) -> std::cmp::Ordering {
    let (aw, bw) = (wz(a), wz(b));
    let r = unsafe { StrCmpLogicalW(pc(&aw), pc(&bw)) };
    r.cmp(&0)
}
/// Ordena items na ordem em que aparecem (grupo, depois a coluna escolhida).
pub fn sort_items() {
    let gb = group_by();
    let (col, asc) = (s().sort_col, s().sort_asc);
    let mut items = std::mem::take(&mut s().items);
    // as chaves de grupo e de tipo, uma vez por item
    let keys: Vec<(i32, String)> = items.iter().map(|e| (if gb != GroupBy::None { group_of(e).0 } else { 0 }, if col == SortCol::Kind { kind_name(e) } else { String::new() })).collect();
    let mut idx: Vec<usize> = (0..items.len()).collect();
    idx.sort_by(|&ia, &ib| {
        let (a, b) = (&items[ia], &items[ib]);
        if s().tag_view == VIEW_COMPUTER && a.remote != b.remote {
            // discos locais antes dos de rede
            return if b.remote { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        if gb != GroupBy::None && keys[ia].0 != keys[ib].0 {
            return keys[ia].0.cmp(&keys[ib].0);
        }
        use std::cmp::Ordering::*;
        let mut c = match col {
            SortCol::Letter if s().tag_view == VIEW_COMPUTER => {
                let up = |p: &str| p.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or(' ');
                up(&a.path).cmp(&up(&b.path))
            }
            SortCol::Name | SortCol::Letter => {
                // fora de "Este Computador" a ordem por letra vira a por nome
                if a.dir != b.dir && gb == GroupBy::None {
                    return if a.dir { Less } else { Greater }; // pastas primeiro (hábito do Windows)
                }
                cmp_logical(&a.label, &b.label)
            }
            SortCol::Size => {
                if a.dir != b.dir {
                    if a.dir {
                        Less
                    } else {
                        Greater
                    }
                } else {
                    a.size.cmp(&b.size)
                }
            }
            SortCol::Kind => keys[ia].1.to_lowercase().cmp(&keys[ib].1.to_lowercase()),
            SortCol::Date => a.mtime.cmp(&b.mtime),
            SortCol::Created => a.ctime.cmp(&b.ctime),
        };
        if c == Equal {
            c = cmp_logical(&a.label, &b.label);
        }
        if asc {
            c
        } else {
            c.reverse()
        }
    });
    let mut out = Vec::with_capacity(items.len());
    let mut taken: Vec<Option<Entry>> = items.drain(..).map(Some).collect();
    for i in idx {
        out.push(taken[i].take().unwrap());
    }
    s().items = out;
}
/// Linhas da lista: cabeçalhos de grupo e itens, com a posição vertical de cada uma.
#[derive(Clone)]
pub struct ListRow {
    pub item: i32,
    pub title: String,
    pub y: f32,
    pub h: f32,
}
pub fn list_row_h() -> f32 {
    if crate::leopard_theme() {
        19.0
    } else if s().list_large {
        36.0
    } else {
        24.0
    }
}
pub fn list_icon() -> f32 {
    if crate::leopard_theme() {
        16.0
    } else if s().list_large {
        32.0
    } else {
        16.0
    }
}
pub fn build_rows() {
    if !s().rows_dirty {
        return;
    }
    let gb = group_by();
    let mut rows = Vec::new();
    let mut of = vec![-1; s().items.len()];
    let mut y = 0.0;
    let mut last = -1;
    let rh = list_row_h();
    let secoes = secoes_pc();
    for i in 0..s().items.len() {
        if gb != GroupBy::None || secoes {
            let g = group_of(&s().items[i]);
            if g.0 != last {
                rows.push(ListRow { item: -1, title: g.1, y, h: list_lay::GROUP_H });
                y += list_lay::GROUP_H;
                last = g.0;
            }
        }
        of[i] = rows.len() as i32;
        rows.push(ListRow { item: i as i32, title: String::new(), y, h: rh });
        y += rh;
    }
    s().rows = rows;
    s().row_of_item = of;
    s().rows_dirty = false;
}

// ---- layout
pub fn client_dip() -> (f32, f32) {
    if let Some(f) = s().foto {
        return f;
    }
    let mut rc = RECT::default();
    unsafe {
        let _ = comum::windows::Win32::UI::WindowsAndMessaging::GetClientRect(s().hwnd, &mut rc);
    }
    (rc.right as f32 / s().scale, rc.bottom as f32 / s().scale)
}
pub fn scope_bar_h() -> f32 {
    if s().searching {
        SCOPE_H
    } else {
        0.0
    }
}
pub fn tab_bar_h() -> f32 {
    if s().tabs.len() > 1 {
        TAB_H
    } else {
        0.0
    }
}
pub fn trash_bar_h() -> f32 {
    if s().tag_view == VIEW_TRASH {
        TRASH_BAR_H
    } else {
        0.0
    }
}
/// fim das barras de cima
pub fn top_h() -> f32 {
    s().lay.toolbar_h + tab_bar_h() + scope_bar_h() + trash_bar_h() + crate::cover::cover_flow_h()
}
pub fn content_rect() -> RectF {
    let (w_, h) = client_dip();
    let top = top_h() + if s().view == View::List { s().lay.header_h } else { 0.0 };
    rf(s().lay.sidebar_w, top, w_, h - s().lay.footer_h)
}
/// Colunas da lista (Nome | Tamanho | Tipo | Data de Modificação | Data de Criação), conforme as Opções de
/// Visualização; se faltar espaço, somem na ordem criação, tipo, modificação, tamanho.
#[derive(Clone, Copy, Default)]
pub struct ListCols {
    pub name_l: f32,
    pub name_r: f32,
    pub size_l: f32,
    pub size_r: f32,
    pub kind_l: f32,
    pub kind_r: f32,
    pub date_l: f32,
    pub date_r: f32,
    pub cr_l: f32,
    pub cr_r: f32,
    pub size: bool,
    pub kind: bool,
    pub date: bool,
    pub created: bool,
}
pub fn cols() -> ListCols {
    use list_lay::*;
    let c = content_rect();
    let mut k = ListCols { size: s().col_size, kind: s().col_kind, date: s().col_date, created: s().col_created, ..Default::default() };
    let avail = (c.right - c.left) - 300.0; // o nome fica com pelo menos isso
    let need = |k: &ListCols| (if k.size { SIZE_W + 12.0 } else { 0.0 }) + (if k.kind { KIND_W } else { 0.0 }) + (if k.date { DATE_W } else { 0.0 }) + (if k.created { DATE_W } else { 0.0 });
    for f in 0..4 {
        if need(&k) > avail {
            match f {
                0 => k.created = false,
                1 => k.kind = false,
                2 => k.date = false,
                _ => k.size = false,
            }
        }
    }
    let mut x = c.right - 16.0;
    k.cr_r = x;
    k.cr_l = if k.created { x - DATE_W } else { x };
    x = k.cr_l;
    k.date_r = x;
    k.date_l = if k.date { x - DATE_W } else { x };
    x = k.date_l;
    k.kind_r = x;
    k.kind_l = if k.kind { x - KIND_W } else { x };
    x = k.kind_l;
    k.size_r = if k.size { x - 12.0 } else { x };
    k.size_l = if k.size { k.size_r - SIZE_W } else { x };
    x = k.size_l;
    k.name_l = c.left + 26.0;
    k.name_r = x - 12.0;
    k
}
/// Colunas: item selecionado sozinho (abre a coluna da direita) e o que aparece ali.
pub fn single_selected() -> i32 {
    let mut f = -1;
    for (i, e) in s().items.iter().enumerate() {
        if e.sel {
            if f >= 0 {
                return -1;
            }
            f = i as i32;
        }
    }
    f
}
#[derive(Clone, Copy, PartialEq)]
pub enum RightPane {
    None,
    Child,
    Preview,
}
pub fn col_right_pane() -> RightPane {
    let k = single_selected();
    if k < 0 {
        return RightPane::None;
    }
    if s().items[k as usize].dir {
        RightPane::Child
    } else if s().col_preview {
        RightPane::Preview
    } else {
        RightPane::None
    }
}
/// Rolagem horizontal automática para a coluna mais à direita ficar visível.
pub fn col_scroll_x() -> f32 {
    let c = content_rect();
    let rp = col_right_pane();
    let total = (s().col_trail.len() + 1) as f32 * col_lay::col_w() + match rp {
        RightPane::Child => col_lay::col_w(),
        RightPane::Preview => col_lay::PREVIEW_W,
        RightPane::None => 0.0,
    };
    (total - (c.right - c.left)).max(0.0)
}
/// borda esquerda da coluna k
pub fn col_x(k: usize) -> f32 {
    s().lay.sidebar_w + k as f32 * col_lay::col_w() - col_scroll_x()
}
pub fn active_col_x() -> f32 {
    col_x(s().col_trail.len())
}
/// o ponteiro em cima da divisória à direita de alguma coluna (a ativa inclusive)
pub fn na_divisoria_coluna(p: Ponto) -> bool {
    if s().view != View::Columns || !inr(&content_rect(), p) {
        return false;
    }
    (0..=s().col_trail.len()).any(|k| (p.x - (col_x(k) + col_lay::col_w())).abs() <= 4.0)
}
/// Galeria: área da prévia grande e faixa de miniaturas embaixo (coordenadas de documento).
pub fn strip_top_doc() -> f32 {
    let c = content_rect();
    (c.bottom - c.top) - gal_lay::STRIP_H
}
pub fn columns() -> i32 {
    match s().view {
        View::List | View::Columns => 1,
        View::Gallery => (s().items.len() as i32).max(1), // uma fileira só
        View::Icons => {
            let c = content_rect();
            (((c.right - c.left - 2.0 * lay::GRID_PAD_X) / cell_min_w()) as i32).max(1)
        }
    }
}
pub fn cell_w() -> f32 {
    cell_min_w() // passo fixo, como no Finder
}
/// alinhada à esquerda, como no Finder
pub fn grid_left() -> f32 {
    content_rect().left + lay::GRID_PAD_X
}
pub fn doc_height() -> f32 {
    match s().view {
        View::List => {
            build_rows();
            s().rows.last().map(|r| r.y + r.h + 8.0).unwrap_or(0.0)
        }
        View::Columns => s().items.len() as f32 * col_lay::ROW_H + 8.0,
        View::Gallery => {
            let c = content_rect();
            c.bottom - c.top
        }
        View::Icons => {
            let cols = columns();
            if grid_secoes() {
                let (k, n) = (primeiro_remoto() as i32, s().items.len() as i32);
                return ((k + cols - 1) / cols + (n - k + cols - 1) / cols) as f32 * cell_h() + 2.0 * lay::GRID_PAD + 2.0 * SECAO_H;
            }
            let rows = (s().items.len() as i32 + cols - 1) / cols;
            rows as f32 * cell_h() + 2.0 * lay::GRID_PAD
        }
    }
}
pub fn max_scroll() -> f32 {
    let c = content_rect();
    (doc_height() - (c.bottom - c.top)).max(0.0)
}
/// Retângulos em coordenadas de documento (sem a rolagem); somar c.top - scroll para a tela.
pub fn cell_doc(i: usize) -> RectF {
    match s().view {
        View::List => {
            build_rows();
            let c = content_rect();
            let r = &s().rows[s().row_of_item[i] as usize];
            rf(c.left, r.y, c.right, r.y + r.h)
        }
        View::Columns => {
            let x = active_col_x();
            rf(x, i as f32 * col_lay::ROW_H + 4.0, x + col_lay::col_w(), (i + 1) as f32 * col_lay::ROW_H + 4.0)
        }
        View::Gallery => {
            let c = content_rect();
            let x = c.left + 16.0 + i as f32 * gal_lay::STEP - s().gallery_x;
            let y = strip_top_doc() + 12.0;
            rf(x, y, x + gal_lay::STEP, y + gal_lay::THUMB + 16.0)
        }
        View::Icons => {
            let cols = columns() as usize;
            let cw = cell_w();
            let (mut row, mut colx, mut y0) = (i / cols, i % cols, lay::GRID_PAD);
            if grid_secoes() {
                let k = primeiro_remoto();
                y0 += SECAO_H;
                if i >= k {
                    row = (k + cols - 1) / cols + (i - k) / cols;
                    colx = (i - k) % cols;
                    y0 += SECAO_H;
                }
            }
            let x = grid_left() + colx as f32 * cw;
            let y = y0 + row as f32 * cell_h();
            rf(x, y, x + cw, y + cell_h())
        }
    }
}
pub fn to_view(r: RectF) -> RectF {
    let dy = content_rect().top - s().scroll;
    rf(r.left, r.top + dy, r.right, r.bottom + dy)
}
pub fn icon_doc(i: usize) -> RectF {
    let r = cell_doc(i);
    let cy = (r.top + r.bottom) / 2.0;
    match s().view {
        View::List => {
            let x = cols().name_l;
            let li = list_icon();
            rf(x, cy - li / 2.0, x + li, cy + li / 2.0)
        }
        View::Columns => rf(r.left + 12.0, cy - col_lay::ICON / 2.0, r.left + 12.0 + col_lay::ICON, cy + col_lay::ICON / 2.0),
        View::Gallery => {
            let x = r.left + (gal_lay::STEP - gal_lay::THUMB) / 2.0;
            rf(x, r.top + 6.0, x + gal_lay::THUMB, r.top + 6.0 + gal_lay::THUMB)
        }
        View::Icons => {
            let cx = (r.left + r.right) / 2.0;
            rf(cx - icon() / 2.0, r.top + 4.0, cx + icon() / 2.0, r.top + 4.0 + icon())
        }
    }
}
/// Galeria: retângulo da prévia grande e do nome embaixo dela (documento).
pub fn gallery_preview_doc() -> RectF {
    let c = content_rect();
    let bottom = strip_top_doc() - 64.0;
    rf(c.left + 24.0, 20.0, c.right - 24.0, bottom.max(60.0))
}
pub fn label_doc(i: usize) -> RectF {
    let r = cell_doc(i);
    match s().view {
        View::List => {
            let k = cols();
            rf(k.name_l + list_icon() + 8.0, r.top, k.name_r, r.bottom)
        }
        View::Columns => rf(r.left + if s().col_icons { 12.0 + col_lay::ICON + 7.0 } else { 14.0 }, r.top, r.right - 22.0, r.bottom),
        View::Gallery => {
            let pv = gallery_preview_doc();
            rf(pv.left, pv.bottom + 10.0, pv.right, pv.bottom + 32.0)
        }
        View::Icons => {
            let cx = (r.left + r.right) / 2.0;
            let y = r.top + 4.0 + icon() + 6.0;
            rf(cx - label_w() / 2.0, y, cx + label_w() / 2.0, y + lay::LABEL_H)
        }
    }
}
pub fn hit_item(p: Ponto) -> i32 {
    hit_item_ex(p, false)
}
/// range: Shift+clique (PR #481, Jop3r) — na visão de ícones vale a caixa inteira de ícone + nome, sem o vão entre eles
pub fn hit_item_ex(p: Ponto, range: bool) -> i32 {
    let c = content_rect();
    if !inr(&c, p) {
        return -1;
    }
    let d = pt(p.x, p.y - c.top + s().scroll);
    let n = s().items.len();
    match s().view {
        View::List => {
            // a linha toda responde, como no Finder
            build_rows();
            let rows = &s().rows;
            let k = rows.partition_point(|r| r.y <= d.y);
            if k == 0 {
                return -1;
            }
            let r = &rows[k - 1];
            if d.y < r.y + r.h {
                r.item
            } else {
                -1
            }
        }
        View::Columns => {
            // só a coluna ativa (as outras são tratadas no clique)
            let x = active_col_x();
            if p.x < x || p.x >= x + col_lay::col_w() || d.y < 4.0 {
                return -1;
            }
            let i = ((d.y - 4.0) / col_lay::ROW_H) as usize;
            if i < n {
                i as i32
            } else {
                -1
            }
        }
        View::Gallery => {
            let st = strip_top_doc();
            if d.y < st + 12.0 || d.y > st + 12.0 + gal_lay::THUMB + 16.0 {
                return -1;
            }
            let i = ((d.x - c.left - 16.0 + s().gallery_x) / gal_lay::STEP).floor() as i32;
            if d.x >= c.left + 16.0 && i >= 0 && (i as usize) < n {
                i
            } else {
                -1
            }
        }
        View::Icons if grid_secoes() => {
            // poucos itens (os discos): confere um a um
            for i in 0..n {
                if inr(&inflate(icon_doc(i), 4.0), d) || inr(&label_doc(i), d) {
                    return i as i32;
                }
            }
            -1
        }
        View::Icons => {
            let cols = columns();
            let row = ((d.y - lay::GRID_PAD) / cell_h()).floor() as i32;
            if d.x < grid_left() {
                return -1;
            }
            let colx = ((d.x - grid_left()) / cell_w()) as i32;
            if d.y < lay::GRID_PAD || colx < 0 || colx >= cols {
                return -1;
            }
            let i = row * cols + colx;
            if i < 0 || i as usize >= n {
                return -1;
            }
            let (icon, label) = (inflate(icon_doc(i as usize), 4.0), label_doc(i as usize));
            if range {
                let caixa = rf(icon.left.min(label.left), icon.top, icon.right.max(label.right), label.bottom);
                if inr(&caixa, d) {
                    return i;
                }
            }
            if inr(&icon, d) || inr(&label, d) {
                i
            } else {
                -1
            }
        }
    }
}
pub fn set_scroll(y: f32) {
    let v = y.clamp(0.0, max_scroll());
    s().scroll = v;
    s().scroll_target = v;
}
pub fn gallery_max_x() -> f32 {
    let c = content_rect();
    (s().items.len() as f32 * gal_lay::STEP + 32.0 - (c.right - c.left)).max(0.0)
}
pub fn ensure_visible(i: i32) {
    if i < 0 {
        return;
    }
    let c = content_rect();
    if s().view == View::Gallery {
        // centraliza a miniatura na faixa
        let x = 16.0 + i as f32 * gal_lay::STEP + gal_lay::STEP / 2.0 - (c.right - c.left) / 2.0;
        s().gallery_x = x.clamp(0.0, gallery_max_x());
        return;
    }
    let r = cell_doc(i as usize);
    let h = c.bottom - c.top;
    let m = if s().view == View::Icons { 8.0 } else { 0.0 };
    if r.top - m < s().scroll {
        set_scroll(r.top - m);
    } else if r.bottom + m > s().scroll + h {
        set_scroll(r.bottom + m - h);
    }
}

// ---- barra lateral (seções recolhíveis: itens ocultos não ocupam espaço). O primeiro cabeçalho é colado no topo;
// os seguintes ganham um respiro extra acima (o Mac separa bem as seções).
pub fn side_header_gap(k: usize) -> f32 {
    if k == 0 {
        0.0
    } else if s().tahoe_lay {
        13.0
    } else {
        9.0
    }
}
pub fn side_row_h(k: usize) -> f32 {
    let e = &s().side[k];
    if e.hidden {
        0.0
    } else if e.header {
        s().lay.side_hdr_h + side_header_gap(k)
    } else {
        s().lay.side_row_h
    }
}
pub fn side_row_top(k: usize) -> f32 {
    let mut y = s().lay.side_top - s().side_scroll;
    for j in 0..k {
        y += side_row_h(j);
    }
    y
}
pub fn side_max_scroll() -> f32 {
    let total: f32 = (0..s().side.len()).map(side_row_h).sum();
    (total + 12.0 - (client_dip().1 - s().lay.side_top)).max(0.0)
}
/// Linha da barra lateral sob o ponto (item ou cabeçalho), ou -1.
pub fn hit_side_row(p: Ponto) -> i32 {
    if p.x >= s().lay.sidebar_w || p.y < s().lay.side_top {
        return -1;
    }
    let mut y = s().lay.side_top - s().side_scroll;
    for k in 0..s().side.len() {
        let h = side_row_h(k);
        if h > 0.0 && p.y >= y && p.y < y + h {
            return k as i32;
        }
        y += h;
    }
    -1
}
/// só itens (pastas)
pub fn hit_side(p: Ponto) -> i32 {
    let k = hit_side_row(p);
    if k >= 0 && !s().side[k as usize].header {
        k
    } else {
        -1
    }
}
/// Posição de inserção nos favoritos para um ponto vertical (metade de cima de um item = antes dele).
pub fn fav_insert_at(y: f32) -> i32 {
    let mut last = -1;
    for k in 0..s().side.len() {
        let e = &s().side[k];
        if e.fav < 0 || e.hidden {
            continue;
        }
        if y < side_row_top(k) + s().lay.side_row_h / 2.0 {
            return e.fav;
        }
        last = e.fav;
    }
    last + 1
}
pub fn toggle_section(header: usize) {
    let c = !s().side[header].collapsed;
    s().side[header].collapsed = c;
    let mut k = header + 1;
    while k < s().side.len() && !s().side[k].header {
        s().side[k].hidden = c;
        k += 1;
    }
    s().side_scroll = s().side_scroll.min(side_max_scroll());
}
#[allow(unused)]
fn _uso(_: PCWSTR) {}
