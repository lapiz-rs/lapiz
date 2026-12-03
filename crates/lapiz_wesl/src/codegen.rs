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

#[cfg(test)]
mod tests {
    #[allow(
        clippy::wildcard_imports,
        reason = "wesl quote macros resolve syntax types from this prelude"
    )]
    use wesl::syntax::*;
    use wesl_quote::quote_statement;

    use super::{DeclList, StmtList, wgsl_decls, wgsl_stmts};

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
}
