//! ビルドスクリプト
//!
//! - memory.x をリンカが見つけられる場所にコピーし、リンカスクリプトを指定する
//! - ファームウェアに埋め込むバージョン文字列を決める
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("memory.x", out.join("memory.x")).unwrap();
    println!("cargo::rustc-link-search={}", out.display());
    println!("cargo::rerun-if-changed=memory.x");

    println!("cargo::rustc-link-arg-bins=--nmagic");
    println!("cargo::rustc-link-arg-bins=-Tlink.x");
    // boot2 を置く .boot2 セクションの定義（embassy-rp が用意する）
    println!("cargo::rustc-link-arg-bins=-Tlink-rp.x");
    println!("cargo::rustc-link-arg-bins=-Tdefmt.x");

    // リリース版の番号を名乗るのは CI の main のビルドだけ（CI が FW_VERSION で渡す）。
    // 指定がなければ手元のビルドとみなして -dev を付ける
    println!("cargo::rerun-if-env-changed=FW_VERSION");
    let version = env::var("FW_VERSION").unwrap_or_else(|_| format!("{}-dev", env::var("CARGO_PKG_VERSION").unwrap()));
    println!("cargo::rustc-env=FW_VERSION={version}");
}
