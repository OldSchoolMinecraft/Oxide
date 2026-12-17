#version 120
uniform sampler2D texture;
varying vec2 uv;
void main() {
    gl_FragData[0]=texture2D(texture,uv);
    gl_FragData[1]=vec4(0.0,1.0,0.0,1.0);
}
