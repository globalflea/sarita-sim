---- MODULE TimelineScrubTraceData_paused_scrub ----
\* The user pauses, then scrubs; the replay runs through the pause. Expected: accept.
EXTENDS TimelineScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 600, events |-> <<100, 300, 500>>, kfs |-> <<0, 200, 400>>],
    [op |-> "pause"],
    [op |-> "call", p |-> "p1", tgt |-> 300],
    [op |-> "restore", p |-> "p1", t |-> 200],
    [op |-> "dispatch", p |-> "p1", t |-> 300],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "unpause"]
>>
====
