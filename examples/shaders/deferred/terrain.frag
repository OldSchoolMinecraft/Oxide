#version 450
layout(location=0) in vec3 world;
layout(location=1) in vec3 surface_normal;
layout(location=2) in vec2 uv;
layout(set=0,binding=1) uniform texture2D albedo;
layout(set=0,binding=2) uniform sampler albedo_sampler;
layout(location=0) out vec4 g_albedo;
layout(location=1) out vec4 g_normal;
layout(location=2) out vec4 g_position;
void main() {
    g_albedo=texture(sampler2D(albedo,albedo_sampler),uv*16.0);
    g_normal=vec4(normalize(surface_normal),1.0);
    g_position=vec4(world,1.0);
}
