// Bateria do iPhone pelo Apple Mobile Device Service (o usbmuxd que vem com o iTunes / Apple Devices, em 127.0.0.1:27015).
// É o mesmo caminho do libimobiledevice, sem ele: pede ao serviço a lista de aparelhos (cabo ou Wi-Fi) e o pareamento
// que ele guarda, abre o lockdownd do aparelho (porta 62078), inicia a sessão, liga o TLS com o certificado do
// pareamento (SChannel) e lê o domínio com.apple.mobile.battery. Sem o serviço ou sem aparelho, devolve uma lista vazia.
#define NOMINMAX
#define SECURITY_WIN32
#include <winsock2.h>
#include <windows.h>
#include <wincrypt.h>
#include <ncrypt.h>
#include <security.h>
#include <schannel.h>
#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <string>
#include <vector>
#include "iphone.h"
#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "secur32.lib")
#pragma comment(lib, "crypt32.lib")
#pragma comment(lib, "ncrypt.lib")

void Log(const wchar_t* fmt, ...);

namespace {

struct Sock {
    SOCKET s = INVALID_SOCKET;
    ~Sock() { if (s != INVALID_SOCKET) closesocket(s); }
};

bool SendAll(SOCKET s, const char* p, size_t n) {
    while (n) {
        int k = send(s, p, (int)std::min<size_t>(n, 65536), 0);
        if (k <= 0) return false;
        p += k; n -= k;
    }
    return true;
}
bool RecvAll(SOCKET s, char* p, size_t n) {
    while (n) {
        int k = recv(s, p, (int)n, 0);
        if (k <= 0) return false;
        p += k; n -= k;
    }
    return true;
}

bool MuxOpen(Sock& k) {
    static bool wsa = [] { WSADATA w; return WSAStartup(MAKEWORD(2, 2), &w) == 0; }();
    if (!wsa) return false;
    k.s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (k.s == INVALID_SOCKET) return false;
    DWORD to = 8000;
    setsockopt(k.s, SOL_SOCKET, SO_RCVTIMEO, (const char*)&to, sizeof(to));
    setsockopt(k.s, SOL_SOCKET, SO_SNDTIMEO, (const char*)&to, sizeof(to));
    sockaddr_in a{};
    a.sin_family = AF_INET;
    a.sin_port = htons(27015);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return connect(k.s, (sockaddr*)&a, sizeof(a)) == 0;
}

// ---- plist XML (só o necessário: montar dicionários simples e achar o valor de uma chave)
std::string Esc(const std::string& v) {
    std::string o;
    for (char c : v) {
        if (c == '<') o += "&lt;"; else if (c == '>') o += "&gt;"; else if (c == '&') o += "&amp;"; else o += c;
    }
    return o;
}
std::string S(const std::string& v) { return "<string>" + Esc(v) + "</string>"; }
std::string I(long long v) { return "<integer>" + std::to_string(v) + "</integer>"; }
std::string Plist(const std::vector<std::pair<std::string, std::string>>& kv) {
    std::string x = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" "
                    "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n";
    for (auto& [k, v] : kv) x += "<key>" + k + "</key>" + v + "\n";
    return x + "</dict>\n</plist>\n";
}
std::string Unesc(std::string v) {
    static const std::pair<const char*, char> m[] = { { "&lt;", '<' }, { "&gt;", '>' }, { "&quot;", '"' }, { "&apos;", '\'' }, { "&amp;", '&' } };
    for (auto& [e, c] : m)
        for (size_t p; (p = v.find(e)) != std::string::npos;) v.replace(p, strlen(e), 1, c);
    return v;
}
// valor da chave `key` a partir de `from`: o texto do elemento seguinte ("true"/"false" para <true/>/<false/>)
std::string Val(const std::string& x, const std::string& key, size_t from = 0) {
    std::string tag = "<key>" + key + "</key>";
    size_t k = x.find(tag, from);
    if (k == std::string::npos) return "";
    size_t p = x.find('<', k + tag.size());
    size_t e = p == std::string::npos ? p : x.find('>', p);
    if (e == std::string::npos) return "";
    std::string name = x.substr(p + 1, e - p - 1);
    if (!name.empty() && name.back() == '/') return name.substr(0, name.size() - 1);
    size_t c = x.find("</" + name + ">", e);
    return c == std::string::npos ? "" : Unesc(x.substr(e + 1, c - e - 1));
}
std::string B64(const std::string& b64) {
    std::string clean;
    for (char c : b64) if (!isspace((unsigned char)c)) clean += c;
    DWORD n = 0;
    if (!CryptStringToBinaryA(clean.c_str(), (DWORD)clean.size(), CRYPT_STRING_BASE64, nullptr, &n, nullptr, nullptr)) return "";
    std::string out(n, '\0');
    if (!CryptStringToBinaryA(clean.c_str(), (DWORD)clean.size(), CRYPT_STRING_BASE64, (BYTE*)out.data(), &n, nullptr, nullptr)) return "";
    out.resize(n);
    return out;
}
std::vector<BYTE> Pem(const std::string& pem) {
    DWORD n = 0;
    if (!CryptStringToBinaryA(pem.c_str(), (DWORD)pem.size(), CRYPT_STRING_BASE64HEADER, nullptr, &n, nullptr, nullptr)) return {};
    std::vector<BYTE> out(n);
    if (!CryptStringToBinaryA(pem.c_str(), (DWORD)pem.size(), CRYPT_STRING_BASE64HEADER, out.data(), &n, nullptr, nullptr)) return {};
    out.resize(n);
    return out;
}

// ---- usbmuxd: cabeçalho de 16 bytes (tamanho, versão 1, mensagem 8 = plist, etiqueta), little-endian
bool MuxSend(SOCKET s, const std::string& body) {
    uint32_t h[4] = { (uint32_t)(16 + body.size()), 1, 8, 1 };
    return SendAll(s, (const char*)h, 16) && SendAll(s, body.data(), body.size());
}
bool MuxRecv(SOCKET s, std::string& out) {
    uint32_t h[4];
    if (!RecvAll(s, (char*)h, 16) || h[0] < 16 || h[0] > (4u << 20)) return false;
    out.assign(h[0] - 16, '\0');
    return RecvAll(s, out.data(), out.size());
}
std::string MuxAsk(const std::vector<std::pair<std::string, std::string>>& kv) {
    Sock k;
    std::string r;
    auto all = kv;
    all.push_back({ "ClientVersionString", S("WacOS") });
    all.push_back({ "ProgName", S("WacOS") });
    if (!MuxOpen(k) || !MuxSend(k.s, Plist(all)) || !MuxRecv(k.s, r)) return "";
    return r;
}

// ---- TLS (SChannel) por cima do túnel até o lockdownd
struct Tls {
    SOCKET s = INVALID_SOCKET;
    CredHandle cred{};
    CtxtHandle ctx{};
    bool haveCred = false, haveCtx = false;
    std::string in;     // bytes cifrados ainda não usados
    std::string plain;  // bytes já decifrados ainda não lidos
    SecPkgContext_StreamSizes sizes{};
    ~Tls() {
        if (haveCtx) DeleteSecurityContext(&ctx);
        if (haveCred) FreeCredentialsHandle(&cred);
    }
    bool Handshake(PCCERT_CONTEXT cert) {
        SCHANNEL_CRED sc{};
        sc.dwVersion = SCHANNEL_CRED_VERSION;
        sc.cCreds = 1;
        sc.paCred = &cert;
        sc.grbitEnabledProtocols = SP_PROT_TLS1_2_CLIENT;
        sc.dwFlags = SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS | SCH_CRED_NO_SERVERNAME_CHECK;
        SECURITY_STATUS ac = AcquireCredentialsHandleW(nullptr, const_cast<wchar_t*>(UNISP_NAME_W), SECPKG_CRED_OUTBOUND, nullptr, &sc, nullptr, nullptr, &cred, nullptr);
        if (ac != SEC_E_OK) { Log(L"iphone: credencial TLS recusada (0x%08X)", (unsigned)ac); return false; }
        haveCred = true;
        const DWORD flags = ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY | ISC_REQ_ALLOCATE_MEMORY |
                            ISC_REQ_STREAM | ISC_REQ_USE_SUPPLIED_CREDS | ISC_REQ_MANUAL_CRED_VALIDATION;
        bool first = true, needRecv = false;
        for (int guard = 0; guard < 40; guard++) {
            if (needRecv) {
                char buf[16384];
                int k = recv(s, buf, sizeof(buf), 0);
                if (k <= 0) { Log(L"iphone: o aparelho fechou o TLS (%d)", WSAGetLastError()); return false; }
                in.append(buf, k);
            }
            SecBuffer ib[2] = { { (ULONG)in.size(), SECBUFFER_TOKEN, in.data() }, { 0, SECBUFFER_EMPTY, nullptr } };
            SecBufferDesc id{ SECBUFFER_VERSION, 2, ib };
            SecBuffer ob[1] = { { 0, SECBUFFER_TOKEN, nullptr } };
            SecBufferDesc od{ SECBUFFER_VERSION, 1, ob };
            DWORD attr = 0;
            SECURITY_STATUS st = InitializeSecurityContextW(&cred, first ? nullptr : &ctx, nullptr, flags, 0, 0, first ? nullptr : &id, 0,
                                                            first ? &ctx : nullptr, &od, &attr, nullptr);
            if (first) haveCtx = true;
            first = false;
            if (st == SEC_E_INCOMPLETE_MESSAGE) { needRecv = true; continue; }
            if (ob[0].pvBuffer && ob[0].cbBuffer) {
                bool ok = SendAll(s, (const char*)ob[0].pvBuffer, ob[0].cbBuffer);
                FreeContextBuffer(ob[0].pvBuffer);
                if (!ok) return false;
            }
            if (ib[1].BufferType == SECBUFFER_EXTRA) in = in.substr(in.size() - ib[1].cbBuffer);
            else if (st != SEC_I_INCOMPLETE_CREDENTIALS) in.clear();
            if (st == SEC_E_OK) return QueryContextAttributesW(&ctx, SECPKG_ATTR_STREAM_SIZES, &sizes) == SEC_E_OK;
            if (st == SEC_I_CONTINUE_NEEDED) { needRecv = in.empty(); continue; }
            if (st == SEC_I_INCOMPLETE_CREDENTIALS) { needRecv = false; continue; }
            Log(L"iphone: TLS recusado (0x%08X)", (unsigned)st);
            return false;
        }
        return false;
    }
    bool Write(const std::string& data) {
        std::string pkt(sizes.cbHeader + data.size() + sizes.cbTrailer, '\0');
        memcpy(&pkt[sizes.cbHeader], data.data(), data.size());
        SecBuffer b[4] = { { sizes.cbHeader, SECBUFFER_STREAM_HEADER, pkt.data() },
                           { (ULONG)data.size(), SECBUFFER_DATA, pkt.data() + sizes.cbHeader },
                           { sizes.cbTrailer, SECBUFFER_STREAM_TRAILER, pkt.data() + sizes.cbHeader + data.size() },
                           { 0, SECBUFFER_EMPTY, nullptr } };
        SecBufferDesc d{ SECBUFFER_VERSION, 4, b };
        if (EncryptMessage(&ctx, 0, &d, 0) != SEC_E_OK) return false;
        return SendAll(s, pkt.data(), b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer);
    }
    bool Read(char* out, size_t n) {
        while (plain.size() < n) {
            if (!in.empty()) {
                SecBuffer b[4] = { { (ULONG)in.size(), SECBUFFER_DATA, in.data() }, { 0, SECBUFFER_EMPTY, nullptr },
                                   { 0, SECBUFFER_EMPTY, nullptr }, { 0, SECBUFFER_EMPTY, nullptr } };
                SecBufferDesc d{ SECBUFFER_VERSION, 4, b };
                SECURITY_STATUS st = DecryptMessage(&ctx, &d, 0, nullptr);
                if (st == SEC_E_OK) {
                    std::string extra;
                    for (auto& x : b) {
                        if (x.BufferType == SECBUFFER_DATA) plain.append((const char*)x.pvBuffer, x.cbBuffer);
                        if (x.BufferType == SECBUFFER_EXTRA) extra.assign((const char*)x.pvBuffer, x.cbBuffer);
                    }
                    in = extra;
                    continue;
                }
                if (st != SEC_E_INCOMPLETE_MESSAGE) return false;
            }
            char buf[16384];
            int k = recv(s, buf, sizeof(buf), 0);
            if (k <= 0) return false;
            in.append(buf, k);
        }
        memcpy(out, plain.data(), n);
        plain.erase(0, n);
        return true;
    }
};

// lockdownd: tamanho em 4 bytes big-endian + plist; antes do TLS direto no túnel, depois dentro dele
bool LdSend(SOCKET s, Tls* t, const std::string& body) {
    uint32_t n = htonl((u_long)body.size());
    std::string pkt((const char*)&n, 4);
    pkt += body;
    return t ? t->Write(pkt) : SendAll(s, pkt.data(), pkt.size());
}
bool LdRecv(SOCKET s, Tls* t, std::string& out) {
    uint32_t n = 0;
    if (!(t ? t->Read((char*)&n, 4) : RecvAll(s, (char*)&n, 4))) return false;
    n = ntohl(n);
    if (n > (1u << 20)) return false;
    out.assign(n, '\0');
    return t ? t->Read(out.data(), n) : RecvAll(s, out.data(), n);
}

std::wstring Wide(const std::string& u) {
    int n = MultiByteToWideChar(CP_UTF8, 0, u.data(), (int)u.size(), nullptr, 0);
    std::wstring w(n, L'\0');
    MultiByteToWideChar(CP_UTF8, 0, u.data(), (int)u.size(), w.data(), n);
    return w;
}

bool LerUm(int deviceId, const std::string& udid, iphone::Bateria& out) {
    // pareamento guardado pelo serviço (certificado e chave do PC, HostID, SystemBUID)
    std::string pr = B64(Val(MuxAsk({ { "MessageType", S("ReadPairRecord") }, { "PairRecordID", S(udid) } }), "PairRecordData"));
    if (pr.empty()) { Log(L"iphone: sem pareamento para %hs", udid.c_str()); return false; }
    std::string hostId = Val(pr, "HostID"), buid = Val(pr, "SystemBUID");
    std::vector<BYTE> certDer = Pem(B64(Val(pr, "HostCertificate"))), keyDer = Pem(B64(Val(pr, "HostPrivateKey")));
    if (hostId.empty() || certDer.empty() || keyDer.empty()) { Log(L"iphone: pareamento incompleto"); return false; }

    Sock k;
    std::string r;
    if (!MuxOpen(k) || !MuxSend(k.s, Plist({ { "MessageType", S("Connect") }, { "DeviceID", I(deviceId) }, { "PortNumber", I(htons(62078)) },
                                              { "ClientVersionString", S("WacOS") }, { "ProgName", S("WacOS") } })) ||
        !MuxRecv(k.s, r) || Val(r, "Number") != "0") {
        Log(L"iphone: o serviço não conectou ao aparelho %d (%hs)", deviceId, Val(r, "Number").c_str());
        return false;
    }
    if (!LdSend(k.s, nullptr, Plist({ { "Label", S("WacOS") }, { "Request", S("StartSession") }, { "HostID", S(hostId) }, { "SystemBUID", S(buid) } })) ||
        !LdRecv(k.s, nullptr, r) || !Val(r, "Error").empty()) {
        Log(L"iphone: sessão recusada (%hs)", Val(r, "Error").c_str());
        return false;
    }

    std::unique_ptr<Tls> tls;
    NCRYPT_PROV_HANDLE prov = 0;
    NCRYPT_KEY_HANDLE key = 0;
    PCCERT_CONTEXT cert = nullptr;
    auto limpa = [&] {
        tls.reset();
        if (cert) CertFreeCertificateContext(cert);
        if (key) { NCryptDeleteKey(key, 0); key = 0; }  // a cópia da chave só existe durante a leitura
        if (prov) NCryptFreeObject(prov);
    };
    if (Val(r, "EnableSessionSSL") == "true") {
        // O SChannel só aceita a chave do certificado de cliente se ela tiver nome no repositório de chaves do usuário
        // (só na memória: SEC_E_UNKNOWN_CREDENTIALS). Ela é importada com um nome próprio e apagada logo depois (limpa).
        static const wchar_t* NOME = L"WacOS-iPhone-pareamento";
        NCryptBuffer nb{ (ULONG)((wcslen(NOME) + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_KEY_NAME, (PVOID)NOME };
        NCryptBufferDesc nd{ NCRYPTBUFFER_VERSION, 1, &nb };
        CRYPT_KEY_PROV_INFO kpi{};
        kpi.pwszContainerName = const_cast<wchar_t*>(NOME);
        kpi.pwszProvName = const_cast<wchar_t*>(MS_KEY_STORAGE_PROVIDER);
        kpi.dwKeySpec = AT_KEYEXCHANGE;
        cert = CertCreateCertificateContext(X509_ASN_ENCODING, certDer.data(), (DWORD)certDer.size());
        SECURITY_STATUS e1 = cert ? NCryptOpenStorageProvider(&prov, MS_KEY_STORAGE_PROVIDER, 0) : NTE_FAIL;
        SECURITY_STATUS e2 = e1 == ERROR_SUCCESS
            ? NCryptImportKey(prov, 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &nd, &key, keyDer.data(), (DWORD)keyDer.size(), NCRYPT_OVERWRITE_KEY_FLAG) : e1;
        if (e2 != ERROR_SUCCESS || !CertSetCertificateContextProperty(cert, CERT_KEY_PROV_INFO_PROP_ID, 0, &kpi)) {
            Log(L"iphone: certificado do pareamento não carregou (0x%08X / %lu)", (unsigned)e2, GetLastError());
            limpa();
            return false;
        }
        tls = std::make_unique<Tls>();
        tls->s = k.s;
        if (!tls->Handshake(cert)) { limpa(); return false; }
    }
    bool ok = LdSend(k.s, tls.get(), Plist({ { "Label", S("WacOS") }, { "Request", S("GetValue") }, { "Domain", S("com.apple.mobile.battery") } })) &&
              LdRecv(k.s, tls.get(), r);
    if (!ok) Log(L"iphone: GetValue sem resposta");
    if (ok) {
        std::string pct = Val(r, "BatteryCurrentCapacity");
        ok = !pct.empty();
        out.pct = atoi(pct.c_str());
        out.carregando = Val(r, "BatteryIsCharging") == "true";
        if (LdSend(k.s, tls.get(), Plist({ { "Label", S("WacOS") }, { "Request", S("GetValue") }, { "Key", S("DeviceName") } })) && LdRecv(k.s, tls.get(), r))
            out.nome = Wide(Val(r, "Value"));
        if (out.nome.empty()) out.nome = L"iPhone";
    }
    limpa();
    return ok;
}

}  // namespace

std::vector<iphone::Bateria> iphone::Ler() {
    std::vector<Bateria> out;
    std::string list = MuxAsk({ { "MessageType", S("ListDevices") } });
    if (list.empty()) return out;
    // cada aparelho aparece uma vez por conexão (cabo e Wi-Fi): fica um por UDID, o do cabo primeiro
    struct Dev { int id; std::string udid; bool usb; };
    std::vector<Dev> devs;
    const std::string tag = "<key>DeviceID</key>";
    for (size_t p = list.find(tag); p != std::string::npos; p = list.find(tag, p + 1)) {
        int id = atoi(Val(list, "DeviceID", p).c_str());
        std::string udid = Val(list, "SerialNumber", p), tipo = Val(list, "ConnectionType", p);
        if (udid.empty() || std::any_of(devs.begin(), devs.end(), [&](const Dev& d) { return d.id == id; })) continue;
        devs.push_back({ id, udid, tipo == "USB" });
    }
    std::stable_sort(devs.begin(), devs.end(), [](const Dev& a, const Dev& b) { return a.usb > b.usb; });
    std::vector<std::string> feitos;
    for (auto& d : devs) {
        if (std::find(feitos.begin(), feitos.end(), d.udid) != feitos.end()) continue;
        Bateria b;
        if (LerUm(d.id, d.udid, b)) { out.push_back(b); feitos.push_back(d.udid); }
    }
    return out;
}
