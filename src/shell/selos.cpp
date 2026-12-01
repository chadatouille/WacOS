// Contadores dos apps no Dock, os mesmos da barra de tarefas do Windows (ajuste dock_contadores, desligado por padrão).
// O Windows não deixa outro programa ler o número que um app põe no botão dele, mas ele fica guardado em dois lugares:
//  - apps do pacote (WhatsApp, Teams, Xbox...): o "badge" do app vai para o banco de notificações do usuário,
//    %LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db (tabela Notification, Type = 'badge', o XML
//    <badge value="3"/>). Lido só para leitura pelo SQLite do próprio Windows (winsqlite3.dll), numa thread, a cada 3 s;
//  - apps com ícone na bandeja que escrevem o número no texto dele, como o Telegram ("Telegram Desktop (7532)"):
//    o Shell já recebe esse texto (tray.cpp); o número entre parênteses no fim conta.
// Os dois valem como estão (não somem ao abrir o app, como os avisos contados em dock.cpp): é o número do próprio app.
#include "shell.h"
#include <winsqlite/winsqlite3.h>
#include <shlobj.h>
#include <atomic>
#include <map>
#include <mutex>
#include <thread>
#pragma comment(lib, "winsqlite3.lib")

namespace {

std::mutex g_mx;
std::map<std::wstring, int> g_badges;  // AUMID em minúsculas -> número (glifo sem número = 1)
std::atomic<bool> g_started{ false };

std::wstring Lower(std::wstring s) { for (auto& c : s) c = towlower(c); return s; }

std::wstring Utf8(const unsigned char* s) {
    if (!s) return L"";
    int n = MultiByteToWideChar(CP_UTF8, 0, (const char*)s, -1, nullptr, 0);
    std::wstring w(n > 0 ? n - 1 : 0, L'\0');
    if (n > 1) MultiByteToWideChar(CP_UTF8, 0, (const char*)s, -1, w.data(), n);
    return w;
}

// <badge value="3"/> -> 3; glifos (attention, newMessage, alert...) -> 1; "none"/"0"/sem valor -> 0
int ValorDoBadge(const std::wstring& xml) {
    size_t p = xml.find(L"value=");
    if (p == std::wstring::npos || p + 7 > xml.size()) return 0;
    wchar_t q = xml[p + 6];
    size_t a = p + 7, b = xml.find(q, a);
    if (b == std::wstring::npos) return 0;
    std::wstring v = xml.substr(a, b - a);
    if (v.empty() || v == L"none" || v == L"available" || v == L"unavailable" || v == L"away" || v == L"busy") return 0;
    if (iswdigit(v[0])) return std::min(_wtoi(v.c_str()), 1000000);
    return 1;
}

std::map<std::wstring, int> Ler(const std::wstring& db) {
    std::map<std::wstring, int> out;
    sqlite3* h = nullptr;
    int len = WideCharToMultiByte(CP_UTF8, 0, db.c_str(), -1, nullptr, 0, nullptr, nullptr);
    std::string p(len > 0 ? len - 1 : 0, '\0');
    if (len > 1) WideCharToMultiByte(CP_UTF8, 0, db.c_str(), -1, p.data(), len, nullptr, nullptr);
    if (sqlite3_open_v2(p.c_str(), &h, SQLITE_OPEN_READONLY, nullptr) != SQLITE_OK) { if (h) sqlite3_close(h); return out; }
    sqlite3_busy_timeout(h, 300);
    FILETIME ft; GetSystemTimeAsFileTime(&ft);
    long long agora = ((long long)ft.dwHighDateTime << 32) | ft.dwLowDateTime;
    // um badge por app: o mais recente vence (a lista vai do mais antigo ao mais novo)
    const char* q = "SELECT h.PrimaryId, CAST(n.Payload AS TEXT), IFNULL(n.ExpiryTime, 0) FROM Notification n "
                    "JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Type = 'badge' ORDER BY n.ArrivalTime";
    sqlite3_stmt* st = nullptr;
    if (sqlite3_prepare_v2(h, q, -1, &st, nullptr) == SQLITE_OK) {
        while (sqlite3_step(st) == SQLITE_ROW) {
            std::wstring id = Lower(Utf8(sqlite3_column_text(st, 0)));
            long long expira = sqlite3_column_int64(st, 2);
            int v = expira > 0 && expira < agora ? 0 : ValorDoBadge(Utf8(sqlite3_column_text(st, 1)));
            if (!id.empty()) out[id] = v;
        }
        sqlite3_finalize(st);
    }
    sqlite3_close(h);
    return out;
}

void Laco() {
    std::wstring db;
    PWSTR p = nullptr;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &p))) { db = std::wstring(p) + L"\\Microsoft\\Windows\\Notifications\\wpndatabase.db"; CoTaskMemFree(p); }
    bool avisou = false;
    for (;;) {
        if (shell::Setting(L"dock_contadores", L"0") == L"1" && !db.empty()) {
            auto novo = Ler(db);
            bool mudou;
            { std::lock_guard<std::mutex> l(g_mx); mudou = novo != g_badges; if (mudou) g_badges = std::move(novo); }
            if (mudou) shell::NaInterface([] { dock::BadgesChanged(); });
            if (!avisou) { avisou = true; Log(L"contadores: lendo os badges dos apps (%zu)", g_badges.size()); }
        }
        Sleep(3000);
    }
}

}  // namespace

int selos::DoApp(const std::wstring& aumid) {
    if (!g_started.exchange(true)) std::thread(Laco).detach();
    std::lock_guard<std::mutex> l(g_mx);
    auto it = g_badges.find(Lower(aumid));
    return it == g_badges.end() ? 0 : it->second;
}

// "Telegram Desktop (7532)" -> 7532: o número entre parênteses no fim do texto (espaços e pontos de milhar valem)
int selos::DoTexto(const std::wstring& tip) {
    size_t f = tip.find_last_of(L')');
    if (f == std::wstring::npos) return 0;
    size_t a = tip.find_last_of(L'(', f);
    if (a == std::wstring::npos || f - a < 2 || f - a > 12) return 0;
    long long n = 0; bool algum = false;
    for (size_t i = a + 1; i < f; i++) {
        wchar_t c = tip[i];
        if (iswdigit(c)) { n = n * 10 + (c - L'0'); algum = true; }
        else if (c == L' ' || c == 0xA0 || c == 0x202F || c == L'.' || c == L',') continue;
        else return 0;
    }
    return algum ? (int)std::min(n, 1000000LL) : 0;
}
