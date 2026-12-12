use super::{
    Area, Card, WIDTH,
    draw::{fits, linger, show},
    ghost::{chip_width, ghost},
};
use carry_agent::Proposal;
use carry_desktop::preview::{self, Ghost, items};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSPoint;

fn preview_anchor(mtm: MainThreadMarker) -> NSPoint {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    NSPoint::new(width / 2., 160.)
}

pub(crate) async fn suggest(path: &str, mtm: MainThreadMarker) -> super::super::Result<()> {
    let fits_row = |row: &str| fits(row, WIDTH - 56., 12., mtm);
    if let Some(result) = preview::suggest(|| std::fs::read(path), fits_row).await? {
        let card = Card::preview("Suggested changes".into(), result.items, "", result.runs);
        show(preview_anchor(mtm), &card, 6., mtm);
    }
    Ok(())
}

pub(crate) fn preview(proposal: &Proposal, mtm: MainThreadMarker) {
    let anchor = preview_anchor(mtm);
    match proposal {
        Proposal::Wait {} => println!("Carry stays quiet"),
        Proposal::Ask(question) => show(anchor, &Card::ask(question), 6., mtm),
        Proposal::Offer(plan) => {
            let items = items(&plan.changes, |row| fits(row, WIDTH - 56., 12., mtm));
            let complete = items.is_some();
            let mut card = Card::plan(
                plan,
                items.unwrap_or_else(|| vec!["Details don’t fit in this preview".into()]),
            );
            if let Some(other) = &plan.alternative {
                card.lines.push(format!("Or {}", other.title()));
            }
            show(anchor, &card, 6., mtm);
            if complete
                && let Some((target, chip)) = Ghost::Preview.cell(plan)
                && fits(&target.value, 226., 55. * 0.34, mtm)
                && {
                    let note = chip_width(&chip).max(238.);
                    note <= anchor.x + 119.
                        && chip.iter().all(|line| fits(line, note - 18., 11.5, mtm))
                }
            {
                let cell = Area {
                    x: anchor.x - 119.,
                    y: anchor.y,
                    width: 238.,
                    height: 55.,
                };
                linger(ghost(&cell, &target.value, &chip, mtm), 6.);
            }
        }
    }
}
