//! Experimental typed Rust template definitions.
//!
//! `timers_template()` is the first template migrated from hand-written TOML
//! to the typed Rust builder. The test verifies it is structurally identical
//! to `rules/timers.commands.en.toml` while both exist during migration; TOML
//! remains only as an optional export/interchange format.

use crate::grammar::{Animacy, Number, WordFeatures};
use crate::rules::RulePack;
use crate::template_builder::{CommandBuilder, RulePackBuilder};

pub const BUILTIN_TIMERS_ID: &str = "timers";
pub const TIMER_CREATE: &str = "timer_create";
pub const TIMER_COMPACT: &str = "timer_compact";
pub const WAKE_UP: &str = "wake_up";
pub const TIMER_LIST: &str = "timer_list";
pub const TIMER_CANCEL_CURRENT: &str = "timer_cancel_current";
pub const TIMER_CANCEL: &str = "timer_cancel";
pub const TIMER_GET: &str = "timer_get";

pub const ACTION_TIMERS_CREATE: &str = "timers_create";
pub const ACTION_TIMERS_WAKE: &str = "timers_wake";
pub const ACTION_TIMERS_LIST: &str = "timers_list";
pub const ACTION_TIMERS_CANCEL: &str = "timers_cancel";
pub const ACTION_TIMERS_GET: &str = "timers_get";

const REMIND_PHRASES: &[&str] = &["remind me", "alert me", "notify me"];
const TIMER_NOUNS: &[&str] = &["timer", "timers"];
const TIMER_STATES: &[&str] = &["available", "active", "running", "there"];
const ALARM_PHRASES: &[&str] = &[
    "wake me up",
    "wake me",
    "wake up",
    "wakeup",
    "set [@article] alarm",
    "set [@article] wake up alarm",
    "set [@article] wakeup alarm",
    "alarm",
];

const MACRO_TIMER_QUESTION: &str =
    "@wh_choice [did] [@quantifier_all] [@article|@ownership] @timer_noun are [@timer_state]";
const MACRO_TIMER_TITLE: &str = "(@prep_to|@prep_for|@prep_topic) [@article] {title:rest}";

const PATTERNS_TIMER_CREATE: &[&str] = &[
    "@verb_schedule [@article] timer for {duration:duration} [@timer_title]",
    "@remind_phrase in {duration:duration} [@timer_title]",
    "timer for {duration:duration} [@timer_title]",
];
const PATTERNS_TIMER_COMPACT: &[&str] = &["timer {seconds:number} {title:rest}"];
const PATTERNS_WAKE_UP: &[&str] = &[
    "@alarm_phrase [@prep_time] {when:duration}",
    "@alarm_phrase [@prep_time] {when:clock}",
    "@alarm_phrase [@prep_time] {when:rest}",
];
const PATTERNS_TIMER_LIST: &[&str] = &[
    "timers",
    "@verb_show [me] [@quantifier_all] [@article|@ownership] @timer_noun",
    "@quantifier_all [@article|@ownership] @timer_noun",
    "(@article|@ownership) @timer_noun",
    "@wh_choice are [@quantifier_all] [@article|@ownership] @timer_noun",
    "@wh_choice @timer_noun do i have",
    "@timer_question",
];
const PATTERNS_TIMER_CANCEL_CURRENT: &[&str] = &[
    "@verb_cancel [@article|@ownership] @timer_noun",
    "@verb_cancel it",
    "@timer_noun @verb_cancel",
];
const PATTERNS_TIMER_CANCEL: &[&str] = &[
    "@verb_cancel [@quantifier_all] [@article|@ownership] @timer_noun [number] {id:rest}",
    "@timer_noun @verb_cancel [number] {id:rest}",
];
const PATTERNS_TIMER_GET: &[&str] = &[
    "@timer_noun get {id:rest}",
    "@timer_noun status {id:rest}",
    "@verb_show [me] @timer_noun [number] {id:rest}",
    "@verb_show [me] [@article|@ownership] @timer_noun [number] {id:rest}",
];

const REPLY_TIMER_CREATE: &str =
    "Timer set: {result.timer.title} ({result.timer.duration_seconds} s, id {result.timer.id})";
const REPLY_WAKE_UP: &str = "Wake-up alarm set in {result.wake_in} (id {result.timer.id}).";

fn inanimate_number(number: Number, vowel_sound: bool) -> WordFeatures {
    WordFeatures {
        number: Some(number),
        vowel_sound: Some(vowel_sound),
        animacy: Some(Animacy::Inanimate),
    }
}

pub fn timers_template() -> RulePack {
    RulePackBuilder::new(1, "en")
        .lexicon("remind_phrase", REMIND_PHRASES)
        .lexicon("timer_noun", TIMER_NOUNS)
        .lexicon("timer_state", TIMER_STATES)
        .lexicon("alarm_phrase", ALARM_PHRASES)
        .macro_("timer_question", MACRO_TIMER_QUESTION)
        .macro_("timer_title", MACRO_TIMER_TITLE)
        .feature("timer", inanimate_number(Number::Singular, false))
        .feature("timers", inanimate_number(Number::Plural, false))
        .feature("alarm", inanimate_number(Number::Singular, true))
        .feature("alarms", inanimate_number(Number::Plural, true))
        .command(
            CommandBuilder::new(TIMER_CREATE, ACTION_TIMERS_CREATE)
                .patterns(PATTERNS_TIMER_CREATE)
                .arguments(&[
                    ("duration_seconds", "{duration.seconds}"),
                    ("title", "{title|Timer}"),
                ])
                .reply(REPLY_TIMER_CREATE),
        )
        .command(
            CommandBuilder::new(TIMER_COMPACT, ACTION_TIMERS_CREATE)
                .patterns(PATTERNS_TIMER_COMPACT)
                .arguments(&[("duration_seconds", "{seconds}"), ("title", "{title}")])
                .reply(REPLY_TIMER_CREATE),
        )
        .command(
            CommandBuilder::new(WAKE_UP, ACTION_TIMERS_WAKE)
                .patterns(PATTERNS_WAKE_UP)
                .arguments(&[("when", "{when}"), ("title", "Wake up")])
                .reply(REPLY_WAKE_UP),
        )
        .command(CommandBuilder::new(TIMER_LIST, ACTION_TIMERS_LIST).patterns(PATTERNS_TIMER_LIST))
        .command(
            CommandBuilder::new(TIMER_CANCEL_CURRENT, ACTION_TIMERS_CANCEL)
                .patterns(PATTERNS_TIMER_CANCEL_CURRENT),
        )
        .command(
            CommandBuilder::new(TIMER_CANCEL, ACTION_TIMERS_CANCEL)
                .patterns(PATTERNS_TIMER_CANCEL)
                .arguments(&[("id", "{id}")]),
        )
        .command(
            CommandBuilder::new(TIMER_GET, ACTION_TIMERS_GET)
                .patterns(PATTERNS_TIMER_GET)
                .arguments(&[("id", "{id}")]),
        )
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_timers_template_matches_toml_definition() {
        let toml_source = include_str!("../rules/timers.commands.en.toml");
        let parsed: RulePack = toml::from_str(toml_source).unwrap();
        let built = timers_template();
        assert_eq!(
            serde_json::to_value(&built).unwrap(),
            serde_json::to_value(&parsed).unwrap()
        );
        let exported = toml::to_string(&built).unwrap();
        let reparsed: RulePack = toml::from_str(&exported).unwrap();
        assert_eq!(
            serde_json::to_value(&reparsed).unwrap(),
            serde_json::to_value(&parsed).unwrap()
        );
    }
}
