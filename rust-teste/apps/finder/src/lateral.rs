//! main.cpp (barra lateral): favoritos editáveis (%APPDATA%\Arquivos\favoritos.txt, "símbolo<TAB>nome<TAB>caminho"),
//! a montagem da barra lateral (Favoritos, OneDrive, Locais, Etiquetas; no Leopard FAVORITOS, DISPOSITIVOS,
//! COMPARTILHADO e BUSCAR POR) e os Ajustes do Finder (Ctrl+,).
#![allow(dead_code)]

use comum::windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE};
use comum::windows::core::*;
use comum::windows::Win32::Storage::FileSystem::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use comum::windows::Win32::Foundation::{POINT, RECT};
use comum::ctxmenu::Item;
use comum::*;

use crate::base::*;
use crate::desenho::text_width;
use crate::estado::*;
use crate::pasta::*;
use crate::tags;

fn favorites_file() -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(known_folder(&FOLDERID_RoamingAppData)).join("Arquivos");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("favoritos.txt")
}
pub fn save_favorites() {
    if crate::modo_foto() {
        return; // a foto não grava nada da pessoa
    }
    let lines: Vec<String> = s().favs.iter().map(|v| format!("{:04X}\t{}\t{}", v.glyph, v.label, v.path)).collect();
    app2d::write_lines(&favorites_file(), &lines);
}
/// os favoritos padrão: os mesmos do Finder, com as pastas do Windows
const DEFS: [(&GUID, &str, u16); 8] = [
    (&FOLDERID_Recent, "Recentes", 0xE823),
    (&FOLDERID_CommonPrograms, "Aplicativos", 0xE71D), // atalhos do menu Iniciar
    (&FOLDERID_Desktop, "Mesa", 0xE7F4),
    (&FOLDERID_Documents, "Documentos", 0xE8A5),
    (&FOLDERID_Downloads, "Downloads", 0xE896),
    (&FOLDERID_Pictures, "Imagens", 0xE91B),
    (&FOLDERID_Music, "Músicas", 0xE8D6),
    (&FOLDERID_Videos, "Vídeos", 0xE714),
];
pub fn load_favorites() {
    if s().favs_loaded {
        return;
    }
    s().favs_loaded = true;
    let f = favorites_file();
    if f.exists() && !crate::modo_foto() {
        for l in app2d::read_lines(&f) {
            let mut it = l.splitn(3, '\t');
            let (Some(g), Some(lb), Some(p)) = (it.next(), it.next(), it.next()) else { continue };
            s().favs.push(Fav { label: lb.into(), path: p.into(), glyph: u16::from_str_radix(g, 16).unwrap_or(0xE8B7) });
        }
        // issue #60: o arquivo existe = a lista é a da pessoa, mesmo vazia
        return;
    }
    for (id, label, glyph) in DEFS {
        let p = known_folder(id);
        if !p.is_empty() {
            s().favs.push(Fav { label: tr(label), path: p, glyph });
        }
    }
    let home = known_folder(&FOLDERID_Profile);
    if !home.is_empty() {
        s().favs.push(Fav { label: file_name(&home), path: home, glyph: 0xE80F });
    }
}
fn side(label: &str, path: &str, glyph: u16, header: bool) -> SideEntry {
    SideEntry { label: label.into(), path: path.into(), glyph, header, tag: -1, fav: -1, ..Default::default() }
}
// PR #343: os serviços de nuvem instalados (iCloud Drive, Google Drive para computador e OneDrive) juntos num título
// só. (rótulo, caminho, serviço: 1 OneDrive, 2 iCloud, 3 Google Drive)
fn icloud() -> Vec<(String, String, u8)> {
    let home = known_folder(&FOLDERID_Profile);
    if home.is_empty() {
        return vec![];
    }
    let root = format!("{home}\\iCloudDrive");
    if !is_dir(&root) {
        return vec![];
    }
    // a versão da Microsoft Store não instala o iCloudDrive.exe no caminho do cliente clássico
    let mut instalado = unsafe {
        use comum::windows::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
        let (mut n, mut len) = (0u32, 0u32);
        let fam = wz("AppleInc.iCloud_nzyj5cx40ttqa");
        GetPackagesByPackageFamily(pc(&fam), &mut n, None, &mut len, PWSTR::null()) == comum::windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER && n > 0
    };
    if !instalado {
        instalado = ["C:\\Program Files\\Common Files\\Apple\\Internet Services\\iCloudDrive.exe", "C:\\Program Files (x86)\\Common Files\\Apple\\Internet Services\\iCloudDrive.exe"]
            .iter()
            .any(|p| std::path::Path::new(p).exists());
    }
    if instalado { vec![("iCloud Drive".into(), root, 2)] } else { vec![] }
}
fn google_drive() -> Vec<(String, String, u8)> {
    // o Drive para computador oferece o modo streaming como unidade (rótulo "Google Drive")
    use comum::windows::Win32::System::Registry::*;
    let mut k = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\Google\\DriveFS"), 0, KEY_READ, &mut k).is_ok() };
    if !ok {
        return vec![];
    }
    unsafe {
        let _ = RegCloseKey(k);
    }
    let mut out = vec![];
    let mask = unsafe { GetLogicalDrives() };
    for d in 0..26u8 {
        if mask & (1 << d) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + d) as char);
        let rw = wz(&root);
        if unsafe { GetDriveTypeW(pc(&rw)) } != DRIVE_FIXED {
            continue;
        }
        let mut label = [0u16; 260];
        if unsafe { GetVolumeInformationW(pc(&rw), Some(&mut label), None, None, None, None).is_ok() } {
            let l = String::from_utf16_lossy(&label[..label.iter().position(|&c| c == 0).unwrap_or(0)]);
            if l.eq_ignore_ascii_case("Google Drive") {
                out.push(("Google Drive".to_string(), root, 3));
            }
        }
    }
    out
}
pub fn pastas_nuvem() -> Vec<(String, String, u8)> {
    let mut v = icloud();
    v.extend(google_drive());
    let od = known_folder(&FOLDERID_SkyDrive);
    if !od.is_empty() && std::path::Path::new(&od).exists() {
        v.push(("OneDrive".to_string(), od, 1));
    }
    v
}
fn cloud_side(label: &str, path: &str, cloud: u8) -> SideEntry {
    let mut e = side(label, path, 0xE753, false);
    e.cloud = cloud;
    e
}
fn drives(out: &mut Vec<SideEntry>, title: &str, clouds: &[(String, String, u8)]) {
    out.push(side(title, "", 0, true));
    let mut pc_ = side(&tr("Este Computador"), "", 0xE7F4, false);
    pc_.tag = VIEW_COMPUTER;
    out.push(pc_);
    let mut remotos: Vec<SideEntry> = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for d in 0..26u8 {
        if mask & (1 << d) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + d) as char);
        let rw = wz(&root);
        let t = unsafe { GetDriveTypeW(pc(&rw)) };
        if t != DRIVE_FIXED && t != DRIVE_REMOVABLE && t != DRIVE_REMOTE {
            continue;
        }
        if s().side_cloud && clouds.iter().any(|c| same_path(&c.1, &root)) {
            continue; // PR #343: a unidade do Google Drive aparece na nuvem
        }
        let label = sh_display_name(&root);
        let rede = disco_rede(&root, t);  // rclone e SSHFS se dizem fixos: vão para "Locais Remotos" também
        let e = side(if label.is_empty() { &root } else { &label }, &root, if rede { 0xE968 } else if t == DRIVE_REMOVABLE { 0xE88E } else { 0xEDA2 }, false);
        if rede { remotos.push(e) } else { out.push(e) }
    }
    // PR #343: os locais de rede salvos no Explorador (atalhos .lnk, inclusive as pastas do NetHood)
    let net = known_folder(&FOLDERID_NetHood);
    if !net.is_empty() {
        if let Ok(rd) = std::fs::read_dir(&net) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let p = format!("{net}\\{name}");
                let (lnk, label) = if e.path().is_dir() {
                    (format!("{p}\\target.lnk"), name.clone())
                } else if name.to_lowercase().ends_with(".lnk") {
                    (p.clone(), name[..name.len() - 4].to_string())
                } else {
                    continue;
                };
                let alvo = crate::thumbs::link_target(&lnk);
                if !alvo.starts_with("\\\\") || remotos.iter().any(|r| same_path(&r.path, &alvo)) {
                    continue;
                }
                remotos.push(side(&label, &alvo, 0xE968, false));
            }
        }
    }
    if !remotos.is_empty() {
        out.push(side(&tr("Locais Remotos"), "", 0, true));
        out.extend(remotos);
    }
}
pub fn build_sidebar() {
    // guarda quais seções estavam recolhidas
    let collapsed: Vec<String> = s().side.iter().filter(|e| e.header && e.collapsed).map(|e| e.label.clone()).collect();
    load_favorites();
    let mut out: Vec<SideEntry> = Vec::new();
    s().emblems.clear();
    s().recent_folder = known_folder(&FOLDERID_Recent);
    // símbolos das pastas especiais (gravados no ícone delas), mesmo fora dos favoritos
    let special: [(&GUID, u16); 10] = [(&FOLDERID_Recent, 0xE823), (&FOLDERID_CommonPrograms, 0xE71D), (&FOLDERID_Desktop, 0xE7F4), (&FOLDERID_Documents, 0xE8A5), (&FOLDERID_Downloads, 0xE896), (&FOLDERID_Pictures, 0xE91B), (&FOLDERID_Music, 0xE8D6), (&FOLDERID_Videos, 0xE714), (&FOLDERID_Profile, 0xE80F), (&FOLDERID_SkyDrive, 0xE753)];
    for (id, g) in special {
        let p = known_folder(id);
        if !p.is_empty() {
            s().emblems.push((p, g));
        }
    }
    let favs = |out: &mut Vec<SideEntry>| {
        out.push(side(&tr("Favoritos"), "", 0, true));
        for (i, f) in s().favs.iter().enumerate() {
            let mut e = side(&f.label, &f.path, f.glyph, false);
            e.fav = i as i32;
            out.push(e);
        }
    };
    if !s().tahoe && crate::leopard_theme() {
        // Leopard: FAVORITOS, DISPOSITIVOS, COMPARTILHADO e BUSCAR POR (o do Finder do 10.5), sem Etiquetas
        favs(&mut out);
        let clouds = pastas_nuvem();
        drives(&mut out, &tr("Dispositivos"), &clouds);
        if !clouds.is_empty() {
            out.push(side(&tr("Compartilhado"), "", 0, true));
            for (l, p, c) in &clouds {
                out.push(cloud_side(l, p, *c));
            }
        }
        out.push(side(&tr("Buscar Por"), "", 0, true));
        const SMART_GLYPH: [u16; 6] = [0xE823, 0xE823, 0xE823, 0xE91B, 0xE714, 0xE8A5]; // relógio ×3, imagem, filme, documento
        for k in 0..6 {
            let mut e = side(&tr(SMART_NAMES[k]), "", SMART_GLYPH[k], false);
            e.tag = VIEW_SMART + k as i32;
            out.push(e);
        }
    } else {
        favs(&mut out);
        // PR #343: os serviços de nuvem instalados juntos sob um título comum
        let clouds = pastas_nuvem();
        if s().side_cloud && !clouds.is_empty() {
            out.push(side(&tr("Armazenamento na Nuvem"), "", 0, true));
            for (l, p, c) in &clouds {
                out.push(cloud_side(l, p, *c));
            }
        }
        if s().side_drives {
            drives(&mut out, &tr("Locais"), &clouds);
        }
        if s().side_tags {
            out.push(side(&tr("Etiquetas"), "", 0, true));
            for t in 0..tags::COUNT {
                let mut e = side(&tr(tags::NAMES[t]), "", 0, false);
                e.tag_color = tags::color(t);
                e.tag = t as i32;
                out.push(e);
            }
        }
    }
    s().side = out;
    for k in 0..s().side.len() {
        if s().side[k].header && collapsed.contains(&s().side[k].label) {
            toggle_section(k);
        }
    }
    s().side_scroll = s().side_scroll.min(side_max_scroll());
    crate::invalidate();
    if !s().side_width_set {
        // largura que cabe o nome mais longo ("Este Computador", "SSD Externo...")
        let mut need = s().lay.sidebar_w;
        let tf = s().f.side.clone();
        for e in &s().side {
            if e.header || e.label.is_empty() {
                continue;
            }
            need = need.max((40.0 + text_width(&e.label, &tf) + 16.0).ceil()); // texto começa em 40; 16 de folga
        }
        // Tahoe: a barra lateral do Finder do macOS 26 tem 201 de largura (+ 8 de recuo + 1 de borda)
        s().lay.sidebar_w = (if s().tahoe { need.max(210.0) } else { need }).clamp(142.0, 220.0);
    }
}
pub fn add_favorite(path: &str, mut at: i32) {
    if !is_dir(path) {
        return; // só pastas, como no Finder
    }
    if let Some(i) = s().favs.iter().position(|f| same_path(&f.path, path)) {
        // já está: só muda de lugar
        let v = s().favs.remove(i);
        if at > i as i32 {
            at -= 1;
        }
        let n = s().favs.len() as i32;
        s().favs.insert(at.clamp(0, n) as usize, v);
        save_favorites();
        build_sidebar();
        return;
    }
    let glyph = s().emblems.iter().find(|(p, _)| same_path(p, path)).map(|x| x.1).unwrap_or(0xE8B7); // pasta comum
    let label = if path.chars().count() <= 3 { display_name(path) } else { file_name(path) };
    let n = s().favs.len() as i32;
    s().favs.insert(at.clamp(0, n) as usize, Fav { label, path: path.into(), glyph });
    save_favorites();
    build_sidebar();
}
pub fn remove_favorite(fav: i32) {
    if fav < 0 || fav as usize >= s().favs.len() {
        return;
    }
    s().favs.remove(fav as usize);
    save_favorites();
    build_sidebar();
}
/// `to` = posição de inserção antes de remover
pub fn move_favorite(from: i32, mut to: i32) {
    if from < 0 || from as usize >= s().favs.len() || to == from || to == from + 1 {
        return;
    }
    let v = s().favs.remove(from as usize);
    if to > from {
        to -= 1;
    }
    let n = s().favs.len() as i32;
    s().favs.insert(to.clamp(0, n) as usize, v);
    save_favorites();
    build_sidebar();
}
/// Ajustes do Finder (Ctrl+,; issue #60): o que aparece na barra lateral, e as duas opções globais de visualização
pub fn finder_settings() {
    let mut defs: Vec<(&GUID, Option<&str>, u16)> = DEFS.iter().map(|(g, l, i)| (*g, Some(*l), *i)).collect();
    defs.push((&FOLDERID_Profile, None, 0xE80F));
    let n = defs.len();
    let mut paths = vec![String::new(); n];
    let mut items = vec![Item::new(tr("Mostrar na barra lateral:"), 0).disabled(true)];
    for i in 0..n {
        paths[i] = known_folder(defs[i].0);
        if paths[i].is_empty() {
            continue;
        }
        let label = defs[i].1.map(tr).unwrap_or_else(|| file_name(&paths[i]));
        let on = s().favs.iter().any(|f| f.path.eq_ignore_ascii_case(&paths[i]));
        items.push(Item::new(label, 1 + i as i32).icon(defs[i].2).checked(on));
    }
    items.push(Item::sep());
    let cl = known_folder(&FOLDERID_SkyDrive);
    if !cl.is_empty() && std::path::Path::new(&cl).exists() {
        items.push(Item::new(&tr("Armazenamento na Nuvem"), 40).checked(s().side_cloud).icon(0xE753));
    }
    items.push(Item::new(tr("Locais"), 41).checked(s().side_drives).icon(0xEDA2));
    items.push(Item::new(tr("Etiquetas"), 42).checked(s().side_tags).icon(0xE8EC));
    items.push(Item::sep());
    items.push(Item::new(tr("Mostrar Arquivos Ocultos"), 50).checked(s().show_hidden).shortcut("Ctrl+Shift+."));
    items.push(Item::new(tr("Mostrar Barra de Caminho"), 51).checked(s().path_bar).shortcut("Ctrl+Alt+P"));
    items.push(Item::new(tr("Enter Abre o Item (F2 Renomeia)"), 52).checked(s().enter_abre));
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(s().hwnd, &mut wr);
    }
    let p = POINT { x: wr.left + (wr.right - wr.left) / 2 - (110.0 * s().scale) as i32, y: wr.top + (60.0 * s().scale) as i32 };
    let id = ctxmenu::show_items(s().hwnd, p, &items);
    if id >= 1 && id as usize <= n {
        let p = paths[id as usize - 1].clone();
        if let Some(k) = s().favs.iter().position(|f| f.path.eq_ignore_ascii_case(&p)) {
            s().favs.remove(k);
        } else {
            // volta no lugar dele entre os padrões (antes do primeiro padrão que vem depois dele na lista)
            let mut at = s().favs.len();
            'fora: for j in id as usize..n {
                for (k, f) in s().favs.iter().enumerate() {
                    if !paths[j].is_empty() && f.path.eq_ignore_ascii_case(&paths[j]) {
                        at = k;
                        break 'fora;
                    }
                }
            }
            let d = defs[id as usize - 1];
            let label = d.1.map(tr).unwrap_or_else(|| file_name(&p));
            s().favs.insert(at, Fav { label, path: p, glyph: d.2 });
        }
        save_favorites();
        build_sidebar();
    } else if (40..=42).contains(&id) {
        let v = match id {
            40 => &mut s().side_cloud,
            41 => &mut s().side_drives,
            _ => &mut s().side_tags,
        };
        *v = !*v;
        crate::opcoes::save_options();
        build_sidebar();
    } else if id == 50 {
        s().show_hidden = !s().show_hidden;
        crate::opcoes::save_options();
        reload();
    } else if id == 51 {
        s().path_bar = !s().path_bar;
        crate::rodape::sync_footer_h();
        crate::opcoes::save_options();
    } else if id == 52 {
        s().enter_abre = !s().enter_abre;
        crate::opcoes::save_options();
    }
    crate::invalidate();
}
