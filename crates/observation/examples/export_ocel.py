import argparse
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import re
import sys


PROFILE = Path(__file__).resolve().parents[1] / "profiles/purchase.v1.json"
EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)


def required_text(record, key):
    value = record[key]
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{key} must be a nonempty string")
    return value


def unsigned(record, key):
    value = record[key]
    if type(value) is not int or value < 0:
        raise ValueError(f"{key} must be a nonnegative integer")
    return value


def selection_request(event, profile, bundle_id, value, request_pattern):
    for app, activity in (
        ("numbers", "numbers_request_selected"),
        ("finder", "finder_file_selected"),
    ):
        scope = profile[app]
        if (
            bundle_id not in scope["bundle_ids"]
            or event.get("window_title") not in scope["window_titles"]
        ):
            continue
        request_id = value
        if app == "finder":
            request_id = value.removesuffix(scope["filename_suffix"])
            if request_id == value:
                continue
        if request_pattern.fullmatch(request_id):
            return activity, request_id
    return "selection_changed", None


def export(lines, profile):
    request_rule = profile["request_id"]
    prefix = re.escape(request_rule["prefix"])
    request_pattern = re.compile(rf"{prefix}[0-9]{{{request_rule['digits']}}}")
    objects = {}
    event_types = {}
    events = {}

    def link(kind, object_id, qualifier):
        objects.setdefault(
            object_id, {"id": object_id, "type": kind, "attributes": [], "relationships": []}
        )
        return {"objectId": object_id, "qualifier": qualifier}

    for number, line in enumerate(lines, start=1):
        if not line.strip():
            continue
        try:
            event = json.loads(line)
            if unsigned(event, "schema_version") != 1:
                raise ValueError("unsupported observation schema")
            event_id = required_text(event, "event_id")
            if event_id in events:
                raise ValueError("duplicate event ID")
            session = required_text(event, "session_id")
            activity = required_text(event, "kind")
            observed_ms = unsigned(event, "observed_at_ms")
            attributes = {
                "sequence": ("integer", unsigned(event, "sequence")),
                "captured_at_ms": ("integer", unsigned(event, "captured_at_ms")),
            }
            relationships = [link("session", f"session:{session}", "session")]
            bundle_id = (event.get("app") or {}).get("bundle_id")
            if isinstance(bundle_id, str):
                attributes["app_bundle_id"] = ("string", bundle_id)
            if activity == "accessibility_permission":
                granted = event["granted"]
                if type(granted) is not bool:
                    raise ValueError("granted must be a boolean")
                attributes["granted"] = ("boolean", granted)
            if activity == "selection_changed":
                selection = event["selection"]
                state = required_text(selection, "state")
                if state not in ("selected", "empty", "unknown"):
                    raise ValueError("unsupported selection state")
                attributes["selection_state"] = ("string", state)
                if state == "selected":
                    activity, request_id = selection_request(
                        event, profile, bundle_id, required_text(selection, "value"), request_pattern
                    )
                    if request_id is not None:
                        relationships.append(
                            link("request", f"request:{session}:{request_id}", "selection_request_id")
                        )
            time = (EPOCH + timedelta(milliseconds=observed_ms)).isoformat(timespec="milliseconds")
            events[event_id] = {
                "id": event_id,
                "type": activity,
                "time": time,
                "attributes": [
                    {"name": name, "value": value} for name, (_, value) in attributes.items()
                ],
                "relationships": relationships,
            }
            event_types.setdefault(activity, {}).update({name: kind for name, (kind, _) in attributes.items()})
        except (AttributeError, KeyError, TypeError, ValueError, OverflowError) as error:
            raise ValueError(f"line {number}: {error}") from error

    object_types = sorted({obj["type"] for obj in objects.values()})
    return {
        "objectTypes": [{"name": kind, "attributes": []} for kind in object_types],
        "eventTypes": [
            {
                "name": name,
                "attributes": [{"name": attr, "type": kind} for attr, kind in attributes.items()],
            }
            for name, attributes in event_types.items()
        ],
        "objects": list(objects.values()),
        "events": list(events.values()),
    }


def main():
    argparse.ArgumentParser(
        description="Export fictional purchase observation NDJSON from stdin as OCEL 2.0 JSON."
    ).parse_args()
    try:
        log = export(sys.stdin, json.loads(PROFILE.read_text(encoding="utf-8")))
    except (OSError, ValueError) as error:
        sys.exit(f"OCEL export: {error}")
    json.dump(log, sys.stdout, indent=2)
    print()


if __name__ == "__main__":
    main()
