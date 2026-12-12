//! GLSL source loading, tooling tokens, and Naga's lowered syntax tree.
//! No graphics device is required. Include activity uses the GLSL preprocessor.
mod conditional;
pub use conditional::{IncludeState, glsl_version};
mod lexer;
pub use lexer::{Token, TokenKind, lex, lex_with_line_comments};
use prism_core::{Error, Result, ShaderStage, SourceLocation};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Source {
    pub text: String,
    /// One origin for each expanded source line (one-based line numbers).
    pub lines: Vec<SourceLocation>,
    pub dependencies: BTreeSet<PathBuf>,
}
impl Source {
    pub fn inline(text: impl Into<String>) -> Self {
        let text = text.into();
        let lines = text
            .lines()
            .enumerate()
            .map(|(i, _)| SourceLocation {
                path: "<inline>".into(),
                line: i + 1,
            })
            .collect();
        Self {
            text,
            lines,
            dependencies: BTreeSet::new(),
        }
    }
}

/// Root-confined, cycle-checked includes. Symlinks cannot escape the root.
pub struct SourceLoader {
    root: PathBuf,
}
impl SourceLoader {
    pub fn new(root: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            root: root.as_ref().canonicalize()?,
        })
    }
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Source> {
        self.load_with_options(path, &ParseOptions::default())
    }
    /// Evaluate conditional includes with the same defines used for compilation.
    pub fn load_with_options(
        &self,
        path: impl AsRef<Path>,
        options: &ParseOptions,
    ) -> Result<Source> {
        let mut source = Source::inline("");
        self.expand(
            &self.root.join(path),
            &mut Vec::new(),
            &mut source,
            options,
            &mut IncludeState::default(),
        )?;
        Ok(source)
    }
    fn expand(
        &self,
        path: &Path,
        stack: &mut Vec<PathBuf>,
        source: &mut Source,
        options: &ParseOptions,
        state: &mut IncludeState,
    ) -> Result<()> {
        let path = path
            .canonicalize()
            .map_err(|e| Error::new("include", format!("{}: {e}", path.display())))?;
        if !path.starts_with(&self.root) {
            return Err(Error::new("include", "path escapes shader root"));
        }
        if stack.contains(&path) {
            return Err(Error::new(
                "include",
                format!("cycle at {}", path.display()),
            ));
        }
        if stack.len() >= 32 {
            return Err(Error::new("include", "maximum include depth (32) exceeded"));
        }
        // Bound individual reads as well as total expanded output.
        if path.metadata()?.len() > 4 * 1024 * 1024 {
            return Err(Error::new("include", "source exceeds 4 MiB"));
        }
        let text = std::fs::read_to_string(&path)?;
        stack.push(path.clone());
        source.dependencies.insert(path.clone());
        let mut block_comment = false;
        for (i, line) in text.lines().enumerate() {
            // Mask comments for directive detection, preserving quoted paths.
            let mut visible = String::new();
            let mut chars = line.chars().peekable();
            let mut quoted = false;
            while let Some(c) = chars.next() {
                if block_comment {
                    if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        block_comment = false;
                    }
                } else if !quoted && c == '/' && chars.peek() == Some(&'*') {
                    chars.next();
                    block_comment = true;
                    visible.push(' ');
                } else if !quoted && c == '/' && chars.peek() == Some(&'/') {
                    break;
                } else {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    visible.push(c);
                }
            }
            let directive = visible.trim_start().strip_prefix('#').map(str::trim_start);
            if let Some(rest) = directive
                .and_then(|d| d.strip_prefix("include"))
                .filter(|r| r.starts_with(char::is_whitespace) || r.starts_with('"'))
            {
                if !state.active(&source.text, &options.defines)? {
                    source.text.push('\n');
                    source.lines.push(SourceLocation {
                        path: path.clone(),
                        line: i + 1,
                    });
                    continue;
                }
                let rest = rest.trim();
                let name = rest
                    .strip_prefix('"')
                    .and_then(|r| r.strip_suffix('"'))
                    .filter(|s| !s.contains('"') && !s.is_empty())
                    .ok_or_else(|| {
                        Error::new(
                            "include",
                            format!("{}:{}: expected quoted include", path.display(), i + 1),
                        )
                    })?;
                if Path::new(name).is_absolute() {
                    return Err(Error::new("include", "absolute includes are unsupported"));
                }
                self.expand(
                    &path.parent().expect("canonical file has parent").join(name),
                    stack,
                    source,
                    options,
                    state,
                )?;
            } else {
                source.text.push_str(line);
                source.text.push('\n');
                source.lines.push(SourceLocation {
                    path: path.clone(),
                    line: i + 1,
                });
            }
            if source.text.len() > 4 * 1024 * 1024 {
                return Err(Error::new("include", "expanded source exceeds 4 MiB"));
            }
        }
        stack.pop();
        Ok(())
    }
}

/// GLSL preprocessor definitions (also serve as shader variant configuration).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ParseOptions {
    pub defines: BTreeMap<String, String>,
}

/// Naga lowers syntax during parsing; Prism deliberately reuses this AST instead
/// of maintaining an incompatible second GLSL expression/type hierarchy.
pub struct Ast {
    pub source: Source,
    pub module: naga::Module,
    pub stage: ShaderStage,
}

pub fn naga_stage(stage: ShaderStage) -> Result<naga::ShaderStage> {
    Ok(match stage {
        ShaderStage::Vertex => naga::ShaderStage::Vertex,
        ShaderStage::Fragment => naga::ShaderStage::Fragment,
        ShaderStage::Compute => naga::ShaderStage::Compute,
        _ => return Err(Error::new("parse", "unsupported shader stage")),
    })
}

pub fn parse(source: Source, stage: ShaderStage, options: &ParseOptions) -> Result<Ast> {
    let mut glsl = naga::front::glsl::Options::from(naga_stage(stage)?);
    for (name, value) in &options.defines {
        glsl.defines.insert(name.clone(), value.clone());
    }
    let mut module = naga::front::glsl::Frontend::default()
        .parse(&glsl, &source.text)
        .map_err(|e| {
            let mut diagnostic = e.emit_to_string(&source.text);
            for error in &e.errors {
                let line = error.meta.location(&source.text).line_number as usize;
                if let Some(origin) = line.checked_sub(1).and_then(|i| source.lines.get(i)) {
                    diagnostic.push_str(&format!(
                        "\nsource: {}:{}",
                        origin.path.display(),
                        origin.line
                    ));
                }
            }
            Error::new("parse", diagnostic)
        })?;
    member_arrays(&module.types, &mut module.global_expressions);
    for (_, function) in module.functions.iter_mut() {
        member_arrays(&module.types, &mut function.expressions);
    }
    for entry in &mut module.entry_points {
        member_arrays(&module.types, &mut entry.function.expressions);
    }
    order_functions(&mut module);
    for (_, function) in module.functions.iter_mut() {
        unfold_fall_through(&mut function.body);
    }
    for entry in &mut module.entry_points {
        unfold_fall_through(&mut entry.function.body);
    }
    for (_, function) in module.functions.iter_mut() {
        if let Some(result) = &function.result {
            let zero = function.expressions.append(
                naga::Expression::ZeroValue(result.ty),
                naga::Span::UNDEFINED,
            );
            return_zero(&mut function.body, zero);
        }
    }
    Ok(Ast {
        source,
        module,
        stage,
    })
}

/// The frontend lays a struct's members out as std140, so `float a[6]` in a
/// struct is a wider-strided type than the `float[6](..)` a constructor
/// passes for it. The constructor's array takes the member's type.
fn member_arrays(
    types: &naga::UniqueArena<naga::Type>,
    expressions: &mut naga::Arena<naga::Expression>,
) {
    use naga::{Expression, TypeInner};
    let mut retyped = Vec::new();
    for (_, expression) in expressions.iter() {
        let Expression::Compose { ty, components } = expression else {
            continue;
        };
        let TypeInner::Struct { members, .. } = &types[*ty].inner else {
            continue;
        };
        for (member, component) in members.iter().zip(components) {
            let (TypeInner::Array { base, size, .. }, Expression::Compose { ty: passed, .. }) =
                (&types[member.ty].inner, &expressions[*component])
            else {
                continue;
            };
            if let TypeInner::Array {
                base: passed_base,
                size: passed_size,
                ..
            } = &types[*passed].inner
                && passed_base == base
                && passed_size == size
                && *passed != member.ty
            {
                retyped.push((*component, member.ty));
            }
        }
    }
    for (component, member) in retyped {
        if let Expression::Compose { ty, .. } = &mut expressions[component] {
            *ty = member;
        }
    }
}

fn calls(block: &mut naga::Block, visit: &mut impl FnMut(&mut naga::Handle<naga::Function>)) {
    use naga::Statement;
    for statement in block.iter_mut() {
        match statement {
            Statement::Call { function, .. } => visit(function),
            Statement::Block(body) => calls(body, visit),
            Statement::If { accept, reject, .. } => {
                calls(accept, visit);
                calls(reject, visit);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    calls(&mut case.body, visit);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                calls(body, visit);
                calls(continuing, visit);
            }
            _ => {}
        }
    }
}

/// A GLSL prototype lets a function be called above its definition. The
/// validator wants every callee ahead of its callers, so the functions are
/// put in that order when a program uses one.
fn order_functions(module: &mut naga::Module) {
    let mut callees = Vec::new();
    for (_, function) in module.functions.iter_mut() {
        let mut list = Vec::new();
        calls(&mut function.body, &mut |callee| list.push(callee.index()));
        callees.push(list);
    }
    if callees
        .iter()
        .enumerate()
        .all(|(caller, list)| list.iter().all(|callee| *callee < caller))
    {
        return;
    }
    // Depth-first, callees first. Recursion is not GLSL; a cycle is left
    // for the validator to report.
    fn visit(index: usize, callees: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
        if std::mem::replace(&mut seen[index], true) {
            return;
        }
        for &callee in &callees[index] {
            visit(callee, callees, seen, order);
        }
        order.push(index);
    }
    let mut seen = vec![false; callees.len()];
    let mut order = Vec::new();
    for index in 0..callees.len() {
        visit(index, &callees, &mut seen, &mut order);
    }
    let mut old: Vec<_> = module
        .functions
        .drain()
        .map(|(_, function, span)| Some((function, span)))
        .collect();
    let mut moved = vec![None; old.len()];
    for index in order {
        let (function, span) = old[index].take().expect("each function is ordered once");
        moved[index] = Some(module.functions.append(function, span));
    }
    let mut remap = |handle: &mut naga::Handle<naga::Function>| {
        *handle = moved[handle.index()].expect("every function was moved");
    };
    let mut fix = |function: &mut naga::Function| {
        calls(&mut function.body, &mut remap);
        for (_, expression) in function.expressions.iter_mut() {
            if let naga::Expression::CallResult(callee) = expression {
                remap(callee);
            }
        }
    };
    for (_, function) in module.functions.iter_mut() {
        fix(function);
    }
    for entry in &mut module.entry_points {
        fix(&mut entry.function);
    }
}

/// WGSL has no fall-through. The frontend marks every case that does not
/// end in `break` as falling through, including one that returns; such a
/// case never reaches the next one.
fn unfold_fall_through(block: &mut naga::Block) {
    use naga::Statement;
    for statement in block.iter_mut() {
        match statement {
            Statement::Block(body) => unfold_fall_through(body),
            Statement::If { accept, reject, .. } => {
                unfold_fall_through(accept);
                unfold_fall_through(reject);
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                unfold_fall_through(body);
                unfold_fall_through(continuing);
            }
            Statement::Switch { cases, .. } => {
                for case in cases.iter_mut() {
                    unfold_fall_through(&mut case.body);
                    if case.fall_through
                        && matches!(
                            case.body.last(),
                            Some(Statement::Return { .. } | Statement::Kill | Statement::Continue)
                        )
                    {
                        case.fall_through = false;
                    }
                }
            }
            _ => {}
        }
    }
}

/// GLSL lets a function with a result end without returning one, and the
/// frontend closes it with an empty `return`. The value is undefined there;
/// zero is returned.
fn return_zero(block: &mut naga::Block, zero: naga::Handle<naga::Expression>) {
    use naga::Statement;
    for statement in block.iter_mut() {
        match statement {
            Statement::Return { value } if value.is_none() => *value = Some(zero),
            Statement::Block(body) => return_zero(body, zero),
            Statement::If { accept, reject, .. } => {
                return_zero(accept, zero);
                return_zero(reject, zero);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    return_zero(&mut case.body, zero);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                return_zero(body, zero);
                return_zero(continuing, zero);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn naga_compiles_function_macro_conditionals() -> Result<()> {
        let source = Source::inline(concat!(
            "#version 450\n#define BETA(x) ((x) == 10703)\n",
            "#define SELECT BETA\n#if defined(MC_VERSION) && SELECT(MC_VERSION)\n",
            "void main() { gl_Position = vec4(0.0); }\n",
            "#elif BETA(0, 1)\n#error invalid skipped branch\n#endif\n",
        ));
        let options = ParseOptions {
            defines: [("MC_VERSION".into(), "10703".into())].into(),
        };
        parse(source, ShaderStage::Vertex, &options)?;
        Ok(())
    }

    #[test]
    fn includes_and_cycles_and_escape() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("main"),
            "#version 450\n#include \"part\"\nvoid main() {}",
        )?;
        std::fs::write(dir.path().join("part"), "// helper\n")?;
        let loader = SourceLoader::new(dir.path())?;
        let source = loader.load("main")?;
        assert_eq!(source.dependencies.len(), 2);
        assert_eq!(source.lines[1].path, dir.path().join("part"));
        std::fs::write(dir.path().join("part"), "#include \"main\"")?;
        assert!(loader.load("main").unwrap_err().message.contains("cycle"));
        assert!(loader.load("../outside").is_err());
        Ok(())
    }
    #[test]
    fn inactive_includes_defines_and_source_origins() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("main"),
            "#version 450\n#include \"options\"\n#if defined(ENABLED) && LEVEL >= 2\n#include \"body\"\n#else\n#include \"missing\"\n#endif\n#if 0\n#include \"../escape\"\n#endif\n",
        )?;
        std::fs::write(dir.path().join("options"), "#define ENABLED\n")?;
        std::fs::write(
            dir.path().join("body"),
            "void main(){gl_Position=vec4(0,0,0,1);}",
        )?;
        let mut options = ParseOptions::default();
        options.defines.insert("LEVEL".into(), "2".into());
        let loader = SourceLoader::new(dir.path())?;
        let source = loader.load_with_options("main", &options)?;
        assert_eq!(source.dependencies.len(), 3);
        assert_eq!(source.lines.len(), source.text.lines().count());
        parse(source, ShaderStage::Vertex, &options)?;
        options.defines.insert("LEVEL".into(), "1".into());
        assert!(loader.load_with_options("main", &options).is_err());
        Ok(())
    }
    #[test]
    fn invalid_syntax_has_diagnostic() {
        assert!(
            parse(
                Source::inline("#version 450\nvoid main( {"),
                ShaderStage::Vertex,
                &ParseOptions::default()
            )
            .is_err()
        );
    }
    #[test]
    fn existing_escape_and_include_diagnostics() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("root"))?;
        std::fs::write(dir.path().join("outside"), "void main() {}")?;
        let root = dir.path().join("root");
        std::fs::write(root.join("main"), "#version 450\n#include \"../outside\"\n")?;
        let loader = SourceLoader::new(&root)?;
        assert!(loader.load("main").unwrap_err().message.contains("escapes"));
        std::fs::write(root.join("main"), "#version 450\n#include \"bad.glsl\"\n")?;
        std::fs::write(root.join("bad.glsl"), "void main( { }")?;
        let result = parse(
            loader.load("main")?,
            ShaderStage::Vertex,
            &ParseOptions::default(),
        );
        let Err(error) = result else {
            panic!("invalid syntax was accepted")
        };
        assert!(error.message.contains("bad.glsl:1"), "{}", error.message);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("outside"), root.join("link"))?;
            assert!(loader.load("link").unwrap_err().message.contains("escapes"));
        }
        Ok(())
    }
}
