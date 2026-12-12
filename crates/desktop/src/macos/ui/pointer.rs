use super::{
    draw::{fade, frame, hex, overlay, screen, tick},
    marker::{Mark, Marker},
};
use carry_desktop::{
    actuate::{Point, Pointer},
    marker::{Placed, TIP},
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSPanel, NSStatusWindowLevel, NSWindowCollectionBehavior};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CALayer, CATransaction};
use std::time::Instant;

const SIZE: f64 = 24.;
const GLIDE_SECONDS: f64 = 0.25;
const FRAME_SECONDS: f64 = 0.012;
const RIPPLE: f64 = 56.;
const RIPPLE_SECONDS: f64 = 0.24;
const TYPED_CHARS: usize = 40;
const DONE_SECONDS: f64 = 0.6;
const STALE_SECONDS: f64 = 1.2;
const FADE_SECONDS: f64 = 0.25;

fn float(panel: &NSPanel) {
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
}

fn placed(tip: Point) -> Placed {
    Placed {
        x: tip.x - TIP.0 * SIZE,
        y: tip.y - TIP.1 * SIZE,
        size: SIZE,
    }
}

fn ease(t: f64) -> f64 {
    if t < 0.5 {
        2. * t * t
    } else {
        1. - (-2. * t + 2.).powi(2) / 2.
    }
}

pub(crate) struct AgentCursor {
    marker: Option<Marker>,
    typing: bool,
    mtm: MainThreadMarker,
}

impl AgentCursor {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        Self {
            marker: None,
            typing: false,
            mtm,
        }
    }

    fn centre(&self) -> Point {
        let screen = screen(self.mtm);
        Point {
            x: screen.width / 2.,
            y: screen.height / 2.,
        }
    }

    fn tip(&self) -> Option<Point> {
        self.marker.as_ref().map(|marker| {
            let at = marker.at();
            Point {
                x: at.x + TIP.0 * at.size,
                y: at.y + TIP.1 * at.size,
            }
        })
    }

    fn shown(&mut self, tip: Point) -> &mut Marker {
        let mtm = self.mtm;
        self.marker.get_or_insert_with(|| {
            let marker = Marker::showing(placed(tip), Mark::Bare, mtm);
            float(marker.panel());
            marker
        })
    }

    fn bare(&mut self) {
        if self.typing {
            self.typing = false;
            let mtm = self.mtm;
            if let Some(marker) = self.marker.as_mut() {
                marker.mark(Mark::Bare, mtm);
            }
        }
    }

    pub(crate) fn settle(mut self, verified: bool) {
        let mtm = self.mtm;
        let Some(marker) = self.marker.as_mut() else {
            return;
        };
        let (mark, seconds) = if verified {
            (Mark::Done, DONE_SECONDS)
        } else {
            (Mark::Stale, STALE_SECONDS)
        };
        marker.mark(mark, mtm);
        marker.panel().orderFrontRegardless();
        tick(seconds);
        fade(&[marker.panel().clone()], FADE_SECONDS);
    }
}

impl Pointer for AgentCursor {
    fn glide(&mut self, to: Point) {
        self.bare();
        let from = self.tip().unwrap_or_else(|| self.centre());
        let mtm = self.mtm;
        let marker = self.shown(from);
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / GLIDE_SECONDS).min(1.);
            let eased = ease(t);
            let at = placed(Point {
                x: from.x + (to.x - from.x) * eased,
                y: from.y + (to.y - from.y) * eased,
            });
            marker.shift(at.x, at.y, mtm);
            marker.panel().orderFrontRegardless();
            if t >= 1. {
                break;
            }
            tick(FRAME_SECONDS);
        }
    }

    fn click(&mut self, at: Point) {
        let mtm = self.mtm;
        let ink = hex(self.shown(at).ink());
        let ring: Retained<NSPanel> = overlay(
            frame(at.x - RIPPLE / 2., at.y - RIPPLE / 2., RIPPLE, RIPPLE, mtm),
            mtm,
        );
        float(&ring);
        let layer: Retained<CALayer> = ring.contentView().unwrap().layer().unwrap();
        let circle = CALayer::new();
        circle.setBorderWidth(3.);
        circle.setBorderColor(Some(&ink.CGColor()));
        circle.setBackgroundColor(Some(&ink.colorWithAlphaComponent(0.22).CGColor()));
        layer.addSublayer(&circle);
        ring.orderFrontRegardless();
        if let Some(marker) = &self.marker {
            marker.panel().orderFrontRegardless();
        }
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / RIPPLE_SECONDS).min(1.);
            let radius = 5. + (RIPPLE / 2. - 7.) * ease(t);
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            circle.setFrame(CGRect::new(
                CGPoint::new(RIPPLE / 2. - radius, RIPPLE / 2. - radius),
                CGSize::new(radius * 2., radius * 2.),
            ));
            circle.setCornerRadius(radius);
            circle.setOpacity((1. - t * 0.75) as f32);
            CATransaction::commit();
            if t >= 1. {
                break;
            }
            tick(FRAME_SECONDS);
        }
        ring.orderOut(None);
    }

    fn typing(&mut self, text: &str, near: Option<Point>) {
        if self.marker.is_none() {
            let to = near.unwrap_or_else(|| self.centre());
            self.glide(to);
        }
        let shown: String = text.chars().take(TYPED_CHARS).collect();
        let ellipsis = if text.chars().count() > TYPED_CHARS {
            "…"
        } else {
            ""
        };
        let mtm = self.mtm;
        if let Some(marker) = self.marker.as_mut() {
            marker.mark(Mark::Typing(format!("typing “{shown}{ellipsis}”")), mtm);
            marker.panel().orderFrontRegardless();
        }
        self.typing = true;
        tick(0.25);
    }
}
