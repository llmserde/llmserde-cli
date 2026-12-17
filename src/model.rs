//! The model-facing half of the CLI: `chat`, `stream` and `providers`.
//!
//! Everything here is presentation and argument handling on top of
//! `llmserde-client`. The CLI builds a canonical
//! [`ChatRequest`], hands it to a client,
//! and prints the canonical result. It implements no transport of its own --
//! no endpoints, no auth headers, no SSE framing. If something in this file
//! ever needs to know what an HTTP status means, it belongs in
//! `llmserde-client` instead.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use llmserde_client::types::{ChatRequest, Content, Message, Role};
use llmserde_client::{ClientError, ProviderClient};

/// The providers this build can reach.
///
/// Feature-gated, so `--help` lists what the binary can actually do rather
/// than what it could have been compiled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Provider {
    /// OpenAI's own endpoint.
    #[cfg(feature = "openai")]
    Openai,
    /// An endpoint matching the supported OpenAI Chat surface. Needs `--base-url`.
    #[cfg(feature = "openai")]
    OpenaiCompatible,
    /// vLLM Chat with native reasoning conversion; explicit server URL required.
    #[cfg(feature = "openai")]
    Vllm,
    /// Hugging Face Inference Providers, using HF_TOKEN and Chat Completions.
    #[cfg(feature = "openai")]
    HuggingFace,
    /// Alibaba Model Studio Chat; explicit region/workspace base URL required.
    #[cfg(feature = "openai")]
    Qwen,
    /// Moonshot Chat; uses MOONSHOT_API_KEY, never an OpenAI credential.
    #[cfg(feature = "openai")]
    Kimi,
    /// Anthropic's Messages API.
    #[cfg(feature = "anthropic")]
    Anthropic,
    /// Google's Gemini API.
    #[cfg(feature = "google")]
    Google,
    /// Mistral's chat-completions API.
    #[cfg(feature = "mistral")]
    Mistral,
    /// A local (or remote) Ollama server, OpenAI-compatible endpoint.
    #[cfg(feature = "ollama")]
    Ollama,
    /// Native Ollama /api/chat with NDJSON streaming.
    #[cfg(feature = "ollama")]
    OllamaNative,
    /// A local (or remote) `llama.cpp` server.
    #[cfg(feature = "openai")]
    LlamaCpp,
}

/// How the model's answer should be printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// The assistant's text, and nothing else. The default, because it is what
    /// pipes into another command.
    Text,
    /// The whole canonical response as JSON.
    Canonical,
    /// The parsed provider JSON value, re-encoded; original wire bytes are not retained.
    Raw,
}

/// Options shared by `chat` and `stream`.
#[derive(Clone, Debug, clap::Args)]
pub struct ModelArgs {
    /// Provider to call.
    #[arg(long, short, value_enum)]
    pub provider: Provider,

    /// Model identifier, as the provider spells it.
    ///
    /// Required unless `--request` supplies one.
    #[arg(long, short)]
    pub model: Option<String>,

    /// Endpoint override: a gateway, a proxy, a local server.
    #[arg(long)]
    pub base_url: Option<String>,

    /// Environment variable holding the API key.
    ///
    /// Defaults to the provider's conventional name. The key is never accepted
    /// as an argument: arguments land in shell history and in `ps` output,
    /// where a credential has no business being.
    #[arg(long, value_name = "VAR")]
    pub api_key_env: Option<String>,

    /// Request timeout in seconds.
    #[arg(long, value_name = "SECS")]
    pub timeout: Option<u64>,

    /// System instruction, prepended as a system message.
    #[arg(long, short)]
    pub system: Option<String>,

    /// Sampling temperature.
    #[arg(long)]
    pub temperature: Option<f64>,

    /// Cap on generated tokens.
    #[arg(long, value_name = "N")]
    pub max_tokens: Option<u32>,

    /// A canonical `ChatRequest` as JSON, instead of building one from the
    /// other flags.
    ///
    /// This is the escape hatch for anything the flags do not cover -- tools,
    /// multi-turn history, response formats, provider passthrough. `--model`,
    /// `--system`, `--temperature` and `--max-tokens` override what the file
    /// says; a prompt argument is appended as a further user message.
    #[arg(long, value_name = "FILE")]
    pub request: Option<PathBuf>,

    /// The user message. Read from stdin when omitted.
    pub prompt: Option<String>,
}

impl ModelArgs {
    /// Build the canonical request this invocation describes.
    ///
    /// `read_stdin` is passed in rather than called directly so that a caller
    /// which already knows a prompt was supplied never blocks on a terminal.
    pub fn build_request(
        &self,
        read_stdin: impl FnOnce() -> Result<String>,
    ) -> Result<ChatRequest> {
        let mut request = match &self.request {
            Some(path) => {
                let raw = std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?;
                serde_json::from_str::<ChatRequest>(&raw)
                    .with_context(|| format!("{} is not a canonical ChatRequest", path.display()))?
            }
            None => ChatRequest::default(),
        };

        if let Some(model) = &self.model {
            request.model.clone_from(model);
        }
        if request.model.is_empty() {
            bail!("no model: pass --model, or a --request file that names one");
        }

        if let Some(system) = &self.system {
            // Prepended, not appended: a system instruction that arrives after
            // the conversation is a different request, and some providers
            // reject it outright.
            request.messages.insert(
                0,
                Message {
                    role: Role::System,
                    content: Content::Text(system.clone()),
                    ..Default::default()
                },
            );
        }

        // A prompt on the command line is a message. So is stdin, when there is
        // no prompt and no `--request` already carrying the conversation.
        let prompt = match &self.prompt {
            Some(prompt) => Some(prompt.clone()),
            None if self.request.is_none() => Some(read_stdin()?),
            None => None,
        };
        if let Some(prompt) = prompt {
            let prompt = prompt.trim().to_owned();
            if prompt.is_empty() {
                bail!("no prompt: pass one as an argument, on stdin, or in --request");
            }
            request.messages.push(Message {
                role: Role::User,
                content: Content::Text(prompt),
                ..Default::default()
            });
        }

        if request.messages.is_empty() {
            bail!("no messages to send");
        }

        if self.temperature.is_some() {
            request.temperature = self.temperature;
        }
        if self.max_tokens.is_some() {
            request.max_tokens = self.max_tokens;
        }

        Ok(request)
    }

    /// Construct the client this invocation describes.
    pub fn build_client(&self) -> Result<Box<dyn ProviderClient>> {
        let timeout = self.timeout.map(Duration::from_secs);
        build_client(
            self.provider,
            self.base_url.as_deref(),
            self.api_key_env.as_deref(),
            timeout,
        )
    }
}

/// Read an API key from the named variable, or the provider's default one.
///
/// Providers with optional authentication may pass no default variables.
/// Native Ollama does not use this helper.
#[cfg(any(
    feature = "openai",
    feature = "anthropic",
    feature = "google",
    feature = "mistral"
))]
fn api_key(explicit_var: Option<&str>, defaults: &[&str]) -> Option<String> {
    let names: Vec<&str> = match explicit_var {
        Some(name) => vec![name],
        None => defaults.to_vec(),
    };
    names
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
}

/// Report a missing credential by naming the variables that were checked.
///
/// "set ANTHROPIC_API_KEY" is actionable; "missing API key" sends the reader to
/// the source.
#[cfg(any(
    feature = "openai",
    feature = "anthropic",
    feature = "google",
    feature = "mistral"
))]
fn missing_key(provider: &str, explicit_var: Option<&str>, defaults: &[&str]) -> anyhow::Error {
    let checked = explicit_var.map_or_else(|| defaults.join(" or "), str::to_owned);
    anyhow::anyhow!(
        "no API key for {provider}: set {checked}, or name another variable with --api-key-env"
    )
}

// Some parameters are only read by match arms compiled in under certain
// provider features; with a narrow feature set one or more can go unused.
#[allow(unused_variables)]
fn build_client(
    provider: Provider,
    base_url: Option<&str>,
    api_key_env: Option<&str>,
    timeout: Option<Duration>,
) -> Result<Box<dyn ProviderClient>> {
    // Each arm is: take the client crate's default config, apply the overrides
    // this CLI exposes, build. The defaults -- base URLs, paths, headers, the
    // pinned Anthropic API version -- all come from the client and the provider
    // adapters, so the CLI never restates a vendor's endpoint.
    match provider {
        #[cfg(feature = "openai")]
        Provider::Openai | Provider::OpenaiCompatible => {
            let mut config = llmserde_client::openai_config();
            // A generic endpoint must not inherit a hosted OpenAI credential.
            // Authentication remains available through explicit selection.
            let defaults: &[&str] = if provider == Provider::Openai {
                &["LLMSERDE_OPENAI_API_KEY", "OPENAI_API_KEY"]
            } else {
                &[]
            };
            if let Some(key) = api_key(api_key_env, defaults) {
                config = config.with_api_key(key);
            } else if provider == Provider::Openai || api_key_env.is_some() {
                return Err(missing_key(
                    if provider == Provider::Openai {
                        "openai"
                    } else {
                        "openai-compatible"
                    },
                    api_key_env,
                    defaults,
                ));
            }
            let base_url = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_OPENAI_BASE_URL").ok())
                .or_else(|| std::env::var("OPENAI_BASE_URL").ok());
            match base_url {
                Some(url) => config = config.with_name("openai-compatible").with_base_url(url),
                None if provider == Provider::OpenaiCompatible => bail!(
                    "openai-compatible needs an endpoint: pass --base-url, \
                     or use --provider openai for OpenAI's own"
                ),
                None => {}
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::OpenAiClient::new(config)?))
        }
        #[cfg(feature = "openai")]
        Provider::Vllm => {
            let endpoint = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_VLLM_BASE_URL").ok())
                .or_else(|| std::env::var("VLLM_BASE_URL").ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "vllm requires --base-url, LLMSERDE_VLLM_BASE_URL or VLLM_BASE_URL"
                    )
                })?;
            let mut config = llmserde_client::vllm_config(endpoint);
            if let Some(key) = api_key(api_key_env, &["LLMSERDE_VLLM_API_KEY", "VLLM_API_KEY"]) {
                config = config.with_api_key(key);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::VllmClient::new(config)?))
        }
        #[cfg(feature = "openai")]
        Provider::HuggingFace => {
            let defaults = ["LLMSERDE_HF_TOKEN", "HF_TOKEN"];
            let key = api_key(api_key_env, &defaults)
                .ok_or_else(|| missing_key("hugging-face", api_key_env, &defaults))?;
            let mut config = llmserde_client::hugging_face_config().with_api_key(key);
            if let Some(url) = base_url {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::OpenAiClient::new(config)?))
        }
        #[cfg(feature = "openai")]
        Provider::Qwen | Provider::Kimi => {
            let defaults = if provider == Provider::Qwen {
                ["LLMSERDE_QWEN_API_KEY", "DASHSCOPE_API_KEY"]
            } else {
                ["LLMSERDE_KIMI_API_KEY", "MOONSHOT_API_KEY"]
            };
            let name = if provider == Provider::Qwen {
                "qwen"
            } else {
                "kimi"
            };
            let endpoint = base_url.map(str::to_owned).or_else(|| {
                std::env::var(if provider == Provider::Qwen {
                    "LLMSERDE_QWEN_BASE_URL"
                } else {
                    "MOONSHOT_BASE_URL"
                })
                .ok()
            });
            let mut config = if provider == Provider::Qwen {
                llmserde_client::qwen_config(endpoint.ok_or_else(|| anyhow::anyhow!("qwen requires --base-url or LLMSERDE_QWEN_BASE_URL for its region/workspace"))?)
            } else {
                let config = llmserde_client::kimi_config();
                endpoint.map_or_else(|| config.clone(), |url| config.clone().with_base_url(url))
            };
            llmserde_client::validate_base_url(&config.base_url)?;
            let key = api_key(api_key_env, &defaults)
                .ok_or_else(|| missing_key(name, api_key_env, &defaults))?;
            config = config.with_api_key(key);
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::OpenAiClient::new(config)?))
        }
        #[cfg(feature = "openai")]
        Provider::LlamaCpp => {
            let mut config = llmserde_client::llama_cpp_config();
            // Local servers remain unauthenticated unless the caller explicitly
            // selects a credential. Never borrow an ambient hosted-provider key.
            if let Some(name) = api_key_env {
                let key = api_key(Some(name), &[])
                    .ok_or_else(|| missing_key("llama-cpp", Some(name), &[]))?;
                config = config.with_api_key(key);
            }
            if let Some(url) = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_LLAMA_CPP_BASE_URL").ok())
            {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::LlamaCppClient::new(config)?))
        }
        #[cfg(feature = "mistral")]
        Provider::Mistral => {
            let defaults = ["LLMSERDE_MISTRAL_API_KEY", "MISTRAL_API_KEY"];
            let key = api_key(api_key_env, &defaults)
                .ok_or_else(|| missing_key("mistral", api_key_env, &defaults))?;
            let mut config = llmserde_client::mistral_config().with_api_key(key);
            if let Some(url) = base_url {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::MistralClient::new(config)?))
        }
        #[cfg(feature = "ollama")]
        Provider::Ollama => {
            let mut config = llmserde_client::ollama_config();
            if let Some(url) = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_OLLAMA_BASE_URL").ok())
                .or_else(|| std::env::var("OLLAMA_BASE_URL").ok())
            {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::OllamaClient::new(config)?))
        }
        #[cfg(feature = "ollama")]
        Provider::OllamaNative => {
            let mut config = llmserde_client::ollama_native_config();
            if let Some(url) = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_OLLAMA_NATIVE_BASE_URL").ok())
            {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::OllamaNativeClient::new(config)?))
        }
        #[cfg(feature = "anthropic")]
        Provider::Anthropic => {
            let defaults = ["LLMSERDE_ANTHROPIC_API_KEY", "ANTHROPIC_API_KEY"];
            let key = api_key(api_key_env, &defaults)
                .ok_or_else(|| missing_key("anthropic", api_key_env, &defaults))?;
            let mut config = llmserde_client::AnthropicConfig::new(key);
            if let Some(url) = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_ANTHROPIC_BASE_URL").ok())
                .or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok())
            {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::AnthropicClient::new(config)?))
        }
        #[cfg(feature = "google")]
        Provider::Google => {
            let defaults = [
                "LLMSERDE_GOOGLE_API_KEY",
                "GOOGLE_API_KEY",
                "GEMINI_API_KEY",
            ];
            let key = api_key(api_key_env, &defaults)
                .ok_or_else(|| missing_key("google", api_key_env, &defaults))?;
            let mut config = llmserde_client::GoogleConfig::new(key);
            if let Some(url) = base_url
                .map(str::to_owned)
                .or_else(|| std::env::var("LLMSERDE_GOOGLE_BASE_URL").ok())
                .or_else(|| std::env::var("GOOGLE_BASE_URL").ok())
            {
                config = config.with_base_url(url);
            }
            if let Some(timeout) = timeout {
                config = config.with_timeout(timeout);
            }
            Ok(Box::new(llmserde_client::GoogleClient::new(config)?))
        }
    }
}

/// One row of `llmserde-cli providers`.
pub struct ProviderInfo {
    /// The value to pass to `--provider`.
    pub name: &'static str,
    /// Where it points when nothing overrides it.
    pub default_endpoint: &'static str,
    /// The variables its credential is read from, in order.
    pub key_vars: &'static str,
}

/// Every provider compiled into this binary.
///
/// Built from the feature set rather than a hand-kept list, so a binary can
/// always be asked what it can actually reach.
// With no provider feature enabled, `providers` is never pushed to and never
// mutated, so clippy would otherwise flag the push pattern and the `mut`.
#[must_use]
#[allow(clippy::vec_init_then_push, unused_mut)]
pub fn compiled_providers() -> Vec<ProviderInfo> {
    let mut providers = Vec::new();
    #[cfg(feature = "openai")]
    {
        providers.push(ProviderInfo {
            name: "openai",
            default_endpoint: "https://api.openai.com/v1",
            key_vars: "LLMSERDE_OPENAI_API_KEY, OPENAI_API_KEY",
        });
        providers.push(ProviderInfo {
            name: "openai-compatible",
            default_endpoint: "--base-url (required)",
            key_vars: "--api-key-env only (optional; no ambient OpenAI key)",
        });
        providers.push(ProviderInfo {
            name: "hugging-face",
            default_endpoint: "https://router.huggingface.co/v1",
            key_vars: "LLMSERDE_HF_TOKEN, HF_TOKEN",
        });
        providers.push(ProviderInfo {
            name: "vllm",
            default_endpoint: "--base-url or VLLM_BASE_URL (required)",
            key_vars: "LLMSERDE_VLLM_API_KEY, VLLM_API_KEY (optional)",
        });
        providers.push(ProviderInfo {
            name: "qwen",
            default_endpoint: "--base-url (region/workspace required)",
            key_vars: "LLMSERDE_QWEN_API_KEY, DASHSCOPE_API_KEY",
        });
        providers.push(ProviderInfo {
            name: "kimi",
            default_endpoint: "https://api.moonshot.ai/v1",
            key_vars: "LLMSERDE_KIMI_API_KEY, MOONSHOT_API_KEY",
        });
        providers.push(ProviderInfo {
            name: "llama-cpp",
            default_endpoint: "http://localhost:8080/v1",
            key_vars: "(none)",
        });
    }
    #[cfg(feature = "openai-responses")]
    providers.push(ProviderInfo {
        name: "openai-responses (responses command)",
        default_endpoint: "https://api.openai.com/v1",
        key_vars: "LLMSERDE_OPENAI_API_KEY, OPENAI_API_KEY",
    });
    #[cfg(feature = "anthropic")]
    providers.push(ProviderInfo {
        name: "anthropic",
        default_endpoint: "https://api.anthropic.com",
        key_vars: "LLMSERDE_ANTHROPIC_API_KEY, ANTHROPIC_API_KEY",
    });
    #[cfg(feature = "google")]
    providers.push(ProviderInfo {
        name: "google",
        default_endpoint: "https://generativelanguage.googleapis.com",
        key_vars: "LLMSERDE_GOOGLE_API_KEY, GOOGLE_API_KEY, GEMINI_API_KEY",
    });
    #[cfg(feature = "mistral")]
    providers.push(ProviderInfo {
        name: "mistral",
        default_endpoint: "https://api.mistral.ai/v1",
        key_vars: "LLMSERDE_MISTRAL_API_KEY, MISTRAL_API_KEY",
    });
    #[cfg(feature = "ollama")]
    providers.push(ProviderInfo {
        name: "ollama",
        default_endpoint: "http://localhost:11434/v1",
        key_vars: "(none)",
    });
    #[cfg(feature = "ollama")]
    providers.push(ProviderInfo {
        name: "ollama-native",
        default_endpoint: "http://localhost:11434",
        key_vars: "(none)",
    });
    providers
}

/// Render a provider failure for a terminal.
///
/// `should_retry` and `retry_after` are the client's classification, surfaced
/// here because a shell script deciding whether to try again is exactly the
/// caller that classification exists for.
#[must_use]
pub fn describe_error(error: &ClientError) -> String {
    let mut message = error.to_string();
    if let Some(wait) = error.retry_after() {
        message.push_str(&format!(
            "\nthe provider asked for a {}s wait before retrying",
            wait.as_secs()
        ));
    } else if error.should_retry() {
        message.push_str("\nthis failure is transient; the same request may succeed if retried");
    }
    message
}

/// Extract the assistant's text from a canonical response.
///
/// `None` when the model returned no text at all -- a tool call with no prose,
/// or an empty completion. Distinct from an empty string, which is a model that
/// answered with nothing.
#[must_use]
pub fn assistant_text(response: &llmserde_client::ChatResponse) -> Option<String> {
    let choice = response.choices.first()?;
    match &choice.message.content {
        Content::Text(text) => Some(text.clone()),
        Content::Parts(parts) => {
            let text = parts
                .iter()
                .filter_map(|part| match part {
                    llmserde_client::types::ContentPart::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            Some(text)
        }
        Content::None => None,
        // `Content` is `#[non_exhaustive]`: the canonical types grow when a
        // provider ships a new content shape. A shape this build cannot render
        // as text is reported as "no text" rather than guessed at -- the whole
        // value is still available through `--format canonical`.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whichever provider this build happens to have.
    ///
    /// The tests here are about request construction and error rendering, which
    /// are the same whoever the request is for -- but `Provider` has no variant
    /// that exists in every feature combination, so one has to be chosen.
    fn any_provider() -> Provider {
        #[cfg(feature = "openai")]
        return Provider::Openai;
        #[cfg(all(not(feature = "openai"), feature = "anthropic"))]
        return Provider::Anthropic;
        #[cfg(all(
            not(any(feature = "openai", feature = "anthropic")),
            feature = "google"
        ))]
        return Provider::Google;
        #[cfg(all(
            not(any(feature = "openai", feature = "anthropic", feature = "google")),
            feature = "mistral"
        ))]
        return Provider::Mistral;
        #[cfg(all(
            not(any(
                feature = "openai",
                feature = "anthropic",
                feature = "google",
                feature = "mistral"
            )),
            feature = "ollama"
        ))]
        return Provider::Ollama;
    }

    fn args() -> ModelArgs {
        ModelArgs {
            provider: any_provider(),
            model: None,
            base_url: None,
            api_key_env: None,
            timeout: None,
            system: None,
            temperature: None,
            max_tokens: None,
            request: None,
            prompt: None,
        }
    }

    fn no_stdin() -> Result<String> {
        panic!("stdin must not be read when a prompt was supplied")
    }

    #[test]
    fn a_prompt_and_model_are_enough() {
        let mut a = args();
        a.model = Some("m".into());
        a.prompt = Some("hello".into());
        let request = a.build_request(no_stdin).expect("builds");
        assert_eq!(request.model, "m");
        assert_eq!(request.messages.len(), 1);
        assert_eq!(request.messages[0].role, Role::User);
        assert_eq!(request.messages[0].content, Content::Text("hello".into()));
    }

    #[test]
    fn the_system_instruction_goes_first() {
        let mut a = args();
        a.model = Some("m".into());
        a.system = Some("be terse".into());
        a.prompt = Some("hello".into());
        let request = a.build_request(no_stdin).expect("builds");
        assert_eq!(request.messages[0].role, Role::System);
        assert_eq!(request.messages[1].role, Role::User);
    }

    #[test]
    fn a_missing_model_is_refused_before_anything_is_sent() {
        let mut a = args();
        a.prompt = Some("hello".into());
        let error = a.build_request(no_stdin).expect_err("refused");
        assert!(error.to_string().contains("no model"), "{error}");
    }

    #[test]
    fn an_empty_prompt_is_refused_rather_than_sent() {
        let mut a = args();
        a.model = Some("m".into());
        a.prompt = Some("   ".into());
        let error = a.build_request(no_stdin).expect_err("refused");
        assert!(error.to_string().contains("no prompt"), "{error}");
    }

    #[test]
    fn flags_override_a_request_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("request.json");
        std::fs::write(
            &path,
            r#"{"model":"from-file","messages":[{"role":"user","content":"from file"}],"temperature":0.1}"#,
        )
        .expect("write");

        let mut a = args();
        a.request = Some(path);
        a.model = Some("from-flag".into());
        a.temperature = Some(0.9);
        let request = a.build_request(no_stdin).expect("builds");

        assert_eq!(request.model, "from-flag");
        assert_eq!(request.temperature, Some(0.9));
        // The conversation in the file survives; only what was overridden moved.
        assert_eq!(request.messages.len(), 1);
        assert_eq!(
            request.messages[0].content,
            Content::Text("from file".into())
        );
    }

    #[test]
    fn a_prompt_appends_to_a_request_files_conversation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("request.json");
        std::fs::write(
            &path,
            r#"{"model":"m","messages":[{"role":"user","content":"first"},{"role":"assistant","content":"ok"}]}"#,
        )
        .expect("write");

        let mut a = args();
        a.request = Some(path);
        a.prompt = Some("second".into());
        let request = a.build_request(no_stdin).expect("builds");

        assert_eq!(request.messages.len(), 3);
        assert_eq!(request.messages[2].role, Role::User);
        assert_eq!(request.messages[2].content, Content::Text("second".into()));
    }

    #[test]
    fn a_request_file_alone_never_blocks_on_stdin() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("request.json");
        std::fs::write(
            &path,
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        )
        .expect("write");

        let mut a = args();
        a.request = Some(path);
        // `no_stdin` panics if called. A `--request` invocation in a pipeline
        // must not hang waiting for a terminal that is not there.
        let request = a.build_request(no_stdin).expect("builds");
        assert_eq!(request.messages.len(), 1);
    }

    #[test]
    fn compiled_providers_reports_what_this_build_can_reach() {
        let providers = compiled_providers();
        assert!(!providers.is_empty());
        #[cfg(feature = "anthropic")]
        assert!(providers.iter().any(|p| p.name == "anthropic"));
        #[cfg(not(feature = "anthropic"))]
        assert!(!providers.iter().any(|p| p.name == "anthropic"));
    }

    #[test]
    fn a_retryable_error_says_so() {
        let error = ClientError::Status {
            status: 429,
            body: "PRIVATE_PROVIDER_FIXTURE".into(),
            retry_after: Some(Duration::from_secs(12)),
        };
        let described = describe_error(&error);
        assert!(described.contains("429"), "{described}");
        assert!(!described.contains("PRIVATE_PROVIDER_FIXTURE"));
        assert_eq!(error.status_body(), Some("PRIVATE_PROVIDER_FIXTURE"));
        assert!(described.contains("12s"), "{described}");
    }

    #[test]
    fn a_terminal_error_does_not_suggest_retrying() {
        let error = ClientError::Status {
            status: 401,
            body: "bad key".into(),
            retry_after: None,
        };
        let described = describe_error(&error);
        assert!(!described.contains("retried"), "{described}");
    }
}
