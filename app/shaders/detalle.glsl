//!HOOK LUMA
//!BIND HOOKED
//!DESC VibePlayer: realce de detalle
// Realce adaptativo: actua menos donde ya hay bordes fuertes, para no crear halos.
vec4 hook() {
    float c = HOOKED_texOff(vec2(0.0)).x;
    float n = HOOKED_texOff(vec2(0.0, -1.0)).x, s = HOOKED_texOff(vec2(0.0, 1.0)).x;
    float w = HOOKED_texOff(vec2(-1.0, 0.0)).x, e = HOOKED_texOff(vec2(1.0, 0.0)).x;
    float lo = min(c, min(min(n, s), min(w, e))), hi = max(c, max(max(n, s), max(w, e)));
    float amount = 0.6 * (1.0 - smoothstep(0.05, 0.4, hi - lo));
    float v = c + (c - (n + s + w + e) * 0.25) * amount;
    return vec4(clamp(v, lo - 0.02, hi + 0.02), 0.0, 0.0, 1.0);
}
