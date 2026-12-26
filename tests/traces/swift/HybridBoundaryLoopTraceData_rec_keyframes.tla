---- MODULE HybridBoundaryLoopTraceData_rec_keyframes ----
\* Recorded by HybridRecordedTraceTests: superdense chain at 500 ms, keyframes every 200 ms. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, grid |-> 100000, zeno |-> 10000, events |-> <<500000>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 200000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 200000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<1>>],
    [op |-> "sample", k |-> 2, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 400000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 400000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<3>>],
    [op |-> "sample", k |-> 4, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 500000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 500000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<>>],
    [op |-> "dispatch", t |-> 500000, sched |-> <<500000>>, stop |-> FALSE],
    [op |-> "dispatch", t |-> 500000, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> 5, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 600000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 600000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<>>],
    [op |-> "sample", k |-> 6, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 800000, keyframe |-> TRUE],
    [op |-> "integrate", stop |-> 800000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<7>>],
    [op |-> "sample", k |-> 8, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 1000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 1000000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<9>>],
    [op |-> "sample", k |-> 10, stop |-> FALSE, done |-> TRUE]
>>
====
