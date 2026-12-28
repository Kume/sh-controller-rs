// C++ 版ファームウェアの SHConfig で設定バイナリを読み、ToString の結果を出力する。
// Rust 版 (shared/src/config.rs) が同じ結果になることを shared/tests/cpp_oracle.rs で比べるための期待値を作る。
//
// 入力 (標準入力) は 1 行 1 ケース: `名前 許可するキーパッドID(16進,カンマ区切り) 設定バイナリ(16進,空白区切り)`
// 許可リストに `default` と書くと、設定を読まずに既定の設定 (左手用) を出力する。
// `#` で始まる行と空行は無視する。
#include <cstdio>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

#include "SHConfig.h"

int main() {
    std::string line;
    while (std::getline(std::cin, line)) {
        if (line.empty() || line[0] == '#') {
            continue;
        }
        std::istringstream in(line);
        std::string name, allowed;
        in >> name >> allowed;
        std::cout << "== " << name << "\r\n";

        if (allowed == "default") {
            std::cout << SHConfig::defaultConfig(KeypadId::ShControllerNrf52XiaoL)->ToString();
            continue;
        }

        std::vector<KeypadId> ids;
        std::istringstream allowedIn(allowed);
        std::string id;
        while (std::getline(allowedIn, id, ',')) {
            ids.push_back(static_cast<KeypadId>(std::stoul(id, nullptr, 16)));
        }

        // C++ 版はデータの長さを見ずに読むので、実機と同じく 512 バイトのバッファに入れる
        uint8_t data[512] = {0};
        std::string byte;
        size_t size = 0;
        while (in >> byte && size < sizeof(data)) {
            data[size++] = static_cast<uint8_t>(std::stoul(byte, nullptr, 16));
        }

        SHConfig config(data, ids);
        if (!config.isValid()) {
            std::cout << "error " << static_cast<int>(config.error()) << "\r\n";
        } else {
            std::cout << config.ToString();
        }
    }
    return 0;
}
