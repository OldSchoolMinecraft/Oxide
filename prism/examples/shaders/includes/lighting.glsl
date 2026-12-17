float directional_light(vec3 normal) {
    return 0.25 + 0.75 * max(dot(normalize(normal), normalize(vec3(0.4, 0.6, 1.0))), 0.0);
}
