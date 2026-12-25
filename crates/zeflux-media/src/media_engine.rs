//! Decodes H.264 and VP9 on the media engine of a Mac, inside the app, and leaves every picture on the
//! GPU.
//!
//! `ffmpeg` only fetches the stream and passes the compressed pictures on, in the simplest container
//! that keeps their timestamps: FLV for H.264 and IVF for VP9. The CPU scales, converts and copies
//! nothing.

use crate::video::Codec;
use core_foundation::base::{
    kCFAllocatorDefault, CFAllocatorRef, CFRelease, CFType, OSStatus, TCFType,
};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_video::image_buffer::{
    kCVImageBufferYCbCrMatrix_ITU_R_601_4, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
};
use core_video::pixel_buffer::{
    kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, CVPixelBuffer, CVPixelBufferRef,
};
use parking_lot::Mutex;
use std::ffi::c_void;
use std::io::{ErrorKind, Read};
use std::ptr;
use std::sync::mpsc::{sync_channel, Receiver};
use std::thread;

/// Larger pictures are scaled down to fit by the media engine: no window shows more of them.
const MAX_WIDTH: i32 = 2560;
const MAX_HEIGHT: i32 = 1440;

/// A damaged stream may lose this many pictures in a row before it counts as undecodable.
const MAX_BAD_PICTURES: u32 = 12;

/// The compressed video that waits for the decoder comes in pieces of at most this size, and this many
/// of them: up to 8 MB, which is many seconds of HD.
const PIECE_SIZE: usize = 64 * 1024;
const PIECES_AHEAD: usize = 128;

/// The status for a stream that holds something this module does not decode.
const UNSUPPORTED: OSStatus = -1;

/// The codec id of H.264 in the video tags of FLV.
const FLV_H264: u8 = 7;
/// The code CoreMedia knows VP9 by.
const VP9: u32 = u32::from_be_bytes(*b"vp09");

const READ_ONLY: u64 = 1;
const DO_NOT_OUTPUT_FRAME: u32 = 1 << 1;

type FormatRef = *const c_void;
type BlockRef = *const c_void;
type SampleRef = *const c_void;
type SessionRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

impl CMTime {
    const UNKNOWN: Self = Self { value: 0, timescale: 0, flags: 0, epoch: 0 };

    fn from_ms(ms: i32) -> Self {
        Self { value: ms.into(), timescale: 1000, flags: 1, epoch: 0 }
    }
}

#[repr(C)]
struct SampleTiming {
    duration: CMTime,
    shown_at: CMTime,
    coded_at: CMTime,
}

#[repr(C)]
struct Dimensions {
    width: i32,
    height: i32,
}

type OutputCallback = extern "C" fn(
    context: *mut c_void,
    frame: *mut c_void,
    status: OSStatus,
    flags: u32,
    picture: CVPixelBufferRef,
    shown_at: CMTime,
    duration: CMTime,
);

#[repr(C)]
struct OutputCallbackRecord {
    callback: OutputCallback,
    context: *const c_void,
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    static kCMFormatDescriptionExtension_FullRangeVideo: CFStringRef;
    static kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: CFStringRef;
    static kCMFormatDescriptionExtension_YCbCrMatrix: CFStringRef;

    fn CMVideoFormatDescriptionCreate(
        allocator: CFAllocatorRef,
        codec: u32,
        width: i32,
        height: i32,
        extensions: CFDictionaryRef,
        out: *mut FormatRef,
    ) -> OSStatus;
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: CFAllocatorRef,
        count: usize,
        sets: *const *const u8,
        sizes: *const usize,
        length_prefix: i32,
        out: *mut FormatRef,
    ) -> OSStatus;
    fn CMVideoFormatDescriptionGetDimensions(format: FormatRef) -> Dimensions;
    fn CMBlockBufferCreateWithMemoryBlock(
        allocator: CFAllocatorRef,
        memory: *mut c_void,
        size: usize,
        block_allocator: CFAllocatorRef,
        source: *const c_void,
        offset: usize,
        length: usize,
        flags: u32,
        out: *mut BlockRef,
    ) -> OSStatus;
    fn CMBlockBufferReplaceDataBytes(
        bytes: *const c_void,
        block: BlockRef,
        offset: usize,
        length: usize,
    ) -> OSStatus;
    fn CMSampleBufferCreateReady(
        allocator: CFAllocatorRef,
        data: BlockRef,
        format: FormatRef,
        samples: isize,
        timings: isize,
        timing: *const SampleTiming,
        sizes: isize,
        size: *const usize,
        out: *mut SampleRef,
    ) -> OSStatus;
}

#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    static kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: CFStringRef;
    static kVTDecompressionPropertyKey_PixelTransferProperties: CFStringRef;
    static kVTPixelTransferPropertyKey_DestinationYCbCrMatrix: CFStringRef;

    fn VTRegisterSupplementalVideoDecoderIfAvailable(codec: u32);
    fn VTDecompressionSessionCreate(
        allocator: CFAllocatorRef,
        format: FormatRef,
        decoder: CFDictionaryRef,
        pictures: CFDictionaryRef,
        callback: *const OutputCallbackRecord,
        out: *mut SessionRef,
    ) -> OSStatus;
    fn VTSessionSetProperty(
        session: SessionRef,
        key: CFStringRef,
        value: *const c_void,
    ) -> OSStatus;
    fn VTDecompressionSessionDecodeFrame(
        session: SessionRef,
        sample: SampleRef,
        flags: u32,
        frame: *mut c_void,
        info: *mut u32,
    ) -> OSStatus;
    fn VTDecompressionSessionInvalidate(session: SessionRef);
}

fn check(status: OSStatus) -> Result<(), OSStatus> {
    if status == 0 {
        Ok(())
    } else {
        Err(status)
    }
}

/// A string constant of a framework.
fn name(constant: CFStringRef) -> CFString {
    // SAFETY: the frameworks keep their constants for as long as the app runs.
    unsafe { CFString::wrap_under_get_rule(constant) }
}

/// A decoded picture on the GPU, laid out the way GPUI's surface shader reads it: luma and chroma
/// planes in full range, in the BT.601 matrix.
pub struct VideoSurface(CVPixelBuffer);

// SAFETY: CoreVideo counts references atomically, and nothing writes to a picture once it is decoded.
unsafe impl Send for VideoSurface {}
unsafe impl Sync for VideoSurface {}

impl VideoSurface {
    pub fn width(&self) -> u32 {
        self.0.get_width() as u32
    }

    pub fn height(&self) -> u32 {
        self.0.get_height() as u32
    }

    /// The buffer to paint, for `Window::paint_surface`.
    pub fn buffer(&self) -> CVPixelBuffer {
        self.0.clone()
    }

    /// Gives `read` the bytes of the picture, or returns `None` when they cannot be mapped.
    pub fn read<R>(&self, read: impl FnOnce(&PictureBytes) -> R) -> Option<R> {
        if self.0.lock_base_address(READ_ONLY) != 0 {
            return None;
        }
        let plane = |index| {
            let size = self.0.get_bytes_per_row_of_plane(index) * self.0.get_height_of_plane(index);
            // SAFETY: the plane stays mapped at this address until it is unlocked below.
            unsafe {
                let start = self.0.get_base_address_of_plane(index) as *const u8;
                (!start.is_null()).then(|| std::slice::from_raw_parts(start, size))
            }
        };
        let result = plane(0).zip(plane(1)).map(|(luma, chroma)| {
            read(&PictureBytes {
                luma,
                chroma,
                strides: [0, 1].map(|index| self.0.get_bytes_per_row_of_plane(index)),
                size: [self.0.get_width(), self.0.get_height()],
            })
        });
        self.0.unlock_base_address(READ_ONLY);
        result
    }
}

/// The bytes of a [`VideoSurface`] while they are mapped into memory.
pub struct PictureBytes<'a> {
    luma: &'a [u8],
    chroma: &'a [u8],
    strides: [usize; 2],
    size: [usize; 2],
}

impl PictureBytes<'_> {
    /// The colours where `columns` and `rows` cross, both from 0 to 1, as BGRA. They are blended and
    /// converted the way GPUI's surface shader does it: a part of the picture drawn from here meets
    /// the surface without a seam.
    pub fn bgra(&self, columns: &[f32], rows: &[f32]) -> Vec<u8> {
        let [width, height] = self.size;
        let columns: Vec<_> = columns
            .iter()
            .map(|x| (Tap::new(*x, width), Tap::new(*x, width.div_ceil(2))))
            .collect();
        let mut bgra = Vec::with_capacity(columns.len() * rows.len() * 4);
        for y in rows {
            let luma = Tap::new(*y, height).rows(self.luma, self.strides[0]);
            let chroma = Tap::new(*y, height.div_ceil(2)).rows(self.chroma, self.strides[1]);
            for (luma_x, chroma_x) in &columns {
                let light = luma.blend(luma_x.first, luma_x.second, luma_x.share);
                let [blue, red] = [0, 1].map(|channel| {
                    let [first, second] = [chroma_x.first, chroma_x.second].map(|x| x * 2 + channel);
                    chroma.blend(first, second, chroma_x.share)
                });
                let colour = [
                    light + 1.772 * blue - 0.886 * 255.0,
                    light - 0.3441 * blue - 0.7141 * red + 0.5291 * 255.0,
                    light + 1.402 * red - 0.701 * 255.0,
                ];
                // The cast keeps what lies outside of a byte at its ends.
                bgra.extend(colour.map(|v| (v + 0.5) as u8));
                bgra.push(u8::MAX);
            }
        }
        bgra
    }

    /// The colour at `(x, y)`, both from 0 to 1.
    pub fn rgb(&self, x: f32, y: f32) -> [f32; 3] {
        let bgra = self.bgra(&[x], &[y]);
        [bgra[2], bgra[1], bgra[0]].map(|v| f32::from(v) / 255.0)
    }
}

/// Where a linear texture sampler looks along one side of a plane: at two neighbours, of which the
/// second has this `share`.
struct Tap {
    first: usize,
    second: usize,
    share: f32,
}

impl Tap {
    fn new(at: f32, size: usize) -> Self {
        let at = (at * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
        let first = at as usize;
        Self { first, second: (first + 1).min(size - 1), share: at.fract() }
    }

    fn rows<'a>(&self, plane: &'a [u8], stride: usize) -> Rows<'a> {
        let [first, second] = [self.first, self.second].map(|y| &plane[y * stride..][..stride]);
        Rows { first, second, share: self.share }
    }
}

/// Two neighbouring rows of a plane, of which the second has this `share`.
struct Rows<'a> {
    first: &'a [u8],
    second: &'a [u8],
    share: f32,
}

impl Rows<'_> {
    #[inline]
    fn blend(&self, left: usize, right: usize, share: f32) -> f32 {
        let along = |row: &[u8]| {
            let [left, right] = [row[left], row[right]].map(f32::from);
            left + (right - left) * share
        };
        let [first, second] = [along(self.first), along(self.second)];
        first + (second - first) * self.share
    }
}

/// The parameter sets of an `avcC` record, and how many bytes give the length of each unit that
/// follows in the stream.
fn parameter_sets(avcc: &[u8]) -> Option<(Vec<&[u8]>, i32)> {
    let length_prefix = i32::from(avcc.get(4)? & 3) + 1;
    let mut rest = avcc.get(5..)?;
    let mut sets = Vec::new();
    // Sequence sets come first, their count sharing its byte with reserved bits, then picture sets.
    for count_bits in [0x1f, 0xff] {
        let count = rest.first()? & count_bits;
        rest = &rest[1..];
        for _ in 0..count {
            let size = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
            sets.push(rest.get(2..2 + size)?);
            rest = &rest[2 + size..];
        }
    }
    (sets.len() >= 2).then_some((sets, length_prefix))
}

/// Describes H.264 to the decoder, from an `avcC` record.
fn h264_format(avcc: &[u8]) -> Result<CFType, OSStatus> {
    let (sets, length_prefix) = parameter_sets(avcc).ok_or(UNSUPPORTED)?;
    let starts: Vec<_> = sets.iter().map(|set| set.as_ptr()).collect();
    let sizes: Vec<_> = sets.iter().map(|set| set.len()).collect();
    let mut format = ptr::null();
    // SAFETY: both lists describe `sets`, which outlives the call. It returns a format to own.
    unsafe {
        check(CMVideoFormatDescriptionCreateFromH264ParameterSets(
            kCFAllocatorDefault,
            sets.len(),
            starts.as_ptr(),
            sizes.as_ptr(),
            length_prefix,
            &mut format,
        ))?;
        Ok(CFType::wrap_under_create_rule(format))
    }
}

/// Describes VP9 of 8 bits per channel to the decoder, from its size and its first key frame.
fn vp9_format([width, height]: [u16; 2], key_frame: &[u8]) -> Result<CFType, OSStatus> {
    // Marker, profile, and whether this repeats a frame; the sync code; matrix and range.
    let &[start, 0x49, 0x83, 0x42, colour, ..] = key_frame else {
        return Err(UNSUPPORTED);
    };
    if start & 0b1111_1100 != 0b1000_0000 {
        return Err(UNSUPPORTED);
    }
    let sd_matrix = matches!(colour >> 5, 1 | 3);
    let full_range = colour >> 4 & 1;
    let matrix_code = if sd_matrix { 6 } else { 1 };
    // Version and flags, profile, level, depth with chroma layout and range, primaries, transfer.
    let record = [1, 0, 0, 0, 0, 51, 8 << 4 | 1 << 1 | full_range, 1, 1, matrix_code, 0, 0];
    let atoms = CFDictionary::from_CFType_pairs(&[(
        CFString::from_static_string("vpcC"),
        CFData::from_buffer(&record),
    )]);
    // SAFETY: the arguments are valid for the call, which returns a format to own.
    unsafe {
        let matrix = if sd_matrix {
            kCVImageBufferYCbCrMatrix_ITU_R_601_4
        } else {
            kCVImageBufferYCbCrMatrix_ITU_R_709_2
        };
        let extensions = CFDictionary::from_CFType_pairs(&[
            (
                name(kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms),
                atoms.as_CFType(),
            ),
            (name(kCMFormatDescriptionExtension_YCbCrMatrix), name(matrix).as_CFType()),
            (
                name(kCMFormatDescriptionExtension_FullRangeVideo),
                CFBoolean::from(full_range == 1).as_CFType(),
            ),
        ]);
        VTRegisterSupplementalVideoDecoderIfAvailable(VP9);
        let mut format = ptr::null();
        check(CMVideoFormatDescriptionCreate(
            kCFAllocatorDefault,
            VP9,
            width.into(),
            height.into(),
            extensions.as_concrete_TypeRef(),
            &mut format,
        ))?;
        Ok(CFType::wrap_under_create_rule(format))
    }
}

/// Pictures the session has decoded, each with the moment it is shown at, and the last failure.
#[derive(Default)]
struct Output {
    pictures: Vec<(i32, VideoSurface)>,
    failure: OSStatus,
}

extern "C" fn on_picture(
    context: *mut c_void,
    _frame: *mut c_void,
    status: OSStatus,
    _flags: u32,
    picture: CVPixelBufferRef,
    shown_at: CMTime,
    _duration: CMTime,
) {
    // SAFETY: `context` is the box of the `Decoder` that owns the session calling this.
    let mut output = unsafe { &*context.cast::<Mutex<Output>>() }.lock();
    if status != 0 {
        output.failure = status;
    } else if !picture.is_null() {
        // SAFETY: the session lends a valid buffer, and this takes a reference of its own.
        let surface = VideoSurface(unsafe { CVPixelBuffer::wrap_under_get_rule(picture) });
        output.pictures.push((shown_at.value as i32, surface));
    }
}

struct Decoder {
    session: SessionRef,
    format: CFType,
    /// Boxed, because the session keeps its address.
    output: Box<Mutex<Output>>,
}

impl Decoder {
    fn new(format: CFType) -> Result<Self, OSStatus> {
        let nothing = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
        let layout = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange as i32;
        let mut pictures = unsafe {
            vec![
                (name(kCVPixelBufferPixelFormatTypeKey), CFNumber::from(layout).as_CFType()),
                (name(kCVPixelBufferMetalCompatibilityKey), CFBoolean::true_value().as_CFType()),
                (name(kCVPixelBufferIOSurfacePropertiesKey), nothing.as_CFType()),
            ]
        };
        let size = unsafe { CMVideoFormatDescriptionGetDimensions(format.as_CFTypeRef()) };
        if let Some((width, height)) = shrunk(size.width, size.height) {
            unsafe {
                pictures.push((name(kCVPixelBufferWidthKey), CFNumber::from(width).as_CFType()));
                pictures.push((name(kCVPixelBufferHeightKey), CFNumber::from(height).as_CFType()));
            }
        }
        let pictures = CFDictionary::from_CFType_pairs(&pictures);
        // Without a media engine `ffmpeg` decodes on more cores than Apple's decoder uses.
        let hardware = CFDictionary::from_CFType_pairs(&[(
            name(unsafe { kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder }),
            CFBoolean::true_value().as_CFType(),
        )]);

        let output = Box::new(Mutex::new(Output::default()));
        let callback = OutputCallbackRecord {
            callback: on_picture,
            context: ptr::from_ref(&*output).cast(),
        };
        let mut session = ptr::null();
        // SAFETY: the arguments are valid, and `output` stays at its address until `drop`.
        check(unsafe {
            VTDecompressionSessionCreate(
                kCFAllocatorDefault,
                format.as_CFTypeRef(),
                hardware.as_concrete_TypeRef(),
                pictures.as_concrete_TypeRef(),
                &callback,
                &mut session,
            )
        })?;
        let decoder = Self { session, format, output };

        // HD video uses the BT.709 matrix and GPUI's shader BT.601: without this, colours shift.
        let matrix = CFDictionary::from_CFType_pairs(&[(
            name(unsafe { kVTPixelTransferPropertyKey_DestinationYCbCrMatrix }),
            name(unsafe { kCVImageBufferYCbCrMatrix_ITU_R_601_4 }).as_CFType(),
        )]);
        check(unsafe {
            VTSessionSetProperty(
                decoder.session,
                kVTDecompressionPropertyKey_PixelTransferProperties,
                matrix.as_CFTypeRef(),
            )
        })?;
        Ok(decoder)
    }

    /// Decodes one picture. With `wanted` unset it only serves as a reference for later ones.
    fn decode(&mut self, data: &[u8], shown_at: i32, wanted: bool) -> Result<(), OSStatus> {
        let mut block = ptr::null();
        // SAFETY: the block allocates its own memory, and `data` is copied into it.
        let block = unsafe {
            check(CMBlockBufferCreateWithMemoryBlock(
                kCFAllocatorDefault,
                ptr::null_mut(),
                data.len(),
                kCFAllocatorDefault,
                ptr::null(),
                0,
                data.len(),
                0,
                &mut block,
            ))?;
            let block = CFType::wrap_under_create_rule(block);
            check(CMBlockBufferReplaceDataBytes(
                data.as_ptr().cast(),
                block.as_CFTypeRef(),
                0,
                data.len(),
            ))?;
            block
        };
        let timing = SampleTiming {
            duration: CMTime::UNKNOWN,
            shown_at: CMTime::from_ms(shown_at),
            coded_at: CMTime::UNKNOWN,
        };
        let mut sample = ptr::null();
        // SAFETY: one sample with one timing and one size, all alive for the call.
        let sample = unsafe {
            check(CMSampleBufferCreateReady(
                kCFAllocatorDefault,
                block.as_CFTypeRef(),
                self.format.as_CFTypeRef(),
                1,
                1,
                &timing,
                1,
                &data.len(),
                &mut sample,
            ))?;
            CFType::wrap_under_create_rule(sample)
        };
        let flags = if wanted { 0 } else { DO_NOT_OUTPUT_FRAME };
        // SAFETY: without the asynchronous flag, `on_picture` has run by the time this returns.
        check(unsafe {
            VTDecompressionSessionDecodeFrame(
                self.session,
                sample.as_CFTypeRef(),
                flags,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })?;
        check(std::mem::take(&mut self.output.lock().failure))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the session is owned here, and after this it no longer calls `on_picture`.
        unsafe {
            VTDecompressionSessionInvalidate(self.session);
            CFRelease(self.session);
        }
    }
}

/// The size that fits a picture inside [`MAX_WIDTH`] x [`MAX_HEIGHT`], if it does not already.
fn shrunk(width: i32, height: i32) -> Option<(i32, i32)> {
    let scale = (f64::from(MAX_WIDTH) / f64::from(width))
        .min(f64::from(MAX_HEIGHT) / f64::from(height));
    let even = |v: i32| ((f64::from(v) * scale / 2.0).round() as i32 * 2).max(2);
    (scale < 1.0).then(|| (even(width), even(height)))
}

/// One part of a compressed stream.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// What follows needs a decoder for [`PictureStream::format`].
    Setup,
    /// A compressed picture, with the milliseconds at which it is decoded and shown.
    Picture { coded_at: i32, shown_at: i32 },
}

/// A compressed stream, as `ffmpeg` pipes it over. It is read through a function that fills a buffer,
/// or returns `false` at the end of the stream.
trait PictureStream {
    /// Moves on to the next part, or returns `None` at the end.
    fn next(&mut self) -> Result<Option<Part>, OSStatus>;
    /// Describes the pictures to a decoder, once [`Part::Setup`] was returned.
    fn format(&self) -> Result<CFType, OSStatus>;
    /// The bytes of the picture that was returned last.
    fn data(&self) -> &[u8];
}

/// H.264 in FLV: a sequence of tags, some of which hold video.
struct FlvReader<F> {
    fill: F,
    started: bool,
    body: Vec<u8>,
}

impl<F> FlvReader<F> {
    /// Bytes in front of the data of a video tag: codec, kind of packet and a 24-bit time offset.
    const PREFIX: usize = 5;

    fn new(fill: F) -> Self {
        Self { fill, started: false, body: Vec::new() }
    }
}

impl<F: FnMut(&mut [u8]) -> bool> PictureStream for FlvReader<F> {
    fn format(&self) -> Result<CFType, OSStatus> {
        h264_format(self.data())
    }

    fn data(&self) -> &[u8] {
        self.body.get(Self::PREFIX..).unwrap_or(&[])
    }

    fn next(&mut self) -> Result<Option<Part>, OSStatus> {
        if !self.started {
            let mut header = [0; 13];
            if !(self.fill)(&mut header) {
                return Ok(None);
            }
            self.started = true;
        }
        loop {
            let mut head = [0; 11];
            if !(self.fill)(&mut head) {
                return Ok(None);
            }
            let size = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
            self.body.resize(size, 0);
            if !(self.fill)(&mut self.body) || !(self.fill)(&mut [0; 4]) {
                return Ok(None);
            }
            let &[kind, packet, o1, o2, o3, ..] = self.body.as_slice() else {
                continue;
            };
            if head[0] != 9 {
                continue;
            }
            if kind & 0x8f != FLV_H264 {
                return Err(UNSUPPORTED);
            }
            // 31 bits with the highest byte last. Pictures between a key frame and the moment asked
            // for lie before zero.
            let raw = u32::from_be_bytes([head[7], head[4], head[5], head[6]]);
            let coded_at = (raw << 1) as i32 >> 1;
            match packet {
                0 => return Ok(Some(Part::Setup)),
                1 => {
                    let offset = i32::from_be_bytes([o1, o2, o3, 0]) >> 8;
                    return Ok(Some(Part::Picture { coded_at, shown_at: coded_at + offset }));
                }
                _ => {}
            }
        }
    }
}

/// VP9 in IVF: a header with the size of the pictures and the length of a tick, then the pictures.
struct IvfReader<F> {
    fill: F,
    size: [u16; 2],
    ms_per_tick: f64,
    body: Vec<u8>,
    /// The first picture, which waits until the decoder it describes is set up.
    first: Option<Part>,
    started: bool,
}

impl<F: FnMut(&mut [u8]) -> bool> IvfReader<F> {
    fn new(fill: F) -> Self {
        Self {
            fill,
            size: [0; 2],
            ms_per_tick: 0.0,
            body: Vec::new(),
            first: None,
            started: false,
        }
    }

    fn picture(&mut self) -> Option<Part> {
        let mut head = [0; 12];
        if !(self.fill)(&mut head) {
            return None;
        }
        let [s0, s1, s2, s3, time @ ..] = head;
        self.body.resize(u32::from_le_bytes([s0, s1, s2, s3]) as usize, 0);
        let shown_at = (i64::from_le_bytes(time) as f64 * self.ms_per_tick).round() as i32;
        // VP9 has no pictures that are shown out of order.
        (self.fill)(&mut self.body).then_some(Part::Picture { coded_at: shown_at, shown_at })
    }
}

impl<F: FnMut(&mut [u8]) -> bool> PictureStream for IvfReader<F> {
    fn format(&self) -> Result<CFType, OSStatus> {
        vp9_format(self.size, &self.body)
    }

    fn data(&self) -> &[u8] {
        &self.body
    }

    fn next(&mut self) -> Result<Option<Part>, OSStatus> {
        if self.started {
            return Ok(self.first.take().or_else(|| self.picture()));
        }
        self.started = true;
        let mut header = [0; 32];
        if !(self.fill)(&mut header) {
            return Ok(None);
        }
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| header[at + i]));
        if &header[8..12] != b"VP90" || number(16) == 0 {
            return Err(UNSUPPORTED);
        }
        let size = number(12);
        self.size = [size as u16, (size >> 16) as u16];
        self.ms_per_tick = 1000.0 * f64::from(number(20)) / f64::from(number(16));
        self.first = self.picture();
        Ok(self.first.map(|_| Part::Setup))
    }
}

/// Reads a pipe ahead of the decoder, so that a connection that stalls for a moment does not hold up
/// the picture.
struct ReadAhead {
    pieces: Receiver<Vec<u8>>,
    piece: Vec<u8>,
    used: usize,
}

impl ReadAhead {
    fn new(mut pipe: impl Read + Send + 'static) -> std::io::Result<Self> {
        let (sender, pieces) = sync_channel(PIECES_AHEAD);
        thread::Builder::new().name("zeflux-vid-pipe".into()).spawn(move || {
            let mut buffer = vec![0; PIECE_SIZE];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => return,
                    // Nobody takes the pieces once the decoder is gone.
                    Ok(size) if sender.send(buffer[..size].to_vec()).is_err() => return,
                    Ok(_) => {}
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        })?;
        Ok(Self { pieces, piece: Vec::new(), used: 0 })
    }

    /// Returns `false` if the stream ends before `buffer` is full.
    fn fill(&mut self, mut buffer: &mut [u8]) -> bool {
        while !buffer.is_empty() {
            if self.used == self.piece.len() {
                let Ok(piece) = self.pieces.recv() else {
                    return false;
                };
                (self.piece, self.used) = (piece, 0);
            }
            let size = buffer.len().min(self.piece.len() - self.used);
            let (now, later) = buffer.split_at_mut(size);
            now.copy_from_slice(&self.piece[self.used..][..size]);
            self.used += size;
            buffer = later;
        }
        true
    }
}

/// Decoders return pictures in the order they were coded. This puts them in the order they are shown.
struct ShowOrder<T> {
    /// The picture to show next comes last.
    waiting: Vec<(i32, T)>,
}

impl<T> ShowOrder<T> {
    fn add(&mut self, shown_at: i32, picture: T) {
        let place = self.waiting.partition_point(|(other, _)| *other > shown_at);
        self.waiting.insert(place, (shown_at, picture));
    }

    /// The next picture, provided that everything coded after `coded_at` is shown after it.
    fn next(&mut self, coded_at: i32) -> Option<(i32, T)> {
        if self.waiting.last()?.0 > coded_at {
            return None;
        }
        self.waiting.pop()
    }
}

/// Decodes the stream that comes out of `pipe` and hands each picture to `show`, for as long as
/// `wanted` says so and `show` returns `true`. Times are in milliseconds from the moment the stream was
/// asked to start at.
///
/// Pictures last `frame_ms`; those over before that moment are only decoded. Pictures that follow
/// the previous one by less than `min_gap_ms` are left out.
///
/// Fails when the media engine cannot decode the stream.
pub(crate) fn play(
    codec: Codec,
    pipe: impl Read + Send + 'static,
    wanted: impl Fn() -> bool,
    frame_ms: i32,
    min_gap_ms: i32,
    show: impl FnMut(i32, VideoSurface) -> bool,
) -> Result<(), OSStatus> {
    let mut ahead = ReadAhead::new(pipe).map_err(|_| UNSUPPORTED)?;
    let fill = |buffer: &mut [u8]| wanted() && ahead.fill(buffer);
    match codec {
        Codec::H264 => decode(FlvReader::new(fill), frame_ms, min_gap_ms, show),
        Codec::Vp9 => decode(IvfReader::new(fill), frame_ms, min_gap_ms, show),
    }
}

fn decode(
    mut stream: impl PictureStream,
    frame_ms: i32,
    min_gap_ms: i32,
    mut show: impl FnMut(i32, VideoSurface) -> bool,
) -> Result<(), OSStatus> {
    let mut decoder: Option<Decoder> = None;
    let mut order = ShowOrder { waiting: Vec::new() };
    let mut bad_pictures = 0;
    let mut last_shown = None;
    let mut show_until = |order: &mut ShowOrder<VideoSurface>, coded_at: i32| {
        while let Some((shown_at, picture)) = order.next(coded_at) {
            if last_shown.is_some_and(|last| shown_at - last < min_gap_ms) {
                continue;
            }
            last_shown = Some(shown_at);
            if !show(shown_at, picture) {
                return false;
            }
        }
        true
    };

    while let Some(part) = stream.next()? {
        let shown = match part {
            Part::Setup => {
                let shown = show_until(&mut order, i32::MAX);
                decoder = Some(Decoder::new(stream.format()?)?);
                shown
            }
            Part::Picture { coded_at, shown_at } => {
                let decoder = decoder.as_mut().ok_or(UNSUPPORTED)?;
                match decoder.decode(stream.data(), shown_at, shown_at + frame_ms > 0) {
                    Ok(()) => bad_pictures = 0,
                    Err(status) if bad_pictures == MAX_BAD_PICTURES => return Err(status),
                    Err(_) => bad_pictures += 1,
                }
                for (shown_at, picture) in decoder.output.lock().pictures.drain(..) {
                    order.add(shown_at, picture);
                }
                show_until(&mut order, coded_at)
            }
        };
        if !shown {
            return Ok(());
        }
    }
    show_until(&mut order, i32::MAX);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waveform::resolve_ffmpeg_bin;
    use std::process::{Command, Stdio};

    fn video_tag(time: i32, body: &[u8]) -> Vec<u8> {
        let [a, b, c, d] = time.to_be_bytes();
        let size = (body.len() as u32).to_be_bytes();
        let mut tag = vec![9, size[1], size[2], size[3], b, c, d, a & 0x7f, 0, 0, 0];
        tag.extend_from_slice(body);
        tag.extend_from_slice(&[0; 4]);
        tag
    }

    fn filled_from(bytes: Vec<u8>) -> impl FnMut(&mut [u8]) -> bool {
        let mut at = 0;
        move |buf| {
            let Some(next) = bytes.get(at..at + buf.len()) else {
                return false;
            };
            buf.copy_from_slice(next);
            at += buf.len();
            true
        }
    }

    fn reader(tags: Vec<Vec<u8>>) -> FlvReader<impl FnMut(&mut [u8]) -> bool> {
        FlvReader::new(filled_from([vec![0; 13], tags.concat()].concat()))
    }

    #[test]
    fn flv_times_keep_their_sign_and_other_tags_are_skipped() {
        let mut sound = video_tag(0, &[0xaf, 1, 0, 0, 0, 9]);
        sound[0] = 8;
        let mut flv = reader(vec![
            video_tag(-3800, &[0x17, 0, 0, 0, 0, 1, 2, 3]),
            sound,
            video_tag(-3800, &[0x17, 1, 0, 0, 83, 4]),
            video_tag(40_000_000, &[0x27, 1, 0xff, 0xff, 0xfe, 5, 6]),
        ]);
        assert_eq!(flv.next(), Ok(Some(Part::Setup)));
        assert_eq!(flv.data(), [1, 2, 3]);
        let before = Part::Picture { coded_at: -3800, shown_at: -3717 };
        assert_eq!(flv.next(), Ok(Some(before)));
        assert_eq!(flv.data(), [4]);
        let late = Part::Picture { coded_at: 40_000_000, shown_at: 39_999_998 };
        assert_eq!(flv.next(), Ok(Some(late)));
        assert_eq!(flv.next(), Ok(None), "a stream that breaks off just ends");
    }

    #[test]
    fn flv_with_another_codec_is_refused() {
        for body in [[0x12, 0, 0, 0, 0, 0], [0x90, b'h', b'v', b'c', b'1', 0]] {
            assert_eq!(reader(vec![video_tag(0, &body)]).next(), Err(UNSUPPORTED));
        }
    }

    #[test]
    fn ivf_times_follow_the_tick_of_the_stream() {
        let mut header = b"DKIF\0\0\x20\0VP90".to_vec();
        header.extend([0x80, 0x07, 0x38, 0x04]); // 1920 x 1080
        header.extend(90_000u32.to_le_bytes());
        header.extend(1u32.to_le_bytes());
        header.extend([0; 8]);
        let picture = |ticks: i64, data: &[u8]| {
            [&(data.len() as u32).to_le_bytes()[..], &ticks.to_le_bytes(), data].concat()
        };
        let bytes = [header, picture(-45_000, &[1, 2]), picture(3_003, &[3])].concat();
        let mut ivf = IvfReader::new(filled_from(bytes));
        assert_eq!(ivf.next(), Ok(Some(Part::Setup)));
        assert_eq!((ivf.size, ivf.data()), ([1920, 1080], &[1, 2][..]));
        let picture = |at| Ok(Some(Part::Picture { coded_at: at, shown_at: at }));
        assert_eq!(ivf.next(), picture(-500));
        assert_eq!(ivf.data(), [1, 2], "the picture that described the stream is decoded as well");
        assert_eq!(ivf.next(), picture(33));
        assert_eq!(ivf.next(), Ok(None));
    }

    #[test]
    fn only_vp9_that_starts_with_a_plain_key_frame_is_described() {
        let size = [640, 360];
        assert!(vp9_format(size, &[0x82, 0x49, 0x83, 0x42, 0x40]).is_ok());
        for frame in [
            &[0x86, 0x49, 0x83, 0x42, 0x40][..], // not a key frame
            &[0x92, 0x49, 0x83, 0x42, 0x40],     // profile 2: 10 bits per channel
            &[0xa2, 0x49, 0x83, 0x42, 0x40],     // profile 1: another chroma layout
            &[0x82, 0x49],
        ] {
            assert!(vp9_format(size, frame).is_err(), "{frame:x?}");
        }
    }

    #[test]
    fn reading_ahead_keeps_every_byte_in_order() {
        /// Hands out as much as fits, in uneven portions.
        struct Uneven(Vec<u8>, usize);
        impl Read for Uneven {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let size = (self.1 * 7919 % 5000 + 1).min(self.0.len()).min(buffer.len());
                buffer[..size].copy_from_slice(&self.0[..size]);
                self.0.drain(..size);
                self.1 += 1;
                Ok(size)
            }
        }
        let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let mut ahead = ReadAhead::new(Uneven(bytes.clone(), 0)).unwrap();
        let mut read = Vec::new();
        for size in [1, 11, 70_000, 0, 200_000, 29_988] {
            let mut part = vec![0; size];
            assert!(ahead.fill(&mut part));
            read.extend(part);
        }
        assert_eq!(read, bytes);
        assert!(!ahead.fill(&mut [0]), "the stream is over");
    }

    #[test]
    fn pictures_leave_in_the_order_they_are_shown() {
        let mut order = ShowOrder { waiting: Vec::new() };
        let mut shown = Vec::new();
        // Key frame, then a picture shown last, then the two between them.
        for (coded_at, shown_at) in [(-83, 0), (-42, 125), (0, 42), (42, 83), (83, 167)] {
            order.add(shown_at, shown_at);
            while let Some((at, _)) = order.next(coded_at) {
                shown.push(at);
            }
        }
        assert_eq!(shown, [0, 42, 83], "nothing leaves while an earlier picture may still come");
        while let Some((at, _)) = order.next(i32::MAX) {
            shown.push(at);
        }
        assert_eq!(shown, [0, 42, 83, 125, 167]);
    }

    #[test]
    fn a_damaged_decoder_record_is_refused() {
        let record = [1, 100, 0, 40, 0xff, 0xe1, 0, 2, 0x67, 1, 1, 0, 1, 0x68];
        let (sets, length_prefix) = parameter_sets(&record).expect("a complete record");
        assert_eq!((sets, length_prefix), (vec![&[0x67, 1][..], &[0x68][..]], 4));
        for cut in 0..record.len() {
            assert!(parameter_sets(&record[..cut]).is_none(), "cut to {cut} bytes");
        }
    }

    #[test]
    fn only_pictures_beyond_the_limit_shrink() {
        assert_eq!(shrunk(1920, 1080), None);
        assert_eq!(shrunk(2560, 1440), None);
        assert_eq!(shrunk(3840, 2160), Some((2560, 1440)));
        assert_eq!(shrunk(2160, 3840), Some((810, 1440)));
    }

    /// Encodes `source` and decodes it from `start` on. `None` without a media engine.
    fn decoded(codec: Codec, source: &str, start: &str) -> Option<Vec<(i32, VideoSurface)>> {
        let (encoder, ending) = match codec {
            Codec::H264 => (["libx264", "-crf", "10", "-bf", "3"], "mp4"),
            Codec::Vp9 => (["libvpx-vp9", "-b:v", "20M", "-deadline", "realtime"], "webm"),
        };
        let name = format!("zeflux_{}_{:p}.{ending}", std::process::id(), source.as_ptr());
        let file = std::env::temp_dir().join(name);
        let encoded = Command::new(resolve_ffmpeg_bin())
            .args(["-y", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", source, "-c:v"])
            .args(encoder)
            .args(["-pix_fmt", "yuv420p", "-g", "48", "-colorspace", "bt709", "-color_range", "tv"])
            .arg(&file)
            .status()
            .is_ok_and(|status| status.success());
        if !encoded {
            return None;
        }
        let mut child = Command::new(resolve_ffmpeg_bin())
            .args(["-nostdin", "-loglevel", "error", "-ss", start, "-i"])
            .arg(&file)
            .args(codec.output_args())
            .stdout(Stdio::piped())
            .spawn()
            .expect("ffmpeg ran a moment ago");
        let pipe = child.stdout.take().expect("piped");
        let mut pictures = Vec::new();
        let result = play(
            codec,
            pipe,
            || true,
            42,
            0,
            |shown_at, picture| {
                pictures.push((shown_at, picture));
                true
            },
        );
        let _ = child.wait();
        let _ = std::fs::remove_file(&file);
        // Virtual machines have no media engine: the app falls back to `ffmpeg` there.
        result.ok().map(|()| pictures)
    }

    #[test]
    fn colours_survive_the_way_to_the_screen() {
        const COLOURS: [(&str, [u8; 3]); 6] = [
            ("0xffffff", [255, 255, 255]),
            ("0x00ff00", [0, 255, 0]),
            ("0xff0000", [255, 0, 0]),
            ("0x0000ff", [0, 0, 255]),
            ("0x804020", [128, 64, 32]),
            ("0x000000", [0, 0, 0]),
        ];
        let bars: String = COLOURS
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                format!(",drawbox=x={}:y=0:w=320:h=1080:color={name}:t=fill", i * 320)
            })
            .collect();
        let source = format!(
            "color=c=black:s=1920x1080:r=24:d=0.3,format=gbrp{bars},scale=out_color_matrix=bt709:out_range=tv"
        );
        for codec in [Codec::H264, Codec::Vp9] {
            let Some(pictures) = decoded(codec, &source, "0") else {
                continue;
            };
            let (_, picture) = pictures.last().expect("pictures");
            assert_eq!((picture.width(), picture.height()), (1920, 1080), "HD keeps its size");
            for (i, (name, wanted)) in COLOURS.iter().enumerate() {
                let got = picture.read(|bytes| bytes.rgb((i as f32 + 0.5) / 6.0, 0.5));
                for (wanted, got) in wanted.iter().zip(got.expect("a readable picture")) {
                    let off = (f32::from(*wanted) - got * 255.0).abs();
                    assert!(off <= 5.0, "{codec:?} {name}: expected {wanted}, got {}", got * 255.0);
                }
            }
        }
    }

    #[test]
    fn seeking_shows_the_picture_of_that_moment_and_nothing_before_it() {
        for codec in [Codec::H264, Codec::Vp9] {
            let Some(pictures) = decoded(codec, "testsrc=s=640x360:r=24:d=2", "1.25") else {
                continue;
            };
            let times: Vec<i32> = pictures.iter().map(|(at, _)| *at).collect();
            assert!((-41..=0).contains(&times[0]), "{codec:?} starts at {}", times[0]);
            assert!(times.windows(2).all(|t| t[0] < t[1]), "in the order they are shown: {times:?}");
            assert!((17..=19).contains(&times.len()), "{codec:?}: {} for 0.75 s", times.len());
        }
    }
}
