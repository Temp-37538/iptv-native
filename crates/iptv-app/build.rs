//! What the executable carries: libmpv when `IPTV_LIBMPV` names its gzip, and
//! an icon and a name, which only a Windows build can embed. Also where Windows
//! looks for the libraries it is linked to.
const DELAYED: [&str; 11] = [
    "advapi32",
    "bcrypt",
    "comctl32",
    "dcomp",
    "dwmapi",
    "dwrite",
    "dxgi",
    "propsys",
    "uiautomationcore",
    "userenv",
    "uxtheme",
];

fn main() {
    println!("cargo:rerun-if-env-changed=IPTV_LIBMPV");
    let libmpv = std::env::var("IPTV_LIBMPV").ok().map(|path| {
        println!("cargo:rerun-if-changed={path}");
        std::fs::read(&path).expect("IPTV_LIBMPV readable")
    });
    let carried = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("libmpv.gz");
    std::fs::write(carried, libmpv.unwrap_or_default()).expect("libmpv.gz written");

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // `LOAD_LIBRARY_SEARCH_SYSTEM32`, for the libraries loaded ahead of
        // `main`; `native/libraries.rs` sees to the others.
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
        // It does not reach those that these load in turn: the ones that do so
        // wait for their first use. The tests do not use them all (4199).
        for name in DELAYED {
            println!("cargo:rustc-link-arg=/DELAYLOAD:{name}.dll");
        }
        println!("cargo:rustc-link-arg=delayimp.lib");
        println!("cargo:rustc-link-arg=/IGNORE:4199");
    }

    println!("cargo:rerun-if-changed=assets/iptv.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/iptv.ico").set("ProductName", "IPTV").set("FileDescription", "IPTV");
        resource.compile().expect("icon embedded");
    }
}
