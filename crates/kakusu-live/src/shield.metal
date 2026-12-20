#include <metal_stdlib>
using namespace metal;

// GPUI's native surface renderer accepts full-range 4:2:0, BT.601.
// Authorize an entire chroma sample or black out all four source pixels.
// No interpolation, blending, or original chroma crosses a privacy edge.
kernel void protect(texture2d<float, access::read> source [[texture(0)]],
                    texture2d<float, access::write> luma [[texture(1)]],
                    texture2d<float, access::write> chroma [[texture(2)]],
                    device const uchar *cover [[buffer(0)]],
                    uint2 p [[thread_position_in_grid]]) {
    if (p.x >= chroma.get_width() || p.y >= chroma.get_height()) return;
    bool hidden = cover[p.y * chroma.get_width() + p.x] != 0;
    float3 mean = 0;
    for (uint i = 0; i < 4; i++) {
        uint2 pos = p * 2 + uint2(i % 2, i / 2);
        float3 rgb = hidden ? float3(0) : source.read(pos).rgb;
        mean += rgb * 0.25;
        luma.write(float4(dot(rgb, float3(0.299, 0.587, 0.114))), pos);
    }
    chroma.write(float4(0.5 + dot(mean, float3(-0.168736, -0.331264, 0.5)),
                        0.5 + dot(mean, float3(0.5, -0.418688, -0.081312)), 0, 1), p);
}
