fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        // GPUI's native initialization exhausts the default 1 MiB Windows
        // executable stack in unoptimized builds. Reserve 8 MiB for the UI
        // main thread in both the application and its native integration test.
        // Keep the commit amount at the OS default: this is address space,
        // not an eager 8 MiB physical allocation per window or SQL session.
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
}
