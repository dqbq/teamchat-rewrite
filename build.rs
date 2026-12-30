use std::path::Path;

fn count_rs_lines(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += count_rs_lines(&path);
        } else if path.extension().is_some_and(|e| e == "rs") {
            if let Ok(text) = std::fs::read_to_string(&path) {
                total += text.lines().count() as u64;
            }
        }
    }
    total
}

fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/schema");
    println!("cargo::rerun-if-changed=src");
    // Owner line gate stamp: Rust lines under src/, counted at
    // build time so the owner-only mega dashboard reports the
    // exact binary's size, never a hand-typed number.
    let lines = count_rs_lines(Path::new("src"));
    println!("cargo::rustc-env=TEAMCHAT_RS_LINES={lines}");
}
