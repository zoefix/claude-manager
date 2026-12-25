//! One conversation's transcript, indexed once and read in pages: the newest page first, then
//! older ones by cursor, each bringing the index up to date with what the file gained. A long
//! transcript is first read from its newest part, and further back as older items are asked
//! for. Also its titles, the rest of a long item's text, and its images.

use cm_chat_proto::limits::{
    ITEM_TEXT_PAGE_BYTES, KEPT_ITEMS, MAX_PAGE_BYTES, MAX_PAGE_ITEMS, cut_bytes,
};
use cm_chat_proto::{ChatImageChunk, ChatItem, ChatItemsPage, ItemBody, ItemTextPage};
use jiff::Timestamp;

use super::cursor::{self, Address};
use super::error::HistoryError;
use super::far::{Ask, Far};
use super::image::{self, MAX_IMAGE_INDEX};
use super::index::{Index, Skipped};
use super::item::{Built, Reader, entry_of};
use super::let_go::Places;
use super::lines::Bytes;
use super::page::{Limits, collect, fallback_at};
use super::record;
use super::storage::{Stat, Storage};
use super::{MAX_REACH, MAX_WINDOW};
use crate::transcript::one_line;
use crate::{MAX_TITLE, prompt_title};

/// What a read of the whole may hold, newest first, as `history.py` sends at most.
const MAX_READ_BYTES: usize = 24 * 1024 * 1024;
const MAX_AGENT_RUNS: usize = 200;
const MAX_ID: usize = 256;
/// Items a page needs before older bytes are read for more of them, and how many bytes are
/// looked through for that many.
const ENOUGH_ITEMS: usize = 40;
const ENOUGH_BYTES: u64 = 16 * 1024 * 1024;
/// How often one question may read further back: enough for the whole of what may be read, and
/// an end for a transcript that is another one each time.
const MAX_ROUNDS: usize = 24;

/// A conversation read whole, within the limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Oldest first; the newest [`KEPT_ITEMS`] at most.
    pub items: Vec<ChatItem>,
    /// Older items were left out: the cursor for `chat.items`.
    pub earlier: Option<String>,
    pub skipped: Skipped,
}

/// The conversation `storage` holds, read as `history.py` reads it, within the limits.
pub fn read(storage: Storage) -> Result<Read, HistoryError> {
    History::open(storage)?.read_all()
}

/// Where a transcript is read.
#[derive(Debug)]
enum Place {
    /// On this computer, its newest `window` bytes.
    Here { storage: Storage, window: u64 },
    /// In an account's Linux.
    Far(Box<Far>),
}

/// An indexed transcript. Blocking: async callers use `spawn_blocking`.
#[derive(Debug)]
pub struct History {
    place: Place,
    index: Index,
    /// It was just read in Linux, whose record is asked nothing more for the first look.
    is_new: bool,
    /// Where the texts a live conversation let go of were found.
    pub(super) places: Places,
}

/// The index of the newest `window` bytes of the transcript on this computer.
fn index_here(storage: &Storage, window: u64) -> Result<Index, HistoryError> {
    let mut file = storage.transcript()?;
    let stat = Stat::of(&file).map_err(HistoryError::Read)?;
    Index::build(&mut file, &stat, stat.len.saturating_sub(window)).map_err(HistoryError::Read)
}

/// Older bytes may hold what these say is not there.
fn may_be_older(error: &HistoryError) -> bool {
    matches!(
        error,
        HistoryError::NoItem | HistoryError::NoImage | HistoryError::NoText
    )
}

impl History {
    pub fn open(storage: Storage) -> Result<Self, HistoryError> {
        let index = index_here(&storage, MAX_WINDOW)?;
        Ok(Self {
            place: Place::Here {
                storage,
                window: MAX_WINDOW,
            },
            index,
            is_new: false,
            places: Places::default(),
        })
    }

    /// The conversation `session` (a lower-case session id) whose transcript is only in an
    /// account's Linux, which `ask` asks.
    pub fn open_in_linux(session: &str, ask: Ask) -> Result<Self, HistoryError> {
        let mut far = Far::open(session, ask)?;
        let index = far.index()?;
        Ok(Self {
            place: Place::Far(Box::new(far)),
            index,
            is_new: true,
            places: Places::default(),
        })
    }

    /// Whether it is read in an account's Linux rather than on this computer.
    pub fn is_in_linux(&self) -> bool {
        matches!(self.place, Place::Far(_))
    }

    /// About how many bytes the index and what it remembers take in memory.
    pub fn approx_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.index.bytes() + self.places.bytes()
    }

    /// Runs `read` on what the index has. On this computer that is the file as it is now; a
    /// record that moved under it has the index read anew and `read` run once more.
    fn look<T>(
        &mut self,
        read: &mut impl FnMut(&Index, &mut dyn Bytes, Option<&Storage>) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        let (storage, window) = match &mut self.place {
            Place::Far(far) => return read(&self.index, far.bytes(), None),
            Place::Here { storage, window } => (&*storage, *window),
        };
        let mut file = storage.transcript()?;
        let stat = Stat::of(&file).map_err(HistoryError::Read)?;
        let start = stat.len.saturating_sub(window);
        let is_outgrown = stat.len.saturating_sub(self.index.start) > 2 * window;
        let is_followed = !is_outgrown
            && self
                .index
                .follow(&mut file, &stat)
                .map_err(HistoryError::Read)?;
        if !is_followed {
            self.index = Index::build(&mut file, &stat, start).map_err(HistoryError::Read)?;
        }
        match read(&self.index, &mut file, Some(storage)) {
            Err(HistoryError::Changed | HistoryError::Moved(_)) => {
                self.index = Index::build(&mut file, &stat, start).map_err(HistoryError::Read)?;
                read(&self.index, &mut file, Some(storage))
            }
            other => other,
        }
    }

    /// Runs `read`, which looks for one record: what it does not find is looked for in what the
    /// transcript gained, then further back.
    pub(super) fn with_file<T>(
        &mut self,
        mut read: impl FnMut(&Index, &mut dyn Bytes, Option<&Storage>) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        let mut is_caught_up = std::mem::take(&mut self.is_new) || !self.is_in_linux();
        for _ in 0..MAX_ROUNDS {
            match self.look(&mut read) {
                Err(error) if may_be_older(&error) => {
                    if !is_caught_up {
                        self.catch_up()?;
                        is_caught_up = true;
                    } else if !self.grow()? {
                        return Err(error);
                    }
                }
                other => return other,
            }
        }
        Err(HistoryError::Changed)
    }

    /// Asks Linux for what a transcript there gained; one on this computer is looked at each
    /// time it is read.
    fn catch_up(&mut self) -> Result<(), HistoryError> {
        let Place::Far(far) = &mut self.place else {
            return Ok(());
        };
        let still_stands = far.catch_up()?;
        if !still_stands || !far.is_followed_by(&mut self.index)? {
            self.index = far.index()?;
        }
        Ok(())
    }

    /// Whether older bytes than the index has can be read.
    fn can_grow(&self) -> bool {
        match &self.place {
            Place::Here { window, .. } => self.index.start > 0 && *window < MAX_REACH,
            Place::Far(far) => far.can_grow(),
        }
    }

    /// Reads further back, where that can be; whether it did.
    fn grow(&mut self) -> Result<bool, HistoryError> {
        if !self.can_grow() {
            return Ok(false);
        }
        self.index = match &mut self.place {
            Place::Here { storage, window } => {
                *window = (*window * 2).min(MAX_REACH);
                index_here(storage, *window)?
            }
            Place::Far(far) => {
                far.grow()?;
                far.index()?
            }
        };
        Ok(true)
    }

    /// Has what a page needs of a transcript in Linux: what it gained, for the newest one, else
    /// all back to just before `cursor`, indexed once.
    fn reach(&mut self, cursor: Option<&str>) -> Result<(), HistoryError> {
        let is_new = std::mem::take(&mut self.is_new);
        let Some(cursor) = cursor else {
            return if is_new { Ok(()) } else { self.catch_up() };
        };
        let offset = match cursor::parse(&self.index, cursor) {
            Ok(before) => before.offset,
            Err(_) => {
                self.catch_up()?;
                cursor::parse(&self.index, cursor)?.offset
            }
        };
        let Place::Far(far) = &mut self.place else {
            return Ok(());
        };
        let mut has_grown = false;
        for _ in 0..MAX_ROUNDS {
            if offset > far.start() || !far.can_grow() {
                break;
            }
            far.grow()?;
            has_grown = true;
        }
        if has_grown {
            self.index = far.index()?;
        }
        Ok(())
    }

    /// The page of items before `cursor` (a page's `earlier`), the newest without one: at
    /// most `limit` items ([`MAX_PAGE_ITEMS`] when none is given) and [`MAX_PAGE_BYTES`].
    pub fn page(
        &mut self,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, HistoryError> {
        let limit = match limit {
            None => MAX_PAGE_ITEMS,
            Some(limit) if (1..=MAX_PAGE_ITEMS).contains(&limit) => limit,
            Some(_) => return Err(HistoryError::BadLimit),
        };
        let limits = Limits {
            items: limit as usize,
            bytes: MAX_PAGE_BYTES,
            agent_runs: MAX_AGENT_RUNS,
        };
        if self.is_in_linux() {
            self.reach(cursor)?;
        }
        let enough = limits.items.min(ENOUGH_ITEMS);
        for _ in 0..MAX_ROUNDS {
            let has_older = self.can_grow();
            let (page, is_short) = self.look(&mut |index, file, storage| {
                let before = cursor.map(|text| cursor::parse(index, text)).transpose()?;
                let page = collect(index, file, storage, before, limits, has_older)?;
                let earlier = page.earlier.map(|address| cursor::encode(index, address));
                let read = ChatItemsPage {
                    items: page.items,
                    earlier,
                    kept: None,
                };
                Ok((read, page.is_short))
            })?;
            let is_enough = page.items.len() >= enough
                || (!page.items.is_empty() && self.index.len - self.index.start >= ENOUGH_BYTES);
            if !is_short || is_enough || !self.grow()? {
                return Ok(page);
            }
        }
        Err(HistoryError::Changed)
    }

    /// The page of items before item `item`, however far back that is, as [`Self::page`] gives it.
    pub fn page_before(
        &mut self,
        item: &str,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, HistoryError> {
        if item.len() > MAX_ID {
            return Err(HistoryError::NoItem);
        }
        let cursor = self.with_file(|index, file, _| {
            let Built {
                offset, position, ..
            } = built(index, file, item)?;
            Ok(cursor::encode(index, Address { offset, position }))
        })?;
        self.page(Some(&cursor), limit)
    }

    /// The newest [`KEPT_ITEMS`] items within 24 MiB, as `history.py` answers a read.
    pub fn read_all(&mut self) -> Result<Read, HistoryError> {
        let limits = Limits {
            items: KEPT_ITEMS,
            bytes: MAX_READ_BYTES,
            agent_runs: MAX_AGENT_RUNS,
        };
        self.look(&mut |index, file, storage| {
            let page = collect(index, file, storage, None, limits, false)?;
            Ok(Read {
                items: page.items,
                earlier: page.earlier.map(|address| cursor::encode(index, address)),
                skipped: index.skipped,
            })
        })
    }

    /// Claude Code's own title for the conversation, and whether a person gave it.
    pub fn cli_title(&self) -> (Option<&str>, bool) {
        self.index.titles.best()
    }

    /// The title to show: Claude Code's, else the first message's.
    pub fn title(&self) -> Option<String> {
        if let (Some(title), _) = self.cli_title() {
            return Some(title.to_owned());
        }
        if self.is_in_linux() && self.index.start > 0 {
            // The first message is not among what was read.
            return None;
        }
        let prompt = self.index.first_prompt.as_deref()?;
        prompt_title(prompt)
            .title
            .or_else(|| Some(one_line(prompt, MAX_TITLE)).filter(|line| !line.is_empty()))
    }

    /// Where it started, as its first record that says.
    pub fn cwd(&self) -> Option<&str> {
        self.index.cwd.as_deref()
    }

    pub fn skipped(&self) -> Skipped {
        self.index.skipped
    }

    /// When the file last changed, as the index last saw it.
    pub fn updated_at(&self) -> Timestamp {
        self.index
            .modified
            .and_then(|modified| Timestamp::try_from(modified).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// The text of item `item` from byte `offset` (a page's `next`, or 0), for an item that
    /// holds only part of it.
    pub fn item_text(&mut self, item: &str, offset: u32) -> Result<ItemTextPage, HistoryError> {
        if item.len() > MAX_ID {
            return Err(HistoryError::NoItem);
        }
        let text = self.with_file(|index, file, _| {
            let at = shown_entry(index, item).ok_or(HistoryError::NoItem)?;
            let mut reader = Reader {
                index,
                file,
                fallback_at: fallback_at(index),
                read: 0,
            };
            let built = reader.items(at, true)?;
            let found = built
                .into_iter()
                .find(|built| built.item.id == item)
                .ok_or(HistoryError::NoItem)?;
            found
                .full
                .or_else(|| own_text(&found.item.body))
                .ok_or(HistoryError::NoItem)
        })?;
        text_page(&text, offset)
    }

    /// Item `item` as a page holds it, unredacted: what a phone given `fullItems` reads of a
    /// tool call only the record holds.
    pub fn item(&mut self, item: &str) -> Result<ChatItem, HistoryError> {
        if item.len() > MAX_ID {
            return Err(HistoryError::NoItem);
        }
        self.with_file(|index, file, _| built(index, file, item).map(|built| built.item))
    }

    /// A piece of image `image` of a message, from byte `offset` (a piece's `next`, or 0).
    pub fn image(&mut self, image: &str, offset: u32) -> Result<ChatImageChunk, HistoryError> {
        let number = image
            .rsplit_once('-')
            .and_then(|(_, number)| number.parse::<usize>().ok())
            .filter(|number| *number < MAX_IMAGE_INDEX && image.len() <= MAX_ID)
            .ok_or(HistoryError::NoImage)?;
        self.with_file(|index, file, _| {
            let at = shown_entry(index, image)
                .filter(|_| image.starts_with('i'))
                .ok_or(HistoryError::NoImage)?;
            let mut reader = Reader {
                index,
                file,
                fallback_at: fallback_at(index),
                read: 0,
            };
            let is_listed = reader.items(at, false)?.iter().any(|built| {
                matches!(&built.item.body, ItemBody::User { images, .. }
                    if images.iter().any(|listed| listed.id == image))
            });
            if !is_listed {
                return Err(HistoryError::NoImage);
            }
            let record = reader.record(at)?;
            let message = record::message(&record).ok_or(HistoryError::Changed)?;
            let block = message.images.get(number).ok_or(HistoryError::NoImage)?;
            image::chunk(&image::usable(block)?, offset)
        })
    }
}

/// The shown entry an id names.
fn shown_entry(index: &Index, id: &str) -> Option<u32> {
    let at = entry_of(index, id)?;
    index.shown.binary_search(&at).is_ok().then_some(at)
}

/// Item `item` as its record shows it.
fn built(index: &Index, file: &mut dyn Bytes, item: &str) -> Result<Built, HistoryError> {
    let at = shown_entry(index, item).ok_or(HistoryError::NoItem)?;
    let mut reader = Reader {
        index,
        file,
        fallback_at: fallback_at(index),
        read: 0,
    };
    reader
        .items(at, false)?
        .into_iter()
        .find(|built| built.item.id == item)
        .ok_or(HistoryError::NoItem)
}

fn own_text(body: &ItemBody) -> Option<String> {
    match body {
        ItemBody::User { text, .. }
        | ItemBody::Assistant { text, .. }
        | ItemBody::Thinking { text, .. } => Some(text.clone()),
        ItemBody::Tool(call) => call.output.clone(),
        _ => None,
    }
}

fn text_page(text: &str, offset: u32) -> Result<ItemTextPage, HistoryError> {
    let start = usize::try_from(offset).map_err(|_| HistoryError::BadOffset)?;
    if start > text.len() || !text.is_char_boundary(start) {
        return Err(HistoryError::BadOffset);
    }
    let piece = cut_bytes(&text[start..], ITEM_TEXT_PAGE_BYTES);
    let end = start + piece.len();
    Ok(ItemTextPage {
        text: piece.to_owned(),
        next: (end < text.len())
            .then(|| u32::try_from(end).ok())
            .flatten(),
    })
}
