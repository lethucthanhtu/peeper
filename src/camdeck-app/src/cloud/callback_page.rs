//! The pages the loopback server shows in the browser after the Google sign-in, and the HTTP
//! response around them.
//!
//! Every page is one self-contained HTML document: inline CSS and an inline SVG of the Peeper
//! mark, no script, no font and no other request. The response carries a strict CSP, so the
//! browser would refuse anything else anyway. Light or dark follows the browser
//! (`prefers-color-scheme`); the words are Vietnamese or English, chosen by the caller.
//!
//! Nothing that came in on the request is ever put on a page. The provider's `error` code is
//! mapped by [`Failure::from_error_code`] to a fixed message, and `error_description`, `code` and
//! `state` are never read here. All text still goes through [`escape`] on its way into the markup,
//! so a future dynamic string cannot become markup.

use crate::i18n::Lang;

/// The `Content-Security-Policy` of every answer: nothing loads, there is no script (so
/// `script-src` falls back to `default-src 'none'`), inline style only, and no framing.
pub const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; \
                       base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Why the sign-in did not finish, in words the person can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The person (or the provider's consent screen) said no.
    Denied,
    /// The provider had a problem on its side; waiting helps.
    Unavailable,
    /// The link is not this sign-in's: old, already used, missing its code, or malformed.
    InvalidLink,
    /// The request was not understood, or the reason is not one we know.
    Other,
    /// A path that is not the callback.
    NotFound,
}

impl Failure {
    /// Maps an OAuth `error` code (RFC 6749 section 4.1.2.1) to a fixed message. The code itself
    /// is never shown, so an unknown or hostile value becomes [`Failure::Other`].
    pub fn from_error_code(code: &str) -> Failure {
        match code {
            "access_denied" => Failure::Denied,
            "server_error" | "temporarily_unavailable" => Failure::Unavailable,
            _ => Failure::Other,
        }
    }
}

/// What the page says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The code arrived; the app takes over.
    Success,
    /// The sign-in did not finish.
    Failure(Failure),
}

/// The words of one page in one language.
struct Words {
    heading: &'static str,
    body: &'static str,
}

fn words(page: Page, lang: Lang) -> Words {
    let (heading, body) = match (page, lang) {
        (Page::Success, Lang::En) => (
            "Signed in to Peeper",
            "You can close this tab and return to the app.",
        ),
        (Page::Success, Lang::Vi) => (
            "Đã đăng nhập vào Peeper",
            "Bạn có thể đóng tab này và quay lại ứng dụng.",
        ),
        (Page::Failure(Failure::Denied), Lang::En) => (
            "Sign-in was cancelled",
            "The sign-in was stopped before it finished, so nothing was changed. Close this tab, \
             then choose Sign in with Google in Peeper to try again.",
        ),
        (Page::Failure(Failure::Denied), Lang::Vi) => (
            "Đã hủy đăng nhập",
            "Quá trình đăng nhập bị dừng giữa chừng nên chưa có gì thay đổi. Hãy đóng tab này, \
             rồi chọn Đăng nhập bằng Google trong Peeper để thử lại.",
        ),
        (Page::Failure(Failure::Unavailable), Lang::En) => (
            "Google is not answering right now",
            "The sign-in service had a problem on its side. Wait a minute, then close this tab \
             and try again in Peeper.",
        ),
        (Page::Failure(Failure::Unavailable), Lang::Vi) => (
            "Google chưa phản hồi lúc này",
            "Dịch vụ đăng nhập đang gặp sự cố ở phía họ. Hãy đợi một phút, rồi đóng tab này và \
             thử lại trong Peeper.",
        ),
        (Page::Failure(Failure::InvalidLink), Lang::En) => (
            "This sign-in link cannot be used",
            "It may be old, already used, or not from this Peeper. Close this tab and start the \
             sign-in again in Peeper.",
        ),
        (Page::Failure(Failure::InvalidLink), Lang::Vi) => (
            "Không dùng được liên kết đăng nhập này",
            "Liên kết có thể đã cũ, đã dùng rồi hoặc không đến từ Peeper này. Hãy đóng tab này \
             và đăng nhập lại từ Peeper.",
        ),
        (Page::Failure(Failure::Other), Lang::En) => (
            "Sign-in did not finish",
            "Something went wrong and Peeper did not get your sign-in. Close this tab and try \
             again in Peeper.",
        ),
        (Page::Failure(Failure::Other), Lang::Vi) => (
            "Chưa đăng nhập được",
            "Đã có trục trặc nên Peeper chưa nhận được thông tin đăng nhập. Hãy đóng tab này và \
             thử lại trong Peeper.",
        ),
        (Page::Failure(Failure::NotFound), Lang::En) => (
            "Nothing to see here",
            "This address is only used while you sign in to Peeper. You can close this tab.",
        ),
        (Page::Failure(Failure::NotFound), Lang::Vi) => (
            "Ở đây không có gì cả",
            "Địa chỉ này chỉ dùng khi bạn đăng nhập vào Peeper. Bạn có thể đóng tab này.",
        ),
    };
    Words { heading, body }
}

/// `lang` attribute value.
fn lang_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Vi => "vi",
    }
}

/// Escapes text for an HTML text node or a quoted attribute value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Peeper brand tokens (`docs/design/brand.md`, `DESIGN.md`). Light is Cream and Paper; dark is
/// Night and Surface. All text is Ink on the panel (about 15:1 and 16:1); the status glyphs pair
/// success and danger with their soft tint, each above 4.5:1 in both themes.
const CSS: &str = "\
:root{color-scheme:light dark;--bg:#FBF8F3;--panel:#FFFFFF;--ink:#1B2230;--ok:#0E6844;\
--ok-bg:#E2EDE9;--bad:#AE2A2A;--bad-bg:#F9E7E5;--tile:transparent}\
@media (prefers-color-scheme:dark){:root{--bg:#101216;--panel:#181B21;--ink:#F1EFEA;\
--ok:#3DD68C;--ok-bg:#213B32;--bad:#F27B7B;--bad-bg:#3A2326;--tile:#FFF4DD}}\
*{box-sizing:border-box}\
html{background:var(--bg)}\
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:1.25rem;\
background:var(--bg);color:var(--ink);\
font:400 1rem/1.55 'Segoe UI',system-ui,-apple-system,'Helvetica Neue',Arial,sans-serif}\
main{width:100%;max-width:30rem;background:var(--panel);border-radius:16px;padding:2rem}\
.brand{display:flex;align-items:center;gap:.75rem;margin:0 0 2rem;font-weight:600;font-size:1.25rem}\
.mark{display:grid;place-items:center;flex:none;width:44px;height:44px;border-radius:12px;\
background:var(--tile)}\
.mark svg{width:36px;height:36px}\
.status{display:flex;align-items:center;gap:.75rem;margin:0 0 .75rem}\
.glyph{display:grid;place-items:center;flex:none;width:32px;height:32px;border-radius:50%}\
.glyph svg{width:20px;height:20px}\
.ok{background:var(--ok-bg);color:var(--ok)}\
.bad{background:var(--bad-bg);color:var(--bad)}\
h1{margin:0;font-size:1.625rem;line-height:1.25;font-weight:600}\
p{margin:0;max-width:60ch}\
@media (max-width:30rem){main{padding:1.5rem}h1{font-size:1.375rem}}\
@media (forced-colors:active){.glyph{border:1px solid CanvasText}}";

/// The Peeper mark (`assets/brand/peeper-mark.svg`, the interim ping mark), decorative: the
/// name is in the text beside it.
const MARK_SVG: &str = "<svg viewBox=\"0 0 64 64\" aria-hidden=\"true\" focusable=\"false\">\
<defs><mask id=\"m\"><rect width=\"64\" height=\"64\" fill=\"#fff\"/>\
<circle cx=\"51\" cy=\"14\" r=\"13\" fill=\"#000\"/></mask></defs>\
<rect x=\"4\" y=\"10\" width=\"52\" height=\"50\" rx=\"15\" fill=\"#1E2A4A\" mask=\"url(#m)\"/>\
<rect x=\"12\" y=\"23\" width=\"36\" height=\"28\" rx=\"7\" fill=\"#FFF4DD\"/>\
<rect x=\"18\" y=\"42\" width=\"14\" height=\"4.5\" rx=\"2.2\" fill=\"#1E2A4A\"/>\
<circle cx=\"51\" cy=\"14\" r=\"9.5\" fill=\"#FF5A3C\"/></svg>";

/// A check mark: the status glyph of a finished sign-in.
const CHECK_SVG: &str = "<svg viewBox=\"0 0 24 24\" aria-hidden=\"true\" focusable=\"false\">\
<path d=\"M5 12.5l4.5 4.5L19 7.5\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.4\" \
stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>";

/// An exclamation mark: the status glyph of a sign-in that did not finish.
const ALERT_SVG: &str = "<svg viewBox=\"0 0 24 24\" aria-hidden=\"true\" focusable=\"false\">\
<path d=\"M12 6v8\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.4\" \
stroke-linecap=\"round\"/><circle cx=\"12\" cy=\"18\" r=\"1.5\" fill=\"currentColor\"/></svg>";

/// The whole HTML document for `page` in `lang`.
pub fn render(page: Page, lang: Lang) -> String {
    let Words { heading, body } = words(page, lang);
    let (tone, glyph) = match page {
        Page::Success => ("ok", CHECK_SVG),
        Page::Failure(_) => ("bad", ALERT_SVG),
    };
    let heading = escape(heading);
    let body = escape(body);
    format!(
        "<!doctype html>\n<html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"color-scheme\" content=\"light dark\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<meta name=\"robots\" content=\"noindex\">\
<link rel=\"icon\" href=\"data:,\">\
<title>{heading}</title><style>{css}</style></head>\
<body><main><div class=\"brand\"><span class=\"mark\">{mark}</span><span>Peeper</span></div>\
<div class=\"status\"><span class=\"glyph {tone}\">{glyph}</span><h1>{heading}</h1></div>\
<p>{body}</p></main></body></html>",
        lang = lang_tag(lang),
        css = CSS,
        mark = MARK_SVG,
    )
}

/// A full HTTP/1.1 answer: status line, security headers and the page. `Content-Length` counts
/// bytes, which matters for the Vietnamese text.
pub fn http_response(status: u16, reason: &str, page: Page, lang: Lang) -> String {
    let body = render(page, lang);
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nContent-Security-Policy: {CSP}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_FAILURES: [Failure; 5] = [
        Failure::Denied,
        Failure::Unavailable,
        Failure::InvalidLink,
        Failure::Other,
        Failure::NotFound,
    ];

    #[test]
    fn the_success_page_says_the_sign_in_worked_in_both_languages() {
        let en = render(Page::Success, Lang::En);
        assert!(en.contains("<html lang=\"en\">"));
        assert!(en.contains("<h1>Signed in to Peeper</h1>"));
        assert!(en.contains("<p>You can close this tab and return to the app.</p>"));
        let vi = render(Page::Success, Lang::Vi);
        assert!(vi.contains("<html lang=\"vi\">"));
        assert!(vi.contains("<h1>Đã đăng nhập vào Peeper</h1>"));
        assert!(vi.contains("Bạn có thể đóng tab này và quay lại ứng dụng."));
    }

    #[test]
    fn every_failure_page_names_the_problem_and_the_next_step() {
        for lang in [Lang::En, Lang::Vi] {
            for failure in ALL_FAILURES {
                let page = render(Page::Failure(failure), lang);
                let w = words(Page::Failure(failure), lang);
                assert!(
                    page.contains(&format!("<h1>{}</h1>", w.heading)),
                    "{failure:?}"
                );
                assert!(page.contains(w.body), "{failure:?}");
                assert!(page.contains(&format!("lang=\"{}\"", lang_tag(lang))));
                let next = match lang {
                    Lang::En => "close this tab",
                    Lang::Vi => "đóng tab này",
                };
                assert!(page.to_lowercase().contains(next), "{failure:?} {lang:?}");
            }
        }
        let denied = render(Page::Failure(Failure::Denied), Lang::En);
        assert!(denied.contains("Sign-in was cancelled"));
        assert!(denied.contains("Sign in with Google"));
        let denied = render(Page::Failure(Failure::Denied), Lang::Vi);
        assert!(denied.contains("Đăng nhập bằng Google"));
    }

    #[test]
    fn a_page_has_one_h1_a_main_landmark_and_a_colour_scheme_for_both_themes() {
        for page in [Page::Success, Page::Failure(Failure::Other)] {
            let html = render(page, Lang::En);
            assert_eq!(html.matches("<h1>").count(), 1);
            assert_eq!(html.matches("<main>").count(), 1);
            assert!(html.contains("<title>"));
            assert!(html.contains("name=\"viewport\""));
            assert!(html.contains("@media (prefers-color-scheme:dark)"));
            assert!(html.contains("<svg"));
        }
    }

    #[test]
    fn a_page_is_self_contained() {
        for page in [Page::Success, Page::Failure(Failure::Denied)] {
            let html = render(page, Lang::Vi).to_lowercase();
            for banned in [
                "<script",
                "<img",
                "<iframe",
                "<link rel=\"stylesheet",
                "@import",
            ] {
                assert!(!html.contains(banned), "{banned}");
            }
            assert!(!html.contains("src=\"http"));
            assert!(!html.contains("url(http"));
            assert!(!html.contains("href=\"http"));
            for handler in ["onclick", "onload", "onerror"] {
                assert!(!html.contains(handler), "{handler}");
            }
        }
    }

    #[test]
    fn provider_error_codes_map_to_fixed_messages() {
        assert_eq!(Failure::from_error_code("access_denied"), Failure::Denied);
        assert_eq!(
            Failure::from_error_code("server_error"),
            Failure::Unavailable
        );
        assert_eq!(
            Failure::from_error_code("temporarily_unavailable"),
            Failure::Unavailable
        );
        assert_eq!(Failure::from_error_code("invalid_request"), Failure::Other);
        assert_eq!(Failure::from_error_code(""), Failure::Other);
    }

    #[test]
    fn hostile_error_text_never_reaches_the_page() {
        let hostile = "<script>alert(1)</script>\"'&<img src=x onerror=alert(1)>";
        let failure = Failure::from_error_code(hostile);
        for lang in [Lang::En, Lang::Vi] {
            let html = render(Page::Failure(failure), lang);
            assert!(!html.contains("alert"), "{html}");
            assert!(!html.contains("<script"));
            assert!(!html.contains("onerror"));
        }
    }

    #[test]
    fn escape_neutralises_markup() {
        assert_eq!(
            escape("<script>alert('x')</script> & \"q\""),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;q&quot;"
        );
        assert_eq!(escape("Đã đăng nhập"), "Đã đăng nhập");
    }

    #[test]
    fn no_page_carries_a_code_a_state_or_a_token() {
        for lang in [Lang::En, Lang::Vi] {
            let mut pages = vec![Page::Success];
            pages.extend(ALL_FAILURES.map(Page::Failure));
            for page in pages {
                let html = render(page, lang).to_lowercase();
                for word in ["state=", "code=", "token", "access_token", "refresh_token"] {
                    assert!(!html.contains(word), "{page:?}: {word}");
                }
            }
        }
    }

    #[test]
    fn the_response_has_the_security_headers_and_a_byte_exact_length() {
        let raw = http_response(200, "OK", Page::Success, Lang::Vi);
        assert!(raw.starts_with("HTTP/1.1 200 OK\r\n"));
        let (head, body) = raw.split_once("\r\n\r\n").expect("head and body");
        assert!(head.contains(&format!("Content-Security-Policy: {CSP}")));
        for header in [
            "Cache-Control: no-store",
            "Referrer-Policy: no-referrer",
            "X-Content-Type-Options: nosniff",
            "Content-Type: text/html; charset=utf-8",
        ] {
            assert!(head.contains(header), "{header}");
        }
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(
            body.len() > body.chars().count(),
            "Vietnamese is multi-byte"
        );
    }

    #[test]
    fn the_csp_blocks_everything_but_inline_style_and_data_images() {
        assert!(CSP.starts_with("default-src 'none'"));
        for part in [
            "style-src 'unsafe-inline'",
            "img-src data:",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors 'none'",
        ] {
            assert!(CSP.contains(part), "{part}");
        }
        assert!(!CSP.contains("script-src"));
    }
}
