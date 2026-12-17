#version 450
layout(location=0) in vec2 uv;
layout(location=0) out vec4 color;
layout(set=0,binding=0) uniform texture2D g_albedo;
layout(set=0,binding=1) uniform texture2D g_normal;
layout(set=0,binding=2) uniform texture2D g_position;
layout(set=0,binding=3) uniform sampler nearest_sampler;
layout(set=0,binding=4) uniform texture2D shadow_map;
layout(set=0,binding=5) uniform samplerShadow shadow_sampler;
layout(set=0,binding=6,std140) uniform Light { mat4 light_projection; vec4 config; } light;
void main() {
    vec4 world=texture(sampler2D(g_position,nearest_sampler),uv);
    if(world.a<0.5) { color=vec4(0.12,0.22,0.4,1.0);return; }
    vec3 n=normalize(texture(sampler2D(g_normal,nearest_sampler),uv).xyz);
    vec4 clip=light.light_projection*vec4(world.xyz,1.0);
    vec3 sc=clip.xyz/clip.w;
    vec2 suv=vec2(sc.x*0.5+0.5,0.5-sc.y*0.5);
    float visibility=1.0;
    if(light.config.x>0.5 && all(greaterThanEqual(suv,vec2(0.0))) && all(lessThanEqual(suv,vec2(1.0)))) {
        visibility=texture(sampler2DShadow(shadow_map,shadow_sampler),vec3(suv,sc.z-0.004));
    }
    vec3 base=texture(sampler2D(g_albedo,nearest_sampler),uv).rgb;
    float diffuse=max(dot(n,normalize(vec3(-0.8,1.2,-0.6))),0.0);
    color=vec4(base*(0.22+2.8*diffuse*visibility),1.0);
}
