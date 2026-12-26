---- MODULE FutureEventListTraceData_rs_sample ----
\* Hand-made: ties, cancel of pending/fired/unknown, peek, snapshot/restore, pop on empty. Expected: accept.
EXTENDS FutureEventListTrace

TraceLogValue == <<
    [op |-> "schedule", t |-> 2000, p |-> 0, id |-> 1, seq |-> 1, count |-> 1],
    [op |-> "schedule", t |-> 1000, p |-> 0, id |-> 2, seq |-> 2, count |-> 2],
    [op |-> "schedule", t |-> 1000, p |-> 0, id |-> 3, seq |-> 3, count |-> 3],
    [op |-> "cancel", id |-> 1, res |-> TRUE, count |-> 2],
    [op |-> "peek", id |-> 2, count |-> 2],
    [op |-> "snapshot", count |-> 2],
    [op |-> "pop", id |-> 2, count |-> 1],
    [op |-> "cancel", id |-> 2, res |-> FALSE, count |-> 1],
    [op |-> "cancel", id |-> 0, res |-> FALSE, count |-> 1],
    [op |-> "schedule", t |-> 3000, p |-> 0, id |-> 4, seq |-> 4, count |-> 2],
    [op |-> "pop", id |-> 3, count |-> 1],
    [op |-> "pop", id |-> 4, count |-> 0],
    [op |-> "pop", id |-> 0, count |-> 0],
    [op |-> "restore", count |-> 2],
    [op |-> "schedule", t |-> 1000, p |-> 1, id |-> 5, seq |-> 4, count |-> 3],
    [op |-> "pop", id |-> 2, count |-> 2],
    [op |-> "peek", id |-> 3, count |-> 2]
>>
====
