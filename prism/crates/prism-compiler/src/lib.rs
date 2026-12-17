//! Device-free parsing, semantic checking, and portable IR production.
use prism_core::{Result, ShaderStage};
use prism_ir::ShaderModule;
use prism_parser::{ParseOptions, Source};
pub fn compile(source: Source, stage: ShaderStage, options: &ParseOptions) -> Result<ShaderModule> {
    let ast = prism_parser::parse(source, stage, options)?;
    ShaderModule::validate(ast.module, ast.stage)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn math_and_matrix_and_functions() {
        let s = "#version 450\nlayout(location=0) in vec3 position;\nlayout(set=0,binding=0) uniform Camera { mat4 view; };\nfloat light(vec3 n) { return max(dot(normalize(n), vec3(0,1,0)), 0.0); }\nvoid main() { gl_Position=view*vec4(position * light(position),1.0); }";
        let module = compile(
            Source::inline(s),
            ShaderStage::Vertex,
            &ParseOptions::default(),
        )
        .unwrap();
        assert_eq!(module.resources().len(), 1);
    }
    #[test]
    fn rejects_type_error() {
        let s = "#version 450\nvoid main() { gl_Position = mat4(1.0); }";
        assert!(
            compile(
                Source::inline(s),
                ShaderStage::Vertex,
                &ParseOptions::default()
            )
            .is_err()
        );
    }
    #[test]
    fn defines_select_variant() {
        let s = "#version 450\n#ifndef ENABLED\ninvalid syntax\n#endif\nvoid main() { gl_Position=vec4(0,0,0,1); }";
        let mut options = ParseOptions::default();
        assert!(compile(Source::inline(s), ShaderStage::Vertex, &options).is_err());
        options.defines.insert("ENABLED".into(), "1".into());
        assert!(compile(Source::inline(s), ShaderStage::Vertex, &options).is_ok());
    }
}
