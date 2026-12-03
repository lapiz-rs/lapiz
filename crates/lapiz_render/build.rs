use wesl::{Compiler, PackageBuilder};

fn main() {
    println!("cargo:rerun-if-changed=src/shaders");

    PackageBuilder::new("render")
        .scan_root("src/shaders")
        .unwrap()
        .validate()
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .build_artifact()
        .unwrap();

    Compiler::default()
        .compile("src/shaders/fullscreen_vertex.wesl")
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .write_artifact("fullscreen_vertex");
}
