use super::{
    field,
    paint::{NotchView, Scene, field_frame, ink, measure},
};
use carry_desktop::{
    island::{Display, Island, Miss},
    marker::Rect,
    notch::{self, Cutout},
};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, runtime::Bool,
};
use objc2_app_kit::{
    NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace,
    NSResponder, NSView,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::{error::Error, path::Path};

const STAGE: (f64, f64) = (720., 340.);
const WALL: u32 = 0x4a5568;
const DASH: [f64; 2] = [4., 3.];

define_class!(
    #[unsafe(super(NSView, NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CarryNotchStage"]
    #[ivars = (NSRect, f64, bool)]
    struct Stage;

    impl Stage {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let (camera, menu, outline) = *self.ivars();
            let size = self.bounds().size;
            if outline {
                if camera.size.width > 0. {
                    let edge = NSBezierPath::bezierPathWithRect(camera);
                    edge.setLineWidth(1.);
                    unsafe { edge.setLineDash_count_phase(DASH.as_ptr(), 2, 0.) };
                    NSColor::colorWithSRGBRed_green_blue_alpha(1., 0.35, 0.3, 0.9).setStroke();
                    edge.stroke();
                }
                return;
            }
            ink(WALL).setFill();
            NSBezierPath::fillRect(NSRect::new(NSPoint::new(0., 0.), size));
            NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.28).setFill();
            NSBezierPath::fillRect(NSRect::new(NSPoint::new(0., 0.), NSSize::new(size.width, menu)));
            if camera.size.width > 0. {
                NSColor::blackColor().setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                    NSRect::new(
                        NSPoint::new(camera.origin.x, -8.),
                        NSSize::new(camera.size.width, camera.size.height + 8.),
                    ),
                    8.,
                    8.,
                )
                .fill();
            }
        }
    }
);

fn stage(look: (NSRect, f64, bool), mtm: MainThreadMarker) -> Retained<Stage> {
    let this = Stage::alloc(mtm).set_ivars(look);
    let whole = NSRect::new(NSPoint::new(0., 0.), NSSize::new(STAGE.0, STAGE.1));
    unsafe { msg_send![super(this), initWithFrame: whole] }
}

fn laptop() -> Display {
    Display {
        frame: Rect {
            x: 0.,
            y: 0.,
            width: 1512.,
            height: 982.,
        },
        top_inset: 38.,
        menu_bar: 38.,
        notch: Some((662., 850.)),
        scale: 2.,
    }
}

fn external() -> Display {
    Display {
        frame: Rect {
            x: 0.,
            y: 0.,
            width: 1920.,
            height: 1080.,
        },
        top_inset: 0.,
        menu_bar: 25.,
        notch: None,
        scale: 2.,
    }
}

fn samples() -> Vec<(&'static str, Island)> {
    let island = |change: &dyn Fn(&mut Island)| {
        let mut island = Island::new(true);
        change(&mut island);
        island
    };
    vec![
        ("1-watching", island(&|_| {})),
        ("2-hover", island(&|i| i.hover(true))),
        (
            "3-listening",
            island(&|i| {
                i.listen();
                i.partial("set these to vendor review");
            }),
        ),
        (
            "4-thinking",
            island(&|i| i.heard("set these to Vendor review")),
        ),
        (
            "5-answer",
            island(&|i| {
                i.answer(vec![
                    "Set 3 rows to Vendor review".into(),
                    "Queue · Numbers · new vendors went there before".into(),
                ]);
            }),
        ),
        (
            "6-question",
            island(&|i| {
                i.ask(
                    "Which queue gets these?",
                    vec!["IT review".into(), "Approval".into()],
                );
            }),
        ),
        (
            "7-done",
            island(&|i| i.settled("All 3 changes verified", true, 0)),
        ),
        ("8-job", island(&|i| i.background(Some((4, 12))))),
        (
            "9-chat",
            island(&|i| {
                i.heard("set these to Vendor review");
                i.answer(vec![
                    "Set 3 rows to Vendor review".into(),
                    "Queue · Numbers".into(),
                ]);
                i.settled("All 3 changes verified", true, 0);
                i.heard("can you hear me");
                i.reply("Yes, I hear you.", 0);
                i.open();
            }),
        ),
        ("10-paused", island(&|i| i.activate(false))),
        (
            "11-unclear",
            island(&|i| i.miss(Miss::Unknown("paint it blue".into()), 0)),
        ),
        ("12-working", island(&|i| i.working(4, "Press Save"))),
        ("13-waiting", island(&|i| i.waiting("Send this email?"))),
    ]
}

fn png(view: &NSView, path: &Path) -> Result<(), Box<dyn Error>> {
    let size = view.bounds().size;
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            (size.width * 2.) as isize,
            (size.height * 2.) as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .ok_or("could not allocate the preview bitmap")?;
    rep.setSize(size);
    view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
    let data = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .ok_or("could not encode the preview")?;
    if !data.writeToFile_atomically(&NSString::from_str(&path.to_string_lossy()), true) {
        return Err(format!("could not write {}", path.display()).into());
    }
    Ok(())
}

pub(crate) fn preview(dir: &Path, mtm: MainThreadMarker) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(dir)?;
    let host = super::display(mtm);
    let notched = if host.notch.is_some() { host } else { laptop() };
    for (screen, display) in [("notch", notched), ("flat", external())] {
        let cutout = Cutout::of(&display);
        let left = cutout.centre() - STAGE.0 / 2.;
        let camera = NSRect::new(
            NSPoint::new(cutout.left - left, 0.),
            NSSize::new(cutout.width(), cutout.height),
        );
        for (name, island) in samples() {
            let face = notch::face(&island, 3_000);
            let layout = notch::layout(&face, cutout, display.frame, measure);
            let scene = Scene {
                face,
                layout,
                accent: notch::accent(carry_desktop::marker::Colour::Slate),
                phase: 0.4,
            };
            let stage = stage((camera, cutout.height, false), mtm);
            let at = layout.frame;
            let view = NotchView::new(
                NSRect::new(
                    NSPoint::new(at.x - left, at.y),
                    NSSize::new(at.width, at.height),
                ),
                mtm,
            );
            if island.chatting() {
                let input = field(mtm);
                input.setFrame(field_frame(&scene, super::line(&input)));
                view.addSubview(&input);
            }
            view.show(scene);
            stage.addSubview(&view);
            stage.addSubview(&self::stage((camera, cutout.height, true), mtm));
            let path = dir.join(format!("{screen}-{name}.png"));
            png(&stage, &path)?;
            println!(
                "Notch preview: {} · {:.0} × {:.0}",
                path.display(),
                at.width,
                at.height
            );
        }
    }
    Ok(())
}
