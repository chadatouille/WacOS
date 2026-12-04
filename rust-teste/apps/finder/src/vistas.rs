//! main.cpp (3ª parte): visões especiais (etiquetas, Este Computador, Lixeira, "Buscar por" do Leopard), a busca no
//! computador, voltar/avançar, as colunas, abrir, renomear, desfazer e nova pasta.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::Ordering;

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::System::Diagnostics::Debug::MessageBeep;
use comum::windows::Win32::System::Com::*;
use comum::windows::Win32::System::SystemInformation::GetTickCount;
use comum::windows::Win32::UI::Shell::Common::*;
use comum::windows::Win32::UI::Shell::PropertiesSystem::*;
use comum::windows::Win32::UI::Shell::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;

use crate::base::*;
use crate::estado::*;
use crate::pasta::*;
use crate::{search, tags, thumbs};

pub fn load_tag_items() {
    s().all.clear();
    let tv = s().tag_view;
    if tv == VIEW_TRASH {
        load_trash();
        return;
    }
    if (VIEW_SMART..VIEW_SMART + 6).contains(&tv) {
        // Leopard, "Buscar por": a busca pronta no índice
        let mut v = Vec::new();
        search::smart(tv - VIEW_SMART, 400, &mut |p: &str| {
            if let Some(e) = entry_from_path(p) {
                v.push(e);
            }
            true
        });
        s().all = v;
        return;
    }
    if tv == VIEW_COMPUTER {
        // discos fixos, removíveis e de rede, na ordem das letras
        let drives = unsafe { comum::windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        for d in 0..26 {
            if drives & (1 << d) == 0 {
                continue;
            }
            let root = format!("{}:\\", (b'A' + d as u8) as char);
            let rw = wz(&root);
            let t = unsafe { comum::windows::Win32::Storage::FileSystem::GetDriveTypeW(pc(&rw)) };
            if ![2, 3, 4, 5].contains(&t) {
                continue; // removível, fixo, rede, CD
            }
            let Some(mut e) = entry_from_path(&root) else { continue };
            e.name = display_name(&root);
            e.label = e.name.clone();
            e.remote = disco_rede(&root, t);
            e.path = root;
            s().all.push(e);
        }
        return;
    }
    for p in tags::tagged(tv as usize) {
        if let Some(e) = entry_from_path(&p) {
            s().all.push(e);
        }
    }
}
pub fn refresh_tag_view() {
    let sel: HashSet<String> = s().items.iter().filter(|e| e.sel).map(|e| e.path.clone()).collect();
    load_tag_items();
    s().items.clear();
    apply_filter();
    for e in s().items.iter_mut() {
        e.sel = sel.contains(&e.path);
    }
    crate::invalidate();
}
// No histórico (Voltar/Avançar) também a Lixeira, as etiquetas e Este Computador, que não têm caminho: antes, ao
// abrir uma pasta da Lixeira, Voltar ia para a pasta de antes dela, e não para a Lixeira (#463).
const VISAO_HIST: &str = "\u{1F}visao:";
pub fn onde() -> String {
    if !s().folder.is_empty() {
        s().folder.clone()
    } else if s().tag_view >= 0 {
        format!("{VISAO_HIST}{}", s().tag_view)
    } else {
        String::new()
    }
}
pub fn visao_do_hist(h: &str) -> i32 {
    h.strip_prefix(VISAO_HIST).and_then(|n| n.parse().ok()).unwrap_or(-1)
}
pub fn navigate_tag(t: i32) {
    navigate_tag_ex(t, true)
}
pub fn navigate_tag_ex(t: i32, push: bool) {
    if s().rename_idx >= 0 {
        end_rename(false);
    }
    if push {
        let o = onde();
        if !o.is_empty() && visao_do_hist(&o) != t {
            s().back.push(o);
            s().fwd.clear();
        }
    }
    unsafe {
        if s().notify_id != 0 {
            let _ = SHChangeNotifyDeregister(s().notify_id);
            s().notify_id = 0;
        }
    }
    s().tag_view = t;
    s().searching = false;
    s().search_busy = false;
    crate::busca::bump_search_gen();
    s().folder.clear();
    s().col_trail.clear();
    s().child_path.clear();
    s().search.set_text("", false);
    s().search_focus = false;
    s().gen += 1;
    thumbs::set_generation(s().gen);
    release_images();
    load_tag_items();
    s().items.clear();
    apply_filter();
    set_scroll(0.0);
    s().focus = -1;
    s().anchor = -1;
    if s().view == View::Gallery && !s().items.is_empty() {
        select_only(0);
    }
    if t == VIEW_TRASH && !s().hwnd.0.is_null() {
        // itens entrando e saindo da Lixeira atualizam a janela
        unsafe {
            if let Ok(pidl) = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None) {
                let ne = SHChangeNotifyEntry { pidl, fRecursive: FALSE };
                s().notify_id = SHChangeNotifyRegister(s().hwnd, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery, SHCNE_ALLEVENTS.0 as i32, crate::WM_APP_CHANGE, 1, &ne);
                CoTaskMemFree(Some(pidl as *const c_void));
            }
        }
    }
    crate::set_title();
    crate::invalidate();
}

pub fn go_back() {
    if s().searching {
        crate::busca::exit_search(); // voltar sai da busca
        return;
    }
    let Some(to) = s().back.pop() else { return };
    let from = onde();
    if !from.is_empty() {
        s().fwd.push(from.clone());
    }
    let v = visao_do_hist(&to);
    if v >= 0 {
        navigate_tag_ex(v, false);
    } else if visao_do_hist(&from) >= 0 || from.is_empty() {
        navigate(&to, false, "", false);
    } else {
        navigate(&to, false, &file_name(&from), false);
    }
}
pub fn go_forward() {
    let Some(to) = s().fwd.pop() else { return };
    let f = onde();
    if !f.is_empty() {
        s().back.push(f);
    }
    let v = visao_do_hist(&to);
    if v >= 0 {
        navigate_tag_ex(v, false);
    } else {
        navigate(&to, false, "", false);
    }
}
pub fn go_up() {
    let p = parent(&s().folder);
    if !p.is_empty() {
        let n = file_name(&s().folder);
        navigate(&p, true, &n, false);
    }
}
/// Colunas: a pasta `i` da coluna ativa passa a ser a nova coluna ativa, à direita.
pub fn column_enter(i: i32, select_first: bool) {
    if i < 0 || i as usize >= s().items.len() || !s().items[i as usize].dir {
        return;
    }
    let target = s().items[i as usize].path.clone();
    let c = Column { folder: s().folder.clone(), open: target.clone(), items: s().items.clone(), scroll: s().scroll };
    s().col_trail.push(c);
    navigate(&target, true, "", true);
    if select_first && !s().items.is_empty() {
        select_only(0);
    }
}
/// Colunas: volta a ativar a coluna k da esquerda, selecionando `select_path` nela.
pub fn column_activate(k: usize, select_path: &str) {
    if k >= s().col_trail.len() {
        return;
    }
    let t = s().col_trail[k].clone();
    s().col_trail.truncate(k);
    navigate(&t.folder, true, "", true);
    let m = t.scroll.min(max_scroll());
    s().scroll = m;
    s().scroll_target = m;
    if let Some(i) = s().items.iter().position(|e| same_path(&e.path, select_path)) {
        select_only(i as i32);
    }
}
pub fn column_left() {
    if let Some(c) = s().col_trail.last().cloned() {
        column_activate(s().col_trail.len() - 1, &c.open);
    }
}
/// Conteúdo da pasta mostrada à direita da coluna ativa (lido uma vez e guardado).
pub fn child_items(path: &str) -> Vec<Entry> {
    if !same_path(path, &s().child_path) {
        s().child_items = read_entries(path);
        s().child_path = path.into();
    }
    s().child_items.clone()
}
pub fn open(i: i32) {
    if i < 0 || i as usize >= s().items.len() {
        return;
    }
    let e = s().items[i as usize].clone();
    if s().pick.on && !e.dir {
        crate::escolher::picker_accept(i);
        return;
    }
    if e.dir {
        if s().view == View::Columns {
            column_enter(i, false); // nas colunas, a pasta abre na coluna seguinte
        } else {
            navigate(&e.path, true, "", false);
        }
        return;
    }
    if thumbs::ext(&e.path) == "lnk" {
        // atalho para pasta abre aqui mesmo
        let t = thumbs::link_target(&e.path);
        if !t.is_empty() && is_dir(&t) {
            navigate(&t, true, "", false);
            return;
        }
    }
    if crate::modo_foto() {
        return;
    }
    // issue #478: o app do "Sempre Abrir Com" (guardado pelo WacOS) vem antes de tudo
    let ext = format!(".{}", thumbs::ext(&e.path));
    if crate::abrircom::abrir(s().hwnd, &e.path, &ext) {
        return;
    }
    // áudio: no Música (como no Mac), não no Media Player
    let x = thumbs::ext(&e.path);
    if ["mp3", "m4a", "flac", "wav", "aac", "ogg", "wma", "aif", "aiff"].contains(&x.as_str()) {
        let m = exe_dir().join("WacOSMusic.exe");
        if m.exists() {
            shell_open(&m.to_string_lossy(), Some(&format!("\"{}\"", e.path)));
            return;
        }
    }
    let (p, d) = (wz(&e.path), wz(&s().folder));
    unsafe {
        ShellExecuteW(s().hwnd, PCWSTR::null(), pc(&p), PCWSTR::null(), pc(&d), SW_SHOWNORMAL);
    }
}
pub fn open_selection() {
    let sel: Vec<i32> = (0..s().items.len() as i32).filter(|&i| s().items[i as usize].sel).collect();
    if let Some(&i) = sel.iter().find(|&&i| s().items[i as usize].dir) {
        open(i); // uma pasta: entra nela
        return;
    }
    for i in sel {
        open(i);
    }
}

// ---- renomear e nova pasta
pub fn start_rename(i: i32) {
    if i < 0 || i as usize >= s().items.len() {
        return;
    }
    select_only(i);
    s().rename_idx = i;
    let e = s().items[i as usize].clone();
    let n = e.label.clone(); // atalhos: edita sem o ".lnk"
    s().rename.set_text(&n, false);
    let nu: Vec<u16> = n.encode_utf16().collect();
    let dot = nu.iter().rposition(|&c| c == '.' as u16);
    let end = match dot {
        Some(d) if !e.dir && d > 0 => d as i32,
        _ => nu.len() as i32,
    };
    s().rename.select(0, end); // nome sem extensão
    s().caret_on = true;
    crate::set_timer(crate::T_CARET, 530);
    crate::invalidate();
}
#[derive(Clone)]
pub enum UndoOp {
    /// Lixeira: os originais
    Trash(Vec<String>),
    /// renomear: (novo, antigo)
    Rename(String, String),
}
pub fn push_undo(op: UndoOp) {
    s().undo.push(op);
    if s().undo.len() > 30 {
        s().undo.remove(0);
    }
}
pub fn end_rename(commit: bool) {
    if s().rename_idx < 0 {
        return;
    }
    let i = s().rename_idx as usize;
    s().rename_idx = -1;
    let mut nn = s().rename.string().trim().to_string();
    if commit && i < s().items.len() && !nn.is_empty() && nn != s().items[i].label {
        let e = s().items[i].clone();
        if e.label != e.name {
            nn += &e.name[e.label.len()..]; // devolve o ".lnk"
        }
        if nn.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            flash(&tr("Um nome não pode conter \\ / : * ? \" < > |"));
        } else {
            let novo = join(&parent(&e.path), &nn);
            match std::fs::rename(&e.path, &novo) {
                Ok(_) => {
                    push_undo(UndoOp::Rename(novo, e.path.clone()));
                    s().select_after_reload = nn;
                    reload();
                }
                Err(er) => flash(&format!("{}{})", tr("Não foi possível renomear (erro "), er.raw_os_error().unwrap_or(0))),
            }
        }
    }
    if !s().search_focus {
        crate::kill_timer(crate::T_CARET);
    }
    crate::invalidate();
}
/// depois de excluir: os que sumiram foram para a Lixeira (Shift: permanente, sem volta)
pub fn record_trash(paths: &[String]) {
    if app2d::key_down(comum::windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0) {
        return;
    }
    let gone: Vec<String> = paths.iter().filter(|p| !std::path::Path::new(p).exists()).cloned().collect();
    if !gone.is_empty() {
        push_undo(UndoOp::Trash(gone));
        // PR #338: o som do Mac ao mover para o Lixo (uma vez por operação; o apagar definitivo sai acima)
        if let Some(root) = exe_dir().parent() {
            let p = wz(&root.join("sons").join("mac").join("move_to_trash.wav").to_string_lossy());
            use comum::windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
            unsafe {
                let _ = PlaySoundW(pc(&p), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
            }
        }
    }
}
/// Procura na Lixeira os itens que vieram de `originals` (o mais recente de cada) e usa o "Restaurar" do Windows neles
pub fn restore_from_bin(originals: &[String]) -> usize {
    let want: HashSet<String> = originals.iter().map(|o| o.to_lowercase()).collect();
    let mut best: HashMap<String, (u64, *mut ITEMIDLIST)> = HashMap::new();
    unsafe {
        let (mut k_from, mut k_date) = (PROPERTYKEY::default(), PROPERTYKEY::default());
        if PSGetPropertyKeyFromName(w!("System.Recycle.DeletedFrom"), &mut k_from).is_err() || PSGetPropertyKeyFromName(w!("System.Recycle.DateDeleted"), &mut k_date).is_err() {
            return 0;
        }
        let Ok(bin) = SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) else { return 0 };
        let Ok(en) = bin.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return 0 };
        loop {
            let mut it = [None];
            if en.Next(&mut it, None).is_err() {
                break;
            }
            let Some(it) = it[0].take() else { break };
            let Ok(i2) = it.cast::<IShellItem2>() else { continue };
            let (Ok(from), Ok(name)) = (i2.GetString(&k_from), it.GetDisplayName(SIGDN_PARENTRELATIVEEDITING)) else { continue };
            let key = join(&from_w(from.as_wide()), &from_w(name.as_wide())).to_lowercase();
            CoTaskMemFree(Some(from.0 as *const c_void));
            CoTaskMemFree(Some(name.0 as *const c_void));
            let t = i2.GetFileTime(&k_date).map(|f| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).unwrap_or(0);
            if want.contains(&key) && best.get(&key).map(|b| t > b.0).unwrap_or(true) {
                if let Ok(p) = SHGetIDListFromObject(&it) {
                    if let Some(old) = best.insert(key, (t, p)) {
                        CoTaskMemFree(Some(old.1 as *const c_void));
                    }
                }
            }
        }
        if best.is_empty() {
            return 0;
        }
        let ids: Vec<*const ITEMIDLIST> = best.values().map(|v| v.1 as *const _).collect();
        let mut done = 0;
        if let Ok(arr) = SHCreateShellItemArrayFromIDLists(&ids) {
            if let Ok(cm) = arr.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject) {
                if let Ok(m) = CreatePopupMenu() {
                    if cm.QueryContextMenu(m, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
                        let ci = CMINVOKECOMMANDINFOEX {
                            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                            fMask: crate::CMIC_MASK_UNICODE | crate::CMIC_MASK_FLAG_NO_UI,
                            hwnd: s().hwnd,
                            lpVerb: s!("undelete"),
                            lpVerbW: w!("undelete"),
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
        for v in best.values() {
            CoTaskMemFree(Some(v.1 as *const c_void));
        }
        done
    }
}
/// Desfazer (Ctrl+Z), como no Finder: traz de volta o que foi para a Lixeira (no mesmo lugar) e desfaz renomear.
pub fn undo() {
    if s().rename_idx >= 0 {
        return; // no campo de nome, Ctrl+Z é do texto
    }
    let Some(op) = s().undo.pop() else {
        unsafe {
            let _ = MessageBeep(MB_OK);
        }
        return;
    };
    match op {
        UndoOp::Rename(now, before) => {
            if std::fs::rename(&now, &before).is_ok() {
                s().select_after_reload = file_name(&before);
                reload();
            } else {
                flash(&tr("Não foi possível desfazer o novo nome"));
            }
        }
        UndoOp::Trash(orig) => {
            if restore_from_bin(&orig) == 0 {
                flash(&tr("Os itens não estão mais na Lixeira"));
                return;
            }
            if orig.len() == 1 && same_path(&parent(&orig[0]), &s().folder) {
                s().select_after_reload = file_name(&orig[0]);
            }
            reload();
        }
    }
}
pub fn new_folder() {
    let base = tr("Nova pasta");
    let mut name = base.clone();
    let mut k = 2;
    while std::path::Path::new(&join(&s().folder, &name)).exists() {
        name = format!("{base} {k}");
        k += 1;
    }
    if let Err(e) = std::fs::create_dir(join(&s().folder, &name)) {
        flash(&format!("{}{})", tr("Não foi possível criar a pasta (erro "), e.raw_os_error().unwrap_or(0)));
        return;
    }
    s().search.set_text("", false);
    s().select_after_reload = name;
    s().rename_after_reload = true;
    reload();
}
#[allow(unused)]
fn _uso() {
    let _ = unsafe { GetTickCount() };
    let _ = Ordering::Relaxed;
}
