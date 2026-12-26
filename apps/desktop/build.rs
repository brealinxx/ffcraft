fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=AppIcon.ico");
        println!("cargo::rerun-if-changed=desktop.rc");
        embed_resource::compile("desktop.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed desktop icon");
    }
}
