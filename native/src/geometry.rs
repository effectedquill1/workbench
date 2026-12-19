use std::f64::consts::{FRAC_PI_2, TAU};

const RX: f64 = 0.30;
const RY: f64 = 0.34;

/// Normalized 2D coordinate in `[0.0, 1.0]` stage space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    /// Linearly interpolates between `self` and `end` at factor `t`.
    pub fn lerp(self, end: Self, t: f64) -> Self {
        Self {
            x: self.x + (end.x - self.x) * t,
            y: self.y + (end.y - self.y) * t,
        }
    }
}

/// Normalized project node center on an ellipse around `(0.5, 0.5)` with radii `0.30` and `0.34`.
pub fn ring(index: usize, count: usize) -> Point {
    match count {
        0 => Point { x: 0.5, y: 0.5 },
        1 => Point {
            x: 0.5,
            y: 0.5 - RY,
        },
        2 => Point {
            x: if index.is_multiple_of(2) {
                0.5 - RX
            } else {
                0.5 + RX
            },
            y: 0.5,
        },
        3 => match index % 3 {
            0 => Point {
                x: 0.5 - RX * 0.75_f64.sqrt(),
                y: 0.5 - RY * 0.5,
            },
            1 => Point {
                x: 0.5 + RX * 0.75_f64.sqrt(),
                y: 0.5 - RY * 0.5,
            },
            _ => Point {
                x: 0.5,
                y: 0.5 + RY,
            },
        },
        n => {
            let angle = -FRAC_PI_2 + TAU * ((index % n) as f64) / (n as f64);
            Point {
                x: 0.5 + RX * angle.cos(),
                y: 0.5 + RY * angle.sin(),
            }
        }
    }
}

/// Centered tree column `x` fraction for branch `index` out of `count`.
pub fn branch(index: usize, count: usize) -> f64 {
    match count {
        0 | 1 => 0.5,
        2 => {
            if index.is_multiple_of(2) {
                0.30
            } else {
                0.70
            }
        }
        3 => [0.18, 0.5, 0.82][index % 3],
        n => 0.18 + 0.64 * ((index % n) as f64) / ((n - 1) as f64),
    }
}

/// Clamped cubic ease-out curve mapping `[0.0, 1.0]` to `[0.0, 1.0]`.
pub fn ease(t: f64) -> f64 {
    if t.is_nan() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let u = 1.0 - t;
    1.0 - u * u * u
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn lerp_and_ease() {
        let a = Point { x: 0.2, y: 0.4 };
        let b = Point { x: 0.8, y: 0.9 };
        assert_eq!(a.lerp(b, 0.0), a);
        assert_eq!(a.lerp(b, 1.0), b);
        let mid = a.lerp(b, 0.5);
        assert!(approx(mid.x, 0.5) && approx(mid.y, 0.65));

        assert_eq!(ease(-0.5), 0.0);
        assert_eq!(ease(0.0), 0.0);
        assert!(approx(ease(0.5), 0.875));
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(ease(2.0), 1.0);
        assert_eq!(ease(f64::NAN), 0.0);
    }

    #[test]
    fn ring_positions_and_zero_count() {
        assert_eq!(ring(0, 0), Point { x: 0.5, y: 0.5 });
        assert!(approx(ring(0, 1).x, 0.5) && approx(ring(0, 1).y, 0.16));
        assert!(approx(ring(0, 2).x, 0.20) && approx(ring(0, 2).y, 0.5));
        assert!(approx(ring(1, 2).x, 0.80) && approx(ring(1, 2).y, 0.5));

        let (tl, tr, bc) = (ring(0, 3), ring(1, 3), ring(2, 3));
        assert!(tl.x < 0.5 && tl.y < 0.5);
        assert!(tr.x > 0.5 && tr.y < 0.5 && approx(tl.y, tr.y));
        assert!(approx(bc.x, 0.5) && bc.y > 0.5);

        for count in 1..=6 {
            for i in 0..count {
                let p = ring(i, count);
                let norm = ((p.x - 0.5) / RX).powi(2) + ((p.y - 0.5) / RY).powi(2);
                assert!(approx(norm, 1.0), "point {i}/{count} not on ellipse");
            }
        }
    }

    #[test]
    fn ring_non_overlap_and_bounds_at_820x500() {
        let (w, h, nw, nh) = (820.0, 500.0, 170.0, 72.0);
        for count in 1..=6 {
            let pts: Vec<Point> = (0..count).map(|i| ring(i, count)).collect();
            for p in &pts {
                let (px, py) = (p.x * w, p.y * h);
                assert!(px - nw / 2.0 >= 0.0 && px + nw / 2.0 <= w);
                assert!(py - nh / 2.0 >= 0.0 && py + nh / 2.0 <= h);
            }
            for i in 0..pts.len() {
                for j in (i + 1)..pts.len() {
                    let dx = (pts[i].x - pts[j].x).abs() * w;
                    let dy = (pts[i].y - pts[j].y).abs() * h;
                    assert!(
                        dx >= nw || dy >= nh,
                        "overlap for count={count} nodes {i},{j}: dx={dx:.1}, dy={dy:.1}"
                    );
                }
            }
        }
    }

    #[test]
    fn branch_columns() {
        assert_eq!(branch(0, 0), 0.5);
        assert_eq!(branch(0, 1), 0.5);
        assert_eq!([branch(0, 2), branch(1, 2)], [0.30, 0.70]);
        assert_eq!(
            [branch(0, 3), branch(1, 3), branch(2, 3)],
            [0.18, 0.5, 0.82]
        );
    }
}
