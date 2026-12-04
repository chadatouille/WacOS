//! main.cpp (2ª parte): botões da barra de ferramentas, seleção, leitura da pasta, navegação e a Lixeira.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::SystemInformation::GetTickCount;
use comum::windows::Win32::UI::Shell::Common::*;
use comum::windows::Win32::UI::Shell::PropertiesSystem::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::base::*;
use crate::estado::*;
use crate::{tags, thumbs};

pub const TB_BACK: usize = 0;
pub const TB_FWD: usize = 1;
pub const TB_V_ICONS: usize = 2;
pub const TB_V_LIST: usize = 3;
pub const TB_V_COLS: usize = 4;
pub const TB_V_GALLERY: usize = 5;
pub const TB_GROUP: usize = 6;
pub const TB_SHARE: usize = 7;
pub const TB_TRASH: usize = 8;
pub const TB_TAG: usize = 9;
pub const TB_ACTION: usize = 10;
pub const TB_SEARCH: usize = 11;
pub const TB_COUNT: usize = 12;

/// Leopard: o campo de busca fica sempre aberto
pub fn search_expanded() -> bool {
    s().search_focus || !s().search.is_empty() || (!s().tahoe && crate::leopard_theme())
}
/// macOS 27 Golden Gate: os quatro modos de visualização voltam a ficar abertos numa cápsula (se couber)
pub fn wide_toolbar() -> bool {
    let w_ = client_dip().0 - s().lay.sidebar_w;
    if crate::golden() {
        w_ >= 560.0
    } else {
        !s().tahoe && w_ >= 650.0
    }
}
const Z: RectF = RectF { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };
pub fn tool_rect(k: usize) -> RectF {
    let (sw, _) = client_dip();
    let cy = s().lay.tool_cy;
    let h = lay::BTN / 2.0;
    let sbw = s().lay.sidebar_w;
    if !s().tahoe && crate::leopard_theme() {
        // Leopard (Finder do 10.5): ◀ ▶ na ponta esquerda, os quatro modos no meio, o olho do Quick Look e a
        // engrenagem ▾ depois deles e o campo de busca na direita. Compartilhar e Etiquetas não existiam.
        let hh = 11.0;
        match k {
            TB_BACK => return rf(10.0, cy - hh, 37.0, cy + hh),
            TB_FWD => return rf(37.0, cy - hh, 64.0, cy + hh),
            TB_SEARCH => return rf(sw - 12.0 - 200f32.min(sw * 0.22), cy - 10.0, sw - 12.0, cy + 10.0),
            _ => {}
        }
        let vl = 124f32.max(sw / 2.0 - 70.0);
        if (TB_V_ICONS..=TB_V_GALLERY).contains(&k) {
            if !wide_toolbar() {
                return if k == TB_V_ICONS { rf(vl, cy - hh, vl + 40.0, cy + hh) } else { Z };
            }
            let x = vl + (k - TB_V_ICONS) as f32 * 29.0;
            return rf(x, cy - hh, x + 29.0, cy + hh);
        }
        let ex = vl + if wide_toolbar() { 4.0 * 29.0 } else { 40.0 } + 14.0;
        return match k {
            TB_GROUP => rf(ex, cy - hh, ex + 44.0, cy + hh), // Leopard: o olho do Quick Look
            TB_ACTION => rf(ex + 52.0, cy - hh, ex + 98.0, cy + hh),
            _ => Z,
        };
    }
    let bx = |right: f32, w_: f32, b: f32| rf(right - w_, cy - b / 2.0, right, cy + b / 2.0);
    if crate::golden() {
        // macOS 27: tudo a 8 de distância; Voltar/Avançar 73 × 36; os quatro modos numa cápsula de 160; Agrupar 47;
        // Compartilhar, Etiquetas e ⋯; busca num círculo de 36 a 8 da borda da janela
        let (b, g_) = (36.0, 8.0);
        match k {
            TB_BACK => return rf(sbw + g_, cy - b / 2.0, sbw + g_ + 36.5, cy + b / 2.0),
            TB_FWD => return rf(sbw + g_ + 36.5, cy - b / 2.0, sbw + g_ + 73.0, cy + b / 2.0),
            _ => {}
        }
        let right = sw - 8.0;
        let swd = 307f32.min(160f32.max((sw - sbw) * 0.35));
        let search = if search_expanded() { rf(right - swd, cy - b / 2.0, right, cy + b / 2.0) } else { bx(right, 36.0, b) };
        if k == TB_SEARCH {
            return search;
        }
        let action = bx(search.left - g_, 41.0, b);
        if k == TB_ACTION {
            return action;
        }
        let tag = bx(action.left, 33.0, b);
        if k == TB_TAG {
            return tag;
        }
        let share = bx(tag.left, 33.0, b);
        if k == TB_SHARE {
            return share;
        }
        let group = bx(share.left - g_, 47.0, b);
        if k == TB_GROUP {
            return group;
        }
        if !wide_toolbar() {
            return if k == TB_V_ICONS { bx(group.left - g_, b, b) } else { Z };
        }
        if !(TB_V_ICONS..=TB_V_GALLERY).contains(&k) {
            return Z;
        }
        let cap_l = group.left - g_ - 160.0;
        let mid = cap_l + 21.0 + (k - TB_V_ICONS) as f32 * 39.17;
        return rf(mid - 16.5, cy - 13.0, mid + 16.5, cy + 13.0);
    }
    if s().tahoe {
        // Tahoe: ilhas de vidro de 36 de altura com botões de 36 × 36, 8 entre as ilhas
        let (b, g_) = (36.0, 8.0);
        match k {
            TB_BACK => return rf(sbw + g_, cy - b / 2.0, sbw + g_ + b, cy + b / 2.0),
            TB_FWD => return rf(sbw + g_ + b, cy - b / 2.0, sbw + g_ + 2.0 * b, cy + b / 2.0),
            _ => {}
        }
        let right = sw - 10.0;
        let swd = 307f32.min(160f32.max((sw - sbw) * 0.35));
        let search = if search_expanded() { rf(right - swd, cy - b / 2.0, right, cy + b / 2.0) } else { rf(right - 39.0, cy - 19.0, right, cy + 19.0) };
        if k == TB_SEARCH {
            return search;
        }
        let action = bx(search.left - g_, b + 4.0, b);
        if k == TB_ACTION {
            return action;
        }
        let tag = bx(action.left, b - 2.0, b);
        if k == TB_TAG {
            return tag;
        }
        let share = bx(tag.left, b - 2.0, b);
        if k == TB_SHARE {
            return share;
        }
        let group = bx(share.left - g_, b, b);
        if k == TB_GROUP {
            return group;
        }
        if k == TB_V_ICONS {
            return bx(group.left - g_, b, b);
        }
        return Z;
    }
    let boxr = |right: f32, w_: f32| rf(right - w_, cy - h, right, cy + h);
    match k {
        TB_BACK => return rf(sbw + 15.0, cy - h, sbw + 15.0 + lay::BTN, cy + h),
        TB_FWD => return rf(sbw + 51.6, cy - h, sbw + 51.6 + lay::BTN, cy + h),
        _ => {}
    }
    let right = sw - 10.4;
    let search = if search_expanded() { rf(right - lay::SEARCH_W, cy - 14.0, right, cy + 14.0) } else { boxr(right, 32.0) };
    if k == TB_SEARCH {
        return search;
    }
    // como na barra do Finder: Agrupar, Compartilhar, Etiquetas, Ações e Buscar (sem a lixeira)
    let action = boxr(search.left - 35.3, 44.0);
    if k == TB_ACTION {
        return action;
    }
    let tag = boxr(action.left - 12.2, 34.0);
    if k == TB_TAG {
        return tag;
    }
    if k == TB_TRASH {
        return Z;
    }
    let share = boxr(tag.left - 6.9, 34.0);
    if k == TB_SHARE {
        return share;
    }
    let group = boxr(share.left - 10.2, 46.0);
    if k == TB_GROUP {
        return group;
    }
    let vr = group.left - 36.0;
    if !wide_toolbar() {
        return if k == TB_V_ICONS { boxr(vr, 46.0) } else { Z };
    }
    let seg = (k - TB_V_ICONS) as f32; // destaque de 39 × 26,4 como no vídeo
    let mut r = boxr(vr - (3.0 - seg) * 41.8, 39.0);
    r.top += 0.8;
    r.bottom -= 0.8;
    r
}
pub fn hit_tool(p: Ponto) -> i32 {
    (0..TB_COUNT).find(|&k| inr(&tool_rect(k), p)).map(|k| k as i32).unwrap_or(-1)
}
/// controle deslizante do tamanho dos ícones, à direita da barra de baixo
pub fn slider_rect() -> RectF {
    let (sw, sh) = client_dip();
    let cy = sh - s().lay.status_h / 2.0;
    rf(sw - 14.0 - lay::SLIDER_W, cy - 8.0, sw - 14.0, cy + 8.0)
}
/// botões da janela: padrão do projeto 14 pt, 23 entre centros; Tahoe: centros 26, 49, 72
pub fn light_center(k: i32) -> Ponto {
    if !s().tahoe_lay && crate::leopard_theme() {
        return pt(14.5 + k as f32 * 21.0, 12.0); // Leopard: na linha do título (22 px), 21 entre centros
    }
    pt(if s().tahoe_lay { 26.0 } else { 23.0 } + k as f32 * 23.0, s().lay.tool_cy)
}
pub fn hit_light(p: Ponto) -> i32 {
    (0..3).find(|&k| {
        let c = light_center(k);
        (p.x - c.x).abs() <= 8.0 && (p.y - c.y).abs() <= 8.0
    }).unwrap_or(-1)
}
pub fn over_lights_area(p: Ponto) -> bool {
    p.x >= 5.0 && p.x < light_center(2).x + 15.0 && (p.y - light_center(0).y).abs() <= 10.0
}
/// borda da barra lateral (abaixo da barra de cima): arrastar muda a largura
pub fn over_side_edge(p: Ponto) -> bool {
    p.y >= s().lay.toolbar_h && (p.x - s().lay.sidebar_w).abs() <= 4.0
}
pub fn rename_rect() -> RectF {
    let i = s().rename_idx as usize;
    let l = to_view(label_doc(i));
    match s().view {
        View::List | View::Columns => rf(l.left - 4.0, l.top + 3.0, l.right.min(l.left + 320.0), l.bottom - 3.0),
        View::Gallery => {
            let cx = (l.left + l.right) / 2.0;
            rf(cx - 160.0, l.top, cx + 160.0, l.top + 20.0)
        }
        View::Icons => {
            let cell = to_view(cell_doc(i));
            let w_ = (cell.right - cell.left + 30.0).min(220.0);
            let cx = (l.left + l.right) / 2.0;
            rf(cx - w_ / 2.0, l.top - 2.0, cx + w_ / 2.0, l.top + 18.0)
        }
    }
}

// ---- seleção
pub fn clear_sel() {
    for e in s().items.iter_mut() {
        e.sel = false;
    }
}
pub fn select_only(i: i32) {
    clear_sel();
    if i >= 0 && (i as usize) < s().items.len() {
        s().items[i as usize].sel = true;
    }
    s().focus = i;
    s().anchor = i;
    ensure_visible(i);
    crate::escolher::picker_selection_changed();
}
pub fn select_range(mut a_: i32, mut b: i32) {
    clear_sel();
    if a_ > b {
        std::mem::swap(&mut a_, &mut b);
    }
    for i in a_.max(0)..=b {
        if (i as usize) < s().items.len() {
            s().items[i as usize].sel = true;
        }
    }
}
/// Shift+clique (PR #481, Jop3r): estende do ponto de partida; se ele não está selecionado, parte do foco ou, senão,
/// do primeiro selecionado (sem nada selecionado, só o item clicado)
pub fn extend_click_selection(item: i32) {
    let n = s().items.len() as i32;
    let sel = |i: i32| i >= 0 && i < n && s().items[i as usize].sel;
    if !sel(s().anchor) {
        s().anchor = if sel(s().focus) { s().focus } else { s().items.iter().position(|e| e.sel).map(|k| k as i32).unwrap_or(item) };
    }
    select_range(s().anchor, item);
    s().focus = item;
    crate::escolher::picker_selection_changed();
}
pub fn selected_paths() -> Vec<String> {
    s().items.iter().filter(|e| e.sel).map(|e| e.path.clone()).collect()
}
pub fn sel_count() -> usize {
    s().items.iter().filter(|e| e.sel).count()
}
/// "Copiar “X” como Nome de Caminho", como no Finder: o caminho completo de cada item, um por linha
pub fn copy_pathnames(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    clipboard_set_text(s().hwnd, &paths.join("\r\n"));
    flash(&tr("Caminho copiado"));
}
pub fn copy_path_label(paths: &[String]) -> String {
    if paths.len() != 1 {
        return tr("Copiar Nomes de Caminho");
    }
    let q = &paths[0];
    let n = if q.chars().count() <= 3 { display_name(q) } else { file_name(q) };
    format!("{}{n}{}", tr("Copiar “"), tr("” como Nome de Caminho"))
}
/// Obter Informações: uma janela por item (sem seleção, a pasta aberta), até 10 de uma vez
pub fn get_info(mut paths: Vec<String>) {
    if paths.is_empty() && !s().folder.is_empty() {
        paths.push(s().folder.clone());
    }
    paths.truncate(10);
    for p in paths {
        crate::info::show(&p, s().hwnd, &s().ui_family.clone(), s().dark, false, i32::MIN, 0);
    }
}

// ---- pasta: leitura, filtro, observação de mudanças
pub fn release_images() {
    s().images.clear();
    s().img_born.clear();
    s().requested.clear();
    s().kinds.clear();
}
pub fn apply_filter() {
    let sel: HashSet<String> = s().items.iter().filter(|e| e.sel).map(|e| e.path.clone()).collect();
    let q = s().search.string().to_lowercase();
    let searching = s().searching;
    let mut items = Vec::new();
    for e in &s().all {
        if !searching && !q.is_empty() && !e.label.to_lowercase().contains(&q) {
            continue;
        }
        if !crate::escolher::picker_shows(e.dir, &e.name) {
            continue;
        }
        let mut e2 = e.clone();
        e2.sel = sel.contains(&e.path);
        items.push(e2);
    }
    s().items = items;
    sort_items();
    s().rows_dirty = true;
    let f = s().items.iter().position(|e| e.sel).map(|x| x as i32).unwrap_or(-1);
    s().focus = f;
    s().anchor = f;
    let m = s().scroll.min(max_scroll());
    s().scroll = m;
    s().scroll_target = m;
}
/// Etiquetas lidas numa thread depois que a lista aparece (abrir o fluxo de cada item na thread da interface custava
/// 885 ms para a System32). As bolinhas chegam logo depois, pela WM_APP_TAGS.
pub fn pedir_etiquetas(list: &[Entry]) {
    if list.is_empty() || s().hwnd.0.is_null() {
        return;
    }
    let paths: Vec<String> = list.iter().map(|e| e.path.clone()).collect();
    let h = s().hwnd.0 as isize;
    std::thread::spawn(move || {
        let out: Vec<(String, u32)> = paths.into_iter().filter_map(|p| {
            let m = tags::read(&p);
            if m != 0 {
                Some((p, m))
            } else {
                None
            }
        }).collect();
        if out.is_empty() {
            return;
        }
        let raw = Box::into_raw(Box::new(out));
        unsafe {
            if PostMessageW(HWND(h as *mut c_void), crate::WM_APP_TAGS, WPARAM(0), LPARAM(raw as isize)).is_err() {
                drop(Box::from_raw(raw));
            }
        }
    });
}
fn ft(f: &FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}
pub fn strip_lnk(e: &mut Entry) {
    if !e.dir && e.label.len() > 4 && e.label.to_lowercase().ends_with(".lnk") {
        let n = e.label.len() - 4;
        e.label.truncate(n);
    }
}
pub fn emblem_for(path: &str) -> u16 {
    s().emblems.iter().find(|(p, _)| same_path(p, path)).map(|x| x.1).unwrap_or(0)
}
pub fn read_entries(folder: &str) -> Vec<Entry> {
    use comum::windows::Win32::Storage::FileSystem::*;
    let mut out = Vec::new();
    let show_hidden = s().show_hidden;
    unsafe {
        let pat = wz(&join(folder, "*"));
        let mut fd = WIN32_FIND_DATAW::default();
        if let Ok(f) = FindFirstFileExW(pc(&pat), FindExInfoBasic, &mut fd as *mut _ as *mut c_void, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) {
            loop {
                let name = from_w(&fd.cFileName);
                let at = fd.dwFileAttributes;
                let hid = at & FILE_ATTRIBUTE_HIDDEN.0 != 0;
                let sys_ = at & FILE_ATTRIBUTE_SYSTEM.0 != 0;
                let skip = name == "." || name == ".." || if !show_hidden { hid || sys_ || name.starts_with('.') } else { hid && sys_ };
                if !skip {
                    let mut e = Entry {
                        path: join(folder, &name),
                        dir: at & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
                        mtime: ft(&fd.ftLastWriteTime),
                        size: (fd.nFileSizeHigh as u64) << 32 | fd.nFileSizeLow as u64,
                        ctime: ft(&fd.ftCreationTime),
                        label: name.clone(),
                        name,
                        ..Default::default()
                    };
                    strip_lnk(&mut e);
                    if e.dir {
                        e.emblem = emblem_for(&e.path);
                    }
                    out.push(e);
                }
                if FindNextFileW(f, &mut fd).is_err() {
                    break;
                }
            }
            let _ = FindClose(f);
        }
    }
    let by_date = same_path(folder, &s().recent_folder);
    out.sort_by(|a_, b| {
        if by_date {
            return b.mtime.cmp(&a_.mtime); // Recentes: mais novo primeiro
        }
        if a_.dir != b.dir {
            return b.dir.cmp(&a_.dir);
        }
        cmp_logical(&a_.name, &b.name)
    });
    pedir_etiquetas(&out);
    out
}
pub fn read_folder() {
    // relendo a mesma pasta: as etiquetas já conhecidas ficam até a thread confirmar (sem piscar)
    let antes: HashMap<String, u32> = s().all.iter().filter(|e| e.tags != 0).map(|e| (e.path.clone(), e.tags)).collect();
    let f = s().folder.clone();
    s().all = read_entries(&f);
    if !antes.is_empty() {
        for e in s().all.iter_mut() {
            if let Some(t) = antes.get(&e.path) {
                e.tags = *t;
            }
        }
    }
}
pub fn watch_folder() {
    unsafe {
        if s().notify_id != 0 {
            let _ = SHChangeNotifyDeregister(s().notify_id);
            s().notify_id = 0;
        }
        if s().hwnd.0.is_null() {
            return;
        }
        let f = wz(&s().folder);
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(pc(&f), None, &mut pidl, 0, None).is_err() {
            return;
        }
        let e = SHChangeNotifyEntry { pidl, fRecursive: FALSE };
        s().notify_id = SHChangeNotifyRegister(s().hwnd, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery, SHCNE_ALLEVENTS.0 as i32, crate::WM_APP_CHANGE, 1, &e);
        CoTaskMemFree(Some(pidl as *const c_void));
    }
}
/// Relê a pasta mantendo seleção, rolagem e miniaturas (sem piscar).
pub fn reload() {
    if s().rename_idx >= 0 || s().searching {
        return; // não atrapalha quem está digitando um nome; resultados não são observados
    }
    if s().tag_view >= 0 {
        refresh_tag_view();
        return;
    }
    let sel: HashSet<String> = s().items.iter().filter(|e| e.sel).map(|e| e.path.clone()).collect();
    read_folder();
    let keys: HashSet<String> = s().all.iter().map(|e| e.key()).collect();
    let gone: Vec<String> = s().images.keys().filter(|k| !keys.contains(*k)).cloned().collect();
    for k in gone {
        s().images.remove(&k); // descarta miniaturas de arquivos que mudaram
        s().requested.remove(&k);
    }
    s().items.clear();
    apply_filter();
    for e in s().items.iter_mut() {
        e.sel = sel.contains(&e.path);
    }
    if !s().select_after_reload.is_empty() {
        let n = s().select_after_reload.clone();
        if let Some(i) = s().items.iter().position(|e| same_path(&e.name, &n)) {
            select_only(i as i32);
            if s().rename_after_reload {
                crate::vistas::start_rename(i as i32);
            }
        }
        s().select_after_reload.clear();
        s().rename_after_reload = false;
    }
    crate::invalidate();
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
/// Entrando ou saindo da Downloads: troca para o grupo dela (Data de Adição, ou o que o usuário escolheu ali) e volta
/// para o das outras pastas ao sair.
pub fn apply_folder_group() {
    let dl = known_folder(&FOLDERID_Downloads);
    let inn = !dl.is_empty() && !s().folder.is_empty() && same_path(&s().folder, &dl);
    if inn == s().in_downloads {
        return;
    }
    s().in_downloads = inn;
    s().group_by = if inn {
        if s().group_dl < 0 {
            GroupBy::Added
        } else {
            group_from(s().group_dl)
        }
    } else {
        s().group_main
    };
    s().rows_dirty = true;
}
pub fn group_from(i: i32) -> GroupBy {
    match i {
        1 => GroupBy::Kind,
        2 => GroupBy::Date,
        3 => GroupBy::Size,
        4 => GroupBy::Added,
        _ => GroupBy::None,
    }
}
pub fn group_to(g: GroupBy) -> i32 {
    match g {
        GroupBy::None => 0,
        GroupBy::Kind => 1,
        GroupBy::Date => 2,
        GroupBy::Size => 3,
        GroupBy::Added => 4,
    }
}
/// a escolha de grupo atual vale para a pasta em que ela foi feita (Downloads ou as outras)
pub fn note_group_choice() {
    if s().in_downloads {
        s().group_dl = group_to(s().group_by);
    } else {
        s().group_main = s().group_by;
    }
}
fn attrs(p: &str) -> Option<u32> {
    let w_ = wz(p);
    let a = unsafe { comum::windows::Win32::Storage::FileSystem::GetFileAttributesW(pc(&w_)) };
    if a == u32::MAX {
        None
    } else {
        Some(a)
    }
}
pub fn is_dir(p: &str) -> bool {
    attrs(p).map(|a| a & 0x10 != 0).unwrap_or(false)
}
/// keep_columns: navegação feita pelas próprias colunas (não recomeça a fileira de colunas).
pub fn navigate(path: &str, push: bool, select_name: &str, keep_columns: bool) {
    let mut a_ = attrs(path);
    // raiz de unidade recém-conectada: o Windows ainda está montando o volume; tenta de novo por até ~1,5 s
    if a_.is_none() && path.len() <= 3 && path.len() >= 2 && path.as_bytes()[1] == b':' {
        for _ in 0..6 {
            if a_.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            a_ = attrs(&format!("{}\\", &path[..2]));
        }
    }
    if a_.map(|a| a & 0x10 == 0).unwrap_or(true) {
        flash(&format!("{}{path}", tr("Não foi possível abrir ")));
        return;
    }
    let mut p = path.to_string();
    while p.chars().count() > 3 && p.ends_with('\\') {
        p.pop();
    }
    if p.chars().count() == 2 {
        p.push('\\');
    }
    if push {
        let o = crate::vistas::onde(); // também a Lixeira/etiqueta de onde veio (#463)
        if !o.is_empty() && !same_path(&p, &o) {
            s().back.push(o);
            s().fwd.clear();
        }
    }
    if !keep_columns {
        s().col_trail.clear();
    }
    s().tag_view = -1;
    s().searching = false;
    s().search_busy = false;
    crate::busca::bump_search_gen();
    s().child_path.clear();
    s().gallery_x = 0.0;
    s().rename_idx = -1;
    s().folder = p;
    apply_folder_group();
    s().search.set_text("", false);
    s().search_focus = false;
    s().gen += 1;
    thumbs::set_generation(s().gen);
    let t0 = std::time::Instant::now();
    release_images();
    read_folder();
    s().items.clear();
    apply_filter();
    s().nav_ms = t0.elapsed().as_millis() as i32;
    set_scroll(0.0);
    s().focus = -1;
    s().anchor = -1;
    if !select_name.is_empty() {
        if let Some(i) = s().items.iter().position(|e| same_path(&e.name, select_name)) {
            select_only(i as i32);
        }
    }
    if s().view == View::Gallery && s().focus < 0 && !s().items.is_empty() {
        select_only(0); // a galeria sempre mostra um item
    }
    watch_folder();
    crate::set_title();
    crate::invalidate();
}
/// item de um caminho (etiquetas, buscas, Lixeira)
pub fn entry_from_path(p: &str) -> Option<Entry> {
    let md = std::fs::metadata(p).ok()?;
    use std::os::windows::fs::MetadataExt;
    let mut e = Entry { path: p.into(), name: file_name(p), dir: md.is_dir(), mtime: md.last_write_time(), size: md.file_size(), ctime: md.creation_time(), ..Default::default() };
    if e.name.is_empty() {
        e.name = display_name(p); // raiz de disco ("D:\"): o nome do volume, como em Este Computador
    }
    e.label = e.name.clone();
    strip_lnk(&mut e);
    if e.dir {
        e.emblem = emblem_for(&e.path);
    }
    e.tags = tags::read(p);
    Some(e)
}
fn recycle_items() -> Vec<IShellItem> {
    let mut v = Vec::new();
    unsafe {
        let Ok(bin) = SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) else { return v };
        let Ok(en) = bin.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return v };
        loop {
            let mut it = [None];
            if en.Next(&mut it, None).is_err() {
                break;
            }
            match it[0].take() {
                Some(x) => v.push(x),
                None => break,
            }
        }
    }
    v
}
fn item_name(it: &IShellItem, k: SIGDN) -> Option<String> {
    unsafe {
        let p = it.GetDisplayName(k).ok()?;
        let s_ = from_w(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const c_void));
        Some(s_)
    }
}
/// A Lixeira do Windows: cada item é o arquivo de verdade em $Recycle.Bin ($Rxxxx), mostrado com o nome original; a
/// data é a de quando foi para a Lixeira (mais recente primeiro, como no Mac).
pub fn load_trash() {
    unsafe {
        let (mut k_from, mut k_date) = (PROPERTYKEY::default(), PROPERTYKEY::default());
        let _ = PSGetPropertyKeyFromName(w!("System.Recycle.DeletedFrom"), &mut k_from);
        let _ = PSGetPropertyKeyFromName(w!("System.Recycle.DateDeleted"), &mut k_date);
        for it in recycle_items() {
            let (Some(fs), Some(name)) = (item_name(&it, SIGDN_FILESYSPATH), item_name(&it, SIGDN_PARENTRELATIVEEDITING)) else { continue };
            let Some(mut e) = entry_from_path(&fs) else { continue };
            e.name = name.clone();
            e.label = name;
            strip_lnk(&mut e);
            if let Ok(i2) = it.cast::<IShellItem2>() {
                if let Ok(f) = i2.GetFileTime(&k_date) {
                    e.mtime = ft(&f);
                }
                if let Ok(fr) = i2.GetString(&k_from) {
                    e.origin = from_w(fr.as_wide());
                    CoTaskMemFree(Some(fr.0 as *const c_void));
                }
            }
            s().all.push(e);
        }
    }
    s().all.sort_by(|a_, b| b.mtime.cmp(&a_.mtime));
}
/// "undelete" (Devolver) ou "delete" (Apagar Imediatamente, com a confirmação) nos itens da Lixeira
pub fn trash_verb(paths: &[String], verb: &str) -> usize {
    let want: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
    let mut ids: Vec<*mut ITEMIDLIST> = Vec::new();
    unsafe {
        for it in recycle_items() {
            if let Some(fs) = item_name(&it, SIGDN_FILESYSPATH) {
                if want.contains(&fs.to_lowercase()) {
                    if let Ok(p) = SHGetIDListFromObject(&it) {
                        ids.push(p);
                    }
                }
            }
        }
        let mut done = 0;
        if !ids.is_empty() {
            let cids: Vec<*const ITEMIDLIST> = ids.iter().map(|p| *p as *const _).collect();
            if let Ok(arr) = SHCreateShellItemArrayFromIDLists(&cids) {
                if let Ok(cm) = arr.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject) {
                    if let Ok(m) = CreatePopupMenu() {
                        if cm.QueryContextMenu(m, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
                            let va = format!("{verb}\0");
                            let vw = wz(verb);
                            let ci = CMINVOKECOMMANDINFOEX {
                                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                                fMask: crate::CMIC_MASK_UNICODE,
                                hwnd: s().hwnd,
                                lpVerb: PCSTR(va.as_ptr()),
                                lpVerbW: pc(&vw),
                                nShow: SW_SHOWNORMAL.0,
                                ..Default::default()
                            };
                            if cm.InvokeCommand(&ci as *const _ as *const CMINVOKECOMMANDINFO).is_ok() {
                                done = ids.len();
                            }
                        }
                        let _ = DestroyMenu(m);
                    }
                }
            }
        }
        for p in ids {
            CoTaskMemFree(Some(p as *const c_void));
        }
        done
    }
}
pub fn empty_trash() {
    unsafe {
        let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        if SHQueryRecycleBinW(PCWSTR::null(), &mut q).is_ok() && q.i64NumItems == 0 {
            return;
        }
        let _ = SHEmptyRecycleBinW(s().hwnd, PCWSTR::null(), 0); // a confirmação do Windows vira o alerta do Mac (Shell)
    }
}
pub fn refresh_tag_view() {
    crate::vistas::refresh_tag_view();
}
#[allow(unused)]
fn _uso() {
    let _ = unsafe { GetTickCount() };
}
