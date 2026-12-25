use gpui::RenderImage;
use image::{imageops, Frame, ImageBuffer, RgbaImage};
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use smallvec::{smallvec, SmallVec};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use zeflux_core::{default_app_data_dir, ensure_private_dir, Sha256Hasher};

/// Hard SSD thumbnail cache caps (#348): `<= 48 MiB` and `<= 400` files under `<app_data>/cache/thumbs/`.
const MAX_DISK_THUMB_BYTES: u64 = 48 * 1024 * 1024;
const MAX_DISK_THUMB_FILES: usize = 400;
const MAX_SINGLE_DISK_THUMB_BYTES: usize = 4 * 1024 * 1024;
const DISK_PRUNE_WRITE_CADENCE: u64 = 32;

/// Tight soft LRU cap for downscaled 16:9 cards (`448×252`, `451 KB`), paired with the hard
/// `ACTIVE_FRAME_PROTECT_EPOCHS` invariant so visible scroll feeds NEVER thrash or flicker (#182, #376).
/// Evicted off-screen cards reload in `< 1 ms` from the bounded SSD `cache/thumbs/` directory.
const MAX_CACHED_THUMBNAILS: usize = 56;
/// Dedicated tiny-avatar soft cap (`128` entries × `44×44` BGRA = `< 1 MB` total) isolated from
/// card/hero feed churn so scrolling Watch/Channel or Rail subs NEVER flickers (#159, #182, #376).
const MAX_CACHED_AVATARS: usize = 128;
/// Separate soft cap for full-bleed aspect-cropped Hero backdrops (`6` entries — Watch Home uses 5 picks).
const MAX_CACHED_HERO_BACKDROPS: usize = 6;
/// Strict cap on `352×352` Pulse Stage vinyl discs (`<= 2` active: current track + crossfade prev, #376).
const MAX_CACHED_LARGE_CIRCLES: usize = 2;
/// Max compressed JPEG/WebP payload size retained in RAM per entry (`<= 512 KiB`; typical ~15–25 KB).
/// Larger payloads fall back seamlessly to the SSD disk cache when deriving variants.
const MAX_IN_MEM_ENCODED_BYTES: usize = 512 * 1024;
/// HARD INVARIANT (#182): LRU eviction is strictly forbidden from evicting any image looked up
/// within the last `8` UI render frames (`current_epoch - last_seen_epoch <= 8`).
const ACTIVE_FRAME_PROTECT_EPOCHS: u64 = 8;
/// Retry cooldown for failed URLs (`>= 30s`) so transient 404s never spin-retry on render.
const FAILED_RETRY_COOLDOWN: Duration = Duration::from_secs(30);
/// Crisp 2× Retina dimensions for standard cards (`448×252` = `451 KB` vs `921 KB` — 2.04× lighter in CPU+Metal, #376).
pub const CARD_THUMB_MAX_W: u32 = 448;
pub const CARD_THUMB_MAX_H: u32 = 252;
/// Crisp 2× Retina dimensions for full-bleed Cinema Hero backdrop (`960×540` = `2.07 MB` vs `3.69 MB`, #376).
pub const HERO_THUMB_MAX_W: u32 = 960;
pub const HERO_THUMB_MAX_H: u32 = 540;
/// 2× Retina pixel size for exact `1:1` square album art (`40×40` / `44×44` logical).
pub const SQUARE_THUMB_SIDE_PX: u32 = 96;
/// 2× Retina pixel diameter for anti-aliased circular artwork (`44×44` Capsule & Queue discs).
pub const CIRCLE_THUMB_DIAMETER_PX: u32 = 88;
/// Crisp 2× Retina pixel diameter for tiny circular channel/account avatars (`44×44` = `~7.7 KB`, 128 ≈ `< 1 MB`).
pub const AVATAR_CIRCLE_DIAMETER_PX: u32 = 44;
/// Crisp 2× Retina pixel diameter for the centered `176×176` spinning album disc in Pulse Stage.
pub const STAGE_DISC_DIAMETER_PX: u32 = 352;

/// Large artwork variants decoded off the UI thread from the best available source image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtKind {
    /// Square cover for shelf tiles up to `180` logical px.
    Tile,
    /// Square cover for the full Stage up to `520` logical px.
    Stage,
    /// Heavily blurred dark wash of the artwork for full-bleed backdrops under white text.
    Ambient,
}

impl ArtKind {
    const ALL: [Self; 3] = [Self::Tile, Self::Stage, Self::Ambient];

    /// Soft LRU cap: `24 × 506 KB` tiles, two Stage covers (current + crossfade), three washes.
    const fn cache_cap(self) -> usize {
        match self {
            Self::Tile => 24,
            Self::Stage => 2,
            Self::Ambient => 3,
        }
    }
}

/// Physical side of [`ArtKind::Tile`] and [`ArtKind::Stage`] covers (`2×` Retina).
const TILE_COVER_SIDE_PX: u32 = 360;
const STAGE_COVER_SIDE_PX: u32 = 1040;
/// The wash only carries low frequencies; Metal upscales this invisibly.
const AMBIENT_W: u32 = 480;
const AMBIENT_H: u32 = 300;

enum ArtEntry {
    Loading,
    Ready {
        image: Arc<RenderImage>,
        tint: [f32; 3],
    },
    Failed(Instant),
}

struct ArtSlot {
    entry: ArtEntry,
    last_seen_epoch: AtomicU64,
}

#[derive(Clone)]
pub struct CachedThumbVariants {
    /// Full aspect-preserved BGRA `RenderImage` (for 16:9 video cards & Hero).
    pub full: Arc<RenderImage>,
    /// Compact original compressed JPEG/WebP bytes (`~15–25 KB`, **50× smaller** than uncompressed `RgbaImage`)
    /// so `square` / `circle` / `large_circle` / `hero_crop` variants can be decoded on demand and
    /// their temporary `RgbaImage` dropped immediately (#376).
    pub encoded_bytes: Option<Arc<[u8]>>,
    /// Dominant ambient RGB `[0..1; 3]` sampled right during decode (0 extra overhead).
    pub dominant_rgb: [f32; 3],
    /// Lazily built exact `1:1` square BGRA `RenderImage` (pixel-aligned for rounded squares).
    pub square: Option<Arc<RenderImage>>,
    /// Lazily built exact `1:1` BGRA `RenderImage` with silky 1.5px smoothstep circular alpha mask.
    pub circle: Option<Arc<RenderImage>>,
    /// Lazily built crisp `352×352` 2× Retina circular disc for the centered `176×176` Pulse Stage artwork.
    pub large_circle: Option<Arc<RenderImage>>,
    /// Lazily built aspect-matched Hero backdrop crop (`(quantized_aspect_x10, image)`) so
    /// `window.paint_image(hero_bounds, Corners::all(24px))` renders with ZERO corner bleed or stretch.
    pub hero_crop: Option<(u16, Arc<RenderImage>)>,
}

impl CachedThumbVariants {
    fn is_held(&self) -> bool {
        [
            Some(&self.full),
            self.square.as_ref(),
            self.circle.as_ref(),
            self.large_circle.as_ref(),
            self.hero_crop.as_ref().map(|(_, img)| img),
        ]
        .into_iter()
        .flatten()
        .any(is_held)
    }
}

#[derive(Clone)]
pub enum ThumbEntry {
    Loading,
    Ready(CachedThumbVariants),
    Failed(Instant),
}

#[derive(Clone)]
enum AvatarEntry {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(Instant),
}

/// A bitmap derived from a cached thumbnail.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Variant {
    Square,
    Circle,
    LargeCircle,
    Hero { aspect: f32, bucket: u16 },
}

impl Variant {
    /// The variant is defined on the artwork decoded to fit this box.
    fn source_box(self) -> (u32, u32) {
        match self {
            Self::Square | Self::Circle => (CARD_THUMB_MAX_W, CARD_THUMB_MAX_H),
            Self::LargeCircle | Self::Hero { .. } => (HERO_THUMB_MAX_W, HERO_THUMB_MAX_H),
        }
    }

    /// Size to load the thumbnail itself at when it is not cached yet.
    fn request_box(self) -> (u32, u32) {
        match self {
            Self::Hero { .. } => (HERO_THUMB_MAX_W, HERO_THUMB_MAX_H),
            _ => (CARD_THUMB_MAX_W, CARD_THUMB_MAX_H),
        }
    }

    fn get(self, v: &CachedThumbVariants) -> Option<&Arc<RenderImage>> {
        match self {
            Self::Square => v.square.as_ref(),
            Self::Circle => v.circle.as_ref(),
            Self::LargeCircle => v.large_circle.as_ref(),
            Self::Hero { bucket, .. } => {
                v.hero_crop.as_ref().filter(|(b, _)| *b == bucket).map(|(_, img)| img)
            }
        }
    }

    /// Store the variant and hand back the bitmap it replaces.
    fn put(self, v: &mut CachedThumbVariants, img: Arc<RenderImage>) -> Option<Arc<RenderImage>> {
        match self {
            Self::Square => v.square.replace(img),
            Self::Circle => v.circle.replace(img),
            Self::LargeCircle => v.large_circle.replace(img),
            Self::Hero { bucket, .. } => v.hero_crop.replace((bucket, img)).map(|(_, old)| old),
        }
    }

    /// Cut the variant out of decoded artwork, keeping its channel order.
    fn cut<C: Deref<Target = [u8]>>(self, src: &ImageBuffer<image::Rgba<u8>, C>) -> RgbaImage {
        match self {
            Self::Square => center_crop_square(src, SQUARE_THUMB_SIDE_PX),
            Self::Circle => circular_disc(src, CIRCLE_THUMB_DIAMETER_PX),
            Self::LargeCircle => circular_disc(src, STAGE_DISC_DIAMETER_PX),
            Self::Hero { aspect, .. } => aspect_crop(src, aspect),
        }
    }

    /// Cut the variant out of an already cached bitmap without decoding anything.
    fn cut_from_cached(self, full: &RenderImage) -> Option<Arc<RenderImage>> {
        let size = full.size(0);
        let (w, h) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
        if w == 0 || h == 0 {
            return None;
        }
        let bgra = ImageBuffer::from_raw(w, h, full.as_bytes(0)?)?;
        Some(Arc::new(RenderImage::new(smallvec![Frame::new(self.cut(&bgra))])))
    }
}

/// How the cached `full` bitmap relates to its source image.
#[derive(Clone, Copy, Debug)]
struct FullFit {
    /// Box the source was fitted into.
    decoded_for: (u32, u32),
    /// The source was small enough to be kept at its own size.
    native: bool,
}

impl FullFit {
    /// Whether decoding the source for `target` would yield exactly the pixels of `full`.
    fn matches(self, full: &RenderImage, target: (u32, u32)) -> bool {
        let size = full.size(0);
        self.decoded_for == target
            || (self.native
                && size.width.0 as i64 <= i64::from(target.0)
                && size.height.0 as i64 <= i64::from(target.1))
    }
}

struct ThumbSlot {
    entry: ThumbEntry,
    last_seen_epoch: AtomicU64,
    fit: Option<FullFit>,
    /// Variants looked up while the thumbnail was loading; the loader builds them along with it.
    wanted: Mutex<SmallVec<[Variant; 2]>>,
}

impl ThumbSlot {
    fn new(entry: ThumbEntry, epoch: u64) -> Self {
        Self {
            entry,
            last_seen_epoch: AtomicU64::new(epoch),
            fit: None,
            wanted: Mutex::default(),
        }
    }

    fn want(&self, variant: Variant) {
        let mut wanted = self.wanted.lock();
        if !wanted.contains(&variant) {
            wanted.push(variant);
        }
    }

    #[inline]
    fn touch(&self, epoch: u64) {
        self.last_seen_epoch.store(epoch, Ordering::Relaxed);
    }

    #[inline]
    fn last_seen(&self) -> u64 {
        self.last_seen_epoch.load(Ordering::Relaxed)
    }
}

struct AvatarSlot {
    entry: AvatarEntry,
    last_seen_epoch: AtomicU64,
}

impl AvatarSlot {
    fn new(entry: AvatarEntry, epoch: u64) -> Self {
        Self {
            entry,
            last_seen_epoch: AtomicU64::new(epoch),
        }
    }

    #[inline]
    fn touch(&self, epoch: u64) {
        self.last_seen_epoch.store(epoch, Ordering::Relaxed);
    }

    #[inline]
    fn last_seen(&self) -> u64 {
        self.last_seen_epoch.load(Ordering::Relaxed)
    }
}

/// Someone besides the cache keeps this bitmap, e.g. a recorded chrome pane whose scene still
/// samples its atlas tile. Such an entry counts as visible even though nobody looks it up.
#[inline]
fn is_held(image: &Arc<RenderImage>) -> bool {
    Arc::strong_count(image) > 1
}

struct CacheInner {
    entries: HashMap<String, ThumbSlot>,
    order: VecDeque<String>,
    hero_crop_order: VecDeque<String>,
    large_circle_order: VecDeque<String>,
    pinned: HashSet<String>,
    /// Isolated tiny-avatar LRU (`128` soft cap, circular BGRA only -> `< 1 MB` total RAM).
    avatars: HashMap<String, AvatarSlot>,
    avatar_order: VecDeque<String>,
    /// Large covers and washes, keyed by variant and normalized source URL.
    art: HashMap<(ArtKind, String), ArtSlot>,
    art_order: VecDeque<(ArtKind, String)>,
    evicted: Vec<Arc<RenderImage>>,
}

impl CacheInner {
    #[inline]
    fn is_protected_epoch(last_seen: u64, cur_epoch: u64) -> bool {
        cur_epoch.saturating_sub(last_seen) <= ACTIVE_FRAME_PROTECT_EPOCHS
    }

    fn is_thumb_protected(&self, key: &str, cur_epoch: u64) -> bool {
        self.pinned.contains(key)
            || self.entries.get(key).is_some_and(|slot| {
                Self::is_protected_epoch(slot.last_seen(), cur_epoch)
                    || matches!(&slot.entry, ThumbEntry::Ready(v) if v.is_held())
            })
    }

    fn push_evicted_variants(evicted: &mut Vec<Arc<RenderImage>>, v: CachedThumbVariants) {
        evicted.push(v.full);
        if let Some(sq) = v.square {
            evicted.push(sq);
        }
        if let Some(ci) = v.circle {
            evicted.push(ci);
        }
        if let Some(lci) = v.large_circle {
            evicted.push(lci);
        }
        if let Some((_, hc)) = v.hero_crop {
            evicted.push(hc);
        }
    }

    fn evict_oldest_if_full(&mut self, cur_epoch: u64, target_cap: usize) {
        let mut attempts = self.order.len();
        while self.entries.len() > target_cap && attempts > 0 {
            attempts -= 1;
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if self.is_thumb_protected(&oldest, cur_epoch) {
                // HARD INVARIANT: never evict pinned OR active-route images (<= 8 epochs old)!
                self.order.push_back(oldest);
                continue;
            }
            if let Some(slot) = self.entries.remove(&oldest) {
                if let ThumbEntry::Ready(variants) = slot.entry {
                    if variants.hero_crop.is_some() {
                        self.hero_crop_order.retain(|u| u != &oldest);
                    }
                    if variants.large_circle.is_some() {
                        self.large_circle_order.retain(|u| u != &oldest);
                    }
                    Self::push_evicted_variants(&mut self.evicted, variants);
                }
            }
        }
    }

    fn evict_oldest_avatar_if_full(&mut self, cur_epoch: u64, target_cap: usize) {
        let mut attempts = self.avatar_order.len();
        while self.avatars.len() > target_cap && attempts > 0 {
            attempts -= 1;
            let Some(oldest) = self.avatar_order.pop_front() else {
                break;
            };
            let protected = self.pinned.contains(&oldest)
                || self.avatars.get(&oldest).is_some_and(|slot| {
                    Self::is_protected_epoch(slot.last_seen(), cur_epoch)
                        || matches!(&slot.entry, AvatarEntry::Ready(img) if is_held(img))
                });
            if protected {
                self.avatar_order.push_back(oldest);
                continue;
            }
            if let Some(slot) = self.avatars.remove(&oldest) {
                if let AvatarEntry::Ready(img) = slot.entry {
                    self.evicted.push(img);
                }
            }
        }
    }

    fn evict_stale_hero_crops_if_full(&mut self, cur_epoch: u64, target_cap: usize) {
        let mut attempts = self.hero_crop_order.len();
        while self.hero_crop_order.len() > target_cap && attempts > 0 {
            attempts -= 1;
            let Some(oldest) = self.hero_crop_order.pop_front() else {
                break;
            };
            if self.is_thumb_protected(&oldest, cur_epoch) {
                self.hero_crop_order.push_back(oldest);
                continue;
            }
            if let Some(slot) = self.entries.get_mut(&oldest) {
                if let ThumbEntry::Ready(ref mut variants) = slot.entry {
                    if let Some((_, old_crop)) = variants.hero_crop.take() {
                        self.evicted.push(old_crop);
                    }
                }
            }
        }
    }

    /// Attach a derived bitmap to its thumbnail, keep the per-variant caps and queue whatever it
    /// displaces for `window.drop_image`. `None` when the thumbnail itself is gone.
    fn store_variant(
        &mut self,
        norm: &str,
        variant: Variant,
        img: &Arc<RenderImage>,
        cur_epoch: u64,
    ) -> Option<[f32; 3]> {
        let ThumbEntry::Ready(variants) = &mut self.entries.get_mut(norm)?.entry else {
            return None;
        };
        let dominant_rgb = variants.dominant_rgb;
        self.evicted.extend(variant.put(variants, Arc::clone(img)));
        self.note_capped_variant(norm, variant, cur_epoch);
        Some(dominant_rgb)
    }

    /// Record `norm` as the newest owner of a hero crop or large disc and evict beyond the caps.
    fn note_capped_variant(&mut self, norm: &str, variant: Variant, cur_epoch: u64) {
        match variant {
            Variant::Square | Variant::Circle => {}
            Variant::LargeCircle => {
                self.large_circle_order.retain(|u| u != norm);
                self.large_circle_order.push_back(norm.to_string());
                self.evict_stale_large_circles_if_full(MAX_CACHED_LARGE_CIRCLES);
            }
            Variant::Hero { .. } => {
                self.hero_crop_order.retain(|u| u != norm);
                self.hero_crop_order.push_back(norm.to_string());
                self.evict_stale_hero_crops_if_full(cur_epoch, MAX_CACHED_HERO_BACKDROPS);
            }
        }
    }

    fn art_count(&self, kind: ArtKind) -> usize {
        self.art_order.iter().filter(|(k, _)| *k == kind).count()
    }

    fn evict_oldest_art_if_full(&mut self, cur_epoch: u64, kind: ArtKind, target_cap: usize) {
        let mut excess = self.art_count(kind).saturating_sub(target_cap);
        if excess == 0 {
            return;
        }
        let CacheInner {
            art,
            art_order,
            evicted,
            ..
        } = self;
        art_order.retain(|key| {
            if excess == 0 || key.0 != kind {
                return true;
            }
            let visible = art.get(key).is_some_and(|slot| {
                Self::is_protected_epoch(slot.last_seen_epoch.load(Ordering::Relaxed), cur_epoch)
            });
            if visible {
                return true;
            }
            excess -= 1;
            if let Some(ArtSlot {
                entry: ArtEntry::Ready { image, .. },
                ..
            }) = art.remove(key)
            {
                evicted.push(image);
            }
            false
        });
    }

    /// Strictly cap `352×352` Pulse Stage vinyl discs and drop older tiles from Metal atlas (#376, #398).
    fn evict_stale_large_circles_if_full(&mut self, target_cap: usize) {
        while self.large_circle_order.len() > target_cap {
            let Some(oldest) = self.large_circle_order.pop_front() else {
                break;
            };
            if let Some(slot) = self.entries.get_mut(&oldest) {
                if let ThumbEntry::Ready(ref mut variants) = slot.entry {
                    if let Some(old_disc) = variants.large_circle.take() {
                        self.evicted.push(old_disc);
                    }
                }
            }
        }
    }
}

/// Deterministic collision-resistant filename (`<24-hex>.img`) using pure-Rust SHA-256 (#348).
pub fn disk_cache_filename(norm_url: &str) -> String {
    let mut h = Sha256Hasher::new();
    h.update(norm_url.as_bytes());
    let hex = h.finalize_hex();
    let prefix: String = hex.chars().take(24).collect();
    format!("{prefix}.img")
}

fn read_disk_cached_bytes(dir: &Path, norm_url: &str) -> Option<Vec<u8>> {
    let path = dir.join(disk_cache_filename(norm_url));
    let meta = std::fs::metadata(&path).ok()?;
    let len = meta.len();
    if len == 0 || len > MAX_SINGLE_DISK_THUMB_BYTES as u64 {
        return None;
    }
    std::fs::read(&path).ok()
}

fn write_disk_cached_bytes(dir: &Path, norm_url: &str, bytes: &[u8]) {
    if bytes.is_empty() || bytes.len() > MAX_SINGLE_DISK_THUMB_BYTES {
        return;
    }
    if ensure_private_dir(dir).is_err() {
        return;
    }
    let name = disk_cache_filename(norm_url);
    let final_path = dir.join(&name);
    let tmp_path = dir.join(format!("{name}.tmp.{}", std::process::id()));
    if std::fs::write(&tmp_path, bytes).is_ok() {
        if std::fs::rename(&tmp_path, &final_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

fn prune_disk_thumb_cache(dir: &Path, max_files: usize, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("img") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total_bytes = total_bytes.saturating_add(len);
                files.push((path, len, mtime));
            }
        }
    }
    if files.len() <= max_files && total_bytes <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, mtime)| *mtime);
    let mut remaining_files = files.len();
    for (path, len, _) in files {
        if remaining_files <= max_files && total_bytes <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            remaining_files = remaining_files.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

fn clear_disk_thumb_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Normalize protocol-relative (`//yt3.ggpht.com/...`) or `http://` image URLs to `https://`.
fn normalize_url(url: &str) -> Cow<'_, str> {
    let trimmed = url.trim();
    if trimmed.starts_with("//") {
        Cow::Owned(format!("https:{trimmed}"))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        Cow::Owned(format!("https://{rest}"))
    } else {
        Cow::Borrowed(trimmed)
    }
}

/// Bounded LRU asynchronous HTTP image cache decoding remote YouTube/Music thumbnails
/// into Metal-ready BGRA `gpui::RenderImage` instances with decode-time downscaling,
/// safe 4:3 letterbox trimming, exact `1:1` square & anti-aliased circular variants,
/// an isolated tiny-avatar LRU, explicit Metal sprite atlas eviction (`drain_evicted`),
/// and zero-polling event-driven decode completion notifications (`wait_for_ready`).
pub struct ThumbnailCache {
    http: Client,
    runtime: Option<Handle>,
    disk_cache_dir: Option<PathBuf>,
    disk_write_counter: AtomicU64,
    inner: RwLock<CacheInner>,
    render_epoch: AtomicU64,
    ready_epoch: AtomicU64,
    ready_notify: Notify,
}

impl ThumbnailCache {
    pub fn new() -> Arc<Self> {
        Self::build(None, None)
    }

    pub fn with_runtime(runtime: Handle) -> Arc<Self> {
        let dir = default_app_data_dir()
            .ok()
            .map(|d| d.join("cache").join("thumbs"));
        Self::build(Some(runtime), dir)
    }

    fn build(runtime: Option<Handle>, disk_cache_dir: Option<PathBuf>) -> Arc<Self> {
        let http = Client::builder()
            .user_agent(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .tcp_nodelay(true)
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(90))
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| Client::new());
        Arc::new(Self {
            http,
            runtime,
            disk_cache_dir,
            disk_write_counter: AtomicU64::new(0),
            inner: RwLock::new(CacheInner {
                entries: HashMap::new(),
                order: VecDeque::new(),
                hero_crop_order: VecDeque::new(),
                large_circle_order: VecDeque::new(),
                pinned: HashSet::new(),
                avatars: HashMap::new(),
                avatar_order: VecDeque::new(),
                art: HashMap::new(),
                art_order: VecDeque::new(),
                evicted: Vec::new(),
            }),
            render_epoch: AtomicU64::new(1),
            ready_epoch: AtomicU64::new(0),
            ready_notify: Notify::new(),
        })
    }

    /// Increment the monotonic UI render-frame epoch once at the start of root `render()`.
    /// Also gently reclaims any stale off-screen images (`> 8` epochs old) if a previous heavy
    /// scroll view temporarily exceeded the soft cap, guaranteeing zero active-frame flicker (#182).
    pub fn begin_render_frame(&self) -> u64 {
        let epoch = self.render_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let needs_sweep = {
            let guard = self.inner.read();
            guard.entries.len() > MAX_CACHED_THUMBNAILS
                || guard.avatars.len() > MAX_CACHED_AVATARS
                || guard.hero_crop_order.len() > MAX_CACHED_HERO_BACKDROPS
                || guard.large_circle_order.len() > MAX_CACHED_LARGE_CIRCLES
                || ArtKind::ALL
                    .into_iter()
                    .any(|kind| guard.art_count(kind) > kind.cache_cap())
        };
        if needs_sweep {
            let mut guard = self.inner.write();
            guard.evict_oldest_if_full(epoch, MAX_CACHED_THUMBNAILS);
            guard.evict_oldest_avatar_if_full(epoch, MAX_CACHED_AVATARS);
            guard.evict_stale_hero_crops_if_full(epoch, MAX_CACHED_HERO_BACKDROPS);
            guard.evict_stale_large_circles_if_full(MAX_CACHED_LARGE_CIRCLES);
            for kind in ArtKind::ALL {
                guard.evict_oldest_art_if_full(epoch, kind, kind.cache_cap());
            }
        }
        epoch
    }

    /// Reclaim stale off-screen GPU textures & RAM when paused/unfocused or on route switches (#398).
    /// Respects `ACTIVE_FRAME_PROTECT_EPOCHS` and `pinned` so currently visible cards NEVER flicker,
    /// while queuing evicted `RenderImage`s for immediate `window.drop_image(...)` Metal reclamation.
    pub fn trim_idle_caches(
        &self,
        max_thumbs: usize,
        max_avatars: usize,
        max_heroes: usize,
        max_large_circles: usize,
    ) {
        let epoch = self.current_render_epoch();
        let mut guard = self.inner.write();
        guard.evict_oldest_if_full(epoch, max_thumbs);
        guard.evict_oldest_avatar_if_full(epoch, max_avatars);
        guard.evict_stale_hero_crops_if_full(epoch, max_heroes);
        guard.evict_stale_large_circles_if_full(max_large_circles);
        for kind in ArtKind::ALL {
            guard.evict_oldest_art_if_full(epoch, kind, 0);
        }
    }

    /// Current monotonic UI render-frame epoch.
    #[inline]
    pub fn current_render_epoch(&self) -> u64 {
        self.render_epoch.load(Ordering::Acquire)
    }

    /// Monotonic counter bumped whenever ANY thumbnail or avatar finishes decoding.
    pub fn ready_epoch(&self) -> u64 {
        self.ready_epoch.load(Ordering::Acquire)
    }

    /// Signal all foreground UI listeners (Main window + PiP) to repaint immediately on decode completion.
    pub fn mark_ready(&self) {
        self.ready_epoch.fetch_add(1, Ordering::Release);
        self.ready_notify.notify_waiters();
    }

    /// Race-free, zero-CPU async wait until at least one new image finishes decoding.
    /// Automatically coalesces bursts of concurrent downloads into a single UI repaint!
    pub async fn wait_for_ready(&self, last_seen: &mut u64) {
        loop {
            let cur = self.ready_epoch.load(Ordering::Acquire);
            if cur != *last_seen {
                *last_seen = cur;
                return;
            }
            let notified = self.ready_notify.notified();
            let cur2 = self.ready_epoch.load(Ordering::Acquire);
            if cur2 != *last_seen {
                *last_seen = cur2;
                return;
            }
            notified.await;
        }
    }

    /// Pin a small set of high-priority visible thumbnail URLs (e.g. Continue Watching cards,
    /// active playing track, active account avatar) so LRU scroll/feed churn never evicts them.
    pub fn set_pinned(&self, urls: impl IntoIterator<Item = String>) {
        let mut guard = self.inner.write();
        guard.pinned.clear();
        for url in urls {
            let norm = normalize_url(&url);
            if !norm.is_empty() {
                guard.pinned.insert(norm.into_owned());
            }
        }
    }

    /// Clear all cached thumbnails & avatars and queue every ready image for `window.drop_image(...)`.
    pub fn clear(&self) {
        let mut guard = self.inner.write();
        let CacheInner {
            entries,
            order,
            hero_crop_order,
            large_circle_order,
            pinned,
            avatars,
            avatar_order,
            art,
            art_order,
            evicted,
        } = &mut *guard;
        for (_, slot) in entries.drain() {
            if let ThumbEntry::Ready(variants) = slot.entry {
                CacheInner::push_evicted_variants(evicted, variants);
            }
        }
        for (_, slot) in avatars.drain() {
            if let AvatarEntry::Ready(img) = slot.entry {
                evicted.push(img);
            }
        }
        for (_, slot) in art.drain() {
            if let ArtEntry::Ready { image, .. } = slot.entry {
                evicted.push(image);
            }
        }
        art_order.clear();
        order.clear();
        hero_crop_order.clear();
        large_circle_order.clear();
        pinned.clear();
        avatar_order.clear();
        drop(guard);
        if let (Some(rt), Some(dir)) = (self.runtime.as_ref(), self.disk_cache_dir.clone()) {
            rt.spawn_blocking(move || {
                clear_disk_thumb_dir(&dir);
            });
        }
    }

    /// Fetch raw image bytes checking bounded SSD disk cache first (`<1 ms` warm hit), falling
    /// back to the shared HTTP/2 connection pool and persisting asynchronously on miss (#348).
    async fn load_raw_bytes_cached(&self, norm_url: &str) -> Option<Vec<u8>> {
        if let Some(dir) = self.disk_cache_dir.clone() {
            let url_key = norm_url.to_string();
            if let Ok(Some(hit)) =
                tokio::task::spawn_blocking(move || read_disk_cached_bytes(&dir, &url_key)).await
            {
                return Some(hit);
            }
        }

        let resp = match self.http.get(norm_url).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => return None,
        };
        let bytes = resp.bytes().await.ok()?;
        let raw = bytes.to_vec();

        if let Some(dir) = self.disk_cache_dir.clone() {
            if !raw.is_empty() && raw.len() <= MAX_SINGLE_DISK_THUMB_BYTES {
                let url_key = norm_url.to_string();
                let to_write = raw.clone();
                let should_prune = self
                    .disk_write_counter
                    .fetch_add(1, Ordering::Relaxed)
                    .is_multiple_of(DISK_PRUNE_WRITE_CADENCE);
                drop(tokio::task::spawn_blocking(move || {
                    write_disk_cached_bytes(&dir, &url_key, &to_write);
                    if should_prune {
                        prune_disk_thumb_cache(&dir, MAX_DISK_THUMB_FILES, MAX_DISK_THUMB_BYTES);
                    }
                }));
            }
        }

        Some(raw)
    }

    /// Drain evicted `RenderImage` handles so the UI shell calls `window.drop_image(...)`
    /// and frees their Metal sprite atlas slots immediately.
    pub fn drain_evicted(&self) -> Vec<Arc<RenderImage>> {
        let mut guard = self.inner.write();
        if guard.evicted.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut guard.evicted)
        }
    }

    /// Trigger an asynchronous background download on the attached Tokio runtime when a visible
    /// thumbnail misses the cache during `render()` (zero click needed, zero idle polling!).
    pub fn request_load(self: &Arc<Self>, url: &str, max_w: u32, max_h: u32) {
        let Some(ref rt) = self.runtime else {
            return;
        };
        let norm = normalize_url(url);
        if !self.begin_load(&norm) {
            return;
        }
        let cache = Arc::clone(self);
        let norm = norm.into_owned();
        rt.spawn(async move {
            let _ = cache.fetch_and_decode_sized(norm, max_w, max_h).await;
        });
    }

    /// Trigger an asynchronous background download into the isolated `64`-entry tiny-avatar LRU.
    pub fn request_avatar_load(self: &Arc<Self>, url: &str) {
        let Some(ref rt) = self.runtime else {
            return;
        };
        let norm = normalize_url(url);
        if !self.begin_avatar_load(&norm) {
            return;
        }
        let cache = Arc::clone(self);
        let norm = norm.into_owned();
        rt.spawn(async move {
            let _ = cache.fetch_and_decode_avatar(norm).await;
        });
    }

    /// Return the full aspect-preserved BGRA `RenderImage` immediately if cached,
    /// stamping `last_seen_epoch` so active-frame thumbnails can NEVER be evicted or flicker (#182).
    pub fn get(self: &Arc<Self>, url: &str) -> Option<Arc<RenderImage>> {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return None;
        }
        let cur_epoch = self.current_render_epoch();
        {
            let guard = self.inner.read();
            if let Some(slot) = guard.entries.get(norm.as_ref()) {
                slot.touch(cur_epoch);
                match slot.entry {
                    ThumbEntry::Ready(ref v) => return Some(Arc::clone(&v.full)),
                    ThumbEntry::Loading => return None,
                    ThumbEntry::Failed(ts) if ts.elapsed() < FAILED_RETRY_COOLDOWN => return None,
                    ThumbEntry::Failed(_) => {}
                }
            }
        }
        self.request_load(&norm, CARD_THUMB_MAX_W, CARD_THUMB_MAX_H);
        None
    }

    /// Return the decoded dominant ambient RGB `[0..1; 3]` for a cached thumbnail (non-fetching read).
    pub fn get_dominant_rgb(&self, url: &str) -> Option<[f32; 3]> {
        let norm = normalize_url(url);
        let cur_epoch = self.current_render_epoch();
        let guard = self.inner.read();
        let slot = guard.entries.get(norm.as_ref())?;
        slot.touch(cur_epoch);
        match slot.entry {
            ThumbEntry::Ready(ref v) => Some(v.dominant_rgb),
            _ => None,
        }
    }

    /// Return `variant` of a thumbnail with its dominant colour, loading the thumbnail on a miss.
    ///
    /// Never reads the disk or decodes a JPEG on the calling thread while a runtime is attached:
    /// if `full` holds the pixels the variant is defined on it is cut from them, otherwise a cut
    /// from `full` stands in until the exact one has been decoded in the background.
    fn variant(
        self: &Arc<Self>,
        url: &str,
        variant: Variant,
    ) -> Option<(Arc<RenderImage>, [f32; 3])> {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return None;
        }
        let cur_epoch = self.current_render_epoch();
        let source = {
            let guard = self.inner.read();
            match guard.entries.get(norm.as_ref()) {
                Some(slot) => {
                    slot.touch(cur_epoch);
                    match &slot.entry {
                        ThumbEntry::Ready(v) => {
                            if let Some(img) = variant.get(v) {
                                return Some((Arc::clone(img), v.dominant_rgb));
                            }
                            Some((v.encoded_bytes.clone(), Arc::clone(&v.full), slot.fit))
                        }
                        ThumbEntry::Loading => {
                            slot.want(variant);
                            return None;
                        }
                        ThumbEntry::Failed(ts) if ts.elapsed() < FAILED_RETRY_COOLDOWN => {
                            return None;
                        }
                        ThumbEntry::Failed(_) => None,
                    }
                }
                None => None,
            }
        };
        let Some((encoded, full, fit)) = source else {
            let (max_w, max_h) = variant.request_box();
            self.request_load(&norm, max_w, max_h);
            if let Some(slot) = self.inner.read().entries.get(norm.as_ref()) {
                slot.want(variant);
            }
            return None;
        };

        let exact = fit.is_some_and(|fit| fit.matches(&full, variant.source_box()));
        let built = match &self.runtime {
            _ if exact => variant.cut_from_cached(&full)?,
            Some(rt) => {
                let stand_in = variant.cut_from_cached(&full)?;
                let (cache, norm) = (Arc::clone(self), norm.to_string());
                rt.spawn_blocking(move || cache.refine_variant(&norm, variant, encoded));
                stand_in
            }
            None => self
                .decode_variant(&norm, variant, encoded)
                .or_else(|| variant.cut_from_cached(&full))?,
        };
        let dominant_rgb = self.inner.write().store_variant(&norm, variant, &built, cur_epoch)?;
        Some((built, dominant_rgb))
    }

    /// Decode the source at the size `variant` is defined on: from RAM, else from the SSD cache.
    fn decode_variant(
        &self,
        norm: &str,
        variant: Variant,
        encoded: Option<Arc<[u8]>>,
    ) -> Option<Arc<RenderImage>> {
        let (max_w, max_h) = variant.source_box();
        let decode = |bytes: &[u8]| {
            let source = decode_source(bytes)?;
            let img = match fit_within(&source, max_w, max_h) {
                Some(fitted) => variant.cut(&fitted),
                None => variant.cut(&source),
            };
            Some(rgba_to_bgra_render_image(img))
        };
        encoded.and_then(|bytes| decode(&bytes)).or_else(|| {
            decode(&read_disk_cached_bytes(self.disk_cache_dir.as_deref()?, norm)?)
        })
    }

    /// Swap a stand-in made by [`Self::variant`] for the exact bitmap.
    fn refine_variant(&self, norm: &str, variant: Variant, encoded: Option<Arc<[u8]>>) {
        let Some(exact) = self.decode_variant(norm, variant, encoded) else {
            return;
        };
        {
            let mut guard = self.inner.write();
            let CacheInner { entries, evicted, .. } = &mut *guard;
            let Some(ThumbEntry::Ready(variants)) = entries.get_mut(norm).map(|s| &mut s.entry)
            else {
                return;
            };
            // Evicted or re-cropped to another aspect in the meantime.
            if variant.get(variants).is_none() {
                return;
            }
            evicted.extend(variant.put(variants, exact));
        }
        self.mark_ready();
    }

    /// Return an aspect-matched Hero backdrop `RenderImage` + sampled dominant ambient RGB `[f32; 3]`
    /// so full-bleed `360px` Hero cards render with zero stretching and zero rounded-corner bleed.
    pub fn get_hero_backdrop(
        self: &Arc<Self>,
        url: &str,
        target_aspect: f32,
    ) -> Option<(Arc<RenderImage>, [f32; 3])> {
        let aspect = target_aspect.clamp(1.2, 5.0);
        let bucket = (aspect * 10.0).round() as u16;
        self.variant(url, Variant::Hero { aspect, bucket })
    }

    /// Return an exact `1:1` center-cropped square BGRA `RenderImage` (`96×96` 2× Retina)
    /// so GPUI's `rounded(...)` aligns pixel-for-pixel with square album art corners.
    pub fn get_square(self: &Arc<Self>, url: &str) -> Option<Arc<RenderImage>> {
        self.variant(url, Variant::Square).map(|(img, _)| img)
    }

    /// Return an exact `1:1` circular BGRA `RenderImage` (`88×88` 2× Retina) with a silky 1.5px
    /// anti-aliased smoothstep alpha mask baked directly into the pixels — mathematically
    /// guaranteeing ZERO square corners poking outside circular Capsule/Queue/Listen borders.
    pub fn get_circle(self: &Arc<Self>, url: &str) -> Option<Arc<RenderImage>> {
        if let Some(slot) = self.inner.read().avatars.get(normalize_url(url).as_ref()) {
            slot.touch(self.current_render_epoch());
            if let AvatarEntry::Ready(ref img) = slot.entry {
                return Some(Arc::clone(img));
            }
        }
        self.variant(url, Variant::Circle).map(|(img, _)| img)
    }

    /// Return a crisp `352×352` 2× Retina anti-aliased circular disc for the centered `176×176`
    /// Pulse Stage vinyl artwork, auto-fetching if not yet cached and strictly capping live
    /// `large_circle` tiles at `<= 2` (evicting older discs via `window.drop_image`, #376).
    pub fn get_large_circle(self: &Arc<Self>, url: &str) -> Option<Arc<RenderImage>> {
        self.variant(url, Variant::LargeCircle).map(|(img, _)| img)
    }

    /// Return a crisp circular channel/account avatar from the dedicated `256`-entry Avatar LRU
    /// (completely isolated from Watch/Channel 16:9 thumbnail churn & protected by `last_seen_epoch`),
    /// automatically initiating a zero-click background download on miss (#159, #182).
    pub fn get_avatar_circle(self: &Arc<Self>, url: &str) -> Option<Arc<RenderImage>> {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return None;
        }
        let cur_epoch = self.current_render_epoch();
        {
            let guard = self.inner.read();
            if let Some(slot) = guard.avatars.get(norm.as_ref()) {
                slot.touch(cur_epoch);
                match slot.entry {
                    AvatarEntry::Ready(ref img) => return Some(Arc::clone(img)),
                    AvatarEntry::Loading => return None,
                    AvatarEntry::Failed(ts) if ts.elapsed() < FAILED_RETRY_COOLDOWN => return None,
                    AvatarEntry::Failed(_) => {}
                }
            }
        }
        self.request_avatar_load(&norm);
        None
    }

    /// Return a large artwork variant with its mean colour, starting a background load on a miss.
    /// `None` until it is ready, so callers can show a smaller cached variant meanwhile.
    pub fn get_art(
        self: &Arc<Self>,
        url: &str,
        kind: ArtKind,
    ) -> Option<(Arc<RenderImage>, [f32; 3])> {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return None;
        }
        let epoch = self.current_render_epoch();
        let key = (kind, norm.into_owned());
        if let Some(slot) = self.inner.read().art.get(&key) {
            slot.last_seen_epoch.store(epoch, Ordering::Relaxed);
            match &slot.entry {
                ArtEntry::Ready { image, tint } => return Some((Arc::clone(image), *tint)),
                ArtEntry::Loading => return None,
                ArtEntry::Failed(at) if at.elapsed() < FAILED_RETRY_COOLDOWN => return None,
                ArtEntry::Failed(_) => {}
            }
        }
        let rt = self.runtime.as_ref()?;
        {
            let mut guard = self.inner.write();
            guard.evict_oldest_art_if_full(epoch, kind, kind.cache_cap().saturating_sub(1));
            let slot = ArtSlot {
                entry: ArtEntry::Loading,
                last_seen_epoch: AtomicU64::new(epoch),
            };
            if guard.art.insert(key.clone(), slot).is_none() {
                guard.art_order.push_back(key.clone());
            }
        }
        let cache = Arc::clone(self);
        rt.spawn(async move { cache.load_art(key).await });
        None
    }

    async fn load_art(&self, key: (ArtKind, String)) {
        let kind = key.0;
        let mut built = None;
        for candidate in art_source_candidates(&key.1, kind) {
            let Some(bytes) = self.load_raw_bytes_cached(&candidate).await else {
                continue;
            };
            built = tokio::task::spawn_blocking(move || {
                let src = image::load_from_memory(&bytes).ok()?.to_rgba8();
                Some(build_art_variant(&crop_letterbox_bars(src), kind))
            })
            .await
            .ok()
            .flatten();
            if built.is_some() {
                break;
            }
        }
        let ready = built.is_some();
        if let Some(slot) = self.inner.write().art.get_mut(&key) {
            slot.entry = match built {
                Some((image, tint)) => ArtEntry::Ready { image, tint },
                None => ArtEntry::Failed(Instant::now()),
            };
        }
        if ready {
            self.mark_ready();
        }
    }

    /// Mark a URL as in-flight in the main card/hero LRU if not already cached or loading.
    /// Returns `true` when the caller should spawn a fetch task for this URL.
    pub fn begin_load(&self, url: &str) -> bool {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return false;
        }
        let cur_epoch = self.current_render_epoch();
        let mut guard = self.inner.write();
        if let Some(slot) = guard.entries.get(norm.as_ref()) {
            match slot.entry {
                ThumbEntry::Loading | ThumbEntry::Ready(_) => {
                    slot.touch(cur_epoch);
                    return false;
                }
                ThumbEntry::Failed(ts) if ts.elapsed() < FAILED_RETRY_COOLDOWN => return false,
                ThumbEntry::Failed(_) => {
                    guard.entries.remove(norm.as_ref());
                    guard.order.retain(|u| *u != norm);
                }
            }
        }
        guard.evict_oldest_if_full(cur_epoch, MAX_CACHED_THUMBNAILS.saturating_sub(1));
        guard
            .entries
            .insert(norm.to_string(), ThumbSlot::new(ThumbEntry::Loading, cur_epoch));
        guard.order.push_back(norm.into_owned());
        true
    }

    /// Mark an avatar URL as in-flight in the isolated `256`-entry tiny-avatar LRU.
    pub fn begin_avatar_load(&self, url: &str) -> bool {
        let norm = normalize_url(url);
        if norm.is_empty() {
            return false;
        }
        let cur_epoch = self.current_render_epoch();
        let mut guard = self.inner.write();
        if let Some(slot) = guard.avatars.get(norm.as_ref()) {
            match slot.entry {
                AvatarEntry::Loading | AvatarEntry::Ready(_) => {
                    slot.touch(cur_epoch);
                    return false;
                }
                AvatarEntry::Failed(ts) if ts.elapsed() < FAILED_RETRY_COOLDOWN => return false,
                AvatarEntry::Failed(_) => {
                    guard.avatars.remove(norm.as_ref());
                    guard.avatar_order.retain(|u| *u != norm);
                }
            }
        }
        guard.evict_oldest_avatar_if_full(cur_epoch, MAX_CACHED_AVATARS.saturating_sub(1));
        guard
            .avatars
            .insert(norm.to_string(), AvatarSlot::new(AvatarEntry::Loading, cur_epoch));
        guard.avatar_order.push_back(norm.into_owned());
        true
    }

    /// Fetch and decode a remote image into a BGRA `RenderImage` at standard 2× card resolution.
    pub async fn fetch_and_decode(&self, url: String) -> Option<Arc<RenderImage>> {
        self.fetch_and_decode_sized(url, CARD_THUMB_MAX_W, CARD_THUMB_MAX_H)
            .await
    }

    /// Fetch and decode a remote image with explicit maximum target dimensions (e.g. Hero vs Card).
    pub async fn fetch_and_decode_sized(
        &self,
        url: String,
        max_w: u32,
        max_h: u32,
    ) -> Option<Arc<RenderImage>> {
        let norm = normalize_url(&url).into_owned();
        let Some(bytes) = self.load_raw_bytes_cached(&norm).await else {
            let mut guard = self.inner.write();
            if let Some(slot) = guard.entries.get_mut(&norm) {
                slot.entry = ThumbEntry::Failed(Instant::now());
            }
            return None;
        };

        // When SSD disk cache is active, omit retaining compressed `encoded_bytes` in RAM to
        // eliminate duplicate heap buffers (exact variants re-read the SSD page cache, #398).
        let keep_encoded = self.disk_cache_dir.is_none() && bytes.len() <= MAX_IN_MEM_ENCODED_BYTES;
        let wanted = self
            .inner
            .read()
            .entries
            .get(&norm)
            .map(|slot| std::mem::take(&mut *slot.wanted.lock()))
            .unwrap_or_default();
        let decoded = tokio::task::spawn_blocking(move || {
            let (mut variants, fit) = decode_thumbnail(&bytes, max_w, max_h, &wanted)?;
            variants.encoded_bytes = keep_encoded.then(|| bytes.into_boxed_slice().into());
            Some((variants, fit, wanted))
        })
        .await
        .ok()
        .flatten();

        let cur_epoch = self.current_render_epoch();
        let mut guard = self.inner.write();
        let Some((variants, fit, built)) = decoded else {
            if let Some(slot) = guard.entries.get_mut(&norm) {
                slot.entry = ThumbEntry::Failed(Instant::now());
            }
            return None;
        };
        let full = Arc::clone(&variants.full);
        if !guard.entries.contains_key(&norm) {
            guard.evict_oldest_if_full(cur_epoch, MAX_CACHED_THUMBNAILS.saturating_sub(1));
            guard.order.push_back(norm.clone());
        }
        let mut slot = ThumbSlot::new(ThumbEntry::Ready(variants), cur_epoch);
        slot.fit = Some(fit);
        if let Some(old_slot) = guard.entries.insert(norm.clone(), slot) {
            if let ThumbEntry::Ready(old) = old_slot.entry {
                if old.hero_crop.is_some() {
                    guard.hero_crop_order.retain(|u| u != &norm);
                }
                if old.large_circle.is_some() {
                    guard.large_circle_order.retain(|u| u != &norm);
                }
                CacheInner::push_evicted_variants(&mut guard.evicted, old);
            }
        }
        for variant in built {
            guard.note_capped_variant(&norm, variant, cur_epoch);
        }
        drop(guard);
        self.mark_ready();
        Some(full)
    }

    /// Fetch and decode a compact circular channel/account avatar directly into the isolated
    /// `256`-entry Avatar LRU (`44×44` anti-aliased BGRA, ~7.7 KB each) and notify the UI immediately.
    pub async fn fetch_and_decode_avatar(&self, url: String) -> Option<Arc<RenderImage>> {
        let norm = normalize_url(&url).into_owned();
        let Some(bytes) = self.load_raw_bytes_cached(&norm).await else {
            let mut guard = self.inner.write();
            if let Some(slot) = guard.avatars.get_mut(&norm) {
                slot.entry = AvatarEntry::Failed(Instant::now());
            }
            return None;
        };

        let decoded = tokio::task::spawn_blocking(move || {
            let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
            Some(make_circle_bgra_render_image(&rgba, AVATAR_CIRCLE_DIAMETER_PX))
        })
        .await
        .ok()
        .flatten();

        let cur_epoch = self.current_render_epoch();
        let result = {
            let mut guard = self.inner.write();
            if let Some(circle) = decoded {
                if !guard.avatars.contains_key(&norm) {
                    guard.evict_oldest_avatar_if_full(
                        cur_epoch,
                        MAX_CACHED_AVATARS.saturating_sub(1),
                    );
                    guard.avatar_order.push_back(norm.clone());
                }
                if let Some(old_slot) = guard.avatars.insert(
                    norm,
                    AvatarSlot::new(AvatarEntry::Ready(Arc::clone(&circle)), cur_epoch),
                ) {
                    if let AvatarEntry::Ready(old) = old_slot.entry {
                        guard.evicted.push(old);
                    }
                }
                Some(circle)
            } else {
                if let Some(slot) = guard.avatars.get_mut(&norm) {
                    slot.entry = AvatarEntry::Failed(Instant::now());
                }
                None
            }
        };
        if result.is_some() {
            self.mark_ready();
        }
        result
    }
}

/// Source images worth trying for `kind`, sharpest first, ending with the feed's own URL.
fn art_source_candidates(norm_url: &str, kind: ArtKind) -> Vec<String> {
    let mut urls = Vec::with_capacity(3);
    if let Some((base, _)) = norm_url
        .contains("googleusercontent.com")
        .then(|| norm_url.rsplit_once("=w"))
        .flatten()
    {
        if kind == ArtKind::Stage {
            urls.push(format!("{base}=w1080-h1080-l90-rj"));
        }
    } else if let Some(video_id) = ["/vi/", "/vi_webp/"]
        .iter()
        .find_map(|marker| norm_url.split_once(marker))
        .and_then(|(_, rest)| rest.split('/').next())
        .filter(|id| !id.is_empty() && norm_url.contains("ytimg.com"))
    {
        if kind == ArtKind::Stage {
            urls.push(format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"));
        }
        urls.push(format!("https://i.ytimg.com/vi/{video_id}/hq720.jpg"));
    }
    if !urls.iter().any(|u| u == norm_url) {
        urls.push(norm_url.to_string());
    }
    urls
}

fn build_art_variant(src: &RgbaImage, kind: ArtKind) -> (Arc<RenderImage>, [f32; 3]) {
    let side = match kind {
        ArtKind::Tile => TILE_COVER_SIDE_PX,
        ArtKind::Stage => STAGE_COVER_SIDE_PX,
        ArtKind::Ambient => return build_ambient_wash(src),
    };
    let native = src.width().min(src.height());
    (
        make_square_bgra_render_image(src, side.min(native)),
        sample_dominant_rgb(src),
    )
}

/// Melt the artwork into a dark, saturated colour field. Its luma never exceeds
/// `AMBIENT_MAX_LUMA`, so white text on top keeps at least a 7:1 contrast ratio.
fn build_ambient_wash(src: &RgbaImage) -> (Arc<RenderImage>, [f32; 3]) {
    const AMBIENT_MAX_LUMA: f32 = 0.34;
    const AMBIENT_MEAN_LUMA: f32 = 0.23;
    const SATURATION: f32 = 1.35;

    let small = imageops::resize(src, 96, 60, imageops::FilterType::Triangle);
    let mut field: Vec<[f32; 3]> = imageops::blur(&small, 9.0)
        .pixels()
        .map(|p| [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.0))
        .collect();
    let luma = |c: &[f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    for c in &mut field {
        let y = luma(c);
        *c = c.map(|v| (y + (v - y) * SATURATION).clamp(0.0, 1.0));
    }
    let count = field.len().max(1) as f32;
    let mean = field.iter().map(luma).sum::<f32>() / count;
    let peak = field.iter().map(luma).fold(0.0_f32, f32::max);
    let gain = (AMBIENT_MEAN_LUMA / mean.max(0.02))
        .min(AMBIENT_MAX_LUMA / peak.max(0.02))
        .min(1.6);
    let mut tint = [0.0_f32; 3];
    for c in &mut field {
        // A floor keeps near-black covers from collapsing into a flat black stage.
        *c = c.map(|v| (v * gain).max(0.045));
        for (sum, v) in tint.iter_mut().zip(c.iter()) {
            *sum += v / count;
        }
    }

    // Upscale in float and dither the 8-bit rounding, otherwise the slow gradients band.
    let mut noise = 0x9E37_79B9_u32;
    let wash = RgbaImage::from_fn(AMBIENT_W, AMBIENT_H, |x, y| {
        let fx = (x as f32 + 0.5) * 96.0 / AMBIENT_W as f32 - 0.5;
        let fy = (y as f32 + 0.5) * 60.0 / AMBIENT_H as f32 - 0.5;
        let (x0, y0) = (fx.max(0.0) as usize, fy.max(0.0) as usize);
        let (x1, y1) = ((x0 + 1).min(95), (y0 + 1).min(59));
        let tx = (fx - x0 as f32).clamp(0.0, 1.0);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let dither = (noise >> 24) as f32 / 255.0 - 0.5;
        let channel = |i: usize| {
            let top = field[y0 * 96 + x0][i] * (1.0 - tx) + field[y0 * 96 + x1][i] * tx;
            let low = field[y1 * 96 + x0][i] * (1.0 - tx) + field[y1 * 96 + x1][i] * tx;
            ((top * (1.0 - ty) + low * ty) * 255.0 + dither).round().clamp(0.0, 255.0) as u8
        };
        image::Rgba([channel(0), channel(1), channel(2), 255])
    });
    (rgba_to_bgra_render_image(wash), tint)
}

/// Copy the `w × h` rectangle at `(x, y)`, which must lie inside `src`.
fn copy_rect<C: Deref<Target = [u8]>>(
    src: &ImageBuffer<image::Rgba<u8>, C>,
    (x, y, w, h): (u32, u32, u32, u32),
) -> RgbaImage {
    let (stride, row) = (src.width() as usize * 4, w as usize * 4);
    let mut out = RgbaImage::new(w, h);
    let lines = src.as_raw().chunks_exact(stride).skip(y as usize);
    for (dst, line) in out.chunks_exact_mut(row).zip(lines) {
        dst.copy_from_slice(&line[x as usize * 4..][..row]);
    }
    out
}

/// Center-crop `src` to exact `1:1` square and resize to `side_px × side_px` via `Triangle`.
pub fn center_crop_square<C: Deref<Target = [u8]>>(
    src: &ImageBuffer<image::Rgba<u8>, C>,
    side_px: u32,
) -> RgbaImage {
    let (w, h) = src.dimensions();
    let side = w.min(h).max(1);
    let cropped = copy_rect(src, ((w - side) / 2, (h - side) / 2, side, side));
    let target = side_px.max(16);
    if side == target {
        cropped
    } else {
        imageops::resize(&cropped, target, target, imageops::FilterType::Triangle)
    }
}

/// Convert straight RGBA pixels into a Metal BGRA8Unorm `RenderImage`.
fn rgba_to_bgra_render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(smallvec![Frame::new(rgba)]))
}

/// Produce an exact aspect-matched center-cropped Metal BGRA `RenderImage` (biased slightly upward
/// vertically for cinema composition so faces/horizons stay framed cleanly).
pub fn make_aspect_crop_bgra_render_image(src: &RgbaImage, target_aspect: f32) -> Arc<RenderImage> {
    rgba_to_bgra_render_image(aspect_crop(src, target_aspect))
}

fn aspect_crop<C: Deref<Target = [u8]>>(
    src: &ImageBuffer<image::Rgba<u8>, C>,
    target_aspect: f32,
) -> RgbaImage {
    let (w, h) = src.dimensions();
    if w < 16 || h < 16 {
        return copy_rect(src, (0, 0, w, h));
    }
    let src_aspect = w as f32 / h as f32;
    if src_aspect > target_aspect {
        let new_w = ((h as f32 * target_aspect).round() as u32).clamp(16, w);
        copy_rect(src, ((w - new_w) / 2, 0, new_w, h))
    } else {
        let new_h = ((w as f32 / target_aspect).round() as u32).clamp(16, h);
        // Gentle upper-third framing bias (38% from top) preserves faces & cinema horizons
        let y = ((h - new_h) as f32 * 0.38).round() as u32;
        copy_rect(src, (0, y.min(h - new_h), w, new_h))
    }
}

/// Sample a rich, filmic dominant ambient RGB `[0..1; 3]` directly from a decoded thumbnail
/// (zero allocations, 8×8 grid sample favoring vibrant mid-tones over clipped black/white).
pub fn sample_dominant_rgb(src: &RgbaImage) -> [f32; 3] {
    let (w, h) = src.dimensions();
    if w < 4 || h < 4 {
        return [0.22, 0.28, 0.44];
    }
    let mut r_sum = 0.0_f32;
    let mut g_sum = 0.0_f32;
    let mut b_sum = 0.0_f32;
    let mut w_sum = 0.0_f32;
    for gy in 0..8 {
        let y = ((gy as f32 + 0.5) / 8.0 * h as f32) as u32;
        let y = y.min(h - 1);
        for gx in 0..8 {
            let x = ((gx as f32 + 0.5) / 8.0 * w as f32) as u32;
            let x = x.min(w - 1);
            let p = src.get_pixel(x, y).0;
            let r = p[0] as f32 / 255.0;
            let g = p[1] as f32 / 255.0;
            let b = p[2] as f32 / 255.0;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = max_c - min_c;
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            // Weight colorful midtones higher while keeping subtle contribution from neutral scenes
            let weight = 0.20 + sat * 2.4 + (1.0 - (luma - 0.45).abs() * 1.4).max(0.05);
            r_sum += r * weight;
            g_sum += g * weight;
            b_sum += b * weight;
            w_sum += weight;
        }
    }
    if w_sum <= 0.001 {
        return [0.22, 0.28, 0.44];
    }
    let mut r = (r_sum / w_sum).clamp(0.0, 1.0);
    let mut g = (g_sum / w_sum).clamp(0.0, 1.0);
    let mut b = (b_sum / w_sum).clamp(0.0, 1.0);
    // Gentle chromatic lift so dark thumbnails still cast a warm luminous gallery aura
    let avg = (r + g + b) / 3.0;
    r = (avg + (r - avg) * 1.35).clamp(0.08, 0.92);
    g = (avg + (g - avg) * 1.35).clamp(0.08, 0.92);
    b = (avg + (b - avg) * 1.35).clamp(0.08, 0.92);
    [r, g, b]
}

/// Produce an exact `1:1` square Metal BGRA `RenderImage`.
pub fn make_square_bgra_render_image(src: &RgbaImage, side_px: u32) -> Arc<RenderImage> {
    let sq = center_crop_square(src, side_px);
    rgba_to_bgra_render_image(sq)
}

/// Produce an exact `1:1` circular Metal BGRA `RenderImage` with a 1.5px anti-aliased
/// smoothstep alpha mask directly on the pixels (`alpha == 0` outside the circle).
pub fn make_circle_bgra_render_image(src: &RgbaImage, diameter_px: u32) -> Arc<RenderImage> {
    rgba_to_bgra_render_image(circular_disc(src, diameter_px))
}

fn circular_disc<C: Deref<Target = [u8]>>(
    src: &ImageBuffer<image::Rgba<u8>, C>,
    diameter_px: u32,
) -> RgbaImage {
    let mut sq = center_crop_square(src, diameter_px);
    let d = sq.width();
    let center = (d as f32 - 1.0) * 0.5;
    let radius = (d as f32) * 0.5 - 0.5;
    let feather = 1.5_f32;

    for (x, y, px) in sq.enumerate_pixels_mut() {
        let dist = ((x as f32 - center).powi(2) + (y as f32 - center).powi(2)).sqrt();
        if dist >= radius {
            px.0[3] = 0;
        } else if dist > radius - feather {
            let t = ((radius - dist) / feather).clamp(0.0, 1.0);
            let smooth = t * t * (3.0 - 2.0 * t);
            px.0[3] = ((px.0[3] as f32) * smooth).round() as u8;
        }
    }
    sq
}

/// Trim baked-in black letterbox (top/bottom) bars that YouTube bakes into 4:3 `hqdefault.jpg`
/// thumbnails (`aspect < 1.55`), while NEVER over-cropping dark cinema scenes on native `16:9`
/// (`aspect >= 1.65`) or square album art (`aspect <= 1.12`).
pub fn crop_letterbox_bars(mut rgba: RgbaImage) -> RgbaImage {
    let (w, h) = rgba.dimensions();
    if w < 64 || h < 48 {
        return rgba;
    }

    let aspect = w as f32 / h as f32;
    if aspect >= 1.65 || aspect <= 1.12 {
        return rgba;
    }

    let is_dark_row = |y: u32| -> bool {
        let step = (w / 32).max(1);
        let mut samples = 0u32;
        let mut dark = 0u32;
        let mut luma_sum = 0u64;
        let mut x = 0;
        while x < w {
            let p = rgba.get_pixel(x, y).0;
            let max_c = p[0].max(p[1]).max(p[2]);
            let luma = (p[0] as u64 * 299 + p[1] as u64 * 587 + p[2] as u64 * 114) / 1000;
            luma_sum += luma;
            if max_c <= 24 {
                dark += 1;
            }
            samples += 1;
            x += step;
        }
        samples > 0 && (luma_sum / samples as u64) < 16 && (dark * 100 / samples) >= 92
    };

    let (mut top, mut bottom) = if aspect < 1.55 {
        let max_v_trim = (h as f32 * 0.26) as u32;
        let mut t = 0u32;
        while t < max_v_trim && is_dark_row(t) {
            t += 1;
        }
        let mut b = 0u32;
        while b < max_v_trim && is_dark_row(h - 1 - b) {
            b += 1;
        }
        if t >= 4 {
            t = (t + 2).min(max_v_trim);
        }
        if b >= 4 {
            b = (b + 2).min(max_v_trim);
        }
        (t, b)
    } else {
        (0, 0)
    };

    let crop_h = h.saturating_sub(top + bottom);
    if crop_h < 32 {
        top = 0;
        bottom = 0;
    }

    let y_start = top;
    let y_end = h - bottom;

    let is_dark_col = |x: u32| -> bool {
        let span = y_end.saturating_sub(y_start).max(1);
        let step = (span / 24).max(1);
        let mut samples = 0u32;
        let mut dark = 0u32;
        let mut luma_sum = 0u64;
        let mut y = y_start;
        while y < y_end {
            let p = rgba.get_pixel(x, y).0;
            let max_c = p[0].max(p[1]).max(p[2]);
            let luma = (p[0] as u64 * 299 + p[1] as u64 * 587 + p[2] as u64 * 114) / 1000;
            luma_sum += luma;
            if max_c <= 24 {
                dark += 1;
            }
            samples += 1;
            y += step;
        }
        samples > 0 && (luma_sum / samples as u64) < 16 && (dark * 100 / samples) >= 92
    };

    let max_h_trim = (w as f32 * 0.22) as u32;
    let mut left = 0u32;
    while left < max_h_trim && is_dark_col(left) {
        left += 1;
    }
    let mut right = 0u32;
    while right < max_h_trim && is_dark_col(w - 1 - right) {
        right += 1;
    }
    if left >= 4 {
        left = (left + 2).min(max_h_trim);
    }
    if right >= 4 {
        right = (right + 2).min(max_h_trim);
    }

    let final_w = w.saturating_sub(left + right);
    let final_h = h.saturating_sub(top + bottom);
    if (top > 0 || bottom > 0 || left > 0 || right > 0) && final_w >= 48 && final_h >= 32 {
        rgba = imageops::crop(&mut rgba, left, top, final_w, final_h).to_image();
    }
    rgba
}

/// Decode JPEG/PNG/WebP bytes and trim the letterbox bars YouTube bakes into 4:3 thumbnails.
fn decode_source(bytes: &[u8]) -> Option<RgbaImage> {
    Some(crop_letterbox_bars(image::load_from_memory(bytes).ok()?.to_rgba8()))
}

/// Downscale to fit a box via fast `FilterType::Triangle`; `None` when `src` already fits.
fn fit_within(src: &RgbaImage, max_w: u32, max_h: u32) -> Option<RgbaImage> {
    let (w, h) = src.dimensions();
    if w <= max_w && h <= max_h {
        return None;
    }
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    Some(imageops::resize(src, nw, nh, imageops::FilterType::Triangle))
}

/// Decode a thumbnail together with the variants already asked for.
fn decode_thumbnail(
    bytes: &[u8],
    max_w: u32,
    max_h: u32,
    wanted: &[Variant],
) -> Option<(CachedThumbVariants, FullFit)> {
    let source = decode_source(bytes)?;
    let fitted = fit_within(&source, max_w, max_h);
    let fit = FullFit { decoded_for: (max_w, max_h), native: fitted.is_none() };
    let cuts: SmallVec<[(Variant, RgbaImage); 2]> = wanted
        .iter()
        .map(|&variant| {
            let (w, h) = variant.source_box();
            let cut = match fit_within(&source, w, h) {
                Some(scaled) => variant.cut(&scaled),
                None => variant.cut(&source),
            };
            (variant, cut)
        })
        .collect();
    let full = fitted.unwrap_or(source);
    let mut variants = CachedThumbVariants {
        dominant_rgb: sample_dominant_rgb(&full),
        full: rgba_to_bgra_render_image(full),
        encoded_bytes: None,
        square: None,
        circle: None,
        large_circle: None,
        hero_crop: None,
    };
    for (variant, cut) in cuts {
        variant.put(&mut variants, rgba_to_bgra_render_image(cut));
    }
    Some((variants, fit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn crops_baked_in_youtube_letterbox_bars() {
        let mut img = RgbaImage::from_pixel(480, 360, Rgba([180, 120, 80, 255]));
        for y in 0..45 {
            for x in 0..480 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                img.put_pixel(x, 359 - y, Rgba([2, 2, 2, 255]));
            }
        }
        let cropped = crop_letterbox_bars(img);
        assert_eq!(cropped.width(), 480);
        assert!(
            cropped.height() <= 270,
            "expected bars trimmed, got h={}",
            cropped.height()
        );
    }

    #[test]
    fn never_overcrops_native_16_9_dark_cinema_thumbnails() {
        let mut img = RgbaImage::from_pixel(1280, 720, Rgba([10, 10, 12, 255]));
        for y in 200..520 {
            for x in 200..1080 {
                img.put_pixel(x, y, Rgba([200, 160, 120, 255]));
            }
        }
        let result = crop_letterbox_bars(img);
        assert_eq!(result.dimensions(), (1280, 720));
    }

    #[test]
    fn circle_mask_clears_square_corners_and_preserves_center() {
        let wide = RgbaImage::from_pixel(320, 180, Rgba([220, 90, 40, 255]));
        let rendered = make_circle_bgra_render_image(&wide, 88);
        let sz = rendered.size(0);
        assert_eq!(sz.width.0, 88);
        assert_eq!(sz.height.0, 88);
        let bytes = rendered.as_bytes(0).expect("bgra frame bytes");
        // Top-left (0, 0) corner alpha must be strictly 0 (zero square corner bleed!)
        assert_eq!(bytes[3], 0);
        // Center (44, 44) pixel alpha must be fully opaque 255
        let mid_off = (44 * 88 + 44) * 4;
        assert_eq!(bytes[mid_off + 3], 255);
    }

    #[test]
    fn pinned_thumbnails_survive_lru_churn() {
        let cache = ThumbnailCache::new();
        let pin_url = "https://i.ytimg.com/vi/pinned12345/mqdefault.jpg".to_string();
        cache.set_pinned([pin_url.clone()]);
        assert!(cache.begin_load(&pin_url));
        let dummy_img = RgbaImage::from_pixel(32, 18, Rgba([100, 120, 140, 255]));
        let ep0 = cache.current_render_epoch();
        {
            let mut guard = cache.inner.write();
            guard.entries.insert(
                pin_url.clone(),
                ThumbSlot::new(
                    ThumbEntry::Ready(CachedThumbVariants {
                        full: rgba_to_bgra_render_image(dummy_img),
                        encoded_bytes: None,
                        dominant_rgb: [0.4, 0.5, 0.6],
                        square: None,
                        circle: None,
                        large_circle: None,
                        hero_crop: None,
                    }),
                    ep0,
                ),
            );
        }
        // Advance > 8 frames so only pinning protects `pin_url` during heavy feed churn
        for _ in 0..12 {
            cache.begin_render_frame();
        }
        for i in 0..180 {
            let url = format!("https://i.ytimg.com/vi/feed_{i}/mqdefault.jpg");
            assert!(cache.begin_load(&url));
        }
        // Pinned Continue Watching tile MUST still be cached!
        assert!(cache.get(&pin_url).is_some());
    }

    #[test]
    fn hero_aspect_crop_and_dominant_rgb_preserve_framing_and_color() {
        let wide = RgbaImage::from_pixel(1280, 720, Rgba([220, 80, 30, 255]));
        let rgb = sample_dominant_rgb(&wide);
        assert!(rgb[0] > rgb[1] && rgb[1] > rgb[2]);
        let cropped = make_aspect_crop_bgra_render_image(&wide, 3.2);
        let sz = cropped.size(0);
        assert_eq!(sz.width.0, 1280);
        assert_eq!(sz.height.0, 400);
    }

    #[test]
    fn isolated_avatar_lru_survives_card_thumbnail_churn_and_signals_ready() {
        let cache = ThumbnailCache::new();
        let avatar_url = "https://yt3.ggpht.com/channel_avatar_test=s88-c-k-c0x00ffffff-no-rj";
        assert!(cache.begin_avatar_load(avatar_url));
        let dummy = RgbaImage::from_pixel(64, 64, Rgba([40, 140, 220, 255]));
        let ep0 = cache.current_render_epoch();
        {
            let mut guard = cache.inner.write();
            guard.avatars.insert(
                avatar_url.to_string(),
                AvatarSlot::new(
                    AvatarEntry::Ready(make_circle_bgra_render_image(
                        &dummy,
                        AVATAR_CIRCLE_DIAMETER_PX,
                    )),
                    ep0,
                ),
            );
        }
        let before = cache.ready_epoch();
        cache.mark_ready();
        assert_eq!(cache.ready_epoch(), before + 1);

        // Advance > 8 frames & churn 180 16:9 Watch thumbnails through the main LRU
        for _ in 0..12 {
            cache.begin_render_frame();
        }
        for i in 0..180 {
            let url = format!("https://i.ytimg.com/vi/scroll_{i}/mqdefault.jpg");
            assert!(cache.begin_load(&url));
        }
        // Channel avatar MUST remain cached in its isolated tiny-avatar LRU!
        assert!(cache.get_avatar_circle(avatar_url).is_some());
    }

    #[test]
    fn active_frame_images_never_evict_or_thrash() {
        let cache = ThumbnailCache::new();
        let dummy_card = RgbaImage::from_pixel(32, 18, Rgba([110, 130, 160, 255]));
        let dummy_av = RgbaImage::from_pixel(44, 44, Rgba([60, 170, 210, 255]));

        let active_epoch = cache.begin_render_frame();

        // Populate 80 widescreen thumbnails (> MAX_CACHED_THUMBNAILS=56) & 150 avatars (> 128)
        // in the SAME active render frame: ZERO active images may be evicted or thrash!
        let card_urls: Vec<String> = (0..80)
            .map(|i| format!("https://i.ytimg.com/vi/active_card_{i}/mqdefault.jpg"))
            .collect();
        let avatar_urls: Vec<String> = (0..150)
            .map(|i| format!("https://yt3.ggpht.com/active_av_{i}=s88-c-k-c0x00ffffff-no-rj"))
            .collect();

        for url in &card_urls {
            assert!(cache.begin_load(url));
            let mut guard = cache.inner.write();
            guard.entries.insert(
                url.clone(),
                ThumbSlot::new(
                    ThumbEntry::Ready(CachedThumbVariants {
                        full: rgba_to_bgra_render_image(dummy_card.clone()),
                        encoded_bytes: None,
                        dominant_rgb: [0.4, 0.5, 0.6],
                        square: None,
                        circle: None,
                        large_circle: None,
                        hero_crop: None,
                    }),
                    active_epoch,
                ),
            );
        }
        for url in &avatar_urls {
            assert!(cache.begin_avatar_load(url));
            let mut guard = cache.inner.write();
            guard.avatars.insert(
                url.clone(),
                AvatarSlot::new(
                    AvatarEntry::Ready(make_circle_bgra_render_image(
                        &dummy_av,
                        AVATAR_CIRCLE_DIAMETER_PX,
                    )),
                    active_epoch,
                ),
            );
        }

        // Re-read every single active-frame card & avatar (simulating a full route render):
        // NONE were evicted and evicted queue is strictly empty!
        assert!(cache.drain_evicted().is_empty());
        for url in &card_urls {
            assert!(cache.get(url).is_some(), "active card evicted: {url}");
        }
        for url in &avatar_urls {
            assert!(
                cache.get_avatar_circle(url).is_some(),
                "active avatar evicted: {url}"
            );
        }
        assert!(cache.drain_evicted().is_empty());

        // Now simulate switching to another route (> 8 frames later), keeping ONLY the first 5
        // cards and first 5 avatars active on screen: stale off-screen images MUST cleanly evict!
        for _ in 0..10 {
            cache.begin_render_frame();
            for url in card_urls.iter().take(5) {
                assert!(cache.get(url).is_some());
            }
            for url in avatar_urls.iter().take(5) {
                assert!(cache.get_avatar_circle(url).is_some());
            }
        }

        let evicted = cache.drain_evicted();
        assert!(
            !evicted.is_empty(),
            "stale off-screen images > 8 epochs old should evict cleanly"
        );
        // Active 5 cards & 5 avatars MUST still be resident!
        for url in card_urls.iter().take(5) {
            assert!(cache.get(url).is_some());
        }
        for url in avatar_urls.iter().take(5) {
            assert!(cache.get_avatar_circle(url).is_some());
        }
        // Cache sizes must have shrunk cleanly back to soft caps
        let guard = cache.inner.read();
        assert!(guard.entries.len() <= MAX_CACHED_THUMBNAILS);
        assert!(guard.avatars.len() <= MAX_CACHED_AVATARS);
    }

    #[test]
    fn disk_cache_roundtrip_and_bounded_pruning() {
        let dir = std::env::temp_dir().join(format!(
            "zeflux-thumb-disk-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let url_a = "https://i.ytimg.com/vi/test_video_a/mqdefault.jpg";
        let payload = vec![0x89u8, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
        assert!(disk_cache_filename(url_a).ends_with(".img"));
        assert_eq!(disk_cache_filename(url_a).len(), 28);

        write_disk_cached_bytes(&dir, url_a, &payload);
        assert_eq!(read_disk_cached_bytes(&dir, url_a), Some(payload));

        for i in 0..6 {
            let u = format!("https://i.ytimg.com/vi/prune_{i}/mqdefault.jpg");
            write_disk_cached_bytes(&dir, &u, &[i as u8; 64]);
        }
        prune_disk_thumb_cache(&dir, 3, 256);
        let remaining: usize = std::fs::read_dir(&dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("img"))
            .count();
        assert!(remaining <= 3);

        clear_disk_thumb_dir(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compressed_variants_omit_rgba_src_and_cap_large_circle_at_two() {
        let cache = ThumbnailCache::new();
        let ep = cache.begin_render_frame();

        // Verify CachedThumbVariants stores compact compressed bytes (not uncompressed RgbaImage)
        // and lazily builds & evicts large_circle so at most 2 remain resident (#376).
        let mut urls = Vec::new();
        for i in 0..4 {
            let url = format!("https://i.ytimg.com/vi/disc_{i}/hqdefault.jpg");
            let img = RgbaImage::from_pixel(64, 36, Rgba([40 + i * 30, 120, 200, 255]));
            assert!(cache.begin_load(&url));
            let mut guard = cache.inner.write();
            guard.entries.insert(
                url.clone(),
                ThumbSlot::new(
                    ThumbEntry::Ready(CachedThumbVariants {
                        full: rgba_to_bgra_render_image(img),
                        encoded_bytes: None,
                        dominant_rgb: [0.3, 0.5, 0.8],
                        square: None,
                        circle: None,
                        large_circle: None,
                        hero_crop: None,
                    }),
                    ep,
                ),
            );
            urls.push(url);
        }

        // Request 4 different Pulse Stage vinyl discs sequentially
        for url in &urls {
            let disc = cache.get_large_circle(url).expect("large_circle synthesized");
            assert_eq!(disc.size(0).width.0 as u32, STAGE_DISC_DIAMETER_PX);
            assert_eq!(disc.size(0).height.0 as u32, STAGE_DISC_DIAMETER_PX);
        }

        // At most MAX_CACHED_LARGE_CIRCLES (2) may remain resident across all entries,
        // and the 2 evicted discs MUST be queued for window.drop_image(...)!
        let live_large_circles = {
            let guard = cache.inner.read();
            guard
                .entries
                .values()
                .filter(|slot| {
                    matches!(
                        slot.entry,
                        ThumbEntry::Ready(ref v) if v.large_circle.is_some()
                    )
                })
                .count()
        };
        assert_eq!(live_large_circles, MAX_CACHED_LARGE_CIRCLES);
        let evicted = cache.drain_evicted();
        assert_eq!(evicted.len(), 2);

        // Verify compact dimensions & caps match #376 RAM targets
        assert_eq!(CARD_THUMB_MAX_W, 448);
        assert_eq!(CARD_THUMB_MAX_H, 252);
        assert_eq!(HERO_THUMB_MAX_W, 960);
        assert_eq!(HERO_THUMB_MAX_H, 540);
        assert_eq!(MAX_CACHED_HERO_BACKDROPS, 6);
        assert_eq!(MAX_CACHED_THUMBNAILS, 56);
        assert_eq!(MAX_CACHED_AVATARS, 128);
        assert!(std::mem::size_of::<CachedThumbVariants>() <= 128);

        // Verify idle trim reclaims stale entries > 8 epochs old while protecting active-frame tiles (#398)
        for _ in 0..10 {
            cache.begin_render_frame();
        }
        // Keep only urls[0] hot in the active frame
        assert!(cache.get(&urls[0]).is_some());
        cache.trim_idle_caches(1, 0, 0, 0);
        let trimmed_evicted = cache.drain_evicted();
        assert!(!trimmed_evicted.is_empty());
        assert!(cache.get(&urls[0]).is_some());
        assert_eq!(cache.inner.read().entries.len(), 1);
    }
}
