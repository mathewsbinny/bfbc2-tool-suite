// shaderview.exe - draw meshes with compiled Dx10/11 shaders off screen (Direct3D 11) and dump the images.
// Driven by renderqa.py (the suite's render harness) and Project OPFOR's wake_preview.py / weapon_preview.py, which
// write the job file and turn the dumps into PNGs.
//
//   shaderview <job file> [-warp]          -warp: the software rasterizer (WARP) instead of the GPU
//
// Job file: one command per line ('#' comments). A frame: "frame <out.raw> <width> <height> r g b [a]" (clear
// colour, alpha 1 when not given), then draws; "end" renders it and writes <out.raw> (RGBA 32-bit float, row-major)
// and, when "depth 1" was given in the frame, <out.raw>.depth (32-bit float depth, 1 = nothing drawn).
// A draw:
//   vs <dxbc> | ps <dxbc>
//   el <semantic index> <DXGI format> <slot> <byte offset> <per instance 0|1>      (semantic name TEXCOORD)
//   vb <file> <byte offset> <stride>
//   ib <file> <byte offset> <16|32> <index count> <first index>
//   cb <vs|ps> <file>                    ($Globals contents, slot b0)
//   tex <slot> <2d|cube> <file>          (file: u32 w, u32 h, u32 faces, then RGBA float32 texels per face)
//   texres <slot> <file>                 (a BFBC2 PC texture resource as the game stores it: 92-byte header, then the
//                                         levels; uploaded in its own block format with its own mips, an sRGB view
//                                         when header flag bit 0 is set, as the game binds it; a cube map when the
//                                         header's type is 1)
//   samp <slot> <104 hex digits>         (a D3D11_SAMPLER_DESC, 52 bytes, for sampler register s<slot> - a shader
//                                         parameter block's sampler-state record after its u32 register)
//   vtex <slot> <2d|cube> <file> | vsamp <slot> <hex>   (the vertex shader's own texture / sampler at that slot; a
//                                         slot not given one sees the pixel shader's: a terrain patch's vertex shader
//                                         reads the height map from t0 / s0, where its pixel shader has the shadow map)
//   draw
// "pack <file>" (anywhere before the files it holds): any file above may be given as "*<offset>:<size>", that slice
// of the pack file - one file for a job's inputs (a new file is virus-scanned when opened).
// "blend 1" draws the next draws alpha blended (source alpha, inverse source alpha; depth tested, not written) until
// "blend 0" (a frame starts opaque).
// The game's own per-program render state (renderqa.render_state decodes a program's state word into these; each
// holds for the next draws until the next frame, and replaces what "blend" chose):
//   blendstate <alpha to coverage> <enable> <src> <dst> <op> <src alpha> <dst alpha> <op alpha> <write mask>
//                                        (D3D11_BLEND / D3D11_BLEND_OP numbers, as BFBC2's Dx11 renderer fills them)
//   depthstate <enable> <write> <func>   (D3D11_COMPARISON number)
//   raster <cull> <front counter-clockwise>   (D3D11_CULL_MODE number: 1 none, 2 front, 3 back)
// "stencil 1" in a frame (before its draws): every draw also writes "class <n>" (0-255, set before the draw; default
// 1) into a stencil buffer where it covers a pixel and its pixel shader keeps the sample, and "end" writes
// <out.raw>.stencil (one byte per pixel, 0 = nothing drawn) - the coverage of draws that do not write depth
// (blended), and which kind of draw was last to cover each pixel.
// "count 1" (until "count 0") also measures each draw, depth test off: the samples its pixel shader writes and the
// samples its triangles cover (no pixel shader); printed as "count <draw> <shaded> <covered>" - a pixel shader that
// discards everything (an alpha test reading the wrong channel) shows as shaded 0 of covered N.
// Defaults per draw (a "vs" line starts a draw): the shadow map (t0) is a 1x1 depth of 1 (lit) unless the draw binds
// its own with "tex 0" (the translator's differential test, xdiff.py); s0 a comparison
// sampler, s1 trilinear anisotropic wrap, other samplers unbound (D3D11's default: linear, clamp).
// Exit codes: 1 usage, 2 unreadable file, 3 a Direct3D call failed, 4 the device was lost (retry with -warp).
//
//   shaderview -serve [-warp]              one device for many jobs (renderqa.run_job, xdiff.py): reads job file
//                                          paths from stdin, one per line (the ANSI code page, as a command line's
//                                          path), and runs each as "shaderview <job file>" would - its own state, the
//                                          context cleared, every texture, sampler and state it made released after
//                                          it - writing its output lines, then "\x1d" "err <message>" for each error
//                                          line and "\x1d" "done <exit code>" (0, or the exit code the job alone
//                                          would have ended with). Ends at the end of stdin; after a job ends with 3
//                                          or 4 the caller starts another (the device may be gone). A process per job
//                                          spends most of its time creating the device: ~55 ms on WARP, ~340 ms on
//                                          the GPU, for a 10 ms job.
#include <d3d11.h>
#include <cstdarg>
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <fstream>
#include <functional>
#include <iostream>
#include <sstream>
#include <iomanip>
#include <string>
#include <vector>
#include <map>
#pragma comment(lib, "d3d11.lib")

static ID3D11Device *dev;
static ID3D11DeviceContext *ctx;

// A job's failure: its exit code and message (printed to stderr, or in -serve as "\x1d" "err" lines)
struct JobFail {
    int code;
    std::string message;
};

[[noreturn]] static void fail(int code, const char *fmt, ...) {
    char buf[2048];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof buf, fmt, ap);
    va_end(ap);
    throw JobFail{code, buf};
}

// "pack <file>": a job's inputs in one file; a file argument "*<offset>:<size>" is that slice of it ('*' is in no
// Windows path). Each new file costs a virus scan when shaderview opens it (~5 ms): xdiff.py's ~12 inputs per shader
// went into one pack (round E3l)
static std::vector<char> pack;

static std::vector<char> load(const std::string &p) {
    if (!p.empty() && p[0] == '*') {
        unsigned long long off = 0, n = 0;
        char colon = 0;
        std::istringstream s(p.substr(1));
        if (!(s >> off >> colon >> n) || colon != ':' || off > pack.size() || n > pack.size() - off)
            fail(2, "%s: not a slice of the pack (%zu bytes)\n", p.c_str(), pack.size());
        return std::vector<char>(pack.begin() + (size_t)off, pack.begin() + (size_t)(off + n));
    }
    std::ifstream f(p, std::ios::binary);
    if (!f) { fail(2, "cannot read %s\n", p.c_str()); }
    return std::vector<char>((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
}

static void check(HRESULT hr, const char *what) {
    if (FAILED(hr)) {
        HRESULT reason = dev ? dev->GetDeviceRemovedReason() : S_OK;
        fail(hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET || FAILED(reason) ? 4 : 3,
             "%s failed: 0x%08lx\n", what, (unsigned long)hr);
    }
}

static ID3D11ShaderResourceView *texture(const std::string &path, bool cube) {
    auto d = load(path);
    uint32_t w = *(uint32_t *)&d[0], h = *(uint32_t *)&d[4], faces = *(uint32_t *)&d[8];
    D3D11_TEXTURE2D_DESC td = {};
    td.Width = w; td.Height = h; td.MipLevels = 0; td.ArraySize = faces;
    td.Format = DXGI_FORMAT_R32G32B32A32_FLOAT; td.SampleDesc.Count = 1; td.Usage = D3D11_USAGE_DEFAULT;
    td.BindFlags = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET;
    td.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS | (cube ? D3D11_RESOURCE_MISC_TEXTURECUBE : 0);
    ID3D11Texture2D *t;
    check(dev->CreateTexture2D(&td, nullptr, &t), "CreateTexture2D");
    t->GetDesc(&td);
    for (uint32_t f = 0; f < faces; f++)
        ctx->UpdateSubresource(t, D3D11CalcSubresource(0, f, td.MipLevels), nullptr, &d[12 + (size_t)f * w * h * 16],
                               w * 16, 0);
    D3D11_SHADER_RESOURCE_VIEW_DESC sd = {};
    sd.Format = td.Format;
    if (cube) { sd.ViewDimension = D3D11_SRV_DIMENSION_TEXTURECUBE; sd.TextureCube.MipLevels = (UINT)-1; }
    else { sd.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2D; sd.Texture2D.MipLevels = (UINT)-1; }
    ID3D11ShaderResourceView *v;
    check(dev->CreateShaderResourceView(t, &sd, &v), "CreateShaderResourceView");
    ctx->GenerateMips(v);
    t->Release();                                       // the view holds it
    return v;
}

// A BFBC2 PC texture resource (the console converter's texture.py: 8 u32 - version, type, format, flags, width,
// height, depth, mip count - and 15 u32 level sizes; then the levels, face by face for a cube map).
static ID3D11ShaderResourceView *texture_res(const std::string &path) {
    auto d = load(path);
    if (d.size() < 92) { fail(2, "%s: not a texture resource\n", path.c_str()); }
    const uint32_t *hd = (const uint32_t *)d.data();
    uint32_t type = hd[1], fmt = hd[2], flags = hd[3], w = hd[4], h = hd[5], mips = hd[7];
    const uint32_t *sizes = hd + 8;
    bool srgb = (flags & 1) != 0;
    DXGI_FORMAT f; UINT block = 0, bpp = 0;          // block: bytes per 4x4 block; bpp: bytes per texel
    switch (fmt) {
    case 0: case 18: f = srgb ? DXGI_FORMAT_BC1_UNORM_SRGB : DXGI_FORMAT_BC1_UNORM; block = 8; break;
    case 1: f = srgb ? DXGI_FORMAT_BC2_UNORM_SRGB : DXGI_FORMAT_BC2_UNORM; block = 16; break;
    // 19 / 20 (normal maps: x in alpha, y in green) are BC3 as the game makes them (0x9D7850; RNDR-DX9-7)
    case 2: case 19: case 20: f = srgb ? DXGI_FORMAT_BC3_UNORM_SRGB : DXGI_FORMAT_BC3_UNORM; block = 16; break;
    case 13: f = DXGI_FORMAT_R16G16B16A16_FLOAT; bpp = 8; break;
    case 9: f = srgb ? DXGI_FORMAT_B8G8R8A8_UNORM_SRGB : DXGI_FORMAT_B8G8R8A8_UNORM; bpp = 4; break;
    case 10: f = DXGI_FORMAT_R8_UNORM; bpp = 1; break;
    default: fail(2, "%s: texture format %u not supported\n", path.c_str(), fmt);
    }
    if (mips < 1 || mips > 15 || w == 0 || h == 0) {
        fail(2, "%s: %ux%u, %u mip levels\n", path.c_str(), w, h, mips);
    }
    if (block && (w % 4 || h % 4)) {                     // D3D11 wants a block format's top level in whole blocks
        fail(2, "%s: %ux%u is not a multiple of 4\n", path.c_str(), w, h);
    }
    bool cube = type == 1;
    UINT faces = cube ? 6 : 1;
    D3D11_TEXTURE2D_DESC td = {};
    td.Width = w; td.Height = h; td.MipLevels = mips; td.ArraySize = faces; td.Format = f;
    td.SampleDesc.Count = 1; td.Usage = D3D11_USAGE_IMMUTABLE; td.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    td.MiscFlags = cube ? D3D11_RESOURCE_MISC_TEXTURECUBE : 0;
    std::vector<D3D11_SUBRESOURCE_DATA> init(faces * mips);
    size_t pos = 92;
    for (UINT s = 0; s < faces; s++)
        for (UINT m = 0; m < mips; m++) {
            UINT lw = w >> m ? w >> m : 1, lh = h >> m ? h >> m : 1;
            UINT pitch = block ? ((lw + 3) / 4) * block : lw * bpp;
            UINT rows = block ? (lh + 3) / 4 : lh;
            if (!block && sizes[m] >= (size_t)pitch * rows && rows) pitch = sizes[m] / rows;   // L8: rows padded
            if (pos + sizes[m] > d.size() || (size_t)pitch * rows > sizes[m]) {
                fail(2, "%s: level %u of face %u runs past the data\n", path.c_str(), m, s);
            }
            init[s * mips + m] = {&d[pos], pitch, 0};
            pos += sizes[m];
        }
    ID3D11Texture2D *t;
    check(dev->CreateTexture2D(&td, init.data(), &t), "CreateTexture2D (resource)");
    D3D11_SHADER_RESOURCE_VIEW_DESC sd = {};
    sd.Format = f;
    if (cube) { sd.ViewDimension = D3D11_SRV_DIMENSION_TEXTURECUBE; sd.TextureCube.MipLevels = mips; }
    else { sd.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2D; sd.Texture2D.MipLevels = mips; }
    ID3D11ShaderResourceView *v;
    check(dev->CreateShaderResourceView(t, &sd, &v), "CreateShaderResourceView (resource)");
    t->Release();
    return v;
}

static ID3D11Buffer *buffer(const void *data, size_t n, UINT bind) {
    D3D11_BUFFER_DESC bd = {};
    bd.ByteWidth = (UINT)((n + 15) & ~15); bd.Usage = D3D11_USAGE_DEFAULT; bd.BindFlags = bind;
    if (bd.ByteWidth == 0) bd.ByteWidth = 16;
    std::vector<char> pad(bd.ByteWidth, 0);
    if (n) memcpy(pad.data(), data, n);
    D3D11_SUBRESOURCE_DATA s = {pad.data(), 0, 0};
    ID3D11Buffer *b;
    check(dev->CreateBuffer(&bd, &s, &b), "CreateBuffer");
    return b;
}

static void dump(ID3D11Texture2D *src, const std::string &out, UINT W, UINT H, UINT bpp) {
    D3D11_TEXTURE2D_DESC td; src->GetDesc(&td);
    td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ; td.MiscFlags = 0;
    ID3D11Texture2D *st; check(dev->CreateTexture2D(&td, nullptr, &st), "staging");
    ctx->CopyResource(st, src);
    D3D11_MAPPED_SUBRESOURCE m; check(ctx->Map(st, 0, D3D11_MAP_READ, 0, &m), "Map");
    FILE *f = fopen(out.c_str(), "wb");
    if (!f) { fail(2, "cannot write %s\n", out.c_str()); }
    for (UINT y = 0; y < H; y++) fwrite((char *)m.pData + y * m.RowPitch, bpp, W, f);
    fclose(f);
    ctx->Unmap(st, 0); st->Release();
}

// depth (32-bit float) and stencil (8 bits) of a D32_FLOAT_S8X24 buffer: <out>.depth and <out>.stencil
static void dump_depth_stencil(ID3D11Texture2D *src, const std::string &out, UINT W, UINT H) {
    D3D11_TEXTURE2D_DESC td; src->GetDesc(&td);
    td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ; td.MiscFlags = 0;
    ID3D11Texture2D *st; check(dev->CreateTexture2D(&td, nullptr, &st), "staging (depth stencil)");
    ctx->CopyResource(st, src);
    D3D11_MAPPED_SUBRESOURCE m; check(ctx->Map(st, 0, D3D11_MAP_READ, 0, &m), "Map (depth stencil)");
    FILE *fd = fopen((out + ".depth").c_str(), "wb"), *fs = fopen((out + ".stencil").c_str(), "wb");
    if (!fd || !fs) { fail(2, "cannot write %s.depth / .stencil\n", out.c_str()); }
    for (UINT y = 0; y < H; y++) {
        const char *row = (const char *)m.pData + y * m.RowPitch;
        for (UINT x = 0; x < W; x++) { fwrite(row + 8 * x, 4, 1, fd); fwrite(row + 8 * x + 4, 1, 1, fs); }
    }
    fclose(fd); fclose(fs);
    ctx->Unmap(st, 0); st->Release();
}

static uint64_t occlusion(ID3D11Query *q) {
    UINT64 n = 0;
    HRESULT hr;
    while ((hr = ctx->GetData(q, &n, sizeof(n), 0)) == S_FALSE) Sleep(0);
    check(hr, "GetData (occlusion)");
    return n;
}

static bool hexdesc(const std::string &hex, D3D11_SAMPLER_DESC &out) {
    if (hex.size() != 2 * sizeof(D3D11_SAMPLER_DESC)) return false;
    unsigned char *b = (unsigned char *)&out;
    for (size_t i = 0; i < sizeof(D3D11_SAMPLER_DESC); i++) {
        unsigned v; if (sscanf(hex.c_str() + 2 * i, "%2x", &v) != 1) return false;
        b[i] = (unsigned char)v;
    }
    return true;
}

// the device's fixed state, made once: samplers, shadow map, rasterizer, depth and blend states
static ID3D11SamplerState *samp[2];
static ID3D11ShaderResourceView *shadow;
static ID3D11RasterizerState *rs;
static ID3D11DepthStencilState *ds, *dsNoWrite, *dsCount;
static ID3D11BlendState *alphaBlend, *noWrite;

static void init_device(bool warp) {
    D3D_FEATURE_LEVEL fl = D3D_FEATURE_LEVEL_11_0;
    if (warp || FAILED(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, &fl, 1, D3D11_SDK_VERSION,
                                         &dev, nullptr, &ctx)))
        check(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &fl, 1, D3D11_SDK_VERSION, &dev, nullptr,
                                &ctx), "D3D11CreateDevice");
    // fixed state: samplers, shadow map, rasterizer, depth
    D3D11_SAMPLER_DESC sc = {};
    sc.Filter = D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT; sc.ComparisonFunc = D3D11_COMPARISON_LESS_EQUAL;
    sc.AddressU = sc.AddressV = sc.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP; sc.MaxLOD = D3D11_FLOAT32_MAX;
    D3D11_SAMPLER_DESC sl = {};
    sl.Filter = D3D11_FILTER_ANISOTROPIC; sl.MaxAnisotropy = 8;
    sl.AddressU = sl.AddressV = sl.AddressW = D3D11_TEXTURE_ADDRESS_WRAP; sl.MaxLOD = D3D11_FLOAT32_MAX;
    check(dev->CreateSamplerState(&sc, &samp[0]), "sampler0");
    check(dev->CreateSamplerState(&sl, &samp[1]), "sampler1");
    float one[4] = {1, 1, 1, 1};
    D3D11_TEXTURE2D_DESC sd = {1, 1, 1, 1, DXGI_FORMAT_R32_FLOAT, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE};
    D3D11_SUBRESOURCE_DATA sdat = {one, 4, 0};
    ID3D11Texture2D *shadowTex;
    check(dev->CreateTexture2D(&sd, &sdat, &shadowTex), "shadow map");
    check(dev->CreateShaderResourceView(shadowTex, nullptr, &shadow), "shadow view");
    D3D11_RASTERIZER_DESC rd = {}; rd.FillMode = D3D11_FILL_SOLID; rd.CullMode = D3D11_CULL_NONE; rd.DepthClipEnable = TRUE;
    check(dev->CreateRasterizerState(&rd, &rs), "rasterizer");
    D3D11_DEPTH_STENCIL_DESC dd = {}; dd.DepthEnable = TRUE; dd.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL;
    dd.DepthFunc = D3D11_COMPARISON_LESS;
    check(dev->CreateDepthStencilState(&dd, &ds), "depth state");
    dd.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ZERO;
    check(dev->CreateDepthStencilState(&dd, &dsNoWrite), "depth state (blend)");
    // counting: depth test on (a draw without a pixel shader is only rasterized for its depth) but always passing,
    // nothing written
    D3D11_DEPTH_STENCIL_DESC dc = {}; dc.DepthEnable = TRUE; dc.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ZERO;
    dc.DepthFunc = D3D11_COMPARISON_ALWAYS;
    check(dev->CreateDepthStencilState(&dc, &dsCount), "depth state (count)");
    D3D11_BLEND_DESC bdesc = {};
    bdesc.RenderTarget[0].BlendEnable = TRUE;
    bdesc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA; bdesc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    bdesc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    bdesc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE; bdesc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    bdesc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    bdesc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
    check(dev->CreateBlendState(&bdesc, &alphaBlend), "blend state");
    D3D11_BLEND_DESC nodesc = {};
    nodesc.RenderTarget[0].RenderTargetWriteMask = 0;
    check(dev->CreateBlendState(&nodesc, &noWrite), "blend state (count)");
}

template <class T> static void release(T *&p) {
    if (p) p->Release();
    p = nullptr;
}

// One job file, from a cleared context: everything it makes is released when it ends (or fails)
static void run_job_file(const std::string &path) {
    ctx->ClearState();
    pack.clear();
    D3D11_QUERY_DESC qd = {D3D11_QUERY_OCCLUSION, 0};
    bool blending = false, counting = false, wantDepth = false;
    // the game's per-program states (blendstate / depthstate / raster), cached by their numbers; null: as "blend"
    std::map<std::string, ID3D11BlendState *> blendCache;
    std::map<std::string, ID3D11DepthStencilState *> depthCache;
    std::map<std::string, ID3D11RasterizerState *> rasterCache;
    ID3D11BlendState *gameBlend = nullptr; bool haveGameBlend = false;
    UINT depthEnable = 1, depthWrite = 1, depthFunc = D3D11_COMPARISON_LESS; bool haveGameDepth = false;
    ID3D11RasterizerState *gameRaster = nullptr;
    bool stencilFrame = false; UINT drawClass = 1;
    // a depth state: the game's numbers, or "blend"'s; with the coverage stencil in a stencil frame
    auto depthState = [&](UINT en, UINT wr, UINT fn, bool st) {
        std::ostringstream k; k << en << ' ' << wr << ' ' << fn << ' ' << st;
        auto it = depthCache.find(k.str());
        if (it != depthCache.end()) return it->second;
        D3D11_DEPTH_STENCIL_DESC d = {};
        d.DepthEnable = en; d.DepthWriteMask = wr ? D3D11_DEPTH_WRITE_MASK_ALL : D3D11_DEPTH_WRITE_MASK_ZERO;
        d.DepthFunc = (D3D11_COMPARISON_FUNC)fn;
        if (st) {
            d.StencilEnable = TRUE; d.StencilReadMask = 0xff; d.StencilWriteMask = 0xff;
            d.FrontFace.StencilFailOp = d.FrontFace.StencilDepthFailOp = D3D11_STENCIL_OP_KEEP;
            d.FrontFace.StencilPassOp = D3D11_STENCIL_OP_REPLACE; d.FrontFace.StencilFunc = D3D11_COMPARISON_ALWAYS;
            d.BackFace = d.FrontFace;
        }
        ID3D11DepthStencilState *p; check(dev->CreateDepthStencilState(&d, &p), "depth state (game)");
        return depthCache[k.str()] = p;
    };

    std::ifstream job(path);
    if (!job) fail(2, "cannot read %s\n", path.c_str());
    std::string line, out;
    UINT W = 0, H = 0;
    ID3D11Texture2D *rt = nullptr, *depth = nullptr;
    ID3D11RenderTargetView *rtv = nullptr; ID3D11DepthStencilView *dsv = nullptr;
    // the frame's depth buffer (with a stencil in a "stencil 1" frame), cleared when made
    auto makeDepth = [&]() {
        if (depth) return;
        D3D11_TEXTURE2D_DESC td = {W, H, 1, 1, stencilFrame ? DXGI_FORMAT_D32_FLOAT_S8X24_UINT : DXGI_FORMAT_D32_FLOAT,
                                   {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_DEPTH_STENCIL};
        check(dev->CreateTexture2D(&td, nullptr, &depth), "depth");
        check(dev->CreateDepthStencilView(depth, nullptr, &dsv), "dsv");
        ctx->ClearDepthStencilView(dsv, D3D11_CLEAR_DEPTH | (stencilFrame ? D3D11_CLEAR_STENCIL : 0), 1.0f, 0);
    };
    std::vector<char> vsc, psc, vbd, ibd;
    std::vector<D3D11_INPUT_ELEMENT_DESC> els;
    UINT vbOff = 0, stride = 0, ibOff = 0, ibBits = 16, count = 0, first = 0;
    std::vector<char> cbv, cbp;
    std::map<int, ID3D11ShaderResourceView *> texs, vtexs;      // vtex / vsamp: the vertex shader's own (else as ps)
    std::map<int, ID3D11SamplerState *> samps, vsamps;
    std::map<std::string, ID3D11ShaderResourceView *> texCache;
    std::map<std::string, ID3D11SamplerState *> sampCache;
    struct Cleanup {                                    // the job's objects, released however it ends
        std::function<void()> f;
        ~Cleanup() { f(); }
    } cleanup{[&]() {
        release(rtv); release(rt); release(dsv); release(depth);
        for (auto &kv : texCache) release(kv.second);
        for (auto &kv : sampCache) release(kv.second);
        for (auto &kv : blendCache) release(kv.second);
        for (auto &kv : depthCache) release(kv.second);
        for (auto &kv : rasterCache) release(kv.second);
        ctx->ClearState();
    }};
    int draws = 0;
    while (std::getline(job, line)) {
        std::istringstream s(line);
        std::string cmd; s >> cmd;
        if (cmd.empty() || cmd[0] == '#') continue;
        if (cmd == "frame") {
            float c[4] = {0, 0, 0, 1};
            s >> std::quoted(out) >> W >> H >> c[0] >> c[1] >> c[2];
            if (!(s >> c[3])) c[3] = 1;
            release(rtv); release(rt); release(dsv); release(depth);   // a frame left without "end"
            D3D11_TEXTURE2D_DESC td = {W, H, 1, 1, DXGI_FORMAT_R32G32B32A32_FLOAT, {1, 0}, D3D11_USAGE_DEFAULT,
                                       D3D11_BIND_RENDER_TARGET};
            check(dev->CreateTexture2D(&td, nullptr, &rt), "render target");
            check(dev->CreateRenderTargetView(rt, nullptr, &rtv), "rtv");
            ctx->ClearRenderTargetView(rtv, c);
            blending = false; wantDepth = false; stencilFrame = false; drawClass = 1;
            gameBlend = nullptr; haveGameBlend = false; haveGameDepth = false; gameRaster = nullptr;
            depth = nullptr; dsv = nullptr;              // made at the frame's first draw (or "stencil" / "end")
        } else if (cmd == "pack") { std::string p; s >> std::quoted(p); pack.clear(); pack = load(p); }
        else if (cmd == "stencil") { int on = 0; s >> on; stencilFrame = on != 0; }
        else if (cmd == "class") { s >> drawClass; drawClass &= 0xff; }
        else if (cmd == "blendstate") {
            UINT v[9]; for (auto &x : v) s >> x;
            if (!s) fail(1, "blendstate: 9 numbers\n");
            std::ostringstream k; for (auto x : v) k << x << ' ';
            if (!blendCache.count(k.str())) {
                D3D11_BLEND_DESC b = {};
                b.AlphaToCoverageEnable = v[0]; auto &t = b.RenderTarget[0];
                t.BlendEnable = v[1]; t.SrcBlend = (D3D11_BLEND)v[2]; t.DestBlend = (D3D11_BLEND)v[3];
                t.BlendOp = (D3D11_BLEND_OP)v[4]; t.SrcBlendAlpha = (D3D11_BLEND)v[5]; t.DestBlendAlpha = (D3D11_BLEND)v[6];
                t.BlendOpAlpha = (D3D11_BLEND_OP)v[7]; t.RenderTargetWriteMask = (UINT8)v[8];
                check(dev->CreateBlendState(&b, &blendCache[k.str()]), "blend state (game)");
            }
            gameBlend = blendCache[k.str()]; haveGameBlend = true;
        } else if (cmd == "depthstate") {
            s >> depthEnable >> depthWrite >> depthFunc;
            if (!s) fail(1, "depthstate: 3 numbers\n");
            haveGameDepth = true;
        } else if (cmd == "raster") {
            UINT cull = 1, ccw = 0; s >> cull >> ccw;
            if (!s) fail(1, "raster: 2 numbers\n");
            std::ostringstream k; k << cull << ' ' << ccw;
            if (!rasterCache.count(k.str())) {
                D3D11_RASTERIZER_DESC r = {}; r.FillMode = D3D11_FILL_SOLID; r.CullMode = (D3D11_CULL_MODE)cull;
                r.FrontCounterClockwise = ccw; r.DepthClipEnable = TRUE;
                check(dev->CreateRasterizerState(&r, &rasterCache[k.str()]), "rasterizer (game)");
            }
            gameRaster = rasterCache[k.str()];
        }
        else if (cmd == "blend") { int on = 0; s >> on; blending = on != 0; }
        else if (cmd == "count") { int on = 0; s >> on; counting = on != 0; }
        else if (cmd == "depth") { int on = 0; s >> on; wantDepth = on != 0; }
        else if (cmd == "vs") {
            std::string p; s >> std::quoted(p); vsc = load(p);
            els.clear(); texs.clear(); samps.clear(); vtexs.clear(); vsamps.clear();
        }
        else if (cmd == "ps") { std::string p; s >> std::quoted(p); psc = load(p); }
        else if (cmd == "el") {
            UINT si, fmt, slot, off, inst; s >> si >> fmt >> slot >> off >> inst;
            els.push_back({"TEXCOORD", si, (DXGI_FORMAT)fmt, slot, off,
                           inst ? D3D11_INPUT_PER_INSTANCE_DATA : D3D11_INPUT_PER_VERTEX_DATA, inst});
        } else if (cmd == "vb") { std::string p; s >> std::quoted(p) >> vbOff >> stride; vbd = load(p); }
        else if (cmd == "ib") { std::string p; s >> std::quoted(p) >> ibOff >> ibBits >> count >> first; ibd = load(p); }
        else if (cmd == "cb") { std::string w, p; s >> w >> std::quoted(p); (w == "vs" ? cbv : cbp) = load(p); }
        else if (cmd == "tex" || cmd == "texres" || cmd == "vtex") {
            int slot; std::string kind, p;
            s >> slot;
            if (cmd != "texres") s >> kind;
            s >> std::quoted(p);
            std::string key = (cmd == "texres" ? cmd : std::string("tex")) + kind + p;
            if (!texCache.count(key)) texCache[key] = cmd != "texres" ? texture(p, kind == "cube") : texture_res(p);
            (cmd == "vtex" ? vtexs : texs)[slot] = texCache[key];
        } else if (cmd == "samp" || cmd == "vsamp") {
            int slot; std::string hex; s >> slot >> hex;
            if (!sampCache.count(hex)) {
                D3D11_SAMPLER_DESC desc;
                if (!hexdesc(hex, desc)) fail(1, "samp: bad sampler state %s\n", hex.c_str());
                check(dev->CreateSamplerState(&desc, &sampCache[hex]), "CreateSamplerState");
            }
            (cmd == "vsamp" ? vsamps : samps)[slot] = sampCache[hex];
        } else if (cmd == "draw") {
            makeDepth();
            ID3D11VertexShader *vs; ID3D11PixelShader *ps; ID3D11InputLayout *il;
            check(dev->CreateVertexShader(vsc.data(), vsc.size(), nullptr, &vs), "CreateVertexShader");
            check(dev->CreatePixelShader(psc.data(), psc.size(), nullptr, &ps), "CreatePixelShader");
            check(dev->CreateInputLayout(els.data(), (UINT)els.size(), vsc.data(), vsc.size(), &il), "CreateInputLayout");
            ID3D11Buffer *vb = buffer(vbd.data(), vbd.size(), D3D11_BIND_VERTEX_BUFFER);
            ID3D11Buffer *ib = buffer(ibd.data(), ibd.size(), D3D11_BIND_INDEX_BUFFER);
            ID3D11Buffer *cv = cbv.empty() ? nullptr : buffer(cbv.data(), cbv.size(), D3D11_BIND_CONSTANT_BUFFER);
            ID3D11Buffer *cp = cbp.empty() ? nullptr : buffer(cbp.data(), cbp.size(), D3D11_BIND_CONSTANT_BUFFER);
            ctx->OMSetRenderTargets(1, &rtv, dsv);
            D3D11_VIEWPORT vp = {0, 0, (float)W, (float)H, 0, 1};
            ctx->RSSetViewports(1, &vp); ctx->RSSetState(gameRaster ? gameRaster : rs);
            ctx->IASetInputLayout(il);
            ctx->IASetVertexBuffers(0, 1, &vb, &stride, &vbOff);
            ctx->IASetIndexBuffer(ib, ibBits == 32 ? DXGI_FORMAT_R32_UINT : DXGI_FORMAT_R16_UINT, ibOff);
            ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx->VSSetShader(vs, nullptr, 0); ctx->PSSetShader(ps, nullptr, 0);
            ctx->VSSetConstantBuffers(0, 1, &cv); ctx->PSSetConstantBuffers(0, 1, &cp);
            ID3D11SamplerState *ss[16] = {samp[0], samp[1]};
            for (auto &kv : samps) if (kv.first >= 0 && kv.first < 16) ss[kv.first] = kv.second;
            ID3D11SamplerState *vss[16];
            for (int k = 0; k < 16; k++) vss[k] = ss[k];
            for (auto &kv : vsamps) if (kv.first >= 0 && kv.first < 16) vss[kv.first] = kv.second;
            ctx->PSSetSamplers(0, 16, ss); ctx->VSSetSamplers(0, 16, vss);
            ID3D11ShaderResourceView *srv[32] = {shadow};
            for (auto &kv : texs) if (kv.first >= 0 && kv.first < 32) srv[kv.first] = kv.second;   // tex 0 replaces the shadow map
            ID3D11ShaderResourceView *vsrv[32];
            for (int k = 0; k < 32; k++) vsrv[k] = srv[k];
            for (auto &kv : vtexs) if (kv.first >= 0 && kv.first < 32) vsrv[kv.first] = kv.second;
            ctx->VSSetShaderResources(0, 32, vsrv);
            ctx->PSSetShaderResources(0, 32, srv);
            if (counting) {
                ID3D11Query *q[2];
                check(dev->CreateQuery(&qd, &q[0]), "CreateQuery");
                check(dev->CreateQuery(&qd, &q[1]), "CreateQuery");
                ctx->OMSetDepthStencilState(dsCount, 0);
                ctx->OMSetBlendState(noWrite, nullptr, 0xffffffff);
                ctx->Begin(q[0]); ctx->DrawIndexed(count, first, 0); ctx->End(q[0]);
                ctx->PSSetShader(nullptr, nullptr, 0);
                ctx->Begin(q[1]); ctx->DrawIndexed(count, first, 0); ctx->End(q[1]);
                ctx->PSSetShader(ps, nullptr, 0);
                printf("count %d %llu %llu\n", draws, (unsigned long long)occlusion(q[0]),
                       (unsigned long long)occlusion(q[1]));
                q[0]->Release(); q[1]->Release();
            }
            if (haveGameDepth || stencilFrame) {
                UINT en = 1, wr = blending ? 0 : 1, fn = D3D11_COMPARISON_LESS;
                if (haveGameDepth) { en = depthEnable; wr = depthWrite; fn = depthFunc; }
                ctx->OMSetDepthStencilState(depthState(en, wr, fn, stencilFrame), drawClass);
            } else
                ctx->OMSetDepthStencilState(blending ? dsNoWrite : ds, 0);
            if (haveGameBlend) ctx->OMSetBlendState(gameBlend, nullptr, 0xffffffff);
            else ctx->OMSetBlendState(blending ? alphaBlend : nullptr, nullptr, 0xffffffff);
            ctx->DrawIndexed(count, first, 0);
            draws++;
            vs->Release(); ps->Release(); il->Release(); vb->Release(); ib->Release();
            if (cv) cv->Release();
            if (cp) cp->Release();
        } else if (cmd == "end") {
            makeDepth();
            dump(rt, out, W, H, 16);
            if (stencilFrame) dump_depth_stencil(depth, out, W, H);
            else if (wantDepth) dump(depth, out + ".depth", W, H, 4);
            release(rtv); release(rt); release(dsv); release(depth);
            printf("%s: %d draws\n", out.c_str(), draws);
            fflush(stdout);
            draws = 0;
        } else {
            fail(1, "unknown command %s\n", cmd.c_str());
        }
    }
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: shaderview <job file> [-warp]\n       shaderview -serve [-warp]\n");
        return 1;
    }
    bool warp = argc > 2 && std::string(argv[2]) == "-warp";
    if (std::string(argv[1]) != "-serve") {            // one job
        try {
            init_device(warp);
            run_job_file(argv[1]);
        } catch (const JobFail &e) {
            fputs(e.message.c_str(), stderr);
            return e.code;
        }
        return 0;
    }
    try {
        init_device(warp);
    } catch (const JobFail &e) {
        fputs(e.message.c_str(), stderr);
        return e.code;
    }
    std::string path;
    while (std::getline(std::cin, path)) {
        if (!path.empty() && path.back() == '\r') path.pop_back();
        if (path.empty()) continue;
        int code = 0;
        try {
            run_job_file(path);
        } catch (const JobFail &e) {
            code = e.code;
            std::istringstream m(e.message);
            for (std::string ln; std::getline(m, ln);) printf("\x1d" "err %s\n", ln.c_str());
        }
        printf("\x1d" "done %d\n", code);
        fflush(stdout);
    }
    return 0;
}
