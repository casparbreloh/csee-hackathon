use super::{
    Area, Card, Pick, Tone, WIDTH,
    draw::{fits, linger, show},
    ghost::{chip_width, ghost},
    keys::accept,
};
use crate::macos::offer::{adapter, bundle};
use carry_agent::{Adapter, OfferExit, Proposal};
use carry_desktop::preview::{self, Ghost, Suggestion, items};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSPoint;
use std::error::Error;

pub(crate) fn preview_anchor(mtm: MainThreadMarker) -> NSPoint {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    NSPoint::new(width / 2., 160.)
}

pub(crate) async fn suggest(path: &str, mtm: MainThreadMarker) -> super::super::Result<()> {
    let read = || std::fs::read(path);
    let fits_row = |row: &str| fits(row, WIDTH - 56., 12., mtm);
    let Some(Suggestion {
        items,
        runs,
        offer,
        trace,
    }) = preview::suggest(read, fits_row).await?
    else {
        println!("Carry stays quiet");
        return Ok(());
    };
    let focused = &offer.changes()[0].app;
    let app = bundle(focused).ok_or_else(|| format!("Open {focused} first"))?;
    for item in &items {
        println!("Offer · {item}");
    }
    let mut card = Card::preview("Suggested changes".into(), items, "", runs);
    card.badge = "Tab ⇥";
    card.tone = Tone::Offer;
    card.lines.push("Esc dismiss".into());
    let anchor = preview_anchor(mtm);
    match accept(&app, anchor, &card, false, mtm)? {
        Pick::Primary => {
            let built = |change: &_| {
                adapter(change).map(|kind| kind as Box<dyn Adapter<Error = Box<dyn Error>>>)
            };
            let result = match preview::accept(offer, read, built) {
                Ok(done) => {
                    for (change, result) in done.changes.iter().zip(&done.applied) {
                        println!("{}: {} · {result:?}", change.app, change.summary);
                    }
                    Card::applied(&done.changes, &done.applied)
                }
                Err(message) => Card::receipt(message, false),
            };
            println!("{}", result.title);
            show(anchor, &result, 3., mtm);
        }
        Pick::Dismissed => {
            println!("Dismissed");
            offer.end(OfferExit::Dismissed);
        }
        Pick::TimedOut => {
            println!("Timed out");
            offer.end(OfferExit::TimedOut);
        }
        Pick::Interrupted | Pick::Alternative | Pick::All => println!("Interrupted"),
    }
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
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
