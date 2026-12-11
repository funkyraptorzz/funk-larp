import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import analyze_hotspots as a

# Shaped like `dxc -dumpbin` of a larp-shader translation (SM 6.6 heaps).
IR = """\
; Compute Shader
; NumThreads=(64,1,1)
; WaveSize=32
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind { i32 253, i32 253, i32 1, i8 0 }, i32 253, i1 false)  ; CreateHandleFromBinding(bind,index,nonUniformIndex)
  %2 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %1, %dx.types.ResourceProperties { i32 11, i32 0 })  ; AnnotateHandle(res,props)
  %3 = call i32 @dx.op.binary.i32(i32 40, i32 %0, i32 999999)  ; UMin(a,b)
  %4 = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %2, i32 %3, i32 undef, i8 1, i32 4)  ; RawBufferLoad(srv,index,elementOffset,mask,alignment)
  %5 = call i32 @dx.op.binary.i32(i32 40, i32 %0, i32 999999)  ; UMin(a,b)
  %6 = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %5, i1 false, i1 true)  ; CreateHandleFromHeap(index,samplerHeap,nonUniformIndex)
  %7 = call i32 @dx.op.binary.i32(i32 40, i32 %0, i32 2147483584)  ; UMin(a,b)
  %8 = fmul float %a, %b
  %9 = fcmp oeq float %a, 0.000000e+00
  %10 = fcmp oeq float %b, 0.000000e+00
  %11 = or i1 %9, %10
  %12 = select i1 %11, float 0.000000e+00, float %8
  %13 = fmul fast float %a, %8
  %14 = select i1 %11, float 0.000000e+00, float %13
  %15 = fmul float 2.550000e+02, %b
  %16 = select i1 %10, float 0.000000e+00, float %15
  %17 = bitcast float %12 to i32
  %18 = bitcast i32 %17 to float
  br label %19

; <label>:19                                      ; preds = %19, %0
  %20 = phi i32 [ %5, %0 ], [ %21, %19 ]
  %21 = call i32 @dx.op.waveReadLaneFirst.i32(i32 118, i32 %20)  ; WaveReadLaneFirst(value)
  %22 = icmp eq i32 %20, %21
  br i1 %22, label %23, label %19

; <label>:23                                      ; preds = %19
  switch i32 %21, label %24 [
    i32 0, label %24
  ]

; <label>:24                                      ; preds = %23
  ret void
}
"""


class AnalyzeIrTest(unittest.TestCase):
    def setUp(self):
        self.r = a.analyze_ir(IR)
        self.m = self.r["metrics"]

    def test_structure(self):
        self.assertEqual(self.r["header"], {"stage": "Compute Shader", "num_threads": "(64,1,1)", "wave_size": "32"})
        self.assertEqual(self.m["basic_blocks"], 4)
        self.assertEqual(self.m["back_edges"], 1)
        self.assertEqual(self.m["loops"], 1)
        self.assertEqual(self.m["waterfall_loop"], 1)
        self.assertEqual(self.m["switches"], 1)
        # 19 in the entry block (18 defs + br), 4 in the loop, 1 switch, 1 ret; case lines do not count.
        self.assertEqual(self.m["instructions"], 25)

    def test_clamps_and_slot_tables(self):
        self.assertEqual(self.m["buffer_clamp"], 1)
        # Only the UMin feeding createHandleFromHeap is a heap clamp, not the one feeding a load.
        self.assertEqual(self.m["heap_clamp"], 1)
        self.assertEqual(self.r["heap_clamp_consts"], {999999: 1})
        self.assertEqual(self.m["heap_handles_nonuniform"], 1)
        self.assertEqual(self.m["view_shift_loads"], 1)
        self.assertEqual(self.m["table_list_loads"], 0)

    def test_guards_count_shared_instructions_once(self):
        self.assertEqual(self.m["legacy_mul_guard"], 2)
        self.assertEqual(self.m["zero_select_guard"], 1)
        # 2 selects + 1 shared or + 2 shared compares.
        self.assertEqual(self.r["overhead_instrs"]["legacy_mul_guard"], 5)
        # Its compare is already counted under legacy_mul_guard.
        self.assertEqual(self.r["overhead_instrs"]["zero_select_guard"], 1)
        self.assertEqual(self.m["float_ops_fast"], 1)
        self.assertEqual(self.m["float_ops_precise"], 2)
        self.assertEqual(self.m["bitcast_roundtrip"], 1)

    def test_empty_listing(self):
        r = a.analyze_ir("")
        self.assertEqual(r["overhead_ratio"], 0.0)


class ProfileTest(unittest.TestCase):
    def test_reads_both_csvs(self):
        with tempfile.TemporaryDirectory() as d:
            Path(d, "gpu-shaders.csv").write_text(
                '"scene","ms_per_frame","program"\n'
                '"ss-x","0.5","pixel 00000000000000aa"\n'
                '"sx-x","1.5","pixel 00000000000000aa"\n'
                '"sx-x","0.2","mesh 00000000000000bb"\n', encoding="utf-8")
            Path(d, "gpu-passes.csv").write_text(
                '"scene","ms_per_frame","stretches_per_frame","longest_ms","what"\n'
                '"ss-x","3.0","1","1","between lists"\n'
                '"sx-x","0.9","1","1","compute 00000000000000cc"\n'
                '"sx-x","1.6","1","1","draws: mesh 00000000000000dd + pixel 00000000000000aa"\n', encoding="utf-8")
            programs, pairs, scenes = a.load_profile(d)
            self.assertEqual(scenes, ["ss-x", "sx-x"])
            ranked = a.rank(programs, scenes)
            self.assertEqual([r["key"] for r in ranked],
                             [("pixel", "00000000000000aa"), ("compute", "00000000000000cc"), ("mesh", "00000000000000bb")])
            self.assertAlmostEqual(ranked[0]["avg"], 1.0)
            self.assertAlmostEqual(ranked[1]["avg"], 0.45)
            self.assertEqual(list(pairs), [("mesh", "00000000000000dd", "pixel", "00000000000000aa")])
            only, _, _ = a.load_profile(d, {"ss-x"})
            self.assertEqual(list(only), [("pixel", "00000000000000aa")])

    def test_wrong_columns_are_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            Path(d, "gpu-shaders.csv").write_text('"a","b"\n"1","2"\n', encoding="utf-8")
            with self.assertRaises(a.CsvFormatError):
                a.load_profile(d)


class DumpScanTest(unittest.TestCase):
    def test_provenance(self):
        with tempfile.TemporaryDirectory() as d:
            t = Path(d, "dump")
            r = Path(d, "shader-replace")
            t.mkdir()
            r.mkdir()
            Path(t, "00000000000000aa.compute.dxil").write_bytes(b"x")
            Path(t, "00000000000000aa.compute.cdxil").write_bytes(b"c")
            Path(r, "00000000000000aa.compute.dxil").write_bytes(b"y")
            Path(r, "00000000000000bb.pixel.dxil").write_bytes(b"x")  # same bytes, other hash: kept
            found = a.scan_dxil_dirs([d])
            self.assertEqual([e["provenance"] for e in found["00000000000000aa"]], ["translated", "replacement"])
            self.assertEqual(found["00000000000000bb"][0]["stage"], "pixel")

    def test_dump_cmd_kit_mode(self):
        with tempfile.TemporaryDirectory() as d:
            cmd = Path(d, "dump.cmd")
            a.write_dump_cmd(cmd, ["00000000000000aa"], "sx-openworld", d, kit=Path(d, "kit(1)"), seconds=60)
            text = cmd.read_bytes().decode("utf-8")
            self.assertIn('set "ONLY=00000000000000aa"', text)
            self.assertIn("-Scenes 'sx-openworld'", text)
            self.assertIn("LARP_CACHE_DIR=%CACHE%", text)
            self.assertIn("-Measure 60", text)
            self.assertNotIn("\r\r", text)
            self.assertIn("\r\n", text)


if __name__ == "__main__":
    os.chdir(os.path.dirname(os.path.abspath(__file__)))
    unittest.main()
