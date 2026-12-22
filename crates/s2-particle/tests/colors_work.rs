//! Recolouring every colour of a file costs work in proportion to the file, counted in allocations.

#![cfg(feature = "schema")]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use common::*;
use s2_kv3::{Node, Typed, Val, Version, WireType};
use s2_particle::typed::{Color, ColorValue};
use s2_particle::{Format, ParticleFile};

thread_local! {
    static COUNT: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

struct Counting;

fn count(size: usize) {
    // The thread's cell is gone while it shuts down.
    let _ = COUNT.try_with(|c| {
        let (n, bytes) = c.get();
        c.set((n + 1, bytes + size as u64));
    });
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        // SAFETY: the caller's contract.
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: the caller's contract.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn color(v: i64) -> Node {
    arr(vec![int(v % 256), int(v / 256 % 256), int(7)])
}

/// A list past 255 items.
fn long(items: Vec<Node>) -> Node {
    let items = items.into_iter().map(|n| n.value).collect();
    Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::Object, flag: None, items }))
}

/// A quarter of the sites in one gradient, the rest one per function.
fn many_sites(n: usize) -> ParticleFile {
    let stops = (0..n / 4).map(|i| obj(vec![("m_flPosition", dbl(0.0)), ("m_Color", color(i as i64))])).collect();
    let gradient = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_INTERP_GRADIENT")), ("m_Gradient", obj(vec![("m_Stops", arr(stops))]))]);
    let root = definition(vec![
        ("m_nBehaviorVersion", int(12)),
        ("m_Initializers", long((0..n - n / 4).map(|i| class("C_INIT_RandomColor", vec![("m_ColorMin", color(i as i64))])).collect())),
        ("m_Operators", typed_objects(vec![class("C_OP_SetVec", vec![("m_InputValue", gradient)])])),
    ]);
    ParticleFile::read(&file(root, Version::V5, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

/// Allocations and bytes asked for while listing and setting every colour.
fn recolour(n: usize) -> (u64, u64) {
    let mut p = many_sites(n);
    let before = COUNT.with(Cell::get);
    let sites = p.system().colors().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sites.len(), n);
    for site in &sites {
        p.set_color(&site.path, ColorValue::Bytes(Color::rgb(1, 2, 3))).unwrap_or_else(|e| panic!("{e}"));
    }
    let after = COUNT.with(Cell::get);
    assert!(p.system().colors().unwrap_or_else(|e| panic!("{e}")).iter().all(|s| s.value == ColorValue::Bytes(Color::rgb(1, 2, 3))));
    (after.0 - before.0, after.1 - before.1)
}

#[test]
fn recolouring_every_site_is_linear_in_the_sites() {
    let small = recolour(500);
    let large = recolour(2000);
    println!("500 sites: {} allocations, {} bytes; 2000 sites: {} allocations, {} bytes", small.0, small.1, large.0, large.1);
    // Four times the sites: linear work is about 4 times, quadratic about 16.
    assert!(large.0 < small.0 * 6, "allocations {} to {}", small.0, large.0);
    assert!(large.1 < small.1 * 6, "bytes {} to {}", small.1, large.1);
}
