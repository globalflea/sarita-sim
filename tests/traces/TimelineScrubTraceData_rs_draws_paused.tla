---- MODULE TimelineScrubTraceData_rs_draws_paused ----
\* Recorded: the drawing model, scrubbed while paused, resumed, paused again. Expected: accept.
EXTENDS TimelineScrubTrace

TraceLogValue == <<
    [op |-> "init", end |-> 900, events |-> <<100, 200, 230, 300, 360, 400, 490, 500, 600, 620, 700, 750, 800, 880>>, kfs |-> <<0, 355, 705>>],
    [op |-> "pause"],
    [op |-> "call", p |-> "p1", tgt |-> 500],
    [op |-> "restore", p |-> "p1", t |-> 355],
    [op |-> "dispatch", p |-> "p1", t |-> 360],
    [op |-> "dispatch", p |-> "p1", t |-> 400],
    [op |-> "dispatch", p |-> "p1", t |-> 490],
    [op |-> "dispatch", p |-> "p1", t |-> 500],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "call", p |-> "p1", tgt |-> 200],
    [op |-> "restore", p |-> "p1", t |-> 0],
    [op |-> "dispatch", p |-> "p1", t |-> 100],
    [op |-> "dispatch", p |-> "p1", t |-> 200],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "unpause"],
    [op |-> "call", p |-> "p1", tgt |-> 850],
    [op |-> "restore", p |-> "p1", t |-> 705],
    [op |-> "dispatch", p |-> "p1", t |-> 750],
    [op |-> "dispatch", p |-> "p1", t |-> 800],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE],
    [op |-> "pause"],
    [op |-> "call", p |-> "p1", tgt |-> 50],
    [op |-> "restore", p |-> "p1", t |-> 0],
    [op |-> "ret", p |-> "p1", res |-> "ok", m |-> TRUE, f |-> TRUE]
>>
====
