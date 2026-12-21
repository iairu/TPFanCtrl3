//! Fan curves: the "smart mode" decision logic, kept free of I/O so it can be tested.

/// EC fan register: fan disengaged from the level table, runs flat out.
pub const FULL: u8 = 0x40;
/// EC fan register: firmware controls the fan.
pub const AUTO: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Point {
    pub temp: i32,
    pub level: u8,
    /// Extra degrees required before stepping up to this point.
    pub up: i32,
    /// Extra degrees required before stepping down to this point.
    pub down: i32,
}

pub const fn pt(temp: i32, level: u8) -> Point {
    Point { temp, level, up: 0, down: 0 }
}

/// Order levels by airflow. AUTO sorts last: on a curve it means "too hot, let firmware decide".
pub fn rank(level: u8) -> i32 {
    match level {
        l if l & AUTO != 0 => 9,
        l if l & FULL != 0 => 8,
        l => (l & 7) as i32,
    }
}

pub fn from_rank(r: i32) -> u8 {
    match r {
        9.. => AUTO,
        8 => FULL,
        r => r.max(0) as u8,
    }
}

pub fn label(level: u8) -> String {
    match level {
        l if l & AUTO != 0 => "AUTO".into(),
        l if l & FULL != 0 => "MAX".into(),
        l => l.to_string(),
    }
}

/// Next active point for `temp`, given the active one.
///
/// Same behaviour as the C++ `SmartControl`: step up as soon as a higher point's
/// temperature is reached; step down only once the temperature has fallen to a *lower*
/// point's own temperature. That gap is built-in hysteresis, `up`/`down` widen it.
/// The C++ code inferred the active point from the EC register, which lost the
/// hysteresis whenever a curve topped out at 64 or 128; tracking the index fixes that.
pub fn step(points: &[Point], temp: i32, active: Option<usize>) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    let Some(cur) = active.filter(|&i| i < points.len()) else {
        return Some(points.iter().rposition(|p| temp >= p.temp).unwrap_or(0));
    };
    if let Some(j) = points.iter().rposition(|p| temp >= p.temp + p.up)
        && j > cur
    {
        return Some(j);
    }
    let lower = points[..cur].iter().position(|p| temp <= p.temp - p.down);
    Some(lower.unwrap_or(cur))
}

/// Sort points and force levels to never fall with rising temperature.
pub fn normalise(points: &mut Vec<Point>) {
    points.sort_by_key(|p| p.temp);
    points.dedup_by_key(|p| p.temp);
    let mut floor = 0;
    for p in points.iter_mut() {
        if rank(p.level) < floor {
            p.level = from_rank(floor);
        }
        floor = rank(p.level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const C: [Point; 5] = [pt(50, 0), pt(60, 1), pt(70, 2), pt(80, 4), pt(90, AUTO)];

    #[test]
    fn initial_level_ignores_hysteresis() {
        assert_eq!(step(&C, 20, None), Some(0));
        assert_eq!(step(&C, 60, None), Some(1));
        assert_eq!(step(&C, 99, None), Some(4));
        assert_eq!(step(&[], 99, None), None);
    }
    #[test]
    fn rises_immediately_and_falls_late() {
        assert_eq!(step(&C, 70, Some(1)), Some(2));
        assert_eq!(step(&C, 85, Some(0)), Some(3)); // jumps over points
        assert_eq!(step(&C, 61, Some(2)), Some(2)); // holds between points
        assert_eq!(step(&C, 60, Some(2)), Some(1));
        assert_eq!(step(&C, 40, Some(3)), Some(0));
    }
    #[test]
    fn auto_top_does_not_flap() {
        assert_eq!(step(&C, 88, Some(4)), Some(4));
        assert_eq!(step(&C, 80, Some(4)), Some(3));
    }
    #[test]
    fn explicit_hysteresis() {
        let c = [pt(50, 0), Point { temp: 60, level: 3, up: 3, down: 0 }, Point { temp: 70, level: 5, up: 0, down: 0 }];
        assert_eq!(step(&c, 62, Some(0)), Some(0));
        assert_eq!(step(&c, 63, Some(0)), Some(1));
        let d = [Point { temp: 50, level: 0, up: 0, down: 5 }, pt(60, 3)];
        assert_eq!(step(&d, 47, Some(1)), Some(1));
        assert_eq!(step(&d, 45, Some(1)), Some(0));
    }
    #[test]
    fn stale_index_is_reset() {
        assert_eq!(step(&C[..2], 65, Some(4)), Some(1));
    }
    #[test]
    fn normalise_makes_monotonic() {
        let mut v = vec![pt(70, 2), pt(50, 4), pt(60, 1), pt(60, 7)];
        normalise(&mut v);
        assert_eq!(v.iter().map(|p| (p.temp, p.level)).collect::<Vec<_>>(), [(50, 4), (60, 4), (70, 4)]);
    }
}
