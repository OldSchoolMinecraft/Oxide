#version 450
layout(location=0) in vec2 uv;
layout(location=0) out vec4 color;
layout(set=0,binding=0) uniform texture2D hdr_scene;
layout(set=0,binding=1) uniform sampler scene_sampler;
layout(set=0,binding=2,std140) uniform Post { vec4 config; } post;
void main() {
    vec3 hdr=texture(sampler2D(hdr_scene,scene_sampler),uv).rgb;
    vec3 mapped=hdr/(vec3(1.0)+hdr);
    vec3 display=pow(mapped,vec3(1.0/2.2));
    color=vec4(mix(clamp(hdr,vec3(0.0),vec3(1.0)),display,post.config.x),1.0);
}
