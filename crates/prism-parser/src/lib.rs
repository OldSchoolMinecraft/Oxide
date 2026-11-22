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
    let module = naga::front::glsl::Frontend::default()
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
    Ok(Ast {
        source,
        module,
        stage,
    })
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
