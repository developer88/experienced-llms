use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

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
        if file == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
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

pub fn validate_release_tag(tag: &str) -> Result<(), String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return Err("Release tag cannot be empty.".to_string());
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.chars().any(|c| c.is_whitespace())
    {
        return Err(format!(
            "Invalid release tag '{}': must not contain '/', '\\', '..', '?', '#', or whitespace.",
            tag
        ));
    }
    Ok(())
}

pub fn get_asset_name() -> Result<&'static str, String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;

    match (os, arch) {
        ("linux", "x86_64") => {
            #[cfg(target_env = "musl")]
            {
                Ok("experienced-llms-linux-x86_64-musl")
            }
            #[cfg(not(target_env = "musl"))]
            {
                Ok("experienced-llms-linux-x86_64-gnu")
            }
        }
        ("windows", "x86_64") => Ok("experienced-llms-windows-x86_64.exe"),
        ("linux", "aarch64") | ("macos", "x86_64") | ("macos", "aarch64") => Err(format!(
            "Prebuilt release binaries are not currently published for {}-{}. Build from source instead:\n  cargo install --git https://github.com/developer88/experienced-llms --tag v{}",
            os,
            arch,
            env!("CARGO_PKG_VERSION")
        )),
        _ => Err(format!("Unsupported platform/arch: {}-{}", os, arch)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

fn parse_semver(v: &str) -> Option<SemVer> {
    let clean = v.trim().trim_start_matches('v');
    let (core, pre) = match clean.split_once('-') {
        Some((c, p)) => (c, Some(p.to_ascii_lowercase())),
        None => (clean, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        prerelease: pre,
    })
}

pub fn is_version_newer(current: &str, remote: &str) -> bool {
    match (parse_semver(current), parse_semver(remote)) {
        (Some(cur), Some(rem)) => {
            let cur_core = (cur.major, cur.minor, cur.patch);
            let rem_core = (rem.major, rem.minor, rem.patch);
            if rem_core != cur_core {
                return rem_core > cur_core;
            }
            match (&cur.prerelease, &rem.prerelease) {
                (Some(_), None) => true,  // stable > prerelease
                (None, Some(_)) => false, // prerelease < stable
                (Some(c), Some(r)) => r > c,
                (None, None) => false,
            }
        }
        _ => remote.trim_start_matches('v') != current.trim_start_matches('v'),
    }
}

pub fn check_for_updates(
    tag: Option<&str>,
) -> Result<(String, String, String, bool), Box<dyn std::error::Error>> {
    if let Some(t) = tag {
        validate_release_tag(t).map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    }
    let url = match tag {
        Some(t) => format!(
            "https://api.github.com/repos/developer88/experienced-llms/releases/tags/{}",
            t.trim()
        ),
        None => {
            "https://api.github.com/repos/developer88/experienced-llms/releases/latest".to_string()
        }
    };

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(3))
        .timeout_read(std::time::Duration::from_secs(5))
        .build();
    let resp = match agent
        .get(&url)
        .set(
            "User-Agent",
            &format!("experienced-llms/{}", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(r) => r,
        Err(e) => {
            return Err(
                format!("Failed to connect to GitHub Releases API ({}): {}", url, e).into(),
            );
        }
    };

    let json: serde_json::Value = resp.into_json()?;
    let tag_name = json["tag_name"]
        .as_str()
        .ok_or("Missing 'tag_name' in release payload")?
        .trim();

    let clean_remote = tag_name.trim_start_matches('v');
    let current = env!("CARGO_PKG_VERSION");
    let is_newer = is_version_newer(current, clean_remote);

    Ok((
        current.to_string(),
        clean_remote.to_string(),
        tag_name.to_string(),
        is_newer,
    ))
}

pub fn run_self_update(
    check: bool,
    auto_yes: bool,
    tag: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(t) = tag {
        validate_release_tag(t).map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    }

    // Best-effort cleanup of leftover .exe.old from a previous Windows self-update
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_extension("exe.old"));
    }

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

    if !is_newer && tag.is_none() {
        println!("[✓] Already up to date (version {}).", current);
        return Ok(());
    }

    let asset_name = get_asset_name().map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    let release_tag = if let Some(t) = tag {
        t.trim().to_string()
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
            return Err(format!(
                "Failed to download release asset from {}: {}",
                download_url, e
            )
            .into());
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
            return Err(
                format!("Failed to download SHA256SUMS.txt from {}: {}", sums_url, e).into(),
            );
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

    // Optional / enforced minisign signature verification for SHA256SUMS.txt
    let sig_url = format!(
        "https://github.com/developer88/experienced-llms/releases/download/{}/SHA256SUMS.txt.minisig",
        release_tag
    );
    let require_sig = std::env::var("EXPERIENCED_LLMS_REQUIRE_SIG")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let pubkey_opt = std::env::var("EXPERIENCED_LLMS_MINISIGN_PUBKEY")
        .ok()
        .filter(|s| !s.trim().is_empty());

    match ureq::get(&sig_url)
        .set("User-Agent", &format!("experienced-llms/{}", current))
        .call()
    {
        Ok(sig_resp) => {
            if let Ok(sig_text) = sig_resp.into_string() {
                if let (Some(pubkey), true) = (
                    pubkey_opt.as_deref(),
                    crate::config::command_exists("minisign"),
                ) {
                    let tmp_sums = current_exe.with_extension("tmp_sums");
                    let tmp_sig = current_exe.with_extension("tmp_sums.minisig");
                    let _ = fs::write(&tmp_sums, &sums_text);
                    let _ = fs::write(&tmp_sig, &sig_text);
                    let status = std::process::Command::new("minisign")
                        .arg("-Vm")
                        .arg(&tmp_sums)
                        .arg("-x")
                        .arg(&tmp_sig)
                        .arg("-P")
                        .arg(pubkey)
                        .status();
                    let _ = fs::remove_file(&tmp_sums);
                    let _ = fs::remove_file(&tmp_sig);
                    match status {
                        Ok(s) if s.success() => {
                            println!("[✓] Minisign signature verified for SHA256SUMS.txt");
                        }
                        _ => {
                            let _ = fs::remove_file(&temp_exe);
                            return Err(
                                "Minisign signature verification failed for SHA256SUMS.txt.".into(),
                            );
                        }
                    }
                } else if require_sig {
                    let _ = fs::remove_file(&temp_exe);
                    return Err("EXPERIENCED_LLMS_REQUIRE_SIG is set, but 'minisign' CLI or EXPERIENCED_LLMS_MINISIGN_PUBKEY is missing.".into());
                }
            }
        }
        Err(_) if require_sig => {
            let _ = fs::remove_file(&temp_exe);
            return Err(format!("EXPERIENCED_LLMS_REQUIRE_SIG is set, but SHA256SUMS.txt.minisig could not be downloaded from {}.", sig_url).into());
        }
        Err(_) => {}
    }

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

    println!("[+] Applying post-update migrations and synchronizing assets via updated binary...");
    let mut init_cmd = std::process::Command::new(&current_exe);
    init_cmd.arg("init");
    if auto_yes {
        init_cmd.arg("--yes");
    }
    let init_status = init_cmd.status().map_err(|e| {
        format!(
            "Failed to invoke updated binary '{}' for post-update initialization: {}",
            current_exe.display(),
            e
        )
    })?;
    if !init_status.success() {
        return Err(format!(
            "Post-update initialization failed with exit code {:?}",
            init_status.code()
        )
        .into());
    }
    println!("==========================================================");
    println!("  [✔] Experienced LLMs updated successfully to {}!", remote);
    println!("==========================================================");

    Ok(())
}
