//! Normalized graph layout. Nodes remain native GTK buttons for focus and input.
use crate::geometry::{Point, ease};
use gtk::{Button, Overlay, gdk, glib, prelude::*};
use std::{cell::Cell, f64::consts::TAU, rc::Rc};

pub(super) const CENTER: Point = Point { x: 0.5, y: 0.5 };
const TINT: [(f64, f64, f64); 4] = [
    (0.51, 0.77, 1.),
    (1., 0.74, 0.49),
    (0.47, 0.94, 0.81),
    (0.81, 0.69, 1.),
];

#[derive(Default)]
pub(super) struct Stage {
    nodes: Vec<(Button, Point, i32, i32)>,
    edges: Vec<(Point, Point, usize)>,
}

impl Stage {
    pub fn place(&mut self, button: Button, p: Point, w: i32, h: i32) {
        self.nodes.push((button, p, w, h));
    }
    pub fn connect(&mut self, a: Point, b: Point, hue: usize) {
        self.edges.push((a, b, hue));
    }
    pub fn build(self, ring: bool, animate: bool) -> Overlay {
        let overlay = Overlay::builder().hexpand(true).vexpand(true).build();
        overlay.set_overflow(gtk::Overflow::Hidden);
        let canvas = gtk::DrawingArea::new();
        canvas.set_size_request(660, 390);
        overlay.set_child(Some(&canvas));
        let animate = animate && overlay.settings().is_gtk_enable_animations();
        let time = Rc::new(Cell::new(if animate { 0. } else { 1. }));
        let mut placements = Vec::new();
        for (button, point, w, h) in self.nodes {
            placements.push((button.downgrade(), point, w, h));
            overlay.add_overlay(&button);
        }
        let clock = time.clone();
        overlay.connect_get_child_position(move |area, widget| {
            let (_, p, w, h) = placements
                .iter()
                .find(|(button, ..)| button.upgrade().as_ref().is_some_and(|b| b == widget))?;
            let size = (area.width() as f64, area.height() as f64);
            let (x, y) = pos(*p, size, clock.get(), ring);
            let w = (*w).min((size.0 * if ring { 0.22 } else { 0.29 }) as i32);
            Some(gdk::Rectangle::new(
                x.round() as i32 - w / 2,
                y.round() as i32 - h / 2,
                w,
                *h,
            ))
        });
        let clock = time.clone();
        canvas.set_draw_func(move |_, cr, w, h| {
            let t = clock.get();
            let size = (w as f64, h as f64);
            let (cx, cy) = (size.0 / 2., size.1 / 2.);
            if ring {
                let radius = size.1.min(size.0 * 0.75) * 0.41;
                cr.set_line_width(1.);
                for (frac, alpha) in [(0.31, 0.20), (0.66, 0.14), (1., 0.20)] {
                    cr.set_source_rgba(0.74, 0.85, 1., alpha);
                    cr.arc(cx, cy, radius * frac, 0., TAU * t);
                    let _ = cr.stroke();
                }
                for i in 0..(144. * t) as usize {
                    let a = TAU * i as f64 / 144.;
                    let len = if i % 12 == 0 {
                        11.
                    } else if i % 3 == 0 {
                        6.
                    } else {
                        2.5
                    };
                    cr.move_to(cx + radius * a.sin(), cy - radius * a.cos());
                    cr.line_to(cx + (radius + len) * a.sin(), cy - (radius + len) * a.cos());
                }
                cr.set_source_rgba(0.74, 0.85, 1., 0.34);
                let _ = cr.stroke();
            }
            for &(start, end, hue) in &self.edges {
                let (x, y) = pos(start, size, t, ring);
                let (xx, yy) = pos(end, size, t, ring);
                let (r, g, b) = TINT[hue % TINT.len()];
                let bend = (yy - y) * 0.55;
                cr.move_to(x, y);
                if ring {
                    cr.curve_to(x + (xx - x) * 0.46, y, xx - (xx - x) * 0.35, yy, xx, yy);
                } else {
                    cr.curve_to(x, y + bend, xx, yy - bend, xx, yy);
                }
                cr.set_source_rgba(r, g, b, 0.10 * t);
                cr.set_line_width(5.);
                let _ = cr.stroke_preserve();
                cr.set_source_rgba(r, g, b, 0.77 * t);
                cr.set_line_width(1.4);
                let _ = cr.stroke();
            }
        });
        if animate {
            let start = Cell::new(None);
            let weak = canvas.downgrade();
            overlay.add_tick_callback(move |area, clock| {
                let now = clock.frame_time();
                let elapsed = now
                    - start.get().unwrap_or_else(|| {
                        start.set(Some(now));
                        now
                    });
                let t = ease(elapsed as f64 / 360_000.);
                time.set(t);
                area.queue_allocate();
                if let Some(c) = weak.upgrade() {
                    c.queue_draw();
                }
                if t >= 1. {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
        overlay
    }
}

fn pos(p: Point, (w, h): (f64, f64), t: f64, ring: bool) -> (f64, f64) {
    let origin = if ring {
        CENTER
    } else {
        Point { x: 0.5, y: 0.89 }
    };
    let p = origin.lerp(p, 0.78 + t * 0.22);
    (p.x * w, p.y * h)
}
