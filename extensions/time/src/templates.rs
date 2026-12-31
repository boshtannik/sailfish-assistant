use assistant_extension_sdk::{CommandBuilder, RulePackBuilder, RulePackSpec};

#[allow(dead_code)]
pub const BUILTIN_TIME_ID: &str = "time";
pub fn time_template() -> RulePackSpec {
    RulePackBuilder::new(1, "en")
        .macro_("time_question", "what [is] [the] time")
        .macro_("time_relative_question", "what @copula_singular [the] time")
        .macro_("date_question", "@wh_choice @copula_singular [the] date")
        .macro_("date_will", "@wh_choice will [the] date [be]")
        .macro_("date_whats", "what's the date")
        .macro_("date_what", "@wh_choice date")
        .macro_("date_day", "@wh_choice day [is] [it]")
        .macro_("date_day_what", "@wh_choice @copula_singular [the] day")
        .macro_("date_day_of_week", "@wh_choice day of [the] week [is] [it]")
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
                    "@date_question [is] [it] @time_now",
                    "what [is] [the] date @time_now [will] [be]",
                    "what's the date @time_now",
                    "what's today's date",
                    "what date is it @time_now",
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
