# Funk Ghost Trace

PowerShell 5.1 or later. No modules to install. The CLI reads local files and writes its report to stdout. Run from the repository root.

```powershell
$tool = 'tools/funk-trace/funk-trace.ps1'
$trace = Join-Path $env:TEMP 'ngfx-finn-1797193321756'
powershell -NoProfile -ExecutionPolicy Bypass -File $tool -Capture $trace -Map tools/funk-trace/wave1-map.csv -Top 10
powershell -NoProfile -ExecutionPolicy Bypass -File $tool -Log .\before.log -CompareLog .\after.log
powershell -NoProfile -ExecutionPolicy Bypass -File $tool -Capture .\before -CompareCapture .\after
powershell -NoProfile -ExecutionPolicy Bypass -File tools/funk-trace/test.ps1
```

Combine `-Capture`, `-Log` and `-Map` for one run. The matching options for build B are `-CompareCapture`, `-CompareLog` and `-CompareMap`. Use the log from the same process, including startup. Keep build, cache state, GPU, settings, route and capture window with the results. Compare like scenes. Use `-Json` for all rows, including frame PC samples, action indices, log evidence and both sides of each delta. `-Top` limits the text rankings only.

## Reading the numbers

- **Nsight** expects the Wave 1 CSV schema. Supply the directory with `passes.csv`. Optional `events.csv` refines elapsed time to nanoseconds by graphics action name, capture, frame and both time boundaries within rounding tolerance. A blank action index means the rounded pass time was used. `summary.csv` reports frame and AS coverage, `mix.csv` reports API unions and `shaders.csv` supplies whole-frame samples and additional byte matches.
- **Identity** joins by capture, frame, stage and module. Fragment maps to pixel. A nonempty `replacement_byte_match` identifies a replacement. For verified external matches supply a CSV with `capture,frame,stage,module,program,status`, bare 16-digit hex IDs, LARP stage and `translated` or `replacement`. Conflicts stop the run. The CLI trusts those assertions. Use [the supplied map](wave1-map.csv) only with the [Wave 1 exports](WAVE1_HOTSPOT_REPORT.md). Its extra columns document the byte evidence. Without a match, a shader remains an Nsight module, even when its ID resembles a log fingerprint.
- **Range rankings** sum the listed graphics ranges per frame by leading shader, then separately by leading shader and API set. Each mean covers only frames where that key appeared. These are inclusive costs of visible ranges. Batching or a change of leading shader can change the grouping. Sample share and PC counts do not measure shader duration.
- **Card timings** use `LARP_CARD_TIMES=1`. Each mean weights the printed ms/frame by frames in reporting windows showing the key. Unprinted entries in the top 40 passes or top 30 last stages are unknown. Gaps between lists are excluded. Queue time can overlap, a stretch can include subsequent work, and the last-stage table repeats draw time. Never sum these tables.
- **Runtime evidence** attaches `shader replaced` BLAKE3 and vkd3d fingerprints and program-level refusals or skips to stage and program. Log records describe shader selection. A specific pipeline can fall back. The byte match remains the evidence for the captured module.
- **Diff** orders common keys by absolute change in ms per observed frame. Positive means slower. Keys present on just one side have no delta. Export truncation, different batches, load or queue overlap can move the numbers. Verify apparent improvements with repeated runs.
