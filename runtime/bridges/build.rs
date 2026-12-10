fn main() {
    let vendor = std::path::Path::new("baseband/vendor");
    println!("cargo:rerun-if-changed={}", vendor.display());
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android" || os == "linux") {
        let mut c = cc::Build::new();
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
            c.compiler(std::path::Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../ndk-cc"));
        }
        c.std("gnu11").warnings(true);
        for file in [
            "qmi/qmi_core.c",
            "qmi/qmi_msgs.c",
            "qmi/qmi_sim.c",
            "qmi/qmux_proxy.c",
            "qmi/voice_state.c",
            "baseband/sim.c",
            "baseband/celldata.c",
            "shim.c",
        ] {
            c.file(vendor.join(file));
        }
        c.compile("oneios_qmux");
    }
}
