/**
 * Zeflux — WebGL2 GLSL Fragment Shader Visualizers & High-DPI Canvas Renderers
 * Exposes classic browser global: window.ZefluxVisuals (no ES module syntax)
 *
 * Modes: 'orb' | 'silk' | 'contour' | 'cinema' | 'lyrics'
 * Helpers: renderWaveformScrubber, renderMiniOrb, renderMiniBars, getAmbientGlowColor
 */
(function (global) {
  'use strict';

  // =========================================================================
  // Color & Math Utilities
  // =========================================================================
  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }

  function lerp(a, b, t) {
    return a + (b - a) * t;
  }

  function hexToRgb01(hex, fallback) {
    if (Array.isArray(hex) && hex.length >= 3) {
      var scale = hex[0] > 1 || hex[1] > 1 || hex[2] > 1 ? 1 / 255 : 1;
      return [clamp(hex[0] * scale, 0, 1), clamp(hex[1] * scale, 0, 1), clamp(hex[2] * scale, 0, 1)];
    }
    if (typeof hex !== 'string') return fallback ? fallback.slice() : [0.016, 0.278, 1.0];
    var clean = hex.trim().replace(/^#/, '');
    if (clean.length === 3) {
      clean = clean[0] + clean[0] + clean[1] + clean[1] + clean[2] + clean[2];
    }
    if (clean.length !== 6) return fallback ? fallback.slice() : [0.016, 0.278, 1.0];
    var num = parseInt(clean, 16);
    if (isNaN(num)) return fallback ? fallback.slice() : [0.016, 0.278, 1.0];
    return [((num >> 16) & 255) / 255, ((num >> 8) & 255) / 255, (num & 255) / 255];
  }

  function rgb01ToCss(rgb, alpha) {
    var r = Math.round(clamp(rgb[0], 0, 1) * 255);
    var g = Math.round(clamp(rgb[1], 0, 1) * 255);
    var b = Math.round(clamp(rgb[2], 0, 1) * 255);
    if (alpha === undefined) return 'rgb(' + r + ',' + g + ',' + b + ')';
    return 'rgba(' + r + ',' + g + ',' + b + ',' + clamp(alpha, 0, 1).toFixed(3) + ')';
  }

  function lerpRgb01(a, b, t) {
    return [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];
  }

  function hashSeed(str) {
    var h = 5381;
    var s = String(str || 'zeflux');
    for (var i = 0; i < s.length; i++) {
      h = ((h << 5) + h) ^ s.charCodeAt(i);
    }
    return (Math.abs(h) % 1000) / 100.0;
  }

  // Zeflux Design System Palette Constants
  var COL_VIOLET = [0.0157, 0.2784, 1.0];     // #0447ff
  var COL_EMBER  = [1.0, 0.2784, 0.0157];     // #ff4704
  var COL_ROSE   = [1.0, 0.2392, 0.5451];     // #ff3d8b
  var COL_EGGSHELL = [0.9922, 0.9882, 0.9882]; // #fdfcfc
  var COL_OBSIDIAN = [0.0431, 0.0392, 0.0353]; // #0b0a09
  var COL_INK = [0.0, 0.0, 0.0];               // #000000
  var COL_CHALK = [0.9686, 0.9608, 0.9490];    // #f7f5f2
  var COL_PEBBLE = [0.8627, 0.8471, 0.8235];   // #dcd8d2
  var COL_CINDER_BAR = [0.1804, 0.1686, 0.1529]; // #2e2b27

  // =========================================================================
  // WebGL2 GLSL ES 3.00 Shader Sources
  // =========================================================================
  var VERT_SRC = [
    '#version 300 es',
    'precision highp float;',
    'const vec2 POS[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));',
    'void main() {',
    '  gl_Position = vec4(POS[gl_VertexID], 0.0, 1.0);',
    '}'
  ].join('\n');

  var FRAG_COMMON = [
    '#version 300 es',
    'precision highp float;',
    'out vec4 fragColor;',
    'uniform vec2 uResolution;',
    'uniform float uTime;',
    'uniform float uAtmosphere;',
    'uniform float uSubBass;',
    'uniform float uBass;',
    'uniform float uLowMid;',
    'uniform float uMid;',
    'uniform float uVocal;',
    'uniform float uTreble;',
    'uniform float uRms;',
    'uniform float uBeatPulse;',
    'uniform float uFlux;',
    'uniform float uCentroid;',
    'uniform float uSceneSeed;',
    'uniform vec3 uColorA;',
    'uniform vec3 uColorB;',
    'uniform vec3 uColorC;',
    'uniform float uBands[16];',
    '',
    'const vec3 EGGSHELL     = vec3(0.99215, 0.98823, 0.98823);',
    'const vec3 WARM_TAUPE   = vec3(0.96078, 0.95294, 0.94510);',
    'const vec3 OBSIDIAN     = vec3(0.04314, 0.03922, 0.03529);',
    'const vec3 CHALK        = vec3(0.96863, 0.96078, 0.94902);',
    'const vec3 VIOLET_SPARK = vec3(0.01569, 0.27843, 1.00000);',
    'const vec3 EMBER_ORANGE = vec3(1.00000, 0.27843, 0.01569);',
    'const vec3 ROSE_HARM    = vec3(1.00000, 0.23922, 0.54510);',
    '',
    '// Interleaved gradient blue-noise-like film grain',
    'float ign(vec2 p) {',
    '  vec3 magic = vec3(0.06711056, 0.00583715, 52.9829189);',
    '  return fract(magic.z * fract(dot(p, magic.xy)));',
    '}',
    'float filmGrain(vec2 fc, float t) {',
    '  float f = floor(t * 24.0);',
    '  float n = ign(fc + vec2(f * 37.0, f * 17.0));',
    '  return (n - 0.5);',
    '}',
    '',
    '// Filmic soft tone curve',
    'vec3 filmicTone(vec3 x) {',
    '  vec3 a = x * (2.51 * x + 0.03);',
    '  vec3 b = x * (2.43 * x + 0.59) + 0.14;',
    '  return clamp(a / b, 0.0, 1.0);',
    '}',
    '',
    '// 2D Ashima Simplex Noise',
    'vec3 mod289_3(vec3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }',
    'vec2 mod289_2(vec2 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }',
    'vec4 mod289_4(vec4 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }',
    'vec3 permute3(vec3 x) { return mod289_3(((x * 34.0) + 1.0) * x); }',
    'vec4 permute4(vec4 x) { return mod289_4(((x * 34.0) + 1.0) * x); }',
    'vec4 taylorInvSqrt(vec4 r) { return 1.79284291400159 - 0.85373472095314 * r; }',
    '',
    'float snoise2(vec2 v) {',
    '  const vec4 C = vec4(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);',
    '  vec2 i  = floor(v + dot(v, C.yy));',
    '  vec2 x0 = v - i + dot(i, C.xx);',
    '  vec2 i1 = (x0.x > x0.y) ? vec2(1.0, 0.0) : vec2(0.0, 1.0);',
    '  vec4 x12 = x0.xyxy + C.xxzz;',
    '  x12.xy -= i1;',
    '  i = mod289_2(i);',
    '  vec3 p = permute3(permute3(i.y + vec3(0.0, i1.y, 1.0)) + i.x + vec3(0.0, i1.x, 1.0));',
    '  vec3 m = max(0.5 - vec3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);',
    '  m = m * m; m = m * m;',
    '  vec3 x = 2.0 * fract(p * C.www) - 1.0;',
    '  vec3 h = abs(x) - 0.5;',
    '  vec3 ox = floor(x + 0.5);',
    '  vec3 a0 = x - ox;',
    '  m *= 1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h);',
    '  vec3 g;',
    '  g.x  = a0.x * x0.x + h.x * x0.y;',
    '  g.yz = a0.yz * x12.xz + h.yz * x12.yw;',
    '  return 130.0 * dot(m, g);',
    '}',
    '',
    '// 3D Ashima Simplex Noise',
    'float snoise3(vec3 v) {',
    '  const vec2 C = vec2(1.0 / 6.0, 1.0 / 3.0);',
    '  const vec4 D = vec4(0.0, 0.5, 1.0, 2.0);',
    '  vec3 i  = floor(v + dot(v, C.yyy));',
    '  vec3 x0 = v - i + dot(i, C.xxx);',
    '  vec3 g = step(x0.yzx, x0.xyz);',
    '  vec3 l = 1.0 - g;',
    '  vec3 i1 = min(g.xyz, l.zxy);',
    '  vec3 i2 = max(g.xyz, l.zxy);',
    '  vec3 x1 = x0 - i1 + C.xxx;',
    '  vec3 x2 = x0 - i2 + C.yyy;',
    '  vec3 x3 = x0 - D.yyy;',
    '  i = mod289_3(i);',
    '  vec4 p = permute4(permute4(permute4(',
    '    i.z + vec4(0.0, i1.z, i2.z, 1.0))',
    '    + i.y + vec4(0.0, i1.y, i2.y, 1.0))',
    '    + i.x + vec4(0.0, i1.x, i2.x, 1.0));',
    '  float n_ = 0.142857142857;',
    '  vec3 ns = n_ * D.wyz - D.xzx;',
    '  vec4 j = p - 49.0 * floor(p * ns.z * ns.z);',
    '  vec4 x_ = floor(j * ns.z);',
    '  vec4 y_ = floor(j - 7.0 * x_);',
    '  vec4 x = x_ * ns.x + ns.yyyy;',
    '  vec4 y = y_ * ns.x + ns.yyyy;',
    '  vec4 h = 1.0 - abs(x) - abs(y);',
    '  vec4 b0 = vec4(x.xy, y.xy);',
    '  vec4 b1 = vec4(x.zw, y.zw);',
    '  vec4 s0 = floor(b0) * 2.0 + 1.0;',
    '  vec4 s1 = floor(b1) * 2.0 + 1.0;',
    '  vec4 sh = -step(h, vec4(0.0));',
    '  vec4 a0 = b0.xzyw + s0.xzyw * sh.xxyy;',
    '  vec4 a1 = b1.xzyw + s1.xzyw * sh.zzww;',
    '  vec3 p0 = vec3(a0.xy, h.x);',
    '  vec3 p1 = vec3(a0.zw, h.y);',
    '  vec3 p2 = vec3(a1.xy, h.z);',
    '  vec3 p3 = vec3(a1.zw, h.w);',
    '  vec4 norm = taylorInvSqrt(vec4(dot(p0,p0), dot(p1,p1), dot(p2,p2), dot(p3,p3)));',
    '  p0 *= norm.x; p1 *= norm.y; p2 *= norm.z; p3 *= norm.w;',
    '  vec4 m = max(0.6 - vec4(dot(x0,x0), dot(x1,x1), dot(x2,x2), dot(x3,x3)), 0.0);',
    '  m = m * m;',
    '  return 42.0 * dot(m * m, vec4(dot(p0,x0), dot(p1,x1), dot(p2,x2), dot(p3,x3)));',
    '}',
    '',
    'mat2 rot2(float a) {',
    '  float c = cos(a); float s = sin(a);',
    '  return mat2(c, -s, s, c);',
    '}'
  ].join('\n');

  // -------------------------------------------------------------------------
  // SHADER 1: Resonant Chromatic Orb (Raymarched Liquid Glass & Caustics)
  // -------------------------------------------------------------------------
  var FRAG_ORB = FRAG_COMMON + '\n' + [
    'float orbDisp(vec3 p) {',
    '  float t = uTime * 0.42;',
    '  // Strictly low-order convex liquid-tension undulation (zero self-occlusion notches at any bass level)',
    '  vec3 q = normalize(p + vec3(1e-5));',
    '  q.xz = rot2(t * 0.34 + uSceneSeed) * q.xz;',
    '  q.xy = rot2(t * 0.19) * q.xy;',
    '  float h1 = sin(q.x * 2.1 + t * 0.85) * cos(q.y * 1.9 - t * 0.62);',
    '  float h2 = sin(q.z * 2.3 - t * 0.70) * cos(q.x * 1.7 + q.y * 1.6 + t * 0.48);',
    '  float h3 = snoise3(q * 0.72 + vec3(t * 0.28, -t * 0.22, t * 0.24));',
    '  float amp = 0.014 + clamp(uSubBass, 0.0, 1.0) * 0.022 + clamp(uMid, 0.0, 1.0) * 0.012 + clamp(uBeatPulse, 0.0, 1.0) * 0.010;',
    '  return (h1 * 0.42 + h2 * 0.32 + h3 * 0.26) * amp;',
    '}',
    '',
    'float mapOrb(vec3 p) {',
    '  float baseR = 0.60 + clamp(uSubBass, 0.0, 1.0) * 0.042 + clamp(uBeatPulse, 0.0, 1.0) * 0.024 + 0.008 * sin(uTime * 1.05);',
    '  return length(p) - baseR - orbDisp(p);',
    '}',
    '',
    'vec3 calcNormal(vec3 p) {',
    '  const float e = 0.0025;',
    '  vec2 k = vec2(1.0, -1.0);',
    '  return normalize(',
    '    k.xyy * mapOrb(p + k.xyy * e) +',
    '    k.yyx * mapOrb(p + k.yyx * e) +',
    '    k.yxy * mapOrb(p + k.yxy * e) +',
    '    k.xxx * mapOrb(p + k.xxx * e)',
    '  );',
    '}',
    '',
    '// Spectral 3-stop gradient (Violet -> Rose -> Ember) avoiding muddy blue+orange complement gray',
    'vec3 spectralRamp(float x, vec3 cA, vec3 cB, vec3 cC) {',
    '  float t = clamp(x, 0.0, 1.0);',
    '  return t < 0.52 ? mix(cA, cC, smoothstep(0.0, 0.52, t)) : mix(cC, cB, smoothstep(0.52, 1.0, t));',
    '}',
    '',
    'vec3 sampleCausticField(vec3 dir, vec3 pos, float shift, vec3 cA, vec3 cB, vec3 cC) {',
    '  float t = uTime * 0.46 + shift;',
    '  vec3 wPos = pos * 1.45 + dir * 0.85;',
    '  wPos.xz = rot2(t * 0.34) * wPos.xz;',
    '  float f1 = snoise3(wPos + vec3(t * 0.30, -t * 0.22, t * 0.26));',
    '  float f2 = snoise3(wPos * 1.95 - vec3(t * 0.25, -f1 * 0.85, t * 0.22));',
    '  // Flowing high-detail iridescent liquid-silk caustic waves inside the smooth glass shell',
    '  float wave1 = 0.5 + 0.5 * sin(wPos.y * 3.8 + f1 * 3.2 - t * 0.65);',
    '  float wave2 = 0.5 + 0.5 * cos(wPos.x * 3.2 - wPos.z * 2.6 + f2 * 2.9 + t * 0.48);',
    '  float filament = pow(smoothstep(0.22, 0.96, wave1 * 0.58 + wave2 * 0.42), 1.65);',
    '  float specIdx = clamp(0.46 + 0.44 * sin(f1 * 1.8 + pos.x * 1.4 - pos.y * 0.9 - t * 0.3) + (uVocal * 0.14 + uBeatPulse * 0.10) * (f2 * 0.5 + 0.5), 0.0, 1.0);',
    '  vec3 baseCol = spectralRamp(specIdx, cA, cB, cC);',
    '  return baseCol * (0.58 + 1.08 * filament);',
    '}',
    '',
    'void main() {',
    '  vec2 uv = gl_FragCoord.xy / uResolution;',
    '  float minDim = min(uResolution.x, uResolution.y);',
    '  vec2 p = (gl_FragCoord.xy - 0.5 * uResolution) / minDim;',
    '  // Nudge center gracefully upward (+0.055 Y) for clean gallery clearance above Stage track title',
    '  vec2 pOrb = p - vec2(0.0, 0.055);',
    '',
    '  vec3 cA = mix(VIOLET_SPARK, uColorA, 0.44);',
    '  vec3 cB = mix(EMBER_ORANGE, uColorB, 0.44);',
    '  vec3 cC = mix(ROSE_HARM, uColorC, 0.48);',
    '',
    '  float dist2D = length(pOrb);',
    '  float breath = 1.0 + uSubBass * 0.14 + uBeatPulse * 0.08;',
    '',
    '  // Dual-Atmosphere Background & Optical Halo',
    '  float haloAngle = atan(pOrb.y, pOrb.x) + uTime * 0.22;',
    '  vec3 haloTint = mix(cA, cB, 0.5 + 0.5 * sin(haloAngle));',
    '  haloTint = mix(haloTint, cC, 0.34 * (0.5 + 0.5 * cos(haloAngle * 1.6 - uTime * 0.28)));',
    '',
    '  // Editorial Light: pure archival Eggshell with delicate studio shadow & whisper halo',
    '  float lightHalo = exp(-dist2D * dist2D * (8.5 / breath)) * (0.14 + uRms * 0.08 + uBeatPulse * 0.06);',
    '  float lightShadow = exp(-length((pOrb - vec2(0.0, -0.30)) * vec2(1.65, 5.2)) * 5.6) * 0.064;',
    '  vec3 bgLight = EGGSHELL;',
    '  bgLight = mix(bgLight, mix(EGGSHELL, haloTint, 0.50), lightHalo);',
    '  bgLight -= vec3(0.05, 0.06, 0.08) * lightShadow;',
    '',
    '  // Obsidian Cinema: velvety obsidian illuminated by luminous nebula aura',
    '  float darkGlow = exp(-dist2D * dist2D * (6.0 / breath)) * (0.38 + uRms * 0.30 + uBeatPulse * 0.20);',
    '  float darkWide = exp(-dist2D * dist2D * 1.75) * (0.11 + uSubBass * 0.11);',
    '  vec3 bgDark = OBSIDIAN + haloTint * darkGlow + mix(cA, cC, 0.42) * darkWide;',
    '',
    '  vec3 bg = mix(bgLight, bgDark, uAtmosphere);',
    '',
    '  // Gallery architectural camera framing (~58% stage height with generous bottom title clearance)',
    '  vec3 ro = vec3(0.0, 0.0, 4.75);',
    '  vec3 rd = normalize(vec3(pOrb, -2.35));',
    '',
    '  // Generous analytic bounding sphere early-out',
    '  float boundR = 0.88;',
    '  float bDot = dot(ro, rd);',
    '  float cDot = dot(ro, ro) - boundR * boundR;',
    '  float disc = bDot * bDot - cDot;',
    '',
    '  vec3 col = bg;',
    '',
    '  if (disc > 0.0) {',
    '    float tNear = max(0.0, -bDot - sqrt(disc));',
    '    float tFar = -bDot + sqrt(disc);',
    '    float t = tNear;',
    '    float minD = 999.0;',
    '    bool hit = false;',
    '',
    '    // Strictly Lipschitz-safe step (0.48) with 72 steps -> 100% notch-free rim even at peak sub-bass',
    '    for (int i = 0; i < 72; i++) {',
    '      vec3 pos = ro + rd * t;',
    '      float d = mapOrb(pos);',
    '      minD = min(minD, d);',
    '      if (d < 0.0014) {',
    '        hit = true;',
    '        break;',
    '      }',
    '      t += d * 0.48;',
    '      if (t > tFar) break;',
    '    }',
    '',
    '    if (hit) {',
    '      vec3 pos = ro + rd * t;',
    '      vec3 N = calcNormal(pos);',
    '      vec3 V = -rd;',
    '      float ndotv = max(dot(N, V), 0.0);',
    '      float fres = pow(1.0 - ndotv, 2.8);',
    '      float rimTight = pow(1.0 - ndotv, 5.4);',
    '',
    '      // Beat-driven RGB chromatic dispersion along internal refraction & Fresnel rim',
    '      float disp = 0.045 + uBeatPulse * 0.20 + uFlux * 0.055;',
    '      vec3 refR = refract(rd, N, 0.76 - disp * 0.14);',
    '      vec3 refG = refract(rd, N, 0.76);',
    '      vec3 refB = refract(rd, N, 0.76 + disp * 0.16);',
    '',
    '      vec3 caustR = sampleCausticField(refR, pos,  disp * 0.75, cA, cB, cC);',
    '      vec3 caustG = sampleCausticField(refG, pos,  0.0,         cA, cB, cC);',
    '      vec3 caustB = sampleCausticField(refB, pos, -disp * 0.75, cA, cB, cC);',
    '      vec3 internalCaustic = vec3(caustR.r, caustG.g, caustB.b);',
    '',
    '      // Sculptural softbox studio lighting',
    '      vec3 L1 = normalize(vec3(-0.56, 0.74, 0.84));',
    '      vec3 L2 = normalize(vec3(0.76, -0.50, 0.46));',
    '      float diff1 = max(dot(N, L1), 0.0);',
    '      float spec1 = pow(max(dot(reflect(-L1, N), V), 0.0), 48.0);',
    '      float specBroad = pow(max(dot(reflect(-L1, N), V), 0.0), 11.0);',
    '      float spec2 = pow(max(dot(reflect(-L2, N), V), 0.0), 18.0);',
    '',
    '      // Chromatic RGB Fresnel prism rim',
    '      vec3 prismRim = vec3(',
    '        pow(1.0 - max(dot(N, normalize(V + vec3(disp * 0.24, 0.0, 0.0))), 0.0), 2.5),',
    '        pow(1.0 - ndotv, 2.7),',
    '        pow(1.0 - max(dot(N, normalize(V - vec3(disp * 0.24, 0.0, 0.0))), 0.0), 2.5)',
    '      );',
    '      vec3 rimCol = spectralRamp(0.5 + 0.5 * N.x + uBeatPulse * 0.16, cA, cB, cC);',
    '',
    '      // --- Editorial Light: Ethereal Refractive Blown-Glass Sphere on Eggshell ---',
    '      vec3 brightCaustic = pow(max(internalCaustic, 0.0), vec3(0.84)) * 1.12;',
    '      vec3 glassInterior = mix(vec3(0.95, 0.97, 1.0), brightCaustic, 0.56 + uRms * 0.16);',
    '      vec3 orbLight = glassInterior * (0.88 + 0.16 * diff1);',
    '      orbLight = mix(orbLight, spectralRamp(0.5 + 0.5 * N.y, cA, cB, cC), fres * 0.56);',
    '      orbLight += vec3(1.0, 0.995, 0.985) * (spec1 * 0.95 + specBroad * 0.28);',
    '      orbLight += mix(cB, cC, 0.5) * spec2 * 0.28;',
    '      orbLight += prismRim * (0.16 + uBeatPulse * 0.34);',
    '      orbLight = mix(orbLight, mix(vec3(0.14, 0.20, 0.44), rimCol, 0.82), rimTight * 0.32);',
    '',
    '      // --- Obsidian Cinema: Deep Smoked-Glass Luminous Nebula Orb ---',
    '      vec3 obsidianCore = vec3(0.024, 0.026, 0.068);',
    '      float depthFade = 0.22 + 0.78 * pow(1.0 - ndotv * 0.62, 1.38);',
    '      vec3 orbDark = mix(obsidianCore, internalCaustic * (1.12 + uRms * 0.62), depthFade);',
    '      orbDark += rimCol * fres * (1.32 + uVocal * 0.50 + uBeatPulse * 0.58);',
    '      orbDark += prismRim * (0.34 + uBeatPulse * 0.78);',
    '      orbDark += CHALK * (spec1 * 0.98 + specBroad * 0.18);',
    '      orbDark += mix(cB, cC, 0.4) * spec2 * 0.48;',
    '      orbDark += CHALK * rimTight * 0.46;',
    '      orbDark = filmicTone(orbDark);',
    '',
    '      // Solid optical sphere on hit (never punch background holes at interior grazing ridges!)',
    '      col = mix(orbLight, orbDark, uAtmosphere);',
    '    } else {',
    '      // Luminous diffraction corona wrapping seamlessly around orb silhouette',
    '      float corona = exp(-max(minD, 0.0) * 24.0) * (0.30 + uBeatPulse * 0.46 + uRms * 0.22);',
    '      vec3 coronaCol = spectralRamp(0.5 + 0.5 * sin(haloAngle + 0.7), cA, cB, cC);',
    '      col = mix(col, mix(col, coronaCol, 0.42), corona * (1.0 - uAtmosphere) * 0.50);',
    '      col += coronaCol * corona * uAtmosphere * 0.90;',
    '    }',
    '  }',
    '',
    '  float vig = smoothstep(1.38, 0.30, length((uv - 0.5) * vec2(1.12, 1.0)));',
    '  col *= mix(1.0, 0.74 + 0.26 * vig, uAtmosphere);',
    '  col += filmGrain(gl_FragCoord.xy, uTime) * mix(0.007, 0.030, uAtmosphere);',
    '',
    '  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);',
    '}'
  ].join('\n');

  // -------------------------------------------------------------------------
  // SHADER 2: Silk Harmonic Ribbon (7 Layered Optical Silk Strands)
  // -------------------------------------------------------------------------
  var FRAG_SILK = FRAG_COMMON + '\n' + [
    'void main() {',
    '  vec2 uv = gl_FragCoord.xy / uResolution;',
    '  float aspect = uResolution.x / max(uResolution.y, 1.0);',
    '  float x = uv.x * 2.0 - 1.0;',
    '  float y = (uv.y * 2.0 - 1.0) * 0.92;',
    '',
    '  vec3 cA = mix(VIOLET_SPARK, uColorA, 0.45);',
    '  vec3 cB = mix(EMBER_ORANGE, uColorB, 0.45);',
    '  vec3 cC = mix(ROSE_HARM, uColorC, 0.48);',
    '',
    '  // Horizontal gallery margin envelope',
    '  float envX = pow(smoothstep(1.06, 0.14, abs(x)), 1.2);',
    '  float vocalLift = 1.0 + uVocal * 0.72 + uBeatPulse * 0.26;',
    '  float shimmerVel = 1.0 + uTreble * 1.45 + uFlux * 0.9;',
    '',
    '  // Base Dual-Atmosphere canvas',
    '  float centerGlow = exp(-(y * y * 4.5 + x * x * 1.2));',
    '  vec3 bgLight = mix(EGGSHELL, mix(EGGSHELL, cA, 0.04), centerGlow);',
    '  vec3 bgDark = OBSIDIAN + mix(cA, cC, 0.45) * centerGlow * (0.14 + uRms * 0.14);',
    '',
    '  vec3 lightAccum = bgLight;',
    '  vec3 darkAccum = bgDark;',
    '',
    '  // 7 Bark-mapped translucent harmonic silk strands',
    '  float strandEnergy[7];',
    '  strandEnergy[0] = max(uSubBass, uBands[1]);',
    '  strandEnergy[1] = max(uBass,    uBands[3]);',
    '  strandEnergy[2] = max(uLowMid,  uBands[5]);',
    '  strandEnergy[3] = max(uMid,     uBands[8]);',
    '  strandEnergy[4] = max(uVocal,   uBands[10]);',
    '  strandEnergy[5] = max(uTreble,  uBands[12]);',
    '  strandEnergy[6] = max(uFlux * 0.75 + uRms * 0.45, uBands[14]);',
    '',
    '  for (int i = 0; i < 7; i++) {',
    '    float fi = float(i);',
    '    float normI = fi / 6.0;',
    '    float energy = 0.16 + strandEnergy[i] * 0.95;',
    '',
    '    float freq1 = 1.45 + fi * 0.34;',
    '    float freq2 = 2.85 + fi * 0.52;',
    '    float phase = uTime * (0.58 + fi * 0.11) * (0.85 + 0.15 * shimmerVel) + fi * 1.18 + uSceneSeed;',
    '',
    '    float baseOffset = (normI - 0.5) * 0.34;',
    '    float amp = (0.085 + energy * 0.24) * envX * vocalLift;',
    '',
    '    // Primary spline curve + twisted ribbon trailing edge',
    '    float w1 = sin(x * freq1 * 2.1 + phase) * 0.62',
    '             + sin(x * freq2 * 1.9 - phase * 0.74 + fi) * 0.28',
    '             + cos(x * 6.2 + uTime * 2.1 * shimmerVel + fi * 2.0) * (0.04 + uTreble * 0.09);',
    '    float y1 = baseOffset + w1 * amp;',
    '',
    '    float twistWidth = (0.032 + energy * 0.068 + uVocal * 0.032) * envX;',
    '    float y2 = y1 + sin(x * (freq1 * 1.4 + 0.9) - phase * 0.62 + fi * 1.7) * twistWidth;',
    '',
    '    float yMin = min(y1, y2);',
    '    float yMax = max(y1, y2);',
    '    float span = max(yMax - yMin, 0.008);',
    '',
    '    // Silk satin body fill between twisted edges',
    '    float inside = smoothstep(yMin - 0.008, yMin + 0.004, y) * (1.0 - smoothstep(yMax - 0.004, yMax + 0.008, y));',
    '    float edgePos = clamp((y - yMin) / span, 0.0, 1.0);',
    '    float silkFold = pow(abs(edgePos - 0.5) * 2.0, 1.35);',
    '    float weave = 0.88 + 0.12 * sin(x * 46.0 + y * 24.0 - uTime * 3.5 + fi * 3.0);',
    '    float veilAlpha = inside * (0.12 + 0.26 * silkFold) * weave * (0.6 + energy * 0.55) * envX;',
    '',
    '    // Razor-sharp optical core filaments along both silk hems',
    '    float d1 = abs(y - y1);',
    '    float d2 = abs(y - y2);',
    '    float core1 = exp(-d1 * (165.0 - uBeatPulse * 35.0)) * (0.85 + energy * 0.75);',
    '    float core2 = exp(-d2 * 210.0) * (0.42 + energy * 0.35);',
    '    float bloom = exp(-d1 * 22.0) * (0.14 + energy * 0.22 + uBeatPulse * 0.14) * envX;',
    '',
    '    // Chromatic progression across strands & horizontal sweep',
    '    float gradT = clamp(normI * 0.68 + (x * 0.5 + 0.5) * 0.38, 0.0, 1.0);',
    '    vec3 strandCol = gradT < 0.5',
    '      ? mix(cA, cC, gradT * 2.0)',
    '      : mix(cC, cB, (gradT - 0.5) * 2.0);',
    '',
    '    // Editorial Light: rich translucent calligraphy ink-silk on Eggshell paper',
    '    vec3 inkCol = mix(strandCol * 0.84, vec3(0.08, 0.09, 0.15), 0.16 * (1.0 - abs(normI - 0.5) * 2.0));',
    '    float lightOpacity = clamp(veilAlpha * 0.85 + core1 * 0.72 + core2 * 0.35 + bloom * 0.18, 0.0, 0.88);',
    '    lightAccum = mix(lightAccum, inkCol, lightOpacity);',
    '    // Crisp ink-gloss highlight on core spine',
    '    lightAccum = mix(lightAccum, strandCol, clamp(core1 * 0.45, 0.0, 0.5));',
    '',
    '    // Obsidian Cinema: luminous additive fiber-optic silk ribbons',
    '    darkAccum += strandCol * (veilAlpha * 0.78 + bloom * 0.92);',
    '    darkAccum += mix(strandCol, CHALK, 0.58) * (core1 * 0.78 + core2 * 0.35);',
    '  }',
    '',
    '  darkAccum = filmicTone(darkAccum);',
    '  vec3 col = mix(lightAccum, darkAccum, uAtmosphere);',
    '',
    '  // Subtle vignette & film grain',
    '  float vig = smoothstep(1.32, 0.28, length((uv - 0.5) * vec2(1.0, 1.05)));',
    '  col *= mix(1.0, 0.78 + 0.22 * vig, uAtmosphere);',
    '  col += filmGrain(gl_FragCoord.xy, uTime) * mix(0.007, 0.028, uAtmosphere);',
    '',
    '  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);',
    '}'
  ].join('\n');

  // -------------------------------------------------------------------------
  // SHADER 3: Bauhaus Contour Field (Screen-Space fwidth Topographic Rings)
  // -------------------------------------------------------------------------
  var FRAG_CONTOUR = FRAG_COMMON + '\n' + [
    'float fbmContour(vec2 p, float t) {',
    '  float sum = 0.0;',
    '  float amp = 0.54;',
    '  vec2 shift = vec2(t * 0.11, -t * 0.075);',
    '  for (int i = 0; i < 3; i++) {',
    '    sum += amp * snoise2(p + shift);',
    '    p = rot2(0.58) * p * 1.92 + vec2(1.7, -1.3);',
    '    amp *= 0.48;',
    '  }',
    '  return sum;',
    '}',
    '',
    'void main() {',
    '  vec2 uv = gl_FragCoord.xy / uResolution;',
    '  float minDim = min(uResolution.x, uResolution.y);',
    '  vec2 p = (gl_FragCoord.xy - 0.5 * uResolution) / minDim;',
    '',
    '  vec3 cA = mix(VIOLET_SPARK, uColorA, 0.42);',
    '  vec3 cB = mix(EMBER_ORANGE, uColorB, 0.42);',
    '  vec3 cC = mix(ROSE_HARM, uColorC, 0.45);',
    '',
    '  float t = uTime * 0.36 + uSceneSeed * 2.0;',
    '',
    '  // Domain-warped topographic heightfield driven by bass & mids',
    '  vec2 warp = vec2(',
    '    snoise2(p * 1.15 + vec2(t * 0.22, 0.0)),',
    '    snoise2(p * 1.15 + vec2(3.2, -t * 0.19))',
    '  ) * (0.28 + uSubBass * 0.22 + uMid * 0.15);',
    '',
    '  float h = fbmContour(p * 1.38 + warp, t);',
    '',
    '  // Twin acoustic resonance focal domes',
    '  vec2 focus1 = vec2(sin(t * 0.38) * 0.34, cos(t * 0.31) * 0.18);',
    '  vec2 focus2 = vec2(-sin(t * 0.27) * 0.38, -cos(t * 0.35) * 0.20);',
    '  float d1 = length(p - focus1);',
    '  float d2 = length(p - focus2);',
    '  h += exp(-d1 * d1 * 2.4) * (0.34 + uSubBass * 0.36 + uBeatPulse * 0.22);',
    '  h += exp(-d2 * d2 * 2.8) * (0.24 + uVocal * 0.34 + uMid * 0.18);',
    '',
    '  // Expanding subtle beat shockwave ripple',
    '  float waveRing = sin(d1 * 12.0 - uTime * 3.8) * exp(-d1 * 2.1) * (0.04 + uBeatPulse * 0.11);',
    '  h += waveRing;',
    '',
    '  // Razor-sharp fwidth screen-space anti-aliased iso-contour strata',
    '  float strata = 13.0;',
    '  float v = h * strata;',
    '  float fw = max(fwidth(v), 0.00025);',
    '  float distFine = abs(fract(v - 0.5) - 0.5) / fw;',
    '  float fineLine = 1.0 - smoothstep(0.32, 1.32, distFine);',
    '',
    '  float vMaj = h * (strata * 0.25);',
    '  float fwMaj = max(fwidth(vMaj), 0.00025);',
    '  float distMaj = abs(fract(vMaj - 0.5) - 0.5) / fwMaj;',
    '  float majorLine = 1.0 - smoothstep(0.45, 1.55, distMaj);',
    '',
    '  // Chromatic peak ignition masks',
    '  float ridgeMask = smoothstep(0.18, 0.72, h + uMid * 0.22);',
    '  float peakMask  = smoothstep(0.46, 0.96, h + uVocal * 0.24 + uBeatPulse * 0.24);',
    '  vec3 sparkCol = mix(cA, cC, smoothstep(0.30, 0.68, h));',
    '  sparkCol = mix(sparkCol, cB, peakMask);',
    '',
    '  // Subtle Bauhaus/Braun architectural registration crosshairs',
    '  vec2 gridUv = p * 4.0;',
    '  vec2 cell = fract(gridUv + 0.5) - 0.5;',
    '  float crossH = smoothstep(0.012, 0.002, abs(cell.y)) * smoothstep(0.07, 0.05, abs(cell.x));',
    '  float crossV = smoothstep(0.012, 0.002, abs(cell.x)) * smoothstep(0.07, 0.05, abs(cell.y));',
    '  float crosshair = max(crossH, crossV) * 0.18;',
    '',
    '  // Soft radial fade near outermost edges for refined editorial framing',
    '  float frameFade = smoothstep(1.18, 0.42, length(p * vec2(0.85, 1.05)));',
    '  fineLine *= (0.38 + 0.62 * frameFade);',
    '  majorLine *= (0.50 + 0.50 * frameFade);',
    '',
    '  // --- Editorial Light Palette (Eggshell + Graphite/Ink + Ignited Peaks) ---',
    '  vec3 bgLight = EGGSHELL;',
    '  // Whisper topographic elevation tint at acoustic summits',
    '  bgLight = mix(bgLight, mix(EGGSHELL, sparkCol, 0.11 + uRms * 0.06), peakMask * frameFade);',
    '  vec3 lightFineCol  = mix(vec3(0.55, 0.52, 0.49), sparkCol, ridgeMask * 0.72);',
    '  vec3 lightMajorCol = mix(vec3(0.12, 0.11, 0.10), sparkCol, ridgeMask * 0.88);',
    '  vec3 colLight = bgLight;',
    '  colLight = mix(colLight, vec3(0.75, 0.72, 0.69), crosshair * frameFade);',
    '  colLight = mix(colLight, lightFineCol,  fineLine * 0.52);',
    '  colLight = mix(colLight, lightMajorCol, majorLine * 0.86);',
    '',
    '  // --- Obsidian Cinema Palette (Obsidian + Warm Chalk + Glowing Ridges) ---',
    '  vec3 bgDark = OBSIDIAN + sparkCol * (peakMask * (0.16 + uRms * 0.14) + ridgeMask * 0.04) * frameFade;',
    '  vec3 darkFineCol  = mix(vec3(0.32, 0.30, 0.28), sparkCol, ridgeMask * 0.82);',
    '  vec3 darkMajorCol = mix(CHALK * 0.85, mix(sparkCol, CHALK, 0.28), ridgeMask * 0.90);',
    '  vec3 colDark = bgDark;',
    '  colDark += vec3(0.24, 0.22, 0.20) * crosshair * frameFade;',
    '  colDark = mix(colDark, darkFineCol,  fineLine * 0.68);',
    '  colDark = mix(colDark, darkMajorCol, majorLine * 0.94);',
    '  // Subtle bloom on ignited major peaks in Obsidian',
    '  colDark += sparkCol * peakMask * majorLine * (0.45 + uBeatPulse * 0.55);',
    '  colDark = filmicTone(colDark);',
    '',
    '  vec3 col = mix(colLight, colDark, uAtmosphere);',
    '  col += filmGrain(gl_FragCoord.xy, uTime) * mix(0.007, 0.028, uAtmosphere);',
    '',
    '  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);',
    '}'
  ].join('\n');

  // -------------------------------------------------------------------------
  // SHADER 4: Anamorphic Cinema Motion-Art Stage (A24 / Cercle Film Optics)
  // -------------------------------------------------------------------------
  var FRAG_CINEMA = FRAG_COMMON + '\n' + [
    'float hash21(vec2 p) {',
    '  p = fract(p * vec2(123.34, 456.21));',
    '  p += dot(p, p + 45.32);',
    '  return fract(p.x * p.y);',
    '}',
    '',
    'float fbmMist(vec2 p, float t) {',
    '  float v = 0.0;',
    '  v += 0.55 * snoise2(p + vec2(t * 0.24, -t * 0.08));',
    '  v += 0.30 * snoise2(p * 2.1 - vec2(t * 0.18, t * 0.12));',
    '  v += 0.15 * snoise2(p * 4.3 + vec2(t * 0.11, -t * 0.16));',
    '  return v;',
    '}',
    '',
    'void main() {',
    '  vec2 uv = gl_FragCoord.xy / uResolution;',
    '  float aspect = uResolution.x / max(uResolution.y, 1.0);',
    '  vec2 p = (uv - 0.5) * vec2(aspect, 1.0);',
    '',
    '  // Track-tailored cinema color grade (deep obsidian shadows + luminous color key)',
    '  vec3 keyLight  = mix(uColorA, VIOLET_SPARK, 0.22);',
    '  vec3 warmFlare = mix(uColorB, EMBER_ORANGE, 0.26);',
    '  vec3 rimTint   = mix(uColorC, ROSE_HARM, 0.28);',
    '',
    '  float t = uTime * 0.20 + uSceneSeed * 3.1;',
    '  float pan = sin(t * 0.38) * 0.09;',
    '  float breath = 1.0 + uSubBass * 0.035 + uBeatPulse * 0.020;',
    '  vec2 camP = (p + vec2(pan, sin(t * 0.27) * 0.018)) / breath;',
    '',
    '  // Concert hall dark reflective stage floor below horizon',
    '  float horizon = -0.17;',
    '  bool isFloor = camP.y < horizon;',
    '  vec2 sp = camP;',
    '  float floorDepth = 0.0;',
    '  if (isFloor) {',
    '    floorDepth = max(horizon - camP.y, 0.003);',
    '    float wave = snoise2(vec2(camP.x * 6.5, log(floorDepth + 0.04) * 5.2 - uTime * 0.65));',
    '    float micro = snoise2(vec2(camP.x * 16.0, floorDepth * 32.0 + uTime * 0.9));',
    '    float ripple = (wave * 0.008 + micro * 0.0025) * (1.0 + uSubBass * 0.9) * smoothstep(0.0, 0.12, floorDepth);',
    '    sp.y = horizon + floorDepth * 1.04 + ripple;',
    '    sp.x += ripple * 1.9;',
    '  }',
    '',
    '  // 1. Deep Velvet Auditorium Sky + Layered Misty Horizon Mountain / Architectural Dome',
    '  float mist = smoothstep(-0.7, 0.85, fbmMist(sp * vec2(1.05, 1.65), t));',
    '  float horGlow = exp(-abs(sp.y - horizon) * 6.2);',
    '  vec3 col = OBSIDIAN * 0.95 + keyLight * (0.045 + mist * 0.075);',
    '  vec3 horTint = mix(keyLight * 0.42, warmFlare * 0.56, 0.5 + 0.5 * sin(sp.x * 0.95 + t * 0.42));',
    '  col += horTint * horGlow * (0.58 + uRms * 0.28);',
    '',
    '  // 2. Distant Organic Mountain / Brutalist Concert Hall Acoustic Silhouettes (Smooth, Anti-Aliased)',
    '  float ridge1 = horizon + 0.04 + 0.095 * (0.5 + 0.5 * sin(sp.x * 1.55 + uSceneSeed))',
    '               + 0.045 * snoise2(vec2(sp.x * 2.1 + uSceneSeed, 1.2));',
    '  float ridgeMask = smoothstep(ridge1 + 0.012, ridge1 - 0.006, sp.y) * step(horizon - 0.01, sp.y);',
    '  // Soft atmospheric perspective on silhouette + rim glow along crest',
    '  float ridgeRim = exp(-abs(sp.y - ridge1) * 44.0) * (0.35 + uMid * 0.28);',
    '  col = mix(col, OBSIDIAN * 1.05 + keyLight * 0.03, ridgeMask * 0.82);',
    '  col += mix(warmFlare, rimTint, 0.45) * ridgeRim;',
    '',
    '  // 3. Sweeping Volumetric Auditorium Projection Light Shafts (4 cinematic spotlight cones)',
    '  for (int i = 0; i < 4; i++) {',
    '    float fi = float(i);',
    '    float swing = sin(t * (0.32 + fi * 0.09) + fi * 1.7 + uSceneSeed) * 0.20;',
    '    float beamAngle = -0.52 + fi * 0.34 + swing;',
    '    vec2 origin = vec2(-0.68 + fi * 0.45 + swing * 0.25, 0.78);',
    '    vec2 rel = sp - origin;',
    '    vec2 r = rot2(beamAngle) * rel;',
    '    float coneW = 0.045 + max(-r.y, 0.0) * 0.24;',
    '    float cone = exp(-pow(r.x / coneW, 2.0) * 1.65) * smoothstep(0.08, -0.22, r.y);',
    '    float smoke = 0.55 + 0.45 * smoothstep(-0.4, 0.7, fbmMist(sp * 2.6 + vec2(fi * 2.1, -t * 0.3), t));',
    '    vec3 bCol = (i == 1 || i == 2) ? mix(warmFlare, CHALK, 0.16) : (i == 0 ? keyLight : rimTint);',
    '    float eScale = 0.16 + uRms * 0.26 + (i == 1 ? uVocal * 0.24 : uBass * 0.16);',
    '    col += bCol * cone * smoke * eScale;',
    '  }',
    '',
    '  // 4. Sculptural Luminous Circular Acoustic Halo (Architectural Stage Sun / Projection Ring)',
    '  vec2 sunCenter = vec2(sin(t * 0.26) * 0.16, 0.07 + cos(t * 0.22) * 0.02);',
    '  float sunDist = length(sp - sunCenter);',
    '  float sunR = 0.23 + uSubBass * 0.025 + uBeatPulse * 0.015;',
    '  float ringSharp = exp(-abs(sunDist - sunR) * 68.0) * (0.68 + uVocal * 0.55 + uBeatPulse * 0.65);',
    '  float ringSoft  = exp(-abs(sunDist - sunR) * 11.0) * (0.28 + uRms * 0.30);',
    '  float eclipseDisc = smoothstep(sunR + 0.008, sunR - 0.014, sunDist);',
    '  // Eclipse interior darkens gently like a backlit cinema monolith with subtle internal nebula',
    '  col = mix(col, OBSIDIAN + keyLight * 0.08 + warmFlare * 0.04 * mist, eclipseDisc * 0.68);',
    '  vec3 ringTint = mix(warmFlare, keyLight, 0.5 + 0.5 * sin(atan(sp.y - sunCenter.y, sp.x - sunCenter.x) + t * 0.6));',
    '  col += mix(ringTint, CHALK, 0.42) * ringSharp;',
    '  col += ringTint * ringSoft;',
    '',
    '  // Subtle grand framing architectural arch shadow silhouette at far edges',
    '  float archCurve = length(vec2(camP.x * 0.66, (camP.y + 0.25) * 0.85));',
    '  float archShadow = smoothstep(0.76, 1.06, archCurve);',
    '  col *= mix(1.0, 0.34, archShadow);',
    '',
    '  // 5. Authentic Anamorphic Horizontal Lens Flare & Cinema Bokeh Dust',
    '  vec2 flarePos = sunCenter + vec2(cos(t * 0.5) * sunR, sin(t * 0.5) * sunR * 0.45);',
    '  float streakY = exp(-abs(sp.y - flarePos.y) * 95.0);',
    '  float streakX = exp(-abs(sp.x - flarePos.x) * 1.45);',
    '  float coreGlint = exp(-length(sp - flarePos) * 14.0);',
    '  float flarePower = 0.28 + uVocal * 0.44 + uBeatPulse * 0.58;',
    '  col += mix(warmFlare, CHALK, 0.52) * (streakY * streakX * 0.55 + coreGlint * 0.72) * flarePower;',
    '  // Cool cobalt anamorphic counter-streak',
    '  float streak2 = exp(-abs(sp.y - horizon - 0.02) * 85.0) * exp(-abs(sp.x + flarePos.x * 0.7) * 1.8);',
    '  col += keyLight * streak2 * (0.28 + uBass * 0.35);',
    '',
    '  // Fine floating cinema dust / out-of-focus bokeh motes',
    '  for (int b = 0; b < 6; b++) {',
    '    float fb = float(b);',
    '    vec2 bp = vec2(',
    '      sin(t * (0.24 + fb * 0.06) + fb * 2.1 + uSceneSeed) * 0.74,',
    '      -0.06 + cos(t * (0.21 + fb * 0.05) + fb * 2.9) * 0.34',
    '    );',
    '    float br = 0.012 + 0.016 * hash21(vec2(fb, uSceneSeed));',
    '    float bd = length(sp - bp);',
    '    float bokeh = smoothstep(br, br * 0.35, bd) * (0.14 + uTreble * 0.18);',
    '    col += mix(warmFlare, rimTint, fb / 5.0) * bokeh;',
    '  }',
    '',
    '  // 6. Dark Polished Obsidian Mirror Floor Reflection & Horizon Glint',
    '  if (isFloor) {',
    '    float atten = clamp(floorDepth * 3.1, 0.0, 1.0);',
    '    col *= mix(0.62, 0.14, atten);',
    '    col += mix(warmFlare, CHALK, 0.35) * exp(-floorDepth * 130.0) * (0.32 + uRms * 0.24);',
    '  }',
    '',
    '  // 7. Filmic Tone Mapping, Deep Anamorphic Vignette & 35mm Grain',
    '  col = filmicTone(col * 1.24);',
    '  float vig = smoothstep(1.36, 0.24, length((uv - 0.5) * vec2(1.06, 1.18)));',
    '  col *= (0.44 + 0.56 * vig);',
    '  col = mix(col * 1.12 + vec3(0.025, 0.02, 0.018), col, uAtmosphere);',
    '  col += filmGrain(gl_FragCoord.xy, uTime) * 0.032;',
    '',
    '  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);',
    '}'
  ].join('\n');

  // -------------------------------------------------------------------------
  // SHADER 5: Kinetic Lyrics Atmospheric Optical Backdrop (High-Contrast Refined)
  // -------------------------------------------------------------------------
  var FRAG_LYRICS = FRAG_COMMON + '\n' + [
    'void main() {',
    '  vec2 uv = gl_FragCoord.xy / uResolution;',
    '  float aspect = uResolution.x / max(uResolution.y, 1.0);',
    '  vec2 p = (uv - 0.5) * vec2(aspect, 1.0);',
    '',
    '  vec3 cA = mix(VIOLET_SPARK, uColorA, 0.48);',
    '  vec3 cB = mix(EMBER_ORANGE, uColorB, 0.48);',
    '  vec3 cC = mix(ROSE_HARM, uColorC, 0.48);',
    '',
    '  float t = uTime * 0.24 + uSceneSeed;',
    '  float vocalBreath = 1.0 + uVocal * 0.24 + uRms * 0.14;',
    '',
    '  // Peripheral deeply defocused cinema bokeh globes leaving calm high-contrast center',
    '  vec2 orb1 = vec2(-0.68 + sin(t * 0.45) * 0.10,  0.22 + cos(t * 0.38) * 0.10);',
    '  vec2 orb2 = vec2( 0.70 + cos(t * 0.41) * 0.10, -0.20 + sin(t * 0.35) * 0.10);',
    '  vec2 orb3 = vec2( sin(t * 0.28) * 0.20,        -0.44 + cos(t * 0.31) * 0.06);',
    '',
    '  float g1 = exp(-dot(p - orb1, p - orb1) * (3.6 / vocalBreath));',
    '  float g2 = exp(-dot(p - orb2, p - orb2) * (3.8 / vocalBreath));',
    '  float g3 = exp(-dot(p - orb3, p - orb3) * (4.4 / vocalBreath));',
    '',
    '  // Whisper-subtle horizontal vocal light thread behind active center line',
    '  float centerLine = exp(-p.y * p.y * 18.0) * exp(-p.x * p.x * 1.4);',
    '  float mist = 0.5 + 0.5 * snoise2(p * 1.3 + vec2(t * 0.16, -t * 0.12));',
    '',
    '  vec3 auraField = cA * g1 * 0.75 + cB * g2 * 0.70 + cC * g3 * 0.50;',
    '  auraField += mix(cA, cC, mist) * centerLine * (0.14 + uVocal * 0.26 + uBeatPulse * 0.12);',
    '',
    '  // Editorial Light: crisp archival Eggshell paper with peripheral glass wash',
    '  vec3 colLight = mix(EGGSHELL, mix(EGGSHELL, auraField, 0.18 + uVocal * 0.06), clamp(g1 + g2 + g3 + centerLine * 0.4, 0.0, 0.52));',
    '  colLight = mix(colLight, EGGSHELL, smoothstep(0.50, 0.0, length(p * vec2(0.75, 1.3))) * 0.65);',
    '',
    '  // Obsidian Cinema: deep velvety #0b0a09 with restrained luminous perimeter aura for razor-sharp Chalk lyrics',
    '  vec3 colDark = OBSIDIAN + auraField * (0.20 + uVocal * 0.14 + uRms * 0.10);',
    '  colDark = mix(colDark, OBSIDIAN * 1.05, smoothstep(0.45, 0.0, length(p * vec2(0.85, 1.35))) * 0.34);',
    '  colDark = filmicTone(colDark);',
    '  float vig = smoothstep(1.38, 0.26, length((uv - 0.5) * vec2(1.05, 1.05)));',
    '  colDark *= (0.68 + 0.32 * vig);',
    '',
    '  vec3 col = mix(colLight, colDark, uAtmosphere);',
    '  col += filmGrain(gl_FragCoord.xy, uTime) * mix(0.006, 0.026, uAtmosphere);',
    '',
    '  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);',
    '}'
  ].join('\n');

  // =========================================================================
  // Stage Renderer State
  // =========================================================================
  var stageState = {
    canvas: null,
    gl: null,
    ctx2d: null,
    useWebGL: false,
    programs: {},
    vao: null,
    resizeObserver: null,
    rafId: null,
    lastFramePerf: 0,
    timeSec: 0,
    mode: 'orb',
    targetAtmosphere: 1.0,
    atmosphere: 1.0,
    hasSetAtmosphere: false,
    ecoMode: false,
    sceneSeed: 1.25,
    trackContext: null,
    targetPalette: [COL_VIOLET.slice(), COL_EMBER.slice(), COL_ROSE.slice()],
    currentPalette: [COL_VIOLET.slice(), COL_EMBER.slice(), COL_ROSE.slice()],
    ambientGlowRgb: [42, 68, 185], // smooth EMA [0..255]
    bands16: new Float32Array(16)
  };

  function compileShader(gl, type, src, label) {
    var shader = gl.createShader(type);
    gl.shaderSource(shader, src);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      console.warn('[ZefluxVisuals] Shader compile error (' + label + '):', gl.getShaderInfoLog(shader));
      gl.deleteShader(shader);
      return null;
    }
    return shader;
  }

  function createProgram(gl, vertShader, fragSrc, label) {
    var fragShader = compileShader(gl, gl.FRAGMENT_SHADER, fragSrc, label);
    if (!fragShader) return null;
    var prog = gl.createProgram();
    gl.attachShader(prog, vertShader);
    gl.attachShader(prog, fragShader);
    gl.linkProgram(prog);
    gl.deleteShader(fragShader);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      console.warn('[ZefluxVisuals] Program link error (' + label + '):', gl.getProgramInfoLog(prog));
      gl.deleteProgram(prog);
      return null;
    }

    // Cache uniform locations once at compile time
    var uniforms = {
      uResolution: gl.getUniformLocation(prog, 'uResolution'),
      uTime:       gl.getUniformLocation(prog, 'uTime'),
      uAtmosphere: gl.getUniformLocation(prog, 'uAtmosphere'),
      uSubBass:    gl.getUniformLocation(prog, 'uSubBass'),
      uBass:       gl.getUniformLocation(prog, 'uBass'),
      uLowMid:     gl.getUniformLocation(prog, 'uLowMid'),
      uMid:        gl.getUniformLocation(prog, 'uMid'),
      uVocal:      gl.getUniformLocation(prog, 'uVocal'),
      uTreble:     gl.getUniformLocation(prog, 'uTreble'),
      uRms:        gl.getUniformLocation(prog, 'uRms'),
      uBeatPulse:  gl.getUniformLocation(prog, 'uBeatPulse'),
      uFlux:       gl.getUniformLocation(prog, 'uFlux'),
      uCentroid:   gl.getUniformLocation(prog, 'uCentroid'),
      uSceneSeed:  gl.getUniformLocation(prog, 'uSceneSeed'),
      uColorA:     gl.getUniformLocation(prog, 'uColorA'),
      uColorB:     gl.getUniformLocation(prog, 'uColorB'),
      uColorC:     gl.getUniformLocation(prog, 'uColorC'),
      uBands:      gl.getUniformLocation(prog, 'uBands')
    };
    return { program: prog, uniforms: uniforms };
  }

  function initWebGL2(canvas) {
    var gl = null;
    try {
      gl = canvas.getContext('webgl2', {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        powerPreference: 'high-performance',
        preserveDrawingBuffer: false
      });
    } catch (e) {
      gl = null;
    }
    if (!gl) return false;

    var vertShader = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC, 'fullscreen-vert');
    if (!vertShader) return false;

    var sources = {
      orb: FRAG_ORB,
      silk: FRAG_SILK,
      contour: FRAG_CONTOUR,
      cinema: FRAG_CINEMA,
      lyrics: FRAG_LYRICS
    };

    var progs = {};
    var keys = Object.keys(sources);
    for (var i = 0; i < keys.length; i++) {
      var k = keys[i];
      var p = createProgram(gl, vertShader, sources[k], k);
      if (!p) {
        gl.deleteShader(vertShader);
        return false;
      }
      progs[k] = p;
    }
    gl.deleteShader(vertShader);

    stageState.gl = gl;
    stageState.programs = progs;
    stageState.vao = gl.createVertexArray();
    stageState.useWebGL = true;
    return true;
  }

  function resizeStageCanvas() {
    var canvas = stageState.canvas;
    if (!canvas) return;
    var rect = canvas.getBoundingClientRect();
    var cssW = Math.max(1, Math.round(rect.width || canvas.clientWidth || 960));
    var cssH = Math.max(1, Math.round(rect.height || canvas.clientHeight || 540));
    var maxDpr = stageState.ecoMode ? 1.0 : Math.min(global.devicePixelRatio || 1, 2.0);
    var targetW = Math.max(2, Math.round(cssW * maxDpr));
    var targetH = Math.max(2, Math.round(cssH * maxDpr));

    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
      if (stageState.gl) {
        stageState.gl.viewport(0, 0, targetW, targetH);
      }
    }
  }

  function getLiveMetrics() {
    if (global.ZefluxAudio && typeof global.ZefluxAudio.getMetrics === 'function') {
      return global.ZefluxAudio.getMetrics();
    }
    var t = stageState.timeSec;
    return {
      subBass: 0.09 + 0.03 * Math.sin(t * 0.8),
      bass: 0.08 + 0.025 * Math.cos(t * 0.7),
      lowMid: 0.07,
      mid: 0.08 + 0.02 * Math.sin(t * 0.9),
      vocal: 0.07 + 0.02 * Math.cos(t * 1.1),
      treble: 0.06,
      rms: 0.08,
      beatPulse: 0.0,
      flux: 0.0,
      centroid: 0.35,
      bands: null,
      waveformTime: null
    };
  }

  function updateAmbientGlowEstimate(metrics, dt) {
    var pA = stageState.currentPalette[0];
    var pB = stageState.currentPalette[1];
    var pC = stageState.currentPalette[2];
    var t = stageState.timeSec * 0.35 + stageState.sceneSeed;

    var wA, wB, wC;
    if (stageState.mode === 'cinema') {
      // Mirrors the sweeping volumetric light shafts & anamorphic horizon of FRAG_CINEMA
      var sweep = 0.5 + 0.5 * Math.sin(t * 0.65);
      wA = 0.42 + (1 - sweep) * 0.28 + metrics.subBass * 0.22;
      wB = 0.30 + sweep * 0.34 + metrics.vocal * 0.28 + metrics.beatPulse * 0.24;
      wC = 0.20 + 0.16 * (0.5 + 0.5 * Math.cos(t * 0.48)) + metrics.mid * 0.15;
    } else {
      wA = 0.45 + metrics.subBass * 0.30;
      wB = 0.28 + metrics.vocal * 0.34 + metrics.beatPulse * 0.30;
      wC = 0.27 + metrics.mid * 0.24;
    }

    var sumW = Math.max(0.001, wA + wB + wC);
    var boost = 0.88 + metrics.rms * 0.38 + metrics.beatPulse * 0.22;
    var r = clamp(((pA[0] * wA + pB[0] * wB + pC[0] * wC) / sumW) * boost, 0.05, 1.0) * 255;
    var g = clamp(((pA[1] * wA + pB[1] * wB + pC[1] * wC) / sumW) * boost, 0.05, 1.0) * 255;
    var b = clamp(((pA[2] * wA + pB[2] * wB + pC[2] * wC) / sumW) * boost, 0.05, 1.0) * 255;

    var ema = 1 - Math.exp(-dt * 4.5);
    stageState.ambientGlowRgb[0] += (r - stageState.ambientGlowRgb[0]) * ema;
    stageState.ambientGlowRgb[1] += (g - stageState.ambientGlowRgb[1]) * ema;
    stageState.ambientGlowRgb[2] += (b - stageState.ambientGlowRgb[2]) * ema;
  }

  function renderStageWebGL(metrics) {
    var gl = stageState.gl;
    var canvas = stageState.canvas;
    var entry = stageState.programs[stageState.mode] || stageState.programs.orb;
    if (!gl || !entry) return;

    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.useProgram(entry.program);

    var u = entry.uniforms;
    if (u.uResolution) gl.uniform2f(u.uResolution, canvas.width, canvas.height);
    if (u.uTime)       gl.uniform1f(u.uTime, stageState.timeSec);
    if (u.uAtmosphere) gl.uniform1f(u.uAtmosphere, stageState.atmosphere);
    if (u.uSubBass)    gl.uniform1f(u.uSubBass, metrics.subBass || 0);
    if (u.uBass)       gl.uniform1f(u.uBass, metrics.bass || 0);
    if (u.uLowMid)     gl.uniform1f(u.uLowMid, metrics.lowMid || 0);
    if (u.uMid)        gl.uniform1f(u.uMid, metrics.mid || 0);
    if (u.uVocal)      gl.uniform1f(u.uVocal, metrics.vocal || 0);
    if (u.uTreble)     gl.uniform1f(u.uTreble, metrics.treble || 0);
    if (u.uRms)        gl.uniform1f(u.uRms, metrics.rms || 0);
    if (u.uBeatPulse)  gl.uniform1f(u.uBeatPulse, metrics.beatPulse || 0);
    if (u.uFlux)       gl.uniform1f(u.uFlux, metrics.flux || 0);
    if (u.uCentroid)   gl.uniform1f(u.uCentroid, metrics.centroid || 0.35);
    if (u.uSceneSeed)  gl.uniform1f(u.uSceneSeed, stageState.sceneSeed);

    var pA = stageState.currentPalette[0];
    var pB = stageState.currentPalette[1];
    var pC = stageState.currentPalette[2];
    if (u.uColorA) gl.uniform3f(u.uColorA, pA[0], pA[1], pA[2]);
    if (u.uColorB) gl.uniform3f(u.uColorB, pB[0], pB[1], pB[2]);
    if (u.uColorC) gl.uniform3f(u.uColorC, pC[0], pC[1], pC[2]);

    if (u.uBands) {
      if (metrics.bands && metrics.bands.length >= 64) {
        for (var i = 0; i < 16; i++) {
          var o = i * 4;
          stageState.bands16[i] = (metrics.bands[o] + metrics.bands[o + 1] + metrics.bands[o + 2] + metrics.bands[o + 3]) * 0.25;
        }
      } else {
        for (var j = 0; j < 16; j++) stageState.bands16[j] = metrics.rms || 0.08;
      }
      gl.uniform1fv(u.uBands, stageState.bands16);
    }

    gl.bindVertexArray(stageState.vao);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  // =========================================================================
  // Clean High-DPI 2D Fallback Renderer (Only when WebGL2 is unavailable)
  // =========================================================================
  function renderStageFallback2D(metrics) {
    var ctx = stageState.ctx2d;
    var canvas = stageState.canvas;
    if (!ctx || !canvas) return;
    var w = canvas.width;
    var h = canvas.height;
    var atm = stageState.atmosphere;
    var t = stageState.timeSec;
    var pA = stageState.currentPalette[0];
    var pB = stageState.currentPalette[1];
    var pC = stageState.currentPalette[2];

    var bg = lerpRgb01(COL_EGGSHELL, COL_OBSIDIAN, atm);
    ctx.fillStyle = rgb01ToCss(bg);
    ctx.fillRect(0, 0, w, h);

    if (stageState.mode === 'silk') {
      ctx.save();
      ctx.globalCompositeOperation = atm > 0.5 ? 'lighter' : 'source-over';
      var energies = [metrics.subBass, metrics.bass, metrics.lowMid, metrics.mid, metrics.vocal, metrics.treble, metrics.rms];
      for (var s = 0; s < 7; s++) {
        var frac = s / 6;
        var col = frac < 0.5 ? lerpRgb01(pA, pC, frac * 2) : lerpRgb01(pC, pB, (frac - 0.5) * 2);
        var amp = (0.06 + (energies[s] || 0.1) * 0.18) * h;
        var yBase = h * (0.5 + (frac - 0.5) * 0.24);
        ctx.beginPath();
        for (var x = 0; x <= w; x += Math.max(6, Math.floor(w / 90))) {
          var nx = (x / w) * 2 - 1;
          var env = Math.max(0, 1 - nx * nx);
          var y = yBase + Math.sin(nx * (2.6 + s * 0.6) + t * (0.8 + s * 0.14) + s) * amp * env;
          if (x === 0) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        }
        ctx.strokeStyle = rgb01ToCss(col, atm > 0.5 ? 0.65 : 0.72);
        ctx.lineWidth = Math.max(2, h * 0.0045);
        ctx.stroke();
      }
      ctx.restore();
      return;
    }

    if (stageState.mode === 'contour') {
      ctx.save();
      var cx = w * 0.5;
      var cy = h * 0.5;
      var maxR = Math.min(w, h) * 0.48;
      for (var r = 1; r <= 12; r++) {
        var fracR = r / 12;
        var rad = maxR * fracR * (1 + metrics.subBass * 0.12);
        ctx.beginPath();
        for (var a = 0; a <= 96; a++) {
          var ang = (a / 96) * Math.PI * 2;
          var warp = 1 + 0.12 * Math.sin(ang * 3 + t + r * 0.5) + 0.06 * Math.cos(ang * 5 - t * 1.2);
          var px = cx + Math.cos(ang) * rad * warp;
          var py = cy + Math.sin(ang) * rad * warp;
          if (a === 0) ctx.moveTo(px, py);
          else ctx.lineTo(px, py);
        }
        var isPeak = r <= 4;
        var baseCol = atm > 0.5 ? COL_CHALK : [0.22, 0.21, 0.19];
        var strokeCol = isPeak ? lerpRgb01(pA, pB, r / 4) : baseCol;
        ctx.strokeStyle = rgb01ToCss(strokeCol, r % 3 === 0 ? 0.8 : 0.35);
        ctx.lineWidth = r % 3 === 0 ? 1.8 : 1.0;
        ctx.stroke();
      }
      ctx.restore();
      return;
    }

    // Default / Orb / Cinema / Lyrics clean layered luminous 2D fallback
    var cx2 = w * 0.5;
    var cy2 = h * 0.5;
    var orbR = Math.min(w, h) * (stageState.mode === 'lyrics' ? 0.42 : 0.28) * (1 + metrics.subBass * 0.12 + metrics.beatPulse * 0.06);
    var g = ctx.createRadialGradient(
      cx2 - orbR * 0.24, cy2 - orbR * 0.24, orbR * 0.06,
      cx2, cy2, orbR * 1.35
    );
    var alphaScale = stageState.mode === 'lyrics' ? 0.35 : 0.92;
    g.addColorStop(0, rgb01ToCss(pB, alphaScale));
    g.addColorStop(0.45, rgb01ToCss(pC, alphaScale * 0.85));
    g.addColorStop(0.78, rgb01ToCss(pA, alphaScale * 0.72));
    g.addColorStop(1, rgb01ToCss(bg, 0));
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(cx2, cy2, orbR * 1.35, 0, Math.PI * 2);
    ctx.fill();
  }

  // =========================================================================
  // Main Stage Animation Loop (Adaptive 120fps / Eco 30fps / Hidden Pause)
  // =========================================================================
  function stageLoop(nowPerf) {
    stageState.rafId = global.requestAnimationFrame(stageLoop);
    if (!stageState.canvas) return;
    if (typeof document !== 'undefined' && document.hidden) return;

    var minFrameMs = stageState.ecoMode ? 32.0 : 0.0;
    if (stageState.lastFramePerf && nowPerf - stageState.lastFramePerf < minFrameMs) {
      return;
    }

    var dt = stageState.lastFramePerf ? clamp((nowPerf - stageState.lastFramePerf) / 1000, 0.001, 0.06) : 0.016;
    stageState.lastFramePerf = nowPerf;
    stageState.timeSec += dt;

    // Smooth optical interpolation for atmosphere (520ms curve) & palette
    var atmAlpha = 1 - Math.exp(-dt * 7.8);
    stageState.atmosphere += (stageState.targetAtmosphere - stageState.atmosphere) * atmAlpha;
    if (Math.abs(stageState.targetAtmosphere - stageState.atmosphere) < 0.0008) {
      stageState.atmosphere = stageState.targetAtmosphere;
    }

    var palAlpha = 1 - Math.exp(-dt * 5.0);
    for (var i = 0; i < 3; i++) {
      for (var c = 0; c < 3; c++) {
        stageState.currentPalette[i][c] += (stageState.targetPalette[i][c] - stageState.currentPalette[i][c]) * palAlpha;
      }
    }

    resizeStageCanvas();
    var metrics = getLiveMetrics();
    updateAmbientGlowEstimate(metrics, dt);

    if (stageState.useWebGL) {
      renderStageWebGL(metrics);
    } else {
      renderStageFallback2D(metrics);
    }
  }

  function unmountStageCanvas() {
    if (stageState.rafId) {
      global.cancelAnimationFrame(stageState.rafId);
      stageState.rafId = null;
    }
    if (stageState.resizeObserver) {
      try { stageState.resizeObserver.disconnect(); } catch (e) {}
      stageState.resizeObserver = null;
    }
    if (stageState.gl) {
      var gl = stageState.gl;
      Object.keys(stageState.programs).forEach(function (k) {
        if (stageState.programs[k] && stageState.programs[k].program) {
          gl.deleteProgram(stageState.programs[k].program);
        }
      });
      if (stageState.vao) gl.deleteVertexArray(stageState.vao);
    }
    stageState.gl = null;
    stageState.ctx2d = null;
    stageState.programs = {};
    stageState.vao = null;
    stageState.useWebGL = false;
    stageState.canvas = null;
  }

  function mountStageCanvas(canvasEl) {
    if (!canvasEl) return false;
    if (stageState.canvas === canvasEl && stageState.rafId) {
      resizeStageCanvas();
      return stageState.useWebGL;
    }

    unmountStageCanvas();
    stageState.canvas = canvasEl;
    stageState.lastFramePerf = 0;

    if (!initWebGL2(canvasEl)) {
      stageState.useWebGL = false;
      try {
        stageState.ctx2d = canvasEl.getContext('2d');
      } catch (e) {
        stageState.ctx2d = null;
      }
    }

    resizeStageCanvas();

    if (typeof ResizeObserver !== 'undefined') {
      stageState.resizeObserver = new ResizeObserver(function () {
        resizeStageCanvas();
      });
      stageState.resizeObserver.observe(canvasEl);
    }

    stageState.rafId = global.requestAnimationFrame(stageLoop);
    return stageState.useWebGL;
  }

  // =========================================================================
  // Stage Configuration Setters
  // =========================================================================
  function setMode(mode) {
    var m = String(mode || 'orb').toLowerCase();
    if (m === 'orb' || m === 'silk' || m === 'contour' || m === 'cinema' || m === 'lyrics') {
      stageState.mode = m;
    }
    return stageState.mode;
  }

  function setAtmosphere(t) {
    var val = clamp(Number(t), 0, 1);
    if (isNaN(val)) return stageState.targetAtmosphere;
    stageState.targetAtmosphere = val;
    if (!stageState.hasSetAtmosphere) {
      stageState.atmosphere = val;
      stageState.hasSetAtmosphere = true;
    }
    return stageState.targetAtmosphere;
  }

  function setPalette(hexArr) {
    if (!Array.isArray(hexArr) || hexArr.length === 0) {
      stageState.targetPalette = [COL_VIOLET.slice(), COL_EMBER.slice(), COL_ROSE.slice()];
      return;
    }
    var c0 = hexToRgb01(hexArr[0], COL_VIOLET);
    var c1 = hexToRgb01(hexArr[1] || hexArr[0], COL_EMBER);
    var c2 = hexToRgb01(hexArr[2] || hexArr[1] || hexArr[0], COL_ROSE);
    stageState.targetPalette = [c0, c1, c2];
  }

  function setTrackContext(trackObj) {
    stageState.trackContext = trackObj ? Object.assign({}, trackObj) : null;
    if (trackObj) {
      stageState.sceneSeed = hashSeed(trackObj.id || trackObj.title || 'zeflux');
      if (Array.isArray(trackObj.palette) && trackObj.palette.length > 0) {
        setPalette(trackObj.palette);
      }
    }
  }

  function setEcoMode(bool) {
    stageState.ecoMode = Boolean(bool);
    resizeStageCanvas();
    return stageState.ecoMode;
  }

  function getAmbientGlowColor() {
    return [
      Math.round(clamp(stageState.ambientGlowRgb[0], 0, 255)),
      Math.round(clamp(stageState.ambientGlowRgb[1], 0, 255)),
      Math.round(clamp(stageState.ambientGlowRgb[2], 0, 255))
    ];
  }

  // =========================================================================
  // Helper 1: Tactile Waveform Scrubber (High-DPI 2D)
  // =========================================================================
  function ensureCanvas2DSize(canvasEl) {
    var rect = canvasEl.getBoundingClientRect ? canvasEl.getBoundingClientRect() : null;
    var cssW = (rect && rect.width > 1) ? rect.width : (canvasEl.clientWidth || canvasEl.width || 240);
    var cssH = (rect && rect.height > 1) ? rect.height : (canvasEl.clientHeight || canvasEl.height || 36);
    var dpr = Math.min(global.devicePixelRatio || 1, 2);
    var pxW = Math.max(2, Math.round(cssW * dpr));
    var pxH = Math.max(2, Math.round(cssH * dpr));
    if (canvasEl.width !== pxW || canvasEl.height !== pxH) {
      canvasEl.width = pxW;
      canvasEl.height = pxH;
    }
    return { w: cssW, h: cssH, dpr: dpr };
  }

  function roundedRectPath(ctx, x, y, w, h, r) {
    var rad = Math.min(r, w * 0.5, h * 0.5);
    ctx.beginPath();
    ctx.moveTo(x + rad, y);
    ctx.lineTo(x + w - rad, y);
    ctx.quadraticCurveTo(x + w, y, x + w, y + rad);
    ctx.lineTo(x + w, y + h - rad);
    ctx.quadraticCurveTo(x + w, y + h, x + w - rad, y + h);
    ctx.lineTo(x + rad, y + h);
    ctx.quadraticCurveTo(x, y + h, x, y + h - rad);
    ctx.lineTo(x, y + rad);
    ctx.quadraticCurveTo(x, y, x + rad, y);
    ctx.closePath();
  }

  function renderWaveformScrubber(canvasEl, opts) {
    if (!canvasEl) return;
    var ctx = canvasEl.getContext('2d');
    if (!ctx) return;

    var o = opts || {};
    var sz = ensureCanvas2DSize(canvasEl);
    var w = sz.w;
    var h = sz.h;
    var dpr = sz.dpr;

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    var atm = clamp(typeof o.atmosphereT === 'number' ? o.atmosphereT : stageState.atmosphere, 0, 1);
    var progress = clamp(Number(o.progress) || 0, 0, 1);
    var hoverProgress = typeof o.hoverProgress === 'number' && !isNaN(o.hoverProgress)
      ? clamp(o.hoverProgress, 0, 1)
      : null;
    var isPlaying = Boolean(o.isPlaying);
    var m = o.metrics || getLiveMetrics();
    var rms = m.rms || 0.08;
    var beat = m.beatPulse || 0;
    var subBass = m.subBass || 0.08;

    // Normalize peaks array
    var peaks = o.peaks;
    if (!peaks || !peaks.length) {
      peaks = [];
      for (var d = 0; d < 96; d++) {
        peaks.push(0.25 + 0.55 * Math.abs(Math.sin(d * 0.23) * Math.cos(d * 0.09)));
      }
    }

    // Reserve clean bottom 5px rail for SponsorBlock mint segments & chapter ticks
    var topPad = 4;
    var bottomRail = 6;
    var waveH = Math.max(10, h - topPad - bottomRail);
    var centerY = topPad + waveH * 0.5;
    var padX = 2;
    var usableW = Math.max(10, w - padX * 2);

    // Choose ideal crisp micro-bar density based on canvas width
    var desiredBars = Math.min(peaks.length, Math.max(36, Math.floor(usableW / 4.2)));
    var stepX = usableW / desiredBars;
    var barW = clamp(stepX * 0.56, 1.5, 2.8);

    // Dual-Atmosphere Colors
    var unplayedCol = lerpRgb01(COL_PEBBLE, COL_CINDER_BAR, atm);
    var playedCol   = lerpRgb01(COL_INK, COL_CHALK, atm);
    var hoverCol    = lerpRgb01([0.467, 0.443, 0.412], [0.64, 0.61, 0.58], atm);

    var playheadBarIdx = progress * (desiredBars - 1);

    // 1. Render vertical rounded micro-bars with live playhead acoustic deflection
    for (var i = 0; i < desiredBars; i++) {
      var peakIdx = Math.min(peaks.length - 1, Math.floor((i / desiredBars) * peaks.length));
      var amp = clamp(Number(peaks[peakIdx]) || 0.15, 0.08, 1.0);
      var barFrac = i / Math.max(1, desiredBars - 1);

      // Subtle reactive wave deflection near the active playhead
      var distToHead = Math.abs(i - playheadBarIdx);
      var deflection = 1.0;
      if (isPlaying && distToHead < 6.0) {
        var prox = 1.0 - distToHead / 6.0;
        var wavePulse = Math.sin(distToHead * 1.15 - stageState.timeSec * 8.5) * 0.06;
        deflection = 1.0 + prox * prox * (rms * 0.24 + beat * 0.34 + subBass * 0.14) + wavePulse * prox;
      }

      var barH = clamp(amp * waveH * 0.88 * deflection, 3.0, waveH);
      var x = padX + i * stepX + (stepX - barW) * 0.5;
      var y = centerY - barH * 0.5;

      var isPlayed = barFrac <= progress;
      var isHoverAhead = hoverProgress !== null && barFrac > progress && barFrac <= hoverProgress;
      var isHoverBehind = hoverProgress !== null && barFrac < progress && barFrac >= hoverProgress;

      var barRgb = isPlayed ? playedCol : (isHoverAhead ? hoverCol : unplayedCol);
      var alpha = isPlayed ? (isHoverBehind ? 0.58 : 0.94) : (isHoverAhead ? 0.72 : 0.86);

      // Active bar closest to playhead subtly warms toward Ember Orange #ff4704
      if (distToHead < 1.35) {
        var sparkMix = (1.0 - distToHead / 1.35) * (isPlaying ? (0.58 + beat * 0.42) : 0.38);
        barRgb = lerpRgb01(barRgb, COL_EMBER, clamp(sparkMix, 0, 1));
        alpha = 1.0;
      }

      ctx.fillStyle = rgb01ToCss(barRgb, alpha);
      roundedRectPath(ctx, x, y, barW, barH, barW * 0.5);
      ctx.fill();
    }

    // 2. Chapters & SponsorBlock Mint (#12a574) Segment Underlines
    var chapters = Array.isArray(o.chapters) ? o.chapters : [];
    if (chapters.length > 0) {
      var trackDur = Number(o.duration) ||
        (global.ZefluxAudio && global.ZefluxAudio.getState ? global.ZefluxAudio.getState().duration : 0) || 0;
      var usesSeconds = false;
      for (var c0 = 0; c0 < chapters.length; c0++) {
        var chTest = chapters[c0];
        if (!chTest) continue;
        if ((chTest.start > 1) || (chTest.end > 1) || (chTest.time > 1)) {
          usesSeconds = true;
          break;
        }
      }

      var railY = h - 3.5;
      for (var c = 0; c < chapters.length; c++) {
        var ch = chapters[c];
        if (!ch) continue;
        var sRaw = ch.startRatio !== undefined ? ch.startRatio : (ch.start !== undefined ? ch.start : ch.time);
        if (typeof sRaw !== 'number' || isNaN(sRaw)) continue;
        var sFrac = (ch.startRatio === undefined && usesSeconds && trackDur > 0)
          ? clamp(sRaw / trackDur, 0, 1)
          : clamp(sRaw, 0, 1);

        var isSponsor = Boolean(ch.isSponsor || ch.sponsor || ch.type === 'sponsor' || ch.category === 'sponsor');

        if (isSponsor) {
          var eRaw = ch.endRatio !== undefined ? ch.endRatio : ch.end;
          var eFrac = typeof eRaw === 'number'
            ? ((ch.endRatio === undefined && usesSeconds && trackDur > 0) ? clamp(eRaw / trackDur, sFrac, 1) : clamp(eRaw, sFrac, 1))
            : clamp(sFrac + 0.06, 0, 1);

          var sx = padX + sFrac * usableW;
          var sw = Math.max(4, (eFrac - sFrac) * usableW);

          // Subtle mint glow underline
          ctx.save();
          ctx.shadowColor = 'rgba(18, 165, 116, 0.55)';
          ctx.shadowBlur = 5;
          ctx.fillStyle = '#12a574';
          roundedRectPath(ctx, sx, railY - 1, sw, 3.0, 1.5);
          ctx.fill();
          ctx.restore();
        } else if (sFrac > 0.008 && sFrac < 0.992) {
          // Crisp architectural chapter tick notch
          var tx = padX + sFrac * usableW;
          var nearHover = hoverProgress !== null && Math.abs(hoverProgress - sFrac) < 0.025;
          ctx.fillStyle = nearHover
            ? rgb01ToCss(playedCol, 0.92)
            : rgb01ToCss(lerpRgb01([0.65, 0.62, 0.59], [0.48, 0.46, 0.43], atm), 0.72);
          ctx.fillRect(Math.round(tx) - 0.5, h - 5.5, 1.2, 4.5);
        }
      }
    }

    // 3. Hover Ghost Hairline
    if (hoverProgress !== null) {
      var hx = padX + hoverProgress * usableW;
      ctx.fillStyle = rgb01ToCss(playedCol, 0.34);
      ctx.fillRect(hx - 0.5, topPad, 1.0, waveH);
    }

    // 4. Glowing Ember Orange (#ff4704) Live Playhead Spark
    var px = padX + progress * usableW;
    var sparkGlow = 5 + rms * 6 + beat * 8;
    ctx.save();
    ctx.shadowColor = 'rgba(255, 71, 4, ' + (0.45 + beat * 0.45).toFixed(2) + ')';
    ctx.shadowBlur = sparkGlow;
    ctx.fillStyle = '#ff4704';
    roundedRectPath(ctx, px - 1.0, topPad - 1, 2.0, waveH + 2, 1.0);
    ctx.fill();

    // Luminous spark tip dot at top of playhead
    var tipR = 2.2 + beat * 1.15 + (isPlaying ? rms * 0.6 : 0);
    ctx.beginPath();
    ctx.arc(px, topPad + 1.0, tipR, 0, Math.PI * 2);
    ctx.fillStyle = '#ff6a2b';
    ctx.fill();
    ctx.restore();

    ctx.restore();
  }

  // =========================================================================
  // Helper 2: Mini ElevenLabs-Style Audio Sphere Orb (High-DPI 2D)
  // =========================================================================
  function renderMiniOrb(canvasEl, palette, phaseOffset, energy) {
    if (!canvasEl) return;
    var ctx = canvasEl.getContext('2d');
    if (!ctx) return;

    var sz = ensureCanvas2DSize(canvasEl);
    var w = sz.w;
    var h = sz.h;
    var dpr = sz.dpr;

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    var arr = Array.isArray(palette) && palette.length ? palette : ['#0447ff', '#ff3d8b', '#ff4704'];
    var cA = hexToRgb01(arr[0], COL_VIOLET);
    var cB = hexToRgb01(arr[1] || arr[0], COL_ROSE);
    var cC = hexToRgb01(arr[2] || arr[1] || arr[0], COL_EMBER);

    var phase = Number(phaseOffset) || 0;
    var eng = clamp(Number(energy) || 0.15, 0, 1);

    var cx = w * 0.5;
    var cy = h * 0.5;
    var baseR = Math.min(w, h) * 0.40 * (1.0 + eng * 0.055);

    // Soft outer optical whisper halo
    var halo = ctx.createRadialGradient(cx, cy, baseR * 0.55, cx, cy, baseR * 1.24);
    halo.addColorStop(0, rgb01ToCss(cA, 0.24 + eng * 0.14));
    halo.addColorStop(0.55, rgb01ToCss(cC, 0.12 + eng * 0.08));
    halo.addColorStop(1, rgb01ToCss(cA, 0));
    ctx.fillStyle = halo;
    ctx.beginPath();
    ctx.arc(cx, cy, baseR * 1.24, 0, Math.PI * 2);
    ctx.fill();

    // Clip to smooth glass sphere
    ctx.save();
    ctx.beginPath();
    ctx.arc(cx, cy, baseR, 0, Math.PI * 2);
    ctx.clip();

    // Base rich luminous gradient fill
    var ox1 = cx + Math.cos(phase) * baseR * 0.34;
    var oy1 = cy + Math.sin(phase * 0.85) * baseR * 0.34;
    var gBase = ctx.createRadialGradient(ox1, oy1, baseR * 0.05, cx, cy, baseR * 1.15);
    gBase.addColorStop(0, rgb01ToCss(lerpRgb01(cA, [1, 1, 1], 0.28), 1));
    gBase.addColorStop(0.52, rgb01ToCss(cA, 1));
    gBase.addColorStop(1, rgb01ToCss(lerpRgb01(cA, [0.04, 0.04, 0.09], 0.55), 1));
    ctx.fillStyle = gBase;
    ctx.fillRect(cx - baseR, cy - baseR, baseR * 2, baseR * 2);

    // Secondary orbiting chromatic caustic lobe
    var ox2 = cx + Math.cos(phase * 1.15 + 2.2) * baseR * 0.42;
    var oy2 = cy + Math.sin(phase * 0.95 + 1.8) * baseR * 0.42;
    var g2 = ctx.createRadialGradient(ox2, oy2, baseR * 0.04, ox2, oy2, baseR * 0.98);
    g2.addColorStop(0, rgb01ToCss(cC, 0.92));
    g2.addColorStop(0.5, rgb01ToCss(cB, 0.62));
    g2.addColorStop(1, rgb01ToCss(cB, 0));
    ctx.fillStyle = g2;
    ctx.fillRect(cx - baseR, cy - baseR, baseR * 2, baseR * 2);

    // Third iridescent shimmer pocket
    var ox3 = cx + Math.cos(-phase * 0.8 + 4.1) * baseR * 0.36;
    var oy3 = cy + Math.sin(phase * 1.2 + 3.4) * baseR * 0.36;
    var g3 = ctx.createRadialGradient(ox3, oy3, 0, ox3, oy3, baseR * 0.78);
    g3.addColorStop(0, rgb01ToCss(lerpRgb01(cB, [1, 0.97, 0.95], 0.45), 0.72 + eng * 0.2));
    g3.addColorStop(1, rgb01ToCss(cB, 0));
    ctx.fillStyle = g3;
    ctx.fillRect(cx - baseR, cy - baseR, baseR * 2, baseR * 2);

    // Crisp studio glass softbox specular crescent (top-left)
    var gSpec = ctx.createRadialGradient(
      cx - baseR * 0.34, cy - baseR * 0.36, baseR * 0.02,
      cx - baseR * 0.26, cy - baseR * 0.28, baseR * 0.64
    );
    gSpec.addColorStop(0, 'rgba(255, 253, 250, 0.78)');
    gSpec.addColorStop(0.45, 'rgba(255, 253, 250, 0.16)');
    gSpec.addColorStop(1, 'rgba(255, 253, 250, 0)');
    ctx.fillStyle = gSpec;
    ctx.fillRect(cx - baseR, cy - baseR, baseR * 2, baseR * 2);

    // Delicate inner Fresnel glass rim
    ctx.strokeStyle = 'rgba(255, 252, 248, 0.34)';
    ctx.lineWidth = Math.max(1.0, baseR * 0.045);
    ctx.beginPath();
    ctx.arc(cx, cy, baseR - ctx.lineWidth * 0.5, 0, Math.PI * 2);
    ctx.stroke();

    ctx.restore();
    ctx.restore();
  }

  // =========================================================================
  // Helper 3: Crisp 5-Bar Micro-Spectrum (High-DPI 2D)
  // =========================================================================
  function renderMiniBars(canvasEl, metrics, atmosphereT) {
    if (!canvasEl) return;
    var ctx = canvasEl.getContext('2d');
    if (!ctx) return;

    var sz = ensureCanvas2DSize(canvasEl);
    var w = sz.w;
    var h = sz.h;
    var dpr = sz.dpr;

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    var m = metrics || getLiveMetrics();
    var atm = clamp(typeof atmosphereT === 'number' ? atmosphereT : stageState.atmosphere, 0, 1);
    var vals = [
      clamp((m.subBass || 0.12) * 1.05, 0.12, 1),
      clamp((m.bass    || 0.16) * 1.08, 0.14, 1),
      clamp((m.mid     || 0.20) * 1.15, 0.16, 1),
      clamp((m.vocal   || 0.18) * 1.18, 0.14, 1),
      clamp((m.treble  || 0.14) * 1.12, 0.12, 1)
    ];

    var count = 5;
    var gap = Math.max(1.5, w * 0.08);
    var barW = Math.max(1.8, (w - gap * (count - 1) - 2) / count);
    var totalW = count * barW + (count - 1) * gap;
    var startX = (w - totalW) * 0.5;
    var baseCol = lerpRgb01(COL_INK, COL_CHALK, atm);

    for (var i = 0; i < count; i++) {
      var v = vals[i];
      var bh = clamp(v * (h - 2), 2.5, h - 2);
      var bx = startX + i * (barW + gap);
      var by = (h - bh) * 0.5;

      var peakBlend = v > 0.66 ? clamp((v - 0.66) * 2.2, 0, 0.78) : 0;
      var accent = i < 2 ? COL_VIOLET : COL_EMBER;
      var col = lerpRgb01(baseCol, accent, peakBlend);

      ctx.fillStyle = rgb01ToCss(col, 0.92);
      roundedRectPath(ctx, bx, by, barW, bh, barW * 0.5);
      ctx.fill();
    }

    ctx.restore();
  }

  // =========================================================================
  // Public Global Export
  // =========================================================================
  var ZefluxVisuals = {
    mountStageCanvas: mountStageCanvas,
    setMode: setMode,
    setAtmosphere: setAtmosphere,
    setPalette: setPalette,
    setTrackContext: setTrackContext,
    setEcoMode: setEcoMode,
    getAmbientGlowColor: getAmbientGlowColor,
    renderWaveformScrubber: renderWaveformScrubber,
    renderMiniOrb: renderMiniOrb,
    renderMiniBars: renderMiniBars
  };

  global.ZefluxVisuals = ZefluxVisuals;
})(typeof window !== 'undefined' ? window : globalThis);
