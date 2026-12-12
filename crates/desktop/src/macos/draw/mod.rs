use super::{
    Result,
    numbers::front_table,
    text::Accessibility,
    ui::{colour, cursor_colour},
};
use carry_desktop::{
    draw::{Drawing, Element, Point, Spot},
    locate::layout,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSEventType, NSPanel, NSScreen, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CAShapeLayer, kCALineCapRound, kCALineJoinRound};

const LINE: f64 = 4.;
const LEVEL: isize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    Table {
        app: String,
        table: String,
        columns: Vec<String>,
    },
    Form {
        app: String,
        labels: Vec<String>,
    },
    Files {
        app: String,
    },
}

pub(crate) struct Overlay {
    panel: Retained<NSPanel>,
    ink: Retained<CAShapeLayer>,
    marks: Retained<CALayer>,
    height: f64,
    strokes: Vec<Vec<Point>>,
    current: Option<Vec<Point>>,
    drawing: Drawing,
    read: Option<(Surface, Vec<Spot>)>,
}

fn front_app() -> Option<String> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string())
}

fn survey() -> Result<Option<(Surface, Vec<Spot>)>> {
    let Some(app) = front_app() else {
        return Ok(None);
    };
    if app == "Numbers" {
        let Some((table, snapshot)) = front_table()? else {
            return Ok(None);
        };
        let columns = snapshot.grid.first().cloned().unwrap_or_default();
        let spots = layout(&snapshot);
        return Ok(Some((
            Surface::Table {
                app,
                table,
                columns,
            },
            spots,
        )));
    }
    let mut reader = Accessibility::of(Some(&app))?;
    if app == "Finder" {
        let spots = reader.files()?;
        return Ok(Some((Surface::Files { app }, spots)));
    }
    let spots = reader.spots()?;
    let labels = spots
        .iter()
        .filter_map(|spot| match &spot.element {
            Element::Field { label } => Some(label.clone()),
            _ => None,
        })
        .collect();
    Ok(Some((Surface::Form { app, labels }, spots)))
}

fn path(strokes: &[Vec<Point>], height: f64) -> impl std::ops::Deref<Target = CGMutablePath> {
    let path = CGMutablePath::new();
    for stroke in strokes {
        for (at, &(x, y)) in stroke.iter().enumerate() {
            unsafe {
                if at == 0 {
                    CGMutablePath::move_to_point(Some(&path), std::ptr::null(), x, height - y);
                    CGMutablePath::add_line_to_point(
                        Some(&path),
                        std::ptr::null(),
                        x + 0.01,
                        height - y,
                    );
                } else {
                    CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, height - y);
                }
            }
        }
    }
    path
}

impl Overlay {
    pub(crate) fn open(mtm: MainThreadMarker) -> Self {
        let screen = NSScreen::screens(mtm).objectAtIndex(0).frame();
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            screen,
            NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setLevel(LEVEL);
        panel.setHidesOnDeactivate(false);
        panel.setIgnoresMouseEvents(false);
        panel.setOpaque(false);
        panel.setHasShadow(false);
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.07, 0.07, 0.09, 0.06,
        )));
        let root = panel.contentView().unwrap();
        root.setWantsLayer(true);
        let layer = root.layer().unwrap();
        let marks = CALayer::new();
        marks.setFrame(NSRect::new(NSPoint::new(0., 0.), screen.size));
        layer.addSublayer(&marks);
        let ink = CAShapeLayer::new();
        ink.setFrame(NSRect::new(NSPoint::new(0., 0.), screen.size));
        ink.setFillColor(None);
        ink.setStrokeColor(Some(&colour(cursor_colour().hex()).CGColor()));
        ink.setLineWidth(LINE);
        unsafe {
            ink.setLineJoin(kCALineJoinRound);
            ink.setLineCap(kCALineCapRound);
        }
        layer.addSublayer(&ink);
        panel.orderFrontRegardless();
        Self {
            panel,
            ink,
            marks,
            height: screen.size.height,
            strokes: Vec::new(),
            current: None,
            drawing: Drawing::default(),
            read: None,
        }
    }

    pub(crate) fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }

    fn point(&self) -> Point {
        let at = NSEvent::mouseLocation();
        (at.x, self.height - at.y)
    }

    fn redraw(&self) {
        let mut all = self.strokes.clone();
        all.extend(self.current.clone());
        self.ink.setPath(Some(&path(&all, self.height)));
    }

    pub(crate) fn event(&mut self, event: &NSEvent) -> Option<usize> {
        if event.windowNumber() != self.window_number() {
            return None;
        }
        match event.r#type() {
            NSEventType::LeftMouseDown => {
                self.current = Some(vec![self.point()]);
                self.redraw();
                None
            }
            NSEventType::LeftMouseDragged => {
                let point = self.point();
                if let Some(stroke) = &mut self.current {
                    stroke.push(point);
                }
                self.redraw();
                None
            }
            NSEventType::LeftMouseUp => {
                let mut stroke = self.current.take()?;
                stroke.push(self.point());
                let added = self.finish(&stroke);
                self.strokes.push(stroke);
                self.redraw();
                Some(added)
            }
            _ => None,
        }
    }

    pub(crate) fn prepare(&mut self) {
        if self.read.is_some() {
            return;
        }
        match survey() {
            Ok(read) => self.read = read,
            Err(error) => println!("Draw: {error}"),
        }
        let Some((_, spots)) = &self.read else {
            println!("Draw: nothing to mark here");
            return;
        };
        println!("Draw: {} elements under the overlay", spots.len());
        for spot in spots {
            let name = match &spot.element {
                Element::Cell { row, column } => format!("{row} · {column}"),
                Element::Field { label } => label.clone(),
                Element::File { name } => name.clone(),
            };
            println!(
                "Draw: {name} at {:.0} {:.0} {:.0} {:.0}",
                spot.rect.x, spot.rect.y, spot.rect.width, spot.rect.height
            );
        }
    }

    fn finish(&mut self, stroke: &[Point]) -> usize {
        self.prepare();
        let Some((_, spots)) = &self.read else {
            return 0;
        };
        let added = self.drawing.add(stroke, spots);
        self.highlight();
        added
    }

    fn highlight(&self) {
        let Some((_, spots)) = &self.read else {
            return;
        };
        let tint = colour(cursor_colour().hex());
        let fill = tint.colorWithAlphaComponent(0.16).CGColor();
        let edge = tint.colorWithAlphaComponent(0.55).CGColor();
        unsafe { self.marks.setSublayers(None) };
        for spot in spots
            .iter()
            .filter(|spot| self.drawing.marks().contains(&spot.element))
        {
            let box_ = CALayer::new();
            box_.setFrame(NSRect::new(
                NSPoint::new(spot.rect.x, self.height - spot.rect.y - spot.rect.height),
                NSSize::new(spot.rect.width, spot.rect.height),
            ));
            box_.setBackgroundColor(Some(&fill));
            box_.setBorderColor(Some(&edge));
            box_.setBorderWidth(1.);
            box_.setCornerRadius(3.);
            self.marks.addSublayer(&box_);
        }
    }

    pub(crate) fn drawing(&self) -> &Drawing {
        &self.drawing
    }

    pub(crate) fn surface(&self) -> Option<&Surface> {
        self.read.as_ref().map(|(surface, _)| surface)
    }

    pub(crate) fn close(self) {
        self.panel.orderOut(None);
    }
}
