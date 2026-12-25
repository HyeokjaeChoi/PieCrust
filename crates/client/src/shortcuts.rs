//! Which key does what, where the user may say otherwise. Each UI names its actions, writes a
//! chord as it likes, and says which chords it never gives away: those that answer an approval
//! among them.

use std::collections::BTreeMap;

/// Something that a key can do.
#[derive(Debug, Clone, Copy)]
pub struct Action<'a> {
    /// Its name in the file of the settings. It never changes.
    pub id: &'a str,
    /// For the user.
    pub name: &'a str,
    pub default: Option<&'a str>,
}

/// The chord of each action, in their order. What the user chose counts where no other action has
/// it, so that a file edited by hand cannot give one key two meanings.
pub fn bound<'a>(
    actions: &[Action<'a>],
    chosen: &'a BTreeMap<String, String>,
    reserved: impl Fn(&str) -> bool,
) -> Vec<Option<&'a str>> {
    let mut bound: Vec<Option<&str>> = actions
        .iter()
        .map(|action| match chosen.get(action.id) {
            Some(_) => None,
            None => action.default,
        })
        .collect();
    let theirs = actions.iter().map(|action| chosen.get(action.id));
    for (at, chord) in theirs.enumerate() {
        let chord = chord.map(String::as_str);
        let free = |chord: &str| !reserved(chord) && !bound.contains(&Some(chord));
        if let Some(chord) = chord.filter(|chord| free(chord))
            && let Some(slot) = bound.get_mut(at)
        {
            *slot = Some(chord);
        }
    }
    // One whose choice did not count keeps its own, if that is still free.
    for (at, action) in actions.iter().enumerate() {
        let default = action
            .default
            .filter(|default| !bound.contains(&Some(default)));
        if let Some(slot) = bound.get_mut(at)
            && slot.is_none()
        {
            *slot = default;
        }
    }
    bound
}

/// Gives an action another chord, or its own again with `None`. The error is a sentence for the
/// user, and then nothing has changed.
pub fn rebind(
    actions: &[Action<'_>],
    chosen: &mut BTreeMap<String, String>,
    reserved: impl Fn(&str) -> bool,
    id: &str,
    chord: Option<&str>,
) -> Result<(), String> {
    let Some(action) = actions.iter().find(|action| action.id == id) else {
        return Err("모르는 동작입니다".to_owned());
    };
    let wanted = chord.or(action.default);
    if let Some(wanted) = wanted {
        if chord.is_some() && reserved(wanted) {
            return Err("승인에 답하거나 다른 일에 쓰는 키라서 바꿀 수 없습니다".to_owned());
        }
        let now = bound(actions, chosen, &reserved);
        let taken = actions
            .iter()
            .zip(now)
            .find(|(other, has)| other.id != id && *has == Some(wanted));
        if let Some((other, _)) = taken {
            return Err(format!(
                "이미 '{}'에 쓰는 키입니다. 그쪽을 먼저 바꾸세요",
                other.name
            ));
        }
    }
    if wanted == action.default {
        chosen.remove(id);
    } else if let Some(wanted) = wanted {
        chosen.insert(id.to_owned(), wanted.to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp13_changed_key_takes_an_approval_key_or_one_that_another_action_has() {
        let action = |id, default| Action {
            id,
            name: id,
            default,
        };
        let actions = [
            action("diff", Some("ctrl+t")),
            action("files", Some("ctrl+f")),
            action("jobs", None),
        ];
        let reserved = |chord: &str| chord == "ctrl+y";
        let mut chosen = BTreeMap::new();
        let mut set = |id, chord| rebind(&actions, &mut chosen, reserved, id, chord);
        assert!(set("jobs", Some("ctrl+y")).is_err());
        assert!(set("jobs", Some("ctrl+t")).unwrap_err().contains("diff"));
        set("diff", Some("ctrl+b")).unwrap();
        set("jobs", Some("ctrl+t")).unwrap();
        // Its own key is another's now.
        assert!(set("diff", None).is_err());
        assert_eq!(
            bound(&actions, &chosen, reserved),
            [Some("ctrl+b"), Some("ctrl+f"), Some("ctrl+t")]
        );
        // By hand: an approval key, and a key that another action has.
        let by_hand = [("diff", "ctrl+y"), ("jobs", "ctrl+f")]
            .map(|(id, chord)| (id.to_owned(), chord.to_owned()))
            .into();
        assert_eq!(
            bound(&actions, &by_hand, reserved),
            [Some("ctrl+t"), Some("ctrl+f"), None]
        );
        // A UI may give an action a key of its own that nothing else can be given. It comes back.
        let actions = [action("notes", Some("ctrl+y"))];
        let mut chosen = BTreeMap::from([("notes".to_owned(), "ctrl+b".to_owned())]);
        rebind(&actions, &mut chosen, reserved, "notes", None).unwrap();
        assert_eq!(bound(&actions, &chosen, reserved), [Some("ctrl+y")]);
    }
}
