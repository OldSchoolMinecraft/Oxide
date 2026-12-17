#version 450
#include "includes/lighting.glsl"
layout(location=0) in vec2 uv;
layout(location=0) out vec4 color;
layout(set=0,binding=1) uniform texture2D albedo;
layout(set=0,binding=2) uniform sampler albedo_sampler;
layout(set=0,binding=3) uniform texture2D shadow_map;
layout(set=0,binding=4) uniform samplerShadow shadow_sampler;
void main() {
    // Planar fixture: shadow and camera projections share XY, with Y inverted
    // for the top-left texture origin. A production app supplies light matrices.
    float visibility = texture(sampler2DShadow(shadow_map, shadow_sampler), vec3(uv.x, 1.0 - uv.y, 0.75));
    vec3 base = texture(sampler2D(albedo, albedo_sampler), uv * 4.0).rgb;
    color = vec4(base * directional_light(vec3(0,0,1)) * (0.3 + 0.7 * visibility), 1.0);
}
