use super::{
    AfterTab, Pick,
    draw::{displays, fade, frame, hex, overlay, screen_height, text_field, tick, width},
    ghost::Ghost,
    keys::{frontmost, hold_keys, pointer},
};
use carry_agent::OfferExit;
use carry_desktop::marker::{
    CURSOR, Colour, Defaults, Handoff, Placed, Point, Rect, STALE, TIP, choose, colour, display_at,
};
use core_graphics::{display::CGDisplay, geometry::CGPoint};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSColor, NSFont, NSPanel, NSView};
use objc2_core_graphics::{CGColor, CGMutablePath, CGPath};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use objc2_quartz_core::{CALayer, CAShapeLayer, kCALineCapRound, kCALineJoinRound};
use std::error::Error;

const PAD: f64 = 5.;
const PILL_FONT: f64 = 10.5;
const KITE: [(f64, f64); 4] = [
    (TIP.0 * 24., TIP.1 * 24.),
    (18.6, 10.2),
    (12.2, 12.3),
    (9.6, 18.6),
];
const TAB_ICON: [&[(f64, f64)]; 3] = [
    &[(2.5, 8.), (10.7, 8.)],
    &[(8., 5.3), (10.7, 8.), (8., 10.7)],
    &[(13.4, 4.6), (13.4, 11.4)],
];
const DONE_SECONDS: f64 = 0.6;
const STALE_SECONDS: f64 = 1.2;
const FADE_SECONDS: f64 = 0.25;
const LISTENING: &str = "● listening";
const GHOST: u32 = 0x9aa0b2;
const HEARD_CHARS: usize = 48;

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

#[derive(Clone, PartialEq)]
pub(crate) enum Mark {
    Tab,
    Done,
    Stale,
    Listening,
    Heard(String),
    Bare,
    Typing(String),
}

enum Face<'a> {
    Bare,
    Tab,
    Sign(&'a str),
    Words(&'a str, u32),
}

pub(crate) struct Marker {
    panel: Retained<NSPanel>,
    at: Placed,
    cursor: Option<Retained<NSView>>,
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
        Self::showing(at, Mark::Tab, mtm)
    }

    pub(crate) fn showing(at: Placed, mark: Mark, mtm: MainThreadMarker) -> Self {
        let mut marker = Self {
            cursor: None,
            panel: overlay(frame(at.x, at.y, 1., 1., mtm), mtm),
            at,
            mark,
            ink: cursor_colour().hex(),
        };
        marker.draw(mtm);
        marker.panel.orderFrontRegardless();
        marker
    }

    pub(crate) fn shift(&mut self, x: f64, y: f64, mtm: MainThreadMarker) {
        self.at = Placed { x, y, ..self.at };
        let size = self.panel.frame().size;
        self.panel
            .setFrame_display(frame(x - PAD, y - PAD, size.width, size.height, mtm), true);
    }

    pub(crate) fn at(&self) -> Placed {
        self.at
    }

    pub(crate) fn ink(&self) -> u32 {
        self.ink
    }

    pub(crate) fn mark(&mut self, mark: Mark, mtm: MainThreadMarker) {
        self.mark = mark;
        self.draw(mtm);
    }

    fn tip(&self, mtm: MainThreadMarker) -> Option<Point> {
        let cursor = self.cursor.as_ref()?;
        let size = self.at.size;
        let point = NSPoint::new(TIP.0 * size, (1. - TIP.1) * size);
        let point = self
            .panel
            .convertPointToScreen(cursor.convertPoint_toView(point, None));
        self.panel
            .isVisible()
            .then_some((point.x, screen_height(mtm) - point.y))
    }

    fn draw(&mut self, mtm: MainThreadMarker) {
        let size = self.at.size;
        let scale = size / 24.;
        let em = PILL_FONT * size / CURSOR;
        let ink = hex(match self.mark {
            Mark::Tab | Mark::Done | Mark::Listening | Mark::Bare | Mark::Typing(_) => self.ink,
            Mark::Stale => STALE,
            Mark::Heard(_) => GHOST,
        });
        let pill_height = 1.6 * em;
        let word = NSFont::systemFontOfSize_weight(em, 0.23);
        let glyph = NSFont::systemFontOfSize_weight(em * 1.3, 0.4);
        let face = match &self.mark {
            Mark::Bare => Face::Bare,
            Mark::Typing(text) => Face::Words(text, self.ink),
            Mark::Tab => Face::Tab,
            Mark::Done => Face::Sign("✓"),
            Mark::Stale => Face::Sign("×"),
            Mark::Listening => Face::Words(LISTENING, self.ink),
            Mark::Heard(text) => Face::Words(text, GHOST),
        };
        let icon = 1.05 * em;
        let pill_width = match face {
            Face::Bare => 0.,
            Face::Tab => 0.45 * em + icon + 0.26 * em + width("tab", &word, mtm) + 0.55 * em,
            Face::Sign(sign) => (width(sign, &glyph, mtm) + 0.9 * em).max(pill_height),
            Face::Words(text, _) => width(text, &word, mtm) + 1.1 * em,
        };
        let at = self.at;
        let pill = if matches!(face, Face::Bare) {
            Rect {
                x: at.x,
                y: at.y,
                width: 0.,
                height: 0.,
            }
        } else {
            let display =
                display_at(&displays(mtm), at.tip()).unwrap_or_else(|| super::draw::screen(mtm));
            at.pill(display, pill_width, pill_height)
        };
        let left = at.x.min(pill.x) - PAD;
        let top = at.y.min(pill.y) - PAD;
        let total = (at.x + size).max(pill.x + pill.width) - left + PAD;
        let height = (at.y + size).max(pill.y + pill.height) - top + PAD;
        self.panel
            .setFrame_display(frame(left, top, total, height, mtm), true);
        let (root, _) = layered(
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(total, height)),
            mtm,
        );
        let (cursor, layer) = layered(
            NSRect::new(
                NSPoint::new(at.x - left, height - (at.y - top) - size),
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
        self.cursor = Some(cursor);
        if matches!(face, Face::Bare) {
            self.panel.setContentView(Some(&root));
            return;
        }
        let (pill, paper_layer) = layered(
            NSRect::new(
                NSPoint::new(pill.x - left, height - (pill.y - top) - pill_height),
                NSSize::new(pill_width, pill_height),
            ),
            mtm,
        );
        let paper = NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.92);
        paper_layer.setBackgroundColor(Some(&paper.CGColor()));
        paper_layer.setCornerRadius(pill_height / 2.);
        paper_layer.setBorderWidth(0.5);
        let hairline = NSColor::colorWithSRGBRed_green_blue_alpha(0., 0., 0., 0.1);
        paper_layer.setBorderColor(Some(&hairline.CGColor()));
        shadow(&paper_layer, 0.12, 1.25, 1.);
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
        match face {
            Face::Bare => {}
            Face::Tab => {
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
            Face::Sign(sign) => label(
                sign,
                &glyph,
                (pill_width - width(sign, &glyph, mtm)) / 2. - 2.,
            ),
            Face::Words(text, tone) => {
                let words = text_field(text, &word, mtm);
                words.setTextColor(Some(&hex(tone)));
                words.sizeToFit();
                let fitted = words.frame().size;
                words.setFrame(NSRect::new(
                    NSPoint::new(0.55 * em - 2., (pill_height - fitted.height) / 2.),
                    fitted,
                ));
                pill.addSubview(&words);
            }
        }
        root.addSubview(&pill);
        self.panel.setContentView(Some(&root));
    }

    pub(crate) fn panel(&self) -> &Retained<NSPanel> {
        &self.panel
    }
}

pub(crate) struct Offer {
    ghosts: Vec<Ghost>,
    marker: Marker,
    follow: bool,
    talk: bool,
    handoff: Option<(String, Handoff)>,
}

impl Offer {
    pub(crate) fn new(ghosts: Vec<Ghost>, active: usize, mtm: MainThreadMarker) -> Option<Self> {
        let ghost = ghosts.get(active)?;
        for value in &ghosts {
            value.panel.orderFrontRegardless();
        }
        let mut offer = Self::pointing(ghost.at, mtm);
        offer.follow = ghost.follow;
        offer.ghosts = ghosts;
        Some(offer)
    }

    pub(crate) fn pointing(at: Placed, mtm: MainThreadMarker) -> Self {
        Self {
            ghosts: Vec::new(),
            marker: Marker::new(at, mtm),
            follow: false,
            talk: false,
            handoff: None,
        }
    }

    fn visible(&self) -> bool {
        let visible = |panel: &NSPanel| {
            panel.isVisible() && panel.isOnActiveSpace() && panel.screen().is_some()
        };
        visible(self.marker.panel()) && self.ghosts.iter().all(|ghost| visible(&ghost.panel))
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
        self.handoff = None;
        let active = || frontmost(app) && self.visible();
        if !active() {
            return Ok(Pick::Interrupted);
        }
        let (pick, origin) = hold_keys(all, self.talk, || {
            retire().or_else(|| (!active()).then_some(OfferExit::ContextChanged))
        })?;
        if matches!(pick, Pick::Primary | Pick::All) && !active() {
            return Ok(Pick::Interrupted);
        }
        if pick == Pick::Primary && self.follow {
            self.handoff = Handoff::new(self.marker.tip(mtm), origin, &displays(mtm))
                .map(|handoff| (app.to_owned(), handoff));
        }
        Ok(pick)
    }

    pub(crate) fn talking(&mut self) {
        self.talk = true;
    }

    pub(crate) fn listening(&mut self, mtm: MainThreadMarker) {
        self.marker.mark(Mark::Listening, mtm);
    }

    pub(crate) fn heard(&mut self, transcript: &str, mtm: MainThreadMarker) {
        let shown = if transcript.chars().count() > HEARD_CHARS {
            let kept = transcript.chars().take(HEARD_CHARS - 1).collect::<String>();
            format!("{}…", kept.trim_end())
        } else {
            transcript.to_owned()
        };
        self.marker.mark(Mark::Heard(format!("“{shown}”")), mtm);
    }

    pub(crate) fn ready(&mut self, mtm: MainThreadMarker) {
        self.marker.mark(Mark::Tab, mtm);
    }

    pub(crate) fn settle(mut self, verified: bool, action: AfterTab, mtm: MainThreadMarker) {
        if let Some((app, handoff)) = &self.handoff
            && frontmost(app)
            && self.visible()
            && let Some((x, y)) = handoff.destination(action, verified, pointer(), &displays(mtm))
            && self.marker.tip(mtm) == Some((x, y))
            && let Err(error) = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x, y))
        {
            eprintln!("Could not move the pointer to the verified suggestion ({error})");
        }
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
