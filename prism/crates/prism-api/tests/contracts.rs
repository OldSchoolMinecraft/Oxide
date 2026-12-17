use prism_api::*;
use prism_core::{Result, ShaderStage};
use prism_ir::{ResourceLayout, ScalarType, ValueType};
use prism_parser::{ParseOptions, Source};
fn compile(source: &str, stage: ShaderStage) -> prism_ir::ShaderModule {
    prism_compiler::compile(Source::inline(source), stage, &ParseOptions::default()).unwrap()
}
#[test]
fn buffer_layout_and_stage_contracts() -> Result<()> {
    let vertex = compile(
        "#version 450\nlayout(set=0,binding=0,std140) uniform Frame { mat4 transform; vec3 eye; float time; } frame;layout(location=0) in vec3 position;layout(location=0) out vec2 uv;void main(){gl_Position=frame.transform*vec4(position,1);uv=position.xy;}",
        ShaderStage::Vertex,
    );
    let ResourceLayout::Buffer {
        size,
        ty: ValueType::Struct { members, .. },
        ..
    } = &vertex.resources()[0].layout
    else {
        panic!("missing buffer layout")
    };
    assert_eq!(*size, 80);
    assert_eq!(members[1].offset, 64);
    assert_eq!(members[2].offset, 76);
    let fragment = compile(
        "#version 450\nlayout(location=0) in vec2 uv;layout(location=0) out vec4 color;void main(){color=vec4(uv,0,1);}",
        ShaderStage::Fragment,
    );
    let mut contract = GraphicsContract {
        vertex_attributes: [(
            0,
            ValueType::Numeric {
                scalar: ScalarType::Float,
                width: 4,
                columns: 1,
                rows: 3,
            },
        )]
        .into(),
        color_targets: vec![TargetFormat::Rgba8Unorm],
        depth_target: Some(TargetFormat::Depth32Float),
        sample_count: 1,
    };
    validate_graphics(
        &vertex,
        Some(&fragment),
        &contract,
        &CapabilityProfile::default(),
    )?;
    contract.color_targets.clear();
    assert!(
        validate_graphics(
            &vertex,
            Some(&fragment),
            &contract,
            &CapabilityProfile::default()
        )
        .is_err()
    );
    contract.color_targets.push(TargetFormat::Rgba8Unorm);
    contract.vertex_attributes.clear();
    assert!(
        validate_graphics(
            &vertex,
            Some(&fragment),
            &contract,
            &CapabilityProfile::default()
        )
        .is_err()
    );
    let bad = compile(
        "#version 450\nlayout(location=0) in vec3 uv;layout(location=0) out vec4 color;void main(){color=vec4(uv,1);}",
        ShaderStage::Fragment,
    );
    assert!(
        validate_graphics(
            &vertex,
            Some(&bad),
            &contract,
            &CapabilityProfile::default()
        )
        .is_err()
    );
    let profile = CapabilityProfile {
        max_uniform_bytes: 64,
        ..Default::default()
    };
    assert!(profile.validate(&vertex).is_err());
    Ok(())
}
#[test]
fn same_kind_different_layout_is_rejected_and_names_do_not_define_abi() {
    let vertex = compile(
        "#version 450\nlayout(set=0,binding=0) uniform Frame { mat4 transform; } frame;void main(){gl_Position=frame.transform*vec4(0,0,0,1);}",
        ShaderStage::Vertex,
    );
    let fragment = compile(
        "#version 450\nlayout(set=0,binding=0) uniform Frame { vec4 color; } frame;layout(location=0) out vec4 color;void main(){color=frame.color;}",
        ShaderStage::Fragment,
    );
    assert!(graphics_bindings(&vertex, &fragment).is_err());
    let renamed = compile(
        "#version 450\nlayout(set=0,binding=0) uniform Other { mat4 matrix; } other;layout(location=0) out vec4 color;void main(){color=other.matrix[0];}",
        ShaderStage::Fragment,
    );
    assert!(graphics_bindings(&vertex, &renamed).is_ok());
}
#[test]
fn compute_limits_are_checked() {
    let compute = compile(
        "#version 450\nlayout(local_size_x=32,local_size_y=16) in;void main(){}",
        ShaderStage::Compute,
    );
    assert!(CapabilityProfile::default().validate(&compute).is_err());
    let profile = CapabilityProfile {
        max_workgroup_invocations: 512,
        ..Default::default()
    };
    assert!(profile.validate(&compute).is_ok());
}

#[test]
fn integer_targets_require_matching_fragment_scalar_kind() -> Result<()> {
    let vertex = compile(
        "#version 450\nvoid main(){gl_Position=vec4(0,0,0,1);}",
        ShaderStage::Vertex,
    );
    for (ty, value, format) in [
        ("uvec4", "uvec4(1)", TargetFormat::Rgba32Uint),
        ("ivec4", "ivec4(-1)", TargetFormat::Rgba8Sint),
        ("vec4", "vec4(1)", TargetFormat::Rgba16Float),
    ] {
        let fragment = compile(
            &format!(
                "#version 450\nlayout(location=0) out {ty} color;void main(){{color={value};}}"
            ),
            ShaderStage::Fragment,
        );
        let mut contract = GraphicsContract {
            vertex_attributes: Default::default(),
            color_targets: vec![format],
            depth_target: None,
            sample_count: 1,
        };
        validate_graphics(
            &vertex,
            Some(&fragment),
            &contract,
            &CapabilityProfile::default(),
        )?;
        contract.color_targets[0] = if format == TargetFormat::Rgba16Float {
            TargetFormat::Rgba32Uint
        } else {
            TargetFormat::Rgba8Unorm
        };
        assert!(
            validate_graphics(
                &vertex,
                Some(&fragment),
                &contract,
                &CapabilityProfile::default()
            )
            .is_err()
        );
    }
    Ok(())
}
