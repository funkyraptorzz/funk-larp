#!/usr/bin/env python3
"""DXIL hotspot analyzer for larp-shader translations.

Reads the profile bench's GPU rankings (`gpu-shaders.csv` for pixel / mesh /
vertex programs, `gpu-passes.csv` for compute programs and draw pairs), ranks
the heaviest programs by GPU ms per frame, and measures translator overhead in
any `<hash>.<stage>.dxil` dumps it can find (`LARP_SHADER_SAVE`), disassembled
with `dxc -dumpbin`.

Standard library only; Python 3.9 or newer. See README.md.
"""

import argparse
import csv
import datetime
import glob
import hashlib
import os
import re
import shutil
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

STAGES = ("compute", "pixel", "mesh", "vertex", "amplification", "geometry", "hull", "domain")
HASH_RE = re.compile(r"^[0-9a-f]{16}$")
PROGRAM_RE = re.compile(r"^(?P<stage>[a-z]+) (?P<hash>[0-9a-f]{16})$")
PAIR_RE = re.compile(r"^draws: (?P<a>[a-z]+) (?P<ha>[0-9a-f]{16})(?: \+ (?P<b>[a-z]+) (?P<hb>[0-9a-f]{16}))?$")
DUMP_NAME_RE = re.compile(r"^(?P<hash>[0-9a-f]{16})\.(?P<stage>[a-z]+)\.dxil$")

# ---------------------------------------------------------------------------
# Translator constants (crates/larp-shader/src/emit/shader.rs)
# ---------------------------------------------------------------------------
RAW_BUFFER_LAST = 0x7FFF_FFC0  # `Shader::op`: rawBuffer* / atomics byte offset UMin
TYPED_BUFFER_LAST = 0x07FF_FFFF  # `Shader::op`: bufferLoad / bufferStore element UMin
SAMPLER_HEAP_LAST = 2047  # `heap_handle`: sampler heap index UMin
SLOT_TABLES = 252  # t252, root CBV space: table lists
SLOT_SHIFTS = 253  # t253: view shifts
SLOT_STRIDES = 255  # t255: element strides
SLOT_NAMES = {SLOT_TABLES: "table_lists_t252", SLOT_SHIFTS: "view_shifts_t253", SLOT_STRIDES: "slot_strides_t255"}

# DXIL opcodes used for dataflow.
OP_UMIN = 40
OP_ANNOTATE = 216
OP_FROM_BINDING = 217
OP_FROM_HEAP = 218
OP_READ_LANE_FIRST = 118
OP_FMAD = 46
LOAD_OPS = {139: "rawBufferLoad", 68: "bufferLoad"}

TEXTURE_OPS = {
    "sample", "sampleBias", "sampleLevel", "sampleGrad", "sampleCmp", "sampleCmpLevelZero", "sampleCmpLevel",
    "sampleCmpGrad", "sampleCmpBias", "textureLoad", "textureGather", "textureGatherCmp", "textureGatherRaw",
    "textureStore", "textureStoreSample",
}
BUFFER_OPS = {"rawBufferLoad", "rawBufferStore", "bufferLoad", "bufferStore", "cbufferLoadLegacy", "cbufferLoad"}

# Overhead model: estimated DXIL instructions each translator pattern costs.
# (pattern key, instructions per hit, Rust source it comes from, what to try)
PASSES = [
    ("buffer_clamp", 1, "crates/larp-shader/src/emit/shader.rs `Shader::op` (UMin 0x7fff_ffc0 / 0x07ff_ffff on buffer addresses)",
     "prove offsets in range (constant / bounded by a known size) and skip the UMin"),
    ("heap_clamp", 1, "crates/larp-shader/src/emit/shader.rs `heap_handle` (UMin to VIEW_LIMIT null slot / 2047 samplers)",
     "skip the clamp for indices proven below the heap limit (constant slots, table words already validated by the host)"),
    ("view_shift_loads", 2, "crates/larp-shader/src/emit/lower.rs `view_shift` / `shift_at` (t253 SLOT_SHIFTS)",
     "hoist / dedupe per descriptor across blocks (the cache is per block), or fold shifts into the host view"),
    ("table_list_loads", 2, "crates/larp-shader/src/emit/lower.rs table list word reads (t252 SLOT_TABLES, `in_heap`)",
     "hoist repeated table word reads out of loops / share across blocks"),
    ("slot_stride_loads", 2, "crates/larp-shader/src/emit/lower.rs strides (t255 SLOT_STRIDES)",
     "reuse the stride across blocks; constant-fold for known views"),
    ("legacy_mul_guard", 0, "crates/larp-shader/src/emit/lower.rs `legacy_mul` (D3D9 0*x=0: fcmp oeq 0 per operand + or + select)",
     "a plain mul differs for inf/nan operands, denormals the compare flushes, and -0 results: skip only where the IR proves none can occur"),
    ("zero_select_guard", 0, "crates/larp-shader/src/emit/lower.rs `legacy_mul` with one constant operand (its compare folded)",
     "finite non-zero constant: differs from a plain mul only for -0 and flushed denormals; needs a bit-exact proof"),
    ("bitcast_roundtrip", 2, "crates/larp-shader/src/emit/lower.rs (untyped i32 register file: float->i32->float)",
     "keep a typed shadow of registers so a float written and read as float needs no bitcast pair"),
    ("waterfall_loop", 4, "crates/larp-shader/src/emit/lower.rs `memory_waterfall` (WaveReadLaneFirst loop per distinct slot)",
     "skip the loop when the slot is provably uniform (SGPR source, scalar load)"),
]
PASS_WEIGHT = {p[0]: p[1] for p in PASSES}
PASS_SOURCE = {p[0]: p[2] for p in PASSES}
PASS_IDEA = {p[0]: p[3] for p in PASSES}

# ---------------------------------------------------------------------------
# Profile CSVs
# ---------------------------------------------------------------------------


class CsvFormatError(Exception):
    pass


def _read_rows(path, required):
    with open(path, newline="", encoding="utf-8-sig") as f:
        reader = csv.DictReader(f)
        fields = reader.fieldnames or []
        missing = [c for c in required if c not in fields]
        if missing:
            raise CsvFormatError(f"{path}: missing column(s) {missing}; found {fields}")
        return list(reader)


def load_profile(profile_dir, scenes=None):
    """Return (programs, pairs, scene_list).

    programs: {(stage, hash): {scene: ms}} from gpu-shaders.csv (pixel/mesh/vertex/...)
              plus the `compute <hash>` rows of gpu-passes.csv.
    pairs:    {(stage_a, hash_a, stage_b, hash_b): {scene: ms}} from the `draws:` rows.
    """
    profile_dir = Path(profile_dir)
    shaders_csv = profile_dir / "gpu-shaders.csv"
    passes_csv = profile_dir / "gpu-passes.csv"
    if not shaders_csv.is_file() and not passes_csv.is_file():
        raise FileNotFoundError(f"no gpu-shaders.csv or gpu-passes.csv in {profile_dir}")
    programs = defaultdict(lambda: defaultdict(float))
    pairs = defaultdict(lambda: defaultdict(float))
    seen_scenes = []
    unparsed = 0

    def want(scene):
        if scene not in seen_scenes:
            seen_scenes.append(scene)
        return not scenes or scene in scenes

    if shaders_csv.is_file() and shaders_csv.stat().st_size:
        for row in _read_rows(shaders_csv, ("scene", "ms_per_frame", "program")):
            if not want(row["scene"]):
                continue
            m = PROGRAM_RE.match(row["program"].strip())
            if not m:
                unparsed += 1
                continue
            programs[(m["stage"], m["hash"])][row["scene"]] += float(row["ms_per_frame"])
    if passes_csv.is_file() and passes_csv.stat().st_size:
        for row in _read_rows(passes_csv, ("scene", "ms_per_frame", "what")):
            if not want(row["scene"]):
                continue
            what = row["what"].strip()
            m = PROGRAM_RE.match(what)
            if m and m["stage"] == "compute":
                programs[(m["stage"], m["hash"])][row["scene"]] += float(row["ms_per_frame"])
                continue
            p = PAIR_RE.match(what)
            if p:
                key = (p["a"], p["ha"], p["b"] or "", p["hb"] or "")
                pairs[key][row["scene"]] += float(row["ms_per_frame"])
    used_scenes = [s for s in seen_scenes if not scenes or s in scenes]
    if not programs:
        raise CsvFormatError(f"{profile_dir}: no program rows parsed (unparsed program cells: {unparsed})")
    return programs, pairs, used_scenes


def rank(table, scenes, rank_by="avg"):
    """Rows sorted heaviest first: dicts with key, per_scene, avg, max."""
    out = []
    n = max(len(scenes), 1)
    for key, per in table.items():
        total = sum(per.values())
        out.append({"key": key, "per_scene": dict(per), "avg": total / n, "max": max(per.values()), "sum": total})
    out.sort(key=lambda r: (-r[rank_by], r["key"]))
    return out


def find_latest_profile(roots):
    best = None
    for root in roots:
        for csv_path in glob.glob(os.path.join(root, "*", "gpu-shaders.csv")):
            p = Path(csv_path)
            if p.stat().st_size == 0:
                continue
            stamp = p.stat().st_mtime
            if best is None or (stamp, p.parent.name) > best[0]:
                best = ((stamp, p.parent.name), p.parent)
    return best[1] if best else None


def default_results_roots():
    roots = [os.path.join(os.getcwd(), "profile", "results")]
    home = os.path.expanduser("~")
    roots += glob.glob(os.path.join(home, "Downloads", "activity-bench-kit*", "activity-bench-kit", "profile", "results"))
    roots += glob.glob(os.path.join(home, "Downloads", "activity-bench-kit*", "profile", "results"))
    return [r for r in roots if os.path.isdir(r)]


# ---------------------------------------------------------------------------
# DXIL dumps
# ---------------------------------------------------------------------------


def provenance(path):
    """`translated` when the translator's `.cdxil` input sits beside it (LARP_SHADER_SAVE),
    `replacement` for hand-written shader-replace files, else `unknown`."""
    p = Path(path)
    if p.with_suffix(".cdxil").is_file():
        return "translated"
    if any(part.lower().startswith("shader-replace") for part in p.parts):
        return "replacement"
    return "unknown"


def scan_dxil_dirs(dirs):
    """{hash: [ {path, stage, provenance, sha} ]}, translated first, identical bytes once."""
    found = defaultdict(list)
    for d in dirs:
        for root, _dirs, files in os.walk(d):
            for name in files:
                m = DUMP_NAME_RE.match(name.lower())
                if not m:
                    continue
                path = os.path.join(root, name)
                with open(path, "rb") as f:
                    sha = hashlib.sha256(f.read()).hexdigest()
                if any(e["sha"] == sha for e in found[m["hash"]]):
                    continue
                found[m["hash"]].append({"path": path, "stage": m["stage"], "provenance": provenance(path), "sha": sha})
    order = {"translated": 0, "unknown": 1, "replacement": 2}
    for entries in found.values():
        entries.sort(key=lambda e: (order[e["provenance"]], e["path"]))
    return found


def find_dxc(explicit=None):
    if explicit:
        return explicit if os.path.isfile(explicit) else None
    env = os.environ.get("DXC")
    if env and os.path.isfile(env):
        return env
    kits = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), "Windows Kits", "10", "bin")

    def version_key(path):
        v = Path(path).parent.parent.name
        return tuple(int(x) for x in v.split(".") if x.isdigit())

    candidates = sorted(glob.glob(os.path.join(kits, "10.*", "x64", "dxc.exe")), key=version_key, reverse=True)
    if candidates:
        return candidates[0]
    return shutil.which("dxc")


def run_tool(args, timeout=120):
    try:
        r = subprocess.run(args, capture_output=True, text=True, errors="replace", timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        return None, str(e)
    if r.returncode != 0:
        return None, (r.stderr or r.stdout).strip()[:400]
    return r.stdout, None


# ---------------------------------------------------------------------------
# DXIL disassembly analysis
# ---------------------------------------------------------------------------

DEF_RE = re.compile(r"^\s*(%[\w.]+)\s*=\s*(.*)$")
LABEL_RE = re.compile(r"^(?:; <label>:(\d+)|(\d+):)")
DXOP_RE = re.compile(r"@dx\.op\.([A-Za-z0-9]+)(?:\.[\w]+)?\(i32 (\d+)(.*)\)\s*$")
TARGET_RE = re.compile(r"label %(\d+)")
FARITH_RE = re.compile(r"^(fadd|fsub|fmul|fdiv|frem)\s+((?:(?:fast|nnan|ninf|nsz|arcp|reassoc|contract|afn)\s+)*)")
ZERO_FLOAT_RE = re.compile(r"^-?0(?:\.0+)?(?:e[+-]?0+)?$|^0x0+$")
FCMP_RE = re.compile(r"^fcmp\s+(?:[a-z]+\s+)*?(oeq|ueq)\s+float\s+(\S+),\s*(\S+)$")
OR_RE = re.compile(r"^or i1 (%[\w.]+), (%[\w.]+)$")
SELECT_RE = re.compile(r"^select(?:\s+[a-z]+)*\s+i1 (%[\w.]+), float (\S+), float (\S+)$")
BITCAST_RE = re.compile(r"^bitcast (i32|float) (%[\w.]+) to (i32|float)$")
RESBIND_RE = re.compile(r"ResBind \{ i32 (\d+), i32 (\d+), i32 (\d+), i8 (\d+) \}")


def _split_args(s):
    out, depth, cur = [], 0, []
    for ch in s:
        if ch in "{[(":
            depth += 1
        elif ch in "}])":
            depth -= 1
        if ch == "," and depth == 0:
            out.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
    if cur:
        out.append("".join(cur).strip())
    return out


def _operand(arg):
    """`i32 %5` -> `%5`; `i32 7` -> `7`; struct args are returned whole."""
    arg = arg.strip()
    if arg.startswith("%dx.types.ResBind"):
        return arg
    parts = arg.split()
    return parts[-1] if parts else arg


def analyze_ir(text):
    """Metrics of one `dxc -dumpbin` listing."""
    m = Counter()
    ops = Counter()
    heap_clamp_consts = Counter()
    umin = {}  # var -> constant
    readfirst_of = {}  # readLaneFirst result -> its operand
    heap_index_vars = set()
    sampler_index_vars = set()
    handle_tag = {}  # handle var -> slot name
    zero_cmp, guard_or = set(), {}
    guard_conds, zero_conds = [], []
    bitcast_src = {}  # result -> (from type, to type)
    readfirst_blocks = set()
    loops = []  # (header, latch)
    in_func = False
    cur = -1
    header = {}
    for raw in text.splitlines():
        line = raw.rstrip()
        if not in_func:
            if line.startswith("define "):
                in_func = True
                cur = -1
                m["functions"] += 1
                m["basic_blocks"] += 1
            elif line.startswith("; ") and ("Shader" in line) and "stage" not in header:
                s = line[2:].strip()
                if s.endswith(" Shader") and len(s.split()) <= 3:
                    header["stage"] = s
            elif line.startswith("; WaveSize="):
                header["wave_size"] = line.split("=", 1)[1].strip()
            elif line.startswith("; NumThreads="):
                header["num_threads"] = line.split("=", 1)[1].strip()
            continue
        if line.startswith("}"):
            in_func = False
            continue
        lm = LABEL_RE.match(line.strip()) if (line.startswith(";") or (line and not line[0].isspace())) else None
        if lm:
            cur = int(lm.group(1) or lm.group(2))
            m["basic_blocks"] += 1
            continue
        code = line.split(";", 1)[0].strip()
        if not code:
            continue
        m["instructions"] += 1
        # Control flow.
        if code.startswith("br ") or code.startswith("switch ") or code.startswith("i32 ") and "label %" in code:
            if code.startswith("br i1"):
                m["cond_branches"] += 1
            elif code.startswith("br label"):
                m["uncond_branches"] += 1
            elif code.startswith("switch"):
                m["switches"] += 1
            for t in TARGET_RE.findall(code):
                if int(t) <= cur:
                    m["back_edges"] += 1
                    loops.append((int(t), cur))
            if code.startswith("i32 "):  # switch case line, not an instruction
                m["instructions"] -= 1
            continue
        if code.startswith("]"):
            m["instructions"] -= 1
            continue
        dm = DEF_RE.match(code)
        var, rhs = (dm.group(1), dm.group(2)) if dm else (None, code)
        if rhs.startswith("phi "):
            m["phis"] += 1
        if rhs.startswith("select"):
            m["selects"] += 1
        # Float arithmetic and fast-math flags.
        fa = FARITH_RE.match(rhs)
        if fa:
            m["float_ops"] += 1
            if "fast" in fa.group(2).split():
                m["float_ops_fast"] += 1
            else:
                m["float_ops_precise"] += 1
        fc = FCMP_RE.match(rhs)
        if fc and var:
            m["fcmp_eq"] += 1
            if ZERO_FLOAT_RE.match(fc.group(3)) or ZERO_FLOAT_RE.match(fc.group(2)):
                zero_cmp.add(var)
                m["fcmp_eq_zero"] += 1
        om = OR_RE.match(rhs)
        if om and var and om.group(1) in zero_cmp and om.group(2) in zero_cmp:
            guard_or[var] = (om.group(1), om.group(2))
        sm = SELECT_RE.match(rhs)
        if sm and (ZERO_FLOAT_RE.match(sm.group(2)) or ZERO_FLOAT_RE.match(sm.group(3))):
            if sm.group(1) in guard_or:
                m["legacy_mul_guard"] += 1
                guard_conds.append(sm.group(1))
            elif sm.group(1) in zero_cmp:
                m["zero_select_guard"] += 1
                zero_conds.append(sm.group(1))
        bm = BITCAST_RE.match(rhs)
        if bm:
            m["bitcasts"] += 1
            src = bm.group(2)
            if var:
                bitcast_src[var] = (bm.group(1), bm.group(3))
            prev = bitcast_src.get(src)
            if prev and prev[0] == bm.group(3) and prev[1] == bm.group(1):
                m["bitcast_roundtrip"] += 1
        # dx.op calls.
        xm = DXOP_RE.search(rhs)
        if not xm:
            continue
        name, opcode, rest = xm.group(1), int(xm.group(2)), xm.group(3)
        args = [_operand(a) for a in _split_args(rest.lstrip(", "))] if rest.strip() else []
        ops[name] += 1
        if name.startswith("wave") or name.startswith("quad"):
            m["wave_ops"] += 1
        if name in TEXTURE_OPS:
            m["texture_ops"] += 1
        if name in BUFFER_OPS:
            m["buffer_ops"] += 1
        if name == "binary" and opcode == OP_UMIN and var and len(args) == 2 and re.fullmatch(r"-?\d+", args[1]):
            c = int(args[1]) & 0xFFFFFFFF
            umin[var] = c
            if c in (RAW_BUFFER_LAST, TYPED_BUFFER_LAST):
                m["buffer_clamp"] += 1
        elif opcode == OP_READ_LANE_FIRST and var:
            readfirst_of[var] = args[0] if args else None
            readfirst_blocks.add(cur)
        elif opcode == OP_FROM_HEAP and len(args) >= 3:
            m["heap_handles"] += 1
            idx = readfirst_of.get(args[0], args[0])
            if args[2] == "true":
                m["heap_handles_nonuniform"] += 1
            (sampler_index_vars if args[1] == "true" else heap_index_vars).add(idx)
            if args[1] == "true":
                m["sampler_heap_handles"] += 1
        elif opcode == OP_FROM_BINDING and var:
            rb = RESBIND_RE.search(rest)
            if rb:
                lo, space, cls = int(rb.group(1)), int(rb.group(3)), int(rb.group(4))
                if cls == 0 and space != 0 and lo in SLOT_NAMES:
                    handle_tag[var] = SLOT_NAMES[lo]
        elif opcode == OP_ANNOTATE and var and args and args[0] in handle_tag:
            handle_tag[var] = handle_tag[args[0]]
        elif opcode in LOAD_OPS and args and args[0] in handle_tag:
            m[handle_tag[args[0]]] += 1
        elif name == "tertiary" and opcode == OP_FMAD:
            m["fmad"] += 1
    for v in heap_index_vars:
        if v in umin and umin[v] not in (RAW_BUFFER_LAST, TYPED_BUFFER_LAST):
            m["heap_clamp"] += 1
            heap_clamp_consts[umin[v]] += 1
    for v in sampler_index_vars:
        if v in umin and umin[v] == SAMPLER_HEAP_LAST:
            m["heap_clamp"] += 1
            heap_clamp_consts[umin[v]] += 1
    m["loops"] = len({h for h, _ in loops})
    m["waterfall_loop"] = len({h for h, _ in loops if h in readfirst_blocks})
    m["view_shift_loads"] = m.pop("view_shifts_t253", 0)
    m["table_list_loads"] = m.pop("table_lists_t252", 0)
    m["slot_stride_loads"] = m.pop("slot_strides_t255", 0)
    overhead = {k: m[k] * w for k, w in PASS_WEIGHT.items()}
    # Guards share compares and ors (the translator reuses `x == 0`), so count
    # their distinct instructions rather than a fixed weight per select.
    ors = set(guard_conds)
    cmps = {c for o in ors for c in guard_or[o]}
    overhead["legacy_mul_guard"] = m["legacy_mul_guard"] + len(ors) + len(cmps)
    overhead["zero_select_guard"] = m["zero_select_guard"] + len(set(zero_conds) - cmps)
    total_over = sum(overhead.values())
    n = max(m["instructions"], 1)
    return {
        "metrics": dict(m),
        "ops": dict(ops),
        "header": header,
        "heap_clamp_consts": dict(heap_clamp_consts),
        "overhead_instrs": overhead,
        "overhead_total": total_over,
        "overhead_ratio": min(1.0, total_over / n),
    }


# ---------------------------------------------------------------------------
# Optional decompile (dxil-spirv + spirv-cross)
# ---------------------------------------------------------------------------


def find_optional_tools(dxil_spirv=None, spirv_cross=None):
    base = Path.home() / "Desktop" / "GTA6" / "Claude" / "rt-tiles" / "tools" / "src"
    ds = dxil_spirv or os.environ.get("DXIL_SPIRV") or str(base / "build-dx" / "Release" / "dxil-spirv.exe")
    sc = spirv_cross or os.environ.get("SPIRV_CROSS") or str(base / "build-sc" / "Release" / "spirv-cross.exe")
    return (ds if os.path.isfile(ds) else shutil.which("dxil-spirv")), (sc if os.path.isfile(sc) else shutil.which("spirv-cross"))


def decompile(dxil_spirv, spirv_cross, dxil, out_dir):
    stem = Path(dxil).name[: -len(".dxil")]
    spv = Path(out_dir) / f"{stem}.spv"
    _, err = run_tool([dxil_spirv, dxil, "--output", str(spv)])
    if err is not None:
        _, err2 = run_tool([dxil_spirv, dxil, "--bindless", "--output", str(spv)])
        if err2 is not None:
            return {"status": f"dxil-spirv failed: {err.splitlines()[0] if err else '?'}"}
    res = {"status": "spirv", "spv_bytes": spv.stat().st_size if spv.is_file() else 0}
    if spirv_cross:
        hlsl = Path(out_dir) / f"{stem}.hlsl"
        _, err = run_tool([spirv_cross, str(spv), "--hlsl", "--shader-model", "66", "--output", str(hlsl)])
        if err is None and hlsl.is_file():
            res.update(status="hlsl", hlsl=str(hlsl), hlsl_lines=sum(1 for _ in open(hlsl, encoding="utf-8", errors="replace")))
        else:
            res["status"] = f"spirv ok, spirv-cross failed: {(err or '?').splitlines()[0]}"
    return res


# ---------------------------------------------------------------------------
# Outputs
# ---------------------------------------------------------------------------


def save_only_string(hashes):
    return "LARP_SHADER_SAVE_ONLY=" + ",".join(hashes)


def _ps_quote(s):
    return "'" + str(s).replace("'", "''") + "'"


def kit_from_profile(profile_dir):
    kit = Path(profile_dir).resolve().parent.parent.parent
    return kit if (kit / "profile" / "Run-Profile.ps1").is_file() else None


def game_exe_from_kit(kit):
    cfg = Path(kit) / "config.ps1"
    if cfg.is_file():
        m = re.search(r"^\$GameExe\s*=\s*'([^']+)'", cfg.read_text(encoding="utf-8", errors="replace"), re.M)
        if m:
            return m.group(1)
    return None


def resolve_bin(bin_arg):
    p = Path(bin_arg)
    if p.is_file():
        return p
    for cand in (p / "larp.exe", p / "bin" / "larp.exe"):
        if cand.is_file():
            return cand
    exes = [e for e in p.glob("*.exe") if e.name.lower() not in ("unins000.exe",)]
    return exes[0] if len(exes) == 1 else None


def write_dump_cmd(path, missing, scene, out_dir, kit=None, build="funk142", bin_exe=None, game_exe=None, seconds=60):
    save = Path(out_dir) / "dumps"
    cache = Path(out_dir) / "fresh-cache"
    console = "series-s" if scene.startswith("ss-") else "series-x"
    lines = [
        "@echo off",
        "rem Generated by tools/shader-audit/analyze_hotspots.py. Dumps the translator's DXIL for the hot",
        "rem shaders that have no dump yet. A fresh, private LARP_CACHE_DIR forces them to be translated again",
        "rem (cached translations are never saved); no other cache is read or written.",
        "setlocal",
        f'set "SAVE={save}"',
        f'set "CACHE={cache}"',
        f'set "ONLY={",".join(missing)}"',
    ]
    if not missing:
        lines += ["echo Every top shader already has a translator dump; nothing to capture.", "exit /b 0"]
    else:
        lines += ['if exist "%CACHE%" rmdir /s /q "%CACHE%"', 'if not exist "%SAVE%" mkdir "%SAVE%"']
        if bin_exe:
            game = game_exe or "<path to the title's exe>"
            lines += [
                "set LARP_SHADER_SAVE=%SAVE%",
                "set LARP_SHADER_SAVE_ONLY=%ONLY%",
                "set LARP_CACHE_DIR=%CACHE%",
                f'start "" /D "{bin_exe.parent}" "{bin_exe}" run "{game}" --execute --console {console} -- -skipToIIS',
                f"echo Get into the scene ({scene}), then press a key to start the {seconds} s capture.",
                "pause",
                f"timeout /t {seconds} /nobreak",
                f'taskkill /im "{bin_exe.name}" /t /f',
            ]
        elif kit:
            run = Path(out_dir) / "capture-run"
            ps = (
                f"& {_ps_quote(Path(kit) / 'profile' / 'Run-Profile.ps1')} -Build {_ps_quote(build)} "
                f"-Scenes {_ps_quote(scene)} -NoCards -NoElevate -Warm 20 -Measure {seconds} -Out {_ps_quote(run)} "
                "-GameEnv @('LARP_SHADER_SAVE=%SAVE%','LARP_SHADER_SAVE_ONLY=%ONLY%','LARP_CACHE_DIR=%CACHE%')"
            )
            lines += [f"rem The kit's profile runner: its saves, fair settings and build ({build}-run), one scene.",
                      f'powershell -NoProfile -ExecutionPolicy Bypass -Command "{ps}"']
        else:
            lines += ["echo No kit or --bin given: set LARP_SHADER_SAVE=%SAVE%, LARP_SHADER_SAVE_ONLY=%ONLY% and",
                      "echo LARP_CACHE_DIR=%CACHE% for one run of the game, then re-run the analyzer.", "exit /b 1"]
        lines += ["echo.", 'echo Dumps: "%SAVE%"',
                  'echo Next: python tools\\shader-audit\\analyze_hotspots.py --dxil-dir "%SAVE%"']
    Path(path).write_bytes(("\r\n".join(lines) + "\r\n").encode("utf-8"))


def _fmt(v, nd=3):
    return f"{v:.{nd}f}" if isinstance(v, float) else str(v)


def write_report(path, ctx):
    L = []
    a = L.append
    a("# Shader audit: GPU hotspots vs translator overhead")
    a("")
    a(f"Generated {ctx['when']} from `{ctx['profile_dir']}`.")
    a(f"Scenes: {', '.join(ctx['scenes'])}. Ranked by **{ctx['rank_by']}** ms/frame over those scenes (absent = 0).")
    a(f"dxc: `{ctx['dxc'] or 'not found'}`. dxil-spirv: `{ctx['dxil_spirv'] or 'not found'}`. "
      f"spirv-cross: `{ctx['spirv_cross'] or 'not found'}`.")
    a("")
    a("## Top programs")
    a("")
    a("| # | stage | hash | avg ms | max ms | " + " | ".join(ctx["scenes"]) + " | dump |")
    a("|---|---|---|---|---|" + "---|" * len(ctx["scenes"]) + "---|")
    for i, r in enumerate(ctx["top"], 1):
        stage, h = r["key"]
        dump = ctx["dump_state"].get(h, "missing")
        cells = " | ".join(_fmt(r["per_scene"].get(s, 0.0)) for s in ctx["scenes"])
        a(f"| {i} | {stage} | `{h}` | {r['avg']:.3f} | {r['max']:.3f} | {cells} | {dump} |")
    a("")
    if ctx["top_pairs"]:
        a("## Heaviest draw pairs (mesh/vertex + pixel, combined ms; `gpu-passes.csv`)")
        a("")
        a("| # | first | second | avg ms | max ms |")
        a("|---|---|---|---|---|")
        for i, r in enumerate(ctx["top_pairs"], 1):
            sa, ha, sb, hb = r["key"]
            a(f"| {i} | {sa} `{ha}` | {sb + ' `' + hb + '`' if hb else '-'} | {r['avg']:.3f} | {r['max']:.3f} |")
        a("")
    a("## Dump command")
    a("")
    a("```")
    a(ctx["save_only"])
    a("```")
    a("")
    a(f"Missing translator dumps: {len(ctx['missing'])}. `dump-hotspots.cmd` captures them "
      f"(scene `{ctx['capture_scene']}`, fresh private cache).")
    a("")
    a("## Translator overhead per analyzed DXIL")
    a("")
    a("Overhead instructions are an estimate: pattern hits x instrs/hit below (guards: their distinct instructions). Impact = ms/frame x "
      "overhead ratio, an upper bound that assumes GPU time scales with instruction count. `replacement` rows are "
      "hand-written shader-replace files, not translator output, and are left out of the pass totals.")
    a("")
    a("| hash | stage | source | ms | instrs | blocks | loops | br | tex | buf | heap h (nonuni) | waterfall | "
      "buf clamp | heap clamp | t252 | t253 | t255 | mul guard | bitcast rt | float precise/fast | wave | overhead | impact |")
    a("|" + "---|" * 23)
    for e in ctx["analyzed"]:
        mm = e["result"]["metrics"]
        a(f"| `{e['hash']}` | {e['stage']} | {e['provenance']} | {e['ms']:.3f} | {mm.get('instructions', 0)} | "
          f"{mm.get('basic_blocks', 0)} | {mm.get('loops', 0)} | {mm.get('cond_branches', 0)} | "
          f"{mm.get('texture_ops', 0)} | {mm.get('buffer_ops', 0)} | {mm.get('heap_handles', 0)} "
          f"({mm.get('heap_handles_nonuniform', 0)}) | {mm.get('waterfall_loop', 0)} | {mm.get('buffer_clamp', 0)} | "
          f"{mm.get('heap_clamp', 0)} | {mm.get('table_list_loads', 0)} | {mm.get('view_shift_loads', 0)} | "
          f"{mm.get('slot_stride_loads', 0)} | {mm.get('legacy_mul_guard', 0)}+{mm.get('zero_select_guard', 0)} | "
          f"{mm.get('bitcast_roundtrip', 0)} | {mm.get('float_ops_precise', 0)}/{mm.get('float_ops_fast', 0)} | "
          f"{mm.get('wave_ops', 0)} | {e['result']['overhead_ratio'] * 100:.1f}% | {e['impact']:.4f} |")
    if not ctx["analyzed"]:
        a("| _no DXIL analyzed_ |" + " |" * 22)
    a("")
    for e in ctx["analyzed"]:
        if e.get("error"):
            a(f"- `{e['path']}`: {e['error']}")
        if e.get("decompile"):
            a(f"- `{e['hash']}` decompile: {e['decompile'].get('status')}"
              + (f", `{e['decompile']['hlsl']}` ({e['decompile']['hlsl_lines']} lines)" if e['decompile'].get('hlsl') else ""))
    a("")
    a("## Compiler pass targets")
    a("")
    a("Weighted = sum over hot translated shaders of ms/frame x (pass instructions / shader instructions). "
      "Unweighted = mean share of instructions over all translated DXIL analyzed (useful before the hot shaders "
      "are dumped).")
    a("")
    a("| rank | pattern | weighted ms/frame | unweighted share | hits | instrs/hit | Rust source | idea |")
    a("|---|---|---|---|---|---|---|---|")
    for i, p in enumerate(ctx["pass_rank"], 1):
        a(f"| {i} | {p['name']} | {p['weighted_ms']:.4f} | {p['share'] * 100:.2f}% | {p['hits']} | "
          f"{PASS_WEIGHT[p['name']] or 'exact'} | {PASS_SOURCE[p['name']]} | {PASS_IDEA[p['name']]} |")
    a("")
    a("All targets must stay bit-exact against the console (see AGENTS.md goal `shader-compile-speed` / "
      "`frame-pacing-perf`): remove a guard only where the IR proves it cannot fire. Measure wave32 (NVIDIA) and "
      "wave64 (AMD) before/after with the profile bench.")
    a("")
    if ctx["heap_consts"]:
        a("Heap clamp constants seen: " + ", ".join(f"`{k}` x{v}" for k, v in sorted(ctx["heap_consts"].items()))
          + " (the view heap's null slot, set at run time by `set_view_heap_limit`).")
        a("")
    Path(path).write_text("\n".join(L) + "\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------


def repo_root():
    here = Path(__file__).resolve().parent
    for p in (here, *here.parents):
        if (p / "Cargo.toml").is_file() and (p / "crates").is_dir():
            return p
    return here


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--profile-dir", help="results folder holding gpu-shaders.csv / gpu-passes.csv (default: newest found)")
    ap.add_argument("--results-root", action="append", default=[], help="where to look for the newest results folder")
    ap.add_argument("--scene", action="append", default=[], help="only these scenes (repeatable), e.g. sx-openworld")
    ap.add_argument("--top", type=int, default=15, help="programs to rank (default 15)")
    ap.add_argument("--top-pairs", type=int, default=6, help="draw pairs whose shaders are added to the dump list")
    ap.add_argument("--rank-by", choices=("avg", "max", "sum"), default="avg")
    ap.add_argument("--dxil-dir", action="append", default=[], help="folder searched recursively for <hash>.<stage>.dxil")
    ap.add_argument("--all-dxil", action="store_true", help="analyze every translated dump found, not only hot ones")
    ap.add_argument("--include-replacements", action="store_true", help="also analyze hand-written shader-replace DXIL")
    ap.add_argument("--dxc", help="dxc.exe (default: newest Windows SDK, then PATH)")
    ap.add_argument("--dxil-spirv")
    ap.add_argument("--spirv-cross")
    ap.add_argument("--no-decompile", action="store_true", help="skip dxil-spirv / spirv-cross")
    ap.add_argument("--out-dir", help="report + scratch output (default: <repo>/target/shader-audit)")
    ap.add_argument("--kit", help="bench kit folder (default: derived from --profile-dir)")
    ap.add_argument("--build", default="funk142", help="kit build name for the capture run")
    ap.add_argument("--bin", help="launcher exe or its folder: capture with it directly instead of the kit runner")
    ap.add_argument("--game-exe", help="title exe for --bin captures (default: the kit's config.ps1)")
    ap.add_argument("--capture-seconds", type=int, default=60)
    args = ap.parse_args(argv)

    profile_dir = args.profile_dir or find_latest_profile(args.results_root or default_results_roots())
    if not profile_dir:
        ap.error("no results folder with a non-empty gpu-shaders.csv found; pass --profile-dir")
    profile_dir = Path(profile_dir)
    out_dir = Path(args.out_dir) if args.out_dir else repo_root() / "target" / "shader-audit"
    out_dir.mkdir(parents=True, exist_ok=True)

    programs, pairs, scenes = load_profile(profile_dir, set(args.scene) or None)
    ranked = rank(programs, scenes, args.rank_by)
    top = ranked[: args.top]
    top_pairs = rank(pairs, scenes, args.rank_by)[: args.top_pairs]
    hot = {}  # hash -> (stage, ms)
    for r in ranked:
        hot.setdefault(r["key"][1], (r["key"][0], r[args.rank_by]))
    save_hashes = [r["key"][1] for r in top]
    for r in top_pairs:
        for h in (r["key"][1], r["key"][3]):
            if h and h not in save_hashes:
                save_hashes.append(h)

    print(f"profile: {profile_dir}")
    print(f"scenes:  {', '.join(scenes)}")
    print(f"\nTop {len(top)} programs by {args.rank_by} GPU ms/frame:")
    for i, r in enumerate(top, 1):
        print(f"  {i:2}. {r['key'][0]:8} {r['key'][1]}  avg {r['avg']:.3f}  max {r['max']:.3f}")
    if top_pairs:
        print("\nHeaviest draw pairs (combined):")
        for r in top_pairs:
            sa, ha, sb, hb = r["key"]
            print(f"      {sa} {ha} + {sb} {hb}  avg {r['avg']:.3f}  max {r['max']:.3f}")
    print("\n" + save_only_string(save_hashes))

    # DXIL scan.
    found = scan_dxil_dirs(args.dxil_dir)
    dump_state = {}
    for h in save_hashes:
        entries = found.get(h, [])
        dump_state[h] = entries[0]["provenance"] if entries else "missing"
    missing = [h for h in save_hashes if dump_state[h] != "translated"]

    dxc = find_dxc(args.dxc)
    dxil_spirv, spirv_cross = (None, None) if args.no_decompile else find_optional_tools(args.dxil_spirv, args.spirv_cross)
    targets = []
    for h, entries in sorted(found.items()):
        for e in entries:
            if e["provenance"] == "replacement" and not args.include_replacements:
                continue
            if h in hot or (args.all_dxil and e["provenance"] == "translated"):
                targets.append((h, e))
                break
    analyzed = []
    if targets and not dxc:
        print("\nwarning: dxc.exe not found (install the Windows SDK or pass --dxc); DXIL not analyzed", file=sys.stderr)
    disasm_dir = out_dir / "disasm"
    dec_dir = out_dir / "decompiled"
    for h, e in targets if dxc else []:
        rec = {"hash": h, "stage": e["stage"], "provenance": e["provenance"], "path": e["path"],
               "ms": hot.get(h, (None, 0.0))[1]}
        text, err = run_tool([dxc, "-dumpbin", e["path"]])
        if err is not None:
            rec.update(error=f"dxc -dumpbin failed: {err}", result=analyze_ir(""), impact=0.0)
            analyzed.append(rec)
            continue
        disasm_dir.mkdir(exist_ok=True)
        (disasm_dir / f"{h}.{e['stage']}.{e['provenance']}.ll").write_text(text, encoding="utf-8")
        rec["result"] = analyze_ir(text)
        rec["impact"] = rec["ms"] * rec["result"]["overhead_ratio"]
        if dxil_spirv:
            dec_dir.mkdir(exist_ok=True)
            rec["decompile"] = decompile(dxil_spirv, spirv_cross, e["path"], dec_dir)
        analyzed.append(rec)
    analyzed.sort(key=lambda r: (-r["impact"], -r["result"]["metrics"].get("instructions", 0)))

    # Pass ranking.
    translated = [r for r in analyzed if r["provenance"] != "replacement" and not r.get("error")]
    pass_rank = []
    heap_consts = Counter()
    for r in translated:
        heap_consts.update(r["result"]["heap_clamp_consts"])
    for name in PASS_WEIGHT:
        weighted = share = 0.0
        hits = 0
        for r in translated:
            n = max(r["result"]["metrics"].get("instructions", 0), 1)
            part = r["result"]["overhead_instrs"][name] / n
            weighted += r["ms"] * part
            share += part
            hits += r["result"]["metrics"].get(name, 0)
        pass_rank.append({"name": name, "weighted_ms": weighted,
                          "share": share / len(translated) if translated else 0.0, "hits": hits})
    pass_rank.sort(key=lambda p: (-p["weighted_ms"], -p["share"]))

    # Capture scene: where the missing shaders weigh most.
    scene_weight = Counter()
    for r in ranked:
        if r["key"][1] in missing:
            scene_weight.update(r["per_scene"])
    capture_scene = (scene_weight.most_common(1)[0][0] if scene_weight else (scenes[-1] if scenes else "sx-openworld"))

    kit = Path(args.kit) if args.kit else kit_from_profile(profile_dir)
    bin_exe = resolve_bin(args.bin) if args.bin else None
    if args.bin and not bin_exe:
        print(f"warning: no single launcher exe in {args.bin}; dump-hotspots.cmd uses the kit runner", file=sys.stderr)
    game_exe = args.game_exe or (game_exe_from_kit(kit) if kit else None)
    cmd_path = out_dir / "dump-hotspots.cmd"
    write_dump_cmd(cmd_path, missing, capture_scene, out_dir, kit=kit, build=args.build, bin_exe=bin_exe,
                   game_exe=game_exe, seconds=args.capture_seconds)
    report_path = out_dir / "SHADER_AUDIT.md"
    write_report(report_path, {
        "when": datetime.datetime.now().strftime("%Y-%m-%d %H:%M"), "profile_dir": profile_dir, "scenes": scenes,
        "rank_by": args.rank_by, "dxc": dxc, "dxil_spirv": dxil_spirv, "spirv_cross": spirv_cross, "top": top,
        "top_pairs": top_pairs, "dump_state": dump_state, "save_only": save_only_string(save_hashes),
        "missing": missing, "capture_scene": capture_scene, "analyzed": analyzed, "pass_rank": pass_rank,
        "heap_consts": dict(heap_consts),
    })

    print(f"\nDXIL: {sum(len(v) for v in found.values())} dump(s) found, {len(analyzed)} analyzed, "
          f"{len(missing)} of {len(save_hashes)} hot shaders without a translator dump")
    for r in analyzed:
        mm = r["result"]["metrics"]
        print(f"  {r['hash']} {r['stage']:8} {r['provenance']:11} instrs {mm.get('instructions', 0):6}  "
              f"overhead {r['result']['overhead_ratio'] * 100:5.1f}%  ms {r['ms']:.3f}  impact {r['impact']:.4f}"
              + (f"  ERROR {r['error']}" if r.get("error") else ""))
    if translated:
        print("\nPass targets (weighted ms/frame, unweighted share):")
        for p in pass_rank[:5]:
            print(f"  {p['name']:20} {p['weighted_ms']:.4f}  {p['share'] * 100:5.2f}%  hits {p['hits']}")
    print(f"\nreport: {report_path}\ncapture script: {cmd_path}")
    return 1 if any(r.get("error") for r in analyzed) else 0


if __name__ == "__main__":
    sys.exit(main())
