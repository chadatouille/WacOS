//! Bateria do iPhone pelo Apple Mobile Device Service (o usbmuxd que vem com o iTunes / Apple Devices, em 127.0.0.1:27015),
//! com o iPhone no cabo ou em "Sincronizar via Wi-Fi". O mesmo caminho do libimobiledevice, sem ele: pede ao serviço a
//! lista de aparelhos e o pareamento que ele guarda, abre o lockdownd do aparelho (porta 62078), inicia a sessão, liga o
//! TLS com o certificado do pareamento (SChannel) e lê o domínio com.apple.mobile.battery. Sem o serviço ou sem
//! aparelho, devolve uma lista vazia. Bloqueia (rede): chamar fora da thread da interface.
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use comum::windows::core::*;
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Security::Authentication::Identity::*;
use comum::windows::Win32::Security::Credentials::SecHandle;
use comum::windows::Win32::Security::Cryptography::*;

use crate::log;

pub struct Bateria {
    pub nome: String,
    pub pct: i32,
    pub carregando: bool,
}

// ---- plist XML (só o necessário: montar dicionários simples e achar o valor de uma chave)
fn esc(v: &str) -> String {
    v.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
fn s(v: &str) -> String {
    format!("<string>{}</string>", esc(v))
}
fn i(v: i64) -> String {
    format!("<integer>{v}</integer>")
}
fn plist(kv: &[(&str, String)]) -> String {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n");
    for (k, v) in kv {
        x += &format!("<key>{k}</key>{v}\n");
    }
    x + "</dict>\n</plist>\n"
}
fn unesc(v: &str) -> String {
    v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
/// valor da chave `key` a partir de `from`: o texto do elemento seguinte ("true"/"false" para <true/>/<false/>)
fn val(x: &str, key: &str, from: usize) -> String {
    let tag = format!("<key>{key}</key>");
    let Some(k) = x.get(from..).and_then(|r| r.find(&tag)).map(|p| p + from) else { return String::new() };
    let rest = &x[k + tag.len()..];
    let Some(p) = rest.find('<') else { return String::new() };
    let Some(e) = rest[p..].find('>').map(|e| e + p) else { return String::new() };
    let name = &rest[p + 1..e];
    if let Some(n) = name.strip_suffix('/') {
        return n.to_string();
    }
    match rest[e..].find(&format!("</{name}>")) {
        Some(c) => unesc(&rest[e + 1..e + c]),
        None => String::new(),
    }
}
fn b64(text: &str) -> Vec<u8> {
    let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    decode(&clean, CRYPT_STRING_BASE64)
}
fn pem(text: &[u8]) -> Vec<u8> {
    decode(text, CRYPT_STRING_BASE64HEADER)
}
fn decode(src: &[u8], fl: CRYPT_STRING) -> Vec<u8> {
    let mut n = 0u32;
    unsafe {
        if CryptStringToBinaryA(src, fl, None, &mut n, None, None).is_err() {
            return Vec::new();
        }
        let mut out = vec![0u8; n as usize];
        if CryptStringToBinaryA(src, fl, Some(out.as_mut_ptr()), &mut n, None, None).is_err() {
            return Vec::new();
        }
        out.truncate(n as usize);
        out
    }
}

// ---- usbmuxd: cabeçalho de 16 bytes (tamanho, versão 1, mensagem 8 = plist, etiqueta), little-endian
fn mux_open() -> Option<TcpStream> {
    let s = TcpStream::connect_timeout(&"127.0.0.1:27015".parse().ok()?, Duration::from_secs(3)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(8)));
    Some(s)
}
fn mux_send(s: &mut TcpStream, body: &str) -> bool {
    let mut h = Vec::with_capacity(16 + body.len());
    for v in [(16 + body.len()) as u32, 1, 8, 1] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    h.extend_from_slice(body.as_bytes());
    s.write_all(&h).is_ok()
}
fn mux_recv(s: &mut TcpStream) -> Option<String> {
    let mut h = [0u8; 16];
    s.read_exact(&mut h).ok()?;
    let n = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize;
    if !(16..=4 << 20).contains(&n) {
        return None;
    }
    let mut b = vec![0u8; n - 16];
    s.read_exact(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}
fn mux_ask(kv: &[(&str, String)]) -> String {
    let mut all = kv.to_vec();
    all.push(("ClientVersionString", s("WacOS")));
    all.push(("ProgName", s("WacOS")));
    let Some(mut k) = mux_open() else { return String::new() };
    if !mux_send(&mut k, &plist(&all)) {
        return String::new();
    }
    mux_recv(&mut k).unwrap_or_default()
}

// ---- TLS (SChannel) por cima do túnel até o lockdownd
struct Tls {
    cred: SecHandle,
    ctx: SecHandle,
    have_cred: bool,
    have_ctx: bool,
    inb: Vec<u8>,
    plain: Vec<u8>,
    sizes: SecPkgContext_StreamSizes,
}
impl Drop for Tls {
    fn drop(&mut self) {
        unsafe {
            if self.have_ctx {
                let _ = DeleteSecurityContext(&self.ctx);
            }
            if self.have_cred {
                let _ = FreeCredentialsHandle(&self.cred);
            }
        }
    }
}
impl Tls {
    fn new() -> Tls {
        Tls { cred: SecHandle::default(), ctx: SecHandle::default(), have_cred: false, have_ctx: false, inb: Vec::new(), plain: Vec::new(), sizes: SecPkgContext_StreamSizes::default() }
    }
    unsafe fn handshake(&mut self, s: &mut TcpStream, cert: *mut CERT_CONTEXT) -> bool {
        let mut certs = [cert];
        let sc = SCHANNEL_CRED {
            dwVersion: SCHANNEL_CRED_VERSION,
            cCreds: 1,
            paCred: certs.as_mut_ptr(),
            grbitEnabledProtocols: SP_PROT_TLS1_2_CLIENT,
            dwFlags: SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_CRED_NO_SERVERNAME_CHECK,
            ..Default::default()
        };
        if let Err(e) = AcquireCredentialsHandleW(PCWSTR::null(), UNISP_NAME_W, SECPKG_CRED_OUTBOUND, None, Some(&sc as *const _ as *const c_void), None, None, &mut self.cred, None) {
            log!("iphone: credencial TLS recusada ({e})");
            return false;
        }
        self.have_cred = true;
        let flags = ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY | ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM | ISC_REQ_USE_SUPPLIED_CREDS | ISC_REQ_MANUAL_CRED_VALIDATION;
        let (mut first, mut need_recv) = (true, false);
        for _ in 0..40 {
            if need_recv {
                let mut buf = [0u8; 16384];
                match s.read(&mut buf) {
                    Ok(n) if n > 0 => self.inb.extend_from_slice(&buf[..n]),
                    _ => {
                        log!("iphone: o aparelho fechou o TLS");
                        return false;
                    }
                }
            }
            let mut ib = [SecBuffer { cbBuffer: self.inb.len() as u32, BufferType: SECBUFFER_TOKEN, pvBuffer: self.inb.as_mut_ptr() as *mut c_void }, SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_EMPTY, pvBuffer: std::ptr::null_mut() }];
            let id = SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: 2, pBuffers: ib.as_mut_ptr() };
            let mut ob = [SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_TOKEN, pvBuffer: std::ptr::null_mut() }];
            let mut od = SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: 1, pBuffers: ob.as_mut_ptr() };
            let mut attr = 0u32;
            let ctx_in = self.ctx;
            let st = InitializeSecurityContextW(
                Some(&self.cred),
                if first { None } else { Some(&ctx_in) },
                None,
                flags,
                0,
                0,
                if first { None } else { Some(&id) },
                0,
                Some(&mut self.ctx),
                Some(&mut od),
                &mut attr,
                None,
            );
            if first {
                self.have_ctx = true;
            }
            first = false;
            if st == SEC_E_INCOMPLETE_MESSAGE {
                need_recv = true;
                continue;
            }
            if !ob[0].pvBuffer.is_null() && ob[0].cbBuffer > 0 {
                let out = std::slice::from_raw_parts(ob[0].pvBuffer as *const u8, ob[0].cbBuffer as usize).to_vec();
                let _ = FreeContextBuffer(ob[0].pvBuffer);
                if s.write_all(&out).is_err() {
                    return false;
                }
            }
            if ib[1].BufferType == SECBUFFER_EXTRA {
                let n = ib[1].cbBuffer as usize;
                self.inb = self.inb[self.inb.len() - n..].to_vec();
            } else if st != SEC_I_INCOMPLETE_CREDENTIALS {
                self.inb.clear();
            }
            if st == SEC_E_OK {
                return QueryContextAttributesW(&self.ctx, SECPKG_ATTR_STREAM_SIZES, &mut self.sizes as *mut _ as *mut c_void).is_ok();
            }
            if st == SEC_I_CONTINUE_NEEDED {
                need_recv = self.inb.is_empty();
                continue;
            }
            if st == SEC_I_INCOMPLETE_CREDENTIALS {
                need_recv = false;
                continue;
            }
            log!("iphone: TLS recusado (0x{:08X})", st.0 as u32);
            return false;
        }
        false
    }
    unsafe fn write(&mut self, s: &mut TcpStream, data: &[u8]) -> bool {
        let (h, t) = (self.sizes.cbHeader as usize, self.sizes.cbTrailer as usize);
        let mut pkt = vec![0u8; h + data.len() + t];
        pkt[h..h + data.len()].copy_from_slice(data);
        let base = pkt.as_mut_ptr();
        let mut b = [
            SecBuffer { cbBuffer: h as u32, BufferType: SECBUFFER_STREAM_HEADER, pvBuffer: base as *mut c_void },
            SecBuffer { cbBuffer: data.len() as u32, BufferType: SECBUFFER_DATA, pvBuffer: base.add(h) as *mut c_void },
            SecBuffer { cbBuffer: t as u32, BufferType: SECBUFFER_STREAM_TRAILER, pvBuffer: base.add(h + data.len()) as *mut c_void },
            SecBuffer { cbBuffer: 0, BufferType: SECBUFFER_EMPTY, pvBuffer: std::ptr::null_mut() },
        ];
        let d = SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: 4, pBuffers: b.as_mut_ptr() };
        if EncryptMessage(&self.ctx, 0, &d, 0) != SEC_E_OK {
            return false;
        }
        let total = (b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer) as usize;
        s.write_all(&pkt[..total]).is_ok()
    }
    unsafe fn read(&mut self, s: &mut TcpStream, n: usize) -> Option<Vec<u8>> {
        while self.plain.len() < n {
            if !self.inb.is_empty() {
                let mut b = [
                    SecBuffer { cbBuffer: self.inb.len() as u32, BufferType: SECBUFFER_DATA, pvBuffer: self.inb.as_mut_ptr() as *mut c_void },
                    SecBuffer::default(),
                    SecBuffer::default(),
                    SecBuffer::default(),
                ];
                let d = SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: 4, pBuffers: b.as_mut_ptr() };
                let st = DecryptMessage(&self.ctx, &d, 0, None);
                if st == SEC_E_OK {
                    let mut extra = Vec::new();
                    for x in &b {
                        if x.BufferType == SECBUFFER_DATA && !x.pvBuffer.is_null() {
                            self.plain.extend_from_slice(std::slice::from_raw_parts(x.pvBuffer as *const u8, x.cbBuffer as usize));
                        }
                        if x.BufferType == SECBUFFER_EXTRA && !x.pvBuffer.is_null() {
                            extra = std::slice::from_raw_parts(x.pvBuffer as *const u8, x.cbBuffer as usize).to_vec();
                        }
                    }
                    self.inb = extra;
                    continue;
                }
                if st != SEC_E_INCOMPLETE_MESSAGE {
                    return None;
                }
            }
            let mut buf = [0u8; 16384];
            match s.read(&mut buf) {
                Ok(k) if k > 0 => self.inb.extend_from_slice(&buf[..k]),
                _ => return None,
            }
        }
        Some(self.plain.drain(..n).collect())
    }
}

// lockdownd: tamanho em 4 bytes big-endian + plist; antes do TLS direto no túnel, depois dentro dele
fn ld_send(s: &mut TcpStream, t: Option<&mut Tls>, body: &str) -> bool {
    let mut pkt = (body.len() as u32).to_be_bytes().to_vec();
    pkt.extend_from_slice(body.as_bytes());
    match t {
        Some(t) => unsafe { t.write(s, &pkt) },
        None => s.write_all(&pkt).is_ok(),
    }
}
fn ld_recv(s: &mut TcpStream, mut t: Option<&mut Tls>) -> Option<String> {
    let h = match t.as_deref_mut() {
        Some(t) => unsafe { t.read(s, 4)? },
        None => {
            let mut h = vec![0u8; 4];
            s.read_exact(&mut h).ok()?;
            h
        }
    };
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
    if n > 1 << 20 {
        return None;
    }
    let b = match t {
        Some(t) => unsafe { t.read(s, n)? },
        None => {
            let mut b = vec![0u8; n];
            s.read_exact(&mut b).ok()?;
            b
        }
    };
    Some(String::from_utf8_lossy(&b).into_owned())
}

fn ler_um(device_id: i64, udid: &str) -> Option<Bateria> {
    // pareamento guardado pelo serviço (certificado e chave do PC, HostID, SystemBUID)
    let pr_raw = b64(&val(&mux_ask(&[("MessageType", s("ReadPairRecord")), ("PairRecordID", s(udid))]), "PairRecordData", 0));
    if pr_raw.is_empty() {
        log!("iphone: sem pareamento para {udid}");
        return None;
    }
    let pr = String::from_utf8_lossy(&pr_raw).into_owned();
    let (host_id, buid) = (val(&pr, "HostID", 0), val(&pr, "SystemBUID", 0));
    let cert_der = pem(&b64(&val(&pr, "HostCertificate", 0)));
    let key_der = pem(&b64(&val(&pr, "HostPrivateKey", 0)));
    if host_id.is_empty() || cert_der.is_empty() || key_der.is_empty() {
        log!("iphone: pareamento incompleto");
        return None;
    }
    let mut k = mux_open()?;
    let connect = plist(&[("MessageType", s("Connect")), ("DeviceID", i(device_id)), ("PortNumber", i(62078u16.to_be() as i64)), ("ClientVersionString", s("WacOS")), ("ProgName", s("WacOS"))]);
    if !mux_send(&mut k, &connect) {
        return None;
    }
    let r = mux_recv(&mut k)?;
    if val(&r, "Number", 0) != "0" {
        log!("iphone: o serviço não conectou ao aparelho {device_id}");
        return None;
    }
    if !ld_send(&mut k, None, &plist(&[("Label", s("WacOS")), ("Request", s("StartSession")), ("HostID", s(&host_id)), ("SystemBUID", s(&buid))])) {
        return None;
    }
    let r = ld_recv(&mut k, None)?;
    if !val(&r, "Error", 0).is_empty() {
        log!("iphone: sessão recusada ({})", val(&r, "Error", 0));
        return None;
    }
    let mut tls: Option<Tls> = None;
    let mut key = NCRYPT_KEY_HANDLE::default();
    let mut prov = NCRYPT_PROV_HANDLE::default();
    let mut cert: *mut CERT_CONTEXT = std::ptr::null_mut();
    let limpa = |key: NCRYPT_KEY_HANDLE, prov: NCRYPT_PROV_HANDLE, cert: *mut CERT_CONTEXT| unsafe {
        if !cert.is_null() {
            let _ = CertFreeCertificateContext(Some(cert));
        }
        if key.0 != 0 {
            let _ = NCryptDeleteKey(key, 0); // a cópia da chave só existe durante a leitura
        }
        if prov.0 != 0 {
            let _ = NCryptFreeObject(prov);
        }
    };
    if val(&r, "EnableSessionSSL", 0) == "true" {
        // O SChannel só aceita a chave do certificado de cliente se ela tiver nome no repositório de chaves do usuário: ela é
        // importada com um nome próprio e apagada logo depois (limpa)
        unsafe {
            let mut nome: Vec<u16> = "WacOS-iPhone-pareamento".encode_utf16().chain(std::iter::once(0)).collect();
            let mut prov_nome: Vec<u16> = "Microsoft Software Key Storage Provider".encode_utf16().chain(std::iter::once(0)).collect();
            let mut nb = BCryptBuffer { cbBuffer: (nome.len() * 2) as u32, BufferType: NCRYPTBUFFER_PKCS_KEY_NAME, pvBuffer: nome.as_mut_ptr() as *mut c_void };
            let nd = BCryptBufferDesc { ulVersion: 0, cBuffers: 1, pBuffers: &mut nb };
            cert = CertCreateCertificateContext(X509_ASN_ENCODING, &cert_der);
            let ok = !cert.is_null()
                && NCryptOpenStorageProvider(&mut prov, MS_KEY_STORAGE_PROVIDER, 0).is_ok()
                && NCryptImportKey(prov, NCRYPT_KEY_HANDLE::default(), NCRYPT_PKCS8_PRIVATE_KEY_BLOB, Some(&nd), &mut key, &key_der, NCRYPT_OVERWRITE_KEY_FLAG).is_ok()
                && {
                    let kpi = CRYPT_KEY_PROV_INFO { pwszContainerName: PWSTR(nome.as_mut_ptr()), pwszProvName: PWSTR(prov_nome.as_mut_ptr()), dwKeySpec: AT_KEYEXCHANGE.0, ..Default::default() };
                    CertSetCertificateContextProperty(cert, CERT_KEY_PROV_INFO_PROP_ID, 0, Some(&kpi as *const _ as *const c_void)).is_ok()
                };
            if !ok {
                log!("iphone: certificado do pareamento não carregou");
                limpa(key, prov, cert);
                return None;
            }
            let mut t = Tls::new();
            if !t.handshake(&mut k, cert) {
                drop(t);
                limpa(key, prov, cert);
                return None;
            }
            tls = Some(t);
        }
    }
    let mut out = None;
    if ld_send(&mut k, tls.as_mut(), &plist(&[("Label", s("WacOS")), ("Request", s("GetValue")), ("Domain", s("com.apple.mobile.battery"))])) {
        if let Some(r) = ld_recv(&mut k, tls.as_mut()) {
            let pct = val(&r, "BatteryCurrentCapacity", 0);
            if !pct.is_empty() {
                let mut b = Bateria { nome: String::new(), pct: pct.parse().unwrap_or(0), carregando: val(&r, "BatteryIsCharging", 0) == "true" };
                if ld_send(&mut k, tls.as_mut(), &plist(&[("Label", s("WacOS")), ("Request", s("GetValue")), ("Key", s("DeviceName"))])) {
                    if let Some(r) = ld_recv(&mut k, tls.as_mut()) {
                        b.nome = val(&r, "Value", 0);
                    }
                }
                if b.nome.is_empty() {
                    b.nome = "iPhone".into();
                }
                out = Some(b);
            }
        }
    } else {
        log!("iphone: GetValue sem resposta");
    }
    drop(tls);
    limpa(key, prov, cert);
    out
}

/// a bateria de cada iPhone/iPad pareado que o serviço da Apple vê agora (cabo ou Wi-Fi)
pub fn ler() -> Vec<Bateria> {
    let list = mux_ask(&[("MessageType", s("ListDevices"))]);
    if list.is_empty() {
        return Vec::new();
    }
    // cada aparelho aparece uma vez por conexão (cabo e Wi-Fi): fica um por UDID, o do cabo primeiro
    let mut devs: Vec<(i64, String, bool)> = Vec::new();
    let tag = "<key>DeviceID</key>";
    let mut p = 0;
    while let Some(k) = list[p..].find(tag).map(|k| k + p) {
        let id: i64 = val(&list, "DeviceID", k).parse().unwrap_or(-1);
        let (udid, tipo) = (val(&list, "SerialNumber", k), val(&list, "ConnectionType", k));
        if !udid.is_empty() && id >= 0 && !devs.iter().any(|d| d.0 == id) {
            devs.push((id, udid, tipo == "USB"));
        }
        p = k + 1;
    }
    devs.sort_by_key(|d| !d.2);
    let mut out: Vec<Bateria> = Vec::new();
    let mut feitos: Vec<String> = Vec::new();
    for (id, udid, _) in devs {
        if feitos.contains(&udid) {
            continue;
        }
        if let Some(b) = ler_um(id, &udid) {
            out.push(b);
            feitos.push(udid);
        }
    }
    out
}
