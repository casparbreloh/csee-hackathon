use super::{
    Area,
    draw::{label, tick},
    ghost::overlay,
};
use carry_desktop::actuate::{Point, Pointer};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSColor, NSPanel, NSScreen, NSStatusWindowLevel, NSWindowCollectionBehavior};
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CAShapeLayer};
use std::{ptr, time::Instant};

const SCALE: f64 = 1.5;
const ARROW: (f64, f64) = (26. * SCALE, 30. * SCALE);
const TAG: (f64, f64) = (60., 22.);
const GLIDE_SECONDS: f64 = 0.25;
const FRAME_SECONDS: f64 = 0.012;
const RIPPLE: f64 = 64.;
const RIPPLE_SECONDS: f64 = 0.24;

fn violet(alpha: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.55, 0.27, 0.98, alpha)
}

fn float(panel: &NSPanel) {
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
}

fn arrow_path(height: f64) -> Retained<CGPath> {
    let path = CGMutablePath::new();
    let points = [
        (2., 2.),
        (2., 24.),
        (8., 18.5),
        (12.5, 27.5),
        (16.5, 25.5),
        (12., 17.),
        (20., 17.),
    ]
    .map(|(x, y)| (x * SCALE, height - y * SCALE));
    unsafe {
        CGMutablePath::move_to_point(Some(&path), ptr::null(), points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            CGMutablePath::add_line_to_point(Some(&path), ptr::null(), *x, *y);
        }
    }
    CGMutablePath::close_subpath(Some(&path));
    let path: Retained<CGPath> = unsafe { Retained::cast_unchecked(path.into()) };
    path
}

pub(crate) struct AgentCursor {
    screen: (f64, f64),
    cursor: Retained<NSPanel>,
    tag: Retained<NSPanel>,
    at: Option<Point>,
    mtm: MainThreadMarker,
}

impl AgentCursor {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let size = NSScreen::screens(mtm).objectAtIndex(0).frame().size;
        let cursor = overlay(
            &Area {
                x: 0.,
                y: 0.,
                width: ARROW.0,
                height: ARROW.1,
            },
            mtm,
        );
        float(&cursor);
        let layer: Retained<CALayer> = cursor.contentView().unwrap().layer().unwrap();
        let shape = CAShapeLayer::new();
        shape.setPath(Some(&arrow_path(ARROW.1)));
        shape.setFillColor(Some(&violet(1.).CGColor()));
        shape.setStrokeColor(Some(&NSColor::whiteColor().CGColor()));
        shape.setLineWidth(1.6);
        shape.setLineJoin(unsafe { objc2_quartz_core::kCALineJoinRound });
        layer.addSublayer(&shape);
        cursor.setHasShadow(true);
        let tag = overlay(
            &Area {
                x: 0.,
                y: 0.,
                width: TAG.0,
                height: TAG.1,
            },
            mtm,
        );
        float(&tag);
        let view = tag.contentView().unwrap();
        let layer: Retained<CALayer> = view.layer().unwrap();
        layer.setCornerRadius(TAG.1 / 2.);
        layer.setBackgroundColor(Some(&violet(0.95).CGColor()));
        label(
            &view,
            "Carry",
            NSRect::new(NSPoint::new(9., 1.), NSSize::new(TAG.0 - 10., TAG.1 - 3.)),
            13.,
            &NSColor::whiteColor(),
            mtm,
        );
        Self {
            screen: (size.width, size.height),
            cursor,
            tag,
            at: None,
            mtm,
        }
    }

    fn place(&self, at: Point) {
        self.cursor
            .setFrameOrigin(NSPoint::new(at.x + 1., self.screen.1 - at.y - 1. - ARROW.1));
        self.tag.setFrameOrigin(NSPoint::new(
            at.x + 22. * SCALE,
            self.screen.1 - at.y - 30. * SCALE - TAG.1,
        ));
        self.cursor.orderFrontRegardless();
        self.tag.orderFrontRegardless();
    }

    fn caption(&mut self, text: &str) {
        let width = (text.chars().count() as f64 * 7.8 + 22.).clamp(TAG.0, 360.);
        let frame = self.tag.frame();
        self.tag
            .setFrame_display(NSRect::new(frame.origin, NSSize::new(width, TAG.1)), true);
        let view = self.tag.contentView().unwrap();
        for subview in view.subviews().iter() {
            subview.removeFromSuperview();
        }
        label(
            &view,
            text,
            NSRect::new(NSPoint::new(9., 1.), NSSize::new(width - 10., TAG.1 - 3.)),
            13.,
            &NSColor::whiteColor(),
            self.mtm,
        );
    }

    pub(crate) fn hide(&self) {
        self.cursor.orderOut(None);
        self.tag.orderOut(None);
    }
}

fn ease(t: f64) -> f64 {
    if t < 0.5 {
        2. * t * t
    } else {
        1. - (-2. * t + 2.).powi(2) / 2.
    }
}

impl Pointer for AgentCursor {
    fn glide(&mut self, to: Point) {
        self.caption("Carry");
        let from = self.at.unwrap_or(Point {
            x: self.screen.0 / 2.,
            y: self.screen.1 / 2.,
        });
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / GLIDE_SECONDS).min(1.);
            let eased = ease(t);
            self.place(Point {
                x: from.x + (to.x - from.x) * eased,
                y: from.y + (to.y - from.y) * eased,
            });
            if t >= 1. {
                break;
            }
            tick(FRAME_SECONDS);
        }
        self.at = Some(to);
    }

    fn click(&mut self, at: Point) {
        let ring = overlay(
            &Area {
                x: at.x - RIPPLE / 2.,
                y: at.y - RIPPLE / 2.,
                width: RIPPLE,
                height: RIPPLE,
            },
            self.mtm,
        );
        float(&ring);
        let layer: Retained<CALayer> = ring.contentView().unwrap().layer().unwrap();
        let circle = CALayer::new();
        circle.setBorderWidth(4.);
        circle.setBorderColor(Some(&violet(1.).CGColor()));
        circle.setBackgroundColor(Some(&violet(0.3).CGColor()));
        layer.addSublayer(&circle);
        ring.orderFrontRegardless();
        self.cursor.orderFrontRegardless();
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / RIPPLE_SECONDS).min(1.);
            let radius = 6. + (RIPPLE / 2. - 8.) * ease(t);
            objc2_quartz_core::CATransaction::begin();
            objc2_quartz_core::CATransaction::setDisableActions(true);
            circle.setFrame(objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(RIPPLE / 2. - radius, RIPPLE / 2. - radius),
                objc2_core_foundation::CGSize::new(radius * 2., radius * 2.),
            ));
            circle.setCornerRadius(radius);
            circle.setOpacity((1. - t * 0.7) as f32);
            objc2_quartz_core::CATransaction::commit();
            if t >= 1. {
                break;
            }
            tick(FRAME_SECONDS);
        }
        ring.orderOut(None);
    }

    fn typing(&mut self, text: &str, near: Option<Point>) {
        match (self.at, near) {
            (Some(at), _) => self.place(at),
            (None, Some(near)) => self.glide(near),
            (None, None) => self.glide(Point {
                x: self.screen.0 / 2.,
                y: self.screen.1 / 2.,
            }),
        }
        let shown: String = text.chars().take(40).collect();
        let ellipsis = if text.chars().count() > 40 { "…" } else { "" };
        self.caption(&format!("⌨ typing “{shown}{ellipsis}”"));
        tick(0.25);
    }
}
