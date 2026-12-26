---- MODULE HybridScrubTraceData_rs_fixture_nominal ----
\* Run, scrub off the keyframe grid, continue. Expected: accept.
EXTENDS HybridScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 300, kf |-> 100],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 300],
    [op |-> "keyframe", p |-> "p1", t |-> 0, lkf |-> 0],
    [op |-> "keyframe", p |-> "p1", t |-> 100, lkf |-> 1],
    [op |-> "keyframe", p |-> "p1", t |-> 200, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 300, lkf |-> 3],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 150],
    [op |-> "restore", p |-> "p1", t |-> 100],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 300],
    [op |-> "keyframe", p |-> "p1", t |-> 200, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 300, lkf |-> 3],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE]
>>
====
