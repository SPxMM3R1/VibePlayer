// VibePlayer: realce de luz (noche).
// Curva que levanta sombras y medios tonos manteniendo las luces altas casi intactas.
//!HOOK LUMA
//!BIND HOOKED
//!DESC VibePlayer: realce de luz (noche)
vec4 hook() {
    float x = HOOKED_tex(HOOKED_pos).x;
    float y = 1.0 - pow(max(1.0 - x, 0.0), 1.22);
    return vec4(clamp(y, 0.0, 1.0), 0.0, 0.0, 1.0);
}
