use std::{borrow::Cow, str::FromStr as _};

use wesl::{
    CompileOptions, Compiler, Error, Feature,
    package::{StaticPackage, StaticPackageModule},
    resolver::VirtualResolver,
    syntax::{ModulePath, PathOrigin, TranslationUnit},
};

use crate::codegen::ModuleTemplate;

const MAIN_MODULE_PATH: &str = "package::main";

/// A WESL/WGSL module input accepted by [`JitCompiler`].
pub enum WeslSource<'a> {
    Source(Cow<'a, str>),
    Unit(TranslationUnit),
}

impl<'a> From<&'a str> for WeslSource<'a> {
    fn from(source: &'a str) -> Self {
        Self::Source(Cow::Borrowed(source))
    }
}

impl From<String> for WeslSource<'_> {
    fn from(source: String) -> Self {
        Self::Source(Cow::Owned(source))
    }
}

impl<'a> From<Cow<'a, str>> for WeslSource<'a> {
    fn from(source: Cow<'a, str>) -> Self {
        Self::Source(source)
    }
}

impl From<TranslationUnit> for WeslSource<'_> {
    fn from(unit: TranslationUnit) -> Self {
        Self::Unit(unit)
    }
}

impl From<ModuleTemplate> for WeslSource<'_> {
    fn from(template: ModuleTemplate) -> Self {
        Self::Unit(template.into_unit())
    }
}

/// Builder-style in-memory WESL-to-WGSL compiler.
pub struct JitCompiler<'a> {
    compiler: Compiler<VirtualResolver<'a>>,
    main_path: ModulePath,
}

impl<'a> JitCompiler<'a> {
    /// Creates a new compiler with the given main module source or AST.
    pub fn new(main: impl Into<WeslSource<'a>>) -> Self {
        let mut resolver = VirtualResolver::new();
        let main_path =
            ModulePath::from_str(MAIN_MODULE_PATH).expect("constant main module path should parse");
        add_source(&mut resolver, main_path.clone(), main.into());

        Self {
            compiler: Compiler::default().with_resolver(resolver),
            main_path,
        }
    }

    /// Registers a packaged shader dependency (and its transitive dependencies).
    pub fn with_package(mut self, pkg: &StaticPackage) -> Self {
        add_package(&mut self.compiler.resolver, pkg);
        self
    }

    /// Registers multiple packaged shader dependencies.
    pub fn with_packages<'p>(mut self, pkgs: impl IntoIterator<Item = &'p StaticPackage>) -> Self {
        for pkg in pkgs {
            add_package(&mut self.compiler.resolver, pkg);
        }
        self
    }

    /// Adds a virtual module at `path` (e.g. `"package::icc_transform"`).
    ///
    /// # Panics
    ///
    /// Panics if `path` is not a valid WESL module path.
    pub fn with_module(mut self, path: &str, source: impl Into<WeslSource<'a>>) -> Self {
        let module_path = ModulePath::from_str(path)
            .unwrap_or_else(|e| panic!("invalid WESL module path '{path}': {e}"));
        add_source(&mut self.compiler.resolver, module_path, source.into());
        self
    }

    /// Conditionally adds a virtual module when `source` is `Some`.
    pub fn with_optional_module(
        self,
        path: &str,
        source: Option<impl Into<WeslSource<'a>>>,
    ) -> Self {
        match source {
            Some(source) => self.with_module(path, source),
            None => self,
        }
    }

    /// Sets a conditional compilation feature flag (consuming builder style).
    pub fn with_feature(mut self, name: impl ToString, value: impl Into<Feature>) -> Self {
        self.compiler.options.features.set(name, value);
        self
    }

    /// Sets a conditional compilation feature flag in place for multi-variant compilation.
    pub fn set_feature(&mut self, name: impl ToString, value: impl Into<Feature>) -> &mut Self {
        self.compiler.options.features.set(name, value);
        self
    }

    /// Customizes underlying [`CompileOptions`].
    pub fn with_options(mut self, f: impl FnOnce(&mut CompileOptions)) -> Self {
        f(&mut self.compiler.options);
        self
    }

    /// Compiles the configured WESL module into a WGSL string.
    pub fn compile(&self) -> Result<String, Error> {
        let compiled = self.compiler.compile_module(&self.main_path)?;
        Ok(compiled.to_string())
    }
}

fn add_source<'a>(resolver: &mut VirtualResolver<'a>, path: ModulePath, source: WeslSource<'a>) {
    match source {
        WeslSource::Source(code) => resolver.add_module(path, code),
        WeslSource::Unit(unit) => resolver.add_translation_unit(path, unit),
    }
}

fn add_package(resolver: &mut VirtualResolver<'_>, pkg: &StaticPackage) {
    add_package_module(
        resolver,
        pkg.root,
        ModulePath::new(PathOrigin::Package(pkg.root.name.to_string()), Vec::new()),
    );
    for dep in pkg.dependencies {
        add_package(resolver, dep);
    }
}

fn add_package_module(
    resolver: &mut VirtualResolver<'_>,
    module: &'static StaticPackageModule,
    base_path: ModulePath,
) {
    resolver.add_module(base_path.clone(), module.source.into());

    for submodule in module.submodules {
        let mut path = base_path.clone();
        path.push(submodule.name);
        add_package_module(resolver, submodule, path);
    }
}

#[cfg(test)]
mod tests {
    #[allow(
        clippy::wildcard_imports,
        reason = "wesl quote macros resolve syntax types from this prelude"
    )]
    use wesl::syntax::*;

    use crate::{
        codegen::{ModuleTemplate, wgsl_stmts},
        jit::JitCompiler,
    };

    #[test]
    fn compiles_with_virtual_module_and_multi_variant_features() {
        let mut template = ModuleTemplate::parse(
            r#"
            import package::helper::helper_val;

            @compute @workgroup_size(1)
            fn main() {
                __codegen_body();
            }
            "#,
        )
        .unwrap();

        let body = wgsl_stmts! {
            @if(USE_HELPER)
            let v = helper_val();
            @if(!USE_HELPER)
            let v = 0.0;
        };
        template.replace_call_stmt("__codegen_body", &body);

        let mut compiler = JitCompiler::new(template)
            .with_module("package::helper", "fn helper_val() -> f32 { return 1.0; }")
            .with_optional_module("package::unused", None::<&str>);

        let with_helper = compiler.set_feature("USE_HELPER", true).compile().unwrap();
        let without_helper = compiler.set_feature("USE_HELPER", false).compile().unwrap();

        assert!(with_helper.contains("helper_val"));
        assert!(!without_helper.contains("helper_val"));
    }
}
