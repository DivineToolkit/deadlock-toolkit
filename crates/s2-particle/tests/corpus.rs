//! Every particle system of the installed game's two archives.
//!
//! cargo test -p s2-particle --release --all-features --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;
use std::time::Instant;

use s2_particle::ParticleFile;
use s2_testkit::{Corpus, Filter, Report};

fn filter() -> Filter {
    Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None }
}

#[test]
#[ignore = "reads the installed game"]
fn every_particle_file_writes_back_byte_identical() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    let (mut functions, mut children, mut refs) = (0usize, 0usize, 0usize);
    let start = Instant::now();
    corpus.for_each(&filter(), |item| {
        let p = match ParticleFile::read(item.bytes) {
            Ok(p) => p,
            Err(e) => return report.fail("read", item.path, &e.to_string()),
        };
        let group = format!("{:?}/{}", p.kv3_version(), p.format());
        *formats.entry(group.clone()).or_default() += 1;
        let sys = p.system();
        functions += sys.all_functions().len();
        children += sys.children().len();
        refs += sys.references().len();
        match p.write() {
            Ok(out) if out == item.bytes => report.pass(&group),
            Ok(_) => report.fail(&group, item.path, "bytes differ"),
            Err(e) => report.fail(&group, item.path, &e.to_string()),
        }
    });
    println!(
        "{} files in {:.1} s; {functions} functions, {children} children, {refs} references",
        report.passed() + report.failed(),
        start.elapsed().as_secs_f64()
    );
    report.print();
    report.assert_all_pass();
}
