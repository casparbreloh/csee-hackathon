use super::super::{
    numbers::{Numbers, apple_script, focused},
    offer,
};
use super::{CGEventType, Pick, Result, Watch, count, ui};
use carry_agent::{
    Change, OfferExit, Target, Trace,
    activity::{Activity, suggest},
};
use carry_desktop::{
    activity::{Feedback, Pause, Response, Targets, still_selected},
    locate::{Board, Snapshot, sheet_window::SheetWindow},
    marker::Rect,
};
use objc2::rc::autoreleasepool;
use std::{collections::VecDeque, time::Instant};
use tokio::task::JoinSet;

#[derive(Clone, PartialEq)]
struct Selection {
    document: String,
    window: SheetWindow,
    table: String,
    range: String,
    grid: Vec<Vec<String>>,
}

impl Selection {
    fn read() -> Option<Self> {
        let reply = apple_script(include_str!("selection.applescript")).ok()?;
        let mut metadata = reply.split('\u{1f}');
        let document = metadata.next()?.to_owned();
        let window = focused(metadata.next()?.parse().ok()?)?;
        let table = metadata.next()?.to_owned();
        let range = metadata.next()?.to_owned();
        if metadata.next().is_some() || document.is_empty() || table.is_empty() {
            return None;
        }
        let (actual, grid) = Numbers::selected(&document, &range, &window)
            .focus(&table)
            .ok()??;
        (actual == range).then_some(Self {
            document,
            window,
            table,
            range,
            grid,
        })
    }

    fn desk(&self) -> Numbers {
        Numbers::selected(&self.document, &self.range, &self.window)
    }
}

struct Proposal {
    edits: Vec<Change>,
    shot: Snapshot,
    frame: Rect,
}

#[derive(Default)]
pub(super) struct Memory {
    feedback: Feedback,
    last: Option<Selection>,
    written: VecDeque<(String, Change)>,
}

fn input() -> [u32; 7] {
    use CGEventType::*;
    [
        KeyDown,
        LeftMouseDown,
        LeftMouseUp,
        RightMouseDown,
        OtherMouseDown,
        ScrollWheel,
        FlagsChanged,
    ]
    .map(count)
}

impl Memory {
    pub(super) fn watch(&mut self, watch: &Watch<'_>) -> Result<()> {
        let mut pause = Pause::default();
        while autoreleasepool(|_| ui::frontmost(watch.app)) {
            autoreleasepool(|_| -> Result<()> {
                ui::tick(0.04);
                let keys = input();
                if !pause.due(Instant::now(), keys) || !ui::frontmost(watch.app) {
                    return Ok(());
                }
                let started = Instant::now();
                let Some(selection) = Selection::read() else {
                    self.last = None;
                    return Ok(());
                };
                if input() != keys || self.last.as_ref() == Some(&selection) {
                    return Ok(());
                }
                let targets = Targets::read(&selection.grid, &selection.range);
                self.last = Some(selection.clone());
                let Some(targets) = targets else {
                    return Ok(());
                };
                let Some(changes) = self.predict(watch, &selection, targets, keys) else {
                    return Ok(());
                };
                if input() != keys || !ui::frontmost(watch.app) {
                    return Ok(());
                }
                self.present(watch, &selection, &changes, keys, started)
            })?;
        }
        self.last = None;
        Ok(())
    }

    fn predict(
        &self,
        watch: &Watch<'_>,
        selection: &Selection,
        targets: Targets,
        keys: [u32; 7],
    ) -> Option<Proposal> {
        let (accepted, dismissed) =
            self.feedback
                .signals((&selection.document, &selection.table, &targets.columns));
        let client = watch.client.clone();
        let model = watch.model.to_owned();
        let app = watch.app.to_owned();
        let table = selection.table.clone();
        let mut grid = selection.grid.clone();
        for (book, change) in &self.written {
            if let Target::Cells {
                table: source,
                row,
                values,
            } = &change.target
                && book == &selection.document
                && source == &table
                && let Some((header, data)) = grid.split_first_mut()
                && let Some(cells) = data.iter_mut().find(|r| r.first() == Some(row))
            {
                for cell in values {
                    if let Some(i) = header.iter().position(|c| c == &cell.column)
                        && cells[i] == cell.value
                    {
                        cells[i].clear();
                    }
                }
            }
        }
        let mut pending = JoinSet::new();
        pending.spawn_on(
            async move {
                suggest(
                    &client,
                    &model,
                    Activity {
                        app: &app,
                        table: &table,
                        grid: &grid,
                        rows: &targets.rows,
                        columns: &targets.columns,
                        accepted,
                        dismissed,
                    },
                )
                .await
            },
            watch.runtime.handle(),
        );
        let mut desk = selection.desk();
        let shot = desk.survey(&selection.table).ok()?;
        if shot.document != selection.document || shot.grid != selection.grid || input() != keys {
            return None;
        }
        let frame = desk.visible_grid(&shot)?;
        loop {
            ui::tick(0.012);
            if input() != keys || !ui::frontmost(watch.app) {
                return None;
            }
            if let Some(reply) = pending.try_join_next() {
                return Some(Proposal {
                    edits: reply.ok().flatten()?,
                    shot,
                    frame,
                });
            }
        }
    }

    fn present(
        &mut self,
        watch: &Watch<'_>,
        selection: &Selection,
        proposal: &Proposal,
        keys: [u32; 7],
        started: Instant,
    ) -> Result<()> {
        let changes = &proposal.edits;
        let areas = proposal.shot.positions(proposal.frame, changes);
        if Some(selection.window.bounds) != proposal.shot.window
            || Selection::read().as_ref() != Some(selection)
            || !ui::frontmost(watch.app)
            || input() != keys
        {
            return Ok(());
        }
        let Some(mut shown) = offer::drawn(changes, &areas, watch.mtm) else {
            return Ok(());
        };
        println!(
            "Activity suggestion shown: {} changes in {} ms after debounce",
            changes.len(),
            started.elapsed().as_millis()
        );
        let (_trace, approval) = Trace::scenario(changes);
        let pick = shown.hold_while(watch.app, false, watch.mtm, || {
            (!still_selected(keys, input())).then_some(OfferExit::ContextChanged)
        })?;
        let picked = Instant::now();
        let columns = Targets::read(&selection.grid, &selection.range)
            .ok_or("Selection no longer valid")?
            .columns;
        let scope = (
            selection.document.as_str(),
            selection.table.as_str(),
            columns.as_slice(),
        );
        if pick == Pick::Dismissed {
            shown.close();
            approval.end(OfferExit::Dismissed);
            self.feedback.record(scope, Response::Dismissed);
            println!("Activity dismissed");
            return Ok(());
        }
        let after = input();
        if pick != Pick::Primary || !still_selected(keys, after) || !ui::frontmost(watch.app) {
            shown.close();
            approval.end(OfferExit::ContextChanged);
            return Ok(());
        }
        shown.close();
        let Some(_lease) = selection
            .window
            .acquire(&agent_desktop_macos::MacOSAdapter::new())
        else {
            approval.end(OfferExit::ContextChanged);
            return Ok(());
        };
        let verified = approval.accept_table(&mut selection.desk(), &selection.grid, || {
            focused(selection.window.number).as_ref() == Some(&selection.window)
                && after == input()
                && ui::frontmost(watch.app)
        });
        if verified {
            self.feedback.record(scope, Response::Verified);
            for change in changes {
                self.written
                    .push_front((selection.document.clone(), change.clone()));
            }
            self.written.truncate(128);
            println!(
                "Activity verified: {} changes in {} ms",
                changes.len(),
                picked.elapsed().as_millis()
            );
        } else {
            println!("Activity not verified");
        }
        Ok(())
    }
}
