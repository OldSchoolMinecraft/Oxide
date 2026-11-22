#version 120
uniform sampler2D colortex0, colortex1;
uniform vec3 sunVector;
varying vec2 uv;
void main() {
    vec3 base=texture2D(colortex0,uv).rgb;
    vec3 normal=texture2D(colortex1,uv).xyz;
    gl_FragColor=vec4(base*(0.2+max(dot(normal,normalize(sunVector)),0.0)),1.0);
}
