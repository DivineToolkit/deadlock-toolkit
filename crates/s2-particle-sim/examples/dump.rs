//! Plays one compiled effect file and prints what every particle holds after each step, for tools that compare
//! simulations: one JSON object per line.
//! cargo run -p s2-particle-sim --release --example dump -- <file.vpcf_c> <particles.dll> [seed] [--explicit] [--approximate] [--lanes]
//! Reads commands from stdin, one per line: `point <index> <x y z> [<forward> <left> <up>]`, `step <seconds>`, `stop`. A point
//! without its axes keeps those it has.
//! `--explicit`: the seed is one the game gave. `--lanes`: with the places up to the end of the last block of four.

use std::error::Error;
use std::fmt::Display;
use std::io::{BufRead, Write};
use std::sync::Arc;

use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, AttributeKind, Cell, ControlPoint, Options, Particles, Program, Reciprocal, Sim, Tables};

fn main() -> Result<(), Box<dyn Error>> {
    let (flags, words): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let has = |name: &str| flags.iter().any(|f| f == name);
    let [file, library, seed @ ..] = &words[..] else { return Err("dump <file.vpcf_c> <particles.dll> [seed]".into()) };
    let seed = seed.first().map_or(Ok(1), |s| s.parse())?;
    let program = Program::build(&ParticleFile::read(&std::fs::read(file)?)?)?;
    let tables = Tables::from_particles_dll(&std::fs::read(library)?)?;
    let reciprocal = if has("--approximate") { Reciprocal::Approximate } else { Reciprocal::Exact };
    let options = if has("--explicit") { Options::seeded(seed) } else { Options::unseeded(seed) };
    let mut sim = Sim::new(Arc::new(program), Arc::new(tables), Options { reciprocal, ..options })?;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let words: Vec<&str> = line.split_whitespace().collect();
        match &words[..] {
            [] => {}
            ["point", index, x, y, z] => {
                sim.place_point(index.parse()?, [x.parse()?, y.parse()?, z.parse()?]);
            }
            ["point", index, numbers @ ..] => {
                sim.set_point(index.parse()?, point(numbers)?);
            }
            ["stop"] => {
                sim.stop_as_abilities_do();
            }
            ["step", seconds] => {
                sim.step(seconds.parse()?);
                writeln!(out, "{}", state(&sim, has("--lanes")))?;
                out.flush()?;
            }
            _ => return Err(format!("unknown command {line}").into()),
        }
    }
    Ok(())
}

fn point(numbers: &[&str]) -> Result<ControlPoint, Box<dyn Error>> {
    let v = numbers.iter().map(|n| n.parse()).collect::<Result<Vec<f32>, _>>()?;
    match v[..] {
        [x, y, z, a, b, c, d, e, f, g, h, i] => Ok(ControlPoint { position: [x, y, z], forward: [a, b, c], left: [d, e, f], up: [g, h, i] }),
        _ => Err("a point takes 3 or 12 numbers".into()),
    }
}

fn state(sim: &Sim, lanes: bool) -> String {
    let (p, t, r) = (sim.particles(), sim.time(), sim.random());
    let clocks = [("current", t.current), ("previous", t.previous), ("target", t.target), ("dt", t.dt), ("previous_dt", t.previous_dt)];
    let counters = [("ids", r.id_counter()), ("queries", r.queries()), ("seed", r.seed()), ("salt", r.salt())];
    let clocks = members(clocks.map(|(k, v)| (k, number(v))).into_iter().chain(counters.map(|(k, v)| (k, v.to_string()))));
    let stored: Vec<Attribute> = Attribute::all().filter(|a| !matches!(a.kind(), AttributeKind::Bones | AttributeKind::Opaque) && p.is_stored(*a)).collect();
    let places = if lanes { p.lanes() } else { p.len() };
    let now = members(stored.iter().map(|a| (a.name(), list((0..places).map(|i| cell(p.get(*a, i)))))));
    let initial = members(stored.iter().map(|a| (a.name(), at_creation(p, *a))));
    members([("count", p.len().to_string()), ("clocks", clocks), ("attributes", now), ("initial", initial)])
}

fn at_creation(p: &Particles, a: Attribute) -> String {
    list((0..p.len()).map(|i| cell(p.initial(a, i))))
}

fn cell(c: Cell) -> String {
    match c {
        Cell::Float(v) => number(v),
        Cell::Vector(v) => list(v.into_iter().map(number)),
        Cell::Int(v) => v.to_string(),
        Cell::Bones(v) => list(v.into_iter().map(|b| b.to_string())),
        _ => "null".to_owned(),
    }
}

/// The shortest digits that give the same bits again; NaN and Infinity as most readers of JSON take them.
fn number(v: f32) -> String {
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    format!("{v:?}")
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn members<K: Display>(items: impl IntoIterator<Item = (K, String)>) -> String {
    let items: Vec<String> = items.into_iter().map(|(k, v)| format!("\"{k}\": {v}")).collect();
    format!("{{{}}}", items.join(", "))
}
