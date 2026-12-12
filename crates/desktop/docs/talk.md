# Talk to Carry

Hold a key, speak, and let go. Carry answers the way it always does: grey ghosts, the marker and `⇥ tab`. Nothing is written until you press Tab.

| Key | Intent | Example |
| --- | --- | --- |
| Hold **right ⌥** anywhere | **Do**: an explicit request about what is selected or drawn | Three Queue cells selected in Numbers: "Set these to Vendor review" |
| Hold **Tab** while a suggestion shows | **Correct** the visible suggestion | "No, Purchasing" |
| Hold **right ⌥** or type in the island | **Operate**: a task for the operator, run on copies in the VM | "Carry, do rename the three scans in Inbox to their invoice numbers" |

## Keys

- **Tab hold vs tap.** Tab held for at least `HOLD_MS` (250 ms) talks. A shorter press accepts, as before. Carry swallows the Tab down and decides on release or when the threshold passes, so a held Tab never reaches the app. Auto-repeat is ignored. The rule lives in `carry_desktop::talk::Press` and is covered by `tests/talk.rs`.
- **Talk key setting.** The default is right ⌥. Set `TalkKey` in the user defaults of `carry-desktop` to `right-option`, `right-command`, `right-control` or `fn`. A listen-only event tap watches the key's device-specific modifier bit, so the left ⌥ never talks.
- **Right ⌥ tap vs hold.** A press shorter than `HOLD_MS` opens or closes the [island](island.md) chat. A longer one talks.
- Talk runs only in the menu-bar shell's live loop (`--shell --live`). It keeps working while Carry is inactive, because it is an explicit request.

## Marker states

For Do, the [island](island.md) shows the waveform while the key is held, then the transcript, then the answer with `⇥ tab to apply`, and the usual ghosts and marker appear in the app. Speech that gives nothing to do shows a [miss](island.md#misses) that says why: silence, a recognizer error, heard but not understood, nothing selected or a missing on-device dictation language. Greetings and help get a [reply](island.md#replies). For Correct, the pill of the [marker](marker.md) shows `● listening` and the grey transcript. The original suggestion stays visible and Tab still accepts it.

## Speech

`carry_desktop::talk::Speech` is the engine seam (`start`, `finish`, `cancel`). The microphone records once; one or two local engines then read that recording.

- **Engine setting.** Set `SpeechEngine` in the user defaults of `carry-desktop` to `auto` (default), `hex` or `apple`. `auto` and `hex` use [Hex](https://github.com/anomalyco/hex) when it is installed and Apple on-device otherwise; `apple` never looks for Hex. Startup prints the engine (`Talk: … · Hex, Apple on-device fallback · en-US · microphone`), and so does the Permissions window (`Speech engine · …`).
- **Hex.** Carry looks for `/Applications/Hex.app/Contents/MacOS/hex`, then `~/Applications/Hex.app/…`, then `hex` on `PATH`. A candidate counts only if `hex --version` answers `hex …`, because pwntools also installs a `hex`. On release Carry runs `hex transcribe --json <recording>` and reads `{"status": "transcript", "text": …}`. This works whether or not the Hex app is running; a cold start can take about 10 s. Hex reads its own model and language settings.
- **Fallback.** If Hex does not start, exits non-zero (4 is `no-speech`), takes longer than `HEX_WAIT` (15 s; it gets SIGINT so its embedded service stops too) or answers no text, Apple on-device transcribes the same recording. The log says which (`Talk: heard by Hex` or `Talk: Hex took too long · Apple on-device answers`), never the transcript. The logic lives in `carry_desktop::speech` and is covered by `tests/speech.rs` with a fake `hex`.
- **Hints.** On key down Carry reads the focus for hints: column names, the values of the focused column (or of every column but the key column when whole rows are selected) and the selected row keys in Numbers; field labels and non-secret values elsewhere. They are trimmed, deduplicated case-insensitively, at most 40 characters, contain a letter and are capped at 100. Apple gets them as `contextualStrings`. Hex's CLI takes no vocabulary per call, and Carry never edits Hex's own Vocabulary setting. Spoken values still snap to existing spellings afterwards (see [the agent README](../../agent/README.md#explicit-requests)).
- **Stays local.** Both engines run on the Mac. The temporary WAV is deleted after use, whichever engine answered.
- **Apple on-device.** `SFSpeechRecognizer` with `requiresOnDeviceRecognition`. The microphone records to a temporary WAV file with `AVAudioRecorder` while the key is held. On release, `SFSpeechURLRecognitionRequest` transcribes it, and the file is deleted. The locale is `en-US`; set `CARRY_SPEECH_LOCALE=de-DE` for German. The grammar understands both.
- **Audio file seam.** `CARRY_SPEECH_FILE=<audio>` skips the microphone and sends that file to the same engines, for the VM and for tests. `carry-desktop --hear <audio>` transcribes one file with the same engines and exits. Generate fictional speech with `say -o speech.aiff "Set these to Vendor review"`.
- **Transcript seam.** `CARRY_SPEECH_TRANSCRIPT=<text file>` skips recognition entirely. Use it only where Speech Recognition can't be granted, and say so in the results.

## Permissions

The Permissions window lists **Microphone** and **Speech Recognition** and reads both without prompting. The binary embeds an `Info.plist` with both usage descriptions (see `build.rs`), so macOS can ask on first use. TCC attributes the request to the responsible process. A shell started over SSH is attributed to `sshd-keygen-wrapper`, and macOS denies Speech Recognition there without a prompt. Run from Terminal or grant the responsible app.

## Intent and the coordinator

On release Carry reads the focus: names only. For Numbers this means the table, its column names, the selected row keys and, when the selection spans one column, that column. For Finder it means the selected file names and their folder relative to `CARRY_FILE_ROOT` (`carry_desktop::talk::files`). A selection outside the root, across folders or of a folder is no focus. For other apps it means the field labels.

"remember: <when> go to <then>" and "never suggest <value>" become rules in [memory](../../agent/README.md#memory) after Tab confirms them in the [island](island.md#remember-and-forget). A correction that Tab verifies can become a rule too. The desktop then calls `Coordinator::request(Request { transcript, focus, session_id, at_ms })`. See [the agent README](../../agent/README.md#explicit-requests) for the model call, the grammar and binding.

Set `CARRY_TALK_MODEL=1` to let the configured model (`CARRY_MODEL`, default `gpt-6-luna`) interpret free speech. Otherwise the offline grammar runs.

## Timing

The log marks `talk · listening`, `talk · released after …`, `talk · transcribed`, `talk · focus` and `talk · release → ghost · N ms`.
