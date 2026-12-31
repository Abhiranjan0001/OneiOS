//! Fast native arm64/arm64e Mach-O reversing commands (`oneios-tool sym macho ...`).
//!
//! Uses `object` for 64-bit Mach-O and fat/universal archive parsing (segments, sections, load commands,
//! `LC_SYMTAB`, `LC_DYSYMTAB` indirect symbols), `yaxpeax-arm` via `dis::lines_from_words` for zero-dependency
//! pure-Rust AArch64/arm64e disassembly, and adds Apple-specific arm64e dyld chained-fixup, `__objc_stubs`,
//! `__cfstring`, and single-pass `__text` xref resolution on top.

use crate::cache::{branch_target, u32_at, u64_at};
use crate::dis::{self, adrp, cond_target, page_offset, Then};
use crate::parse_hex;
use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use object::read::macho::{
    FatArch, LoadCommandVariant, MachHeader, MachOFatFile32, MachOFatFile64, MachOFile64, Nlist, Section as _,
    Segment as _,
};
use object::{macho, Endianness, FileKind, ReadRef, SymbolIndex, U32};
use oneios_common::Map;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

const DEFAULT_DIS_COUNT: usize = 40;
const MAX_DIS_COUNT: usize = 4096;
const DEFAULT_READ_COUNT: usize = 16;
const MAX_READ_COUNT: usize = 4096;
const XREF_ADRP_MAX_DIST: u64 = 48; // 12 instructions

enum Backing {
    Mapped(Map),
    Owned(Vec<u8>),
}

impl Backing {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Backing::Mapped(m) => m,
            Backing::Owned(v) => v,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub name: String,
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub maxprot: u32,
    pub initprot: u32,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug)]
pub struct Section {
    pub segname: String,
    pub sectname: String,
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub align: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
}

#[derive(Clone, Debug)]
pub struct StubEntry {
    pub vma: u64,
    pub section: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct CfStringEntry {
    pub vma: u64,
    pub str_vma: u64,
    pub flags: u64,
    pub len: u64,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct StringHit {
    pub vma: u64,
    pub fileoff: u64,
    pub section: String,
    pub cfstrings: Vec<u64>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrefKind {
    AdrpAdd,
    AdrpLdr,
    AdrpStr,
    Adr,
    Bl,
    B,
    CondBranch,
    CfString,
}

impl XrefKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AdrpAdd => "adrp+add",
            Self::AdrpLdr => "adrp+ldr",
            Self::AdrpStr => "adrp+str",
            Self::Adr => "adr",
            Self::Bl => "bl",
            Self::B => "b",
            Self::CondBranch => "b.cond",
            Self::CfString => "cfstring",
        }
    }
}

#[derive(Clone, Debug)]
pub struct XrefHit {
    pub site: u64,
    pub adrp_site: Option<u64>,
    pub kind: XrefKind,
    pub target: u64,
    pub target_note: String,
    pub caller: String,
}

#[derive(Clone, Debug)]
pub struct WordEntry {
    pub vma: u64,
    pub raw: u64,
    pub width: u8,
    pub decoded: Option<u64>,
    pub note: Option<String>,
}

pub struct MachO {
    pub path: PathBuf,
    backing: Backing,
    pub slice_off: usize,
    pub slice_len: usize,
    pub is_fat: bool,
    pub cputype: u32,
    pub cpusubtype: u32,
    pub filetype: u32,
    pub has_chained_fixups: bool,
    pub text_base: u64,
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub defined_syms: Vec<(u64, String)>,
    pub stubs: BTreeMap<u64, StubEntry>,
    pub got_syms: BTreeMap<u64, String>,
    pub cfstrings: BTreeMap<u64, CfStringEntry>,
    pub cstr_to_cfstrings: HashMap<u64, Vec<u64>>,
}

fn format_prot(prot: u32) -> String {
    let r = if prot & 1 != 0 { 'r' } else { '-' };
    let w = if prot & 2 != 0 { 'w' } else { '-' };
    let x = if prot & 4 != 0 { 'x' } else { '-' };
    format!("{r}{w}{x}")
}

fn pick_fat_arch<F: FatArch>(arches: &[F], total_len: usize, path: &Path) -> Result<(usize, usize)> {
    let mut best: Option<(u8, usize, usize)> = None;
    let mut seen = Vec::new();
    for arch in arches {
        let cputype = arch.cputype();
        let subtype = arch.cpusubtype() & !macho::CPU_SUBTYPE_MASK;
        seen.push(format!("{cputype:#x}:{subtype:#x}"));
        if cputype == macho::CPU_TYPE_ARM64 {
            let rank = if subtype == macho::CPU_SUBTYPE_ARM64E { 2 } else { 1 };
            let (off_u64, size_u64) = arch.file_range();
            let off = usize::try_from(off_u64)?;
            let size = usize::try_from(size_u64)?;
            if best.is_none_or(|(r, _, _)| rank > r) {
                best = Some((rank, off, size));
            }
        }
    }
    let Some((_, off, size)) = best else {
        bail!("{}: fat binary has no arm64e/arm64 slice (found: {})", path.display(), seen.join(", "));
    };
    if off.checked_add(size).is_none_or(|end| end > total_len) {
        bail!("{}: fat slice [{off:#x}..+{size:#x}] extends past file end ({total_len:#x})", path.display());
    }
    Ok((off, size))
}

/// Select the arm64e (preferred) or arm64 slice of a Mach-O or fat/universal binary using `object`.
fn select_slice(data: &[u8], path: &Path) -> Result<(usize, usize, bool)> {
    let kind = FileKind::parse(data).map_err(|e| anyhow!("{}: unrecognized binary format: {e}", path.display()))?;
    match kind {
        FileKind::MachO64 => Ok((0, data.len(), false)),
        FileKind::MachOFat32 => {
            let fat =
                MachOFatFile32::parse(data).map_err(|e| anyhow!("{}: invalid fat32 header: {e}", path.display()))?;
            let (off, size) = pick_fat_arch(fat.arches(), data.len(), path)?;
            Ok((off, size, true))
        }
        FileKind::MachOFat64 => {
            let fat =
                MachOFatFile64::parse(data).map_err(|e| anyhow!("{}: invalid fat64 header: {e}", path.display()))?;
            let (off, size) = pick_fat_arch(fat.arches(), data.len(), path)?;
            Ok((off, size, true))
        }
        other => bail!("{}: expected 64-bit Mach-O or fat archive, got {other:?}", path.display()),
    }
}

/// Decode ARM64 `adr Xd, #imm` (`op = 0`, bits 28..24 = `10000`).
pub fn adr(word: u32, pc: u64) -> Option<(u32, u64)> {
    if word & 0x9f00_0000 != 0x1000_0000 {
        return None;
    }
    let immlo = (word >> 29) & 3;
    let immhi = (word >> 5) & 0x7ffff;
    let imm = (((immhi << 2) | immlo) << 11) as i32 >> 11;
    Some((word & 31, pc.wrapping_add_signed(i64::from(imm))))
}

fn is_ret(word: u32) -> bool {
    // ret (0xd65f0000 mask 0xfffffc1f), retaa (0xd65f0bff), retab (0xd65f0fff)
    (word & 0xffff_fc1f) == 0xd65f_0000 || word == 0xd65f_0bff || word == 0xd65f_0fff
}

impl MachO {
    pub fn open(path: &Path) -> Result<MachO> {
        let map = Map::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::parse(Backing::Mapped(map), path.to_path_buf())
    }

    pub fn from_bytes(bytes: Vec<u8>, path: PathBuf) -> Result<MachO> {
        Self::parse(Backing::Owned(bytes), path)
    }

    fn parse(backing: Backing, path: PathBuf) -> Result<MachO> {
        let (slice_off, slice_len, is_fat) = select_slice(backing.as_bytes(), &path)?;
        let data = &backing.as_bytes()[slice_off..slice_off + slice_len];
        let file = MachOFile64::<Endianness>::parse(data)
            .map_err(|e| anyhow!("{}: invalid 64-bit Mach-O: {e}", path.display()))?;
        let endian = file.endian();
        if endian != Endianness::Little {
            bail!("{}: only little-endian 64-bit Mach-O binaries are supported", path.display());
        }
        let hdr = file.macho_header();
        let cputype = hdr.cputype(endian);
        let cpusubtype = hdr.cpusubtype(endian);
        let filetype = hdr.filetype(endian);

        let mut segments = Vec::new();
        let mut sections = Vec::new();
        let mut indirect_syms: Vec<u32> = Vec::new();
        let mut has_chained_fixups = false;
        let mut text_base = 0u64;

        let mut commands =
            file.macho_load_commands().map_err(|e| anyhow!("{}: reading load commands: {e}", path.display()))?;
        while let Some(cmd) =
            commands.next().map_err(|e| anyhow!("{}: iterating load commands: {e}", path.display()))?
        {
            if cmd.cmd() == macho::LC_DYLD_CHAINED_FIXUPS {
                has_chained_fixups = true;
            }
            match cmd.variant().map_err(|e| anyhow!("{}: decoding load command: {e}", path.display()))? {
                LoadCommandVariant::Segment64(seg, sect_data) => {
                    let name = String::from_utf8_lossy(seg.name()).into_owned();
                    let vmaddr = seg.vmaddr(endian);
                    if name == macho::SEG_TEXT {
                        text_base = vmaddr;
                    }
                    let raw_sects = seg
                        .sections(endian, sect_data)
                        .map_err(|e| anyhow!("{}: reading sections of {name}: {e}", path.display()))?;
                    let mut seg_sects = Vec::with_capacity(raw_sects.len());
                    for s in raw_sects {
                        let sect = Section {
                            sectname: String::from_utf8_lossy(s.name()).into_owned(),
                            segname: String::from_utf8_lossy(s.segment_name()).into_owned(),
                            addr: s.addr(endian),
                            size: s.size(endian),
                            offset: s.offset(endian),
                            align: s.align(endian),
                            flags: s.flags(endian),
                            reserved1: s.reserved1.get(endian),
                            reserved2: s.reserved2.get(endian),
                        };
                        seg_sects.push(sect.clone());
                        sections.push(sect);
                    }
                    segments.push(Segment {
                        name,
                        vmaddr,
                        vmsize: seg.vmsize(endian),
                        fileoff: seg.fileoff(endian),
                        filesize: seg.filesize(endian),
                        maxprot: seg.maxprot(endian),
                        initprot: seg.initprot(endian),
                        sections: seg_sects,
                    });
                }
                LoadCommandVariant::Dysymtab(dysymtab) => {
                    let ioff = u64::from(dysymtab.indirectsymoff.get(endian));
                    let nind = dysymtab.nindirectsyms.get(endian) as usize;
                    if nind > 0 {
                        if let Ok(entries) = data.read_slice_at::<U32<Endianness>>(ioff, nind) {
                            indirect_syms = entries.iter().map(|v| v.get(endian)).collect();
                        }
                    }
                }
                _ => {}
            }
        }

        // Defined symbols from `object`'s parsed LC_SYMTAB.
        let symtab = file.macho_symbol_table();
        let strings = symtab.strings();
        let mut defined_syms = Vec::new();
        for nlist in symtab.iter() {
            let n_type = nlist.n_type();
            let n_value = nlist.n_value(endian);
            if n_value != 0 && (n_type & macho::N_STAB) == 0 && (n_type & macho::N_TYPE) == macho::N_SECT {
                if let Ok(raw_name) = nlist.name(endian, strings) {
                    if !raw_name.is_empty() {
                        defined_syms.push((n_value, String::from_utf8_lossy(raw_name).into_owned()));
                    }
                }
            }
        }
        defined_syms.sort_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| (a.1 == "<redacted>").cmp(&(b.1 == "<redacted>"))).then_with(|| a.1.cmp(&b.1))
        });
        defined_syms.dedup_by(|a, b| a.0 == b.0);

        // Resolve stub sections (__auth_stubs, __stubs) and GOT pointer sections (__got, __auth_got, __la_symbol_ptr).
        let lookup_indirect = |indirect_idx: usize| -> Option<String> {
            let &sym_idx = indirect_syms.get(indirect_idx)?;
            if (sym_idx & (macho::INDIRECT_SYMBOL_LOCAL | macho::INDIRECT_SYMBOL_ABS)) != 0 {
                return None;
            }
            let nlist = symtab.symbol(SymbolIndex(sym_idx as usize)).ok()?;
            let raw = nlist.name(endian, strings).ok()?;
            (!raw.is_empty()).then(|| String::from_utf8_lossy(raw).into_owned())
        };

        let mut stubs = BTreeMap::new();
        let mut got_syms = BTreeMap::new();
        for sect in &sections {
            let stype = sect.flags & macho::SECTION_TYPE;
            if stype == macho::S_SYMBOL_STUBS && sect.reserved2 > 0 {
                let stride = u64::from(sect.reserved2);
                let count = (sect.size / stride) as usize;
                let base_idx = sect.reserved1 as usize;
                for i in 0..count {
                    if let Some(name) = lookup_indirect(base_idx + i) {
                        let vma = sect.addr + i as u64 * stride;
                        stubs.insert(vma, StubEntry { vma, section: sect.sectname.clone(), name });
                    }
                }
            } else if matches!(stype, macho::S_NON_LAZY_SYMBOL_POINTERS | macho::S_LAZY_SYMBOL_POINTERS) {
                let count = (sect.size / 8) as usize;
                let base_idx = sect.reserved1 as usize;
                for i in 0..count {
                    if let Some(name) = lookup_indirect(base_idx + i) {
                        let vma = sect.addr + i as u64 * 8;
                        got_syms.insert(vma, name);
                    }
                }
            }
        }

        let mut macho = MachO {
            path,
            backing,
            slice_off,
            slice_len,
            is_fat,
            cputype,
            cpusubtype,
            filetype,
            has_chained_fixups,
            text_base,
            segments,
            sections,
            defined_syms,
            stubs,
            got_syms,
            cfstrings: BTreeMap::new(),
            cstr_to_cfstrings: HashMap::new(),
        };
        macho.index_objc_stubs();
        macho.index_cfstrings();
        Ok(macho)
    }

    pub fn slice(&self) -> &[u8] {
        &self.backing.as_bytes()[self.slice_off..self.slice_off + self.slice_len]
    }

    pub fn arch_name(&self) -> &'static str {
        if self.cputype == macho::CPU_TYPE_ARM64 {
            if (self.cpusubtype & !macho::CPU_SUBTYPE_MASK) == macho::CPU_SUBTYPE_ARM64E {
                "arm64e"
            } else {
                "arm64"
            }
        } else {
            "other"
        }
    }

    /// True when `vma` lies inside a mapped segment (excluding `__PAGEZERO`).
    pub fn contains_vma(&self, vma: u64) -> bool {
        self.segments.iter().any(|seg| {
            if seg.name == macho::SEG_PAGEZERO || (seg.initprot == 0 && seg.maxprot == 0 && seg.filesize == 0) {
                return false;
            }
            vma >= seg.vmaddr && vma.saturating_sub(seg.vmaddr) < seg.vmsize
        })
    }

    pub fn vma_to_fileoff(&self, vma: u64) -> Option<usize> {
        for seg in &self.segments {
            if seg.filesize == 0 {
                continue;
            }
            if vma >= seg.vmaddr {
                let delta = vma - seg.vmaddr;
                if delta < seg.filesize {
                    return usize::try_from(seg.fileoff.checked_add(delta)?).ok();
                }
            }
        }
        None
    }

    pub fn section_of(&self, vma: u64) -> Option<&Section> {
        self.sections.iter().find(|s| vma >= s.addr && vma - s.addr < s.size)
    }

    pub fn read(&self, vma: u64, len: usize) -> Option<&[u8]> {
        let off = self.vma_to_fileoff(vma)?;
        let data = self.slice();
        if off >= data.len() {
            return None;
        }
        let end = off.saturating_add(len).min(data.len());
        Some(&data[off..end])
    }

    pub fn read_u32(&self, vma: u64) -> Option<u32> {
        u32_at(self.read(vma, 4)?, 0)
    }

    pub fn read_u64(&self, vma: u64) -> Option<u64> {
        u64_at(self.read(vma, 8)?, 0)
    }

    /// Decode a raw 64-bit pointer word (plain VMA, PAC-tagged VMA, or arm64e/64-bit dyld chained rebase pointer).
    pub fn decode_pointer(&self, raw: u64) -> Option<u64> {
        if raw == 0 {
            return None;
        }
        if self.contains_vma(raw) {
            return Some(raw);
        }
        // In binaries with chained fixups, bit 62 marks a bind (import ordinal), not an internal rebase.
        if self.has_chained_fixups && ((raw >> 62) & 1 == 1) {
            return None;
        }
        // Auth rebase (arm64e): low 32 bits are offset from __TEXT vmaddr.
        if (raw >> 63) & 1 == 1 {
            let cand = self.text_base.wrapping_add(raw & 0xffff_ffff);
            if self.section_of(cand).is_some() {
                return Some(cand);
            }
        }
        // Unauth rebase / PAC-stripped full VMA or offset from __TEXT vmaddr.
        // Require non-zero upper bits or a real section target so small integer scalars (e.g. CFString flags/len)
        // are not mistaken for __TEXT-relative rebase pointers into the Mach-O header.
        let has_tag_bits = (raw >> 43) != 0;
        for mask in [0x0000_07ff_ffff_ffffu64, 0x0000_000f_ffff_ffffu64, 0xffff_ffffu64] {
            let low = raw & mask;
            if low == 0 {
                continue;
            }
            if self.section_of(low).is_some() {
                return Some(low);
            }
            if has_tag_bits || low >= 0x1000 {
                let cand = self.text_base.wrapping_add(low);
                if self.section_of(cand).is_some() {
                    return Some(cand);
                }
            }
        }
        None
    }

    /// Read a NUL-terminated printable string at `vma` (up to 512 bytes).
    pub fn string_at(&self, vma: u64) -> Option<String> {
        let bytes = self.read(vma, 513)?;
        let len = bytes.iter().position(|&b| b == 0)?;
        if len == 0 {
            return None;
        }
        let s = std::str::from_utf8(&bytes[..len]).ok()?;
        if s.chars().all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r')) {
            Some(s.to_owned())
        } else {
            None
        }
    }

    /// Decode `__objc_stubs` entries (`adrp x1` + `add/ldr x1`) so ObjC stub calls get `objc_msgSend$<selector>` names.
    fn index_objc_stubs(&mut self) {
        let objc_sects: Vec<(u64, u64, u32)> = self
            .sections
            .iter()
            .filter(|s| s.sectname == "__objc_stubs")
            .map(|s| (s.addr, s.size, 1u32 << s.align.min(6)))
            .collect();
        for (base, size, align_stride) in objc_sects {
            let stride = u64::from(align_stride.max(32));
            let mut vma = base;
            let end = base.saturating_add(size);
            while vma + 8 <= end {
                let (Some(w0), Some(w1)) = (self.read_u32(vma), self.read_u32(vma + 4)) else { break };
                if let Some((1, page)) = adrp(w0, vma) {
                    if let Some((1, off, then)) = page_offset(w1) {
                        let target = page.wrapping_add(off);
                        let sel = match then {
                            Then::Holds(1) => self.string_at(target),
                            Then::Loads(1) => self
                                .read_u64(target)
                                .and_then(|raw| self.decode_pointer(raw))
                                .and_then(|p| self.string_at(p)),
                            _ => None,
                        };
                        if let Some(sel) = sel {
                            self.stubs.entry(vma).or_insert(StubEntry {
                                vma,
                                section: "__objc_stubs".to_owned(),
                                name: format!("objc_msgSend${sel}"),
                            });
                        }
                    }
                }
                vma += stride;
            }
        }
    }

    /// Index `__cfstring` (32-byte CFConstantString entries: isa, flags, data_ptr, length).
    fn index_cfstrings(&mut self) {
        let cf_sects: Vec<(u64, u64)> =
            self.sections.iter().filter(|s| s.sectname == "__cfstring").map(|s| (s.addr, s.size)).collect();
        for (base, size) in cf_sects {
            let count = size / 32;
            for i in 0..count {
                let cf_vma = base + i * 32;
                let Some(entry) = self.read(cf_vma, 32) else { break };
                if entry.len() < 32 {
                    break;
                }
                let flags = u64_at(entry, 8).unwrap();
                let raw_ptr = u64_at(entry, 16).unwrap();
                let len = u64_at(entry, 24).unwrap();
                let Some(str_vma) = self.decode_pointer(raw_ptr) else { continue };
                let text = if (flags & 0x10) != 0 {
                    // UTF-16LE constant CFString
                    let byte_len = (len.min(256) as usize) * 2;
                    self.read(str_vma, byte_len).and_then(|b| {
                        let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                        String::from_utf16(&units).ok()
                    })
                } else {
                    self.string_at(str_vma).or_else(|| {
                        let n = len.min(512) as usize;
                        self.read(str_vma, n).and_then(|b| std::str::from_utf8(b).ok()).map(str::to_owned)
                    })
                };
                if let Some(text) = text {
                    self.cfstrings.insert(cf_vma, CfStringEntry { vma: cf_vma, str_vma, flags, len, text });
                    self.cstr_to_cfstrings.entry(str_vma).or_default().push(cf_vma);
                }
            }
        }
    }

    /// Resolve a code/symbol name for `vma` (stubs, GOT, or nearest defined symbol).
    pub fn symbol_for(&self, vma: u64) -> Option<String> {
        if let Some(stub) = self.stubs.get(&vma) {
            return Some(if stub.section == "__objc_stubs" {
                stub.name.clone()
            } else {
                format!("stub {}", stub.name)
            });
        }
        if let Some(got) = self.got_syms.get(&vma) {
            return Some(format!("got {got}"));
        }
        let idx = self.defined_syms.partition_point(|(a, _)| *a <= vma).checked_sub(1)?;
        let (sym_addr, sym_name) = &self.defined_syms[idx];
        let off = vma - sym_addr;
        if off == 0 {
            return Some(sym_name.clone());
        }
        // Never attribute arbitrary code/data addresses to `__mh_execute_header` or a symbol in another section.
        if sym_name == "__mh_execute_header" {
            return None;
        }
        let (Some(s1), Some(s2)) = (self.section_of(*sym_addr), self.section_of(vma)) else {
            return None;
        };
        if s1.segname != s2.segname || s1.sectname != s2.sectname {
            return None;
        }
        Some(format!("{sym_name} + {off:#x}"))
    }

    /// Resolve a data/string/pointer annotation at `vma`.
    pub fn data_note(&self, vma: u64) -> Option<String> {
        if let Some(cf) = self.cfstrings.get(&vma) {
            return Some(format!("CFString {:?}", cf.text));
        }
        if let Some(got) = self.got_syms.get(&vma) {
            return Some(format!("got {got}"));
        }
        if let Some(s) = self.string_at(vma) {
            return Some(format!("{s:?}"));
        }
        let raw = self.read_u64(vma)?;
        let target = self.decode_pointer(raw)?;
        if target == vma {
            return None;
        }
        if let Some(cf) = self.cfstrings.get(&target) {
            return Some(format!("-> {target:#x} CFString {:?}", cf.text));
        }
        if let Some(s) = self.string_at(target) {
            return Some(format!("-> {target:#x} {s:?}"));
        }
        if let Some(sym) = self.symbol_for(target) {
            return Some(format!("-> {target:#x} {sym}"));
        }
        None
    }

    /// Scan `__cstring`, `__oslogstring`, and other `S_CSTRING_LITERALS` sections.
    pub fn strings(&self, grep: Option<&str>, limit: Option<usize>) -> Vec<StringHit> {
        let mut hits = Vec::new();
        let cap = limit.unwrap_or(usize::MAX);
        if cap == 0 {
            return hits;
        }
        for sect in &self.sections {
            let is_str = sect.sectname == "__cstring"
                || sect.sectname == "__oslogstring"
                || sect.sectname == "__dlopen_cstrs"
                || (sect.flags & macho::SECTION_TYPE) == macho::S_CSTRING_LITERALS;
            if !is_str || sect.size == 0 {
                continue;
            }
            let Some(bytes) = self.read(sect.addr, sect.size as usize) else { continue };
            let mut pos = 0usize;
            while pos < bytes.len() {
                while pos < bytes.len() && bytes[pos] == 0 {
                    pos += 1;
                }
                if pos >= bytes.len() {
                    break;
                }
                let start = pos;
                while pos < bytes.len() && bytes[pos] != 0 {
                    pos += 1;
                }
                let raw = &bytes[start..pos];
                if let Ok(text) = std::str::from_utf8(raw) {
                    if !text.is_empty() && grep.is_none_or(|pat| text.contains(pat)) {
                        let vma = sect.addr + start as u64;
                        let fileoff = u64::from(sect.offset) + start as u64;
                        let cfstrings = self.cstr_to_cfstrings.get(&vma).cloned().unwrap_or_default();
                        hits.push(StringHit {
                            vma,
                            fileoff,
                            section: format!("{},{}", sect.segname, sect.sectname),
                            cfstrings,
                            text: text.to_owned(),
                        });
                        if hits.len() >= cap {
                            return hits;
                        }
                    }
                }
            }
        }
        hits
    }

    /// List resolved stub VMAs -> imported symbol names (`__auth_stubs` / `__stubs`, plus GOT/ObjC stubs if `all`).
    pub fn imports(&self, grep: Option<&str>, include_all: bool) -> Vec<StubEntry> {
        let mut out = Vec::new();
        for stub in self.stubs.values() {
            if !include_all && stub.section != "__auth_stubs" && stub.section != "__stubs" {
                continue;
            }
            if grep.is_none_or(|pat| stub.name.contains(pat)) {
                out.push(stub.clone());
            }
        }
        if include_all {
            for (&vma, name) in &self.got_syms {
                if grep.is_none_or(|pat| name.contains(pat)) {
                    let sect = self.section_of(vma).map(|s| s.sectname.clone()).unwrap_or_else(|| "__got".into());
                    out.push(StubEntry { vma, section: sect, name: name.clone() });
                }
            }
        }
        out
    }

    /// Resolve a user-supplied target (hex VMA, symbol/stub name, or string substring) into a map of
    /// `target_vma -> label`, automatically expanding matched C strings to their `__cfstring` VMAs.
    fn resolve_xref_targets(&self, target: &str) -> Result<(HashMap<u64, String>, Vec<XrefHit>)> {
        let mut targets: HashMap<u64, String> = HashMap::new();
        let mut direct_cf_hits = Vec::new();
        let is_explicit_hex = target.starts_with("0x") || target.starts_with("0X");
        let parsed_vma = parse_hex(target).and_then(|v| u64::try_from(v).ok());

        if let Some(vma) = parsed_vma.filter(|&v| is_explicit_hex || self.contains_vma(v)) {
            let label = self
                .symbol_for(vma)
                .or_else(|| self.cfstrings.get(&vma).map(|c| format!("CFString {:?}", c.text)))
                .or_else(|| self.string_at(vma).map(|s| format!("{s:?}")))
                .unwrap_or_else(|| format!("{vma:#x}"));
            targets.insert(vma, label.clone());
            if let Some(cfs) = self.cstr_to_cfstrings.get(&vma) {
                for &cf_vma in cfs {
                    let note = format!("cfstr->{vma:#x} {label}");
                    targets.insert(cf_vma, note);
                    direct_cf_hits.push(XrefHit {
                        site: cf_vma,
                        adrp_site: None,
                        kind: XrefKind::CfString,
                        target: vma,
                        target_note: label.clone(),
                        caller: "__DATA_CONST,__cfstring".to_owned(),
                    });
                }
            }
            return Ok((targets, direct_cf_hits));
        }

        for stub in self.stubs.values() {
            if stub.name.contains(target) {
                targets.insert(stub.vma, format!("{} {}", stub.section, stub.name));
            }
        }
        for (&vma, name) in &self.got_syms {
            if name.contains(target) {
                targets.insert(vma, format!("got {name}"));
            }
        }
        for (vma, name) in &self.defined_syms {
            if name.contains(target) {
                targets.entry(*vma).or_insert_with(|| name.clone());
            }
        }

        for hit in self.strings(Some(target), None) {
            let label = format!("{:?}", hit.text);
            targets.entry(hit.vma).or_insert_with(|| label.clone());
            for cf_vma in hit.cfstrings {
                targets.entry(cf_vma).or_insert_with(|| format!("cfstr->{:#x} {label}", hit.vma));
                direct_cf_hits.push(XrefHit {
                    site: cf_vma,
                    adrp_site: None,
                    kind: XrefKind::CfString,
                    target: hit.vma,
                    target_note: label.clone(),
                    caller: "__DATA_CONST,__cfstring".to_owned(),
                });
            }
        }

        for cf in self.cfstrings.values() {
            if cf.text.contains(target) {
                targets.entry(cf.vma).or_insert_with(|| format!("CFString {:?}", cf.text));
            }
        }

        Ok((targets, direct_cf_hits))
    }

    /// Single-pass pure-Rust scan over `__text` decoding `adrp`+`add`/`ldr`/`str`, `adr`, `bl`/`b`,
    /// conditional branches, and `__cfstring` pointers referencing `target`.
    pub fn xref(&self, target: &str, limit: Option<usize>) -> Result<(usize, Vec<XrefHit>)> {
        let (targets, direct_cf_hits) = self.resolve_xref_targets(target)?;
        if targets.is_empty() {
            return Ok((0, Vec::new()));
        }
        let target_count = targets.len();
        let cap = limit.unwrap_or(usize::MAX);
        let mut hits = Vec::new();

        // Scan __text first so `--limit` prioritizes actual code references before __cfstring records.
        let text_sections: Vec<&Section> = {
            let explicit: Vec<&Section> = self.sections.iter().filter(|s| s.sectname == "__text").collect();
            if !explicit.is_empty() {
                explicit
            } else {
                self.sections
                    .iter()
                    .filter(|s| {
                        (s.flags & macho::S_ATTR_PURE_INSTRUCTIONS) != 0
                            && (s.flags & macho::SECTION_TYPE) != macho::S_SYMBOL_STUBS
                    })
                    .collect()
            }
        };

        for sect in text_sections {
            let Some(bytes) = self.read(sect.addr, sect.size as usize) else { continue };
            let mut pages: [Option<(u64, u64)>; 32] = [None; 32];
            let mut target_pages: HashSet<u64> = HashSet::with_capacity(targets.len());
            for &t in targets.keys() {
                target_pages.insert(t & !0xfff);
                for extra in 1..=8u64 {
                    if let Some(p) = (t & !0xfff).checked_sub(extra << 12) {
                        target_pages.insert(p);
                    }
                }
            }

            for (i, chunk) in bytes.chunks_exact(4).enumerate() {
                let pc = sect.addr + (i as u64) * 4;
                let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);

                if let Some((rd, page)) = adrp(w, pc) {
                    pages[rd as usize] = if target_pages.contains(&page) { Some((pc, page)) } else { None };
                    continue;
                }
                if let Some((rn, off, then)) = page_offset(w) {
                    if let Some((adrp_pc, page)) = pages[rn as usize] {
                        if pc - adrp_pc <= XREF_ADRP_MAX_DIST {
                            let addr = page.wrapping_add(off);
                            if let Some(note) = targets.get(&addr) {
                                let kind = match then {
                                    Then::Holds(_) => XrefKind::AdrpAdd,
                                    Then::Loads(_) => XrefKind::AdrpLdr,
                                    Then::Nothing => {
                                        if (w & (1 << 22)) != 0 {
                                            XrefKind::AdrpLdr
                                        } else {
                                            XrefKind::AdrpStr
                                        }
                                    }
                                };
                                let caller = self
                                    .symbol_for(pc)
                                    .unwrap_or_else(|| format!("{},{}", sect.segname, sect.sectname));
                                hits.push(XrefHit {
                                    site: pc,
                                    adrp_site: Some(adrp_pc),
                                    kind,
                                    target: addr,
                                    target_note: note.clone(),
                                    caller,
                                });
                                if hits.len() >= cap {
                                    return Ok((target_count, hits));
                                }
                            }
                            match then {
                                Then::Holds(rd) => pages[rd as usize] = Some((adrp_pc, addr)),
                                Then::Loads(rd) => pages[rd as usize] = None,
                                Then::Nothing => {}
                            }
                            continue;
                        }
                    }
                    match then {
                        Then::Holds(rd) | Then::Loads(rd) => pages[rd as usize] = None,
                        Then::Nothing => {}
                    }
                    continue;
                }
                if let Some((t, link)) = branch_target(w, pc) {
                    if let Some(note) = targets.get(&t) {
                        let caller =
                            self.symbol_for(pc).unwrap_or_else(|| format!("{},{}", sect.segname, sect.sectname));
                        hits.push(XrefHit {
                            site: pc,
                            adrp_site: None,
                            kind: if link { XrefKind::Bl } else { XrefKind::B },
                            target: t,
                            target_note: note.clone(),
                            caller,
                        });
                        if hits.len() >= cap {
                            return Ok((target_count, hits));
                        }
                    }
                    if link {
                        for slot in &mut pages[..19] {
                            *slot = None;
                        }
                    } else {
                        pages = [None; 32];
                    }
                    continue;
                }
                if let Some(t) = cond_target(w, pc) {
                    if let Some(note) = targets.get(&t) {
                        let caller =
                            self.symbol_for(pc).unwrap_or_else(|| format!("{},{}", sect.segname, sect.sectname));
                        hits.push(XrefHit {
                            site: pc,
                            adrp_site: None,
                            kind: XrefKind::CondBranch,
                            target: t,
                            target_note: note.clone(),
                            caller,
                        });
                        if hits.len() >= cap {
                            return Ok((target_count, hits));
                        }
                    }
                    continue;
                }
                if let Some((rd, t)) = adr(w, pc) {
                    pages[rd as usize] = None;
                    if let Some(note) = targets.get(&t) {
                        let caller =
                            self.symbol_for(pc).unwrap_or_else(|| format!("{},{}", sect.segname, sect.sectname));
                        hits.push(XrefHit {
                            site: pc,
                            adrp_site: None,
                            kind: XrefKind::Adr,
                            target: t,
                            target_note: note.clone(),
                            caller,
                        });
                        if hits.len() >= cap {
                            return Ok((target_count, hits));
                        }
                    }
                    continue;
                }
                if is_ret(w) {
                    pages = [None; 32];
                }
            }
        }
        for cf_hit in direct_cf_hits {
            if hits.len() >= cap {
                break;
            }
            hits.push(cf_hit);
        }
        Ok((target_count, hits))
    }

    /// Bounded disassembly starting at `vma` (never full-file; capped at `MAX_DIS_COUNT`).
    pub fn dis(&self, vma: u64, count: usize) -> Result<Vec<String>> {
        if vma & 3 != 0 {
            bail!("dis: {vma:#x} is not 4-byte aligned");
        }
        if count == 0 || count > MAX_DIS_COUNT {
            bail!("dis: COUNT must be in 1..={MAX_DIS_COUNT} (got {count})");
        }
        let mut words = Vec::with_capacity(count);
        for i in 0..count {
            match self.read_u32(vma + 4 * i as u64) {
                Some(w) => words.push(w),
                None if i == 0 => bail!("dis: {vma:#x} is not mapped in {}", self.path.display()),
                None => break,
            }
        }
        let name = |addr: u64| self.symbol_for(addr);
        let data = |addr: u64| self.data_note(addr);
        dis::lines_from_words(vma, &words, &name, &data)
    }

    /// Dump `count` words of width 4 or 8 bytes starting at `vma`, with PAC/chained-pointer decoding and annotations.
    pub fn read_words(&self, vma: u64, count: usize, width: u8) -> Result<Vec<WordEntry>> {
        if width != 4 && width != 8 {
            bail!("read: --width must be 4 or 8 (got {width})");
        }
        if count == 0 || count > MAX_READ_COUNT {
            bail!("read: COUNT must be in 1..={MAX_READ_COUNT} (got {count})");
        }
        let step = u64::from(width);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let addr = vma + i as u64 * step;
            if width == 8 {
                let Some(raw) = self.read_u64(addr) else {
                    if i == 0 {
                        bail!("read: {vma:#x} is not mapped in {}", self.path.display());
                    }
                    break;
                };
                let decoded = self.decode_pointer(raw);
                let note = decoded.map(|t| {
                    let sect = self
                        .section_of(t)
                        .map(|s| format!("{},{}", s.segname, s.sectname))
                        .unwrap_or_else(|| "?".into());
                    let detail = self
                        .cfstrings
                        .get(&t)
                        .map(|c| format!("CFString {:?}", c.text))
                        .or_else(|| self.symbol_for(t))
                        .or_else(|| self.string_at(t).map(|s| format!("{s:?}")));
                    match detail {
                        Some(d) => format!("[{sect}] {d}"),
                        None => format!("[{sect}]"),
                    }
                });
                out.push(WordEntry { vma: addr, raw, width, decoded, note });
            } else {
                let Some(raw32) = self.read_u32(addr) else {
                    if i == 0 {
                        bail!("read: {vma:#x} is not mapped in {}", self.path.display());
                    }
                    break;
                };
                let b = raw32.to_le_bytes();
                let note = if b.iter().all(|&c| (0x20..0x7f).contains(&c)) {
                    Some(format!("\"{}\"", std::str::from_utf8(&b).unwrap()))
                } else {
                    None
                };
                out.push(WordEntry { vma: addr, raw: u64::from(raw32), width, decoded: None, note });
            }
        }
        Ok(out)
    }
}

fn parse_vma(s: &str) -> Result<u64> {
    let v = parse_hex(s).ok_or_else(|| anyhow!("invalid hex VMA: {s:?}"))?;
    u64::try_from(v).map_err(|_| anyhow!("VMA out of u64 range: {s:?}"))
}

fn parse_width(s: &str) -> Result<u8> {
    match s.trim() {
        "4" => Ok(4),
        "8" => Ok(8),
        other => bail!("--width must be 4 or 8 (got {other:?})"),
    }
}

fn parse_count(s: &str) -> Result<usize> {
    let t = s.trim();
    if t.starts_with("0x") || t.starts_with("0X") {
        let v = parse_hex(t).ok_or_else(|| anyhow!("invalid count: {s:?}"))?;
        usize::try_from(v).map_err(|_| anyhow!("count out of range: {s:?}"))
    } else {
        t.parse::<usize>().with_context(|| format!("invalid count: {s:?}"))
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "oneios-tool sym macho",
    about = "Fast native arm64/arm64e Mach-O inspection (sections, strings, imports, xref, dis, read)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Print segments and sections with VMA, file offset, and size
    Sections {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
    },
    /// Scan __cstring, __oslogstring, and other string sections (with CFString resolution)
    Strings {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
        /// Only print strings containing PAT
        #[arg(long, value_name = "PAT")]
        grep: Option<String>,
        /// Stop after N matches
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },
    /// Print stub VMA -> resolved imported symbol name (__auth_stubs / __stubs)
    Imports {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
        /// Only print symbols containing PAT
        #[arg(long, value_name = "PAT")]
        grep: Option<String>,
        /// Also include __objc_stubs and GOT symbol pointers (__got, __auth_got)
        #[arg(long)]
        all: bool,
    },
    /// Single-pass xref scan over __text (adrp+add/ldr/str, bl/b, cond branches, __cfstring)
    Xref {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
        /// Hex VMA (e.g. 0x100b148ac), symbol/stub name, or string/substring
        target: String,
        /// Stop after N xref hits
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },
    /// Bounded disassembly at VMA (default 40 instructions, max 4096) with stub/symbol/string annotations
    Dis {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
        /// Start VMA (hex)
        vma: String,
        /// Instruction count (decimal or 0x hex; default 40, max 4096)
        count: Option<String>,
    },
    /// Dump u32 or u64 words at VMA with PAC/chained-pointer decoding and symbol/string annotations
    Read {
        /// Path to a 64-bit Mach-O or fat/universal binary
        file: PathBuf,
        /// Start VMA (hex)
        vma: String,
        /// Word count (decimal or 0x hex; default 16, max 4096)
        count: Option<String>,
        /// Word width in bytes: 4 or 8
        #[arg(long, default_value_t = 8, value_parser = parse_width)]
        width: u8,
    },
}

/// Entry point for `oneios-tool sym macho ARGS...`.
pub fn run(args: &[String]) -> i32 {
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let status = run_with(args, &mut out, &mut std::io::stderr());
    let _ = out.flush();
    status
}

/// Testable entry point with explicit output writers.
pub fn run_with(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let cli = match Cli::try_parse_from(std::iter::once("macho".to_owned()).chain(args.iter().cloned())) {
        Ok(cli) => cli,
        Err(e) => {
            if !e.use_stderr() {
                let _ = write!(out, "{e}");
                return 0;
            }
            let _ = write!(err, "{e}");
            return 2;
        }
    };
    match execute(cli.command, out) {
        Ok(code) => code,
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe) => 0,
        Err(e) => {
            let _ = writeln!(err, "oneios-tool sym macho: {e:#}");
            1
        }
    }
}

pub fn execute(command: Command, out: &mut dyn Write) -> Result<i32> {
    match command {
        Command::Sections { file } => {
            let m = MachO::open(&file)?;
            writeln!(
                out,
                "{}: {} ({}{}, {} segments, {} sections, {} stubs, {} cfstrings)",
                m.path.display(),
                m.arch_name(),
                if m.is_fat { "fat slice " } else { "" },
                if m.is_fat { format!("@{:#x}", m.slice_off) } else { format!("{} B", m.slice_len) },
                m.segments.len(),
                m.sections.len(),
                m.stubs.len(),
                m.cfstrings.len(),
            )?;
            writeln!(
                out,
                "{:<22} {:<18} {:<18} {:<12} {:<12} {}",
                "SEGMENT/SECTION", "VMA", "SIZE", "FILEOFF", "FILESIZE", "PROT"
            )?;
            for seg in &m.segments {
                writeln!(
                    out,
                    "{:<22} {:#018x} {:#018x} {:#012x} {:#012x} {}/{}",
                    seg.name,
                    seg.vmaddr,
                    seg.vmsize,
                    seg.fileoff,
                    seg.filesize,
                    format_prot(seg.initprot),
                    format_prot(seg.maxprot)
                )?;
                for sect in &seg.sections {
                    writeln!(
                        out,
                        "  {:<20} {:#018x} {:#018x} {:#012x}",
                        sect.sectname, sect.addr, sect.size, sect.offset
                    )?;
                }
            }
            Ok(0)
        }
        Command::Strings { file, grep, limit } => {
            let m = MachO::open(&file)?;
            let hits = m.strings(grep.as_deref(), limit);
            if hits.is_empty() {
                return Ok(1);
            }
            for h in hits {
                if h.cfstrings.is_empty() {
                    writeln!(out, "{:#x}  {:#x}  {:?}", h.vma, h.fileoff, h.text)?;
                } else {
                    let cfs: Vec<String> = h.cfstrings.iter().map(|c| format!("cfstr={c:#x}")).collect();
                    writeln!(out, "{:#x}  {:#x}  [{}]  {:?}", h.vma, h.fileoff, cfs.join(","), h.text)?;
                }
            }
            Ok(0)
        }
        Command::Imports { file, grep, all } => {
            let m = MachO::open(&file)?;
            let hits = m.imports(grep.as_deref(), all);
            if hits.is_empty() {
                return Ok(1);
            }
            for s in hits {
                writeln!(out, "{:#x}  {:<14}  {}", s.vma, s.section, s.name)?;
            }
            Ok(0)
        }
        Command::Xref { file, target, limit } => {
            let m = MachO::open(&file)?;
            let (target_count, hits) = m.xref(&target, limit)?;
            if target_count == 0 {
                writeln!(out, "{target}: no matching VMA, symbol, or string in {}", m.path.display())?;
                return Ok(1);
            }
            if hits.is_empty() {
                writeln!(out, "{target}: matched {target_count} target(s), 0 xrefs")?;
                return Ok(1);
            }
            for h in hits {
                match h.adrp_site {
                    Some(adrp_pc) => writeln!(
                        out,
                        "{:#x}  {}  {:<8}  -> {:#x} {}  (adrp {:#x})",
                        h.site,
                        h.caller,
                        h.kind.as_str(),
                        h.target,
                        h.target_note,
                        adrp_pc
                    )?,
                    None => writeln!(
                        out,
                        "{:#x}  {}  {:<8}  -> {:#x} {}",
                        h.site,
                        h.caller,
                        h.kind.as_str(),
                        h.target,
                        h.target_note
                    )?,
                }
            }
            Ok(0)
        }
        Command::Dis { file, vma, count } => {
            let m = MachO::open(&file)?;
            let addr = parse_vma(&vma)?;
            let n = match count {
                Some(c) => parse_count(&c)?,
                None => DEFAULT_DIS_COUNT,
            };
            for line in m.dis(addr, n)? {
                writeln!(out, "{line}")?;
            }
            Ok(0)
        }
        Command::Read { file, vma, count, width } => {
            let m = MachO::open(&file)?;
            let addr = parse_vma(&vma)?;
            let n = match count {
                Some(c) => parse_count(&c)?,
                None => DEFAULT_READ_COUNT,
            };
            for w in m.read_words(addr, n, width)? {
                if width == 8 {
                    match (w.decoded, w.note) {
                        (Some(dec), Some(note)) => {
                            writeln!(out, "{:#018x}  {:#018x}  -> {:#x}  {note}", w.vma, w.raw, dec)?;
                        }
                        (Some(dec), None) => {
                            writeln!(out, "{:#018x}  {:#018x}  -> {:#x}", w.vma, w.raw, dec)?;
                        }
                        (None, _) => {
                            writeln!(out, "{:#018x}  {:#018x}", w.vma, w.raw)?;
                        }
                    }
                } else {
                    match w.note {
                        Some(note) => writeln!(out, "{:#018x}  {:#010x}  {note}", w.vma, w.raw)?,
                        None => writeln!(out, "{:#018x}  {:#010x}", w.vma, w.raw)?,
                    }
                }
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put_u64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn put_name16(buf: &mut [u8], off: usize, name: &str) {
        let b = name.as_bytes();
        let n = b.len().min(16);
        buf[off..off + n].copy_from_slice(&b[..n]);
    }

    fn encode_adrp(rd: u32, pc: u64, target_page: u64) -> u32 {
        let delta_pages = ((target_page as i64 - (pc & !0xfff) as i64) >> 12) as i32;
        let imm21 = (delta_pages as u32) & 0x1f_ffff;
        let immlo = imm21 & 3;
        let immhi = (imm21 >> 2) & 0x7_ffff;
        0x9000_0000 | (immlo << 29) | (immhi << 5) | (rd & 31)
    }

    fn encode_add_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
        0x9100_0000 | ((imm12 & 0xfff) << 10) | ((rn & 31) << 5) | (rd & 31)
    }

    fn encode_ldr_u64(rt: u32, rn: u32, byte_off: u32) -> u32 {
        assert_eq!(byte_off % 8, 0);
        0xf940_0000 | (((byte_off / 8) & 0xfff) << 10) | ((rn & 31) << 5) | (rt & 31)
    }

    fn encode_bl(pc: u64, target: u64) -> u32 {
        let diff = ((target as i64 - pc as i64) / 4) as i32;
        0x9400_0000 | ((diff as u32) & 0x03ff_ffff)
    }

    fn encode_cbz(rt: u32, pc: u64, target: u64) -> u32 {
        let diff = ((target as i64 - pc as i64) / 4) as i32;
        0xb400_0000 | (((diff as u32) & 0x7_ffff) << 5) | (rt & 31)
    }

    fn synthetic_macho() -> Vec<u8> {
        let mut buf = vec![0u8; 0xa000];
        let base = 0x1_0000_0000u64;

        put_u32(&mut buf, 0, macho::MH_MAGIC_64);
        put_u32(&mut buf, 4, macho::CPU_TYPE_ARM64);
        put_u32(&mut buf, 8, 0x8000_0000 | macho::CPU_SUBTYPE_ARM64E);
        put_u32(&mut buf, 12, macho::MH_EXECUTE);
        put_u32(&mut buf, 16, 7);

        let mut lc = 32usize;

        // 1. __PAGEZERO
        put_u32(&mut buf, lc, macho::LC_SEGMENT_64);
        put_u32(&mut buf, lc + 4, 72);
        put_name16(&mut buf, lc + 8, "__PAGEZERO");
        put_u64(&mut buf, lc + 24, 0);
        put_u64(&mut buf, lc + 32, base);
        lc += 72;

        // 2. __TEXT (4 sections)
        let text_cmd_size = 72 + 4 * 80;
        put_u32(&mut buf, lc, macho::LC_SEGMENT_64);
        put_u32(&mut buf, lc + 4, text_cmd_size as u32);
        put_name16(&mut buf, lc + 8, "__TEXT");
        put_u64(&mut buf, lc + 24, base);
        put_u64(&mut buf, lc + 32, 0x4000);
        put_u64(&mut buf, lc + 40, 0);
        put_u64(&mut buf, lc + 48, 0x4000);
        put_u32(&mut buf, lc + 56, 5);
        put_u32(&mut buf, lc + 60, 5);
        put_u32(&mut buf, lc + 64, 4);
        let mut s = lc + 72;
        put_name16(&mut buf, s, "__text");
        put_name16(&mut buf, s + 16, "__TEXT");
        put_u64(&mut buf, s + 32, base + 0x1000);
        put_u64(&mut buf, s + 40, 0x100);
        put_u32(&mut buf, s + 48, 0x1000);
        put_u32(&mut buf, s + 64, macho::S_ATTR_PURE_INSTRUCTIONS);
        s += 80;
        put_name16(&mut buf, s, "__auth_stubs");
        put_name16(&mut buf, s + 16, "__TEXT");
        put_u64(&mut buf, s + 32, base + 0x1100);
        put_u64(&mut buf, s + 40, 0x20);
        put_u32(&mut buf, s + 48, 0x1100);
        put_u32(&mut buf, s + 64, macho::S_SYMBOL_STUBS | macho::S_ATTR_PURE_INSTRUCTIONS);
        put_u32(&mut buf, s + 68, 0);
        put_u32(&mut buf, s + 72, 16);
        s += 80;
        put_name16(&mut buf, s, "__cstring");
        put_name16(&mut buf, s + 16, "__TEXT");
        put_u64(&mut buf, s + 32, base + 0x2000);
        put_u64(&mut buf, s + 40, 0x40);
        put_u32(&mut buf, s + 48, 0x2000);
        put_u32(&mut buf, s + 64, macho::S_CSTRING_LITERALS);
        s += 80;
        put_name16(&mut buf, s, "__oslogstring");
        put_name16(&mut buf, s + 16, "__TEXT");
        put_u64(&mut buf, s + 32, base + 0x2100);
        put_u64(&mut buf, s + 40, 0x40);
        put_u32(&mut buf, s + 48, 0x2100);
        put_u32(&mut buf, s + 64, 0);
        lc += text_cmd_size;

        // 3. __DATA_CONST (3 sections)
        let data_cmd_size = 72 + 3 * 80;
        put_u32(&mut buf, lc, macho::LC_SEGMENT_64);
        put_u32(&mut buf, lc + 4, data_cmd_size as u32);
        put_name16(&mut buf, lc + 8, "__DATA_CONST");
        put_u64(&mut buf, lc + 24, base + 0x4000);
        put_u64(&mut buf, lc + 32, 0x4000);
        put_u64(&mut buf, lc + 40, 0x4000);
        put_u64(&mut buf, lc + 48, 0x4000);
        put_u32(&mut buf, lc + 56, 3);
        put_u32(&mut buf, lc + 60, 3);
        put_u32(&mut buf, lc + 64, 3);
        let mut s = lc + 72;
        put_name16(&mut buf, s, "__cfstring");
        put_name16(&mut buf, s + 16, "__DATA_CONST");
        put_u64(&mut buf, s + 32, base + 0x4000);
        put_u64(&mut buf, s + 40, 32);
        put_u32(&mut buf, s + 48, 0x4000);
        s += 80;
        put_name16(&mut buf, s, "__const");
        put_name16(&mut buf, s + 16, "__DATA_CONST");
        put_u64(&mut buf, s + 32, base + 0x4100);
        put_u64(&mut buf, s + 40, 0x20);
        put_u32(&mut buf, s + 48, 0x4100);
        s += 80;
        put_name16(&mut buf, s, "__auth_got");
        put_name16(&mut buf, s + 16, "__DATA_CONST");
        put_u64(&mut buf, s + 32, base + 0x4200);
        put_u64(&mut buf, s + 40, 8);
        put_u32(&mut buf, s + 48, 0x4200);
        put_u32(&mut buf, s + 64, macho::S_NON_LAZY_SYMBOL_POINTERS);
        put_u32(&mut buf, s + 68, 2);
        lc += data_cmd_size;

        // 4. __LINKEDIT
        put_u32(&mut buf, lc, macho::LC_SEGMENT_64);
        put_u32(&mut buf, lc + 4, 72);
        put_name16(&mut buf, lc + 8, "__LINKEDIT");
        put_u64(&mut buf, lc + 24, base + 0x8000);
        put_u64(&mut buf, lc + 32, 0x2000);
        put_u64(&mut buf, lc + 40, 0x8000);
        put_u64(&mut buf, lc + 48, 0x2000);
        put_u32(&mut buf, lc + 56, 1);
        put_u32(&mut buf, lc + 60, 1);
        lc += 72;

        // 5. LC_SYMTAB
        put_u32(&mut buf, lc, macho::LC_SYMTAB);
        put_u32(&mut buf, lc + 4, 24);
        put_u32(&mut buf, lc + 8, 0x8000);
        put_u32(&mut buf, lc + 12, 5);
        put_u32(&mut buf, lc + 16, 0x8200);
        put_u32(&mut buf, lc + 20, 0x200);
        lc += 24;

        // 6. LC_DYSYMTAB
        put_u32(&mut buf, lc, macho::LC_DYSYMTAB);
        put_u32(&mut buf, lc + 4, 80);
        put_u32(&mut buf, lc + 56, 0x8100);
        put_u32(&mut buf, lc + 60, 3);
        lc += 80;

        // 7. LC_DYLD_CHAINED_FIXUPS
        put_u32(&mut buf, lc, macho::LC_DYLD_CHAINED_FIXUPS);
        put_u32(&mut buf, lc + 4, 16);
        lc += 16;

        put_u32(&mut buf, 20, (lc - 32) as u32);

        // Strings
        let s1 = b"HelloWorld\0";
        let s2 = b"CFTargetString\0";
        buf[0x2000..0x2000 + s1.len()].copy_from_slice(s1);
        let s2_off = 0x2000 + s1.len();
        buf[s2_off..s2_off + s2.len()].copy_from_slice(s2);
        let oslog = b"bt_oslog_marker\0";
        buf[0x2100..0x2100 + oslog.len()].copy_from_slice(oslog);

        // __cfstring (arm64e chained unauth rebase)
        put_u64(&mut buf, 0x4000, 0xc015_6ae1_0000_0005);
        put_u64(&mut buf, 0x4008, 0x7c8);
        put_u64(&mut buf, 0x4010, 0x0010_0000_0000_0000 | (s2_off as u64));
        put_u64(&mut buf, 0x4018, (s2.len() - 1) as u64);

        // __const vtable
        put_u64(&mut buf, 0x4100, 0x8001_1234_0000_1000);
        put_u64(&mut buf, 0x4108, 0x002a_0001_0000_1008);
        put_u64(&mut buf, 0x4110, base + 0x4000);

        // __text (_helper_fn with PAC prologue/epilogue + _main_fn)
        put_u32(&mut buf, 0x1000, 0xd503_237f); // pacibsp
        put_u32(&mut buf, 0x1004, 0xd65f_0fff); // retab
        let mut pc = base + 0x1008;
        let emit = |buf: &mut [u8], pc: &mut u64, word: u32| {
            put_u32(buf, (*pc - base) as usize, word);
            *pc += 4;
        };
        let w = encode_adrp(0, pc, base + 0x2000);
        emit(&mut buf, &mut pc, w);
        emit(&mut buf, &mut pc, encode_add_imm(0, 0, 0));
        let w = encode_adrp(1, pc, base + 0x4000);
        emit(&mut buf, &mut pc, w);
        emit(&mut buf, &mut pc, encode_add_imm(1, 1, 0));
        let w = encode_bl(pc, base + 0x1100);
        emit(&mut buf, &mut pc, w);
        let w = encode_adrp(2, pc, base + 0x4000);
        emit(&mut buf, &mut pc, w);
        emit(&mut buf, &mut pc, encode_ldr_u64(2, 2, 0x200));
        let w = encode_cbz(0, pc, base + 0x1000);
        emit(&mut buf, &mut pc, w);
        let w = encode_adrp(3, pc, base + 0x2000);
        emit(&mut buf, &mut pc, w);
        emit(&mut buf, &mut pc, encode_add_imm(3, 3, 0x100));
        emit(&mut buf, &mut pc, 0xd65f_03c0); // ret

        // strtab & symtab
        let names = ["_helper_fn", "_main_fn", "_CFLog", "_dispatch_once", "_kCFAllocatorDefault"];
        let mut str_pos = 1usize;
        let mut str_offsets = Vec::new();
        for name in &names {
            str_offsets.push(str_pos as u32);
            let b = name.as_bytes();
            buf[0x8200 + str_pos..0x8200 + str_pos + b.len()].copy_from_slice(b);
            str_pos += b.len() + 1;
        }
        put_u32(&mut buf, 0x8000, str_offsets[0]);
        buf[0x8004] = macho::N_SECT | macho::N_EXT;
        buf[0x8005] = 1;
        put_u64(&mut buf, 0x8008, base + 0x1000);
        put_u32(&mut buf, 0x8010, str_offsets[1]);
        buf[0x8014] = macho::N_SECT | macho::N_EXT;
        buf[0x8015] = 1;
        put_u64(&mut buf, 0x8018, base + 0x1008);
        for (k, &strx) in str_offsets[2..].iter().enumerate() {
            let off = 0x8000 + (k + 2) * 16;
            put_u32(&mut buf, off, strx);
            buf[off + 4] = macho::N_EXT;
        }

        // Indirect symtab
        put_u32(&mut buf, 0x8100, 2);
        put_u32(&mut buf, 0x8104, 3);
        put_u32(&mut buf, 0x8108, 4);

        buf
    }

    fn wrap_in_fat(arm64_slice: &[u8], arm64e_slice: &[u8]) -> Vec<u8> {
        let mut fat = Vec::new();
        fat.extend_from_slice(&macho::FAT_MAGIC.to_be_bytes());
        fat.extend_from_slice(&2u32.to_be_bytes());
        let off1 = 0x1000u32;
        let off2 = off1 + ((arm64_slice.len() as u32 + 0xfff) & !0xfff);
        fat.extend_from_slice(&macho::CPU_TYPE_ARM64.to_be_bytes());
        fat.extend_from_slice(&0u32.to_be_bytes());
        fat.extend_from_slice(&off1.to_be_bytes());
        fat.extend_from_slice(&(arm64_slice.len() as u32).to_be_bytes());
        fat.extend_from_slice(&12u32.to_be_bytes());
        fat.extend_from_slice(&macho::CPU_TYPE_ARM64.to_be_bytes());
        fat.extend_from_slice(&(0x8000_0000 | macho::CPU_SUBTYPE_ARM64E).to_be_bytes());
        fat.extend_from_slice(&off2.to_be_bytes());
        fat.extend_from_slice(&(arm64e_slice.len() as u32).to_be_bytes());
        fat.extend_from_slice(&12u32.to_be_bytes());
        fat.resize(off1 as usize, 0);
        fat.extend_from_slice(arm64_slice);
        fat.resize(off2 as usize, 0);
        fat.extend_from_slice(arm64e_slice);
        fat
    }

    #[test]
    fn parses_segments_sections_imports_strings_and_cfstrings() {
        let m = MachO::from_bytes(synthetic_macho(), PathBuf::from("synth")).unwrap();
        assert_eq!(m.arch_name(), "arm64e");
        assert!(!m.is_fat);
        assert_eq!(m.segments.len(), 4);
        assert_eq!(m.sections.len(), 7);

        let imports = m.imports(None, false);
        assert_eq!(imports.len(), 2);
        assert_eq!(imports[0].vma, 0x1_0000_1100);
        assert_eq!(imports[0].name, "_CFLog");
        assert_eq!(imports[1].vma, 0x1_0000_1110);
        assert_eq!(imports[1].name, "_dispatch_once");
        assert_eq!(m.imports(Some("dispatch"), false).len(), 1);
        assert_eq!(m.imports(Some("kCFAllocator"), true).len(), 1);

        let strings = m.strings(None, None);
        assert_eq!(strings.len(), 3);
        assert_eq!(strings[0].text, "HelloWorld");
        assert!(strings[0].cfstrings.is_empty());
        assert_eq!(strings[1].text, "CFTargetString");
        assert_eq!(strings[1].cfstrings, vec![0x1_0000_4000]);
        assert_eq!(strings[2].text, "bt_oslog_marker");
        assert_eq!(m.strings(Some("oslog"), None).len(), 1);
        assert_eq!(m.strings(None, Some(2)).len(), 2);
    }

    #[test]
    fn fat_binary_prefers_arm64e_slice() {
        let mut arm64 = synthetic_macho();
        put_u32(&mut arm64, 8, 0);
        let arm64e = synthetic_macho();
        let fat = wrap_in_fat(&arm64, &arm64e);
        let m = MachO::from_bytes(fat, PathBuf::from("fat-synth")).unwrap();
        assert!(m.is_fat);
        assert_eq!(m.arch_name(), "arm64e");
        assert_eq!(m.imports(None, false).len(), 2);
    }

    #[test]
    fn xrefs_find_vma_string_cfstring_stub_got_and_cond_branch() {
        let m = MachO::from_bytes(synthetic_macho(), PathBuf::from("synth")).unwrap();

        let (cnt, hits) = m.xref("CFTargetString", None).unwrap();
        assert_eq!(cnt, 2);
        assert!(hits.iter().any(|h| h.kind == XrefKind::CfString && h.site == 0x1_0000_4000));
        assert!(hits
            .iter()
            .any(|h| h.kind == XrefKind::AdrpAdd && h.target == 0x1_0000_4000 && h.caller.starts_with("_main_fn")));

        let (_, oslog_hits) = m.xref("bt_oslog_marker", None).unwrap();
        assert_eq!(oslog_hits.len(), 1);
        assert_eq!(oslog_hits[0].kind, XrefKind::AdrpAdd);
        assert_eq!(oslog_hits[0].target, 0x1_0000_2100);

        let (_, stub_hits) = m.xref("_CFLog", None).unwrap();
        assert_eq!(stub_hits.len(), 1);
        assert_eq!(stub_hits[0].kind, XrefKind::Bl);
        assert_eq!(stub_hits[0].target, 0x1_0000_1100);

        let (_, got_hits) = m.xref("_kCFAllocatorDefault", None).unwrap();
        assert_eq!(got_hits.len(), 1);
        assert_eq!(got_hits[0].kind, XrefKind::AdrpLdr);
        assert_eq!(got_hits[0].target, 0x1_0000_4200);

        let (_, cond_hits) = m.xref("0x100001000", None).unwrap();
        assert_eq!(cond_hits.len(), 1);
        assert_eq!(cond_hits[0].kind, XrefKind::CondBranch);
        assert_eq!(cond_hits[0].target, 0x1_0000_1000);
    }

    #[test]
    fn read_words_decodes_vtable_pac_and_chained_pointers() {
        let m = MachO::from_bytes(synthetic_macho(), PathBuf::from("synth")).unwrap();
        let words = m.read_words(0x1_0000_4100, 3, 8).unwrap();
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].decoded, Some(0x1_0000_1000));
        assert!(words[0].note.as_deref().unwrap().contains("_helper_fn"));
        assert_eq!(words[1].decoded, Some(0x1_0000_1008));
        assert!(words[1].note.as_deref().unwrap().contains("_main_fn"));
        assert_eq!(words[2].decoded, Some(0x1_0000_4000));
        assert!(words[2].note.as_deref().unwrap().contains("CFTargetString"));

        let w4 = m.read_words(0x1_0000_2000, 1, 4).unwrap();
        assert_eq!(w4[0].note.as_deref(), Some("\"Hell\""));
    }

    #[test]
    fn dis_annotates_pac_branches_stubs_strings_and_cfstrings() {
        let m = MachO::from_bytes(synthetic_macho(), PathBuf::from("synth")).unwrap();
        let pac = m.dis(0x1_0000_1000, 2).unwrap().join("\n");
        assert!(pac.contains("pacibsp") && pac.contains("retab"), "{pac}");

        let lines = m.dis(0x1_0000_1008, 11).unwrap();
        let joined = lines.join("\n");
        assert!(joined.contains("\"HelloWorld\""), "{joined}");
        assert!(joined.contains("CFString \"CFTargetString\""), "{joined}");
        assert!(joined.contains("stub _CFLog"), "{joined}");
        assert!(joined.contains("got _kCFAllocatorDefault"), "{joined}");
        assert!(joined.contains("_helper_fn"), "{joined}");
        assert!(joined.contains("\"bt_oslog_marker\""), "{joined}");
        assert!(m.dis(0x1_0000_1008, 0).is_err());
        assert!(m.dis(0x1_0000_1008, MAX_DIS_COUNT + 1).is_err());
    }

    #[test]
    fn cli_end_to_end_on_temp_file() {
        let path = std::env::temp_dir().join(format!("oneios-sym-macho-test-{}.bin", std::process::id()));
        std::fs::write(&path, synthetic_macho()).unwrap();
        let p = path.display().to_string();

        let run_cli = |args: &[&str]| -> (i32, String, String) {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            let code = run_with(&a, &mut out, &mut err);
            (code, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned())
        };

        let (c, o, e) = run_cli(&["sections", &p]);
        assert_eq!(c, 0, "{e}");
        assert!(o.contains("__auth_stubs") && o.contains("__cfstring"), "{o}");

        let (c, o, e) = run_cli(&["strings", &p, "--grep", "CFTarget"]);
        assert_eq!(c, 0, "{e}");
        assert!(o.contains("[cfstr=0x100004000]") && o.contains("\"CFTargetString\""), "{o}");

        let (c, o, e) = run_cli(&["imports", &p, "--grep", "CFLog"]);
        assert_eq!(c, 0, "{e}");
        assert!(o.contains("0x100001100") && o.contains("_CFLog"), "{o}");

        let (c, o, e) = run_cli(&["xref", &p, "CFTargetString"]);
        assert_eq!(c, 0, "{e}");
        assert!(o.contains("adrp+add") && o.contains("_main_fn"), "{o}");

        let (c, o, e) = run_cli(&["read", &p, "0x100004100", "3"]);
        assert_eq!(c, 0, "{e}");
        assert!(o.contains("_helper_fn") && o.contains("CFTargetString"), "{o}");

        let _ = std::fs::remove_file(&path);
    }
}
