mod bring_out;
mod cp04;
mod cp05;
mod cp06;
mod cp07;
mod cp08;
mod cp09;
mod fixture;
mod git;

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
    bring_out:
        cp04_commit_of_the_session_does_not_reach_the_users_branch
        cp04_commits_of_a_turn_are_out_only_at_the_end_or_not_told
        cp04_first_commit_of_a_new_repository_stays_behind
        cp04_commit_on_another_branch_or_on_none_is_lost
        cp04_branch_that_the_user_moved_is_moved_back
        cp04_commit_that_the_user_threw_away_comes_back_with_the_next
        cp04_uncommitted_work_of_the_user_is_lost
        cp04_work_that_the_session_put_aside_is_lost
        cp04_submodule_link_is_brought_out
        cp04_bringing_commits_out_runs_code_on_the_host
        cp04_users_settings_that_name_a_program_run_it_while_commits_come_out
        cp04_garbage_collection_on_the_host_breaks_the_session
        cp04_commits_go_to_a_repository_that_took_the_place_of_the_users
        cp04_commits_are_lost_when_the_session_process_dies
        cp04_commits_of_a_dead_session_hold_up_the_next_or_are_not_told
        cp04_commits_of_a_dead_session_are_not_told_when_the_next_does_not_start
        cp04_session_whose_files_go_late_is_taken_for_one_with_commits
        cp04_commit_that_the_user_threw_away_comes_back_after_a_crash;
    cp04:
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
    git:
        cp04_bare_repository_that_a_session_leaves_runs_code_on_the_host
        cp04_ordinary_git_work_inside_is_refused
        cp04_ordinary_git_work_in_a_linked_worktree_is_refused
        cp04_session_in_a_linked_worktree_moves_the_main_checkout
        cp04_git_in_front_of_path_takes_another_repository_for_the_workspaces
        cp04_workspace_with_quotes_in_its_name_runs_a_command
        cp04_session_without_git_shows_another_repository_or_is_not_explained
        cp04_repository_of_another_kind_loses_its_history_inside
        cp05_repository_that_is_swapped_during_the_start_is_opened
        cp06_token_in_the_settings_of_the_users_repository_is_found_inside;
}

pub(crate) fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let ["try" | "watch", ..] = *arguments {
        return piecrust_sandbox::inside();
    }
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            drop(writeln!(io::stderr(), "{error}"));
            ExitCode::FAILURE
        }
    }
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
    if let [git::DOOMED, root, script] = *arguments {
        return git::be_doomed(root.as_ref(), script);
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
