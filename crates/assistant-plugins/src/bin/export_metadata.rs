use std::env;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/metadata"));
    fs::create_dir_all(&out_dir)?;
    for metadata in assistant_plugins::builtin_metadata() {
        let path = out_dir.join(format!("{}.json", metadata.manifest.id));
        fs::write(&path, serde_json::to_string_pretty(&metadata)?)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
