# Benchmarks

Reproducible resource comparisons of Browser against Brave and Firefox on the
same Mac (PRD Milestone 5).

```sh
cargo build --release
python3 benchmarks/run.py                      # all browsers, all workloads (~20 min)
python3 benchmarks/run.py --browsers browser   # just ours
python3 benchmarks/run.py --workloads idle,tabs-10 --repeat 3
```

Results are written to `results/<timestamp>.json` (every number plus the raw
page reports) and `results/<timestamp>.md` (a table).

## What a run does

1. Serves `pages/` from a local HTTP server, so nothing depends on the network.
2. Warms each browser once on a throwaway profile (start, wait, quit), so
   first-run work isn't measured. Every measured run starts from a copy of
   that profile. `--no-warm` measures a brand-new profile instead.
3. Starts the browser with the workload's tabs at 1280×800 and waits until every
   page reports its load event.
4. Waits `--settle` seconds (15), then samples every process the browser
   started, once a second for `--sample` seconds (30).
5. Quits the browser and removes the profile. Only processes the run started
   are ever stopped; your own browser windows and profiles are not touched.

## Workloads

| Name | Pages |
|---|---|
| `idle` | one nearly empty page |
| `tabs-10`, `tabs-25`, `tabs-50` | that many copies of a long article: text, eight 1200×600 JPEG photos, a table, 40 comments |
| `graphics` | a full-window canvas animating 1,500 particles plus 24 CSS-animated boxes; reports frames per second |

## Metrics

| Column | Meaning |
|---|---|
| Memory | physical footprint (what Activity Monitor shows), summed over all of the browser's processes, mean over the sample window |
| Peak | highest summed footprint seen |
| CPU % | percent of one core, mean |
| Wakeups/s | CPU wakeups per second, an energy proxy (Intel Macs don't report per-process energy) |
| Load median | navigation start to the load event, as reported by each page |
| FPS | graphics page frame rate between seconds 2 and 12 |

## Caveats

- One machine, one run each by default; use `--repeat` for medians.
- GPU memory that the window server holds for a browser isn't counted for any
  of them.
- Servo keeps canvas pixels in CPU memory, so canvas-heavy pages cost it
  more than other engines (an earlier version of the article page drew its
  pictures on canvases and used about 33 MB more per tab).

`results/20261209-1702.*` is an early run with brand-new profiles and an article
page that drew its pictures on canvases; later runs use warmed profiles and JPEGs.
