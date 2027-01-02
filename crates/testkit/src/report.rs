//! Numbers of `budget_report_` tests (plan, 7.4). They are evidence of one machine and no limit:
//! scripts/measure.sh runs those tests from a release build and keeps the lines.

use std::time::Duration;

/// One line with the middle, the 95th of 100 and the longest of these times.
#[expect(
    clippy::print_stdout,
    reason = "scripts/measure.sh reads it from the test"
)]
pub fn report_times(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |percent: usize| times.get(times.len().saturating_sub(1) * percent / 100);
    let (Some(half), Some(most), Some(longest)) = (at(50), at(95), at(100)) else {
        return;
    };
    println!(
        "measure: {name}: median {half:?}, p95 {most:?}, max {longest:?}, of {}",
        times.len()
    );
}

/// So much work in a build that is optimized. In any other the numbers say nothing, and a little
/// shows that the test still runs.
pub const fn at_full_speed(amount: usize) -> usize {
    if cfg!(debug_assertions) {
        amount / 50
    } else {
        amount
    }
}
