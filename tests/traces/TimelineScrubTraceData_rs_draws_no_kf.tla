---- MODULE TimelineScrubTraceData_rs_draws_no_kf ----
\* Recorded: the drawing model, a target before every keyframe, then scrubs from later keyframes. Expected: accept.
EXTENDS TimelineScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 900, events |-> <<100, 200, 230, 300, 360, 400, 490, 500, 600, 620, 700, 750, 800, 880>>, kfs |-> <<305, 605>>],
    [op |-> "call", p |-> "p1", tgt |-> 150],
    [op |-> "ret", p |-> "p1", res |-> "noPrecedingKeyframe", m |-> FALSE, f |-> FALSE],
    [op |-> "call", p |-> "p1", tgt |-> 650],
    [op |-> "restore", p |-> "p1", t |-> 605],
    [op |-> "dispatch", p |-> "p1", t |-> 620],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 350],
    [op |-> "restore", p |-> "p1", t |-> 305],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 900],
    [op |-> "restore", p |-> "p1", t |-> 605],
    [op |-> "dispatch", p |-> "p1", t |-> 620],
    [op |-> "dispatch", p |-> "p1", t |-> 700],
    [op |-> "dispatch", p |-> "p1", t |-> 750],
    [op |-> "dispatch", p |-> "p1", t |-> 800],
    [op |-> "dispatch", p |-> "p1", t |-> 880],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 304],
    [op |-> "ret", p |-> "p1", res |-> "noPrecedingKeyframe", m |-> FALSE, f |-> FALSE]
>>
====
