use std::env;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("metadata.json"));
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let metadata = native_example_plugin::metadata();
    fs::write(&out, serde_json::to_string_pretty(&metadata)?)?;
    println!("wrote {}", out.display());
    Ok(())
}
