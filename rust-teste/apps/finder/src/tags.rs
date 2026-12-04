//! tags.cpp: etiquetas coloridas, como no Finder. Ficam gravadas no próprio arquivo, num fluxo alternativo do NTFS
//! ("arquivo:Arquivos.Etiquetas"), o equivalente aos atributos estendidos do Mac. Gravar o fluxo mudaria a data de
//! modificação; as datas originais são restauradas. Um índice em %APPDATA%\Arquivos\etiquetas.txt guarda onde há
//! etiquetas, para a barra lateral listar todos os itens de uma cor sem varrer o disco.
//! Onde o fluxo não pode ser gravado (a raiz do disco do sistema, que só o administrador altera; discos de rede; discos
//! FUSE como rclone e SSHFS), a etiqueta fica só no índice, marcada com um "\t*" no fim da linha.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Storage::FileSystem::*;
use comum::{pc, wz, Global};

pub const COUNT: usize = 7;
pub const NAMES: [&str; COUNT] = ["Vermelho", "Laranja", "Amarelo", "Verde", "Azul", "Roxo", "Cinza"];
static COLORS: Global<[u32; COUNT]> = Global::new([0xFF453A, 0xFF9F0A, 0xFFD60A, 0x30D158, 0x0A84FF, 0xBF5AF2, 0x98989D]);
/// Tahoe: as cores do sistema do macOS 26 são mais vivas (claro/escuro)
pub fn tema(tahoe: bool, dark: bool) {
    const SEQ: [u32; COUNT] = [0xFF453A, 0xFF9F0A, 0xFFD60A, 0x30D158, 0x0A84FF, 0xBF5AF2, 0x98989D];
    const TH: [[u32; COUNT]; 2] = [[0xFF383C, 0xFF8D28, 0xFFCC00, 0x34C759, 0x0088FF, 0xCB30E0, 0x8E8E93], [0xFF4245, 0xFF9230, 0xFFD600, 0x30D158, 0x0091FF, 0xDB34F2, 0x98989D]];
    *COLORS.get() = if tahoe { TH[dark as usize] } else { SEQ };
}
pub fn color(i: usize) -> u32 {
    COLORS.get()[i]
}
/// caminho em minúsculas -> (máscara, caminho original, só no índice); Read roda também fora da thread da interface
struct Item {
    mask: u32,
    path: String,
    so_indice: bool,
}
static INDEX: Mutex<Option<BTreeMap<String, Item>>> = Mutex::new(None);
fn index_file() -> std::path::PathBuf {
    let d = std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("Arquivos");
    let _ = std::fs::create_dir_all(&d);
    d.join("etiquetas.txt")
}
fn with_index<R>(f: impl FnOnce(&mut BTreeMap<String, Item>) -> R) -> R {
    let mut g = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(|| {
        let mut m = BTreeMap::new();
        for l in comum::app2d::read_lines(&index_file()) {
            if let Some((n, p)) = l.split_once('\t') {
                let (p, so) = match p.strip_suffix("\t*") {
                    Some(p) => (p, true),
                    None => (p, false),
                };
                m.insert(p.to_lowercase(), Item { mask: n.trim().parse().unwrap_or(0), path: p.to_string(), so_indice: so });
            }
        }
        m
    });
    f(m)
}
fn save_index(m: &BTreeMap<String, Item>) {
    let l: Vec<String> = m.values().filter(|v| v.mask != 0).map(|v| format!("{}\t{}{}", v.mask, v.path, if v.so_indice { "\t*" } else { "" })).collect();
    comum::app2d::write_lines(&index_file(), &l);
}
/// só discos locais NTFS de verdade (fluxos em rede são lentos ou não existem; discos FUSE, como o rclone, se dizem
/// fixos mas não têm fluxos: a resposta fica guardada por letra)
fn supported(path: &str) -> bool {
    let b = path.as_bytes();
    if b.len() < 3 || b[1] != b':' {
        return false;
    }
    let root = wz(&format!("{}:\\", b[0] as char));
    let t = unsafe { GetDriveTypeW(pc(&root)) };
    if !(t == 3 || t == 2) {
        // DRIVE_FIXED, DRIVE_REMOVABLE
        return false;
    }
    static FUSE: [AtomicU8; 26] = [const { AtomicU8::new(0) }; 26]; // 0 = não sei, 1 = FUSE, 2 = normal
    let d = (b[0].to_ascii_uppercase() as usize).wrapping_sub(b'A' as usize);
    if d >= 26 {
        return false;
    }
    if FUSE[d].load(Ordering::Relaxed) == 0 {
        let mut fs = [0u16; 64];
        unsafe {
            let _ = GetVolumeInformationW(pc(&root), None, None, None, None, Some(&mut fs));
        }
        let n = fs.iter().position(|&c| c == 0).unwrap_or(0);
        let nome = String::from_utf16_lossy(&fs[..n]).to_uppercase();
        FUSE[d].store(if nome.starts_with("FUSE") { 1 } else { 2 }, Ordering::Relaxed);
    }
    FUSE[d].load(Ordering::Relaxed) == 2
}
/// etiqueta guardada só no índice (0 se não houver)
fn so_indice(path: &str) -> u32 {
    with_index(|m| m.get(&path.to_lowercase()).filter(|v| v.so_indice).map(|v| v.mask).unwrap_or(0))
}
/// máscara de bits (bit n = etiqueta n)
pub fn read(path: &str) -> u32 {
    if !supported(path) {
        return so_indice(path);
    }
    match std::fs::read(format!("{path}:Arquivos.Etiquetas")) {
        Ok(b) => String::from_utf8_lossy(&b).trim().parse::<u32>().unwrap_or(0) & ((1 << COUNT) - 1),
        Err(_) => so_indice(path),
    }
}
/// sem fluxo: grava só no índice
fn write_so_indice(path: &str, mask: u32) -> bool {
    with_index(|m| {
        if mask != 0 {
            m.insert(path.to_lowercase(), Item { mask, path: path.into(), so_indice: true });
        } else {
            m.remove(&path.to_lowercase());
        }
        save_index(m);
    });
    true
}
/// preserva as datas do arquivo
pub fn write(path: &str, mask: u32) -> bool {
    if !supported(path) {
        return std::path::Path::new(path).exists() && write_so_indice(path, mask);
    }
    let pw = wz(path);
    unsafe {
        let main = CreateFileW(pc(&pw), (FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES).0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok();
        let (mut c, mut a, mut m) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let have = main.map(|h| GetFileTime(h, Some(&mut c), Some(&mut a), Some(&mut m)).is_ok()).unwrap_or(false);
        let stream = format!("{path}:Arquivos.Etiquetas");
        let ok = if mask == 0 {
            match std::fs::remove_file(&stream) {
                Ok(_) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            }
        } else {
            std::fs::write(&stream, mask.to_string()).is_ok()
        };
        if let Some(h) = main {
            if have {
                let _ = SetFileTime(h, Some(&c), Some(&a), Some(&m));
            }
            let _ = CloseHandle(h);
        }
        if !ok {
            // a raiz do disco do sistema (só o administrador altera) e afins: fica só no índice
            return write_so_indice(path, mask);
        }
    }
    with_index(|m| {
        if mask != 0 {
            m.insert(path.to_lowercase(), Item { mask, path: path.into(), so_indice: false });
        } else {
            m.remove(&path.to_lowercase());
        }
        save_index(m);
    });
    true
}
/// todos os itens com a etiqueta (pelo índice), conferindo no próprio arquivo
pub fn tagged(tag: usize) -> Vec<String> {
    let lista: Vec<(String, u32, String, bool)> = with_index(|m| m.iter().map(|(k, v)| (k.clone(), v.mask, v.path.clone(), v.so_indice)).collect());
    let mut out = Vec::new();
    let mut mudancas: Vec<(String, u32)> = Vec::new();
    for (k, mask, path, so) in lista {
        // só no índice: nada a conferir no arquivo (e um disco de rede desligado não deve travar a lista)
        let real = if so { mask } else if std::path::Path::new(&path).exists() { read(&path) } else { 0 };
        if real != mask {
            mudancas.push((k, real));
        }
        if real & (1 << tag) != 0 {
            out.push(path);
        }
    }
    if !mudancas.is_empty() {
        with_index(|m| {
            for (k, real) in mudancas {
                if real == 0 {
                    m.remove(&k);
                } else if let Some(v) = m.get_mut(&k) {
                    v.mask = real;
                }
            }
            save_index(m);
        });
    }
    out
}
