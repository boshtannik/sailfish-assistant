use assistant_extension_sdk::{CommandBuilder, RulePackBuilder, RulePackSpec};

#[allow(dead_code)]
pub const BUILTIN_HELLO_ID: &str = "hello-example";
pub const HELLO_COMMAND: &str = "hello";
pub const HELLO_ACTION: &str = "hello_greet";

const HELLO_GREETINGS: &[&str] = &["say hello", "hello", "greet"];
const HELLO_PATTERNS: &[&str] = &[
    "@greeting",
    "@greeting {name:rest}",
    "@greeting [to {name:rest}]",
];

pub fn hello_template() -> RulePackSpec {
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
