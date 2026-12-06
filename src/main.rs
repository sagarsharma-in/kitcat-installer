use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::process::Command;

const BASE_URL: &str = "https://www.sagarsharma.in/downloads";

fn parse_apps_from_exe_name() -> Vec<String> {
    let exe_path = match env::current_exe() {
        Ok(p) => p,
        Err(_) => return vec![],
    };
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    // Filename format: Kitcat-Setup--konkan-archiver+other-app.exe
    // Also strips browser duplicate suffixes like " (1)"
    let clean = stem.split(" (").next().unwrap_or(stem);
    let Some((_, list_part)) = clean.split_once("--") else {
        return vec![];
    };

    list_part
        .split('+')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect()
}

fn pause_before_exit() {
    print!("\nPress Enter to close...");
    let _ = io::stdout().flush();
    let mut dummy = String::new();
    let _ = io::stdin().read_line(&mut dummy);
}

fn main() {
    println!("==========================================");
    println!("  Kitcat Suites — Multi-App Installer");
    println!("  https://www.sagarsharma.in/apps");
    println!("==========================================\n");

    let apps = parse_apps_from_exe_name();
    if apps.is_empty() {
        eprintln!("No apps specified in installer filename.");
        eprintln!("Download a custom bundle from https://www.sagarsharma.in/apps");
        pause_before_exit();
        return;
    }

    println!("Selected apps ({}): {}\n", apps.len(), apps.join(", "));

    let temp_dir = env::temp_dir().join(format!("kitcat_setup_{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&temp_dir) {
        eprintln!("Failed to create temp folder: {}", e);
        pause_before_exit();
        return;
    }

    let mut failed = Vec::new();

    for (i, slug) in apps.iter().enumerate() {
        println!("[{}/{}] Downloading {}...", i + 1, apps.len(), slug);
        let url = format!("{}/{}/exe", BASE_URL, slug);
        let out_path = temp_dir.join(format!("{}-setup.exe", slug));

        match ureq::get(&url)
            .set("User-Agent", "Kitcat-Suites-Installer/0.1")
            .call()
        {
            Ok(resp) => {
                let mut reader = resp.into_reader();
                match File::create(&out_path).and_then(|mut f| io::copy(&mut reader, &mut f)) {
                    Ok(_) => {
                        println!("[{}/{}] Installing {}...", i + 1, apps.len(), slug);
                        // /S runs NSIS installers silently; remove "/S" if you want the wizard UI
                        let status = Command::new(&out_path).arg("/S").status();
                        match status {
                            Ok(s) if s.success() => {
                                println!("      Done.\n");
                            }
                            Ok(s) => {
                                eprintln!("      Installer exited with status: {}\n", s);
                                failed.push(slug.clone());
                            }
                            Err(e) => {
                                eprintln!("      Failed to launch installer: {}\n", e);
                                failed.push(slug.clone());
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("      Failed to save file: {}\n", e);
                        failed.push(slug.clone());
                    }
                }
            }
            Err(e) => {
                eprintln!("      Download failed: {}\n", e);
                failed.push(slug.clone());
            }
        }
    }

    let _ = fs::remove_dir_all(&temp_dir);

    if failed.is_empty() {
        println!("All selected Kitcat Suites apps have been installed!");
    } else {
        eprintln!("Finished with errors for: {}", failed.join(", "));
    }

    pause_before_exit();
}