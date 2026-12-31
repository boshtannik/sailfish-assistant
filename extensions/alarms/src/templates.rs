use assistant_extension_sdk::{
    inanimate_number, CommandBuilder, Number, RulePackBuilder, RulePackSpec,
};

#[allow(dead_code)]
pub const BUILTIN_ALARMS_ID: &str = "alarms";
pub const WAKE_UP: &str = "wake_up";
pub const ALARM_LIST: &str = "alarm_list";
pub const ALARM_CANCEL_CURRENT: &str = "alarm_cancel_current";
pub const ALARM_CANCEL: &str = "alarm_cancel";
pub const ALARM_GET: &str = "alarm_get";

pub const ACTION_ALARMS_WAKE: &str = "alarms_wake";
pub const ACTION_ALARMS_LIST: &str = "alarms_list";
pub const ACTION_ALARMS_CANCEL: &str = "alarms_cancel";
pub const ACTION_ALARMS_GET: &str = "alarms_get";

const ALARM_PHRASES: &[&str] = &[
    "wake me up",
    "wake me",
    "wake up",
    "wakeup",
    "set [@article] alarm",
    "set me [@article] alarm",
    "set [@article] wake up alarm",
    "set me [@article] wake up alarm",
    "set [@article] wakeup alarm",
    "set me [@article] wakeup alarm",
    "alarm",
];
const ALARM_NOUNS: &[&str] = &[
    "alarm",
    "alarms",
    "wake up alarm",
    "wake up alarms",
    "wake-up alarm",
    "wake-up alarms",
    "wakeup alarm",
    "wakeup alarms",
];
const ALARM_STATES: &[&str] = &["set", "active", "available", "running", "there"];

const MACRO_ALARM_QUESTION: &str =
    "@wh_choice [did] [@quantifier_all] [@article|@ownership|@demonstrative] @alarm_noun are [@alarm_state]";
const MACRO_ALARM_TITLE: &str = "(@prep_to|@prep_for|@prep_topic) [@article] {title:rest}";

const PATTERNS_WAKE_UP: &[&str] = &[
    "@alarm_phrase [@prep_time] {when:duration} [@alarm_title]",
    "@alarm_phrase [@prep_time] {when:clock} [@alarm_title]",
    "@alarm_phrase [@prep_time] {when:rest}",
];
const PATTERNS_ALARM_LIST: &[&str] = &[
    "alarms",
    "wake up alarms",
    "wake-up alarms",
    "wakeup alarms",
    "@verb_show [me] [@quantifier_all] [@article|@ownership|@demonstrative] @alarm_noun",
    "@quantifier_all [@article|@ownership|@demonstrative] @alarm_noun",
    "(@article|@ownership|@demonstrative) @alarm_noun",
    "@wh_choice are [@quantifier_all] [@article|@ownership|@demonstrative] @alarm_noun",
    "@wh_choice @alarm_noun do i have",
    "@alarm_question",
];
const PATTERNS_ALARM_CANCEL_CURRENT: &[&str] = &[
    "@verb_cancel [@article|@ownership|@demonstrative] @alarm_noun",
    "@alarm_noun @verb_cancel",
];
const PATTERNS_ALARM_CANCEL: &[&str] = &[
    "@verb_cancel [@quantifier_all] [@article|@ownership|@demonstrative] @alarm_noun [number] {id:rest}",
    "@alarm_noun @verb_cancel [number] {id:rest}",
];
const PATTERNS_ALARM_GET: &[&str] = &[
    "@alarm_noun get {id:rest}",
    "@alarm_noun status {id:rest}",
    "@verb_show [me] @alarm_noun [number] {id:rest}",
    "@verb_show [me] [@article|@ownership|@demonstrative] @alarm_noun [number] {id:rest}",
];

const REPLY_MESSAGE: &str = "{result.message}";

pub fn alarms_template() -> RulePackSpec {
    RulePackBuilder::new(1, "en")
        .lexicon("alarm_phrase", ALARM_PHRASES)
        .lexicon("alarm_noun", ALARM_NOUNS)
        .lexicon("alarm_state", ALARM_STATES)
        .macro_("alarm_question", MACRO_ALARM_QUESTION)
        .macro_("alarm_title", MACRO_ALARM_TITLE)
        .feature("alarm", inanimate_number(Number::Singular, true))
        .feature("alarms", inanimate_number(Number::Plural, true))
        .command(
            CommandBuilder::new(WAKE_UP, ACTION_ALARMS_WAKE)
                .patterns(PATTERNS_WAKE_UP)
                .arguments(&[("when", "{when}"), ("title", "{title|Wake up}")])
                .reply(REPLY_MESSAGE),
        )
        .command(
            CommandBuilder::new(ALARM_LIST, ACTION_ALARMS_LIST)
                .patterns(PATTERNS_ALARM_LIST)
                .reply(REPLY_MESSAGE),
        )
        .command(
            CommandBuilder::new(ALARM_CANCEL_CURRENT, ACTION_ALARMS_CANCEL)
                .patterns(PATTERNS_ALARM_CANCEL_CURRENT)
                .reply(REPLY_MESSAGE),
        )
        .command(
            CommandBuilder::new(ALARM_CANCEL, ACTION_ALARMS_CANCEL)
                .patterns(PATTERNS_ALARM_CANCEL)
                .arguments(&[("id", "{id}")])
                .reply(REPLY_MESSAGE),
        )
        .command(
            CommandBuilder::new(ALARM_GET, ACTION_ALARMS_GET)
                .patterns(PATTERNS_ALARM_GET)
                .arguments(&[("id", "{id}")])
                .reply(REPLY_MESSAGE),
        )
        .build()
}
