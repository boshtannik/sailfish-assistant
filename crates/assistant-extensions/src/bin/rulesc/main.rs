use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use assistant_extensions::trace::{format_report, trace_input_with_provider};
use assistant_extensions::{
    analyze_grammar, check_extension_dir, check_rules_source, compiled_extension_dir,
    extension_template_json, generate_sentences, rules_ast, CompiledRule, CompiledRules,
    GrammarMode, HostPredicateProvider, MIN_RULE_LANGUAGE_VERSION, RULE_LANGUAGE_VERSION,
};
use serde_json::{json, Value};

mod tui;

fn read_template_source(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    if p.is_dir() {
        extension_template_json(p)
    } else {
        std::fs::read_to_string(p).map_err(|error| format!("read file: {error}"))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!(
            "rulesc {} (sailfish-rules language_version {})",
            env!("CARGO_PKG_VERSION"),
            RULE_LANGUAGE_VERSION
        );
        return ExitCode::SUCCESS;
    }
    if args[0] == "language" || args[0] == "version" {
        println!("language_version = {RULE_LANGUAGE_VERSION}");
        println!(
            "supported_language_versions = {MIN_RULE_LANGUAGE_VERSION}..={RULE_LANGUAGE_VERSION}"
        );
        return ExitCode::SUCCESS;
    }
    if args[0] == "ast" {
        let json_errors = args.iter().any(|arg| arg == "--json");
        let compact = args.iter().any(|arg| arg == "--compact");
        let Some(path) = args[1..].iter().find(|arg| !arg.starts_with("--")) else {
            eprintln!("rulesc: `ast` needs a template JSON file or extension directory");
            return ExitCode::from(2);
        };
        let source = match read_template_source(path) {
            Ok(source) => source,
            Err(error) => {
                print_error(json_errors, path, &error);
                return ExitCode::from(1);
            }
        };
        match rules_ast(&source) {
            Ok(ast) => {
                let rendered = if compact {
                    serde_json::to_string(&ast)
                } else {
                    serde_json::to_string_pretty(&ast)
                };
                match rendered {
                    Ok(text) => println!("{text}"),
                    Err(error) => {
                        print_error(json_errors, path, &format!("serialize AST: {error}"));
                        return ExitCode::from(1);
                    }
                }
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                print_error(json_errors, path, &error);
                return ExitCode::from(1);
            }
        }
    }
    if args[0] == "generate" {
        let stats = args.iter().any(|arg| arg == "--stats");
        let permissive = args.iter().any(|arg| arg == "--permissive");
        let mode = if permissive {
            GrammarMode::Permissive
        } else {
            GrammarMode::Strict
        };
        let Some(path) = args[1..].iter().find(|arg| !arg.starts_with("--")) else {
            eprintln!("rulesc: `generate` needs a template JSON file or extension directory");
            return ExitCode::from(2);
        };
        let source = match read_template_source(path) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("ERROR {path}: {error}");
                return ExitCode::from(1);
            }
        };
        match generate_sentences(&source, mode) {
            Ok(sentences) => {
                if stats {
                    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                    for sentence in &sentences {
                        *counts.entry(sentence.command.clone()).or_default() += 1;
                    }
                    for (command, count) in counts {
                        println!("{command} {count}");
                    }
                    println!("total {}", sentences.len());
                } else {
                    for sentence in sentences {
                        println!("{}", sentence.text);
                    }
                }
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                print_error(false, path, &error);
                return ExitCode::from(1);
            }
        }
    }
    if args[0] == "grammar" {
        let json_output = args.iter().any(|arg| arg == "--json");
        let strict = args.iter().any(|arg| arg == "--strict");
        let Some(path) = args[1..].iter().find(|arg| !arg.starts_with("--")) else {
            eprintln!("rulesc: `grammar` needs a template JSON file or extension directory");
            return ExitCode::from(2);
        };
        let source = match read_template_source(path) {
            Ok(source) => source,
            Err(error) => {
                print_error(json_output, path, &error);
                return ExitCode::from(1);
            }
        };
        match analyze_grammar(&source) {
            Ok(report) => {
                if json_output {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    );
                } else {
                    for diagnostic in &report.diagnostics {
                        println!(
                            "WARN [{}] {} pattern `{}`: {} (example: `{}`, {} cases)",
                            serde_json::to_value(diagnostic.kind)
                                .ok()
                                .and_then(|value| value.as_str().map(str::to_string))
                                .unwrap_or_default(),
                            diagnostic.command,
                            diagnostic.pattern,
                            diagnostic.message,
                            diagnostic.example,
                            diagnostic.count
                        );
                    }
                    println!(
                        "SUMMARY raw_sentences={} valid_sentences={} diagnostics={}",
                        report.raw_sentences,
                        report.valid_sentences,
                        report.diagnostics.len()
                    );
                }
                if strict && !report.diagnostics.is_empty() {
                    return ExitCode::from(1);
                }
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                print_error(json_output, path, &error);
                return ExitCode::from(1);
            }
        }
    }
    if args[0] == "trace" || args[0] == "explain" {
        return run_trace(&args);
    }
    if args[0] == "tui" {
        return run_tui(&args);
    }
    if args[0] == "match" {
        return run_match(&args);
    }
    if args[0] != "check" {
        eprintln!("rulesc: unknown command `{}`\n", args[0]);
        print_usage();
        return ExitCode::from(2);
    }
    let json_output = args.iter().any(|arg| arg == "--json");
    let paths: Vec<&String> = args[1..].iter().filter(|arg| *arg != "--json").collect();
    if paths.is_empty() {
        eprintln!("rulesc: `check` needs a template JSON file or extension directory");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in paths {
        let p = Path::new(path);
        if p.is_dir() {
            match check_extension_dir(p) {
                Ok(check) => {
                    if json_output {
                        println!(
                            "{}",
                            json!({ "ok": true, "kind": "extension", "path": path, "check": check })
                        );
                    } else {
                        println!(
                            "OK extension {} v{} (runtime={}, commands={}, patterns={}, lexicons={}, macros={}, definitions={}, guards={}, actions={:?}, wasm={})",
                            check.id,
                            check.version,
                            check.runtime,
                            check.commands,
                            check.patterns,
                            check.lexicons,
                            check.macros,
                            check.definitions,
                            check.guards,
                            check.actions,
                            check.has_wasm
                        );
                        for hint in &check.hints {
                            println!(
                                "HINT [opposites] command `{}` pattern `{}`: {}",
                                hint.command, hint.pattern, hint.message
                            );
                        }
                    }
                }
                Err(error) => {
                    failed = true;
                    print_error(json_output, path, &error);
                }
            }
        } else {
            match std::fs::read_to_string(p) {
                Ok(source) => match check_rules_source(&source) {
                    Ok(check) => {
                        if json_output {
                            println!(
                                "{}",
                                json!({ "ok": true, "kind": "rules", "path": path, "check": check })
                            );
                        } else {
                            println!(
                                "OK rules (language_version={}, locale={}, lexicons={}, macros={}, definitions={}, commands={}, patterns={}, guards={})",
                                check.language_version,
                                check.locale,
                                check.lexicons,
                                check.macros,
                                check.definitions,
                                check.commands,
                                check.patterns,
                                check.guards
                            );
                            for hint in &check.hints {
                                println!(
                                    "HINT [opposites] command `{}` pattern `{}`: {}",
                                    hint.command, hint.pattern, hint.message
                                );
                            }
                        }
                    }
                    Err(error) => {
                        failed = true;
                        print_error(json_output, path, &error);
                    }
                },
                Err(error) => {
                    failed = true;
                    print_error(json_output, path, &format!("read file: {error}"));
                }
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn load_debug_rules(path: &str) -> Result<Vec<CompiledRule>, String> {
    let p = Path::new(path);
    if p.is_dir() {
        Ok(compiled_extension_dir(p)?.rules().to_vec())
    } else {
        let source = std::fs::read_to_string(p).map_err(|error| format!("read file: {error}"))?;
        let label = p
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("template");
        Ok(CompiledRules::from_source_with_label(label, &source)?
            .rules()
            .to_vec())
    }
}

fn run_trace(args: &[String]) -> ExitCode {
    let json_output = args.iter().any(|arg| arg == "--json");
    let mut facts: BTreeMap<String, Value> = BTreeMap::new();
    let mut positionals: Vec<&String> = Vec::new();
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--json" {
            index += 1;
            continue;
        }
        if arg == "--fact" {
            let Some(spec) = args.get(index + 1) else {
                eprintln!("rulesc: `--fact` expects name=value");
                return ExitCode::from(2);
            };
            if let Err(error) = parse_fact(spec, &mut facts) {
                eprintln!("rulesc: {error}");
                return ExitCode::from(2);
            }
            index += 2;
            continue;
        }
        if let Some(spec) = arg.strip_prefix("--fact=") {
            if let Err(error) = parse_fact(spec, &mut facts) {
                eprintln!("rulesc: {error}");
                return ExitCode::from(2);
            }
            index += 1;
            continue;
        }
        if arg == "--help" || arg == "-h" {
            print_usage();
            return ExitCode::SUCCESS;
        }
        if arg.starts_with("--") {
            eprintln!("rulesc: unknown option `{arg}`");
            return ExitCode::from(2);
        }
        positionals.push(arg);
        index += 1;
    }
    let Some(source_path) = positionals.first() else {
        eprintln!("rulesc: `trace` needs a template JSON file or extension directory");
        return ExitCode::from(2);
    };
    let rules = match load_debug_rules(source_path) {
        Ok(rules) => rules,
        Err(error) => {
            print_error(json_output, source_path, &error);
            return ExitCode::from(1);
        }
    };
    let provider = facts.iter().fold(
        HostPredicateProvider::default(),
        |provider, (name, value)| provider.with_fact(name.clone(), value.clone()),
    );
    let sentences: Vec<String> = if positionals.len() > 1 {
        vec![positionals[1..]
            .iter()
            .map(|part| part.as_str())
            .collect::<Vec<_>>()
            .join(" ")]
    } else {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        stdin
            .lock()
            .lines()
            .map_while(Result::ok)
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    };
    if sentences.is_empty() {
        eprintln!("rulesc: `trace` needs a sentence or newline-separated sentences on stdin");
        return ExitCode::from(2);
    }
    for (index, sentence) in sentences.iter().enumerate() {
        let report = trace_input_with_provider(&rules, sentence, &provider);
        if json_output {
            let payload = serde_json::to_value(&report).unwrap_or(Value::Null);
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_default()
            );
        } else {
            if index > 0 {
                println!("\n{}", "─".repeat(72));
            }
            print!("{}", format_report(&report));
        }
    }
    ExitCode::SUCCESS
}

fn run_tui(args: &[String]) -> ExitCode {
    match crate::tui::run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rulesc tui: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_match(args: &[String]) -> ExitCode {
    let json_output = args.iter().any(|arg| arg == "--json");
    let exact_only = args.iter().any(|arg| arg == "--exact-only");
    let mut facts: BTreeMap<String, Value> = BTreeMap::new();
    let mut positionals: Vec<&String> = Vec::new();
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--json" || arg == "--exact-only" {
            index += 1;
            continue;
        }
        if arg == "--fact" {
            let Some(spec) = args.get(index + 1) else {
                eprintln!("rulesc: `--fact` expects name=value");
                return ExitCode::from(2);
            };
            if let Err(error) = parse_fact(spec, &mut facts) {
                eprintln!("rulesc: {error}");
                return ExitCode::from(2);
            }
            index += 2;
            continue;
        }
        if let Some(spec) = arg.strip_prefix("--fact=") {
            if let Err(error) = parse_fact(spec, &mut facts) {
                eprintln!("rulesc: {error}");
                return ExitCode::from(2);
            }
            index += 1;
            continue;
        }
        if arg == "--help" || arg == "-h" {
            print_usage();
            return ExitCode::SUCCESS;
        }
        if arg.starts_with("--") {
            eprintln!("rulesc: unknown option `{arg}`");
            return ExitCode::from(2);
        }
        positionals.push(arg);
        index += 1;
    }
    let Some(source_path) = positionals.first() else {
        eprintln!("rulesc: `match` needs a rules file or extension directory");
        return ExitCode::from(2);
    };
    let path = Path::new(source_path.as_str());
    run_match_with_path(path, &positionals[1..], json_output, exact_only, &facts)
}

fn parse_fact(spec: &str, facts: &mut BTreeMap<String, Value>) -> Result<(), String> {
    let Some((name, raw)) = spec.split_once('=') else {
        return Err(format!("invalid fact `{spec}`: expected name=value"));
    };
    if name.is_empty() {
        return Err(format!("invalid fact `{spec}`: empty name"));
    }
    let value =
        serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_string()));
    facts.insert(name.to_string(), value);
    Ok(())
}

fn run_match_with_path(
    path: &Path,
    sentence_args: &[&String],
    json_output: bool,
    exact_only: bool,
    facts: &BTreeMap<String, Value>,
) -> ExitCode {
    let compiled = if path.is_dir() {
        compiled_extension_dir(path)
    } else {
        std::fs::read_to_string(path)
            .map_err(|error| format!("read file: {error}"))
            .and_then(|source| CompiledRules::from_source(&source))
    };
    let compiled = match compiled {
        Ok(compiled) => compiled,
        Err(error) => {
            print_error(json_output, &path.display().to_string(), &error);
            return ExitCode::from(1);
        }
    };
    let provider = facts.iter().fold(
        HostPredicateProvider::default(),
        |provider, (name, value)| provider.with_fact(name.clone(), value.clone()),
    );

    let sentences: Vec<String> = if !sentence_args.is_empty() {
        vec![sentence_args
            .iter()
            .map(|part| part.as_str())
            .collect::<Vec<_>>()
            .join(" ")]
    } else {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        stdin
            .lock()
            .lines()
            .map_while(Result::ok)
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    };
    if sentences.is_empty() {
        eprintln!("rulesc: `match` needs a sentence or newline-separated sentences on stdin");
        return ExitCode::from(2);
    }

    let mut results = Vec::new();
    let mut all_matched = true;
    for sentence in &sentences {
        let matched = if exact_only {
            compiled.find_exact_with_provider(sentence, &provider)
        } else {
            compiled.find_match_with_provider(sentence, &provider)
        };
        if matched.is_none() {
            all_matched = false;
        }
        if json_output {
            results.push(match &matched {
                Some(hit) => json!({
                    "input": sentence,
                    "matched": true,
                    "command": hit.command,
                    "action": hit.action,
                    "arguments": hit.arguments,
                    "captures": hit.captures,
                    "reply": hit.reply,
                    "score": hit.score,
                    "confidence": hit.confidence,
                    "approximate": hit.approximate,
                    "condition": hit.condition,
                    "condition_error": hit.condition_error,
                    "branch": hit.branch,
                }),
                None => json!({ "input": sentence, "matched": false }),
            });
        } else {
            match &matched {
                Some(hit) => {
                    let kind = if hit.approximate { "fuzzy" } else { "exact" };
                    let guard = if let Some(error) = &hit.condition_error {
                        format!(" guard_error={error:?}")
                    } else if let Some(value) = hit.condition {
                        format!(" guard={value}")
                    } else {
                        String::new()
                    };
                    println!(
                        "MATCH [{kind} {:.0}%] {sentence} -> command={} action={} branch={}{guard} captures={:?}",
                        hit.confidence * 100.0,
                        hit.command,
                        hit.action,
                        hit.branch,
                        hit.captures
                    );
                }
                None => println!("NO MATCH {sentence}"),
            }
        }
    }
    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "rules": path.display().to_string(),
                "exact_only": exact_only,
                "all_matched": all_matched,
                "results": results,
            }))
            .unwrap_or_else(|_| "{}".to_string())
        );
    }
    if all_matched {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn print_error(json_output: bool, path: &str, error: &str) {
    if json_output {
        println!("{}", json!({ "ok": false, "path": path, "error": error }));
    } else {
        eprintln!("ERROR {path}: {error}");
    }
}

fn print_usage() {
    println!(
        "rulesc — Sailfish Rules Language compiler/checker (language_version {RULE_LANGUAGE_VERSION})\n\n\
         USAGE:\n  \
           rulesc check [--json] <template.json | extension-dir> [...]\n  \
           rulesc ast [--compact] [--json] <template.json | extension-dir>\n  \
           rulesc match [--json] [--exact-only] [--fact name=value]... <template.json | extension-dir> [sentence...]\n  \
           rulesc trace [--json] [--fact name=value]... <template.json | extension-dir> [sentence...]\n  \
           rulesc tui [--examples FILE] [--template <template.json|extension-dir>]...\n  \
           rulesc generate [--stats] [--permissive] <template.json | extension-dir>\n  \
           rulesc grammar [--json] [--strict] <template.json | extension-dir>\n  \
           rulesc language\n  \
           rulesc --version\n\n\
         Templates are written in Rust with assistant-extension-sdk builders and\n\
         embedded in extension WASM packages as JSON. A standalone `template.json`\n\
         is the output of `RulePackSpec`/`encode_rules`; `extension-dir` reads the\n\
         template exported by its `extension.wasm` (`rules_json`).\n\
         `check` validates a standalone template JSON file or a full extension\n\
         directory with the same compiler/isolation policy used by the app on\n\
         install/load.\n\
         `ast` prints the expanded JSON AST (lexicons/macros/definitions resolved).\n\
         `match` tests raw sentences/lists and reports branch/guard results;\n\
         `--fact name=value` supplies runtime facts to guard predicates (JSON value\n\
         when valid, otherwise a string).\n\
         `trace` prints the full layer-by-layer AST/group/node match trace with\n\
         per-node weights, ambiguities, candidate ranking and incomplete-sentence\n\
         diagnostics. `tui` opens the interactive debugger over example sentences\n\
         and one or more templates (edit files and press r to reload).\n\
         `generate` expands templates through the constrained grammar filter\n\
         (`--stats` prints per-command counts; `--permissive` disables grammar\n\
         filtering and emits every raw template expansion).\n\
         `grammar` reports non-rejecting grammar warnings/diagnostics for a pack."
    );
}
