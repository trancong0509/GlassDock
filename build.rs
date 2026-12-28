//! Zero-dependency Windows icon resource compiler (pure Rust COFF `.rsrc` emitter).
//! Reads `assets/glassdock.ico` and emits a valid x86_64 PE/COFF object containing
//! `RT_ICON` (3) and `RT_GROUP_ICON` (14) with `IMAGE_REL_AMD64_ADDR32NB` relocations,
//! linking directly via `cargo:rustc-link-arg-bins` without needing `rc.exe` or `windres.exe`.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/glassdock.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let ico = fs::read("assets/glassdock.ico").expect("read assets/glassdock.ico");
    let coff = build_icon_rsrc_coff(&ico);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj_path = out_dir.join("glassdock_icon.o");
    fs::write(&obj_path, coff).expect("write glassdock_icon.o");

    // Link icon resource into every binary executable (GlassDock.exe & GlassDockCorners.exe)
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_dir_header(out: &mut Vec<u8>, id_entries: u16) {
    push_u32(out, 0); // Characteristics
    push_u32(out, 0); // TimeDateStamp
    push_u16(out, 0); // MajorVersion
    push_u16(out, 0); // MinorVersion
    push_u16(out, 0); // NumberOfNamedEntries
    push_u16(out, id_entries); // NumberOfIdEntries
}

fn push_dir_entry(out: &mut Vec<u8>, id: u32, offset: u32, is_subdir: bool) {
    push_u32(out, id);
    let flagged = if is_subdir { offset | 0x8000_0000 } else { offset };
    push_u32(out, flagged);
}

fn align4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn build_icon_rsrc_coff(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6 && read_u16(ico, 0) == 0 && read_u16(ico, 2) == 1, "Invalid ICO header");
    let count = read_u16(ico, 4) as usize;
    assert!(count > 0 && ico.len() >= 6 + count * 16, "Invalid ICO directory");

    // 1. Extract individual icon image blobs and build RT_GROUP_ICON payload (GRPICONDIR)
    let mut grp = Vec::with_capacity(6 + count * 14);
    push_u16(&mut grp, 0); // idReserved
    push_u16(&mut grp, 1); // idType = 1 (icon)
    push_u16(&mut grp, count as u16);

    let mut icon_blobs: Vec<&[u8]> = Vec::with_capacity(count);
    for i in 0..count {
        let e = 6 + i * 16;
        let bytes_in_res = read_u32(ico, e + 8) as usize;
        let image_offset = read_u32(ico, e + 12) as usize;
        assert!(image_offset + bytes_in_res <= ico.len(), "ICO image out of bounds");
        icon_blobs.push(&ico[image_offset..image_offset + bytes_in_res]);

        // GRPICONDIRENTRY: first 12 bytes identical to ICONDIRENTRY + 2-byte nId (1..=count)
        grp.extend_from_slice(&ico[e..e + 12]);
        push_u16(&mut grp, (i + 1) as u16);
    }

    // 2. Compute exact byte offsets inside the `.rsrc` section
    // Layout:
    //   - Root Dir (2 types: RT_ICON=3, RT_GROUP_ICON=14): 16 + 2*8 = 32
    //   - Type 3 (RT_ICON) ID Dir (count entries):         16 + count*8
    //   - Type 14 (RT_GROUP_ICON) ID Dir (1 entry):        16 + 1*8 = 24
    //   - (count + 1) Language Dirs (each 1 entry 0x0409): (count + 1) * 24
    //   - (count + 1) IMAGE_RESOURCE_DATA_ENTRY structs:   (count + 1) * 16
    //   - Raw blobs (4-byte aligned): icon_blobs[0..count], then grp
    let total_items = count + 1;
    let off_root = 0u32;
    let off_icon_id_dir = off_root + 32;
    let off_grp_id_dir = off_icon_id_dir + (16 + (count as u32) * 8);
    let off_lang_dirs = off_grp_id_dir + 24;
    let off_data_entries = off_lang_dirs + (total_items as u32) * 24;
    let off_blobs_start = off_data_entries + (total_items as u32) * 16;

    // Precompute blob offsets & assemble raw blob buffer
    let mut blobs_buf = Vec::new();
    let mut blob_offsets = Vec::with_capacity(total_items);
    let mut blob_sizes = Vec::with_capacity(total_items);
    for blob in &icon_blobs {
        align4(&mut blobs_buf);
        blob_offsets.push(off_blobs_start + blobs_buf.len() as u32);
        blob_sizes.push(blob.len() as u32);
        blobs_buf.extend_from_slice(blob);
    }
    align4(&mut blobs_buf);
    blob_offsets.push(off_blobs_start + blobs_buf.len() as u32);
    blob_sizes.push(grp.len() as u32);
    blobs_buf.extend_from_slice(&grp);
    align4(&mut blobs_buf);

    // 3. Serialize `.rsrc` section + track COFF relocations for every DataEntry.OffsetToData
    let mut rsrc = Vec::with_capacity(off_blobs_start as usize + blobs_buf.len());
    let mut reloc_offsets = Vec::with_capacity(total_items);

    // Root dir (types MUST be sorted ascending: 3 then 14)
    push_dir_header(&mut rsrc, 2);
    push_dir_entry(&mut rsrc, 3, off_icon_id_dir, true); // RT_ICON
    push_dir_entry(&mut rsrc, 14, off_grp_id_dir, true); // RT_GROUP_ICON
    debug_assert_eq!(rsrc.len() as u32, off_icon_id_dir);

    // RT_ICON ID dir (IDs 1..=count)
    push_dir_header(&mut rsrc, count as u16);
    for i in 0..count {
        push_dir_entry(&mut rsrc, (i + 1) as u32, off_lang_dirs + (i as u32) * 24, true);
    }
    debug_assert_eq!(rsrc.len() as u32, off_grp_id_dir);

    // RT_GROUP_ICON ID dir (ID 1)
    push_dir_header(&mut rsrc, 1);
    push_dir_entry(&mut rsrc, 1, off_lang_dirs + (count as u32) * 24, true);
    debug_assert_eq!(rsrc.len() as u32, off_lang_dirs);

    // Language dirs (en-US = 0x0409)
    for i in 0..total_items {
        push_dir_header(&mut rsrc, 1);
        push_dir_entry(&mut rsrc, 0x0409, off_data_entries + (i as u32) * 16, false);
    }
    debug_assert_eq!(rsrc.len() as u32, off_data_entries);

    // IMAGE_RESOURCE_DATA_ENTRY structs
    for i in 0..total_items {
        reloc_offsets.push(rsrc.len() as u32); // OffsetToData field needs IMAGE_REL_AMD64_ADDR32NB
        push_u32(&mut rsrc, blob_offsets[i]);
        push_u32(&mut rsrc, blob_sizes[i]);
        push_u32(&mut rsrc, 0); // CodePage
        push_u32(&mut rsrc, 0); // Reserved
    }
    debug_assert_eq!(rsrc.len() as u32, off_blobs_start);

    rsrc.extend_from_slice(&blobs_buf);

    // 4. Wrap `.rsrc` in a standard x86_64 COFF object file
    let raw_data_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_data_ptr + rsrc.len() as u32;
    let symtab_ptr = reloc_ptr + (reloc_offsets.len() as u32) * 10;

    let mut coff = Vec::with_capacity(symtab_ptr as usize + 22);
    // IMAGE_FILE_HEADER (20 bytes)
    push_u16(&mut coff, 0x8664); // IMAGE_FILE_MACHINE_AMD64
    push_u16(&mut coff, 1); // NumberOfSections
    push_u32(&mut coff, 0); // TimeDateStamp
    push_u32(&mut coff, symtab_ptr); // PointerToSymbolTable
    push_u32(&mut coff, 1); // NumberOfSymbols
    push_u16(&mut coff, 0); // SizeOfOptionalHeader
    push_u16(&mut coff, 0); // Characteristics

    // IMAGE_SECTION_HEADER ".rsrc" (40 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut coff, 0); // VirtualSize
    push_u32(&mut coff, 0); // VirtualAddress
    push_u32(&mut coff, rsrc.len() as u32); // SizeOfRawData
    push_u32(&mut coff, raw_data_ptr); // PointerToRawData
    push_u32(&mut coff, reloc_ptr); // PointerToRelocations
    push_u32(&mut coff, 0); // PointerToLinenumbers
    push_u16(&mut coff, reloc_offsets.len() as u16); // NumberOfRelocations
    push_u16(&mut coff, 0); // NumberOfLinenumbers
    push_u32(&mut coff, 0x4000_0040); // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ

    // Section raw bytes
    coff.extend_from_slice(&rsrc);

    // COFF Relocation Table (10 bytes each)
    for off in reloc_offsets {
        push_u32(&mut coff, off); // VirtualAddress
        push_u32(&mut coff, 0); // SymbolTableIndex (symbol 0 = .rsrc)
        push_u16(&mut coff, 0x0003); // IMAGE_REL_AMD64_ADDR32NB
    }

    // COFF Symbol Table (1 symbol = 18 bytes): `.rsrc` static section symbol
    coff.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut coff, 0); // Value
    push_u16(&mut coff, 1); // SectionNumber (1-based)
    push_u16(&mut coff, 0); // Type
    coff.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
    coff.push(0); // NumberOfAuxSymbols

    // COFF String Table (4 bytes: total size = 4, empty)
    push_u32(&mut coff, 4);

    coff
}
