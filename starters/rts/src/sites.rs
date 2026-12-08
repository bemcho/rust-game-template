//! Where things are on the map: the buildings the starter shows, and the ground
//! kept clear of them.

use gt_collision::{Footprint, Shape};

/// Where the view starts, and the default units with it: 86 m from the mesa's
/// rim.
pub const START: [f32; 2] = [330.0, -200.0];
/// The middle of the level pad, where `--units N` and the load test put units.
pub const PAD: [f32; 2] = [0.0, 0.0];
/// 5,000 units at 5 m spacing fit in `PAD` ± this.
pub const PAD_LOAD_HALF: f32 = 180.0;
/// The low corner of the area units wander in.
pub const WANDER_LOW: [f32; 2] = [-150.0, -150.0];
/// The high corner of the area units wander in.
pub const WANDER_HIGH: [f32; 2] = [150.0, 150.0];
/// The middle of the town's street.
pub const TOWN_CENTRE: [f32; 2] = [270.0, -270.0];
/// The middle of the walled compound.
pub const COMPOUND_CENTRE: [f32; 2] = [-300.0, -600.0];

/// A rectangle of ground that a building stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    /// Its middle, `[x, z]`.
    pub at: [f32; 2],
    /// Half its size along its own x and z axes.
    pub half: [f32; 2],
    /// Its turn about Y, in radians.
    pub yaw: f32,
}

impl Site {
    /// The ground the site covers.
    pub fn footprint(&self) -> Footprint {
        Footprint::new(Shape::Rect { half: self.half }, self.at, self.yaw)
    }
}

/// Two rows of three houses: lanes of 4 m between the columns, which only small
/// units pass, and a street of 10 m between the rows.
pub fn town() -> Vec<Site> {
    let [x, z] = TOWN_CENTRE;
    [-13.0, 13.0]
        .into_iter()
        .flat_map(|dz| {
            [-20.0, 0.0, 20.0].map(|dx| Site {
                at: [x + dx, z + dz],
                half: [8.0, 8.0],
                yaw: 0.0,
            })
        })
        .collect()
}

/// A closed square of walls, 60 m between their middles and 2 m thick, that
/// overlap at the corners.
pub fn compound() -> Vec<Site> {
    let [x, z] = COMPOUND_CENTRE;
    let wall = |at, half| Site { at, half, yaw: 0.0 };
    vec![
        wall([x, z - 30.0], [31.0, 1.0]),
        wall([x, z + 30.0], [31.0, 1.0]),
        wall([x - 30.0, z], [1.0, 31.0]),
        wall([x + 30.0, z], [1.0, 31.0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::land::{MESA_CENTRE, MESA_RADIUS};

    type Bounds = ([f32; 2], [f32; 2]);

    /// Whether two rectangles overlap or touch.
    fn meet((a_min, a_max): Bounds, (b_min, b_max): Bounds) -> bool {
        (0..2).all(|axis| a_min[axis] <= b_max[axis] && a_max[axis] >= b_min[axis])
    }

    fn around(centre: [f32; 2], half: f32) -> Bounds {
        (centre.map(|c| c - half), centre.map(|c| c + half))
    }

    fn bounds(site: &Site) -> Bounds {
        site.footprint().bounds()
    }

    /// The gaps between the neighbouring spans the sites cover along `axis`.
    fn gaps(sites: &[Site], axis: usize) -> Vec<f32> {
        let mut spans: Vec<(f32, f32)> = sites
            .iter()
            .map(|site| (bounds(site).0[axis], bounds(site).1[axis]))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        spans.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4);
        spans.windows(2).map(|pair| pair[1].0 - pair[0].1).collect()
    }

    fn all_close(found: &[f32], expected: &[f32]) -> bool {
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(f, e)| (f - e).abs() < 1e-4)
    }

    #[test]
    fn the_town_has_a_narrow_lane_and_a_wide_street() {
        let town = town();
        assert_eq!(town.len(), 6);
        let (columns, rows) = (gaps(&town, 0), gaps(&town, 1));
        assert!(all_close(&columns, &[4.0, 4.0]), "{columns:?}");
        assert!(all_close(&rows, &[10.0]), "{rows:?}");
    }

    #[test]
    fn the_compound_walls_overlap_at_the_corners() {
        let walls = compound();
        assert_eq!(walls.len(), 4);
        for wall in &walls {
            // It meets exactly the two walls that run the other way.
            let met = walls
                .iter()
                .filter(|other| *other != wall && meet(bounds(wall), bounds(other)))
                .count();
            assert_eq!(met, 2, "{wall:?}");
        }
        let inside = around(COMPOUND_CENTRE, 29.0);
        for wall in &walls {
            let (min, max) = bounds(wall);
            let overlaps = (0..2).all(|a| min[a] < inside.1[a] && max[a] > inside.0[a]);
            assert!(!overlaps, "{wall:?}");
        }
    }

    #[test]
    fn the_sites_keep_clear_of_the_units_the_load_test_and_the_mesa() {
        let kept_clear = [
            around(PAD, PAD_LOAD_HALF),
            (WANDER_LOW, WANDER_HIGH),
            around(START, 40.0),
        ];
        for site in town().into_iter().chain(compound()) {
            for area in kept_clear {
                assert!(!meet(bounds(&site), area), "{site:?} in {area:?}");
            }
            let from_mesa = (site.at[0] - MESA_CENTRE[0]).hypot(site.at[1] - MESA_CENTRE[1]);
            assert!(from_mesa >= MESA_RADIUS + 50.0, "{site:?}");
        }
    }
}
