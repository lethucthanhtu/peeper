//! Official project URLs and the HTTPS-only external link opener.
//!
//! Every external URL opened by the About screen lives here as a constant. Links go through
//! [`open_project_link`] or [`open_https`], which refuse anything other than a clean `https://`
//! URL (no `http://`, `file://`, `mailto:`, `javascript:`, embedded user info, backslashes,
//! whitespace, or control characters). No personal email is published here.

use eframe::egui;

/// GitHub `owner/repo` slug of the public Peeper repository.
pub const REPO_SLUG: &str = "lethucthanhtu/peeper";

/// Project repository on GitHub.
pub const REPOSITORY: &str = "https://github.com/lethucthanhtu/peeper";

/// Project documentation index (there is no separate marketing website).
pub const DOCUMENTATION: &str = "https://github.com/lethucthanhtu/peeper/blob/main/docs/README.md";

/// Release notes and changelog on GitHub Releases.
pub const RELEASES: &str = "https://github.com/lethucthanhtu/peeper/releases";

/// Issue chooser for filing a bug report.
pub const REPORT_BUG: &str = "https://github.com/lethucthanhtu/peeper/issues/new/choose";

/// Direct link to the feature request issue form.
pub const REQUEST_FEATURE: &str =
    "https://github.com/lethucthanhtu/peeper/issues/new?template=feature_request.yml";

/// Security policy and private vulnerability reporting instructions.
pub const SECURITY_POLICY: &str = "https://github.com/lethucthanhtu/peeper/blob/main/SECURITY.md";

/// Privacy policy describing local storage and network activity.
pub const PRIVACY_POLICY: &str = "https://github.com/lethucthanhtu/peeper/blob/main/PRIVACY.md";

/// Dual-licence overview (`MIT OR Apache-2.0`) linking to both licence texts.
pub const LICENSE: &str = "https://github.com/lethucthanhtu/peeper#license";

/// A curated external link shown on the About screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectLink {
    Repository,
    Documentation,
    Releases,
    ReportBug,
    RequestFeature,
    SecurityPolicy,
    PrivacyPolicy,
    License,
}

impl ProjectLink {
    /// Every curated external link in display order.
    pub const ALL: [Self; 8] = [
        Self::Repository,
        Self::Documentation,
        Self::Releases,
        Self::ReportBug,
        Self::RequestFeature,
        Self::SecurityPolicy,
        Self::PrivacyPolicy,
        Self::License,
    ];

    /// The static HTTPS URL constant for this link.
    pub const fn url(self) -> &'static str {
        match self {
            Self::Repository => REPOSITORY,
            Self::Documentation => DOCUMENTATION,
            Self::Releases => RELEASES,
            Self::ReportBug => REPORT_BUG,
            Self::RequestFeature => REQUEST_FEATURE,
            Self::SecurityPolicy => SECURITY_POLICY,
            Self::PrivacyPolicy => PRIVACY_POLICY,
            Self::License => LICENSE,
        }
    }
}

/// Hosts the app may open in the browser. Every project link lives on GitHub.
pub const ALLOWED_HOSTS: &[&str] = &["github.com"];

/// Returns `true` only for a clean `https://` URL on an allowed host ([`ALLOWED_HOSTS`]), optional
/// `:443` port, and no user info, backslashes, spaces, or control characters.
pub fn is_safe_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty()
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return false;
    }
    let authority = match rest.find(['/', '?', '#']) {
        Some(i) => &rest[..i],
        None => rest,
    };
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => {
            let Ok(port) = p.parse::<u16>() else {
                return false;
            };
            (h, port)
        }
        None => (authority, 443),
    };
    port == 443 && is_valid_public_host(host) && ALLOWED_HOSTS.contains(&host)
}

fn is_valid_public_host(host: &str) -> bool {
    if host.is_empty() || !host.contains('.') {
        return false;
    }
    let Some(tld) = host.rsplit('.').next() else {
        return false;
    };
    // Reject numeric IPv4 literals (e.g. 127.0.0.1, 169.254.169.254): valid DNS TLDs contain a letter.
    if !tld.bytes().any(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Opens `url` in the default browser via egui only when [`is_safe_https_url`] accepts it.
///
/// Returns `true` if the open command was queued, or `false` if the URL was rejected.
pub fn open_https(ctx: &egui::Context, url: &str) -> bool {
    if !is_safe_https_url(url) {
        return false;
    }
    ctx.open_url(egui::OpenUrl::new_tab(url.to_owned()));
    true
}

/// Opens one of the curated [`ProjectLink`] constants through [`open_https`].
pub fn open_project_link(ctx: &egui::Context, link: ProjectLink) -> bool {
    open_https(ctx, link.url())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_project_link_is_a_valid_https_url_on_the_peeper_repo() {
        let prefix = format!("https://github.com/{REPO_SLUG}");
        for link in ProjectLink::ALL {
            let url = link.url();
            assert!(
                is_safe_https_url(url),
                "expected safe https URL for {link:?}: {url}"
            );
            assert!(
                url == prefix
                    || url.starts_with(&format!("{prefix}/"))
                    || url.starts_with(&format!("{prefix}#")),
                "expected {link:?} to stay within {prefix}, got {url}"
            );
            assert!(
                !url.contains('@') && !url.to_ascii_lowercase().contains("mailto:"),
                "project URL must not contain an email address: {url}"
            );
        }
    }

    #[test]
    fn every_project_link_has_a_unique_destination() {
        let mut seen = std::collections::HashSet::new();
        for link in ProjectLink::ALL {
            assert!(
                seen.insert(link.url()),
                "duplicate URL for {link:?}: {}",
                link.url()
            );
        }
    }

    #[test]
    fn unsafe_and_non_https_urls_are_rejected() {
        for bad in [
            "",
            "http://github.com/lethucthanhtu/peeper",
            "HTTPS://github.com/lethucthanhtu/peeper",
            "mailto:example@example.com",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/cmd.exe",
            "data:text/html,hi",
            "https://",
            "https://localhost/test",
            "https://127.0.0.1/test",
            "https://169.254.169.254/latest/meta-data",
            "https://github.com@evil.example/peeper",
            "https://github.com:8443/peeper",
            "https://github.com:abc/peeper",
            "https://github.com\\evil",
            "https://github.com/peeper with space",
            "https://github.com/peeper\nnewline",
            "https://.github.com/peeper",
            "https://github..com/peeper",
            "https://-github.com/peeper",
            "https://github.com.evil.example/peeper",
            "https://evil.example/peeper",
            "https://api.github.com/peeper",
            "/relative/path",
        ] {
            assert!(!is_safe_https_url(bad), "should reject {bad:?}");
        }
    }

    #[test]
    fn open_https_queues_command_only_for_safe_urls() {
        let ctx = egui::Context::default();
        let mut accepted = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            accepted = open_https(ui.ctx(), REPOSITORY);
        });
        out.textures_delta.clear();
        assert!(accepted);
        let opened: Vec<String> = out
            .platform_output
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(opened, vec![REPOSITORY.to_owned()]);

        let mut rejected = true;
        let mut out_bad = ctx.run_ui(egui::RawInput::default(), |ui| {
            rejected = open_https(ui.ctx(), "http://github.com/lethucthanhtu/peeper");
        });
        out_bad.textures_delta.clear();
        assert!(!rejected);
        assert!(
            out_bad
                .platform_output
                .commands
                .iter()
                .all(|cmd| !matches!(cmd, egui::OutputCommand::OpenUrl(_))),
            "rejected URL must not queue OpenUrl"
        );
    }

    #[test]
    fn open_project_link_queues_exact_url_for_every_variant() {
        let ctx = egui::Context::default();
        for link in ProjectLink::ALL {
            let mut ok = false;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ok = open_project_link(ui.ctx(), link);
            });
            out.textures_delta.clear();
            assert!(ok, "failed to open {link:?}");
            let opened: Vec<String> = out
                .platform_output
                .commands
                .iter()
                .filter_map(|cmd| match cmd {
                    egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(opened, vec![link.url().to_owned()]);
        }
    }
}
