use std::str::FromStr as _;

use anyhow::Result;
use wesl::{
    Compiler,
    package::{StaticPackage, StaticPackageModule},
    resolver::VirtualResolver,
    syntax::{ModulePath, PathOrigin, TranslationUnit},
};

pub fn compile_wesl(shader: String, dependencies: &[&StaticPackage]) -> Result<String> {
    compile_wesl_with_config(shader, dependencies, |_| {})
}

pub fn compile_wesl_with_config_and_include<'a>(
    shader: String,
    dependencies: &[&StaticPackage],
    include: impl Fn(&mut VirtualResolver<'a>),
    config: impl Fn(&mut Compiler<VirtualResolver<'a>>),
) -> Result<String> {
    let mut resolver = VirtualResolver::new();
    let main_path = ModulePath::from_str("package::main").unwrap();
    resolver.add_module(main_path.clone(), shader.into());
    compile_resolved(resolver, &main_path, dependencies, include, config)
}

pub fn compile_wesl_with_config<'a>(
    shader: String,
    dependencies: &[&StaticPackage],
    config: impl Fn(&mut Compiler<VirtualResolver<'a>>),
) -> Result<String> {
    compile_wesl_with_config_and_include(shader, dependencies, |_| {}, config)
}

pub fn compile_wesl_unit(
    shader: TranslationUnit,
    dependencies: &[&StaticPackage],
) -> Result<String> {
    compile_wesl_unit_with_config(shader, dependencies, |_| {})
}

pub fn compile_wesl_unit_with_config_and_include<'a>(
    shader: TranslationUnit,
    dependencies: &[&StaticPackage],
    include: impl Fn(&mut VirtualResolver<'a>),
    config: impl Fn(&mut Compiler<VirtualResolver<'a>>),
) -> Result<String> {
    let mut resolver = VirtualResolver::new();
    let main_path = ModulePath::from_str("package::main").unwrap();
    resolver.add_translation_unit(main_path.clone(), shader);
    compile_resolved(resolver, &main_path, dependencies, include, config)
}

pub fn compile_wesl_unit_with_config<'a>(
    shader: TranslationUnit,
    dependencies: &[&StaticPackage],
    config: impl Fn(&mut Compiler<VirtualResolver<'a>>),
) -> Result<String> {
    compile_wesl_unit_with_config_and_include(shader, dependencies, |_| {}, config)
}

fn compile_resolved<'a>(
    mut resolver: VirtualResolver<'a>,
    main_path: &ModulePath,
    dependencies: &[&StaticPackage],
    include: impl Fn(&mut VirtualResolver<'a>),
    config: impl Fn(&mut Compiler<VirtualResolver<'a>>),
) -> Result<String> {
    for pkg in dependencies {
        add_module(
            &mut resolver,
            pkg.root,
            ModulePath::new(PathOrigin::Package(pkg.root.name.to_string()), Vec::new()),
        );
    }

    include(&mut resolver);

    let mut compiler = Compiler::default().with_resolver(resolver);
    config(&mut compiler);
    let shader = compiler.compile_module(main_path)?;

    Ok(shader.to_string())
}

fn add_module(
    resolver: &mut VirtualResolver<'_>,
    module: &StaticPackageModule,
    base_path: ModulePath,
) {
    resolver.add_module(base_path.clone(), module.source.into());

    for submodule in module.submodules {
        let mut path = base_path.clone();
        path.push(submodule.name);
        add_module(resolver, submodule, path);
    }
}
