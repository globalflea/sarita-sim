---- MODULE HybridScrubTraceData_rs_fixture_two_callers ----
\* Scrub and capture refused during a run; capture and scrub after it. Expected: accept.
EXTENDS HybridScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 300, kf |-> 100],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 300],
    [op |-> "keyframe", p |-> "p1", t |-> 0, lkf |-> 0],
    [op |-> "call", p |-> "p2", kind |-> "scrub", tgt |-> 100],
    [op |-> "ret", p |-> "p2", res |-> "alreadyRunning", m |-> FALSE, f |-> FALSE],
    [op |-> "keyframe", p |-> "p1", t |-> 100, lkf |-> 1],
    [op |-> "call", p |-> "p2", kind |-> "capture", tgt |-> 0],
    [op |-> "ret", p |-> "p2", res |-> "alreadyRunning", m |-> FALSE, f |-> FALSE],
    [op |-> "keyframe", p |-> "p1", t |-> 200, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 300, lkf |-> 3],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p2", kind |-> "capture", tgt |-> 0],
    [op |-> "keyframe", p |-> "p2", t |-> 300, lkf |-> 3],
    [op |-> "ret", p |-> "p2", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 300],
    [op |-> "restore", p |-> "p1", t |-> 300],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
