use std::path::Path;
use std::process::ExitCode;

use assistant_extensions::{
    check_extension_dir, check_rules_source, rules_ast, CompiledRules, RULE_LANGUAGE_VERSION,
};
use serde_json::json;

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
        return ExitCode::SUCCESS;
    }
    if args[0] == "ast" {
        let json_errors = args.iter().any(|arg| arg == "--json");
        let compact = args.iter().any(|arg| arg == "--compact");
        let Some(path) = args[1..].iter().find(|arg| !arg.starts_with("--")) else {
            eprintln!("rulesc: `ast` needs a commands.en.toml file");
            return ExitCode::from(2);
        };
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) => {
                print_error(json_errors, path, &format!("read file: {error}"));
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
        eprintln!("rulesc: `check` needs a commands.en.toml file or extension directory");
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
                            "OK extension {} v{} (runtime={}, commands={}, patterns={}, lexicons={}, macros={}, actions={:?}, wasm={})",
                            check.id,
                            check.version,
                            check.runtime,
                            check.commands,
                            check.patterns,
                            check.lexicons,
                            check.macros,
                            check.actions,
                            check.has_wasm
                        );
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
                                "OK rules (language_version={}, locale={}, lexicons={}, macros={}, commands={}, patterns={})",
                                check.language_version,
                                check.locale,
                                check.lexicons,
                                check.macros,
                                check.commands,
                                check.patterns
                            );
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

fn run_match(args: &[String]) -> ExitCode {
    let json_output = args.iter().any(|arg| arg == "--json");
    let exact_only = args.iter().any(|arg| arg == "--exact-only");
    let positional: Vec<&String> = args[1..]
        .iter()
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    let Some(source_path) = positional.first() else {
        eprintln!("rulesc: `match` needs a rules file or extension directory");
        return ExitCode::from(2);
    };
    let path = Path::new(source_path.as_str());
    if path.is_dir() {
        let rules_file = path.join("commands.en.toml");
        if !rules_file.is_file() {
            eprintln!("rulesc: {} has no commands.en.toml", path.display());
            return ExitCode::from(2);
        }
        return run_match_with_path(&rules_file, &positional[1..], json_output, exact_only);
    }
    run_match_with_path(path, &positional[1..], json_output, exact_only)
}

fn run_match_with_path(
    path: &Path,
    sentence_args: &[&String],
    json_output: bool,
    exact_only: bool,
) -> ExitCode {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            print_error(
                json_output,
                &path.display().to_string(),
                &format!("read file: {error}"),
            );
            return ExitCode::from(1);
        }
    };
    let compiled = match CompiledRules::from_source(&source) {
        Ok(compiled) => compiled,
        Err(error) => {
            print_error(json_output, &path.display().to_string(), &error);
            return ExitCode::from(1);
        }
    };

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
            compiled.find_exact(sentence)
        } else {
            compiled.find_match(sentence)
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
                }),
                None => json!({ "input": sentence, "matched": false }),
            });
        } else {
            match &matched {
                Some(hit) => {
                    let kind = if hit.approximate { "fuzzy" } else { "exact" };
                    println!(
                        "MATCH [{kind} {:.0}%] {sentence} -> command={} action={} captures={:?}",
                        hit.confidence * 100.0,
                        hit.command,
                        hit.action,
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
           rulesc check [--json] <commands.en.toml | extension-dir> [...]\n  \
           rulesc ast [--compact] [--json] <commands.en.toml>\n  \
           rulesc language\n  \
           rulesc --version\n\n\
         `check` validates a standalone rules file or a full extension directory\n\
         with the same compiler/isolation policy used by the app on install/load.\n\
         `ast` prints the expanded JSON AST (lexicons/macros resolved)."
    );
}
