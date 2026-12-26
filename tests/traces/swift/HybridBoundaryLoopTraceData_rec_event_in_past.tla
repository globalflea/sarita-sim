---- MODULE HybridBoundaryLoopTraceData_rec_event_in_past ----
\* Recorded by HybridRecordedTraceTests: run from 1 s with an event pending at 500 ms. Expected: accept.
EXTENDS HybridBoundaryLoopTrace

TraceLogValue == <<
    [op |-> "init", end |-> 1000000, grid |-> 100000, zeno |-> 10000, events |-> <<-500000>>, disc |-> -1],
    [op |-> "fail", err |-> "eventInPast"]
>>
====
