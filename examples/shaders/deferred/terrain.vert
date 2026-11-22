#version 450
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 texcoord;
layout(set=0,binding=0,std140) uniform Camera { mat4 view_projection; } camera;
layout(location=0) out vec3 world;
layout(location=1) out vec3 surface_normal;
layout(location=2) out vec2 uv;
void main() {
    world=position; surface_normal=normal; uv=texcoord;
    gl_Position=camera.view_projection*vec4(position,1.0);
}
