//! The indexes built over every Panorama file of the game's two archives.
//!
//! cargo test -p s2-panorama --release --all-features --test index -- --ignored --nocapture

mod common;

use common::panorama_files;
use s2_panorama::index::Index;
use s2_testkit::Corpus;

#[test]
#[ignore = "reads the installed game"]
fn indexes_over_the_game() {
    let Some(corpus) = Corpus::open() else { return };
    let files = panorama_files(&corpus);
    let archives: Vec<&str> = files.iter().map(|g| g.archive.as_str()).fold(Vec::new(), |mut v, a| {
        if !v.contains(&a) {
            v.push(a);
        }
        v
    });
    let i = Index::build(files.iter().map(|g| (g.path.as_str(), &g.bytes[..])));
    let uses: usize = i.images.values().map(Vec::len).sum();
    let without: usize = i.images.values().flatten().filter(|u| u.size.is_none()).count();
    let edges: usize = i.includes.values().map(|v| v.len()).sum();
    let layouts_with_tokens: std::collections::BTreeSet<&String> = i.tokens.values().flatten().collect();
    println!("archives in order {archives:?}");
    println!("styles and layouts {}, with a table {}, table entries {}", i.files, i.tables, i.table_entries);
    println!("images {} named {uses} times ({without} with no table entry)", i.images.len());
    println!("tokens {} distinct in {} layouts", i.tokens.len(), layouts_with_tokens.len());
    println!("include edges {edges} from {} files", i.includes.len());
    let base = "panorama/styles/citadel_base_styles.vcss";
    println!("{base} included by {} files", i.included_by(base).len());
    let mut top: Vec<_> = i.images.iter().map(|(k, v)| (v.len(), k)).collect();
    top.sort();
    println!("most named images: {:?}", &top[top.len().saturating_sub(3)..]);
    let mut all = (0, 0, 0, std::collections::BTreeSet::new());
    for g in &files {
        if let Ok(f) = s2_panorama::File::parse(&g.bytes, g.kind) {
            let n = f.data().images().len();
            if matches!(g.kind, s2_panorama::Kind::Style | s2_panorama::Kind::Layout) {
                all.0 += 1;
                all.1 += usize::from(n > 0);
                all.2 += n;
                for im in f.data().images() {
                    all.3.insert((g.path.clone(), im.path.clone()));
                }
            }
        }
    }
    println!("without the path dedup: files {}, with a table {}, entries {}, distinct (path, image) {}", all.0, all.1, all.2, all.3.len());
    assert!(i.errors.is_empty(), "{:?}", i.errors);
    let naming: std::collections::BTreeSet<&String> = i.images.values().flatten().map(|u| &u.file).collect();
    println!("files that name an image {}", naming.len());
    // The first copy of each path: 951 styles and layouts are 941 paths (10 in both archives).
    assert_eq!((i.files, i.tables, i.table_entries, i.tokens.len()), (941, 307, 3480, 1742));
}
