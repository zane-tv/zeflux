/**
 * Zeflux — Desktop Shell Controller, Curated Dataset & Interactive Orchestration
 * Classic browser script (zero ES modules — works via file:// and http://)
 * Connects strictly to window.ZefluxAudio & window.ZefluxVisuals
 */
(function (global) {
  'use strict';

  // =========================================================================
  // 1. Deterministic Musical Waveform Generator (140 Normalized Bars)
  // =========================================================================
  function generateWaveform(seed, energyCurve) {
    var bars = new Array(140);
    var s = seed * 9301 + 49297;
    function nextRand() {
      s = (s * 9301 + 49297) % 233280;
      return s / 233280;
    }
    for (var i = 0; i < 140; i++) {
      var u = i / 139;
      // Smooth musical envelope (intro -> verse -> swell -> peak -> bridge -> outro)
      var env = 0.28;
      if (energyCurve === 'cinematic') {
        env = 0.16 + 0.56 * Math.sin(u * Math.PI) + 0.22 * Math.sin(u * Math.PI * 3.2 - 0.6);
      } else if (energyCurve === 'ambient') {
        env = 0.22 + 0.42 * Math.sin(u * Math.PI * 1.15) + 0.18 * Math.cos(u * Math.PI * 4.0);
      } else if (energyCurve === 'acoustic') {
        env = 0.25 + 0.48 * Math.pow(Math.sin(u * Math.PI), 0.75) + 0.16 * Math.sin(u * Math.PI * 5.0);
      } else if (energyCurve === 'electronic') {
        env = 0.30 + 0.45 * Math.sin(u * Math.PI) + 0.20 * Math.abs(Math.sin(u * Math.PI * 6.0));
      } else {
        env = 0.26 + 0.44 * Math.sin(u * Math.PI) + 0.16 * Math.sin(u * Math.PI * 4.5);
      }
      var micro = 0.72 + nextRand() * 0.48;
      var val = Math.max(0.10, Math.min(0.98, env * micro));
      // Clean fade in/out edges
      if (i < 5) val *= 0.45 + (i / 5) * 0.55;
      if (i > 134) val *= 0.35 + ((139 - i) / 5) * 0.65;
      bars[i] = Number(val.toFixed(3));
    }
    return bars;
  }

  function makeChapter(start, end, title, isSponsor, duration) {
    var dur = Math.max(1, duration || 240);
    return {
      time: start,
      start: start,
      endTime: end,
      end: end,
      progress: start / dur,
      endProgress: end / dur,
      title: title,
      isSponsor: Boolean(isSponsor),
      sponsor: Boolean(isSponsor)
    };
  }

  // =========================================================================
  // 2. Curated International & Bilingual Audiovisual Dataset (6 Tracks)
  // =========================================================================
  var CURATED_TRACKS = [
    {
      id: 'nils-frahm-spaces',
      title: 'Spaces — Live at Funkhaus Berlin',
      artist: 'Nils Frahm Live',
      channelId: 'nils-frahm',
      venue: 'Funkhaus Hall A · Berlin',
      type: 'video',
      category: 'live',
      mood: 'berlin',
      bpm: 112,
      key: 'Dm9',
      duration: 286,
      resumeProgress: 0.34,
      codec: '4K60 HDR · OPUS 160K',
      shortCodec: '4K60 HDR',
      sampleRate: '48 kHz · 24-bit',
      lufsTarget: '-14.1 LUFS',
      views: '2.4M views',
      liked: true,
      cached: true,
      artStyle: 'berlin',
      palette: ['#0447ff', '#ff4704', '#d97736'],
      blurb: 'Recorded direct to analog tape inside Berlin’s historic wood-paneled broadcast hall. Felt piano harmonics colliding with modular Roland Space Echo sweeps.',
      peaks: generateWaveform(11, 'cinematic'),
      chapters: [
        makeChapter(0, 42, 'I. Acoustic Overture (Felt Piano)', false, 286),
        makeChapter(42, 68, 'Sponsor — Reference Monitor Calibration', true, 286),
        makeChapter(68, 148, 'II. Juno-60 Arpeggio Escalation', false, 286),
        makeChapter(148, 222, 'III. Sub-Bass Pipe Organ Peak', false, 286),
        makeChapter(222, 286, 'IV. Tape Decay & Hall Silence', false, 286)
      ],
      lyrics: [
        { time: 0,   text: 'Felt hammers touch the spruce soundboard in silence' },
        { time: 18,  text: 'Room microphones breathe with the wooden hall' },
        { time: 42,  text: '[Sponsor Segment — Bypassed cleanly by SponsorBlock]' },
        { time: 68,  text: 'Analog clock locks in — Juno arpeggios begin to rise' },
        { time: 94,  text: 'Every overtone ripples across amber stage light' },
        { time: 122, text: 'Tape saturation blooms like warm tungsten film' },
        { time: 148, text: 'Deep pipe resonance anchors the center of the room' },
        { time: 180, text: 'Light fractures through cedar rafters in 60 frames' },
        { time: 214, text: 'Harmonics fold slowly back toward stillness' },
        { time: 248, text: 'Only tape hiss and Berlin evening air remain' }
      ]
    },
    {
      id: 'olafur-cercle-hafnarhus',
      title: 'Ólafur Arnalds — Live at Hafnarhús Reykjavík',
      artist: 'Cercle',
      channelId: 'cercle',
      venue: 'Hafnarhús Museum · Iceland',
      type: 'video',
      category: 'live',
      mood: 'nordic',
      bpm: 94,
      key: 'Cm9',
      duration: 254,
      resumeProgress: 0.58,
      codec: '4K60 · OPUS 160K',
      shortCodec: '4K60',
      sampleRate: '48 kHz · 24-bit',
      lufsTarget: '-13.8 LUFS',
      views: '4.1M views',
      liked: true,
      cached: true,
      artStyle: 'nordic',
      palette: ['#0447ff', '#38bdf8', '#ff3d8b'],
      blurb: 'Stratus self-playing pianos intertwined with string quartet harmonics under Iceland’s translucent twilight skylight.',
      peaks: generateWaveform(23, 'ambient'),
      chapters: [
        makeChapter(0, 30, 'Opening — Stratus Generative Pianos', false, 254),
        makeChapter(30, 52, 'Sponsor — Cercle Travel Documentary Partner', true, 254),
        makeChapter(52, 134, 'Saman & Glacial String Ensemble', false, 254),
        makeChapter(134, 198, 'Reykjavík Twilight Crescendo', false, 254),
        makeChapter(198, 254, 'Encore in Whispered Reverb', false, 254)
      ],
      lyrics: [
        { time: 0,   text: 'Cold North Atlantic light spills onto pale concrete' },
        { time: 22,  text: 'Two acoustic pianos answer one another in counterpoint' },
        { time: 52,  text: 'Wait for the quiet between every bowed note' },
        { time: 82,  text: 'Strings lift gently into violet northern twilight' },
        { time: 112, text: 'Hold the resonance until the glass vibrates' },
        { time: 142, text: 'We are moving slower than the tide outside the harbor' },
        { time: 176, text: 'Every shimmer dissolves into white winter air' },
        { time: 212, text: 'Let the final chord linger long past midnight' }
      ]
    },
    {
      id: 'chieu-khoi-suong',
      title: 'Chiều Khói Sương (Live Studio Session)',
      artist: 'Mạc Vũ & Phòng Thu Ánh Sáng',
      channelId: 'npr-tiny-desk',
      venue: 'Phòng Thu Ánh Sáng · Sài Gòn',
      type: 'audio',
      category: 'studio',
      mood: 'indie',
      bpm: 86,
      key: 'Em9',
      duration: 238,
      resumeProgress: 0.21,
      codec: 'FLAC 24-BIT · 96KHZ',
      shortCodec: '24-BIT',
      sampleRate: '96 kHz · 24-bit',
      lufsTarget: '-14.0 LUFS',
      views: '890K plays',
      liked: true,
      cached: true,
      artStyle: 'saigon',
      palette: ['#ff4704', '#ff3d8b', '#0447ff'],
      blurb: 'Bản thu một lần (one-take) với micro ribbon ấm áp, dương cầm dây nỉ và tiếng mưa rơi ngoài hiên phố cổ lúc năm giờ chiều.',
      peaks: generateWaveform(37, 'acoustic'),
      chapters: [
        makeChapter(0, 48, 'Mở đầu — Dây đàn & Tiếng mưa hiên', false, 238),
        makeChapter(48, 114, 'Điệp khúc I — Chiều buông khói sương', false, 238),
        makeChapter(114, 178, 'Đoạn chuyển Analog Tape', false, 238),
        makeChapter(178, 238, 'Kết ngân vang trong phòng ấm', false, 238)
      ],
      lyrics: [
        { time: 0,   text: 'Chiều buông khói sương trên mái ngói cũ nghiêng mềm' },
        { time: 24,  text: 'Từng nốt trầm rơi lặng giữa căn phòng đèn vàng ấm' },
        { time: 48,  text: 'Ánh nắng cuối ngày chạm nhẹ phím dương cầm cũ' },
        { time: 74,  text: 'Nghe tiếng mưa khẽ gõ nhịp ngoài khung cửa gỗ nâu' },
        { time: 102, text: 'Một thoáng bình yên trôi chậm theo làn băng từ' },
        { time: 132, text: 'Giữ lại thanh âm trong trẻo của những ngày rất xa' },
        { time: 162, text: 'Dẫu phố lên đèn, giai điệu vẫn còn ngân rất khẽ' },
        { time: 196, text: 'Chiều tan vào khoảng lặng, chỉ còn dư âm ở lại' }
      ]
    },
    {
      id: 'a24-architecture-light-sound',
      title: 'The Architecture of Light & Sound in Modern Cinema',
      artist: 'A24 Acoustics',
      channelId: 'a24-acoustics',
      venue: '35mm Archival Restoration',
      type: 'video',
      category: 'essay',
      mood: 'cinema',
      bpm: 88,
      key: 'Am9',
      duration: 312,
      resumeProgress: 0.46,
      codec: '4K24 FILM · OPUS 160K',
      shortCodec: '4K24',
      sampleRate: '48 kHz · 24-bit',
      lufsTarget: '-15.2 LUFS',
      views: '1.8M views',
      liked: false,
      cached: true,
      artStyle: 'a24',
      palette: ['#ff4704', '#eab308', '#0447ff'],
      blurb: 'How negative space, tungsten practical lighting, and sub-40Hz room tone turn architectural rooms into emotional instruments.',
      peaks: generateWaveform(51, 'cinematic'),
      chapters: [
        makeChapter(0, 50, 'Prologue — Why Darkness Needs Warmth', false, 312),
        makeChapter(50, 74, 'Sponsor — Film Restoration Archive Membership', true, 312),
        makeChapter(74, 158, 'Framing Negative Space in 2.39:1 Anamorphic', false, 312),
        makeChapter(158, 240, 'Room Tone & Tactile Foley Silence', false, 312),
        makeChapter(240, 312, 'Epilogue — Cinema as Acoustic Instrument', false, 312)
      ],
      lyrics: [
        { time: 0,   text: 'True cinema darkness is never sterile black — it holds grain and warmth' },
        { time: 28,  text: 'Notice how light bleeds past the edge of the screen into the room' },
        { time: 50,  text: '[Sponsor Segment — Automatically bypassed by SponsorBlock]' },
        { time: 74,  text: 'Anamorphic glass bends light the way analog tape bends harmonics' },
        { time: 116, text: 'Silence is never empty; room tone carries the shape of walls' },
        { time: 158, text: 'When a whisper replaces a shout, the entire audience leans closer' },
        { time: 204, text: 'Every frame breathes in sync with a subtle sub-bass pulse' },
        { time: 254, text: 'Design disappears so the film and sound occupy the room alone' }
      ]
    },
    {
      id: 'te-field-system-study',
      title: 'Field System — OP-1 & TX-6 Acoustic Study 04',
      artist: 'Teenage Engineering',
      channelId: 'teenage-engineering',
      venue: 'Stockholm Industrial Lab',
      type: 'audio',
      category: 'studio',
      mood: 'electronic',
      bpm: 118,
      key: 'Gm7',
      duration: 215,
      resumeProgress: 0.0,
      codec: 'OPUS 160K · 48KHZ',
      shortCodec: 'OPUS',
      sampleRate: '48 kHz · 32-bit Float',
      lufsTarget: '-13.9 LUFS',
      views: '640K plays',
      liked: false,
      cached: true,
      artStyle: 'field',
      palette: ['#ff4704', '#0447ff', '#14b8a6'],
      blurb: 'Minimalist machined-aluminum modular groove captured straight from TX-6 micro-mixer into high-precision stereo bus.',
      peaks: generateWaveform(67, 'electronic'),
      chapters: [
        makeChapter(0, 44, '01 · Tape Loop Initialization', false, 215),
        makeChapter(44, 108, '02 · Precision Clock & FM Plucks', false, 215),
        makeChapter(108, 166, '03 · Sub-Harmonic Filter Sweep', false, 215),
        makeChapter(166, 215, '04 · Field Recorder Outro', false, 215)
      ],
      lyrics: [
        { time: 0,   text: 'Precision aluminum dials — calibrated to tactile detents' },
        { time: 32,  text: 'Four-track micro-tape spins at half-speed warmth' },
        { time: 66,  text: 'Crisp percussive clicks trace a clean Bauhaus grid' },
        { time: 108, text: 'Low-pass filter opens across the stereo spectrum' },
        { time: 146, text: 'Form follows acoustic clarity — nothing ornamental remains' },
        { time: 184, text: 'Loop fades cleanly to zero decibels' }
      ]
    },
    {
      id: 'tokyo-midnight-analog-rain',
      title: 'Analog Rain & Sub-Bass — Shinjuku 02:14',
      artist: 'Tokyo Midnight',
      channelId: 'boiler-room',
      venue: 'Shinjuku Listening Bar · Tokyo',
      type: 'audio',
      category: 'studio',
      mood: 'lofi',
      bpm: 96,
      key: 'Ebm9',
      duration: 268,
      resumeProgress: 0.12,
      codec: 'OPUS 160K · BINAURAL',
      shortCodec: 'BINAURAL',
      sampleRate: '48 kHz · 24-bit',
      lufsTarget: '-14.0 LUFS',
      views: '1.3M plays',
      liked: true,
      cached: true,
      artStyle: 'tokyo',
      palette: ['#0447ff', '#ff3d8b', '#ff4704'],
      blurb: 'Late-night binaural Rhodes chords, velvet sub-bass pressure, and steady glass-window rain over empty Tokyo intersections.',
      peaks: generateWaveform(83, 'lofi'),
      chapters: [
        makeChapter(0, 56, '02:14 · Glass Window Rain & Rhodes', false, 268),
        makeChapter(56, 132, '02:15 · Velvet Sub-Bass Drift', false, 268),
        makeChapter(132, 206, '02:17 · Sodium Reflections Bridge', false, 268),
        makeChapter(206, 268, '02:18 · Last Train Echo', false, 268)
      ],
      lyrics: [
        { time: 0,   text: 'Two fourteen in Shinjuku — rain beads across dark glass' },
        { time: 30,  text: 'Warm Rhodes chords hum from vintage horn speakers' },
        { time: 62,  text: 'Cobalt and ember reflections stretch across wet asphalt' },
        { time: 98,  text: '静かな夜の雨が、低いベースと溶け合う' },
        { time: 134, text: 'Sub-bass breathes gently beneath the city skyline' },
        { time: 172, text: 'No rush until the first morning light hits the towers' },
        { time: 214, text: 'Needle lifts softly as the rain carries on' }
      ]
    }
  ];

  var SUBSCRIPTIONS = [
    { id: 'nils-frahm', name: 'Nils Frahm Live', initials: 'NF', unread: true, trackId: 'nils-frahm-spaces' },
    { id: 'a24-acoustics', name: 'A24 Acoustics', initials: 'A2', unread: true, trackId: 'a24-architecture-light-sound' },
    { id: 'teenage-engineering', name: 'Teenage Engineering', initials: 'TE', unread: false, trackId: 'te-field-system-study' },
    { id: 'npr-tiny-desk', name: 'NPR Tiny Desk', initials: 'TD', unread: false, trackId: 'chieu-khoi-suong' },
    { id: 'cercle', name: 'Cercle', initials: 'CE', unread: true, trackId: 'olafur-cercle-hafnarhus' },
    { id: 'boiler-room', name: 'Boiler Room', initials: 'BR', unread: false, trackId: 'tokyo-midnight-analog-rain' }
  ];

  var PLAYLISTS = [
    { id: 'late-night', name: 'Late Night Architecture', trackIds: ['tokyo-midnight-analog-rain', 'nils-frahm-spaces', 'olafur-cercle-hafnarhus'] },
    { id: 'studio-masters', name: '24-Bit Studio Masters', trackIds: ['chieu-khoi-suong', 'te-field-system-study', 'nils-frahm-spaces'] },
    { id: 'acoustic-focus', name: 'Acoustic Focus · No Vocals', trackIds: ['olafur-cercle-hafnarhus', 'a24-architecture-light-sound', 'te-field-system-study'] }
  ];

  var VISUALIZER_SCENES = [
    { id: 'orb',     label: 'Orb' },
    { id: 'silk',    label: 'Silk' },
    { id: 'contour', label: 'Contour' },
    { id: 'lyrics',  label: 'Lyrics' }
  ];

  var EQ_LABELS = ['32', '64', '125', '250', '500', '1k', '2k', '4k', '8k', '16k'];

  // =========================================================================
  // 3. Application State
  // =========================================================================
  var tracks = CURATED_TRACKS.slice();
  var currentTrackIdx = 0;
  var historyStack = ['watch'];
  var historyPointer = 0;

  var uiState = {
    view: 'watch',               // 'watch' | 'listen' | 'stage' | 'library'
    stageMode: 'cinema',         // 'cinema' | 'audio'
    visualizer: 'orb',           // 'orb' | 'silk' | 'contour' | 'lyrics'
    atmosphere: 'light',         // 'light' | 'cinema'
    atmosphereT: 0.0,            // smoothly animated 0..1
    targetAtmosphereT: 0.0,
    manualAtmospherePin: false,
    railCollapsed: false,
    inspectorOpen: false,
    inspectorTab: 'queue',       // 'queue' | 'lyrics' | 'chapters' | 'dsp' | 'ambient'
    ecoMode: false,
    sponsorBlockEnabled: true,
    watchFilter: 'all',
    listenFilter: 'all',
    libraryTab: 'cached',
    activeChannelId: null,
    activePlaylistId: null,
    pipOpen: false,
    menubarOpen: false,
    commandOpen: false,
    aboutOpen: false,
    commandSelectedIdx: 0,
    hoverProgress: null,
    isScrubbing: false,
    lastVolumeBeforeMute: 0.82,
    lastSponsorSkippedKey: null,
    sponsorUnskipTarget: null,
    sponsorToastTimer: null,
    appbarToastTimer: null,
    theaterFocus: false,
    preTheaterRailCollapsed: false,
    preTheaterInspectorOpen: false,
    activeLyricIdx: -1,
    activeChapterIdx: -1,
    playedHistoryIds: ['nils-frahm-spaces', 'olafur-cercle-hafnarhus', 'chieu-khoi-suong']
  };

  // Cached DOM references & animation handles
  var dom = {};
  var miniOrbEntries = [];
  var fpsFrames = 0;
  var fpsLastPerf = performance.now();
  var measuredFps = 60;
  var lastFramePerf = performance.now();

  // =========================================================================
  // 4. Safe Engine Adapters (ZefluxAudio & ZefluxVisuals)
  // =========================================================================
  function audioApi() {
    return global.ZefluxAudio || null;
  }

  function visualsApi() {
    return global.ZefluxVisuals || null;
  }

  function getAudioStateSafe() {
    var api = audioApi();
    if (api && typeof api.getState === 'function') {
      return api.getState();
    }
    var tr = getCurrentTrack();
    return {
      isPlaying: false,
      micActive: false,
      currentTime: 0,
      duration: tr ? tr.duration : 240,
      progress: 0,
      volume: 0.82,
      eqBands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      eqPreset: 'flat',
      loudnessNorm: true,
      crossfadeSec: 4,
      ambient: { vinyl: 0, rain: 0, brown: 0 },
      sleepTimerMins: 0,
      sleepTimerRemainingSec: 0,
      lufsEstimate: -14.0
    };
  }

  function getMetricsSafe() {
    var api = audioApi();
    if (api && typeof api.getMetrics === 'function') {
      return api.getMetrics();
    }
    return {
      subBass: 0.08, bass: 0.08, lowMid: 0.07, mid: 0.07,
      vocal: 0.06, treble: 0.05, rms: 0.08, beatPulse: 0,
      flux: 0, centroid: 0.34,
      bands: new Float32Array(64),
      waveformTime: new Float32Array(128)
    };
  }

  function getCurrentTrack() {
    return tracks[currentTrackIdx] || tracks[0];
  }

  function formatTime(sec) {
    var s = Math.max(0, Math.floor(Number(sec) || 0));
    var m = Math.floor(s / 60);
    var r = s % 60;
    return (m < 10 ? '0' : '') + m + ':' + (r < 10 ? '0' : '') + r;
  }

  function clamp(v, min, max) {
    return v < min ? min : (v > max ? max : v);
  }

  function hexToRgb(hex) {
    var clean = String(hex || '#0447ff').replace('#', '');
    if (clean.length === 3) {
      clean = clean[0] + clean[0] + clean[1] + clean[1] + clean[2] + clean[2];
    }
    var n = parseInt(clean, 16);
    if (isNaN(n)) return [4, 71, 255];
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }

  // =========================================================================
  // 5. Bespoke Art-Directed Procedural Editorial Artwork Canvas
  //    (Zero external broken images — works offline & via file://)
  // =========================================================================
  function renderArtworkCanvas(canvas, track, phase) {
    if (!canvas || !track) return;
    var rect = canvas.getBoundingClientRect();
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    var w = Math.max(40, Math.round((rect.width || canvas.width || 160) * dpr));
    var h = Math.max(40, Math.round((rect.height || canvas.height || 100) * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    var ctx = canvas.getContext('2d');
    if (!ctx) return;

    var pal = track.palette || ['#0447ff', '#ff4704', '#ff3d8b'];
    var c1 = hexToRgb(pal[0]);
    var c2 = hexToRgb(pal[1] || '#ff4704');
    var c3 = hexToRgb(pal[2] || '#ff3d8b');
    var t = phase || 0;
    var style = track.artStyle || 'berlin';

    // Warm obsidian film base
    var bg = ctx.createLinearGradient(0, 0, w, h);
    bg.addColorStop(0, '#12100e');
    bg.addColorStop(1, '#090807');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);

    if (style === 'berlin') {
      // Architectural wood-hall volumetric light shafts + concert stage depth
      var g1 = ctx.createRadialGradient(w * (0.28 + 0.05 * Math.sin(t)), h * 0.25, w * 0.02, w * 0.35, h * 0.4, w * 0.78);
      g1.addColorStop(0, 'rgba(' + c2[0] + ',' + c2[1] + ',' + c2[2] + ',0.72)');
      g1.addColorStop(0.45, 'rgba(' + c3[0] + ',' + c3[1] + ',' + c3[2] + ',0.24)');
      g1.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = g1;
      ctx.fillRect(0, 0, w, h);

      var g2 = ctx.createRadialGradient(w * (0.76 + 0.04 * Math.cos(t * 0.8)), h * 0.72, w * 0.02, w * 0.72, h * 0.65, w * 0.72);
      g2.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.68)');
      g2.addColorStop(0.55, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.16)');
      g2.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = g2;
      ctx.fillRect(0, 0, w, h);

      // Architectural vertical acoustic slats
      ctx.strokeStyle = 'rgba(247, 245, 242, 0.09)';
      ctx.lineWidth = Math.max(1, dpr * 0.7);
      for (var i = 1; i < 14; i++) {
        var x = (w / 14) * i;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, h);
        ctx.stroke();
      }
      // Subtle horizon stage beam
      ctx.fillStyle = 'rgba(247, 245, 242, 0.12)';
      ctx.fillRect(w * 0.08, h * 0.68, w * 0.84, Math.max(1, dpr));
    } else if (style === 'nordic') {
      // Icelandic twilight aurora gradient + minimalist basalt monoliths
      var ng = ctx.createRadialGradient(w * 0.52, h * 0.34, w * 0.04, w * 0.5, h * 0.45, w * 0.75);
      ng.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.78)');
      ng.addColorStop(0.42, 'rgba(' + c2[0] + ',' + c2[1] + ',' + c2[2] + ',0.35)');
      ng.addColorStop(0.75, 'rgba(' + c3[0] + ',' + c3[1] + ',' + c3[2] + ',0.18)');
      ng.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = ng;
      ctx.fillRect(0, 0, w, h);

      // Minimal architectural horizon & basalt columns
      ctx.fillStyle = 'rgba(11, 10, 9, 0.55)';
      ctx.fillRect(0, h * 0.66, w, h * 0.34);
      ctx.strokeStyle = 'rgba(247, 245, 242, 0.22)';
      ctx.lineWidth = Math.max(1, dpr * 0.8);
      ctx.beginPath();
      ctx.moveTo(0, h * 0.66);
      ctx.lineTo(w, h * 0.66);
      ctx.stroke();

      // Concentric acoustic halo
      ctx.strokeStyle = 'rgba(247, 245, 242, 0.16)';
      ctx.beginPath();
      ctx.arc(w * 0.5, h * 0.44, Math.min(w, h) * 0.24, 0, Math.PI * 2);
      ctx.stroke();
    } else if (style === 'saigon') {
      // Warm evening mist + golden studio light + modernist arch
      var sg = ctx.createRadialGradient(w * 0.35, h * 0.38, w * 0.03, w * 0.45, h * 0.5, w * 0.8);
      sg.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.78)');
      sg.addColorStop(0.45, 'rgba(' + c2[0] + ',' + c2[1] + ',' + c2[2] + ',0.32)');
      sg.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = sg;
      ctx.fillRect(0, 0, w, h);

      ctx.strokeStyle = 'rgba(253, 252, 252, 0.24)';
      ctx.lineWidth = Math.max(1, dpr);
      ctx.beginPath();
      ctx.arc(w * 0.5, h * 0.72, Math.min(w, h) * 0.42, Math.PI, 0);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(w * 0.5, h * 0.72, Math.min(w, h) * 0.28, Math.PI, 0);
      ctx.stroke();
    } else if (style === 'a24') {
      // Anamorphic cinema projection cone & crisp 35mm optical frame marks
      var ag = ctx.createLinearGradient(0, 0, w, h);
      ag.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.52)');
      ag.addColorStop(0.5, 'rgba(18, 16, 14, 0.82)');
      ag.addColorStop(1, 'rgba(' + c3[0] + ',' + c3[1] + ',' + c3[2] + ',0.45)');
      ctx.fillStyle = ag;
      ctx.fillRect(0, 0, w, h);

      // Horizontal anamorphic flare streak
      var flare = ctx.createLinearGradient(0, h * 0.5, w, h * 0.5);
      flare.addColorStop(0, 'rgba(255,255,255,0)');
      flare.addColorStop(0.5, 'rgba(255, 240, 224, 0.45)');
      flare.addColorStop(1, 'rgba(255,255,255,0)');
      ctx.fillStyle = flare;
      ctx.fillRect(0, h * 0.49, w, Math.max(2, dpr * 1.6));

      // Registration crop corners
      var pad = Math.min(w, h) * 0.14;
      var len = Math.min(w, h) * 0.1;
      ctx.strokeStyle = 'rgba(247, 245, 242, 0.32)';
      ctx.lineWidth = Math.max(1, dpr * 0.8);
      ctx.beginPath();
      ctx.moveTo(pad, pad + len); ctx.lineTo(pad, pad); ctx.lineTo(pad + len, pad);
      ctx.moveTo(w - pad - len, pad); ctx.lineTo(w - pad, pad); ctx.lineTo(w - pad, pad + len);
      ctx.moveTo(pad, h - pad - len); ctx.lineTo(pad, h - pad); ctx.lineTo(pad + len, h - pad);
      ctx.moveTo(w - pad - len, h - pad); ctx.lineTo(w - pad, h - pad); ctx.lineTo(w - pad, h - pad - len);
      ctx.stroke();
    } else if (style === 'field') {
      // Braun / Teenage Engineering matte hardware dot matrix + precision circles
      ctx.fillStyle = '#181715';
      ctx.fillRect(0, 0, w, h);
      var fg = ctx.createRadialGradient(w * 0.72, h * 0.32, w * 0.02, w * 0.72, h * 0.32, w * 0.55);
      fg.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.62)');
      fg.addColorStop(1, 'rgba(24, 23, 21, 0)');
      ctx.fillStyle = fg;
      ctx.fillRect(0, 0, w, h);

      // Precision speaker dot matrix
      ctx.fillStyle = 'rgba(247, 245, 242, 0.22)';
      var step = Math.max(8, Math.round(Math.min(w, h) * 0.095));
      var r = Math.max(1.1, dpr * 0.9);
      for (var gy = step; gy < h - step * 0.5; gy += step) {
        for (var gx = step; gx < w * 0.52; gx += step) {
          ctx.beginPath();
          ctx.arc(gx, gy, r, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      // Precision encoder ring
      ctx.strokeStyle = 'rgba(247, 245, 242, 0.45)';
      ctx.lineWidth = Math.max(1.2, dpr);
      ctx.beginPath();
      ctx.arc(w * 0.72, h * 0.52, Math.min(w, h) * 0.22, 0, Math.PI * 2);
      ctx.stroke();
    } else {
      // Tokyo Midnight: Cobalt/Rose bokeh + fine rain streaks
      var tg1 = ctx.createRadialGradient(w * 0.26, h * 0.36, 2, w * 0.26, h * 0.36, w * 0.55);
      tg1.addColorStop(0, 'rgba(' + c1[0] + ',' + c1[1] + ',' + c1[2] + ',0.72)');
      tg1.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = tg1;
      ctx.fillRect(0, 0, w, h);

      var tg2 = ctx.createRadialGradient(w * 0.78, h * 0.66, 2, w * 0.78, h * 0.66, w * 0.5);
      tg2.addColorStop(0, 'rgba(' + c2[0] + ',' + c2[1] + ',' + c2[2] + ',0.55)');
      tg2.addColorStop(1, 'rgba(11,10,9,0)');
      ctx.fillStyle = tg2;
      ctx.fillRect(0, 0, w, h);

      ctx.strokeStyle = 'rgba(247, 245, 242, 0.14)';
      ctx.lineWidth = Math.max(0.8, dpr * 0.6);
      for (var ri = 0; ri < 18; ri++) {
        var rx = ((ri * 37) % 100) / 100 * w;
        var ry = ((ri * 53) % 100) / 100 * h;
        ctx.beginPath();
        ctx.moveTo(rx, ry);
        ctx.lineTo(rx - w * 0.02, ry + h * 0.16);
        ctx.stroke();
      }
    }

    // Filmic gentle vignette
    var vig = ctx.createRadialGradient(w * 0.5, h * 0.5, Math.min(w, h) * 0.24, w * 0.5, h * 0.5, Math.max(w, h) * 0.78);
    vig.addColorStop(0, 'rgba(0,0,0,0)');
    vig.addColorStop(1, 'rgba(6,5,4,0.44)');
    ctx.fillStyle = vig;
    ctx.fillRect(0, 0, w, h);
  }

  // Live animated preview for Watch Hero Card
  function renderHeroPreview(nowSec, metrics) {
    var canvas = dom.heroPreviewCanvas;
    if (!canvas || uiState.view !== 'watch') return;
    var heroTrack = tracks[0];
    renderArtworkCanvas(canvas, heroTrack, nowSec * 0.55);

    var ctx = canvas.getContext('2d');
    if (!ctx) return;
    var w = canvas.width;
    var h = canvas.height;
    var energy = metrics ? (metrics.rms || 0.1) : 0.1;
    var beat = metrics ? (metrics.beatPulse || 0) : 0;

    // Sweeping warm anamorphic light beam synced gently with music
    var sweepX = w * (0.5 + 0.24 * Math.sin(nowSec * 0.35));
    var beam = ctx.createRadialGradient(sweepX, h * 0.44, w * 0.02, sweepX, h * 0.44, w * (0.42 + energy * 0.15 + beat * 0.08));
    beam.addColorStop(0, 'rgba(255, 245, 232, ' + (0.14 + energy * 0.14) + ')');
    beam.addColorStop(0.5, 'rgba(255, 71, 4, ' + (0.09 + beat * 0.10) + ')');
    beam.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.save();
    ctx.globalCompositeOperation = 'screen';
    ctx.fillStyle = beam;
    ctx.fillRect(0, 0, w, h);
    ctx.restore();

    // Minimal acoustic wave hairline across lower frame
    ctx.save();
    ctx.strokeStyle = 'rgba(247, 245, 242, 0.34)';
    ctx.lineWidth = Math.max(1.2, (window.devicePixelRatio || 1) * 0.9);
    ctx.beginPath();
    var midY = h * 0.52;
    var amp = h * (0.05 + energy * 0.12);
    for (var x = 0; x <= 64; x++) {
      var u = x / 64;
      var px = w * 0.12 + u * w * 0.76;
      var env = Math.sin(u * Math.PI);
      var py = midY + Math.sin(u * Math.PI * 6 + nowSec * 2.1) * amp * env;
      if (x === 0) ctx.moveTo(px, py);
      else ctx.lineTo(px, py);
    }
    ctx.stroke();
    ctx.restore();
  }

  // =========================================================================
  // 6. Dual-Atmosphere Optical Exposure Control
  // =========================================================================
  function setAtmosphere(mode, isManual) {
    var next = mode === 'cinema' ? 'cinema' : 'light';
    uiState.atmosphere = next;
    uiState.targetAtmosphereT = next === 'cinema' ? 1.0 : 0.0;
    if (isManual) {
      uiState.manualAtmospherePin = true;
    }
    document.documentElement.setAttribute('data-atmosphere', next);
    updateAtmosphereIndicators();
  }

  function toggleAtmosphereManual() {
    setAtmosphere(uiState.atmosphere === 'light' ? 'cinema' : 'light', true);
  }

  function updateAtmosphereIndicators() {
    var isCinema = uiState.atmosphere === 'cinema';
    if (dom.btnAtmoLight) dom.btnAtmoLight.classList.toggle('is-active', !isCinema);
    if (dom.btnAtmoCinema) dom.btnAtmoCinema.classList.toggle('is-active', isCinema);
    if (dom.stageAtmoLabel) {
      dom.stageAtmoLabel.textContent = isCinema ? 'Obsidian' : 'Editorial';
    }
    updateBreadcrumbs();
  }

  function showAppbarToast(msg) {
    if (!dom.appbarToast) return;
    dom.appbarToast.textContent = msg;
    dom.appbarToast.classList.add('is-visible');
    if (uiState.appbarToastTimer) clearTimeout(uiState.appbarToastTimer);
    uiState.appbarToastTimer = setTimeout(function () {
      if (dom.appbarToast) dom.appbarToast.classList.remove('is-visible');
    }, 2800);
  }

  function setEcoModeState(enabled, announce) {
    uiState.ecoMode = Boolean(enabled);
    if (dom.btnStageEco) {
      dom.btnStageEco.classList.toggle('is-active', uiState.ecoMode);
      dom.btnStageEco.setAttribute('aria-pressed', String(uiState.ecoMode));
    }
    if (dom.stageEcoLabel) dom.stageEcoLabel.textContent = uiState.ecoMode ? 'Eco 30' : '120Hz';
    if (dom.btnAppbarTelemetry) {
      dom.btnAppbarTelemetry.classList.toggle('is-eco', uiState.ecoMode);
      dom.btnAppbarTelemetry.setAttribute('aria-pressed', String(uiState.ecoMode));
    }
    var vis = visualsApi();
    if (vis && typeof vis.setEcoMode === 'function') vis.setEcoMode(uiState.ecoMode);
    updateAppbarTelemetry(getAudioStateSafe());
    if (announce) {
      showAppbarToast(uiState.ecoMode ? 'Eco · 30fps' : '120Hz');
    }
  }

  function updateAppbarTelemetry(audioState) {
    if (!dom.appbarTelemetryText) return;
    var tr = getCurrentTrack();
    var isCinemaStage = uiState.view === 'stage' && uiState.stageMode === 'cinema';
    var streamTag = isCinemaStage ? (tr && tr.shortCodec ? tr.shortCodec : '4K60 HDR') : 'OPUS 160K';
    var rateTag = uiState.ecoMode ? 'ECO' : '120Hz';
    dom.appbarTelemetryText.textContent = streamTag + ' · ' + rateTag;
    if (dom.btnAppbarTelemetry) {
      dom.btnAppbarTelemetry.classList.toggle('is-playing', Boolean(audioState && (audioState.isPlaying || audioState.micActive)));
    }
  }

  function toggleTheaterFocus() {
    if (!uiState.theaterFocus) {
      uiState.theaterFocus = true;
      uiState.preTheaterRailCollapsed = uiState.railCollapsed;
      uiState.preTheaterInspectorOpen = uiState.inspectorOpen;
      uiState.railCollapsed = true;
      dom.app.setAttribute('data-rail', 'collapsed');
      setInspectorOpen(false);
      if (uiState.view !== 'stage') {
        navigateTo('stage');
      }
      showAppbarToast('Theater Focus');
    } else {
      uiState.theaterFocus = false;
      uiState.railCollapsed = uiState.preTheaterRailCollapsed;
      dom.app.setAttribute('data-rail', uiState.railCollapsed ? 'collapsed' : 'expanded');
      if (uiState.preTheaterInspectorOpen) setInspectorOpen(true);
      showAppbarToast('Restored');
    }
  }

  function syncChromeRevealed() {
    if (!dom.app) return;
    dom.app.classList.toggle('is-chrome-revealed', Boolean(uiState.menubarOpen || uiState.commandOpen || uiState.aboutOpen));
  }

  function openAboutModal() {
    uiState.aboutOpen = true;
    closeMenubarPopover();
    closeCommandPalette();
    syncChromeRevealed();
    if (dom.aboutModal) dom.aboutModal.hidden = false;
  }

  function closeAboutModal() {
    if (!uiState.aboutOpen) return;
    uiState.aboutOpen = false;
    syncChromeRevealed();
    if (dom.aboutModal) dom.aboutModal.hidden = true;
  }

  // =========================================================================
  // 7. Navigation, Stage Morph & Visualizer Switching
  // =========================================================================
  function navigateTo(viewName, opts) {
    var options = opts || {};
    var valid = ['watch', 'listen', 'stage', 'library'];
    var target = valid.indexOf(viewName) >= 0 ? viewName : 'watch';
    var prev = uiState.view;

    uiState.view = target;
    dom.app.setAttribute('data-view', target);

    if (!options.fromHistory && target !== prev) {
      historyStack = historyStack.slice(0, historyPointer + 1);
      historyStack.push(target);
      historyPointer = historyStack.length - 1;
    }

    // Update views visibility
    ['watch', 'listen', 'stage', 'library'].forEach(function (v) {
      var el = document.getElementById('view-' + v);
      if (el) el.classList.toggle('is-active', v === target);
    });

    // Update rail nav pills
    var navBtns = document.querySelectorAll('.rail-nav-item');
    for (var i = 0; i < navBtns.length; i++) {
      navBtns[i].classList.toggle('is-active', navBtns[i].getAttribute('data-nav') === target);
    }

    // Dual-Atmosphere Automatic Optical Morph
    if (target === 'stage') {
      if (uiState.stageMode === 'cinema') {
        uiState.manualAtmospherePin = false;
        setAtmosphere('cinema', false);
      } else if (!uiState.manualAtmospherePin) {
        setAtmosphere('cinema', false);
      }
      syncStageCanvasMode();
    } else if (!uiState.manualAtmospherePin) {
      setAtmosphere('light', false);
    }

    if (target === 'library') {
      renderLibraryList();
    }

    updateHistoryButtons();
    updateBreadcrumbs();
  }

  function updateHistoryButtons() {
    if (dom.btnNavBack) dom.btnNavBack.disabled = historyPointer <= 0;
    if (dom.btnNavForward) dom.btnNavForward.disabled = historyPointer >= historyStack.length - 1;
  }

  function updateBreadcrumbs() {
    if (!dom.titlebarBreadcrumb) return;
    var tr = getCurrentTrack();
    var rootLabel = 'Watch';
    var subLabel = uiState.atmosphere === 'cinema' ? 'Obsidian' : 'Editorial';
    if (uiState.view === 'listen') {
      rootLabel = 'Listen';
      subLabel = 'Spheres';
    } else if (uiState.view === 'library') {
      rootLabel = 'Library';
      subLabel = 'Offline';
    } else if (uiState.view === 'stage') {
      if (uiState.stageMode === 'cinema') {
        rootLabel = 'Cinema';
        subLabel = (tr && tr.shortCodec) ? tr.shortCodec : '4K60';
      } else {
        var sc = VISUALIZER_SCENES.find(function (s) { return s.id === uiState.visualizer; });
        rootLabel = 'Audio Studio';
        subLabel = sc ? sc.label : 'Orb';
      }
    }
    dom.titlebarBreadcrumb.innerHTML =
      '<span class="crumb-root">' + escapeHtml(rootLabel) + '</span>' +
      '<span class="crumb-sep">·</span>' +
      '<span class="crumb-sub">' + escapeHtml(subLabel) + '</span>';
    updateAppbarTelemetry(getAudioStateSafe());
  }

  function setStageMode(mode, opts) {
    var options = opts || {};
    var next = mode === 'audio' ? 'audio' : 'cinema';
    uiState.stageMode = next;
    dom.app.setAttribute('data-stage-mode', next);

    if (dom.stageViewport) {
      dom.stageViewport.classList.toggle('stage-mode-cinema', next === 'cinema');
      dom.stageViewport.classList.toggle('stage-mode-audio', next === 'audio');
    }
    if (dom.btnStageCinema) dom.btnStageCinema.classList.toggle('is-active', next === 'cinema');
    if (dom.btnStageAudio) dom.btnStageAudio.classList.toggle('is-active', next === 'audio');
    if (dom.capsuleMorphLabel) {
      dom.capsuleMorphLabel.textContent = next === 'cinema' ? 'Audio' : 'Video';
    }

    if (next === 'cinema' && uiState.view === 'stage') {
      uiState.manualAtmospherePin = false;
      setAtmosphere('cinema', false);
    }

    if (options.openStage && uiState.view !== 'stage') {
      navigateTo('stage');
    } else {
      syncStageCanvasMode();
      updateBreadcrumbs();
    }
  }

  function morphVideoAudio() {
    if (uiState.view !== 'stage') {
      navigateTo('stage');
      setStageMode(uiState.stageMode === 'cinema' ? 'audio' : 'cinema');
      return;
    }
    setStageMode(uiState.stageMode === 'cinema' ? 'audio' : 'cinema');
  }

  function setVisualizerScene(sceneId, autoEnterAudio) {
    var valid = VISUALIZER_SCENES.some(function (s) { return s.id === sceneId; });
    var next = valid ? sceneId : 'orb';
    uiState.visualizer = next;

    var pills = document.querySelectorAll('.vis-pill');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle('is-active', pills[i].getAttribute('data-vis') === next);
    }

    if (dom.viewStage) {
      dom.viewStage.setAttribute('data-vis', next);
    }

    if (dom.kineticLyricsLayer) {
      var showLyrics = next === 'lyrics';
      dom.kineticLyricsLayer.classList.toggle('is-visible', showLyrics);
      dom.kineticLyricsLayer.setAttribute('aria-hidden', showLyrics ? 'false' : 'true');
    }

    if (autoEnterAudio) {
      if (uiState.view !== 'stage') navigateTo('stage');
      if (uiState.stageMode !== 'audio') setStageMode('audio');
    }

    syncStageCanvasMode();
    updateBreadcrumbs();
    if (next === 'lyrics') {
      updateSyncedLyricsUI(getAudioStateSafe().currentTime, true);
    }
  }

  function cycleVisualizerScene() {
    var idx = VISUALIZER_SCENES.findIndex(function (s) { return s.id === uiState.visualizer; });
    var next = VISUALIZER_SCENES[(idx + 1) % VISUALIZER_SCENES.length].id;
    setVisualizerScene(next, true);
  }

  function syncStageCanvasMode() {
    var vis = visualsApi();
    if (!vis) return;
    var mode = uiState.stageMode === 'cinema' ? 'cinema' : uiState.visualizer;
    if (typeof vis.setMode === 'function') {
      vis.setMode(mode);
    }
    var tr = getCurrentTrack();
    if (tr) {
      if (typeof vis.setPalette === 'function') vis.setPalette(tr.palette || ['#0447ff', '#ff4704', '#ff3d8b']);
      if (typeof vis.setTrackContext === 'function') vis.setTrackContext(tr);
    }
  }

  // =========================================================================
  // 8. Track Selection, Playback & SponsorBlock Auto-Skip
  // =========================================================================
  function selectTrackByIndex(idx, opts) {
    var options = opts || {};
    var safeIdx = ((idx % tracks.length) + tracks.length) % tracks.length;
    currentTrackIdx = safeIdx;
    var tr = tracks[safeIdx];
    uiState.lastSponsorSkippedKey = null;
    uiState.activeLyricIdx = -1;
    uiState.activeChapterIdx = -1;
    hideSponsorToast();

    // Track play history
    var histPos = uiState.playedHistoryIds.indexOf(tr.id);
    if (histPos >= 0) uiState.playedHistoryIds.splice(histPos, 1);
    uiState.playedHistoryIds.unshift(tr.id);

    var audio = audioApi();
    if (audio && typeof audio.loadTrack === 'function' && !tr.isLocalAlreadyLoaded) {
      audio.loadTrack({
        id: tr.id,
        title: tr.title,
        artist: tr.artist,
        bpm: tr.bpm,
        key: tr.key,
        mood: tr.mood,
        duration: tr.duration
      });
    }

    var vis = visualsApi();
    if (vis) {
      if (typeof vis.setPalette === 'function') vis.setPalette(tr.palette || ['#0447ff', '#ff4704', '#ff3d8b']);
      if (typeof vis.setTrackContext === 'function') vis.setTrackContext(tr);
    }

    if (options.autoPlay && audio && typeof audio.play === 'function') {
      audio.play();
    }

    if (options.openStage) {
      var targetStageMode = options.stageMode || (tr.type === 'video' ? 'cinema' : 'audio');
      setStageMode(targetStageMode, { openStage: true });
      if (options.visualizer) {
        setVisualizerScene(options.visualizer, true);
      }
    }

    syncTrackMetadataUI();
    renderInspectorQueue();
    renderInspectorChapters();
    renderSyncedLyricsDOM();
    if (uiState.view === 'library') renderLibraryList();
  }

  function selectTrackById(id, opts) {
    var idx = tracks.findIndex(function (t) { return t.id === id; });
    if (idx >= 0) selectTrackByIndex(idx, opts);
  }

  function syncTrackMetadataUI() {
    var tr = getCurrentTrack();
    if (!tr) return;

    if (dom.capsuleTitle) dom.capsuleTitle.textContent = tr.title;
    if (dom.capsuleArtist) dom.capsuleArtist.textContent = tr.artist;
    if (dom.capsuleCodec) dom.capsuleCodec.textContent = tr.shortCodec || 'OPUS';
    if (dom.timeDuration) dom.timeDuration.textContent = formatTime(tr.duration);

    if (dom.stageCinemaTitle) dom.stageCinemaTitle.textContent = tr.title;
    if (dom.stageCinemaArtist) dom.stageCinemaArtist.textContent = tr.artist + (tr.venue ? ' · ' + tr.venue : '');
    if (dom.stageAudioTitle) dom.stageAudioTitle.textContent = tr.title;
    if (dom.stageAudioArtist) dom.stageAudioArtist.textContent = tr.artist + (tr.venue ? ' · ' + tr.venue : '');
    if (dom.meterBpm) dom.meterBpm.textContent = String(tr.bpm || 96);

    if (dom.menubarTitle) dom.menubarTitle.textContent = tr.title;
    if (dom.menubarArtist) dom.menubarArtist.textContent = tr.artist;
    if (dom.menubarCodec) dom.menubarCodec.textContent = tr.codec || 'OPUS 160K';
    if (dom.menubarTimeDur) dom.menubarTimeDur.textContent = formatTime(tr.duration);

    if (dom.pipTitle) dom.pipTitle.textContent = tr.title;
    if (dom.pipArtist) dom.pipArtist.textContent = tr.artist;

    // Render mini artwork canvases
    renderArtworkCanvas(dom.capsuleArtCanvas, tr, 0.2);
    renderArtworkCanvas(dom.menubarArtCanvas, tr, 0.4);
    renderArtworkCanvas(dom.pipArtCanvas, tr, 0.6);

    // SponsorBlock badge visibility
    var hasSponsor = (tr.chapters || []).some(function (ch) { return ch.isSponsor; });
    if (dom.stageSponsorBadge) {
      dom.stageSponsorBadge.hidden = !hasSponsor;
      dom.stageSponsorBadge.innerHTML = uiState.sponsorBlockEnabled
        ? '<span class="sponsor-dot"></span><span>SponsorBlock</span>'
        : '<span class="sponsor-dot" style="opacity:0.3"></span><span>SponsorBlock Off</span>';
    }
  }

  function showSponsorToast(seg) {
    if (!dom.sponsorToast || !seg) return;
    var delta = Math.max(1, Math.round(seg.end - seg.start));
    uiState.sponsorUnskipTarget = seg.start;
    dom.sponsorToastText.textContent = 'SponsorBlock skipped ' + delta + 's segment';
    dom.sponsorToast.classList.add('is-visible');
    if (uiState.sponsorToastTimer) clearTimeout(uiState.sponsorToastTimer);
    uiState.sponsorToastTimer = setTimeout(hideSponsorToast, 5500);
  }

  function hideSponsorToast() {
    if (dom.sponsorToast) dom.sponsorToast.classList.remove('is-visible');
    if (uiState.sponsorToastTimer) {
      clearTimeout(uiState.sponsorToastTimer);
      uiState.sponsorToastTimer = null;
    }
  }

  function checkSponsorBlockAndChapters(currentTime, isPlaying) {
    var tr = getCurrentTrack();
    if (!tr || !tr.chapters || !tr.chapters.length) return;

    var foundIdx = 0;
    for (var i = 0; i < tr.chapters.length; i++) {
      var ch = tr.chapters[i];
      if (currentTime >= ch.start && currentTime < ch.end) {
        foundIdx = i;
        break;
      }
      if (currentTime >= ch.start) foundIdx = i;
    }

    var activeCh = tr.chapters[foundIdx];
    if (activeCh && activeCh.isSponsor && uiState.sponsorBlockEnabled && isPlaying && !uiState.isScrubbing) {
      var skipKey = tr.id + ':' + activeCh.start;
      if (uiState.lastSponsorSkippedKey !== skipKey) {
        uiState.lastSponsorSkippedKey = skipKey;
        var audio = audioApi();
        if (audio && typeof audio.seek === 'function') {
          audio.seek(Math.min(tr.duration - 0.5, activeCh.end + 0.1));
        }
        showSponsorToast(activeCh);
        return;
      }
    }

    if (foundIdx !== uiState.activeChapterIdx) {
      uiState.activeChapterIdx = foundIdx;
      if (dom.stageCinemaChapter && activeCh) {
        dom.stageCinemaChapter.textContent = activeCh.title;
      }
      var rows = dom.inspectorChaptersList ? dom.inspectorChaptersList.querySelectorAll('.chapter-row') : [];
      for (var r = 0; r < rows.length; r++) {
        rows[r].classList.toggle('is-active', r === foundIdx);
      }
    }
  }

  // =========================================================================
  // 9. Synced Lyrics DOM & Kinetic Centering
  // =========================================================================
  function renderSyncedLyricsDOM() {
    var tr = getCurrentTrack();
    var lines = (tr && tr.lyrics && tr.lyrics.length)
      ? tr.lyrics
      : [{ time: 0, text: 'Instrumental' }];

    // Stage Kinetic Lyrics
    if (dom.kineticLyricsTrack) {
      dom.kineticLyricsTrack.innerHTML = '';
      lines.forEach(function (line, idx) {
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'kinetic-line';
        btn.textContent = line.text;
        btn.setAttribute('data-lyric-idx', String(idx));
        btn.addEventListener('click', function () {
          var audio = audioApi();
          if (audio) {
            audio.seek(line.time);
            if (!getAudioStateSafe().isPlaying) audio.play();
          }
        });
        dom.kineticLyricsTrack.appendChild(btn);
      });
    }

    // Inspector Lyrics Timeline
    if (dom.inspectorLyricsList) {
      dom.inspectorLyricsList.innerHTML = '';
      lines.forEach(function (line, idx) {
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'insp-lyric-btn';
        btn.setAttribute('data-insp-lyric-idx', String(idx));
        btn.innerHTML =
          '<span class="insp-lyric-time">' + formatTime(line.time) + '</span>' +
          '<span>' + escapeHtml(line.text) + '</span>';
        btn.addEventListener('click', function () {
          var audio = audioApi();
          if (audio) {
            audio.seek(line.time);
            if (!getAudioStateSafe().isPlaying) audio.play();
          }
        });
        dom.inspectorLyricsList.appendChild(btn);
      });
    }

    uiState.activeLyricIdx = -1;
    updateSyncedLyricsUI(getAudioStateSafe().currentTime, true);
  }

  function updateSyncedLyricsUI(currentTime, forceCenter) {
    var tr = getCurrentTrack();
    var lines = (tr && tr.lyrics && tr.lyrics.length) ? tr.lyrics : [];
    if (!lines.length) return;

    var activeIdx = 0;
    for (var i = 0; i < lines.length; i++) {
      if (currentTime >= lines[i].time - 0.15) {
        activeIdx = i;
      } else {
        break;
      }
    }

    if (activeIdx === uiState.activeLyricIdx && !forceCenter) return;
    uiState.activeLyricIdx = activeIdx;

    // Update Kinetic Lyrics classes & center active line smoothly
    if (dom.kineticLyricsTrack && dom.kineticLyricsLayer) {
      var nodes = dom.kineticLyricsTrack.querySelectorAll('.kinetic-line');
      var activeNode = null;
      for (var k = 0; k < nodes.length; k++) {
        var dist = Math.abs(k - activeIdx);
        nodes[k].classList.toggle('is-active', dist === 0);
        nodes[k].classList.toggle('is-near', dist === 1);
        if (dist === 0) activeNode = nodes[k];
      }
      if (activeNode) {
        var layerH = dom.kineticLyricsLayer.clientHeight || 340;
        var trackH = dom.kineticLyricsTrack.offsetHeight || 340;
        var activeMid = activeNode.offsetTop + activeNode.offsetHeight * 0.5;
        var offsetY = (trackH * 0.5) - activeMid;
        // Clamp softly if needed so edge lines remain comfortably centered
        dom.kineticLyricsTrack.style.transform = 'translateY(' + Math.round(offsetY) + 'px)';
        void layerH;
      }
    }

    // Update Inspector Lyrics highlight
    if (dom.inspectorLyricsList) {
      var inspNodes = dom.inspectorLyricsList.querySelectorAll('.insp-lyric-btn');
      for (var j = 0; j < inspNodes.length; j++) {
        inspNodes[j].classList.toggle('is-active', j === activeIdx);
      }
      if (uiState.inspectorOpen && uiState.inspectorTab === 'lyrics' && inspNodes[activeIdx]) {
        inspNodes[activeIdx].scrollIntoView({ block: 'nearest', behavior: 'smooth' });
      }
    }
  }

  // =========================================================================
  // 10. Editorial Views Builders (Watch, Listen, Library, Rail)
  // =========================================================================
  function renderRailLists() {
    if (dom.railSubscriptions) {
      dom.railSubscriptions.innerHTML = '';
      SUBSCRIPTIONS.forEach(function (sub) {
        var li = document.createElement('li');
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'rail-sub-btn' + (uiState.activeChannelId === sub.id ? ' is-active' : '');
        btn.innerHTML =
          '<span class="sub-avatar">' + escapeHtml(sub.initials) + '</span>' +
          '<span class="sub-name">' + escapeHtml(sub.name) + '</span>' +
          (sub.unread ? '<span class="sub-unread-dot" aria-label="New session"></span>' : '');
        btn.addEventListener('click', function () {
          uiState.activeChannelId = sub.id;
          uiState.activePlaylistId = null;
          renderRailLists();
          selectTrackById(sub.trackId, { autoPlay: true, openStage: true });
        });
        li.appendChild(btn);
        dom.railSubscriptions.appendChild(li);
      });
    }

    if (dom.railPlaylists) {
      dom.railPlaylists.innerHTML = '';
      PLAYLISTS.forEach(function (pl) {
        var li = document.createElement('li');
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'rail-sub-btn' + (uiState.activePlaylistId === pl.id ? ' is-active' : '');
        btn.innerHTML =
          '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><line x1="4" y1="7" x2="20" y2="7"/><line x1="4" y1="12" x2="16" y2="12"/><line x1="4" y1="17" x2="12" y2="17"/></svg>' +
          '<span class="sub-name">' + escapeHtml(pl.name) + '</span>';
        btn.addEventListener('click', function () {
          uiState.activePlaylistId = pl.id;
          uiState.activeChannelId = null;
          renderRailLists();
          selectTrackById(pl.trackIds[0], { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
        });
        li.appendChild(btn);
        dom.railPlaylists.appendChild(li);
      });
    }
  }

  function renderWatchHome() {
    var filter = uiState.watchFilter;

    // 1. Continue Watching Filmstrip (3 curated video/session cards)
    if (dom.watchFilmstrip) {
      dom.watchFilmstrip.innerHTML = '';
      var filmTracks = tracks.filter(function (t) {
        if (filter === 'all') return t.resumeProgress > 0;
        return t.category === filter;
      }).slice(0, 3);
      if (!filmTracks.length) filmTracks = tracks.slice(0, 3);

      filmTracks.forEach(function (tr) {
        var card = document.createElement('article');
        card.className = 'film-card';
        var sponsorCh = (tr.chapters || []).find(function (c) { return c.isSponsor; });
        var chCount = (tr.chapters || []).length;
        var sponsorHtml = '';
        if (sponsorCh) {
          var leftPct = ((sponsorCh.start / tr.duration) * 100).toFixed(1);
          var widthPct = (((sponsorCh.end - sponsorCh.start) / tr.duration) * 100).toFixed(1);
          sponsorHtml = '<div class="film-sponsor-mark" style="left:' + leftPct + '%;width:' + widthPct + '%"></div>';
        }
        var progPct = Math.round((tr.resumeProgress || 0.18) * 100);

        card.innerHTML =
          '<div class="film-thumb-wrap">' +
            '<canvas class="film-thumb-canvas" width="480" height="270"></canvas>' +
            '<div class="film-thumb-badges">' +
              '<span class="thumb-mono-pill">' + (sponsorCh ? '<span class="sponsor-dot"></span>' : '') + chCount + ' CH</span>' +
              '<span class="thumb-mono-pill">' + formatTime(tr.duration) + '</span>' +
            '</div>' +
            '<div class="film-progress-track">' +
              '<div class="film-progress-fill" style="width:' + progPct + '%"></div>' +
              sponsorHtml +
            '</div>' +
          '</div>' +
          '<div class="film-card-body">' +
            '<h3 class="film-card-title">' + escapeHtml(tr.title) + '</h3>' +
            '<div class="film-card-meta">' +
              '<span>' + escapeHtml(tr.artist) + '</span>' +
              '<span class="mono-micro">' + escapeHtml(tr.shortCodec) + '</span>' +
            '</div>' +
          '</div>';

        var cv = card.querySelector('.film-thumb-canvas');
        renderArtworkCanvas(cv, tr, 0.35);

        card.addEventListener('click', function () {
          selectTrackById(tr.id, {
            autoPlay: true,
            openStage: true,
            stageMode: tr.type === 'video' ? 'cinema' : 'audio'
          });
        });
        dom.watchFilmstrip.appendChild(card);
      });
    }

    // 2. Asymmetric Curated Subscriptions (2-tier editorial rhythm, zero uniform grid)
    if (dom.watchAsymmetricGrid) {
      dom.watchAsymmetricGrid.innerHTML = '';
      var pool = tracks.filter(function (t) {
        return filter === 'all' ? true : t.category === filter;
      });
      if (pool.length < 4) pool = tracks.slice(1, 5);
      var rowItems = [
        pool[1] || tracks[1],
        pool[2] || tracks[2],
        pool[3] || tracks[3],
        pool[4] || tracks[4]
      ];

      // Row A: Wide Feature Card + Vertical Editorial Card
      var rowA = document.createElement('div');
      rowA.className = 'asym-row asym-row-a';
      rowA.appendChild(createEditorialFeatureCard(rowItems[0]));
      rowA.appendChild(createCompactEditorialCard(rowItems[1]));

      // Row B: Mirrored Vertical Card + Wide Feature Card
      var rowB = document.createElement('div');
      rowB.className = 'asym-row asym-row-b';
      rowB.appendChild(createCompactEditorialCard(rowItems[2]));
      rowB.appendChild(createEditorialFeatureCard(rowItems[3]));

      dom.watchAsymmetricGrid.appendChild(rowA);
      dom.watchAsymmetricGrid.appendChild(rowB);
    }
  }

  function createEditorialFeatureCard(tr) {
    var card = document.createElement('article');
    card.className = 'editorial-feature-card';
    card.innerHTML =
      '<div class="editorial-feature-art">' +
        '<canvas class="film-thumb-canvas" width="440" height="320"></canvas>' +
        '<div class="film-thumb-badges">' +
          '<span class="thumb-mono-pill">' + escapeHtml(tr.shortCodec) + '</span>' +
          '<span class="thumb-mono-pill">' + formatTime(tr.duration) + '</span>' +
        '</div>' +
      '</div>' +
      '<div class="editorial-feature-copy">' +
        '<div>' +
          '<span class="mono-kicker">' + escapeHtml(tr.artist) + '</span>' +
          '<h3 class="feature-headline" style="margin-top:6px">' + escapeHtml(tr.title) + '</h3>' +
          '<p class="feature-desc" style="margin-top:6px">' + escapeHtml(tr.blurb) + '</p>' +
        '</div>' +
        '<div class="card-action-row">' +
          '<button class="mini-pill-btn mini-pill-btn-solid js-watch-cinema" type="button">Cinema</button>' +
          '<button class="mini-pill-btn js-listen-studio" type="button">Audio Studio</button>' +
        '</div>' +
      '</div>';

    renderArtworkCanvas(card.querySelector('canvas'), tr, 0.7);
    card.querySelector('.js-watch-cinema').addEventListener('click', function (e) {
      e.stopPropagation();
      selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'cinema' });
    });
    card.querySelector('.js-listen-studio').addEventListener('click', function (e) {
      e.stopPropagation();
      selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
    });
    card.addEventListener('click', function () {
      selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: tr.type === 'video' ? 'cinema' : 'audio' });
    });
    return card;
  }

  function createCompactEditorialCard(tr) {
    var card = document.createElement('article');
    card.className = 'film-card';
    card.innerHTML =
      '<div class="film-thumb-wrap">' +
        '<canvas class="film-thumb-canvas" width="420" height="236"></canvas>' +
        '<div class="film-thumb-badges">' +
          '<span class="thumb-mono-pill">' + escapeHtml(tr.shortCodec) + '</span>' +
          '<span class="thumb-mono-pill">' + formatTime(tr.duration) + '</span>' +
        '</div>' +
      '</div>' +
      '<div class="film-card-body">' +
        '<h3 class="film-card-title">' + escapeHtml(tr.title) + '</h3>' +
        '<div class="film-card-meta">' +
          '<span>' + escapeHtml(tr.artist) + '</span>' +
          '<span class="mono-micro">' + escapeHtml(tr.views) + '</span>' +
        '</div>' +
      '</div>';

    renderArtworkCanvas(card.querySelector('canvas'), tr, 0.25);
    card.addEventListener('click', function () {
      selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: tr.type === 'video' ? 'cinema' : 'audio' });
    });
    return card;
  }

  function renderListenHome() {
    // 1. 4 Iconic ElevenLabs-Inspired Audio Sphere Quick Picks
    if (dom.listenSpheresGrid) {
      dom.listenSpheresGrid.innerHTML = '';
      miniOrbEntries = [];
      var sphereTracks = [tracks[2], tracks[5], tracks[0], tracks[1]];

      sphereTracks.forEach(function (tr, i) {
        var card = document.createElement('article');
        card.className = 'sphere-card';
        card.innerHTML =
          '<div class="sphere-stage">' +
            '<canvas class="mini-orb-canvas" width="260" height="240"></canvas>' +
            '<span class="sphere-play-overlay" aria-hidden="true">' +
              '<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><polygon points="7 4.5 20 12 7 19.5 7 4.5"/></svg>' +
            '</span>' +
          '</div>' +
          '<div class="sphere-info">' +
            '<div class="sphere-title">' + escapeHtml(tr.title) + '</div>' +
            '<div class="sphere-artist">' + escapeHtml(tr.artist) + '</div>' +
            '<div class="sphere-meta-row">' +
              '<span class="mono-micro">' + escapeHtml(tr.shortCodec) + '</span>' +
              '<span class="mono-micro">' + tr.bpm + ' BPM</span>' +
            '</div>' +
          '</div>';

        var orbCanvas = card.querySelector('.mini-orb-canvas');
        miniOrbEntries.push({
          canvas: orbCanvas,
          track: tr,
          phaseOffset: i * 1.45
        });

        card.addEventListener('click', function () {
          selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
        });
        dom.listenSpheresGrid.appendChild(card);
      });
    }

    // 2. Editorial Album & Session Shelf
    renderListenShelf();
  }

  function renderListenShelf() {
    if (!dom.listenShelfGrid) return;
    dom.listenShelfGrid.innerHTML = '';
    var filter = uiState.listenFilter;
    var list = tracks.filter(function (t) {
      if (filter === 'all') return true;
      if (filter === 'cinematic') return t.mood === 'berlin' || t.mood === 'cinema';
      if (filter === 'ambient') return t.mood === 'nordic' || t.mood === 'electronic';
      if (filter === 'lofi') return t.mood === 'indie' || t.mood === 'lofi';
      return true;
    });

    list.forEach(function (tr) {
      var card = document.createElement('article');
      card.className = 'album-card';
      card.innerHTML =
        '<div class="album-art-wrap"><canvas width="184" height="184"></canvas></div>' +
        '<div class="album-body">' +
          '<div class="album-title">' + escapeHtml(tr.title) + '</div>' +
          '<div class="album-artist">' + escapeHtml(tr.artist) + ' · ' + escapeHtml(tr.venue || '') + '</div>' +
          '<div class="album-bottom">' +
            '<span class="mono-micro">' + escapeHtml(tr.codec) + ' · ' + formatTime(tr.duration) + '</span>' +
            '<div class="card-action-row">' +
              '<button class="mini-pill-btn mini-pill-btn-solid js-album-play" type="button">Studio</button>' +
              '<button class="mini-pill-btn js-album-lyrics" type="button">Lyrics</button>' +
            '</div>' +
          '</div>' +
        '</div>';

      renderArtworkCanvas(card.querySelector('canvas'), tr, 0.5);
      card.querySelector('.js-album-play').addEventListener('click', function (e) {
        e.stopPropagation();
        selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
      });
      card.querySelector('.js-album-lyrics').addEventListener('click', function (e) {
        e.stopPropagation();
        selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'lyrics' });
      });
      card.addEventListener('click', function () {
        selectTrackById(tr.id, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'silk' });
      });
      dom.listenShelfGrid.appendChild(card);
    });
  }

  function renderLibraryList() {
    if (!dom.libraryTrackList) return;
    dom.libraryTrackList.innerHTML = '';

    var tab = uiState.libraryTab;
    var list = tracks.slice();
    if (tab === 'liked') {
      list = tracks.filter(function (t) { return t.liked; });
    } else if (tab === 'history') {
      list = uiState.playedHistoryIds
        .map(function (id) { return tracks.find(function (t) { return t.id === id; }); })
        .filter(Boolean);
    }

    var current = getCurrentTrack();

    list.forEach(function (tr) {
      var row = document.createElement('div');
      row.className = 'lib-row' + (current && current.id === tr.id ? ' is-current' : '');
      row.innerHTML =
        '<div class="lib-track-cell">' +
          '<div class="lib-mini-art"><canvas width="76" height="76"></canvas></div>' +
          '<div class="lib-track-info">' +
            '<div class="lib-track-title">' + escapeHtml(tr.title) + '</div>' +
            '<div class="lib-track-artist">' + escapeHtml(tr.artist) + '</div>' +
          '</div>' +
        '</div>' +
        '<span class="mono-micro">' + escapeHtml(tr.shortCodec || 'LOCAL') + '</span>' +
        '<span class="mono-micro">' + formatTime(tr.duration) + '</span>' +
        '<div class="lib-state-cell">' +
          '<span class="mono-micro">' + (tr.isLocal ? 'LOCAL' : 'CACHED') + '</span>' +
          '<button class="like-btn' + (tr.liked ? ' is-liked' : '') + '" type="button" title="Toggle Like" aria-label="Like">' +
            '<svg width="14" height="14" viewBox="0 0 24 24" fill="' + (tr.liked ? 'currentColor' : 'none') + '" stroke="currentColor" stroke-width="1.8"><path d="M12 20.5s-7.5-4.8-9.5-9.2C1.2 8.2 3.1 4.5 6.8 4.5c2 0 3.7 1.1 5.2 2.8 1.5-1.7 3.2-2.8 5.2-2.8 3.7 0 5.6 3.7 4.3 6.8-2 4.4-9.5 9.2-9.5 9.2Z"/></svg>' +
          '</button>' +
        '</div>';

      renderArtworkCanvas(row.querySelector('canvas'), tr, 0.3);
      row.querySelector('.like-btn').addEventListener('click', function (e) {
        e.stopPropagation();
        tr.liked = !tr.liked;
        renderLibraryList();
      });
      row.addEventListener('click', function () {
        selectTrackById(tr.id, {
          autoPlay: true,
          openStage: true,
          stageMode: tr.type === 'video' ? 'cinema' : 'audio'
        });
      });
      dom.libraryTrackList.appendChild(row);
    });
  }

  // =========================================================================
  // 11. Right Inspector Builders (Queue, Chapters, 10-Band EQ, Ambient)
  // =========================================================================
  function setInspectorOpen(open, tabName) {
    uiState.inspectorOpen = Boolean(open);
    dom.app.setAttribute('data-inspector', uiState.inspectorOpen ? 'open' : 'closed');
    if (dom.btnInspectorToggle) {
      dom.btnInspectorToggle.classList.toggle('is-active', uiState.inspectorOpen);
      dom.btnInspectorToggle.setAttribute('aria-expanded', String(uiState.inspectorOpen));
    }
    if (dom.btnCapsuleInspector) {
      dom.btnCapsuleInspector.classList.toggle('is-active', uiState.inspectorOpen);
    }
    if (tabName) {
      setInspectorTab(tabName);
    }
  }

  function setInspectorTab(tabName) {
    var valid = ['queue', 'lyrics', 'chapters', 'dsp', 'ambient'];
    var next = valid.indexOf(tabName) >= 0 ? tabName : 'queue';
    uiState.inspectorTab = next;

    var tabBtns = document.querySelectorAll('.insp-tab');
    for (var i = 0; i < tabBtns.length; i++) {
      tabBtns[i].classList.toggle('is-active', tabBtns[i].getAttribute('data-insp-tab') === next);
    }

    valid.forEach(function (t) {
      var panel = document.getElementById('insp-panel-' + t);
      if (panel) panel.classList.toggle('is-active', t === next);
    });
  }

  function renderInspectorQueue() {
    if (!dom.inspectorQueueList) return;
    dom.inspectorQueueList.innerHTML = '';
    if (dom.queueCount) dom.queueCount.textContent = tracks.length + ' TRACKS';

    tracks.forEach(function (tr, idx) {
      var item = document.createElement('button');
      item.type = 'button';
      item.className = 'queue-item' + (idx === currentTrackIdx ? ' is-current' : '');
      item.innerHTML =
        '<div class="queue-thumb"><canvas width="72" height="72"></canvas></div>' +
        '<div class="queue-info">' +
          '<div class="queue-title">' + escapeHtml(tr.title) + '</div>' +
          '<div class="queue-artist">' + escapeHtml(tr.artist) + '</div>' +
        '</div>' +
        '<span class="queue-dur">' + formatTime(tr.duration) + '</span>';

      renderArtworkCanvas(item.querySelector('canvas'), tr, idx * 0.4);
      item.addEventListener('click', function () {
        selectTrackByIndex(idx, { autoPlay: true });
      });
      dom.inspectorQueueList.appendChild(item);
    });
  }

  function renderInspectorChapters() {
    var tr = getCurrentTrack();
    if (!tr) return;
    if (dom.inspectorChaptersList) {
      dom.inspectorChaptersList.innerHTML = '';
      var chs = tr.chapters || [];
      if (dom.chaptersCount) dom.chaptersCount.textContent = String(chs.length);

      chs.forEach(function (ch, idx) {
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'chapter-row' + (idx === uiState.activeChapterIdx ? ' is-active' : '');
        btn.innerHTML =
          '<span class="chapter-time">' + formatTime(ch.start) + '</span>' +
          '<span class="chapter-title">' + escapeHtml(ch.title) + '</span>' +
          (ch.isSponsor ? '<span class="chapter-sponsor-tag">SPONSOR</span>' : '');
        btn.addEventListener('click', function () {
          var audio = audioApi();
          if (audio) {
            if (ch.isSponsor) uiState.lastSponsorSkippedKey = tr.id + ':' + ch.start;
            audio.seek(ch.start);
            if (!getAudioStateSafe().isPlaying) audio.play();
          }
        });
        dom.inspectorChaptersList.appendChild(btn);
      });
    }

    if (dom.inspectorTrackNotes) {
      dom.inspectorTrackNotes.innerHTML =
        '<p>' + escapeHtml(tr.blurb || 'Direct local high-resolution PCM stream.') + '</p>' +
        '<div class="notes-kv-grid">' +
          '<div class="notes-kv-item"><span class="notes-kv-key">CODEC</span><span class="notes-kv-val">' + escapeHtml(tr.codec || 'PCM') + '</span></div>' +
          '<div class="notes-kv-item"><span class="notes-kv-key">SAMPLE RATE</span><span class="notes-kv-val">' + escapeHtml(tr.sampleRate || '48 kHz') + '</span></div>' +
          '<div class="notes-kv-item"><span class="notes-kv-key">KEY / TEMPO</span><span class="notes-kv-val">' + escapeHtml((tr.key || '—') + ' · ' + (tr.bpm || 96) + ' BPM') + '</span></div>' +
          '<div class="notes-kv-item"><span class="notes-kv-key">LOUDNESS</span><span class="notes-kv-val">' + escapeHtml(tr.lufsTarget || '-14.0 LUFS') + '</span></div>' +
        '</div>';
    }
  }

  function buildEqSliders() {
    if (!dom.eqBandsContainer) return;
    dom.eqBandsContainer.innerHTML = '';

    EQ_LABELS.forEach(function (label, idx) {
      var col = document.createElement('div');
      col.className = 'eq-band-col';
      col.innerHTML =
        '<span class="eq-band-db" id="eq-db-' + idx + '">0</span>' +
        '<div class="eq-slider-slot">' +
          '<input class="eq-slider-input" id="eq-slider-' + idx + '" type="range" min="-12" max="12" step="0.5" value="0" aria-label="' + label + ' Hz gain">' +
        '</div>' +
        '<span class="eq-band-freq">' + label + '</span>';

      var input = col.querySelector('input');
      input.addEventListener('input', function () {
        var db = parseFloat(input.value) || 0;
        var audio = audioApi();
        if (audio && typeof audio.setEqBand === 'function') {
          audio.setEqBand(idx, db);
        }
        syncEqUI(getAudioStateSafe());
      });
      dom.eqBandsContainer.appendChild(col);
    });

    syncEqUI(getAudioStateSafe());
  }

  function syncEqUI(audioState) {
    var bands = (audioState && audioState.eqBands) ? audioState.eqBands : [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    var preset = (audioState && audioState.eqPreset) ? audioState.eqPreset : 'flat';

    // Update sliders + dB labels
    for (var i = 0; i < 10; i++) {
      var val = Number(bands[i] || 0);
      var sl = document.getElementById('eq-slider-' + i);
      var lbl = document.getElementById('eq-db-' + i);
      if (sl && Number(sl.value) !== val) sl.value = String(val);
      if (lbl) {
        lbl.textContent = (val > 0 ? '+' : '') + (Math.abs(val % 1) > 0.01 ? val.toFixed(1) : Math.round(val));
      }
    }

    // Update active preset pill
    var presetBtns = document.querySelectorAll('#eq-presets .eq-preset-pill');
    for (var p = 0; p < presetBtns.length; p++) {
      presetBtns[p].classList.toggle('is-active', presetBtns[p].getAttribute('data-eq-preset') === preset);
    }

    // Draw smooth SVG Catmull-Rom / cubic curve across the 10 bands
    drawEqCurveSvg(bands);
  }

  function drawEqCurveSvg(bands) {
    if (!dom.eqCurvePath || !dom.eqCurveFill || !dom.eqCurveNodes) return;
    var w = 300;
    var h = 92;
    var padX = 14;
    var padY = 10;
    var pts = [];

    for (var i = 0; i < 10; i++) {
      var x = padX + (i / 9) * (w - padX * 2);
      var norm = clamp(Number(bands[i] || 0), -12, 12) / 12; // -1..+1
      var y = (h * 0.5) - norm * (h * 0.5 - padY);
      pts.push({ x: x, y: y });
    }

    var d = 'M ' + pts[0].x.toFixed(1) + ' ' + pts[0].y.toFixed(1);
    for (var k = 0; k < pts.length - 1; k++) {
      var p0 = pts[k === 0 ? 0 : k - 1];
      var p1 = pts[k];
      var p2 = pts[k + 1];
      var p3 = pts[k + 2 < pts.length ? k + 2 : k + 1];

      var cp1x = p1.x + (p2.x - p0.x) / 6;
      var cp1y = clamp(p1.y + (p2.y - p0.y) / 6, 4, h - 4);
      var cp2x = p2.x - (p3.x - p1.x) / 6;
      var cp2y = clamp(p2.y - (p3.y - p1.y) / 6, 4, h - 4);
      d += ' C ' + cp1x.toFixed(1) + ' ' + cp1y.toFixed(1) + ', ' + cp2x.toFixed(1) + ' ' + cp2y.toFixed(1) + ', ' + p2.x.toFixed(1) + ' ' + p2.y.toFixed(1);
    }

    dom.eqCurvePath.setAttribute('d', d);
    var fillD = d + ' L ' + pts[9].x.toFixed(1) + ' ' + (h * 0.5).toFixed(1) + ' L ' + pts[0].x.toFixed(1) + ' ' + (h * 0.5).toFixed(1) + ' Z';
    dom.eqCurveFill.setAttribute('d', fillD);

    var circles = '';
    for (var n = 0; n < pts.length; n++) {
      circles += '<circle class="eq-curve-node" cx="' + pts[n].x.toFixed(1) + '" cy="' + pts[n].y.toFixed(1) + '" r="2.7"/>';
    }
    dom.eqCurveNodes.innerHTML = circles;
  }

  // =========================================================================
  // 12. Interactive Waveform Scrubbing (Capsule + Menu Bar + PiP)
  // =========================================================================
  function bindWaveformScrubber(canvas, tooltipEl) {
    if (!canvas) return;

    function progressFromPointer(e) {
      var rect = canvas.getBoundingClientRect();
      if (!rect.width) return 0;
      return clamp((e.clientX - rect.left) / rect.width, 0, 1);
    }

    function updateTooltip(prog) {
      if (!tooltipEl) return;
      var tr = getCurrentTrack();
      var dur = getAudioStateSafe().duration || (tr ? tr.duration : 240);
      var sec = prog * dur;
      var label = formatTime(sec);

      if (tr && tr.chapters && tr.chapters.length) {
        var ch = tr.chapters.find(function (c) { return sec >= c.start && sec < c.end; }) || tr.chapters[tr.chapters.length - 1];
        if (ch) {
          label += ' · ' + (ch.isSponsor ? '[Sponsor] ' : '') + ch.title;
        }
      }
      tooltipEl.textContent = label;
      tooltipEl.style.left = clamp(prog * 100, 12, 88) + '%';
      tooltipEl.classList.add('is-visible');
      tooltipEl.setAttribute('aria-hidden', 'false');
    }

    function hideTooltip() {
      if (!tooltipEl) return;
      tooltipEl.classList.remove('is-visible');
      tooltipEl.setAttribute('aria-hidden', 'true');
    }

    function seekToProgress(prog) {
      var audio = audioApi();
      var dur = getAudioStateSafe().duration || getCurrentTrack().duration || 240;
      if (audio && typeof audio.seek === 'function') {
        audio.seek(prog * dur);
      }
    }

    canvas.addEventListener('pointerdown', function (e) {
      uiState.isScrubbing = true;
      try { canvas.setPointerCapture(e.pointerId); } catch (err) {}
      var p = progressFromPointer(e);
      if (canvas === dom.capsuleWaveform) uiState.hoverProgress = p;
      seekToProgress(p);
      updateTooltip(p);
    });

    canvas.addEventListener('pointermove', function (e) {
      var p = progressFromPointer(e);
      if (canvas === dom.capsuleWaveform) uiState.hoverProgress = p;
      updateTooltip(p);
      if (uiState.isScrubbing) {
        seekToProgress(p);
      }
    });

    canvas.addEventListener('pointerup', function (e) {
      if (uiState.isScrubbing) {
        uiState.isScrubbing = false;
        try { canvas.releasePointerCapture(e.pointerId); } catch (err) {}
      }
    });

    canvas.addEventListener('pointerleave', function () {
      if (!uiState.isScrubbing) {
        if (canvas === dom.capsuleWaveform) uiState.hoverProgress = null;
        hideTooltip();
      }
    });
  }

  // =========================================================================
  // 13. Command Palette (⌘K) — Live Search & Actions
  // =========================================================================
  function getCommandItems(query) {
    var q = String(query || '').trim().toLowerCase();
    var items = [];

    // Curated & Local Tracks
    tracks.forEach(function (tr, idx) {
      var hay = (tr.title + ' ' + tr.artist + ' ' + (tr.codec || '') + ' ' + (tr.venue || '')).toLowerCase();
      if (!q || hay.indexOf(q) >= 0) {
        items.push({
          group: 'SESSIONS & TRACKS',
          title: tr.title,
          sub: tr.artist + ' · ' + (tr.shortCodec || 'OPUS') + ' · ' + formatTime(tr.duration),
          tag: tr.type === 'video' ? 'CINEMA' : 'STUDIO',
          run: function () {
            selectTrackByIndex(idx, {
              autoPlay: true,
              openStage: true,
              stageMode: tr.type === 'video' ? 'cinema' : 'audio'
            });
          }
        });
      }
    });

    // Actions
    var actions = [
      { title: 'Switch Video / Audio', sub: 'Stage', tag: 'M', run: function () { morphVideoAudio(); } },
      { title: 'Visualizer: Orb', sub: 'Audio Studio', tag: 'V', run: function () { setVisualizerScene('orb', true); } },
      { title: 'Visualizer: Silk', sub: 'Audio Studio', tag: 'SILK', run: function () { setVisualizerScene('silk', true); } },
      { title: 'Visualizer: Contour', sub: 'Audio Studio', tag: 'CONTOUR', run: function () { setVisualizerScene('contour', true); } },
      { title: 'Visualizer: Lyrics', sub: 'Audio Studio', tag: 'LYRICS', run: function () { setVisualizerScene('lyrics', true); } },
      { title: 'Switch Light / Cinema', sub: 'Atmosphere', tag: 'L', run: function () { toggleAtmosphereManual(); } },
      { title: 'Equalizer', sub: 'Inspector', tag: 'I', run: function () { setInspectorOpen(true, 'dsp'); } },
      { title: 'Ambient Soundscape', sub: 'Vinyl · Rain · Brown Noise', tag: 'AMBIENT', run: function () { setInspectorOpen(true, 'ambient'); } },
      { title: 'Mini-Player', sub: 'Picture-in-Picture', tag: 'P', run: function () { togglePip(); } },
      { title: 'Open Local Audio File', sub: 'MP3 · WAV · FLAC · OGG', tag: 'FILE', run: function () { if (dom.localAudioInput) dom.localAudioInput.click(); } },
      { title: 'Microphone Input', sub: 'Live audio input', tag: 'MIC', run: function () { triggerMicToggle(); } },
      { title: 'About Zeflux', sub: 'v0.1.0', tag: 'ABOUT', run: function () { openAboutModal(); } },
      { title: 'Watch', sub: 'Home', tag: 'WATCH', run: function () { navigateTo('watch'); } },
      { title: 'Listen', sub: 'Home', tag: 'LISTEN', run: function () { navigateTo('listen'); } }
    ];

    actions.forEach(function (act) {
      var hay = (act.title + ' ' + act.sub + ' ' + act.tag).toLowerCase();
      if (!q || hay.indexOf(q) >= 0) {
        items.push({
          group: 'ACTIONS',
          title: act.title,
          sub: act.sub,
          tag: act.tag,
          run: act.run
        });
      }
    });

    return items;
  }

  function openCommandPalette() {
    uiState.commandOpen = true;
    uiState.commandSelectedIdx = 0;
    closeMenubarPopover();
    syncChromeRevealed();
    if (dom.commandModal) dom.commandModal.hidden = false;
    if (dom.commandInput) {
      dom.commandInput.value = '';
      renderCommandResults('');
      setTimeout(function () { dom.commandInput.focus(); }, 10);
    }
  }

  function closeCommandPalette() {
    uiState.commandOpen = false;
    syncChromeRevealed();
    if (dom.commandModal) dom.commandModal.hidden = true;
  }

  var currentCommandList = [];

  function renderCommandResults(query) {
    if (!dom.commandResults) return;
    currentCommandList = getCommandItems(query);
    if (uiState.commandSelectedIdx >= currentCommandList.length) {
      uiState.commandSelectedIdx = 0;
    }

    dom.commandResults.innerHTML = '';
    if (!currentCommandList.length) {
      dom.commandResults.innerHTML = '<div class="cmd-group-label">No matching sessions or commands</div>';
      return;
    }

    var lastGroup = '';
    currentCommandList.forEach(function (item, idx) {
      if (item.group !== lastGroup) {
        lastGroup = item.group;
        var gl = document.createElement('div');
        gl.className = 'cmd-group-label';
        gl.textContent = item.group;
        dom.commandResults.appendChild(gl);
      }

      var btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'cmd-item' + (idx === uiState.commandSelectedIdx ? ' is-selected' : '');
      btn.setAttribute('role', 'option');
      btn.innerHTML =
        '<div class="cmd-item-main">' +
          '<div>' +
            '<div class="cmd-item-title">' + escapeHtml(item.title) + '</div>' +
            '<div class="cmd-item-sub">' + escapeHtml(item.sub) + '</div>' +
          '</div>' +
        '</div>' +
        '<span class="cmd-item-tag">' + escapeHtml(item.tag) + '</span>';

      btn.addEventListener('mouseenter', function () {
        uiState.commandSelectedIdx = idx;
        highlightCommandSelection();
      });
      btn.addEventListener('click', function () {
        closeCommandPalette();
        item.run();
      });
      dom.commandResults.appendChild(btn);
    });
  }

  function highlightCommandSelection() {
    if (!dom.commandResults) return;
    var items = dom.commandResults.querySelectorAll('.cmd-item');
    for (var i = 0; i < items.length; i++) {
      items[i].classList.toggle('is-selected', i === uiState.commandSelectedIdx);
    }
    if (items[uiState.commandSelectedIdx]) {
      items[uiState.commandSelectedIdx].scrollIntoView({ block: 'nearest' });
    }
  }

  // =========================================================================
  // 14. Menu Bar Popover & Draggable Floating PiP Mini-Player
  // =========================================================================
  function toggleMenubarPopover() {
    uiState.menubarOpen = !uiState.menubarOpen;
    syncChromeRevealed();
    if (dom.menubarPopover) dom.menubarPopover.hidden = !uiState.menubarOpen;
    if (dom.btnMenubarTrigger) {
      dom.btnMenubarTrigger.classList.toggle('is-active', uiState.menubarOpen);
      dom.btnMenubarTrigger.setAttribute('aria-expanded', String(uiState.menubarOpen));
    }
    if (uiState.menubarOpen) {
      renderArtworkCanvas(dom.menubarArtCanvas, getCurrentTrack(), 0.4);
    }
  }

  function closeMenubarPopover() {
    if (!uiState.menubarOpen) return;
    uiState.menubarOpen = false;
    syncChromeRevealed();
    if (dom.menubarPopover) dom.menubarPopover.hidden = true;
    if (dom.btnMenubarTrigger) {
      dom.btnMenubarTrigger.classList.remove('is-active');
      dom.btnMenubarTrigger.setAttribute('aria-expanded', 'false');
    }
  }

  function togglePip(forceState) {
    uiState.pipOpen = typeof forceState === 'boolean' ? forceState : !uiState.pipOpen;
    if (dom.pipPlayer) dom.pipPlayer.hidden = !uiState.pipOpen;
    if (dom.btnPipToggle) dom.btnPipToggle.classList.toggle('is-active', uiState.pipOpen);
    if (dom.btnCapsulePip) dom.btnCapsulePip.classList.toggle('is-active', uiState.pipOpen);
    if (uiState.pipOpen) {
      renderArtworkCanvas(dom.pipArtCanvas, getCurrentTrack(), 0.6);
    }
  }

  function initPipDrag() {
    var handle = dom.pipDragHandle;
    var box = dom.pipPlayer;
    if (!handle || !box) return;

    var dragging = false;
    var startX = 0, startY = 0, origLeft = 0, origTop = 0;

    handle.addEventListener('pointerdown', function (e) {
      if (e.target.closest('button')) return;
      dragging = true;
      var rect = box.getBoundingClientRect();
      startX = e.clientX;
      startY = e.clientY;
      origLeft = rect.left;
      origTop = rect.top;
      box.style.right = 'auto';
      box.style.bottom = 'auto';
      box.style.left = origLeft + 'px';
      box.style.top = origTop + 'px';
      try { handle.setPointerCapture(e.pointerId); } catch (err) {}
    });

    handle.addEventListener('pointermove', function (e) {
      if (!dragging) return;
      var nextLeft = clamp(origLeft + (e.clientX - startX), 12, window.innerWidth - box.offsetWidth - 12);
      var nextTop = clamp(origTop + (e.clientY - startY), 54, window.innerHeight - box.offsetHeight - 12);
      box.style.left = nextLeft + 'px';
      box.style.top = nextTop + 'px';
    });

    handle.addEventListener('pointerup', function (e) {
      if (!dragging) return;
      dragging = false;
      try { handle.releasePointerCapture(e.pointerId); } catch (err) {}
    });
  }

  // =========================================================================
  // 15. Local Audio File Import & Live Mic FFT
  // =========================================================================
  function handleLocalAudioFile(file) {
    if (!file) return;
    var audio = audioApi();
    if (!audio || typeof audio.loadAudioFile !== 'function') return;

    audio.loadAudioFile(file).then(function (info) {
      var newTrack = {
        id: (info.track && info.track.id) || ('local-' + Date.now()),
        title: info.title || file.name,
        artist: info.artist || 'Local Audio',
        venue: '',
        type: 'audio',
        category: 'studio',
        mood: 'local',
        bpm: 108,
        key: 'PCM',
        duration: info.duration || 180,
        resumeProgress: 0,
        codec: (info.format || 'PCM') + ' · ' + Math.round((info.sampleRate || 48000) / 1000) + 'KHZ',
        shortCodec: info.format || 'LOCAL',
        sampleRate: Math.round((info.sampleRate || 48000) / 1000) + ' kHz',
        lufsTarget: '-14.0 LUFS',
        views: 'Local File',
        liked: false,
        cached: true,
        isLocal: true,
        isLocalAlreadyLoaded: true,
        artStyle: 'field',
        palette: ['#0447ff', '#ff4704', '#ff3d8b'],
        blurb: '',
        peaks: info.peaks || generateWaveform(99, 'electronic'),
        chapters: [makeChapter(0, info.duration || 180, info.title || file.name, false, info.duration || 180)],
        lyrics: []
      };
      tracks.unshift(newTrack);
      selectTrackByIndex(0, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
      newTrack.isLocalAlreadyLoaded = false;
      renderLibraryList();
    }).catch(function (err) {
      console.warn('[Zeflux] Local audio load error:', err);
    });
  }

  function triggerMicToggle() {
    var audio = audioApi();
    if (!audio || typeof audio.toggleMic !== 'function') return;
    audio.toggleMic().then(function (active) {
      syncAudioStateToUI(getAudioStateSafe());
      if (active) {
        setStageMode('audio', { openStage: true });
      }
    });
  }

  function initDragAndDrop() {
    var dragDepth = 0;
    window.addEventListener('dragenter', function (e) {
      if (e.dataTransfer && e.dataTransfer.types && Array.prototype.indexOf.call(e.dataTransfer.types, 'Files') >= 0) {
        e.preventDefault();
        dragDepth++;
        if (dom.dropOverlay) dom.dropOverlay.classList.add('is-visible');
      }
    });
    window.addEventListener('dragover', function (e) {
      if (dragDepth > 0) e.preventDefault();
    });
    window.addEventListener('dragleave', function () {
      dragDepth = Math.max(0, dragDepth - 1);
      if (dragDepth === 0 && dom.dropOverlay) dom.dropOverlay.classList.remove('is-visible');
    });
    window.addEventListener('drop', function (e) {
      e.preventDefault();
      dragDepth = 0;
      if (dom.dropOverlay) dom.dropOverlay.classList.remove('is-visible');
      var file = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
      if (file) handleLocalAudioFile(file);
    });
  }

  // =========================================================================
  // 16. Audio State -> UI Synchronization
  // =========================================================================
  function syncAudioStateToUI(state) {
    if (!state) return;
    var playing = Boolean(state.isPlaying);
    var mic = Boolean(state.micActive);

    // Play/Pause icons (Capsule, Menu Bar, PiP)
    togglePlayIcons(dom.iconPlay, dom.iconPause, playing);
    togglePlayIcons(dom.mbIconPlay, dom.mbIconPause, playing);
    togglePlayIcons(dom.pipIconPlay, dom.pipIconPause, playing);

    if (dom.btnPlayPause) {
      dom.btnPlayPause.setAttribute('aria-label', playing ? 'Pause' : 'Play');
    }
    if (dom.railSignalDot) {
      dom.railSignalDot.classList.toggle('is-playing', playing || mic);
    }
    if (dom.app) {
      dom.app.classList.toggle('is-audio-playing', playing || mic);
    }
    if (dom.railStageBadge) {
      dom.railStageBadge.classList.toggle('is-playing', playing || mic);
      dom.railStageBadge.textContent = mic ? 'MIC' : (playing ? 'LIVE' : 'IDLE');
    }

    // Mic buttons
    if (dom.btnRailMic) {
      dom.btnRailMic.classList.toggle('is-live', mic);
      dom.btnRailMic.setAttribute('aria-pressed', String(mic));
    }
    if (dom.btnLibMic) {
      dom.btnLibMic.classList.toggle('is-live', mic);
    }

    // Volume & Mute icon (SVGElement requires toggleAttribute('hidden') + style.display)
    var vol = typeof state.volume === 'number' ? state.volume : 0.82;
    if (dom.volumeSlider && Math.abs(Number(dom.volumeSlider.value) - vol) > 0.02) {
      dom.volumeSlider.value = String(vol);
    }
    var muted = vol <= 0.005;
    setSvgHidden(dom.iconVolOn, muted);
    setSvgHidden(dom.iconVolOff, !muted);
    if (dom.btnCommandPill) {
      dom.btnCommandPill.classList.toggle('is-signal-live', playing || mic);
    }
    updateAppbarTelemetry(state);

    // Crossfade & LUFS
    if (dom.crossfadeVal && typeof state.crossfadeSec === 'number') {
      dom.crossfadeVal.textContent = state.crossfadeSec.toFixed(1) + 's';
    }
    if (dom.toggleLufs && typeof state.loudnessNorm === 'boolean') {
      dom.toggleLufs.checked = state.loudnessNorm;
    }

    // EQ sync
    syncEqUI(state);

    // Ambient soundscape readouts
    if (state.ambient) {
      var vPct = Math.round((state.ambient.vinyl || 0) * 100);
      var rPct = Math.round((state.ambient.rain || 0) * 100);
      var bPct = Math.round((state.ambient.brown || 0) * 100);
      if (dom.ambVinylVal) dom.ambVinylVal.textContent = vPct + '%';
      if (dom.ambRainVal) dom.ambRainVal.textContent = rPct + '%';
      if (dom.ambBrownVal) dom.ambBrownVal.textContent = bPct + '%';
      if (dom.ambientActiveBadge) {
        var anyAmb = vPct > 0 || rPct > 0 || bPct > 0;
        dom.ambientActiveBadge.textContent = anyAmb ? 'ON' : 'OFF';
      }
    }

    // Sleep timer pills & live countdown
    var sleepMins = state.sleepTimerMins || 0;
    var sleepBtns = document.querySelectorAll('#sleep-timer-pills .eq-preset-pill');
    for (var s = 0; s < sleepBtns.length; s++) {
      sleepBtns[s].classList.toggle('is-active', Number(sleepBtns[s].getAttribute('data-sleep')) === sleepMins);
    }
    if (dom.sleepTimerStatus) {
      dom.sleepTimerStatus.textContent = sleepMins > 0 && state.sleepTimerRemainingSec > 0
        ? formatTime(state.sleepTimerRemainingSec)
        : 'OFF';
    }
  }

  function setSvgHidden(el, shouldHide) {
    if (!el) return;
    el.toggleAttribute('hidden', Boolean(shouldHide));
    el.style.display = shouldHide ? 'none' : '';
  }

  function togglePlayIcons(playEl, pauseEl, isPlaying) {
    setSvgHidden(playEl, isPlaying);
    setSvgHidden(pauseEl, !isPlaying);
  }

  // =========================================================================
  // 17. Master 60–120Hz Animation Loop (Atmosphere Morph, Aura, Scrubber, Orbs)
  // =========================================================================
  function tickFrame(nowPerf) {
    var dt = clamp((nowPerf - lastFramePerf) / 1000, 0.001, 0.1);
    lastFramePerf = nowPerf;
    var nowSec = nowPerf * 0.001;

    // FPS counter (updated twice per second)
    fpsFrames++;
    if (nowPerf - fpsLastPerf >= 500) {
      measuredFps = Math.round((fpsFrames * 1000) / (nowPerf - fpsLastPerf));
      fpsFrames = 0;
      fpsLastPerf = nowPerf;
    }

    // Smoothly interpolate atmosphereT toward target (520ms optical feel)
    var diffAtmo = uiState.targetAtmosphereT - uiState.atmosphereT;
    if (Math.abs(diffAtmo) > 0.001) {
      uiState.atmosphereT += diffAtmo * (1 - Math.exp(-dt * 7.2));
    } else {
      uiState.atmosphereT = uiState.targetAtmosphereT;
    }

    var vis = visualsApi();
    if (vis && typeof vis.setAtmosphere === 'function') {
      vis.setAtmosphere(uiState.atmosphereT);
    }

    var state = getAudioStateSafe();
    var metrics = getMetricsSafe();
    var tr = getCurrentTrack();

    // Timecode updates (tabular-nums)
    var curStr = formatTime(state.currentTime);
    if (dom.timeCurrent && dom.timeCurrent.textContent !== curStr) {
      dom.timeCurrent.textContent = curStr;
    }
    if (uiState.menubarOpen && dom.menubarTimeCur) {
      dom.menubarTimeCur.textContent = curStr;
    }
    if (state.sleepTimerMins > 0 && dom.sleepTimerStatus) {
      dom.sleepTimerStatus.textContent = formatTime(state.sleepTimerRemainingSec);
    }

    // SponsorBlock auto-skip & active chapter check
    checkSponsorBlockAndChapters(state.currentTime, state.isPlaying);

    // Synced lyrics & vocal RMS micro-scale (1.0 -> 1.036)
    updateSyncedLyricsUI(state.currentTime, false);
    if (uiState.view === 'stage' && uiState.stageMode === 'audio' && uiState.visualizer === 'lyrics' && dom.kineticLyricsTrack) {
      var vocalScale = 1 + clamp(metrics.vocal || 0, 0, 1) * 0.036;
      dom.kineticLyricsTrack.style.setProperty('--vocal-scale', vocalScale.toFixed(4));
    }

    // Stage Live Telemetry & Acoustic Micro-Meters
    if (uiState.view === 'stage') {
      if (dom.stageTelemetryPill) {
        var lufs = typeof state.lufsEstimate === 'number' ? state.lufsEstimate.toFixed(1) : '-14.0';
        var codecBadge = uiState.stageMode === 'cinema' ? (tr.shortCodec || '4K60') : 'OPUS 160K';
        dom.stageTelemetryPill.textContent = codecBadge + ' · ' + lufs + ' LUFS · ' + measuredFps + ' FPS';
      }
      if (uiState.stageMode === 'audio') {
        if (dom.meterSub) dom.meterSub.textContent = (metrics.subBass || 0).toFixed(2);
        if (dom.meterVocal) dom.meterVocal.textContent = (metrics.vocal || 0).toFixed(2);
      }

      // Live Ambient Cinema Aura CSS radial bloom driven by ZefluxVisuals.getAmbientGlowColor()
      if (dom.stageAuraLayer) {
        var glowRgb = (vis && typeof vis.getAmbientGlowColor === 'function')
          ? vis.getAmbientGlowColor()
          : hexToRgb((tr.palette && tr.palette[0]) || '#0447ff');
        var secRgb = hexToRgb((tr.palette && tr.palette[1]) || '#ff4704');
        var auraOp = uiState.atmosphereT * (uiState.stageMode === 'cinema' ? 0.96 : 0.44);
        var auraScale = 1 + (metrics.subBass || 0) * 0.055 + (metrics.beatPulse || 0) * 0.025;

        dom.stageAuraLayer.style.setProperty('--aura-r', String(Math.round(glowRgb[0] || 20)));
        dom.stageAuraLayer.style.setProperty('--aura-g', String(Math.round(glowRgb[1] || 58)));
        dom.stageAuraLayer.style.setProperty('--aura-b', String(Math.round(glowRgb[2] || 196)));
        dom.stageAuraLayer.style.setProperty('--aura-r2', String(secRgb[0]));
        dom.stageAuraLayer.style.setProperty('--aura-g2', String(secRgb[1]));
        dom.stageAuraLayer.style.setProperty('--aura-b2', String(secRgb[2]));
        dom.stageAuraLayer.style.setProperty('--aura-opacity', auraOp.toFixed(3));
        dom.stageAuraLayer.style.setProperty('--aura-scale', auraScale.toFixed(4));
      }
    }

    // Rail reactive chromatic signal dot subtle scale with beat
    if (dom.railSignalDot && (state.isPlaying || state.micActive)) {
      var dotScale = 1 + (metrics.beatPulse || 0) * 0.32 + (metrics.rms || 0) * 0.14;
      dom.railSignalDot.style.transform = 'scale(' + dotScale.toFixed(3) + ')';
    } else if (dom.railSignalDot) {
      dom.railSignalDot.style.transform = 'scale(1)';
    }

    // Tactile Waveform Scrubber (Capsule + Menu Bar + PiP)
    var waveOpts = {
      peaks: (tr && tr.peaks) || [],
      progress: state.progress || 0,
      hoverProgress: uiState.hoverProgress,
      chapters: (tr && tr.chapters) || [],
      duration: state.duration || (tr ? tr.duration : 240),
      metrics: metrics,
      atmosphereT: uiState.atmosphereT,
      isPlaying: state.isPlaying
    };

    if (vis && typeof vis.renderWaveformScrubber === 'function') {
      vis.renderWaveformScrubber(dom.capsuleWaveform, waveOpts);
      if (uiState.menubarOpen && dom.menubarWaveform) {
        vis.renderWaveformScrubber(dom.menubarWaveform, Object.assign({}, waveOpts, { hoverProgress: null }));
      }
      if (uiState.pipOpen && dom.pipWaveform) {
        vis.renderWaveformScrubber(dom.pipWaveform, Object.assign({}, waveOpts, { hoverProgress: null }));
      }
    } else {
      fallbackWaveformDraw(dom.capsuleWaveform, waveOpts);
    }

    // Mini Spectrum Bars (Command Pill live pulse + Companion Menu Bar trigger + Popover)
    if (vis && typeof vis.renderMiniBars === 'function') {
      if (dom.commandMinibars) vis.renderMiniBars(dom.commandMinibars, metrics, uiState.atmosphereT);
      if (dom.titlebarMinibars) {
        // Invert bar luminance cleanly when button is .is-active (Ink fill in Light / Chalk fill in Cinema)
        var triggerAtmo = uiState.menubarOpen ? (1.0 - uiState.atmosphereT) : uiState.atmosphereT;
        vis.renderMiniBars(dom.titlebarMinibars, metrics, triggerAtmo);
      }
      if (uiState.menubarOpen && dom.menubarMinibars) vis.renderMiniBars(dom.menubarMinibars, metrics, uiState.atmosphereT);
    }

    // Listen Home Audio Sphere Mini Orbs (only when Listen view is visible)
    if (uiState.view === 'listen' && miniOrbEntries.length) {
      var energy = state.isPlaying ? Math.max(0.28, metrics.rms || 0.35) : 0.22;
      for (var m = 0; m < miniOrbEntries.length; m++) {
        var entry = miniOrbEntries[m];
        if (vis && typeof vis.renderMiniOrb === 'function') {
          vis.renderMiniOrb(entry.canvas, entry.track.palette, entry.phaseOffset + nowSec * 0.75, energy);
        }
      }
    }

    // Watch Home Hero Live Visual Preview (only when Watch view is visible)
    if (uiState.view === 'watch') {
      renderHeroPreview(nowSec, metrics);
    }

    requestAnimationFrame(tickFrame);
  }

  function fallbackWaveformDraw(canvas, opts) {
    if (!canvas) return;
    var rect = canvas.getBoundingClientRect();
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    var w = Math.max(60, Math.round(rect.width * dpr));
    var h = Math.max(20, Math.round(rect.height * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    var ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.clearRect(0, 0, w, h);
    var peaks = opts.peaks || [];
    var n = Math.min(peaks.length, 90);
    if (!n) return;
    var step = w / n;
    for (var i = 0; i < n; i++) {
      var u = i / n;
      var amp = peaks[Math.floor((i / n) * peaks.length)] || 0.3;
      var bh = Math.max(3, amp * h * 0.8);
      var played = u <= (opts.progress || 0);
      ctx.fillStyle = played
        ? (opts.atmosphereT > 0.5 ? '#f7f5f2' : '#000000')
        : (opts.atmosphereT > 0.5 ? '#2e2b27' : '#dcd8d2');
      ctx.fillRect(i * step, (h - bh) * 0.5, Math.max(1.5, step * 0.55), bh);
    }
  }

  // =========================================================================
  // 18. Event Listeners & Keyboard Shortcuts
  // =========================================================================
  function bindEvents() {
    // Rail toggle
    if (dom.btnRailToggle) {
      dom.btnRailToggle.addEventListener('click', function () {
        uiState.railCollapsed = !uiState.railCollapsed;
        dom.app.setAttribute('data-rail', uiState.railCollapsed ? 'collapsed' : 'expanded');
      });
    }

    // Back / Forward
    if (dom.btnNavBack) {
      dom.btnNavBack.addEventListener('click', function () {
        if (historyPointer > 0) {
          historyPointer--;
          navigateTo(historyStack[historyPointer], { fromHistory: true });
        }
      });
    }
    if (dom.btnNavForward) {
      dom.btnNavForward.addEventListener('click', function () {
        if (historyPointer < historyStack.length - 1) {
          historyPointer++;
          navigateTo(historyStack[historyPointer], { fromHistory: true });
        }
      });
    }

    // Rail nav items
    var navBtns = document.querySelectorAll('.rail-nav-item');
    for (var i = 0; i < navBtns.length; i++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          navigateTo(btn.getAttribute('data-nav'));
        });
      })(navBtns[i]);
    }

    if (dom.btnBrandHome) {
      dom.btnBrandHome.addEventListener('click', openAboutModal);
    }
    if (dom.aboutBackdrop) dom.aboutBackdrop.addEventListener('click', closeAboutModal);
    if (dom.btnAboutClose) dom.btnAboutClose.addEventListener('click', closeAboutModal);
    if (dom.btnAboutDone) dom.btnAboutDone.addEventListener('click', closeAboutModal);
    if (dom.btnAboutIconDark) {
      dom.btnAboutIconDark.addEventListener('click', function () {
        setAtmosphere('cinema', true);
      });
    }
    if (dom.btnAboutIconLight) {
      dom.btnAboutIconLight.addEventListener('click', function () {
        setAtmosphere('light', true);
      });
    }

    // Custom App Bar Controls (Window controls, Double-click Theater, Context, Telemetry, Sliding Switch)
    if (dom.btnWinClose) {
      dom.btnWinClose.addEventListener('click', function () {
        if (audioApi() && getAudioStateSafe().isPlaying) audioApi().pause();
        uiState.manualAtmospherePin = false;
        navigateTo('watch');
      });
    }
    if (dom.btnWinMin) {
      dom.btnWinMin.addEventListener('click', function () {
        togglePip(true);
      });
    }
    if (dom.btnWinMax) {
      dom.btnWinMax.addEventListener('click', toggleTheaterFocus);
    }
    if (dom.customAppbar) {
      dom.customAppbar.addEventListener('dblclick', function (e) {
        if (e.target.closest('button, input, .atmosphere-switch, .companion-pill-group, .nav-history-pill')) return;
        toggleTheaterFocus();
      });
    }
    if (dom.btnContextPill) {
      dom.btnContextPill.addEventListener('click', function () {
        if (uiState.view === 'stage') navigateTo('watch');
        else navigateTo('stage');
      });
    }
    if (dom.btnAppbarTelemetry) {
      dom.btnAppbarTelemetry.addEventListener('click', function () {
        setEcoModeState(!uiState.ecoMode, true);
      });
    }
    if (dom.btnAtmoLight) {
      dom.btnAtmoLight.addEventListener('click', function () { setAtmosphere('light', true); });
    }
    if (dom.btnAtmoCinema) {
      dom.btnAtmoCinema.addEventListener('click', function () { setAtmosphere('cinema', true); });
    }

    // Titlebar controls
    if (dom.btnCommandPill) dom.btnCommandPill.addEventListener('click', openCommandPalette);
    if (dom.btnStageAtmosphere) dom.btnStageAtmosphere.addEventListener('click', toggleAtmosphereManual);
    if (dom.btnMenubarTrigger) dom.btnMenubarTrigger.addEventListener('click', function (e) {
      e.stopPropagation();
      toggleMenubarPopover();
    });
    if (dom.btnPipToggle) dom.btnPipToggle.addEventListener('click', function () { togglePip(); });
    if (dom.btnInspectorToggle) dom.btnInspectorToggle.addEventListener('click', function () {
      setInspectorOpen(!uiState.inspectorOpen);
    });

    // Hero Actions
    if (dom.btnHeroCinema) {
      dom.btnHeroCinema.addEventListener('click', function () {
        selectTrackByIndex(0, { autoPlay: true, openStage: true, stageMode: 'cinema' });
      });
    }
    if (dom.btnHeroAudio) {
      dom.btnHeroAudio.addEventListener('click', function () {
        selectTrackByIndex(0, { autoPlay: true, openStage: true, stageMode: 'audio', visualizer: 'orb' });
      });
    }
    if (dom.heroMediaTrigger) {
      dom.heroMediaTrigger.addEventListener('click', function () {
        selectTrackByIndex(0, { autoPlay: true, openStage: true, stageMode: 'cinema' });
      });
      dom.heroMediaTrigger.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          selectTrackByIndex(0, { autoPlay: true, openStage: true, stageMode: 'cinema' });
        }
      });
    }

    // Watch / Listen / Library Filter Pills
    var watchFilters = document.querySelectorAll('[data-watch-filter]');
    for (var wf = 0; wf < watchFilters.length; wf++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          uiState.watchFilter = btn.getAttribute('data-watch-filter');
          for (var j = 0; j < watchFilters.length; j++) watchFilters[j].classList.toggle('is-active', watchFilters[j] === btn);
          renderWatchHome();
        });
      })(watchFilters[wf]);
    }

    var listenFilters = document.querySelectorAll('[data-listen-filter]');
    for (var lf = 0; lf < listenFilters.length; lf++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          uiState.listenFilter = btn.getAttribute('data-listen-filter');
          for (var j = 0; j < listenFilters.length; j++) listenFilters[j].classList.toggle('is-active', listenFilters[j] === btn);
          renderListenShelf();
        });
      })(listenFilters[lf]);
    }

    var libTabs = document.querySelectorAll('[data-lib-tab]');
    for (var lt = 0; lt < libTabs.length; lt++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          uiState.libraryTab = btn.getAttribute('data-lib-tab');
          for (var j = 0; j < libTabs.length; j++) libTabs[j].classList.toggle('is-active', libTabs[j] === btn);
          renderLibraryList();
        });
      })(libTabs[lt]);
    }

    // Stage Topbar Controls
    if (dom.btnStageCinema) dom.btnStageCinema.addEventListener('click', function () { setStageMode('cinema'); });
    if (dom.btnStageAudio) dom.btnStageAudio.addEventListener('click', function () { setStageMode('audio'); });

    var visPills = document.querySelectorAll('.vis-pill');
    for (var vp = 0; vp < visPills.length; vp++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          setVisualizerScene(btn.getAttribute('data-vis'), true);
        });
      })(visPills[vp]);
    }

    if (dom.btnStageEco) {
      dom.btnStageEco.addEventListener('click', function () {
        setEcoModeState(!uiState.ecoMode, false);
      });
    }

    if (dom.btnCinemaOpenChapters) {
      dom.btnCinemaOpenChapters.addEventListener('click', function () { setInspectorOpen(true, 'chapters'); });
    }
    if (dom.btnCinemaOpenEq) {
      dom.btnCinemaOpenEq.addEventListener('click', function () { setInspectorOpen(true, 'dsp'); });
    }

    // SponsorBlock unskip button
    if (dom.btnSponsorUnskip) {
      dom.btnSponsorUnskip.addEventListener('click', function () {
        if (typeof uiState.sponsorUnskipTarget === 'number' && audioApi()) {
          audioApi().seek(uiState.sponsorUnskipTarget);
        }
        hideSponsorToast();
      });
    }

    // Capsule Controls
    if (dom.btnCapsuleStage) {
      dom.btnCapsuleStage.addEventListener('click', function () {
        if (uiState.view === 'stage') {
          morphVideoAudio();
        } else {
          navigateTo('stage');
        }
      });
    }
    if (dom.btnPlayPause) dom.btnPlayPause.addEventListener('click', function () { if (audioApi()) audioApi().togglePlay(); });
    if (dom.btnPrev) dom.btnPrev.addEventListener('click', function () {
      var st = getAudioStateSafe();
      if (st.currentTime > 3 && audioApi()) audioApi().seek(0);
      else selectTrackByIndex(currentTrackIdx - 1, { autoPlay: st.isPlaying });
    });
    if (dom.btnNext) dom.btnNext.addEventListener('click', function () {
      selectTrackByIndex(currentTrackIdx + 1, { autoPlay: getAudioStateSafe().isPlaying });
    });
    if (dom.btnCapsuleMorph) dom.btnCapsuleMorph.addEventListener('click', morphVideoAudio);
    if (dom.btnCapsuleVis) dom.btnCapsuleVis.addEventListener('click', cycleVisualizerScene);
    if (dom.btnCapsulePip) dom.btnCapsulePip.addEventListener('click', function () { togglePip(); });
    if (dom.btnCapsuleInspector) dom.btnCapsuleInspector.addEventListener('click', function () { setInspectorOpen(!uiState.inspectorOpen); });

    // Volume & Mute
    if (dom.volumeSlider) {
      dom.volumeSlider.addEventListener('input', function () {
        var v = parseFloat(dom.volumeSlider.value);
        if (v > 0.01) uiState.lastVolumeBeforeMute = v;
        if (audioApi()) audioApi().setVolume(v);
      });
    }
    if (dom.btnMute) {
      dom.btnMute.addEventListener('click', function () {
        var cur = getAudioStateSafe().volume;
        if (cur > 0.01) {
          uiState.lastVolumeBeforeMute = cur;
          if (audioApi()) audioApi().setVolume(0);
        } else {
          if (audioApi()) audioApi().setVolume(uiState.lastVolumeBeforeMute || 0.82);
        }
      });
    }

    // Menu Bar Popover controls
    if (dom.btnMbPlay) dom.btnMbPlay.addEventListener('click', function () { if (audioApi()) audioApi().togglePlay(); });
    if (dom.btnMbPrev) dom.btnMbPrev.addEventListener('click', function () { selectTrackByIndex(currentTrackIdx - 1, { autoPlay: true }); });
    if (dom.btnMbNext) dom.btnMbNext.addEventListener('click', function () { selectTrackByIndex(currentTrackIdx + 1, { autoPlay: true }); });
    if (dom.btnMbMorph) dom.btnMbMorph.addEventListener('click', function () { closeMenubarPopover(); morphVideoAudio(); });
    if (dom.btnMbStage) dom.btnMbStage.addEventListener('click', function () { closeMenubarPopover(); navigateTo('stage'); });

    // PiP controls
    if (dom.btnPipPlay) dom.btnPipPlay.addEventListener('click', function () { if (audioApi()) audioApi().togglePlay(); });
    if (dom.btnPipPrev) dom.btnPipPrev.addEventListener('click', function () { selectTrackByIndex(currentTrackIdx - 1, { autoPlay: true }); });
    if (dom.btnPipNext) dom.btnPipNext.addEventListener('click', function () { selectTrackByIndex(currentTrackIdx + 1, { autoPlay: true }); });
    if (dom.btnPipExpand) dom.btnPipExpand.addEventListener('click', function () { togglePip(false); navigateTo('stage'); });
    if (dom.btnPipClose) dom.btnPipClose.addEventListener('click', function () { togglePip(false); });

    // Inspector Tabs
    var inspTabs = document.querySelectorAll('.insp-tab');
    for (var it = 0; it < inspTabs.length; it++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          setInspectorTab(btn.getAttribute('data-insp-tab'));
        });
      })(inspTabs[it]);
    }

    if (dom.btnInspOpenLyrics) {
      dom.btnInspOpenLyrics.addEventListener('click', function () { setVisualizerScene('lyrics', true); });
    }

    // Crossfade
    if (dom.crossfadeSlider) {
      dom.crossfadeSlider.addEventListener('input', function () {
        var sec = parseFloat(dom.crossfadeSlider.value) || 0;
        if (dom.crossfadeVal) dom.crossfadeVal.textContent = sec.toFixed(1) + 's';
        if (audioApi()) audioApi().setCrossfade(sec);
      });
    }

    // SponsorBlock toggle
    if (dom.toggleSponsorblock) {
      dom.toggleSponsorblock.addEventListener('change', function () {
        uiState.sponsorBlockEnabled = dom.toggleSponsorblock.checked;
        syncTrackMetadataUI();
      });
    }

    // EQ Presets, Reset & LUFS
    var presetBtns = document.querySelectorAll('#eq-presets .eq-preset-pill');
    for (var ep = 0; ep < presetBtns.length; ep++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          var name = btn.getAttribute('data-eq-preset');
          if (audioApi() && typeof audioApi().setEqPreset === 'function') {
            audioApi().setEqPreset(name);
          }
          syncEqUI(getAudioStateSafe());
        });
      })(presetBtns[ep]);
    }

    if (dom.btnEqReset) {
      dom.btnEqReset.addEventListener('click', function () {
        if (audioApi() && typeof audioApi().resetEq === 'function') audioApi().resetEq();
        syncEqUI(getAudioStateSafe());
      });
    }

    if (dom.toggleLufs) {
      dom.toggleLufs.addEventListener('change', function () {
        if (audioApi() && typeof audioApi().setLoudnessNorm === 'function') {
          audioApi().setLoudnessNorm(dom.toggleLufs.checked);
        }
      });
    }

    // Ambient Soundscape Sliders
    [
      { el: dom.ambVinylSlider, type: 'vinyl', valEl: dom.ambVinylVal },
      { el: dom.ambRainSlider,  type: 'rain',  valEl: dom.ambRainVal },
      { el: dom.ambBrownSlider, type: 'brown', valEl: dom.ambBrownVal }
    ].forEach(function (amb) {
      if (!amb.el) return;
      amb.el.addEventListener('input', function () {
        var lv = parseFloat(amb.el.value) || 0;
        if (amb.valEl) amb.valEl.textContent = Math.round(lv * 100) + '%';
        if (audioApi() && typeof audioApi().setAmbient === 'function') {
          audioApi().setAmbient(amb.type, lv);
        }
      });
    });

    // Sleep Timer Pills
    var sleepBtns = document.querySelectorAll('#sleep-timer-pills .eq-preset-pill');
    for (var sp = 0; sp < sleepBtns.length; sp++) {
      (function (btn) {
        btn.addEventListener('click', function () {
          var mins = Number(btn.getAttribute('data-sleep')) || 0;
          if (audioApi() && typeof audioApi().setSleepTimer === 'function') {
            audioApi().setSleepTimer(mins);
          }
          syncAudioStateToUI(getAudioStateSafe());
        });
      })(sleepBtns[sp]);
    }

    // Local Upload & Mic FFT Buttons
    if (dom.btnRailUpload) dom.btnRailUpload.addEventListener('click', function () { if (dom.localAudioInput) dom.localAudioInput.click(); });
    if (dom.btnLibUpload) dom.btnLibUpload.addEventListener('click', function () { if (dom.localAudioInput) dom.localAudioInput.click(); });
    if (dom.btnRailMic) dom.btnRailMic.addEventListener('click', triggerMicToggle);
    if (dom.btnLibMic) dom.btnLibMic.addEventListener('click', triggerMicToggle);

    if (dom.localAudioInput) {
      dom.localAudioInput.addEventListener('change', function () {
        var file = dom.localAudioInput.files && dom.localAudioInput.files[0];
        if (file) handleLocalAudioFile(file);
        dom.localAudioInput.value = '';
      });
    }

    // Command Palette input & backdrop
    if (dom.commandBackdrop) dom.commandBackdrop.addEventListener('click', closeCommandPalette);
    if (dom.commandInput) {
      dom.commandInput.addEventListener('input', function () {
        uiState.commandSelectedIdx = 0;
        renderCommandResults(dom.commandInput.value);
      });
      dom.commandInput.addEventListener('keydown', function (e) {
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          if (currentCommandList.length) {
            uiState.commandSelectedIdx = (uiState.commandSelectedIdx + 1) % currentCommandList.length;
            highlightCommandSelection();
          }
        } else if (e.key === 'ArrowUp') {
          e.preventDefault();
          if (currentCommandList.length) {
            uiState.commandSelectedIdx = (uiState.commandSelectedIdx - 1 + currentCommandList.length) % currentCommandList.length;
            highlightCommandSelection();
          }
        } else if (e.key === 'Enter') {
          e.preventDefault();
          var picked = currentCommandList[uiState.commandSelectedIdx];
          if (picked) {
            closeCommandPalette();
            picked.run();
          }
        } else if (e.key === 'Escape') {
          e.preventDefault();
          closeCommandPalette();
        }
      });
    }

    // Click outside Menu Bar popover closes it (contains check handles inner <canvas id="titlebar-minibars">)
    document.addEventListener('click', function (e) {
      if (
        uiState.menubarOpen &&
        dom.menubarPopover &&
        !dom.menubarPopover.contains(e.target) &&
        !(dom.btnMenubarTrigger && dom.btnMenubarTrigger.contains(e.target))
      ) {
        closeMenubarPopover();
      }
    });

    // Global Keyboard Shortcuts
    document.addEventListener('keydown', function (e) {
      // Cmd/Ctrl + K always opens/toggles Command Palette
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        if (uiState.commandOpen) closeCommandPalette();
        else openCommandPalette();
        return;
      }

      if (e.key === 'Escape') {
        if (uiState.aboutOpen) { closeAboutModal(); return; }
        if (uiState.commandOpen) { closeCommandPalette(); return; }
        if (uiState.menubarOpen) { closeMenubarPopover(); return; }
        if (uiState.pipOpen) { togglePip(false); return; }
        return;
      }

      // Do not intercept typing inside inputs
      var tag = (e.target && e.target.tagName) ? e.target.tagName.toLowerCase() : '';
      if (tag === 'input' || tag === 'textarea' || uiState.commandOpen || uiState.aboutOpen) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;

      var key = e.key.toLowerCase();
      if (e.code === 'Space') {
        e.preventDefault();
        if (audioApi()) audioApi().togglePlay();
      } else if (key === 'm') {
        e.preventDefault();
        morphVideoAudio();
      } else if (key === 'v') {
        e.preventDefault();
        cycleVisualizerScene();
      } else if (key === 'l') {
        e.preventDefault();
        toggleAtmosphereManual();
      } else if (key === 'i') {
        e.preventDefault();
        setInspectorOpen(!uiState.inspectorOpen);
      } else if (key === 'p') {
        e.preventDefault();
        togglePip();
      } else if (key === 'j' || e.key === 'ArrowLeft') {
        e.preventDefault();
        if (audioApi()) audioApi().seek(Math.max(0, getAudioStateSafe().currentTime - 10));
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        var st = getAudioStateSafe();
        if (audioApi()) audioApi().seek(Math.min(st.duration, st.currentTime + 10));
      }
    });
  }

  function escapeHtml(str) {
    return String(str == null ? '' : str)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  // =========================================================================
  // 19. Bootstrap Initialization
  // =========================================================================
  function cacheDom() {
    dom = {
      app: document.getElementById('app'),
      localAudioInput: document.getElementById('local-audio-input'),
      dropOverlay: document.getElementById('drop-overlay'),

      customAppbar: document.getElementById('custom-appbar'),
      appbarToast: document.getElementById('appbar-toast'),
      btnWinClose: document.getElementById('btn-win-close'),
      btnWinMin: document.getElementById('btn-win-min'),
      btnWinMax: document.getElementById('btn-win-max'),
      btnRailToggle: document.getElementById('btn-rail-toggle'),
      btnNavBack: document.getElementById('btn-nav-back'),
      btnNavForward: document.getElementById('btn-nav-forward'),
      btnContextPill: document.getElementById('btn-context-pill'),
      zefluxAppbarLogo: document.getElementById('zeflux-appbar-logo'),
      titlebarBreadcrumb: document.getElementById('titlebar-breadcrumb'),
      btnCommandPill: document.getElementById('btn-command-pill'),
      commandMinibars: document.getElementById('command-minibars'),
      btnAppbarTelemetry: document.getElementById('btn-appbar-telemetry'),
      appbarTelemetryText: document.getElementById('appbar-telemetry-text'),
      btnAtmoLight: document.getElementById('btn-atmo-light'),
      btnAtmoCinema: document.getElementById('btn-atmo-cinema'),
      btnMenubarTrigger: document.getElementById('btn-menubar-trigger'),
      titlebarMinibars: document.getElementById('titlebar-minibars'),
      btnPipToggle: document.getElementById('btn-pip-toggle'),
      btnInspectorToggle: document.getElementById('btn-inspector-toggle'),

      btnBrandHome: document.getElementById('btn-brand-home'),
      railSignalDot: document.getElementById('rail-signal-dot'),
      railStageBadge: document.getElementById('rail-stage-badge'),
      railSubscriptions: document.getElementById('rail-subscriptions'),
      railPlaylists: document.getElementById('rail-playlists'),
      btnRailUpload: document.getElementById('btn-rail-upload'),
      btnRailMic: document.getElementById('btn-rail-mic'),

      heroPreviewCanvas: document.getElementById('hero-preview-canvas'),
      heroMediaTrigger: document.getElementById('hero-media-trigger'),
      btnHeroCinema: document.getElementById('btn-hero-cinema'),
      btnHeroAudio: document.getElementById('btn-hero-audio'),
      watchFilmstrip: document.getElementById('watch-filmstrip'),
      watchAsymmetricGrid: document.getElementById('watch-asymmetric-grid'),

      listenSpheresGrid: document.getElementById('listen-spheres-grid'),
      listenShelfGrid: document.getElementById('listen-shelf-grid'),

      viewStage: document.getElementById('view-stage'),
      stageAuraLayer: document.getElementById('stage-aura-layer'),
      btnStageCinema: document.getElementById('btn-stage-cinema'),
      btnStageAudio: document.getElementById('btn-stage-audio'),
      btnStageEco: document.getElementById('btn-stage-eco'),
      stageEcoLabel: document.getElementById('stage-eco-label'),
      btnStageAtmosphere: document.getElementById('btn-stage-atmosphere'),
      stageAtmoLabel: document.getElementById('stage-atmo-label'),
      stageTelemetryPill: document.getElementById('stage-telemetry-pill'),
      stageViewport: document.getElementById('stage-viewport'),
      stageCanvas: document.getElementById('stage-canvas'),
      kineticLyricsLayer: document.getElementById('kinetic-lyrics-layer'),
      kineticLyricsTrack: document.getElementById('kinetic-lyrics-track'),
      stageAudioTitle: document.getElementById('stage-audio-title'),
      stageAudioArtist: document.getElementById('stage-audio-artist'),
      meterSub: document.getElementById('meter-sub'),
      meterVocal: document.getElementById('meter-vocal'),
      meterBpm: document.getElementById('meter-bpm'),
      sponsorToast: document.getElementById('sponsor-toast'),
      sponsorToastText: document.getElementById('sponsor-toast-text'),
      btnSponsorUnskip: document.getElementById('btn-sponsor-unskip'),
      stageCinemaTitle: document.getElementById('stage-cinema-title'),
      stageCinemaArtist: document.getElementById('stage-cinema-artist'),
      stageCinemaChapter: document.getElementById('stage-cinema-chapter'),
      stageSponsorBadge: document.getElementById('stage-sponsor-badge'),
      btnCinemaOpenChapters: document.getElementById('btn-cinema-open-chapters'),
      btnCinemaOpenEq: document.getElementById('btn-cinema-open-eq'),

      libraryTrackList: document.getElementById('library-track-list'),
      btnLibUpload: document.getElementById('btn-lib-upload'),
      btnLibMic: document.getElementById('btn-lib-mic'),

      btnCapsuleStage: document.getElementById('btn-capsule-stage'),
      capsuleArtCanvas: document.getElementById('capsule-art-canvas'),
      capsuleTitle: document.getElementById('capsule-title'),
      capsuleArtist: document.getElementById('capsule-artist'),
      capsuleCodec: document.getElementById('capsule-codec'),
      btnPrev: document.getElementById('btn-prev'),
      btnPlayPause: document.getElementById('btn-play-pause'),
      iconPlay: document.getElementById('icon-play'),
      iconPause: document.getElementById('icon-pause'),
      btnNext: document.getElementById('btn-next'),
      timeCurrent: document.getElementById('time-current'),
      timeDuration: document.getElementById('time-duration'),
      capsuleWaveform: document.getElementById('capsule-waveform'),
      scrubberTooltip: document.getElementById('scrubber-tooltip'),
      btnCapsuleMorph: document.getElementById('btn-capsule-morph'),
      capsuleMorphLabel: document.getElementById('capsule-morph-label'),
      btnCapsuleVis: document.getElementById('btn-capsule-vis'),
      btnMute: document.getElementById('btn-mute'),
      iconVolOn: document.getElementById('icon-vol-on'),
      iconVolOff: document.getElementById('icon-vol-off'),
      volumeSlider: document.getElementById('volume-slider'),
      btnCapsulePip: document.getElementById('btn-capsule-pip'),
      btnCapsuleInspector: document.getElementById('btn-capsule-inspector'),

      crossfadeSlider: document.getElementById('crossfade-slider'),
      crossfadeVal: document.getElementById('crossfade-val'),
      queueCount: document.getElementById('queue-count'),
      inspectorQueueList: document.getElementById('inspector-queue-list'),
      btnInspOpenLyrics: document.getElementById('btn-insp-open-lyrics'),
      inspectorLyricsList: document.getElementById('inspector-lyrics-list'),
      toggleSponsorblock: document.getElementById('toggle-sponsorblock'),
      chaptersCount: document.getElementById('chapters-count'),
      inspectorChaptersList: document.getElementById('inspector-chapters-list'),
      inspectorTrackNotes: document.getElementById('inspector-track-notes'),
      btnEqReset: document.getElementById('btn-eq-reset'),
      eqCurvePath: document.getElementById('eq-curve-path'),
      eqCurveFill: document.getElementById('eq-curve-fill'),
      eqCurveNodes: document.getElementById('eq-curve-nodes'),
      eqBandsContainer: document.getElementById('eq-bands-container'),
      toggleLufs: document.getElementById('toggle-lufs'),
      ambientActiveBadge: document.getElementById('ambient-active-badge'),
      ambVinylSlider: document.getElementById('amb-vinyl-slider'),
      ambVinylVal: document.getElementById('amb-vinyl-val'),
      ambRainSlider: document.getElementById('amb-rain-slider'),
      ambRainVal: document.getElementById('amb-rain-val'),
      ambBrownSlider: document.getElementById('amb-brown-slider'),
      ambBrownVal: document.getElementById('amb-brown-val'),
      sleepTimerStatus: document.getElementById('sleep-timer-status'),

      menubarPopover: document.getElementById('menubar-popover'),
      menubarMinibars: document.getElementById('menubar-minibars'),
      menubarArtCanvas: document.getElementById('menubar-art-canvas'),
      menubarTitle: document.getElementById('menubar-title'),
      menubarArtist: document.getElementById('menubar-artist'),
      menubarCodec: document.getElementById('menubar-codec'),
      menubarWaveform: document.getElementById('menubar-waveform'),
      menubarTimeCur: document.getElementById('menubar-time-cur'),
      menubarTimeDur: document.getElementById('menubar-time-dur'),
      btnMbPrev: document.getElementById('btn-mb-prev'),
      btnMbPlay: document.getElementById('btn-mb-play'),
      mbIconPlay: document.getElementById('mb-icon-play'),
      mbIconPause: document.getElementById('mb-icon-pause'),
      btnMbNext: document.getElementById('btn-mb-next'),
      btnMbMorph: document.getElementById('btn-mb-morph'),
      btnMbStage: document.getElementById('btn-mb-stage'),

      pipPlayer: document.getElementById('pip-player'),
      pipDragHandle: document.getElementById('pip-drag-handle'),
      btnPipExpand: document.getElementById('btn-pip-expand'),
      btnPipClose: document.getElementById('btn-pip-close'),
      pipArtCanvas: document.getElementById('pip-art-canvas'),
      pipTitle: document.getElementById('pip-title'),
      pipArtist: document.getElementById('pip-artist'),
      btnPipPrev: document.getElementById('btn-pip-prev'),
      btnPipPlay: document.getElementById('btn-pip-play'),
      pipIconPlay: document.getElementById('pip-icon-play'),
      pipIconPause: document.getElementById('pip-icon-pause'),
      btnPipNext: document.getElementById('btn-pip-next'),
      pipWaveform: document.getElementById('pip-waveform'),

      commandModal: document.getElementById('command-modal'),
      commandBackdrop: document.getElementById('command-backdrop'),
      commandInput: document.getElementById('command-input'),
      commandResults: document.getElementById('command-results'),

      aboutModal: document.getElementById('about-modal'),
      aboutBackdrop: document.getElementById('about-backdrop'),
      btnAboutClose: document.getElementById('btn-about-close'),
      btnAboutDone: document.getElementById('btn-about-done'),
      btnAboutIconDark: document.getElementById('btn-about-icon-dark'),
      btnAboutIconLight: document.getElementById('btn-about-icon-light')
    };
  }

  function init() {
    cacheDom();
    bindEvents();
    initDragAndDrop();
    initPipDrag();
    buildEqSliders();

    // Waveform scrubbers
    bindWaveformScrubber(dom.capsuleWaveform, dom.scrubberTooltip);
    bindWaveformScrubber(dom.menubarWaveform, null);
    bindWaveformScrubber(dom.pipWaveform, null);

    // Mount GPU Stage Canvas
    var vis = visualsApi();
    if (vis && typeof vis.mountStageCanvas === 'function' && dom.stageCanvas) {
      vis.mountStageCanvas(dom.stageCanvas);
    }

    // Wire audio engine state & track-end listeners
    var audio = audioApi();
    if (audio) {
      if (typeof audio.onStateChange === 'function') {
        audio.onStateChange(syncAudioStateToUI);
      }
      if (typeof audio.onTrackEnd === 'function') {
        audio.onTrackEnd(function () {
          selectTrackByIndex(currentTrackIdx + 1, { autoPlay: true });
        });
      }
      if (typeof audio.setCrossfade === 'function') audio.setCrossfade(4);
      if (typeof audio.setVolume === 'function') audio.setVolume(0.82);
    }

    // Populate Editorial Views
    renderRailLists();
    renderWatchHome();
    renderListenHome();
    renderLibraryList();

    // Load initial Hero track silently (paused until Play or card click)
    selectTrackByIndex(0, { autoPlay: false });
    setAtmosphere('light', false);
    setVisualizerScene('orb', false);
    updateHistoryButtons();
    syncAudioStateToUI(getAudioStateSafe());

    // Start 60–120Hz render/sync loop
    requestAnimationFrame(tickFrame);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})(typeof window !== 'undefined' ? window : globalThis);
