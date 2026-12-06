//! Hands the redrawn icon movie to the title.
//!
//! The UI runtime asks one title function, through a pointer, for the address
//! of every movie it loads. [`install`] puts [`movie_address`] in that
//! pointer. The streaming store hands a movie over as an address in memory;
//! when that movie is the icon movie, a redrawn copy is kept. A movie that
//! later loads the icon movie by name is answered with the copy's address;
//! one that asks while the copy is still being drawn gets the original.
//! While the prompts follow the pads ([`follow_live`]), the copy carries the
//! code that swaps pictures on screens already showing them, and loads of
//! that code's marker and plain movie by name ([`live`]) are answered too.
//! Nothing else about a request changes.

use std::cell::OnceCell;
use std::ffi::{CString, c_char, c_void};
use std::mem::offset_of;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use larp_formats::gfx;
use larp_loader::{LoadedImage, SlotError};

use super::{HookOffsets, Refusal, Style, font::Fonts, live};

/// The size of the buffer a string's text is read into: text of 511 bytes
/// and its NUL at most.
const TEXT_BUFFER_BYTES: usize = 512;
/// The largest movie copied: the icon movie is 28 KB (Series 1.0.2.1), and
/// a larger one costs a copy and a parse on the loading thread for nothing.
const LARGEST_MOVIE_BYTES: usize = 256 << 10;
/// The most distinct icon movies redrawn in one run; the title has one.
const MOST_DRAWN: usize = 8;
/// The most places in the store remembered at once; the oldest go first.
const MOST_STORED: usize = 64;
/// A UI runtime string is a pointer to a block, with flags in these bits
/// (seen in the strings the title passes, Series 1.0.2.1).
const STRING_FLAG_MASK: usize = 3;
/// Where the text starts in a string's block, after a size and a count
/// (seen there too).
const STRING_TEXT_OFFSET_BYTES: usize = 12;

/// A UI runtime string: a pointer to a block, with flags in its low bits.
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
struct UiString(usize);

/// The start of what the UI runtime passes to describe the movie it wants:
/// the kind of request and the movie's name. The parent's path follows, and
/// is not read.
#[repr(C)]
struct Location {
    kind: u32,
    name: UiString,
}

const _: () = assert!(offset_of!(Location, kind) == 0 && offset_of!(Location, name) == 8);

/// The requests the hook acts on, by the kind the record names (seen in the
/// title's requests while its first screen loads, Series 1.0.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// Kind 0: the streaming store has just read the movie into memory.
    HandedOver,
    /// Kind 3: a movie loads another movie by name.
    LoadedByAMovie,
}

impl TryFrom<u32> for Request {
    type Error = u32;

    fn try_from(kind: u32) -> Result<Self, u32> {
        match kind {
            0 => Ok(Self::HandedOver),
            3 => Ok(Self::LoadedByAMovie),
            other => Err(other),
        }
    }
}

type BuildAddress = unsafe extern "system" fn(*mut c_void, *mut UiString, *const Location);
type AssignString = unsafe extern "system" fn(*mut UiString, *const c_char);

/// The title's own functions, set once before the pointer is replaced.
struct Title {
    build_address: BuildAddress,
    assign_string: AssignString,
}

static TITLE: OnceLock<Title> = OnceLock::new();

/// What a movie loading the icon movie is answered with now ([`set_style`]):
/// [`TITLES_OWN`] (the title's Xbox pictures), [`KEY_CAPS`] or
/// [`PLAYSTATION`]. Key caps until the hook is placed. It may change while
/// the title runs (a pad connected or gone): each load of the icon movie
/// after the change gets the new pictures, and with [`LIVE`] a screen
/// already showing prompts learns of it from the marker and swaps them.
static STYLE: AtomicU8 = AtomicU8::new(KEY_CAPS);
const TITLES_OWN: u8 = 0;
const KEY_CAPS: u8 = 1;
const PLAYSTATION: u8 = 2;

fn style_code(style: Option<Style>) -> u8 {
    match style {
        None => TITLES_OWN,
        Some(Style::KeyCaps) => KEY_CAPS,
        Some(Style::PlayStation) => PLAYSTATION,
    }
}

/// The style loads of the icon movie are answered in now; `None` for the
/// title's own pictures.
fn current_style() -> Option<Style> {
    match STYLE.load(Ordering::Relaxed) {
        TITLES_OWN => None,
        PLAYSTATION => Some(Style::PlayStation),
        _ => Some(Style::KeyCaps),
    }
}

fn style_name(style: Option<Style>) -> &'static str {
    match style {
        None => "the title's own Xbox pictures",
        Some(Style::KeyCaps) => "key caps",
        Some(Style::PlayStation) => "PlayStation symbols",
    }
}

/// Answers the icon movie's later loads in `style` (`None`: the title's own
/// pictures). Returns whether the style changed. A copy in a style not
/// drawn before is drawn here, on the caller's thread, so the title's
/// loading thread does not wait for it.
pub fn set_style(style: Option<Style>) -> bool {
    let before = STYLE.swap(style_code(style), Ordering::Relaxed);
    if before == style_code(style) {
        return false;
    }
    tracing::info!(prompts = style_name(style), "prompts: button pictures changed");
    if let Some(style) = style {
        let originals: Vec<&'static [u8]> = {
            let kept = kept();
            let mut originals: Vec<&'static [u8]> = Vec::new();
            for stored in &kept.stored {
                if !originals.contains(&stored.original) {
                    originals.push(stored.original);
                }
            }
            originals
        };
        for &original in &originals {
            redrawn(original, style);
        }
    }
    if LIVE.load(Ordering::Relaxed) {
        let originals: Vec<&'static [u8]> = kept().stored.iter().map(|stored| stored.original).collect();
        for original in originals {
            let code = effective_code(original);
            live_copies(original, code);
            marker(original, code);
        }
    }
    true
}

/// The largest movie `LARP_MOVIE_DUMP` copies.
const LARGEST_DUMPED_BYTES: usize = 64 << 20;

/// `LARP_MOVIE_DUMP`: the folder every movie the store hands over is
/// copied to, with an `index.txt` of what was asked for when.
static DUMP: OnceLock<std::path::PathBuf> = OnceLock::new();
static DUMPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Placed by [`install_dump_only`]: the icon movie is left as it is.
static DUMP_ONLY: AtomicBool = AtomicBool::new(false);

/// The styles a movie has been answered with a copy in, by bit, so that
/// the first answer in each is logged.
static SERVED: AtomicU8 = AtomicU8::new(0);

/// Warnings logged once each, however often their cause comes back.
#[derive(Clone, Copy, Debug)]
enum Warning {
    Unreadable,
    NothingDrawn,
    TooManyMovies,
}

static WARNED: AtomicU8 = AtomicU8::new(0);

fn warn_once(warning: Warning) {
    let bit = 1 << warning as u8;
    if WARNED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::warn!(
            ?warning,
            "prompts: the icon movie keeps its gamepad pictures"
        );
    }
}

/// An icon movie the store handed over, and our copy of it redrawn in a
/// style.
struct Drawn {
    original: &'static [u8],
    style: Style,
    redrawn: &'static [u8],
}

/// Where the store keeps an icon movie, and our copy of what it holds
/// there (one of the originals of [`Kept::drawn`]).
struct Stored {
    tag: String,
    address: usize,
    len: usize,
    original: &'static [u8],
}

/// The redrawn movies, one per distinct original and style; movies that
/// could not be redrawn in a style; and where the store keeps each icon
/// movie. An original and a redrawn movie are never freed: the title may
/// read a redrawn one for as long as it runs, and a style change draws the
/// original again.
struct Kept {
    drawn: Vec<Drawn>,
    refused: Vec<(Box<[u8]>, Style)>,
    stored: Vec<Stored>,
    live: Vec<Live>,
    /// Each kept original's markers made so far, by style number.
    markers: Vec<(&'static [u8], u8, &'static [u8])>,
}

/// An icon movie's copies for prompts that change on screens already
/// showing them ([`live`]), in one style: the movie a screen loads, and the
/// plain one it loads beside it. `None` where the movie is not laid out as
/// the title's.
struct Live {
    original: &'static [u8],
    code: u8,
    following: Option<&'static [u8]>,
    plain: Option<&'static [u8]>,
}

/// Held only to look up or change an entry: never across a call into the
/// title, a redraw or a log line.
static KEPT: Mutex<Kept> = Mutex::new(Kept {
    drawn: Vec::new(),
    refused: Vec::new(),
    stored: Vec::new(),
    live: Vec::new(),
    markers: Vec::new(),
});

/// Whether the icon movie is answered with the copy that follows a style
/// change on screens already showing prompts ([`live`]); set while the
/// prompts follow the pads ([`follow_live`]).
static LIVE: AtomicBool = AtomicBool::new(false);

/// Has screens already showing prompts change them when the style changes
/// (`true`), or only screens opened after it. Set before the hook is placed.
pub fn follow_live(on: bool) {
    LIVE.store(on, Ordering::Relaxed);
}

/// What was first answered for the live prompts, by bit: the following
/// movie, a marker and the plain movie, each in each style.
static LIVE_LOGGED: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

fn log_live_once(what: &'static str, code: u8) {
    let bit = 1u16 << (u16::from(code) + 3 * match what {
        "following" => 0,
        "marker" => 1,
        _ => 2,
    });
    if LIVE_LOGGED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        let prompts = style_name(style_of(code));
        match what {
            "following" => tracing::info!(prompts, "prompts: a screen loads the icon movie that follows the pads"),
            "marker" => tracing::info!(prompts, "prompts: a screen asks which pictures to show"),
            _ => tracing::info!(prompts, "prompts: a screen loads pictures to show in place of its own"),
        }
    }
}

fn style_of(code: u8) -> Option<Style> {
    match code {
        TITLES_OWN => None,
        PLAYSTATION => Some(Style::PlayStation),
        _ => Some(Style::KeyCaps),
    }
}

/// `original` as it is drawn in the style numbered `code`: itself for the
/// title's own, else its redrawn copy; `None` when it cannot be drawn so.
fn drawn_in(original: &'static [u8], code: u8) -> Option<&'static [u8]> {
    match style_of(code) {
        None => Some(original),
        Some(style) => redrawn(original, style).map(|(_, redrawn)| redrawn),
    }
}

/// The style the live prompts show now for `original`: the one loads are
/// answered in, or the title's own when `original` cannot be drawn in it.
fn effective_code(original: &'static [u8]) -> u8 {
    let code = STYLE.load(Ordering::Relaxed);
    if code != TITLES_OWN && drawn_in(original, code).is_none() { TITLES_OWN } else { code }
}

/// `original`'s live copies in the style numbered `code`: the following
/// movie and the plain one. Made once, outside the lock.
fn live_copies(original: &'static [u8], code: u8) -> (Option<&'static [u8]>, Option<&'static [u8]>) {
    let found = |kept: &Kept| {
        kept.live
            .iter()
            .find(|l| l.code == code && std::ptr::eq(l.original, original))
            .map(|l| (l.following, l.plain))
    };
    if let Some(copies) = found(&kept()) {
        return copies;
    }
    let drawn = drawn_in(original, code);
    let leak = |bytes: Vec<u8>| -> &'static [u8] { Box::leak(bytes.into_boxed_slice()) };
    let following = drawn.and_then(|drawn| live::following(drawn, code)).map(leak);
    let plain = drawn.and_then(live::plain).map(leak);
    let mut kept = kept();
    if let Some(copies) = found(&kept) {
        return copies;
    }
    kept.live.push(Live { original, code, following, plain });
    (following, plain)
}

/// The marker for the style numbered `code`, made from the kept
/// `original` (a marker copies its movie's header, so each original has
/// its own).
fn marker(original: &'static [u8], code: u8) -> Option<&'static [u8]> {
    let made_before = |kept: &Kept| {
        kept.markers
            .iter()
            .find(|(of, made_code, _)| std::ptr::eq(*of, original) && *made_code == code)
            .map(|(_, _, made)| *made)
    };
    if let Some(found) = made_before(&kept()) {
        return Some(found);
    }
    let made = live::marker(original, code)?;
    let mut kept = kept();
    if let Some(found) = made_before(&kept) {
        return Some(found);
    }
    let made: &'static [u8] = Box::leak(made.into_boxed_slice());
    kept.markers.push((original, code, made));
    Some(made)
}

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the hook was not placed.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("the pointer does not lead to code of the image")]
    NotATitlePointer,
    #[error("the hook is already placed")]
    AlreadyPlaced,
    #[error(transparent)]
    Slot(#[from] SlotError),
}

/// Replaces the title's movie address pointer with [`movie_address`], which
/// answers with the icon movie redrawn in `style` (`None`: the title's own,
/// until [`set_style`] changes it). The pointer is read and checked, and
/// the title's functions kept, before it is written.
///
/// # Safety
///
/// `image` is the mapped and bound image of the build `offsets` belong to,
/// and no title thread runs yet.
pub unsafe fn install(
    image: &LoadedImage,
    offsets: HookOffsets,
    style: Option<Style>,
) -> Result<(), Refused> {
    let assign_string = image.code_address(offsets.string_assign.0)?;
    let slot = offsets.movie_address_builder.0;
    // SAFETY: no title thread runs, per the caller.
    let build_address = unsafe { image.read_pointer(slot) }?;
    let builder_offset = build_address
        .checked_sub(image.base())
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or(Refused::NotATitlePointer)?;
    if image.code_address(builder_offset).is_err() {
        return Err(Refused::NotATitlePointer);
    }
    // SAFETY: both addresses are code of the build the offsets belong to,
    // checked to lie in its code sections, and the types are those
    // functions' arguments.
    let title = unsafe {
        Title {
            build_address: std::mem::transmute::<usize, BuildAddress>(build_address),
            assign_string: std::mem::transmute::<usize, AssignString>(assign_string),
        }
    };
    TITLE.set(title).map_err(|_| Refused::AlreadyPlaced)?;
    STYLE.store(style_code(style), Ordering::Relaxed);
    let hook: BuildAddress = movie_address;
    // SAFETY: no title thread runs, per the caller.
    unsafe { image.write_pointer(slot, hook as usize) }?;
    Ok(())
}

/// A movie in memory, as the title's address text names it:
/// `memory:$<address, hex>,<length>,<number>:<tag>`.
#[derive(Debug, PartialEq, Eq)]
struct InMemory<'a> {
    address: usize,
    len: usize,
    tag: &'a str,
}

impl<'a> InMemory<'a> {
    /// `None` when the text names no movie, or one shorter than a movie's
    /// header or larger than this module copies.
    fn parse(text: &'a str) -> Option<Self> {
        Self::parse_up_to(text, LARGEST_MOVIE_BYTES)
    }

    /// As [`InMemory::parse`], with movies up to `largest` bytes.
    fn parse_up_to(text: &'a str, largest: usize) -> Option<Self> {
        let (fields, tag) = text.strip_prefix("memory:$")?.split_once(':')?;
        let mut fields = fields.split(',');
        let address = usize::from_str_radix(fields.next()?, 16).ok()?;
        let len: usize = fields.next()?.parse().ok()?;
        (address != 0 && (gfx::HEADER_BYTES..=largest).contains(&len)).then_some(Self {
            address,
            len,
            tag,
        })
    }
}

/// The address text for one of our movies, tagged with the name the movie
/// was asked for by. With the store's own tag in the text instead, the
/// title's screen stayed black (Series 1.0.2.1, measured).
fn address_text(movie: &[u8], name: &str) -> Option<CString> {
    CString::new(format!(
        "memory:${:016X},{},0:darner:{name}",
        movie.as_ptr().addr(),
        movie.len()
    ))
    .ok()
}

/// The text of a UI runtime string, read into a buffer of our own.
struct UiText {
    bytes: [u8; TEXT_BUFFER_BYTES],
    len: usize,
}

impl UiText {
    fn as_str(&self) -> &str {
        self.bytes
            .get(..self.len)
            .and_then(|text| std::str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The text of `string`. `None` when it is empty, does not fit the
    /// buffer with its NUL, or is not UTF-8.
    ///
    /// # Safety
    ///
    /// `string` is a live UI runtime string that no other thread changes.
    unsafe fn read(string: UiString) -> Option<Self> {
        let block = string.0 & !STRING_FLAG_MASK;
        if block == 0 {
            return None;
        }
        let from = block.checked_add(STRING_TEXT_OFFSET_BYTES)? as *const u8;
        let mut text = Self {
            bytes: [0; TEXT_BUFFER_BYTES],
            len: 0,
        };
        for at in 0..TEXT_BUFFER_BYTES {
            // SAFETY: the text ends in a NUL, and the read stops at it.
            let byte = unsafe { from.add(at).read() };
            if byte == 0 {
                text.len = at;
                let valid = std::str::from_utf8(text.bytes.get(..at)?).is_ok();
                return (valid && at > 0).then_some(text);
            }
            *text.bytes.get_mut(at)? = byte;
        }
        None
    }
}

/// A copy of the movie at `memory`; `None` when its header does not name
/// an uncompressed movie of that length.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn copy_of(memory: &InMemory) -> Option<Box<[u8]>> {
    let from = memory.address as *const u8;
    // SAFETY: the first bytes of the ones the title names; `InMemory`
    // names at least a header's worth.
    let header = unsafe { from.cast::<[u8; gfx::HEADER_BYTES]>().read_unaligned() };
    if !gfx::names_movie(&header, memory.len) {
        return None;
    }
    let mut copy = Vec::with_capacity(memory.len);
    // SAFETY: the title names these bytes, and the copy has room for them;
    // they are copied, since the store reuses its buffer.
    unsafe {
        from.copy_to_nonoverlapping(copy.as_mut_ptr(), memory.len);
        copy.set_len(memory.len);
    }
    Some(copy.into_boxed_slice())
}

/// `original` and its copy redrawn in `style`, both kept for the rest of
/// the run and drawn once for each distinct original and style. `None`
/// when it is not the icon movie or cannot be drawn; an icon movie that
/// cannot be drawn in a style is remembered, and not tried again in it.
fn redrawn(original: &[u8], style: Style) -> Option<(&'static [u8], &'static [u8])> {
    let drawn_before = |kept: &Kept| {
        kept.drawn
            .iter()
            .find(|drawn| drawn.style == style && drawn.original == original)
            .map(|drawn| (drawn.original, drawn.redrawn))
    };
    {
        let kept = kept();
        if let Some(found) = drawn_before(&kept) {
            return Some(found);
        }
        if kept.refused.iter().any(|(refused, refused_style)| *refused_style == style && **refused == *original) {
            return None;
        }
        let mut originals: Vec<&[u8]> = Vec::new();
        for drawn in &kept.drawn {
            if !originals.contains(&drawn.original) {
                originals.push(drawn.original);
            }
        }
        if !originals.contains(&original) && originals.len() >= MOST_DRAWN {
            drop(kept);
            warn_once(Warning::TooManyMovies);
            return None;
        }
    }
    let fonts = OnceCell::new();
    let glyph = |character| fonts.get_or_init(Fonts::open).glyph(character);
    let warning = match style.redraw(original, &glyph) {
        Ok(drawn) => {
            let drawn = drawn.into_boxed_slice();
            let mut kept = kept();
            if let Some(found) = drawn_before(&kept) {
                return Some(found);
            }
            // One kept original for every style it is drawn in.
            let kept_original = match kept.drawn.iter().find(|d| d.original == original) {
                Some(d) => d.original,
                None => Box::leak(Box::<[u8]>::from(original)),
            };
            let redrawn: &'static [u8] = Box::leak(drawn);
            kept.drawn.push(Drawn {
                original: kept_original,
                style,
                redrawn,
            });
            drop(kept);
            match style {
                Style::KeyCaps => tracing::info!(
                    bytes = redrawn.len(),
                    "prompts: key caps drawn into the icon movie"
                ),
                Style::PlayStation => tracing::info!(
                    bytes = redrawn.len(),
                    "prompts: PlayStation symbols drawn into the icon movie"
                ),
            }
            return Some((kept_original, redrawn));
        }
        Err(Refusal::NotIconMovie) => return None,
        Err(Refusal::Unreadable) => Warning::Unreadable,
        Err(Refusal::NothingDrawn) => Warning::NothingDrawn,
    };
    let mut kept = kept();
    if kept.refused.len() < MOST_DRAWN * 2
        && !kept.refused.iter().any(|(refused, refused_style)| *refused_style == style && **refused == *original)
    {
        kept.refused.push((original.into(), style));
    }
    drop(kept);
    warn_once(warning);
    None
}

/// Keeps a copy of the movie at `memory` when it is the icon movie, redrawn
/// in the style loads are answered in now (key caps while that is the
/// title's own, so a later change has it ready), and forgets what the
/// store kept under its tag before.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn keep(memory: &InMemory) {
    // SAFETY: forwarded from the caller.
    let copy = unsafe { copy_of(memory) };
    let style = current_style().unwrap_or(Style::KeyCaps);
    let found = copy.as_deref().and_then(|copy| {
        redrawn(copy, style).or_else(|| (style != Style::KeyCaps).then(|| redrawn(copy, Style::KeyCaps)).flatten())
    });
    if LIVE.load(Ordering::Relaxed)
        && let Some((original, _)) = found
    {
        live_copies(original, effective_code(original));
    }
    let mut kept = kept();
    kept.stored.retain(|stored| stored.tag != memory.tag);
    let Some((original, _)) = found else {
        return;
    };
    if kept.stored.len() >= MOST_STORED {
        kept.stored.remove(0);
    }
    kept.stored.push(Stored {
        tag: memory.tag.to_owned(),
        address: memory.address,
        len: memory.len,
        original,
    });
}

/// The copy of the movie the store keeps at `memory`, in the style loads
/// are answered in now; `None` while that is the title's own.
fn served(memory: &InMemory) -> Option<&'static [u8]> {
    let style = current_style()?;
    let original = kept()
        .stored
        .iter()
        .find(|stored| {
            stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len
        })
        .map(|stored| stored.original)?;
    redrawn(original, style).map(|(_, redrawn)| redrawn)
}

/// Loads of the icon movie logged so far ([`MOST_LOADS_LOGGED`] at most).
static LOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const MOST_LOADS_LOGGED: usize = 300;

/// Logs a movie loading the icon movie, in whatever style, so a run shows
/// which loads come after a style change (the title's own pictures are
/// answered with nothing of ours, and would leave no trace).
fn note_load(memory: &InMemory) {
    let icon = kept().stored.iter().any(|stored| {
        stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len
    });
    if !icon {
        return;
    }
    let load = LOADS.fetch_add(1, Ordering::Relaxed) + 1;
    if load <= MOST_LOADS_LOGGED {
        tracing::info!(load, prompts = style_name(current_style()), "prompts: a movie loads the icon movie");
    }
}

/// The copy that follows the pads of the movie the store keeps at
/// `memory`, in the style the live prompts show now; `None` while they are
/// off, or when it cannot be made.
fn live_served(memory: &InMemory) -> Option<&'static [u8]> {
    if !LIVE.load(Ordering::Relaxed) {
        return None;
    }
    let original = kept()
        .stored
        .iter()
        .find(|stored| stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len)
        .map(|stored| stored.original)?;
    let code = effective_code(original);
    let following = live_copies(original, code).0?;
    log_live_once("following", code);
    Some(following)
}

/// Answers a load of the marker or the plain movie by name ([`live`]) with
/// ours; `false` when `name` is neither.
fn serve_named(title: &Title, out: *mut UiString, name: &str) -> bool {
    let (is_marker, is_plain) = (name.ends_with(live::MARKER_NAME), name.ends_with(live::PLAIN_NAME));
    if !is_marker && !is_plain {
        return false;
    }
    let Some(original) = kept().stored.last().map(|stored| stored.original) else {
        return true;
    };
    let code = effective_code(original);
    let movie = if is_marker { marker(original, code) } else { live_copies(original, code).1 };
    let Some(text) = movie.and_then(|movie| address_text(movie, name)) else {
        return true;
    };
    // SAFETY: the title's own string assignment on the answer string, the
    // way the title's function has just assigned it; the text is copied.
    unsafe { (title.assign_string)(out, text.as_ptr()) };
    log_live_once(if is_marker { "marker" } else { "plain" }, code);
    true
}

/// Answers a movie that loads the icon movie by name with our copy.
fn serve(title: &Title, out: *mut UiString, name: UiString, memory: &InMemory) {
    note_load(memory);
    let Some(movie) = live_served(memory).or_else(|| served(memory)) else {
        return;
    };
    // SAFETY: the name in the caller's record, owned by the caller.
    let Some(text) =
        unsafe { UiText::read(name) }.and_then(|name| address_text(movie, name.as_str()))
    else {
        return;
    };
    // SAFETY: the title's own string assignment on the answer string, the
    // way the title's function has just assigned it; the text is copied.
    unsafe { (title.assign_string)(out, text.as_ptr()) };
    let style = current_style();
    let bit = 1 << style_code(style);
    if SERVED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::info!(prompts = style_name(style), "prompts: the title loads the icon movie");
    }
}

/// The file a dumped movie is written to: its number and its name, with
/// anything but letters, digits, `.`, `-` and `_` as `_`, at most 96 long.
fn dump_file_name(number: usize, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .take(96)
        .collect();
    format!("{number:04}_{safe}.gfx")
}

/// `LARP_MOVIE_DUMP=<folder>`: every movie is copied there, whatever the
/// prompts. Set before [`install`] or [`install_dump_only`].
pub fn dump_movies_to(folder: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&folder);
    let _ = DUMP.set(folder);
}

/// Notes a request in the dump's index and, for a movie handed over, copies
/// it; nothing when no dump was asked for.
///
/// # Safety
///
/// `answer` names bytes the title holds readable for this call when the
/// request hands a movie over.
unsafe fn dump(request: Request, name: UiString, answer: &str) {
    use std::io::Write;
    let Some(folder) = DUMP.get() else { return };
    // SAFETY: the name in the caller's record, owned by the caller.
    let name = unsafe { UiText::read(name) };
    let name = name.as_ref().map_or("", UiText::as_str);
    let mut line = format!("{request:?} name={name} answer={answer}");
    if request == Request::HandedOver
        && let Some(memory) = InMemory::parse_up_to(answer, LARGEST_DUMPED_BYTES)
    {
        let number = DUMPED.fetch_add(1, Ordering::Relaxed);
        let file = dump_file_name(number, if name.is_empty() { memory.tag } else { name });
        // SAFETY: forwarded from the caller; copied at once, since the
        // store reuses its buffer.
        let bytes = unsafe { std::slice::from_raw_parts(memory.address as *const u8, memory.len) }.to_vec();
        let written = std::fs::write(folder.join(&file), &bytes);
        line += &format!(" file={file} bytes={} written={}", bytes.len(), written.is_ok());
    }
    if let Ok(mut index) = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("index.txt")) {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let _ = writeln!(index, "{unix} {line}");
    }
}

/// [`install`] for the dump alone: the icon movie stays as it is.
///
/// # Safety
///
/// As [`install`].
pub unsafe fn install_dump_only(image: &LoadedImage, offsets: HookOffsets) -> Result<(), Refused> {
    let assign_string = image.code_address(offsets.string_assign.0)?;
    let slot = offsets.movie_address_builder.0;
    // SAFETY: no title thread runs, per the caller.
    let build_address = unsafe { image.read_pointer(slot) }?;
    let builder_offset = build_address
        .checked_sub(image.base())
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or(Refused::NotATitlePointer)?;
    if image.code_address(builder_offset).is_err() {
        return Err(Refused::NotATitlePointer);
    }
    // SAFETY: as in `install`.
    let title = unsafe {
        Title {
            build_address: std::mem::transmute::<usize, BuildAddress>(build_address),
            assign_string: std::mem::transmute::<usize, AssignString>(assign_string),
        }
    };
    TITLE.set(title).map_err(|_| Refused::AlreadyPlaced)?;
    DUMP_ONLY.store(true, Ordering::Relaxed);
    let hook: BuildAddress = movie_address;
    // SAFETY: no title thread runs, per the caller.
    unsafe { image.write_pointer(slot, hook as usize) }?;
    Ok(())
}

/// The title's movie address function, with the icon movie's address
/// replaced by our copy's.
///
/// The UI runtime calls it from any thread that loads a movie. It takes the
/// [`KEPT`] lock to look up or change an entry, and redraws a movie the
/// store hands over outside it.
extern "system" fn movie_address(this: *mut c_void, out: *mut UiString, location: *const Location) {
    let Some(title) = TITLE.get() else {
        return;
    };
    // SAFETY: the title's own function with the title's own arguments.
    unsafe { (title.build_address)(this, out, location) };
    if out.is_null() || location.is_null() {
        return;
    }
    // SAFETY: the caller's record and its answer string, which the caller
    // owns for this call.
    let (Location { kind, name }, answer) =
        unsafe { (location.read_unaligned(), out.read_unaligned()) };
    let Ok(request) = Request::try_from(kind) else {
        return;
    };
    // SAFETY: the answer the title has just assigned, owned by the caller.
    let Some(answer) = (unsafe { UiText::read(answer) }) else {
        return;
    };
    // SAFETY: the store has just read a handed-over movie into the bytes
    // the answer names.
    unsafe { dump(request, name, answer.as_str()) };
    if DUMP_ONLY.load(Ordering::Relaxed) {
        return;
    }
    if request == Request::LoadedByAMovie
        && LIVE.load(Ordering::Relaxed)
        // SAFETY: the name in the caller's record, owned by the caller.
        && let Some(name) = unsafe { UiText::read(name) }
        && serve_named(title, out, name.as_str())
    {
        return;
    }
    let Some(memory) = InMemory::parse(answer.as_str()) else {
        return;
    };
    match request {
        // SAFETY: the store has just read the movie into the bytes it names.
        Request::HandedOver => unsafe { keep(&memory) },
        Request::LoadedByAMovie => serve(title, out, name, &memory),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Mutex;

    use larp_formats::gfx;

    use super::super::fixtures::{icon_movie, known_icons, scripted_icon_movie};
    use super::{
        InMemory, LARGEST_MOVIE_BYTES, Location, Request, Style, TEXT_BUFFER_BYTES, TITLE, Title,
        UiString, UiText, address_text, live, movie_address, set_style,
    };

    /// A UI runtime string block: twelve bytes of header, then the text and
    /// its NUL, in words so that it is aligned like the title's.
    fn block(text: &[u8]) -> Vec<u64> {
        let mut bytes = vec![0u8; 12];
        bytes.extend(text);
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let (words, _) = bytes.as_chunks::<8>();
        words.iter().map(|word| u64::from_le_bytes(*word)).collect()
    }

    fn string(block: &[u64]) -> UiString {
        UiString(block.as_ptr().addr())
    }

    #[test]
    fn an_address_in_memory_gives_its_address_length_and_tag() {
        assert_eq!(
            InMemory::parse("memory:$00000000DEADBEEF,300,0:tag-one"),
            Some(InMemory {
                address: 0xDEAD_BEEF,
                len: 300,
                tag: "tag-one",
            })
        );
    }

    #[test]
    fn other_addresses_are_not_in_memory() {
        for text in [
            "disk:/our/movie",
            "memory:$0000000000000000,10,0:tag",
            "memory:$00000000DEADBEEF,0,0:tag",
            "memory:$00000000DEADBEEF,7,0:tag",
            "memory:$00000000DEADBEEF,ten,0:tag",
            "memory:$00000000DEADBEEF,10,0",
            "memory:$XYZ,10,0:tag",
        ] {
            assert_eq!(InMemory::parse(text), None, "{text}");
        }
        let too_large = format!("memory:$00000000DEADBEEF,{},0:tag", LARGEST_MOVIE_BYTES + 1);
        assert_eq!(InMemory::parse(&too_large), None);
        assert!(InMemory::parse("memory:$00000000DEADBEEF,8,0:tag").is_some());
    }

    #[test]
    fn our_address_text_parses_back_to_our_movie() {
        let movie = [1u8; 9];

        let text = address_text(&movie, "our.movie").unwrap();

        assert_eq!(
            InMemory::parse(text.to_str().unwrap()),
            Some(InMemory {
                address: movie.as_ptr().addr(),
                len: 9,
                tag: "darner:our.movie",
            })
        );
    }

    #[test]
    fn a_string_gives_its_text_whatever_its_flag_bits() {
        let block = block(b"memory:$1,2,0:tag");

        // SAFETY: the block is ours and ends in a NUL.
        let read = unsafe { UiText::read(UiString(block.as_ptr().addr() | 2)) };

        assert_eq!(read.as_ref().map(UiText::as_str), Some("memory:$1,2,0:tag"));
    }

    #[test]
    fn a_null_an_empty_an_overlong_or_a_wrapping_string_gives_nothing() {
        let empty = block(b"");
        let longest = block(&[b'a'; TEXT_BUFFER_BYTES - 1]);
        let overlong = block(&[b'a'; TEXT_BUFFER_BYTES]);

        // SAFETY: a null string and one whose text would start past the end
        // of the address space are not read; the blocks are ours, end in a
        // NUL and are read no further than it.
        let read = unsafe {
            [
                UiText::read(UiString(1)).is_some(),
                UiText::read(UiString(usize::MAX)).is_some(),
                UiText::read(string(&empty)).is_some(),
                UiText::read(string(&longest)).is_some(),
                UiText::read(string(&overlong)).is_some(),
            ]
        };

        assert_eq!(read, [false, false, false, true, false]);
    }

    #[test]
    fn a_dumped_movie_is_named_by_its_number_and_a_safe_form_of_its_name() {
        assert_eq!(super::dump_file_name(7, "ui/pause_menu.gfx"), "0007_ui_pause_menu.gfx.gfx");
        assert_eq!(super::dump_file_name(12, ""), "0012_.gfx");
        assert_eq!(super::dump_file_name(1, &"x".repeat(200)).len(), 5 + 96 + 4);
    }

    #[test]
    fn a_movie_larger_than_the_icon_movies_limit_is_named_for_dumping() {
        let text = format!("memory:$1000,{},3:store", LARGEST_MOVIE_BYTES + 1);
        assert_eq!(InMemory::parse(&text), None);
        assert_eq!(
            InMemory::parse_up_to(&text, super::LARGEST_DUMPED_BYTES),
            Some(InMemory { address: 0x1000, len: LARGEST_MOVIE_BYTES + 1, tag: "store" })
        );
    }

    #[test]
    fn only_two_kinds_of_request_are_acted_on() {
        assert_eq!(Request::try_from(0), Ok(Request::HandedOver));
        assert_eq!(Request::try_from(3), Ok(Request::LoadedByAMovie));
        for kind in [1, 2, 4, u32::MAX] {
            assert_eq!(Request::try_from(kind), Err(kind));
        }
    }

    /// A stand-in for the title's function: the answer is the string its
    /// first argument names.
    unsafe extern "system" fn build_address(
        this: *mut c_void,
        out: *mut UiString,
        _: *const Location,
    ) {
        // SAFETY: the test passes a live answer slot.
        unsafe { out.write(UiString(this.addr())) };
    }

    static ASSIGNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// A stand-in for the title's string assignment: it records the text.
    unsafe extern "system" fn assign_string(_: *mut UiString, text: *const c_char) {
        // SAFETY: the hook passes NUL-terminated text.
        let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned();
        ASSIGNED.lock().unwrap().push(text);
    }

    /// Asks the hook as the UI runtime would: `kind` of request, the name
    /// `name` names, and the store's answer `answer` names. Returns the
    /// texts the hook assigned.
    fn ask(kind: u32, name: &[u64], answer: &[u64]) -> Vec<String> {
        let location = Location {
            kind,
            name: string(name),
        };
        let mut out = UiString(0);
        movie_address(
            answer.as_ptr().cast_mut().cast(),
            &raw mut out,
            &raw const location,
        );
        assert_eq!(out.0, answer.as_ptr().addr());
        std::mem::take(&mut *ASSIGNED.lock().unwrap())
    }

    fn in_memory(movie: &[u8], tag: &str) -> Vec<u64> {
        block(
            format!(
                "memory:${:016X},{},0:{tag}",
                movie.as_ptr().addr(),
                movie.len()
            )
            .as_bytes(),
        )
    }

    #[test]
    fn a_movie_loaded_by_name_is_answered_with_the_redrawn_copy_of_what_the_store_holds() {
        assert!(
            TITLE
                .set(Title {
                    build_address,
                    assign_string,
                })
                .is_ok()
        );
        let name = block(b"our.movie");
        let icons = icon_movie(&known_icons());
        let again = icons.clone();
        let other = [&b"GFX\x0b"[..], &13u32.to_le_bytes(), &[0; 5]].concat();
        let (one, two) = (in_memory(&icons, "tag-one"), in_memory(&again, "tag-two"));

        // Nothing is kept yet: the title's answer stands.
        assert_eq!(ask(3, &name, &one), [""; 0]);

        assert_eq!(ask(0, &name, &one), [""; 0]);
        let served = ask(3, &name, &one);
        assert_eq!(served.len(), 1);
        let ours = InMemory::parse(&served[0]).unwrap();
        assert_eq!(ours.tag, "darner:our.movie");
        assert_ne!(ours.address, icons.as_ptr().addr());
        // Only a movie loaded by a movie is answered with the copy.
        assert_eq!(ask(2, &name, &one), [""; 0]);

        // The same movie under another tag shares the copy.
        assert_eq!(ask(0, &name, &two), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The tag at another address is not the movie the copy was made of.
        let moved = in_memory(&again, "tag-one");
        assert_eq!(ask(3, &name, &moved), [""; 0]);

        // Another movie handed over under the tag ends the copy's use there.
        let replaced = in_memory(&other, "tag-one");
        assert_eq!(ask(0, &name, &replaced), [""; 0]);
        assert_eq!(ask(3, &name, &one), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // A pad connected: the title's own pictures, its answer stands.
        assert!(set_style(None));
        assert_eq!(ask(3, &name, &two), [""; 0]);
        // A PlayStation pad: this stand-in movie has no button letters to
        // draw its symbols on (`playstation`'s own tests draw them), so the
        // title's answer stands rather than a wrong copy.
        assert!(set_style(Some(Style::PlayStation)));
        assert_eq!(ask(3, &name, &two), [""; 0]);
        // The pad gone: the key caps copy again, not drawn anew.
        assert!(set_style(Some(Style::KeyCaps)));
        assert_eq!(ask(3, &name, &two), served);
        assert!(!set_style(Some(Style::KeyCaps)));

        // Live prompts: an icon movie laid out as the title's is answered
        // with the copy that follows the pads, and the marker and the plain
        // movie by their names with ours.
        super::follow_live(true);
        let scripted = scripted_icon_movie();
        let three = in_memory(&scripted, "tag-three");
        assert_eq!(ask(0, &name, &three), [""; 0]);
        let following = ask(3, &name, &three);
        assert_eq!(following.len(), 1);
        let following = InMemory::parse(&following[0]).unwrap();
        // SAFETY: the hook's copies are kept for the rest of the run.
        let following = unsafe { std::slice::from_raw_parts(following.address as *const u8, following.len) };
        assert!(following.windows(live::MARKER_NAME.len()).any(|w| w == live::MARKER_NAME.as_bytes()));

        let nowhere = block(b"disk:/nothing");
        let marker_name = block(live::MARKER_NAME.as_bytes());
        let plain_name = block(live::PLAIN_NAME.as_bytes());
        let style_now = |expected: usize| {
            let marked = ask(3, &marker_name, &nowhere);
            assert_eq!(marked.len(), 1);
            assert_eq!(InMemory::parse(&marked[0]).unwrap().len, live::marker(&scripted, 0).unwrap().len() + expected);
        };
        style_now(1);
        let plain = ask(3, &plain_name, &nowhere);
        assert_eq!(plain.len(), 1);
        let plain = InMemory::parse(&plain[0]).unwrap();
        // SAFETY: as above.
        let plain = unsafe { std::slice::from_raw_parts(plain.address as *const u8, plain.len) };
        let classes = gfx::Movie::parse(plain).unwrap().classes().unwrap();
        assert!(classes.iter().all(|(_, name)| name.starts_with(b"larp_plain.")));
        // The pad connected: the marker says the title's own.
        assert!(set_style(None));
        style_now(0);
        // Other names are left to the title.
        assert_eq!(ask(3, &block(b"another.gfx"), &nowhere), [""; 0]);
        super::follow_live(false);
        assert_eq!(ask(3, &marker_name, &nowhere), [""; 0]);
    }
}
