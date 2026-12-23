//! TEMPORARY: how long a start takes.

use crate::fixture::{Machine, Tried, finish};

#[test]
fn budget_time_of_a_start() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    let mut times = Vec::new();
    for _ in 0..40 {
        let begin = std::time::Instant::now();
        let cleared = machine.clear(&policy)?;
        let clear = begin.elapsed();
        finish(machine.begin(cleared, "echo x")?, "")?;
        times.push((begin.elapsed(), clear));
    }
    times.sort_unstable();
    Err(format!(
        "TIMING all and clear alone: {:?} {:?} {:?}",
        times[0], times[20], times[39]
    ))
}
