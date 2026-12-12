import argparse
import json
import random
import shutil
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

MARKER = ".carry-demo"
BOOK = "Purchase requests"
COLUMNS = ["ID", "Supplier", "Amount", "Category", "Size", "Queue", "Owner", "Folder"]
NO_OWNER = "—"
FOLDERS = ["Intake", "Vendor review", "Purchasing", "IT review", "Approval", "Archive", "Drafts", "Templates"]

BRANCHES = {
    "A": {"name": "New vendor", "queue": "Vendor review", "owner": "Sam", "folder": "Vendor review", "draft": "W-9 request"},
    "B": {"name": "Renewal", "queue": "Purchasing", "owner": "Rio", "folder": "Purchasing", "draft": "Renewal note"},
    "C": {"name": "Software", "queue": "IT review", "owner": "Lena", "folder": "IT review", "draft": "Security questionnaire"},
    "D": {"name": "Large purchase", "queue": "Approval", "owner": "Mira", "folder": "Approval", "draft": "Approval request"},
    "E": {"name": "Small supplies", "queue": "Done", "owner": NO_OWNER, "folder": "Archive", "draft": None},
}

PAST = {
    "A": [("New vendor", "Small")] * 4 + [("New vendor", "Standard")] * 4,
    "B": [("Renewal", "Small")] * 4 + [("Renewal", "Standard")] * 4,
    "C": [("Software", "Small")] * 4 + [("Software", "Standard")] * 4,
    "D": [("Supplies", "Large")] * 4 + [("Equipment", "Large")] * 4,
    "E": [("Supplies", "Small")] * 8,
}

OPEN = [
    ("A", "New vendor", "Standard"),
    ("B", "Renewal", "Small"),
    ("C", "Software", "Standard"),
    ("D", "Equipment", "Large"),
    ("E", "Supplies", "Small"),
    ("conflict", "Software", "Large"),
    ("conflict", "New vendor", "Large"),
    ("B", "Renewal", "Standard"),
]

AMOUNTS = {"Small": (120, 950), "Standard": (1200, 9800), "Large": (12000, 85000)}

NOTES = {
    "New vendor": "First order from this supplier.",
    "Renewal": "Renews the existing annual contract.",
    "Software": "Software licence for the team.",
    "Equipment": "Equipment for the workshop.",
    "Supplies": "Office supplies.",
}

SUPPLIERS = [
    "Atlas Paper", "Beacon Labs", "Cobalt Desks", "Dune Lighting", "Elm Street Print", "Fernhill Tools",
    "Granite Cables", "Harbor Ink", "Iris Analytics", "Juniper Desks", "Kestrel Lamps", "Lumen Software",
    "Maple Freight", "Northstar Print", "Orchid Cleaning", "Pine Ridge Office", "Quill Stationers",
    "Ridgeway Audio", "Saltmarsh Coffee", "Tidewater Chairs", "Umber Studio", "Vela Networks",
    "Willow Badges", "Yarrow Cloud", "Zephyr Monitors", "Amberline Tape", "Birchwood Shelving",
    "Copperleaf Licences", "Driftwood Signs", "Emberly Batteries", "Foxglove Catering", "Gullwing Bikes",
    "Hollow Oak Furniture", "Indigo Labels", "Jasper Scanners", "Kelpie Couriers", "Larch Plants",
    "Moonrise Projectors", "Nettle Uniforms", "Oakmoss Printing", "Pebble Headsets", "Quarry Lockers",
    "Rowan Whiteboards", "Sorrel Water", "Thistle Routers", "Upland Keys", "Verbena Mats", "Wren Storage",
]

TEMPLATES = {
    "W-9 request": (
        "To: {supplier}\n"
        "Subject: W-9 form for purchase request {id}\n\n"
        "Hello {supplier} team,\n\n"
        "before we can add you as a new supplier for request {id} ({amount} EUR), "
        "please send us a completed W-9 form.\n\n"
        "Thank you,\nSam, Vendor review\n"
    ),
    "Renewal note": (
        "Renewal note for {id}\n\n"
        "Supplier: {supplier}\n"
        "Amount: {amount} EUR\n"
        "The existing contract is renewed on the same terms. Purchasing (Rio) places the order.\n"
    ),
    "Security questionnaire": (
        "Security questionnaire for {id}\n\n"
        "Supplier: {supplier}\n"
        "1. Where is customer data stored?\n"
        "2. Do you support single sign-on?\n"
        "3. When was your last external security review?\n\n"
        "Lena, IT review\n"
    ),
    "Approval request": (
        "Approval request for {id}\n\n"
        "Supplier: {supplier}\n"
        "Amount: {amount} EUR\n"
        "This purchase is above the approval limit. Mira, please approve or decline.\n"
    ),
}

PREFIX = ["Request received", "Row added", "Category set", "Size set"]
START = datetime(2026, 10, 5, 9, 0, tzinfo=timezone.utc)


def size_of(amount):
    if amount < 1000:
        return "Small"
    if amount < 10000:
        return "Standard"
    return "Large"


def amount_for(rng, size):
    low, high = AMOUNTS[size]
    amount = rng.randrange(low, high + 1, 10)
    assert size_of(amount) == size
    return amount


def request_text(row):
    return (
        f"Purchase request {row['ID']}\n"
        f"Supplier: {row['Supplier']}\n"
        f"Amount: {row['Amount']} EUR\n"
        f"Note: {NOTES[row['Category']]}\n"
    )


def stamp(moment):
    return moment.strftime("%Y-%m-%dT%H:%M:%SZ")


def steps(branch, row):
    spec = BRANCHES[branch]
    done = [
        ("Queue set", "Numbers", {"Queue": row["Queue"]}),
    ]
    if spec["owner"] != NO_OWNER:
        done.append(("Owner set", "Numbers", {"Owner": row["Owner"]}))
    done.append(("File moved", "Finder", {"file": f"{row['ID']}.txt", "from": "Intake", "to": row["Folder"]}))
    if spec["draft"]:
        done.append(("Draft written", "TextEdit", {"draft": f"Drafts/{row['ID']}.txt", "template": spec["draft"]}))
    return done


def events(rng, case, branch, row, start):
    prefix = [
        ("Request received", "Finder", {"file": f"{row['ID']}.txt", "folder": "Intake"}),
        ("Row added", "Numbers", {"Supplier": row["Supplier"], "Amount": row["Amount"]}),
        ("Category set", "Numbers", {"Category": row["Category"]}),
        ("Size set", "Numbers", {"Size": row["Size"]}),
    ]
    moment = start
    lines = []
    for index, (activity, app, attributes) in enumerate(prefix + steps(branch, row), start=1):
        lines.append({
            "case": case,
            "seq": index,
            "at": stamp(moment),
            "activity": activity,
            "app": app,
            "phase": "prefix" if activity in PREFIX else "branch",
            "branch": branch,
            "attributes": attributes,
        })
        moment += timedelta(seconds=rng.randrange(20, 240))
    return lines


def build(seed):
    rng = random.Random(seed)
    suppliers = SUPPLIERS[:]
    rng.shuffle(suppliers)
    plan = [(branch, facts) for branch, all_facts in PAST.items() for facts in all_facts]
    rng.shuffle(plan)
    if len(suppliers) < len(plan) + len(OPEN):
        raise ValueError("every request needs its own supplier")
    rows = []
    log = []
    for index, (branch, (category, size)) in enumerate(plan):
        spec = BRANCHES[branch]
        row = {
            "ID": f"P-{201 + index}",
            "Supplier": suppliers[index],
            "Amount": amount_for(rng, size),
            "Category": category,
            "Size": size,
            "Queue": spec["queue"],
            "Owner": spec["owner"],
            "Folder": spec["folder"],
        }
        rows.append((branch, row))
        start = START + timedelta(days=index // 3, hours=index % 3 * 2, minutes=rng.randrange(0, 50))
        log.extend(events(rng, row["ID"], branch, row, start))
    opened = []
    for offset, (branch, category, size) in enumerate(OPEN):
        row = {
            "ID": f"P-{201 + len(plan) + offset}",
            "Supplier": suppliers[len(plan) + offset],
            "Amount": amount_for(rng, size),
            "Category": category,
            "Size": size,
        }
        opened.append((branch, row))
    return rows, opened, log


def csv_line(values):
    for value in values:
        if any(mark in str(value) for mark in ',"\n'):
            raise ValueError(f"value needs quoting: {value!r}")
    return ",".join(str(value) for value in values) + "\n"


def prepare(out):
    if out.exists() and any(out.iterdir()) and not (out / MARKER).exists():
        sys.exit(f"generate: {out} is not empty and has no {MARKER} marker; refusing to overwrite")
    out.mkdir(parents=True, exist_ok=True)
    for name in FOLDERS:
        shutil.rmtree(out / name, ignore_errors=True)
    for name in [f"{BOOK}.csv", f"{BOOK}.numbers", "events.ndjson", "open.tsv", "manifest.json"]:
        target = out / name
        if target.is_dir():
            shutil.rmtree(target)
        elif target.exists():
            target.unlink()
    (out / MARKER).write_text("Fictional Carry demo data. generate.py may replace this folder's contents.\n")
    for name in FOLDERS:
        (out / name).mkdir()


def table_text(rows, opened):
    table = csv_line(COLUMNS)
    for _, row in reversed(opened):
        table += csv_line([row["ID"], row["Supplier"], row["Amount"], "", "", "", "", ""])
    for _, row in reversed(rows):
        table += csv_line([row[column] for column in COLUMNS])
    return table


def open_text(opened):
    tsv = "id\trow\tbranch\tcategory\tsize\tqueue\towner\tfolder\n"
    for index, (branch, row) in enumerate(opened):
        line = str(len(opened) - index + 1)
        if branch == "conflict":
            spec = BRANCHES["C" if row["Category"] == "Software" else "A"]
            large = BRANCHES["D"]
            queue = f"{spec['queue']}|{large['queue']}"
            owner = f"{spec['owner']}|{large['owner']}"
            folder = f"{spec['folder']}|{large['folder']}"
        else:
            spec = BRANCHES[branch]
            queue, owner, folder = spec["queue"], spec["owner"], spec["folder"]
        tsv += "\t".join([row["ID"], line, branch, row["Category"], row["Size"], queue, owner, folder]) + "\n"
    return tsv


def sample(out, seed):
    rows, opened, _ = build(seed)
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{BOOK}.csv").write_text(table_text(rows, opened))
    (out / "open.tsv").write_text(open_text(opened))
    print(f"generate: sample table and open requests -> {out}")


def write(out, seed):
    rows, opened, log = build(seed)
    prepare(out)
    (out / f"{BOOK}.csv").write_text(table_text(rows, opened))
    for name, body in TEMPLATES.items():
        (out / "Templates" / f"{name}.txt").write_text(body)
    for branch, row in rows:
        (out / row["Folder"] / f"{row['ID']}.txt").write_text(request_text(row))
        draft = BRANCHES[branch]["draft"]
        if draft:
            body = TEMPLATES[draft].format(id=row["ID"], supplier=row["Supplier"], amount=row["Amount"])
            (out / "Drafts" / f"{row['ID']}.txt").write_text(body)
    for _, row in opened:
        (out / "Intake" / f"{row['ID']}.txt").write_text(request_text(row))
    with (out / "events.ndjson").open("w") as handle:
        for line in log:
            handle.write(json.dumps(line, ensure_ascii=False, sort_keys=True) + "\n")
    (out / "open.tsv").write_text(open_text(opened))
    manifest = {
        "seed": seed,
        "book": f"{BOOK}.csv",
        "table": BOOK,
        "columns": COLUMNS,
        "sizes": {"Small": "below 1000 EUR", "Standard": "1000 to 9999 EUR", "Large": "10000 EUR or more"},
        "branches": {
            key: {**spec, "decided_by": sorted({f"{c} + {s}" for c, s in PAST[key]})}
            for key, spec in BRANCHES.items()
        },
        "completed": len(rows),
        "open": [row["ID"] for _, row in opened],
        "events": len(log),
    }
    (out / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n")
    print(f"generate: {len(rows)} completed and {len(opened)} open requests, {len(log)} events -> {out}")


def main():
    parser = argparse.ArgumentParser(description="Generate the fictional Carry demo kit.")
    parser.add_argument("--out", type=Path, default=Path.home() / "CarryWork" / "demo")
    parser.add_argument("--seed", type=int, default=7)
    parser.add_argument("--sample", type=Path, help="write only the table and the open requests, for the offline scenario")
    args = parser.parse_args()
    if args.sample:
        sample(args.sample, args.seed)
    else:
        write(args.out.expanduser(), args.seed)


if __name__ == "__main__":
    main()
