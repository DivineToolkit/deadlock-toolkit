//! The entry for the installed build, checked against the game.
//!
//! cargo test -p dl-data --release --test corpus -- --ignored --nocapture

use s2_kv3::Value;
use s2_testkit::{Corpus, Filter, Report};
use s2_vpk::VpkArchive;

#[test]
#[ignore = "reads the installed game"]
fn the_entry_for_the_installed_build_matches_the_game() {
    // Like the sibling gates, a missing install skips (`open` says so on stderr).
    let Some(corpus) = Corpus::open() else { return };
    let install = corpus.install();
    let build = install.build_id();
    let data = build.map_or_else(dl_data::newest, dl_data::for_build);
    let covered = build.is_some_and(|b| data.covers(b));
    println!("build {build:?}: entry {:?}, covered {covered}", data.builds);
    let vpk = VpkArchive::open(install.game_vpk()).unwrap();
    let all: Vec<&str> = vpk.entries().iter().map(|e| e.path()).collect();
    let mut report = Report::default();
    let mut check = |group: &str, what: &str, ok: bool| if ok { report.pass(group) } else { report.fail(group, what, "not in the game") };

    let p = &data.paths;
    for f in [&p.particles.heat_template, &p.scripts.heroes, &p.scripts.abilities].into_iter().chain(&p.physics.donors) {
        check("file", f, vpk.get(f).is_some());
    }
    // A prefix: each hero's graph file starts with it.
    let hero = &p.animation.hero_graph;
    check("name", hero, all.iter().any(|x| x.starts_with(hero.as_str()) && x.ends_with(".vnmgraph_c")));
    for dir in [&p.particles.abilities, &p.animation.graphs, &p.materials.defaults, &p.panorama.images, &p.panorama.styles, &p.voice.events, &p.voice.sounds] {
        check("folder", dir, all.iter().any(|x| x.starts_with(dir.as_str()) && x.len() > dir.len()));
    }
    let hero_events = format!("{}{}", p.voice.events, p.voice.hero_events);
    check("name", &hero_events, all.iter().any(|x| x.starts_with(&hero_events)));
    let style = format!("/{}", p.panorama.hero_background);
    check("name", &style, all.iter().any(|x| x.ends_with(&style)));
    let menu = &p.animation.menu_graph;
    check("name", menu, all.iter().any(|x| x.starts_with(p.animation.graphs.as_str()) && x.contains(menu.as_str())));
    let clips = format!("/{}/", p.animation.clips);
    check("name", &clips, all.iter().any(|x| x.contains(&clips) && x.ends_with(".vnmclip_c")));

    // Loose files; the addons line is written by players, so it is not checked.
    let citadel = install.citadel_dir();
    check("loose", &p.localization.hero_names_english, citadel.join(&p.localization.hero_names).join(&p.localization.hero_names_english).is_file());
    check("loose", &p.install.gameinfo, citadel.join(&p.install.gameinfo).is_file());
    check("loose", &p.install.exe, install.root().join("game").join("bin").join("win64").join(&p.install.exe).is_file());

    // Every material key in some material.
    let k = &data.keys.material;
    let mut seen = [0usize; 6];
    corpus.for_each(&Filter { extensions: vec!["vmat_c".into()], ..Default::default() }, |item| {
        let Ok(doc) = s2_resource::kv3::data_document(item.bytes, Default::default()) else { return };
        let v = doc.to_value();
        let Some(params) = v.get(&k.textures).and_then(Value::as_array) else { return };
        seen[0] += 1;
        for param in params {
            let name = param.get(&k.name).and_then(Value::as_str);
            seen[1] += usize::from(name.is_some());
            seen[2] += usize::from(param.get(&k.value).and_then(Value::as_str).is_some());
            let Some(name) = name else { continue };
            seen[3] += usize::from(name.starts_with(k.color.as_str()));
            seen[4] += usize::from(name == k.transmissive_color);
            seen[5] += usize::from(name == k.outline_mask);
        }
    });
    for (key, count) in [&k.textures, &k.name, &k.value, &k.color, &k.transmissive_color, &k.outline_mask].into_iter().zip(seen) {
        println!("material key {key}: {count} textures or materials");
        check("material key", key, count > 0);
    }
    report.print();
    report.assert_all_pass();
    assert!(
        covered,
        "installed build {build:?} is outside every dl-data range ({:?} was used): add a new entry for it, or extend a range, in crates/dl-data/data",
        data.builds
    );
}
