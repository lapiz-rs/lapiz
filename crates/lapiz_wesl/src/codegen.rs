#![expect(
    clippy::pub_use,
    reason = "re-export companion proc-macros under lapiz_wesl::codegen"
)]

use std::{fmt, vec};

pub use lapiz_wesl_macros::{wgsl_decls, wgsl_stmts};
use wesl::{
    Error,
    syntax::{
        CompoundStatement, GlobalDeclaration, GlobalDeclarationNode, Statement, StatementNode,
        TranslationUnit,
    },
};

/// A flat sequence of WGSL statements without an enclosing `{ ... }` block scope.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StmtList(pub Vec<StatementNode>);

impl StmtList {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, stmt: impl Into<Statement>) {
        self.0.push(stmt.into().into());
    }

    pub fn push_node(&mut self, stmt: StatementNode) {
        self.0.push(stmt);
    }

    /// Unwraps a [`Statement::Compound`] into its inner statement list.
    /// Non-compound statements are wrapped as a single-element list.
    pub fn from_compound(stmt: Statement) -> Self {
        match stmt {
            Statement::Compound(block) => Self(block.statements),
            other => Self(vec![other.into()]),
        }
    }

    /// Wraps this statement list into a single [`Statement::Compound`] block.
    pub fn into_compound(self) -> Statement {
        Statement::Compound(CompoundStatement {
            attributes: Vec::new(),
            statements: self.0,
        })
    }

    /// Parses a sequence of WGSL statements by wrapping `source` inside a temporary function body.
    pub fn parse_statements(source: &str) -> Result<Self, Error> {
        if source.trim().is_empty() {
            return Ok(Self::new());
        }

        let wrapped = format!("fn __lapiz_stmts__() {{\n{source}\n}}");
        let unit = wrapped.parse::<TranslationUnit>()?;
        let Some(decl) = unit.global_declarations.into_iter().next() else {
            return Ok(Self::new());
        };
        let GlobalDeclaration::Function(func) = decl.into_inner() else {
            return Ok(Self::new());
        };

        Ok(Self(func.body.statements))
    }
}

impl From<Statement> for StmtList {
    fn from(stmt: Statement) -> Self {
        Self(vec![stmt.into()])
    }
}

impl From<StatementNode> for StmtList {
    fn from(stmt: StatementNode) -> Self {
        Self(vec![stmt])
    }
}

impl From<Vec<StatementNode>> for StmtList {
    fn from(stmts: Vec<StatementNode>) -> Self {
        Self(stmts)
    }
}

impl IntoIterator for StmtList {
    type Item = StatementNode;
    type IntoIter = vec::IntoIter<StatementNode>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl Extend<Statement> for StmtList {
    fn extend<T: IntoIterator<Item = Statement>>(&mut self, iter: T) {
        self.0.extend(iter.into_iter().map(Into::into));
    }
}

impl Extend<StatementNode> for StmtList {
    fn extend<T: IntoIterator<Item = StatementNode>>(&mut self, iter: T) {
        self.0.extend(iter);
    }
}

impl Extend<StmtList> for StmtList {
    fn extend<T: IntoIterator<Item = StmtList>>(&mut self, iter: T) {
        for list in iter {
            self.0.extend(list.0);
        }
    }
}

impl FromIterator<Statement> for StmtList {
    fn from_iter<T: IntoIterator<Item = Statement>>(iter: T) -> Self {
        Self(iter.into_iter().map(Into::into).collect())
    }
}

impl FromIterator<StatementNode> for StmtList {
    fn from_iter<T: IntoIterator<Item = StatementNode>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl fmt::Display for StmtList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, stmt) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{stmt}")?;
        }
        Ok(())
    }
}

/// A flat sequence of WGSL top-level global declarations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeclList(pub Vec<GlobalDeclarationNode>);

impl DeclList {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, decl: impl Into<GlobalDeclaration>) {
        self.0.push(decl.into().into());
    }

    pub fn push_node(&mut self, decl: GlobalDeclarationNode) {
        self.0.push(decl);
    }

    /// Parses top-level WGSL declarations from `source`.
    pub fn parse_declarations(source: &str) -> Result<Self, Error> {
        if source.trim().is_empty() {
            return Ok(Self::new());
        }

        let unit = source.parse::<TranslationUnit>()?;
        Ok(Self(unit.global_declarations))
    }
}

impl From<GlobalDeclaration> for DeclList {
    fn from(decl: GlobalDeclaration) -> Self {
        Self(vec![decl.into()])
    }
}

impl From<GlobalDeclarationNode> for DeclList {
    fn from(decl: GlobalDeclarationNode) -> Self {
        Self(vec![decl])
    }
}

impl From<Vec<GlobalDeclarationNode>> for DeclList {
    fn from(decls: Vec<GlobalDeclarationNode>) -> Self {
        Self(decls)
    }
}

impl IntoIterator for DeclList {
    type Item = GlobalDeclarationNode;
    type IntoIter = vec::IntoIter<GlobalDeclarationNode>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl Extend<GlobalDeclaration> for DeclList {
    fn extend<T: IntoIterator<Item = GlobalDeclaration>>(&mut self, iter: T) {
        self.0.extend(iter.into_iter().map(Into::into));
    }
}

impl Extend<GlobalDeclarationNode> for DeclList {
    fn extend<T: IntoIterator<Item = GlobalDeclarationNode>>(&mut self, iter: T) {
        self.0.extend(iter);
    }
}

impl Extend<DeclList> for DeclList {
    fn extend<T: IntoIterator<Item = DeclList>>(&mut self, iter: T) {
        for list in iter {
            self.0.extend(list.0);
        }
    }
}

impl FromIterator<GlobalDeclaration> for DeclList {
    fn from_iter<T: IntoIterator<Item = GlobalDeclaration>>(iter: T) -> Self {
        Self(iter.into_iter().map(Into::into).collect())
    }
}

impl FromIterator<GlobalDeclarationNode> for DeclList {
    fn from_iter<T: IntoIterator<Item = GlobalDeclarationNode>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl fmt::Display for DeclList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, decl) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{decl}")?;
        }
        Ok(())
    }
}

/// A parsed WESL/WGSL module template that supports structured AST declaration injection and
/// in-place placeholder statement expansion.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleTemplate(pub TranslationUnit);

impl ModuleTemplate {
    pub fn parse(source: &str) -> Result<Self, Error> {
        Ok(Self(source.parse::<TranslationUnit>()?))
    }

    pub fn add_declaration(&mut self, decl: impl Into<GlobalDeclaration>) {
        self.0.global_declarations.push(decl.into().into());
    }

    pub fn add_declarations(&mut self, decls: DeclList) {
        self.0.global_declarations.extend(decls.0);
    }

    /// Replaces every bare `placeholder_fn();` call statement inside function bodies with the
    /// statements in `stmts`, flattened into the enclosing block without introducing a new scope.
    pub fn replace_call_stmt(&mut self, placeholder_fn: &str, stmts: &StmtList) {
        for decl in &mut self.0.global_declarations {
            if let GlobalDeclaration::Function(func) = decl.node_mut() {
                replace_in_compound(&mut func.body, placeholder_fn, &stmts.0);
            }
        }
    }

    pub fn into_unit(self) -> TranslationUnit {
        self.0
    }
}

impl From<TranslationUnit> for ModuleTemplate {
    fn from(unit: TranslationUnit) -> Self {
        Self(unit)
    }
}

impl From<ModuleTemplate> for TranslationUnit {
    fn from(template: ModuleTemplate) -> Self {
        template.0
    }
}

impl fmt::Display for ModuleTemplate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn replace_in_compound(
    block: &mut CompoundStatement,
    placeholder_fn: &str,
    replacement: &[StatementNode],
) {
    let mut out = Vec::with_capacity(block.statements.len());
    for mut stmt in block.statements.drain(..) {
        let is_placeholder = matches!(
            stmt.node(),
            Statement::FunctionCall(call)
                if call.call.ty.path.is_none()
                    && call.call.ty.template_args.is_none()
                    && call.call.arguments.is_empty()
                    && call.call.ty.ident.name().as_str() == placeholder_fn
        );
        if is_placeholder {
            out.extend(replacement.iter().cloned());
            continue;
        }

        match stmt.node_mut() {
            Statement::Compound(inner) => replace_in_compound(inner, placeholder_fn, replacement),
            Statement::If(if_stmt) => {
                replace_in_compound(&mut if_stmt.if_clause.body, placeholder_fn, replacement);
                for clause in &mut if_stmt.else_if_clauses {
                    replace_in_compound(&mut clause.body, placeholder_fn, replacement);
                }
                if let Some(clause) = &mut if_stmt.else_clause {
                    replace_in_compound(&mut clause.body, placeholder_fn, replacement);
                }
            }
            Statement::Switch(switch_stmt) => {
                for clause in &mut switch_stmt.clauses {
                    replace_in_compound(&mut clause.body, placeholder_fn, replacement);
                }
            }
            Statement::Loop(loop_stmt) => {
                replace_in_compound(&mut loop_stmt.body, placeholder_fn, replacement);
                if let Some(cont) = &mut loop_stmt.continuing {
                    replace_in_compound(&mut cont.body, placeholder_fn, replacement);
                }
            }
            Statement::For(for_stmt) => {
                replace_in_compound(&mut for_stmt.body, placeholder_fn, replacement);
            }
            Statement::While(while_stmt) => {
                replace_in_compound(&mut while_stmt.body, placeholder_fn, replacement);
            }
            _ => {}
        }

        out.push(stmt);
    }
    block.statements = out;
}

#[cfg(test)]
mod tests {
    #[allow(
        clippy::wildcard_imports,
        reason = "wesl quote macros resolve syntax types from this prelude"
    )]
    use wesl::syntax::*;
    use wesl_quote::quote_statement;

    use crate::codegen::{DeclList, ModuleTemplate, StmtList, wgsl_decls, wgsl_stmts};

    #[test]
    fn wgsl_stmts_produces_flat_statements_without_braces() {
        let a = Ident::new("a".into());
        let b = Ident::new("b".into());
        let stmts = wgsl_stmts! {
            let #a = 1.0;
            let #b = #a + 2.0;
        };

        assert_eq!(stmts.len(), 2);
        let rendered = stmts.to_string();
        assert!(!rendered.starts_with('{'));
        assert!(rendered.contains("let a = 1.0;"));
        assert!(rendered.contains("let b = a + 2.0;"));
    }

    #[test]
    fn wgsl_decls_produces_multiple_declarations() {
        let name = Ident::new("buf".into());
        let decls = wgsl_decls! {
            struct Foo { x: f32 }
            @group(0) @binding(0) var<storage, read> #name: Foo;
        };

        assert_eq!(decls.len(), 2);
        let rendered = decls.to_string();
        assert!(rendered.contains("struct Foo"));
        assert!(rendered.contains("var<storage, read> buf: Foo;"));
    }

    #[test]
    fn parse_statements_handles_valid_and_invalid_wgsl() {
        let stmts = StmtList::parse_statements("let x = 1.0;\nlet y = x * 2.0;").unwrap();
        assert_eq!(stmts.len(), 2);

        let empty = StmtList::parse_statements("   \n  ").unwrap();
        assert!(empty.is_empty());

        assert!(StmtList::parse_statements("let = ;").is_err());
    }

    #[test]
    fn parse_declarations_extracts_top_level_items() {
        let decls = DeclList::parse_declarations(
            "fn helper(x: f32) -> f32 { return x; }\nconst K: f32 = 1.0;",
        )
        .unwrap();
        assert_eq!(decls.len(), 2);
    }

    #[test]
    fn into_compound_embeds_in_quote_statement() {
        let inner = wgsl_stmts! {
            let x = 1u;
            let y = x + 1u;
        }
        .into_compound();
        let outer = quote_statement! {
            if true {
                #stmt@inner
            }
        };
        assert!(outer.to_string().contains("let y = x + 1u;"));
    }

    #[test]
    fn module_template_replaces_nested_and_repeated_placeholders() {
        let mut template = ModuleTemplate::parse(
            r#"
            fn main() {
                for (var i = 0u; i < 4u; i++) {
                    __codegen_body();
                }
                __codegen_body();
            }
            "#,
        )
        .unwrap();

        let body = wgsl_stmts! {
            let x = 1u;
            let y = x + 2u;
        };
        template.replace_call_stmt("__codegen_body", &body);

        let rendered = template.to_string();
        assert!(!rendered.contains("__codegen_body"));
        assert_eq!(rendered.matches("let x = 1u;").count(), 2);
        assert_eq!(rendered.matches("let y = x + 2u;").count(), 2);
    }
}
