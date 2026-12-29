// What draws the window. After every change here, run
//   cargo test --bin fastrec make_shaders -- --ignored
// on Windows, which makes ui_vs.cso and ui_ps.cso from it.

cbuffer Screen : register(b0) {
    // From points of the window to -1..1.
    float2 scale;
    float2 unused;
};

Texture2D picture : register(t0);
SamplerState look : register(s0);

struct Corner {
    float2 at : POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};

struct Dot {
    float4 at : SV_POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};

Dot vertex_main(Corner corner) {
    Dot dot_;
    dot_.at = float4(corner.at.x * scale.x - 1.0, 1.0 - corner.at.y * scale.y, 0.0, 1.0);
    dot_.uv = corner.uv;
    dot_.color = corner.color;
    return dot_;
}

// Colours are multiplied as they are stored, which is what egui expects.
float4 pixel_main(Dot dot_) : SV_TARGET {
    float4 color = dot_.color * picture.Sample(look, dot_.uv);
    // A little noise, so that soft shadows show no steps (Jimenez 2014).
    float noise = frac(52.9829189 * frac(0.06711056 * dot_.at.x + 0.00583715 * dot_.at.y));
    color.rgb += (noise - 0.5) * (0.95 / 255.0);
    // Not left to the card: below black, some of them show white dots.
    return saturate(color);
}
