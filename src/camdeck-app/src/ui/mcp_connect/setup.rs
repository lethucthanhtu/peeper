//! The text of each setup for an AI app that connects to the loopback address.

use serde_json::json;

/// The name MCP clients list the server under.
const SERVER_NAME: &str = "peeper";

/// The stand-in for the token in a snippet that has no way to read a variable.
const TOKEN_PLACEHOLDER: &str = "<token>";
/// The environment variable the `${...}` snippets read the token from.
const TOKEN_ENV: &str = "PEEPER_MCP_TOKEN";

/// The setups for clients that connect to the loopback HTTP address. The block setups hold no
/// token: they read it from an environment variable, ask for it, or show a placeholder to
/// replace. Only the `*_with_token` builders put the real token in, for the one-click copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpSetup {
    port: u16,
}

impl HttpSetup {
    pub fn new(port: u16) -> Self {
        Self { port }
    }

    /// The address of the endpoint.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// The `claude mcp add` command. The header is in single quotes so PowerShell and bash keep
    /// `${PEEPER_MCP_TOKEN}` as it is, and Claude Code reads the variable when it connects.
    pub fn claude_code(&self) -> String {
        format!(
            "claude mcp add --transport http {SERVER_NAME} {} --header 'Authorization: Bearer ${{{TOKEN_ENV}}}'",
            self.url()
        )
    }

    /// The `codex mcp add` command; Codex reads the bearer token from the variable.
    pub fn codex(&self) -> String {
        format!(
            "codex mcp add {SERVER_NAME} --url {} --bearer-token-env-var {TOKEN_ENV}",
            self.url()
        )
    }

    /// Gemini CLI's `settings.json`. Its documentation does not promise variables in headers, so
    /// the token is a placeholder to replace.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn gemini(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "httpUrl": self.url(),
            "headers": { "Authorization": format!("Bearer {TOKEN_PLACEHOLDER}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// Orca's "Add a server" paste. Orca stores the header as its own credential; a bare URL
    /// fails there, because Orca probes without a token, gets 401 and finds no OAuth.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn orca(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer {TOKEN_PLACEHOLDER}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// Claude Code's `.mcp.json`, reading the token from the environment.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn claude_code_json(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer ${{{TOKEN_ENV}}}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// VS Code's `mcp.json`: it asks for the token once and hides it.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn vscode(&self) -> String {
        let doc = json!({
            "inputs": [{
                "type": "promptString",
                "id": "peeper-token",
                "description": "Peeper token",
                "password": true,
            }],
            "servers": { SERVER_NAME: {
                "type": "http",
                "url": self.url(),
                "headers": { "Authorization": "Bearer ${input:peeper-token}" },
            } },
        });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }

    /// Claude Desktop's `claude_desktop_config.json` with the real `token`. Claude Desktop cannot
    /// call a local HTTP address itself, so the `mcp-remote` helper (started by `npx`, needs
    /// Node.js) bridges it. The header goes through an environment variable so its argument has
    /// no space, which Windows would split.
    pub fn claude_desktop_with_token(&self, token: &str) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "command": "npx",
            "args": ["-y", "mcp-remote", self.url(), "--header", "Authorization:${PEEPER_AUTH}"],
            "env": { "PEEPER_AUTH": format!("Bearer {token}") },
        } } });
        format!("{doc:#}")
    }

    /// VS Code's `mcp.json` with the real `token` in the header, so it asks for nothing.
    pub fn vscode_with_token(&self, token: &str) -> String {
        let doc = json!({ "servers": { SERVER_NAME: {
            "type": "http",
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer {token}") },
        } } });
        format!("{doc:#}")
    }

    /// Cursor's `mcp.json`, reading the token from the environment.
    #[allow(clippy::expect_used)] // a JSON value of strings always serializes
    pub fn cursor(&self) -> String {
        let doc = json!({ "mcpServers": { SERVER_NAME: {
            "url": self.url(),
            "headers": { "Authorization": format!("Bearer ${{env:{TOKEN_ENV}}}") },
        } } });
        serde_json::to_string_pretty(&doc).expect("a JSON value always serializes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_http_address_is_loopback_with_the_port_and_path() {
        assert_eq!(HttpSetup::new(12345).url(), "http://127.0.0.1:12345/mcp");
    }

    #[test]
    fn the_http_snippets_are_valid_json_with_the_url_and_no_token() {
        let setup = HttpSetup::new(12345);
        for text in [setup.claude_code_json(), setup.vscode(), setup.cursor()] {
            let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
            assert!(text.contains("http://127.0.0.1:12345/mcp"), "{text}");
            assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
            assert!(doc.is_object());
        }
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.claude_code_json())
                .expect("valid JSON")["mcpServers"]["peeper"]["headers"]["Authorization"],
            "Bearer ${PEEPER_MCP_TOKEN}"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.cursor()).expect("valid JSON")["mcpServers"]
                ["peeper"]["headers"]["Authorization"],
            "Bearer ${env:PEEPER_MCP_TOKEN}"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&setup.vscode()).expect("valid JSON")["servers"]
                ["peeper"]["headers"]["Authorization"],
            "Bearer ${input:peeper-token}"
        );
    }

    #[test]
    fn the_claude_code_command_reads_the_token_from_the_environment() {
        let cmd = HttpSetup::new(12345).claude_code();
        assert_eq!(
            cmd,
            "claude mcp add --transport http peeper http://127.0.0.1:12345/mcp --header 'Authorization: Bearer ${PEEPER_MCP_TOKEN}'"
        );
        assert!(!cmd.contains(crate::mcp_http::TOKEN_PREFIX), "{cmd}");
    }

    #[test]
    fn the_codex_command_names_the_url_and_the_token_variable() {
        assert_eq!(
            HttpSetup::new(12345).codex(),
            "codex mcp add peeper --url http://127.0.0.1:12345/mcp --bearer-token-env-var PEEPER_MCP_TOKEN"
        );
    }

    #[test]
    fn the_gemini_settings_use_the_http_url_and_a_token_placeholder() {
        let text = HttpSetup::new(12345).gemini();
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["mcpServers"]["peeper"];
        assert_eq!(server["httpUrl"], "http://127.0.0.1:12345/mcp");
        assert_eq!(server["headers"]["Authorization"], "Bearer <token>");
        assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
    }

    /// Orca only sends a bearer it stores itself: the paste must carry the header, or Orca probes
    /// the bare URL, gets 401, finds no OAuth and gives up.
    #[test]
    fn the_orca_paste_carries_the_authorization_header_and_no_token() {
        let setup = HttpSetup::new(12345);
        let text = setup.orca();
        assert!(!text.contains(crate::mcp_http::TOKEN_PREFIX), "{text}");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["mcpServers"]["peeper"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], "http://127.0.0.1:12345/mcp");
        assert_eq!(server["headers"]["Authorization"], "Bearer <token>");
    }

    #[test]
    fn no_setup_names_the_stdio_helper() {
        let setup = HttpSetup::new(12345);
        for text in [
            setup.claude_code(),
            setup.claude_code_json(),
            setup.codex(),
            setup.cursor(),
            setup.vscode(),
            setup.gemini(),
            setup.orca(),
        ] {
            assert!(!text.contains("peeper-mcp"), "{text}");
            assert!(!text.contains("\"command\""), "{text}");
        }
    }

    #[test]
    fn the_claude_desktop_setup_bridges_the_url_and_carries_the_token() {
        let text = HttpSetup::new(12345).claude_desktop_with_token("fake-token-1");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["mcpServers"]["peeper"];
        assert_eq!(server["command"], "npx");
        let args = server["args"].as_array().expect("args");
        assert!(args.iter().any(|a| a == "mcp-remote"), "{args:?}");
        assert!(args.iter().any(|a| a == "http://127.0.0.1:12345/mcp"));
        assert_eq!(server["env"]["PEEPER_AUTH"], "Bearer fake-token-1");
        assert!(
            args.iter()
                .all(|a| !a.as_str().unwrap_or("").contains("fake-token-1")),
            "the token is in the env, not in the argument list"
        );
    }

    #[test]
    fn the_vscode_setup_with_a_token_has_no_prompt_and_the_bearer_header() {
        let text = HttpSetup::new(12345).vscode_with_token("fake-token-2");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let server = &doc["servers"]["peeper"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], "http://127.0.0.1:12345/mcp");
        assert_eq!(server["headers"]["Authorization"], "Bearer fake-token-2");
        assert!(doc.get("inputs").is_none(), "{text}");
    }
}
