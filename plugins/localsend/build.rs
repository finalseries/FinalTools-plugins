//! The question whether to take a file is a task dialog, which only the newer common controls have: a program gets those by
//! asking for them in its manifest. They are loaded with the first question, not with the process that waits for one.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    // For the tests' programs as well.
    for arg in [
        "/MANIFEST:EMBED",
        "/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'",
        "/DELAYLOAD:comctl32.dll",
        "delayimp.lib",
    ] {
        println!("cargo:rustc-link-arg={arg}");
    }
}
