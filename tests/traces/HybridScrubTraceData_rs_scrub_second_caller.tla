---- MODULE HybridScrubTraceData_rs_scrub_second_caller ----
\* Recorded by test_hybrid_scrub_trace_callers: ramp to 1 s; p2 refused during the run and during a scrub; p2 captures, p1 scrubs to it. Expected: accept.
EXTENDS HybridScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, kf |-> 250000],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 1000000],
    [op |-> "keyframe", p |-> "p1", t |-> 0, lkf |-> 0],
    [op |-> "call", p |-> "p2", kind |-> "scrub", tgt |-> 500000],
    [op |-> "ret", p |-> "p2", res |-> "alreadyRunning", m |-> FALSE, f |-> FALSE],
    [op |-> "keyframe", p |-> "p1", t |-> 250000, lkf |-> 1],
    [op |-> "call", p |-> "p2", kind |-> "capture", tgt |-> 0],
    [op |-> "ret", p |-> "p2", res |-> "alreadyRunning", m |-> FALSE, f |-> FALSE],
    [op |-> "keyframe", p |-> "p1", t |-> 500000, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 750000, lkf |-> 3],
    [op |-> "keyframe", p |-> "p1", t |-> 1000000, lkf |-> 4],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p2", kind |-> "capture", tgt |-> 0],
    [op |-> "keyframe", p |-> "p2", t |-> 1000000, lkf |-> 4],
    [op |-> "ret", p |-> "p2", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 1000000],
    [op |-> "restore", p |-> "p1", t |-> 1000000],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 730000],
    [op |-> "restore", p |-> "p1", t |-> 500000],
    [op |-> "call", p |-> "p2", kind |-> "capture", tgt |-> 0],
    [op |-> "ret", p |-> "p2", res |-> "alreadyRunning", m |-> FALSE, f |-> FALSE],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 1000000],
    [op |-> "keyframe", p |-> "p1", t |-> 750000, lkf |-> 3],
    [op |-> "keyframe", p |-> "p1", t |-> 1000000, lkf |-> 4],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE]
>>
====
