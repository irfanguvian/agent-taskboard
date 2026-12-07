fn main() {
    let dist = std::path::Path::new("web/dist");
    if !dist.exists() {
        let _ = std::fs::create_dir_all(dist);
    }
    let release = std::env::var("PROFILE")
        .map(|p| p == "release")
        .unwrap_or(false);
    if release && !dist.join("index.html").exists() {
        panic!(
            "web/dist/index.html is missing: run `npm ci && npm run build` in crates/tb/web first"
        );
    }
    println!("cargo:rerun-if-changed=web/dist");
}
