//! Host-provided standard lexical classes shared by every template pack.
//!
//! These are language-level groups (articles, ownership, question words,
//! prepositions/directions and positive/negative/action verb families) rather
//! than skill-specific vocabulary. Local `[lexicons]` entries override any
//! standard group of the same name, keeping packs self-contained.

use std::collections::BTreeMap;

/// Return the built-in standard lexicon groups available to all packs.
///
/// Templates reference these exactly like local lexicons: `@article`,
/// `@ownership`, `@prep_to`, `@verb_positive`, `@verb_negative`, etc.
pub fn standard_lexicons() -> BTreeMap<String, Vec<String>> {
    let groups: &[(&str, &[&str])] = &[
        // Function words / determiners.
        ("article", &["a", "an", "the"]),
        (
            "ownership",
            &["my", "your", "his", "her", "its", "our", "their"],
        ),
        ("demonstrative", &["this", "that", "these", "those"]),
        ("demonstrative_singular", &["this", "that"]),
        ("recent", &["current", "recent"]),
        ("wh_choice", &["what", "which"]),
        (
            "wh_word",
            &[
                "what", "which", "who", "whom", "whose", "when", "where", "why", "how",
            ],
        ),
        (
            "quantifier_all",
            &["all", "both", "each", "every", "any", "some"],
        ),
        (
            "conjunction",
            &["and", "or", "but", "then", "also", "plus", "with"],
        ),
        (
            "pronoun",
            &[
                "i", "you", "he", "she", "it", "we", "they", "me", "him", "us", "them",
            ],
        ),
        // Positional / directional prepositions and their opposite families.
        ("prep_to", &["to", "into", "toward", "towards"]),
        ("prep_from", &["from", "out of", "off"]),
        ("prep_for", &["for"]),
        ("prep_topic", &["about", "regarding", "concerning"]),
        (
            "prep_search",
            &["for", "about", "containing", "regarding", "concerning"],
        ),
        ("prep_with", &["with", "by", "using", "via"]),
        ("prep_in", &["in", "inside", "within"]),
        ("prep_out", &["out", "outside"]),
        ("prep_over", &["over", "above", "on top of"]),
        ("prep_under", &["under", "below", "beneath"]),
        ("prep_left", &["left", "left of", "to the left of"]),
        ("prep_right", &["right", "right of", "to the right of"]),
        ("prep_up", &["up", "upward", "upwards"]),
        ("prep_down", &["down", "downward", "downwards"]),
        ("prep_before", &["before", "prior to", "ahead of"]),
        ("prep_after", &["after", "behind", "following"]),
        ("prep_between", &["between", "among"]),
        (
            "prep_location",
            &["at", "in", "on", "near", "inside", "outside"],
        ),
        (
            "prep_time",
            &[
                "at", "in", "on", "after", "before", "until", "since", "for", "from",
            ],
        ),
        (
            "preposition",
            &[
                "to",
                "for",
                "about",
                "from",
                "with",
                "by",
                "in",
                "out",
                "on",
                "off",
                "over",
                "under",
                "above",
                "below",
                "up",
                "down",
                "left",
                "right",
                "before",
                "after",
                "between",
                "through",
                "into",
                "toward",
                "towards",
                "regarding",
                "concerning",
                "using",
                "via",
                "at",
                "near",
            ],
        ),
        // Positive/increasing verbs (DWM-style positive polarity).
        (
            "verb_positive",
            &[
                "do",
                "make",
                "create",
                "add",
                "append",
                "insert",
                "write",
                "record",
                "save",
                "store",
                "build",
                "produce",
                "generate",
                "construct",
                "form",
                "start",
                "begin",
                "open",
                "enable",
                "turn on",
                "set",
                "schedule",
                "keep",
                "show",
                "display",
                "list",
                "give",
                "tell",
                "present",
                "find",
                "get",
                "read",
                "see",
                "move",
                "put",
                "place",
                "send",
                "bring",
                "take",
                "buy",
                "pay",
                "help",
                "fix",
                "repair",
                "restore",
                "increase",
                "raise",
                "grow",
                "approve",
                "accept",
                "allow",
                "grant",
                "confirm",
                "remember",
                "note",
            ],
        ),
        // Negative/decreasing/undo verbs.
        (
            "verb_negative",
            &[
                "undo",
                "destroy",
                "delete",
                "remove",
                "eliminate",
                "terminate",
                "purge",
                "erase",
                "clear",
                "subtract",
                "deduct",
                "decrease",
                "reduce",
                "lower",
                "stop",
                "cancel",
                "abort",
                "end",
                "finish",
                "close",
                "disable",
                "turn off",
                "turn down",
                "discard",
                "drop",
                "break",
                "damage",
                "forget",
                "hide",
                "reject",
                "deny",
                "refuse",
                "block",
                "forbid",
                "substitute",
                "overwrite",
                "lose",
                "fail",
                "revoke",
                "dismiss",
                "kill",
            ],
        ),
        // Action-specific verb families.
        (
            "verb_create",
            &[
                "create",
                "make",
                "build",
                "produce",
                "generate",
                "construct",
                "form",
                "write",
                "add",
                "append",
                "insert",
                "save",
                "record",
                "remember",
                "note",
                "start",
                "begin",
                "open",
                "enable",
                "turn on",
                "take",
                "jot",
            ],
        ),
        (
            "verb_remove",
            &[
                "remove",
                "delete",
                "erase",
                "clear",
                "destroy",
                "eliminate",
                "terminate",
                "purge",
                "kill",
                "undo",
                "subtract",
                "deduct",
                "substitute",
                "overwrite",
                "discard",
                "drop",
                "forget",
                "hide",
            ],
        ),
        (
            "verb_cancel",
            &[
                "cancel",
                "stop",
                "abort",
                "dismiss",
                "end",
                "finish",
                "close",
                "disable",
                "clear",
                "remove",
                "delete",
                "eliminate",
                "terminate",
                "purge",
                "kill",
                "undo",
            ],
        ),
        (
            "verb_show",
            &[
                "show", "list", "display", "give", "tell", "present", "view", "see", "read",
                "print",
            ],
        ),
        (
            "verb_query",
            &[
                "find", "search", "look", "get", "check", "ask", "query", "read", "show", "list",
                "count",
            ],
        ),
        (
            "verb_change",
            &[
                "change",
                "edit",
                "update",
                "modify",
                "set",
                "replace",
                "substitute",
                "overwrite",
                "rename",
                "move",
                "adjust",
                "append",
                "remove",
            ],
        ),
        (
            "verb_move",
            &[
                "move", "put", "place", "send", "bring", "take", "transfer", "shift", "copy",
                "cut", "paste", "turn",
            ],
        ),
        (
            "verb_schedule",
            &[
                "set", "start", "create", "make", "schedule", "begin", "launch",
            ],
        ),
        (
            "verb_help",
            &["help", "assist", "support", "guide", "explain"],
        ),
        // Grammar function classes.
        ("copula_singular", &["is", "was"]),
        ("time_now", &["now", "today"]),
        // States.
        (
            "state_active",
            &[
                "active",
                "running",
                "available",
                "pending",
                "open",
                "enabled",
            ],
        ),
    ];

    let mut lexicons: BTreeMap<String, Vec<String>> = groups
        .iter()
        .map(|(name, entries)| {
            (
                (*name).to_string(),
                entries.iter().map(|item| (*item).to_string()).collect(),
            )
        })
        .collect();
    // Friendly semantic aliases: "good" and "bad" verbs map to the positive /
    // negative polarity classes. Templates should use these classes rather than
    // inline raw word lists such as `(build|create|make)`.
    for (alias, canonical) in [
        ("verb_good", "verb_positive"),
        ("verb_bad", "verb_negative"),
        ("good_verbs", "verb_positive"),
        ("bad_verbs", "verb_negative"),
    ] {
        if let Some(entries) = lexicons.get(canonical).cloned() {
            lexicons.insert(alias.to_string(), entries);
        }
    }
    lexicons
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_groups_cover_core_semantic_classes() {
        let groups = standard_lexicons();
        for name in [
            "article",
            "ownership",
            "prep_to",
            "prep_from",
            "prep_over",
            "prep_under",
            "prep_left",
            "prep_right",
            "prep_up",
            "prep_down",
            "verb_positive",
            "verb_negative",
            "verb_good",
            "verb_bad",
            "verb_cancel",
            "verb_show",
            "prep_search",
            "demonstrative_singular",
            "recent",
            "copula_singular",
            "time_now",
        ] {
            assert!(groups.contains_key(name), "missing standard group `{name}`");
        }
        assert!(groups["article"].iter().any(|word| word == "the"));
        assert!(groups["verb_positive"].iter().any(|word| word == "create"));
        assert!(groups["verb_negative"].iter().any(|word| word == "destroy"));
        assert!(groups["verb_bad"].iter().any(|word| word == "eliminate"));
        assert!(groups["verb_good"].iter().any(|word| word == "create"));
        assert!(groups["prep_over"].iter().any(|word| word == "over"));
        assert!(groups["prep_under"].iter().any(|word| word == "under"));
    }
}
