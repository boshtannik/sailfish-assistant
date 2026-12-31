use assistant_extension_sdk::{
    inanimate_number, CommandBuilder, Number, RulePackBuilder, RulePackSpec,
};

#[allow(dead_code)]
pub const BUILTIN_NOTES_ID: &str = "notes";
pub fn notes_template() -> RulePackSpec {
    RulePackBuilder::new(1, "en")
        .lexicon(
            "create_verb",
            &["write", "create", "make", "save", "add", "take"],
        )
        .lexicon("down_verb", &["write", "jot"])
        .lexicon("append_verb", &["add", "append"])
        .lexicon("append_only", &["append"])
        .lexicon("extend_verb", &["extend", "add", "append"])
        .lexicon("read_verb", &["read", "show", "speak", "open", "play"])
        .lexicon("read_id_verb", &["read", "read out", "open"])
        .lexicon("search_verb", &["search", "find"])
        .lexicon("delete_verb", &["@verb_remove", "delay", "clear"])
        .lexicon("article", &["a", "an", "the", "my"])
        .lexicon("article_no_my", &["a", "an", "the"])
        .lexicon("last_word", &["last", "latest", "newest"])
        .lexicon("content_word", &["line", "text", "paragraph", "item"])
        .lexicon("edit_word", &["edited", "changed", "updated"])
        .lexicon("note_plural", &["note", "notes"])
        .lexicon("todo_phrase", &["to do", "todo"])
        .lexicon("object_ref", &["it", "this", "that"])
        .lexicon("create_filler", &["that", "this", "there", "it", "down", "in it"])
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
                .patterns(&[
                    "@create_verb @opt_article_no_my [new] note [and] [write] [@create_filler] [@prep_to|@prep_topic|@demonstrative_singular] {body:rest}",
                    "note new {body:rest}",
                    "new note {body:rest}",
                    "remember [@prep_topic|@demonstrative_singular] {body:rest}",
                    "note [@prep_topic|@demonstrative_singular] {body:rest}",
                    "@down_verb down {body:rest}",
                    "@down_verb @prep_to {body:rest}",
                    "@down_verb @prep_topic {body:rest}",
                ])
                .arguments(&[("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_create_missing", "notes_create")
                .patterns(&["@create_verb @opt_article_no_my [new] note", "remember", "@down_verb down", "note"])
                .arguments(&[("body", "{body|}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_create_todo", "notes_create")
                .patterns(&["@create_verb [@article] @todo_phrase list"])
                .arguments(&[("body", "To-do list")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_list", "notes_list")
                .patterns(&["notes", "list notes", "list my notes", "show notes", "show my notes", "show all notes", "my notes", "all notes"])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_search", "notes_search")
                .patterns(&[
                    "@search_verb [@ownership] @note_plural @prep_search {query:rest}",
                    "@search_verb [@ownership] @note_plural {query:rest}",
                    "look @prep_search [@ownership] @note_plural {query:rest}",
                    "show [@ownership] @note_plural @prep_search {query:rest}",
                    "@note_plural search {query:rest}",
                    "@note_plural @prep_search {query:rest}",
                ])
                .reply("{result.message}")
                .arguments(&[("query", "{query}")]),
        )
        .command(
            CommandBuilder::new("note_get", "notes_get")
                .patterns(&["note get {id:rest}", "get note {id:rest}", "show [me] note {id:rest}", "@read_id_verb note [number] {id:rest}"])
                .reply("{result.message}")
                .arguments(&[("id", "{id}")]),
        )
        .command(
            CommandBuilder::new("note_read_latest", "notes_read_latest")
                .patterns(&[
                    "@read_verb [out] [me] @opt_article @last_word note",
                    "@read_verb [out] [me] @opt_article note",
                    "what is @opt_article @last_word note",
                    "what's @opt_article @last_word note",
                ])
                .reply("{result.note.body}"),
        )
        .command(
            CommandBuilder::new("note_append_unspecified", "notes_append")
                .patterns(&[
                    "@append_only @opt_article note @prep_with @opt_article_no_my {body:rest}",
                    "@append_only [@object_ref] @prep_to @opt_article note [@prep_to|@prep_topic|@demonstrative_singular] @opt_article_no_my {body:rest}",
                    "@append_only @opt_article note [and] [write] [@create_filler] [@prep_to|@prep_topic|@demonstrative_singular] @opt_article_no_my {body:rest}",
                ])
                .arguments(&[("id", "{id|}"), ("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_append_by_title", "notes_append")
                .patterns(&["@append_verb @prep_to {id:rest} @prep_to {body:rest}"])
                .arguments(&[("id", "{id}"), ("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_append_by_id", "notes_append")
                .patterns(&[
                    "@append_verb {body:rest} @prep_to @opt_article note {id:rest}",
                    "@extend_verb @opt_article note {id:digits} @prep_with {body:rest}",
                    "@append_verb @opt_article note {id:digits} [@prep_to|@prep_with] {body:rest}",
                    "@append_verb [@prep_to] @opt_article note {id:digits} {body:rest}",
                    "@append_verb @content_prefix [@prep_to] @opt_article note {id:digits} {body:rest}",
                    "@append_verb @content_prefix {body:rest} [@prep_to] @opt_article note {id:digits}",
                ])
                .arguments(&[("id", "{id}"), ("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_append_latest", "notes_append_latest")
                .patterns(&[
                    "@append_verb {body:rest} @prep_to @last_note",
                    "@extend_verb @last_note @prep_with {body:rest}",
                    "@append_verb @last_note [@prep_to|@prep_with] {body:rest}",
                    "@append_verb [@prep_to] @last_note {body:rest}",
                    "@append_verb @content_prefix [@prep_to] @last_note {body:rest}",
                    "@append_verb @content_prefix {body:rest} [@prep_to] @last_note",
                ])
                .arguments(&[("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_append_context", "notes_append")
                .patterns(&[
                    "@append_verb @demonstrative_singular note [@prep_to|@prep_with] {body:rest}",
                    "@extend_verb @demonstrative_singular note @prep_with {body:rest}",
                    "@append_verb [@prep_to] @demonstrative_singular note [@prep_to|@prep_with] {body:rest}",
                    "@append_verb @content_prefix [@prep_to] @demonstrative_singular note {body:rest}",
                    "@append_verb @opt_article @recent note [@prep_to|@prep_with] {body:rest}",
                    "@append_verb [@prep_to] [the] @recent note [@prep_to|@prep_with] {body:rest}",
                ])
                .arguments(&[("id", "this"), ("body", "{body}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_remove_text", "notes_remove_text")
                .patterns(&["@delete_verb {text:rest} from @opt_article note {id:digits}", "@delete_verb [the] @content_word {text:rest} from @opt_article note {id:digits}"])
                .arguments(&[("id", "{id}"), ("text", "{text}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_remove_text_latest", "notes_remove_text")
                .patterns(&["@delete_verb {text:rest} from @last_note", "@delete_verb [the] @content_word {text:rest} from @last_note"])
                .arguments(&[("id", "last"), ("text", "{text}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_remove_text_context", "notes_remove_text")
                .patterns(&[
                    "@delete_verb {text:rest} from @demonstrative_singular note",
                    "@delete_verb [the] @content_word {text:rest} from @demonstrative_singular note",
                    "@delete_verb {text:rest} from [the] @recent note",
                    "@delete_verb [the] @content_word {text:rest} from [the] @recent note",
                ])
                .arguments(&[("id", "this"), ("text", "{text}")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_delete_this", "notes_delete")
                .patterns(&[
                    "@delete_verb @demonstrative_singular note",
                    "@delete_verb [@article] @recent note",
                    "@delete_verb it",
                ])
                .arguments(&[("id", "this")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_delete_last_edited", "notes_delete")
                .patterns(&["@delete_verb [the] last @edit_word note", "@delete_verb [the] note I @edit_word last", "@delete_verb [the] note I last @edit_word"])
                .arguments(&[("id", "last-edited")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_delete_last", "notes_delete")
                .patterns(&["@delete_verb @last_note"])
                .arguments(&[("id", "last")])
                .reply("{result.message}"),
        )
        .command(
            CommandBuilder::new("note_delete", "notes_delete")
                .patterns(&["@delete_verb @opt_article note", "@delete_verb notes {id:rest}", "@delete_verb [the] notes {id:rest}", "@delete_verb @opt_article note {id:rest}", "@delete_verb note [number] {id}", "@delete_verb [@article] {id:rest} list"])
                .arguments(&[("id", "{id|}")])
                .reply("{result.message}"),
        )
        .build()
}
