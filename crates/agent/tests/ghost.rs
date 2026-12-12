use carry_agent::{Context, Demonstration, Request};
use carry_observation::Activity;

fn run(item: &str, queue: &str) -> Demonstration {
    Demonstration {
        events: vec![Activity {
            time_ms: 0,
            app: "Numbers".into(),
            item: item.into(),
            activity: "Set the queue".into(),
        }],
        result: Request {
            id: item.into(),
            queue: queue.into(),
        },
    }
}

#[test]
fn only_demonstrated_runs_that_reached_the_destination_count() {
    let context = Context {
        demonstrations: vec![
            run("P-100", "Vendor review"),
            run("P-101", "Purchasing"),
            run("P-102", "Purchasing"),
            run("P-103", "Vendor review"),
            run("P-103", " vendor review "),
        ],
        recent: vec![],
        selected: None,
        destinations: vec!["Vendor review".into(), "Purchasing".into()],
    };
    assert_eq!(context.runs_to("Vendor review"), 2);
    assert_eq!(context.runs_to("Purchasing"), 2);
    assert_eq!(context.runs_to("Approved"), 0);
    assert_eq!(context.runs_to("  "), 0);
}
