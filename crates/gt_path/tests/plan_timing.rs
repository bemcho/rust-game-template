//! How long orders take to plan on a large map. It is ignored by default; run it with
//! `cargo test --release -p gt_path --test plan_timing -- --ignored --nocapture`.

use std::sync::Arc;
use std::time::Instant;

use gt_path::{Agent, BLOCKED, Grid, Limits, OPEN, UnitPlan, plan_order};

const LOW: [f32; 2] = [-2048.0; 2];
const HIGH: [f32; 2] = [2048.0; 2];
const SIDE: usize = 4096;

/// A linear congruential generator: the same seed gives the same map.
struct Lcg(u32);

impl Lcg {
    fn below(&mut self, bound: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % bound
    }
}

fn open_map() -> Grid {
    Grid::new(LOW, SIDE as f32, 1.0, 3.0)
}

/// The cell of a point, for the table of what stands where.
fn cell(v: f32) -> usize {
    ((v - LOW[0]).max(0.0) as usize).min(SIDE)
}

/// 2,000 buildings of 10 to 40 m, a lake of 300 m radius in the middle and a cliff line
/// 1,000 m by 4 m at x = 800.
fn built_map() -> Grid {
    let mut rng = Lcg(7);
    let mut solid = vec![false; SIDE * SIDE];
    let mut block = |low: [f32; 2], high: [f32; 2]| {
        for z in cell(low[1])..cell(high[1]) {
            solid[z * SIDE + cell(low[0])..z * SIDE + cell(high[0])].fill(true);
        }
    };
    for _ in 0..2000 {
        let low = [(); 2].map(|()| LOW[0] + rng.below(SIDE as u32) as f32);
        let high = low.map(|v| v + 10.0 + rng.below(31) as f32);
        block(low, high);
    }
    block([798.0, -500.0], [802.0, 500.0]);

    let mut grid = open_map();
    grid.fill(LOW, HIGH, |at| {
        let lake = at[0].hypot(at[1]) <= 300.0;
        if lake || solid[cell(at[1]) * SIDE + cell(at[0])] {
            BLOCKED
        } else {
            OPEN
        }
    });
    grid
}

/// `count` units in a square about 100 m across from `low`; every `large`th is of 2 m radius,
/// the others of 0.5 m.
fn blob(low: [f32; 2], count: usize, large: Option<usize>) -> Vec<Agent> {
    let row = (count as f32).sqrt().ceil() as usize;
    let apart = 100.0 / row as f32;
    (0..count)
        .map(|i| Agent {
            at: [
                low[0] + (i % row) as f32 * apart,
                low[1] + (i / row) as f32 * apart,
            ],
            radius: match large {
                Some(every) if i % every == 0 => 2.0,
                _ => 0.5,
            },
        })
        .collect()
}

fn order(name: &str, grid: &Grid, agents: &[Agent], to: [f32; 2]) {
    let started = Instant::now();
    let plan = plan_order(grid, agents, to, &Limits::default());
    let wall = started.elapsed().as_secs_f32() * 1000.0;

    let mut fields = Vec::new();
    let mut failed = 0;
    for unit in &plan.units {
        match unit {
            UnitPlan::Route { field, .. } => {
                if !fields.iter().any(|seen| Arc::ptr_eq(seen, field)) {
                    fields.push(field.clone());
                }
            }
            UnitPlan::Failed => failed += 1,
        }
    }
    let bytes: usize = fields.iter().map(|field| field.bytes()).sum();
    println!(
        "{name}: search_ms {:.1}, expanded {}, field_ms {:.1}, cells {}, fields {} of {:.2} MiB, \
         wall_ms {wall:.1}, capped {}, failed {failed}",
        plan.timing.search_ms,
        plan.timing.expanded,
        plan.timing.field_ms,
        plan.timing.cells,
        fields.len(),
        bytes as f32 / (1024.0 * 1024.0),
        plan.capped,
    );
    if plan.class_ms.len() > 1 {
        let shared = (wall - plan.class_ms.values().sum::<f32>()).max(0.0);
        for (class, ms) in &plan.class_ms {
            println!(
                "  class {class}: {ms:.1} ms search+field, <= {:.1} ms including all {shared:.1} ms shared overhead",
                ms + shared
            );
        }
    }
}

fn fills() {
    let mut grid = open_map();
    let started = Instant::now();
    grid.fill(LOW, HIGH, |_| OPEN);
    println!("full fill: {:.1} ms", started.elapsed().as_secs_f32() * 1e3);

    // A building put up while a planner holds a snapshot: the tiles it writes are copied.
    let times = 100;
    let mut total = 0.0;
    for i in 0..times {
        let snapshot = grid.clone();
        let low = [-1000.0 + 17.0 * i as f32, 100.0];
        let started = Instant::now();
        grid.fill(low, low.map(|v| v + 40.0), |_| OPEN);
        total += started.elapsed().as_secs_f32() * 1e3;
        drop(snapshot);
    }
    println!(
        "40 x 40 m re-fill: {:.3} ms (mean of {times})",
        total / times as f32
    );
}

#[test]
#[ignore = "a benchmark: run it in release"]
fn plan_timing() {
    fills();

    let grid = built_map();
    let (from, to) = ([-1850.0, -1850.0], [1800.0, 1800.0]);
    order("1,000 across", &grid, &blob(from, 1000, None), to);
    order("5,000 across", &grid, &blob(from, 5000, None), to);
    order(
        "800 + 200 large across",
        &grid,
        &blob(from, 1000, Some(5)),
        to,
    );
    order(
        "100 for 400 m",
        &grid,
        &blob(from, 100, None),
        [-1400.0, -1800.0],
    );

    let mut walled = grid.clone();
    walled.fill([1750.0; 2], [1850.0; 2], |_| BLOCKED);
    walled.fill([1754.0; 2], [1846.0; 2], |_| OPEN);
    order(
        "1,000 into a closed compound",
        &walled,
        &blob(from, 1000, None),
        to,
    );
}
