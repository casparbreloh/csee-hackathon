use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use rune::{
    App, AppHandle, AppSpec, Color, Cursor, Cx, DisplayTarget, El, LineCap, NativeDisplayId,
    OverlayHandle, OverlayInput, OverlayOptions, OverlayPlacement, OverlaySpec, Shape, TextStyle,
    canvas, el, row, text,
};

const INSET: f32 = 15.0;
const MARKER: f32 = 58.0;
const GAP: f32 = 4.0;

struct Suggestion {
    row_key: String,
    value: String,
    accept: Sender<()>,
    measured: mpsc::SyncSender<[f32; 4]>,
}

type Hint = Option<Suggestion>;

pub struct Presented {
    pub clicks: Receiver<()>,
    pub marker: [f32; 4],
}

pub struct Overlay(AppHandle<OverlayHandle<Hint>>);

fn position(x: f32, y: f32) -> (DisplayTarget, f32, f32, f32) {
    for display in rune::displays() {
        let Some(id) = display.native_id() else {
            continue;
        };
        let [left, top, width, height] = display.native_bounds().map(|n| n as f32);
        if (left..left + width).contains(&x) && (top..top + height).contains(&y) {
            let scale = match id {
                NativeDisplayId::MacOS(_) | NativeDisplayId::Wayland(_) => 1.0,
                _ => display.scale as f32,
            };
            return (
                DisplayTarget::Native(id),
                (x - left) / scale,
                (y - top) / scale,
                scale,
            );
        }
    }
    (DisplayTarget::Primary, x, y, 1.0)
}

impl Overlay {
    pub fn show(
        &self,
        (x, y, width, height): (f32, f32, f32, f32),
        value: &str,
    ) -> Option<Presented> {
        let (send, clicks) = mpsc::channel();
        let (ready, frame) = mpsc::channel();
        let (measured, layout) = mpsc::sync_channel(1);
        if value.trim().is_empty()
            || width <= 0.0
            || height <= 0.0
            || ![x, y, width, height].into_iter().all(f32::is_finite)
        {
            self.hide();
            return None;
        }
        let value = value.to_owned();
        self.0.update(move |hint, _| {
            let (display, x, y, scale) = position(x, y);
            if value.chars().any(char::is_control)
                || width / scale - INSET - GAP < value.chars().count() as f32 * 13.0
                || height / scale < 16.0
            {
                return;
            }
            let height = height / scale;
            let panel = height.max(22.0);
            hint.set_display(display);
            hint.set_placement(Some(OverlayPlacement::Rect {
                x,
                y: y - (panel - height) / 2.0,
                width: width / scale + MARKER,
                height: panel,
            }));
            hint.update(move |state, tx| {
                static NEXT_ROW: AtomicU64 = AtomicU64::new(0);
                tx.instant();
                *state = Some(Suggestion {
                    row_key: NEXT_ROW.fetch_add(1, Ordering::Relaxed).to_string(),
                    value,
                    accept: send,
                    measured,
                });
            });
            hint.show();
            hint.after_presented(move |_, outcome, _| {
                if outcome.is_presented() {
                    let _ = ready.send(());
                }
            });
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let remaining = || deadline.saturating_duration_since(std::time::Instant::now());
        let Ok(marker) = frame
            .recv_timeout(remaining())
            .and_then(|()| layout.recv_timeout(remaining()))
        else {
            self.hide();
            return None;
        };
        Some(Presented { clicks, marker })
    }

    pub fn hide(&self) {
        self.0.update(|hint, _| {
            hint.hide();
            hint.update(|state, _| *state = None);
        });
    }

    pub fn close(&self) {
        self.hide();
        self.0.quit();
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.close();
    }
}

fn view(state: &Hint, _: &mut Cx<Hint>) -> El {
    let Some(suggestion) = state else { return el() };
    let slate = Color::srgb(0x8991a8);
    let kite = "M1.5 3 Q1 1 3 1.5 L14 6 Q16 7 14 8 L9 9.5 L7.5 14 Q6.5 16 5.5 14 Z";
    let pointer = Shape::new()
        .stroke_svg(kite, 2.0, LineCap::Round, Color::WHITE)
        .fill_svg(kite, slate);
    let tab = row()
        .size(38.0, 17.0)
        .center()
        .radius(8.5)
        .fill(Color::WHITE.alpha(0.94))
        .border(0.5, Color::BLACK.alpha(0.12))
        .shadow(1.0, 3.0, Color::BLACK.alpha(0.16))
        .child(
            text(if cfg!(target_os = "macos") {
                "⇥ tab"
            } else {
                "apply"
            })
            .font(TextStyle::new(10.0, 600.0))
            .color(slate),
        );
    let measured = suggestion.measured.clone();
    let marker = row()
        .key("accept")
        .role("button")
        .label("Accept suggestion")
        .size(MARKER, 18.0)
        .center_y()
        .gap(2.0)
        .hit()
        .on_screen_layout(move |_: &mut Hint, bounds| {
            let _ = measured.try_send(bounds);
        })
        .cursor(Cursor::Pointer)
        .on_press(|state: &mut Hint, tx: &mut rune::Tx| {
            if let Some(hint) = state.take() {
                tx.close_window();
                let _ = hint.accept.send(());
            }
        })
        .child(canvas(pointer).size(16.0, 16.0))
        .child(tab);
    row()
        .key(&suggestion.row_key)
        .pl(INSET)
        .gap(GAP)
        .center_y()
        .child(
            text(&suggestion.value)
                .font(TextStyle::new(13.0, 400.0))
                .color(Color::srgb(0x979eb0)),
        )
        .child(marker)
}

fn build() -> (App<OverlayHandle<Hint>>, Overlay) {
    let mut app = App::new(AppSpec::without_init("Carry", (1.0, 1.0), |_, _| el()))
        .accessory()
        .windowless();
    let spec = OverlaySpec::new("inline", (1.0, 1.0), view).options(OverlayOptions {
        input: OverlayInput::Regions,
        ..Default::default()
    });
    let overlay = Overlay(app.handle());
    let hint = app.overlay(spec, None);
    (app.with_state(hint), overlay)
}

pub fn run(worker: impl FnOnce(Overlay) + Send + 'static) {
    let (app, overlay) = build();
    std::thread::scope(|scope| {
        scope.spawn(move || worker(overlay));
        app.args([]).run();
    });
}
