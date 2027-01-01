//! The program's own folder can be written to by any program of the person's (GAPS.md §4): the libraries it names are
//! taken from System32 alone, never from beside it. `main` says the same for those loaded later.

fn main() {
    // Its name and picture, for where Windows shows its program.
    program_about::embed();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // That holds for the libraries this program names, not for those they name in turn (icuuc.dll: icu.dll, dcomp.dll:
        // Microsoft.Internal.WarpPal.dll). So the ones Windows does not keep by name (KnownDLLs) wait until `main` has
        // spoken, which holds for all.
        for name in [
            "cfgmgr32",
            "d2d1",
            "d3d11",
            "dcomp",
            "dwmapi",
            "dwrite",
            "dxgi",
            "icuuc",
            "iphlpapi",
            "netapi32",
            "powrprof",
            "uiautomationcore",
            "userenv",
            "wevtapi",
            "winmm",
            "wtsapi32",
        ] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{name}.dll");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
