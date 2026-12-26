---- MODULE HybridBoundaryLoopTraceData_rs_fixture_zeno ----
\* A handler rescheduling itself at 0 delay hits zenoLimit. Expected: accept (ends aborted).
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 300, grid |-> 100, zeno |-> 3, events |-> <<100>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 100, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 100, crossing |-> FALSE, observer |-> FALSE, samples |-> <<>>],
    [op |-> "dispatch", t |-> 100, sched |-> <<100>>, stop |-> FALSE],
    [op |-> "dispatch", t |-> 100, sched |-> <<100>>, stop |-> FALSE],
    [op |-> "dispatch", t |-> 100, sched |-> <<100>>, stop |-> FALSE],
    [op |-> "fail", err |-> "zenoLimit"]
>>
====
