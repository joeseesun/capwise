//! How a pasted base URL becomes the request address of an OpenAI-compatible
//! content model. The desktop settings editor and its tests share this, so a
//! gateway the catalogue does not know still reaches `/chat/completions`.

/// What the chat call speaks. Only the styles that grow a request path out of
/// a pasted base URL are here; Gemini's address carries the model id, so it
/// is left untouched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatProtocol {
    OpenAi,
    Anthropic,
    Ollama,
    Other,
}

/// An account sign-in has its own backend address; nothing is appended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointKind {
    Account,
    Service { protocol: ChatProtocol },
}

/// Fills in the request path people leave off when they paste a base URL:
/// `https://host/v1` becomes `https://host/v1/chat/completions`.
///
pub fn content_model_address(kind: EndpointKind, address: &str) -> String {
    let address = address.trim();
    if matches!(kind, EndpointKind::Account) {
        return address.to_string();
    }
    let EndpointKind::Service { protocol } = kind else {
        return address.to_string();
    };
    let Ok(mut url) = reqwest::Url::parse(address) else {
        return address.to_string();
    };
    let path = url.path().trim_end_matches('/').to_string();
    let versioned = path.rsplit('/').next().is_some_and(|last| {
        last.len() > 1
            && last.starts_with('v')
            && last[1..].bytes().all(|byte| byte.is_ascii_digit())
    });
    let next = match protocol {
        ChatProtocol::OpenAi if versioned => format!("{path}/chat/completions"),
        ChatProtocol::Anthropic if path.is_empty() => "/v1/messages".to_string(),
        ChatProtocol::Anthropic if versioned => format!("{path}/messages"),
        ChatProtocol::Ollama if path.is_empty() => "/api/chat".to_string(),
        _ => return address.to_string(),
    };
    url.set_path(&next);
    url.to_string()
}

/// A content model the editor assistant can plan with: a known provider, or a
/// custom OpenAI-compatible gateway whose address the user typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentModelSpec {
    pub id: &'static str,
    pub protocol: ChatProtocol,
    pub built_in_address: &'static str,
    pub needs_key: bool,
}

/// `saved` is the address and model the settings page stored, or `None` when
/// the provider was never configured.
pub fn content_model_ready(
    spec: ContentModelSpec,
    saved: Option<(&str, &str)>,
    key_present: bool,
) -> bool {
    let Some((address, model)) = saved else {
        return false;
    };
    address_allowed(address) && !model.trim().is_empty() && (!spec.needs_key || key_present)
}

/// An address the app may send text to: https, or plain http to this computer
/// only, matching `ai_store::address_allowed` in the desktop app.
pub fn address_allowed(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    let local = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.host_str().is_some()
        && (url.scheme() == "https" || (url.scheme() == "http" && local))
}

/// The gateway a user adds for an address the catalogue does not ship.
pub const CUSTOM_GATEWAY: ContentModelSpec = ContentModelSpec {
    id: "custom",
    protocol: ChatProtocol::OpenAi,
    built_in_address: "",
    needs_key: true,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn service(protocol: ChatProtocol) -> EndpointKind {
        EndpointKind::Service { protocol }
    }

    #[test]
    fn pasted_base_urls_gain_their_request_path() {
        assert_eq!(
            content_model_address(
                service(ChatProtocol::OpenAi),
                "https://magpie.example.com/v1"
            ),
            "https://magpie.example.com/v1/chat/completions"
        );
        assert_eq!(
            content_model_address(service(ChatProtocol::OpenAi), "http://127.0.0.1:3425/v1/"),
            "http://127.0.0.1:3425/v1/chat/completions"
        );
        assert_eq!(
            content_model_address(
                service(ChatProtocol::OpenAi),
                "https://api.deepseek.com/chat/completions"
            ),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(
            content_model_address(
                service(ChatProtocol::Anthropic),
                "https://relay.example.com"
            ),
            "https://relay.example.com/v1/messages"
        );
        assert_eq!(
            content_model_address(service(ChatProtocol::Ollama), "http://127.0.0.1:11434"),
            "http://127.0.0.1:11434/api/chat"
        );
        assert_eq!(
            content_model_address(service(ChatProtocol::OpenAi), "not a url"),
            "not a url"
        );
        assert_eq!(
            content_model_address(EndpointKind::Account, "https://relay.example.com"),
            "https://relay.example.com"
        );
    }

    #[test]
    fn a_custom_gateway_is_ready_only_once_its_address_and_model_are_saved() {
        let saved = Some(("https://origingateway.com/v1", "gpt-4o"));
        assert!(!content_model_ready(CUSTOM_GATEWAY, None, true));
        assert!(!content_model_ready(CUSTOM_GATEWAY, saved, false));
        assert!(!content_model_ready(
            CUSTOM_GATEWAY,
            Some(("https://origingateway.com/v1", "  ")),
            true
        ));
        assert!(!content_model_ready(
            CUSTOM_GATEWAY,
            Some(("http://origingateway.com/v1", "gpt-4o")),
            true
        ));
        assert!(content_model_ready(CUSTOM_GATEWAY, saved, true));
        // A local gateway needs no key of its own.
        let local = ContentModelSpec {
            needs_key: false,
            ..CUSTOM_GATEWAY
        };
        assert!(content_model_ready(
            local,
            Some(("http://127.0.0.1:3425/v1", "local-model")),
            false
        ));
    }

    #[test]
    fn the_custom_gateway_takes_the_same_pasted_base_url_as_a_known_relay() {
        let kind = EndpointKind::Service {
            protocol: CUSTOM_GATEWAY.protocol,
        };
        assert_eq!(
            content_model_address(kind, "https://origingateway.com/v1"),
            "https://origingateway.com/v1/chat/completions"
        );
        assert_eq!(
            content_model_address(kind, "https://origingateway.com/v1/chat/completions"),
            "https://origingateway.com/v1/chat/completions"
        );
        assert!(
            CUSTOM_GATEWAY.built_in_address.is_empty(),
            "the address is the user's to set"
        );
    }
}
