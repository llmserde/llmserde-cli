//! Native Responses command. Request and event schemas belong to the client.
use std::{
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result};
use clap::Args;
use llmserde_client::{
    responses::{ResponseRequest, ResponseStatus, ResponseStreamEvent},
    ResponsesClient, ResponsesConfig,
};

#[derive(Args)]
pub struct ResponsesArgs {
    /// Native Responses JSON request file (model, input, tools, text, etc.).
    #[arg(long, value_name = "FILE")]
    request: PathBuf,
    /// Emit each native event as a JSON line; EOF without a terminal is an error.
    #[arg(long)]
    stream: bool,
    /// API root including /v1. Defaults to OpenAI or OPENAI_BASE_URL.
    #[arg(long)]
    base_url: Option<String>,
    /// Read the credential from this environment variable instead of defaults.
    #[arg(long)]
    api_key_env: Option<String>,
    /// Timeout for the full request, in seconds.
    #[arg(long)]
    timeout_secs: Option<u64>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn prepare(args: &ResponsesArgs) -> Result<(ResponsesClient, ResponseRequest)> {
    let request: ResponseRequest = serde_json::from_slice(
        &std::fs::read(&args.request)
            .with_context(|| format!("cannot read {}", args.request.display()))?,
    )
    .context("invalid native Responses request")?;
    anyhow::ensure!(
        !request.model.trim().is_empty(),
        "request must name a model"
    );
    Ok((
        ResponsesClient::new(configuration(
            args.base_url.clone(),
            args.api_key_env.clone(),
            args.timeout_secs,
        )?)?,
        request,
    ))
}

pub(crate) fn configuration(
    base_url: Option<String>,
    api_key_env: Option<String>,
    timeout_secs: Option<u64>,
) -> Result<ResponsesConfig> {
    let key = match &api_key_env {
        Some(name) => env(name),
        None => env("LLMSERDE_OPENAI_API_KEY").or_else(|| env("OPENAI_API_KEY")),
    }
    .with_context(|| {
        format!(
            "no API key for openai-responses: set {}",
            api_key_env
                .as_deref()
                .unwrap_or("LLMSERDE_OPENAI_API_KEY or OPENAI_API_KEY")
        )
    })?;
    let mut config = ResponsesConfig::new(key);
    if let Some(url) = base_url
        .clone()
        .or_else(|| env("LLMSERDE_OPENAI_BASE_URL"))
        .or_else(|| env("OPENAI_BASE_URL"))
    {
        config = config.with_base_url(url);
    }
    let timeout =
        timeout_secs.or_else(|| env("LLMSERDE_OPENAI_TIMEOUT_SECS").and_then(|v| v.parse().ok()));
    if let Some(timeout) = timeout {
        config = config.with_timeout(Duration::from_secs(timeout));
    }
    Ok(config)
}

pub fn run(args: ResponsesArgs) -> i32 {
    let (client, request) = match prepare(&args) {
        Ok(prepared) => prepared,
        Err(error) => {
            diagnostic!("{error:#}");
            return 3;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            diagnostic!("{error}");
            return 3;
        }
    };
    runtime.block_on(async {
        let mut out = io::stdout().lock();
        if args.stream {
            let mut stream = match client.respond_stream(&request).await {
                Ok(stream) => stream,
                Err(error) => {
                    diagnostic!("{error}");
                    return 4;
                }
            };
            while let Some(event) = stream.recv().await {
                let event = match event {
                    Ok(event) => event,
                    Err(error) => {
                        diagnostic!("{error}");
                        return 4;
                    }
                };
                let failed = matches!(
                    event,
                    ResponseStreamEvent::Error { .. }
                        | ResponseStreamEvent::Failed { .. }
                        | ResponseStreamEvent::Incomplete { .. }
                ) || event.terminal_response().is_some_and(|r| {
                    matches!(
                        r.status,
                        Some(
                            ResponseStatus::Failed
                                | ResponseStatus::Incomplete
                                | ResponseStatus::Cancelled
                        )
                    )
                });
                if writeln!(
                    out,
                    "{}",
                    serde_json::to_string(&event).expect("event serializes")
                )
                .and_then(|()| out.flush())
                .is_err()
                {
                    return 3;
                }
                if failed {
                    return 4;
                }
            }
            0
        } else {
            match client.respond(&request).await {
                Ok(response) => {
                    if writeln!(
                        out,
                        "{}",
                        serde_json::to_string_pretty(&response).expect("response serializes")
                    )
                    .is_err()
                    {
                        return 3;
                    }
                    if matches!(
                        response.status,
                        Some(
                            ResponseStatus::Failed
                                | ResponseStatus::Incomplete
                                | ResponseStatus::Cancelled
                        )
                    ) {
                        4
                    } else {
                        0
                    }
                }
                Err(error) => {
                    diagnostic!("{error}");
                    4
                }
            }
        }
    })
}
