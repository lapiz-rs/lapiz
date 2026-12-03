use wesl::{Compiler, PackageBuilder};

fn main() {
    println!("cargo:rerun-if-changed=src/shaders");

    PackageBuilder::new("image")
        .scan_root("src/shaders")
        .unwrap()
        .validate()
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .build_artifact()
        .unwrap();

    Compiler::default()
        .compile("src/shaders/scan_pixels.wesl")
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .write_artifact("scan_pixels");
}
