---- MODULE HybridScrubTraceData_rs_scrub_before_run ----
\* Recorded by test_hybrid_scrub_trace_callers: ramp; scrub and capture before any run, then run to 1 s and scrub to 350 ms. Expected: accept.
EXTENDS HybridScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, kf |-> 250000],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 100000],
    [op |-> "ret", p |-> "p1", res |-> "noPrecedingKeyframe", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "capture", tgt |-> 0],
    [op |-> "ret", p |-> "p1", res |-> "noRun", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 1000000],
    [op |-> "keyframe", p |-> "p1", t |-> 0, lkf |-> 0],
    [op |-> "keyframe", p |-> "p1", t |-> 250000, lkf |-> 1],
    [op |-> "keyframe", p |-> "p1", t |-> 500000, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 750000, lkf |-> 3],
    [op |-> "keyframe", p |-> "p1", t |-> 1000000, lkf |-> 4],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 350000],
    [op |-> "restore", p |-> "p1", t |-> 250000],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
