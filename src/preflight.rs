//! Offline CLI presentation. Configuration/URL validation remains in the client.
use serde_json::{json, Value};
#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    provider: String,
    #[arg(long)]
    model: String,
    #[arg(long)]
    base_url: Option<String>,
    #[arg(long)]
    api_key_env: Option<String>,
    #[arg(long)]
    timeout: Option<u64>,
}

fn unavailable(provider: &str) -> &'static str {
    if [
        "openai",
        "openai-compatible",
        "vllm",
        "openai-responses",
        "hugging-face",
        "qwen",
        "kimi",
        "anthropic",
        "google",
        "mistral",
        "ollama",
        "ollama-native",
        "llama-cpp",
    ]
    .contains(&provider)
    {
        "feature_unavailable"
    } else {
        "unknown_provider"
    }
}

fn inspect(args: &Args) -> Result<Value, &'static str> {
    if args.model.trim().is_empty() {
        return Err("missing_model");
    }
    if args.timeout == Some(0) {
        return Err("invalid_timeout");
    }
    #[cfg(any(feature = "model", feature = "openai-responses"))]
    if let Some(url) = &args.base_url {
        llmserde_client::validate_base_url(url).map_err(|_| "invalid_endpoint")?;
    }
    #[cfg(feature = "openai-responses")]
    if args.provider == "openai-responses" {
        let config = crate::responses::configuration(
            args.base_url.clone(),
            args.api_key_env.clone(),
            args.timeout,
        )
        .map_err(|_| "missing_credential")?;
        let metadata = config.configuration();
        llmserde_client::ResponsesClient::new(config).map_err(|_| "invalid_configuration")?;
        return Ok(json!({"wire_surface":"openai_responses","configuration":metadata}));
    }
    #[cfg(feature = "model")]
    {
        use clap::ValueEnum;
        let provider = crate::model::Provider::from_str(&args.provider, false)
            .map_err(|_| unavailable(&args.provider))?;
        let model = crate::model::ModelArgs {
            provider,
            model: Some(args.model.clone()),
            base_url: args.base_url.clone(),
            api_key_env: args.api_key_env.clone(),
            timeout: args.timeout,
            system: None,
            temperature: None,
            max_tokens: None,
            request: None,
            prompt: None,
        };
        let client = model.build_client().map_err(|error| {
            // Return only stable categories. Never render potentially sensitive
            // configuration values or arbitrary credential-variable contents.
            let text = error.to_string();
            if text.starts_with("no API key") {
                "missing_credential"
            } else if text.contains("requires --base-url") || text.contains("needs an endpoint") {
                "missing_endpoint"
            } else {
                "invalid_configuration"
            }
        })?;
        Ok(json!({"wire_surface":client.wire_surface(),"configuration":client.configuration()}))
    }
    #[cfg(not(feature = "model"))]
    {
        let _ = (&args.provider, &args.base_url, &args.api_key_env);
        Err(unavailable(&args.provider))
    }
}

pub fn run(args: Args) -> i32 {
    let (status, details, code) = match inspect(&args) {
        Ok(info) => ("configured", info, 0),
        Err(error) => ("rejected", json!({"code":error}), 2),
    };
    #[cfg(feature = "model")]
    let compiled: Vec<_> = crate::model::compiled_providers()
        .into_iter()
        .map(|p| p.name)
        .collect();
    #[cfg(not(feature = "model"))]
    let compiled: Vec<&str> = vec![];
    let result = json!({"preflight_version":1,"compiled_chat_profiles":compiled,"native_responses":cfg!(feature="openai-responses"),"status":status,"provider":args.provider,"model":args.model,"network":"not_run","deployment_evidence":"unverified","details":details});
    use std::io::Write;
    if writeln!(std::io::stdout().lock(), "{result}").is_err() {
        return 3;
    }
    code
}
