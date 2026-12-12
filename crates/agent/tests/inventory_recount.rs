use carry_agent::text::Slot;
use carry_agent::{
    Applied, OfferExit, Outcome, Target,
    live::{Coordinator, Declined, Desk, LiveConfig, Offered},
    table::{Edit, Sheet, Table, TableError},
};
use carry_observation::{
    capture::{AppIdentity, CellRange, Change, Observation, Selection, Source, TableSnapshot},
    live_source::{LiveSource, SourceStatus, WatchConfig},
};
use carry_trace::{Collector, Fact, Presentation, Reason, Subscription};
use std::{cell::RefCell, io::Cursor, path::Path, time::Duration};

const ITEM: &str = "0417 / A-03";
const LOOKALIKE: &str = "0417 / A-04";
const DOCUMENT: &str = "Inventory recount";
const TABLE: &str = "Stock count";

struct Recount {
    events: Vec<Observation>,
    grid: Vec<Vec<String>>,
    numbers: AppIdentity,
}

impl Recount {
    fn start() -> Self {
        Self::start_with("9", "12")
    }

    fn start_with(initial: &str, expected: &str) -> Self {
        let mut run = Self {
            events: vec![],
            grid: [
                [
                    "Item key",
                    "SKU",
                    "Bin",
                    "Expected",
                    "Count 1",
                    "Recount",
                    "Reason",
                    "Review",
                    "Discrepancy",
                ],
                [ITEM, "0417", "A-03", expected, "", "", "", "", ""],
                [LOOKALIKE, "0417", "A-04", "6", "", "", "", "", ""],
            ]
            .map(|row| row.map(str::to_owned).to_vec())
            .to_vec(),
            numbers: AppIdentity {
                pid: 1,
                bundle_id: Some("com.apple.Numbers".into()),
                name: "Numbers".into(),
            },
        };
        run.push(Change::AccessibilityPermission { granted: true });
        run.activate_numbers();
        run.select(1, 4);
        run.grid[1][4] = initial.into();
        run.select(2, 4);
        run
    }

    fn push(&mut self, change: Change) {
        let sequence = self.events.len() as u64 + 1;
        self.events.push(Observation {
            schema_version: 1,
            session_id: "fictional-inventory".into(),
            event_id: format!("inventory-{sequence}"),
            sequence,
            observed_at_ms: sequence * 100,
            captured_at_ms: sequence * 100,
            source: Source::LiveMacos,
            change,
        });
    }

    fn activate_numbers(&mut self) {
        self.push(Change::AppActivated {
            app: self.numbers.clone(),
        });
    }

    fn check_count_sheet(&mut self) {
        self.push(Change::AppActivated {
            app: AppIdentity {
                pid: 2,
                bundle_id: Some("com.apple.finder".into()),
                name: "Finder".into(),
            },
        });
        self.activate_numbers();
    }

    fn select(&mut self, row: usize, column: usize) {
        self.push(Change::TableRead {
            app: self.numbers.clone(),
            window_title: Some(DOCUMENT.into()),
            table: TableSnapshot {
                document: DOCUMENT.into(),
                table: TABLE.into(),
                header_rows: 1,
                selection: Some(CellRange {
                    row,
                    column,
                    rows: 1,
                    columns: 1,
                }),
                rows: self.grid.clone(),
            },
        });
    }

    fn commit_recount(&mut self, row: usize, value: &str) {
        self.select(row, 5);
        self.grid[row][5] = value.into();
        self.select(row, 6);
    }

    fn commit_reason(&mut self, row: usize) {
        self.grid[row][6] = "SHORT".into();
        self.select(row, 7);
    }

    fn finish_count(&mut self) {
        self.check_count_sheet();
        self.commit_recount(1, "9");
        self.commit_reason(1);
    }

    fn now(&self) -> u64 {
        self.events.last().unwrap().observed_at_ms
    }

    fn open_purchase_request(&mut self, request: &str) {
        let mail = AppIdentity {
            pid: 3,
            bundle_id: Some("com.apple.mail".into()),
            name: "Mail".into(),
        };
        self.push(Change::AppActivated { app: mail.clone() });
        self.push(Change::WindowFocused {
            app: mail,
            title: Some(format!("Carry Purchase Request {request}")),
        });
    }

    fn select_purchase_row(&mut self, request: &str) {
        self.activate_numbers();
        self.push(Change::SelectionChanged {
            app: self.numbers.clone(),
            window_title: Some("Carry Observation Requests".into()),
            selection: Selection::Selected(request.into()),
        });
    }

    fn replay(&self, watch: WatchConfig) -> LiveSource {
        let lines = self
            .events
            .iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        let source = LiveSource::replay_observations(watch, Cursor::new(lines), Duration::ZERO);
        assert_eq!(source.wait(Duration::from_secs(2)), SourceStatus::Finished);
        source
    }

    async fn offers(&mut self) -> (Coordinator, Vec<Offered>, Subscription) {
        let config = LiveConfig::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/inventory-recount.json"),
        )
        .unwrap();
        let (watch, mut coordinator) = config.into_parts();
        let collector = Collector::new(128);
        let source = self.replay(watch.with_trace(collector.producer()));
        let now = self.now();
        let mut offers = Vec::new();
        while let Some(trigger) = source.try_recv() {
            coordinator.observe(trigger);
            if let Some(ready) = coordinator.due(self, now) {
                let decided = Coordinator::decide(ready, None).await;
                if let Some(staged) = coordinator.settle(decided, self, |_| now) {
                    let offer = coordinator.present(staged, self, |_| now).unwrap();
                    offer.presentation(Presentation::Shown);
                    offers.push(offer);
                }
            }
        }
        (coordinator, offers, collector.subscribe())
    }

    fn tab(
        &mut self,
        agent: &mut Coordinator,
        offered: Offered,
        sheet: &RefCell<Grid>,
    ) -> Result<Vec<Applied<TableError<()>>>, Declined> {
        let now = self.now();
        offered.presentation(Presentation::Tab);
        agent
            .accept(
                offered,
                self,
                |_| now,
                |_| Ok(Box::new(Table::new(Stock(sheet)))),
            )
            .0
            .map(|done| done.applied)
    }
}

#[test]
fn the_default_watch_keeps_purchase_and_recount_evidence_separate() {
    let mut run = Recount::start();
    let config =
        LiveConfig::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/all.json"))
            .unwrap();
    let (watch, _) = config.into_parts();

    run.open_purchase_request("P-104");
    run.select_purchase_row("P-105");
    run.select_purchase_row("P-104");
    run.finish_count();
    let source = run.replay(watch);

    let purchase = source.try_recv().unwrap();
    assert_eq!(purchase.candidate.workflow_id, "mail-to-numbers");
    let recount = source.try_recv().unwrap();
    assert_eq!(recount.candidate.workflow_id, "inventory-recount");
    assert!(recount.recount.is_some());
    assert!(source.try_recv().is_none());
}

type Grid = Vec<Vec<String>>;

struct Stock<'a>(&'a RefCell<Grid>);

impl Sheet for Stock<'_> {
    type Error = ();

    fn grid(&mut self, table: &str) -> Result<Grid, ()> {
        (table == TABLE).then(|| self.0.borrow().clone()).ok_or(())
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, ()> {
        if table != TABLE {
            return Err(());
        }
        let mut grid = self.0.borrow_mut();
        for edit in edits {
            grid[edit.row][edit.column].clone_from(&edit.value);
        }
        Ok(true)
    }
}

impl Desk for Recount {
    type Error = ();

    fn frontmost(&mut self, app: &str) -> bool {
        app == "Numbers"
    }
    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, ()> {
        if table != TABLE {
            return Err(());
        }
        Ok(self.grid.clone())
    }
    fn recount_table(
        &mut self,
        document: &str,
        table: &str,
        item: &str,
    ) -> Option<Vec<Vec<String>>> {
        let row = self
            .events
            .iter()
            .rev()
            .find_map(|event| match &event.change {
                Change::TableRead { table, .. } => table.selection.map(|selection| selection.row),
                _ => None,
            })?;
        (document == DOCUMENT && table == TABLE && self.grid[row][0] == item)
            .then(|| self.grid.clone())
    }
    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, ()> {
        Err(())
    }
    fn folder(&mut self, _: &str, _: &str) -> Result<Vec<String>, ()> {
        Err(())
    }
}

#[tokio::test]
async fn returning_to_the_original_bin_offers_once_only_after_both_commits() {
    let mut run = Recount::start();
    run.check_count_sheet();
    run.commit_recount(1, "9");
    assert!(run.offers().await.1.is_empty());

    run.commit_reason(1);
    run.select(1, 7);
    let (agent, offers, mut trace) = run.offers().await;
    assert_eq!(offers.len(), 1);
    let [change] = offers[0].changes() else {
        panic!("expected one bounded table change");
    };
    let Target::Cells { row, values, .. } = &change.target else {
        panic!("expected cells");
    };
    assert_eq!(row, ITEM);
    assert_eq!(
        values
            .iter()
            .map(|cell| (cell.column.as_str(), cell.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Review", "Pending supervisor review"),
            ("Discrepancy", "3 short")
        ]
    );
    assert_eq!(
        agent
            .evidence(offers[0].trace_id())
            .unwrap()
            .evidence_event_ids,
        ["inventory-4", "inventory-9"]
    );
    let events = trace.read();
    assert!(events.iter().any(|event| matches!(&event.fact, Fact::Inputs { inputs, .. }
        if inputs.iter().filter_map(|input| input.observation_id.as_deref()).eq(["inventory-4", "inventory-8", "inventory-9"]))));
    assert_eq!(
        events
            .iter()
            .filter(|event| event.fact
                == (Fact::Presentation {
                    action: Presentation::Shown
                }))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_committed_recount_survives_an_app_switch_before_the_reason() {
    let mut run = Recount::start_with("9,0", "12,0");
    run.commit_recount(1, "9,0");
    run.check_count_sheet();
    run.select(1, 6);
    assert!(run.offers().await.1.is_empty());

    run.commit_reason(1);

    let (_, offers, _) = run.offers().await;
    assert_eq!(offers.len(), 1);
    assert!(matches!(&offers[0].changes()[0].target, Target::Cells { row, .. } if row == ITEM));
}

#[tokio::test]
async fn a_changed_recount_while_away_does_not_reuse_the_old_commit() {
    let mut run = Recount::start_with("9,0", "12,0");
    run.commit_recount(1, "9,0");
    run.check_count_sheet();
    run.grid[1][5] = "8,0".into();
    run.select(1, 6);
    run.commit_reason(1);

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn numbers_whole_counts_with_a_decimal_comma_still_offer_the_correct_shortfall() {
    let mut run = Recount::start_with("9,0", "12,0");
    run.check_count_sheet();
    run.commit_recount(1, "9,0");
    run.commit_reason(1);

    let (_, offers, _) = run.offers().await;
    assert_eq!(offers.len(), 1);
    let Target::Cells { values, .. } = &offers[0].changes()[0].target else {
        panic!("expected cells");
    };
    assert_eq!(values[1].value, "3 short");
}

#[tokio::test]
async fn a_fractional_recount_does_not_get_rounded_into_an_offer() {
    let mut run = Recount::start_with("9,0", "12,0");
    run.check_count_sheet();
    run.commit_recount(1, "9,5");
    run.commit_reason(1);

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn a_committed_recount_for_the_other_bin_is_silent() {
    let mut run = Recount::start();
    run.check_count_sheet();
    run.commit_recount(2, "9");
    run.commit_reason(2);

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn a_recount_matching_expected_stock_is_silent() {
    let mut run = Recount::start();
    run.check_count_sheet();
    run.commit_recount(1, "12");
    run.commit_reason(1);

    let (_, offers, mut trace) = run.offers().await;
    assert!(offers.is_empty());
    assert!(trace.read().iter().any(|event| event.fact
        == (Fact::Dropped {
            reason: Reason::NoOffer
        })));
}

#[tokio::test]
async fn a_preexisting_recount_is_not_fresh_evidence() {
    let mut run = Recount::start();
    run.check_count_sheet();
    run.grid[1][5] = "9".into();
    run.select(1, 6);
    run.commit_reason(1);

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn returning_after_the_original_deadline_does_not_resume() {
    let mut run = Recount::start();
    run.finish_count();
    for event in &mut run.events[4..] {
        event.observed_at_ms += 120_001;
    }

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn a_stream_gap_discards_a_pending_count_even_after_fresh_permission() {
    let mut run = Recount::start();
    run.push(Change::AccessibilityPermission { granted: true });
    run.finish_count();
    for event in &mut run.events[4..] {
        event.sequence += 1;
    }

    assert!(run.offers().await.1.is_empty());
}

#[tokio::test]
async fn losing_permission_retires_a_queued_offer() {
    let mut run = Recount::start();
    run.finish_count();
    run.push(Change::AccessibilityPermission { granted: false });

    let (_, offers, mut trace) = run.offers().await;
    assert!(offers.is_empty());
    assert!(trace.read().iter().any(|event| event.fact
        == (Fact::Dropped {
            reason: Reason::Interrupted
        })));
}

#[tokio::test]
async fn tab_writes_and_verifies_only_the_promised_cells() {
    let mut run = Recount::start();
    run.finish_count();
    let (mut agent, mut offers, mut trace) = run.offers().await;
    let sheet = RefCell::new(run.grid.clone());
    let mut expected = run.grid.clone();
    expected[1][7] = "Pending supervisor review".into();
    expected[1][8] = "3 short".into();

    let applied = run.tab(&mut agent, offers.pop().unwrap(), &sheet).unwrap();

    assert_eq!(applied, [Applied::Outcome(Outcome::Verified)]);
    assert_eq!(sheet.into_inner(), expected);
    assert!(
        trace
            .read()
            .iter()
            .any(|event| event.fact == (Fact::ExecutionFinished { verified: true }))
    );
}

#[tokio::test]
async fn tab_after_the_recount_changes_is_rejected_before_writing() {
    let mut run = Recount::start();
    run.finish_count();
    let (mut agent, mut offers, _) = run.offers().await;
    run.grid[1][5] = "12".into();
    let sheet = RefCell::new(run.grid.clone());

    let result = run.tab(&mut agent, offers.pop().unwrap(), &sheet);

    assert_eq!(result, Err(Declined::Changed));
    assert_eq!(sheet.into_inner(), run.grid);
}

#[tokio::test]
async fn tab_with_the_lookalike_selected_is_rejected_before_writing() {
    let mut run = Recount::start();
    run.finish_count();
    let (mut agent, mut offers, _) = run.offers().await;
    run.select(2, 7);
    let sheet = RefCell::new(run.grid.clone());

    let result = run.tab(&mut agent, offers.pop().unwrap(), &sheet);

    assert_eq!(result, Err(Declined::Changed));
    assert_eq!(sheet.into_inner(), run.grid);
}

#[tokio::test]
async fn esc_ends_the_offer_without_a_write() {
    let mut run = Recount::start();
    run.finish_count();
    let (mut agent, mut offers, mut trace) = run.offers().await;
    let offered = offers.pop().unwrap();
    let before = run.grid.clone();

    offered.presentation(Presentation::Esc);
    agent.end(offered, OfferExit::Dismissed);

    assert_eq!(run.grid, before);
    let events = trace.read();
    assert!(events.iter().any(|event| event.fact
        == (Fact::Presentation {
            action: Presentation::Esc
        })));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.fact, Fact::Effect { .. }))
    );
}
