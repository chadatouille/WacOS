//! Contadores dos apps no Dock, os mesmos da barra de tarefas do Windows (ajuste dock_contadores, desligado por padrão).
//! O Windows não deixa outro programa ler o número que um app põe no botão dele, mas ele fica guardado em dois lugares:
//!  - apps do pacote (WhatsApp, Teams, Xbox...): o "badge" do app vai para o banco de notificações do usuário,
//!    %LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db (tabela Notification, Type = 'badge', o XML
//!    <badge value="3"/>). Lido só para leitura pelo SQLite do próprio Windows (winsqlite3.dll), numa thread, a cada 3 s;
//!  - apps com ícone na bandeja que escrevem o número no texto dele, como o Telegram ("Telegram Desktop (7532)"):
//!    o Shell já recebe esse texto (tray.rs); o número entre parênteses no fim conta.
//! Os dois valem como estão (não somem ao abrir o app, como os avisos contados no dock.rs): é o número do próprio app.
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::{dock, log, shell};

#[link(name = "winsqlite3")]
extern "system" {
    fn sqlite3_open_v2(filename: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, col: c_int) -> *const u8;
    fn sqlite3_column_int64(stmt: *mut c_void, col: c_int) -> i64;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
}
const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 1;

static BADGES: Mutex<Option<HashMap<String, i32>>> = Mutex::new(None); // AUMID em minúsculas -> número
static STARTED: AtomicBool = AtomicBool::new(false);

/// <badge value="3"/> -> 3; glifos (attention, newMessage, alert...) -> 1; "none"/"0"/sem valor -> 0
fn valor_do_badge(xml: &str) -> i32 {
    let Some(p) = xml.find("value=") else { return 0 };
    let rest = &xml[p + 6..];
    let Some(q) = rest.chars().next() else { return 0 };
    let rest = &rest[q.len_utf8()..];
    let Some(e) = rest.find(q) else { return 0 };
    let v = &rest[..e];
    if v.is_empty() || ["none", "available", "unavailable", "away", "busy"].contains(&v) {
        return 0;
    }
    if v.as_bytes()[0].is_ascii_digit() {
        return v.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<i64>().unwrap_or(0).min(1_000_000) as i32;
    }
    1
}

fn texto(p: *const u8) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p as *const c_char) }.to_string_lossy().into_owned()
}

fn ler(db: &str) -> HashMap<String, i32> {
    let mut out = HashMap::new();
    let Ok(path) = CString::new(db) else { return out };
    unsafe {
        let mut h: *mut c_void = std::ptr::null_mut();
        if sqlite3_open_v2(path.as_ptr(), &mut h, SQLITE_OPEN_READONLY, std::ptr::null()) != SQLITE_OK {
            if !h.is_null() {
                sqlite3_close(h);
            }
            return out;
        }
        sqlite3_busy_timeout(h, 300);
        let ft = comum::windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        let agora = (ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64;
        // um badge por app: o mais recente vence (a lista vai do mais antigo ao mais novo)
        let q = c"SELECT h.PrimaryId, CAST(n.Payload AS TEXT), IFNULL(n.ExpiryTime, 0) FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Type = 'badge' ORDER BY n.ArrivalTime";
        let mut st: *mut c_void = std::ptr::null_mut();
        if sqlite3_prepare_v2(h, q.as_ptr(), -1, &mut st, std::ptr::null_mut()) == SQLITE_OK {
            while sqlite3_step(st) == SQLITE_ROW {
                let id = texto(sqlite3_column_text(st, 0)).to_lowercase();
                let expira = sqlite3_column_int64(st, 2);
                let v = if expira > 0 && expira < agora { 0 } else { valor_do_badge(&texto(sqlite3_column_text(st, 1))) };
                if !id.is_empty() {
                    out.insert(id, v);
                }
            }
            sqlite3_finalize(st);
        }
        sqlite3_close(h);
    }
    out
}

fn laco() {
    let db = std::env::var("LOCALAPPDATA").map(|l| format!("{l}\\Microsoft\\Windows\\Notifications\\wpndatabase.db")).unwrap_or_default();
    let mut avisou = false;
    loop {
        if shell::setting("dock_contadores", "0") == "1" && !db.is_empty() {
            let novo = ler(&db);
            let n = novo.len();
            let mudou = {
                let mut g = BADGES.lock().unwrap();
                let mudou = g.as_ref() != Some(&novo);
                if mudou {
                    *g = Some(novo);
                }
                mudou
            };
            if mudou {
                shell::na_interface(Box::new(dock::badges_changed));
            }
            if !avisou {
                avisou = true;
                log!("contadores: lendo os badges dos apps ({n})");
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

/// o badge do app do pacote (banco de notificações do Windows); 0 = nenhum
pub fn do_app(aumid: &str) -> i32 {
    if !STARTED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(laco);
    }
    BADGES.lock().unwrap().as_ref().and_then(|m| m.get(&aumid.to_lowercase()).copied()).unwrap_or(0)
}

/// "Telegram Desktop (7532)" -> 7532: o número entre parênteses no fim do texto (espaços e pontos de milhar valem)
pub fn do_texto(tip: &str) -> i32 {
    let c: Vec<char> = tip.chars().collect();
    let Some(f) = c.iter().rposition(|&x| x == ')') else { return 0 };
    let Some(a) = c[..f].iter().rposition(|&x| x == '(') else { return 0 };
    if f - a < 2 || f - a > 12 {
        return 0;
    }
    let mut n: i64 = 0;
    let mut algum = false;
    for &ch in &c[a + 1..f] {
        if let Some(d) = ch.to_digit(10) {
            n = n * 10 + d as i64;
            algum = true;
        } else if [' ', '\u{A0}', '\u{202F}', '.', ','].contains(&ch) {
            continue;
        } else {
            return 0;
        }
    }
    if algum { n.min(1_000_000) as i32 } else { 0 }
}
