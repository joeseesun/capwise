#[path = "../../scripts/diagnostic-build.rs"]
mod diagnostic_build;

fn main() {
    diagnostic_build::emit();
    cap_i18n_build::build("locales");

    // The pace arithmetic is a root-workspace crate so `cargo test -p
    // cap-teleprompter-pace` covers it. This workspace cannot depend on a
    // root-workspace crate (its own lock and patches), so the same file is
    // compiled in here.
    let pace = std::path::Path::new("../../crates/teleprompter-pace/src/lib.rs");
    println!("cargo:rerun-if-changed={}", pace.display());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(
        out.join("teleprompter_pace.rs"),
        std::fs::read(pace).expect("read the teleprompter pace"),
    )
    .unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=native/exception_guard.m");
        cc::Build::new()
            .file("native/exception_guard.m")
            .flag("-fobjc-exceptions")
            .flag("-fno-objc-arc")
            .compile("cap_exception_guard");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Export dispatch constructs media futures on the UI thread before Tokio can poll them.
        println!("cargo:rustc-link-arg-bin=cap-gpui=/STACK:16777216");
    }

    let icon = "icons/icon.ico";
    println!("cargo:rerun-if-changed={icon}");
    tauri_winres::WindowsResource::new()
        .set_icon_with_id(icon, "1")
        .set("ProductName", "Cap")
        .set("FileDescription", "Cap")
        .set("OriginalFilename", "Cap.exe")
        .compile()
        .expect("failed to compile the Cap Windows icon resource");
}
