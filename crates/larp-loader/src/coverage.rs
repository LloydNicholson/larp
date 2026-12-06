//! Which of the title's functions run, and when each first did
//! (`LARP_COVERAGE=<file>`): a tool to find the code behind something seen
//! on screen (a menu, a button) by when it first runs.
//!
//! Every function of the image's function table gets a one-time `int3` on
//! its first byte before the title starts. The first call of a function
//! traps; the vectored handler notes the time, puts the byte back and runs
//! the function as it was, so each function costs one exception in the
//! whole run. A thread of ours appends what was hit to the file every 100
//! ms, and the state the caller's probe reports (pause flags, say) each
//! time it changes, so a hit can be matched with what was on screen:
//!
//! ```text
//! start <unix ms>
//! state <ms> <probe's text>
//! hit <ms> <rva, hex>
//! ```
//!
//! `ms` counts from the install. Functions whose first byte is already an
//! `int3` are left alone.

use std::ops::Range;

/// Begins of the function table's entries (`RUNTIME_FUNCTION`s, 12 bytes:
/// begin, end, unwind) that lie in `code`, sorted, once each.
pub fn starts_from_table(table: &[u8], code: &[Range<u32>]) -> Vec<u32> {
    let mut starts: Vec<u32> = table
        .chunks_exact(12)
        .filter_map(|e| {
            let begin = u32::from_le_bytes(e[0..4].try_into().unwrap());
            let end = u32::from_le_bytes(e[4..8].try_into().unwrap());
            (begin < end && code.iter().any(|c| c.contains(&begin))).then_some(begin)
        })
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The index in `starts` of the trap at `at` (an offset in the image): the
/// trap's own address, or the one before it (a system that reports the
/// address after the `int3`).
pub fn trap_index(starts: &[u32], at: u64) -> Option<usize> {
    [at, at.wrapping_sub(1)]
        .into_iter()
        .filter_map(|a| u32::try_from(a).ok())
        .find_map(|a| starts.binary_search(&a).ok())
}

/// The lines for hits not yet written, oldest first; marks them written.
/// `hits[i]` is 0 while function `i` has not run, else 1 + its first ms.
pub fn new_hit_lines(starts: &[u32], hits: &[u32], written: &mut [bool]) -> Vec<String> {
    let mut new: Vec<(u32, u32)> = Vec::new();
    for (i, &h) in hits.iter().enumerate() {
        if h != 0 && !written[i] {
            written[i] = true;
            new.push((h - 1, starts[i]));
        }
    }
    new.sort_unstable();
    new.into_iter()
        .map(|(ms, rva)| format!("hit {ms} {rva:x}"))
        .collect()
}

#[cfg(windows)]
pub use on_windows::{install, install_on_image};

#[cfg(windows)]
mod on_windows {
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{EXCEPTION_BREAKPOINT, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        EXCEPTION_POINTERS, FlushInstructionCache,
    };
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::{new_hit_lines, starts_from_table, trap_index};

    struct Traps {
        base: usize,
        starts: Vec<u32>,
        /// The first byte of each function, as it was.
        bytes: Vec<u8>,
        /// 0: not run (or not trapped); else 1 + ms of its first run.
        hits: Vec<AtomicU32>,
        start: Instant,
    }

    static TRAPS: OnceLock<Traps> = OnceLock::new();
    /// Traps hit since the install (one per function).
    pub static TRAPPED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn on_trap(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched and the
        // trapping thread's context.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            if record.ExceptionCode != EXCEPTION_BREAKPOINT as NTSTATUS {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let Some(t) = TRAPS.get() else {
                return EXCEPTION_CONTINUE_SEARCH;
            };
            let context = &mut *(*info).ContextRecord;
            let at = record.ExceptionAddress as u64;
            let Some(i) = at
                .checked_sub(t.base as u64)
                .and_then(|rva| trap_index(&t.starts, rva))
            else {
                return EXCEPTION_CONTINUE_SEARCH;
            };
            let address = t.base + t.starts[i] as usize;
            let ms = t.start.elapsed().as_millis().min(u32::MAX as u128 - 1) as u32;
            if t.hits[i]
                .compare_exchange(0, ms + 1, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                TRAPPED.fetch_add(1, Ordering::Relaxed);
            }
            // Another thread may have put it back already.
            let p = address as *mut u8;
            if p.read_volatile() == 0xCC {
                p.write_volatile(t.bytes[i]);
                FlushInstructionCache(GetCurrentProcess(), p.cast(), 1);
            }
            context.Rip = address as u64;
            EXCEPTION_CONTINUE_EXECUTION
        }
    }

    /// Traps `starts` (offsets from `base`, sorted) and writes what runs to
    /// `out`, with `probe`'s text whenever it changes. Once per process.
    ///
    /// # Safety
    /// `base + start` is the first byte of a function for each start, in
    /// memory that may be made writable, and none of them runs yet.
    pub unsafe fn install(
        base: usize,
        starts: Vec<u32>,
        out: PathBuf,
        probe: fn() -> String,
    ) -> Result<usize, String> {
        if TRAPS.get().is_some() {
            return Err("already installed".into());
        }
        let (Some(&first), Some(&last)) = (starts.first(), starts.last()) else {
            return Err("no functions".into());
        };
        let span = (last - first) as usize + 1;
        let mut old = 0;
        // SAFETY: the caller's word that this is the image's code.
        if unsafe {
            VirtualProtect(
                (base + first as usize) as *const _,
                span,
                PAGE_EXECUTE_READWRITE,
                &mut old,
            )
        } == 0
        {
            return Err(format!(
                "VirtualProtect failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: readable, as made above.
        let bytes: Vec<u8> = starts
            .iter()
            .map(|&s| unsafe { ((base + s as usize) as *const u8).read() })
            .collect();
        let hits = starts.iter().map(|_| AtomicU32::new(0)).collect();
        let traps = Traps {
            base,
            starts,
            bytes,
            hits,
            start: Instant::now(),
        };
        let mut file =
            std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let _ = writeln!(file, "start {unix}");
        if TRAPS.set(traps).is_err() {
            return Err("already installed".into());
        }
        let t = TRAPS.get().unwrap();
        // SAFETY: registered before any trap is armed.
        unsafe { AddVectoredExceptionHandler(1, Some(on_trap)) };
        let mut armed = 0;
        for (i, &s) in t.starts.iter().enumerate() {
            if t.bytes[i] != 0xCC {
                // SAFETY: writable, as made above; nothing runs it yet.
                unsafe { ((base + s as usize) as *mut u8).write_volatile(0xCC) };
                armed += 1;
            }
        }
        // SAFETY: the range just written.
        unsafe {
            FlushInstructionCache(
                GetCurrentProcess(),
                (base + first as usize) as *const _,
                span,
            )
        };
        std::thread::Builder::new()
            .name("larp: coverage".into())
            .spawn(move || {
                let mut written = vec![false; t.starts.len()];
                let mut state = String::new();
                loop {
                    let snapshot: Vec<u32> =
                        t.hits.iter().map(|h| h.load(Ordering::Relaxed)).collect();
                    let mut lines = new_hit_lines(&t.starts, &snapshot, &mut written);
                    let now = probe();
                    if now != state {
                        lines.push(format!("state {} {now}", t.start.elapsed().as_millis()));
                        state = now;
                    }
                    if !lines.is_empty() {
                        let _ = file.write_all((lines.join("\n") + "\n").as_bytes());
                        let _ = file.flush();
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(armed)
    }

    /// [`install`] on every function of the mapped PE32+ image at `base`
    /// that lies in an executable section.
    ///
    /// # Safety
    /// `base` is a mapped image none of whose code runs yet.
    pub unsafe fn install_on_image(
        base: usize,
        out: PathBuf,
        probe: fn() -> String,
    ) -> Result<usize, String> {
        // SAFETY: the headers of a mapped image, read where they say.
        let starts = unsafe {
            let u16_at = |at: usize| ((base + at) as *const u16).read_unaligned();
            let u32_at = |at: usize| ((base + at) as *const u32).read_unaligned();
            if u16_at(0) != 0x5A4D {
                return Err("not an image".into());
            }
            let pe = u32_at(0x3C) as usize;
            if u32_at(pe) != 0x4550 || u16_at(pe + 24) != 0x20B {
                return Err("not a PE32+ image".into());
            }
            let optional = pe + 24;
            let first = optional + u16_at(pe + 20) as usize;
            let code: Vec<_> = (0..u16_at(pe + 6) as usize)
                .map(|s| first + 40 * s)
                .filter(|&at| u32_at(at + 36) & 0x2000_0000 != 0)
                .map(|at| u32_at(at + 12)..u32_at(at + 12) + u32_at(at + 8))
                .collect();
            let (table, size) = (u32_at(optional + 112 + 24), u32_at(optional + 112 + 28));
            let table =
                std::slice::from_raw_parts((base + table as usize) as *const u8, size as usize);
            starts_from_table(table, &code)
        };
        // SAFETY: by contract.
        unsafe { install(base, starts, out, probe) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(begin: u32, end: u32) -> Vec<u8> {
        [begin, end, 0x99]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    #[test]
    fn starts_are_the_table_entries_in_code_sorted_once() {
        let table: Vec<u8> = [
            entry(0x3000, 0x3010),
            entry(0x1000, 0x1020),
            entry(0x1000, 0x1020),
            entry(0x9000, 0x9010),
            entry(0x2000, 0x2000),
        ]
        .concat();
        assert_eq!(
            starts_from_table(&table, &[0x1000..0x4000]),
            vec![0x1000, 0x3000]
        );
    }

    #[test]
    fn a_trap_is_found_at_its_address_or_the_one_after() {
        let starts = [0x1000, 0x2000];
        assert_eq!(trap_index(&starts, 0x2000), Some(1));
        assert_eq!(trap_index(&starts, 0x1001), Some(0));
        assert_eq!(trap_index(&starts, 0x1500), None);
        assert_eq!(trap_index(&starts, 0), None);
    }

    #[test]
    fn hits_are_written_once_oldest_first() {
        let starts = [0x10, 0x20, 0x30];
        let mut written = [false; 3];
        assert_eq!(
            new_hit_lines(&starts, &[0, 51, 6], &mut written),
            vec!["hit 5 30", "hit 50 20"]
        );
        assert_eq!(
            new_hit_lines(&starts, &[8, 51, 6], &mut written),
            vec!["hit 7 10"]
        );
        assert!(new_hit_lines(&starts, &[8, 51, 6], &mut written).is_empty());
    }

    /// The trap itself, under the system the tests run on: a function made
    /// in memory runs as it was, its first run is noted, and the second
    /// call does not trap.
    #[cfg(windows)]
    #[test]
    fn a_trapped_function_runs_as_it_was_and_is_noted_once() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        };
        // mov eax, 42 ; ret  /  mov eax, 7 ; ret
        let code = [0xB8, 42, 0, 0, 0, 0xC3, 0xB8, 7, 0, 0, 0, 0xC3];
        // SAFETY: a fresh page of our own.
        let page = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        } as usize;
        assert_ne!(page, 0);
        // SAFETY: the page just allocated.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
        let out =
            std::env::temp_dir().join(format!("larp-coverage-test-{}.txt", std::process::id()));
        // SAFETY: two functions of our own, not running.
        let armed = unsafe { install(page, vec![0, 6], out.clone(), || "menu".into()) }.unwrap();
        assert_eq!(armed, 2);
        // SAFETY: the page's code, now with its traps.
        assert_eq!(unsafe { (page as *const u8).read() }, 0xCC);
        let f: extern "C" fn() -> u32 = unsafe { std::mem::transmute(page) };
        assert_eq!(f(), 42);
        assert_eq!(f(), 42);
        assert_eq!(on_windows_trapped(), 1);
        std::thread::sleep(std::time::Duration::from_millis(400));
        let text = std::fs::read_to_string(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        assert!(text.starts_with("start "), "{text}");
        assert_eq!(
            text.lines().filter(|l| l.starts_with("hit ")).count(),
            1,
            "{text}"
        );
        assert!(
            text.lines()
                .any(|l| l.starts_with("hit ") && l.ends_with(" 0")),
            "{text}"
        );
        assert!(
            text.lines()
                .any(|l| l.starts_with("state ") && l.ends_with(" menu")),
            "{text}"
        );
        // The other function was never called: still trapped.
        assert_eq!(unsafe { ((page + 6) as *const u8).read() }, 0xCC);
    }

    #[cfg(windows)]
    fn on_windows_trapped() -> usize {
        on_windows::TRAPPED.load(std::sync::atomic::Ordering::Relaxed)
    }
}
