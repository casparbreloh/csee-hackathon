use super::{
    Pick,
    draw::{fade, frame, hex, overlay, text_field, tick, width},
    ghost::Ghost,
    keys::hold_keys,
};
use carry_agent::OfferExit;
use carry_desktop::marker::{CURSOR, Colour, Defaults, Placed, STALE, Steps, Tab, choose, colour};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSColor, NSFont, NSPanel, NSView};
use objc2_core_graphics::{CGColor, CGMutablePath, CGPath};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use objc2_quartz_core::{CALayer, CAShapeLayer, kCALineCapRound, kCALineJoinRound};
use std::error::Error;

const PAD: f64 = 5.;
const GAP: f64 = 2.;
const PILL_FONT: f64 = 10.5;
const KITE: [(f64, f64); 4] = [(5., 4.4), (18.6, 10.2), (12.2, 12.3), (9.6, 18.6)];
const TAB_ICON: [&[(f64, f64)]; 3] = [
    &[(2.5, 8.), (10.7, 8.)],
    &[(8., 5.3), (10.7, 8.), (8., 10.7)],
    &[(13.4, 4.6), (13.4, 11.4)],
];
const DONE_SECONDS: f64 = 0.6;
const STALE_SECONDS: f64 = 1.2;
const FADE_SECONDS: f64 = 0.25;

pub(crate) struct Prefs;

impl Defaults for Prefs {
    fn read(&self, key: &str) -> Option<String> {
        NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str(key))
            .map(|value| value.to_string())
    }

    fn write(&mut self, key: &str, value: &str) {
        let value = NSString::from_str(value);
        unsafe {
            NSUserDefaults::standardUserDefaults()
                .setObject_forKey(Some(value.as_ref()), &NSString::from_str(key));
        }
    }
}

pub(crate) fn cursor_colour() -> Colour {
    colour(&Prefs)
}

pub(crate) fn set_cursor_colour(chosen: Colour) {
    choose(&mut Prefs, chosen);
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mark {
    Tab,
    Done,
    Stale,
}

pub(crate) struct Marker {
    panel: Retained<NSPanel>,
    at: Placed,
    mark: Mark,
    ink: u32,
}

fn path(
    points: &[&[(f64, f64)]],
    scale: f64,
    height: f64,
    close: bool,
) -> impl std::ops::Deref<Target = CGMutablePath> {
    let path = CGMutablePath::new();
    for run in points {
        for (i, &(x, y)) in run.iter().enumerate() {
            let (x, y) = (x * scale, height - y * scale);
            unsafe {
                if i == 0 {
                    CGMutablePath::move_to_point(Some(&path), std::ptr::null(), x, y);
                } else {
                    CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, y);
                }
            }
        }
        if close {
            CGMutablePath::close_subpath(Some(&path));
        }
    }
    path
}

fn shape(
    shape: &CGPath,
    fill: Option<&CGColor>,
    stroke: &CGColor,
    line: f64,
) -> Retained<CAShapeLayer> {
    let layer = CAShapeLayer::new();
    layer.setPath(Some(shape));
    layer.setFillColor(fill);
    layer.setStrokeColor(Some(stroke));
    layer.setLineWidth(line);
    unsafe {
        layer.setLineJoin(kCALineJoinRound);
        layer.setLineCap(kCALineCapRound);
    }
    layer
}

fn shadow(layer: &CALayer, opacity: f32, radius: f64, drop: f64) {
    layer.setShadowColor(Some(&NSColor::blackColor().CGColor()));
    layer.setShadowOpacity(opacity);
    layer.setShadowRadius(radius);
    layer.setShadowOffset(NSSize::new(0., -drop));
}

fn layered(rect: NSRect, mtm: MainThreadMarker) -> (Retained<NSView>, Retained<CALayer>) {
    let view = NSView::initWithFrame(NSView::alloc(mtm), rect);
    view.setWantsLayer(true);
    let layer = view.layer().unwrap();
    (view, layer)
}

impl Marker {
    pub(crate) fn new(at: Placed, mtm: MainThreadMarker) -> Self {
        let marker = Self {
            panel: overlay(frame(at.x, at.y, 1., 1., mtm), mtm),
            at,
            mark: Mark::Tab,
            ink: cursor_colour().hex(),
        };
        marker.draw(mtm);
        marker.panel.orderFrontRegardless();
        marker
    }

    pub(crate) fn place(&mut self, at: Placed, mtm: MainThreadMarker) {
        self.at = at;
        self.draw(mtm);
    }

    pub(crate) fn mark(&mut self, mark: Mark, mtm: MainThreadMarker) {
        self.mark = mark;
        self.draw(mtm);
    }

    fn draw(&self, mtm: MainThreadMarker) {
        let size = self.at.size;
        let scale = size / 24.;
        let em = PILL_FONT * size / CURSOR;
        let ink = hex(match self.mark {
            Mark::Tab | Mark::Done => self.ink,
            Mark::Stale => STALE,
        });
        let pill_height = 1.6 * em;
        let word = NSFont::systemFontOfSize_weight(em, 0.23);
        let glyph = NSFont::systemFontOfSize_weight(em * 1.3, 0.4);
        let sign = match self.mark {
            Mark::Tab => None,
            Mark::Done => Some("✓"),
            Mark::Stale => Some("×"),
        };
        let icon = 1.05 * em;
        let pill_width = match sign {
            None => 0.45 * em + icon + 0.26 * em + width("tab", &word, mtm) + 0.55 * em,
            Some(sign) => (width(sign, &glyph, mtm) + 0.9 * em).max(pill_height),
        };
        let height = 2. * PAD + size.max(pill_height);
        let total = 2. * PAD + size + GAP + pill_width;
        self.panel.setFrame_display(
            frame(self.at.x - PAD, self.at.y - PAD, total, height, mtm),
            true,
        );
        let (root, _) = layered(
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(total, height)),
            mtm,
        );
        let middle = height - PAD - size / 2.;
        let (cursor, layer) = layered(
            NSRect::new(
                NSPoint::new(PAD, middle - size / 2.),
                NSSize::new(size, size),
            ),
            mtm,
        );
        let kite = path(&[&KITE], scale, size, true);
        let white = NSColor::whiteColor().CGColor();
        let outline = shape(&kite, Some(&white), &white, 6. * scale);
        shadow(&outline, 0.22, 1.2, 1.5 * scale);
        layer.addSublayer(&outline);
        let fill = ink.CGColor();
        layer.addSublayer(&shape(&kite, Some(&fill), &fill, 3.6 * scale));
        root.addSubview(&cursor);
        let (pill, face) = layered(
            NSRect::new(
                NSPoint::new(PAD + size + GAP, middle - pill_height / 2.),
                NSSize::new(pill_width, pill_height),
            ),
            mtm,
        );
        let paper = NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.92);
        face.setBackgroundColor(Some(&paper.CGColor()));
        face.setCornerRadius(pill_height / 2.);
        face.setBorderWidth(0.5);
        let hairline = NSColor::colorWithSRGBRed_green_blue_alpha(0., 0., 0., 0.1);
        face.setBorderColor(Some(&hairline.CGColor()));
        shadow(&face, 0.12, 1.25, 1.);
        let label = |text: &str, font: &NSFont, x: f64| {
            let label = text_field(text, font, mtm);
            label.setTextColor(Some(&ink));
            label.sizeToFit();
            let fitted = label.frame().size;
            label.setFrame(NSRect::new(
                NSPoint::new(x, (pill_height - fitted.height) / 2.),
                fitted,
            ));
            pill.addSubview(&label);
        };
        match sign {
            None => {
                let (mark, strokes) = layered(
                    NSRect::new(
                        NSPoint::new(0.45 * em, (pill_height - icon) / 2.),
                        NSSize::new(icon, icon),
                    ),
                    mtm,
                );
                let arrow = path(&TAB_ICON, icon / 16., icon, false);
                strokes.addSublayer(&shape(&arrow, None, &fill, 1.9 * icon / 16.));
                pill.addSubview(&mark);
                label("tab", &word, 0.45 * em + icon + 0.26 * em - 2.);
            }
            Some(sign) => label(
                sign,
                &glyph,
                (pill_width - width(sign, &glyph, mtm)) / 2. - 2.,
            ),
        }
        root.addSubview(&pill);
        self.panel.setContentView(Some(&root));
    }

    pub(crate) fn panel(&self) -> &Retained<NSPanel> {
        &self.panel
    }
}

pub(crate) struct Stop {
    pub(crate) at: Placed,
    pub(crate) ghost: Option<usize>,
}

pub(crate) struct Offer {
    ghosts: Vec<Ghost>,
    stops: Vec<Stop>,
    marker: Marker,
}

impl Offer {
    pub(crate) fn new(ghosts: Vec<Ghost>, stops: Vec<Stop>, mtm: MainThreadMarker) -> Option<Self> {
        let first = stops.first()?.at;
        Some(Self {
            ghosts,
            stops,
            marker: Marker::new(first, mtm),
        })
    }

    pub(crate) fn pointing(at: Placed, mtm: MainThreadMarker) -> Self {
        Self {
            ghosts: Vec::new(),
            stops: vec![Stop { at, ghost: None }],
            marker: Marker::new(at, mtm),
        }
    }

    pub(crate) fn hold(
        &mut self,
        app: &str,
        all: bool,
        mtm: MainThreadMarker,
    ) -> Result<Pick, Box<dyn Error>> {
        self.hold_while(app, all, mtm, || None)
    }

    pub(crate) fn hold_while(
        &mut self,
        app: &str,
        all: bool,
        mtm: MainThreadMarker,
        mut retire: impl FnMut() -> Option<OfferExit>,
    ) -> Result<Pick, Box<dyn Error>> {
        let mut steps = Steps::new(self.stops.len());
        loop {
            let pick = hold_keys(app, all, &mut retire)?;
            if pick != Pick::Primary {
                return Ok(pick);
            }
            let accepted = self.stops[steps.at()].ghost;
            match steps.tab() {
                Tab::Finish => return Ok(pick),
                Tab::Next(next) => {
                    if let Some(ghost) = accepted.and_then(|index| self.ghosts.get(index)) {
                        ghost.accept();
                    }
                    self.marker.place(self.stops[next].at, mtm);
                    println!("Marker at stop {} of {}", next + 1, self.stops.len());
                }
            }
        }
    }

    pub(crate) fn settle(mut self, verified: bool, mtm: MainThreadMarker) {
        let mut panels = self
            .ghosts
            .iter()
            .map(|ghost| ghost.panel.clone())
            .collect::<Vec<_>>();
        if verified {
            self.marker.mark(Mark::Done, mtm);
            fade(&panels, FADE_SECONDS / 2.);
            tick(DONE_SECONDS);
            panels.clear();
        } else {
            self.marker.mark(Mark::Stale, mtm);
            tick(STALE_SECONDS);
        }
        panels.push(self.marker.panel().clone());
        fade(&panels, FADE_SECONDS);
    }

    pub(crate) fn linger(self, seconds: f64) {
        tick(seconds);
        self.close();
    }

    pub(crate) fn close(self) {
        for ghost in &self.ghosts {
            ghost.panel.orderOut(None);
        }
        self.marker.panel().orderOut(None);
    }
}
