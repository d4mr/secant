//! Link new code against the running program.
//!
//! The program says where it is and which addresses patches may take, so
//! nothing is left to look up when a patch is loaded: every function and
//! static it uses is an address already. A static the program has stays
//! the program's, thread-locals included; everything else the edited crate
//! defines comes with the patch.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::macho::{File, Kind, Symbol, addresses, archive_members};
use crate::types::Changed;

/// How a root view's call-through is named in a symbol table: `enter` in
/// `secant::hot`.
const ENTER: &str = "3hot5enter";
/// The linker makes these itself.
const LINKERS: [&str; 3] = ["___dso_handle", "__mh_execute_header", "__mh_bundle_header"];

/// The running program, as far as linking is concerned.
pub struct Image {
    symbols: HashMap<String, Symbol>,
    /// Every version of each root view's call-through, oldest first.
    enters: HashMap<String, Vec<u64>>,
    /// Addresses in the system's libraries, 0 where there is none.
    system: HashMap<String, u64>,
    /// What is left of the room for patches.
    room: std::ops::Range<u64>,
    linker: Linker,
}

pub struct Patch {
    pub file: PathBuf,
    /// `[old, new]` for each version of each root view.
    pub enters: Vec<[u64; 2]>,
    defined: HashMap<String, Symbol>,
    end: u64,
}

struct Linker {
    ld: PathBuf,
    sdk: String,
    /// The Mach-O number and `ld`'s name of the platform.
    platform: (u32, &'static str),
}

impl Linker {
    fn find(target: Option<&str>) -> Result<Linker, String> {
        let (sdk, platform) = match target {
            Some(target) if target.ends_with("-ios-sim") => ("iphonesimulator", (7, "ios-simulator")),
            Some(target) if target.contains("-ios") => return Err("an iPhone runs only signed code, so it cannot take patches: use the simulator".into()),
            _ => ("macosx", (1, "macos")),
        };
        let ask = |args: &[&str]| -> Result<String, String> {
            let output = Command::new("xcrun").args(["--sdk", sdk]).args(args).output().map_err(|e| format!("xcrun: {e}"))?;
            match output.status.success() {
                true => Ok(String::from_utf8_lossy(&output.stdout).trim().to_string()),
                false => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
            }
        };
        Ok(Linker { ld: ask(&["-f", "ld"])?.into(), sdk: ask(&["--show-sdk-path"])?, platform })
    }
}

impl Image {
    /// Read the program in `file`, which was loaded at `base`.
    pub fn read(file: &Path, base: u64, room: std::ops::Range<u64>, target: Option<&str>) -> Result<Image, String> {
        if room.is_empty() {
            return Err("the program has no room for patches: hot reload needs Apple silicon".into());
        }
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let parsed = File::parse(bytes)?;
        let slide = base.wrapping_sub(parsed.base);
        let mut symbols = parsed.defined();
        for symbol in symbols.values_mut() {
            symbol.address = symbol.address.wrapping_add(slide);
        }
        let enters: HashMap<String, Vec<u64>> =
            symbols.iter().filter(|(name, _)| name.contains(ENTER)).map(|(name, symbol)| (name.clone(), vec![symbol.address])).collect();
        if enters.is_empty() {
            return Err("the program has no root view to patch".into());
        }
        Ok(Image { symbols, enters, system: HashMap::new(), room, linker: Linker::find(target)? })
    }

    /// Link `objects` into a patch at `out`. `find` asks the program for
    /// addresses in the libraries it uses.
    pub fn link(
        &mut self,
        objects: Vec<Vec<u8>>,
        changed: &Changed,
        out: &Path,
        mut find: impl FnMut(&[String]) -> Result<Vec<u64>, String>,
    ) -> Result<Patch, String> {
        let mut files = objects.into_iter().map(File::parse).collect::<Result<Vec<_>, _>>()?;
        let mut defined: HashMap<String, Symbol> = HashMap::new();
        for file in &files {
            defined.extend(file.defined());
        }
        let programs = |name: &str| -> Option<Kind> {
            let old = self.symbols.get(name).filter(|old| matches!(old.kind, Kind::Variable | Kind::ThreadLocal))?;
            if let Some(new) = defined.get(name) {
                // Only a mangled or exported name is one thing everywhere.
                let unique = new.external || name.starts_with("__ZN") || name.starts_with("__R");
                // A size here is the distance to the next symbol, so what
                // follows for alignment is in it.
                let same = new.kind == old.kind && (new.kind == Kind::ThreadLocal || new.size.abs_diff(old.size) < 16);
                if !unique || !same || changed.statics.iter().any(|s| mentions(name, s)) {
                    return None;
                }
            }
            Some(old.kind)
        };
        let mut wanted: HashMap<String, bool> = HashMap::new();
        for file in &mut files {
            file.refer(programs);
            for (name, called) in file.undefined() {
                *wanted.entry(name).or_default() |= called;
            }
        }
        let referred: Vec<String> = defined.keys().filter(|name| programs(name).is_some()).cloned().collect();
        for name in &referred {
            defined.remove(name);
        }
        wanted.retain(|name, _| !defined.contains_key(name) && !LINKERS.contains(&name.as_str()));

        let unknown: Vec<String> =
            wanted.keys().filter(|name| !self.symbols.contains_key(*name) && !self.system.contains_key(*name)).cloned().collect();
        if !unknown.is_empty() {
            let found = find(&unknown.iter().map(|name| name.strip_prefix('_').unwrap_or(name).to_string()).collect::<Vec<_>>())?;
            self.system.extend(unknown.into_iter().zip(found));
        }
        let mut places = Vec::with_capacity(wanted.len());
        for (name, called) in wanted {
            match self.symbols.get(&name).map(|s| s.address).or_else(|| self.system.get(&name).copied()).filter(|&at| at != 0) {
                Some(address) => places.push((name, address, called)),
                None => return Err(format!("the edit uses `{name}`, which is not in the running program")),
            }
        }
        places.sort();

        let dir = out.with_extension("objects");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut list = String::new();
        let numbered = files.iter().map(|file| file.bytes.as_slice()).enumerate();
        let stubs = addresses(&places, self.linker.platform.0);
        for (i, bytes) in numbered.chain([(files.len(), stubs.as_slice())]) {
            let path = dir.join(format!("{i}.o"));
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            list += &format!("{}\n", path.display());
        }
        let names = dir.join("list");
        std::fs::write(&names, list).map_err(|e| format!("{}: {e}", names.display()))?;
        let output = Command::new(&self.linker.ld)
            .args(["-bundle", "-arch", "arm64", "-w", "-platform_version", self.linker.platform.1, "14.0", "14.0"])
            .args(["-image_base", &format!("{:#x}", self.room.start), "-no_fixup_chains", "-no_adhoc_codesign", "-no_uuid"])
            .args(["-syslibroot", &self.linker.sdk, "-lSystem", "-filelist"])
            .arg(&names)
            .arg("-o")
            .arg(out)
            .output()
            .map_err(|e| format!("{}: {e}", self.linker.ld.display()))?;
        let _ = std::fs::remove_dir_all(&dir);
        if !output.status.success() {
            return Err(format!("ld ended with {}: {}", output.status, String::from_utf8_lossy(&output.stderr).trim()));
        }
        let linked = File::parse(std::fs::read(out).map_err(|e| format!("{}: {e}", out.display()))?)?;
        let end = linked.end().next_multiple_of(0x4000);
        if end > self.room.end {
            return Err("the room for patches is used up".into());
        }
        let defined = linked.defined();
        let mut enters = Vec::new();
        for (name, versions) in &self.enters {
            if let Some(new) = defined.get(name) {
                enters.extend(versions.iter().map(|&old| [old, new.address]));
            }
        }
        if enters.is_empty() {
            return Err("the root view is not in the edited code any more".into());
        }
        Ok(Patch { file: out.to_path_buf(), enters, defined, end })
    }

    /// The program runs `patch` now: what it added is part of the program.
    pub fn applied(&mut self, patch: Patch) {
        self.room.start = patch.end;
        for (name, symbol) in patch.defined {
            if name.contains(ENTER) {
                self.enters.entry(name).or_default().push(symbol.address);
            } else if matches!(symbol.kind, Kind::Variable | Kind::ThreadLocal) {
                self.symbols.insert(name, symbol);
            }
        }
    }
}

/// Whether the mangled `symbol` has a path segment `name`.
fn mentions(symbol: &str, name: &str) -> bool {
    let segment = format!("{}{name}", name.len());
    symbol.match_indices(&segment).any(|(at, _)| {
        let before = symbol[..at].chars().next_back();
        !before.is_some_and(|c| c.is_ascii_digit())
    })
}

/// The objects of the crate in `library`.
pub fn library_objects(library: &Path) -> Result<Vec<Vec<u8>>, String> {
    let bytes = std::fs::read(library).map_err(|e| format!("{}: {e}", library.display()))?;
    Ok(archive_members(&bytes).into_iter().map(|(_, object)| object).collect())
}

/// The objects in the directory `dir`.
pub fn objects_in(dir: &Path) -> Result<Vec<Vec<u8>>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.filter_map(|entry| Some(entry.ok()?.path())).collect();
    paths.sort();
    paths.iter().map(|path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_static_is_found_in_a_mangled_name() {
        assert!(mentions("__ZN3app4OPEN17h0123456789abcdefE", "OPEN"));
        assert!(mentions("__RNvCsabc_3app4OPEN", "OPEN"));
        assert!(!mentions("__ZN3app14REOPEN_OPENING17h01E", "OPEN"));
    }
}
