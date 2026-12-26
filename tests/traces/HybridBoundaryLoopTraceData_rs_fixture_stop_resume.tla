---- MODULE HybridBoundaryLoopTraceData_rs_fixture_stop_resume ----
\* A handler stops with a discrete update still due; resumed. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 400, grid |-> 100, zeno |-> 100, events |-> <<200>>, disc |-> 0],
    [op |-> "discrete", disc |-> 200, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 200, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 200, crossing |-> FALSE, observer |-> FALSE, samples |-> <<1>>],
    [op |-> "dispatch", t |-> 200, sched |-> <<>>, stop |-> TRUE],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> TRUE],
    [op |-> "resume"],
    [op |-> "discrete", disc |-> 400, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> 2, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 400, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 400, crossing |-> FALSE, observer |-> FALSE, samples |-> <<3>>],
    [op |-> "discrete", disc |-> 600, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> 4, stop |-> FALSE, done |-> TRUE]
>>
====
