use lapiz_image::image;
use wesl::Compiler;

fn main() {
    println!("cargo:rerun-if-changed=shaders");

    let mut compiler = Compiler::default();
    compiler.options.dependencies.push(&image::PACKAGE);

    for name in ["render", "composite", "preview"] {
        compiler
            .compile(format!("shaders/{name}.wesl"))
            .inspect_err(|e| panic!("{e}"))
            .unwrap()
            .write_artifact(name);
    }
}
