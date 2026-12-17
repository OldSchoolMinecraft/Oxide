#version 120
uniform mat4 modelViewMatrix;
varying vec2 uv;
void main() {
    uv=gl_MultiTexCoord0.xy;
    gl_Position=modelViewMatrix*gl_Vertex;
}
