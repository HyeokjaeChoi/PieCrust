mod agents;
mod apart;
mod approvals;
mod attach;
mod branch;
mod bring_out;
mod changes;
mod cp04;
mod cp05;
mod cp06;
mod cp07;
mod cp08;
mod cp09;
mod cp11;
mod cp15;
mod cp16;
mod cp24;
mod cp25;
mod cp26;
mod cp27;
mod cp30;
mod cp31;
mod cp32;
mod cp35;
mod doctor;
mod explore;
mod files;
mod fixture;
mod git;
mod git_panel;
mod guidance;
mod hooks;
mod host_command;
mod jobs;
mod kept;
mod mcp;
mod mcp_remote;
mod memory;
mod parts;
mod plugins;
mod program;
mod pull;
mod push;
mod question;
mod review;
mod served;
mod shell;
mod skills;
mod terminal;
mod ui;
mod undo;
mod unread;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use fixture::Tried;
use piecrust_boundary::steps;
use piecrust_testkit::CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

type Test = (&'static str, fn() -> Tried);

macro_rules! tests {
    ($($module:ident: $($(#[$here:meta])? $name:ident)*;)*) => {
        const TESTS: &[Test] = &[$($($(#[$here])? (stringify!($name), $module::$name),)*)*];
    };
}

tests! {
    apart:
        cp04_folder_of_its_own_runs_what_the_repository_names
        cp04_session_in_a_folder_of_its_own_changes_the_users_or_another_branch
        cp07_what_the_policy_denies_is_open_in_a_folder_of_its_own
        cp07_what_the_policy_denies_later_is_open_in_a_folder_that_is_there
        cp21_folder_of_its_own_goes_with_more_than_the_user_was_told
        cp21_folder_of_its_own_is_left_half_made_or_goes_with_work_in_it
        cp21_git_that_outlives_a_killed_start_leaves_a_folder_behind
        cp21_removal_of_a_folder_that_is_killed_leaves_half_of_it
        cp21_two_deletions_at_once_take_a_folder_along_unsaid
        cp21_commit_on_no_branch_goes_with_the_folder
        cp21_file_that_the_sandbox_closes_goes_uncounted
        cp21_folder_that_git_is_to_keep_goes
        cp21_work_in_a_submodule_goes_with_the_folder_unsaid
        cp21_one_repository_in_the_folder_goes_for_another
        cp21_change_that_git_has_put_aside_goes_with_the_folder_unsaid
        cp21_folder_with_a_name_in_parts_never_goes
        cp21_what_became_of_a_folder_is_not_said_when_the_answer_is_another
        cp21_staged_change_goes_with_the_folder_uncounted
        cp21_folder_whose_repository_is_gone_stays_unsaid
        cp21_folder_that_cannot_be_opened_counts_as_empty
        cp05_folder_of_its_own_is_made_of_what_is_no_whole_repository
        cp12_yes_to_a_skill_counts_for_another_content_in_a_folder_of_its_own;
    branch:
        cp21_model_hears_what_was_cut_off
        cp21_branch_changes_the_earlier_session
        cp21_branch_is_made_twice_or_half
        cp21_list_that_is_read_meanwhile_keeps_a_branch_or_an_import_from_its_session;
    parts:
        cp34_proposal_starts_something_without_the_user
        cp34_part_gets_another_text_than_the_shown_one
        cp34_five_parts_or_one_are_started
        cp34_part_starts_parts
        cp34_parts_begin_at_different_commits
        cp34_two_presses_make_two_teams
        cp34_killed_lead_makes_a_part_twice_or_never
        cp34_task_is_sent_twice
        cp34_part_ends_before_its_task_is_sent
        cp34_part_runs_with_another_model_than_the_shown_one
        cp34_part_has_an_approved_host_of_the_lead
        cp34_part_changes_the_folder_or_branch_of_another
        cp34_uncommitted_files_are_unsaid
        cp34_team_starts_in_plan_mode
        cp34_part_that_fails_takes_another_along
        cp34_end_of_all_ends_another_session;
    undo:
        cp04_recording_of_files_runs_a_program
        cp04_undo_brings_back_a_repository_that_runs_a_program
        cp21_file_with_an_odd_name_is_lost_or_not_put_back
        cp21_half_an_undo_is_told_as_a_whole_one
        cp21_undo_killed_before_a_file_loses_one_or_its_way_back
        cp21_undo_killed_half_way_loses_a_file_or_its_way_back
        cp21_undo_killed_after_the_files_loses_one_or_its_way_back
        cp21_terminal_writes_while_files_are_put_back
        cp21_undo_beside_another_session_changes_its_files
        cp21_undo_overwrites_what_changed_since_it_was_shown
        cp21_undo_leaves_out_what_an_agent_of_the_user_changed
        cp21_undo_takes_a_change_of_the_user_along
        budget_tree_of_unchanged_files_is_written_again_before_a_prompt
        cp21_tree_that_a_power_failure_took_is_used_again
        cp21_change_that_size_and_time_do_not_tell_is_not_taken
        #[cfg(target_os = "macos")] cp21_undo_without_room_begins_all_the_same
        cp21_slow_recording_holds_up_the_run_or_is_not_said
        cp08_refused_prompt_holds_up_what_its_ui_says_next
        cp21_refused_prompt_ends_the_recording_of_a_later_run
        cp21_change_after_a_refused_prompt_counts_as_the_agents
        cp08_prompt_that_waits_for_the_files_holds_up_the_end
        cp21_large_folder_is_recorded_or_not_said
        cp21_file_that_was_closed_comes_back_older_than_it_was
        cp21_way_back_goes_early_or_unsaid;
    attach:
        cp04_attached_file_can_be_changed_or_does_not_reach_the_model
        cp12_images_pile_up_until_the_model_takes_no_request
        cp12_images_that_the_model_never_got_fill_its_budget
        cp07_attached_link_is_followed_out_of_a_workspace_with_an_odd_name;
    doctor:
        cp06_doctor_says_more_of_the_key_than_whether_it_is_there
        cp12_doctor_finds_nothing_where_a_session_cannot_start;
    approvals:
        cp01_push_is_asked_about_unseen_or_lost_with_the_ui_or_sent_twice
        cp01_yes_to_one_session_sends_the_push_of_another
        cp03_refusal_of_a_workflow_by_github_is_called_done_or_loses_its_reason
        cp03_killed_session_process_hides_a_push_or_repeats_it
        cp11_answer_goes_over_a_link_that_did_not_bring_the_question
        cp11_question_or_its_answer_reaches_only_some_uis;
    bring_out:
        cp04_commit_of_the_session_does_not_reach_the_users_branch
        cp04_commits_of_a_turn_are_out_only_at_the_end_or_not_told
        cp04_first_commit_of_a_new_repository_stays_behind
        cp04_commit_on_another_branch_or_on_none_is_lost
        cp04_branch_that_the_user_moved_is_moved_back
        cp04_commit_that_the_user_threw_away_comes_back_with_the_next
        cp04_commit_that_the_user_threw_away_comes_back_when_the_session_goes_back_or_dies
        cp04_uncommitted_work_of_the_user_is_lost
        cp04_work_that_the_session_put_aside_is_lost
        cp04_commit_takes_over_a_file_that_the_sandbox_closes
        cp04_stash_or_dead_session_takes_over_a_file_that_the_sandbox_closes
        cp04_file_in_place_of_a_folder_takes_a_closed_file_away
        cp04_tree_with_a_name_that_git_refuses_is_brought_out
        cp04_commit_of_the_user_at_the_same_moment_is_taken_back
        cp04_git_that_is_stopped_leaves_its_helpers_at_work
        cp04_git_too_old_for_bringing_commits_out_is_used
        cp04_name_of_a_branch_speaks_for_piecrust
        cp04_submodule_link_is_brought_out
        cp04_submodule_link_that_was_there_keeps_commits_back_or_git_makes_one
        cp04_bringing_commits_out_runs_code_on_the_host
        cp04_bringing_commits_out_follows_a_git_directory_that_leads_elsewhere
        cp04_bringing_commits_out_hangs_on_what_the_session_left
        cp04_bringing_commits_out_takes_what_git_cannot_read
        cp04_users_settings_that_name_a_program_run_it_while_commits_come_out
        cp04_garbage_collection_on_the_host_breaks_the_session
        cp04_commits_go_to_a_repository_that_took_the_place_of_the_users
        cp04_commits_are_lost_when_the_session_process_dies
        cp04_commits_are_lost_when_the_session_process_dies_on_the_way_in
        cp04_commits_of_a_dead_session_hold_up_the_next_or_are_not_told
        cp04_commits_of_a_dead_session_are_not_told_when_the_next_does_not_start
        cp04_session_whose_files_go_late_is_taken_for_one_with_commits
        cp04_commit_that_the_user_threw_away_comes_back_after_a_crash;
    changes:
        cp04_diff_runs_a_program_of_a_setting
        cp04_diff_shows_what_the_sandbox_closes
        cp09_diff_without_an_end_holds_up_the_session
        cp12_change_of_the_workspace_is_missing_in_the_diff
        cp12_change_that_keeps_size_and_times_is_missing_in_the_diff
        cp12_new_file_that_the_session_hides_from_the_diff_is_not_told_of
        cp12_diff_goes_to_another_ui_or_never_comes
        cp12_repository_without_a_commit_has_no_diff
        cp12_session_without_git_does_not_say_why_there_is_no_diff;
    review:
        cp04_diff_discard_through_a_session_changes_something_else
        cp04_diff_discard_changes_a_file_that_no_diff_names
        cp04_diff_discard_of_a_hunk_changes_lines_of_another_file
        cp04_diff_discard_of_a_new_file_takes_its_look_alike;
    cp15:
        cp15_environment_differs_from_the_session_or_names_a_secret;
    files:
        cp04_files_of_the_user_are_shown_through_a_link_of_the_agent
        cp12_tree_or_search_misses_a_file_or_marks_the_wrong_one
        cp12_workspace_without_git_has_no_files_to_find
        cp09_pipe_in_place_of_a_file_holds_up_the_list_of_files;
    agents:
        cp04_agent_of_the_user_gets_more_than_its_file_says_or_one_of_the_folder_is_used
        cp08_agent_that_changes_files_outlives_a_stop_or_its_session
        cp16_cost_of_an_agent_or_of_advice_is_left_out
        cp19_agent_changes_a_file_while_the_session_only_plans_in_a_child
        cp29_hook_of_the_user_does_not_hold_in_an_agent
        cp30_advice_is_asked_unbidden_or_gets_the_conversation;
    explore:
        cp08_explorer_outlives_a_stop_of_the_user_or_of_its_run
        cp08_explorer_outlives_its_session
        cp16_cost_of_explorers_is_left_out
        cp19_explorer_gets_a_tool_that_changes_a_file_or_asks;
    guidance:
        cp04_instructions_take_a_file_from_outside_the_workspace_or_a_closed_one
        cp12_instructions_shown_are_not_those_that_the_model_got
        cp19_agent_changes_a_file_while_the_session_only_plans;
    skills:
        cp12_skill_of_the_workspace_works_without_a_yes_or_after_it_changed
        cp04_skill_is_written_from_inside_or_takes_a_closed_file_along
        cp05_skill_of_the_workspace_over_a_limit_is_given_in_part_or_without_a_word
        cp10_name_of_a_skill_speaks_for_piecrust
        cp12_yes_to_one_skill_counts_for_another
        cp12_yes_counts_for_a_file_that_the_user_was_not_shown
        cp04_skill_that_the_agent_wrote_counts_as_the_users_own
        #[cfg(target_os = "macos")] cp05_confirmed_skill_that_cannot_be_copied_stops_every_start;
    hooks:
        cp29_hook_of_the_repository_runs
        cp29_hook_runs_outside_the_sandbox
        cp29_hook_answers_an_approval
        cp29_agent_writes_a_hook_for_later
        cp29_turned_off_hook_runs_again
        cp29_field_of_a_hook_is_lost_on_its_way
        cp29_panel_shows_another_state_than_the_hooks_have
        cp12_words_of_a_hook_look_like_words_of_the_user
        cp31_written_prompt_goes_past_the_hooks_as_a_run_of_a_goal
        cp08_hook_outlives_a_stopped_run
        cp12_line_that_stops_hooks_is_swallowed_when_the_user_types_it;
    plugins:
        cp29_plugin_is_run_while_it_is_installed
        cp29_hook_of_a_plugin_does_not_hold_in_an_agent
        cp29_yes_to_one_content_turns_on_another
        cp29_changed_plugin_is_loaded_without_a_yes
        cp29_plugin_reads_through_a_link_or_out_of_its_folder
        cp29_agent_changes_a_plugin
        cp29_plugin_takes_the_place_of_what_the_user_has
        cp29_plugin_is_used_although_the_record_is_damaged
        cp18_server_of_a_plugin_runs_outside_the_sandbox;
    cp16:
        cp16_chosen_model_or_effort_is_not_used_or_forgotten
        cp16_model_that_code_inside_asks_is_not_shown
        cp16_model_that_was_chosen_before_the_first_prompt_is_forgotten;
    cp24:
        cp24_page_of_a_server_inside_is_not_shown_or_its_browser_stays
        cp24_page_of_a_server_inside_does_not_come_into_the_panel
        cp24_browser_outlives_a_killed_session_process;
    cp25:
        cp25_server_in_a_session_is_not_found_or_outlives_it
        cp25_server_of_a_job_is_not_found
        cp25_port_of_the_policy_is_closed_by_its_name_or_opens_another
        #[cfg(target_os = "linux")] cp25_server_at_another_address_or_in_another_language_is_not_found
        #[cfg(target_os = "macos")] cp25_file_for_node_stops_pi_or_a_program;
    cp26:
        cp26_pi_sends_a_request_that_may_pass_the_limit
        cp26_code_inside_goes_around_the_limit_or_the_count
        cp26_fast_mode_or_another_model_runs_without_the_choice_of_the_user
        cp26_refusal_does_not_say_where_to_choose_another_model
        cp26_damaged_record_leaves_no_way_on
        cp26_branched_session_runs_without_the_limit_of_the_user
        cp26_answers_that_the_user_stops_cost_nothing_or_all
        cp26_request_that_waits_for_code_inside_fails_without_a_reason;
    cp27:
        cp27_code_inside_turns_the_search_on
        cp27_search_is_missing_in_the_list_of_the_user
        cp27_next_session_searches_by_itself
        cp27_search_stays_on_while_pi_does_not_read
        cp27_key_that_comes_late_turns_the_search_on_again
        cp27_switch_names_another_company_than_the_one_that_gets_the_words
        cp27_search_goes_on_over_a_company_that_the_user_did_not_read;
    cp30:
        cp30_conversation_reaches_a_maker_before_the_user_chooses_it_or_not_after
        cp30_session_opens_the_maker_that_pi_names
        cp30_conversation_goes_to_the_maker_before_the_choice_while_pi_has_not_taken_it
        cp30_conversation_goes_on_with_the_maker_before_while_the_key_is_read
        cp30_refused_request_shows_a_raw_error_or_is_sent_again
        cp30_refused_request_of_another_kind_shows_a_raw_error_or_is_sent_again
        cp30_refusal_stands_above_its_prompt_or_is_held_back_from_inside
        cp30_turn_that_runs_stops_when_the_user_changes_the_maker
        cp30_choice_that_is_not_written_down_changes_the_model
        cp30_choice_without_a_key_changes_the_model_or_says_nothing
        cp30_branch_goes_on_with_another_model_than_the_chosen_one
        cp30_conversation_goes_to_the_first_maker_when_its_model_is_gone
        cp30_conversation_without_its_key_does_not_open_or_sends_unasked
        cp30_change_of_maker_is_not_said
        cp30_conversation_with_a_chat_maker_breaks_off_or_is_not_counted
        cp30_conversation_with_a_responses_maker_breaks_off_or_is_stored_there
        cp30_conversation_with_google_breaks_off_or_is_stored_there
        cp30_conversation_over_a_router_goes_to_another_company
        cp30_session_without_its_first_key_does_not_open_or_sends_unasked;
    cp31:
        cp31_goal_runs_past_its_number_or_shows_our_words_as_the_users
        cp31_word_of_the_agent_does_not_end_the_goal_or_passes_for_a_fact
        cp31_goal_goes_on_after_a_stop
        cp31_goal_goes_on_without_a_ui_or_in_the_next_process
        cp31_side_question_near_the_limit_ends_the_goal
        cp31_stop_between_two_runs_is_lost
        cp31_continuation_run_refills_unasked_mcp_calls
        cp31_files_of_a_later_run_stay_or_count_as_the_users
        cp31_end_while_the_next_run_waits_for_the_files_never_comes;
    cp32:
        cp32_side_question_enters_the_conversation_or_disturbs_the_run
        cp32_tool_call_of_a_side_question_is_carried_out
        cp32_side_question_passes_the_limit_of_the_costs
        cp32_stop_of_a_run_or_of_a_side_question_hits_the_other
        cp32_side_question_with_full_u64_id_answers_and_stops;
    cp35:
        cp35_code_inside_turns_the_images_on
        cp35_switch_names_another_company_than_the_one_that_gets_the_words
        cp35_next_session_makes_images_by_itself
        cp35_image_is_made_in_plan_mode
        cp35_image_replaces_a_file_or_is_paid_without_a_place
        cp35_image_is_written_outside_the_workspace;
    cp04:
        cp04_command_reaches_the_ui_socket_or_its_token
        cp04_sandbox_without_the_socket_rule_gets_in_without_the_token
        cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home
        cp04_journal_lies_where_the_sandbox_reaches
        cp04_workspace_or_policy_opens_the_directories_of_piecrust
        cp04_file_above_the_workspace_stops_or_steers_node
        cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session
        cp04_session_uses_the_proxy_files_or_processes_of_another;
    cp05:
        cp05_linked_worktree_starts_without_its_repository
        cp05_forged_git_link_opens_another_repository
        cp05_directory_of_all_sessions_is_open_to_one_of_them
        cp05_run_of_a_test_that_is_not_there_passes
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
        cp08_stopped_ui_keeps_its_turn_running_or_starts_the_session_again
        cp08_ui_that_answers_is_cut_while_its_prompt_waits
        cp08_abort_is_lost_when_the_ui_opens_another_session
        cp08_descendant_outlives_a_killed_turn
        cp08_files_of_a_killed_session_stay
        cp08_stopped_session_process_leaves_something_behind
        cp08_dropped_session_leaves_its_files
        cp08_files_of_a_session_outlive_it
        cp08_session_gets_a_port_that_a_survivor_knows
        #[cfg(target_os = "macos")] cp08_slow_end_is_not_told_or_told_at_every_start
        cp08_survivor_reaches_files_or_the_next_session
        cp08_abort_leaves_the_command_running
        cp08_abort_that_comes_after_its_run_ends_a_server
        cp08_command_that_outran_the_kill_lives_on_after_an_abort
        cp08_abort_does_nothing_while_pi_claims_to_rest
        cp08_stopped_watcher_holds_an_abort
        cp08_harness_that_ignores_an_abort_runs_on
        cp08_flood_from_the_harness_holds_off_the_deadline;
    unread:
        cp09_choice_is_lost_without_a_word_while_pi_does_not_read
        cp09_plan_mode_is_lost_while_pi_does_not_read
        cp09_what_the_user_takes_back_stays_while_pi_does_not_read
        cp26_lower_limit_is_lost_while_pi_does_not_read;
    cp09:
        cp06_session_runs_on_without_its_way_out
        cp09_code_inside_speaks_as_piecrust
        cp09_flood_of_large_records_goes_before_a_command
        cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory
        cp09_harness_that_does_not_read_holds_the_session
        cp09_harness_that_is_gone_leaves_the_session_open;
    git:
        cp04_commit_of_a_session_is_not_in_the_users_name
        cp04_commit_names_the_account_or_the_machine
        cp04_file_in_the_workspace_says_who_commits
        cp04_users_git_settings_go_inside_with_the_name
        cp04_bare_repository_that_a_session_leaves_runs_code_on_the_host
        cp04_ordinary_git_work_inside_is_refused
        cp04_ordinary_git_work_in_a_linked_worktree_is_refused
        cp04_session_in_a_linked_worktree_moves_the_main_checkout
        cp04_files_of_a_linked_worktree_are_committed_as_the_workspaces
        cp04_git_in_front_of_path_takes_another_repository_for_the_workspaces
        cp04_workspace_with_quotes_in_its_name_runs_a_command
        cp04_session_without_git_shows_another_repository_or_is_not_explained
        cp04_large_files_change_in_a_way_that_the_user_is_not_told_of
        cp04_repository_of_another_kind_loses_its_history_inside
        #[cfg(target_os = "linux")] cp04_git_file_that_runs_code_on_the_host_is_written
        cp05_broken_repository_starts_a_session
        cp05_repository_that_is_swapped_during_the_start_is_opened
        cp06_token_in_the_settings_of_the_users_repository_is_found_inside;
    git_panel:
        cp03_git_panel_shows_a_push_that_the_user_refused_as_pushed
        cp04_command_for_a_kept_commit_runs_something_else_or_does_not_work
        cp04_command_to_look_at_a_kept_commit_hides_what_taking_it_changes
        cp09_git_directory_of_the_session_hides_what_is_known_outside
        cp09_pipe_in_the_git_directory_holds_up_the_look_at_the_stash
        cp09_commit_without_an_end_holds_up_the_git_panel
        cp10_session_says_itself_what_was_pushed_or_brought_out
        cp10_session_takes_its_commits_back_or_claims_those_of_the_user
        cp12_commit_is_shown_in_another_place_than_it_is
        cp12_repository_of_some_kind_has_no_git_panel;
    host_command:
        cp03_command_of_a_killed_session_process_runs_on_or_runs_again
        cp04_command_runs_code_from_the_workspace_through_git
        #[cfg(target_os = "linux")] cp08_command_without_its_watcher_outlives_the_next_start
        cp08_command_outlives_an_abort_or_whoever_asked_for_it
        cp08_silent_ui_ends_a_command_or_keeps_it_running
        cp14_command_runs_without_a_yes_or_with_more_than_was_shown
        cp14_empty_directory_lies_beside_the_policy
        cp14_link_of_the_sandbox_brings_a_file_of_the_user_inside_unseen;
    jobs:
        cp08_abort_ends_a_job_of_an_earlier_run_or_spares_its_own
        cp08_job_outlives_a_killed_session_process_or_starts_again
        cp08_stop_of_a_job_leaves_a_process_or_ends_another_job
        cp12_output_or_exit_status_of_a_job_is_lost;
    kept:
        cp04_deleted_session_takes_more_along_than_the_user_was_told
        cp04_deletion_follows_a_link_out_of_the_session
        cp09_git_directory_without_an_end_holds_up_the_deletion
        cp11_deletion_that_is_killed_leaves_half_a_session
        cp11_two_uis_delete_open_or_name_one_session_at_once
        cp12_search_misses_a_session_or_shows_what_nobody_said
        cp10_imported_conversation_runs_a_tool_or_is_unknown_to_the_model
        cp04_export_follows_a_link_of_the_agent_or_takes_a_file_of_the_user
        cp12_continue_opens_another_session_than_the_last_one;
    shell:
        cp01_command_of_the_user_pushes_or_reaches_a_new_host_without_a_yes
        cp04_real_pi_command_of_the_user_runs_outside_or_is_not_told_to_the_model;
    question:
        cp09_real_pi_question_of_the_model_gets_no_answer_or_a_wrong_one;
    pull:
        cp33_pull_request_from_a_session_needs_no_push_or_is_not_told
        cp33_lost_answer_reaches_the_user_as_a_refusal;
    push:
        cp02_push_without_anybody_to_ask_is_sent_or_waits
        cp03_session_starts_without_knowing_what_was_done
        cp06_push_from_a_session_needs_no_yes_or_shows_the_git_token
        cp08_push_waits_on_after_an_abort;
    served:
        cp04_signal_or_a_ui_that_left_loses_commits_or_the_word_about_them
        cp04_killed_session_process_takes_the_commits_or_the_record_along
        cp04_nobody_hears_about_large_files_or_again_and_again
        cp04_commits_that_stay_lose_the_record_or_bring_an_old_one_back;
    cp11:
        cp11_ui_is_not_told_how_to_store_the_missing_key
        cp11_ui_that_attaches_during_a_turn_shows_another_state
        cp11_two_uis_start_two_processes_for_one_session
        cp11_ui_that_comes_while_the_session_ends_finds_none
        cp11_files_of_a_killed_process_block_the_next_one
        cp11_start_of_another_session_loses_the_record_of_a_killed_one
        cp11_continued_session_has_forgotten_the_conversation
        cp11_process_of_another_build_is_not_noticed
        cp11_ui_that_does_not_read_holds_the_session
        cp11_ui_that_was_cut_goes_on_with_an_old_state
        cp11_silent_uis_keep_the_user_out
        cp11_session_is_started_again_unasked
        cp11_ui_goes_on_after_a_gap_in_the_events
        cp11_flood_from_pi_keeps_a_ui_out
        cp11_connection_without_the_token_is_answered
        cp11_prompts_without_end_stop_the_session
        cp11_prompts_that_come_back_hold_the_link
        issue_206_prompt_is_lost_or_looks_unsent_after_a_kill
        cp11_start_that_fails_gives_no_reason
        cp11_list_shows_another_session_than_there_is;
    memory:
        cp17_proposal_reaches_the_next_session_without_the_user
        cp17_forgotten_text_comes_back
        cp17_memory_of_another_workspace_is_loaded
        cp17_notes_that_cannot_be_read_are_missing_without_a_word
        cp17_memory_file_is_reached_from_inside;
    mcp:
        cp08_local_server_outlives_its_session
        cp12_panel_of_the_servers_shows_another_state_than_theirs
        cp18_local_server_runs_outside_the_sandbox
        cp18_sandbox_changes_the_servers
        cp18_server_of_the_repository_starts
        cp18_session_starts_with_an_unreadable_configuration;
    terminal:
        budget_terminal_flood_holds_up_the_session
        cp01_push_from_the_terminal_is_sent_without_a_yes
        cp04_agent_reads_the_terminal_of_the_user
        cp04_commit_of_the_terminal_is_lost_when_it_closes
        cp08_terminal_outlives_its_session
        cp12_terminal_types_draws_or_ends_otherwise_than_the_user_asked;
    mcp_remote:
        cp06_mcp_token_is_seen_inside
        cp06_oauth_secret_is_shown_or_seen_inside
        issue_207_tools_come_only_with_the_next_session_after_the_sign_in
        cp07_mcp_server_at_a_denied_host_is_reached
        cp08_mcp_call_waits_on_after_an_abort;
    // Last: it adds a server of the user to this process for good, and where all tests run in one
    // process, as on WSL, every later one would have it among its providers.
    cp30:
        cp30_own_server_is_added_from_inside_or_gets_the_conversation_unasked;
}

pub(crate) fn main() -> ExitCode {
    let own: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = own.iter().map(String::as_str).collect();
    let done = match *arguments {
        #[cfg(target_os = "macos")]
        ["try", ..] if cp08::sees_no_processes(&own) => Err("cannot start again".to_owned()),
        ["try" | "watch" | "host" | "read" | "put", ..] => return piecrust_sandbox::inside(),
        // As a UI starts it. nextest asks for the tests with more than this one argument.
        ["serve", ..] | ["--list" | "--kept" | "--doctor"] => program::be_the_program(&own),
        [ui::UI_PROCESS, home, workspace] => {
            ui::be_a_ui(home, workspace).map(|()| ExitCode::SUCCESS)
        }
        _ if !arguments.contains(&"--list") && steps_file().is_none() => {
            Err(fixture::said(with_steps()))
        }
        _ => run(&arguments).map(|()| ExitCode::SUCCESS),
    };
    done.unwrap_or_else(|error| {
        drop(writeln!(io::stderr(), "{error}"));
        ExitCode::FAILURE
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "the tests and the session processes have no other way to agree on it"
)]
fn steps_file() -> Option<OsString> {
    std::env::var_os(steps::FILE)
}

/// Becomes this program again, with a file for the steps of its sessions, which it and every
/// session process that it starts find in the environment. Returns only if that fails.
#[expect(
    clippy::disallowed_methods,
    reason = "the test program itself, with one variable more"
)]
fn with_steps() -> io::Error {
    let file = std::env::temp_dir().join(format!("piecrust-steps-{}", std::process::id()));
    match std::env::current_exe() {
        Ok(program) => Command::new(program)
            .args(std::env::args_os().skip(1))
            .env(steps::FILE, file)
            .exec(),
        Err(error) => error,
    }
}

/// What the sessions of a test that took this long did in that time. Steps lie in one another and
/// beside each other, so the sum says nothing.
fn tell_steps(name: &str, took: Duration) -> io::Result<()> {
    let Some(file) = steps_file() else {
        return Ok(());
    };
    let said = fs::read_to_string(&file).unwrap_or_default();
    drop(fs::remove_file(&file));
    if took < Duration::from_secs(4) {
        return Ok(());
    }
    let mut steps: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for line in said.lines() {
        if let Some((micros, step)) = line.split_once(' ') {
            steps
                .entry(step)
                .or_default()
                .push(micros.parse().unwrap_or(0));
        }
    }
    let mut out = format!("steps of {name}, {:.1} s:\n", took.as_secs_f64());
    for (step, mut times) in steps {
        times.sort_unstable();
        let (count, all) = (times.len(), times.iter().sum::<u64>() / 1000);
        let (median, longest) = (times[count / 2] / 1000, times[count - 1] / 1000);
        out +=
            &format!("    {step}: {count} times, {all} ms, median {median}, longest {longest}\n");
    }
    io::stdout().write_all(out.as_bytes())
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
    let asked = |name: &str| !arguments.contains(&"--exact") || arguments.contains(&name);
    // As `cargo test` does it: for a machine that lacks what a test needs.
    let skipped = |name: &str| {
        let mut pairs = arguments.windows(2);
        pairs.any(|pair| matches!(pair, ["--skip", part] if name.contains(part)))
    };
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;
    if let [host_command::SESSION_PROCESS, root] = *arguments {
        return host_command::be_the_session_process(root.as_ref());
    }
    if let [cp08::SESSION_PROCESS, root] = *arguments {
        return cp08::be_the_session_process(root.as_ref());
    }
    if let [cp24::SESSION_PROCESS, root] = *arguments {
        return cp24::be_the_session_process(root.as_ref());
    }
    if let [git::DOOMED, root, script] = *arguments {
        return git::be_doomed(root.as_ref(), script);
    }
    if *arguments == [cp09::FEW_DESCRIPTORS] {
        return cp09::be_without_descriptors();
    }
    if *arguments == [cp09::FLOODED] {
        return cp09::be_flooded();
    }
    // Before anything is skipped: a name that is not here must not pass.
    if !TESTS.iter().any(|(name, _)| asked(name)) {
        return Err("no such test".to_owned());
    }
    if !fixture::can_sandbox()? {
        return Ok(());
    }
    let mut failed = Vec::new();
    for (name, test) in TESTS.iter().filter(|(name, _)| asked(name)) {
        if skipped(name) {
            writeln!(io::stdout(), "test {name} ... skipped").map_err(fixture::said)?;
            continue;
        }
        let begun = Instant::now();
        let done = test();
        let took = begun.elapsed();
        // A log that names no test is no evidence that one has run.
        let word = if done.is_ok() { "ok" } else { "FAILED" };
        writeln!(io::stdout(), "test {name} ... {word}").map_err(fixture::said)?;
        tell_steps(name, took).map_err(fixture::said)?;
        failed.extend(done.err().map(|error| format!("{name} failed: {error}\n")));
    }
    let all = failed.concat();
    if all.is_empty() { Ok(()) } else { Err(all) }
}
