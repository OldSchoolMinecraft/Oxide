//! Complete source-stage inventory. This never publishes runnable pack artifacts.
use prism_core::{Error, Result};
use prism_minecraft::shaderpack::{
    LoaderConstant, Shaderpack, fragment_pack_constants, pack_constant_winners,
};
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf};
/// Host draw hooks whose program follows the gbuffers fallback chain.
const GEOMETRY_HOOKS: [&str; 20] = [
    "gbuffers_basic",
    "gbuffers_textured",
    "gbuffers_textured_lit",
    "gbuffers_skybasic",
    "gbuffers_skytextured",
    "gbuffers_clouds",
    "gbuffers_terrain",
    "gbuffers_damagedblock",
    "gbuffers_block",
    "gbuffers_beaconbeam",
    "gbuffers_entities",
    "gbuffers_armor_glint",
    "gbuffers_spidereyes",
    "gbuffers_hand",
    "gbuffers_weather",
    "gbuffers_water",
    "gbuffers_hand_water",
    "gbuffers_particles",
    "gbuffers_line",
    "gbuffers_lightning",
];
pub fn run(args: Vec<String>, stdout: &mut dyn std::io::Write) -> Result<()> {
    let mut args = args.into_iter();
    let archive = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing ZIP path"))?;
    let mut environment = crate::abi::environment();
    let mut profile = None;
    let mut options = BTreeMap::new();
    let mut output = None;
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::new("cli", format!("missing value for {arg}")))?;
        match arg.as_str() {
            "--define" => {
                let (k, v) = value.split_once('=').unwrap_or((&value, "1"));
                environment.insert(k.into(), v.into());
            }
            "--option" => {
                let (name, value) = crate::parse_option(&value)?;
                options.insert(name, value);
            }
            "--profile" => profile = Some(value),
            "--output" => output = Some(PathBuf::from(value)),
            _ => return Err(Error::new("cli", format!("unknown option {arg}"))),
        }
    }
    let pack = Shaderpack::open(&archive)?;
    let settings = pack.resolve_settings(environment, profile.as_deref(), options)?;
    let properties = pack.properties(&settings)?;
    let resources = properties.resources()?;
    let shadow = properties.shadow_properties()?;
    let custom_uniforms = match properties.custom_uniforms() {
        Ok(expressions) => json!({
            "status": "parsed",
            "uniforms": expressions.uniforms().collect::<Vec<_>>(),
            "external_inputs": expressions.inputs().collect::<Vec<_>>(),
        }),
        Err(e) => json!({"status":"blocked","phase":e.phase,"diagnostic":e.message}),
    };
    // What the pack calls each block, entity and item: `block.<id> = <names
    // or numeric ids>`. The host maps its own onto these for `mc_Entity`,
    // `entityId` and the held-item uniforms.
    let ids = |file: &str, prefix: &str| -> BTreeMap<String, String> {
        pack.file(file)
            .and_then(|text| {
                prism_minecraft::shaderpack::PackProperties::parse(text, &settings.macros()).ok()
            })
            .map(|properties| {
                properties
                    .values
                    .into_iter()
                    .filter_map(|(key, value)| Some((key.strip_prefix(prefix)?.to_owned(), value)))
                    .collect()
            })
            .unwrap_or_default()
    };
    let block_ids = ids("block.properties", "block.");
    let entity_ids = ids("entity.properties", "entity.");
    let item_ids = ids("item.properties", "item.");
    let pack = pack.configured(&settings)?;
    let mut directories = Vec::new();
    let mut inspected = std::collections::BTreeSet::new();
    let shader_environment = settings.shader_environment();
    for directory in pack.program_directories() {
        let mut programs = Vec::new();
        let mut fragment_constants = Vec::new();
        let mut blocked_fragments = Vec::new();
        // Inventory the exact directory. Resolving world0 here would hide root
        // stages whenever the archive also contains an Overworld override.
        let directory_programs = pack.programs_in_directory(
            &directory,
            if directory.is_empty() {
                "world0"
            } else {
                &directory
            },
            &properties,
            &settings,
        )?;
        // The documented fallback chain, resolved against this directory's
        // enabled programs. A null hook has no pack program at all.
        let geometry_programs: serde_json::Map<_, _> = GEOMETRY_HOOKS
            .iter()
            .map(|hook| {
                let program =
                    prism_minecraft::shaderpack::geometry_fallback(hook, &directory_programs);
                (
                    (*hook).to_owned(),
                    json!(program.map(|program| &program.name)),
                )
            })
            .collect();
        for program in directory_programs {
            let mut stages = Vec::new();
            for path in program.compute.iter().chain(program.stages.values()) {
                inspected.insert(path.clone());
                if !program.enabled {
                    stages.push(json!({"path":path,"status":"disabled-by-pack-settings"}));
                    continue;
                }
                let inspection = pack.inspect_program(path, &shader_environment);
                stages.push(match inspection {
                    Ok(report) => {
                        let stage = json!({"path":path,"status":"preprocessed-only","dependencies":report.dependencies,"draw_buffers":report.draw_buffers.as_ref().map(|d|json!({"targets":d.targets,"path":d.origin.path,"line":d.origin.line})),"loader_constants":report.loader_constants.iter().map(constant_report).collect::<Vec<_>>(),"extensions":report.extensions,"builtins":report.builtins,"fragment_data":report.fragment_data,"directive_candidates":report.directive_candidates.iter().map(|d|json!({"path":d.path,"line":d.line,"source":d.text,"activity":"unresolved-loader-directive"})).collect::<Vec<_>>(),"declarations":report.declarations.iter().map(|d|json!({"qualifier":d.qualifier,"source":d.declaration})).collect::<Vec<_>>(),"validation":"not compiled, linked, bound, executed or visually compared"});
                        if path.ends_with(".fsh") {
                            fragment_constants.push((path.clone(), report.loader_constants));
                        }
                        stage
                    }
                    Err(e) => {
                        if path.ends_with(".fsh") {
                            blocked_fragments.push(path.clone());
                        }
                        json!({"path":path,"status":"blocked","phase":e.phase,"diagnostic":e.message})
                    }
                });
            }
            programs.push(json!({"name":program.name,"enabled":program.enabled,"compute_before_graphics":program.compute,"graphics":program.stages,"stages":stages}));
        }
        directories.push(json!({
            "directory": directory,
            "programs": programs,
            "geometry_programs": geometry_programs,
            "pack_constants": pack_constant_report(&fragment_constants),
            "pack_constant_winners": pack_constant_winners(&fragment_constants)
                .into_iter()
                .map(|(name, (stage, constant))| (name, json!({
                    "stage": stage,
                    "declaration": constant_report(constant),
                })))
                .collect::<serde_json::Map<_, _>>(),
            "blocked_fragment_stages": blocked_fragments,
        }));
    }
    let report = json!({"schema":crate::abi::PACK_PLAN,"archive":archive,"profile":profile,"environment":settings.environment,"shader_environment":settings.shader_environment(),"options":settings.options,"stage_local_options":settings.stage_local_options,"properties":properties.values,"custom_uniforms":custom_uniforms,"block_ids":block_ids,"entity_ids":entity_ids,"item_ids":item_ids,"shadow_properties":{
        "enabled":shadow.enabled,
        "culling":shadow.culling.as_str(),
        "terrain":shadow.terrain,
        "translucent":shadow.translucent,
        "entities":shadow.entities,
        "player":shadow.player,
        "block_entities":shadow.block_entities,
        "light_block_entities":shadow.light_block_entities,
    },"resources":{"images":resources.images.iter().map(|(name,r)|json!({"name":name,"sampler":r.sampler,"pixel_format":r.pixel_format,"internal_format":r.internal_format,"pixel_type":r.pixel_type,"clear":r.clear,"relative":r.relative,"dimensions":r.dimensions})).collect::<Vec<_>>(),"buffers":resources.buffers.iter().map(|(binding,r)|json!({"binding":binding,"bytes":r.bytes,"relative":r.relative,"scale":r.scale})).collect::<Vec<_>>(),"textures":resources.textures.iter().map(|(name,r)|json!({"name":name,"path":r.path,"kind":r.kind,"internal_format":r.internal_format,"dimensions":r.dimensions,"pixel_format":r.pixel_format,"pixel_type":r.pixel_type})).collect::<Vec<_>>(),"required_features":resources.required_features,"optional_features":resources.optional_features},"directories":directories,"unrecognized_stage_files":pack.stage_files().filter(|p|!inspected.contains(*p)).collect::<Vec<_>>(),"scope":"Source requirements only. Geometry programs are host hooks, not a fixed draw order. No full-pack runtime or visual compatibility is claimed; all runnable imports still require explicit host and resource contracts."});
    let text = serde_json::to_string_pretty(&report).map_err(|e| Error::new("report", e))?;
    if let Some(output) = output {
        std::fs::write(output, text)?;
    } else {
        writeln!(stdout, "{text}")?;
    }
    Ok(())
}

// Only publish a directory-wide value when every contributing fragment agrees.
fn pack_constant_report(fragments: &[(String, Vec<LoaderConstant>)]) -> serde_json::Value {
    let mut by_name: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (stage, constants) in fragments {
        for (name, constant) in fragment_pack_constants(constants) {
            by_name.entry(name).or_default().push((stage, constant));
        }
    }
    let mut result = serde_json::Map::new();
    for (name, candidates) in by_name {
        let first = candidates[0].1;
        let agrees = candidates.iter().all(|(_, c)| {
            c.kind == first.kind
                && c.value == first.value
                && (c.value.is_some() || c.expression == first.expression)
        });
        let status = match (agrees, first.value.is_some()) {
            (true, true) => "agreed",
            (true, false) => "unresolved",
            (false, _) => "conflicting",
        };
        let sources: Vec<_> = candidates
            .into_iter()
            .map(|(stage, c)| json!({"stage": stage, "declaration": constant_report(c)}))
            .collect();
        let value = if status == "agreed" {
            constant_value(first)
        } else {
            serde_json::Value::Null
        };
        result.insert(
            name,
            json!({"status": status, "value": value, "sources": sources}),
        );
    }
    serde_json::Value::Object(result)
}

fn constant_value(c: &LoaderConstant) -> serde_json::Value {
    use prism_minecraft::shaderpack::ConstantValue;
    match &c.value {
        Some(ConstantValue::Bool(v)) => json!(v),
        Some(ConstantValue::Int(v)) => json!(v),
        Some(ConstantValue::Float(v)) => json!(v),
        Some(ConstantValue::Vec2(v)) => json!(v),
        Some(ConstantValue::Vec4(v)) => json!(v),
        Some(ConstantValue::IVec3(v)) => json!(v),
        Some(ConstantValue::Format(v)) => json!(v),
        None => serde_json::Value::Null,
    }
}

fn constant_report(c: &LoaderConstant) -> serde_json::Value {
    use prism_minecraft::shaderpack::ConstantValue;
    json!({
        "name": c.name, "kind": c.kind, "legacy_key": c.legacy_key, "expression": c.expression, "value": constant_value(c),
        "path": c.origin.path, "line": c.origin.line,
        "resolution": match c.value {
            Some(ConstantValue::Vec2(_) | ConstantValue::Vec4(_) | ConstantValue::IVec3(_)) => "vector",
            Some(_) => "scalar-or-format-symbol",
            None => "unresolved-expression",
        },
    })
}
