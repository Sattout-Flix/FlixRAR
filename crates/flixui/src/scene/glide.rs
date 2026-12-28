//! A notch of the wheel glides as the browser's does (cc's ScrollOffsetAnimationCurve
//! for the mouse wheel): it eases in and out, cubic-bezier(.42, 0, .58, 1), over 6
//! to 12 frames of 60 a second, the further the shorter. Another notch on the way
//! sets a new end and goes on from where it is, as fast as it went.

#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    from: f64,
    pub to: f64,
    /// When it began and how long it takes, in ms.
    start: f64,
    length: f64,
    /// The first point of its curve; the second is (.58, 1).
    x1: f64,
    y1: f64,
}

const X1: f64 = 0.42;
const X2: f64 = 0.58;
const Y2: f64 = 1.0;

/// How long a glide this far takes, in ms: 12 frames up to 120 pixels, 6 from 480.
fn segment(delta: f64) -> f64 {
    const START: f64 = 120.0;
    const END: f64 = 480.0;
    const SHORTEST: f64 = 6.0;
    const LONGEST: f64 = 12.0;
    let slope = (SHORTEST - LONGEST) / (END - START);
    let frames = (LONGEST - START * slope + delta.abs() * slope).clamp(SHORTEST, LONGEST);
    frames / 60.0 * 1e3
}

/// A cubic Bézier from (0, 0) to (1, 1): where it is at `t` along one axis.
fn along(a: f64, b: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

/// How fast it goes along one axis at `t`.
fn pace(a: f64, b: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
}

impl Glide {
    pub fn new(from: f64, to: f64, now: f64) -> Glide {
        Glide { from, to, start: now, length: segment(to - from), x1: X1, y1: 0.0 }
    }

    pub fn end(&self) -> f64 {
        self.start + self.length
    }

    /// The point on the curve whose x is `x`, by Newton's way, else by halves.
    fn solve(&self, x: f64) -> f64 {
        let mut t = x;
        for _ in 0..8 {
            let err = along(self.x1, X2, t) - x;
            if err.abs() < 1e-7 {
                return t;
            }
            let d = pace(self.x1, X2, t);
            if d.abs() < 1e-6 {
                break;
            }
            t -= err / d;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        t = x;
        for _ in 0..40 {
            let v = along(self.x1, X2, t);
            if (v - x).abs() < 1e-7 {
                break;
            }
            if v < x { lo = t } else { hi = t }
            t = (lo + hi) / 2.0;
        }
        t
    }

    /// Where it is at `now`.
    pub fn at(&self, now: f64) -> f64 {
        if now >= self.end() || self.length <= 0.0 {
            return self.to;
        }
        let x = ((now - self.start) / self.length).max(0.0);
        let t = self.solve(x);
        self.from + (self.to - self.from) * along(self.y1, Y2, t)
    }

    /// How fast it goes at `now`, in pixels a ms.
    fn speed(&self, now: f64) -> f64 {
        if now >= self.end() || self.length <= 0.0 {
            return 0.0;
        }
        let t = self.solve(((now - self.start) / self.length).max(0.0));
        let dx = pace(self.x1, X2, t);
        let slope = if dx.abs() < 1e-9 { 0.0 } else { pace(self.y1, Y2, t) / dx };
        slope * (self.to - self.from) / self.length
    }

    /// Toward a new end from where it is now, as fast as it goes: no longer than
    /// it takes at that speed two and a half times over. None when it is there.
    pub fn toward(&self, to: f64, now: f64) -> Option<Glide> {
        let from = self.at(now);
        let delta = to - from;
        if delta.abs() < 0.01 {
            return None;
        }
        let v = self.speed(now);
        let bound = if v.abs() < 1e-5 { f64::INFINITY } else { (delta / v * 2.5).max(0.0) };
        let bound = if bound <= 0.0 { f64::INFINITY } else { bound };
        let length = segment(delta).min(bound);
        if length < 0.01 {
            return None;
        }
        let slope = (v * length / delta).clamp(-1000.0, 1000.0);
        Some(Glide { from, to, start: now, length, x1: X1, y1: X1 * slope })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_in_and_out() {
        let g = Glide::new(0.0, 90.0, 0.0);
        assert!((g.length - 200.0).abs() < 1e-9);
        assert_eq!(g.at(0.0), 0.0);
        assert!((g.at(100.0) - 45.0).abs() < 0.01);
        assert_eq!(g.at(200.0), 90.0);
        assert!(g.at(20.0) < 9.0 && g.at(180.0) > 81.0);
    }

    #[test]
    fn keeps_its_speed() {
        let g = Glide::new(0.0, 90.0, 0.0);
        let v = g.speed(100.0);
        let h = g.toward(180.0, 100.0).unwrap();
        assert!((h.at(100.0) - g.at(100.0)).abs() < 1e-6);
        assert!((h.speed(100.0) - v).abs() < 1e-3, "{} {}", h.speed(100.0), v);
        assert_eq!(h.at(h.end()), 180.0);
    }
}
