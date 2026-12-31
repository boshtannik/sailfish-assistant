//! Contained Qwen 0.5B canonicalizer probe.
//!
//! Build: `cargo run -p assistant-extensions --features qwen-canonicalizer \
//!   --bin canonicalizer-probe -- --model /path/to/qwen.gguf "your sentence"`
//!
//! The probe loads the normal bundled extensions into a temporary extension
//! directory, attaches `QwenCanonicalizer`, and runs the exact runtime
//! confidence-gated canonicalizer fallback used by the GUI.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use assistant_capabilities::{NotesStore, TimerStore};
use assistant_extensions::canonicalizer::qwen::QwenCanonicalizer;
use assistant_extensions::ExtensionRuntime;

fn usage() -> ! {
    eprintln!(
        "usage: canonicalizer-probe --model PATH [--extensions DIR] [--n-ctx N] [--max-tokens N] [SENTENCE...]\n\
         If no sentence arguments are given, reads one sentence per stdin line."
    );
    std::process::exit(2);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut model_path: Option<PathBuf> = None;
    let mut extensions_dir: Option<PathBuf> = None;
    let mut n_ctx = 1024usize;
    let mut max_tokens = 32usize;
    let mut sentences = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--model" => {
                model_path = Some(PathBuf::from(args.next().unwrap_or_else(|| usage())));
            }
            "--extensions" => {
                extensions_dir = Some(PathBuf::from(args.next().unwrap_or_else(|| usage())));
            }
            "--n-ctx" => {
                n_ctx = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_else(|| usage());
            }
            "--max-tokens" => {
                max_tokens = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_else(|| usage());
            }
            "-h" | "--help" => usage(),
            other => sentences.push(other.to_string()),
        }
    }
    let Some(model_path) = model_path else {
        usage();
    };
    let canonicalizer =
        match QwenCanonicalizer::from_gguf_with_limits(model_path, n_ctx, max_tokens) {
            Ok(canonicalizer) => canonicalizer,
            Err(error) => {
                eprintln!("failed to load canonicalizer model: {error}");
                std::process::exit(1);
            }
        };
    if sentences.is_empty() {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        for line in stdin.lock().lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if !line.is_empty() {
                sentences.push(line);
            }
        }
    }
    if sentences.is_empty() {
        usage();
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "sa-canonicalizer-probe-{}-{stamp}",
        std::process::id()
    ));
    let extensions_dir = extensions_dir.unwrap_or_else(|| temp_dir.join("extensions"));
    let notes_path = temp_dir.join("notes.sqlite");
    let notes = match NotesStore::open(&notes_path) {
        Ok(notes) => notes,
        Err(error) => {
            eprintln!("failed to open probe notes db: {error}");
            std::process::exit(1);
        }
    };
    let timers = Arc::new(Mutex::new(TimerStore::new()));
    let notes = Arc::new(Mutex::new(notes));
    let mut runtime = ExtensionRuntime::load(timers, notes, &extensions_dir);
    runtime.set_canonicalizer(Box::new(canonicalizer));
    eprintln!(
        "canonicalizer-probe: {} extensions loaded from {}",
        runtime.summaries().len(),
        extensions_dir.display()
    );
    for sentence in sentences {
        let started = Instant::now();
        match runtime.handle_text(&sentence) {
            Ok(result) => {
                println!("> {sentence}");
                println!(
                    "  {} ({:.0} ms){}",
                    result.reply,
                    started.elapsed().as_secs_f64() * 1000.0,
                    result
                        .trace
                        .as_ref()
                        .map(|trace| format!(" [action={}]", trace.name))
                        .unwrap_or_default()
                );
            }
            Err(error) => println!("> {sentence}\n  error: {error}"),
        }
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
}
