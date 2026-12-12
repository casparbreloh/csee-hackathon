# Generic app profiles

- `AppProfiles::from_json` validates a version 1 profile file before use. `AppProfiles::extract` takes a caller-supplied `ScopedSnapshot`; it does not capture Accessibility data, add apps to capture, or read files by itself. See the [API](../src/app_profiles/mod.rs) and [Reminders profile](../profiles/reminders.v1.json).
- A profile file lists signals with unique `name`s. Each specifies an exact `bundle_id` and `window_title`, a nonempty `path` of direct-child selectors (`role` and optional exact `label`), and an `extract` rule. The first selector matches among the snapshot's root nodes.
- Extraction reads the terminal node's string `value`, strips the exact `prefix` and `suffix` if configured, then returns `text` as-is, parses an `integer` as signed 64-bit, or parses a `boolean` as `true`/`false`. Unsupported versions, fields and types are errors at load time.
- A different or missing bundle ID emits nothing. For the configured bundle, a different or missing window title, incomplete snapshot, zero or multiple matches at any path step, missing/blank value, wrong delimiter, or parse failure emits unknown. Only mark a scoped snapshot `complete` if omitted nodes cannot hide another match.
- The [targeted Mail, Numbers and Finder readers](request-profiles.md#why-capture-uses-targeted-accessibility-reads) remain unchanged. The Reminders tree is fictional, not evidence that live Reminders exposes those selectors.

## Workflow handoff

- `NamedSignal` JSON contains `name`, `value` (string, integer, boolean, or `null` for unknown), `source_app` (`AppIdentity`), `observation_id`, and `observed_at_ms`. Provenance is copied from the input, without generating an ID or timestamp. Several distinct signal names can reference the same observation. `null` is unknown, not an empty selection or a match.
- [Saved Reminders snapshots](../tests/fixtures/profiles/reminders-snapshots.ndjson) produce the [shared signal stream](../tests/fixtures/profiles/reminders-signals.ndjson): one known and two unknown request references, with a known readiness flag on each observation.
- Verify the profile, wire contract and fail-closed cases with `cargo test --locked -p carry-observation --test app_profile_scenarios`.
