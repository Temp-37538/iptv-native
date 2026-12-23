//! What the executable carries: libmpv when `IPTV_LIBMPV` names its gzip, and
//! an icon and a name, which only a Windows build can embed.
fn main() {
    println!("cargo:rerun-if-env-changed=IPTV_LIBMPV");
    let libmpv = std::env::var("IPTV_LIBMPV").ok().map(|path| {
        println!("cargo:rerun-if-changed={path}");
        std::fs::read(&path).expect("IPTV_LIBMPV readable")
    });
    let carried = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("libmpv.gz");
    std::fs::write(carried, libmpv.unwrap_or_default()).expect("libmpv.gz written");

    println!("cargo:rerun-if-changed=assets/iptv.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/iptv.ico").set("ProductName", "IPTV").set("FileDescription", "IPTV");
        resource.compile().expect("icon embedded");
    }
}
