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

/// Keeps the fan from following every flicker of the temperature. Processors jump by 20 degrees and back within
/// a second; a curve that reacts to each reading makes the fan speed up and slow down all the time.
#[derive(Default)]
pub struct Steady { smooth: Option<f32>, held: f32 }

impl Steady {
    /// Seconds in which the smoothed temperature covers two thirds of a jump.
    const RISE: f32 = 8.0;
    const FALL: f32 = 15.0;
    /// Seconds for which a level is kept before a lower one may follow.
    const HOLD: f32 = 20.0;
    /// From here on every reading counts at once.
    pub const HOT: i32 = 85;

    /// Like `step`, `dt` seconds after the last call.
    pub fn step(&mut self, points: &[Point], temp: i32, active: Option<usize>, dt: f32) -> Option<usize> {
        let t = temp as f32;
        let old = self.smooth.filter(|_| active.is_some()).unwrap_or(t);
        let s = old + (t - old) * (1.0 - (-dt / if t > old { Self::RISE } else { Self::FALL }).exp());
        let s = if temp >= Self::HOT { s.max(t) } else { s };
        self.smooth = Some(s);
        self.held += dt;
        let next = step(points, s.round() as i32, active);
        if next < active && self.held < Self::HOLD { return active }
        if next != active { self.held = 0.0 }
        next
    }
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
    /// Level changes in ten minutes of light work: about 60 degrees, with a short spike every quarter of a minute.
    fn changes(steady: bool) -> usize {
        let c = [pt(50, 0), pt(60, 1), pt(70, 2), pt(80, 4), pt(90, 7)];
        let (mut s, mut at, mut n) = (Steady::default(), None, 0);
        for i in 0..200 {
            let t = match i % 5 { 0 => 82, 1 => 66, 2 => 58, 3 => 52, _ => 50 };
            let next = if steady { s.step(&c, t, at, 3.0) } else { step(&c, t, at) };
            n += (at.is_some() && next != at) as usize;
            at = next;
        }
        n
    }
    #[test]
    fn steady_ignores_spikes() {
        assert!(changes(false) > 60, "{}", changes(false));
        assert!(changes(true) <= 3, "{}", changes(true));
    }
    #[test]
    fn steady_follows_real_load_and_heat() {
        let mut s = Steady::default();
        let mut at = s.step(&C, 50, None, 3.0);
        assert_eq!(at, Some(0));
        let mut secs = 0;
        while at != Some(3) { at = s.step(&C, 84, at, 3.0); secs += 3; assert!(secs <= 30) }
        // Hot: at once.
        let mut s = Steady::default();
        s.step(&C, 50, None, 3.0);
        assert_eq!(s.step(&C, 92, Some(0), 3.0), Some(4));
        // Down again, but not before the hold time.
        let (mut at, mut secs) = (Some(4), 0);
        while at == Some(4) { at = s.step(&C, 40, at, 3.0); secs += 3; assert!(secs < 60) }
        assert!(secs >= 20);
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
