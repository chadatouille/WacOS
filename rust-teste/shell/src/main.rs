//! WacOSShell (porte em Rust de src\shell): barra de menus, Dock e painéis no estilo do macOS. Em construção: ver PORTE.md.
#![windows_subsystem = "windows"]
#![allow(dead_code)]

mod abrir;
mod previa; // prévia das janelas no Dock (issue #467)
mod ampliar;
mod verde;
mod ajudante;
mod alertas;
mod apps;
mod atalhos;
mod bloqueio;
mod atualizacao;
mod dashboard;
mod dica;
mod dialogs;
mod dock;
mod encaixe;
mod espacos;
mod foto;
mod fotojanela;
mod genio;
mod ilha;
mod espectro; // o espectro da música para o visualizador da Ilha
mod spotify; // o volume do próprio Spotify pelo painel da Ilha (UI Automation)
mod assistente;
mod indice;
mod instalados;
mod janelas;
mod jogo;
mod jogos;
mod launchpad;
mod letra;
mod menubar;
mod menus;
mod mesa;
mod mesas;
mod memoria;
mod migrar;
mod missioncontrol;
mod notarapida;
mod notificacoes;
mod palco;
mod pastas;
mod pilhas;
mod ponteiro;
mod principal;
mod progresso;
mod quicklook;
mod selos; // contadores dos apps no Dock, os da barra de tarefas do Windows (dock_contadores)
mod iphone; // bateria do iPhone pelo Apple Mobile Device Service (widget Baterias)
mod tray;
mod teclas; // atalhos de teclado escolhidos pelo usuário (issue #568)
mod anim;
mod backdrop;
mod barraicones;
mod barras;
mod boot;
mod brilho;
mod cantos;
mod central;
mod composicao;
mod leve;
mod limites;
mod liquid;
mod revelar;
mod seletor;
mod sentinela;
mod shell;
mod sobre;
mod novidades; // "Novidades do WacOS" depois de atualizar
mod siri;
mod som;
mod sombras;
mod spotlight;
mod tempo;
mod ui;
mod vidro;
mod voz;
mod widgets;

/// Pânico: com `panic = "abort"` o Shell some com 0xc0000409 e nada no log (#440). Antes de encerrar, grava a mensagem,
/// o lugar e a pilha em bin\panico.log (direto no disco: o shell.log é gravado por outra thread e não daria tempo).
fn instala_panico() {
    std::panic::set_hook(Box::new(|info| {
        use std::io::Write;
        let st = unsafe { comum::windows::Win32::System::SystemInformation::GetLocalTime() };
        let quando = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond);
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let pilha = std::backtrace::Backtrace::force_capture();
        let versao = std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("versao.txt")).ok()).unwrap_or_default();
        // a base do .exe: no PC de quem relatou não há .pdb, e a pilha sai só em endereços (endereço - base = deslocamento)
        let base = unsafe { comum::windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(|m| m.0 as usize).unwrap_or(0) };
        let txt = format!("=== {quando} pânico na thread {thread}\n{info}\nversão: {}\nbase do WacOSShell.exe: {base:#x}\n{pilha}\n\n", versao.trim().replace('\n', " / "));
        if let Ok(exe) = std::env::current_exe() {
            let p = exe.with_file_name("panico.log");
            if std::fs::metadata(&p).map(|m| m.len() > 1024 * 1024).unwrap_or(false) {
                let _ = std::fs::remove_file(&p); // não cresce sem fim
            }
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
                let _ = f.write_all(txt.as_bytes());
                let _ = f.flush();
            }
        }
        shell::log_linha(&format!("PÂNICO: {info} (detalhes em panico.log)"));
    }));
}

fn main() {
    instala_panico();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(r) = ajudante::rodar(&args) {
        std::process::exit(r);
    }
    if let Some(q) = args.iter().find_map(|a| a.strip_prefix("--teste-indice=")) {
        indice::teste(q); // só lê o indice.db salvo
        return;
    }
    if let Some(q) = args.iter().find_map(|a| a.strip_prefix("--teste-ia=")) {
        shell::load_settings();
        std::process::exit(siri::teste_ia(q)); // três perguntas pela Ilha (tempos em %TEMP%\wacos-teste-ia.txt)
    }
    if let Some(m) = args.iter().find_map(|a| a.strip_prefix("--teste-falar=")) {
        std::process::exit(voz::teste_falar(m)); // fala uma frase com a voz da nuvem (resultado em %TEMP%\wacos-teste-falar.txt)
    }
    if let Some(w) = args.iter().find_map(|a| a.strip_prefix("--teste-ouvir=")) {
        std::process::exit(voz::teste_ouvir(w)); // transcreve um WAV pela cadeia (resultado em <wav>.txt)
    }
    if let Some(out) = args.iter().find_map(|a| a.strip_prefix("--teste-spotify=")) {
        std::process::exit(spotify::teste(out));
    }
    if let Some(out) = args.iter().find_map(|a| a.strip_prefix("--foto=")) {
        std::process::exit(match foto::rodar(out, &args) {
            Ok(()) => 0,
            Err(e) => {
                let _ = std::fs::write(format!("{out}.erro.txt"), format!("{e:?}"));
                1
            }
        });
    }
    // o Shell de verdade (barras, ganchos, janelas); os módulos que faltam portar estão em pendente.rs (sem efeito)
    std::process::exit(principal::rodar(&args));
}

/// sai do Shell (devolve a barra do Windows)
pub fn quit(motivo: &str) {
    principal::quit(motivo);
}
/// reaplica a área de trabalho (o que a barra e o Dock reservam)
pub fn apply_work_area() {
    principal::apply_work_area();
}
