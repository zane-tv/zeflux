//! What the list views derive from their data and need every frame, although it only changes with
//! the data: display order, card captions, artwork URLs and the row heights that follow from them.

use crate::i18n::strings;
use crate::shared_list::{Entry, SharedList};
use crate::state::{ContextMenuOrigin, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::views::row_window::ListAnchor;
use gpui::{px, FontWeight, SharedString, Window};
use std::ops::Deref;
use std::rc::Rc;
use zeflux_core::{
    model::format_duration, AppLanguage, ChannelSubscription, ChannelVideoSort, DownloadRecord,
    DownloadsSort, FeedSort, HistoryEntry, HistorySort, LocalLibrarySort, MediaItem,
    PlaylistTrackSort, SearchSort, SubscriptionSort,
};
use zeflux_yt::InboxItem;

/// Caption metrics of `render_frameless_video_card`; row heights are derived from them.
pub const CAPTION_TOP: f32 = 10.0;
pub const CAPTION_PAD_X: f32 = 2.0;
pub const CAPTION_AVATAR: f32 = 28.0;
pub const CAPTION_AVATAR_GAP: f32 = 10.0;
pub const TITLE_SIZE: f32 = 14.0;
pub const TITLE_LINE: f32 = 19.5;
pub const TITLE_SUBTITLE_GAP: f32 = 4.0;
pub const SUBTITLE_LINE: f32 = 16.5;
pub const CAPTION_MAX_H: f32 =
    CAPTION_TOP + 2.0 * TITLE_LINE + TITLE_SUBTITLE_GAP + SUBTITLE_LINE;

/// A shared list in display order. Holding on to the source list makes pointer equality an exact
/// test for "nothing to re-sort".
#[derive(Clone)]
pub struct SortedList<T, S> {
    list: SharedList<T>,
    sort: Option<S>,
    order: Rc<[usize]>,
}

impl<T, S> Default for SortedList<T, S> {
    fn default() -> Self {
        Self { list: SharedList::default(), sort: None, order: Rc::default() }
    }
}

impl<T, S: Copy + PartialEq> SortedList<T, S> {
    pub fn sync(
        &mut self,
        list: &SharedList<T>,
        sort: S,
        order_by: impl FnOnce(&[T], S) -> Vec<usize>,
    ) {
        if self.sort != Some(sort) || !self.list.is_same(list) {
            self.order = order_by(list, sort).into();
            self.list = list.clone();
            self.sort = Some(sort);
        }
    }
}

impl<T, S> SortedList<T, S> {
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Element at display position `at`.
    pub fn entry(&self, at: usize) -> Option<Entry<T>> {
        self.list.entry(*self.order.get(at)?)
    }

    pub fn get(&self, at: usize) -> Option<&T> {
        self.list.get(*self.order.get(at)?)
    }

    /// Owned copy of the whole list in display order.
    pub fn to_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.order.iter().filter_map(|&index| self.list.get(index).cloned()).collect()
    }
}

/// A playable item inside whichever shared list its card was built from.
#[derive(Clone)]
pub enum MediaRef {
    Item(Entry<MediaItem>),
    Inbox(Entry<InboxItem>),
    History(Entry<HistoryEntry>),
}

impl Deref for MediaRef {
    type Target = MediaItem;

    #[inline]
    fn deref(&self) -> &MediaItem {
        match self {
            Self::Item(item) => item,
            Self::Inbox(entry) => &entry.item,
            Self::History(entry) => &entry.item,
        }
    }
}

/// One card ready to be built.
pub struct Card<'a> {
    pub item: MediaRef,
    pub face: &'a CardFace,
    pub origin: ContextMenuOrigin,
    pub dimmed: bool,
}

/// List elements that can back a video card.
pub trait CardSource: Sized {
    fn media(&self) -> &MediaItem;
    fn card(entry: Entry<Self>, face: &CardFace) -> Card<'_>;
}

impl CardSource for MediaItem {
    fn media(&self) -> &MediaItem {
        self
    }

    fn card(entry: Entry<Self>, face: &CardFace) -> Card<'_> {
        Card {
            item: MediaRef::Item(entry),
            face,
            origin: ContextMenuOrigin::General,
            dimmed: false,
        }
    }
}

impl CardSource for InboxItem {
    fn media(&self) -> &MediaItem {
        &self.item
    }

    fn card(entry: Entry<Self>, face: &CardFace) -> Card<'_> {
        Card {
            dimmed: entry.is_seen,
            item: MediaRef::Inbox(entry),
            face,
            origin: ContextMenuOrigin::Inbox,
        }
    }
}

/// Text and artwork of one card.
pub struct CardFace {
    pub title: SharedString,
    /// Width of `title` set on a single line.
    title_w: f32,
    pub subtitle: SharedString,
    /// Duration or live badge.
    pub badge: Option<SharedString>,
    pub thumbnail_url: Option<String>,
    pub avatar_url: Option<String>,
}

impl CardFace {
    /// Exact height of the caption under the poster of a card that is `card_w` wide.
    fn caption_h(&self, card_w: f32) -> f32 {
        let text_w = card_w - 2.0 * CAPTION_PAD_X - CAPTION_AVATAR - CAPTION_AVATAR_GAP;
        let lines = if self.title_w > text_w { 2.0 } else { 1.0 };
        CAPTION_TOP + lines * TITLE_LINE + TITLE_SUBTITLE_GAP + SUBTITLE_LINE
    }
}

/// A feed in display order with the caption of every card.
pub struct CardDeck<T, S> {
    cards: SortedList<T, S>,
    channels: SharedList<ChannelSubscription>,
    language: AppLanguage,
    /// Indexed like the source list, not like the display order.
    faces: Vec<CardFace>,
    pub anchor: ListAnchor,
}

impl<T, S> Default for CardDeck<T, S> {
    fn default() -> Self {
        Self {
            cards: SortedList::default(),
            channels: SharedList::default(),
            language: AppLanguage::default(),
            faces: Vec::new(),
            anchor: ListAnchor::default(),
        }
    }
}

impl<T: CardSource, S: Copy + PartialEq> CardDeck<T, S> {
    pub fn sync(
        &mut self,
        list: &SharedList<T>,
        channels: &SharedList<ChannelSubscription>,
        language: AppLanguage,
        sort: S,
        order_by: impl FnOnce(&[T], S) -> Vec<usize>,
        window: &Window,
    ) {
        if !self.cards.list.is_same(list)
            || !self.channels.is_same(channels)
            || self.language != language
        {
            let mut known = std::mem::take(&mut self.faces).into_iter();
            self.faces = list
                .iter()
                .map(|entry| build_face(entry.media(), channels, language, known.next(), window))
                .collect();
            self.channels = channels.clone();
            self.language = language;
        }
        self.cards.sync(list, sort, order_by);
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Display position of the card built from source index `source`.
    pub fn position_of(&self, source: usize) -> Option<usize> {
        self.cards.order.iter().position(|&index| index == source)
    }

    /// Caption and artwork of the card at display position `at`.
    pub fn face(&self, at: usize) -> Option<&CardFace> {
        self.faces.get(*self.cards.order.get(at)?)
    }

    pub fn card(&self, at: usize) -> Option<Card<'_>> {
        Some(T::card(self.cards.entry(at)?, self.face(at)?))
    }

    /// Tallest caption among the cards at `positions`, for a row of `card_w` wide cards.
    pub fn caption_h(&self, positions: impl Iterator<Item = usize>, card_w: f32) -> f32 {
        positions
            .filter_map(|at| self.face(at))
            .map(|face| face.caption_h(card_w))
            .fold(0.0, f32::max)
    }
}

fn build_face(
    item: &MediaItem,
    channels: &[ChannelSubscription],
    language: AppLanguage,
    known: Option<CardFace>,
    window: &Window,
) -> CardFace {
    let title = clean_clamp(&item.title, 76);
    // Paging appends to a feed, so most titles keep their index and their measured width.
    let (title, title_w) = match known {
        Some(face) if face.title == title => (face.title, face.title_w),
        _ => {
            let title = SharedString::from(title);
            let mut style = window.text_style();
            style.font_weight = FontWeight::MEDIUM;
            let run = style.to_run(title.len());
            let line = window.text_system().shape_line(title.clone(), px(TITLE_SIZE), &[run], None);
            (title, f32::from(line.width))
        }
    };

    let mut subtitle = clean_clamp(&item.channel, 28);
    if let Some(views) = strings(language).views(item) {
        subtitle.push_str(" · ");
        subtitle.push_str(&views);
    }
    if let Some(published) = item.published_text.as_deref().filter(|text| !text.is_empty()) {
        subtitle.push_str(" · ");
        subtitle.push_str(published);
    }

    CardFace {
        title,
        title_w,
        subtitle: subtitle.into(),
        badge: if item.is_live {
            Some(SharedString::new_static("LIVE"))
        } else {
            (item.duration_sec > 0.0).then(|| format_duration(item.duration_sec).into())
        },
        thumbnail_url: ZefluxAppShell::effective_thumbnail_url(item),
        avatar_url: ZefluxAppShell::channel_avatar_url(item, channels),
    }
}

/// Derived data of every long list. Only the lists on screen are kept in step with their source.
#[derive(Default)]
pub struct ViewLists {
    pub watch: CardDeck<MediaItem, FeedSort>,
    pub inbox: CardDeck<InboxItem, FeedSort>,
    pub channel: CardDeck<MediaItem, ChannelVideoSort>,
    pub history: SortedList<HistoryEntry, HistorySort>,
    pub downloads: SortedList<DownloadRecord, DownloadsSort>,
    pub subscriptions: SortedList<ChannelSubscription, SubscriptionSort>,
    /// Watch Later or Liked Music, whichever tab is open.
    pub synced: SortedList<MediaItem, FeedSort>,
    pub local: SortedList<MediaItem, LocalLibrarySort>,
    pub tracks: SortedList<MediaItem, PlaylistTrackSort>,
    pub search: SortedList<MediaItem, SearchSort>,
    pub library_anchor: ListAnchor,
    pub tracks_anchor: ListAnchor,
    pub queue_anchor: ListAnchor,
    pub autoplay_anchor: ListAnchor,
}
