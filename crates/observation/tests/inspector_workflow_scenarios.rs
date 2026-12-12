#[path = "support/inspector_workflow.rs"]
mod inspector_workflow;

use inspector_workflow::WorkflowInspector;

#[tokio::test]
async fn a_recorded_workflow_streams_its_branch_and_restores_the_candidate_on_reconnect() {
    let mut inspector = WorkflowInspector::connect().await;
    inspector.replay_recorded();

    inspector
        .should_show("Waiting for evidence that the review is complete")
        .await;
    inspector.should_show("Review appears complete").await;
    inspector.should_show_candidate().await;

    inspector.reconnect().await;
    inspector.should_restore_candidate().await;
}

#[tokio::test]
async fn an_in_flight_decision_is_visible_before_the_provider_replies() {
    let mut inspector = WorkflowInspector::connect().await;
    inspector.replay_with_paused_provider();

    inspector.should_show_in_flight_decision().await;
    inspector.release_provider();

    inspector.should_show_candidate().await;
}

#[tokio::test]
async fn an_unanswered_decision_times_out_without_emitting_a_candidate() {
    let mut inspector = WorkflowInspector::connect().await;
    inspector.replay_with_unanswered_provider();

    inspector.should_finish_held("Decision timed out").await;
}

#[tokio::test]
async fn a_configured_branch_hold_is_not_overwritten_at_the_end_of_replay() {
    let mut inspector = WorkflowInspector::connect().await;
    inspector.replay_with_branch_hold();

    inspector
        .should_finish_held("Waiting for qualifying evidence")
        .await;
}

#[tokio::test]
async fn missing_evidence_is_distinct_from_abstention() {
    let mut missing = WorkflowInspector::connect().await;
    missing.replay_with_missing_evidence();

    missing
        .should_finish_held("Not enough evidence to decide")
        .await;

    let mut abstained = WorkflowInspector::connect().await;
    abstained.replay_with_abstention();

    abstained
        .should_finish_held("Could not choose a path")
        .await;
}
