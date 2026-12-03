use lapiz_image::image;
use wesl::{Compiler, PackageBuilder};

fn main() {
    println!("cargo:rerun-if-changed=shaders");

    let mut compiler = Compiler::default();
    compiler.options.dependencies.push(&image::PACKAGE);

    compiler
        .compile("shaders/compose_stroke_preview.wesl")
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .write_artifact("compose_stroke_preview");

    PackageBuilder::new("brush")
        .scan_root("shaders")
        .unwrap()
        .validate()
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .build_artifact()
        .unwrap();
}
