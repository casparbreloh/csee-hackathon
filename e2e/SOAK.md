# Soak results

## p104 on `carry-play`, 2026-12-12

- **Binary:** `carry-desktop` debug build of `feat/change-contract` at 6f3b959 (PR #35).
- **VM:** Tart macOS 26.6.2 guest, one 2560×1440 display at scale 2. Numbers Creator Studio opens new documents at 125% zoom.
- **Model:** `gpt-6-luna`, called live.
- **Command:** `e2e/soak.sh run p104 25 target/e2e/bins/carry-desktop-6f3b959 tab esc`. It alternated tab and esc in 5 lock slots of 10 runs. Each slot held the lock for about 250 s, so a run takes about 25 s.

| Mode | Runs | Pass | click → ghost p50 / p90 | Tab → result p50 / p90 |
| --- | --- | --- | --- | --- |
| tab | 25 | 25 (100%) | 3.20 / 3.93 s | 0.86 / 1.01 s |
| esc | 25 | 25 (100%) | 3.34 / 4.28 s | n/a |

- **Latency range:**
  - click → ghost: 2.63 to 5.00 s over 50 runs. It includes the model call.
  - Tab → result: 0.59 to 1.11 s over 25 runs.
- **Failures:** none. Zero in 50 bounds the per-run failure rate below about 6% at 95% confidence (rule of three). A rarer flake would need more runs.
- **Stable across all 50 runs:**
  - one click selected C6
  - the Numbers window sat at 650,30 1260×1200
  - Carry placed the ghost "via layout estimate", never from an Accessibility rect
  - each tab run read back D6 = Vendor review, with P-104.txt moved and its content intact
  - each esc run read back an empty D6, with the file still in Intake

I checked these screenshots by eye:
- **Before the soak:** the ghost crop and the result card from the verification runs.
- **Run 49 (tab):** the ghost shows "Vendor review" in D6 with the "Tab accept · Esc dismiss" hint. The result card reads "Both changes verified" and lists Numbers and Finder.
- **Run 50 (esc), after:** D6 is empty and no card shows.

Raw artifacts stay out of git:
- `target/e2e/soak/p104-20261212-024741/` holds `runs.tsv` and `SUMMARY.md`.
- `target/e2e/vm/p104-*-2026121202*` and `p104-*-2026121203*` hold the per-run folders. Passing runs keep only `results.txt`, the logs and the window crops.
