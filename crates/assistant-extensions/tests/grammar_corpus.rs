use std::collections::BTreeSet;

use assistant_extensions::{
    analyze_grammar, generate_constrained_sentences, timers_template, CompiledRules,
    GrammarIssueKind,
};

fn timers_source() -> String {
    toml::to_string(&timers_template()).unwrap()
}

#[test]
fn timer_grammar_regression_corpus() {
    let timers = timers_source();
    let generated = generate_constrained_sentences(&timers).unwrap();
    let valid: BTreeSet<String> = generated.into_iter().map(|item| item.text).collect();

    let accepted = [
        "set a timer for 5 minutes",
        "set a timer for 5 minutes for a tea",
        "set an alarm in 5 minutes",
        "show me all the timers",
        "show me the timer",
        "what timers are available",
        "what timers do i have",
        "stop the timer",
        "stop it",
        "timer cancel timed:249",
        "wake me up in 5 minutes",
    ];
    for sentence in accepted {
        assert!(
            valid.contains(sentence),
            "expected accepted generated sentence `{sentence}`"
        );
    }

    let rejected = [
        "set an timer for 5 minutes",
        "set a alarm in 5 minutes",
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
        "wake me up until 6 pm",
        "set alarm on 5 minutes",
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
