#version 450
layout(location=0) in vec2 position;
layout(location=0) out vec2 uv;
layout(set=0,binding=0,std140) uniform Camera { mat4 transform; } camera;
void main() {
    gl_Position = camera.transform * vec4(position, 0.5, 1.0);
    uv = position * 0.5 + 0.5;
}
