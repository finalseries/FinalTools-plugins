//! What only the windows need is loaded with the first of them: the process that stays with FinalTools has none.

fn main() {
    // Its name and picture, for where Windows shows its program.
    program_about::embed();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    for name in [
        "comctl32",
        "d2d1",
        "d3d11",
        "dwmapi",
        "dwrite",
        "dxgi",
        "imm32",
        "uiautomationcore",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{name}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
}
