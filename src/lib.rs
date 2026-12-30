pub mod access;
pub mod aircraft;
pub mod emergencies;
pub mod feed;
pub mod gain;
pub mod history;
pub mod launcher;
pub mod log;
pub mod lookup;
pub mod map;
pub mod presence;
pub mod radio;
pub mod receiver;
pub mod settings;
pub mod spectrum;
pub mod station;
pub mod ships;
pub mod ui;

#[cfg(test)]
mod tests {
    /// The names of the downloads include the version, so the documents must change with it.
    #[test]
    fn documents_name_the_current_downloads() {
        let version = env!("CARGO_PKG_VERSION");
        for file in ["README.md", "docs/release-notes.md", "docs/user-guide/Plane and Ship Tracker User Guide.md"] {
            let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
            for system in ["macos", "windows-x64", "linux-x86_64", "raspberry-pi"] {
                let ending = if system.contains("macos") || system.contains("windows") { ".zip" } else { ".tar.gz" };
                let current = format!("plane-ship-tracker-{system}-v{version}{ending}");
                assert!(text.contains(&current), "{file} does not mention {current}");
                let any = format!("plane-ship-tracker-{system}-v");
                assert_eq!(text.matches(&any).count(), text.matches(&current).count(), "{file} names an old download");
            }
        }
    }
}
