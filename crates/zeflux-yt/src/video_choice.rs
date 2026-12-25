//! Which codec to take when a video comes in several.

/// How much a codec is worth for a video of this `height`. `above_hd` says that the user asked for more
/// than 1080p. Container, frame rate and bitrate decide between codecs of about the same worth.
///
/// H.264 comes first wherever it exists: every machine decodes it in hardware. Above 1080p YouTube only
/// has VP9 and AV1. There VP9 stays ahead whatever the container and the bitrate, because Macs with
/// Apple silicon have hardware for it, and other machines decode it with less work. VP9 with HDR ranks
/// with the unknown: the app cannot show HDR.
pub(crate) fn codec_worth(codec: &str, height: u32, above_hd: bool) -> i64 {
    let codec = codec.to_ascii_lowercase();
    let starts = |names: &[&str]| names.iter().any(|name| codec.starts_with(name));
    let [h264, hevc, vp9, av1, other] = if above_hd {
        [6_000, 5_500, 5_200, 2_500, 0]
    } else if (720..=1080).contains(&height) {
        [120_000, 110_000, 60_000, 35_000, 20_000]
    } else if height > 1080 {
        [115_000, 112_000, 25_000, 15_000, 10_000]
    } else {
        [30_000, 28_000, 20_000, 15_000, 15_000]
    };
    if starts(&["avc1"]) || codec.contains("h264") {
        h264
    } else if starts(&["hvc1", "hev1"]) || codec.contains("hevc") {
        hevc
    } else if starts(&["vp9", "vp09"]) && !starts(&["vp9.2", "vp09.02"]) {
        vp9
    } else if codec.contains("av01") || codec.contains("av1") {
        av1
    } else {
        other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vp9_stays_ahead_of_av1_above_hd_and_h264_ahead_of_both() {
        // What the container and the bitrate can add to AV1 at most, over VP9.
        let extras = 2_000 - 400 + 50_000 / 50;
        let worth = |codec| codec_worth(codec, 2160, true);
        assert!(worth("vp9") > worth("av01.0.13M.08") + extras);
        assert!(worth("vp09.00.51.08") > worth("av01.0.13M.08") + extras);
        assert!(worth("avc1.640033") > worth("vp9"));
        assert!(worth("vp9.2") < worth("av01.0.13M.08"));
        assert!(worth("vp09.02.51.10.01.09.16.09.00") < worth("av01.0.13M.08"));
    }
}
