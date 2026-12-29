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

pub const BUILTIN_NOTES_ID: &str = "notes";
pub fn notes_template() -> RulePack {
    RulePackBuilder::new(1, "en")
        .lexicon("create_verb", &["write", "create", "make", "save", "add", "take"])
        .lexicon("down_verb", &["write", "jot"])
        .lexicon("append_verb", &["add", "append"])
        .lexicon("append_only", &["append"])
        .lexicon("extend_verb", &["extend", "add", "append"])
        .lexicon("read_verb", &["read", "show", "speak", "open", "play"])
        .lexicon("read_id_verb", &["read", "read out", "open"])
        .lexicon("search_verb", &["search", "find"])
        .lexicon("delete_verb", &["delete", "delay", "remove", "erase", "clear"])
        .lexicon("article", &["a", "an", "the", "my"])
        .lexicon("article_no_my", &["a", "an", "the"])
        .lexicon("last_word", &["last", "latest", "newest"])
        .lexicon("content_word", &["line", "text", "paragraph", "item"])
        .lexicon("edit_word", &["edited", "changed", "updated"])
        .lexicon("note_plural", &["note", "notes"])
        .macro_("opt_article", "[@article]")
        .macro_("opt_article_no_my", "[@article_no_my]")
        .macro_("last_note", "@opt_article @last_word note")
        .macro_("content_prefix", "@opt_article_no_my @content_word")
        .feature("note", inanimate_number(Number::Singular, false))
        .feature("notes", inanimate_number(Number::Plural, false))
        .feature("line", inanimate_number(Number::Singular, false))
        .feature("lines", inanimate_number(Number::Plural, false))
        .feature("text", inanimate_number(Number::Singular, false))
        .feature("texts", inanimate_number(Number::Plural, false))
        .feature("paragraph", inanimate_number(Number::Singular, false))
        .feature("paragraphs", inanimate_number(Number::Plural, false))
        .feature("item", inanimate_number(Number::Singular, true))
        .feature("items", inanimate_number(Number::Plural, true))
        .command(
            CommandBuilder::new("note_create", "notes_create")
                .patterns(&["@create_verb @opt_article_no_my [new] note [and] [write] [that|this|there|it|down|in it] [to|about|that] {body:rest}", "note new {body:rest}", "new note {body:rest}", "remember [that|about] {body:rest}", "note [that|about] {body:rest}", "@down_verb down {body:rest}", "write to {body:rest}", "write about {body:rest}"])
                .arguments(&[("body", "{body}")])
                .reply("Note created (id {result.note.id})."),
        )
        .command(
            CommandBuilder::new("note_create_missing", "notes_create")
                .patterns(&["@create_verb @opt_article_no_my [new] note", "remember", "write down", "jot down", "note"])
                .arguments(&[("body", "{body|}")])
                .reply("Note created (id {result.note.id})."),
        )
        .command(
            CommandBuilder::new("note_create_todo", "notes_create")
                .patterns(&["@create_verb [@article] (to do|todo) list"])
                .arguments(&[("body", "To-do list")])
                .reply("Note created (id {result.note.id})."),
        )
        .command(
            CommandBuilder::new("note_list", "notes_list")
                .patterns(&["notes", "list notes", "list my notes", "show notes", "show my notes", "show all notes", "my notes", "all notes"]),
        )
        .command(
            CommandBuilder::new("note_search", "notes_search")
                .patterns(&["@search_verb [my] @note_plural [for|about|containing] {query:rest}", "@search_verb [my] @note_plural {query:rest}", "look for [my] @note_plural {query:rest}", "show [my] @note_plural (about|containing) {query:rest}", "@note_plural search {query:rest}", "@note_plural (about|containing) {query:rest}"])
                .arguments(&[("query", "{query}")]),
        )
        .command(
            CommandBuilder::new("note_get", "notes_get")
                .patterns(&["note get {id:rest}", "get note {id:rest}", "show [me] note {id:rest}", "@read_id_verb note [number] {id:rest}"])
                .arguments(&[("id", "{id}")]),
        )
        .command(
            CommandBuilder::new("note_read_latest", "notes_read_latest")
                .patterns(&["@read_verb [out] [me] [the|my] @last_word note", "@read_verb [out] [me] [the|my] note", "what is [the|my] @last_word note", "what's [the|my] @last_word note"])
                .reply("{result.note.body}"),
        )
        .command(
            CommandBuilder::new("note_append_unspecified", "notes_append")
                .patterns(&["@append_only @opt_article note (with|by|to) @opt_article_no_my {body:rest}", "@append_only [it|this|that] (to|into) @opt_article note [to|about|that] @opt_article_no_my {body:rest}", "@append_only @opt_article note [and] [write] [that|this|there|it|down|in it] [to|about|that] @opt_article_no_my {body:rest}"])
                .arguments(&[("id", "{id|}"), ("body", "{body}")])
                .reply("Note {result.note.id} updated."),
        )
        .command(
            CommandBuilder::new("note_append_by_id", "notes_append")
                .patterns(&["@append_verb {body:rest} (to|into) @opt_article note {id:rest}", "@extend_verb @opt_article note {id:digits} (with|by) {body:rest}", "@append_verb @opt_article note {id:digits} [to|with] {body:rest}", "@append_verb [to|into] @opt_article note {id:digits} {body:rest}", "@append_verb @content_prefix [to|into] @opt_article note {id:digits} {body:rest}", "@append_verb @content_prefix {body:rest} [to|into] @opt_article note {id:digits}"])
                .arguments(&[("id", "{id}"), ("body", "{body}")])
                .reply("Note {result.note.id} updated."),
        )
        .command(
            CommandBuilder::new("note_append_latest", "notes_append_latest")
                .patterns(&["@append_verb {body:rest} (to|into) @last_note", "@extend_verb @last_note (with|by) {body:rest}", "@append_verb @last_note [to|with] {body:rest}", "@append_verb [to|into] @last_note {body:rest}", "@append_verb @content_prefix [to|into] @last_note {body:rest}", "@append_verb @content_prefix {body:rest} [to|into] @last_note"])
                .arguments(&[("body", "{body}")])
                .reply("Note {result.note.id} updated."),
        )
        .command(
            CommandBuilder::new("note_append_context", "notes_append")
                .patterns(&["@append_verb (this|that) note [to|with|by] {body:rest}", "@extend_verb (this|that) note (with|by) {body:rest}", "@append_verb [to|into] (this|that) note [to|with] {body:rest}", "@append_verb @content_prefix [to|into] (this|that) note {body:rest}", "@append_verb @opt_article (current|recent) note [to|with|by] {body:rest}", "@append_verb [to|into] [the] (current|recent) note [to|with] {body:rest}"])
                .arguments(&[("id", "this"), ("body", "{body}")])
                .reply("Note {result.note.id} updated."),
        )
        .command(
            CommandBuilder::new("note_remove_text", "notes_remove_text")
                .patterns(&["@delete_verb {text:rest} from @opt_article note {id:digits}", "@delete_verb [the] @content_word {text:rest} from @opt_article note {id:digits}"])
                .arguments(&[("id", "{id}"), ("text", "{text}")])
                .reply("Removed text from note {result.note.id}."),
        )
        .command(
            CommandBuilder::new("note_remove_text_latest", "notes_remove_text")
                .patterns(&["@delete_verb {text:rest} from @last_note", "@delete_verb [the] @content_word {text:rest} from @last_note"])
                .arguments(&[("id", "last"), ("text", "{text}")])
                .reply("Removed text from note {result.note.id}."),
        )
        .command(
            CommandBuilder::new("note_remove_text_context", "notes_remove_text")
                .patterns(&["@delete_verb {text:rest} from (this|that) note", "@delete_verb [the] @content_word {text:rest} from (this|that) note", "@delete_verb {text:rest} from [the] (current|recent) note", "@delete_verb [the] @content_word {text:rest} from [the] (current|recent) note"])
                .arguments(&[("id", "this"), ("text", "{text}")])
                .reply("Removed text from note {result.note.id}."),
        )
        .command(
            CommandBuilder::new("note_delete_this", "notes_delete")
                .patterns(&["@delete_verb this note", "@delete_verb that note", "@delete_verb [the] current note", "@delete_verb [the] recent note", "@delete_verb it"])
                .arguments(&[("id", "this")])
                .reply("Note {result.note.id} deleted."),
        )
        .command(
            CommandBuilder::new("note_delete_last_edited", "notes_delete")
                .patterns(&["@delete_verb [the] last @edit_word note", "@delete_verb [the] note I @edit_word last", "@delete_verb [the] note I last @edit_word"])
                .arguments(&[("id", "last-edited")])
                .reply("Note {result.note.id} deleted."),
        )
        .command(
            CommandBuilder::new("note_delete_last", "notes_delete")
                .patterns(&["@delete_verb @last_note"])
                .arguments(&[("id", "last")])
                .reply("Note {result.note.id} deleted."),
        )
        .command(
            CommandBuilder::new("note_delete", "notes_delete")
                .patterns(&["@delete_verb @opt_article note", "@delete_verb notes {id:rest}", "@delete_verb [the] notes {id:rest}", "@delete_verb @opt_article note {id:rest}", "@delete_verb note [number] {id}"])
                .arguments(&[("id", "{id|}")])
                .reply("Note {result.note.id} deleted."),
        )
        .build()
}

pub const BUILTIN_TIME_ID: &str = "time";
pub fn time_template() -> RulePack {
    RulePackBuilder::new(1, "en")
        .lexicon("question_word", &["what", "which"])
        .macro_("time_question", "what [is] [the] time")
        .macro_("time_relative_question", "what [is|was] [the] time")
        .macro_("date_question", "@question_word [is|was] [the] date")
        .macro_("date_will", "@question_word will [the] date [be]")
        .macro_("date_whats", "what's the date")
        .macro_("date_what", "@question_word date")
        .macro_("date_day", "@question_word day [is] [it]")
        .macro_("date_day_what", "@question_word [is|was] [the] day")
        .macro_(
            "date_day_of_week",
            "@question_word day of [the] week [is] [it]",
        )
        .macro_("date_plain", "date")
        .macro_("date_tell", "tell me [the] date")
        .macro_("date_current", "current date")
        .command(
            CommandBuilder::new("time", "system_time")
                .patterns(&[
                    "@time_question [is] [it] [now]",
                    "what's the time [now]",
                    "what time is it [now]",
                    "tell me [the] time [now]",
                    "current time [now]",
                    "time [now]",
                ])
                .reply("It is {result.time}."),
        )
        .command(
            CommandBuilder::new("time_relative", "system_time")
                .patterns(&[
                    "@time_relative_question {when:time_offset}",
                    "what's the time {when:time_offset}",
                    "what time {when:time_offset}",
                    "tell me [the] time {when:time_offset}",
                    "current time {when:time_offset}",
                    "time {when:time_offset}",
                ])
                .arguments(&[("when", "{when}")])
                .reply("It is {result.time}."),
        )
        .command(
            CommandBuilder::new("date", "system_date")
                .patterns(&[
                    "@date_question [is] [it] [now|today]",
                    "what [is] [the] date [now|today] [will] [be]",
                    "what's the date [now|today]",
                    "what's today's date",
                    "what date is it [now|today]",
                    "what date is today",
                    "what day is [it] [today]",
                    "what day [is] [it] [today]",
                    "today's date",
                    "current date",
                ])
                .reply("{result.label} {result.verb} {result.date}."),
        )
        .command(
            CommandBuilder::new("date_relative", "system_date")
                .patterns(&[
                    "what's {when:date} s date",
                    "@date_question {when:date}",
                    "@date_will {when:date}",
                    "@date_whats {when:date}",
                    "@date_what {when:date}",
                    "@date_day {when:date}",
                    "@date_day_what {when:date}",
                    "@date_day_of_week {when:date}",
                    "@date_plain {when:date}",
                    "@date_tell {when:date}",
                    "@date_current {when:date}",
                    "what's {when:rest} s date",
                    "@date_question {when:rest}",
                    "@date_will {when:rest}",
                    "@date_whats {when:rest}",
                    "@date_what {when:rest}",
                    "@date_day {when:rest}",
                    "@date_day_what {when:rest}",
                    "@date_day_of_week {when:rest}",
                    "@date_plain {when:rest}",
                    "@date_tell {when:rest}",
                    "@date_current {when:rest}",
                ])
                .arguments(&[("when", "{when}")])
                .reply("{result.label} {result.verb} {result.date}."),
        )
        .build()
}

pub const BUILTIN_HELLO_ID: &str = "hello-example";
pub const HELLO_COMMAND: &str = "hello";
pub const HELLO_ACTION: &str = "hello_greet";

const HELLO_GREETINGS: &[&str] = &["say hello", "hello", "greet"];
const HELLO_PATTERNS: &[&str] = &[
    "@greeting",
    "@greeting {name:rest}",
    "@greeting [to {name:rest}]",
];

pub fn hello_example_template() -> RulePack {
    RulePackBuilder::new(1, "en")
        .lexicon("greeting", HELLO_GREETINGS)
        .command(
            CommandBuilder::new(HELLO_COMMAND, HELLO_ACTION)
                .patterns(HELLO_PATTERNS)
                .arguments(&[("name", "{name|world}")])
                .reply("{result.message}"),
        )
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_builtin_templates_compile_and_match() {
        let hello_toml =
            include_str!("../../../examples/wasm-extension-example/package/commands.en.toml");
        let hello_parsed: RulePack = toml::from_str(hello_toml).unwrap();
        assert_eq!(
            serde_json::to_value(hello_example_template()).unwrap(),
            serde_json::to_value(&hello_parsed).unwrap()
        );
        for (template, sample) in [
            (timers_template(), "set a timer for 5 minutes"),
            (notes_template(), "add milk to the last note"),
            (time_template(), "what date in a week"),
            (hello_example_template(), "greet Alice"),
        ] {
            let source = toml::to_string(&template).unwrap();
            let reparsed: RulePack = toml::from_str(&source).unwrap();
            assert_eq!(
                serde_json::to_value(&template).unwrap(),
                serde_json::to_value(&reparsed).unwrap()
            );
            let compiled = crate::CompiledRules::from_source(&source).unwrap();
            assert!(
                compiled.find_match(sample).is_some(),
                "template should match `{sample}`"
            );
        }
    }
}
