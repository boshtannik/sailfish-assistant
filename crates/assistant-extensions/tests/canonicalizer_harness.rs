//! Usage-log harness for the optional canonicalizer fallback.
//!
//! These tests exercise the confidence-gated path with a scripted fake
//! canonicalizer so they stay fast and deterministic on CPU-only machines.
//! The same harness can later be reused with `QwenCanonicalizer` when the
//! `qwen-canonicalizer` feature is enabled.

use std::path::Path;
use std::sync::{Arc, Mutex};

use assistant_capabilities::{NotesStore, TimerStore};
use assistant_extensions::canonicalizer::{CanonicalizeRequest, Canonicalizer};
use assistant_extensions::ExtensionRuntime;
use tempfile::tempdir;

type Handler = Box<dyn FnMut(&str) -> Result<Option<String>, String> + Send>;

struct ScriptedCanonicalizer {
    calls: Arc<Mutex<Vec<CanonicalizeRequest>>>,
    handler: Handler,
}

impl Canonicalizer for ScriptedCanonicalizer {
    fn canonicalize(&mut self, request: &CanonicalizeRequest) -> Result<Option<String>, String> {
        self.calls.lock().unwrap().push(request.clone());
        (self.handler)(&request.input)
    }
}

fn runtime(dir: &Path) -> ExtensionRuntime {
    let notes = NotesStore::open(dir.join("notes.sqlite")).unwrap();
    ExtensionRuntime::load(
        Arc::new(Mutex::new(TimerStore::new())),
        Arc::new(Mutex::new(notes)),
        &dir.join("extensions"),
    )
}

fn usage_log_rewrite(input: &str) -> Result<Option<String>, String> {
    let rewrite = match input {
        "Stop late this timer." => Some("stop the timer"),
        "delete the other timer." => Some("delete the timer"),
        "Great timer for 3 minutes." => Some("set a timer for 3 minutes"),
        "could you act as my alarm clock in half an hour to drink coffee" => {
            Some("wake me up in 30 minutes to drink coffee")
        }
        "put down a memo to buy oat milk" => Some("write a note to buy oat milk"),
        _ => None,
    };
    Ok(rewrite.map(str::to_string))
}

#[test]
fn usage_log_harness_rewrites_common_low_confidence_failures() {
    let dir = tempdir().unwrap();
    let mut runtime = runtime(dir.path());
    let calls = Arc::new(Mutex::new(Vec::new()));
    runtime.set_canonicalizer(Box::new(ScriptedCanonicalizer {
        calls: calls.clone(),
        handler: Box::new(usage_log_rewrite),
    }));

    // Exact commands must never call the canonicalizer.
    let exact = runtime.handle_text("set a timer for 5 minutes").unwrap();
    assert_eq!(exact.reply, "Timer set for 5 minutes.");
    assert!(calls.lock().unwrap().is_empty());

    // “Stop late this timer.” used to be an 86% approximation asking yes/no.
    let stopped = runtime.handle_text("Stop late this timer.").unwrap();
    assert_eq!(stopped.reply, "Timer cancelled: timer for 5 minutes.");
    assert_eq!(calls.lock().unwrap().len(), 1);

    // “delete the other timer.” used to ask for clarification; with one active
    // timer the canonicalized sentence resolves it.
    runtime
        .handle_text("set a timer for 5 minutes to tea")
        .unwrap();
    let deleted = runtime.handle_text("delete the other timer.").unwrap();
    assert_eq!(deleted.reply, "Timer cancelled: \"tea\" (5 minutes).");

    // “Great timer for 3 minutes.” used to ask an 80% confirmation question.
    let timer = runtime.handle_text("Great timer for 3 minutes.").unwrap();
    assert_eq!(timer.reply, "Timer set for 3 minutes.");

    // Indirect alarm wording with a title resolves to a real 30 minute alarm.
    let alarm = runtime
        .handle_text("could you act as my alarm clock in half an hour to drink coffee")
        .unwrap();
    assert!(
        alarm
            .reply
            .contains("Wake-up alarm \"drink coffee\" set for "),
        "{alarm:?}"
    );
    assert!(alarm.reply.contains("(in 30 minutes)"), "{alarm:?}");

    // Indirect note wording resolves to note creation.
    let note = runtime
        .handle_text("put down a memo to buy oat milk")
        .unwrap();
    assert_eq!(note.reply, "Note created: \"buy oat milk\".");

    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 5);
    // The prompt sent to the model is compact and carries live context plus
    // retrieved canonical examples.
    let last = calls.last().unwrap();
    assert!(last.examples.len() <= 5);
    assert!(!last.examples.is_empty());
    assert!(last.render_user_prompt().contains("ALLOWED COMMANDS:"));
    assert!(last.render_user_prompt().contains("USER:\nput down a memo"));
    let context = last.context.join("\n");
    assert!(context.contains("Active timers:"), "{context}");
    assert!(context.contains("Active alarms:"), "{context}");
}
