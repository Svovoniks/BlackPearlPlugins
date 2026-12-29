use crate::{
    Request, Scope, Settings,
    http::{self, Pages},
    matching::Choice,
    providers::Source,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    Url,
    blocking::Client,
    header::{ORIGIN, REFERER},
    redirect::Policy,
};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Plan<'a> {
    selected: Vec<&'a Choice>,
    missing: Vec<String>,
}

pub fn select<'a>(r: &Request, choices: &'a [Choice], quality: i32) -> Result<Plan<'a>> {
    let wanted = if r.scope == Scope::Movie {
        vec!["Movie".to_owned()]
    } else {
        r.aired().map(|e| e.label()).collect()
    };
    let mut selected = Vec::new();
    let mut missing = Vec::new();
    if let Some(ids) = &r.selected_releases {
        // Revalidate every ID against this fresh, title-checked listing before
        // resolving any detail pages or contacting the downloader.
        let mut pending: HashSet<_> = ids.iter().collect();
        for choice in choices {
            if pending.remove(&choice.id) {
                selected.push(choice)
            }
        }
        ensure!(
            pending.is_empty(),
            "A selected release is no longer listed for this title. Refresh the list and select again."
        );
        for ep in wanted {
            if !selected.iter().any(|c| c.episode.as_ref() == Some(&ep)) {
                missing.push(ep)
            }
        }
    } else {
        // A command-only request from an older client picks one match per episode.
        for ep in wanted {
            if let Some(choice) = choices
                .iter()
                .filter(|c| c.matches && c.episode.as_ref() == Some(&ep))
                .min_by_key(|c| (c.title.to_lowercase(), &c.id))
            {
                selected.push(choice)
            } else {
                missing.push(ep)
            }
        }
    }
    ensure!(
        !selected.is_empty(),
        "No matching releases at the configured resolution ({quality}). Check title, numbering and filter."
    );
    Ok(Plan { selected, missing })
}

impl Plan<'_> {
    pub fn summary(&self, r: &Request, count: usize, status: &str) -> String {
        if self.selected.iter().all(|c| c.assignable) {
            let names = self
                .selected
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return format!("{names} for {}. {status}", r.name);
        }
        let mut s = format!("{count} release(s) for {}. {status}", r.name);
        if !self.missing.is_empty() {
            s.push_str(if r.selected_releases.is_some() {
                " Not selected: "
            } else {
                " Not found: "
            });
            s.push_str(&self.missing.join(", "));
            s.push('.');
        }
        let skipped = r.episodes.iter().filter(|e| e.upcoming).count();
        if skipped > 0 {
            s.push_str(&format!(" Skipped {skipped} upcoming episode(s)."))
        }
        s
    }
}

pub fn destination(r: &Request) -> PathBuf {
    if r.scope != Scope::Season {
        return r.target_directory.clone();
    }
    if let Some(dir) = r
        .season_directory
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty())
    {
        return dir.clone();
    }
    let n = r.aired().next().expect("validated season request").season;
    r.target_directory.join(if n == 0 {
        "Specials".to_owned()
    } else {
        format!("Season {n:02}")
    })
}

fn hash(magnet: &str) -> Result<String> {
    ensure!(
        magnet.starts_with("magnet:?") && !magnet.chars().any(char::is_control),
        "Invalid BitTorrent magnet."
    );
    let captures = re!(r"(?i)[?&]xt=urn:btih:([a-f0-9]{40}|[a-z2-7]{32})(?:&|$)")
        .captures(magnet)
        .context("The provider returned an invalid BitTorrent magnet.")?;
    Ok(captures[1].to_ascii_lowercase())
}

pub fn magnets(source: &mut Source<'_, impl Pages>, plan: &Plan<'_>) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for choice in &plan.selected {
        let magnet = source.magnet(&choice.id)?;
        if seen.insert(hash(&magnet)?) {
            result.push(magnet)
        }
    }
    Ok(result)
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Qbit {
    url: Option<String>,
    username: String,
    password: String,
}

impl Qbit {
    fn endpoint(&self) -> Result<Url> {
        let mut url = Url::parse(self.url.as_deref().unwrap_or("http://localhost:8080"))
            .context("Invalid qBittorrent Web UI address.")?;
        let local = url.host_str() == Some("localhost")
            || url.host_str().is_some_and(|h| {
                h.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|a| a.is_loopback())
            });
        ensure!(
            url.scheme() == "https" || (url.scheme() == "http" && local),
            "Use HTTPS for a remote qBittorrent server."
        );
        ensure!(
            url.query().is_none()
                && url.fragment().is_none()
                && url.username().is_empty()
                && url.password().is_none(),
            "Use a Web UI root address without credentials or query parameters."
        );
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()))
        }
        Ok(url)
    }

    fn queue(&self, magnets: &[String], dir: &Path) -> Result<()> {
        let base = self.endpoint()?;
        let client = Client::builder()
            .cookie_store(true)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .context("Could not initialize the downloader client.")?;
        let post = |path: &str, fields: &[(&str, &str)], error: &'static str| -> Result<()> {
            let response = client
                .post(base.join(path)?)
                .header(ORIGIN, base.origin().ascii_serialization())
                .header(REFERER, base.as_str())
                .form(fields)
                .send()
                .context("Could not reach the qBittorrent Web UI.")?;
            ensure!(
                response.status().is_success() && http::read(response, 8192)?.trim() == "Ok.",
                "{error}"
            );
            Ok(())
        };
        if !self.username.is_empty() {
            post(
                "api/v2/auth/login",
                &[("username", &self.username), ("password", &self.password)],
                "qBittorrent login failed. Check the plugin settings.",
            )?;
        }
        fs::create_dir_all(dir).context("Could not create the download directory.")?;
        let path = dir.to_str().context("Invalid download directory.")?;
        for magnet in magnets {
            post(
                "api/v2/torrents/add",
                &[("urls", magnet), ("savepath", path), ("autoTMM", "false")],
                "qBittorrent did not accept the torrent.",
            )?;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn open_magnet(magnet: &str) -> Result<()> {
    use std::ptr::null;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide: Vec<u16> = magnet.encode_utf16().chain([0]).collect();
    // SAFETY: the validated URI is NUL-terminated and lives through this call.
    // The Windows shell opens its registered URI handler without a command line.
    let status = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            null(),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        status as isize > 32,
        "Cannot open magnet links. Choose a default torrent client or configure qBittorrent."
    );
    Ok(())
}

#[cfg(not(windows))]
fn open_magnet(magnet: &str) -> Result<()> {
    use std::process::{Command, Stdio};
    let status = Command::new("xdg-open")
        .arg(magnet)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("Could not run xdg-open. Install xdg-utils or configure qBittorrent.")?;
    ensure!(
        status.success(),
        "Cannot open magnet links. Choose a default torrent client or configure qBittorrent."
    );
    Ok(())
}

pub fn send(magnets: &[String], dir: &Path, settings: &Settings) -> Result<&'static str> {
    match settings.downloader.as_deref().unwrap_or("magnet") {
        "magnet" => {
            for magnet in magnets {
                open_magnet(magnet)?
            }
            Ok(
                "Opened in your default torrent client. Choose the requested library folders in its download dialog.",
            )
        }
        "qbittorrent" => {
            settings.qbittorrent.queue(magnets, dir)?;
            Ok("Queued in qBittorrent with the requested library folders.")
        }
        _ => bail!("Choose magnet or qbittorrent in the plugin settings."),
    }
}
