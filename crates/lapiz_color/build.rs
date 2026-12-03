use wesl::PackageBuilder;

fn main() {
    println!("cargo:rerun-if-changed=shaders");

    PackageBuilder::new("color")
        .scan_root("shaders")
        .unwrap()
        .validate()
        .inspect_err(|e| panic!("{e}"))
        .unwrap()
        .build_artifact()
        .unwrap();
}
