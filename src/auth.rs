//! What `opencode auth list --format json` says about a profile. Read from OpenCode 2.6.7:
//! `[{"id", "name", "connections": [{"type": "credential", "id", "label", "method"} | {"type": "env", "name"}]}]`.
//!
//! Anything this module does not recognise is an error, never "not signed in". Labels hold e-mail addresses, so they are
//! not even deserialized. Extra fields are ignored: OpenCode adds harmless metadata between versions.
use crate::util::{Res, err};
use serde::Deserialize;
use serde_json::{Value, json};

pub const UNVERIFIED: &str = "COST_GUARD_UNVERIFIED";
pub const OPENAI: &str = "openai";

#[derive(Deserialize)]
struct Integration {
    id: String,
    connections: Vec<Raw>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Raw {
    Credential { id: String, method: String },
    Env { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Oauth,
    Key,
    /// A reference to credentials another program manages.
    External,
    Env,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub integration: String,
    /// Credential ID, or the variable's name for `Env`.
    pub id: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    None,
    ChatgptOauth,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Oauth => "oauth",
            Self::Key => "api_key",
            Self::External => "external",
            Self::Env => "env",
        }
    }
}

impl Connection {
    /// Without the label, which names the account.
    pub fn describe(&self) -> Value {
        json!({"integration": self.integration, "credential": self.id, "kind": self.kind.name()})
    }
}

/// Identifiers become arguments of `opencode auth logout`, so they may not look like flags or URLs.
fn plain(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !crate::policy::has_secret(id)
}

pub fn parse(bytes: &[u8]) -> Res<Vec<Connection>> {
    // serde's message can quote the input, so it is dropped.
    let Ok(list) = serde_json::from_slice::<Vec<Integration>>(bytes) else {
        return err(UNVERIFIED, "OpenCode trả danh sách đăng nhập theo dạng ntl không nhận ra");
    };
    let mut found = vec![];
    for integration in list {
        if !plain(&integration.id) {
            return err(UNVERIFIED, "OpenCode báo mã đăng nhập có ký tự ntl không nhận ra");
        }
        for raw in integration.connections {
            let (id, kind) = match raw {
                Raw::Credential { id, method } => {
                    let kind = match method.as_str() {
                        "oauth" => Kind::Oauth,
                        "key" => Kind::Key,
                        "external" => Kind::External,
                        _ => return err(UNVERIFIED, "OpenCode báo một phương thức đăng nhập ntl không nhận ra"),
                    };
                    (id, kind)
                }
                Raw::Env { name } => (name, Kind::Env),
            };
            if !plain(&id) {
                return err(UNVERIFIED, "OpenCode báo mã đăng nhập có ký tự ntl không nhận ra");
            }
            found.push(Connection { integration: integration.id.clone(), id, kind });
        }
    }
    Ok(found)
}

/// Every connection has to be acceptable. One good entry never excuses another.
pub fn chatgpt_only(connections: &[Connection]) -> Res<Login> {
    const FIX: &str = "Xem: ntl auth status. Gỡ: ntl auth logout --profile chatgpt --dry-run";
    for c in connections {
        if c.kind != Kind::Oauth {
            return err(
                UNVERIFIED,
                format!(
                    "profile ChatGPT có đăng nhập loại {} cho {}, loại này có thể tính tiền theo lượt gọi. {FIX}",
                    c.kind.name(),
                    c.integration
                ),
            );
        }
        if c.integration != OPENAI {
            return err(UNVERIFIED, format!("profile ChatGPT có đăng nhập {}, chỉ chấp nhận openai. {FIX}", c.integration));
        }
    }
    match connections.len() {
        0 => Ok(Login::None),
        1 => Ok(Login::ChatgptOauth),
        n => err(UNVERIFIED, format!("profile ChatGPT có {n} tài khoản OpenAI, không rõ tài khoản nào sẽ được dùng. {FIX}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(text: &str) -> Result<Login, &'static str> {
        parse(text.as_bytes()).and_then(|c| chatgpt_only(&c)).map_err(|e| e.code)
    }

    #[test]
    fn only_an_empty_list_or_one_openai_oauth_passes() {
        let oauth = r#"{"type":"credential","id":"cred_1","label":"a@b.c","method":"oauth"}"#;
        let second = oauth.replace("cred_1", "cred_2");
        let key = r#"{"type":"credential","id":"cred_3","label":"a@b.c","method":"key"}"#;
        let list = |id: &str, connections: &str| format!(r#"[{{"id":"{id}","name":"n","connections":[{connections}]}}]"#);
        assert_eq!(verdict("[]"), Ok(Login::None));
        assert_eq!(verdict(&list("openai", "")), Ok(Login::None));
        assert_eq!(verdict(&list("openai", oauth)), Ok(Login::ChatgptOauth));
        // A field added by a later SDK is not a reason to lock the user out.
        let extra = oauth.replace("\"type\"", r#""status":{"status":"needs_auth","message":"m"},"new":[1],"type""#);
        assert_eq!(verdict(&list("openai", &extra)), Ok(Login::ChatgptOauth));
        for bad in [
            "".to_string(),
            "null".into(),
            "{}".into(),
            "[1]".into(),
            "[null]".into(),
            "[[]]".into(),
            "[".into(),
            r#"[] {"id":1}"#.into(),
            r#"[{"id":"openai"}]"#.into(),
            r#"[{"id":"openai","connections":null}]"#.into(),
            r#"[{"id":"openai","connections":{}}]"#.into(),
            r#"[{"connections":[]}]"#.into(),
            list("--server", ""),
            list("openai", &oauth.replace("cred_1", "sk-PLANTED0KEY0123456789abcdef")),
            list("openai", r#"{"type":"credential","id":"c"}"#),
            list("openai", r#"{"type":"credential","id":"c","method":null}"#),
            list("openai", r#"{"type":"credential","id":"c","method":"OAuth"}"#),
            list("openai", r#"{"type":"credential","method":"oauth"}"#),
            list("openai", r#"{"type":"wallet","id":"c","method":"oauth"}"#),
            list("openai", r#"{"id":"c","method":"oauth"}"#),
            list("openai", r#"{"type":"env","name":"OPENAI_API_KEY"}"#),
            list("openai", r#"{"type":"credential","id":"--server=x","method":"oauth"}"#),
            list("openai", &oauth.replace("oauth", "external")),
            list("anthropic", oauth),
            list("openai", key),
            list("openai", &format!("{oauth},{key}")),
            list("openai", &format!("{key},{oauth}")),
            list("openai", &format!("{oauth},{second}")),
        ] {
            assert_eq!(verdict(&bad), Err(UNVERIFIED), "{bad}");
        }
    }

    #[test]
    fn errors_never_repeat_what_opencode_printed() {
        let text = r#"[{"id":"openai","connections":[{"type":"credential","id":"c","label":"a@b.c","method":"sk-secret"}]}]"#;
        let message = parse(text.as_bytes()).unwrap_err().message;
        assert!(!message.contains("sk-secret") && !message.contains("a@b.c"), "{message}");
    }
}
