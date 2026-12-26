---- MODULE HybridBoundaryLoopTraceData_rs_fixture_observer_stop ----
\* An observer stops at an inner sample; resumed. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 500, grid |-> 100, zeno |-> 100, events |-> <<>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 500, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 300, crossing |-> FALSE, observer |-> TRUE, samples |-> <<1, 2, 3>>],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> TRUE],
    [op |-> "resume"],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 500, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 500, crossing |-> FALSE, observer |-> FALSE, samples |-> <<4>>],
    [op |-> "sample", k |-> 5, stop |-> FALSE, done |-> TRUE]
>>
====
