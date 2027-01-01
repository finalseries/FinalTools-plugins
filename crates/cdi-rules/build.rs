fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for part in ["src/shim.cpp", "src/mfc.h", "upstream"] {
        println!("cargo:rerun-if-changed={part}");
    }
    // It is of Windows' own types all through. Without it `read` knows nothing.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut build = cc::Build::new();
    build.cpp(true).std("c++17").flag("/EHsc").flag("/utf-8");
    build.include("src").include("upstream").warnings(false);
    build.file("src/shim.cpp").compile("cdi_rules");
}
