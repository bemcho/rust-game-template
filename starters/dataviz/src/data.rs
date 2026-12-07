//! The data: points read from CSV text, and the colour bucket of a value.

/// One row of the data: where the point sits and the value it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: [f32; 3],
    pub value: f32,
}

/// Reads CSV text with the header `x,y,z,value`, skipping blank lines.
/// An error names the line it is on.
pub fn parse_points(text: &str) -> Result<Vec<Point>, String> {
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(at, line)| (at + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty());
    let (number, header) = lines.next().unwrap_or((1, ""));
    let names: Vec<&str> = header.split(',').map(str::trim).collect();
    if names != ["x", "y", "z", "value"] {
        return Err(format!("line {number}: the header must be x,y,z,value"));
    }
    lines
        .map(|(number, line)| parse_row(line).map_err(|error| format!("line {number}: {error}")))
        .collect()
}

/// One row's four numbers.
fn parse_row(line: &str) -> Result<Point, String> {
    let numbers = line
        .split(',')
        .map(|cell| match cell.trim().parse::<f32>() {
            Ok(number) if number.is_finite() => Ok(number),
            _ => Err(format!("{:?} is not a number", cell.trim())),
        })
        .collect::<Result<Vec<f32>, String>>()?;
    match numbers[..] {
        [x, y, z, value] => Ok(Point {
            position: [x, y, z],
            value,
        }),
        _ => Err(format!("expected 4 numbers, found {}", numbers.len())),
    }
}

/// The lowest and highest value, or `None` without points.
pub fn value_range(points: &[Point]) -> Option<(f32, f32)> {
    let values = points.iter().map(|point| point.value);
    let low = values.clone().reduce(f32::min)?;
    let high = values.reduce(f32::max)?;
    Some((low, high))
}

/// Which of `count` equal buckets over `range` holds `value`, from 0. The
/// top value goes in the last bucket, and a flat range in the first.
pub fn bucket(value: f32, (low, high): (f32, f32), count: usize) -> usize {
    if high <= low {
        return 0;
    }
    let share = (value - low) / (high - low);
    ((share * count as f32) as usize).min(count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_header_and_rows() {
        let points = parse_points("x,y,z,value\n1,2,3,4\n\n-1.5, 0, 2e1 ,0.5\n").unwrap();
        assert_eq!(
            points,
            [
                Point {
                    position: [1.0, 2.0, 3.0],
                    value: 4.0
                },
                Point {
                    position: [-1.5, 0.0, 20.0],
                    value: 0.5
                },
            ]
        );
    }

    #[test]
    fn a_bad_number_names_its_line() {
        let error = parse_points("x,y,z,value\n1,2,oops,4").unwrap_err();
        assert!(error.contains("line 2"), "{error}");
    }

    #[test]
    fn bad_headers_and_rows_are_errors() {
        for (text, line) in [
            ("", "line 1"),
            ("x,y,value\n1,2,3", "line 1"),
            ("x,y,z,value\n1,2,3", "line 2"),
            ("x,y,z,value\n\n1,2,3,4,5", "line 3"),
            ("x,y,z,value\n1,2,3,NaN", "line 2"),
        ] {
            let error = parse_points(text).unwrap_err();
            assert!(error.contains(line), "{text:?}: {error}");
        }
    }

    #[test]
    fn the_bundled_sample_parses() {
        let points = parse_points(include_str!("../data/sample.csv")).unwrap();
        assert!(points.len() >= 100, "{} points", points.len());
    }

    #[test]
    fn values_fall_into_equal_buckets() {
        let points = parse_points("x,y,z,value\n0,0,0,2\n0,0,0,10\n0,0,0,6").unwrap();
        let range = value_range(&points).unwrap();
        assert_eq!(range, (2.0, 10.0));
        assert_eq!(value_range(&[]), None);

        let buckets: Vec<usize> = [2.0, 3.0, 5.99, 6.0, 10.0]
            .map(|value| bucket(value, range, 4))
            .into();
        assert_eq!(buckets, [0, 0, 1, 2, 3]);
        // A flat range puts everything in the first bucket.
        assert_eq!(bucket(5.0, (5.0, 5.0), 4), 0);
    }
}
