---- MODULE HybridScrubTraceData_rec_scrub_choice_oracle ----
\* Recorded by HybridScrubRecordedTraceTests: ball with a RecordingOracle, 6 s, scrub to 2.25 s, then forward to 6 s. Expected: accept.
EXTENDS HybridScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 6000000, kf |-> 500000],
    [op |-> "call", p |-> "p1", kind |-> "run", tgt |-> 6000000],
    [op |-> "keyframe", p |-> "p1", t |-> 0, lkf |-> 0],
    [op |-> "keyframe", p |-> "p1", t |-> 500000, lkf |-> 1],
    [op |-> "keyframe", p |-> "p1", t |-> 1000000, lkf |-> 2],
    [op |-> "keyframe", p |-> "p1", t |-> 1500000, lkf |-> 3],
    [op |-> "keyframe", p |-> "p1", t |-> 2000000, lkf |-> 4],
    [op |-> "keyframe", p |-> "p1", t |-> 2500000, lkf |-> 5],
    [op |-> "keyframe", p |-> "p1", t |-> 3000000, lkf |-> 6],
    [op |-> "keyframe", p |-> "p1", t |-> 3500000, lkf |-> 7],
    [op |-> "keyframe", p |-> "p1", t |-> 4000000, lkf |-> 8],
    [op |-> "keyframe", p |-> "p1", t |-> 4500000, lkf |-> 9],
    [op |-> "keyframe", p |-> "p1", t |-> 5000000, lkf |-> 10],
    [op |-> "keyframe", p |-> "p1", t |-> 5500000, lkf |-> 11],
    [op |-> "keyframe", p |-> "p1", t |-> 6000000, lkf |-> 12],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 2250000],
    [op |-> "restore", p |-> "p1", t |-> 2000000],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", kind |-> "scrub", tgt |-> 6000000],
    [op |-> "restore", p |-> "p1", t |-> 2000000],
    [op |-> "keyframe", p |-> "p1", t |-> 2500000, lkf |-> 5],
    [op |-> "keyframe", p |-> "p1", t |-> 3000000, lkf |-> 6],
    [op |-> "keyframe", p |-> "p1", t |-> 3500000, lkf |-> 7],
    [op |-> "keyframe", p |-> "p1", t |-> 4000000, lkf |-> 8],
    [op |-> "keyframe", p |-> "p1", t |-> 4500000, lkf |-> 9],
    [op |-> "keyframe", p |-> "p1", t |-> 5000000, lkf |-> 10],
    [op |-> "keyframe", p |-> "p1", t |-> 5500000, lkf |-> 11],
    [op |-> "keyframe", p |-> "p1", t |-> 6000000, lkf |-> 12],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
