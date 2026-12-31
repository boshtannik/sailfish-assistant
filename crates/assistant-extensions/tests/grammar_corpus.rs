use std::collections::BTreeSet;

use assistant_extensions::{
    analyze_grammar, generate_constrained_sentences, CompiledRules, GrammarIssueKind,
};

fn timers_source() -> String {
    extension_timers::template_json()
}

#[test]
fn timer_grammar_regression_corpus() {
    let timers = timers_source();
    let generated = generate_constrained_sentences(&timers).unwrap();
    let valid: BTreeSet<String> = generated.into_iter().map(|item| item.text).collect();

    let accepted = [
        "set a timer for 5 minutes",
        "set a timer for 5 minutes for a tea",
        "show me all the timers",
        "show me the timer",
        "what timers are available",
        "what timers do i have",
        "stop the timer",
        "stop it",
        "timer cancel timed:249",
    ];
    for sentence in accepted {
        assert!(
            valid.contains(sentence),
            "expected accepted generated sentence `{sentence}`"
        );
    }

    let rejected = [
        "set an timer for 5 minutes",
        "set an timer",
        "show an timer",
        "all timer",
        "all a timers",
        "some her timer",
        "what are a timer",
        "what did the timer are",
        "what timers are",
        "set a timer for 5 minutes towards tea",
        "set a timer for 5 minutes regarding a tea",
        "set a timer for 5 minutes into tea",
        "print me the timers",
        "launch a timer for 5 minutes",
        "cancel all timer timed:249",
        "delete every timer number timed:249",
    ];
    for sentence in rejected {
        assert!(
            !valid.contains(sentence),
            "expected rejected generated sentence `{sentence}`"
        );
    }

    let report = analyze_grammar(&timers).unwrap();
    assert_eq!(report.valid_sentences, valid.len());
    assert!(report.raw_sentences > report.valid_sentences);
    for kind in [
        GrammarIssueKind::ArticleAgreement,
        GrammarIssueKind::DeterminerAgreement,
        GrammarIssueKind::AuxiliaryAgreement,
        GrammarIssueKind::AsrRepairQuestion,
        GrammarIssueKind::FramePreposition,
        GrammarIssueKind::FrameVerb,
        GrammarIssueKind::QuantifierTarget,
        GrammarIssueKind::IncompleteSentence,
    ] {
        assert!(
            report.diagnostics.iter().any(|diag| diag.kind == kind),
            "missing diagnostic kind `{kind:?}`"
        );
    }

    // The permissive runtime matcher still accepts tolerant/ASR-repair input;
    // diagnostics do not become hard rejections.
    let compiled = CompiledRules::from_source(&timers).unwrap();
    assert!(compiled.find_match("set an timer for 5 minutes").is_some());
    assert!(compiled.find_match("what did the timer are?").is_some());
    assert!(compiled.find_match("show me all the timers").is_some());
}

fn assert_exact_titled_timer(sentence: &str, expected_title: &str) {
    let compiled = CompiledRules::from_source(&timers_source()).unwrap();
    let matched = compiled
        .find_match(sentence)
        .unwrap_or_else(|| panic!("expected match for `{sentence}`"));
    assert!(!matched.approximate, "`{sentence}` should match exactly");
    assert_eq!(matched.command, "timer_create");
    assert_eq!(
        matched.captures.get("title"),
        Some(&serde_json::json!(expected_title))
    );
    assert_eq!(
        matched.captures.get("duration"),
        Some(&serde_json::json!({"seconds": 300}))
    );
}

#[test]
fn usage_log_titled_timer_before_duration_parses_exactly() {
    assert_exact_titled_timer("set the timer pizza for 5 minutes,", "pizza");
}

#[test]
fn make_me_a_timer_parses_without_title() {
    let compiled = CompiledRules::from_source(&timers_source()).unwrap();
    let matched = compiled
        .find_match("Make me a timer for 20 seconds.")
        .unwrap();
    assert!(!matched.approximate);
    assert_eq!(matched.command, "timer_create");
    assert!(
        !matched.captures.contains_key("title"),
        "{:?}",
        matched.captures
    );
    assert_eq!(
        matched.captures.get("duration"),
        Some(&serde_json::json!({"seconds": 20}))
    );
}

#[test]
fn set_me_a_timer_parses_without_title() {
    let compiled = CompiledRules::from_source(&timers_source()).unwrap();
    let matched = compiled
        .find_match("set me a timer for 20 seconds.")
        .unwrap();
    assert!(!matched.approximate);
    assert_eq!(matched.command, "timer_create");
    assert!(
        !matched.captures.contains_key("title"),
        "{:?}",
        matched.captures
    );
    assert_eq!(
        matched.captures.get("duration"),
        Some(&serde_json::json!({"seconds": 20}))
    );
}

#[test]
fn wake_me_up_with_trailing_title_parses_exactly() {
    let compiled = CompiledRules::from_source(&extension_alarms::template_json()).unwrap();
    let matched = compiled
        .find_match("wake me up in 2 minutes to drink a coffee.")
        .unwrap();
    assert!(!matched.approximate);
    assert_eq!(matched.command, "wake_up");
    assert_eq!(
        matched.captures.get("when"),
        Some(&serde_json::json!({"seconds": 120}))
    );
    assert_eq!(
        matched.captures.get("title"),
        Some(&serde_json::json!("drink a coffee"))
    );
}

#[test]
fn set_me_an_alarm_parses_exactly() {
    let compiled = CompiledRules::from_source(&extension_alarms::template_json()).unwrap();
    let matched = compiled
        .find_match("set me an alarm in 2 minutes.")
        .unwrap();
    assert!(!matched.approximate);
    assert_eq!(matched.command, "wake_up");
    assert!(
        !matched.captures.contains_key("title"),
        "{:?}",
        matched.captures
    );
    assert_eq!(
        matched.captures.get("when"),
        Some(&serde_json::json!({"seconds": 120}))
    );
}

#[test]
fn alarm_grammar_regression_corpus() {
    let alarms = extension_alarms::template_json();
    let generated = generate_constrained_sentences(&alarms).unwrap();
    let valid: BTreeSet<String> = generated.into_iter().map(|item| item.text).collect();

    let accepted = [
        "set an alarm in 5 minutes",
        "wake me up in 5 minutes",
        "show me all the alarms",
        "what alarms are available",
        "stop the alarm",
        "cancel the alarm",
    ];
    for sentence in accepted {
        assert!(
            valid.contains(sentence),
            "expected accepted generated alarm sentence `{sentence}`"
        );
    }

    let rejected = [
        "set a alarm in 5 minutes",
        "wake me up until 6 pm",
        "set alarm on 5 minutes",
    ];
    for sentence in rejected {
        assert!(
            !valid.contains(sentence),
            "expected rejected generated alarm sentence `{sentence}`"
        );
    }

    let compiled = CompiledRules::from_source(&alarms).unwrap();
    assert!(compiled.find_match("wake me up in 5 minutes").is_some());
    assert!(compiled.find_match("show me all the alarms").is_some());
}
