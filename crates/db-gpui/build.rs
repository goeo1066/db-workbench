fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=db-workbench.rc");
    println!("cargo:rerun-if-changed=../../assets/app-icon.ico");
    #[cfg(windows)]
    embed_resource::compile_for("db-workbench.rc", ["db-workbench"], embed_resource::NONE)
        .manifest_required()
        .expect("DB Workbench Windows icon resource");
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        // GPUI's native initialization exhausts the default 1 MiB Windows
        // executable stack in unoptimized builds. Reserve 8 MiB for the UI
        // main thread in both the application and its native integration test.
        // Keep the commit amount at the OS default: this is address space,
        // not an eager 8 MiB physical allocation per window or SQL session.
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
}
