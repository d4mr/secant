//! Put a patch into memory: a Mach-O bundle that was linked at the address
//! it goes to, with nothing left to look up. Copying it is all there is to
//! it.
//!
//! `dlopen` would do too, but macOS scans every new code file the first
//! time it is loaded, which takes a third of a second for each edit.

use std::ops::Range;

/// How much address space patches get. Reserved, not used: a patch is a few
/// hundred kilobytes. Must stay inside the reach of `adrp` (4 GB).
const ROOM: usize = 1 << 29;
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
const PAGE: usize = 0x4000;

#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
mod system {
    use std::ffi::{c_char, c_int, c_ulong, c_void};
    #[repr(C)]
    pub struct DlInfo {
        pub file: *const c_char,
        pub base: *mut c_void,
        pub symbol: *const c_char,
        pub address: *mut c_void,
    }
    pub const NONE: c_int = 0;
    pub const READ: c_int = 1;
    pub const WRITE: c_int = 2;
    pub const EXEC: c_int = 4;
    pub const PRIVATE_ANON: c_int = 0x0002 | 0x1000;
    pub const DEFAULT: *mut c_void = -2isize as *mut c_void;
    unsafe extern "C" {
        pub fn mmap(at: *mut c_void, len: usize, protection: c_int, flags: c_int, file: c_int, offset: i64) -> *mut c_void;
        pub fn munmap(at: *mut c_void, len: usize) -> c_int;
        pub fn mprotect(at: *mut c_void, len: usize, protection: c_int) -> c_int;
        pub fn dladdr(at: *const c_void, info: *mut DlInfo) -> c_int;
        pub fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn sys_icache_invalidate(at: *mut c_void, len: usize);
        pub fn pthread_key_create(key: *mut c_ulong, drop: Option<unsafe extern "C" fn(*mut c_void)>) -> c_int;
        pub fn pthread_getspecific(key: c_ulong) -> *mut c_void;
        pub fn pthread_setspecific(key: c_ulong, value: *const c_void) -> c_int;
        pub fn malloc(len: usize) -> *mut c_void;
        pub fn free(at: *mut c_void);
    }
}

/// The file the code at `address` was loaded from, and where it starts.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
pub(super) fn image_of(address: usize) -> (String, usize) {
    let mut info = system::DlInfo { file: std::ptr::null(), base: std::ptr::null_mut(), symbol: std::ptr::null(), address: std::ptr::null_mut() };
    // SAFETY: a valid out-pointer; `file` is a C string when it succeeds.
    unsafe {
        if system::dladdr(address as *const _, &mut info) == 0 || info.file.is_null() {
            return (String::new(), 0);
        }
        (std::ffi::CStr::from_ptr(info.file).to_string_lossy().into_owned(), info.base as usize)
    }
}

/// Address space for patches near the program, so their code can reach its
/// data. Empty when there is none.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
pub(super) fn reserve(base: usize) -> Range<usize> {
    const REACH: usize = 0xe000_0000;
    for step in 1..56 {
        let hint = base + step * (1 << 26);
        // SAFETY: reserves new address space only (no MAP_FIXED).
        let got = unsafe { system::mmap(hint as *mut _, ROOM, system::NONE, system::PRIVATE_ANON, -1, 0) } as usize;
        if got == usize::MAX {
            continue;
        }
        if got > base && got + ROOM - base < REACH {
            return got..got + ROOM;
        }
        // SAFETY: what was just mapped, used by nobody.
        unsafe { system::munmap(got as *mut _, ROOM) };
    }
    0..0
}

/// Where a symbol the program does not define itself is (the system's
/// libraries), or 0.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
pub(super) fn system_symbol(name: &str) -> usize {
    let Ok(name) = std::ffi::CString::new(name) else { return 0 };
    // SAFETY: a C string and the handle that searches every library.
    unsafe { system::dlsym(system::DEFAULT, name.as_ptr()) as usize }
}

#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
struct Section {
    segment: String,
    name: String,
    address: usize,
    size: usize,
    kind: u32,
}

/// Copy the bundle `file` to the addresses it was linked for, which must be
/// inside `room`. Returns the memory it took.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
pub(super) fn place(file: &[u8], room: &Range<usize>) -> Result<Range<usize>, String> {
    let word = |at: usize| file.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize).ok_or("the patch is cut short");
    let long = |at: usize| file.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()) as usize).ok_or("the patch is cut short");
    let name = |at: usize| {
        let bytes = file.get(at..at + 16).unwrap_or_default();
        String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string()
    };
    if word(0)? != 0xfeed_facf {
        return Err("the patch is not a 64-bit Mach-O file".into());
    }
    let mut segments = Vec::new();
    let mut sections = Vec::new();
    let mut at = 32;
    for _ in 0..word(16)? {
        // LC_SEGMENT_64
        if word(at)? == 0x19 && name(at + 8) != "__LINKEDIT" {
            let (address, size, offset, length, initial) = (long(at + 24)?, long(at + 32)?, long(at + 40)?, long(at + 48)?, word(at + 60)?);
            let bytes = file.get(offset..offset + length).ok_or("the patch is cut short")?;
            if size > 0 {
                segments.push((address, size, bytes, initial));
            }
            for i in 0..word(at + 64)? {
                let at = at + 72 + i * 80;
                sections.push(Section { name: name(at), segment: name(at + 16), address: long(at + 32)?, size: long(at + 40)?, kind: word(at + 64)? as u32 & 0xff });
            }
        }
        at += word(at + 4)?;
    }
    let start = segments.iter().map(|s| s.0).min().ok_or("the patch is empty")?;
    let end = segments.iter().map(|s| s.0 + s.1.next_multiple_of(PAGE)).max().unwrap_or(start);
    if start < room.start || end > room.end || start % PAGE != 0 {
        return Err(format!("the patch was linked for {start:x}..{end:x}, outside the room for patches"));
    }
    for &(address, size, bytes, _) in &segments {
        // SAFETY: inside the room this module reserved, which the driver
        // hands out once, and `bytes` is no longer than the segment.
        unsafe {
            if system::mprotect(address as *mut _, size.next_multiple_of(PAGE), system::READ | system::WRITE) != 0 {
                return Err(format!("no memory for the patch: {}", std::io::Error::last_os_error()));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, bytes.len().min(size));
        }
    }
    thread_locals(&sections);
    for &(address, size, _, initial) in &segments {
        if initial & system::EXEC as usize != 0 {
            // SAFETY: the segment just written.
            unsafe {
                if system::mprotect(address as *mut _, size.next_multiple_of(PAGE), system::READ | system::EXEC) != 0 {
                    return Err(format!("the patch may not run: {}", std::io::Error::last_os_error()));
                }
                system::sys_icache_invalidate(address as *mut _, size);
            }
        }
    }
    unwinding::add(start..end, &sections);
    Ok(start..end)
}

/// Make the patch's own thread-locals work: the ones an edit added, as those
/// the program had are the program's. dyld does this for images it loads.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
fn thread_locals(sections: &[Section]) {
    const REGULAR: u32 = 0x11;
    const ZEROFILL: u32 = 0x12;
    const VARIABLES: u32 = 0x13;
    let initial = || sections.iter().filter(|s| matches!(s.kind, REGULAR | ZEROFILL));
    let Some(start) = initial().map(|s| s.address).min() else { return };
    let end = initial().map(|s| s.address + s.size).max().unwrap_or(start);
    let mut key = 0;
    // SAFETY: a valid out-pointer.
    if unsafe { system::pthread_key_create(&mut key, Some(system::free)) } != 0 {
        return;
    }
    let block = Box::into_raw(Box::new(tlv::Block { key, start, size: end - start }));
    for variables in sections.iter().filter(|s| s.kind == VARIABLES) {
        for at in (variables.address..variables.address + variables.size).step_by(size_of::<tlv::Variable>()) {
            // SAFETY: the section is an array of these, writable, and
            // nothing runs in the patch yet.
            unsafe {
                let variable = &mut *(at as *mut tlv::Variable);
                variable.find = tlv::find;
                variable.block = block;
            }
        }
    }
}

#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
mod tlv {
    use super::system;

    /// One thread's copy of a patch's thread-locals is made from this.
    pub(super) struct Block {
        pub(super) key: std::ffi::c_ulong,
        pub(super) start: usize,
        pub(super) size: usize,
    }

    /// The descriptor the compiler makes for a thread-local: calling `find`
    /// with its address gives the variable's.
    #[repr(C)]
    pub(super) struct Variable {
        pub(super) find: unsafe extern "C" fn(),
        pub(super) block: *const Block,
        offset: usize,
    }

    unsafe extern "C" fn address(variable: *const Variable) -> usize {
        // SAFETY: called by `find` with the descriptor compiled code named,
        // which `thread_locals` filled in.
        unsafe {
            let variable = &*variable;
            let block = &*variable.block;
            let mut own = system::pthread_getspecific(block.key);
            if own.is_null() {
                own = system::malloc(block.size.max(1));
                std::ptr::copy_nonoverlapping(block.start as *const u8, own.cast(), block.size);
                system::pthread_setspecific(block.key, own);
            }
            own as usize + variable.offset
        }
    }

    /// The compiler takes this call to change x0, x16 and x17 only.
    #[unsafe(naked)]
    pub(super) unsafe extern "C" fn find() {
        core::arch::naked_asm!(
            "stp x29, x30, [sp, #-16]!",
            "mov x29, sp",
            "stp x1, x2, [sp, #-16]!",
            "stp x3, x4, [sp, #-16]!",
            "stp x5, x6, [sp, #-16]!",
            "stp x7, x8, [sp, #-16]!",
            "stp x9, x10, [sp, #-16]!",
            "stp x11, x12, [sp, #-16]!",
            "stp x13, x14, [sp, #-16]!",
            "stp x15, x16, [sp, #-16]!",
            "sub sp, sp, #512",
            "stp q0, q1, [sp, #0]",
            "stp q2, q3, [sp, #32]",
            "stp q4, q5, [sp, #64]",
            "stp q6, q7, [sp, #96]",
            "stp q8, q9, [sp, #128]",
            "stp q10, q11, [sp, #160]",
            "stp q12, q13, [sp, #192]",
            "stp q14, q15, [sp, #224]",
            "stp q16, q17, [sp, #256]",
            "stp q18, q19, [sp, #288]",
            "stp q20, q21, [sp, #320]",
            "stp q22, q23, [sp, #352]",
            "stp q24, q25, [sp, #384]",
            "stp q26, q27, [sp, #416]",
            "stp q28, q29, [sp, #448]",
            "stp q30, q31, [sp, #480]",
            "bl {address}",
            "ldp q0, q1, [sp, #0]",
            "ldp q2, q3, [sp, #32]",
            "ldp q4, q5, [sp, #64]",
            "ldp q6, q7, [sp, #96]",
            "ldp q8, q9, [sp, #128]",
            "ldp q10, q11, [sp, #160]",
            "ldp q12, q13, [sp, #192]",
            "ldp q14, q15, [sp, #224]",
            "ldp q16, q17, [sp, #256]",
            "ldp q18, q19, [sp, #288]",
            "ldp q20, q21, [sp, #320]",
            "ldp q22, q23, [sp, #352]",
            "ldp q24, q25, [sp, #384]",
            "ldp q26, q27, [sp, #416]",
            "ldp q28, q29, [sp, #448]",
            "ldp q30, q31, [sp, #480]",
            "add sp, sp, #512",
            "ldp x15, x16, [sp], #16",
            "ldp x13, x14, [sp], #16",
            "ldp x11, x12, [sp], #16",
            "ldp x9, x10, [sp], #16",
            "ldp x7, x8, [sp], #16",
            "ldp x5, x6, [sp], #16",
            "ldp x3, x4, [sp], #16",
            "ldp x1, x2, [sp], #16",
            "ldp x29, x30, [sp], #16",
            "ret",
            address = sym address,
        )
    }
}

/// Unwinding through patched code, so a panic in an edited view can be
/// caught. libunwind asks for the tables of code dyld did not load.
#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
mod unwinding {
    use super::Section;
    use std::ops::Range;
    use std::sync::{Mutex, Once};

    /// `unw_dynamic_unwind_sections`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Tables {
        base: usize,
        dwarf: usize,
        dwarf_size: usize,
        compact: usize,
        compact_size: usize,
    }

    static LOADED: Mutex<Vec<(Range<usize>, Tables)>> = Mutex::new(Vec::new());

    unsafe extern "C" fn find(address: usize, out: *mut Tables) -> i32 {
        let loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        match loaded.iter().find(|(range, _)| range.contains(&address)) {
            Some((_, tables)) => {
                // SAFETY: libunwind's own out-pointer.
                unsafe { *out = *tables };
                1
            }
            None => 0,
        }
    }

    pub(super) fn add(range: Range<usize>, sections: &[Section]) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // Since macOS 14 and iOS 17. Without it a panic in patched code
            // ends the program.
            let register = super::system_symbol("__unw_add_find_dynamic_unwind_sections");
            if register != 0 {
                // SAFETY: `int (*)(int (*)(unw_word_t, struct unw_dynamic_unwind_sections *))`.
                unsafe {
                    let register: unsafe extern "C" fn(unsafe extern "C" fn(usize, *mut Tables) -> i32) -> i32 = std::mem::transmute(register);
                    register(find);
                }
            }
        });
        let of = |name: &str| sections.iter().find(|s| s.segment == "__TEXT" && s.name == name).map_or((0, 0), |s| (s.address, s.size));
        let ((dwarf, dwarf_size), (compact, compact_size)) = (of("__eh_frame"), of("__unwind_info"));
        let tables = Tables { base: range.start, dwarf, dwarf_size, compact, compact_size };
        LOADED.lock().unwrap_or_else(|e| e.into_inner()).push((range, tables));
    }
}

// Elsewhere there is no room for patches, which tells the driver to restart
// the program instead.
#[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
pub(super) fn image_of(_: usize) -> (String, usize) {
    (String::new(), 0)
}
#[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
pub(super) fn reserve(_: usize) -> Range<usize> {
    let _ = ROOM;
    0..0
}
#[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
pub(super) fn system_symbol(_: &str) -> usize {
    0
}
#[cfg(not(all(target_vendor = "apple", target_arch = "aarch64")))]
pub(super) fn place(_: &[u8], _: &Range<usize>) -> Result<Range<usize>, String> {
    Err("patching is built for Apple silicon only".into())
}
