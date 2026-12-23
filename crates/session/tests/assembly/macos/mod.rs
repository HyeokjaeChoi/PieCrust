mod cp04;
mod cp05;
mod cp06;
mod cp07;
mod cp08;
mod cp09;
mod cp11;
mod fixture;
mod program;
mod ui;

use std::io::{self, Write};
use std::process::ExitCode;

use fixture::Tried;

type Test = (&'static str, fn() -> Tried);

macro_rules! tests {
    ($($module:ident: $($name:ident)*;)*) => {
        const TESTS: &[Test] = &[$($((stringify!($name), $module::$name),)*)*];
    };
}

tests! {
    cp04:
        cp04_command_reaches_the_ui_socket_or_its_token
        cp04_sandbox_without_the_socket_rule_gets_in_without_the_token
        cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home
        cp04_workspace_or_policy_opens_the_directories_of_piecrust
        cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session
        cp04_session_uses_the_proxy_files_or_processes_of_another;
    cp05:
        cp05_linked_worktree_starts_without_its_repository
        cp05_forged_git_link_opens_another_repository
        cp05_directory_of_all_sessions_is_open_to_one_of_them
        cp05_refused_start_leaves_something_behind;
    cp06:
        cp06_key_is_read_for_a_session_that_is_refused
        cp06_llm_key_is_found_inside_the_sandbox
        cp06_llm_request_that_reaches_another_host_leaves_a_session
        cp06_session_files_are_open_to_other_users;
    cp07:
        cp07_policy_file_that_is_not_understood_starts_a_session
        cp07_host_outside_the_policy_file_is_reached_from_a_session;
    cp08:
        cp08_killed_ui_takes_its_turn_along
        cp08_session_outlives_its_last_ui
        cp08_turn_without_any_ui_never_ends
        cp08_abort_is_lost_when_the_ui_opens_another_session
        cp08_descendant_outlives_a_killed_turn
        cp08_files_of_a_killed_session_stay
        cp08_stopped_session_process_leaves_something_behind
        cp08_dropped_session_leaves_its_files
        cp08_files_of_a_session_outlive_it
        cp08_session_gets_a_port_that_a_survivor_knows
        cp08_survivor_reaches_files_or_the_next_session
        cp08_abort_leaves_the_command_running
        cp08_command_that_outran_the_kill_lives_on_after_an_abort
        cp08_abort_does_nothing_while_pi_claims_to_rest
        cp08_stopped_watcher_holds_an_abort
        cp08_harness_that_ignores_an_abort_runs_on
        cp08_flood_from_the_harness_holds_off_the_deadline;
    cp09:
        cp06_session_runs_on_without_its_way_out
        cp09_code_inside_speaks_as_piecrust
        cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory
        cp09_harness_that_does_not_read_holds_the_session
        cp09_harness_that_is_gone_leaves_the_session_open;
    cp11:
        cp11_ui_that_attaches_during_a_turn_shows_another_state
        cp11_two_uis_start_two_processes_for_one_session
        cp11_ui_that_comes_while_the_session_ends_finds_none
        cp11_files_of_a_killed_process_block_the_next_one
        cp11_start_of_another_session_loses_the_record_of_a_killed_one
        cp11_continued_session_has_forgotten_the_conversation
        cp11_process_of_another_build_is_not_noticed
        cp11_ui_that_does_not_read_holds_the_session
        cp11_ui_that_was_cut_goes_on_with_an_old_state
        cp11_ui_goes_on_after_a_gap_in_the_events
        cp11_flood_from_pi_keeps_a_ui_out
        cp11_connection_without_the_token_is_answered
        cp11_prompts_without_end_stop_the_session
        cp11_prompts_that_come_back_hold_the_link
        cp11_start_that_fails_gives_no_reason
        cp11_list_shows_another_session_than_there_is;
}

pub(crate) fn main() -> ExitCode {
    let own: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = own.iter().map(String::as_str).collect();
    let done = match *arguments {
        ["try" | "watch", ..] => return piecrust_sandbox::inside(),
        // As a UI starts it. nextest asks for the tests with more than this one argument.
        ["serve", ..] | ["--list"] => program::be_the_program(&own),
        [ui::UI_PROCESS, home, workspace] => {
            ui::be_a_ui(home, workspace).map(|()| ExitCode::SUCCESS)
        }
        _ => run(&arguments).map(|()| ExitCode::SUCCESS),
    };
    done.unwrap_or_else(|error| {
        drop(writeln!(io::stderr(), "{error}"));
        ExitCode::FAILURE
    })
}

fn run(arguments: &[&str]) -> Tried {
    // No test here is ignored.
    if arguments.contains(&"--ignored") {
        return Ok(());
    }
    if arguments.contains(&"--list") {
        let list: String = TESTS
            .iter()
            .map(|(name, _)| format!("{name}: test\n"))
            .collect();
        return io::stdout()
            .write_all(list.as_bytes())
            .map_err(fixture::said);
    }
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;
    if let [cp08::SESSION_PROCESS, root] = *arguments {
        return cp08::be_the_session_process(root.as_ref());
    }
    if *arguments == [cp09::FEW_DESCRIPTORS] {
        return cp09::be_without_descriptors();
    }
    if !fixture::can_sandbox()? {
        return Ok(());
    }
    let asked = |name: &str| !arguments.contains(&"--exact") || arguments.contains(&name);
    for (name, test) in TESTS.iter().filter(|(name, _)| asked(name)) {
        test().map_err(|error| format!("{name} failed: {error}"))?;
    }
    Ok(())
}
