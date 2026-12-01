#pragma once
// Bateria dos iPhones/iPads pareados com este PC (iPhone no cabo ou com "Sincronizar via Wi-Fi" no iTunes/Apple Devices).
#include <string>
#include <vector>

namespace iphone {
struct Bateria { std::wstring nome; int pct = -1; bool carregando = false; };
std::vector<Bateria> Ler();  // bloqueia (rede): chamar fora da thread da interface
}
