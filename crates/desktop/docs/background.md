# Run in background

Carry runs longer, deterministic work inside the warm `carry-play` Tart VM, so the user's screen is never interrupted. The VM works only on **copies** in a shared folder. The result comes back as an offer, **N changes ready · ⇥ tab**. Nothing touches the originals until Tab.

```sh
carry-desktop --background task.json --dry-run   # run in the VM, print the result, offer nothing
carry-desktop --background task.json             # run, then offer with the marker: Tab applies, Esc discards
carry-desktop --background-apply <job dir>       # apply after a y/N in the terminal (same code as Tab)
carry-desktop --background-discard <job dir>     # delete the job and its output
```

The menu-bar shell has **Run in background…**, which takes a task file. While the job runs, the menu and the shell state read `Background · step 4/12`. When it finishes, the bare marker offers it once, and the menu keeps **N changes ready · ⇥ tab** and **Discard background result** until you act. The island shows the ready result as an answer and the outcome as done. `carry_desktop::shell::Shell::job()` exposes the job status.

## Task

Paths are relative to the task file. The job records each original by its absolute path, so Tab, the menu and `--background-apply` work from any directory. `work` runs in order.

```json
{
  "title": "Route 12 requests and file 8 scans",
  "document": "Requests.numbers",
  "folder": "Scans",
  "work": [
    { "kind": "routine", "routine": "requests.routine.json" },
    { "kind": "changes", "changes": [
      { "app": "Finder", "summary": "File Scan-01.pdf",
        "target": { "kind": "file", "name": "Scan-01.pdf", "from": "Inbox", "to": "Invoices" } }
    ] },
    { "kind": "scenario", "scenario": "p104-two-changes.json" }
  ]
}
```

| Work | Meaning |
| --- | --- |
| `changes` | Typed `Change`s. Cells go to the copy of `document` (Numbers), and file moves go to the copy of `folder`. Text fields are refused. |
| `routine` | A [routine template](live-loop.md#routine-templates), as a path or inline. Every row of the history table whose facts are filled and whose target column is empty becomes an item. The routine is built from the copy and bound with `Matcher::Identity`. Items without a matching example are left alone. `items` limits the rows. |
| `scenario` | A scenario or proposal file. Its offered changes become a `changes` step when the job is created. |

An operator goal can become another `Work` kind later. The guest dispatches on the kind in `carry_desktop::background::run`.

## Job layout

The shared folder defaults to `~/CarryWork` (override with `CARRY_WORK`). The guest sees it as `/Volumes/My Shared Files/carry`.

```text
~/CarryWork/
  bin/carry-desktop-<sha256 prefix>   the host's own build (content-addressed, see below)
  jobs/<id>/
    task.json        Job: id, title, work, and for each original its path, name, identity and hash
    input/           copies taken when the job was created (never changed)
    output/          the copies after the guest's work
    progress.ndjson  {"step":4,"of":12,"note":"Set R-108 · Queue → Purchasing · Verified"} per line
    result.json      Report: each typed change with its check, items left alone, output hashes, error, millis
```

A generator, such as one for long sample workflows, can write a task file and call `--background`. It can also write a complete `jobs/<id>/` with `task.json` and `input/` and run `carry-desktop --background-job` in the guest itself.

## Guest

`carry-desktop --background-job <dir>` runs in the guest's GUI session (`sudo -n launchctl asuser 501 sudo -n -u admin …` over SSH). It copies `input/` into a guest-local temporary folder, because virtiofs refuses `renameatx_np` and Numbers works better on a local file. It opens the document in Numbers and applies every change through the existing Numbers and `filing` adapters and the shared executor. Each change is prechecked, written and read back. The guest saves the copy and copies it to `output/`. Then it writes `result.json`. The first change that doesn't verify stops the job, and an unverified job is never offered.

The guest may write to its copies without Tab, because they are sandbox copies.

## Apply rule

`background::apply(&ready, confirm)` is the code behind Tab, the menu item and `--background-apply`:

1. **Stale check.** Each original must have the same identity (device, inode and birth time, because ext4 reuses an inode right after a delete) and the same SHA-256 content hash as when the copy was taken. A folder hash covers names, kinds and contents and ignores `.DS_Store`. A plain file's hash is `shasum -a 256`. Each output must still match the hash in `result.json`. If anything differs, the answer is `Stale`: the marker turns amber and nothing is written. Confirmation is not asked.
2. **Confirm.** Declining writes nothing.
3. **Document.** The output is copied next to the original as `.<name>.carry-<id>`. The original is checked again, then swapped in atomically with `renameatx_np(RENAME_SWAP)`, which works for files and packages. The old version is deleted.
4. **Folder.** The file moves are replayed on the original folder through `filing::Root` and the executor, with its own precheck, guarded write and read-back.
5. **Read back.** The document's hash must equal the output's. Each move must hold, and the folder's hash must equal the output's. The receipt lists every change. A verified apply deletes the job.

**Esc** and **Discard** delete the job folder. A Numbers document that is open on the host while it is swapped is reloaded by Numbers. Close it first if it has unsaved edits. Those edits are also not on disk, so the hash check can't see them.

## VM controller

`carry_desktop::background::vm::Vm` handles the VM:

- `tart list` tells whether the VM is running.
- `tart ip` finds its address.
- `ssh` runs `test -d '/Volumes/My Shared Files/carry/jobs'` to check the share.
- `guest` runs a command as the GUI user.

`ensure` reuses a warm VM that has the share. Otherwise it takes the shared lock, checks again, stops the VM and starts it detached with `tart run carry-play --no-graphics --dir=carry:<share>`. Then it waits for the share and releases the lock. The guest job itself also runs under the lock, so it never collides with an e2e run.

The lock has the same `mkdir` + `owner` protocol as [`e2e/vmlib.sh`](../../../e2e/vmlib.sh). Its path is `CARRY_VM_LOCK`, else `<main checkout>/target/vm.lock` found through `git rev-parse --git-common-dir`, so every worktree shares one lock. A lock older than 30 minutes is taken over.

**virtiofs caches file contents in the guest.** A binary replaced at the same path kept running the old build. Builds are therefore installed under a content-addressed name, and the two most recent are kept.

## Verify

- [Scenarios](../tests/background.rs) use temp dirs, a TSV stand-in for Numbers and a fake VM runner. They cover the job layout, absolute originals from a relative task path, refused tasks, progress parsing, the guest run on copies, that the first change that fails stops the job without output, result → offer, no offer for a failed job, Tab on unchanged originals with read-back, amber with no write after an edit, a same-bytes replacement or a moved file, declining, Discard, the shell's background line, and that a VM without the share restarts only while the lock is held. A warm VM is reused without the lock, and another holder blocks a restart. Guest commands run as the GUI user with every argument quoted, share paths map to `/Volumes/My Shared Files/carry`, and a build is installed once by content with only the two newest kept.
- Live: run `--background <task> --dry-run` against `carry-play`, then `--background-apply` with `y` on stdin, and read back the original in the guest's Numbers.
