//! `LARP_HUD_MESSAGES=1`: what the title asks of its HUD manager, for
//! finding the code behind a menu (build 1.0.2.1, RVAs from the preferred
//! base `0x140000000`).
//!
//! Hooks the manager's post (`0x141b15010`, reached through `0x14583f040`
//! and the like with the manager in `rcx` and a message in `rdx`). A message
//! starts with its kind's vtable and a 32-bit field at `+8` (a menu's name
//! hash where one was seen: `settings_menu` from `0x14239f810`). Each new
//! combination of caller, kind and that field is logged once, with the
//! message's first 32 bytes, so a menu action shows as the first line it
//! brings. Nothing is hooked unless the prologue matches that build's bytes.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

const PREFERRED: usize = 0x1_4000_0000;
const POST: usize = 0x01b1_5010;
const POST_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];
/// Distinct messages logged at most (a runaway kind stops filling the log).
const MOST: usize = 20_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
static SEEN: Mutex<Option<HashSet<Key>>> = Mutex::new(None);

/// A message as told apart: caller, kind and the field at `+8` (caller and
/// kind as offsets from the image when they lie in it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    caller: u64,
    kind: u64,
    field: u32,
}

fn rel(address: u64, base: u64) -> u64 {
    address
        .checked_sub(base)
        .filter(|&r| r < 0x1_0000_0000)
        .unwrap_or(address)
}

/// Whether `key` is new, keeping it if so (at most [`MOST`]).
fn first_time(seen: &mut HashSet<Key>, key: Key) -> bool {
    seen.len() < MOST && seen.insert(key)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .chunks(8)
        .map(|c| c.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

unsafe extern "C" fn posted(regs: *mut Regs) {
    let base = BASE.load(Ordering::Relaxed) as u64;
    // SAFETY: the thunk's saved registers, for this call.
    let r = unsafe { *regs };
    if base == 0 || r.rdx < 0x10000 {
        return;
    }
    // SAFETY: the title passes a live message of at least 12 bytes; the 32
    // read lie in its stack frame or heap block, which stay readable.
    let bytes: [u8; 32] = unsafe { (r.rdx as *const [u8; 32]).read_unaligned() };
    let kind = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let field = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let key = Key {
        caller: rel(r.ret, base),
        kind: rel(kind, base),
        field,
    };
    let new = {
        let mut seen = SEEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        first_time(seen.get_or_insert_with(HashSet::new), key)
    };
    if new {
        tracing::info!(
            caller = format_args!("{:#x}", PREFERRED as u64 + key.caller),
            kind = format_args!("{:#x}", PREFERRED as u64 + key.kind),
            field = format_args!("{:#010x}", key.field),
            bytes = hex(&bytes),
            "hud message"
        );
    }
}

/// Places the hook when `LARP_HUD_MESSAGES=1` and the prologue matches.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if std::env::var("LARP_HUD_MESSAGES").as_deref() != Ok("1") {
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    match unsafe { callhook::hook_entry(base + POST, &POST_PROLOGUE, posted) } {
        Ok(()) => tracing::info!(
            at = format_args!("{:#x}", PREFERRED + POST),
            "hud messages: logged (LARP_HUD_MESSAGES=1)"
        ),
        Err(e) => {
            BASE.store(0, Ordering::Relaxed);
            tracing::warn!(error = %e, "hud messages: not logged");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_caller_kind_and_field_is_new_once() {
        let mut seen = HashSet::new();
        let a = Key {
            caller: 0x239f837,
            kind: 0x62f35c0,
            field: 0x72417e17,
        };
        assert!(first_time(&mut seen, a));
        assert!(!first_time(&mut seen, a));
        assert!(first_time(
            &mut seen,
            Key {
                field: 0x01c46ad2,
                ..a
            }
        ));
        assert!(first_time(&mut seen, Key { caller: 1, ..a }));
    }

    #[test]
    fn addresses_in_the_image_are_offsets_others_stay() {
        assert_eq!(rel(0x7ff6_0123_4567, 0x7ff6_0000_0000), 0x0123_4567);
        assert_eq!(rel(0x2000, 0x7ff6_0000_0000), 0x2000);
        assert_eq!(rel(0x7ff7_0000_0010, 0x7ff6_0000_0000), 0x7ff7_0000_0010);
    }

    #[test]
    fn bytes_are_written_in_groups_of_eight() {
        assert_eq!(
            hex(&[0xc0, 0x35, 0x2f, 0x46, 1, 0, 0, 0, 0x17, 0x7e]),
            "c0352f4601000000 177e"
        );
    }
}
