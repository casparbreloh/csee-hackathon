import json
from pathlib import Path
import subprocess
import sys
import unittest


OBSERVATION = Path(__file__).resolve().parents[1]
EXPORTER = OBSERVATION / "examples" / "export_ocel.py"
REPLAY = OBSERVATION / "tests/fixtures/purchase/live-loop-handoff.ndjson"


class ExportReplay:
    def __init__(self):
        self.observations = [json.loads(line) for line in REPLAY.read_text().splitlines()]

    def run(self):
        return subprocess.run(
            [sys.executable, str(EXPORTER)],
            input="\n".join(map(json.dumps, self.observations)),
            text=True,
            capture_output=True,
            timeout=10,
        )


class OcelExportScenarios(unittest.TestCase):
    def export(self, replay):
        result = replay.run()
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def test_interleaved_selections_link_to_the_observed_request_not_the_pending_one(self):
        log = self.export(ExportReplay())
        self.assertEqual(set(log), {"objectTypes", "eventTypes", "objects", "events"})
        self.assertEqual(
            {obj["id"] for obj in log["objects"]},
            {"session:live-loop-handoff", "request:live-loop-handoff:P-104", "request:live-loop-handoff:P-105"},
        )
        self.assertTrue(all(not obj["relationships"] for obj in log["objects"]))
        events = {event["id"]: event for event in log["events"]}
        p105_link = {"objectId": "request:live-loop-handoff:P-105", "qualifier": "selection_request_id"}
        p104_link = {"objectId": "request:live-loop-handoff:P-104", "qualifier": "selection_request_id"}
        self.assertIn(p105_link, events["live-loop-handoff:5"]["relationships"])
        self.assertNotIn(p104_link, events["live-loop-handoff:5"]["relationships"])
        self.assertIn(p104_link, events["live-loop-handoff:6"]["relationships"])
        self.assertEqual(events["live-loop-handoff:6"]["type"], "finder_file_selected")
        self.assertEqual(events["live-loop-handoff:6"]["time"], "1970-01-01T00:00:01.500+00:00")

    def test_non_request_events_keep_their_order_without_inventing_item_links(self):
        replay = ExportReplay()
        replay.observations[4]["selection"] = {"state": "unknown"}
        replay.observations[5]["window_title"] = "Unscoped folder"
        replay.observations[5]["observed_at_ms"] = 1001
        log = self.export(replay)
        self.assertEqual([event["id"] for event in log["events"]], [obs["event_id"] for obs in replay.observations])
        for index in (0, 4, 5):
            self.assertEqual(log["events"][index]["relationships"], [{"objectId": "session:live-loop-handoff", "qualifier": "session"}])
        self.assertIn({"name": "sequence", "value": 6}, log["events"][5]["attributes"])
        self.assertIn({"name": "selection_state", "value": "unknown"}, log["events"][4]["attributes"])
        self.assertNotIn("Unscoped folder", json.dumps(log))

    def test_duplicate_event_ids_fail_without_partial_output(self):
        replay = ExportReplay()
        replay.observations[1]["event_id"] = replay.observations[0]["event_id"]
        result = replay.run()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("line 2: duplicate event ID", result.stderr)


if __name__ == "__main__":
    unittest.main()
