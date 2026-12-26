---- MODULE TimelineScrubTraceData_rs_no_keyframe ----
\* Re-recorded by Sarita Sim test_scrub_trace from the hand-made Swift fixture. Expected: accept.
EXTENDS TimelineScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 600, events |-> <<100, 300, 500>>, kfs |-> <<200, 400>>],
    [op |-> "call", p |-> "p1", tgt |-> 100],
    [op |-> "ret", p |-> "p1", res |-> "noPrecedingKeyframe", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", tgt |-> 300],
    [op |-> "restore", p |-> "p1", t |-> 200],
    [op |-> "dispatch", p |-> "p1", t |-> 300],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
