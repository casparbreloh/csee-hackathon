use super::{
    Area, Card,
    draw::{linger, show},
    ghost::ghost,
    shown,
};
use carry_agent::{Applied, Outcome, Proposal};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSPoint;

pub(crate) fn preview(proposal: &Proposal, mtm: MainThreadMarker) {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    let anchor = NSPoint::new(width / 2., 160.);
    match proposal {
        Proposal::Wait => println!("Carry stays quiet"),
        Proposal::Ask(question) => show(anchor, &Card::ask(question), 6., mtm),
        Proposal::Offer(plan) => {
            show(anchor, &Card::offer(plan), 6., mtm);
            if let Some((change, also)) = plan.in_place() {
                let cell = Area {
                    x: anchor.x - 119.,
                    y: anchor.y,
                    width: 238.,
                    height: 55.,
                };
                let mut chip = vec!["Tab accept · Esc dismiss".to_owned()];
                chip.extend(
                    also.iter()
                        .map(|other| format!("+ also: {} in {}", other.summary, other.app)),
                );
                chip.push(format!("like {} past runs", plan.runs));
                let value = shown(change).unwrap_or_default();
                linger(ghost(&cell, &value, &chip, mtm), 6.);
            }
            let receipt = if plan.changes.is_empty() {
                Card::receipt(&format!("Done: {}", plan.action.title()), true)
            } else {
                let verified: Vec<Applied<String>> = plan
                    .changes
                    .iter()
                    .map(|_| Applied::Outcome(Outcome::Verified))
                    .collect();
                Card::applied(&plan.changes, &verified)
            };
            show(anchor, &receipt, 2.5, mtm);
        }
    }
}
