/**
 * Zeflux — Real-Time Web Audio Synthesizer, 10-Band DSP/EQ, Ambient Mixer & FFT Engine
 * Exposes classic browser global: window.ZefluxAudio (no ES module syntax)
 */
(function (global) {
  'use strict';

  var EQ_FREQUENCIES = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

  var EQ_PRESETS = {
    flat:   [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    studio: [1.5, 1.0, 0.0, -0.5, 0.0, 0.5, 1.5, 2.0, 2.0, 1.5],
    warm:   [2.5, 3.0, 2.0, 1.0, 0.0, -0.5, -1.0, -1.5, -1.0, -1.5],
    bass:   [6.0, 5.5, 3.5, 1.5, 0.0, -0.5, 0.0, 1.0, 1.5, 1.0],
    vocal:  [-2.0, -1.5, -0.5, 1.0, 2.5, 3.5, 3.0, 2.0, 0.5, -0.5],
    cinema: [4.5, 3.5, 1.5, -1.0, -0.5, 1.0, 2.0, 2.5, 3.0, 2.0]
  };

  // Six curated musical composition profiles (MIDI notes)
  var COMPOSITIONS = [
    {
      name: 'berlin',
      defaultBpm: 114,
      swing: 0.03,
      chords: [
        [50, 57, 60, 64, 69], // Dm9
        [46, 53, 57, 60, 65], // Bbmaj7
        [43, 50, 53, 57, 62], // Gm9
        [45, 52, 57, 60, 64]  // Am7
      ],
      chordsB: [
        [53, 57, 60, 64, 67], // Fmaj9
        [48, 55, 60, 64, 67], // Cadd9
        [46, 53, 57, 62, 65], // Bbmaj9
        [45, 52, 55, 60, 64]  // A7sus4/m7
      ],
      bassRoots: [38, 34, 31, 33],
      bassRootsB: [41, 36, 34, 33],
      arpScale: [62, 64, 65, 69, 72, 74, 76, 81],
      kickPattern:  [1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0],
      snarePattern: [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1],
      hatPattern:   [0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 1, 0],
      arpPattern:   [1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1],
      padCutoff: 1150,
      reverbMix: 0.42,
      delayMix: 0.24,
      percLevel: 0.55
    },
    {
      name: 'nordic',
      defaultBpm: 94,
      swing: 0.02,
      chords: [
        [48, 55, 58, 62, 67], // Cm9
        [44, 51, 55, 58, 63], // Abmaj7
        [51, 55, 58, 62, 65], // Ebmaj9
        [46, 53, 58, 60, 65]  // Bbadd9
      ],
      chordsB: [
        [41, 48, 51, 55, 60], // Fm9
        [44, 51, 55, 60, 63], // Abmaj7
        [48, 55, 58, 62, 67], // Cm9
        [43, 50, 55, 58, 62]  // Gm7
      ],
      bassRoots: [36, 32, 39, 34],
      bassRootsB: [29, 32, 36, 31],
      arpScale: [60, 62, 63, 67, 70, 72, 74, 79],
      kickPattern:  [1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0],
      snarePattern: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],
      hatPattern:   [0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 0],
      arpPattern:   [1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 0],
      padCutoff: 1350,
      reverbMix: 0.54,
      delayMix: 0.30,
      percLevel: 0.36
    },
    {
      name: 'cinema',
      defaultBpm: 88,
      swing: 0.0,
      chords: [
        [45, 52, 55, 59, 64], // Am9
        [41, 48, 52, 57, 64], // Fmaj7#11 feel
        [48, 55, 59, 62, 64], // Cmaj9
        [43, 50, 55, 59, 62]  // G6/9
      ],
      chordsB: [
        [50, 57, 60, 64, 67], // Dm9
        [45, 52, 55, 59, 64], // Am9
        [41, 48, 52, 55, 60], // Fmaj9
        [40, 47, 52, 55, 62]  // Em7
      ],
      bassRoots: [33, 29, 36, 31],
      bassRootsB: [38, 33, 29, 28],
      arpScale: [57, 59, 60, 64, 67, 69, 71, 76],
      kickPattern:  [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0],
      snarePattern: [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
      hatPattern:   [0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0],
      arpPattern:   [1, 0, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
      padCutoff: 1450,
      reverbMix: 0.56,
      delayMix: 0.32,
      percLevel: 0.32
    },
    {
      name: 'indie',
      defaultBpm: 86,
      swing: 0.06,
      chords: [
        [52, 55, 59, 62, 66], // Em9
        [48, 52, 55, 59, 62], // Cmaj9
        [43, 47, 50, 54, 59], // Gmaj7
        [50, 54, 57, 62, 64]  // Dadd9
      ],
      chordsB: [
        [48, 52, 55, 59, 64], // Cmaj7
        [45, 52, 55, 59, 64], // Am9
        [47, 54, 57, 62, 66], // Bm7
        [50, 54, 57, 61, 64]  // Dmaj9
      ],
      bassRoots: [40, 36, 31, 38],
      bassRootsB: [36, 33, 35, 38],
      arpScale: [64, 66, 67, 71, 74, 76, 78, 79],
      kickPattern:  [1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0],
      snarePattern: [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],
      hatPattern:   [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1],
      arpPattern:   [1, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0],
      padCutoff: 1050,
      reverbMix: 0.45,
      delayMix: 0.22,
      percLevel: 0.48
    },
    {
      name: 'field',
      defaultBpm: 118,
      swing: 0.04,
      chords: [
        [53, 56, 60, 63, 67], // Fm9
        [49, 53, 56, 60, 65], // Dbmaj7
        [44, 51, 56, 60, 63], // Abmaj7
        [51, 55, 58, 63, 65]  // Ebadd9
      ],
      chordsB: [
        [46, 53, 56, 60, 65], // Bbm9
        [48, 55, 58, 63, 67], // Cm7
        [49, 53, 56, 60, 63], // Dbmaj9
        [51, 55, 58, 60, 65]  // Eb6/9
      ],
      bassRoots: [41, 37, 32, 39],
      bassRootsB: [34, 36, 37, 39],
      arpScale: [65, 67, 68, 72, 75, 77, 79, 80],
      kickPattern:  [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0],
      snarePattern: [0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0],
      hatPattern:   [0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 1, 1],
      arpPattern:   [1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1],
      padCutoff: 1280,
      reverbMix: 0.34,
      delayMix: 0.28,
      percLevel: 0.64
    },
    {
      name: 'tokyo',
      defaultBpm: 88,
      swing: 0.08,
      chords: [
        [43, 50, 53, 57, 62], // Gm9
        [51, 55, 58, 62, 65], // Ebmaj9
        [48, 55, 58, 62, 67], // Cm9
        [50, 55, 60, 62, 66]  // D9sus/maj
      ],
      chordsB: [
        [53, 57, 60, 62, 67], // F6/9
        [51, 55, 58, 62, 65], // Ebmaj9
        [48, 51, 55, 58, 62], // Cm9
        [50, 57, 60, 63, 67]  // Dm11
      ],
      bassRoots: [31, 39, 36, 38],
      bassRootsB: [41, 39, 36, 38],
      arpScale: [62, 65, 67, 69, 70, 74, 77, 79],
      kickPattern:  [1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0],
      snarePattern: [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],
      hatPattern:   [1, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1, 0, 1, 0, 1, 0],
      arpPattern:   [1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 1],
      padCutoff: 960,
      reverbMix: 0.44,
      delayMix: 0.25,
      percLevel: 0.58
    }
  ];

  function midiToFreq(m) {
    return 440 * Math.pow(2, (m - 69) / 12);
  }

  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }

  function hashString(str) {
    var h = 2166136261;
    var s = String(str || 'zeflux');
    for (var i = 0; i < s.length; i++) {
      h ^= s.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    return Math.abs(h);
  }

  function selectComposition(trackObj) {
    if (!trackObj) return COMPOSITIONS[0];
    var hay = [
      trackObj.mood || '',
      trackObj.title || '',
      trackObj.artist || '',
      trackObj.id || '',
      trackObj.key || ''
    ].join(' ').toLowerCase();

    if (/nils|frahm|berlin|spaces|piano|neo/.test(hay)) return COMPOSITIONS[0];
    if (/olafur|ólafur|arnalds|cercle|nordic|iceland|hafnar/.test(hay)) return COMPOSITIONS[1];
    if (/a24|essay|architect|cinema|film|light/.test(hay)) return COMPOSITIONS[2];
    if (/chiều|chieu|khói|khoi|viet|indie|acoustic|ballad|session/.test(hay)) return COMPOSITIONS[3];
    if (/teenage|field|minimal|modular|study|electronic|op-1/.test(hay)) return COMPOSITIONS[4];
    if (/tokyo|midnight|lofi|lo-fi|rain|sub-bass|sub/.test(hay)) return COMPOSITIONS[5];

    var idx = hashString(trackObj.id || trackObj.title || '0') % COMPOSITIONS.length;
    return COMPOSITIONS[idx];
  }

  function makeSoftClipCurve(amount) {
    var n = 2048;
    var curve = new Float32Array(n);
    var k = amount || 1.6;
    var norm = Math.tanh(k);
    for (var i = 0; i < n; i++) {
      var x = (i * 2) / (n - 1) - 1;
      curve[i] = Math.tanh(k * x) / norm;
    }
    return curve;
  }

  function createReverbImpulse(ctx, durationSec, decay) {
    var sr = ctx.sampleRate;
    var length = Math.floor(sr * durationSec);
    var impulse = ctx.createBuffer(2, length, sr);
    for (var ch = 0; ch < 2; ch++) {
      var data = impulse.getChannelData(ch);
      var lp = 0;
      for (var i = 0; i < length; i++) {
        var t = i / length;
        // Early reflection swell + smooth exponential tail
        var env = Math.pow(1 - t, decay) * Math.min(1, i / (sr * 0.018));
        var white = Math.random() * 2 - 1;
        // Progressive high-frequency air damping over tail
        var damp = 0.22 + 0.55 * (1 - t);
        lp += damp * (white - lp);
        data[i] = lp * env;
      }
    }
    return impulse;
  }

  function createNoiseBuffer(ctx, seconds) {
    var sr = ctx.sampleRate;
    var len = Math.floor(sr * seconds);
    var buf = ctx.createBuffer(1, len, sr);
    var d = buf.getChannelData(0);
    for (var i = 0; i < len; i++) d[i] = Math.random() * 2 - 1;
    return buf;
  }

  function createVinylBuffer(ctx) {
    var sr = ctx.sampleRate;
    var seconds = 5.0;
    var len = Math.floor(sr * seconds);
    var buf = ctx.createBuffer(2, len, sr);
    for (var ch = 0; ch < 2; ch++) {
      var data = buf.getChannelData(ch);
      var b0 = 0, b1 = 0, b2 = 0, lp = 0;
      for (var i = 0; i < len; i++) {
        var w = Math.random() * 2 - 1;
        // Warm pink floor hiss
        b0 = 0.997 * b0 + w * 0.029;
        b1 = 0.985 * b1 + w * 0.032;
        b2 = 0.950 * b2 + w * 0.048;
        var pink = (b0 + b1 + b2 + w * 0.015) * 0.14;
        // Subtle 33.3 RPM low rumble & dust hiss
        var spin = 0.85 + 0.15 * Math.sin((i / sr) * Math.PI * 2 * 0.555 + ch * 1.1);
        lp += 0.18 * (pink - lp);
        var sample = lp * spin;
        // Stochastic vinyl crackles and soft dust pops
        var r = Math.random();
        if (r < 0.00028) {
          var popAmp = (0.28 + Math.random() * 0.55) * (Math.random() < 0.5 ? 1 : -1);
          var decayLen = Math.floor(14 + Math.random() * 38);
          for (var j = 0; j < decayLen && i + j < len; j++) {
            data[i + j] += popAmp * Math.exp(-j / (decayLen * 0.28));
          }
        } else if (r < 0.0014) {
          sample += (Math.random() * 2 - 1) * 0.12;
        }
        data[i] += sample;
      }
      // Seamless loop crossfade
      var xf = Math.floor(sr * 0.08);
      for (var k = 0; k < xf; k++) {
        var t = k / xf;
        data[k] = data[k] * t + data[len - xf + k] * (1 - t);
      }
    }
    return buf;
  }

  function createRainBuffer(ctx) {
    var sr = ctx.sampleRate;
    var seconds = 6.0;
    var len = Math.floor(sr * seconds);
    var buf = ctx.createBuffer(2, len, sr);
    for (var ch = 0; ch < 2; ch++) {
      var data = buf.getChannelData(ch);
      var b0 = 0, b1 = 0, b2 = 0, b3 = 0;
      for (var i = 0; i < len; i++) {
        var w = Math.random() * 2 - 1;
        b0 = 0.99886 * b0 + w * 0.0555179;
        b1 = 0.99332 * b1 + w * 0.0750759;
        b2 = 0.96900 * b2 + w * 0.1538520;
        b3 = 0.86650 * b3 + w * 0.3104856;
        // Slow rain density swell
        var swell = 0.82 + 0.18 * Math.sin((i / sr) * Math.PI * 2 * (1 / seconds) + ch * 1.7);
        data[i] += (b0 + b1 + b2 + b3 + w * 0.18) * 0.075 * swell;
        // Soft resonant rain droplets
        if (Math.random() < 0.00055) {
          var dropFreq = 900 + Math.random() * 2600;
          var dropDur = Math.floor(sr * (0.008 + Math.random() * 0.018));
          var dropAmp = 0.06 + Math.random() * 0.12;
          for (var j = 0; j < dropDur && i + j < len; j++) {
            var dt = j / sr;
            var env = Math.exp(-dt * 190) * Math.sin(dt * dropFreq * Math.PI * 2);
            data[i + j] += env * dropAmp;
          }
        }
      }
      var xf = Math.floor(sr * 0.12);
      for (var k = 0; k < xf; k++) {
        var t = k / xf;
        data[k] = data[k] * t + data[len - xf + k] * (1 - t);
      }
    }
    return buf;
  }

  function createBrownBuffer(ctx) {
    var sr = ctx.sampleRate;
    var seconds = 6.0;
    var len = Math.floor(sr * seconds);
    var buf = ctx.createBuffer(2, len, sr);
    for (var ch = 0; ch < 2; ch++) {
      var data = buf.getChannelData(ch);
      var last = 0;
      for (var i = 0; i < len; i++) {
        var w = Math.random() * 2 - 1;
        last = (last + 0.024 * w) / 1.024;
        data[i] = last * 3.1;
      }
      var xf = Math.floor(sr * 0.15);
      for (var k = 0; k < xf; k++) {
        var t = k / xf;
        data[k] = data[k] * t + data[len - xf + k] * (1 - t);
      }
    }
    return buf;
  }

  function detectInitialSpeakerMute() {
    try {
      if (global.location && typeof global.location.search === 'string') {
        var params = new URLSearchParams(global.location.search);
        if (params.has('mute')) {
          var v = String(params.get('mute') || '').toLowerCase();
          return v !== '0' && v !== 'false';
        }
      }
    } catch (e) {}
    return false;
  }

  // =========================================================================
  // Engine Singleton State
  // =========================================================================
  var state = {
    initialized: false,
    isPlaying: false,
    sourceMode: 'synth', // 'synth' | 'file' | 'mic'
    micActive: false,
    speakerMuted: detectInitialSpeakerMute(),
    currentTime: 0,
    duration: 248,
    volume: 0.78,
    eqBands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    eqPreset: 'flat',
    loudnessNorm: true,
    crossfadeSec: 2,
    ambient: { vinyl: 0, rain: 0, brown: 0 },
    sleepTimerMins: 0,
    sleepTimerRemainingSec: 0,
    lufsEstimate: -14.2,
    track: {
      id: 'default-spaces',
      title: 'Spaces Live in Berlin',
      artist: 'Nils Frahm',
      bpm: 114,
      key: 'Dm',
      mood: 'neo-classical',
      duration: 248
    }
  };

  // Audio Graph Nodes
  var ctx = null;
  var synthDryGain = null;
  var reverbConvolver = null;
  var reverbSendGain = null;
  var delayLeft = null;
  var delayRight = null;
  var delayFeedback = null;
  var delayFilter = null;
  var delaySendGain = null;
  var musicBusGain = null;
  var softClipper = null;
  var eqFilters = [];
  var loudnessComp = null;
  var loudnessMakeup = null;
  var masterGain = null;
  var analyser = null;
  var speakerMuteGain = null;
  var noiseBuffer = null;

  // Ambient nodes
  var ambientNodes = {
    vinyl: { started: false, source: null, filter: null, gain: null },
    rain:  { started: false, source: null, filter: null, gain: null },
    brown: { started: false, source: null, filter: null, gain: null }
  };
  var ambientMasterGain = null;
  var ambientAnalyserTap = null;

  // File & Mic sources
  var decodedFileBuffer = null;
  var fileBufferSource = null;
  var fileStartCtxTime = 0;
  var fileStartOffset = 0;

  var micStream = null;
  var micSource = null;
  var micGain = null;
  var modeBeforeMic = 'synth';

  // Synth Scheduler State
  var currentComp = COMPOSITIONS[0];
  var schedulerTimer = null;
  var clockTimer = null;
  var nextStepTime = 0;
  var currentStep = 0;
  var lastTickPerf = 0;
  var activeSynthVoices = [];
  var synthKickImpulse = 0;

  // Listeners
  var stateListeners = [];
  var trackEndListeners = [];

  // Analysis buffers (zero per-frame allocations)
  var fftFreqData = null;
  var fftTimeData = null;
  var prevSpectrum = new Float32Array(64);
  var fluxHistory = new Float32Array(32);
  var fluxHistIdx = 0;
  var lastBeatPerf = 0;
  var lastMetricsPerf = 0;

  var metrics = {
    subBass: 0.09,
    bass: 0.08,
    lowMid: 0.07,
    mid: 0.07,
    vocal: 0.06,
    treble: 0.05,
    rms: 0.08,
    beatPulse: 0.0,
    flux: 0.0,
    centroid: 0.32,
    bands: new Float32Array(64),
    waveformTime: new Float32Array(128)
  };

  // Precomputed log-spaced bin edges for 64 perceptual Bark-like bands
  var bandEdges = null;
  function buildBandEdges(sampleRate, fftSize) {
    var binCount = fftSize / 2;
    var nyquist = sampleRate * 0.5;
    var minFreq = 22;
    var maxFreq = Math.min(18000, nyquist * 0.96);
    var edges = new Int32Array(65);
    for (var i = 0; i <= 64; i++) {
      var frac = i / 64;
      var freq = minFreq * Math.pow(maxFreq / minFreq, frac);
      var bin = Math.round((freq / nyquist) * binCount);
      edges[i] = clamp(bin, 1, binCount - 1);
    }
    for (var j = 1; j <= 64; j++) {
      if (edges[j] <= edges[j - 1]) edges[j] = Math.min(binCount - 1, edges[j - 1] + 1);
    }
    bandEdges = edges;
  }

  function emitState() {
    var snap = getState();
    for (var i = 0; i < stateListeners.length; i++) {
      try {
        stateListeners[i](snap);
      } catch (e) {
        console.warn('[ZefluxAudio] state listener error:', e);
      }
    }
  }

  function emitTrackEnd() {
    var trackSnap = Object.assign({}, state.track);
    for (var i = 0; i < trackEndListeners.length; i++) {
      try {
        trackEndListeners[i](trackSnap);
      } catch (e) {
        console.warn('[ZefluxAudio] trackEnd listener error:', e);
      }
    }
  }

  // =========================================================================
  // Graph Initialization
  // =========================================================================
  function init() {
    if (!ctx) {
      var AudioCtx = global.AudioContext || global.webkitAudioContext;
      if (!AudioCtx) {
        console.warn('[ZefluxAudio] Web Audio API unavailable');
        return false;
      }
      ctx = new AudioCtx();

      // Pre-create reusable noise buffer & reverb impulse
      noiseBuffer = createNoiseBuffer(ctx, 2.0);

      // Master Music Bus
      musicBusGain = ctx.createGain();
      musicBusGain.gain.value = 0.82;

      synthDryGain = ctx.createGain();
      synthDryGain.gain.value = 0.78;
      synthDryGain.connect(musicBusGain);

      // Stereo Algorithmic Hall Reverb Send
      reverbConvolver = ctx.createConvolver();
      reverbConvolver.buffer = createReverbImpulse(ctx, 2.5, 2.7);
      reverbSendGain = ctx.createGain();
      reverbSendGain.gain.value = currentComp.reverbMix;
      reverbConvolver.connect(reverbSendGain);
      reverbSendGain.connect(musicBusGain);

      // Warm Stereo Ping-Pong Delay Send
      delayLeft = ctx.createDelay(1.5);
      delayRight = ctx.createDelay(1.5);
      delayLeft.delayTime.value = 0.375;
      delayRight.delayTime.value = 0.5;
      delayFeedback = ctx.createGain();
      delayFeedback.gain.value = 0.34;
      delayFilter = ctx.createBiquadFilter();
      delayFilter.type = 'lowpass';
      delayFilter.frequency.value = 2200;
      delaySendGain = ctx.createGain();
      delaySendGain.gain.value = currentComp.delayMix;

      var merger = ctx.createChannelMerger(2);
      delayLeft.connect(delayFilter);
      delayFilter.connect(delayRight);
      delayRight.connect(delayFeedback);
      delayFeedback.connect(delayLeft);
      delayLeft.connect(merger, 0, 0);
      delayRight.connect(merger, 0, 1);
      merger.connect(delaySendGain);
      delaySendGain.connect(musicBusGain);

      // Gentle Analog Tape Soft-Clipper for headroom protection
      softClipper = ctx.createWaveShaper();
      softClipper.curve = makeSoftClipCurve(1.35);
      softClipper.oversample = '2x';
      musicBusGain.connect(softClipper);

      // 10-Band Parametric Biquad EQ
      eqFilters = [];
      var prevNode = softClipper;
      for (var i = 0; i < EQ_FREQUENCIES.length; i++) {
        var f = ctx.createBiquadFilter();
        if (i === 0) f.type = 'lowshelf';
        else if (i === EQ_FREQUENCIES.length - 1) f.type = 'highshelf';
        else {
          f.type = 'peaking';
          f.Q.value = 1.4;
        }
        f.frequency.value = EQ_FREQUENCIES[i];
        f.gain.value = state.eqBands[i];
        prevNode.connect(f);
        prevNode = f;
        eqFilters.push(f);
      }

      // Loudness Normalization Compressor + Makeup Gain
      loudnessComp = ctx.createDynamicsCompressor();
      loudnessMakeup = ctx.createGain();
      prevNode.connect(loudnessComp);
      loudnessComp.connect(loudnessMakeup);
      applyLoudnessParams(false);

      // Master Gain (volume + sleep timer fade)
      masterGain = ctx.createGain();
      masterGain.gain.value = computeEffectiveMasterGain();
      loudnessMakeup.connect(masterGain);

      // Dedicated final speaker output gate AFTER AnalyserNode (supports silent ?mute=1 testing with 100% live FFT)
      speakerMuteGain = ctx.createGain();
      speakerMuteGain.gain.value = state.speakerMuted ? 0.0 : 1.0;
      speakerMuteGain.connect(ctx.destination);

      // Real-Time AnalyserNode AFTER EQ + Loudness + Master Gain, BEFORE speakerMuteGain
      analyser = ctx.createAnalyser();
      analyser.fftSize = 2048;
      analyser.smoothingTimeConstant = 0.62;
      analyser.minDecibels = -92;
      analyser.maxDecibels = -12;
      masterGain.connect(analyser);
      analyser.connect(speakerMuteGain);

      fftFreqData = new Uint8Array(analyser.frequencyBinCount);
      fftTimeData = new Uint8Array(analyser.fftSize);
      buildBandEdges(ctx.sampleRate, analyser.fftSize);

      // Ambient Soundscape Master Bus (audible even when music is paused, also gated by speakerMuteGain)
      ambientMasterGain = ctx.createGain();
      ambientMasterGain.gain.value = 0.58;
      ambientMasterGain.connect(speakerMuteGain);
      // Subtle tap into analyser so visuals gently shimmer to rain/vinyl when paused
      ambientAnalyserTap = ctx.createGain();
      ambientAnalyserTap.gain.value = 0.28;
      ambientMasterGain.connect(ambientAnalyserTap);
      ambientAnalyserTap.connect(analyser);

      // Apply any ambient levels configured prior to init()
      ['vinyl', 'rain', 'brown'].forEach(function (type) {
        if (state.ambient[type] > 0.001) {
          ensureAmbientSource(type);
          updateAmbientGain(type, state.ambient[type]);
        }
      });

      state.initialized = true;
      startClockLoop();
      emitState();
    }

    if (ctx && ctx.state === 'suspended') {
      try {
        var res = ctx.resume();
        if (res && typeof res.catch === 'function') res.catch(function () {});
      } catch (e) {}
    }
    return true;
  }

  function getSleepFadeMultiplier() {
    if (!state.sleepTimerMins || state.sleepTimerRemainingSec <= 0) return 1.0;
    var fadeWindow = Math.min(30, state.sleepTimerMins * 60 * 0.25);
    if (state.sleepTimerRemainingSec >= fadeWindow) return 1.0;
    var x = clamp(state.sleepTimerRemainingSec / Math.max(1, fadeWindow), 0, 1);
    return 0.5 - 0.5 * Math.cos(x * Math.PI);
  }

  function computeEffectiveMasterGain() {
    var v = clamp(state.volume, 0, 1);
    var tapered = v <= 0.001 ? 0 : Math.pow(v, 1.55);
    return tapered * getSleepFadeMultiplier();
  }

  function updateMasterGainSmooth() {
    if (!ctx || !masterGain) return;
    var now = ctx.currentTime;
    var target = computeEffectiveMasterGain();
    masterGain.gain.setTargetAtTime(target, now, 0.025);
    if (ambientMasterGain) {
      ambientMasterGain.gain.setTargetAtTime(0.58 * getSleepFadeMultiplier(), now, 0.04);
    }
  }

  function applyLoudnessParams(smooth) {
    if (!ctx || !loudnessComp || !loudnessMakeup) return;
    var now = ctx.currentTime;
    var tc = smooth ? 0.05 : 0.001;
    if (state.loudnessNorm) {
      loudnessComp.threshold.setTargetAtTime(-18, now, tc);
      loudnessComp.knee.setTargetAtTime(14, now, tc);
      loudnessComp.ratio.setTargetAtTime(4.0, now, tc);
      loudnessComp.attack.setTargetAtTime(0.008, now, tc);
      loudnessComp.release.setTargetAtTime(0.18, now, tc);
      loudnessMakeup.gain.setTargetAtTime(1.24, now, tc);
    } else {
      loudnessComp.threshold.setTargetAtTime(0, now, tc);
      loudnessComp.knee.setTargetAtTime(0, now, tc);
      loudnessComp.ratio.setTargetAtTime(1.0, now, tc);
      loudnessMakeup.gain.setTargetAtTime(1.0, now, tc);
    }
  }

  // =========================================================================
  // Procedural Ambient Soundscape Mixer
  // =========================================================================
  function ensureAmbientSource(type) {
    if (!ctx || !ambientNodes[type] || ambientNodes[type].started) return;
    var slot = ambientNodes[type];
    var src = ctx.createBufferSource();
    src.loop = true;

    var filter = ctx.createBiquadFilter();
    if (type === 'vinyl') {
      src.buffer = createVinylBuffer(ctx);
      filter.type = 'bandpass';
      filter.frequency.value = 1850;
      filter.Q.value = 0.52;
    } else if (type === 'rain') {
      src.buffer = createRainBuffer(ctx);
      filter.type = 'lowpass';
      filter.frequency.value = 3400;
      filter.Q.value = 0.65;
    } else {
      src.buffer = createBrownBuffer(ctx);
      filter.type = 'lowpass';
      filter.frequency.value = 240;
      filter.Q.value = 0.7;
    }

    var gain = ctx.createGain();
    gain.gain.value = 0.0;

    src.connect(filter);
    filter.connect(gain);
    gain.connect(ambientMasterGain);
    src.start(0);

    slot.source = src;
    slot.filter = filter;
    slot.gain = gain;
    slot.started = true;
  }

  function updateAmbientGain(type, level) {
    if (!ctx || !ambientNodes[type] || !ambientNodes[type].gain) return;
    var lv = clamp(level, 0, 1);
    var scale = type === 'vinyl' ? 0.42 : type === 'rain' ? 0.55 : 0.48;
    var target = lv <= 0.001 ? 0 : Math.pow(lv, 1.35) * scale;
    ambientNodes[type].gain.gain.setTargetAtTime(target, ctx.currentTime, 0.06);
  }

  // =========================================================================
  // Procedural Cinematic Multi-Track Synthesizer
  // =========================================================================
  function trackVoice(stopFn) {
    activeSynthVoices.push(stopFn);
    if (activeSynthVoices.length > 48) activeSynthVoices.shift();
  }

  function releaseAllSynthVoices() {
    var list = activeSynthVoices.slice();
    activeSynthVoices.length = 0;
    for (var i = 0; i < list.length; i++) {
      try { list[i](); } catch (e) {}
    }
  }

  function getEffectiveBpm() {
    var bpm = (state.track && Number(state.track.bpm)) || currentComp.defaultBpm || 100;
    return clamp(bpm, 60, 152);
  }

  function updateDelayTiming() {
    if (!ctx || !delayLeft || !delayRight) return;
    var beatSec = 60 / getEffectiveBpm();
    delayLeft.delayTime.setTargetAtTime(clamp(beatSec * 0.75, 0.12, 1.1), ctx.currentTime, 0.08);
    delayRight.delayTime.setTargetAtTime(clamp(beatSec * 1.0, 0.16, 1.3), ctx.currentTime, 0.08);
    if (reverbSendGain) reverbSendGain.gain.setTargetAtTime(currentComp.reverbMix, ctx.currentTime, 0.1);
    if (delaySendGain) delaySendGain.gain.setTargetAtTime(currentComp.delayMix, ctx.currentTime, 0.1);
  }

  // Voice 1: Warm Felt Piano / Fender Rhodes Chord
  function playRhodesChord(time, midiNotes, durationSec, velocity) {
    if (!ctx || !synthDryGain) return;
    var vel = velocity || 0.22;
    for (var i = 0; i < midiNotes.length; i++) {
      var freq = midiToFreq(midiNotes[i]);
      var noteTime = time + i * 0.014; // gentle natural strum

      var osc1 = ctx.createOscillator();
      var osc2 = ctx.createOscillator();
      var tine = ctx.createOscillator();
      osc1.type = 'sine';
      osc2.type = 'triangle';
      tine.type = 'sine';

      osc1.frequency.setValueAtTime(freq, noteTime);
      osc2.frequency.setValueAtTime(freq * 1.0018, noteTime);
      tine.frequency.setValueAtTime(freq * 3.0, noteTime);

      var filter = ctx.createBiquadFilter();
      filter.type = 'lowpass';
      filter.frequency.setValueAtTime(Math.min(3600, freq * 5.2), noteTime);
      filter.frequency.exponentialRampToValueAtTime(Math.max(420, freq * 1.8), noteTime + durationSec * 0.85);
      filter.Q.value = 0.7;

      var gain = ctx.createGain();
      var noteAmp = (vel / Math.sqrt(midiNotes.length)) * (i === 0 ? 1.05 : 0.88);
      gain.gain.setValueAtTime(0.0001, noteTime);
      gain.gain.linearRampToValueAtTime(noteAmp, noteTime + 0.018);
      gain.gain.exponentialRampToValueAtTime(noteAmp * 0.42, noteTime + durationSec * 0.45);
      gain.gain.exponentialRampToValueAtTime(0.0001, noteTime + durationSec + 0.35);

      var tineGain = ctx.createGain();
      tineGain.gain.setValueAtTime(0.0001, noteTime);
      tineGain.gain.linearRampToValueAtTime(noteAmp * 0.16, noteTime + 0.006);
      tineGain.gain.exponentialRampToValueAtTime(0.0001, noteTime + 0.14);

      var panner = ctx.createStereoPanner ? ctx.createStereoPanner() : null;
      if (panner) {
        panner.pan.setValueAtTime(clamp((i - 2) * 0.18, -0.55, 0.55), noteTime);
      }

      osc1.connect(filter);
      osc2.connect(filter);
      tine.connect(tineGain);
      tineGain.connect(filter);
      filter.connect(gain);

      var outNode = gain;
      if (panner) {
        gain.connect(panner);
        outNode = panner;
      }
      outNode.connect(synthDryGain);
      outNode.connect(reverbConvolver);

      var stopAt = noteTime + durationSec + 0.4;
      osc1.start(noteTime);
      osc2.start(noteTime);
      tine.start(noteTime);
      osc1.stop(stopAt);
      osc2.stop(stopAt);
      tine.stop(noteTime + 0.18);

      (function (g, o1, o2) {
        trackVoice(function () {
          var t = ctx.currentTime;
          g.gain.cancelScheduledValues(t);
          g.gain.setTargetAtTime(0.0001, t, 0.03);
          try { o1.stop(t + 0.12); o2.stop(t + 0.12); } catch (e) {}
        });
      })(gain, osc1, osc2);
    }
  }

  // Voice 2: Lush Breathing Analog Pad
  function playAnalogPad(time, midiNotes, durationSec) {
    if (!ctx || !synthDryGain) return;
    var filter = ctx.createBiquadFilter();
    filter.type = 'lowpass';
    var baseCut = currentComp.padCutoff || 1100;
    filter.frequency.setValueAtTime(baseCut * 0.42, time);
    filter.frequency.exponentialRampToValueAtTime(baseCut * 1.15, time + durationSec * 0.55);
    filter.frequency.exponentialRampToValueAtTime(baseCut * 0.48, time + durationSec + 0.8);
    filter.Q.value = 1.4;

    var env = ctx.createGain();
    env.gain.setValueAtTime(0.0001, time);
    env.gain.linearRampToValueAtTime(0.16, time + Math.min(0.95, durationSec * 0.32));
    env.gain.setValueAtTime(0.15, time + durationSec * 0.72);
    env.gain.exponentialRampToValueAtTime(0.0001, time + durationSec + 0.9);

    filter.connect(env);
    env.connect(synthDryGain);
    env.connect(reverbConvolver);

    var oscs = [];
    // Use 3 core voicing notes to keep CPU super light and lush
    var pick = [midiNotes[0], midiNotes[2] || midiNotes[1], midiNotes[midiNotes.length - 1]];
    for (var i = 0; i < pick.length; i++) {
      var f = midiToFreq(pick[i]);
      for (var d = -1; d <= 1; d += 2) {
        var osc = ctx.createOscillator();
        osc.type = d < 0 ? 'sawtooth' : 'triangle';
        osc.frequency.setValueAtTime(f * (1 + d * 0.0038), time);
        var g = ctx.createGain();
        g.gain.value = d < 0 ? 0.22 : 0.34;
        osc.connect(g);
        g.connect(filter);
        osc.start(time);
        osc.stop(time + durationSec + 1.0);
        oscs.push(osc);
      }
    }

    trackVoice(function () {
      var t = ctx.currentTime;
      env.gain.cancelScheduledValues(t);
      env.gain.setTargetAtTime(0.0001, t, 0.05);
      for (var k = 0; k < oscs.length; k++) {
        try { oscs[k].stop(t + 0.18); } catch (e) {}
      }
    });
  }

  // Voice 3: Deep Warm Sub-Bass Pulse
  function playSubBass(time, midiNote, durationSec, punch) {
    if (!ctx || !synthDryGain) return;
    var freq = midiToFreq(midiNote);
    var oscSub = ctx.createOscillator();
    var oscWarm = ctx.createOscillator();
    oscSub.type = 'sine';
    oscWarm.type = 'triangle';
    oscSub.frequency.setValueAtTime(freq, time);
    oscWarm.frequency.setValueAtTime(freq * 2.0, time);

    var lp = ctx.createBiquadFilter();
    lp.type = 'lowpass';
    lp.frequency.setValueAtTime(220 + (punch ? 110 : 0), time);
    lp.frequency.exponentialRampToValueAtTime(130, time + durationSec);

    var subG = ctx.createGain();
    subG.gain.value = 0.85;
    var warmG = ctx.createGain();
    warmG.gain.value = 0.16;

    var env = ctx.createGain();
    env.gain.setValueAtTime(0.0001, time);
    env.gain.linearRampToValueAtTime(0.38, time + 0.015);
    env.gain.exponentialRampToValueAtTime(0.24, time + durationSec * 0.5);
    env.gain.exponentialRampToValueAtTime(0.0001, time + durationSec + 0.08);

    oscSub.connect(subG);
    oscWarm.connect(warmG);
    subG.connect(lp);
    warmG.connect(lp);
    lp.connect(env);
    env.connect(synthDryGain);

    oscSub.start(time);
    oscWarm.start(time);
    oscSub.stop(time + durationSec + 0.12);
    oscWarm.stop(time + durationSec + 0.12);

    trackVoice(function () {
      var t = ctx.currentTime;
      env.gain.cancelScheduledValues(t);
      env.gain.setTargetAtTime(0.0001, t, 0.025);
      try { oscSub.stop(t + 0.1); oscWarm.stop(t + 0.1); } catch (e) {}
    });
  }

  // Voice 4: Delicate Stereo Pluck / Bell Arpeggio
  function playArpPluck(time, midiNote, velocity, pan) {
    if (!ctx || !synthDryGain) return;
    var freq = midiToFreq(midiNote);
    var osc = ctx.createOscillator();
    var harm = ctx.createOscillator();
    osc.type = 'triangle';
    harm.type = 'sine';
    osc.frequency.setValueAtTime(freq, time);
    harm.frequency.setValueAtTime(freq * 2.0, time);

    var filter = ctx.createBiquadFilter();
    filter.type = 'lowpass';
    filter.frequency.setValueAtTime(Math.min(5800, freq * 6.0), time);
    filter.frequency.exponentialRampToValueAtTime(Math.max(600, freq * 1.4), time + 0.42);
    filter.Q.value = 1.6;

    var env = ctx.createGain();
    var amp = (velocity || 0.14);
    env.gain.setValueAtTime(0.0001, time);
    env.gain.linearRampToValueAtTime(amp, time + 0.005);
    env.gain.exponentialRampToValueAtTime(0.0001, time + 0.55);

    var hGain = ctx.createGain();
    hGain.gain.value = 0.25;

    osc.connect(filter);
    harm.connect(hGain);
    hGain.connect(filter);
    filter.connect(env);

    var out = env;
    if (ctx.createStereoPanner) {
      var p = ctx.createStereoPanner();
      p.pan.setValueAtTime(clamp(pan || 0, -0.75, 0.75), time);
      env.connect(p);
      out = p;
    }
    out.connect(synthDryGain);
    out.connect(delayLeft);
    out.connect(reverbConvolver);

    osc.start(time);
    harm.start(time);
    osc.stop(time + 0.62);
    harm.stop(time + 0.42);
  }

  // Voice 5: Soft Acoustic/Electronic Percussion
  function playKick(time, level) {
    if (!ctx || !synthDryGain) return;
    var osc = ctx.createOscillator();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(132, time);
    osc.frequency.exponentialRampToValueAtTime(43, time + 0.072);
    osc.frequency.exponentialRampToValueAtTime(34, time + 0.26);

    var env = ctx.createGain();
    var amp = 0.56 * (level || 0.6);
    env.gain.setValueAtTime(0.0001, time);
    env.gain.linearRampToValueAtTime(amp, time + 0.004);
    env.gain.exponentialRampToValueAtTime(0.0001, time + 0.30);

    osc.connect(env);
    env.connect(synthDryGain);
    osc.start(time);
    osc.stop(time + 0.34);

    // Subtle soft beater transient
    if (noiseBuffer) {
      var click = ctx.createBufferSource();
      click.buffer = noiseBuffer;
      var bp = ctx.createBiquadFilter();
      bp.type = 'bandpass';
      bp.frequency.value = 1400;
      bp.Q.value = 1.2;
      var cg = ctx.createGain();
      cg.gain.setValueAtTime(amp * 0.16, time);
      cg.gain.exponentialRampToValueAtTime(0.0001, time + 0.016);
      click.connect(bp);
      bp.connect(cg);
      cg.connect(synthDryGain);
      click.start(time, Math.random(), 0.025);
    }

    // Mark kick schedule for subtle low-latency onset assist
    var delayMs = Math.max(0, (time - ctx.currentTime) * 1000);
    setTimeout(function () {
      if (state.isPlaying && state.sourceMode === 'synth') {
        synthKickImpulse = Math.max(synthKickImpulse, 0.85);
      }
    }, delayMs);
  }

  function playSoftRim(time, level) {
    if (!ctx || !synthDryGain || !noiseBuffer) return;
    var amp = 0.22 * (level || 0.5);
    // Warm brushed noise body
    var n = ctx.createBufferSource();
    n.buffer = noiseBuffer;
    var bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.value = 1950;
    bp.Q.value = 1.1;
    var ng = ctx.createGain();
    ng.gain.setValueAtTime(0.0001, time);
    ng.gain.linearRampToValueAtTime(amp, time + 0.003);
    ng.gain.exponentialRampToValueAtTime(0.0001, time + 0.11);
    n.connect(bp);
    bp.connect(ng);
    ng.connect(synthDryGain);
    ng.connect(reverbConvolver);
    n.start(time, Math.random(), 0.14);

    // Subtle wooden knock
    var body = ctx.createOscillator();
    body.type = 'triangle';
    body.frequency.setValueAtTime(220, time);
    body.frequency.exponentialRampToValueAtTime(145, time + 0.045);
    var bg = ctx.createGain();
    bg.gain.setValueAtTime(amp * 0.55, time);
    bg.gain.exponentialRampToValueAtTime(0.0001, time + 0.055);
    body.connect(bg);
    bg.connect(synthDryGain);
    body.start(time);
    body.stop(time + 0.07);
  }

  function playShakerHat(time, level, accented) {
    if (!ctx || !synthDryGain || !noiseBuffer) return;
    var n = ctx.createBufferSource();
    n.buffer = noiseBuffer;
    var hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.value = accented ? 6800 : 8200;
    var g = ctx.createGain();
    var amp = (accented ? 0.11 : 0.055) * (level || 0.5);
    g.gain.setValueAtTime(0.0001, time);
    g.gain.linearRampToValueAtTime(amp, time + 0.003);
    g.gain.exponentialRampToValueAtTime(0.0001, time + (accented ? 0.075 : 0.04));

    var out = g;
    if (ctx.createStereoPanner) {
      var p = ctx.createStereoPanner();
      p.pan.setValueAtTime((Math.random() - 0.5) * 0.45, time);
      g.connect(p);
      out = p;
    }
    n.connect(hp);
    hp.connect(g);
    out.connect(synthDryGain);
    n.start(time, Math.random(), 0.09);
  }

  function scheduleSynthStep(stepIdx, time) {
    var comp = currentComp;
    var stepInBar = stepIdx % 16;
    var barIdx = Math.floor(stepIdx / 16);
    var chordIdx = barIdx % 4;
    var isSectionB = Math.floor(barIdx / 4) % 2 === 1;

    var chords = isSectionB ? comp.chordsB : comp.chords;
    var bassRoots = isSectionB ? comp.bassRootsB : comp.bassRoots;
    var chord = chords[chordIdx];
    var bassRoot = bassRoots[chordIdx];

    var bpm = getEffectiveBpm();
    var stepSec = 60 / bpm / 4; // 16th note duration
    var barSec = stepSec * 16;

    // Apply subtle groove swing on off-16ths
    var swungTime = time + (stepInBar % 2 === 1 ? stepSec * comp.swing : 0);

    // Bar downbeat: lush pad + Rhodes chord + deep sub-bass
    if (stepInBar === 0) {
      playAnalogPad(swungTime, chord, barSec * 0.96);
      playRhodesChord(swungTime, chord, barSec * 0.62, 0.23);
      playSubBass(swungTime, bassRoot, stepSec * 7.5, true);
    }

    // Mid-bar Rhodes re-voicing & walking bass pulse
    if (stepInBar === 8) {
      playSubBass(swungTime, bassRoot + (chordIdx === 3 ? -2 : 0), stepSec * 6.5, false);
    }
    if (stepInBar === 10 && (barIdx % 2 === 1)) {
      // Tasteful syncopated upper chord voicing
      playRhodesChord(swungTime, chord.slice(1), stepSec * 5.2, 0.15);
    }
    if (stepInBar === 14) {
      playSubBass(swungTime, bassRoot + 7, stepSec * 2.0, false);
    }

    // Delicate stereo arpeggio / vocal-range motif
    if (comp.arpPattern[stepInBar]) {
      var scale = comp.arpScale;
      var melodicIdx = (stepIdx * 3 + barIdx * 2 + (isSectionB ? 4 : 0)) % scale.length;
      var arpNote = scale[melodicIdx];
      // Occasional octave shimmer in Section B
      if (isSectionB && stepInBar === 12) arpNote += 12;
      var pan = Math.sin(stepIdx * 0.72) * 0.58;
      var vel = stepInBar % 4 === 0 ? 0.135 : 0.088;
      playArpPluck(swungTime, arpNote, vel, pan);
    }

    // Soft rhythmic percussion (breathes in after bar 0 or gently immediately)
    var pLevel = comp.percLevel * (barIdx === 0 && stepInBar < 8 ? 0.65 : 1.0);
    if (comp.kickPattern[stepInBar]) {
      playKick(swungTime, pLevel);
    }
    if (comp.snarePattern[stepInBar]) {
      playSoftRim(swungTime, pLevel * 0.9);
    }
    if (comp.hatPattern[stepInBar]) {
      playShakerHat(swungTime, pLevel, stepInBar % 4 === 2);
    }
  }

  function startSynthScheduler() {
    stopSynthScheduler();
    if (!ctx) return;
    var bpm = getEffectiveBpm();
    var stepSec = 60 / bpm / 4;
    currentStep = Math.floor(state.currentTime / stepSec);
    nextStepTime = ctx.currentTime + 0.03;

    schedulerTimer = setInterval(function () {
      if (!state.isPlaying || state.sourceMode !== 'synth' || !ctx) return;
      if (ctx.state !== 'running') return;
      var sSec = 60 / getEffectiveBpm() / 4;
      // Guard if tab was backgrounded
      if (nextStepTime < ctx.currentTime - 0.35) {
        nextStepTime = ctx.currentTime + 0.03;
      }
      while (nextStepTime < ctx.currentTime + 0.14) {
        scheduleSynthStep(currentStep, nextStepTime);
        nextStepTime += sSec;
        currentStep++;
      }
    }, 28);
  }

  function stopSynthScheduler() {
    if (schedulerTimer) {
      clearInterval(schedulerTimer);
      schedulerTimer = null;
    }
    releaseAllSynthVoices();
  }

  // =========================================================================
  // Local File Buffer Playback
  // =========================================================================
  function startFilePlayback(offsetSec) {
    stopFilePlayback();
    if (!ctx || !decodedFileBuffer) return;
    var safeOffset = clamp(offsetSec || 0, 0, Math.max(0, decodedFileBuffer.duration - 0.02));
    var src = ctx.createBufferSource();
    src.buffer = decodedFileBuffer;
    src.connect(musicBusGain);
    src.start(0, safeOffset);
    fileBufferSource = src;
    fileStartCtxTime = ctx.currentTime;
    fileStartOffset = safeOffset;
  }

  function stopFilePlayback() {
    if (fileBufferSource) {
      try { fileBufferSource.stop(); } catch (e) {}
      try { fileBufferSource.disconnect(); } catch (e) {}
      fileBufferSource = null;
    }
  }

  // =========================================================================
  // Playback Clock, Crossfade & Sleep Timer Tick
  // =========================================================================
  function startClockLoop() {
    if (clockTimer) return;
    lastTickPerf = performance.now();
    clockTimer = setInterval(function () {
      var nowPerf = performance.now();
      var dt = clamp((nowPerf - lastTickPerf) / 1000, 0, 0.25);
      lastTickPerf = nowPerf;

      // Sleep timer countdown
      if (state.sleepTimerMins > 0 && state.sleepTimerRemainingSec > 0) {
        state.sleepTimerRemainingSec = Math.max(0, state.sleepTimerRemainingSec - dt);
        updateMasterGainSmooth();
        if (state.sleepTimerRemainingSec <= 0) {
          state.sleepTimerMins = 0;
          pause();
          updateMasterGainSmooth();
          emitState();
        }
      }

      if (!state.isPlaying || state.micActive) return;

      if (state.sourceMode === 'file' && ctx && fileBufferSource && ctx.state === 'running') {
        state.currentTime = fileStartOffset + (ctx.currentTime - fileStartCtxTime);
      } else {
        state.currentTime += dt;
      }

      // Crossfade envelope near end of track
      if (ctx && musicBusGain && state.crossfadeSec > 0 && state.duration > state.crossfadeSec + 2) {
        var remain = state.duration - state.currentTime;
        if (remain < state.crossfadeSec && remain > 0) {
          var xf = clamp(remain / state.crossfadeSec, 0, 1);
          musicBusGain.gain.setTargetAtTime(0.82 * xf, ctx.currentTime, 0.05);
        }
      }

      if (state.currentTime >= state.duration) {
        state.currentTime = state.duration;
        pause();
        emitTrackEnd();
      }
    }, 100);
  }

  // =========================================================================
  // Peak Waveform Extractor (140 Normalized Bars for Local Audio Files)
  // =========================================================================
  function computeWaveformPeaks(audioBuffer, barCount) {
    var count = barCount || 140;
    var ch0 = audioBuffer.getChannelData(0);
    var ch1 = audioBuffer.numberOfChannels > 1 ? audioBuffer.getChannelData(1) : null;
    var totalSamples = ch0.length;
    var blockSize = Math.max(1, Math.floor(totalSamples / count));
    var raw = new Float32Array(count);
    var maxVal = 0.0001;

    for (var i = 0; i < count; i++) {
      var start = i * blockSize;
      var end = Math.min(totalSamples, start + blockSize);
      var stride = Math.max(1, Math.floor((end - start) / 256));
      var sumSq = 0;
      var peak = 0;
      var n = 0;
      for (var s = start; s < end; s += stride) {
        var v = ch1 ? (ch0[s] + ch1[s]) * 0.5 : ch0[s];
        var av = Math.abs(v);
        if (av > peak) peak = av;
        sumSq += v * v;
        n++;
      }
      var rms = Math.sqrt(sumSq / Math.max(1, n));
      var hybrid = rms * 0.62 + peak * 0.38;
      raw[i] = hybrid;
      if (hybrid > maxVal) maxVal = hybrid;
    }

    var peaks = new Array(count);
    for (var k = 0; k < count; k++) {
      var norm = raw[k] / maxVal;
      peaks[k] = Number(clamp(0.08 + Math.pow(norm, 0.78) * 0.92, 0.08, 1.0).toFixed(3));
    }
    return peaks;
  }

  // =========================================================================
  // Real-Time Acoustic Analysis & Spectral-Flux Beat Detection
  // =========================================================================
  function updateIdleMetrics(nowSec, dt) {
    var decay = Math.exp(-dt * 4.2);
    var targetSub = 0.085 + 0.032 * Math.sin(nowSec * 0.72) + 0.015 * Math.cos(nowSec * 1.18);
    var targetBass = 0.08 + 0.028 * Math.sin(nowSec * 0.64 + 0.9);
    var targetLowMid = 0.07 + 0.025 * Math.sin(nowSec * 0.85 + 1.7);
    var targetMid = 0.075 + 0.026 * Math.cos(nowSec * 0.58 + 0.4);
    var targetVocal = 0.065 + 0.024 * Math.sin(nowSec * 0.92 + 2.3);
    var targetTreble = 0.055 + 0.02 * Math.cos(nowSec * 1.12 + 1.1);
    var targetRms = 0.08 + 0.022 * Math.sin(nowSec * 0.68);

    var s = 1 - Math.exp(-dt * 5.0);
    metrics.subBass += (targetSub - metrics.subBass) * s;
    metrics.bass += (targetBass - metrics.bass) * s;
    metrics.lowMid += (targetLowMid - metrics.lowMid) * s;
    metrics.mid += (targetMid - metrics.mid) * s;
    metrics.vocal += (targetVocal - metrics.vocal) * s;
    metrics.treble += (targetTreble - metrics.treble) * s;
    metrics.rms += (targetRms - metrics.rms) * s;
    metrics.beatPulse *= decay;
    metrics.flux *= decay;
    metrics.centroid += (0.34 - metrics.centroid) * s;

    for (var i = 0; i < 64; i++) {
      var u = i / 63;
      var bell = Math.exp(-Math.pow((u - 0.34) * 2.4, 2));
      var targetB = (0.04 + 0.09 * bell) * (0.78 + 0.22 * Math.sin(nowSec * (0.7 + u * 1.4) + i * 0.28));
      metrics.bands[i] += (targetB - metrics.bands[i]) * s;
    }
    for (var j = 0; j < 128; j++) {
      var x = j / 127;
      metrics.waveformTime[j] = 0.5 + 0.045 * Math.sin(x * Math.PI * 4 + nowSec * 1.4) * Math.sin(x * Math.PI);
    }
  }

  // Fallback acoustic telemetry ONLY when playing while AudioContext is still suspended
  function updateSuspendedSynthMetrics(nowSec, dt) {
    var bpm = getEffectiveBpm();
    var beatPhase = ((nowSec * bpm) / 60) % 1;
    var barPhase = ((nowSec * bpm) / 240) % 1;
    var kickEnv = Math.exp(-beatPhase * 5.8);
    var groove = 0.5 + 0.5 * Math.sin(nowSec * (bpm / 60) * Math.PI * 2);

    var tSub = clamp(0.24 + 0.56 * kickEnv + 0.1 * Math.sin(nowSec * 1.7), 0, 1);
    var tBass = clamp(0.28 + 0.44 * kickEnv + 0.12 * Math.sin(nowSec * 2.1 + 0.6), 0, 1);
    var tLowMid = clamp(0.22 + 0.26 * Math.sin(barPhase * Math.PI * 2) * 0.5 + 0.2 * groove, 0, 1);
    var tMid = clamp(0.26 + 0.28 * (0.5 + 0.5 * Math.sin(nowSec * 2.7 + 1.1)), 0, 1);
    var tVocal = clamp(0.22 + 0.34 * (0.5 + 0.5 * Math.sin(nowSec * 3.4 + 2.0)), 0, 1);
    var tTreble = clamp(0.18 + 0.28 * (0.5 + 0.5 * Math.cos(nowSec * 5.1)), 0, 1);
    var tRms = clamp(0.26 + 0.28 * kickEnv + 0.14 * groove, 0, 1);

    var atk = 1 - Math.exp(-dt * 18);
    metrics.subBass += (tSub - metrics.subBass) * atk;
    metrics.bass += (tBass - metrics.bass) * atk;
    metrics.lowMid += (tLowMid - metrics.lowMid) * atk;
    metrics.mid += (tMid - metrics.mid) * atk;
    metrics.vocal += (tVocal - metrics.vocal) * atk;
    metrics.treble += (tTreble - metrics.treble) * atk;
    metrics.rms += (tRms - metrics.rms) * atk;
    metrics.beatPulse = Math.max(metrics.beatPulse * Math.exp(-dt * 6.2), beatPhase < 0.09 ? 0.92 : 0);
    metrics.flux = clamp(kickEnv * 0.65, 0, 1);
    metrics.centroid = clamp(0.35 + 0.22 * tVocal + 0.12 * tTreble, 0, 1);

    for (var i = 0; i < 64; i++) {
      var u = i / 63;
      var val = u < 0.2 ? tSub : u < 0.4 ? tBass : u < 0.65 ? tMid : u < 0.85 ? tVocal : tTreble;
      var ripple = 0.78 + 0.22 * Math.sin(nowSec * (3.5 + u * 6) + i * 0.5);
      metrics.bands[i] += (clamp(val * ripple, 0, 1) - metrics.bands[i]) * atk;
    }
    for (var j = 0; j < 128; j++) {
      var x = j / 127;
      var wave =
        Math.sin(x * Math.PI * 6 + nowSec * 9.0) * tSub * 0.22 +
        Math.sin(x * Math.PI * 14 - nowSec * 15.0) * tVocal * 0.12;
      metrics.waveformTime[j] = clamp(0.5 + wave, 0.02, 0.98);
    }
  }

  function smoothEnvelope(current, target, dt) {
    var rate = target > current ? 24.0 : 7.5; // fast tactile attack, liquid release
    var alpha = 1 - Math.exp(-dt * rate);
    return current + (target - current) * alpha;
  }

  function getMetrics() {
    var nowPerf = performance.now();
    var dt = lastMetricsPerf ? clamp((nowPerf - lastMetricsPerf) / 1000, 0.001, 0.08) : 0.016;
    lastMetricsPerf = nowPerf;
    var nowSec = nowPerf * 0.001;

    var hasAmbientActive =
      state.ambient.vinyl > 0.02 || state.ambient.rain > 0.02 || state.ambient.brown > 0.02;

    if (!state.isPlaying && !state.micActive && !hasAmbientActive) {
      updateIdleMetrics(nowSec, dt);
      return metrics;
    }

    if (!ctx || !analyser || !fftFreqData || ctx.state !== 'running') {
      if (state.isPlaying) {
        updateSuspendedSynthMetrics(nowSec, dt);
      } else {
        updateIdleMetrics(nowSec, dt);
      }
      return metrics;
    }

    analyser.getByteFrequencyData(fftFreqData);
    analyser.getByteTimeDomainData(fftTimeData);

    // Compute 64 perceptual log-spaced bands with subtle tilt compensation
    var weightedFreqSum = 0;
    var totalMagSum = 0.0001;
    var posFlux = 0;
    var lowFlux = 0;

    for (var b = 0; b < 64; b++) {
      var startBin = bandEdges[b];
      var endBin = bandEdges[b + 1];
      var sum = 0;
      var peak = 0;
      var cnt = 0;
      for (var k = startBin; k < endBin; k++) {
        var v = fftFreqData[k] / 255;
        sum += v;
        if (v > peak) peak = v;
        cnt++;
      }
      var avg = cnt > 0 ? sum / cnt : 0;
      // Blend avg + peak with gentle perceptual high-frequency tilt
      var tilt = 0.92 + (b / 63) * 0.58;
      var val = clamp((avg * 0.65 + peak * 0.35) * tilt, 0, 1);

      var diff = val - prevSpectrum[b];
      if (diff > 0) {
        posFlux += diff;
        if (b < 20) lowFlux += diff;
      }
      prevSpectrum[b] = val;

      metrics.bands[b] = smoothEnvelope(metrics.bands[b], val, dt);
      weightedFreqSum += (b / 63) * val;
      totalMagSum += val;
    }

    // Aggregate musical frequency regions
    function avgRange(from, to) {
      var s = 0;
      for (var i = from; i < to; i++) s += metrics.bands[i];
      return clamp(s / Math.max(1, to - from), 0, 1);
    }

    var rawSub = avgRange(0, 9);       // ~22–80 Hz
    var rawBass = avgRange(9, 19);     // ~80–220 Hz
    var rawLowMid = avgRange(19, 30);  // ~220–550 Hz
    var rawMid = avgRange(30, 42);     // ~550–1800 Hz
    var rawVocal = avgRange(42, 53);   // ~1800–4800 Hz
    var rawTreble = avgRange(53, 64);  // ~4800–18000 Hz

    // Time-domain RMS & 128-point downsampled oscilloscope waveform
    var sumSq = 0;
    var timeLen = fftTimeData.length;
    var step = Math.floor(timeLen / 128);
    for (var t = 0; t < 128; t++) {
      var normSample = fftTimeData[t * step] / 255; // 0..1 centered at 0.5
      metrics.waveformTime[t] = normSample;
      var centered = (normSample - 0.5) * 2;
      sumSq += centered * centered;
    }
    var rawRms = clamp(Math.sqrt(sumSq / 128) * 2.15, 0, 1);

    // If paused with subtle ambient only, blend gently with organic idle floor
    var idleFloor = !state.isPlaying && !state.micActive ? 0.065 : 0.0;

    metrics.subBass = smoothEnvelope(metrics.subBass, Math.max(idleFloor, rawSub * 1.18), dt);
    metrics.bass = smoothEnvelope(metrics.bass, Math.max(idleFloor, rawBass * 1.15), dt);
    metrics.lowMid = smoothEnvelope(metrics.lowMid, Math.max(idleFloor, rawLowMid * 1.12), dt);
    metrics.mid = smoothEnvelope(metrics.mid, Math.max(idleFloor, rawMid * 1.15), dt);
    metrics.vocal = smoothEnvelope(metrics.vocal, Math.max(idleFloor * 0.9, rawVocal * 1.24), dt);
    metrics.treble = smoothEnvelope(metrics.treble, Math.max(idleFloor * 0.8, rawTreble * 1.28), dt);
    metrics.rms = smoothEnvelope(metrics.rms, Math.max(idleFloor, rawRms), dt);

    // Spectral Centroid
    var rawCentroid = clamp(weightedFreqSum / totalMagSum, 0, 1);
    metrics.centroid += (rawCentroid - metrics.centroid) * (1 - Math.exp(-dt * 8));

    // Adaptive Spectral-Flux Beat Onset Detector
    var normFlux = clamp(posFlux * 0.16, 0, 1);
    metrics.flux = smoothEnvelope(metrics.flux, normFlux, dt);

    var onsetEnergy = lowFlux * 0.72 + posFlux * 0.28;
    fluxHistory[fluxHistIdx] = onsetEnergy;
    fluxHistIdx = (fluxHistIdx + 1) % fluxHistory.length;

    var meanFlux = 0;
    for (var h = 0; h < fluxHistory.length; h++) meanFlux += fluxHistory[h];
    meanFlux /= fluxHistory.length;

    var variance = 0;
    for (var vIdx = 0; vIdx < fluxHistory.length; vIdx++) {
      var d = fluxHistory[vIdx] - meanFlux;
      variance += d * d;
    }
    var stdFlux = Math.sqrt(variance / fluxHistory.length);
    var threshold = meanFlux + 1.32 * stdFlux + 0.16;

    // Decay beatPulse smoothly every frame
    metrics.beatPulse *= Math.exp(-dt * 6.4);

    if ((onsetEnergy > threshold && rawSub > 0.22 && nowPerf - lastBeatPerf > 190) || synthKickImpulse > 0.5) {
      var strength = onsetEnergy > threshold ? clamp(0.78 + (onsetEnergy - threshold) * 0.45, 0.78, 1.0) : synthKickImpulse;
      metrics.beatPulse = Math.max(metrics.beatPulse, strength);
      lastBeatPerf = nowPerf;
    }
    synthKickImpulse *= Math.exp(-dt * 18);

    // Update live momentary LUFS estimate for UI telemetry
    var targetLufs = state.loudnessNorm
      ? -14.0 + (metrics.rms - 0.35) * 2.2
      : -18.5 + metrics.rms * 10.5;
    state.lufsEstimate += (clamp(targetLufs, -32, -6) - state.lufsEstimate) * 0.08;

    return metrics;
  }

  // =========================================================================
  // Public Control API
  // =========================================================================
  function loadTrack(trackObj) {
    var t = trackObj && typeof trackObj === 'object' ? trackObj : {};
    var comp = selectComposition(t);
    var wasPlaying = state.isPlaying;

    currentComp = comp;
    decodedFileBuffer = null;
    stopFilePlayback();
    if (state.micActive) {
      stopMicInternal();
    }

    state.sourceMode = 'synth';
    state.duration = Math.max(15, Number(t.duration) || 240);
    state.currentTime = 0;
    state.track = Object.assign({}, t, {
      id: t.id || ('track-' + Date.now()),
      title: t.title || 'Untitled Session',
      artist: t.artist || 'Zeflux Acoustic',
      bpm: Number(t.bpm) || comp.defaultBpm,
      key: t.key || 'Dm',
      mood: t.mood || comp.name,
      duration: state.duration
    });

    if (ctx) {
      updateDelayTiming();
      // Gentle crossfade dip & rise when switching live
      if (wasPlaying && musicBusGain) {
        var now = ctx.currentTime;
        var fadeIn = Math.min(1.8, Math.max(0.18, state.crossfadeSec * 0.35));
        musicBusGain.gain.cancelScheduledValues(now);
        musicBusGain.gain.setValueAtTime(0.08, now);
        musicBusGain.gain.linearRampToValueAtTime(0.82, now + fadeIn);
      } else if (musicBusGain) {
        musicBusGain.gain.setTargetAtTime(0.82, ctx.currentTime, 0.03);
      }
    }

    if (wasPlaying) {
      startSynthScheduler();
    }
    emitState();
    return Object.assign({}, state.track);
  }

  function loadAudioFile(file) {
    return new Promise(function (resolve, reject) {
      if (!file) {
        reject(new Error('No audio file provided'));
        return;
      }
      init();
      if (!ctx) {
        reject(new Error('Web Audio API unavailable'));
        return;
      }

      var readArrayBuffer = typeof file.arrayBuffer === 'function'
        ? file.arrayBuffer()
        : new Promise(function (res, rej) {
            var fr = new FileReader();
            fr.onload = function () { res(fr.result); };
            fr.onerror = function () { rej(fr.error || new Error('Failed to read file')); };
            fr.readAsArrayBuffer(file);
          });

      readArrayBuffer
        .then(function (arrBuf) {
          return ctx.decodeAudioData(arrBuf.slice(0));
        })
        .then(function (audioBuffer) {
          stopSynthScheduler();
          stopFilePlayback();
          if (state.micActive) stopMicInternal();

          decodedFileBuffer = audioBuffer;
          var peaks = computeWaveformPeaks(audioBuffer, 140);
          var rawName = (file.name || 'Local Audio').replace(/\.[^/.]+$/, '');
          var extMatch = (file.name || '').match(/\.([^/.]+)$/);
          var format = extMatch ? extMatch[1].toUpperCase() : 'PCM';

          state.sourceMode = 'file';
          state.duration = Math.max(1, audioBuffer.duration);
          state.currentTime = 0;
          state.track = {
            id: 'local-' + Date.now(),
            title: rawName,
            artist: 'Local Audio · ' + Math.round(audioBuffer.sampleRate / 1000) + 'kHz',
            bpm: 108,
            key: 'LOCAL',
            mood: 'local',
            format: format,
            duration: state.duration,
            peaks: peaks,
            isLocal: true
          };

          if (musicBusGain) {
            musicBusGain.gain.setTargetAtTime(0.85, ctx.currentTime, 0.02);
          }

          if (state.isPlaying) {
            startFilePlayback(0);
          }

          emitState();
          resolve({
            title: rawName,
            artist: state.track.artist,
            fileName: file.name || rawName,
            format: format,
            duration: state.duration,
            sampleRate: audioBuffer.sampleRate,
            channels: audioBuffer.numberOfChannels,
            peaks: peaks,
            track: Object.assign({}, state.track)
          });
        })
        .catch(function (err) {
          console.warn('[ZefluxAudio] loadAudioFile failed:', err);
          reject(err);
        });
    });
  }

  function stopMicInternal() {
    if (micSource) {
      try { micSource.disconnect(); } catch (e) {}
      micSource = null;
    }
    if (micGain) {
      try { micGain.disconnect(); } catch (e) {}
      micGain = null;
    }
    if (micStream) {
      try {
        micStream.getTracks().forEach(function (tr) { tr.stop(); });
      } catch (e) {}
      micStream = null;
    }
    state.micActive = false;
    state.sourceMode = modeBeforeMic || (decodedFileBuffer ? 'file' : 'synth');
  }

  function toggleMic() {
    if (state.micActive) {
      stopMicInternal();
      emitState();
      return Promise.resolve(false);
    }

    init();
    if (!ctx || !navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
      console.warn('[ZefluxAudio] Microphone API unavailable');
      return Promise.resolve(false);
    }

    modeBeforeMic = state.sourceMode === 'mic' ? 'synth' : state.sourceMode;
    return navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: false,
        noiseSuppression: false,
        autoGainControl: false
      }
    }).then(function (stream) {
      // Pause music output cleanly while live mic feeds FFT
      if (state.isPlaying) {
        stopSynthScheduler();
        stopFilePlayback();
        state.isPlaying = false;
      }

      micStream = stream;
      micSource = ctx.createMediaStreamSource(stream);
      micGain = ctx.createGain();
      micGain.gain.value = 1.65;
      // Route ONLY into analyser (never ctx.destination) to prevent acoustic feedback
      micSource.connect(micGain);
      micGain.connect(analyser);

      state.micActive = true;
      state.sourceMode = 'mic';
      emitState();
      return true;
    }).catch(function (err) {
      console.warn('[ZefluxAudio] Microphone access denied/unavailable:', err);
      state.micActive = false;
      emitState();
      return false;
    });
  }

  function play() {
    init();
    if (state.micActive) {
      stopMicInternal();
    }
    if (state.currentTime >= state.duration - 0.15) {
      state.currentTime = 0;
    }

    var alreadyPlaying = state.isPlaying;
    state.isPlaying = true;
    lastTickPerf = performance.now();

    if (ctx && musicBusGain) {
      musicBusGain.gain.setTargetAtTime(0.82, ctx.currentTime, 0.04);
    }

    if (state.sourceMode === 'file' && decodedFileBuffer) {
      if (!alreadyPlaying || !fileBufferSource) {
        startFilePlayback(state.currentTime);
      }
    } else {
      state.sourceMode = 'synth';
      updateDelayTiming();
      if (!alreadyPlaying || !schedulerTimer) {
        startSynthScheduler();
      }
    }

    emitState();
    return true;
  }

  function pause() {
    state.isPlaying = false;
    stopSynthScheduler();
    stopFilePlayback();
    emitState();
    return false;
  }

  function togglePlay() {
    if (state.isPlaying) {
      pause();
      return false;
    }
    play();
    return true;
  }

  function seek(sec) {
    var target = clamp(Number(sec) || 0, 0, state.duration);
    state.currentTime = target;
    if (ctx && musicBusGain) {
      musicBusGain.gain.setTargetAtTime(0.82, ctx.currentTime, 0.02);
    }
    if (state.isPlaying) {
      if (state.sourceMode === 'file' && decodedFileBuffer) {
        startFilePlayback(target);
      } else if (state.sourceMode === 'synth') {
        var stepSec = 60 / getEffectiveBpm() / 4;
        currentStep = Math.floor(target / stepSec);
        if (ctx) nextStepTime = ctx.currentTime + 0.02;
      }
    }
    emitState();
    return target;
  }

  function setVolume(v) {
    state.volume = clamp(Number(v), 0, 1);
    updateMasterGainSmooth();
    emitState();
    return state.volume;
  }

  function setSpeakerMute(bool) {
    state.speakerMuted = Boolean(bool);
    if (ctx && speakerMuteGain) {
      var now = ctx.currentTime;
      speakerMuteGain.gain.cancelScheduledValues(now);
      if (state.speakerMuted) {
        speakerMuteGain.gain.setValueAtTime(0.0, now);
      } else {
        speakerMuteGain.gain.setTargetAtTime(1.0, now, 0.02);
      }
    }
    emitState();
    return state.speakerMuted;
  }

  function setEqBand(idx, db, _internal) {
    var i = Math.floor(Number(idx));
    if (i < 0 || i >= EQ_FREQUENCIES.length) return;
    var val = clamp(Number(db) || 0, -12, 12);
    state.eqBands[i] = Number(val.toFixed(1));
    if (ctx && eqFilters[i]) {
      eqFilters[i].gain.setTargetAtTime(val, ctx.currentTime, 0.025);
    }
    if (!_internal) {
      state.eqPreset = 'custom';
      emitState();
    }
  }

  function resetEq() {
    return setEqPreset('flat');
  }

  function setEqPreset(name) {
    var key = String(name || 'flat').toLowerCase();
    var preset = EQ_PRESETS[key] || EQ_PRESETS.flat;
    state.eqPreset = EQ_PRESETS[key] ? key : 'flat';
    for (var i = 0; i < preset.length; i++) {
      setEqBand(i, preset[i], true);
    }
    emitState();
    return state.eqBands.slice();
  }

  function setLoudnessNorm(bool) {
    state.loudnessNorm = Boolean(bool);
    applyLoudnessParams(true);
    emitState();
    return state.loudnessNorm;
  }

  function setCrossfade(sec) {
    state.crossfadeSec = clamp(Number(sec) || 0, 0, 12);
    emitState();
    return state.crossfadeSec;
  }

  function setAmbient(type, level) {
    var key = String(type || '').toLowerCase();
    if (!ambientNodes[key]) return 0;
    var lv = clamp(Number(level) || 0, 0, 1);
    state.ambient[key] = lv;
    if (lv > 0.001) {
      init();
      ensureAmbientSource(key);
    }
    updateAmbientGain(key, lv);
    emitState();
    return lv;
  }

  function setSleepTimer(mins) {
    var m = Math.max(0, Number(mins) || 0);
    state.sleepTimerMins = m;
    state.sleepTimerRemainingSec = m * 60;
    if (m > 0) startClockLoop();
    updateMasterGainSmooth();
    emitState();
    return m;
  }

  function getState() {
    var dur = Math.max(0.001, state.duration);
    return {
      initialized: state.initialized,
      isPlaying: state.isPlaying,
      sourceMode: state.sourceMode,
      micActive: state.micActive,
      speakerMuted: state.speakerMuted,
      currentTime: state.currentTime,
      duration: state.duration,
      progress: clamp(state.currentTime / dur, 0, 1),
      volume: state.volume,
      eqBands: state.eqBands.slice(),
      eqFrequencies: EQ_FREQUENCIES.slice(),
      eqPreset: state.eqPreset,
      loudnessNorm: state.loudnessNorm,
      crossfadeSec: state.crossfadeSec,
      ambient: {
        vinyl: state.ambient.vinyl,
        rain: state.ambient.rain,
        brown: state.ambient.brown
      },
      sleepTimerMins: state.sleepTimerMins,
      sleepTimerRemainingSec: state.sleepTimerRemainingSec,
      lufsEstimate: Number(state.lufsEstimate.toFixed(1)),
      track: Object.assign({}, state.track)
    };
  }

  function onStateChange(cb) {
    if (typeof cb !== 'function') return function () {};
    stateListeners.push(cb);
    return function unsubscribe() {
      var idx = stateListeners.indexOf(cb);
      if (idx >= 0) stateListeners.splice(idx, 1);
    };
  }

  function onTrackEnd(cb) {
    if (typeof cb !== 'function') return function () {};
    trackEndListeners.push(cb);
    return function unsubscribe() {
      var idx = trackEndListeners.indexOf(cb);
      if (idx >= 0) trackEndListeners.splice(idx, 1);
    };
  }

  var ZefluxAudio = {
    init: init,
    loadTrack: loadTrack,
    loadAudioFile: loadAudioFile,
    toggleMic: toggleMic,
    play: play,
    pause: pause,
    togglePlay: togglePlay,
    seek: seek,
    setVolume: setVolume,
    setSpeakerMute: setSpeakerMute,
    setEqBand: setEqBand,
    resetEq: resetEq,
    setEqPreset: setEqPreset,
    setLoudnessNorm: setLoudnessNorm,
    setCrossfade: setCrossfade,
    setAmbient: setAmbient,
    setSleepTimer: setSleepTimer,
    getState: getState,
    getMetrics: getMetrics,
    onStateChange: onStateChange,
    onTrackEnd: onTrackEnd
  };

  global.ZefluxAudio = ZefluxAudio;
})(typeof window !== 'undefined' ? window : globalThis);
