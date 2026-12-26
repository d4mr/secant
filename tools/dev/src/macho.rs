//! Just enough of Mach-O (64-bit, arm64) to link new code against a running
//! program: read a symbol table, turn a definition in an object file into a
//! reference, and write an object of absolute addresses.

use std::collections::{HashMap, HashSet};

const TEXT: u32 = 0x8000_0000;
/// Section types.
const THREAD_VARIABLES: u32 = 0x13;
/// Symbol types.
const UNDEFINED: u8 = 0x0;
const ABSOLUTE: u8 = 0x2;
const IN_SECTION: u8 = 0xe;
const EXTERNAL: u8 = 0x1;
const KIND: u8 = 0xe;
/// Relocations.
const BRANCH: u32 = 2;
const GOT_PAGE: u32 = 5;
const GOT_OFFSET: u32 = 6;
const TLV_PAGE: u32 = 8;
const TLV_OFFSET: u32 = 9;

pub type Problem = String;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Code,
    /// Read only: a patch brings its own.
    Constant,
    /// Statics, which must stay the one the program has.
    Variable,
    ThreadLocal,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub address: u64,
    pub kind: Kind,
    pub external: bool,
    /// To the next symbol of its section, or the section's end.
    pub size: u64,
}

struct Section {
    segment: String,
    address: u64,
    size: u64,
    relocations: usize,
    relocation_count: usize,
    flags: u32,
}

impl Section {
    fn kind(&self) -> Kind {
        match (self.flags & 0xff, self.segment.as_str()) {
            (THREAD_VARIABLES, _) => Kind::ThreadLocal,
            _ if self.flags & TEXT != 0 || self.flags & 0x400 != 0 => Kind::Code,
            (_, "__DATA") if self.flags & 0xff != 0x11 && self.flags & 0xff != 0x12 => Kind::Variable,
            _ => Kind::Constant,
        }
    }
}

/// A parsed file: where things are in its bytes.
pub struct File {
    pub bytes: Vec<u8>,
    sections: Vec<Section>,
    symbols: usize,
    symbol_count: usize,
    strings: usize,
    /// Where the first segment goes.
    pub base: u64,
    end: u64,
}

impl File {
    pub fn parse(bytes: Vec<u8>) -> Result<File, Problem> {
        let mut file = File { bytes, sections: Vec::new(), symbols: 0, symbol_count: 0, strings: 0, base: u64::MAX, end: 0 };
        if file.bytes.len() < 32 || file.u32(0) != 0xfeed_facf || file.u32(4) != 0x0100_000c {
            return Err("not an arm64 Mach-O file".into());
        }
        let mut at = 32;
        for _ in 0..file.u32(16) {
            match file.u32(at) {
                0x19 => {
                    let name = file.name(at + 8);
                    if name == "__TEXT" {
                        file.base = file.u64(at + 24);
                    }
                    if name != "__LINKEDIT" {
                        file.end = file.end.max(file.u64(at + 24) + file.u64(at + 32));
                    }
                    for i in 0..file.u32(at + 64) as usize {
                        let at = at + 72 + i * 80;
                        let section = Section {
                            segment: file.name(at + 16),
                            address: file.u64(at + 32),
                            size: file.u64(at + 40),
                            relocations: file.u32(at + 56) as usize,
                            relocation_count: file.u32(at + 60) as usize,
                            flags: file.u32(at + 64),
                        };
                        // Constants that hold addresses are writable in an
                        // object, and in `__DATA_CONST` once linked.
                        let constant = section.segment == "__DATA" && file.name(at) == "__const";
                        file.sections.push(if constant { Section { segment: "__DATA_CONST".into(), ..section } } else { section });
                    }
                }
                2 => {
                    file.symbols = file.u32(at + 8) as usize;
                    file.symbol_count = file.u32(at + 12) as usize;
                    file.strings = file.u32(at + 16) as usize;
                }
                _ => {}
            }
            at += file.u32(at + 4) as usize;
        }
        Ok(file)
    }

    /// Where the last segment that is loaded ends.
    pub fn end(&self) -> u64 {
        self.end
    }

    fn u32(&self, at: usize) -> u32 {
        self.bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    }

    fn u64(&self, at: usize) -> u64 {
        self.bytes.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
    }

    fn name(&self, at: usize) -> String {
        let bytes = self.bytes.get(at..at + 16).unwrap_or_default();
        String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string()
    }

    fn symbol_name(&self, i: usize) -> &str {
        let start = self.strings + self.u32(self.symbols + i * 16) as usize;
        let rest = self.bytes.get(start..).unwrap_or_default();
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        std::str::from_utf8(&rest[..end]).unwrap_or_default()
    }

    /// `(type, section, value)`; debugging entries are skipped by callers.
    fn symbol(&self, i: usize) -> (u8, u8, u64) {
        let at = self.symbols + i * 16;
        (self.bytes[at + 4], self.bytes[at + 5], self.u64(at + 8))
    }

    /// Every symbol the file defines. Of two with one name, the external.
    pub fn defined(&self) -> HashMap<String, Symbol> {
        let mut places: Vec<(usize, u64, usize)> = Vec::new();
        for i in 0..self.symbol_count {
            let (ty, section, value) = self.symbol(i);
            if ty & 0xe0 == 0 && ty & KIND == IN_SECTION && section > 0 {
                places.push((section as usize - 1, value, i));
            }
        }
        places.sort_unstable();
        let mut out = HashMap::with_capacity(places.len());
        for (at, &(section, address, i)) in places.iter().enumerate() {
            let Some(own) = self.sections.get(section) else { continue };
            let next = places[at + 1..].iter().find(|next| next.0 != section || next.1 != address);
            let end = next.filter(|next| next.0 == section).map_or(own.address + own.size, |next| next.1);
            let external = self.symbol(i).0 & EXTERNAL != 0;
            let symbol = Symbol { address, kind: own.kind(), external, size: end.saturating_sub(address) };
            let name = self.symbol_name(i);
            if external || !out.contains_key(name) {
                out.insert(name.to_string(), symbol);
            }
        }
        out
    }

    /// The names the file refers to and does not define, and whether each is
    /// branched to.
    pub fn undefined(&self) -> HashMap<String, bool> {
        let mut called = HashSet::new();
        self.relocations(|_, symbol, kind| {
            if kind == BRANCH {
                called.insert(symbol);
            }
        });
        let undefined = (0..self.symbol_count).filter(|&i| {
            let (ty, _, _) = self.symbol(i);
            ty & 0xe0 == 0 && ty & KIND == UNDEFINED
        });
        undefined.map(|i| (self.symbol_name(i).to_string(), called.contains(&i))).collect()
    }

    /// Call `each(place, symbol, kind)` for every relocation to a symbol.
    fn relocations(&self, mut each: impl FnMut(usize, usize, u32)) {
        for section in &self.sections {
            for i in 0..section.relocation_count {
                let at = section.relocations + i * 8 + 4;
                let info = self.u32(at);
                if info & (1 << 27) != 0 {
                    each(at, (info & 0xff_ffff) as usize, info >> 28);
                }
            }
        }
    }

    /// Make every symbol `elsewhere` says is in the program a reference to
    /// it, not to a definition here. A thread-local in the program is
    /// reached as data: `Kind::ThreadLocal` for one, defined here or not.
    pub fn refer(&mut self, elsewhere: impl Fn(&str) -> Option<Kind>) {
        let mut locals = HashSet::new();
        let mut table = self.bytes[self.symbols..self.symbols + self.symbol_count * 16].to_vec();
        let mut instead = HashMap::new();
        for i in 0..self.symbol_count {
            let (ty, _, _) = self.symbol(i);
            if ty & 0xe0 != 0 {
                continue;
            }
            let Some(kind) = elsewhere(self.symbol_name(i)) else { continue };
            let mut index = i;
            if ty & KIND == IN_SECTION {
                // The linker wants every piece of data to have a name, so
                // the definition stays, nameless to others: its name now
                // starts one letter later.
                let name = self.u32(self.symbols + i * 16);
                table[i * 16..i * 16 + 4].copy_from_slice(&(name + 1).to_le_bytes());
                index = table.len() / 16;
                table.extend_from_slice(&name.to_le_bytes());
                table.extend_from_slice(&[UNDEFINED | EXTERNAL, 0, 0, 0]);
                table.extend_from_slice(&[0; 8]);
                instead.insert(i, index);
            }
            if kind == Kind::ThreadLocal {
                locals.insert(index);
            }
        }
        if instead.is_empty() && locals.is_empty() {
            return;
        }
        // The linker takes a thread-local's address only from one it can
        // see. The descriptor is data like any other, and the instructions
        // for loading its address are the same.
        let mut changes = Vec::new();
        self.relocations(|at, symbol, kind| {
            let to = *instead.get(&symbol).unwrap_or(&symbol);
            let kind = match kind {
                TLV_PAGE if locals.contains(&to) => GOT_PAGE,
                TLV_OFFSET if locals.contains(&to) => GOT_OFFSET,
                kind => kind,
            };
            changes.push((at, to as u32, kind));
        });
        for (at, symbol, kind) in changes {
            let info = self.u32(at) & 0x0f00_0000 | symbol | kind << 28;
            self.bytes[at..at + 4].copy_from_slice(&info.to_le_bytes());
        }
        // The longer table goes to the end of the file.
        self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
        self.symbols = self.bytes.len();
        self.symbol_count = table.len() / 16;
        self.bytes.extend_from_slice(&table);
        let mut at = 32;
        for _ in 0..self.u32(16) {
            let set = |bytes: &mut Vec<u8>, at: usize, value: u32| bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            match self.u32(at) {
                2 => {
                    set(&mut self.bytes, at + 8, self.symbols as u32);
                    set(&mut self.bytes, at + 12, self.symbol_count as u32);
                }
                // LC_DYSYMTAB counts the undefined symbols, the last ones.
                11 => {
                    let undefined = self.u32(at + 28) + instead.len() as u32;
                    set(&mut self.bytes, at + 28, undefined);
                }
                _ => {}
            }
            at += self.u32(at + 4) as usize;
        }
    }
}

/// The object files in a static library (an `.rlib`).
pub fn archive_members(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    if !bytes.starts_with(b"!<arch>\n") {
        return out;
    }
    let field = |at: usize, len: usize| std::str::from_utf8(bytes.get(at..at + len).unwrap_or_default()).unwrap_or_default().trim().to_string();
    let mut at = 8;
    while at + 60 <= bytes.len() {
        let mut name = field(at, 16);
        let size: usize = field(at + 48, 10).parse().unwrap_or(0);
        let (mut start, end) = (at + 60, (at + 60 + size).min(bytes.len()));
        if let Some(length) = name.strip_prefix("#1/").and_then(|n| n.parse::<usize>().ok()) {
            name = field(start, length).trim_end_matches('\0').to_string();
            start += length;
        }
        if name.ends_with(".o") && start <= end {
            out.push((name, bytes[start..end].to_vec()));
        }
        at = end + size % 2;
    }
    out
}

/// An object that defines each name as an address in the program. Something
/// that is branched to gets a stub, as the program can be further away than
/// a branch reaches.
pub fn addresses(symbols: &[(String, u64, bool)], platform: u32) -> Vec<u8> {
    let stubs = symbols.iter().filter(|s| s.2).count();
    let commands = 72 + 80 + 24 + 24;
    let text = 32 + commands;
    let table = text + stubs * 16;
    let strings = table + symbols.len() * 16;
    let mut out: Vec<u8> = Vec::with_capacity(strings + symbols.len() * 80);
    let word = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    let long = |out: &mut Vec<u8>, v: u64| out.extend_from_slice(&v.to_le_bytes());
    let name = |out: &mut Vec<u8>, v: &str| {
        let mut bytes = [0u8; 16];
        bytes[..v.len()].copy_from_slice(v.as_bytes());
        out.extend_from_slice(&bytes);
    };
    // Header: MH_OBJECT, three commands.
    for v in [0xfeed_facf, 0x0100_000c, 0, 1, 3, commands as u32, 0, 0] {
        word(&mut out, v);
    }
    word(&mut out, 0x19);
    word(&mut out, 72 + 80);
    name(&mut out, "");
    for v in [0, stubs as u64 * 16, text as u64, stubs as u64 * 16] {
        long(&mut out, v);
    }
    for v in [7, 7, 1, 0] {
        word(&mut out, v);
    }
    name(&mut out, "__text");
    name(&mut out, "__TEXT");
    long(&mut out, 0);
    long(&mut out, stubs as u64 * 16);
    for v in [text as u32, 3, 0, 0, TEXT | 0x400, 0, 0, 0] {
        word(&mut out, v);
    }
    // LC_BUILD_VERSION, with no opinion on the version.
    for v in [0x32, 24, platform, 11 << 16, 11 << 16, 0] {
        word(&mut out, v);
    }
    let mut string_bytes = vec![0u8];
    let mut entries = Vec::new();
    let mut stub = 0u64;
    for (name, address, called) in symbols {
        let at = string_bytes.len() as u32;
        string_bytes.extend_from_slice(name.as_bytes());
        string_bytes.push(0);
        word(&mut entries, at);
        if *called {
            entries.extend_from_slice(&[IN_SECTION | EXTERNAL, 1, 0, 0]);
            long(&mut entries, stub);
            stub += 16;
        } else {
            entries.extend_from_slice(&[ABSOLUTE | EXTERNAL, 0, 0, 0]);
            long(&mut entries, *address);
        }
    }
    for v in [2, 24, table as u32, symbols.len() as u32, strings as u32, string_bytes.len() as u32] {
        word(&mut out, v);
    }
    for (_, address, _) in symbols.iter().filter(|s| s.2) {
        // ldr x16, #8; br x16; the address.
        word(&mut out, 0x5800_0050);
        word(&mut out, 0xd61f_0200);
        long(&mut out, *address);
    }
    out.extend_from_slice(&entries);
    out.extend_from_slice(&string_bytes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_object_written_reads_back() {
        let symbols = [("_data".to_string(), 0x1_0000_4000, false), ("_code".to_string(), 0x1_0000_1000, true)];
        let file = File::parse(addresses(&symbols, 1)).unwrap();
        let defined = file.defined();
        assert_eq!(defined.keys().collect::<Vec<_>>(), ["_code"], "an absolute symbol is in no section");
        assert_eq!((defined["_code"].kind, defined["_code"].external, defined["_code"].size), (Kind::Code, true, 16));
        assert!(file.undefined().is_empty());
        assert_eq!(file.bytes[file.bytes.len() - 6..], *b"_code\0");
    }

    #[test]
    fn a_definition_becomes_a_reference() {
        let mut file = File::parse(addresses(&[("_code".to_string(), 1, true)], 1)).unwrap();
        file.refer(|name| (name == "_code").then_some(Kind::Variable));
        let file = File::parse(file.bytes).unwrap();
        assert_eq!(file.defined().keys().collect::<Vec<_>>(), ["code"], "what was there is under another name");
        assert_eq!(file.undefined().keys().collect::<Vec<_>>(), ["_code"]);
    }
}
