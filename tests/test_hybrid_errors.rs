// Copyright (c) 2026 the Sarita project authors

//! Handler, observer and scheduling failures are typed errors; the context's deferred schedule and cancel.

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, Simulation};
use sarita_sim::hybrid::{HybridError, HybridRunObserver, HybridRunRequest, NoHandler};
use sarita_sim::{SimEvent, SimObservation, VirtualTime};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

#[test]
fn handler_and_observer_failures_are_typed() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid
        .fel_mut()
        .schedule(ms(100), 0, SimEvent::tagged("BAD"));
    let mut failing =
        on_event(|_: &Event, _| Err(DynError::InvalidConfiguration("refused".into())));
    let r = hybrid.run(
        &HybridRunRequest::new(secs(1), ms(100)),
        &mut generator(),
        &mut failing,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::Handler(DynError::InvalidConfiguration(
            "refused".into()
        )))
    );
    assert!(!hybrid.is_running(), "a failed run is dropped");

    struct Refuses;
    impl HybridRunObserver<DynError> for Refuses {
        fn observe(
            &mut self,
            _: &SimObservation,
            _: &Simulation,
        ) -> std::result::Result<bool, DynError> {
            Err(DynError::InvalidConfiguration("no".into()))
        }
    }
    let (mut hybrid, _) = ramp_bridge(false);
    let r = hybrid.run(
        &HybridRunRequest::new(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        Some(&mut Refuses),
    );
    assert_eq!(
        r,
        Err(HybridError::Observer(DynError::InvalidConfiguration(
            "no".into()
        )))
    );

    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.fel_mut().schedule(ms(100), 0, SimEvent::tagged("A"));
    let odd = VirtualTime::from_ticks(1_500);
    let mut handler = on_event(|_: &Event, ctx| {
        ctx.schedule_tag(ms(1), "OK");
        ctx.schedule_tag(odd, "B");
        Ok(())
    });
    let r = hybrid.run(
        &HybridRunRequest::new(secs(1), ms(100)),
        &mut generator(),
        &mut handler,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::NotWholeMicros(ms(100).saturating_add(odd)))
    );
    // Nothing of that handler's schedules was applied, not even the valid one before the bad one.
    assert!(hybrid.fel().is_empty());

    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.fel_mut().schedule(
        VirtualTime::from_ticks(1_000_500),
        0,
        SimEvent::tagged("ODD"),
    );
    let r = hybrid.run::<DynError>(
        &HybridRunRequest::new(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::NotWholeMicros(VirtualTime::from_ticks(
            1_000_500
        )))
    );
    Ok(())
}

#[test]
fn context_schedule_returns_the_id_the_event_gets_and_cancel_removes_it() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.fel_mut().schedule(ms(100), 0, SimEvent::tagged("A"));
    let mut ids = Vec::new();
    let mut handler = on_event(|event: &Event, ctx| {
        if event.payload.tag == "A" {
            let keep = ctx.schedule_tag(ms(100), "KEEP");
            let drop = ctx.schedule_tag(ms(100), "DROP");
            ctx.cancel(drop);
            ids.push(keep);
        }
        Ok(())
    });
    let req = HybridRunRequest::new(ms(150), ms(50));
    hybrid.run(&req, &mut generator(), &mut handler, None)?;
    let pending: Vec<_> = hybrid
        .fel()
        .iter()
        .map(|e| (e.id, e.payload.tag.clone()))
        .collect();
    assert_eq!(pending, [(ids[0], "KEEP".to_string())]);
    Ok(())
}
