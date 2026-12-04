use std::fs;
use std::io::{self, Read};
use std::path::Path;
use sha2::{Digest, Sha256};

pub fn parse_sha256sums(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = match parts.next() {
            Some(h) => h,
            None => continue,
        };
        let file = match parts.next() {
            Some(f) => f.trim_start_matches('*').trim_start_matches("./"),
            None => continue,
        };
        if file == asset_name
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn compute_file_sha256(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{:02x}", b));
    }
    Ok(hex)
}

pub fn verify_file_sha256(
    path: &Path,
    sums_text: &str,
    asset_name: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let expected = parse_sha256sums(sums_text, asset_name).ok_or_else(|| {
        format!(
            "Checksum entry for '{}' not found in SHA256SUMS.txt",
            asset_name
        )
    })?;
    let actual = compute_file_sha256(path)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 checksum mismatch for '{}': expected {}, got {}",
            asset_name, expected, actual
        )
        .into());
    }
    Ok(actual)
}

pub fn get_asset_name() -> Result<&'static str, String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;

    match (os, arch) {
        ("linux", "x86_64") => Ok("experienced-llms-linux-x86_64-gnu"),
        ("linux", "aarch64") => Ok("experienced-llms-linux-aarch64-gnu"),
        ("windows", "x86_64") => Ok("experienced-llms-windows-x86_64.exe"),
        ("macos", "x86_64") => Ok("experienced-llms-darwin-x86_64"),
        ("macos", "aarch64") => Ok("experienced-llms-darwin-arm64"),
        _ => Err(format!("Unsupported platform/arch: {}-{}", os, arch)),
    }
}

fn normalize_version(v: &str) -> String {
    v.trim_start_matches('v')
        .replace('-', "")
        .replace('.', "")
        .to_lowercase()
}

pub fn check_for_updates(tag: Option<&str>) -> Result<(String, String, String, bool), Box<dyn std::error::Error>> {
    let url = match tag {
        Some(t) => format!(
            "https://api.github.com/repos/developer88/experienced-llms/releases/tags/{}",
            t
        ),
        None => "https://api.github.com/repos/developer88/experienced-llms/releases/latest".to_string(),
    };

    let resp = match ureq::get(&url)
        .set("User-Agent", &format!("experienced-llms/{}", env!("CARGO_PKG_VERSION")))
        .call()
    {
        Ok(r) => r,
        Err(e) => {
            return Err(format!("Failed to connect to GitHub Releases API ({}): {}", url, e).into());
        }
    };

    let json: serde_json::Value = resp.into_json()?;
    let tag_name = json["tag_name"]
        .as_str()
        .ok_or("Missing 'tag_name' in release payload")?
        .trim();

    let clean_remote = tag_name.trim_start_matches('v');
    let current = env!("CARGO_PKG_VERSION");
    let is_newer = normalize_version(clean_remote) != normalize_version(current);

    Ok((current.to_string(), clean_remote.to_string(), tag_name.to_string(), is_newer))
}

pub fn run_self_update(check: bool, auto_yes: bool, tag: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    println!("[+] Checking for updates from GitHub Releases...");
    let (current, remote, tag_name, is_newer) = match check_for_updates(tag) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("[-] Update check failed: {}", e);
            return Err(e);
        }
    };

    println!("  Current version: {}", current);
    println!("  Latest version:  {}", remote);

    if check {
        if is_newer {
            println!("[*] An update is available: {} -> {}", current, remote);
        } else {
            println!("[✓] Experienced LLMs is already up to date.");
        }
        return Ok(());
    }

    if !is_newer && tag.is_none() && !auto_yes {
        println!("[✓] Already up to date (version {}).", current);
        return Ok(());
    }

    let asset_name = get_asset_name().map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    let release_tag = if let Some(t) = tag {
        t.to_string()
    } else {
        tag_name
    };

    let download_url = format!(
        "https://github.com/developer88/experienced-llms/releases/download/{}/{}",
        release_tag, asset_name
    );
    println!("[+] Downloading binary asset from: {}", download_url);

    let current_exe = std::env::current_exe()?;
    let temp_exe = current_exe.with_extension("tmp_download");

    let resp = match ureq::get(&download_url)
        .set("User-Agent", &format!("experienced-llms/{}", current))
        .call()
    {
        Ok(r) => r,
        Err(e) => {
            return Err(format!("Failed to download release asset from {}: {}", download_url, e).into());
        }
    };

    let mut reader = resp.into_reader();
    let mut out_file = fs::File::create(&temp_exe)?;
    io::copy(&mut reader, &mut out_file)?;
    drop(out_file);

    let sums_url = format!(
        "https://github.com/developer88/experienced-llms/releases/download/{}/SHA256SUMS.txt",
        release_tag
    );
    println!("[+] Verifying SHA-256 checksum from: {}", sums_url);
    let sums_resp = match ureq::get(&sums_url)
        .set("User-Agent", &format!("experienced-llms/{}", current))
        .call()
    {
        Ok(r) => r,
        Err(e) => {
            let _ = fs::remove_file(&temp_exe);
            return Err(format!("Failed to download SHA256SUMS.txt from {}: {}", sums_url, e).into());
        }
    };
    let sums_text = match sums_resp.into_string() {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_file(&temp_exe);
            return Err(format!("Failed to read SHA256SUMS.txt: {}", e).into());
        }
    };
    let verified_hash = match verify_file_sha256(&temp_exe, &sums_text, asset_name) {
        Ok(h) => h,
        Err(e) => {
            let _ = fs::remove_file(&temp_exe);
            return Err(e);
        }
    };
    println!("[✓] SHA-256 checksum verified ({})", verified_hash);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp_exe, fs::Permissions::from_mode(0o755));
    }

    #[cfg(windows)]
    {
        let old_exe = current_exe.with_extension("exe.old");
        let _ = fs::remove_file(&old_exe);
        fs::rename(&current_exe, &old_exe)?;
        fs::rename(&temp_exe, &current_exe)?;
    }

    #[cfg(not(windows))]
    {
        fs::rename(&temp_exe, &current_exe)?;
    }

    println!(
        "[✔] Standalone binary updated to version {} at: {}",
        remote,
        current_exe.display()
    );

    println!("[+] Applying post-update migrations and synchronizing assets...");
    let conn = crate::db::get_connection(None)?;
    crate::db::run_migrations(&conn)?;
    crate::config::ensure_template_with_prompt(&crate::config::get_experienced_home(), auto_yes)?;
    crate::integrations::ensure_skill_with_prompt(None, auto_yes)?;
    crate::config::ensure_llm_cmd_with_prompt(auto_yes, None)?;
    let (count, _) = crate::renderer::rebuild_master_experience(None, None)?;
    println!("[✓] Re-rendered active experience ({} active facts).", count);
    println!("==========================================================");
    println!("  [✔] Experienced LLMs updated successfully to {}!", remote);
    println!("==========================================================");

    Ok(())
}
