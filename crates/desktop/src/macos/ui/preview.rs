use super::{Offer, Pick, Stop, draw::screen, ghost};
use crate::macos::offer::{adapter, bundle, locate, staged};
use carry_agent::{Adapter, OfferExit, Proposal};
use carry_desktop::{
    marker::{CURSOR, Placed, Rect, Spot, place},
    preview::{self, Suggestion, ghost_cell, items},
};
use objc2::MainThreadMarker;
use std::error::Error;

const MOCK: Rect = Rect {
    x: 0.,
    y: 160.,
    width: 238.,
    height: 55.,
};

pub(crate) fn anchored(mtm: MainThreadMarker) -> Offer {
    anchored_at(screen(mtm).width / 2., MOCK.y, mtm)
}

pub(crate) fn anchored_at(x: f64, y: f64, mtm: MainThreadMarker) -> Offer {
    Offer::pointing(Placed { x, y, size: CURSOR }, mtm)
}

pub(crate) async fn suggest(path: &str, mtm: MainThreadMarker) -> super::super::Result<()> {
    let read = || tokio::fs::read(path);
    let Some(Suggestion {
        items,
        offer,
        trace,
        ..
    }) = preview::suggest(read, |_| true).await?
    else {
        println!("Carry stays quiet");
        return Ok(());
    };
    let first = offer.changes()[0].clone();
    let app = bundle(&first.app).ok_or_else(|| format!("Open {} first", first.app))?;
    for item in &items {
        println!("Offer · {item}");
    }
    let areas = locate(&first).unwrap_or_default();
    let mut shown = staged(&first, &areas, mtm);
    match shown.hold(&app, false, mtm)? {
        Pick::Primary => {
            let built = |change: &_| {
                adapter(change).map(|kind| kind as Box<dyn Adapter<Error = Box<dyn Error>>>)
            };
            let current = read().await;
            let verified = match preview::accept(offer, || current, built) {
                Ok(done) => {
                    for (change, result) in done.changes.iter().zip(&done.applied) {
                        println!("{}: {} · {result:?}", change.app, change.summary);
                    }
                    let receipt = done.receipt();
                    println!("{}", receipt.title);
                    receipt.verified
                }
                Err(message) => {
                    println!("{message}");
                    false
                }
            };
            shown.settle(verified, mtm);
        }
        Pick::Dismissed => {
            println!("Dismissed");
            shown.close();
            offer.end(OfferExit::Dismissed);
        }
        Pick::TimedOut => {
            println!("Timed out");
            shown.close();
            offer.end(OfferExit::TimedOut);
        }
        Pick::Interrupted | Pick::All => {
            println!("Interrupted");
            shown.close();
        }
    }
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    Ok(())
}

pub(crate) fn preview(proposal: &Proposal, mtm: MainThreadMarker) {
    match proposal {
        Proposal::Wait {} => println!("Carry stays quiet"),
        Proposal::Ask(question) => {
            println!("{}", question.question);
            for (i, option) in question.options.iter().enumerate() {
                println!("  {}. {option}", i + 1);
            }
        }
        Proposal::Offer(plan) => {
            println!("{}", plan.action.title());
            for row in items(&plan.changes, |_| true).unwrap_or_default() {
                println!("Offer · {row}");
            }
            let Some(value) = ghost_cell(plan) else {
                return;
            };
            let area = super::Area {
                x: (screen(mtm).width - MOCK.width) / 2.,
                y: MOCK.y,
                width: MOCK.width,
                height: MOCK.height,
            };
            let shown = ghost::cell(&area, value, mtm);
            let at = place(Spot::Cell, area.rect(), shown.end, screen(mtm));
            if let Some(offer) = Offer::new(vec![shown], vec![Stop { at, ghost: Some(0) }], mtm) {
                offer.linger(6.);
            }
        }
    }
}
