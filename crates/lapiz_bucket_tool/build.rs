use lapiz_image::image;
use lapiz_render::render;
use wesl::Compiler;

fn main() {
    println!("cargo:rerun-if-changed=shaders");

    let mut compiler = Compiler::default();
    compiler.options.dependencies.push(&image::PACKAGE);
    compiler.options.dependencies.push(&render::PACKAGE);

    for name in [
        "thresholding",
        "seed_mode",
        "grow",
        "ccl",
        "close_gap_and_feather",
    ] {
        compiler
            .compile(format!("shaders/{name}.wesl"))
            .inspect_err(|e| panic!("{e}"))
            .unwrap()
            .write_artifact(name);
    }
}
