//! Embed the package icon at the resource ID that GPUI loads on Windows.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "gui")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=wanderbooks.rc");
        println!("cargo:rerun-if-changed=../../deploy/packaging/icons/wanderbooks.ico");
        embed_resource::compile_for("wanderbooks.rc", ["wanderbooks"], embed_resource::NONE)
            .manifest_required()
            .expect("embed the Wanderbooks window icon");
    }
}
