//! The container gate on the installed game's archives.
//!
//! cargo test -p s2-resource --release --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;

use s2_resource::rerl::{self, resource_id};
use s2_resource::{FourCC, Header, Resource, ResourceBuf, ResourceError};
use s2_testkit::{Corpus, Report};
use s2_vpk::{VpkArchive, VpkEntry};

/// Textures and sounds are 33 GB of the 35: every 50th of them is read whole.
const SAMPLED: &[&str] = &["vtex_c", "vsnd_c"];
const EVERY: usize = 50;

// Every compiled file of every archive, in tree order.
fn each_resource(corpus: &Corpus, mut f: impl FnMut(&VpkArchive, VpkEntry<'_>)) {
    for path in corpus.archives() {
        let vpk = VpkArchive::open(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        for e in vpk.entries().iter().filter(|e| e.extension().ends_with("_c")) {
            f(&vpk, e);
        }
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_header_and_table_is_where_the_writer_puts_them() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut nulls: BTreeMap<String, usize> = BTreeMap::new();
    each_resource(&corpus, |vpk, e| {
        let len = e.size() as usize;
        let mut head = vpk.read_range(e, 0, 16).unwrap();
        let mut header = Header::parse(&head, len);
        if let Err(ResourceError::TooShort { need, .. }) = header {
            head = vpk.read_range(e, 0, need).unwrap();
            header = Header::parse(&head, len);
        }
        let header = match header {
            Ok(h) => h,
            Err(err) => return report.fail(e.extension(), e.path(), &err.to_string()),
        };
        let table_end = 16 + 12 * header.blocks.len();
        // A null entry has no position and takes no space: the writer must give it back as offset 0 with its stored size.
        let buf = if header.blocks.iter().any(|b| b.is_null()) {
            *nulls.entry(e.extension().to_owned()).or_default() += 1;
            let mut file = head[..table_end].to_vec();
            file.resize(header.end(), 0);
            match Resource::parse(&file) {
                Ok(r) => r.to_buf(),
                Err(err) => return report.fail(e.extension(), e.path(), &err.to_string()),
            }
        } else {
            // The same kinds and sizes through the writer give the same header and table.
            let mut buf = ResourceBuf::new(header.version);
            for b in &header.blocks {
                buf.push(b.kind, vec![0; b.size]).unwrap();
            }
            buf
        };
        if buf.encode()[..table_end] == head[..table_end] {
            report.pass(e.extension());
        } else {
            report.fail(e.extension(), e.path(), "header or table differs");
        }
    });
    report.print();
    println!("files with null blocks: {nulls:?}");
    report.assert_all_pass();
}

#[test]
#[ignore = "reads the installed game"]
fn every_resource_rewrites_byte_for_byte() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_resource(&corpus, |vpk, e| {
        let ext = e.extension();
        let n = seen.entry(ext.to_owned()).or_default();
        *n += 1;
        if SAMPLED.contains(&ext) && *n % EVERY != 1 {
            return;
        }
        let bytes = vpk.read_verified(e).unwrap();
        let r = match Resource::parse(&bytes) {
            Ok(r) => r,
            Err(err) => return report.fail(ext, e.path(), &err.to_string()),
        };
        if r.to_buf().encode() == bytes {
            report.pass(ext);
        } else {
            report.fail(ext, e.path(), "rewrite differs");
        }
        let Some((i, block)) = r.find(FourCC::RERL) else { return };
        let group = format!("RERL/{ext}");
        let refs = match rerl::read(block) {
            Ok(refs) => refs,
            Err(err) => return report.fail(&group, e.path(), &err.to_string()),
        };
        let mut buf = r.to_buf();
        buf.replace(i, rerl::write(&refs)).unwrap();
        if refs.iter().any(|x| x.id != resource_id(&x.name)) {
            report.fail(&group, e.path(), "id is not the hash of the name");
        } else if buf.encode() != bytes {
            report.fail(&group, e.path(), "rewritten list differs");
        } else {
            report.pass(&group);
        }
    });
    report.print();
    report.assert_all_pass();
}

/// Every DATA block that holds KeyValues3 reads as a document through the container.
#[cfg(feature = "kv3")]
#[test]
#[ignore = "reads the installed game"]
fn every_kv3_data_block_reads_as_a_document() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    each_resource(&corpus, |vpk, e| {
        if SAMPLED.contains(&e.extension()) {
            return;
        }
        let bytes = vpk.read_verified(e).unwrap();
        let Some(data) = Resource::parse(&bytes).ok().and_then(|r| r.data().ok()) else { return };
        // The binary KV3 magics: a version byte, then `3VK`; or the legacy `VKV\x03`.
        let magic = data.get(..4).map(|m| u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
        if !magic.is_some_and(|m| m & 0xFFFF_FF00 == 0x4B56_3300 || m == 0x0356_4B56) {
            return;
        }
        match s2_resource::kv3::data_document(&bytes, Default::default()) {
            Ok(_) => report.pass(e.extension()),
            Err(err) => report.fail(e.extension(), e.path(), &err.to_string()),
        }
    });
    report.print();
    report.assert_all_pass();
}
