use crate::providers::{PlayStreamResult, ProviderStreamSource};
use crate::repo::{sanitize_headers, validate_http_url};
use std::collections::HashMap;

fn sanitize_single_line(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} cannot be empty."));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(format!("{label} contains invalid control characters."));
    }
    Ok(trimmed.to_string())
}

pub fn dispatch_play_stream(
    source: ProviderStreamSource,
    custom_mpv_path: Option<&str>,
) -> Result<PlayStreamResult, String> {
    let valid_url = validate_http_url(&source.url, "source.url")?;

    let clean_referer = match source.referer.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(sanitize_single_line(r, "source.referer")?),
        None => None,
    };
    let clean_ua = match source
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(u) => Some(sanitize_single_line(u, "source.user_agent")?),
        None => None,
    };

    let mut clean_headers: HashMap<String, String> = sanitize_headers(&source.headers)?
        .into_iter()
        .collect();
    if let Some(ref r) = clean_referer {
        if !clean_headers.keys().any(|k| k.eq_ignore_ascii_case("referer")) {
            clean_headers.insert("Referer".to_string(), r.clone());
        }
    }
    if let Some(ref ua) = clean_ua {
        if !clean_headers.keys().any(|k| k.eq_ignore_ascii_case("user-agent")) {
            clean_headers.insert("User-Agent".to_string(), ua.clone());
        }
    }

    let mut clean_subs = Vec::with_capacity(source.subtitles.len());
    for sub in &source.subtitles {
        let valid_sub = validate_http_url(&sub.url, "subtitle.url")?;
        clean_subs.push(crate::providers::ProviderSubtitleTrack {
            url: valid_sub,
            lang: sub.lang.trim().to_string(),
        });
    }

    let clean_source = ProviderStreamSource {
        url: valid_url,
        quality: source.quality,
        referer: clean_referer,
        user_agent: clean_ua,
        headers: clean_headers,
        subtitles: clean_subs,
    };

    #[cfg(desktop)]
    {
        let status = crate::player::mpv::detect_mpv(custom_mpv_path);
        let Some(mpv_path) = status.executable_path else {
            return Err(format!(
                "mpv was not found on this system. Install it with: {}",
                status.install_command
            ));
        };

        let mut args: Vec<String> = vec![
            "--hwdec=auto-safe".to_string(),
            "--force-window=immediate".to_string(),
        ];

        // Place header and subtitle flags strictly before `--`
        if let Some(ref referer) = clean_source.referer {
            args.push(format!("--referrer={referer}"));
        }
        if let Some(ref ua) = clean_source.user_agent {
            args.push(format!("--user-agent={ua}"));
        }
        for (k, v) in &clean_source.headers {
            if k.eq_ignore_ascii_case("referer") || k.eq_ignore_ascii_case("user-agent") {
                continue;
            }
            args.push(format!("--http-header-fields-append={k}: {v}"));
        }
        for sub in &clean_source.subtitles {
            args.push(format!("--sub-file={}", sub.url));
        }
        args.push("--".to_string());
        args.push(clean_source.url.clone());

        let mut cmd = std::process::Command::new(&mpv_path);
        cmd.args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
        }

        cmd.spawn()
            .map_err(|e| format!("Failed to spawn mpv at '{mpv_path}': {e}"))?;

        Ok(PlayStreamResult {
            mode: "mpv".to_string(),
            source: clean_source,
        })
    }

    #[cfg(mobile)]
    {
        let _ = custom_mpv_path;
        Ok(PlayStreamResult {
            mode: "mobile-handoff".to_string(),
            source: clean_source,
        })
    }
}
