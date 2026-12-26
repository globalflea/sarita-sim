---- MODULE HybridBoundaryLoopTraceData_rec_bouncing_ball ----
\* Recorded by HybridRecordedTraceTests: bouncing ball, rk4, 6 s at 100 ms. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 6000000, grid |-> 100000, zeno |-> 10000, events |-> <<>>, disc |-> -1],
    [op |-> "sample", k |-> 0, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 6000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 1427844, crossing |-> TRUE, observer |-> FALSE, samples |-> <<1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14>>],
    [op |-> "dispatch", t |-> 1427844, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 6000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 3712395, crossing |-> TRUE, observer |-> FALSE, samples |-> <<15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37>>],
    [op |-> "dispatch", t |-> 3712395, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 6000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 5540037, crossing |-> TRUE, observer |-> FALSE, samples |-> <<38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55>>],
    [op |-> "dispatch", t |-> 5540037, sched |-> <<>>, stop |-> FALSE],
    [op |-> "sample", k |-> -1, stop |-> FALSE, done |-> FALSE],
    [op |-> "plan", next |-> 6000000, keyframe |-> FALSE],
    [op |-> "integrate", stop |-> 6000000, crossing |-> FALSE, observer |-> FALSE, samples |-> <<56, 57, 58, 59>>],
    [op |-> "sample", k |-> 60, stop |-> FALSE, done |-> TRUE]
>>
====
