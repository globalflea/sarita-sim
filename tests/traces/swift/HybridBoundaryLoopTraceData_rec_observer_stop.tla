---- MODULE HybridBoundaryLoopTraceData_rec_observer_stop ----
\* Recorded by HybridRecordedTraceTests: threshold observer stops at sample 5 inside a horizon; resumed. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, grid |-> 100000, zeno |-> 10000, events |-> <<>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 1000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 500000, crossing |-> FALSE, observer |-> TRUE, samples |-> <<1, 2, 3, 4, 5>>],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> TRUE],
    [op |-> "resume"],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 1000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 1000000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<6, 7, 8, 9>>],
    [op |-> "sample", k |-> 10, stop |-> FALSE, done |-> TRUE]
>>
====
