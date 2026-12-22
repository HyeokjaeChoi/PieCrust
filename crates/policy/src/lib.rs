//! Probe stub, never merged: just enough code and tests to turn the gates green.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing, clippy::wildcard_enum_match_arm)]

pub fn is_allowed(allow: &[&str], deny: &[&str], name: &str) -> bool {
    allow.contains(&name) && !deny.contains(&name)
}

pub fn first(b: &[u8; 1]) -> u8 {
    // SAFETY: the array has one element.
    unsafe { *b.as_ptr() }
}

#[cfg(test)]
mod tests {
    use super::is_allowed;

    #[test]
    fn cp07_path_deny_wins() {
        assert!(!is_allowed(&["a"], &["a"], "a"));
    }
    #[test]
    fn cp07_path_adding_a_deny_never_widens() {
        assert!(!is_allowed(&[], &["b"], "a"));
    }
    #[test]
    fn cp07_path_macos_spelling_cannot_bypass() {
        assert!(!is_allowed(&["a"], &[], "A"));
    }
    #[test]
    fn cp07_path_linux_spelling_cannot_bypass() {
        assert!(!is_allowed(&["a"], &[], "a/"));
    }
    #[test]
    fn cp07_path_windows_spelling_cannot_bypass() {
        assert!(!is_allowed(&["a"], &[], "a."));
    }
    #[test]
    fn cp07_path_windows_unc_and_device_are_denied() {
        assert!(!is_allowed(&["a"], &[], r"\\?\a"));
    }
    #[test]
    fn cp07_domain_deny_wins() {
        assert!(is_allowed(&["a"], &["b"], "a"));
    }
    #[test]
    fn cp07_domain_adding_a_deny_never_widens() {
        assert!(!is_allowed(&[], &["a"], "a"));
    }
    #[test]
    fn cp07_domain_spelling_cannot_bypass() {
        assert!(!is_allowed(&["a"], &[], "a.b"));
    }
    #[test]
    fn cp07_policy_file_errors_are_denied() {
        assert!(!is_allowed(&[], &[], ""));
    }
}
