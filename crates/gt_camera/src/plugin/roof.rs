//! An approximate floor for an overhead camera. Build once from world geometry.

use bevy::prelude::*;

/// Distances in world units. The defaults assume one unit per metre.
#[derive(Clone, Copy, Debug)]
pub struct RoofRules {
    pub cell: f32,
    /// Maximum spacing along a sampled triangle edge.
    pub sample: f32,
    /// Added to the highest sample before spreading and interpolation.
    pub clearance: f32,
    /// Height lost per unit of horizontal travel away from an obstacle.
    pub slope: f32,
    /// Extend the grid this far beyond the geometry on each side.
    pub margin: f32,
    pub max_cells: usize,
    /// Limit work even for a vertical face with a tiny footprint.
    pub max_samples_per_face: usize,
}

impl Default for RoofRules {
    fn default() -> Self {
        Self {
            cell: 0.5,
            sample: 0.35,
            clearance: 1.3,
            slope: 2.0,
            margin: 50.0,
            max_cells: 16_000_000,
            max_samples_per_face: 16_000_000,
        }
    }
}

/// A rounded obstacle, such as a tree canopy, modelled as an upright ellipsoid.
#[derive(Clone, Copy, Debug)]
pub struct Crown {
    pub centre: Vec3,
    pub radius: f32,
    pub half_height: f32,
}

impl Crown {
    fn corners(self) -> [Vec3; 2] {
        let half = Vec3::new(self.radius, self.half_height, self.radius);
        [self.centre - half, self.centre + half]
    }
}

/// Why the camera floor could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofError {
    Empty,
    Rules,
    Geometry,
    TooWide,
    TooManySamples,
}

impl std::fmt::Display for RoofError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Empty => "a roof map needs at least one triangle or crown",
            Self::Rules => "invalid cell, sampling, clearance, slope or margin for the roof map",
            Self::Geometry => {
                "roof geometry needs finite coordinates and positive crown dimensions"
            }
            Self::TooWide => "roof grid exceeds its cell or coordinate limit",
            Self::TooManySamples => "a roof triangle exceeds the sample budget",
        })
    }
}

impl std::error::Error for RoofError {}

// Preceding cells in scan order, including knight moves for rounder slopes.
const PASSED: [IVec2; 8] = [
    IVec2::new(-1, 0),
    IVec2::new(0, -1),
    IVec2::new(-1, -1),
    IVec2::new(1, -1),
    IVec2::new(-2, -1),
    IVec2::new(-1, -2),
    IVec2::new(1, -2),
    IVec2::new(2, -1),
];

/// A bilinearly sampled camera floor above static geometry. This is a visual
/// approximation. Thin edges can lose some clearance in interpolation.
#[derive(Debug)]
pub struct RoofMap {
    first: IVec2,
    size: IVec2,
    cell: f32,
    heights: Vec<f32>,
}

impl RoofMap {
    /// Build from world-space triangles and optional rounded obstacles.
    /// Call off the main thread for large maps.
    pub fn new(faces: &[[Vec3; 3]], crowns: &[Crown], rules: RoofRules) -> Result<Self, RoofError> {
        if faces.is_empty() && crowns.is_empty() {
            return Err(RoofError::Empty);
        }
        if ![
            rules.cell,
            rules.sample,
            rules.clearance,
            rules.slope,
            rules.margin,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v >= 0.0)
            || rules.cell == 0.0
            || rules.sample == 0.0
            || !(rules.cell * rules.slope * 5_f32.sqrt()).is_finite()
        {
            return Err(RoofError::Rules);
        }
        if crowns
            .iter()
            .any(|c| c.radius <= 0.0 || c.half_height <= 0.0)
        {
            return Err(RoofError::Geometry);
        }
        let mut low = Vec2::MAX;
        let mut high = Vec2::MIN;
        for point in faces
            .iter()
            .flatten()
            .copied()
            .chain(crowns.iter().flat_map(|c| c.corners()))
        {
            if !point.is_finite() || !(point.y + rules.clearance).is_finite() {
                return Err(RoofError::Geometry);
            }
            low = low.min(point.xz());
            high = high.max(point.xz());
        }
        let margin = Vec2::splat(rules.margin);
        let first = ((low - margin) / rules.cell).floor();
        let last = ((high + margin) / rules.cell).floor();
        // Keep cell differences and the two extra neighbour steps in i32.
        if first.abs().max(last.abs()).max_element() >= (i32::MAX / 2) as f32 {
            return Err(RoofError::TooWide);
        }
        let first = first.as_ivec2();
        let size = last.as_ivec2() - first + IVec2::ONE;
        let cells = (size.x as usize).saturating_mul(size.y as usize);
        if cells > rules.max_cells || cells > isize::MAX as usize / size_of::<f32>() {
            return Err(RoofError::TooWide);
        }
        let mut map = Self {
            first,
            size,
            cell: rules.cell,
            heights: vec![f32::MIN; cells],
        };
        for &face in faces {
            map.raise(face, rules)?;
        }
        for &crown in crowns {
            map.raise_over(crown);
        }
        for height in &mut map.heights {
            *height += rules.clearance;
        }
        map.lay_slope(rules.slope);
        Ok(map)
    }

    fn cell_of(&self, point: Vec3) -> IVec2 {
        (point.xz() / self.cell).floor().as_ivec2()
    }

    fn raise(&mut self, [a, b, c]: [Vec3; 3], rules: RoofRules) -> Result<(), RoofError> {
        let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let steps = (longest / rules.sample).ceil().max(1.0) as u32;
        let n = u64::from(steps);
        if (n + 1).saturating_mul(n + 2) / 2 > rules.max_samples_per_face as u64 {
            return Err(RoofError::TooManySamples);
        }
        let pace = 1.0 / steps as f32;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let point = a + (b - a) * (i as f32 * pace) + (c - a) * (j as f32 * pace);
                let cell = self
                    .cell_of(point)
                    .clamp(self.first, self.first + self.size - IVec2::ONE);
                let index = self.index(cell).expect("clamped to the grid");
                self.heights[index] = self.heights[index].max(point.y);
            }
        }
        Ok(())
    }

    fn raise_over(&mut self, crown: Crown) {
        let [from, to] = crown.corners().map(|at| self.cell_of(at));
        let middle = crown.centre.xz();
        for z in from.y..=to.y {
            for x in from.x..=to.x {
                let cell = IVec2::new(x, z);
                let corner = cell.as_vec2() * self.cell;
                let nearest = middle.clamp(corner, corner + Vec2::splat(self.cell));
                let away = middle.distance(nearest) / crown.radius;
                if away <= 1.0 {
                    let top = crown.centre.y + crown.half_height * (1.0 - away * away).sqrt();
                    let index = self.index(cell).expect("grid includes the crown bounds");
                    self.heights[index] = self.heights[index].max(top);
                }
            }
        }
    }

    fn lay_slope(&mut self, slope: f32) {
        let falls = PASSED.map(|step| step.as_vec2().length() * self.cell * slope);
        let cells = 0..self.heights.len();
        for index in cells.clone() {
            self.lean_on_neighbours(index, 1, &falls);
        }
        for index in cells.rev() {
            self.lean_on_neighbours(index, -1, &falls);
        }
    }

    fn lean_on_neighbours(&mut self, index: usize, sweep: i32, falls: &[f32; 8]) {
        let width = self.size.x as usize;
        let at = self.first + IVec2::new((index % width) as i32, (index / width) as i32);
        self.heights[index] = PASSED
            .iter()
            .zip(falls)
            .filter_map(|(&step, &fall)| Some(self.heights[self.index(at + step * sweep)?] - fall))
            .fold(self.heights[index], f32::max);
    }

    fn holds(&self, cell: IVec2) -> bool {
        cell.cmpge(self.first).all() && cell.cmplt(self.first + self.size).all()
    }

    fn index(&self, cell: IVec2) -> Option<usize> {
        self.holds(cell).then(|| {
            let at = cell - self.first;
            at.y as usize * self.size.x as usize + at.x as usize
        })
    }

    /// Minimum eye Y at the supplied XZ position, or `None` beyond the grid.
    pub fn height(&self, at: Vec3) -> Option<f32> {
        // The cell is found as the build found it, and compared as an integer: far out,
        // a last cell and its end have the same `f32`.
        if !at.xz().is_finite() || !self.holds(self.cell_of(at)) {
            return None;
        }
        let point = at.xz() / self.cell;
        let last = self.first + self.size - IVec2::ONE;
        let position = (point - Vec2::splat(0.5)).clamp(self.first.as_vec2(), last.as_vec2());
        let share = position - position.floor();
        let cell = position.floor().as_ivec2();
        let corner = |x, z| Some(self.heights[self.index((cell + IVec2::new(x, z)).min(last))?]);
        let row = |z| Some(corner(0, z)? * (1.0 - share.x) + corner(1, z)? * share.x);
        Some(row(0)? * (1.0 - share.y) + row(1)? * share.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_diagonal_wall_holds_the_eye_along_its_whole_length() {
        let start = Vec3::new(-10.0, 0.0, -6.5);
        let end = -start;
        let up = Vec3::Y * 10.0;
        let map = RoofMap::new(
            &[[start, end, end + up], [end + up, start + up, start]],
            &[],
            RoofRules::default(),
        )
        .unwrap();
        for step in 0..=400 {
            let at = start.lerp(end, step as f32 / 400.0);
            assert!(map.height(at).unwrap() >= 10.0, "{at:?}");
        }
    }

    #[test]
    fn a_flat_roof_lifts_the_eye_before_the_edge_in_each_direction() {
        let roof = |x, z| Vec3::new(x, 8.0, z);
        let [a, b, c, d] = [
            roof(0.0, 0.0),
            roof(4.0, 0.0),
            roof(4.0, 4.0),
            roof(0.0, 4.0),
        ];
        let rules = RoofRules {
            margin: 10.0,
            ..Default::default()
        };
        let map = RoofMap::new(&[[a, b, c], [c, d, a]], &[], rules).unwrap();
        let top = 8.0 + rules.clearance;
        assert!((map.height(roof(2.0, 2.0)).unwrap() - top).abs() < 1e-3);
        for (x, z, away) in [(7.0, 2.0, 3.0), (2.0, -3.0, 3.0), (7.0, 8.0, 5.0)] {
            let expected = top - rules.slope * away;
            let height = map.height(roof(x, z)).unwrap();
            assert!((height - expected).abs() < 1.2, "{height} at ({x}, {z})");
        }
        assert_eq!(map.height(roof(15.0, 0.0)), None);
        assert_eq!(map.height(Vec3::splat(f32::MAX)), None);
        assert_eq!(map.height(Vec3::splat(-f32::MAX)), None);
        assert_eq!(map.height(Vec3::NAN), None);
    }

    #[test]
    fn a_rounded_crown_lifts_the_eye_less_near_its_edge() {
        let crown = Crown {
            centre: Vec3::Y * 3.0,
            radius: 8.0,
            half_height: 3.0,
        };
        let rules = RoofRules::default();
        let map = RoofMap::new(&[], &[crown], rules).unwrap();
        for (x, top) in [(0.0, 6.0), (4.8, 5.4), (-4.8, 5.4)] {
            let height = map.height(Vec3::X * x).unwrap();
            assert!((height - top - rules.clearance).abs() < 0.2);
        }
        assert!(map.height(Vec3::X * 12.0).unwrap() < 0.0);
    }

    #[test]
    fn custom_slope_and_cell_size_interpolate_between_cell_centres() {
        let rules = RoofRules {
            cell: 1.0,
            margin: 3.0,
            slope: 0.5,
            clearance: 2.0,
            ..Default::default()
        };
        let point = Vec3::new(-0.5, 6.0, -0.5);
        let map = RoofMap::new(&[[point; 3]], &[], rules).unwrap();
        assert_eq!(map.height(point), Some(8.0));
        assert_eq!(map.height(point + Vec3::X * 0.5), Some(7.75));
        assert_eq!(map.height(point - Vec3::X * 2.0), Some(7.0));
    }

    #[test]
    fn a_single_cell_needs_no_padding_to_cover_its_sample() {
        let point = Vec3::new(0.0, 5.0, 0.0);
        let rules = RoofRules {
            margin: 0.0,
            ..Default::default()
        };
        let map = RoofMap::new(&[[point; 3]], &[], rules).unwrap();
        assert_eq!(map.height(point), Some(5.0 + rules.clearance));
        assert_eq!(map.height(point - Vec3::X * 0.01), None);
        // Cell 16,777,216: an `f32` cannot tell it from the cell after it.
        let far = Vec3::new(8_388_608.0, 5.0, 0.0);
        let map = RoofMap::new(&[[far; 3]], &[], rules).unwrap();
        assert_eq!(map.height(far), Some(5.0 + rules.clearance));
    }

    #[test]
    fn empty_invalid_or_excessive_geometry_is_refused() {
        let rules = RoofRules::default();
        let build = |face| RoofMap::new(&[face], &[], rules).unwrap_err();
        assert_eq!(RoofMap::new(&[], &[], rules).unwrap_err(), RoofError::Empty);
        assert_eq!(build([Vec3::splat(f32::NAN); 3]), RoofError::Geometry);
        assert_eq!(
            build([Vec3::ZERO, Vec3::X, Vec3::splat(1e5)]),
            RoofError::TooWide
        );
        assert_eq!(
            build([Vec3::ZERO, Vec3::Y * 1e5, Vec3::X]),
            RoofError::TooManySamples
        );
        let bad = RoofRules { cell: 0.0, ..rules };
        assert_eq!(
            RoofMap::new(&[[Vec3::ZERO; 3]], &[], bad).unwrap_err(),
            RoofError::Rules
        );
    }
}
