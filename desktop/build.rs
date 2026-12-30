fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/stream.rc");
        println!("cargo:rerun-if-changed=assets/stream.ico");
        embed_resource::compile(
            "assets/stream.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("embed the Stream icon in launcher.exe and stream.exe");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let path = format!("{dir}/../macos/Info.plist");
        println!("cargo:rerun-if-changed={path}");
        println!("cargo:rustc-link-arg-bin=stream=-Wl,-sectcreate,__TEXT,__info_plist,{path}");
    }
}
