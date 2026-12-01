// Encaixe nas bordas, como no macOS Sequoia: arrastar uma janela até a borda esquerda/direita da tela = metade;
// até um canto = um quarto; até a barra de menus = preencher. Enquanto arrasta aparece a prévia do Mac (um
// retângulo arredondado translúcido atrás da janela) onde ela vai ficar; ao soltar ela vai para lá. Arrastar uma
// janela encaixada a devolve ao tamanho de antes.
// É o Shell quem faz, para todas as janelas (antes cada app com a WacOSWindow.dll fazia o seu, e o encaixe do
// próprio Windows brigava com ele: a janela não ficava na metade e a prévia não aparecia). O encaixe do Windows
// fica desligado só enquanto o Shell roda (SPI_SETWINARRANGING sem gravar no registro: ao sair, ou ao reiniciar o
// PC, volta como estava). O interruptor do Windows ("Ajustar janelas", HKCU\Control Panel\Desktop\
// WindowArrangementActive) liga e desliga o nosso; Ajustes > Mesa e Dock mexe nele.
// Janela com a nossa barra (WacOSWindow.dll): o Shell manda "MacJanelaEncaixar" e a DLL encaixa (ela sabe as
// bordas invisíveis e guarda o tamanho de antes); as outras o Shell move direto.
#include "shell.h"
#include <dwmapi.h>
#include <shellscalingapi.h>
#include <algorithm>
#include <cmath>
#include <map>

namespace {

HWINEVENTHOOK g_ev;
HWND g_prev;               // a prévia
UINT_PTR g_timer;
HWND g_drag;               // janela sendo arrastada (0 = nenhuma)
RECT g_start{};            // retângulo dela no começo do arrasto
int g_kind;                // alvo mostrado agora: 0 nada, 1 retângulo, 2 preencher
RECT g_target{};           // retângulo visível do alvo
BYTE g_alpha;              // opacidade atual da prévia (aparece suave)
bool g_turnedOff;          // o Shell desligou o encaixe do Windows (devolve ao sair)
BOOL g_winBefore = TRUE;
std::map<HWND, RECT> g_before;  // janelas sem a DLL encaixadas por nós: o retângulo de antes
std::map<HWND, RECT> g_tiled;   // ...e o retângulo em que ficaram

bool WindowsSnapOn() {  // o interruptor do Windows ("Ajustar janelas")
    wchar_t v[8] = L"1"; DWORD n = sizeof(v);
    RegGetValueW(HKEY_CURRENT_USER, L"Control Panel\\Desktop", L"WindowArrangementActive", RRF_RT_REG_SZ, nullptr, v, &n);
    return v[0] != L'0';
}
// Ajustes > Mesa e Dock > "Usar o encaixe do Windows" (encaixe_windows=1): o encaixe fica com o Snap do Windows e o
// nosso não age. Com o nosso, os apps de barra própria maximizados pelo Windows (Chrome, Discord, Electron, Photoshop)
// não saíam do lugar ao arrastar a barra: quem os desmaximiza é o Snap, que o Shell desliga (e com ele desligado o
// Windows nem começa o arrasto de uma janela maximizada).
bool UseWindowsSnap() { return shell::Setting(L"encaixe_windows", L"0") == L"1"; }
bool Enabled() { return WindowsSnapOn() && !UseWindowsSnap(); }

// o encaixe do Windows desligado só nesta sessão (sem gravar): com ele ligado, o Windows também agia na borda
// Desligar o "Ajustar janelas" inteiro (SPI_SETWINARRANGING) também tirava o "arrastar uma janela maximizada pela barra
// de título para restaurá-la": a janela maximizada não saía do lugar. Agora o mestre fica ligado e só as partes que
// brigam com o nosso encaixe saem: encaixar ao arrastar até a borda (DOCKMOVING) e maximizar na vertical ao
// redimensionar (SNAPSIZING); arrastar para restaurar (DRAGFROMMAXIMIZE) fica ligado. Nada é gravado no registro.
void SetSpi(UINT set, BOOL v) { SystemParametersInfoW(set, (UINT)v, (PVOID)(UINT_PTR)v, 0); }
BOOL GetSpi(UINT get) { BOOL v = FALSE; SystemParametersInfoW(get, 0, &v, 0); return v; }
void SilenceWindows() {
    if (GetSpi(SPI_GETWINARRANGING) && !GetSpi(SPI_GETDOCKMOVING) && !GetSpi(SPI_GETSNAPSIZING) && GetSpi(SPI_GETDRAGFROMMAXIMIZE)) return;
    if (!g_turnedOff) { g_winBefore = GetSpi(SPI_GETWINARRANGING); g_turnedOff = true; }
    SetSpi(SPI_SETWINARRANGING, TRUE);
    SetSpi(SPI_SETDOCKMOVING, FALSE);
    SetSpi(SPI_SETSNAPSIZING, FALSE);
    SetSpi(SPI_SETDRAGFROMMAXIMIZE, TRUE);
}
// ao sair: o que está gravado no registro (Painel de Controle\Área de Trabalho), como o Windows faria ao entrar
void RestoreWindows() {
    auto reg = [](const wchar_t* name, BOOL def) {
        wchar_t v[8] = {}; DWORD n = sizeof(v);
        if (RegGetValueW(HKEY_CURRENT_USER, L"Control Panel\\Desktop", name, RRF_RT_REG_SZ, nullptr, v, &n) != ERROR_SUCCESS) return def;
        return (BOOL)(v[0] == L'1');
    };
    SetSpi(SPI_SETWINARRANGING, reg(L"WindowArrangementActive", TRUE));
    SetSpi(SPI_SETDOCKMOVING, reg(L"DockMoving", TRUE));
    SetSpi(SPI_SETSNAPSIZING, reg(L"SnapSizing", TRUE));
    SetSpi(SPI_SETDRAGFROMMAXIMIZE, reg(L"DragFromMaximize", TRUE));
}

RECT Visible(HWND h, RECT& wr) {
    wr = {};
    GetWindowRect(h, &wr);
    RECT vis = wr, box;
    if (FAILED(DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &vis, sizeof(vis)))) vis = wr;
    if (GetPropW(h, L"MacJanela") && GetWindowRgnBox(h, &box) != ERROR && box.right > box.left)
        vis = { wr.left + box.left, wr.top + box.top, wr.left + box.right, wr.top + box.bottom };
    return vis;
}

// alvo pelo ponteiro: 0 nada, 1 metade/quarto em *t, 2 preencher (a área de trabalho)
int Target(HWND h, RECT* t) {
    POINT c{};
    if (!GetCursorPos(&c)) return 0;
    HMONITOR monitor = MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST);
    MONITORINFO mi{ sizeof(mi) };
    if (!GetMonitorInfoW(monitor, &mi)) return 0;
    const RECT& m = mi.rcMonitor;
    RECT wa = shell::WorkAreaFor(monitor);
    if (IsRectEmpty(&wa)) wa = mi.rcWork;
    UINT dpiX = 0, dpiY = 0;
    float sc = SUCCEEDED(GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &dpiX, &dpiY)) && dpiX ? dpiX / 96.f : ui::Scale(h);
    int edge = std::max(1, (int)(12 * sc));
    LONG available = std::min(wa.right - wa.left, wa.bottom - wa.top);
    int corner = std::clamp((int)(available * 0.15f), (int)(72 * sc), (int)(160 * sc));
    LONG left = std::max(m.left, wa.left) + edge, right = std::min(m.right, wa.right) - 1 - edge;
    LONG top = std::max(m.top, wa.top) + edge, bottom = std::min(m.bottom, wa.bottom) - 1 - edge;
    LONG mx = wa.left + (wa.right - wa.left) / 2, my = wa.top + (wa.bottom - wa.top) / 2;
    bool leftSide = c.x <= left, rightSide = c.x >= right;
    bool nearTop = c.y <= top + corner, nearBottom = c.y >= bottom - corner;
    bool leftCorner = (leftSide && (nearTop || nearBottom)) ||
                      ((c.y <= top || c.y >= bottom) && c.x <= left + corner);
    bool rightCorner = (rightSide && (nearTop || nearBottom)) ||
                       ((c.y <= top || c.y >= bottom) && c.x >= right - corner);
    if (leftCorner || rightCorner) {
        bool lower = nearBottom && (!nearTop || c.y > my);
        *t = leftCorner ? RECT{ wa.left, wa.top, mx, wa.bottom } : RECT{ mx, wa.top, wa.right, wa.bottom };
        if (lower) t->top = my; else t->bottom = my;
        return 1;
    }
    if (leftSide || rightSide) {
        *t = leftSide ? RECT{ wa.left, wa.top, mx, wa.bottom } : RECT{ mx, wa.top, wa.right, wa.bottom };
        return 1;
    }
    if (c.y <= top) { *t = wa; return 2; }
    return 0;
}

const UINT WM_EN_FRAME = WM_APP + 140;
double g_fadeAt;  // quando a prévia começou a aparecer

LRESULT CALLBACK PrevProc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_NCHITTEST) return HTTRANSPARENT;
    if (m == WM_EN_FRAME) {  // aparecendo: ~90 ms, um passo por quadro da tela (eram 4 passos de um timer de 15,6 ms)
        if (!g_kind || g_alpha == 255) { ui::FrameClock(h, WM_EN_FRAME, false); return 0; }
        double t = std::clamp((anim::Now() - g_fadeAt) / 90.0, 0.0, 1.0);
        g_alpha = (BYTE)(60 + 195 * (1 - (1 - t) * (1 - t)));
        BLENDFUNCTION bf{ AC_SRC_OVER, 0, g_alpha, AC_SRC_ALPHA };
        UpdateLayeredWindow(h, nullptr, nullptr, nullptr, nullptr, nullptr, 0, &bf, ULW_ALPHA);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

// a prévia: retângulo arredondado translúcido com borda clara e um contorno escuro fino (aparece também em
// papel de parede claro), com margem em volta, como no Sequoia
void Draw(RECT t, HWND h) {
    float sc = ui::Scale(h);
    int g = (int)(6 * sc);
    InflateRect(&t, -g, -g);
    int W = t.right - t.left, H = t.bottom - t.top;
    if (W <= 0 || H <= 0) return;
    HDC mem = CreateCompatibleDC(nullptr);
    BITMAPINFO bi{};
    bi.bmiHeader = { sizeof(BITMAPINFOHEADER), W, -H, 1, 32, BI_RGB };
    void* bits = nullptr;
    HBITMAP bmp = CreateDIBSection(nullptr, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (!bmp) { DeleteDC(mem); return; }
    auto* px = (UINT32*)bits;
    float r = 14 * sc, hw = W / 2.f, hh = H / 2.f;
    auto cov = [](float d) { return std::clamp(0.5f - d, 0.f, 1.f); };
    const float fillA = 0.26f, lineA = 0.70f, darkA = 0.22f;
    float lw = std::max(1.f, sc);
    for (int y = 0; y < H; y++) {
        float qy = std::fabs(y + 0.5f - hh) - (hh - r);
        bool edgeY = qy > -2 * lw - 2;
        for (int x = 0; x < W; x++) {
            float qx = std::fabs(x + 0.5f - hw) - (hw - r);
            UINT32 out;
            if (!edgeY && qx <= -2 * lw - 2) {  // miolo: só o preenchimento (rápido)
                BYTE v = (BYTE)std::lround(fillA * 255);
                out = (UINT32)v << 24 | (UINT32)v << 16 | (UINT32)v << 8 | v;
            } else {
                float d = std::hypot(std::max(qx, 0.f), std::max(qy, 0.f)) + std::min(std::max(qx, qy), 0.f) - r;
                float outer = cov(d), inner1 = cov(d + lw), inner2 = cov(d + 2 * lw);
                float dark = outer - inner1, light = inner1 - inner2, fill = inner2;
                float a = dark * darkA + light * lineA + fill * fillA;              // alfa total
                float white = light * lineA + fill * fillA;                         // parte branca (pré-multiplicada)
                BYTE A = (BYTE)std::lround(a * 255), V = (BYTE)std::lround(white * 255);
                out = (UINT32)A << 24 | (UINT32)V << 16 | (UINT32)V << 8 | V;
            }
            px[y * W + x] = out;
        }
    }
    HGDIOBJ old = SelectObject(mem, bmp);
    POINT src{ 0, 0 }, dst{ t.left, t.top };
    SIZE sz{ W, H };
    BLENDFUNCTION bf{ AC_SRC_OVER, 0, g_alpha, AC_SRC_ALPHA };
    UpdateLayeredWindow(g_prev, nullptr, &dst, &sz, mem, &src, 0, &bf, ULW_ALPHA);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
}

void Hide() {
    g_kind = 0;
    g_alpha = 0;
    if (g_prev) ShowWindow(g_prev, SW_HIDE);
}

void Show(int kind, RECT t) {
    if (kind == g_kind && EqualRect(&t, &g_target)) return;
    if (!g_kind) { g_alpha = 60; g_fadeAt = anim::Now(); ui::FrameClock(g_prev, WM_EN_FRAME, true); }
    g_kind = kind; g_target = t;
    Draw(t, g_drag);
    // logo atrás da janela arrastada (acima das outras)
    SetWindowPos(g_prev, g_drag, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

void Place(HWND h, RECT want) {
    if (IsZoomed(h)) ShowWindow(h, SW_RESTORE);
    RECT wr, vis = Visible(h, wr);
    RECT r{ want.left - (vis.left - wr.left), want.top - (vis.top - wr.top), want.right + (wr.right - vis.right), want.bottom + (wr.bottom - vis.bottom) };
    SetWindowPos(h, nullptr, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    // tamanho mínimo maior que o quarto: a janela crescia para baixo/direita a partir do canto de cima e, nos cantos de
    // baixo (ou à direita), saía da tela (#205). Encostada na borda de baixo/direita, sobe/vai para a esquerda até caber
    RECT now{};
    RECT area = shell::WorkAreaFor(MonitorFromRect(&want, MONITOR_DEFAULTTONEAREST));
    if (GetWindowRect(h, &now) && !IsRectEmpty(&area)) {
        LONG dx = 0, dy = 0;
        if (now.bottom > r.bottom && want.bottom >= area.bottom) dy = r.bottom - now.bottom;
        if (now.right > r.right && want.right >= area.right) dx = r.right - now.right;
        if (dx || dy) SetWindowPos(h, nullptr, now.left + dx, now.top + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

UINT TileMsg() { static UINT m = RegisterWindowMessageW(L"MacJanelaEncaixar"); return m; }

// Encaixa na área visível pedida e guarda o tamanho para restaurar no arrasto seguinte.
void Apply(HWND h, RECT t, RECT start) {
    if (GetPropW(h, L"MacJanela")) {
        DWORD_PTR applied = 0;
        if (SendMessageTimeoutW(h, TileMsg(), MAKEWPARAM((WORD)(short)t.right, (WORD)(short)t.bottom),
                                MAKELPARAM((WORD)(short)t.left, (WORD)(short)t.top), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                                120, &applied) && applied) return;
    }
    auto last = g_tiled.find(h);
    if (last == g_tiled.end() || last->second.right - last->second.left != start.right - start.left ||
        last->second.bottom - last->second.top != start.bottom - start.top) g_before[h] = start;
    Place(h, t);
    RECT now; GetWindowRect(h, &now);
    g_tiled[h] = now;
}

void Tick() {
    if (!g_drag || !IsWindow(g_drag)) { Hide(); return; }
    RECT t; int k = Target(g_drag, &t);
    if (k) Show(k, t); else if (g_kind) Hide();
}

void CALLBACK TimerProc(HWND, UINT, UINT_PTR, DWORD) { Tick(); }

bool Candidate(HWND h) {
    if (!h || GetAncestor(h, GA_ROOT) != h || shell::Nossa(h) || apps::IsShellWindow(h)) return false;
    LONG st = GetWindowLongW(h, GWL_STYLE), ex = GetWindowLongW(h, GWL_EXSTYLE);
    if (!(st & WS_THICKFRAME) || (st & WS_CHILD) || (ex & WS_EX_NOACTIVATE)) return false;
    return true;
}

void CALLBACK OnEvent(HWINEVENTHOOK, DWORD ev, HWND h, LONG obj, LONG, DWORD, DWORD) {
    if (obj != OBJID_WINDOW) return;
    if (ev == EVENT_SYSTEM_MOVESIZESTART) {
        if (g_drag || !Candidate(h) || !Enabled()) return;
        SilenceWindows();  // (o Ajustes pode ter religado)
        // arrastar ou redimensionar? o ponto em que o botão desceu diz (borda = redimensionar)
        POINT c; GetCursorPos(&c);
        DWORD_PTR hit = HTCAPTION;
        SendMessageTimeoutW(h, WM_NCHITTEST, 0, MAKELPARAM((WORD)(short)c.x, (WORD)(short)c.y), SMTO_ABORTIFHUNG, 60, &hit);
        if (hit >= HTLEFT && hit <= HTBOTTOMRIGHT) return;
        g_drag = h;
        GetWindowRect(h, &g_start);
        Hide();
        g_timer = SetTimer(nullptr, 0, 15, TimerProc);
    } else if (ev == EVENT_SYSTEM_MOVESIZEEND) {
        if (h != g_drag) return;
        if (g_timer) { KillTimer(nullptr, g_timer); g_timer = 0; }
        HWND d = g_drag; g_drag = nullptr;
        Hide();
        if (!IsWindow(d)) return;
        RECT t; int k = Target(d, &t);
        RECT now{};
        if (!Enabled() || !GetWindowRect(d, &now)) return;
        bool hasDll = GetPropW(d, L"MacJanela") != nullptr;
        if (!hasDll && (now.right - now.left != g_start.right - g_start.left ||
                        now.bottom - now.top != g_start.bottom - g_start.top)) return;  // redimensionou
        if (k) {
            Log(L"encaixe: %ls (%ld,%ld %ldx%ld)", k == 2 ? L"preencher" : L"zona", t.left, t.top, t.right - t.left, t.bottom - t.top);
            Apply(d, t, g_start);
            return;
        }
        // sem a DLL: arrastou uma janela encaixada por nós para longe da borda -> volta ao tamanho de antes,
        // no mesmo ponto do ponteiro (a DLL faz isso sozinha durante o arrasto)
        auto b = g_before.find(d);
        auto tl = g_tiled.find(d);
        if (!hasDll && b != g_before.end() && tl != g_tiled.end() &&
            g_start.right - g_start.left == tl->second.right - tl->second.left && g_start.bottom - g_start.top == tl->second.bottom - tl->second.top) {
            POINT c; GetCursorPos(&c);
            int bw = b->second.right - b->second.left, bh = b->second.bottom - b->second.top;
            float fx = (c.x - now.left) / (float)std::max<LONG>(now.right - now.left, 1);
            int left = c.x - (int)(fx * bw);
            SetWindowPos(d, nullptr, left, now.top, bw, bh, SWP_NOZORDER | SWP_NOACTIVATE);
            g_before.erase(b); g_tiled.erase(d);
        }
    }
}

}  // namespace

void encaixe::Start() {
    if (!g_prev) {
        WNDCLASSW wc{}; wc.lpfnWndProc = PrevProc; wc.hInstance = shell::inst; wc.lpszClassName = L"ShellEncaixePrevia";
        RegisterClassW(&wc);
        g_prev = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wc.lpszClassName, L"",
                                 WS_POPUP, 0, 0, 1, 1, nullptr, nullptr, shell::inst, nullptr);
        if (g_prev) apps::ours.push_back(g_prev);
    }
    // Com o nosso encaixe, e também com o "Ajustar janelas" desligado nos Ajustes do Windows (sem encaixe nenhum):
    // o Windows não encaixa, mas uma janela maximizada continua saindo do lugar ao ser arrastada pela barra de título
    // (com o mestre desligado ela ficava presa). Só o modo "Usar o encaixe do Windows" deixa o Windows como está.
    // "Usar o encaixe do Windows" com o "Ajustar janelas" desligado nos Ajustes do Windows: ninguém encaixa, e o
    // arrastar para restaurar também precisa do mestre ligado (sem ele, só os apps com a nossa barra saíam do maximizado)
    if (!UseWindowsSnap() || !WindowsSnapOn()) SilenceWindows();
    else if (UseWindowsSnap() && WindowsSnapOn()) {  // devolve o do Windows (pode ter ficado desligado de uma sessão fechada à força)
        BOOL cur = TRUE; SystemParametersInfoW(SPI_GETWINARRANGING, 0, &cur, 0);
        if (!cur) SystemParametersInfoW(SPI_SETWINARRANGING, TRUE, nullptr, 0);
        Log(L"encaixe: o do Windows (encaixe_windows=1)");
    }
    if (!g_ev) g_ev = SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, nullptr, OnEvent, 0, 0, WINEVENT_OUTOFCONTEXT | shell::SemProprio());
    Log(L"encaixe: ligado (encaixe do Windows %ls nesta sessão)", g_turnedOff ? L"desligado" : L"já estava desligado");
}

void encaixe::Stop() {
    if (g_ev) { UnhookWinEvent(g_ev); g_ev = nullptr; }
    if (g_timer) { KillTimer(nullptr, g_timer); g_timer = 0; }
    Hide();
    // o encaixe do Windows volta como estava (sem gravar: o registro nunca mudou)
    if (g_turnedOff) { RestoreWindows(); g_turnedOff = false; }
}

// Win+← / Win+→ (sem o encaixe do Windows): metade esquerda/direita da tela do monitor da janela
void encaixe::Half(HWND h, bool right) {
    if (!h || !IsWindow(h)) return;
    MONITORINFO mi{ sizeof(mi) };
    GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mi);
    RECT a = shell::WorkAreaFor(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)), s{};
    if (IsRectEmpty(&a)) a = mi.rcWork;
    if (!GetWindowRect(h, &s)) return;
    LONG cx = a.left + (a.right - a.left) / 2;
    RECT t = right ? RECT{ cx, a.top, a.right, a.bottom } : RECT{ a.left, a.top, cx, a.bottom };
    Apply(h, t, s);
}

void encaixe::Tile(HWND h, RECT target) {
    RECT start{};
    if (GetWindowRect(h, &start)) Apply(h, target, start);
}
