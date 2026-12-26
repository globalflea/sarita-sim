---- MODULE TimelineScrubTraceData_rs_draws ----
\* Recorded: a queueing model whose handlers draw; scrubs back, forward, onto a keyframe, between events. Expected: accept.
EXTENDS TimelineScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 900, events |-> <<100, 200, 230, 300, 400, 500, 600, 700, 730, 800, 860>>, kfs |-> <<0, 255, 455, 655>>],
    [op |-> "call", p |-> "p1", tgt |-> 700],
    [op |-> "restore", p |-> "p1", t |-> 655],
    [op |-> "dispatch", p |-> "p1", t |-> 700],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 300],
    [op |-> "restore", p |-> "p1", t |-> 255],
    [op |-> "dispatch", p |-> "p1", t |-> 300],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 900],
    [op |-> "restore", p |-> "p1", t |-> 655],
    [op |-> "dispatch", p |-> "p1", t |-> 700],
    [op |-> "dispatch", p |-> "p1", t |-> 730],
    [op |-> "dispatch", p |-> "p1", t |-> 800],
    [op |-> "dispatch", p |-> "p1", t |-> 860],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 120],
    [op |-> "restore", p |-> "p1", t |-> 0],
    [op |-> "dispatch", p |-> "p1", t |-> 100],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 455],
    [op |-> "restore", p |-> "p1", t |-> 455],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 600],
    [op |-> "restore", p |-> "p1", t |-> 455],
    [op |-> "dispatch", p |-> "p1", t |-> 500],
    [op |-> "dispatch", p |-> "p1", t |-> 600],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 270],
    [op |-> "restore", p |-> "p1", t |-> 255],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
