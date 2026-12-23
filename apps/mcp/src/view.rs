//! The bundled MCP App resource.

use serde_json::{Value, json};

/// Built from `packages/mcp-view` and committed, so `cargo build` needs no Node.
/// `pnpm --filter @mirno/mcp-view check:fresh` fails when this file is out of date.
pub const HTML: &str = include_str!("../assets/result.html");

pub const URI: &str = "ui://mirno/result.html";
pub const MIME_TYPE: &str = "text/html;profile=mcp-app";
/// Extension identifier hosts use to advertise MCP Apps support.
pub const EXTENSION_ID: &str = "io.modelcontextprotocol/ui";

/// Resource metadata. The view loads nothing and calls nothing, so it declares no domains at all.
#[must_use]
pub fn resource_meta() -> Value {
    json!({
        "ui": {
            "csp": {
                "connectDomains": [],
                "resourceDomains": [],
                "frameDomains": [],
                "baseUriDomains": []
            },
            "prefersBorder": false
        }
    })
}

/// True when the host's `initialize` request offers MCP Apps HTML views.
#[must_use]
pub fn client_supports_ui(extensions: Option<&serde_json::Map<String, Value>>) -> bool {
    let Some(settings) = extensions.and_then(|e| e.get(EXTENSION_ID)) else {
        return false;
    };
    settings
        .get("mimeTypes")
        .and_then(Value::as_array)
        .is_some_and(|types| types.iter().any(|t| t.as_str() == Some(MIME_TYPE)))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ext(value: Value) -> serde_json::Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn detects_ui_support() {
        let yes = ext(json!({ EXTENSION_ID: { "mimeTypes": [MIME_TYPE] } }));
        assert!(client_supports_ui(Some(&yes)));
    }

    #[test]
    fn refuses_when_absent_or_other_mime() {
        assert!(!client_supports_ui(None));
        assert!(!client_supports_ui(Some(&ext(json!({})))));
        assert!(!client_supports_ui(Some(&ext(json!({ EXTENSION_ID: {} })))));
        assert!(!client_supports_ui(Some(&ext(
            json!({ EXTENSION_ID: { "mimeTypes": ["text/plain"] } })
        ))));
        assert!(!client_supports_ui(Some(&ext(
            json!({ EXTENSION_ID: { "mimeTypes": "text/html;profile=mcp-app" } })
        ))));
    }

    #[test]
    fn csp_declares_no_domains() {
        let meta = resource_meta();
        for key in [
            "connectDomains",
            "resourceDomains",
            "frameDomains",
            "baseUriDomains",
        ] {
            assert_eq!(meta["ui"]["csp"][key], json!([]));
        }
    }

    #[test]
    fn bundle_is_self_contained() {
        assert!(HTML.to_ascii_lowercase().starts_with("<!doctype html>"));
        assert!(!HTML.contains("src=\"http"));
        assert!(!HTML.contains("href=\"http"));
    }
}
