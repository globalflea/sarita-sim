---- MODULE HybridBoundaryLoopTraceData_rec_stop_resume ----
\* Recorded by HybridRecordedTraceTests: stop mid-instant at 300 ms and resume, keyframes every 300 ms. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, grid |-> 100000, zeno |-> 10000, events |-> <<300000, 300000>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 300000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 300000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<1, 2>>],
    [op |-> "dispatch", t |-> 300000, sched |-> <<>>, stop |-> TRUE],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> TRUE],
    [op |-> "resume"],
    [op |-> "dispatch", t |-> 300000, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> 3, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 600000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 600000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<4, 5>>],
    [op |-> "sample", k |-> 6, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 900000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 900000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<7, 8>>],
    [op |-> "sample", k |-> 9, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 1000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 1000000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<>>],
    [op |-> "sample", k |-> 10, stop |-> FALSE, done |-> TRUE]
>>
====
